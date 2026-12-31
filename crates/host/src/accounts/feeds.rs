//! Calendars followed, by their address or by signing in to the server that keeps them (`dav.rs`):
//! adding them, and reading each again about once an hour.
//!
//! An address is a secret as often as not, so it is an account of this device's ([`Secret::Address`]),
//! which another of the person's devices has only by being handed it. Which calendars there are is the
//! store's, on every device, and so is what each held when it was last read; a device with the address
//! reads it for them all. Two that do write the same (`lumenna_core::external`).
//!
//! What reading one left is kept beside its account ([`State`]). One process reads a calendar at a time:
//! it says so there first, by a write that only one of two can make.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::PoisonError;

use jiff::civil::Date;
use jiff::{SignedDuration, Span, Timestamp, ZonedDateTime};
use lumenna_core::calendars::{added, follow, live, source};
use lumenna_core::colour::Colour;
use lumenna_core::edit::{Change as Edited, Edit};
use lumenna_core::external::{Fetched, calendar_id, emptied, task_id};
use lumenna_core::id::{CalendarId, ProjectId};
use lumenna_core::model::{Calendar, ExternalProvider, Project, TzName};
use lumenna_core::order::OrderKey;
use lumenna_core::snapshot::Snapshot;
use lumenna_core::words::listed;
use lumenna_import::{Clock, Feed, read_feed};
use lumenna_records::accounts::CALENDAR as SERVICE;
use lumenna_records::calendar_accounts::{CalendarSignIn, ComesBack, keeps_calendars};
use lumenna_records::calendars::Calendars;
use lumenna_records::device::is_here;
use lumenna_records::words::count_line;
use lumenna_store::Store;
use serde::{Deserialize, Serialize};
use url::Url;

use super::dav::{self, Listed, Server};
use super::device::Books;
use super::online::{Online, Which};
use super::{Account, Secret, signin};
use crate::error::{LumennaError, Result};
use crate::types::Change;
use crate::{Lumenna, repaired, resolve};


/// What begins the local value with a calendar account's [`State`], its identifier after.
const STATE: &str = "calendar:";

/// How often one is read, and one that could not be.
const EVERY: SignedDuration = SignedDuration::from_mins(60);
const AGAIN: SignedDuration = SignedDuration::from_mins(10);

/// How long a process that said it would read one is left to: longer than it can wait for an answer.
const READING: SignedDuration = SignedDuration::from_mins(3);

/// How long the address of a calendar removed is kept, so that undoing that needs no address.
const KEPT: SignedDuration = SignedDuration::from_hours(24);

/// How long what this device's own apps say changed is waited for: a sync of theirs says so many times.
const SETTLED: SignedDuration = SignedDuration::from_secs(60);

/// How long the person is waited for in their browser.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
const SIGNING_IN: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// How far back events are taken in, and how far ahead one no longer there is taken to be gone. Many
/// calendars leave out what is over, so nothing before today is.
const BACK: i64 = 30;
const AHEAD: i64 = 2;

/// What this device knows of an account whose calendars it reads: one followed by its address, or
/// every one of a server signed in to.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// When it was last tried, and why nothing of it could be read then.
    tried: Option<Timestamp>,
    problem: Option<String>,
    /// When a process said it would read it.
    reading: Option<Timestamp>,
    /// Whether this device's own apps have said that what they hold changed since it was.
    changed: bool,
    /// Where a server says this person's calendars are listed.
    home: Option<String>,
    /// Whether the password has gone to that server over https, so that it goes on to no http.
    sealed: bool,
    /// Its calendars, so that its address need not be opened to tell.
    calendars: BTreeMap<CalendarId, Known>,
}

/// What this device knows of one calendar it reads.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    /// What its server knows what was last read by, to be asked for a later one alone.
    etag: Option<String>,
    modified: Option<String>,
    /// A hash of that, for a server that keeps neither.
    held: Option<String>,
    /// The day what it holds was last taken in, whole.
    taken: Option<Date>,
    /// When it was last read, and why it could not be since.
    read: Option<Timestamp>,
    problem: Option<String>,
    /// When it was found to be followed no more.
    left: Option<Timestamp>,
}

/// Whether `then` is less than `long` ago. A clock put back since is no reason to wait for it to come
/// round again.
fn within(then: Option<Timestamp>, long: SignedDuration, now: Timestamp) -> bool {
    then.is_some_and(|then| (SignedDuration::ZERO..long).contains(&now.duration_since(then)))
}

impl State {
    fn is_being_read(&self, now: Timestamp) -> bool {
        within(self.reading, READING, now)
    }

    /// Whether it is to be read by now.
    fn is_due(&self, now: Timestamp) -> bool {
        let failed = self.problem.is_some() || self.calendars.values().any(|known| known.problem.is_some());
        !self.is_being_read(now) && !within(self.tried, if self.changed { SETTLED } else if failed { AGAIN } else { EVERY }, now)
    }
}

/// An account whose calendars this device reads.
struct Followed {
    account: Account,
    /// Its state as the store has it, for a write only one of two processes can make.
    kept: Option<Vec<u8>>,
    state: State,
}

/// A calendar to be followed, and what it holds, where that could be read.
struct New {
    calendar: Calendar,
    feed: Option<Feed>,
}

/// Whether calendars are read by `account`.
pub(super) fn is_read(account: &Account) -> bool {
    account.service == SERVICE || keeps_calendars(&account.service) || is_here(&account.service)
}

/// Where what the calendars of an account hold is read.
enum Reads<'a> {
    /// Each asked of its server.
    Server(&'a Server),
    /// Each asked of the service signed in to.
    Online(&'a Online),
    /// Each here already, by what it is known by.
    Held(BTreeMap<CalendarId, Vec<u8>>),
}

impl Reads<'_> {
    async fn holds(&self, one: &Listed, (from, to): (Timestamp, Timestamp)) -> Result<Vec<u8>> {
        match self {
            Self::Server(server) => server.holds(one, from, to).await,
            Self::Online(online) => online.holds(one, from, to).await,
            Self::Held(held) => held.get(&one.id()).cloned().ok_or_else(|| LumennaError::new("it is no longer there")),
        }
    }
}

/// Opens an address for the person to sign in at, given the scheme of the one it comes back to where that is
/// the app.
pub type Browse<'a> = &'a dyn Fn(String, Option<String>);

/// That `service` cannot be signed in to from here.
fn only_in_browser(service: &str) -> LumennaError {
    LumennaError::new(format!("{service} is signed in to on a computer, a phone or a tablet. Do it there, then choose Use on Another Device, in Settings, Accounts, to have it here too."))
}

/// `books` as a list of calendars, and what each holds.
fn apart(books: Books) -> (Vec<Listed>, BTreeMap<CalendarId, Vec<u8>>) {
    let held = books.iter().map(|(one, bytes)| (one.id(), bytes.clone())).collect();
    (books.into_iter().map(|(one, _)| one).collect(), held)
}

/// An answer to a calendar's address.
enum Answered {
    /// Nothing is other than it was.
    Same,
    /// What it holds now.
    Holds { bytes: Vec<u8>, etag: Option<String>, modified: Option<String> },
}

/// A calendar's address as typed: `webcal:` is what a page calls one to have a calendar app open it.
fn address(typed: &str) -> Result<Url> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(LumennaError::new("a calendar needs its address"));
    }
    let (scheme, rest) = typed.split_once("://").map_or(("https", typed), |(scheme, rest)| (scheme, rest));
    let scheme = match scheme.to_lowercase().as_str() {
        "webcal" | "webcals" | "https" => "https",
        "http" => "http",
        _ => return Err(LumennaError::new("a calendar's address begins with https")),
    };
    let mut url = Url::parse(&format!("{scheme}://{rest}")).ok().filter(|url| url.host_str().is_some_and(|host| host.contains('.') || host.contains(':') || host == "localhost"));
    if let Some(url) = &mut url {
        url.set_fragment(None);
    }
    url.ok_or_else(|| LumennaError::new(format!("'{typed}' is not an address, such as https://example.com/calendar.ics")))
}

/// The calendar at `address`, on every device. A name and password in it are no part of which it is.
fn id_of(address: &Url) -> CalendarId {
    let mut public = address.clone();
    let _ = public.set_password(None);
    let _ = public.set_username("");
    calendar_id("ics", public.as_str())
}

/// Asks `address` for its calendar. `known` is what is known of the last answer. An error never says
/// the address.
async fn ask(address: &Url, known: &Known) -> Result<Answered> {
    let title = "That calendar";
    let mut request = signin::client(signin::Redirects::Followed)?.get(address.clone()).header("accept", "text/calendar, */*;q=0.1");
    for (name, value) in [("if-none-match", &known.etag), ("if-modified-since", &known.modified)] {
        if let Some(value) = value {
            request = request.header(name, value);
        }
    }
    let answer = signin::send_whole(request, title, lumenna_import::LARGEST).await?;
    let said = |name: &str| answer.headers.get(name).and_then(|value| value.to_str().ok()).map(ToOwned::to_owned);
    match answer.status {
        200 => Ok(Answered::Holds { etag: said("etag"), modified: said("last-modified"), bytes: answer.body }),
        304 => Ok(Answered::Same),
        401 | 403 => Err(LumennaError::new("That calendar is private, and its address alone does not open it. Look in its settings for one that does, often called secret or private.")),
        404 | 410 => Err(LumennaError::new("There is no calendar at that address now.")),
        429 | 500.. => Err(signin::unreached(title)),
        _ => Err(LumennaError::new("That address did not answer with a calendar.")),
    }
}

/// What `feed` holds, as `calendar` says it, its courses' projects those already here by name.
fn fetched(snapshot: &Snapshot, calendar: &Calendar, feed: Feed, now: &ZonedDateTime) -> Fetched {
    let Feed { mut tasks, blocks, projects, done, .. } = feed;
    let last = snapshot.projects.values().filter(|p| p.parent_id.is_none()).map(|p| p.order.clone()).max();
    let mut orders = OrderKey::run(last.as_ref(), projects.len());
    let mut new = Vec::new();
    let mut is: BTreeMap<ProjectId, ProjectId> = BTreeMap::new();
    for (course, name) in projects {
        // One here already is as it stands: whether it comes back from the trash is `external`'s to say.
        match snapshot.project_by_name(&name).filter(|_| !snapshot.projects.contains_key(&course)) {
            Some(held) => {
                is.insert(course, held.id);
            }
            None => new.push(Project { id: course, ..Project::new(name, orders.next().unwrap_or_else(OrderKey::middle)) }),
        }
    }
    for told in &mut tasks {
        if let Some(held) = is.get(&told.record.project_id) {
            told.record.project_id = *held;
        }
    }
    // One done there before it was ever here is nothing to do here.
    tasks.retain(|told| !done.contains(&told.external_id) || snapshot.tasks.contains_key(&task_id(calendar.provider, &told.external_id)));
    let today = now.date();
    Fetched {
        source: source(calendar),
        projects: new,
        sections: Vec::new(),
        tasks,
        blocks,
        whole: Some(today..=today.saturating_add(Span::new().years(AHEAD))),
    }
}

fn hash(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes).as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What an edit brought in or changed, in words: "3 events and 1 task". Empty for nothing.
fn brought(edit: &Edit) -> String {
    let mut events = BTreeSet::new();
    let mut tasks = BTreeSet::new();
    for change in &edit.changes {
        match change {
            Edited::Series(change) => events.extend(change.after.as_ref().or(change.before.as_ref()).map(|series| series.id)),
            Edited::Exception(change) => events.extend(change.after.as_ref().or(change.before.as_ref()).map(|day| day.series_id)),
            Edited::Task(change) => tasks.extend(change.after.as_ref().or(change.before.as_ref()).map(|task| task.id)),
            Edited::Completion(change) => tasks.extend(change.after.as_ref().or(change.before.as_ref()).map(|done| done.task_id)),
            _ => {}
        }
    }
    let counts = [(events.len(), "event"), (tasks.len(), "task")];
    listed(&counts.into_iter().filter(|(n, _)| *n > 0).map(|(n, noun)| count_line(n, noun)).collect::<Vec<_>>())
}

