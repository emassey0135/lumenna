//! Calendars followed by their address: adding one, and reading each again about once an hour.
//!
//! An address is a secret as often as not, so it is an account of this device's ([`Secret::Address`]),
//! which another of the person's devices has only by being handed it. Which calendars there are is the
//! store's, on every device, and so is what each held when it was last read; a device with the address
//! reads it for them all. Two that do write the same (`lumenna_core::external`).
//!
//! What reading one left is kept beside its account ([`State`]). One process reads a calendar at a time:
//! it says so there first, by a write that only one of two can make.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use jiff::{SignedDuration, Span, Timestamp, ZonedDateTime};
use lumenna_core::calendars::{added, follow, live};
use lumenna_core::edit::{Change as Edited, Edit};
use lumenna_core::external::{Fetched, Source, calendar_id, emptied, task_id};
use lumenna_core::id::{CalendarId, ProjectId};
use lumenna_core::model::{Calendar, ExternalProvider, Project, TzName};
use lumenna_core::order::OrderKey;
use lumenna_core::snapshot::Snapshot;
use lumenna_core::words::listed;
use lumenna_import::{Clock, Feed, read_feed};
use lumenna_records::accounts::CALENDAR as SERVICE;
use lumenna_records::calendars::Calendars;
use lumenna_records::words::count_line;
use lumenna_store::Store;
use serde::{Deserialize, Serialize};
use url::Url;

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

/// How far back events are taken in, and how far ahead one no longer there is taken to be gone. Many
/// calendars leave out what is over, so nothing before today is.
const BACK: i64 = 30;
const AHEAD: i64 = 2;

/// What this device knows of a calendar whose address it has.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// Which calendar it is, so that its address need not be opened to tell.
    calendar: Option<CalendarId>,
    /// What its server knows the answer last read by, to be asked for a later one alone.
    etag: Option<String>,
    modified: Option<String>,
    /// A hash of that answer, for a server that keeps neither.
    held: Option<String>,
    /// The day what it holds was last taken in, whole.
    taken: Option<Date>,
    /// When it was last read.
    read: Option<Timestamp>,
    /// When it was last tried, and why it could not be read then.
    tried: Option<Timestamp>,
    problem: Option<String>,
    /// When a process said it would read it.
    reading: Option<Timestamp>,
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
        !self.is_being_read(now) && !within(self.tried, if self.problem.is_some() { AGAIN } else { EVERY }, now)
    }
}

