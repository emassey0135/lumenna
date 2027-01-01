//! The app beside its store: the app's store effects answered by the host, as Crux middleware.
//!
//! The app asks two things of the store: to watch it ([`Watch`], a stream answered at once and
//! whenever the store moves) and to write or read what only the host can answer
//! ([`HostRequest`]). Two middlewares take them, [`Watching`] and [`Writing`], and hand both to
//! one [`StoreWorker`], which answers them in order off the caller's thread: a thread of its
//! own natively, a task on the event loop in a browser. What reaches other devices is a third
//! middleware, the platform's ([`stack`] takes it), since syncing runs on each platform's own
//! runtime. What is left after all three is the shell's: draw, say, save a file, show a
//! notification ([`Shell`]).
//!
//! [`answer`] is the whole of what the host does for the app. [`Busy`] counts the store's
//! work under way, so a shell or a test can wait until the app is still. No shell waits for it
//! on the thread it draws on: each draws what the app leaves as it arrives.

#[cfg(all(feature = "network", not(all(target_family = "wasm", target_os = "unknown"))))]
pub mod network;
mod order;

pub use order::{Steps, update};

use std::sync::{Arc, Condvar, Mutex, PoisonError};

use crux_core::Core;
use crux_core::middleware::{EffectMiddleware, EffectResolver, HandleEffectLayer, Layer};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use jiff::ZonedDateTime;
use lumenna_app::proposal::{Applied, Proposal};
use lumenna_app::{Arrival, Effect, FilePurpose, HostAnswer, HostRequest, NetworkAnswer, NetworkRequest, Took, Watch};
use lumenna_host::{Lumenna, SyncStands};
use lumenna_records::paper::Kind;
use lumenna_records::words::spoken;
use lumenna_store::ChangeHash;

/// What the shell does, once an event has run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shell {
    /// Draw the view again.
    Render,
    /// Say this, once focus is where the view model puts it.
    Announce(String),
    /// Say the day's heading, "<day>. <summary>", the day in the shell's own words: what a
    /// day newly shown says. This is the summary.
    Heading(String),
    /// Save this file where the person keeps files: a backup, an export.
    Save(lumenna_app::SaveFile),
    /// Show this notification, as the platform shows one.
    Notify(lumenna_app::Notice),
    /// Keep Lumenna running in the background, or stop (`true` or `false`): the platform's to
    /// do, which answers with `BackgroundEvent::Offered`, or `Failed`.
    Background(bool),
    /// Open the first of these the platform has something for, else say why not.
    Open(lumenna_app::Opening),
    /// Open a window beside this one, and hand it this as its first event (`Event::Window`).
    Window(String),
}

/// What is left of `effects` for the shell, drawing once and first: everything the
/// middlewares answer is gone by now. What any screen says is in it.
#[must_use]
pub fn shell(effects: Vec<Effect>) -> Vec<Shell> {
    left(effects, None)
}

/// What is left of `effects` for the shell showing `screen`: what another screen says is left
/// out.
#[must_use]
pub fn shell_on(effects: Vec<Effect>, screen: lumenna_app::ScreenId) -> Vec<Shell> {
    left(effects, Some(screen))
}