/// Has the tasks of a calendar of `provider` it says are `done` be so here, and says what that changed.
fn take_done(store: &mut Store, provider: ExternalProvider, done: &BTreeSet<String>, now: &ZonedDateTime) -> Result<Vec<Edited>> {
    let mut changes = Vec::new();
    for task in done.iter().map(|done| task_id(provider, done)) {
        let snapshot = repaired(store);
        // One done here already, or that repeats, whose next time the calendar will say.
        let open = snapshot.tasks.get(&task).is_some_and(|task| !task.is_deleted() && task.due.as_ref().is_none_or(|due| due.recurrence.is_none()));
        if open && let Ok(done) = lumenna_core::edit::complete_task(&snapshot, task, now) {
            store.apply(&done)?;
            changes.extend(done.changes);
        }
    }
    Ok(changes)
}

/// Brings what `feed` holds in, as the calendar `id`'s.
fn take_feed(store: &mut Store, id: CalendarId, feed: Feed, now: &ZonedDateTime) -> Result<Edit> {
    let done = feed.done.clone();
    store.load_all_years()?;
    let snapshot = store.snapshot().0;
    // Removed while it was asked, on this device or another.
    let Ok(calendar) = live(&snapshot, id) else { return Ok(Edit::nothing()) };
    let mut edit = store.take_in(&fetched(&snapshot, calendar, feed, now), now.timestamp())?;
    edit.changes.extend(take_done(store, calendar.provider, &done, now)?);
    Ok(edit)
}

/// The calendar `one`, as what has it lists it.
fn listed_as(one: &Listed) -> Calendar {
    Calendar {
        id: one.id(),
        provider: one.provider,
        name: one.name.clone(),
        zone: zone_of(one),
        color: one.colour.as_deref().and_then(Colour::like).map(|colour| colour.name.to_owned()),
        hidden: one.hidden,
        sets: BTreeSet::new(),
        deleted_at: None,
    }
}

/// The time zone the server says `one` is kept in, where it is one there is.
fn zone_of(one: &Listed) -> Option<TzName> {
    one.zone.as_ref().map(TzName::new).filter(|zone| zone.get().is_ok())
}

/// From when until when a server is asked for events: what is taken in, and a day either way for
/// whatever clock each is by.
fn days(now: &ZonedDateTime) -> (Timestamp, Timestamp) {
    (now.saturating_sub(Span::new().days(BACK + 1)).timestamp(), now.saturating_add(Span::new().years(AHEAD).days(1)).timestamp())
}

impl Lumenna {
    fn feed_state(&self, account: &str) -> Result<(Option<Vec<u8>>, State)> {
        let text = self.store().local_value(&format!("{STATE}{account}"))?;
        // One a later build wrote otherwise is as good as none.
        let state = text.as_deref().and_then(|text| serde_json::from_slice(text).ok()).unwrap_or_default();
        Ok((text, state))
    }

    fn keep_feed_state(&self, account: &str, state: &State) -> Result<()> {
        let text = serde_json::to_vec(state).map_err(|error| LumennaError::new(error.to_string()))?;
        Ok(self.store().set_local_value(&format!("{STATE}{account}"), &text)?)
    }

    /// Keeps `state` where what is kept is still what `was`, and says whether it was.
    fn replace_feed_state(&self, account: &str, was: Option<&[u8]>, state: &State) -> Result<bool> {
        let text = serde_json::to_vec(state).map_err(|error| LumennaError::new(error.to_string()))?;
        Ok(self.store().replace_local_value(&format!("{STATE}{account}"), was, &text)?)
    }

    /// The accounts of this device whose calendars it reads, each with what is known of it.
    fn feeds(&self) -> Result<Vec<Followed>> {
        let mut feeds = Vec::new();
        for account in self.accounts()?.into_iter().filter(is_read) {
            let (kept, mut state) = self.feed_state(&account.id)?;
            // One handed here by another device is known by its address alone.
            if account.service == SERVICE && state.calendars.is_empty() {
                let Ok(Secret::Address(text)) = self.account_secret(&account.id) else {
                    // Its keychain is shut now, and it is looked at again.
                    continue;
                };
                let Ok(address) = Url::parse(&text) else { continue };
                state.calendars.insert(id_of(&address), Known::default());
            }
            feeds.push(Followed { account, kept, state });
        }
        Ok(feeds)
    }

    /// Follows the calendar at `typed`: reads it, brings in what it holds, and keeps its address on this
    /// device to read it again.
    ///
    /// # Errors
    ///
    /// If that is no address, there is no calendar there, or the store cannot be written.
    pub async fn add_calendar(&self, typed: &str) -> Result<Change> {
        let address = address(typed)?;
        let id = id_of(&address);
        let now = ZonedDateTime::now();
        let held = self.with(|store| Ok(repaired(store).calendars.remove(&id)))?;
        let mine = self.feeds()?.into_iter().find(|feed| feed.state.calendars.contains_key(&id));
        if let Some(held) = held.as_ref().filter(|held| held.deleted_at.is_none() && mine.is_some()) {
            return Ok(Change::unchanged(format!("You follow {} already", held.name)));
        }
        let Answered::Holds { bytes, etag, modified } = ask(&address, &Known::default()).await? else {
            return Err(LumennaError::new("That address did not answer with a calendar."));
        };
        let clock = self.import_clock(&now)?;
        let (feed, zone) = read_as(&bytes, &clock, held.as_ref().and_then(|held| held.zone.as_ref()))?;
        let name = feed.name.clone().or_else(|| address.host_str().map(ToOwned::to_owned)).unwrap_or_default();
        let calendar = Calendar {
            id,
            provider: ExternalProvider::IcsUrl,
            name,
            zone,
            color: None,
            hidden: false,
            sets: BTreeSet::new(),
            deleted_at: None,
        };

        // Its address first: a calendar this device could not read again would only grow old.
        let account = match mine {
            Some(mine) => mine.account,
            None => self.keep_address(&calendar.name, address.as_str())?,
        };
        let change = self.follow_new(vec![New { calendar, feed: Some(feed) }], &now)?;
        let read = Some(now.timestamp());
        let known = Known { etag, modified, held: Some(hash(&bytes)), taken: Some(now.date()), read, ..Known::default() };
        self.keep_feed_state(&account.id, &State { tried: read, calendars: [(id, known)].into(), ..State::default() })?;
        self.note_own_accounts()?;
        Ok(change)
    }

    /// Signs in to a service that keeps calendars, `signing` having every answer, and follows each it
    /// has. One signed in to in the person's browser is where there is one that comes back to this device:
    /// `browse` is given the address to open in it, with the scheme of the one it comes back to where that is
    /// the app ([`came_back`](Self::came_back)), and this waits until they are done there. Nothing
    /// is changed, and nothing said, where they close it or another such sign-in is begun meanwhile.
    ///
    /// # Errors
    ///
    /// If the service cannot be reached, does not take that name and password or has no calendar, the
    /// person does not let Lumenna in, or the store cannot be written.
    pub async fn sign_in_calendars(&self, signing: CalendarSignIn, browse: Option<Browse<'_>>) -> Result<Change> {
        let service = signing.service()?;
        if let Some(which) = Which::with(service.account) {
            return self.sign_in_online(which, service.account, signing.comes_back, browse).await;
        }
        let (Some(user), Some(password)) = (signing.user, signing.password) else {
            return Err(LumennaError::new("signing in takes a name and a password"));
        };
        let given = service.server().map(ToOwned::to_owned).or(signing.server).ok_or_else(|| LumennaError::new("signing in takes the server's address"))?;
        let title = if service.server().is_some() || service.account == "Nextcloud" { service.title } else { "That server" };
        let server = Server::new(title, &given, &user, &password)?;
        let home = server.home().await?;
        let listed = server.calendars(&home).await?;
        if listed.is_empty() {
            return Err(LumennaError::new(format!("{title} has no calendars of yours")));
        }
        let name = if service.server().is_some() { user.clone() } else { format!("{user} at {}", dav::server_address(&given)?.host_str().unwrap_or_default()) };
        let secret = Secret::Password { server: given, user, password };
        self.follow_all((service.account, &name, &secret), listed, &Reads::Server(&server), Some(home.to_string())).await
    }