/// A calendar whose address this device has.
struct Followed {
    account: Account,
    /// Its state as the store has it, for a write only one of two processes can make.
    kept: Option<Vec<u8>>,
    state: State,
    id: CalendarId,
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

/// Asks `address` for its calendar. `state` is what is known of the last answer. An error never says
/// the address.
async fn ask(address: &Url, state: &State) -> Result<Answered> {
    let title = "That calendar";
    let mut request = signin::client(signin::Redirects::Followed)?.get(address.clone()).header("accept", "text/calendar, */*;q=0.1");
    for (name, value) in [("if-none-match", &state.etag), ("if-modified-since", &state.modified)] {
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

/// What `feed` holds, as the calendar `id` says it, its courses' projects those already here by name.
fn fetched(snapshot: &Snapshot, id: CalendarId, feed: Feed, now: &ZonedDateTime) -> Fetched {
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
    tasks.retain(|told| !done.contains(&told.external_id) || snapshot.tasks.contains_key(&task_id(ExternalProvider::IcsUrl, &told.external_id)));
    let today = now.date();
    Fetched {
        source: Source { provider: ExternalProvider::IcsUrl, id: id.to_string(), read_only: true },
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

/// Has the tasks of a calendar it says are `done` be so here, and says what that changed.
fn take_done(store: &mut Store, done: &BTreeSet<String>, now: &ZonedDateTime) -> Result<Vec<Edited>> {
    let mut changes = Vec::new();
    for task in done.iter().map(|done| task_id(ExternalProvider::IcsUrl, done)) {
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

    /// The calendar accounts of this device, each with what is known of it and which calendar it is.
    fn feeds(&self) -> Result<Vec<Followed>> {
        let mut feeds = Vec::new();
        for account in self.accounts()?.into_iter().filter(|account| account.service == SERVICE) {
            let (kept, state) = self.feed_state(&account.id)?;
            // One handed here by another device is known by its address alone.
            let id = match state.calendar {
                Some(id) => id,
                None => match self.account_secret(&account.id) {
                    Ok(Secret::Address(text)) => match Url::parse(&text) {
                        Ok(address) => id_of(&address),
                        Err(_) => continue,
                    },
                    // Its keychain is shut now, and it is looked at again.
                    _ => continue,
                },
            };
            feeds.push(Followed { account, kept, state, id });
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
        let mine = self.feeds()?.into_iter().find(|feed| feed.id == id);
        if let Some(held) = held.as_ref().filter(|held| held.deleted_at.is_none() && mine.is_some()) {
            return Ok(Change::unchanged(format!("You follow {} already", held.name)));
        }
        let Answered::Holds { bytes, etag, modified } = ask(&address, &State::default()).await? else {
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
        // One write, so that it is never followed without a way to take that back.
        let (done, held) = (feed.done.clone(), hash(&bytes));
        let added = self.with(|store| {
            store.load_all_years()?;
            let snapshot = store.snapshot().0;
            let mut edit = follow(&snapshot, calendar);
            if edit.is_empty() {
                return Ok(None);
            }
            let taken = store.taking_in(&fetched(&snapshot, id, feed.clone(), &now), now.timestamp())?;
            let what = brought(&taken);
            let made = taken.changes.iter().filter_map(|change| if let Edited::Project(change) = change { change.after.as_ref().map(|project| project.id) } else { None });
            let made: BTreeSet<ProjectId> = made.collect();
            edit.changes.extend(taken.changes);
            let step = store.apply_recorded_as(&edit, |snapshot| added(snapshot, id, &made, now.timestamp()))?;
            take_done(store, &done, &now)?;
            Ok(Some((step, what)))
        })?;
        let (edit, what) = match added {
            Some(added) => added,
            // Another device follows it already, which is not the person's to take back here.
            None => (Edit::nothing(), brought(&self.take_feed(id, feed, &now)?)),
        };
        let read = Some(now.timestamp());
        let known = State { calendar: Some(id), etag, modified, held: Some(held), taken: Some(now.date()), read, tried: read, ..State::default() };
        self.keep_feed_state(&account.id, &known)?;
        self.note_own_accounts()?;
        let name = self.with(|store| Ok(live(&repaired(store), id)?.name.clone()))?;
        let holds = if what.is_empty() { "nothing coming up in it".to_owned() } else { what };
        let mut change = Change { changed: true, ..Change::announced(format!("Added calendar {name}, {holds}"), &edit) };
        change.affected.calendars = vec![id.to_string()];
        Ok(change)
    }

    /// Reads the calendar `name` now, whenever it was last read.
    ///
    /// # Errors
    ///
    /// If none is called so, this device has no address for it, or it cannot be read.
    pub async fn update_calendar(&self, name: &str) -> Result<Change> {
        let (id, name) = self.with(|store| {
            let snapshot = repaired(store);
            let calendar = resolve::calendar(&snapshot, name)?;
            Ok((calendar.id, calendar.name.clone()))
        })?;
        let Some(feed) = self.feeds()?.into_iter().find(|feed| feed.id == id) else {
            return Err(LumennaError::new(format!(
                "This device does not have {name}'s address: the one it was added on reads it for all of them. To read it here too, choose Use on Another Device there, in Settings, Accounts."
            )));
        };
        let Some((account, state)) = self.about_to_read(feed, lumenna_core::time::now())? else {
            return Ok(Change::unchanged(format!("{name} is being read already")));
        };
        let edit = self.read_calendar(&account, state, id).await?;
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

    /// Reads every calendar whose address this device has and whose hour has come, and says whether
    /// anything is other than it was. One that cannot be read is tried again later, and says why where
    /// the calendars are listed.
    ///
    /// # Errors
    ///
    /// If the store cannot be read or written.
    pub async fn update_calendars(&self) -> Result<bool> {
        let mut changed = false;
        for feed in self.feeds()? {
            let now = lumenna_core::time::now();
            let id = feed.id;
            if !self.with(|store| Ok(live(&repaired(store), id).is_ok()))? {
                self.leave_calendar(feed, now)?;
                continue;
            }
            if !feed.state.is_due(now) && feed.state.left.is_none() {
                continue;
            }
            let Some((account, state)) = self.about_to_read(feed, now)? else { continue };
            changed |= self.read_calendar(&account, state, id).await.is_ok_and(|edit| !edit.is_empty());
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

    /// Says that this process is about to read `feed`; none if another is, or said so first.
    fn about_to_read(&self, feed: Followed, now: Timestamp) -> Result<Option<(Account, State)>> {
        let Followed { account, kept, mut state, id } = feed;
        if state.is_being_read(now) {
            return Ok(None);
        }
        (state.calendar, state.reading, state.left) = (Some(id), Some(now), None);
        let reading = serde_json::to_vec(&state).map_err(|error| LumennaError::new(error.to_string()))?;
        let first = self.store().replace_local_value(&format!("{STATE}{}", account.id), kept.as_deref(), &reading)?;
        Ok(first.then_some((account, state)))
    }

    /// Reads the calendar `id` by `account`, takes in what it holds, and keeps how that went.
    async fn read_calendar(&self, account: &Account, mut state: State, id: CalendarId) -> Result<Edit> {
        let read = self.ask_calendar(account, &mut state, id).await;
        state.tried = Some(lumenna_core::time::now());
        state.reading = None;
        state.problem = read.as_ref().err().map(|error| error.message().to_owned());
        if read.is_ok() {
            state.read = state.tried;
        }
        // Taken away while it was read, there is nothing to keep of it.
        if self.accounts()?.iter().any(|held| held.id == account.id) {
            self.keep_feed_state(&account.id, &state)?;
        }
        read
    }

    async fn ask_calendar(&self, account: &Account, state: &mut State, id: CalendarId) -> Result<Edit> {
        let Secret::Address(text) = self.account_secret(&account.id)? else {
            return Err(LumennaError::new("This device has no address for that calendar."));
        };
        let address = Url::parse(&text).map_err(|_| LumennaError::new("This device has no address for that calendar."))?;
        state.calendar = Some(id);
        let now = ZonedDateTime::now();
        // What was not taken in then as too old or too far is looked at again each day, though nothing
        // there is other than it was.
        let today = state.taken == Some(now.date());
        let nothing = State::default();
        let Answered::Holds { bytes, etag, modified } = ask(&address, if today { state } else { &nothing }).await? else { return Ok(Edit::nothing()) };
        let held = hash(&bytes);
        if today && state.held.as_deref() == Some(held.as_str()) {
            return Ok(Edit::nothing());
        }
        let zone = self.with(|store| Ok(live(&repaired(store), id)?.zone.clone()))?;
        let (feed, _) = read_as(&bytes, &self.import_clock(&now)?, zone.as_ref())?;
        let edit = self.take_feed(id, feed, &now)?;
        (state.etag, state.modified, state.held, state.taken) = (etag, modified, Some(held), Some(now.date()));
        Ok(edit)
    }

    /// Brings what `feed` holds in, as the calendar `id`'s.
    fn take_feed(&self, id: CalendarId, feed: Feed, now: &ZonedDateTime) -> Result<Edit> {
        let done = feed.done.clone();
        self.with(|store| {
            store.load_all_years()?;
            let snapshot = store.snapshot().0;
            // Removed while it was asked, on this device or another.
            if live(&snapshot, id).is_err() {
                return Ok(Edit::nothing());
            }
            let mut edit = store.take_in(&fetched(&snapshot, id, feed, now), now.timestamp())?;
            edit.changes.extend(take_done(store, &done, now)?);
            Ok(edit)
        })
    }

    /// Puts away what `feed`, followed no more, brought in that did not go with it, and lets go of its
    /// address once undoing that is unlikely.
    fn leave_calendar(&self, feed: Followed, now: Timestamp) -> Result<()> {
        let Followed { account, state, id, .. } = feed;
        // One left later than now, a clock put back since, begins its wait again.
        let waited = state.left.map(|left| now.duration_since(left));
        let is_over = waited.is_some_and(|waited| waited >= KEPT);
        if waited.is_some_and(|waited| !waited.is_negative()) && !is_over {
            return Ok(());
        }
        self.with(|store| {
            store.load_all_years()?;
            let changes = emptied(&store.snapshot().0, ExternalProvider::IcsUrl, &id.to_string(), now);
            if !changes.is_empty() {
                store.apply(&Edit { description: String::new(), changes })?;
            }
            Ok(())
        })?;
        if !is_over {
            return self.keep_feed_state(&account.id, &State { calendar: Some(id), left: Some(now), ..State::default() });
        }
        self.take_away_account(&account.id)?;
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
            let feed = feeds.iter().find(|feed| feed.id.to_string() == calendar.id);
            calendar.fetched = Some(feed.map_or_else(|| "read by another of your devices".to_owned(), |feed| how_read(&feed.state, &now)));
        }
        Ok(())
    }

    /// How the calendar whose address the account `id` is was last read, for the list of accounts.
    pub(super) fn feed_line(&self, id: &str) -> Result<String> {
        let state = self.feed_state(id)?.1;
        Ok(if state.left.is_some() { "followed no more".to_owned() } else { how_read(&state, &ZonedDateTime::now()) })
    }
}

/// How a calendar was last read, in words: "read 5 minutes ago", and why not since.
fn how_read(state: &State, now: &ZonedDateTime) -> String {
    let ago = |then: Timestamp| {
        let mins = now.timestamp().duration_since(then).as_mins().max(0);
        match mins {
            0 => "just now".to_owned(),
            1..60 => format!("{} ago", count_line(usize::try_from(mins).unwrap_or_default(), "minute")),
            60..1440 => format!("{} ago", count_line(usize::try_from(mins / 60).unwrap_or_default(), "hour")),
            _ => format!("on {}", lumenna_core::time::long_date(then.to_zoned_datetime(now.time_zone().clone()).date())),
        }
    };
    let read = state.read.map_or_else(|| "not read yet".to_owned(), |read| format!("read {}", ago(read)));
    match &state.problem {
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
    use lumenna_records::{ActionKind, Answer, Subject};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    /// What is answered at a path: a status, headers and a body.
    type Page = (u16, String, String);

    /// A server that publishes calendars, on this device: what it answers each path with, and what it was asked.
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
                    let mut read = Vec::new();
                    while !read.ends_with(b"\r\n\r\n") {
                        let mut part = [0; 4096];
                        let count = stream.read(&mut part).await.unwrap();
                        read.extend_from_slice(&part[..count]);
                    }
                    let asked = String::from_utf8(read).unwrap().to_lowercase();
                    let path = asked.split(' ').nth(1).unwrap().to_owned();
                    let (mut status, headers, mut body) = serving.pages.lock().unwrap().get(&path).cloned().unwrap_or((404, String::new(), String::new()));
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

    /// Has it be as long ago as `by` that the one calendar of this device was read.
    fn age(lumenna: &Lumenna, by: SignedDuration) {
        let Followed { account, mut state, .. } = lumenna.feeds().unwrap().remove(0);
        for then in [&mut state.read, &mut state.tried, &mut state.left] {
            *then = then.map(|then| then - by);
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
        let id = lumenna.feeds().unwrap()[0].id.to_string();
        lumenna.with(|store| {
            let changes = emptied(&store.snapshot().0, ExternalProvider::IcsUrl, &id, lumenna_core::time::now());
            Ok(store.apply(&Edit { description: String::new(), changes })?)
        })
        .unwrap();
        let Followed { account, mut state, .. } = lumenna.feeds().unwrap().remove(0);
        state.taken = state.taken.map(|day| day.yesterday().unwrap());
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
}