fn left(effects: Vec<Effect>, screen: Option<lumenna_app::ScreenId>) -> Vec<Shell> {
    let mut shell = Vec::new();
    let mut draw = false;
    for effect in effects {
        match effect {
            Effect::Render(_) => draw = true,
            Effect::Announce(request) if screen.is_some_and(|screen| screen != request.operation.screen) => {}
            Effect::Announce(request) => {
                let said = request.operation;
                shell.push(if said.heading { Shell::Heading(said.text) } else { Shell::Announce(said.text) });
            }
            Effect::Save(request) if screen.is_some_and(|screen| screen != request.operation.screen) => {}
            Effect::Save(request) => shell.push(Shell::Save(request.operation)),
            Effect::Notify(request) => shell.push(Shell::Notify(request.operation)),
            Effect::Background(request) if screen.is_some_and(|screen| screen != request.operation.screen) => {}
            Effect::Background(request) => shell.push(Shell::Background(request.operation.on)),
            Effect::Open(request) if screen.is_some_and(|screen| screen != request.operation.screen) => {}
            Effect::Open(request) => shell.push(Shell::Open(request.operation)),
            Effect::Window(request) if screen.is_some_and(|screen| screen != request.operation.screen) => {}
            Effect::Window(request) => shell.push(Shell::Window(request.operation.shows)),
            Effect::Watch(_) | Effect::Host(_) | Effect::Network(_) => {}
        }
    }
    if draw {
        shell.insert(0, Shell::Render);
    }
    shell
}

/// The store as it stands now, and the heads it was read at.
///
/// # Errors
///
/// If the store cannot be read.
pub fn arrival(lumenna: &Lumenna) -> lumenna_host::Result<(Arrival, Vec<ChangeHash>)> {
    let (snapshot, heads) = lumenna.snapshot()?;
    Ok((Arrival { snapshot: Arc::new(snapshot), now: ZonedDateTime::now() }, heads))
}

/// What the host answers to one of the app's requests: the whole of the host's part.
pub fn answer(lumenna: &Lumenna, request: HostRequest) -> HostAnswer {
    answer_at(lumenna, request).0
}

/// [`answer`], with the heads the store was read at just after a write, an import or an
/// apply: what the app now has, so the next tick does not read the store again to learn them.
pub fn answer_at(lumenna: &Lumenna, request: HostRequest) -> (HostAnswer, Option<Vec<ChangeHash>>) {
    let heads = std::cell::RefCell::new(None);
    let after = || {
        arrival(lumenna).ok().map(|(arrival, read_at)| {
            *heads.borrow_mut() = Some(read_at);
            arrival
        })
    };
    let answered = answer_with(lumenna, request, &after);
    (answered, heads.take())
}