    /// Signs in to `which` in the person's browser, as [`sign_in_calendars`](Self::sign_in_calendars) says.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    async fn sign_in_online(&self, which: Which, service: &str, comes_back: ComesBack, browse: Option<Browse<'_>>) -> Result<Change> {
        let browse = browse.ok_or_else(|| only_in_browser(service))?;
        self.give_up_signing_in();
        let given_up = self.signing_in.notified();
        let known = which.service(comes_back);
        let (signing, port, returned) = if comes_back.to_the_app() {
            let address = which.app_address(comes_back, &known.client);
            let signing = signin::SigningIn::new(known, address)?;
            let (tell, told) = tokio::sync::oneshot::channel();
            *self.coming_back.lock().unwrap_or_else(PoisonError::into_inner) = Some((signing.answers(), tell));
            (signing, None, Some(told))
        } else {
            let port = signin::Loopback::open(which.port_on()).await?;
            (signin::SigningIn::new(known, port.redirect.clone())?, Some(port), None)
        };
        browse(signing.address()?, returned.as_ref().and_then(|_| signing.scheme()));
        let returned = async {
            match (port, returned) {
                (Some(port), _) => port.returned(&signing).await.map(Some),
                (None, Some(returned)) => Ok(returned.await.unwrap_or_default()),
                (None, None) => Ok(None),
            }
        };
        let returned = tokio::select! {
            returned = returned => match returned? {
                Some(returned) => returned,
                // Closed by the person, who knows it.
                None => return Ok(Change::unchanged("")),
            },
            () = given_up => return Ok(Change::unchanged("")),
            () = tokio::time::sleep(SIGNING_IN) => return Err(LumennaError::new(format!("Nobody signed in to {service} in the browser, so nothing was added. Try again."))),
        };
        let secret = self.finish_sign_in(signing, &returned).await?;
        let Secret::SignIn(grant) = &secret else { return Err(super::none_such()) };
        let online = Online::new(which, grant.access.clone(), self.import_clock(&ZonedDateTime::now())?)?;
        let (name, listed) = online.calendars().await?;
        if listed.is_empty() {
            return Err(LumennaError::new(format!("{service} has no calendars of yours")));
        }
        self.follow_all((service, &name, &secret), listed, &Reads::Online(&online), None).await
    }

    /// A page is come back to by no port, and a tab has no other.
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    #[expect(clippy::unused_async, reason = "waited for as the others are")]
    async fn sign_in_online(&self, _: Which, service: &str, _: ComesBack, _: Option<Browse<'_>>) -> Result<Change> {
        Err(only_in_browser(service))
    }

    /// The page of the sign-in under way came back to the app at `returned`, or was closed with none. Anything
    /// can open the app at such an address, so one that is not that sign-in's leaves it waiting.
    ///
    /// # Errors
    ///
    /// If nothing waits for `returned`: it took too long, or the system ended the app meanwhile, and what it
    /// needs to be finished with went with it.
    pub fn came_back(&self, returned: Option<String>) -> Result<()> {
        let mut waiting = self.coming_back.lock().unwrap_or_else(PoisonError::into_inner);
        let its = |returned: &String| waiting.as_ref().is_some_and(|(answers, _)| answers.are(returned));
        let taken = if returned.as_ref().is_none_or(its) { waiting.take() } else { None };
        let closed = returned.is_none();
        let told = taken.is_some_and(|(_, tell)| tell.send(returned).is_ok());
        if told || closed { Ok(()) } else { Err(LumennaError::new("That sign-in was no longer under way, so nothing was added. Try again.")) }
    }

    /// Gives up a sign-in that waits for the person to be done in their browser.
    pub fn give_up_signing_in(&self) {
        self.signing_in.notify_waiters();
    }

    /// Follows what this device's own apps hold that `service` is: its calendars, or its contacts'
    /// birthdays.
    pub(super) async fn follow_device(&self, service: &str) -> Result<Change> {
        let now = ZonedDateTime::now();
        let books = self.books(service, days(&now), &self.import_clock(&now)?, true).await?;
        let (listed, held) = apart(books);
        if listed.is_empty() {
            return Err(LumennaError::new("This device has no calendars"));
        }
        self.follow_all((service, "", &Secret::Here), listed, &Reads::Held(held), None).await
    }

    /// Keeps the account that is `service`, `name` and `secret`, and follows every calendar `listed` in it.
    async fn follow_all(&self, (service, name, secret): (&str, &str, &Secret), listed: Vec<Listed>, reads: &Reads<'_>, home: Option<String>) -> Result<Change> {
        let now = ZonedDateTime::now();
        let clock = self.import_clock(&now)?;
        let mut new = Vec::new();
        let mut state = State { tried: Some(now.timestamp()), home, ..State::default() };
        let mut notices = Vec::new();
        for one in listed {
            let id = one.id();
            let (mut known, mut feed, mut zone) = (Known::default(), None, None);
            // One that cannot be read now is followed all the same, and tried again.
            let read = reads.holds(&one, days(&now)).await;
            match read.and_then(|bytes| Ok((read_as(&bytes, &clock, zone_of(&one).as_ref())?, hash(&bytes)))) {
                Ok(((read, its), held)) => {
                    known = Known { etag: one.tag.clone(), held: Some(held), taken: Some(now.date()), read: Some(now.timestamp()), ..known };
                    (feed, zone) = (Some(read), its);
                }
                Err(error) => {
                    notices.push(format!("{} could not be read yet: {}", one.name, error.message()));
                    known.problem = Some(error.message().to_owned());
                }
            }
            state.calendars.insert(id, known);
            new.push(New { calendar: Calendar { zone, ..listed_as(&one) }, feed });
        }
        state.sealed = matches!(reads, Reads::Server(server) if server.is_sealed());
        let account = self.keep_account(service, name, secret)?;
        let mut change = self.follow_new(new, &now)?;
        self.keep_feed_state(&account.id, &state)?;
        change.notices.extend(notices);
        Ok(change)
    }

    /// Follows what of `new` is not followed yet and brings in what each holds, in one write with the way
    /// back from it, so that none is ever followed without one.
    fn follow_new(&self, new: Vec<New>, now: &ZonedDateTime) -> Result<Change> {
        let ids: Vec<CalendarId> = new.iter().map(|new| new.calendar.id).collect();
        let (edit, what) = self.with(|store| {
            store.load_all_years()?;
            let snapshot = store.snapshot().0;
            let mut first = Edit::nothing();
            for new in &new {
                first.changes.extend(follow(&snapshot, new.calendar.clone()).changes);
            }
            let followed: BTreeSet<CalendarId> = first.changes.iter().filter_map(|change| if let Edited::Calendar(change) = change { change.after.as_ref().map(|calendar| calendar.id) } else { None }).collect();
            // What another device follows already is not the person's to take back here.
            let (mine, theirs): (Vec<New>, Vec<New>) = new.into_iter().partition(|new| followed.contains(&new.calendar.id));
            let mut brought_in = Edit::nothing();
            let mut done = Vec::new();
            let mut edit = Edit::nothing();
            if !mine.is_empty() {
                let read: Vec<(Calendar, Feed)> = mine.into_iter().filter_map(|new| Some((new.calendar, new.feed?))).collect();
                done.extend(read.iter().map(|(calendar, feed)| (calendar.provider, feed.done.clone())));
                let next = read.into_iter().map(|(calendar, feed)| move |snapshot: &Snapshot| fetched(snapshot, &calendar, feed, now));
                edit = store.take_in_recorded(&first, next, now.timestamp(), |snapshot, taken| {
                    let made = first.changes.iter().chain(&taken.changes).filter_map(|change| if let Edited::Project(change) = change { change.after.as_ref().map(|project| project.id) } else { None });
                    brought_in.changes.extend(taken.changes.iter().cloned());
                    added(snapshot, &followed, &made.collect(), now.timestamp())
                })?;
            }
            for (provider, done) in done {
                take_done(store, provider, &done, now)?;
            }
            for New { calendar, feed } in theirs {
                if let Some(feed) = feed {
                    brought_in.changes.extend(take_feed(store, calendar.id, feed, now)?.changes);
                }
            }
            Ok((edit, brought(&brought_in)))
        })?;
        let said = self.with(|store| {
            let snapshot = repaired(store);
            let names: Vec<String> = ids.iter().filter_map(|id| Some(live(&snapshot, *id).ok()?.name.clone())).collect();
            Ok(format!("Added {} {}", if names.len() == 1 { "calendar" } else { "calendars" }, listed(&names)))
        })?;
        let holds = if what.is_empty() { format!("nothing coming up in {}", if ids.len() == 1 { "it" } else { "them" }) } else { what };
        let mut change = Change { changed: true, ..Change::announced(format!("{said}, {holds}"), &edit) };
        change.affected.calendars = ids.iter().map(ToString::to_string).collect();
        Ok(change)
    }

    /// Reads the calendar `name` now, whenever it was last read, and any other of its account's.
    ///
    /// # Errors
    ///
    /// If none is called so, this device does not read it, or it cannot be read.
    pub async fn update_calendar(&self, name: &str) -> Result<Change> {
        let (id, name) = self.with(|store| {
            let snapshot = repaired(store);
            let calendar = resolve::calendar(&snapshot, name)?;
            Ok((calendar.id, calendar.name.clone()))
        })?;
        let Some(feed) = self.feeds()?.into_iter().find(|feed| feed.state.calendars.contains_key(&id)) else {
            return Err(LumennaError::new(format!(
                "This device does not read {name}: the one it was added on reads it for all of them. To read it here too, choose Use on Another Device there, in Settings, Accounts."
            )));
        };
        let Some((account, state)) = self.about_to_read(feed, lumenna_core::time::now())? else {
            return Ok(Change::unchanged(format!("{name} is being read already")));
        };
        let edit = self.read_calendars(&account, state).await?.remove(&id).unwrap_or_else(|| Ok(Edit::nothing()))?;
        let what = brought(&edit);
        Ok(if what.is_empty() { Change::unchanged(format!("{name} is up to date")) } else { Change::announced(format!("Updated {name}, {what} changed"), &edit) })
    }

    /// [`update_calendar`](Self::update_calendar), waited for, off whatever thread draws.
    ///
    /// # Errors
    ///
    /// As it.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    pub fn update_calendar_now(&self, name: &str) -> Result<Change> {
        crate::sync::runtime()?.block_on(self.update_calendar(name))
    }

    /// [`sign_in_calendars`](Self::sign_in_calendars), waited for, off whatever thread draws.
    ///
    /// # Errors
    ///
    /// As it.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    pub fn sign_in_calendars_now(&self, signing: CalendarSignIn, browse: Option<Browse<'_>>) -> Result<Change> {
        crate::sync::runtime()?.block_on(self.sign_in_calendars(signing, browse))
    }

    /// Reads every calendar this device has the address of or is signed in to whose hour has come, and
    /// says whether anything is other than it was. One that cannot be read is tried again later, and says
    /// why where the calendars are listed.
    ///
    /// # Errors
    ///
    /// If the store cannot be read or written.
    pub async fn update_calendars(&self) -> Result<bool> {
        let mut changed = false;
        for mut feed in self.feeds()? {
            // What the device itself holds is the app's alone to read, not the daemon's beside it.
            if is_here(&feed.account.service) && !self.reads_device() {
                continue;
            }
            let now = lumenna_core::time::now();
            let snapshot = self.with(|store| Ok(repaired(store)))?;
            let followed = |id: &CalendarId| live(&snapshot, *id).is_ok();
            self.leave_calendars(&mut feed, followed, now)?;
            // One handed here by another device has none until it is read.
            if !feed.state.calendars.is_empty() && !feed.state.calendars.keys().any(followed) {
                // One followed on another of the person's devices may be this account's too, which its
                // server alone can say.
                let answered = within(feed.state.tried, EVERY, now) && feed.state.problem.is_none();
                let asked = answered || !keeps_calendars(&feed.account.service) || !self.has_strays(&snapshot)?;
                if asked {
                    // With all it has followed no more, it is let go of once undoing that is unlikely.
                    if feed.state.calendars.values().all(|known| known.left.is_some_and(|left| now.duration_since(left) >= KEPT)) {
                        self.take_away_account(&feed.account.id)?;
                    }
                    continue;
                }
            }
            // One followed again is read at once.
            let is_back = feed.state.calendars.iter().any(|(id, known)| known.left.is_some() && followed(id));
            if !feed.state.is_due(now) && !(is_back && !feed.state.is_being_read(now)) {
                continue;
            }
            let Some((account, state)) = self.about_to_read(feed, now)? else { continue };
            let read = self.read_calendars(&account, state).await.unwrap_or_default();
            changed |= read.into_values().any(|edit| edit.is_ok_and(|edit| !edit.is_empty()));
        }
        Ok(changed)
    }

    /// [`update_calendars`](Self::update_calendars), waited for, off whatever thread draws.
    ///
    /// # Errors
    ///
    /// As it.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    pub fn update_calendars_now(&self) -> Result<bool> {
        crate::sync::runtime()?.block_on(self.update_calendars())
    }

    /// Says that what this device's own apps hold is otherwise than it was, so that it is read again soon.
    ///
    /// # Errors
    ///
    /// If the store cannot be read or written.
    pub fn device_changed(&self) -> Result<()> {
        for Followed { account, kept, state } in self.feeds()?.into_iter().filter(|feed| is_here(&feed.account.service) && !feed.state.changed) {
            let (mut kept, mut state) = (kept, state);
            // Tried again where a reading kept something of it meanwhile: another change may be long in coming.
            while !state.changed && !self.replace_feed_state(&account.id, kept.as_deref(), &State { changed: true, ..state })? {
                (kept, state) = self.feed_state(&account.id)?;
            }
        }
        Ok(())
    }

    /// Says that this process is about to read `feed`; none if another is, or said so first.
    fn about_to_read(&self, feed: Followed, now: Timestamp) -> Result<Option<(Account, State)>> {
        let Followed { account, kept, mut state } = feed;
        if state.is_being_read(now) {
            return Ok(None);
        }
        (state.reading, state.changed) = (Some(now), false);
        let first = self.replace_feed_state(&account.id, kept.as_deref(), &state)?;
        Ok(first.then_some((account, state)))
    }

    /// Reads the calendars of `account`, takes in what each holds, keeps how that went, and gives what it
    /// changed of each, or why that one could not be read.
    async fn read_calendars(&self, account: &Account, mut state: State) -> Result<BTreeMap<CalendarId, Result<Edit>>> {
        let read = match self.account_secret(&account.id) {
            Ok(Secret::Address(address)) => self.read_address(&address, &mut state).await,
            Ok(Secret::Password { server, user, password }) => match Server::new(&account.service, &server, &user, &password) {
                Ok(server) => {
                    let server = server.sealed_before(state.sealed);
                    let read = match self.listed_at(&server, &mut state).await {
                        // With none of them followed, those made there since are not either.
                        Ok(listed) if self.is_left(&state, &listed)? => Ok(BTreeMap::new()),
                        Ok(listed) => self.read_listed(listed, &Reads::Server(&server), &mut state).await,
                        Err(error) => Err(error),
                    };
                    state.sealed = server.is_sealed();
                    read
                }
                Err(error) => Err(error),
            },
            Ok(Secret::SignIn(_)) => self.read_online(account, &mut state).await,
            Ok(Secret::Here) => {
                let now = ZonedDateTime::now();
                match self.books(&account.service, days(&now), &self.import_clock(&now)?, false).await {
                    Ok(books) => {
                        let (listed, held) = apart(books);
                        self.read_listed(listed, &Reads::Held(held), &mut state).await
                    }
                    Err(error) => Err(error),
                }
            }
            Ok(_) => Err(LumennaError::new("This device has no address for that calendar.")),
            Err(error) => Err(error),
        };
        let now = Some(lumenna_core::time::now());
        (state.tried, state.reading) = (now, None);
        state.problem = read.as_ref().err().map(|error| error.message().to_owned());
        for (id, edit) in read.iter().flatten() {
            let known = state.calendars.entry(*id).or_default();
            known.problem = edit.as_ref().err().map(|error| error.message().to_owned());
            if edit.is_ok() {
                known.read = now;
            }
        }
        // Taken away while it was read, there is nothing to keep of it.
        if self.accounts()?.iter().any(|held| held.id == account.id) {
            loop {
                // What changed while it was read may not be in what was, up to when this is kept.
                let (kept, now) = self.feed_state(&account.id)?;
                state.changed |= now.changed;
                if self.replace_feed_state(&account.id, kept.as_deref(), &state)? {
                    break;
                }
            }
        }
        read
    }

    /// Reads the calendars of `account`, one signed in to in the browser.
    async fn read_online(&self, account: &Account, state: &mut State) -> Result<BTreeMap<CalendarId, Result<Edit>>> {
        let which = Which::with(&account.service).ok_or_else(super::none_such)?;
        let access = self.account_access(&account.id, &which.service(ComesBack::ToAPort)).await?;
        let online = Online::new(which, access, self.import_clock(&ZonedDateTime::now())?)?;
        let (_, listed) = online.calendars().await?;
        // With none of them followed, those made there since are not either.
        if self.is_left(state, &listed)? { Ok(BTreeMap::new()) } else { self.read_listed(listed, &Reads::Online(&online), state).await }
    }

    /// Whether a calendar of a server's is followed that no account here is known to have: one another
    /// device found since.
    fn has_strays(&self, snapshot: &Snapshot) -> Result<bool> {
        let known: std::collections::BTreeSet<CalendarId> = self.feeds()?.into_iter().flat_map(|feed| feed.state.calendars.into_keys()).collect();
        Ok(snapshot.calendars.values().any(|calendar| calendar.provider.is_an_account() && calendar.deleted_at.is_none() && !known.contains(&calendar.id)))
    }

    /// Whether the person follows none of an account's calendars any more, neither those known nor those
    /// its server lists now.
    fn is_left(&self, state: &State, listed: &[Listed]) -> Result<bool> {
        let snapshot = self.with(|store| Ok(repaired(store)))?;
        let mut all = state.calendars.keys().copied().chain(listed.iter().map(Listed::id));
        Ok(!state.calendars.is_empty() && !all.any(|id| live(&snapshot, id).is_ok()))
    }

    /// Reads the one calendar at `address`.
    async fn read_address(&self, address: &str, state: &mut State) -> Result<BTreeMap<CalendarId, Result<Edit>>> {
        let address = Url::parse(address).map_err(|_| LumennaError::new("This device has no address for that calendar."))?;
        let id = id_of(&address);
        let known = state.calendars.entry(id).or_default();
        known.left = None;
        let now = ZonedDateTime::now();
        let nothing = Known::default();
        let read = match ask(&address, if known.taken == Some(now.date()) { known } else { &nothing }).await {
            Ok(Answered::Holds { bytes, etag, modified }) => self.take_answer(id, known, &bytes, (etag, modified), &now),
            Ok(Answered::Same) => Ok(Edit::nothing()),
            Err(error) => Err(error),
        };
        Ok([(id, read)].into())
    }

    /// The calendars of `server`, where they are asked again where that is not known, or they are there no
    /// more.
    async fn listed_at(&self, server: &Server, state: &mut State) -> Result<Vec<Listed>> {
        if let Some(home) = state.home.as_deref().and_then(|home| Url::parse(home).ok())
            && let Ok(listed) = server.calendars(&home).await
        {
            return Ok(listed);
        }
        let home = server.home().await?;
        let listed = server.calendars(&home).await?;
        state.home = Some(home.to_string());
        Ok(listed)
    }

    /// Reads every calendar `listed` in an account that the person has not removed, following any it did
    /// not have when it was last read.
    async fn read_listed(&self, listed: Vec<Listed>, reads: &Reads<'_>, state: &mut State) -> Result<BTreeMap<CalendarId, Result<Edit>>> {
        let now = ZonedDateTime::now();
        let held = self.with(|store| Ok(repaired(store).calendars))?;
        let mut read: BTreeMap<CalendarId, Result<Edit>> = BTreeMap::new();
        // One it no longer has stays as it is, and says so.
        for id in state.calendars.keys().filter(|id| held.get(id).is_some_and(|calendar| calendar.deleted_at.is_none())) {
            read.insert(*id, Err(LumennaError::new("it is no longer there")));
        }
        // One removed stays so, erased for good or not, until it is asked for again.
        let erased = self.with(|store| Ok(store.erased()))?;
        for one in listed {
            let id = one.id();
            let known = state.calendars.entry(id).or_default();
            if held.get(&id).map_or_else(|| erased.contains(&format!("calendars/{id}")), |calendar| calendar.deleted_at.is_some()) {
                continue;
            }
            known.left = None;
            if !held.contains_key(&id) {
                let zone = zone_of(&one).or_else(|| now.time_zone().iana_name().map(TzName::new));
                self.with(|store| {
                    let edit = follow(&store.snapshot().0, Calendar { zone, ..listed_as(&one) });
                    Ok(store.apply(&edit)?)
                })?;
            }
            let is_same = known.taken == Some(now.date()) && known.problem.is_none() && known.etag.is_some() && known.etag == one.tag;
            let edit = if is_same {
                Ok(Edit::nothing())
            } else {
                match reads.holds(&one, days(&now)).await {
                    Ok(bytes) => self.take_answer(id, known, &bytes, (one.tag, None), &now),
                    Err(error) => Err(error),
                }
            };
            read.insert(id, edit);
        }
        Ok(read)
    }

    /// Takes in what the calendar `id` was answered to hold, unless that is what it held, and keeps what
    /// is `known` of it: what its server `knows` that by.
    fn take_answer(&self, id: CalendarId, known: &mut Known, bytes: &[u8], knows: (Option<String>, Option<String>), now: &ZonedDateTime) -> Result<Edit> {
        let held = hash(bytes);
        // What was not taken in then as too old or too far is looked at again each day, though nothing
        // there is other than it was.
        let is_same = known.taken == Some(now.date()) && known.held.as_ref() == Some(&held);
        let edit = if is_same {
            Edit::nothing()
        } else {
            let zone = self.with(|store| Ok(live(&repaired(store), id)?.zone.clone()))?;
            let (feed, _) = read_as(bytes, &self.import_clock(now)?, zone.as_ref())?;
            self.with(|store| take_feed(store, id, feed, now))?
        };
        ((known.etag, known.modified), known.held, known.taken) = (knows, Some(held), Some(now.date()));
        Ok(edit)
    }

    /// Puts away what the calendars of `feed` not `followed` any more brought in that did not go with
    /// them, and notes when each was found so.
    fn leave_calendars(&self, feed: &mut Followed, followed: impl Fn(&CalendarId) -> bool, now: Timestamp) -> Result<()> {
        // One left later than now, a clock put back since, begins its wait again.
        let is_new = |known: &Known| known.left.is_none_or(|left| now.duration_since(left).is_negative());
        let left: Vec<CalendarId> = feed.state.calendars.iter().filter(|(id, known)| !followed(id) && is_new(known)).map(|(id, _)| *id).collect();
        if left.is_empty() {
            return Ok(());
        }
        self.with(|store| {
            store.load_all_years()?;
            let snapshot = store.snapshot().0;
            let sources: Vec<_> = left.iter().filter_map(|id| snapshot.calendars.get(id)).map(source).collect();
            let changes = emptied(&snapshot, &sources, now);
            if !changes.is_empty() {
                store.apply(&Edit { description: String::new(), changes })?;
            }
            Ok(())
        })?;
        for id in left {
            feed.state.calendars.insert(id, Known { left: Some(now), ..Known::default() });
        }
        self.keep_feed_state(&feed.account.id, &feed.state)?;
        feed.kept = self.feed_state(&feed.account.id)?.0;
        Ok(())
    }

    /// Keeps `address` as the one of a calendar called `name`: under another name where that is taken,
    /// since two may be called alike. One kept already is left as it is.
    pub(super) fn keep_address(&self, name: &str, address: &str) -> Result<Account> {
        let held: Vec<Account> = self.accounts()?.into_iter().filter(|account| account.service == SERVICE).collect();
        let given = Secret::Address(address.to_owned());
        for account in &held {
            if self.account_secret(&account.id)? == given {
                return Ok(account.clone());
            }
        }
        let numbered = (2..).map(|n| format!("{name} {n}"));
        let free = std::iter::once(name.to_owned()).chain(numbered).find(|name| !held.iter().any(|account| account.name == *name));
        self.add_account(SERVICE, &free.unwrap_or_default(), &given)
    }

    /// Forgets what is known of the calendar account `id`, taken away.
    pub(super) fn forget_feed(&self, id: &str) -> Result<()> {
        Ok(self.store().remove_local_value(&format!("{STATE}{id}"))?)
    }

    /// Says of each calendar `listed` how this device reads it.
    pub(crate) fn say_how_read(&self, listed: &mut Calendars) -> Result<()> {
        let now = ZonedDateTime::now();
        let feeds = self.feeds()?;
        for calendar in &mut listed.calendars {
            let known = feeds.iter().find_map(|feed| {
                let (_, known) = feed.state.calendars.iter().find(|(id, _)| id.to_string() == calendar.id)?;
                Some(how_read(known.read, known.problem.as_ref().or(feed.state.problem.as_ref()), &now))
            });
            calendar.fetched = Some(known.unwrap_or_else(|| "read by another of your devices".to_owned()));
        }
        Ok(())
    }

    /// How what `account` reads was last read, for the list of accounts.
    pub(super) fn feed_line(&self, account: &Account) -> Result<String> {
        let state = self.feed_state(&account.id)?.1;
        let followed: Vec<&Known> = state.calendars.values().filter(|known| known.left.is_none()).collect();
        let read = how_read(followed.iter().filter_map(|known| known.read).min(), state.problem.as_ref().or(followed.iter().find_map(|known| known.problem.as_ref())), &ZonedDateTime::now());
        Ok(if account.service != SERVICE {
            format!("{}, {read}", count_line(followed.len(), "calendar"))
        } else if followed.is_empty() && !state.calendars.is_empty() {
            "followed no more".to_owned()
        } else {
            read
        })
    }
}