fn answer_with(lumenna: &Lumenna, request: HostRequest, after: &dyn Fn() -> Option<Arrival>) -> HostAnswer {
    let wrote = |result: lumenna_host::Result<lumenna_records::Change>| HostAnswer::Wrote(Box::new(result), after());
    match request {
        HostRequest::Act { action, answer } => wrote(lumenna.act(action, answer)),
        HostRequest::AddTask { text, named } => wrote(lumenna.add_task_named(&text, named)),
        HostRequest::EditTask { id, edit } => wrote(lumenna.edit_task(&id, edit)),
        HostRequest::AddBlock(block) => wrote(lumenna.add_block(block)),
        HostRequest::EditBlock { series, edit, scope } => wrote(lumenna.edit_block(&series, edit, scope)),
        HostRequest::AddFilter { name, query } => wrote(lumenna.add_filter(&name, &query)),
        HostRequest::Settings => {
            let listing = |settings| Ok(lumenna_app::host::Listing { settings, accounts: lumenna.listed_accounts()?, hooks: lumenna.listed_hooks()? });
            HostAnswer::Listed(Box::new(lumenna.settings(None).and_then(listing)))
        }
        HostRequest::KeepHook(hook) => wrote(lumenna.keep_hook(*hook)),
        HostRequest::SetSetting { key, value } => wrote(lumenna.set_setting(&key, &value)),
        HostRequest::Backup => HostAnswer::Saved(Box::new(lumenna.backup_file().map(|file| {
            let said = spoken(&file.announcement, &file.notices);
            (lumenna_app::SaveFile { name: file.name, bytes: file.bytes, kind: "application/octet-stream".to_owned(), purpose: FilePurpose::Keep, screen: 0 }, said)
        }))),
        HostRequest::Export(format) => HostAnswer::Saved(Box::new(lumenna.export(format, None, false).map(|exported| {
            let name = lumenna_records::exports::export_name(format, ZonedDateTime::now().date());
            let said = spoken(&format!("Exported as {name}"), &exported.notices);
            let bytes = exported.content.unwrap_or_default().into_bytes();
            (lumenna_app::SaveFile { name, bytes, kind: "text/plain;charset=utf-8".to_owned(), purpose: FilePurpose::Keep, screen: 0 }, said)
        }))),
        HostRequest::ShareBlock { block, notes } => HostAnswer::Saved(Box::new(lumenna.share_block(&block, notes, None, false).map(|event| {
            let bytes = event.content.unwrap_or_default().into_bytes();
            (lumenna_app::SaveFile { name: event.name, bytes, kind: "text/calendar;charset=utf-8".to_owned(), purpose: FilePurpose::Share, screen: 0 }, event.announcement)
        }))),
        HostRequest::Print { period, day, kind, style } => HostAnswer::Saved(Box::new(lumenna.snapshot().map(|(snapshot, _)| {
            let made = lumenna_print::file(&snapshot, period, day, &ZonedDateTime::now(), style, kind);
            let said = spoken(&lumenna_records::paper::saved(&made.name, &made.details), &made.notices);
            let (kind, purpose) = match kind {
                Kind::Page => ("text/html;charset=utf-8", FilePurpose::Print),
                Kind::Braille | Kind::Timeline => ("text/plain;charset=us-ascii", FilePurpose::Keep),
            };
            (lumenna_app::SaveFile { name: made.name, bytes: made.text.into_bytes(), kind: kind.to_owned(), purpose, screen: 0 }, said)
        }))),
        HostRequest::Import(file) => {
            use lumenna_records::types::Imported;
            let done = lumenna.import_bytes(&file.name, &file.bytes, &file.answers).map(|imported| match imported {
                Imported::Export { done } => {
                    let said = spoken(&done.announcement, &done.notices);
                    done.block.filter(|_| file.opened).map_or(Took::Said(said.clone()), |block| Took::Shows(said, block))
                }
                Imported::Backup { done } => Took::Said(spoken(&done.announcement, &done.notices)),
                Imported::Asks { question } => Took::Asks(file, question),
            });
            HostAnswer::Imported(Box::new(done), after())
        }
        HostRequest::Opened(file, style) => {
            use lumenna_records::types::Opened;
            let done = lumenna.open_file(&file.name, &file.bytes, style).map(|opened| match opened {
                Opened::Asks(question) => Took::Confirms(file, question),
                Opened::Nothing(said) => Took::Said(said),
            });
            HostAnswer::Imported(Box::new(done), after())
        }
        HostRequest::Follow(link) => {
            let followed = lumenna.follow(&link);
            HostAnswer::Followed(Box::new(followed.said), followed.back, after())
        }
        HostRequest::Devices => HostAnswer::Devices(lumenna.devices()),
        HostRequest::RemindersDue { since, now } => HostAnswer::Found(lumenna.reminders_due(since, now), after()),
        HostRequest::AnswerReminder { button, firings } => wrote(lumenna.answer_reminder(&button, &firings)),
        HostRequest::Undo => wrote(lumenna.undo()),
        HostRequest::Redo => wrote(lumenna.redo()),
        HostRequest::Apply { proposal, accepted, now, firings } => {
            let applied = match proposal {
                Proposal::Replan(replan) => {
                    let changes = accepted.iter().filter_map(|at| replan.changes.get(*at).cloned()).collect();
                    lumenna.apply_replan_answering(replan, changes, now.clone(), &firings).map(|made| Applied {
                        announcement: made.announcement,
                        notices: made.notices,
                        next: Proposal::Replan(made.next),
                    })
                }
                Proposal::Day(plan) => {
                    let sittings = accepted.iter().filter_map(|at| plan.sittings.get(*at).cloned()).collect();
                    lumenna.apply_day_plan(plan, sittings, now).map(|made| Applied {
                        announcement: made.announcement,
                        notices: made.notices,
                        next: Proposal::Day(made.next),
                    })
                }
            };
            HostAnswer::Applied(Box::new(applied), after())
        }
    }
}

/// The store's work under way: what has been handed to the [`StoreWorker`] and not yet answered.
/// The app is still when it is none: everything an event led to has been drawn and said, but for
/// what waits on the network.
#[derive(Clone, Default)]
pub struct Busy(Arc<Count>);

#[derive(Default)]
struct Count {
    under_way: Mutex<usize>,
    still: Condvar,
    hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Busy {
    fn start(&self) {
        *self.0.under_way.lock().unwrap_or_else(PoisonError::into_inner) += 1;
    }

    fn end(&self) {
        let still = {
            let mut under_way = self.0.under_way.lock().unwrap_or_else(PoisonError::into_inner);
            *under_way = under_way.saturating_sub(1);
            *under_way == 0
        };
        if still {
            self.0.still.notify_all();
            let hook = self.0.hook.lock().unwrap_or_else(PoisonError::into_inner).clone();
            if let Some(hook) = hook {
                hook();
            }
        }
    }

    /// Whether nothing is under way.
    #[must_use]
    pub fn is_still(&self) -> bool {
        *self.0.under_way.lock().unwrap_or_else(PoisonError::into_inner) == 0
    }

    /// Calls `hook` each time the last of the work under way is answered, after what it led to
    /// has been handed to the shell.
    pub fn when_still(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self.0.hook.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(hook));
    }