/// How a calendar was last read, in words: "read 5 minutes ago", and why not since.
fn how_read(read: Option<Timestamp>, problem: Option<&String>, now: &ZonedDateTime) -> String {
    let ago = |then: Timestamp| {
        let mins = now.timestamp().duration_since(then).as_mins().max(0);
        match mins {
            0 => "just now".to_owned(),
            1..60 => format!("{} ago", count_line(usize::try_from(mins).unwrap_or_default(), "minute")),
            60..1440 => format!("{} ago", count_line(usize::try_from(mins / 60).unwrap_or_default(), "hour")),
            _ => format!("on {}", lumenna_core::time::long_date(then.to_zoned_datetime(now.time_zone().clone()).date())),
        }
    };
    let read = read.map_or_else(|| "not read yet".to_owned(), |read| format!("read {}", ago(read)));
    match problem {
        Some(problem) => format!("{read}, and not since: {}", problem.trim_end_matches('.')),
        None => read,
    }
}

/// What the calendar `bytes` holds, read by the clock of `zone`, and by which it was: the one it says
/// it is kept in where none is given, else this device's.
fn read_as(bytes: &[u8], clock: &Clock, zone: Option<&TzName>) -> Result<(Feed, Option<TzName>)> {
    let refused = |why: lumenna_import::Refusal| LumennaError::new(format!("That calendar cannot be read: {why}"));
    let from = clock.now.date().saturating_sub(Span::new().days(BACK));
    let by = |zone: &TzName| zone.get().ok().map(|zone| Clock { now: clock.now.with_time_zone(zone), ..clock.clone() });
    if let Some(zone) = zone {
        return Ok((read_feed(bytes, &by(zone).unwrap_or_else(|| clock.clone()), from).map_err(refused)?, Some(zone.clone())));
    }
    let feed = read_feed(bytes, clock, from).map_err(refused)?;
    let its = feed.zone.as_ref().map(TzName::new);
    if let Some((zone, its_clock)) = its.and_then(|zone| Some((zone.clone(), by(&zone)?))) {
        return Ok((read_feed(bytes, &its_clock, from).map_err(refused)?, Some(zone)));
    }
    let here = clock.now.time_zone().iana_name().map(TzName::new);
    Ok((feed, here))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use jiff::ToSpan;
    use lumenna_records::device::{DeviceCalendar, DeviceEvent, DevicePerson, DeviceReminder, YearlyDay};
    use lumenna_records::{ActionKind, Answer, Subject};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::super::DeviceData;
    use super::*;

    /// What is answered at a path: a status, headers and a body.
    type Page = (u16, String, String);

    /// A server that publishes calendars, on this device: what it answers each path with (or a question
    /// of another method than GET, "propfind /path", a report's with what it asks for), and what it was
    /// asked.
    #[derive(Clone, Default)]
    struct Publishes {
        pages: Arc<Mutex<BTreeMap<String, Page>>>,
        asked: Arc<Mutex<Vec<String>>>,
        at: String,
    }

    impl Publishes {
        async fn open() -> Self {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let this = Self { at: format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port()), ..Self::default() };
            let serving = this.clone();
            tokio::spawn(async move {
                loop {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let mut read = String::new();
                    let is_whole = |read: &str| {
                        read.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                            let length = head.split_once("content-length: ").map_or(0, |(_, rest)| rest.split("\r\n").next().unwrap().parse().unwrap());
                            body.len() >= length
                        })
                    };
                    while !is_whole(&read) {
                        let mut part = [0; 4096];
                        let count = stream.read(&mut part).await.unwrap();
                        read += &String::from_utf8(part[..count].to_vec()).unwrap().to_lowercase();
                    }
                    let asked = read;
                    let mut words = asked.split(' ');
                    let (method, path) = (words.next().unwrap(), words.next().unwrap());
                    let path = match method {
                        "get" => path.to_owned(),
                        "report" => format!("report {path} {}", if asked.contains("\"vtodo\"") { "vtodo" } else { "vevent" }),
                        method => format!("{method} {path}"),
                    };
                    // Kim signs in with "secret", where it is a server people sign in to.
                    let let_in = method == "get" || asked.contains("authorization: basic a2ltonnly3jlda==");
                    let (mut status, headers, mut body) = serving.pages.lock().unwrap().get(&path).cloned().unwrap_or((404, String::new(), String::new()));
                    if !let_in {
                        (status, body) = (401, String::new());
                    }
                    let tag = headers.split_once("ETag: ").map(|(_, tag)| tag.trim().to_lowercase());
                    if tag.is_some_and(|tag| asked.contains(&format!("if-none-match: {tag}"))) {
                        (status, body) = (304, String::new());
                    }
                    serving.asked.lock().unwrap().push(format!("{path} {status}"));
                    let head = format!("HTTP/1.1 {status} OK\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    stream.write_all([head.as_bytes(), body.as_bytes()].concat().as_slice()).await.unwrap();
                }
            });
            this
        }

        fn has(&self, path: &str, status: u16, headers: &str, body: &str) -> String {
            self.pages.lock().unwrap().insert(path.to_owned(), (status, headers.to_owned(), body.to_owned()));
            format!("{}{path}", self.at)
        }

        fn asked(&self) -> Vec<String> {
            std::mem::take(&mut self.asked.lock().unwrap())
        }
    }

    /// A calendar called `name` with an event tomorrow of each of `titles`.
    fn published(name: &str, titles: &[&str]) -> String {
        let day = ZonedDateTime::now().date().saturating_add(1.day()).strftime("%Y%m%d").to_string();
        let events: String = titles
            .iter()
            .map(|title| format!("BEGIN:VEVENT\r\nUID:{title}@example.com\r\nDTSTAMP:20260101T000000Z\r\nDTSTART:{day}T090000\r\nDTEND:{day}T100000\r\nSUMMARY:{title}\r\nEND:VEVENT\r\n"))
            .collect();
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:test\r\nX-WR-CALNAME:{name}\r\n{events}END:VCALENDAR\r\n")
    }

    fn open_store() -> (tempfile::TempDir, Arc<Lumenna>) {
        let dir = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(dir.path().to_str().unwrap()).unwrap();
        lumenna.keep_accounts_with(|| Some(vec![7; 32]));
        (dir, lumenna)
    }

    fn titles(lumenna: &Lumenna, calendar: &str) -> Vec<String> {
        lumenna.list_calendar(calendar).unwrap().rows.into_iter().map(|row| row.title).collect()
    }

    /// Has it be as long ago as `by` that the calendars of this device's one account were read.
    fn age(lumenna: &Lumenna, by: SignedDuration) {
        let Followed { account, mut state, .. } = lumenna.feeds().unwrap().remove(0);
        state.tried = state.tried.map(|then| then - by);
        for known in state.calendars.values_mut() {
            (known.read, known.left) = (known.read.map(|then| then - by), known.left.map(|then| then - by));
        }
        lumenna.keep_feed_state(&account.id, &state).unwrap();
    }

    #[test]
    fn an_address_is_taken_as_pages_and_people_give_it() {
        let given = |typed: &str| address(typed).map(|url| url.to_string()).map_err(|error| error.message().to_owned());
        assert_eq!(given(" webcal://example.com/a.ics#top ").unwrap(), "https://example.com/a.ics");
        assert_eq!(given("example.com/a.ics").unwrap(), "https://example.com/a.ics");
        assert_eq!(given("http://127.0.0.1:80/a").unwrap(), "http://127.0.0.1/a");
        assert!(given("file:///etc/passwd").unwrap_err().contains("begins with https"));
        assert!(given("my calendar").unwrap_err().contains("is not an address"));
        assert!(given("  ").unwrap_err().contains("needs its address"));
        let public = address("https://example.com/a.ics").unwrap();
        assert_eq!(id_of(&address("https://kim:secret@example.com/a.ics").unwrap()), id_of(&public));
    }

    #[tokio::test]
    async fn a_calendar_added_brings_its_events_in_and_is_read_again_once_its_hour_has_come() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        let at = server.has("/work.ics", 200, "ETag: \"1\"\r\n", &published("Work", &["Standup", "Lunch"]));
        let added = lumenna.add_calendar(&at).await.unwrap();
        assert_eq!(added.announcement, "Added calendar Work, 2 events");
        assert_eq!((added.affected.calendars.len(), titles(&lumenna, "work")), (1, vec!["Lunch".to_owned(), "Standup".to_owned()]));
        assert_eq!(server.asked(), ["/work.ics 200"]);

        // Its address is this device's alone, and nothing that is listed says it.
        let accounts = lumenna.account_list().unwrap();
        assert!(accounts.accounts[0].line.starts_with("Calendar (Work), added") && accounts.accounts[0].line.ends_with("read just now"), "{}", accounts.accounts[0].line);
        assert!(!format!("{accounts:?}").contains("work.ics"));
        assert_eq!(lumenna.add_calendar(&at).await.unwrap().announcement, "You follow Work already");
        assert!(!lumenna.update_calendars().await.unwrap() && server.asked().is_empty(), "it was read just now");

        age(&lumenna, EVERY);
        assert!(!lumenna.update_calendars().await.unwrap());
        assert_eq!(server.asked(), ["/work.ics 304"]);
        server.has("/work.ics", 200, "ETag: \"2\"\r\n", &published("Work", &["Standup"]));
        assert!(!lumenna.update_calendars().await.unwrap() && server.asked().is_empty());
        let updated = lumenna.update_calendar("Work").await.unwrap();
        assert_eq!((updated.announcement.as_str(), titles(&lumenna, "Work")), ("Updated Work, 1 event changed", vec!["Standup".to_owned()]));
        assert_eq!(lumenna.update_calendar("Work").await.unwrap().announcement, "Work is up to date");
    }

    #[tokio::test]
    async fn one_that_cannot_be_read_keeps_what_it_had_says_why_and_is_tried_again_sooner() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        let at = server.has("/a.ics", 200, "", &published("Work", &["Standup"]));
        lumenna.add_calendar(&at).await.unwrap();
        server.has("/a.ics", 500, "", "");
        age(&lumenna, EVERY);
        assert!(!lumenna.update_calendars().await.unwrap());
        let said = lumenna.list_calendars().unwrap().calendars[0].fetched.clone().unwrap();
        assert_eq!(said, "read 1 hour ago, and not since: That calendar could not be reached. Try again when this device is online");
        assert_eq!((titles(&lumenna, "Work").len(), server.asked().len()), (1, 2));
        lumenna.update_calendars().await.unwrap();
        assert!(server.asked().is_empty());
        // A page in its place is no calendar with nothing in it.
        server.has("/a.ics", 200, "", "<!DOCTYPE html><html>Sign in</html>");
        age(&lumenna, AGAIN);
        lumenna.update_calendars().await.unwrap();
        assert!(lumenna.list_calendars().unwrap().calendars[0].fetched.as_ref().unwrap().contains("is a web page"));
        assert_eq!(titles(&lumenna, "Work").len(), 1);
        server.has("/a.ics", 200, "", &published("Work", &["Standup", "Lunch"]));
        age(&lumenna, AGAIN);
        assert!(lumenna.update_calendars().await.unwrap());
        assert_eq!(lumenna.list_calendars().unwrap().calendars[0].fetched.as_deref(), Some("read just now"));
    }

    #[tokio::test]
    async fn an_address_that_sends_on_is_followed_and_one_that_opens_nothing_adds_nothing() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        server.has("/moved.ics", 200, "", &published("Work", &["Standup"]));
        let at = server.has("/old.ics", 302, "Location: /moved.ics\r\n", "");
        lumenna.add_calendar(&at).await.unwrap();
        assert_eq!(server.asked(), ["/old.ics 302", "/moved.ics 200"]);
        let private = server.has("/private.ics", 403, "", "");
        let round = server.has("/round.ics", 302, "Location: /round.ics\r\n", "");
        for (at, why) in [(private, "private"), (round, "did not answer with a calendar"), (format!("{}/none", server.at), "no calendar at that address")] {
            let refused = lumenna.add_calendar(&at).await.unwrap_err();
            assert!(refused.message().contains(why) && !refused.message().contains("127.0.0.1"), "{}", refused.message());
        }
        assert_eq!((lumenna.list_calendars().unwrap().calendars.len(), lumenna.accounts().unwrap().len()), (1, 1));
    }

    #[tokio::test]
    async fn two_calendars_called_alike_keep_an_address_each() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        for (path, title) in [("/a.ics", "Mine"), ("/b.ics", "Theirs")] {
            let at = server.has(path, 200, "", &published("Calendar", &[title]));
            lumenna.add_calendar(&at).await.unwrap();
        }
        let names: Vec<String> = lumenna.accounts().unwrap().into_iter().map(|account| account.name).collect();
        assert_eq!(names, ["Calendar", "Calendar 2"]);
        // Handed to this device once more, neither is put in the other's place.
        let account = lumenna.keep_address("Calendar", &format!("{}/b.ics", server.at)).unwrap();
        assert_eq!((account.name.as_str(), lumenna.accounts().unwrap().len()), ("Calendar 2", 2));
    }

    #[tokio::test]
    async fn a_calendar_removed_takes_its_events_and_undone_has_them_back_with_no_address_asked() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        let at = server.has("/a.ics", 200, "", &published("Work", &["Standup"]));
        lumenna.add_calendar(&at).await.unwrap();
        let remove = || {
            let action = lumenna.actions_of(Subject::Calendar, "Work").unwrap().into_iter().find(|action| action.kind == ActionKind::Delete).unwrap();
            lumenna.act(action, Answer::Yes).unwrap()
        };
        let blocks = || lumenna.with(|store| Ok(repaired(store).series.values().filter(|series| series.deleted_at.is_none()).count())).unwrap();
        remove();
        assert_eq!((blocks(), lumenna.list_calendars().unwrap().calendars.len()), (0, 0));
        lumenna.update_calendars().await.unwrap();
        lumenna.undo().unwrap();
        assert_eq!(blocks(), 1);
        server.asked();
        lumenna.update_calendars().await.unwrap();
        assert_eq!(server.asked(), ["/a.ics 200"], "followed again, it is read at once");

        // Followed no more for a day, this device lets go of its address.
        remove();
        lumenna.update_calendars().await.unwrap();
        assert_eq!(lumenna.accounts().unwrap().len(), 1);
        // A clock put back is no day gone by.
        age(&lumenna, -KEPT);
        lumenna.update_calendars().await.unwrap();
        assert_eq!(lumenna.accounts().unwrap().len(), 1);
        age(&lumenna, KEPT);
        lumenna.update_calendars().await.unwrap();
        assert!(lumenna.accounts().unwrap().is_empty() && lumenna.store().local_values(STATE).unwrap().is_empty());
    }

    #[tokio::test]
    async fn undoing_a_calendars_adding_leaves_none_of_its_events() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        let at = server.has("/a.ics", 200, "", &published("Work", &["Standup"]));
        lumenna.add_calendar(&at).await.unwrap();
        lumenna.undo().unwrap();
        let left = || lumenna.with(|store| Ok(store.snapshot().0.series.values().filter(|series| series.deleted_at.is_none()).count())).unwrap();
        assert!(lumenna.list_blocks().unwrap().rows.is_empty() && lumenna.list_calendars().unwrap().calendars.is_empty());
        lumenna.update_calendars().await.unwrap();
        age(&lumenna, KEPT);
        lumenna.update_calendars().await.unwrap();
        assert_eq!(left(), 0);
    }

    fn calendar_of(parts: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:School\r\n{parts}END:VCALENDAR\r\n")
    }

    #[tokio::test]
    async fn undoing_a_calendars_adding_takes_its_tasks_and_projects_too_and_adding_it_again_has_all_of_them_back() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        let day = ZonedDateTime::now().date().saturating_add(1.day()).strftime("%Y%m%d").to_string();
        let assignment = format!("BEGIN:VEVENT\r\nUID:event-assignment-7\r\nDTSTART;VALUE=DATE:{day}\r\nSUMMARY:Essay [HIST 101]\r\nEND:VEVENT\r\n");
        let to_do = "BEGIN:VTODO\r\nUID:milk\r\nSUMMARY:Buy milk\r\nEND:VTODO\r\n";
        let at = server.has("/a.ics", 200, "", &calendar_of(&(assignment + to_do)));
        let here = || {
            lumenna
                .with(|store| {
                    let snapshot = repaired(store);
                    let tasks = snapshot.tasks.values().filter(|task| !task.is_deleted());
                    let tasks: Vec<String> = tasks.map(|task| format!("{} in {}", task.title, snapshot.projects[&task.project_id].name)).collect();
                    Ok((tasks, snapshot.projects.values().filter(|project| project.deleted_at.is_none()).count()))
                })
                .unwrap()
        };
        let all = (vec!["Buy milk in Inbox".to_owned(), "Essay in HIST 101".to_owned()], 2);
        let sorted = |(mut tasks, projects): (Vec<String>, usize)| {
            tasks.sort();
            (tasks, projects)
        };
        lumenna.add_calendar(&at).await.unwrap();
        assert_eq!(sorted(here()), all);
        lumenna.undo().unwrap();
        assert_eq!(here(), (Vec::new(), 1));
        lumenna.redo().unwrap();
        assert_eq!(sorted(here()), all);
        lumenna.undo().unwrap();
        lumenna.add_calendar(&at).await.unwrap();
        assert_eq!((sorted(here()), lumenna.list_calendars().unwrap().calendars.len()), (all, 1));

        // A project the person put in the trash themselves is not another calendar's to bring back.
        lumenna.delete_project("HIST 101", false).unwrap();
        let body = server.pages.lock().unwrap()["/a.ics"].2.clone();
        lumenna.add_calendar(&server.has("/b.ics", 200, "", &body)).await.unwrap();
        assert_eq!(here().1, 1);
    }

    #[tokio::test]
    async fn an_event_too_far_off_when_first_read_comes_in_once_near_though_the_server_says_nothing_changed() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        let at = server.has("/a.ics", 200, "ETag: \"1\"\r\n", &published("Work", &["Standup"]));
        lumenna.add_calendar(&at).await.unwrap();
        // As yesterday left it, the event not yet near.
        lumenna.with(|store| {
            let snapshot = store.snapshot().0;
            let sources: Vec<_> = snapshot.calendars.values().map(source).collect();
            let changes = emptied(&snapshot, &sources, lumenna_core::time::now());
            Ok(store.apply(&Edit { description: String::new(), changes })?)
        })
        .unwrap();
        let Followed { account, mut state, .. } = lumenna.feeds().unwrap().remove(0);
        for known in state.calendars.values_mut() {
            known.taken = known.taken.map(|day| day.yesterday().unwrap());
        }
        lumenna.keep_feed_state(&account.id, &state).unwrap();
        age(&lumenna, EVERY);
        assert!(lumenna.update_calendars().await.unwrap());
        assert_eq!(titles(&lumenna, "Work"), ["Standup"]);
    }

    #[tokio::test]
    async fn a_meeting_ended_early_and_a_repeating_task_done_here_stay_so_until_the_calendar_says_something_new() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        let now = ZonedDateTime::now();
        let begun = now.saturating_sub(10.minutes()).strftime("%Y%m%dT%H%M%S").to_string();
        let today = now.date().strftime("%Y%m%d").to_string();
        let page = |mins: u32, every: &str, more: &str| {
            let meeting = format!("BEGIN:VEVENT\r\nUID:m\r\nSUMMARY:Standup\r\nDTSTART:{begun}\r\nDURATION:PT{mins}M\r\nEND:VEVENT\r\n");
            let task = format!("BEGIN:VTODO\r\nUID:t\r\nSUMMARY:Water plants\r\nDTSTART;VALUE=DATE:{today}\r\nDUE;VALUE=DATE:{today}\r\nRRULE:FREQ={every}\r\nEND:VTODO\r\n");
            calendar_of(&(meeting + &task + more))
        };
        let another = "BEGIN:VTODO\r\nUID:milk\r\nSUMMARY:Buy milk\r\nEND:VTODO\r\n";
        let at = server.has("/a.ics", 200, "", &page(60, "DAILY", ""));
        lumenna.add_calendar(&at).await.unwrap();
        let stands = || {
            lumenna
                .with(|store| {
                    let snapshot = repaired(store);
                    let series = snapshot.series.values().next().unwrap();
                    let task = snapshot.tasks.values().find(|task| task.title == "Water plants").unwrap();
                    Ok((series.id.to_string(), series.duration_mins, task.id.to_string(), task.due.as_ref().unwrap().date))
                })
                .unwrap()
        };
        let (block, _, task, due) = stands();
        lumenna.end_block_now(&block).unwrap();
        lumenna.complete_task(&task).unwrap();
        let after = stands();
        assert!((10..=11).contains(&after.1) && after.3 > due, "{after:?}");
        // The rest is the calendar's still, how the task repeats too.
        for (due, repeat) in [(None, "every week"), (None, "none"), (Some("none".to_owned()), "none")] {
            let edit = lumenna_records::types::TaskEdit { due, repeat: Some(repeat.to_owned()), ..Default::default() };
            let why = lumenna.edit_task(&task, edit).unwrap_err();
            assert!(why.message().contains("comes from"), "{}", why.message());
        }
        assert!(lumenna.edit_task(&task, lumenna_records::types::TaskEdit { title: Some("Water the plants".to_owned()), ..Default::default() }).unwrap_err().message().contains("comes from"));

        server.has("/a.ics", 200, "", &page(60, "DAILY", another));
        lumenna.update_calendar("School").await.unwrap();
        assert_eq!(stands(), after);
        server.has("/a.ics", 200, "", &page(45, "WEEKLY", another));
        lumenna.update_calendar("School").await.unwrap();
        assert_eq!((stands().1, stands().3), (45, due));
    }

    #[tokio::test]
    async fn a_task_done_in_its_calendar_alone_is_news() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        let to_do = |more: &str| calendar_of(&format!("BEGIN:VTODO\r\nUID:milk\r\nSUMMARY:Buy milk\r\n{more}END:VTODO\r\n"));
        let at = server.has("/a.ics", 200, "", &to_do(""));
        lumenna.add_calendar(&at).await.unwrap();
        server.has("/a.ics", 200, "", &to_do("STATUS:COMPLETED\r\n"));
        age(&lumenna, EVERY);
        assert!(lumenna.update_calendars().await.unwrap(), "what draws has to be told");
        assert!(!lumenna.update_calendars().await.unwrap());
    }

    #[tokio::test]
    async fn a_calendar_another_process_is_reading_is_not_read_beside_it() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        let at = server.has("/a.ics", 200, "", &published("Work", &["Standup"]));
        lumenna.add_calendar(&at).await.unwrap();
        server.asked();
        let Followed { account, mut state, .. } = lumenna.feeds().unwrap().remove(0);
        state.reading = Some(lumenna_core::time::now());
        lumenna.keep_feed_state(&account.id, &state).unwrap();
        assert_eq!(lumenna.update_calendar("Work").await.unwrap().announcement, "Work is being read already");
        assert!(server.asked().is_empty());
    }

    #[tokio::test]
    async fn a_calendar_cut_short_on_its_way_takes_nothing_away() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        let whole = published("Work", &["Standup", "Lunch"]);
        let at = server.has("/a.ics", 200, "", &whole);
        lumenna.add_calendar(&at).await.unwrap();
        let first = &whole[..whole.rfind("BEGIN:VEVENT").unwrap()];
        for part in [first.to_owned(), format!("{first}END:VCAL"), format!("{first}BEGIN:VEVENT\r\nSUMMARY:END:VCALENDAR")] {
            server.has("/a.ics", 200, "", &part);
            let refused = lumenna.update_calendar("Work").await.unwrap_err();
            assert!(refused.message().contains("only part of it came"), "{}", refused.message());
            assert_eq!(titles(&lumenna, "Work").len(), 2);
        }
        server.has("/a.ics", 200, "", &published("Work", &[]));
        lumenna.update_calendar("Work").await.unwrap();
        assert!(titles(&lumenna, "Work").is_empty());
    }

    #[tokio::test]
    async fn a_device_without_the_address_says_who_reads_the_calendar() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        let at = server.has("/a.ics", 200, "", &published("Work", &["Standup"]));
        lumenna.add_calendar(&at).await.unwrap();
        let account = lumenna.accounts().unwrap().remove(0);
        lumenna.take_away_account(&account.id).unwrap();
        assert_eq!(lumenna.list_calendars().unwrap().calendars[0].fetched.as_deref(), Some("read by another of your devices"));
        assert!(lumenna.update_calendar("Work").await.unwrap_err().message().contains("Use on Another Device"));
        // Typed here, its address is this device's to read by again, and the calendar is the same one.
        lumenna.add_calendar(&at).await.unwrap();
        assert_eq!((lumenna.list_calendars().unwrap().calendars.len(), lumenna.accounts().unwrap().len()), (1, 1));
    }

    #[tokio::test]
    async fn calendars_are_hidden_named_coloured_and_shown_by_the_set() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        for name in ["Work", "Family"] {
            let at = server.has(&format!("/{name}").to_lowercase(), 200, "", &published(name, &[&format!("{name} event")]));
            lumenna.add_calendar(&at).await.unwrap();
        }
        let tomorrow = || {
            let day = lumenna.plan(Some("tomorrow".to_owned())).unwrap();
            day.blocks.into_iter().map(|block| block.title).collect::<Vec<_>>()
        };
        assert_eq!(tomorrow().len(), 2);
        lumenna.put_calendar_in_sets("Work", "Office, Travel").unwrap();
        assert!(lumenna.show_calendars(Some("Home")).unwrap_err().message().contains("Office and Travel"));
        lumenna.show_calendars(Some("office")).unwrap();
        assert_eq!(tomorrow(), ["Work event"]);
        lumenna.show_calendars(None).unwrap();
        lumenna.hide_calendar("Work", true).unwrap();
        assert_eq!(tomorrow(), ["Family event"]);
        assert!(!lumenna.hide_calendar("Work", true).unwrap().changed);
        assert_eq!(titles(&lumenna, "Work"), Vec::<String>::new());
        // Hidden, it is still read.
        server.has("/work", 200, "", &published("Work", &["Work event", "Review"]));
        lumenna.update_calendar("Work").await.unwrap();
        lumenna.hide_calendar("Work", false).unwrap();
        assert_eq!(tomorrow().len(), 3);
        lumenna.rename_calendar("Work", "Office").unwrap();
        lumenna.recolour_calendar("Office", Some("Teal".to_owned())).unwrap();
        assert!(lumenna.recolour_calendar("Office", Some("mud".to_owned())).is_err() && lumenna.rename_calendar("Office", " ").is_err());
        let listed = lumenna.list_calendars().unwrap();
        assert_eq!((listed.calendars[1].name.as_str(), listed.calendars[1].colour.as_deref()), ("Office", Some("teal")));
    }

    /// A calendar of a CalDAV server: where it is, its name, and its tag.
    type Kept<'a> = (&'a str, &'a str, &'a str);

    impl Publishes {
        /// Has it be a CalDAV server with `calendars`, as iCloud has one: the person is where it says, and
        /// their calendars somewhere else again.
        fn keeps(&self, calendars: &[Kept<'_>]) {
            let said = |href: &str, props: &str| format!("<response><href>{href}</href><propstat><prop>{props}</prop><status>HTTP/1.1 200 OK</status></propstat></response>");
            let all = |said: &str| format!("<?xml version=\"1.0\"?><multistatus xmlns=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\">{said}</multistatus>");
            self.has("propfind /.well-known/caldav", 301, "Location: /dav/\r\n", "");
            self.has("propfind /dav/", 207, "", &all(&said("/dav/", "<current-user-principal><href>/people/kim/</href></current-user-principal>")));
            self.has("propfind /people/kim/", 207, "", &all(&said("/people/kim/", &format!("<C:calendar-home-set><href>{}/home/</href></C:calendar-home-set>", self.at))));
            let mut listed = said("/home/", "<resourcetype><collection/></resourcetype>");
            listed += &said("/home/inbox/", "<resourcetype><collection/><C:schedule-inbox/></resourcetype>");
            listed += &said("/home/people/", "<resourcetype><collection/><C:calendar/></resourcetype><C:supported-calendar-component-set><C:comp name=\"VJOURNAL\"/></C:supported-calendar-component-set>");
            for (at, name, tag) in calendars {
                listed += &said(at, &format!(
                    "<resourcetype><collection/><C:calendar/></resourcetype><displayname>{name}</displayname><getctag>{tag}</getctag><calendar-color>#FF2968FF</calendar-color><C:supported-calendar-component-set><C:comp name=\"VEVENT\"/></C:supported-calendar-component-set>"
                ));
            }
            self.has("propfind /home/", 207, "", &all(&listed));
        }

        /// What the calendar `at` holds: an event tomorrow of each of `titles`.
        fn holds(&self, at: &str, titles: &[&str]) {
            let one = |title: &&str| format!("<response><href>{at}{title}.ics</href><propstat><prop><c:calendar-data xmlns:c=\"urn:ietf:params:xml:ns:caldav\">{}</c:calendar-data></prop><status>HTTP/1.1 200 OK</status></propstat></response>", published("", &[title]).replace('\r', "&#13;"));
            let all: String = titles.iter().map(one).collect();
            self.has(&format!("report {at} vevent"), 207, "", &format!("<multistatus xmlns=\"DAV:\">{all}</multistatus>"));
            self.has(&format!("report {at} vtodo"), 207, "", "<multistatus xmlns=\"DAV:\"/>");
        }

        fn signing(&self, password: &str) -> CalendarSignIn {
            CalendarSignIn { server: Some(self.at.clone()), user: Some("kim".to_owned()), password: Some(password.to_owned()), ..CalendarSignIn::to("caldav").unwrap() }
        }
    }

    fn calendars(lumenna: &Lumenna) -> Vec<String> {
        lumenna.list_calendars().unwrap().calendars.into_iter().map(|calendar| calendar.name).collect()
    }

    #[tokio::test]
    async fn signing_in_follows_every_calendar_there_is_and_undone_none_of_them() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        server.keeps(&[("/home/work/", "Work", "1"), ("/home/own/", "Home &amp; family", "1")]);
        server.holds("/home/work/", &["Standup", "Dinner"]);
        server.holds("/home/own/", &["Dinner"]);
        let refused = lumenna.sign_in_calendars(server.signing("wrong"), None).await.unwrap_err();
        assert!(refused.message().contains("did not take that name and password") && !refused.message().contains("wrong"), "{}", refused.message());
        assert!(calendars(&lumenna).is_empty() && lumenna.accounts().unwrap().is_empty());

        let added = lumenna.sign_in_calendars(server.signing("secret"), None).await.unwrap();
        // A meeting in both is one.
        assert_eq!((added.announcement.as_str(), added.notices.len()), ("Added calendars Work and Home & family, 2 events", 0));
        assert_eq!(calendars(&lumenna), ["Home & family", "Work"]);
        assert_eq!((titles(&lumenna, "Work"), titles(&lumenna, "Home & family")), (vec!["Dinner".to_owned(), "Standup".to_owned()], vec!["Dinner".to_owned()]));
        let accounts = lumenna.account_list().unwrap().accounts;
        assert!(accounts[0].line.starts_with("CalDAV (kim at 127.0.0.1), added") && accounts[0].line.ends_with("2 calendars, read just now"), "{}", accounts[0].line);
        lumenna
            .with(|store| {
                let snapshot = repaired(store);
                assert!(snapshot.calendars.values().all(|calendar| calendar.color.as_deref() == Some("pink")));
                Ok(())
            })
            .unwrap();

        let blocks = || lumenna.with(|store| Ok(store.snapshot().0.series.values().filter(|series| series.deleted_at.is_none()).count())).unwrap();
        lumenna.undo().unwrap();
        assert_eq!((calendars(&lumenna).len(), blocks()), (0, 0));
        // Nor is the server asked any more, or what is made there would be followed.
        server.asked();
        lumenna.update_calendars().await.unwrap();
        age(&lumenna, EVERY);
        lumenna.update_calendars().await.unwrap();
        assert!(server.asked().is_empty());
        lumenna.redo().unwrap();
        assert_eq!((calendars(&lumenna).len(), blocks()), (2, 2));
        // Signed in to again, it is the same account, and its password the new one.
        lumenna.sign_in_calendars(server.signing("secret"), None).await.unwrap();
        assert_eq!((lumenna.accounts().unwrap().len(), calendars(&lumenna).len()), (1, 2));
        lumenna.undo().unwrap();
        lumenna.update_calendars().await.unwrap();
        age(&lumenna, KEPT);
        lumenna.update_calendars().await.unwrap();
        assert!(lumenna.accounts().unwrap().is_empty());
    }

    /// What the device's own apps hold, as a test has it: none where the person said no.
    #[derive(Clone, Default)]
    struct Holds {
        calendars: Arc<Mutex<Option<Vec<DeviceCalendar>>>>,
        people: Option<Vec<DevicePerson>>,
        reminders: Vec<DeviceReminder>,
        asked: Arc<Mutex<Vec<bool>>>,
        /// Told as the calendars are being read.
        reading: Option<std::sync::Weak<Lumenna>>,
    }

    impl DeviceData for Holds {
        fn calendars(&self, _: Timestamp, _: Timestamp, may_ask: bool) -> Option<Vec<DeviceCalendar>> {
            self.asked.lock().unwrap().push(may_ask);
            if let Some(lumenna) = self.reading.as_ref().and_then(std::sync::Weak::upgrade) {
                lumenna.device_changed().unwrap();
            }
            self.calendars.lock().unwrap().clone()
        }

        fn people(&self, _: bool) -> Option<Vec<DevicePerson>> {
            self.people.clone()
        }

        fn reminders(&self, _: bool) -> Option<Vec<DeviceReminder>> {
            Some(self.reminders.clone())
        }
    }

    fn on_device(id: &str, name: &str, account: &str, titles: &[&str]) -> DeviceCalendar {
        let starts = (ZonedDateTime::now().timestamp() + SignedDuration::from_hours(48)).as_millisecond();
        let event = |title: &&str| DeviceEvent { uid: format!("{title}@device"), title: (*title).to_owned(), starts, ends: starts + 3_600_000, ..DeviceEvent::default() };
        DeviceCalendar { id: id.to_owned(), name: name.to_owned(), account: account.to_owned(), events: titles.iter().map(event).collect(), ..DeviceCalendar::default() }
    }

    /// Does what `title` offers beside the calendars or the accounts.
    async fn choose(lumenna: &Lumenna, title: &str) -> Result<Change> {
        let all = lumenna_records::device::follow().into_iter().chain([lumenna_records::device::import_reminders()]);
        lumenna.act_online(all.into_iter().find(|action| action.title == title).unwrap(), Answer::Yes).await
    }

    #[tokio::test]
    async fn the_calendars_a_device_has_are_followed_and_read_again_with_nobody_asked() {
        let (dir, lumenna) = open_store();
        let add = "Add Calendars on This Device";
        assert!(choose(&lumenna, add).await.unwrap_err().message().contains("does not read this device's calendars"));
        let holds = Holds::default();
        lumenna.read_device_with(holds.clone());
        let refused = choose(&lumenna, add).await.unwrap_err();
        assert!(refused.message().contains("not allowed to read your calendars"), "{}", refused.message());
        assert!(lumenna.accounts().unwrap().is_empty());

        *holds.calendars.lock().unwrap() = Some(vec![on_device("1", "Work", "Google", &["Standup", "Dinner"]), on_device("2", "Home", "iCloud", &["Dinner"]), on_device("3", "Home", "Google", &[])]);
        let added = choose(&lumenna, add).await.unwrap();
        assert_eq!((added.announcement.as_str(), added.notices.len()), ("Added calendars Work, Home (iCloud), and Home (Google), 2 events", 0));
        let accounts = lumenna.account_list().unwrap().accounts;
        assert!(accounts[0].line.starts_with("Calendars on This Device, added"), "{}", accounts[0].line);
        assert_eq!(accounts[0].actions.iter().map(|action| action.kind).collect::<Vec<_>>(), [ActionKind::Delete], "there is nothing to hand over");

        // The device says they changed: read a minute on, not an hour, and by the app alone.
        lumenna.device_changed().unwrap();
        assert!(!lumenna.update_calendars().await.unwrap() && holds.asked.lock().unwrap().len() == 2);
        age(&lumenna, SETTLED);
        let daemon = Lumenna::open(dir.path().to_str().unwrap()).unwrap();
        assert!(!daemon.update_calendars().await.unwrap());
        assert!(!lumenna.update_calendars().await.unwrap());
        assert_eq!(*holds.asked.lock().unwrap(), [true, true, false]);
        age(&lumenna, SETTLED);
        lumenna.update_calendars().await.unwrap();
        assert_eq!(holds.asked.lock().unwrap().len(), 3, "nothing changed since");

        // Read again later, with nobody there to ask; and once the person takes it back, what was read
        // stays.
        *holds.calendars.lock().unwrap() = Some(vec![on_device("1", "Work", "Google", &["Lunch"]), on_device("2", "Home", "iCloud", &["Dinner"]), on_device("3", "Home", "Google", &[])]);
        age(&lumenna, EVERY);
        assert!(lumenna.update_calendars().await.unwrap());
        assert_eq!(titles(&lumenna, "Work"), ["Lunch"]);
        assert_eq!(holds.asked.lock().unwrap()[2..], [false, false]);
        *holds.calendars.lock().unwrap() = None;
        age(&lumenna, EVERY);
        assert!(!lumenna.update_calendars().await.unwrap());
        let said = lumenna.list_calendars().unwrap().calendars.into_iter().find(|calendar| calendar.name == "Work").unwrap().fetched.unwrap();
        assert!(said.contains("not since: Lumenna is not allowed to read your calendars"), "{said}");
        assert_eq!(titles(&lumenna, "Work"), ["Lunch"]);
    }

    #[tokio::test]
    async fn what_changes_on_the_device_as_it_is_read_is_read_again() {
        let (_dir, lumenna) = open_store();
        let calendars = Arc::new(Mutex::new(Some(vec![on_device("1", "Work", "", &["Standup"])])));
        let asked = Arc::default();
        lumenna.read_device_with(Holds { calendars: Arc::clone(&calendars), asked: Arc::clone(&asked), ..Holds::default() });
        choose(&lumenna, "Add Calendars on This Device").await.unwrap();
        lumenna.read_device_with(Holds { calendars, asked: Arc::clone(&asked), reading: Some(Arc::downgrade(&lumenna)), ..Holds::default() });
        age(&lumenna, EVERY);
        lumenna.update_calendars().await.unwrap();
        age(&lumenna, SETTLED);
        lumenna.update_calendars().await.unwrap();
        assert_eq!(asked.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn birthdays_are_a_calendar_and_reminders_tasks_imported_once() {
        let (_dir, lumenna) = open_store();
        let kim = DevicePerson { name: "Kim".to_owned(), birthday: Some(YearlyDay { year: None, month: 5, day: 12 }), anniversary: None };
        let milk = DeviceReminder { id: "1".to_owned(), list_id: "a".to_owned(), list: "Shopping".to_owned(), title: "Buy milk".to_owned(), ..DeviceReminder::default() };
        lumenna.read_device_with(Holds { people: Some(vec![kim]), reminders: vec![milk], ..Holds::default() });
        assert_eq!(choose(&lumenna, "Add Birthdays from Contacts").await.unwrap().announcement, "Added calendar Birthdays, 1 event");
        assert_eq!(titles(&lumenna, "Birthdays"), ["Kim\u{2019}s birthday"]);

        let done = choose(&lumenna, "Import from Reminders").await.unwrap();
        assert!(done.changed && done.announcement.contains("1 task"), "{done:?}");
        assert!(!choose(&lumenna, "Import from Reminders").await.unwrap().changed);
        assert_eq!(lumenna.accounts().unwrap().len(), 1, "an import keeps nothing to sign in with");
    }

    #[tokio::test]
    async fn an_account_is_read_again_each_hour_for_what_changed_and_what_was_made_there_since() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        server.keeps(&[("/home/work/", "Work", "1"), ("/home/own/", "Home", "1")]);
        server.holds("/home/work/", &["Standup"]);
        server.holds("/home/own/", &["Dinner"]);
        lumenna.sign_in_calendars(server.signing("secret"), None).await.unwrap();
        server.asked();
        assert!(!lumenna.update_calendars().await.unwrap() && server.asked().is_empty());
        age(&lumenna, EVERY);
        assert!(!lumenna.update_calendars().await.unwrap());
        assert_eq!(server.asked(), ["propfind /home/ 207"], "their tags say nothing changed");

        // One of three changed, one is new, and one the person removed stays removed.
        let remove = lumenna.actions_of(Subject::Calendar, "Home").unwrap().into_iter().find(|action| action.kind == ActionKind::Delete).unwrap();
        lumenna.act(remove, Answer::Yes).unwrap();
        server.keeps(&[("/home/work/", "Work", "2"), ("/home/own/", "Home", "2"), ("/home/club/", "Club", "1")]);
        server.holds("/home/work/", &["Standup", "Lunch"]);
        server.holds("/home/club/", &["Chess"]);
        age(&lumenna, EVERY);
        assert!(lumenna.update_calendars().await.unwrap());
        assert_eq!((calendars(&lumenna), titles(&lumenna, "Work").len(), titles(&lumenna, "Club").len()), (vec!["Club".to_owned(), "Work".to_owned()], 2, 1));
        assert!(!server.asked().iter().any(|asked| asked.contains("/home/own/")));
        // Nor is it asked for again once nothing here says it was ever followed.
        lumenna.erase_everything_deleted().unwrap();
        age(&lumenna, EVERY);
        lumenna.update_calendars().await.unwrap();
        assert_eq!(calendars(&lumenna), ["Club", "Work"]);
        assert!(!server.asked().iter().any(|asked| asked.contains("/home/own/")));

        // One that cannot be read holds up none of the others, and one no longer there stays, saying so.
        server.keeps(&[("/home/work/", "Work", "3")]);
        server.has("report /home/work/ vevent", 500, "", "");
        age(&lumenna, EVERY);
        assert!(!lumenna.update_calendars().await.unwrap());
        let said: Vec<String> = lumenna.list_calendars().unwrap().calendars.into_iter().map(|calendar| calendar.fetched.unwrap()).collect();
        assert!(said[0].ends_with("not since: it is no longer there") && said[1].contains("could not be reached"), "{said:?}");
        assert_eq!((titles(&lumenna, "Work").len(), titles(&lumenna, "Club").len()), (2, 1));
        // Tried again sooner, it is asked though its tag is the one it had then.
        server.holds("/home/work/", &["Standup"]);
        age(&lumenna, AGAIN);
        assert!(lumenna.update_calendars().await.unwrap());
        assert_eq!(titles(&lumenna, "Work"), ["Standup"]);
    }

    #[tokio::test]
    async fn an_account_another_device_found_a_calendar_of_is_kept_though_all_known_here_are_removed() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        server.keeps(&[("/home/work/", "Work", "1"), ("/home/club/", "Club", "1")]);
        server.holds("/home/work/", &["Standup"]);
        server.holds("/home/club/", &["Chess"]);
        lumenna.sign_in_calendars(server.signing("secret"), None).await.unwrap();
        // As if Club were found by another device, and came here as the two synced.
        let Followed { account, mut state, .. } = lumenna.feeds().unwrap().remove(0);
        let club = lumenna.with(|store| Ok(store.snapshot().0.calendars.values().find(|calendar| calendar.name == "Club").unwrap().id)).unwrap();
        state.calendars.remove(&club);
        lumenna.keep_feed_state(&account.id, &state).unwrap();
        let remove = |name: &str| lumenna.actions_of(Subject::Calendar, name).unwrap().into_iter().find(|action| action.kind == ActionKind::Delete).unwrap();
        lumenna.act(remove("Work"), Answer::Yes).unwrap();
        lumenna.update_calendars().await.unwrap();
        age(&lumenna, KEPT);
        // Its server not answering says nothing of whose Club is.
        server.has("propfind /home/", 500, "", "");
        for _ in 0..2 {
            lumenna.update_calendars().await.unwrap();
            assert_eq!(lumenna.accounts().unwrap().len(), 1);
        }
        server.keeps(&[("/home/work/", "Work", "1"), ("/home/club/", "Club", "2")]);
        age(&lumenna, AGAIN);
        server.holds("/home/club/", &["Chess", "Go"]);
        assert!(lumenna.update_calendars().await.unwrap());
        assert_eq!((lumenna.accounts().unwrap().len(), titles(&lumenna, "Club").len()), (1, 2));
        lumenna.act(remove("Club"), Answer::Yes).unwrap();
        lumenna.update_calendars().await.unwrap();
        age(&lumenna, KEPT);
        lumenna.update_calendars().await.unwrap();
        assert!(lumenna.accounts().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_server_that_answers_in_part_or_not_as_one_changes_nothing() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        let refused = lumenna.sign_in_calendars(server.signing("secret"), None).await.unwrap_err();
        assert!(refused.message().contains("keeps no calendars at that address"), "{}", refused.message());
        server.keeps(&[("/home/work/", "Work", "1")]);
        server.holds("/home/work/", &["Standup", "Lunch"]);
        lumenna.sign_in_calendars(server.signing("secret"), None).await.unwrap();
        server.keeps(&[("/home/work/", "Work", "2")]);
        let (_, _, whole) = server.pages.lock().unwrap()["report /home/work/ vevent"].clone();
        let half = whole.replacen("200 OK", "500 Oops", 1);
        let missing = whole.replacen("200 OK", "404 Not Found", 1);
        for body in [half.as_str(), missing.as_str(), &whole[..whole.len() - 40], "<html>Sign in</html>"] {
            server.has("report /home/work/ vevent", 207, "", body);
            age(&lumenna, EVERY);
            assert!(!lumenna.update_calendars().await.unwrap());
            assert_eq!(titles(&lumenna, "Work").len(), 2);
            assert!(lumenna.list_calendars().unwrap().calendars[0].fetched.as_ref().unwrap().contains("not since"));
        }
    }

    #[tokio::test]
    async fn a_list_of_things_to_do_is_asked_for_those_alone_and_kept_whole_where_it_is_not_answered() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        server.keeps(&[("/home/list/", "List", "1")]);
        let listed = |tag: &str| {
            let mut pages = server.pages.lock().unwrap();
            let home = &mut pages.get_mut("propfind /home/").unwrap().2;
            *home = home.replace("\"VEVENT\"", "\"VTODO\"").replace("<getctag>1<", &format!("<getctag>{tag}<"));
        };
        listed("1");
        let milk = calendar_of("BEGIN:VTODO\r\nUID:milk\r\nSUMMARY:Buy milk\r\nEND:VTODO\r\n");
        server.has("report /home/list/ vtodo", 207, "", &format!("<multistatus><response><href>/home/list/a.ics</href><propstat><prop><calendar-data>{milk}</calendar-data></prop><status>HTTP/1.1 200 OK</status></propstat></response></multistatus>"));
        let added = lumenna.sign_in_calendars(server.signing("secret"), None).await.unwrap();
        assert_eq!((added.announcement.as_str(), added.notices.len()), ("Added calendar List, 1 task", 0));
        assert!(!server.asked().iter().any(|asked| asked.contains("vevent")));
        server.has("report /home/list/ vtodo", 403, "", "");
        listed("2");
        age(&lumenna, EVERY);
        assert!(!lumenna.update_calendars().await.unwrap());
        assert_eq!(titles(&lumenna, "List"), ["Buy milk"]);
    }

    #[tokio::test]
    async fn a_calendar_a_server_says_is_somewhere_a_password_could_be_read_is_never_asked() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        server.keeps(&[("http://calendars.example.com/work/", "Work", "1")]);
        let added = lumenna.sign_in_calendars(server.signing("secret"), None).await.unwrap();
        assert!(added.notices[0].contains("a password could be read on the way"), "{:?}", added.notices);
    }

    #[tokio::test]
    async fn a_password_that_went_sealed_goes_in_the_open_at_no_later_reading_and_a_place_refused_is_not_kept() {
        let (_dir, lumenna) = open_store();
        let server = Publishes::open().await;
        server.keeps(&[("/home/work/", "Work", "1")]);
        server.holds("/home/work/", &["Standup"]);
        lumenna.sign_in_calendars(server.signing("secret"), None).await.unwrap();
        let state = || lumenna.feeds().unwrap().remove(0).state;
        assert!(!state().sealed);
        // Its calendars are said to be elsewhere, where it may not go: asked for afresh each time.
        let before = state().home;
        server.has("propfind /home/", 404, "", "");
        let who = server.pages.lock().unwrap().iter().find(|(path, _)| path.starts_with("propfind") && !path.contains("/home/")).map(|(path, page)| (path.clone(), page.clone())).unwrap();
        server.has(&who.0, 207, "", &who.1.2.replace("/home/", "http://calendars.example.com/home/"));
        age(&lumenna, EVERY);
        assert!(!lumenna.update_calendars().await.unwrap());
        assert_eq!(state().home, before);
        // As if it had been sent on to https the last time.
        let Followed { account, mut state, .. } = lumenna.feeds().unwrap().remove(0);
        state.sealed = true;
        lumenna.keep_feed_state(&account.id, &state).unwrap();
        server.asked();
        age(&lumenna, EVERY);
        assert!(!lumenna.update_calendars().await.unwrap());
        assert_eq!(server.asked(), Vec::<String>::new());
        assert!(lumenna.feeds().unwrap().remove(0).state.sealed);
    }

    /// Run against a real server where `LUMENNA_TEST_CALDAV` says one, an account of its own made for it:
    /// "<address> <user> <password>".
    #[tokio::test]
    async fn a_real_server_is_signed_in_to_and_read_again() {
        let Ok(given) = std::env::var("LUMENNA_TEST_CALDAV") else { return };
        let [at, user, password] = given.split(' ').map(|part| Some(part.to_owned())).collect::<Vec<_>>().try_into().unwrap();
        let (_dir, lumenna) = open_store();
        let signing = CalendarSignIn { server: at, user, password: Some("wrong".to_owned()), ..CalendarSignIn::to("caldav").unwrap() };
        let refused = lumenna.sign_in_calendars(signing.clone(), None).await.unwrap_err();
        assert!(refused.message().contains("did not take that name and password"), "{}", refused.message());
        let added = lumenna.sign_in_calendars(CalendarSignIn { password, ..signing }, None).await.unwrap();
        println!("{}; {:?}", added.announcement, added.notices);
        for calendar in calendars(&lumenna) {
            println!("{calendar}: {:?}", titles(&lumenna, &calendar));
        }
        age(&lumenna, EVERY);
        assert!(!lumenna.update_calendars().await.unwrap());
        assert!(lumenna.list_calendars().unwrap().calendars.iter().all(|calendar| calendar.fetched.as_deref() == Some("read just now")));
    }
}