    /// Waits until nothing is under way: for tests. Never on a browser's one thread, which would
    /// wait for itself.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    pub fn wait(&self) {
        let mut under_way = self.0.under_way.lock().unwrap_or_else(PoisonError::into_inner);
        while *under_way > 0 {
            under_way = self.0.still.wait(under_way).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// What the store worker is asked.
enum Job {
    Host(Box<HostRequest>, EffectResolver<HostAnswer>),
    Watch(EffectResolver<Arrival>),
    Tick,
    /// A tick, then what the network answers.
    Answered(EffectResolver<NetworkAnswer>, Box<NetworkAnswer>),
}

/// The way to the store worker, shared by both middlewares and whoever says the store may have
/// moved.
#[derive(Clone)]
pub struct Store {
    jobs: UnboundedSender<Job>,
    busy: Busy,
    steps: Steps,
}

impl Store {
    /// A store's way in, and the worker that answers it: run [`StoreWorker::run`] wherever the
    /// platform runs work off the caller's thread.
    #[must_use]
    pub fn new(lumenna: Arc<Lumenna>) -> (Self, StoreWorker) {
        let (jobs, inbox) = unbounded();
        let (busy, steps) = (Busy::default(), Steps::default());
        let worker = StoreWorker { lumenna, inbox, watching: Vec::new(), sent: None, busy: busy.clone(), steps: steps.clone() };
        (Self { jobs, busy, steps }, worker)
    }

    /// The steps of the app over this store: whoever answers it off the event loop does it in one.
    #[must_use]
    pub fn steps(&self) -> &Steps {
        &self.steps
    }

    /// The work under way.
    #[must_use]
    pub fn busy(&self) -> &Busy {
        &self.busy
    }

    /// Looks for a change made elsewhere — `lum`, another app, a sync — or a new minute, and
    /// tells the app if there is one. A shell calls this on a timer, or when told the store
    /// changed.
    pub fn tick(&self) {
        self.send(Job::Tick);
    }

    /// Answers a request of the network's that wrote to the store, the store as that left it taken in
    /// first: the app goes on to what was made, which it has to have by then.
    pub fn answer(&self, resolver: EffectResolver<NetworkAnswer>, answer: NetworkAnswer) {
        self.send(Job::Answered(resolver, Box::new(answer)));
    }

    fn send(&self, job: Job) {
        self.busy.start();
        if self.jobs.unbounded_send(job).is_err() {
            self.busy.end();
        }
    }
}

/// The middleware that watches the store for the app.
pub struct Watching(Store);

impl EffectMiddleware for Watching {
    type Op = Watch;

    fn try_process_effect(&self, _: Watch, resolver: EffectResolver<Arrival>) {
        self.0.send(Job::Watch(resolver));
    }
}

/// The middleware that answers the app's requests of the host.
pub struct Writing(Store);

impl EffectMiddleware for Writing {
    type Op = HostRequest;

    fn try_process_effect(&self, request: HostRequest, resolver: EffectResolver<HostAnswer>) {
        self.0.send(Job::Host(Box::new(request), resolver));
    }
}

/// What the app is shown, by what moves it: the documents, the minute, and how syncing with each
/// device goes, which whichever process holds the endpoint writes down, and is in no document.
#[derive(PartialEq)]
struct Sent {
    heads: Vec<ChangeHash>,
    minute: i8,
    syncing: SyncStands,
}

/// Answers the store's jobs in the order they came, one at a time.
pub struct StoreWorker {
    lumenna: Arc<Lumenna>,
    inbox: UnboundedReceiver<Job>,
    /// Every watch the app holds open, answered whenever the store moves.
    watching: Vec<EffectResolver<Arrival>>,
    /// What was last sent stood at: a tick sends again only when that moved.
    sent: Option<Sent>,
    busy: Busy,
    steps: Steps,
}

impl StoreWorker {
    /// Answers jobs until every way in has gone.
    pub async fn run(mut self) {
        while let Some(job) = self.inbox.next().await {
            self.answer(job);
            self.busy.end();
        }
    }

    fn stands(&self, heads: Vec<ChangeHash>, minute: i8) -> Sent {
        Sent { heads, minute, syncing: self.lumenna.syncing_stands().unwrap_or_default() }
    }

    fn answer(&mut self, job: Job) {
        match job {
            Job::Host(request, mut resolver) => {
                let (found, heads) = answer_at(&self.lumenna, *request);
                if let Some(heads) = heads {
                    // The app has the store as this write left it.
                    self.sent = Some(self.stands(heads, ZonedDateTime::now().minute()));
                }
                self.steps.step(|| resolver.resolve(found));
            }
            Job::Watch(mut resolver) => {
                if let Ok((arrival, heads)) = arrival(&self.lumenna) {
                    self.sent = Some(self.stands(heads, arrival.now.minute()));
                    self.steps.step(|| resolver.resolve(arrival));
                }
                self.watching.push(resolver);
            }
            Job::Tick => self.look(),
            Job::Answered(mut resolver, answer) => {
                self.look();
                self.steps.step(|| resolver.resolve(*answer));
            }
        }
    }

    /// Tells the app of the store where it moved.
    fn look(&mut self) {
        let Ok((arrival, heads)) = arrival(&self.lumenna) else { return };
        let now = self.stands(heads, arrival.now.minute());
        if self.sent.as_ref() == Some(&now) {
            return;
        }
        self.sent = Some(now);
        for resolver in &mut self.watching {
            self.steps.step(|| resolver.resolve(arrival.clone()));
        }
    }
}

/// The app with the store's middlewares and the platform's network under it.
pub type Stack<N> = HandleEffectLayer<HandleEffectLayer<HandleEffectLayer<Core<lumenna_app::Lumenna>, Watching>, Writing>, N>;

/// The app over `store`, the network answered by `network`.
pub fn stack<N>(store: &Store, network: N) -> Stack<N>
where
    N: EffectMiddleware<Op = NetworkRequest> + 'static,
{
    Core::<lumenna_app::Lumenna>::new()
        .handle_effects_using(Watching(store.clone()))
        .handle_effects_using(Writing(store.clone()))
        .handle_effects_using(network)
}
