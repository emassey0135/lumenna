//! Whole flows through the app and a real store: events in, what is shown and said out.

use std::sync::{Arc, Mutex};

use crux_core::middleware::{EffectMiddleware, EffectResolver, Layer};
use lumenna_app::{
    ActingOn, Asks, BlockEvent, DayMove, DetailsEvent, Effect, Event, Item, NetworkAnswer, NetworkRequest, ProposalEvent,
    SettingsEvent, ScreenId, Typing, ViewModel,
};
use lumenna_bridge::{Shell, Stack, Store, shell, stack};
use lumenna_host::Lumenna;
use lumenna_records::calendar_accounts::ComesBack;
use lumenna_records::hooks::{HookAbilities, HookApp, HookPrograms};
use lumenna_records::places::{Place, SidebarKind};
use lumenna_records::{ActionKind, Answer, PairBy, PairingNote, Question};

/// A request of the network: its id, what it asks, and the way to answer it until answered.
type Request = (u64, NetworkRequest, Option<EffectResolver<NetworkAnswer>>);

/// What the network has been asked.
#[derive(Clone, Default)]
struct Asked(Arc<Mutex<Vec<Request>>>);

/// The network, stood in for: it answers nothing until the test does.
struct StandIn(Asked);

impl EffectMiddleware for StandIn {
    type Op = NetworkRequest;

    fn try_process_effect(&self, request: NetworkRequest, resolver: EffectResolver<NetworkAnswer>) {
        let mut asked = self.0.0.lock().unwrap();
        let id = asked.len() as u64;
        asked.push((id, request, Some(resolver)));
    }
}

/// The app and its store, each call waiting until the app is still, so a test reads each event's
/// whole outcome in order: the store worker on a thread of its own.
struct Session<N: EffectMiddleware<Op = NetworkRequest> + 'static> {
    stack: Stack<N>,
    store: Store,
    /// What the app left for the shell after the call that led to it had returned.
    later: Arc<Mutex<Vec<Effect>>>,
}

impl<N: EffectMiddleware<Op = NetworkRequest> + 'static> Session<N> {
    /// The app over this store, started: it is watching the store, and has it.
    #[must_use]
    fn new(lumenna: Arc<Lumenna>, network: N) -> (Self, Vec<Shell>) {
        let (store, worker) = Store::new(lumenna);
        std::thread::spawn(move || futures::executor::block_on(worker.run()));
        let session = Self { stack: stack(&store, network), store, later: Arc::default() };
        let shell = session.send(Event::Start);
        (session, shell)
    }

    /// Runs an event, and says what it left for the shell once the app is still.
    fn send(&self, event: Event) -> Vec<Shell> {
        let now = self.stack.update(event, self.later());
        self.settled(now)
    }

    /// Runs an event on screen `screen`, and says what it left, once the app is still, for the
    /// shell showing screen `heard`.
    fn send_heard(&self, screen: ScreenId, event: Event, heard: ScreenId) -> Vec<Shell> {
        let mut effects = self.stack.update(Event::On(screen, Box::new(event)), self.later());
        self.store.busy().wait();
        effects.append(&mut self.later.lock().unwrap());
        lumenna_bridge::shell_on(effects, heard)
    }

    /// What screen `screen` shows.
    fn view_on(&self, screen: ScreenId) -> ViewModel {
        self.stack.view().screen(screen)
    }

    /// Looks for a change made elsewhere, or a new minute ([`Store::tick`]).
    fn tick(&self) -> Vec<Shell> {
        self.store.tick();
        self.settled(Vec::new())
    }

    /// What the app has left for the shell since, once it is still: after the network answered.
    fn settle(&self) -> Vec<Shell> {
        self.settled(Vec::new())
    }

    /// What to draw.
    #[must_use]
    fn view(&self) -> ViewModel {
        self.stack.view().screen(0)
    }

    fn later(&self) -> impl Fn(Vec<Effect>) + Send + Sync + 'static {
        let later = Arc::clone(&self.later);
        move |effects| later.lock().unwrap().extend(effects)
    }

    fn settled(&self, mut effects: Vec<Effect>) -> Vec<Shell> {
        self.store.busy().wait();
        effects.append(&mut self.later.lock().unwrap());
        shell(effects)
    }
}

struct Hands;

impl lumenna_host::hooks::Hands for Hands {
    fn abilities(&self) -> HookAbilities {
        HookAbilities { runs: true, programs: HookPrograms::Any, shortcuts: false, apps: true }
    }

    fn apps(&self) -> Vec<HookApp> {
        let app = |name: &str, automates| HookApp { package: format!("com.example.{}", name.to_lowercase()), name: name.to_owned(), automates };
        vec![app("Calculator", false), app("Tasks", true), app("Automator", true)]
    }

    fn notify(&self, _: &str) -> Option<String> {
        None
    }
}

struct App {
    session: Session<StandIn>,
    asked: Asked,
    /// How many of the network's requests the test has seen.
    seen: usize,
    _dir: tempfile::TempDir,
    profile: std::path::PathBuf,
}

impl App {
    fn new() -> Self {
        Self::over(|_| ())
    }

    /// One over a store that `prepare` has had first.
    fn over(prepare: impl FnOnce(&Lumenna)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("profile");
        let lumenna = Lumenna::open(profile.to_str().unwrap()).unwrap();
        prepare(&lumenna);
        let asked = Asked::default();
        let (session, shell) = Session::new(lumenna, StandIn(asked.clone()));
        assert_eq!(shell.first(), Some(&Shell::Render));
        Self { session, asked, seen: 0, _dir: dir, profile }
    }

    /// One on a device that runs hooks, with one app to tell.
    fn with_hooks() -> Self {
        Self::over(|lumenna| lumenna.run_hooks_with(Arc::new(Hands)))
    }

    /// What the network has been asked since the test last looked.
    fn network(&mut self) -> Vec<(u64, NetworkRequest)> {
        let asked = self.asked.0.lock().unwrap();
        let new = asked[self.seen..].iter().map(|(id, request, _)| (*id, request.clone())).collect();
        self.seen = asked.len();
        new
    }

    /// Answers the network's request `id`, as the platform's runner would; a pairing's stream
    /// stays open until it ends.
    fn answer_network(&mut self, id: u64, answer: NetworkAnswer) -> Vec<Shell> {
        let ends = !matches!(answer, NetworkAnswer::Code(_) | NetworkAnswer::Words { .. } | NetworkAnswer::Note(_) | NetworkAnswer::Browse { .. });
        let taken = self.asked.0.lock().unwrap()[id as usize].2.take();
        let Some(mut resolver) = taken else { panic!("request {id} was answered already") };
        if matches!(answer, NetworkAnswer::Acted(_)) {
            self.session.store.answer(resolver, answer);
            return self.session.settle();
        }
        resolver.resolve(answer);
        if !ends {
            self.asked.0.lock().unwrap()[id as usize].2 = Some(resolver);
        }
        self.session.settle()
    }

    fn send(&mut self, event: Event) -> Vec<Shell> {
        self.session.send(event)
    }

    fn view(&self) -> ViewModel {
        self.session.view()
    }

    fn items(&self) -> Vec<Item> {
        self.view().list.unwrap().items
    }

    /// The titles of the rows shown, folded rows left out.
    fn titles(&self) -> Vec<String> {
        self.items().into_iter().filter(|item| !item.hidden).map(|item| item.row.title).collect()
    }

    /// The place called `name`, as the sidebar lists it: the first of two of one name.
    fn place(&self, name: &str) -> Place {
        let entry = self.view().sidebar.into_iter().find(|entry| entry.title == name).unwrap_or_else(|| panic!("no place called {name}"));
        let SidebarKind::Place(place) = entry.kind else { panic!("{name} is a heading") };
        place
    }

    fn id_of(&self, title: &str) -> String {
        self.items().into_iter().find(|item| item.row.title == title).unwrap().row.id
    }

    fn add(&mut self, line: &str) -> Vec<Shell> {
        self.send(Event::QuickAdd(line.to_owned()))
    }

    /// Runs an event on screen `screen`, and says what that screen's shell is left.
    fn send_on(&mut self, screen: ScreenId, event: Event) -> Vec<Shell> {
        self.session.send_heard(screen, event, screen)
    }

    fn view_on(&self, screen: ScreenId) -> ViewModel {
        self.session.view_on(screen)
    }
}

fn said(shell: &[Shell]) -> Vec<&str> {
    shell
        .iter()
        .filter_map(|s| match s {
            Shell::Announce(text) | Shell::Heading(text) => Some(text.as_str()),
            Shell::Render | Shell::Save(_) | Shell::Notify(_) | Shell::Background(_) | Shell::Open(_) | Shell::Window(_) => None,
        })
        .collect()
}

#[test]
fn a_fresh_store_lists_no_open_tasks_and_says_so() {
    let app = App::new();
    let view = app.view();
    assert!(view.ready);
    let list = view.list.unwrap();
    assert!(list.items.is_empty());
    assert_eq!(list.empty, "No open tasks.");
    assert_eq!(view.focus, None);
}

#[test]
fn a_task_added_is_listed_in_hand_and_its_readback_said() {
    let mut app = App::new();
    let shell = app.add("Buy milk");
    assert_eq!(shell.first(), Some(&Shell::Render), "drawn before anything is said");
    assert!(said(&shell).iter().any(|s| s.contains("Buy milk")), "{shell:?}");
    assert_eq!(app.titles(), ["Buy milk"]);
    assert_eq!(app.view().focus, Some(app.id_of("Buy milk")));
}

#[test]
fn marking_the_task_in_hand_done_puts_the_row_that_took_its_place_in_hand() {
    let mut app = App::new();
    app.add("Write the report");
    app.add("Buy milk");
    let first = app.items()[0].row.clone();
    let second = app.items()[1].row.id.clone();
    app.send(Event::Focus(first.id.clone()));

    let shell = app.send(Event::Run(vec![ActionKind::MarkDone]));

    assert!(!said(&shell).is_empty(), "the change is said");
    assert!(!app.titles().contains(&first.title));
    assert_eq!(app.view().focus, Some(second));
}

#[test]
fn a_lists_rows_name_their_actions_in_short_each_offered_once() {
    let mut app = App::new();
    app.add("Write the report");
    app.add("Buy milk");
    let list = app.view().list.unwrap();
    let listed = Lumenna::open(app.profile.to_str().unwrap()).unwrap().list_tasks("").unwrap();
    for item in &list.items {
        assert!(item.row.actions.is_empty(), "none carried whole");
        let named: Vec<&str> = item.actions.iter().map(|at| list.offered[*at as usize].title.as_str()).collect();
        let row = listed.rows.iter().find(|row| row.id == item.row.id).unwrap();
        let whole: Vec<&str> = row.actions.iter().map(|action| action.title.as_str()).collect();
        assert_eq!(named, whole, "each row's own, in its order");
    }
    let every = list.items.iter().map(|item| item.actions.len()).sum::<usize>();
    assert!(list.offered.len() < every, "{} offered for {every} actions", list.offered.len());
    let put = list.offered.iter().find(|o| o.kind == ActionKind::PutInBlock).expect("Put in a Block is offered");
    assert_eq!(put.asks, Asks::Something, "it asks, worded with the task's name only when it does");
}

#[test]
fn an_action_handed_back_in_short_runs_on_the_row_in_hand_whole() {
    let mut app = App::new();
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Work", None).unwrap();
    app.add("Buy milk");
    let list = app.view().list.unwrap();
    let row = &list.items[0];
    let short = |kind| row.actions.iter().map(|at| list.offered[*at as usize].clone()).find(|o| o.kind == kind).unwrap();
    let on = || ActingOn::Row(row.row.id.clone());

    app.send(Event::ActOn(on(), short(ActionKind::MoveToProject)));
    let asking = app.view().asking.expect("its question is open");
    let Question::Pick { title, .. } = asking.question else { panic!("a pick: {:?}", asking.question) };
    assert!(title.contains("Buy milk"), "worded with the task's name, as the app has it: {title}");
    app.send(Event::Cancel);

    app.send(Event::ActOn(on(), short(ActionKind::MarkDone)));
    assert!(app.titles().is_empty(), "done");
}

#[test]
fn an_action_the_row_in_hand_does_not_offer_handed_back_in_short_says_why() {
    let mut app = App::new();
    app.add("Buy milk");
    let list = app.view().list.unwrap();
    let mut restore = list.offered[0].clone();
    restore.kind = ActionKind::Restore;
    restore.title = "Restore".to_owned();
    let shell = app.send(Event::ActOn(ActingOn::Row(list.items[0].row.id.clone()), restore));
    assert_eq!(said(&shell), ["That does not apply here."]);
    assert_eq!(app.titles(), ["Buy milk"]);
}

#[test]
fn a_key_the_row_does_not_offer_says_why_and_changes_nothing() {
    let mut app = App::new();
    app.add("Buy milk");
    let shell = app.send(Event::Run(vec![ActionKind::Restore]));
    assert_eq!(said(&shell), ["That does not apply here."]);
    assert_eq!(app.titles(), ["Buy milk"]);
}

#[test]
fn a_pick_offers_what_fits_and_a_refused_answer_stays_in_its_question() {
    let mut app = App::new();
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Work", None).unwrap();
    app.add("Buy milk");
    let shell = app.send(Event::Run(vec![ActionKind::MoveToProject]));
    let asking = app.view().asking.expect("the pick is open");
    assert_eq!(asking.action.map(|a| a.kind), Some(ActionKind::MoveToProject));
    let choices = asking.choices.expect("what it offers came back");
    assert!(said(&shell).contains(&choices.announcement.as_str()));

    app.send(Event::Answer(Answer::Picked { id: "Nowhere".to_owned(), length: None }));
    let asking = app.view().asking.expect("still asking");
    assert!(asking.refusal.is_some_and(|r| r.contains("Nowhere")));

    app.send(Event::Cancel);
    assert_eq!(app.view().asking, None);
}

#[test]
fn collapsing_a_task_hides_its_subtasks_and_keeps_it_in_hand() {
    let mut app = App::new();
    app.add("Plan the trip");
    app.add("Book the train");
    let parent = app.id_of("Plan the trip");
    app.send(Event::Focus(app.id_of("Book the train")));
    app.send(Event::Run(vec![ActionKind::MakeSubtaskOf]));
    app.send(Event::Answer(Answer::Picked { id: parent.clone(), length: None }));
    assert_eq!(app.view().asking, None, "the subtask is made");
    let items = app.items();
    assert_eq!(items.len(), 2);
    assert_eq!(items[1].level.as_deref(), Some("level 2"));

    app.send(Event::Focus(parent.clone()));
    let shell = app.send(Event::Run(vec![ActionKind::Collapse]));
    assert_eq!(said(&shell), ["Collapsed"]);
    assert_eq!(app.titles(), ["Plan the trip"]);
    assert_eq!(app.items()[0].row.expanded, Some(false));
    assert_eq!(app.view().focus, Some(parent));
    assert!(app.items()[1].hidden, "still there, for a tree that folds by itself");

    app.send(Event::Run(vec![ActionKind::Expand]));
    assert_eq!(app.titles().len(), 2);
}

#[test]
fn a_change_made_elsewhere_arrives_at_the_next_tick() {
    let app = App::new();
    assert!(app.session.tick().is_empty(), "nothing moved");
    let elsewhere = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    elsewhere.add_task("Call the bank").unwrap();
    let shell = app.session.tick();
    assert_eq!(shell, [Shell::Render]);
    assert_eq!(app.titles(), ["Call the bank"]);
}

#[test]
fn undo_takes_back_the_last_change_and_says_so() {
    let mut app = App::new();
    app.add("Buy milk");
    let shell = app.send(Event::Undo);
    assert!(!said(&shell).is_empty());
    assert!(app.titles().is_empty());
    assert_eq!(app.view().focus, None);
}

#[test]
fn opening_a_place_lists_what_it_holds_with_nothing_in_hand() {
    let mut app = App::new();
    app.add("Buy milk");
    app.send(Event::Open(lumenna_records::places::Place::Trash));
    let view = app.view();
    assert_eq!(view.title, "Trash");
    assert!(view.list.unwrap().items.is_empty());
    assert_eq!(view.focus, None);
}

#[test]
fn putting_a_task_in_a_block_asks_how_long_once_the_block_is_picked() {
    let mut app = App::new();
    let elsewhere = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    elsewhere
        .add_block(lumenna_host::NewBlock {
            title: "Deep work".to_owned(),
            at: "09:00".to_owned(),
            minutes: 120,
            date: Some("tomorrow".to_owned()),
            kind: "work".to_owned(),
            ..lumenna_host::NewBlock::default()
        })
        .unwrap();
    app.add("Write the report");

    app.send(Event::Run(vec![ActionKind::PutInBlock]));
    let asking = app.view().asking.unwrap();
    assert!(matches!(asking.question, lumenna_records::Question::Pick { length: Some(_), .. }));
    let block = asking.choices.unwrap().choices[0].id.clone();

    app.send(Event::Answer(Answer::Picked { id: block, length: None }));
    let asking = app.view().asking.expect("the length is asked next");
    assert!(matches!(asking.question, lumenna_records::Question::Text { .. }));

    let shell = app.send(Event::Answer(Answer::Text { text: "45m".to_owned() }));
    assert_eq!(app.view().asking, None);
    assert!(said(&shell).iter().any(|s| s.contains("Deep work")), "{shell:?}");
}

#[test]
fn a_pick_with_nothing_to_offer_closes_and_says_why() {
    let mut app = App::new();
    app.add("Write the report");
    let shell = app.send(Event::Run(vec![ActionKind::PutInBlock]));
    assert_eq!(app.view().asking, None);
    assert_eq!(said(&shell).len(), 1, "{shell:?}");
    assert!(said(&shell)[0].contains("no work blocks"), "{shell:?}");
}

#[test]
fn a_filter_typed_replaces_the_places_query_until_the_person_goes_elsewhere() {
    let mut app = App::new();
    app.add("Buy milk");
    app.add("Call the bank p1");
    app.send(Event::Filter("p1".to_owned()));
    assert_eq!(app.titles(), ["Call the bank"]);
    assert_eq!(app.view().focus, Some(app.id_of("Call the bank")));
    app.send(Event::Filter("due before".to_owned()));
    let list = app.view().list.unwrap();
    assert!(list.refusal.is_some(), "a filter still being typed says why it does not read");
    assert_eq!(app.titles(), ["Call the bank"], "and the rows of the last that did stay");
    app.send(Event::Open(lumenna_records::places::Place::Tasks));
    assert_eq!(app.titles().len(), 2);
    assert_eq!(app.view().query, "");
}

/// The app, sent `events` before the store has been read, once it has been.
fn before_the_store(lumenna: Arc<Lumenna>, events: impl IntoIterator<Item = Event>) -> Session<StandIn> {
    let (store, worker) = Store::new(lumenna);
    let session = Session { stack: stack(&store, StandIn(Asked::default())), store, later: Arc::default() };
    for event in std::iter::once(Event::Start).chain(events) {
        session.stack.update(event, session.later());
    }
    std::thread::spawn(move || futures::executor::block_on(worker.run()));
    session.settle();
    session
}

#[test]
fn today_and_the_weeks_opened_before_the_store_has_been_read_open_on_now_and_today_once_it_is() {
    use lumenna_records::places::Place;
    let today = jiff::ZonedDateTime::now().date();
    let opened = |place: Place| {
        let dir = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(dir.path().join("profile").to_str().unwrap()).unwrap();
        let early = before_the_store(Arc::clone(&lumenna), [Event::Open(place.clone())]).view().focus;
        let (session, _) = Session::new(lumenna, StandIn(Asked::default()));
        session.send(Event::Open(place));
        (early, session.view().focus)
    };
    assert_eq!(opened(Place::Weeks), (Some(today.to_string()), Some(today.to_string())));
    let (early, after) = opened(Place::Today);
    assert_eq!(early, after, "on now either way");
    assert_ne!(early.as_deref(), Some("summary"), "and not on the day's summary");
}

#[test]
fn a_filter_typed_before_the_store_has_been_read_is_the_lists_once_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(dir.path().join("profile").to_str().unwrap()).unwrap();
    lumenna.add_task("Buy milk").unwrap();
    lumenna.add_task("Call the bank p1").unwrap();
    let session = before_the_store(lumenna, [Event::Open(lumenna_records::places::Place::Tasks), Event::Filter("p1".to_owned())]);
    let list = session.view().list.unwrap();
    assert_eq!(list.items.iter().map(|item| item.row.title.as_str()).collect::<Vec<_>>(), ["Call the bank"]);
}

#[test]
fn a_place_gone_back_to_has_the_row_in_hand_and_the_filter_it_was_left_with() {
    use lumenna_records::places::Place;
    let mut app = App::new();
    app.add("Buy milk");
    app.add("Call the bank p1");
    app.add("Write to the council p1");
    app.send(Event::Open(Place::Tasks));
    app.send(Event::Filter("p1".to_owned()));
    let council = app.id_of("Write to the council");
    app.send(Event::Focus(council.clone()));
    app.send(Event::Open(Place::Today));
    assert_ne!(app.view().place, Some(Place::Tasks));
    app.send(Event::Open(Place::Tasks));
    assert_eq!(app.view().query, "p1", "the filter it was left with");
    assert_eq!(app.titles(), ["Call the bank", "Write to the council"]);
    assert_eq!(app.view().focus, Some(council), "and the row in hand");
    // Opening the place shown again, as a screen coming back to the front does, keeps both.
    app.send(Event::Open(Place::Tasks));
    assert_eq!(app.view().query, "p1");
}

#[test]
fn a_tick_after_a_change_has_been_taken_in_finds_nothing_new() {
    let app = App::new();
    let elsewhere = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    elsewhere
        .add_block(lumenna_host::NewBlock {
            title: "Commute".to_owned(),
            at: "08:00".to_owned(),
            minutes: 60,
            date: Some("today".to_owned()),
            kind: "break".to_owned(),
            ..lumenna_host::NewBlock::default()
        })
        .unwrap();
    assert_eq!(app.session.tick(), [Shell::Render]);
    assert!(app.session.tick().is_empty());
    assert!(app.session.tick().is_empty());
}

fn block(app: &mut App, title: &str, at: &str, date: &str, repeat: Option<&str>) {
    Lumenna::open(app.profile.to_str().unwrap())
        .unwrap()
        .add_block(lumenna_host::NewBlock {
            title: title.to_owned(),
            at: at.to_owned(),
            minutes: 60,
            date: Some(date.to_owned()),
            kind: "work".to_owned(),
            repeat: repeat.map(str::to_owned),
            ..lumenna_host::NewBlock::default()
        })
        .unwrap();
    app.session.tick();
}

fn day_keys(app: &App) -> Vec<String> {
    app.view().day.unwrap().items.into_iter().filter(|i| !i.hidden).map(|i| i.key).collect()
}

#[test]
fn today_opens_on_now_the_first_time() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.send(Event::Open(Place::Today));
    let view = app.view();
    let day = view.day.unwrap();
    assert!(day.today);
    let opening = day.items.iter().find(|i| i.kind == lumenna_app::DayKind::Now || i.block.as_ref().is_some_and(|b| b.when == "now"));
    assert_eq!(view.focus, Some(opening.map_or_else(|| "summary".to_owned(), |i| i.key.clone())));
    assert!(view.list.is_none());
}

#[test]
fn the_next_day_is_shown_with_its_summary_in_hand_and_its_heading_said() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.send(Event::Open(Place::Today));
    let shell = app.send(Event::Day(DayMove::Next));
    let day = app.view().day.unwrap();
    assert!(!day.today);
    assert!(shell.iter().any(|s| matches!(s, Shell::Heading(summary) if summary.starts_with("1 block"))), "{shell:?}");
    assert!(day_keys(&app).iter().any(|k| k.starts_with("block:")));
    assert_eq!(app.view().focus.as_deref(), Some("summary"));
    app.send(Event::Day(DayMove::Today));
    assert!(app.view().day.unwrap().today);
}

#[test]
fn go_to_day_asks_for_a_day_and_keeps_one_it_cannot_read_in_the_question() {
    let mut app = App::new();
    app.send(Event::Open(Place::Tasks));
    app.send(Event::Day(DayMove::Ask));
    let asking = app.view().asking.unwrap();
    assert!(matches!(asking.question, lumenna_records::Question::Text { .. }));
    app.send(Event::Answer(Answer::Text { text: "the twelfth of never".to_owned() }));
    assert!(app.view().asking.unwrap().refusal.is_some());
    app.send(Event::Answer(Answer::Text { text: "tomorrow".to_owned() }));
    let view = app.view();
    assert_eq!(view.asking, None);
    assert_eq!(view.place, Some(Place::Today));
    assert!(!view.day.unwrap().today);
}

#[test]
fn go_to_day_says_it_asks_for_a_day_and_which_a_calendar_opens_on() {
    let mut app = App::new();
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Next));
    app.send(Event::Day(DayMove::Ask));
    let tomorrow = jiff::ZonedDateTime::now().date().tomorrow().unwrap().to_string();
    assert_eq!(app.view().asking.unwrap().day, Some(tomorrow.clone()), "the day shown");
    // Picked from a calendar: its ISO date is the answer.
    app.send(Event::Answer(Answer::Text { text: tomorrow }));
    assert_eq!(app.view().asking, None);
    // Any other question asks for no day.
    app.send(Event::Open(Place::Tasks));
    app.send(sidebar_action(&app, "Projects", ActionKind::New));
    let asking = app.view().asking.expect("a new project's name");
    assert_eq!(asking.day, None);
}

#[test]
fn a_blocks_day_opens_from_anywhere_with_that_block_in_hand_and_lands_there() {
    let mut app = App::new();
    let date = jiff::ZonedDateTime::now().date().checked_add(jiff::Span::new().days(3)).unwrap().to_string();
    block(&mut app, "Deep work", "09:00", &date, None);
    block(&mut app, "Admin", "14:00", &date, None);
    app.send(Event::Day(DayMove::Ask));
    app.send(Event::Answer(Answer::Text { text: date.clone() }));
    let admin = app.view().day.unwrap().items.into_iter().find(|i| i.block.as_ref().is_some_and(|b| b.title == "Admin")).unwrap();
    let (key, series) = (admin.key, admin.block.unwrap().series);
    app.send(Event::Open(Place::Tasks));
    let (landing, went) = (app.view().landing, app.view().went);
    // As a reminder names it: the series and the occurrence's day.
    let shell = app.send(Event::ShowBlock { series, date });
    let view = app.view();
    assert_eq!(view.place, Some(Place::Today));
    assert!(!view.day.unwrap().today);
    assert_eq!(view.focus, Some(key));
    assert!(view.landing > landing);
    // From a list of reminders due, focus is in no list of the day's: it goes there all the same.
    assert_eq!(view.went, went + 1);
    assert!(shell.iter().any(|s| matches!(s, Shell::Heading(summary) if summary.starts_with("2 blocks"))), "{shell:?}");
}

#[test]
fn a_block_with_a_sitting_folds_it_away() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.add("Write the report");
    app.send(Event::Run(vec![ActionKind::PutInBlock]));
    let id = app.view().asking.unwrap().choices.unwrap().choices[0].id.clone();
    app.send(Event::Answer(Answer::Picked { id, length: None }));
    app.send(Event::Answer(Answer::Text { text: String::new() }));
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Next));
    let keys = day_keys(&app);
    let block = keys.iter().find(|k| k.starts_with("block:")).unwrap().clone();
    assert!(keys.iter().any(|k| k.starts_with("sitting:")));
    app.send(Event::Focus(block.clone()));
    app.send(Event::Run(vec![ActionKind::Collapse]));
    assert!(!day_keys(&app).iter().any(|k| k.starts_with("sitting:")));
    assert_eq!(app.view().focus, Some(block));
}

#[test]
fn the_blocks_list_every_series_with_its_actions() {
    let mut app = App::new();
    block(&mut app, "Gym", "07:00", "tomorrow", Some("every weekday"));
    app.send(Event::Open(Place::Blocks));
    let items = app.items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].row.title, "Gym");
    let list = app.view().list.unwrap();
    assert!(items[0].actions.iter().any(|at| list.offered[*at as usize].kind == ActionKind::Delete));
    assert_eq!(app.view().focus, Some(items[0].row.id.clone()));
}

#[test]
fn the_details_follow_the_task_in_hand_and_keep_typing_through_a_change_elsewhere() {
    let mut app = App::new();
    app.add("Write report");
    let id = app.id_of("Write report");
    let details = app.view().details.expect("the task in hand's details");
    assert_eq!(details.fields.title, "Write report");
    assert!(!details.dirty);

    app.send(Event::Details(DetailsEvent::Field { key: "title".to_owned(), value: "Write the report".to_owned() }));
    assert!(app.view().details.unwrap().dirty);
    // Another device sets its priority meanwhile.
    let elsewhere = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    elsewhere.edit_task(&id, lumenna_records::types::TaskEdit { priority: Some(1), ..Default::default() }).unwrap();
    app.session.tick();
    let details = app.view().details.unwrap();
    assert_eq!(details.fields.title, "Write the report", "the typing is kept");

    let shell = app.send(Event::Details(DetailsEvent::Save));
    assert!(!said(&shell).is_empty());
    let details = app.view().details.unwrap();
    assert!(!details.dirty);
    assert_eq!(details.task.title, "Write the report");
    assert_eq!(details.fields.priority, 1, "the edit elsewhere holds: only the title was sent");
}

#[test]
fn notes_typed_while_another_device_adds_to_them_are_saved_beside_what_it_added() {
    let mut app = App::new();
    app.add("Write report");
    let id = app.id_of("Write report");
    let elsewhere = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let notes = |text: &str| lumenna_records::types::TaskEdit { notes: Some(text.to_owned()), ..Default::default() };
    elsewhere.edit_task(&id, notes("Read the sources.")).unwrap();
    app.session.tick();

    let typed = "Read the sources. Ask Sam for figures.";
    app.send(Event::Details(DetailsEvent::Field { key: "notes".to_owned(), value: typed.to_owned() }));
    elsewhere.edit_task(&id, notes("First, an outline.\nRead the sources.")).unwrap();
    app.session.tick();
    app.send(Event::Details(DetailsEvent::Save));
    assert_eq!(app.view().details.unwrap().task.notes, format!("First, an outline.\n{typed}"));

    // Given whole, with nothing to say what they were typed over, they are put in its place.
    elsewhere.edit_task(&id, notes("Done.")).unwrap();
    app.session.tick();
    assert_eq!(app.view().details.unwrap().task.notes, "Done.");
}

#[test]
fn saving_details_with_nothing_changed_says_so() {
    let mut app = App::new();
    app.add("Write report");
    let shell = app.send(Event::Details(DetailsEvent::Save));
    assert_eq!(said(&shell), ["Nothing changed"]);
}

#[test]
fn quick_add_reads_back_the_line_and_puts_a_completion_in_at_the_cursor() {
    let mut app = App::new();
    app.send(Event::Typing(Typing::Open));
    assert_eq!(app.view().line.unwrap().text, "");
    app.send(Event::Typing(Typing::Text { text: "Call Sam tomorrow p1".to_owned(), cursor: 20 }));
    let line = app.view().line.unwrap();
    assert!(line.readback.contains("Call Sam"), "{}", line.readback);
    assert!(!line.has_errors);

    app.send(Event::Typing(Typing::Text { text: "Call #Inb tomorrow".to_owned(), cursor: 9 }));
    let line = app.view().line.unwrap();
    let at = line.offer.candidates.iter().position(|c| c.text.contains("Inbox")).expect("the Inbox is offered");
    app.send(Event::Typing(Typing::Choose(u32::try_from(at).unwrap())));
    let line = app.view().line.unwrap();
    assert!(line.text.starts_with("Call #Inbox"), "{}", line.text);
    assert!(line.text.ends_with("tomorrow"));
}

#[test]
fn quick_add_makes_a_block_from_a_line_that_starts_with_block_reading_it_back_first() {
    let mut app = App::new();
    app.send(Event::Clock(lumenna_records::proposals::TimeStyle::TwelveHour));
    app.send(Event::Typing(Typing::Open));
    let line = "block \"Deep work\" 9-11am tomorrow weekdays";
    app.send(Event::Typing(Typing::Text { text: line.to_owned(), cursor: u32::try_from(line.len()).unwrap() }));
    let view = app.view().line.unwrap();
    assert_eq!(view.readback, "New block Deep work, 9:00 AM to 11:00 AM, tomorrow, every weekday");
    assert!(!view.has_errors);
    // In the person's clock, as every other time the app says.
    app.send(Event::Clock(lumenna_records::proposals::TimeStyle::TwentyFourHour));
    app.send(Event::Typing(Typing::Text { text: line.to_owned(), cursor: u32::try_from(line.len()).unwrap() }));
    assert_eq!(app.view().line.unwrap().readback, "New block Deep work, 09:00 to 11:00, tomorrow, every weekday");
    app.send(Event::Clock(lumenna_records::proposals::TimeStyle::TwelveHour));
    let shell = app.send(Event::QuickAdd(line.to_owned()));
    assert!(said(&shell).iter().any(|s| s.starts_with("Added block Deep work")), "{shell:?}");
    app.send(Event::Open(Place::Blocks));
    let blocks: Vec<String> = app.view().list.unwrap().items.into_iter().map(|i| i.row.title).collect();
    assert_eq!(blocks, ["Deep work"]);

    app.send(Event::Typing(Typing::Text { text: "block Deep work".to_owned(), cursor: 15 }));
    let view = app.view().line.unwrap();
    assert!(view.has_errors);
    assert!(view.readback.contains("say when it runs"), "{}", view.readback);
}

fn field(app: &mut App, key: &str, value: &str) {
    app.send(Event::Block(BlockEvent::Field { key: key.to_owned(), value: value.to_owned() }));
}

#[test]
fn a_new_block_is_added_from_its_form_and_is_in_hand_in_the_blocks_list() {
    let mut app = App::new();
    app.send(Event::Open(Place::Blocks));
    app.send(Event::Block(BlockEvent::New { start: None, minutes: None }));
    let form = app.view().block_form.expect("the form is open");
    assert_eq!(form.heading, "New Block");
    assert_eq!(form.yes, "Add");
    assert!(form.fields.iter().any(|f| f.key == "date"));
    field(&mut app, "title", "Gym");
    field(&mut app, "start", "07:00");
    field(&mut app, "date", "tomorrow");
    let shell = app.send(Event::Block(BlockEvent::Save));
    assert!(app.view().block_form.is_none());
    assert!(said(&shell).iter().any(|s| s.contains("Gym")), "{shell:?}");
    assert_eq!(app.titles(), ["Gym"]);
    assert_eq!(app.view().focus, Some(app.items()[0].row.id.clone()));
}

#[test]
fn a_blocks_flags_follow_its_kind_and_a_length_that_does_not_read_is_refused_in_the_form() {
    let mut app = App::new();
    app.send(Event::Block(BlockEvent::New { start: None, minutes: None }));
    assert!(app.view().block_form.unwrap().values.accepts_tasks);
    field(&mut app, "kind", "break");
    let values = app.view().block_form.unwrap().values;
    assert!(!values.accepts_tasks);
    assert_eq!(values.kind, "break");
    field(&mut app, "title", "Lunch");
    field(&mut app, "minutes", "soon");
    app.send(Event::Block(BlockEvent::Save));
    let form = app.view().block_form.expect("still open");
    assert!(form.refusal.is_some());
}

#[test]
fn a_new_blocks_start_follows_the_day_typed_until_the_person_sets_one() {
    let mut app = App::new();
    app.send(Event::Block(BlockEvent::New { start: None, minutes: None }));
    field(&mut app, "date", "tomorrow");
    assert_eq!(app.view().block_form.unwrap().values.start, "08:00");
    field(&mut app, "start", "18:15");
    field(&mut app, "date", "next week");
    assert_eq!(app.view().block_form.unwrap().values.start, "18:15");
}

#[test]
fn a_repeating_block_asks_which_occurrences_and_one_days_form_changes_that_day_alone() {
    let mut app = App::new();
    block(&mut app, "Standup", "09:00", "tomorrow", Some("every day"));
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Next));
    let key = day_keys(&app).into_iter().find(|k| k.starts_with("block:")).unwrap();
    app.send(Event::Focus(key.clone()));
    app.send(Event::Run(vec![ActionKind::Edit]));
    let asking = app.view().asking.expect("which occurrences");
    let lumenna_records::Question::Choose { answers, .. } = asking.question else { panic!() };
    assert_eq!(answers[0].title, "Tomorrow Only", "Title Case, the day keeping its own capitals");
    app.send(Event::Answer(Answer::Picked { id: "day".to_owned(), length: None }));
    let form = app.view().block_form.expect("one day's form");
    assert_eq!(form.heading, "Change Standup, This Day Only");
    assert!(!form.fields.iter().any(|f| f.key == "repeat"));
    assert_eq!(form.second_column, None);
    field(&mut app, "minutes", "15");
    app.send(Event::Block(BlockEvent::Save));
    assert!(app.view().block_form.is_none());
    let day = app.view().day.unwrap();
    let block = day.items.iter().find(|i| i.key == key).and_then(|i| i.block.clone()).unwrap();
    assert_eq!(block.duration_mins, 15);
    assert!(block.changed_for_this_day);
    assert_eq!(app.view().focus, Some(key));
}

#[test]
fn plan_the_day_proposes_each_task_checked_and_a_partial_apply_proposes_again() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.add("Write report p1");
    app.add("Buy milk");
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Next));
    let shell = app.send(day_action(&app, ActionKind::PlanDay));
    let proposal = app.view().proposal.expect("the screen is open");
    assert!(proposal.ready);
    assert_eq!(proposal.changes.len(), 2, "{proposal:?}");
    assert!(proposal.changes.iter().all(|c| c.checked));
    assert!(said(&shell).contains(&proposal.announcement.as_str()), "the whole proposal is said");
    let milk = proposal.changes.iter().position(|c| c.sentence.contains("Buy milk")).unwrap();

    app.send(Event::Proposal(ProposalEvent::Check { index: u32::try_from(milk).unwrap(), on: false }));
    assert!(!app.view().proposal.unwrap().changes[milk].checked);
    let shell = app.send(Event::Proposal(ProposalEvent::Apply));
    assert!(!said(&shell).is_empty());
    // Buy milk turned down for that block: nothing else to propose, so the screen closes.
    assert!(app.view().proposal.is_none(), "{:?}", app.view().proposal);
    let sittings: Vec<_> = app.view().day.unwrap().items.into_iter().filter_map(|i| i.sitting).map(|s| s.title).collect();
    assert_eq!(sittings, ["Write report"]);
}

#[test]
fn a_sitting_moves_up_and_down_its_block_and_one_not_started_is_skipped_and_planned_again() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.add("Write report");
    app.add("Buy milk");
    {
        let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
        let block = host.list_blocks().unwrap().rows[0].id.clone();
        let tasks = host.list_tasks("").unwrap();
        for title in ["Write report", "Buy milk"] {
            let task = tasks.rows.iter().find(|r| r.title == title).unwrap().id.clone();
            host.assign(&task, &block, Some("tomorrow".to_owned()), None).unwrap();
        }
    }
    app.session.tick();
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Next));
    // Each sitting's row, its actions in short as the day offers them.
    let sittings = |app: &App| -> Vec<lumenna_app::DayItem> {
        app.view().day.unwrap().items.into_iter().filter(|i| i.sitting.is_some()).collect()
    };
    let title = |item: &lumenna_app::DayItem| item.sitting.as_ref().unwrap().title.clone();
    let status = |item: &lumenna_app::DayItem| item.sitting.as_ref().unwrap().status.clone();
    let kinds = |item: &lumenna_app::DayItem| item.offered.iter().map(|a| a.kind).collect::<Vec<_>>();
    let act = |item: &lumenna_app::DayItem, kind| Event::ActOn(ActingOn::Row(item.key.clone()), short(&item.offered, kind));
    let [first, second] = <[_; 2]>::try_from(sittings(&app)).unwrap();
    assert_eq!((title(&first).as_str(), title(&second).as_str()), ("Write report", "Buy milk"));
    assert!(kinds(&first).contains(&ActionKind::MoveDown) && !kinds(&first).contains(&ActionKind::MoveUp));
    assert!(kinds(&second).contains(&ActionKind::MoveUp) && !kinds(&second).contains(&ActionKind::MoveDown));

    let shell = app.send(act(&second, ActionKind::MoveUp));
    assert!(said(&shell).contains(&"Moved Buy milk up"), "{shell:?}");
    let titles: Vec<_> = sittings(&app).iter().map(title).collect();
    assert_eq!(titles, ["Buy milk", "Write report"]);

    let milk = sittings(&app).remove(0);
    let shell = app.send(act(&milk, ActionKind::Skip));
    assert!(said(&shell).contains(&"Skipped Buy milk"), "{shell:?}");
    let milk = sittings(&app).remove(0);
    assert_eq!(status(&milk), "skipped");
    assert!(!kinds(&milk).contains(&ActionKind::Skip));
    assert_eq!(short(&milk.offered, ActionKind::Unskip).title, "Plan Again");
    app.send(act(&milk, ActionKind::Unskip));
    assert_eq!(status(&sittings(&app).remove(0)), "planned");
}

#[test]
fn history_lists_what_was_done_newest_first_and_its_rows_are_tasks_with_details() {
    let mut app = App::new();
    app.add("Buy milk");
    app.add("Call the bank");
    app.send(Event::Open(Place::Tasks));
    let tasks = app.view().list.unwrap();
    let milk = tasks.items.iter().find(|i| i.row.title == "Buy milk").unwrap();
    let done = milk.actions.iter().map(|at| tasks.offered[*at as usize].clone()).find(|o| o.kind == ActionKind::MarkDone).unwrap();
    app.send(Event::ActOn(ActingOn::Row(milk.row.id.clone()), done));
    app.send(Event::Open(Place::History));
    let view = app.view();
    let list = view.list.unwrap();
    assert_eq!(list.announcement, "1 task done in the last two weeks");
    let row = &list.items[0].row;
    assert_eq!(row.title, "Buy milk");
    assert_eq!(row.due.as_deref(), Some("completed today"));
    assert!(row.due_time.is_some());
    assert_eq!(row.checked, Some(true));
    let offered = |at: &u32| list.offered[*at as usize].kind;
    assert!(list.items[0].actions.iter().any(|at| offered(at) == ActionKind::MarkNotDone), "a task's own actions");
    assert_eq!(view.details.map(|d| d.task.title), Some("Buy milk".to_owned()), "the details show it");
    let sidebar = app.view().sidebar;
    let at = |title: &str| sidebar.iter().position(|e| e.title == title).unwrap();
    assert_eq!(at("Review"), at("Blocks") + 1, "after Blocks");
    assert_eq!(at("History"), at("Review") + 1, "beside Trash, after the review");
    assert_eq!(at("Trash"), at("History") + 2, "the time report between");
}

#[test]
fn a_saved_filters_query_is_asked_in_the_filter_language_and_its_name_is_not() {
    let mut app = App::new();
    app.send(sidebar_action(&app, "Saved Filters", ActionKind::New));
    assert_eq!(app.view().asking.unwrap().syntax, None, "its name first");
    app.send(Event::Answer(Answer::Text { text: "Urgent".to_owned() }));
    assert_eq!(app.view().asking.unwrap().syntax, Some(lumenna_records::Syntax::Filter), "then its query");
    app.send(Event::Answer(Answer::Text { text: "p1".to_owned() }));
    app.send(sidebar_action(&app, "Urgent", ActionKind::ChangeQuery));
    assert_eq!(app.view().asking.unwrap().syntax, Some(lumenna_records::Syntax::Filter));
    let task_filter = lumenna_records::block_form().into_iter().find(|f| f.key == "task_filter").unwrap();
    assert_eq!(task_filter.syntax, Some(lumenna_records::Syntax::Filter), "a block's Tasks from");
}

#[test]
fn a_label_merged_from_its_place_and_a_filter_requeried_follow_to_the_place_by_its_name() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_filter("Urgent", "p1").unwrap();
    app.session.tick();
    app.add("Call the bank @cals");
    app.add("Call home @calls");
    app.send(Event::Open(app.place("cals")));
    app.send(sidebar_action(&app, "cals", ActionKind::MergeInto));
    let choices = app.view().asking.expect("the pick").choices.expect("what it offers");
    let calls = choices.choices.iter().find(|c| c.title == "calls").expect("calls is offered");
    app.send(Event::Answer(Answer::Picked { id: calls.id.clone(), length: None }));
    assert_eq!(app.view().place, Some(app.place("calls")), "named, though the pick answered by identifier");

    app.send(sidebar_action(&app, "Urgent", ActionKind::ChangeQuery));
    app.send(Event::Answer(Answer::Text { text: "p2".to_owned() }));
    assert!(matches!(app.view().place, Some(Place::Filter { name, query, .. }) if name == "Urgent" && query == "p2"));
}

#[test]
fn closing_a_proposal_makes_nothing() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.add("Write report");
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Next));
    app.send(day_action(&app, ActionKind::PlanDay));
    app.send(Event::Proposal(ProposalEvent::Close));
    assert!(app.view().proposal.is_none());
    assert!(app.view().day.unwrap().items.iter().all(|i| i.sitting.is_none()));
}

/// The sidebar row `place`'s action of `kind`, handed back in short on that row, as a shell does.
fn sidebar_action(app: &App, place: &str, kind: ActionKind) -> Event {
    let entry = app.view().sidebar.into_iter().find(|e| e.text.starts_with(place)).expect("the place");
    let action = entry.offered.into_iter().find(|a| a.kind == kind).expect("the place's action");
    Event::ActOn(ActingOn::Held(lumenna_app::Side::Sidebar, entry.key), action)
}

/// The day shown's own action of `kind`, handed back in short.
fn day_action(app: &App, kind: ActionKind) -> Event {
    Event::ActOn(ActingOn::Day, short(&app.view().day.unwrap().offered, kind))
}

#[test]
fn renaming_a_project_goes_to_it_and_deleting_it_goes_to_tasks() {
    let mut app = App::new();
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Work", None).unwrap();
    app.session.tick();
    app.send(sidebar_action(&app, "Work", ActionKind::Rename));
    app.send(Event::Answer(Answer::Text { text: "Office".to_owned() }));
    assert_eq!(app.view().place, Some(app.place("Office")));
    app.send(sidebar_action(&app, "Office", ActionKind::Delete));
    app.send(Event::Answer(Answer::Picked { id: "keep".to_owned(), length: None }));
    assert_eq!(app.view().place, Some(Place::Tasks));
}

#[test]
fn a_change_made_from_the_sidebar_lands_there_on_the_row_now_in_its_place_not_in_the_main_list() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Garden", None).unwrap();
    store.add_project("Work", None).unwrap();
    app.session.tick();
    let keys: Vec<String> = app.view().sidebar.iter().map(|e| e.key.clone()).collect();
    let garden = app.view().sidebar.into_iter().find(|e| e.title == "Garden").unwrap();
    let at = keys.iter().position(|k| *k == garden.key).unwrap();
    app.send(Event::Hold(lumenna_app::Side::Sidebar, garden.key.clone()));
    let (main, side) = (app.view().landing, app.view().sidebar_held.landing);
    app.send(sidebar_action(&app, "Garden", ActionKind::Delete));
    app.send(Event::Answer(Answer::Picked { id: "keep".to_owned(), length: None }));
    let view = app.view();
    assert!(view.sidebar.iter().all(|e| e.title != "Garden"));
    // The row now where Garden was is in hand there, and focus is the sidebar's to move.
    assert_eq!(view.sidebar_held.focus.as_deref(), Some(view.sidebar[at].key.as_str()));
    assert!(view.sidebar_held.landing > side);
    assert_eq!(view.landing, main, "the main list's row moved on quietly");
    // Doing anything else hands landing back to the main list: a task added lands there.
    app.send(Event::QuickAdd("Buy milk".to_owned()));
    assert!(app.view().landing > main);
    assert_eq!(app.view().sidebar_held.landing, view.sidebar_held.landing);
}

#[test]
fn a_shell_that_writes_sentence_case_gets_its_headings_buttons_and_answers_in_it() {
    let mut app = App::new();
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Work", None).unwrap();
    app.session.tick();
    let heading = |app: &App| app.view().sidebar.into_iter().find(|e| e.key() == "group:Filters").unwrap().title;
    assert_eq!(heading(&app), "Saved Filters");
    app.send(Event::Capitals(lumenna_app::Capitals::Sentence));
    assert_eq!(heading(&app), "Saved filters");

    // The question a delete asks, in the core's capitals and then the shell's: the same answers,
    // each in sentence case, and nothing the core marks as a name changed.
    app.send(Event::Capitals(lumenna_app::Capitals::Title));
    app.send(sidebar_action(&app, "Work", ActionKind::Delete));
    let Some(Question::Choose { answers: titled, .. }) = app.view().asking.map(|a| a.question) else { panic!("a choice of answers") };
    app.send(Event::Capitals(lumenna_app::Capitals::Sentence));
    let Some(Question::Choose { answers, .. }) = app.view().asking.map(|a| a.question) else { panic!("a choice of answers") };
    let expected: Vec<String> = titled.iter().map(|a| lumenna_records::sentence_case(a.title.clone())).collect();
    assert_eq!(answers.iter().map(|a| a.title.clone()).collect::<Vec<_>>(), expected);
    assert!(titled.iter().zip(&answers).any(|(t, s)| t.title != s.title), "some answer had a capital to lose");
}

#[test]
fn a_new_saved_filter_asks_its_name_then_its_query_and_goes_to_it() {
    let mut app = App::new();
    let new = app
        .view()
        .sidebar
        .into_iter()
        .find_map(|e| {
            let key = e.key.clone();
            e.offered.into_iter().find(|a| a.kind == ActionKind::New && a.subject == lumenna_records::Subject::Filter).map(|a| (key, a))
        })
        .unwrap();
    app.send(Event::ActOn(ActingOn::Held(lumenna_app::Side::Sidebar, new.0), new.1));
    let lumenna_records::Question::Text { label, .. } = app.view().asking.unwrap().question else { panic!() };
    assert_eq!(label, "Name");
    app.send(Event::Answer(Answer::Text { text: "Urgent".to_owned() }));
    let lumenna_records::Question::Text { label, .. } = app.view().asking.unwrap().question else { panic!() };
    assert_eq!(label, "Query");
    app.send(Event::Answer(Answer::Text { text: "p1".to_owned() }));
    assert_eq!(app.view().asking, None);
    assert_eq!(app.view().place, Some(app.place("Urgent")));
}

#[test]
fn a_blocks_reminders_list_keeps_a_phrase_it_cannot_read_in_its_question() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.send(Event::Open(Place::Blocks));
    app.send(Event::Run(vec![ActionKind::Reminders]));
    let list = app.view().reminders.expect("the list is open");
    assert_eq!(list.announcement, "1 reminder, the defaults");
    app.send(Event::ActOn(ActingOn::Reminders, list.offered[0].clone()));
    app.send(Event::Answer(Answer::Text { text: "when it feels right".to_owned() }));
    assert!(app.view().asking.unwrap().refusal.unwrap().contains("is not a reminder"));
    app.send(Event::Answer(Answer::Text { text: "10m after end".to_owned() }));
    assert_eq!(app.view().asking, None);
    assert_eq!(app.view().reminders.unwrap().announcement, "1 reminder");
    app.send(Event::CloseReminders);
    assert!(app.view().reminders.is_none());
}

fn setting(app: &App, key: &str) -> lumenna_app::settings::SettingView {
    app.view().settings.unwrap().settings.into_iter().find(|s| s.setting.key == key).unwrap()
}

#[test]
fn a_setting_applies_and_one_refused_stays_as_typed_beside_why() {
    let mut app = App::new();
    app.send(Event::Settings(SettingsEvent::Open));
    assert_eq!(setting(&app, "day-start").typed, "08:00");
    app.send(Event::Settings(SettingsEvent::Type { key: "day-start".to_owned(), value: "07:".to_owned() }));
    assert_eq!(setting(&app, "day-start").typed, "07:");
    let shell = app.send(Event::Settings(SettingsEvent::Set { key: "day-start".to_owned(), value: "07:00".to_owned() }));
    assert!(!said(&shell).is_empty());
    let day_start = setting(&app, "day-start");
    assert_eq!(day_start.setting.value, "07:00");
    assert_eq!(day_start.problem, None);
    app.send(Event::Settings(SettingsEvent::Set { key: "day-end".to_owned(), value: "teatime".to_owned() }));
    let day_end = setting(&app, "day-end");
    assert_eq!(day_end.typed, "teatime");
    assert!(day_end.problem.is_some());
}

/// The settings page `id`, as the app shows it.
fn page(app: &App, id: &str) -> lumenna_records::fields::SettingsPage {
    app.view().settings.unwrap().pages.into_iter().find(|page| page.id == id).expect("the page is listed")
}

#[test]
fn calendars_are_read_again_as_the_minutes_pass_with_no_other_device_to_sync_with() {
    let mut app = App::new();
    app.session.tick();
    assert!(app.network().is_empty(), "there is none to read");
    let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    host.keep_accounts_with(|| Some(vec![7; 32]));
    host.act_online_now(lumenna_records::calendars::add(), Answer::Text { text: published() }).unwrap();
    // The app opened again asks as it takes the store in, and not again until another minute.
    let asked = Asked::default();
    let (session, _) = Session::new(host, StandIn(asked.clone()));
    session.tick();
    let requests: Vec<NetworkRequest> = asked.0.lock().unwrap().iter().map(|(_, request, _)| request.clone()).collect();
    assert_eq!(requests, [NetworkRequest::ReadCalendars]);
}

#[test]
fn what_the_device_itself_holds_is_offered_only_where_its_platform_hands_it_over() {
    let mut app = App::new();
    app.send(Event::Settings(SettingsEvent::Open));
    let heading = |app: &App| {
        let entry = app.view().sidebar.into_iter().find(|entry| entry.text.starts_with("Calendars")).unwrap();
        entry.offered.into_iter().map(|offered| offered.title).collect::<Vec<_>>()
    };
    assert_eq!(heading(&app), ["Add Calendar", "Add Calendar Account"]);
    app.send(Event::Abilities(lumenna_app::Abilities { calendars: true, contacts: true, reminders: true, ..lumenna_app::Abilities::default() }));
    assert_eq!(heading(&app), ["Add Calendar", "Add Calendar Account", "Add Calendars on This Device", "Add Birthdays from Contacts"]);
    let shown = page(&app, "accounts");
    let titles: Vec<&str> = shown.offered.iter().map(|offered| offered.title.as_str()).collect();
    assert_eq!(titles, ["Import from Todoist", "Import from Reminders", "Add Calendar Account", "Add Calendars on This Device", "Add Birthdays from Contacts"]);

    app.network();
    app.send(Event::ActOn(ActingOn::Settings, shown.offered[1].clone()));
    let Question::Confirm { title, .. } = app.view().asking.unwrap().question else { panic!("it asks first") };
    assert_eq!(title, "Import from Reminders?");
    let shell = app.send(Event::Answer(Answer::Yes));
    assert_eq!(said(&shell), ["Reading your reminders"]);
    assert!(matches!(&app.network()[..], [(_, NetworkRequest::Act { .. })]), "read off the store's own thread");
}

#[test]
fn an_account_is_added_from_its_page_the_token_asked_for_and_a_refusal_staying_in_the_question() {
    let mut app = App::new();
    app.send(Event::Settings(SettingsEvent::Open));
    let shown = page(&app, "accounts");
    assert_eq!(shown.lines, ["This device signs in with nothing."]);
    assert_eq!(shown.offered.iter().map(|o| o.title.as_str()).collect::<Vec<_>>(), ["Import from Todoist", "Add Calendar Account"]);
    app.network();
    app.send(Event::ActOn(ActingOn::Settings, shown.offered[0].clone()));
    let asking = app.view().asking.expect("it asks for the token");
    let Question::Text { label, hint, yes, .. } = &asking.question else { panic!("{:?}", asking.question) };
    assert_eq!((label.as_str(), yes.as_str()), ("API token", "Import"));
    assert!(hint.contains("Integrations"), "{hint}");
    assert_eq!((asking.secret, &asking.typed), (true, &None));

    let shell = app.send(Event::Answer(Answer::Text { text: "wrong".to_owned() }));
    assert_eq!(said(&shell), ["Asking Todoist for your tasks"]);
    assert!(app.view().asking.is_some(), "it stays until Todoist has answered");
    let asked = app.network();
    let [(id, NetworkRequest::Act { answer: Answer::Text { text }, .. })] = &asked[..] else { panic!("{asked:?}") };
    assert_eq!(text, "wrong");
    app.answer_network(*id, NetworkAnswer::Acted(Box::new(Err("Todoist did not take that token".to_owned()))));
    let asking = app.view().asking.expect("refused, it stays");
    assert_eq!(asking.refusal.as_deref(), Some("Todoist did not take that token"));
    assert!(asking.secret, "a shell hides what is typed");
    assert_eq!(asking.typed, None, "a token is kept nowhere but sealed");

    app.send(Event::Answer(Answer::Text { text: "right".to_owned() }));
    app.send(Event::Answer(Answer::Text { text: "right".to_owned() }));
    let asked = app.network();
    assert_eq!(asked.len(), 1, "pressed twice, it is sent once");
    let done = lumenna_records::types::Change { changed: true, ..lumenna_records::types::Change::unchanged("Imported 3 tasks from Todoist") };
    app.answer_network(asked[0].0, NetworkAnswer::Acted(Box::new(Ok(done))));
    assert!(app.view().asking.is_none());
}

/// The hooks page's button titled `title`, pressed.
fn press_hooks(app: &mut App, title: &str) -> Vec<Shell> {
    let offered = page(app, "hooks").offered.into_iter().find(|offered| offered.title == title).unwrap_or_else(|| panic!("no {title}"));
    app.send(Event::ActOn(ActingOn::Settings, offered))
}

/// The titles a pick open offers.
fn offered(app: &App) -> Vec<String> {
    app.view().asking.and_then(|asking| asking.choices).expect("a pick is open").choices.into_iter().map(|choice| choice.title).collect()
}

fn answer(app: &mut App, text: &str) -> Vec<Shell> {
    app.send(Event::Answer(Answer::Text { text: text.to_owned() }))
}

/// What a line open asks: its label, what it starts with and its button.
fn line_asked(app: &App) -> (String, String, String) {
    let asking = app.view().asking.expect("something is asked");
    let Question::Text { label, initial, yes, .. } = asking.question else { panic!("{:?}", asking.question) };
    (label, initial, yes)
}

#[test]
fn a_device_that_runs_no_hooks_lists_no_page_of_them() {
    let mut app = App::new();
    app.send(Event::Settings(SettingsEvent::Open));
    assert!(app.view().settings.unwrap().pages.iter().all(|page| page.id != "hooks"));
}

#[test]
fn a_hook_is_set_up_a_question_at_a_time_and_changed_from_what_it_was() {
    let mut app = App::with_hooks();
    app.send(Event::Settings(SettingsEvent::Open));
    assert_eq!(page(&app, "hooks").lines, ["There are no hooks on this device."]);
    assert_eq!(said(&press_hooks(&mut app, "Add a Hook")), ["18 events"]);
    pick(&mut app, "A block is coming up");
    assert_eq!(line_asked(&app), ("Time before".to_owned(), "10 minutes".to_owned(), "Continue".to_owned()));
    answer(&mut app, "15m");
    assert_eq!(line_asked(&app).0, "Words in the title");
    answer(&mut app, "");
    assert_eq!(offered(&app), ["Show a notification", "Do something in Lumenna", "Run a program or a script", "Tell another app", "Send it to a web address"]);
    pick(&mut app, "Tell another app");
    assert_eq!(offered(&app), ["Automator", "Tasks", "Calculator"], "those that automate first");
    pick(&mut app, "Automator");
    assert_eq!(line_asked(&app).1, "dev.emassey0135.lumenna.HOOK");
    answer(&mut app, "soon");
    assert_eq!(line_asked(&app), ("At most".to_owned(), "5 minutes".to_owned(), "Add Hook".to_owned()));
    assert_eq!(said(&answer(&mut app, "1m")), ["Added the hook"]);
    assert!(app.view().asking.is_none());
    assert_eq!(page(&app, "hooks").lines, ["When a block is 15 minutes away, tell Automator."]);

    // What it was comes first and filled in, and what is wrong stays in the question.
    press_hooks(&mut app, "Try, Change or Delete a Hook");
    pick(&mut app, "When a block is 15 minutes away, tell Automator");
    assert_eq!(asked_answers(&app), ["Try It Now", "Change Hook", "Turn Off", "Delete Hook"]);
    choose(&mut app, "Change Hook");
    assert_eq!(offered(&app)[0], "A block is coming up");
    pick(&mut app, "A task is completed");
    answer(&mut app, "(p1");
    assert!(app.view().asking.unwrap().refusal.is_some());
    answer(&mut app, "p1");
    assert_eq!(offered(&app)[0], "Tell another app");
    pick(&mut app, "Show a notification");
    assert_eq!(line_asked(&app), ("Notification".to_owned(), "{title}".to_owned(), "Save".to_owned()));
    answer(&mut app, "Done: {name}");
    let asking = app.view().asking.unwrap();
    assert!(asking.refusal.unwrap().contains("nothing is filled in for {name}") && asking.typed.as_deref() == Some("Done: {name}"));
    assert_eq!(said(&answer(&mut app, "Done: {title}")), ["Changed the hook"]);
    assert_eq!(page(&app, "hooks").lines, ["When a task is completed, if it matches p1, show “Done: {title}”."]);

    press_hooks(&mut app, "Try, Change or Delete a Hook");
    let only = offered(&app).remove(0);
    pick(&mut app, &only);
    choose(&mut app, "Turn Off");
    assert!(page(&app, "hooks").lines[0].ends_with("Turned off."));
    press_hooks(&mut app, "Try, Change or Delete a Hook");
    let only = offered(&app).remove(0);
    pick(&mut app, &only);
    choose(&mut app, "Delete Hook");
    assert!(matches!(app.view().asking.unwrap().question, Question::Confirm { .. }));
    assert_eq!(said(&app.send(Event::Answer(Answer::Yes))), ["Deleted the hook"]);
    assert_eq!(page(&app, "hooks").offered.len(), 1);
}

#[test]
fn a_hook_that_does_something_in_lumenna_is_given_the_task_it_happened_to() {
    let mut app = App::with_hooks();
    app.add("Report");
    app.send(Event::Settings(SettingsEvent::Open));
    press_hooks(&mut app, "Add a Hook");
    pick(&mut app, "A task is added");
    answer(&mut app, "");
    pick(&mut app, "Do something in Lumenna");
    let doing = offered(&app).into_iter().find(|title| title.contains("Complete")).expect("completing is offered");
    pick(&mut app, &doing);
    assert_eq!(offered(&app)[..2], ["The task it happened to", "Report"]);
    assert_eq!(pick(&mut app, "The task it happened to").last().unwrap(), "Added the hook");
    assert_eq!(page(&app, "hooks").lines, ["When a task is added, complete a task, with the task it happened to."]);
}

/// The answers a question of a few offers.
fn asked_answers(app: &App) -> Vec<String> {
    let Question::Choose { answers, .. } = app.view().asking.expect("a choice is open").question else { panic!("it is a choice") };
    answers.into_iter().map(|answer| answer.title).collect()
}

fn choose(app: &mut App, title: &str) -> Vec<Shell> {
    let at = asked_answers(app).iter().position(|answer| answer == title).unwrap();
    app.send(Event::Answer(Answer::Picked { id: at.to_string(), length: None }))
}

/// A calendar called Work, published at an address of this machine, with an event tomorrow; read once.
fn published() -> String {
    published_as("")
}

/// The same, its event with the lines `more` besides.
fn published_as(more: &'static str) -> String {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let at = format!("http://{}/work.ics", server.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = server.accept().unwrap();
        let mut read = Vec::new();
        while !read.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            read.push(byte[0]);
        }
        let day = jiff::ZonedDateTime::now().tomorrow().unwrap().strftime("%Y%m%d");
        let body = format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Work\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:{day}T090000\r\nDTEND:{day}T093000\r\nSUMMARY:Standup\r\n{more}END:VEVENT\r\nBEGIN:VTODO\r\nUID:b\r\nSUMMARY:Essay\r\nDUE;VALUE=DATE:{day}\r\nEND:VTODO\r\nEND:VCALENDAR\r\n");
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });
    at
}

#[test]
fn signing_in_to_a_calendar_service_asks_a_thing_at_a_time_and_hides_the_password() {
    let mut app = App::new();
    app.send(Event::Settings(SettingsEvent::Open));
    let offered = page(&app, "accounts").offered.into_iter().find(|offered| offered.title == "Add Calendar Account").unwrap();
    app.network();
    app.send(Event::ActOn(ActingOn::Settings, offered));
    let choices = app.view().asking.and_then(|asking| asking.choices).expect("it asks which service");
    assert_eq!(choices.choices.iter().map(|choice| choice.title.as_str()).collect::<Vec<_>>(), ["iCloud", "Fastmail", "Nextcloud", "Another CalDAV Server"]);
    app.send(Event::Answer(Answer::Picked { id: "nextcloud".to_owned(), length: None }));
    let typed = |app: &mut App, text: &str| {
        let asking = app.view().asking.expect("something is asked");
        let Question::Text { label, .. } = &asking.question else { panic!("{:?}", asking.question) };
        let shell = app.send(Event::Answer(Answer::Text { text: text.to_owned() }));
        (label.clone(), asking.secret, said(&shell).join(" "))
    };
    assert_eq!(typed(&mut app, "http://cloud.example.com").0, "Server address");
    assert_eq!(typed(&mut app, " "), ("User name".to_owned(), false, String::new()));
    assert_eq!(app.view().asking.unwrap().refusal.as_deref(), Some("Type the user name"));
    typed(&mut app, "kim");
    assert_eq!(typed(&mut app, "secret"), ("App password".to_owned(), true, "Asking Nextcloud for your calendars".to_owned()));

    let mut asked = app.network();
    let (id, NetworkRequest::SignIn(signing)) = asked.remove(0) else { panic!("{asked:?}") };
    assert!(!format!("{signing:?}").contains("secret"));
    // One not on this network is never sent a password over http.
    let refused = Lumenna::open(app.profile.to_str().unwrap()).unwrap().sign_in_calendars_now(*signing, None).unwrap_err();
    app.answer_network(id, NetworkAnswer::Acted(Box::new(Err(refused.message().to_owned()))));
    let asking = app.view().asking.expect("refused, it stays");
    assert!(asking.refusal.unwrap().contains("over https alone") && asking.typed.is_none() && asking.secret);
}

#[test]
fn a_service_signed_in_to_in_the_browser_is_offered_on_a_computer_and_nothing_waits_for_it() {
    let mut app = App::new();
    app.send(Event::Abilities(lumenna_app::Abilities { browser: ComesBack::ToAPort, ..Default::default() }));
    app.network();
    let ask = |app: &mut App| {
        app.send(Event::Settings(SettingsEvent::Open));
        let offered = page(app, "accounts").offered.into_iter().find(|offered| offered.title == "Add Calendar Account").unwrap();
        let shell = app.send(Event::ActOn(ActingOn::Settings, offered));
        assert_eq!(said(&shell), ["6 services"]);
        app.send(Event::Answer(Answer::Picked { id: "google".to_owned(), length: None }));
        let asking = app.view().asking.expect("it says what comes first");
        let Question::Confirm { title, yes, .. } = &asking.question else { panic!("{:?}", asking.question) };
        assert_eq!((title.as_str(), yes.as_str(), asking.secret), ("Sign In to Google", "Open Browser", false));
        let shell = app.send(Event::Answer(Answer::Yes));
        assert_eq!(said(&shell), ["Sign in to Google in your browser"]);
        assert!(app.view().asking.is_none());
        let mut asked = app.network();
        let Some((id, NetworkRequest::SignIn(signing))) = asked.pop() else { panic!("{asked:?}") };
        assert_eq!(signing.question(), None);
        id
    };
    let first = ask(&mut app);
    let shell = app.answer_network(first, NetworkAnswer::Browse { address: "https://accounts.example/ask?state=1".to_owned(), back: None });
    let opened = shell.iter().find_map(|s| if let Shell::Open(opening) = s { Some(opening) } else { None }).expect("the browser opens");
    assert_eq!((opened.addresses.as_slice(), opened.unopened.contains("https")), (["https://accounts.example/ask?state=1".to_owned()].as_slice(), false));

    // The person goes on with something else, and begins again: the first goes with nothing said.
    app.send(Event::Settings(SettingsEvent::Close));
    app.send(Event::Open(Place::Today));
    let second = ask(&mut app);
    let given_up = lumenna_records::types::Change::unchanged("");
    assert_eq!(said(&app.answer_network(first, NetworkAnswer::Acted(Box::new(Ok(given_up))))), Vec::<String>::new());
    app.answer_network(second, NetworkAnswer::Browse { address: "https://accounts.example/ask?state=2".to_owned(), back: None });
    let shell = app.answer_network(second, NetworkAnswer::Acted(Box::new(Err("Google was not allowed: nothing was signed in.".to_owned()))));
    assert_eq!(said(&shell), ["Google was not allowed: nothing was signed in."]);
    assert!(app.view().asking.is_none());
}

#[test]
fn a_service_signed_in_to_on_a_page_that_comes_back_to_the_app_is_given_where_it_came() {
    let mut app = App::new();
    app.send(Event::Abilities(lumenna_app::Abilities { browser: ComesBack::ToAnAndroidApp, ..Default::default() }));
    app.send(Event::Settings(SettingsEvent::Open));
    let offered = page(&app, "accounts").offered.into_iter().find(|offered| offered.title == "Add Calendar Account").unwrap();
    app.send(Event::ActOn(ActingOn::Settings, offered));
    app.send(Event::Answer(Answer::Picked { id: "google".to_owned(), length: None }));
    let Question::Confirm { message, yes, .. } = app.view().asking.unwrap().question else { panic!("it says what comes first") };
    assert!(message.starts_with("A page of Google's opens, and Google asks there") && yes == "Open Page", "{message} {yes}");
    app.network();
    assert_eq!(said(&app.send(Event::Answer(Answer::Yes))), ["Opening Google's page"]);
    let Some((id, NetworkRequest::SignIn(signing))) = app.network().pop() else { panic!("it is signed in to") };
    assert_eq!(signing.comes_back, ComesBack::ToAnAndroidApp);
    let shell = app.answer_network(id, NetworkAnswer::Browse { address: "https://accounts.example/ask".to_owned(), back: Some("com.example".to_owned()) });
    let opened = shell.iter().find_map(|s| if let Shell::Open(opening) = s { Some(opening) } else { None }).expect("its page opens");
    assert_eq!(opened.back.as_deref(), Some("com.example"));
    // Begun again while it waits, as by a person whose browser never came back.
    let offered = page(&app, "accounts").offered.into_iter().find(|offered| offered.title == "Add Calendar Account").unwrap();
    app.send(Event::ActOn(ActingOn::Settings, offered));
    assert!(app.view().asking.is_some(), "it asks which again");
    app.send(Event::Cancel);
    for returned in [Some("com.example:/signed-in?code=c".to_owned()), None] {
        app.send(Event::CameBack(returned.clone()));
        let Some((id, NetworkRequest::CameBack(came))) = app.network().pop() else { panic!("the network is told") };
        assert_eq!(came, returned);
        assert!(said(&app.answer_network(id, NetworkAnswer::Done)).is_empty());
    }
    // Opened as a link is, on a platform that hands it over so.
    app.send(Event::Launch(format!("{}:/signed-in?code=c", lumenna_records::words::PACKAGE_ID)));
    let (id, _) = app.network().pop().unwrap();
    assert_eq!(said(&app.answer_network(id, NetworkAnswer::Said("No longer under way.".to_owned()))), ["No longer under way."]);
}

#[test]
fn a_calendar_is_followed_by_its_address_opened_as_a_place_and_hidden_from_its_row() {
    let mut app = App::new();
    app.send(Event::Open(Place::Tasks));
    app.network();
    app.send(Event::Key("new-calendar".to_owned()));
    let asking = app.view().asking.expect("it asks for the address");
    let Question::Text { label, yes, .. } = &asking.question else { panic!("{:?}", asking.question) };
    assert_eq!((label.as_str(), yes.as_str(), asking.secret), ("Address", "Add", false));
    let shell = app.send(Event::Answer(Answer::Text { text: published() }));
    assert_eq!(said(&shell), ["Reading the calendar"]);

    let mut asked = app.network();
    let (id, NetworkRequest::Act { action, answer }) = asked.remove(0) else { panic!("{asked:?}") };
    let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    host.keep_accounts_with(|| Some(vec![7; 32]));
    let done = host.act_online_now(*action, answer).unwrap();
    let shell = app.answer_network(id, NetworkAnswer::Acted(Box::new(Ok(done))));
    assert_eq!(said(&shell), ["Added calendar Work, 1 event and 1 task"]);
    let view = app.view();
    let Some(Place::Calendar { name, .. }) = &view.place else { panic!("{:?}", view.place) };
    assert_eq!((name.as_str(), view.list.as_ref().unwrap().items[1].row.title.as_str()), ("Work", "Standup"));

    // Found by the system's search, it is opened there; one that is over, on its day.
    let found = lumenna_records::search::results(&host.snapshot().unwrap().0, "standup", &jiff::ZonedDateTime::now()).unwrap().remove(0);
    app.send(Event::Open(Place::Tasks));
    app.send(Event::Launch(found.launch.clone()));
    let opened = app.view();
    assert_eq!((&opened.place, &opened.focus), (&view.place, &Some(view.list.as_ref().unwrap().items[1].key.clone())));

    // The form of one is what the person can change of it, and says where the rest is changed.
    let event = view.list.as_ref().unwrap().items[1].clone();
    app.send(Event::KeyOn(ActingOn::Row(event.key), "open".to_owned()));
    assert_eq!(app.view().place, Some(Place::Today), "shown on its day, as from Upcoming");
    app.send(Event::Key("open".to_owned()));
    let form = app.view().block_form.expect("its form");
    let keys: Vec<&str> = form.fields.iter().map(|field| field.key.as_str()).collect();
    assert!(["title", "start", "repeat", "location"].iter().all(|key| !keys.contains(key)), "{keys:?}");
    assert!(["minutes", "colour", "travel_minutes"].iter().all(|key| keys.contains(key)), "{keys:?}");
    assert_eq!(form.comes_from.as_deref(), Some("This block comes from the calendar Work. What is not here is changed there."));
    app.send(Event::Block(BlockEvent::Field { key: "colour".to_owned(), value: "teal".to_owned() }));
    app.send(Event::Block(BlockEvent::Save));
    assert!(app.view().block_form.is_none());

    // So is a task's, its details saying the rest.
    app.send(Event::Open(Place::Tasks));
    let essay = app.id_of("Essay");
    app.send(Event::Details(DetailsEvent::Show(essay)));
    let details = app.view().details.unwrap();
    let keys: Vec<&str> = details.form.iter().map(|field| field.key.as_str()).collect();
    assert!(["title", "due", "repeat"].iter().all(|key| !keys.contains(key)) && keys.contains(&"estimate"), "{keys:?}");
    let lines: Vec<(&str, &str)> = details.lines.iter().map(|line| (line.key.as_str(), line.value.as_str())).collect();
    let at = lines.iter().position(|(key, _)| *key == "source").unwrap();
    assert!(lines[at].1.starts_with("the calendar Work, which sets its title"), "{lines:?}");
    assert_eq!(lines[at + 1], ("due", jiff::ZonedDateTime::now().date().tomorrow().unwrap().to_string().as_str()));
    app.send(Event::Open(view.place.clone().unwrap()));
    let view = app.view();

    // Its events are the calendar's to say: none is made in it here.
    assert_eq!(view.screen_actions.iter().map(|action| action.id.as_str()).filter(|id| id.starts_with("new-")).count(), 0);
    let entry = view.sidebar.iter().find(|entry| entry.title == "Work").expect("it is listed under Calendars");
    let hide = entry.offered.iter().find(|offered| offered.kind == ActionKind::Hide).unwrap().clone();
    let shell = app.send(Event::ActOn(ActingOn::Held(lumenna_app::Side::Sidebar, entry.key.clone()), hide));
    assert_eq!(said(&shell), ["Hid calendar Work"]);
    let view = app.view();
    let left: Vec<&str> = view.list.as_ref().unwrap().items.iter().map(|item| item.row.title.as_str()).collect();
    assert_eq!(left, ["Essay"], "what it gave to be done is still to be done");
    assert_eq!(view.sidebar.iter().find(|entry| entry.title == "Work").unwrap().text, "Work, hidden");
}

#[test]
fn settings_offer_erasing_everything_deleted_which_asks_first_as_any_rows_action() {
    let mut app = App::new();
    app.add("the secret");
    let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    host.trash_task(&app.id_of("the secret")).unwrap();
    app.session.tick();
    app.send(Event::Settings(SettingsEvent::Open));
    let offered = page(&app, "export").offered;
    assert_eq!(offered.iter().map(|o| o.title.as_str()).collect::<Vec<_>>(), ["Erase Everything Deleted"]);
    assert!(offered[0].destructive);

    app.send(Event::ActOn(ActingOn::Settings, offered[0].clone()));
    let asking = app.view().asking.expect("it asks first");
    let Question::Confirm { message, .. } = &asking.question else { panic!("a confirmation: {:?}", asking.question) };
    assert!(message.starts_with("Permanently erase — rebuilds your database"), "{message}");
    let shell = app.send(Event::Answer(Answer::Yes));
    assert_eq!(said(&shell), ["Erased 1 task and the history of everything deleted"]);
    assert!(host.list_tasks("deleted").unwrap().rows.is_empty());
}

#[test]
fn the_delete_key_moves_a_task_to_the_trash_and_a_trashed_one_asks_to_delete_it_from_there_never_to_erase_it() {
    let mut app = App::new();
    app.add("the secret");
    app.send(Event::Key("delete".to_owned()));
    assert!(app.titles().is_empty(), "moved to the trash");

    app.send(Event::Open(Place::Trash));
    app.send(Event::Key("delete".to_owned()));
    let asking = app.view().asking.expect("it asks first");
    let Question::Confirm { title, message, .. } = &asking.question else { panic!("a confirmation: {:?}", asking.question) };
    assert_eq!(title, "Delete the secret from the trash?");
    assert!(message.starts_with("Undo can bring it back"), "Delete from Trash's, not Erase Permanently's: {message}");
}

#[test]
fn a_launch_shortcut_does_what_it_says_new_task_opening_quick_add_over_the_tasks_and_today_the_day() {
    let mut app = App::new();
    app.send(Event::Launch("new-task".to_owned()));
    let view = app.view();
    assert_eq!(view.place, Some(Place::Tasks));
    assert!(view.line.is_some(), "quick add is open");

    app.send(Event::Launch("today".to_owned()));
    assert_eq!(app.view().place, Some(Place::Today));
    // One this build does not know changes nothing.
    app.send(Event::Launch("somewhere-new".to_owned()));
    assert_eq!(app.view().place, Some(Place::Today));
}

#[test]
fn a_search_result_chosen_outside_the_app_opens_the_task_it_names_in_hand_with_its_details() {
    let mut app = App::new();
    app.add("Call the bank");
    app.send(Event::Open(Place::Today));
    let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let found = host.search_results("bank").unwrap();
    assert_eq!(found.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), ["Call the bank"]);

    app.send(Event::Launch(found[0].launch.clone()));
    let view = app.view();
    assert_eq!(view.place, Some(Place::Tasks));
    assert_eq!(view.details.map(|d| d.task.title), Some("Call the bank".to_owned()));
}

#[test]
fn settings_say_what_erasing_takes_under_the_stores_own_actions() {
    let mut app = App::new();
    app.send(Event::Settings(SettingsEvent::Open));
    assert_eq!(page(&app, "export").offered_caption, lumenna_records::actions::STORE_ACTIONS);
}

#[test]
fn running_in_the_background_is_offered_only_where_the_shell_says_and_its_change_is_the_shells_to_make() {
    use lumenna_app::BackgroundEvent;
    use lumenna_records::background::{BackgroundKind, background_words};

    let mut app = App::new();
    app.send(Event::Settings(SettingsEvent::Open));
    let has = |app: &App| app.view().settings.unwrap().settings.iter().any(|s| s.setting.key == "background");
    assert!(!has(&app), "a shell that keeps nothing running offers nothing");

    app.send(Event::Background(BackgroundEvent::Offered { kind: BackgroundKind::Service, on: false }));
    let words = background_words(BackgroundKind::Service);
    let offered = setting(&app, "background");
    assert_eq!(offered.setting.title, words.title);
    assert_eq!(offered.setting.hint, words.hint);
    assert_eq!(offered.typed, "false");
    assert!(!offered.setting.syncs, "this device's alone");

    // Turning it on is handed to the shell, said only once the shell says it is on.
    let set = |value: &str| Event::Settings(SettingsEvent::Set { key: "background".to_owned(), value: value.to_owned() });
    let shell = app.send(set("true"));
    assert!(shell.contains(&Shell::Background(true)), "{shell:?}");
    assert!(said(&shell).is_empty());
    assert_eq!(setting(&app, "background").typed, "true", "as chosen, while the shell makes it so");
    let shell = app.send(Event::Background(BackgroundEvent::Offered { kind: BackgroundKind::Service, on: true }));
    assert_eq!(said(&shell), [words.on.as_str()]);
    assert_eq!(setting(&app, "background").setting.value, "true");

    // A change the shell could not make is said with its reason, the setting as it is.
    app.send(set("false"));
    let shell = app.send(Event::Background(BackgroundEvent::Failed { reason: "systemctl refused".to_owned() }));
    assert_eq!(said(&shell), [format!("{}: systemctl refused", words.failed).as_str()]);
    assert_eq!(setting(&app, "background").typed, "true");

    // What the shell says of its own accord, a change made elsewhere, is shown and not said.
    let shell = app.send(Event::Background(BackgroundEvent::Offered { kind: BackgroundKind::Service, on: false }));
    assert!(said(&shell).is_empty());
    assert_eq!(setting(&app, "background").typed, "false");

    // Each platform words it its own way.
    for kind in [BackgroundKind::WindowsSignIn, BackgroundKind::MacLogin, BackgroundKind::DesktopSignIn, BackgroundKind::SyncDaemon, BackgroundKind::ReaderSync] {
        assert_ne!(background_words(kind).title, words.title);
    }

    // And its page: a reader's app always runs, so what is there is syncing.
    let general = |app: &App| app.view().settings.unwrap().pages.into_iter().find(|page| page.id == "general").expect("General").line;
    assert!(general(&app).contains("running in the background"), "{}", general(&app));
    app.send(Event::Background(BackgroundEvent::Offered { kind: BackgroundKind::ReaderSync, on: true }));
    assert_eq!(general(&app), "General. On this device: syncing in the background, the clock.");
}

#[test]
fn a_backup_and_an_export_are_files_to_save_and_an_export_imports_into_another_store() {
    let mut app = App::new();
    app.add("Write report");
    app.send(Event::Settings(SettingsEvent::Open));
    let saved = |shell: Vec<Shell>| {
        shell.into_iter().find_map(|s| match s {
            Shell::Save(file) => Some(file),
            _ => None,
        })
    };
    let backup = saved(app.send(Event::Settings(SettingsEvent::Backup))).expect("a backup to save");
    assert!(backup.name.ends_with(".lumbak"));
    assert!(!backup.bytes.is_empty());
    let json = saved(app.send(Event::Settings(SettingsEvent::Export(lumenna_records::types::ExportFormat::Json)))).unwrap();
    assert!(json.name.ends_with(".json"));

    let mut other = App::new();
    let shell = other.send(Event::Settings(SettingsEvent::Import { name: json.name, bytes: json.bytes }));
    assert!(!said(&shell).is_empty());
    assert_eq!(other.titles(), ["Write report"]);
}

#[test]
fn an_event_is_shared_as_a_file_and_one_with_notes_asks_whether_they_go() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let event = |title: &str, notes: Option<&str>| lumenna_records::NewBlock {
        title: title.to_owned(),
        at: "15:00".to_owned(),
        minutes: 60,
        kind: "event".to_owned(),
        notes: notes.map(str::to_owned),
        ..Default::default()
    };
    store.add_block(event("Dentist", None)).unwrap();
    store.add_block(event("Review", Some("ask for a rise"))).unwrap();
    app.send(Event::Open(Place::Blocks));
    app.add("A task, so that the app reads the store again");
    let share = |app: &App, title: &str| {
        let list = app.view().list.unwrap();
        let item = list.items.iter().find(|item| item.row.title == title).unwrap().clone();
        let offered = item.actions.iter().map(|at| list.offered[*at as usize].clone()).find(|o| o.kind == ActionKind::Share);
        (ActingOn::Row(item.key), offered)
    };
    let file = |shell: &[Shell]| shell.iter().find_map(|s| match s {
        Shell::Save(file) => Some(file.clone()),
        _ => None,
    });

    let (row, offered) = share(&app, "Dentist");
    let shell = app.send(Event::ActOn(row, offered.unwrap()));
    let shared = file(&shell).expect("a file");
    assert!(shared.purpose == lumenna_app::FilePurpose::Share && shared.name == "Dentist.ics", "{shared:?}");
    assert!(said(&shell).is_empty(), "the share sheet says itself");

    let (row, offered) = share(&app, "Review");
    let shell = app.send(Event::ActOn(row, offered.unwrap()));
    assert!(file(&shell).is_none(), "asked first");
    let Question::Choose { title, answers, .. } = app.view().asking.unwrap().question else { panic!("a choice") };
    assert_eq!(title, "Share Review?");
    let shell = app.send(Event::Answer(Answer::Picked { id: answers[0].id.clone(), length: None }));
    assert!(!String::from_utf8(file(&shell).unwrap().bytes).unwrap().contains("rise"));
    assert!(app.view().asking.is_none(), "answered, it closes");

    // A watch has no file to hand to anyone.
    app.send(Event::Abilities(lumenna_app::Abilities { files: false, ..Default::default() }));
    assert!(share(&app, "Dentist").1.is_none());
}

#[test]
fn a_calendar_file_opened_from_outside_is_read_back_then_shown_on_its_day() {
    let invite = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a@b\r\nSUMMARY:Review\r\nDTSTART:20990108T150000\r\nDURATION:PT1H\r\nEND:VEVENT\r\nEND:VCALENDAR";
    let opened = || Event::OpenFile { name: "invite.ics".to_owned(), bytes: invite.as_bytes().to_vec() };
    let mut app = App::new();
    app.send(Event::Clock(lumenna_records::proposals::TimeStyle::TwelveHour));
    app.send(opened());
    let asked = |app: &App| match app.view().asking.map(|asking| asking.question) {
        Some(Question::Confirm { title, message, yes }) => (title, message, yes),
        other => panic!("{other:?}"),
    };
    let question = ("Add Review?".to_owned(), "On Thursday 8 January 2099 at 3:00 PM, 1 hour".to_owned(), "Add Block".to_owned());
    assert_eq!(asked(&app), question);
    app.send(Event::Cancel);
    assert!(app.view().asking.is_none());
    app.send(Event::Open(Place::Blocks));
    assert!(app.titles().is_empty(), "nothing is taken in unasked");

    app.send(opened());
    let went = app.view().went;
    let shell = app.send(Event::Answer(Answer::Yes));
    assert!(said(&shell).contains(&"Added block Review"), "{shell:?}");
    let view = app.view();
    assert!(view.asking.is_none() && view.went > went);
    let day = view.day.expect("its day is shown");
    assert!(view.focus.as_deref().is_some_and(|key| key.starts_with("block:") && key.ends_with("@2099-01-08")), "{:?}", view.focus);
    assert!(format!("{day:?}").contains("Review"));

    // Again, there is nothing to ask.
    let shell = app.send(opened());
    assert!(app.view().asking.is_none());
    assert_eq!(said(&shell), ["invite.ics holds nothing new"]);
}

#[test]
fn a_csv_of_unknown_columns_is_asked_about_one_at_a_time_and_writes_nothing_before_the_last() {
    let import = || {
        let csv = b"Task,Client,Due,Sprint\nCall,Acme,3/4/2027,Seven\n".to_vec();
        Event::Settings(SettingsEvent::Import { name: "Work.csv".to_owned(), bytes: csv })
    };
    let pick = |id: &str| Event::Answer(Answer::Picked { id: id.to_owned(), length: None });
    let title = |app: &App| match app.view().asking.map(|asking| (asking.question, asking.number)) {
        Some((Question::Pick { title, .. }, number)) => (title, number),
        other => panic!("{other:?}"),
    };
    let mut app = App::new();
    app.send(Event::Settings(SettingsEvent::Open));
    app.send(import());
    let (first, number) = title(&app);
    assert_eq!(first, "What is the column Client, such as Acme?");
    let choices = app.view().asking.unwrap().choices.unwrap().choices;
    assert_eq!((choices[0].id.as_str(), choices[0].title.as_str()), ("Client=own", "A field of its own, called Client"));

    // Escape gives it up, with nothing written.
    app.send(Event::Cancel);
    assert!(app.view().asking.is_none() && app.titles().is_empty());

    app.send(import());
    app.send(pick("Client=own"));
    let (second, next) = title(&app);
    assert_eq!(second, "What is the column Sprint, such as Seven?");
    assert!(next > number, "a question of its own");
    app.send(pick("Sprint=leave"));
    assert_eq!(title(&app).0, "Which day is 3/4/2027?");
    let days: Vec<String> = app.view().asking.unwrap().choices.unwrap().choices.into_iter().map(|choice| choice.title).collect();
    assert_eq!(days, ["Saturday 3 April 2027", "Thursday 4 March 2027"]);
    assert!(app.titles().is_empty());
    let shell = app.send(pick("month-first"));
    assert_eq!(said(&shell), ["Imported Work.csv: 1 project, 1 task"]);
    assert!(app.view().asking.is_none());
    assert_eq!(app.titles(), ["Call"]);
}

fn pair(app: &mut App, event: lumenna_app::PairEvent) -> Vec<Shell> {
    app.send(Event::Devices(lumenna_app::DevicesEvent::Pair(event)))
}

#[test]
fn pairing_shows_its_code_then_asks_about_the_words_and_ends_closed() {
    use lumenna_app::PairEvent;
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    let devices = app.view().devices.unwrap();
    assert_eq!(devices.pairing_status, devices.words.intro, "with none open, what pairing says before one starts");
    pair(&mut app, PairEvent::Open("Test browser".to_owned()));
    app.network();
    pair(&mut app, PairEvent::Wait);
    let asked = app.network();
    let [(id, NetworkRequest::Pair { by: PairBy::Wait, name })] = &asked[..] else { panic!("{asked:?}") };
    let id = *id;
    assert_eq!(name, "Test browser");
    let devices = app.view().devices.unwrap();
    assert_eq!(devices.pairing_status, devices.words.opening, "the same line as the pairing's own");
    assert_eq!(devices.pairing.unwrap().status, devices.words.opening, "where it stands, the core's to say");
    app.answer_network(id, NetworkAnswer::Code("ab12".to_owned()));
    let devices = app.view().devices.unwrap();
    let pairing = devices.pairing.unwrap();
    assert_eq!(pairing.mine.as_deref(), Some("ab12"));
    assert_eq!(pairing.status, devices.words.waiting);
    app.answer_network(id, NetworkAnswer::Words { number: 1, words: vec!["adroitness".to_owned(), "tycoon".to_owned(), "village".to_owned()] });
    let devices = app.view().devices.unwrap();
    let pairing = devices.pairing.unwrap();
    assert_eq!(pairing.words.map(|w| w.len()), Some(3));
    let question = pairing.question.expect("the words asked about, as one line");
    assert!(question.starts_with(&devices.words.match_title) && question.ends_with("adroitness, tycoon, village."), "{question}");
    pair(&mut app, PairEvent::Answer { number: pairing.number, matched: true });
    assert!(matches!(app.network()[..], [(_, NetworkRequest::Confirm { number: 1, matched: true })]));
    let shell = app.answer_network(id, NetworkAnswer::Paired(Ok("Paired with Kitchen Mac".to_owned())));
    assert!(said(&shell).contains(&"Paired with Kitchen Mac"));
    assert!(app.view().devices.unwrap().pairing.is_none());
}

#[test]
fn a_code_typed_while_waiting_gives_up_the_wait_and_then_dials_it() {
    use lumenna_app::PairEvent;
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    pair(&mut app, PairEvent::Open("Test browser".to_owned()));
    app.network();
    pair(&mut app, PairEvent::Wait);
    let wait = app.network()[0].0;
    pair(&mut app, PairEvent::Code(" cd34 ".to_owned()));
    pair(&mut app, PairEvent::Join);
    assert!(matches!(app.network()[..], [(_, NetworkRequest::CancelPairing)]));
    app.answer_network(wait, NetworkAnswer::Paired(Err("The pairing was given up.".to_owned())));
    let dialled = app.network();
    assert!(matches!(&dialled[..], [(_, NetworkRequest::Pair { by: PairBy::Join(code), .. })] if code == "cd34"), "{dialled:?}");
    assert!(app.view().devices.unwrap().pairing.unwrap().problem.is_none());
}

#[test]
fn finding_a_device_shows_no_code_and_goes_on_looking_after_a_no() {
    use lumenna_app::PairEvent;
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    pair(&mut app, PairEvent::Open("Test phone".to_owned()));
    app.network();
    let shell = pair(&mut app, PairEvent::Find);
    let words = app.view().devices.unwrap().words;
    assert_eq!(said(&shell), [words.looking.as_str()]);
    let asked = app.network();
    let [(id, NetworkRequest::Pair { by: PairBy::Find, .. })] = &asked[..] else { panic!("{asked:?}") };
    let id = *id;
    let shown = |app: &mut App| app.view().devices.unwrap().pairing.unwrap();
    let pairing = shown(&mut app);
    assert!(pairing.finding && pairing.waiting && pairing.running && pairing.mine.is_none(), "{pairing:?}");
    assert_eq!(pairing.status, words.looking);

    // More than one device about: said, and where it stands.
    let shell = app.answer_network(id, NetworkAnswer::Note(PairingNote::Several));
    assert!(said(&shell)[0].starts_with(&words.several), "{shell:?}");
    let three = |number| NetworkAnswer::Words { number, words: vec!["apple".to_owned(), "river".to_owned(), "stone".to_owned()] };
    app.answer_network(id, three(2));
    let asked = shown(&mut app).matching.unwrap();
    assert!(asked.starts_with(&words.match_message_found) && asked.ends_with(" apple, river, stone."), "{asked}");
    let shell = pair(&mut app, PairEvent::Answer { number: 2, matched: false });
    assert_eq!(said(&shell), [words.refusing.as_str()]);
    let shell = app.answer_network(id, NetworkAnswer::Note(PairingNote::Refused));
    assert_eq!(said(&shell), [words.still_looking.as_str()], "why was said already");
    let pairing = shown(&mut app);
    assert!(pairing.running && pairing.words.is_none(), "{pairing:?}");
    assert_eq!(pairing.status, format!("{} {}", words.refusing, words.still_looking));

    // Yes here and no there: waiting for the answer, then why it goes on.
    app.answer_network(id, three(3));
    pair(&mut app, PairEvent::Answer { number: 3, matched: true });
    assert_eq!(shown(&mut app).status, words.finishing);
    let why = "the other device said the words did not match, so nothing was paired";
    let shell = app.answer_network(id, NetworkAnswer::Note(PairingNote::Again(why.to_owned())));
    assert_eq!(said(&shell), ["The other device said the words did not match, so nothing was paired. Still looking."]);
    assert_eq!(shown(&mut app).status, said(&shell)[0]);
}

#[test]
fn an_answer_is_only_to_the_words_it_names_and_is_taken_once() {
    use lumenna_app::PairEvent;
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    pair(&mut app, PairEvent::Open("Test phone".to_owned()));
    app.network();
    pair(&mut app, PairEvent::Find);
    let id = app.network()[0].0;
    let shown = |app: &mut App| app.view().devices.unwrap().pairing.unwrap();
    let three = |number, last: &str| NetworkAnswer::Words { number, words: vec!["apple".to_owned(), "river".to_owned(), last.to_owned()] };
    // With none asked about.
    pair(&mut app, PairEvent::Answer { number: 0, matched: true });
    assert!(app.network().is_empty());

    app.answer_network(id, three(7, "stone"));
    pair(&mut app, PairEvent::Answer { number: 7, matched: false });
    pair(&mut app, PairEvent::Answer { number: 7, matched: true });
    assert!(matches!(app.network()[..], [(_, NetworkRequest::Confirm { number: 7, matched: false })]));
    app.answer_network(id, NetworkAnswer::Note(PairingNote::Refused));

    // Another device's, and a yes to the last one that was slow to come.
    app.answer_network(id, three(8, "tiger"));
    assert_eq!(shown(&mut app).number, 8);
    pair(&mut app, PairEvent::Answer { number: 7, matched: true });
    assert!(app.network().is_empty());
    assert!(shown(&mut app).words.is_some(), "the question stands");
}

#[test]
fn words_the_other_device_no_longer_stands_by_are_taken_back() {
    use lumenna_app::PairEvent;
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    pair(&mut app, PairEvent::Open("Test phone".to_owned()));
    app.network();
    pair(&mut app, PairEvent::Wait);
    let id = app.network()[0].0;
    app.answer_network(id, NetworkAnswer::Code("bcdf".to_owned()));
    app.answer_network(id, NetworkAnswer::Words { number: 1, words: vec!["apple".to_owned(), "river".to_owned(), "stone".to_owned()] });
    let why = "the other device said the words did not match, so nothing was paired";
    let shell = app.answer_network(id, NetworkAnswer::Note(PairingNote::Again(why.to_owned())));
    assert_eq!(said(&shell), ["The other device said the words did not match, so nothing was paired. Still waiting, with the same code."]);
    let pairing = app.view().devices.unwrap().pairing.unwrap();
    assert_eq!((pairing.words, pairing.question), (None, None));
    assert!(pairing.running && pairing.waiting && pairing.mine.is_some());
    pair(&mut app, PairEvent::Answer { number: 1, matched: true });
    assert!(app.network().is_empty());
}

#[test]
fn choosing_the_other_way_to_pair_gives_up_the_one_under_way_but_never_words_being_asked_about() {
    use lumenna_app::PairEvent;
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    pair(&mut app, PairEvent::Open("Test phone".to_owned()));
    app.network();
    pair(&mut app, PairEvent::Find);
    let find = app.network()[0].0;
    pair(&mut app, PairEvent::Find);
    assert!(app.network().is_empty(), "the same way again does nothing");
    pair(&mut app, PairEvent::Wait);
    assert!(matches!(app.network()[..], [(_, NetworkRequest::CancelPairing)]));
    app.answer_network(find, NetworkAnswer::Paired(Err("pairing was cancelled".to_owned())));
    let asked = app.network();
    let [(wait, NetworkRequest::Pair { by: PairBy::Wait, .. })] = &asked[..] else { panic!("{asked:?}") };
    assert!(!app.view().devices.unwrap().pairing.unwrap().finding);
    app.answer_network(*wait, NetworkAnswer::Words { number: 3, words: vec!["apple".to_owned(), "river".to_owned(), "stone".to_owned()] });
    pair(&mut app, PairEvent::Find);
    assert!(app.network().is_empty());
    assert!(app.view().devices.unwrap().pairing.unwrap().words.is_some(), "the question stands");
}

#[test]
fn cancelling_while_going_over_to_another_way_to_pair_begins_neither() {
    use lumenna_app::PairEvent;
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    pair(&mut app, PairEvent::Open("Test phone".to_owned()));
    app.network();
    for (first, second) in [(PairEvent::Wait, PairEvent::Find), (PairEvent::Find, PairEvent::Wait), (PairEvent::Wait, PairEvent::Join)] {
        pair(&mut app, PairEvent::Code("bcdf".to_owned()));
        pair(&mut app, first);
        let under_way = app.network()[0].0;
        pair(&mut app, second.clone());
        pair(&mut app, PairEvent::Cancel);
        app.network();
        app.answer_network(under_way, NetworkAnswer::Paired(Err("pairing was cancelled".to_owned())));
        assert!(app.network().is_empty(), "{second:?} was cancelled too");
        assert!(!app.view().devices.unwrap().pairing.unwrap().running);
    }
}

#[test]
fn a_pairing_whose_screen_goes_or_opens_again_is_given_up_and_no_longer_heard() {
    use lumenna_app::{PairEvent, SettingsEvent};
    let mut app = App::new();
    let words = |app: &App| app.view().devices.and_then(|devices| devices.pairing).and_then(|pairing| pairing.words);
    let asked = |number| NetworkAnswer::Words { number, words: vec!["apple".to_owned(), "river".to_owned(), "stone".to_owned()] };
    let open = |app: &mut App| {
        app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
        pair(app, PairEvent::Open("Test phone".to_owned()));
    };
    open(&mut app);
    app.network();
    pair(&mut app, PairEvent::Wait);
    let first = app.network()[0].0;
    // A reader that chooses Devices again, having said nothing as it left it.
    open(&mut app);
    assert!(app.network().iter().any(|(_, asked)| *asked == NetworkRequest::CancelPairing));
    pair(&mut app, PairEvent::Wait);
    let second = app.network()[0].0;
    // The first is met before it hears, and ends: nothing of it reaches the second.
    app.answer_network(first, asked(1));
    assert_eq!(words(&app), None, "nobody is asked about a pairing given up");
    app.answer_network(first, NetworkAnswer::Paired(Err("pairing was cancelled".to_owned())));
    assert!(app.view().devices.unwrap().pairing.unwrap().running, "the second goes on");
    app.answer_network(second, asked(2));
    assert!(words(&app).is_some());

    app.send(Event::Settings(SettingsEvent::Close));
    assert!(app.network().iter().any(|(_, asked)| *asked == NetworkRequest::CancelPairing), "and it goes with the devices");
    open(&mut app);
    pair(&mut app, PairEvent::Wait);
    app.network();
    app.send(Event::CloseScreen(0));
    let left = app.network();
    assert!(left.iter().any(|(_, asked)| *asked == NetworkRequest::CancelPairing), "and with its screen");
}

#[test]
fn what_the_first_window_asked_for_before_it_closed_never_reaches_the_next() {
    use lumenna_app::PairEvent;
    let mut app = App::new();
    let waits = |app: &mut App| {
        app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
        pair(app, PairEvent::Open("Test phone".to_owned()));
        app.network();
        pair(app, PairEvent::Wait);
        app.network()[0].0
    };
    let left = waits(&mut app);
    app.send(Event::CloseScreen(0));
    app.network();
    let now = waits(&mut app);
    let asked = |number| NetworkAnswer::Words { number, words: vec!["apple".to_owned(), "river".to_owned(), "stone".to_owned()] };
    app.answer_network(left, asked(1));
    assert!(app.view().devices.unwrap().pairing.unwrap().words.is_none(), "another window's words");
    app.answer_network(now, asked(2));
    assert!(app.view().devices.unwrap().pairing.unwrap().words.is_some());
}

#[test]
fn a_code_entered_while_words_are_asked_about_or_agreed_to_starts_nothing() {
    use lumenna_app::PairEvent;
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    pair(&mut app, PairEvent::Open("Test phone".to_owned()));
    app.network();
    pair(&mut app, PairEvent::Code("bcdf".to_owned()));
    pair(&mut app, PairEvent::Wait);
    let wait = app.network()[0].0;
    app.answer_network(wait, NetworkAnswer::Words { number: 4, words: vec!["apple".to_owned(), "river".to_owned(), "stone".to_owned()] });
    pair(&mut app, PairEvent::Join);
    assert!(app.network().is_empty());
    let pairing = app.view().devices.unwrap().pairing.unwrap();
    assert!(pairing.words.is_some(), "the question stands");
    assert!(!pairing.waiting, "and no shell offers a code's field meanwhile");
}

#[test]
fn a_browser_offers_no_looking_and_every_button_reads_in_the_shells_capitals() {
    let mut app = App::new();
    app.send(Event::Capitals(lumenna_app::Capitals::Sentence));
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    let words = app.view().devices.unwrap().words;
    assert_eq!(words.find.as_deref(), Some("Find a device on this network"));
    assert_eq!(words.wait, "Wait with a code");
    assert!(words.intro_sentence.contains("choose Find a device on this network on both"), "{}", words.intro_sentence);
    assert!(words.intro_sentence.contains("choose Wait with a code on one"), "{}", words.intro_sentence);
    app.send(Event::PairingAs { called: "this browser".to_owned(), nearby: false });
    let words = app.view().devices.unwrap().words;
    assert_eq!(words.find, None);
    assert!(!words.intro_sentence.contains("network"), "{}", words.intro_sentence);
}

#[test]
fn a_reminder_due_is_listed_once_said_shown_and_dismissed() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    let since = jiff::Timestamp::now().to_string();
    let tz = jiff::tz::TimeZone::system();
    let moment = |minute| jiff::ZonedDateTime::now().date().tomorrow().unwrap().at(8, minute, 0, 0).to_zoned_datetime(tz.clone()).unwrap().timestamp().to_string();
    let look = |app: &mut App, now: String| app.send(Event::Due(lumenna_app::DueEvent::Look { since: since.clone(), now: Some(now) }));
    let shell = look(&mut app, moment(56));
    let due = app.view().due;
    assert_eq!(due.len(), 1, "{due:?}");
    assert!(due[0].text.starts_with("Deep work starts in 5 minutes"), "{:?}", due[0]);
    assert!(due[0].buttons.iter().any(|b| b.id == "snooze"));
    assert!(said(&shell).iter().any(|s| s.starts_with("Deep work starts")));
    assert!(shell.iter().any(|s| matches!(s, Shell::Notify(n) if n.id == due[0].id)));
    // Looking again lists nothing twice.
    look(&mut app, moment(57));
    assert_eq!(app.view().due.len(), 1);
    app.send(Event::Due(lumenna_app::DueEvent::Press { id: due[0].id.clone(), button: "dismiss".to_owned() }));
    assert!(app.view().due.is_empty());
}

#[test]
fn a_reminder_due_opens_what_it_is_about_and_stays_due() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.send(Event::Settings(SettingsEvent::Open));
    app.send(Event::Settings(SettingsEvent::Set { key: "briefing".to_owned(), value: "08:55".to_owned() }));
    let tz = jiff::tz::TimeZone::system();
    let tomorrow = jiff::ZonedDateTime::now().date().tomorrow().unwrap();
    // Since just before: today's briefing may be to come too.
    let moment = |minute| tomorrow.at(8, minute, 0, 0).to_zoned_datetime(tz.clone()).unwrap().timestamp().to_string();
    app.send(Event::Due(lumenna_app::DueEvent::Look { since: moment(50), now: Some(moment(56)) }));
    let due = app.view().due;
    let of = |kind: &str| due.iter().find(|due| due.firings[0].kind == kind).unwrap_or_else(|| panic!("{kind}: {due:?}"));
    assert!(due.iter().all(|due| due.opens), "{due:?}");
    app.send(Event::Home);
    let went = app.view().went;
    app.send(Event::Due(lumenna_app::DueEvent::Open(of("day").id.clone())));
    assert_eq!(app.view().place, Some(Place::Ahead));
    assert!(app.view().went > went, "a shell follows it there");
    app.send(Event::Due(lumenna_app::DueEvent::Open(of("block").id.clone())));
    let view = app.view();
    assert_eq!(view.place, Some(Place::Today));
    assert_eq!(view.day.unwrap().date, tomorrow.to_string(), "the block's own day");
    assert_eq!(view.due.len(), due.len(), "opening one deals with none");
}

#[test]
fn a_sidebar_heading_folds_through_its_own_collapse_and_says_so() {
    let mut app = App::new();
    let shell = app.send(sidebar_action(&app, "Projects", ActionKind::Collapse));
    assert_eq!(said(&shell), ["Collapsed"]);
    assert_eq!(app.view().sidebar_folded, ["group:Projects"]);
    app.send(sidebar_action(&app, "Projects", ActionKind::Expand));
    assert!(app.view().sidebar_folded.is_empty());
}

#[test]
fn focus_lands_when_the_app_moves_it_and_never_for_the_persons_own_move() {
    let mut app = App::new();
    app.add("Buy milk");
    app.add("Call Sam");
    let before = app.view().landing;
    app.send(Event::Focus(app.id_of("Call Sam")));
    assert_eq!(app.view().landing, before, "the person moved there: nothing to land");
    app.send(Event::Run(vec![ActionKind::MarkDone]));
    assert!(app.view().landing > before, "the app put the next row in hand");
}

#[test]
fn a_write_answered_after_the_person_moved_leaves_the_row_they_moved_to_in_hand() {
    use crux_core::Core;
    // The core alone, answered by hand, so the write's answer can come after the move.
    let dir = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(dir.path().join("profile").to_str().unwrap()).unwrap();
    let core: Core<lumenna_app::Lumenna> = Core::new();
    let mut held = Vec::new();
    let run = |effects: Vec<Effect>, held: &mut Vec<Effect>| {
        let mut effects = effects;
        while !effects.is_empty() {
            let mut next = Vec::new();
            for effect in effects {
                match effect {
                    Effect::Watch(mut request) => {
                        let (arrival, _) = lumenna_bridge::arrival(&lumenna).unwrap();
                        next.extend(core.resolve(&mut request, arrival).unwrap());
                    }
                    Effect::Host(request) => held.push(Effect::Host(request)),
                    _ => {}
                }
            }
            effects = next;
        }
    };
    let answer = |held: &mut Vec<Effect>| {
        let mut effects = Vec::new();
        for effect in held.drain(..) {
            if let Effect::Host(request) = effect {
                let (operation, mut handle) = request.split();
                effects.extend(core.resolve(&mut handle, lumenna_bridge::answer(&lumenna, operation)).unwrap());
            }
        }
        effects
    };
    run(core.process_event(Event::Start), &mut held);
    run(core.process_event(Event::QuickAdd("Buy milk".to_owned())), &mut held);
    let effects = answer(&mut held);
    run(effects, &mut held);
    run(core.process_event(Event::QuickAdd("Call Sam".to_owned())), &mut held);
    let milk = core.view().screen(0).list.unwrap().items.into_iter().find(|i| i.row.title == "Buy milk").unwrap().row.id;
    run(core.process_event(Event::Focus(milk.clone())), &mut held);
    let effects = answer(&mut held);
    run(effects, &mut held);
    let view = core.view().screen(0);
    assert_eq!(view.list.unwrap().items.len(), 2, "Call Sam was added");
    assert_eq!(view.focus.as_deref(), Some(milk.as_str()), "the person moved to Buy milk after adding Call Sam");
}

#[test]
fn looks_for_reminders_asked_for_while_one_is_with_the_host_go_as_one_after_it() {
    use crux_core::Core;
    use lumenna_app::{DueEvent, HostRequest};
    let core: Core<lumenna_app::Lumenna> = Core::new();
    let looks = |effects: &[Effect]| -> Vec<(String, Option<String>)> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Host(request) => match &request.operation {
                    HostRequest::RemindersDue { since, now } => Some((since.clone(), now.clone())),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    };
    let look = |since: &str, now: &str| Event::Due(DueEvent::Look { since: since.to_owned(), now: Some(now.to_owned()) });
    let mut first = core.process_event(look("2030-01-15T08:00:00Z", "2030-01-15T08:01:00Z"));
    assert_eq!(looks(&first), [("2030-01-15T08:00:00Z".to_owned(), Some("2030-01-15T08:01:00Z".to_owned()))]);
    assert!(looks(&core.process_event(look("2030-01-15T08:01:00Z", "2030-01-15T08:02:00Z"))).is_empty(), "one at a time");
    assert!(looks(&core.process_event(look("2030-01-15T08:02:00Z", "2030-01-15T08:03:00Z"))).is_empty());
    let Some(Effect::Host(request)) = first.pop() else { panic!("a look with the host") };
    let (_, mut handle) = request.split();
    let found = lumenna_app::HostAnswer::Found(Ok(lumenna_records::reminders::DueReminders {
        announcement: String::new(),
        notices: Vec::new(),
        due: Vec::new(),
        missed: Vec::new(),
        missed_summary: String::new(),
        elsewhere: false,
    }), None);
    let next = core.resolve(&mut handle, found).unwrap();
    assert_eq!(
        looks(&next),
        [("2030-01-15T08:01:00Z".to_owned(), Some("2030-01-15T08:03:00Z".to_owned()))],
        "the two asked for meanwhile, as one",
    );
}

// MARK: - Screens

#[test]
fn two_screens_each_keep_their_own_place_row_in_hand_and_question() {
    let mut app = App::new();
    app.add("Buy milk");
    app.add("Call Sam");
    app.send(Event::Open(Place::Tasks));
    let milk = app.id_of("Buy milk");
    app.send(Event::Focus(milk.clone()));
    app.send_on(1, Event::Open(Place::Today));
    app.send_on(1, Event::Day(DayMove::Ask));
    let (first, second) = (app.view(), app.view_on(1));
    assert_eq!(first.place, Some(Place::Tasks));
    assert_eq!(first.focus, Some(milk));
    assert_eq!(first.asking, None, "the question is open on the screen that asked it");
    assert_eq!(second.place, Some(Place::Today));
    assert!(second.asking.is_some());
}

#[test]
fn a_write_on_one_screen_lands_and_is_said_there_and_the_other_shows_it_quietly() {
    let mut app = App::new();
    app.add("Buy milk");
    app.send(Event::Open(Place::Tasks));
    app.send_on(1, Event::Open(Place::Tasks));
    let (first, second) = (app.view().landing, app.view_on(1).landing);
    let there = app.send_on(1, Event::QuickAdd("Call Sam".to_owned()));
    assert!(said(&there).iter().any(|s| s.contains("Call Sam")), "{there:?}");
    assert!(app.view_on(1).landing > second, "it lands where it was made");
    assert_eq!(app.view().landing, first, "and nowhere else");
    assert!(app.titles().contains(&"Call Sam".to_owned()), "both screens show the store as it is");
    let elsewhere = app.session.send_heard(1, Event::QuickAdd("Pay rent".to_owned()), 0);
    assert!(said(&elsewhere).is_empty(), "{elsewhere:?}");
}

#[test]
fn what_one_window_changes_in_settings_the_other_shows() {
    let mut app = App::with_hooks();
    for screen in [0, 1] {
        app.send_on(screen, Event::Settings(SettingsEvent::Open));
    }
    app.send(Event::Settings(SettingsEvent::Set { key: "day-start".to_owned(), value: "07:00".to_owned() }));
    let start = |app: &App| app.view_on(1).settings.unwrap().settings.into_iter().find(|s| s.setting.key == "day-start").unwrap().setting.value;
    assert_eq!(start(&app), setting(&app, "day-start").setting.value);
    app.send_on(1, Event::Settings(SettingsEvent::Close));
    app.send(Event::Settings(SettingsEvent::Set { key: "day-start".to_owned(), value: "08:00".to_owned() }));
    assert_eq!(app.view_on(1).settings, None, "and one closed stays so");
}

#[test]
fn a_new_screen_opens_over_the_store_and_a_closed_one_is_not_opened_again_by_it() {
    let mut app = App::new();
    app.add("Buy milk");
    app.send_on(1, Event::Open(Place::Tasks));
    assert!(app.view_on(1).list.unwrap().items.iter().any(|i| i.row.title == "Buy milk"), "it has the store at once");
    app.send(Event::CloseScreen(1));
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    assert_eq!(app.view_on(1), ViewModel::default(), "the store moving leaves it closed");
    assert!(app.titles().contains(&"Buy milk".to_owned()), "the first screen goes on");
}

#[test]
fn the_first_screen_closed_is_there_for_the_next_window_with_nothing_open_on_it() {
    let mut app = App::new();
    app.add("Buy milk");
    app.send(Event::Filter("milk".to_owned()));
    app.send(Event::Typing(lumenna_app::Typing::Open));
    app.send(Event::Typing(lumenna_app::Typing::Text { text: "Half a tas".to_owned(), cursor: 10 }));
    app.send(Event::Settings(SettingsEvent::Open));
    app.send(Event::Key("rename".to_owned()));
    let before = app.view();
    assert!(before.line.is_some() && before.settings.is_some());

    app.send(Event::CloseScreen(0));
    let after = app.view();
    assert!(after.line.is_none() && after.settings.is_none() && after.asking.is_none(), "{after:?}");
    assert_eq!(after.place, before.place);
    assert!(after.landing >= before.landing && after.went == before.went, "what a shell compares never goes back");
    assert!(app.titles().contains(&"Buy milk".to_owned()));
    app.add("Buy bread");
    assert!(app.titles().contains(&"Buy bread".to_owned()), "and it goes on");
}

#[test]
fn a_reminder_found_on_one_screen_is_due_on_every_screen_and_dismissed_from_any() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.send_on(1, Event::Open(Place::Tasks));
    let since = jiff::Timestamp::now().to_string();
    let tz = jiff::tz::TimeZone::system();
    let now = jiff::ZonedDateTime::now().date().tomorrow().unwrap().at(8, 56, 0, 0).to_zoned_datetime(tz).unwrap().timestamp().to_string();
    app.send_on(1, Event::Due(lumenna_app::DueEvent::Look { since, now: Some(now) }));
    let due = app.view().due;
    assert_eq!(due.len(), 1, "the device's reminders, on the first screen too: {due:?}");
    app.send(Event::Due(lumenna_app::DueEvent::Press { id: due[0].id.clone(), button: "dismiss".to_owned() }));
    assert!(app.view_on(1).due.is_empty(), "dealt with on one screen, gone from the other");
}

// MARK: - What the app asks itself

#[test]
fn put_in_a_block_ends_in_another_day_which_asks_the_day_and_offers_its_blocks() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    let far = jiff::ZonedDateTime::now().date().checked_add(jiff::Span::new().days(20)).unwrap().to_string();
    block(&mut app, "Far off", "10:00", &far, None);
    app.add("Write the report");
    app.send(Event::Run(vec![ActionKind::PutInBlock]));
    let choices = app.view().asking.unwrap().choices.unwrap().choices;
    let last = choices.last().unwrap();
    assert_eq!((last.id.as_str(), last.title.as_str()), (lumenna_app::ANOTHER_DAY, "Another Day"));
    app.send(Event::Answer(Answer::Picked { id: lumenna_app::ANOTHER_DAY.to_owned(), length: None }));
    let asking = app.view().asking.unwrap();
    assert!(matches!(asking.question, Question::Text { .. }), "which day: {:?}", asking.question);
    app.send(Event::Answer(Answer::Text { text: "the twelfth of never".to_owned() }));
    assert!(app.view().asking.unwrap().refusal.is_some(), "a day it cannot read stays asked, with why");
    let day = app.view().asking.unwrap().number;
    app.send(Event::Answer(Answer::Text { text: far }));
    let asking = app.view().asking.unwrap();
    assert!(matches!(asking.question, Question::Pick { .. }), "back to the pick");
    assert!(asking.number > day, "the pick again is a new question, to be asked");
    let titles: Vec<String> = asking.choices.unwrap().choices.into_iter().map(|c| c.title).collect();
    assert!(titles.iter().any(|t| t == "Far off"), "{titles:?}");
}

#[test]
fn another_days_question_and_the_pick_it_leads_back_to_are_each_a_new_question() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    let far = jiff::ZonedDateTime::now().date().checked_add(jiff::Span::new().days(20)).unwrap().to_string();
    block(&mut app, "Far off", "10:00", &far, None);
    app.add("Write the report");
    app.send(Event::Run(vec![ActionKind::PutInBlock]));
    let pick = app.view().asking.unwrap().number;
    app.send(Event::Answer(Answer::Picked { id: lumenna_app::ANOTHER_DAY.to_owned(), length: None }));
    let day = app.view().asking.unwrap().number;
    assert!(day > pick, "which day is asked as a question of its own");
    app.send(Event::Answer(Answer::Text { text: far }));
    let again = app.view().asking.unwrap();
    assert!(again.number > day, "the pick it leads back to is asked anew, not taken for the day's answered");
    assert_eq!(again.refusal, None);
    assert_eq!(again.typed, None, "the day's line is not the next question's");
}

#[test]
fn a_key_a_side_lists_row_does_not_offer_is_refused_there_in_the_cores_words() {
    let mut app = App::new();
    let inbox = sidebar_key(&app, "Inbox");
    app.send(Event::Hold(lumenna_app::Side::Sidebar, inbox));
    let shell = app.send(Event::Run(vec![ActionKind::Rename]));
    assert!(said(&shell).iter().any(|s| s.starts_with("The Inbox keeps its name")), "{shell:?}");
}

#[test]
fn unpair_on_this_devices_own_row_says_it_is_the_device_in_use() {
    use lumenna_records::{DeviceList, DeviceView};
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    // Paired, as the host would list it: a device is listed only once paired.
    let this = DeviceView {
        name: "This PC".to_owned(),
        platform: "windows".to_owned(),
        node_id: "ab12".to_owned(),
        this_device: true,
        paired_at: "2026-10-20T00:00:00Z".to_owned(),
        last_attempt: None,
        last_success: None,
        last_error: None,
        connected: None,
        schema_version: lumenna_core::model::SCHEMA_VERSION,
        status: Vec::new(),
        actions: lumenna_records::actions::device("This PC", "ab12", true, &[]),
        offered: Vec::new(),
    };
    let list = DeviceList { announcement: String::new(), notices: Vec::new(), devices: vec![this], empty: String::new() };
    app.send(Event::Answered(lumenna_app::HostAnswer::Devices(Ok(list))));
    app.send(Event::Hold(lumenna_app::Side::Devices, "ab12".to_owned()));
    let shell = app.send(Event::Run(vec![ActionKind::Unpair]));
    assert!(said(&shell).iter().any(|s| s.starts_with("This is the device you are using")), "{shell:?}");
}

#[test]
fn pairings_words_come_with_the_devices_as_the_shell_is_called_in_them() {
    let mut app = App::new();
    app.send(Event::PairingAs { called: "this watch".to_owned(), nearby: true });
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    let words = app.view().devices.unwrap().words;
    assert!(words.match_message_found.contains("this watch looks again"), "{}", words.match_message_found);
    app.send(Event::PairingAs { called: "this browser".to_owned(), nearby: false });
    assert!(!app.view().devices.unwrap().words.intro.contains("network"), "by code alone");
}

#[test]
fn a_reminder_without_carry_forward_refuses_it_in_the_cores_words() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    let since = jiff::Timestamp::now().to_string();
    let tz = jiff::tz::TimeZone::system();
    let now = jiff::ZonedDateTime::now().date().tomorrow().unwrap().at(8, 56, 0, 0).to_zoned_datetime(tz).unwrap().timestamp().to_string();
    app.send(Event::Due(lumenna_app::DueEvent::Look { since, now: Some(now) }));
    let id = app.view().due[0].id.clone();
    let shell = app.send(Event::Due(lumenna_app::DueEvent::Press { id: id.clone(), button: "carry".to_owned() }));
    assert!(said(&shell).iter().any(|s| s.contains("does not apply")), "{shell:?}");
    assert_eq!(app.view().due.len(), 1, "and it stays due");
}

#[test]
fn a_days_heading_refuses_an_action_the_day_lacks_as_the_days() {
    let mut app = App::new();
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Previous));
    app.send(Event::Focus("summary".to_owned()));
    let shell = app.send(Event::Run(vec![ActionKind::Replan]));
    assert!(said(&shell).iter().any(|s| s.contains("does not apply")), "{shell:?}");
}

#[test]
fn the_details_run_the_task_they_show_and_refuse_what_it_lacks() {
    let mut app = App::new();
    app.add("Write the report");
    let task = app.id_of("Write the report");
    app.send(Event::Open(Place::Today));
    app.send(Event::Details(DetailsEvent::Show(task.clone())));
    let refused = app.send(Event::Details(DetailsEvent::Run(vec![ActionKind::Restore])));
    assert!(said(&refused).iter().any(|s| s.contains("does not apply") || s.contains("not in the trash")), "{refused:?}");
    app.send(Event::Details(DetailsEvent::Run(vec![ActionKind::MarkDone])));
    assert!(app.view().details.unwrap().task.state.iter().any(|s| s == "done" || s == "completed"), "the task shown, done");
}

#[test]
fn a_days_own_action_runs_whatever_row_is_in_hand_and_moves_none() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Next));
    let block = day_keys(&app).into_iter().find(|k| k.starts_with("block:")).unwrap();
    app.send(Event::Focus(block.clone()));
    app.send(Event::RunDay(vec![ActionKind::PlanDay]));
    assert!(app.view().proposal.is_some(), "Plan the Day, from a block's row");
    assert_eq!(app.view().focus, Some(block), "and the block stays in hand");
    app.send(Event::Proposal(lumenna_app::ProposalEvent::Close));
    let shell = app.send(Event::RunDay(vec![ActionKind::EndDay]));
    assert!(said(&shell).iter().any(|s| s.contains("does not apply")), "a day not today has no End the Day: {shell:?}");
}

fn short(offered: &[lumenna_records::Offered], kind: ActionKind) -> lumenna_records::Offered {
    offered.iter().find(|o| o.kind == kind).cloned().unwrap_or_else(|| panic!("{kind:?} among {offered:?}"))
}

#[test]
fn an_action_on_a_row_it_names_puts_that_row_in_hand_and_runs_there() {
    let mut app = App::new();
    app.add("Buy milk");
    app.add("Walk the dog");
    let list = app.view().list.unwrap();
    let dog = list.items.iter().find(|i| i.row.title == "Walk the dog").unwrap();
    let done = list.offered[*dog.actions.iter().find(|at| list.offered[**at as usize].kind == ActionKind::MarkDone).unwrap() as usize].clone();
    app.send(Event::Focus(app.id_of("Buy milk")));

    app.send(Event::ActOn(ActingOn::Row(dog.row.id.clone()), done));
    assert_eq!(app.titles(), ["Buy milk"], "the row it named, not the one in hand");
}

#[test]
fn an_action_on_a_days_row_runs_on_that_row_and_the_days_own_on_the_day() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.add("Write the report");
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Next));
    let day = app.view().day.unwrap();
    let item = day.items.iter().find(|i| i.key.starts_with("block:")).unwrap();
    app.send(Event::ActOn(ActingOn::Row(item.key.clone()), short(&item.offered, ActionKind::AssignTask)));
    assert!(matches!(app.view().asking.map(|a| a.question), Some(Question::Pick { .. })), "Assign a Task's pick");
    assert_eq!(app.view().focus.as_deref(), Some(item.key.as_str()));
    app.send(Event::Cancel);

    app.send(Event::ActOn(ActingOn::Day, short(&day.offered, ActionKind::PlanDay)));
    assert!(app.view().proposal.is_some(), "Plan the Day");
    assert_eq!(app.view().focus.as_deref(), Some(item.key.as_str()), "the block stays in hand");
}

#[test]
fn an_action_on_a_row_gone_since_it_was_offered_says_so_and_changes_nothing() {
    let mut app = App::new();
    app.add("Buy milk");
    let list = app.view().list.unwrap();
    let shell = app.send(Event::ActOn(ActingOn::Row("0000".to_owned()), list.offered[0].clone()));
    assert_eq!(said(&shell), ["That is no longer here."]);
    assert_eq!(app.titles(), ["Buy milk"]);
}

#[test]
fn an_action_on_a_sidebar_row_holds_it_there_and_lands_there() {
    let mut app = App::new();
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Garden", None).unwrap();
    app.session.tick();
    let garden = app.view().sidebar.into_iter().find(|e| e.title == "Garden").unwrap();
    let (main, side) = (app.view().landing, app.view().sidebar_held.landing);
    app.send(Event::ActOn(ActingOn::Held(lumenna_app::Side::Sidebar, garden.key.clone()), short(&garden.offered, ActionKind::Delete)));
    app.send(Event::Answer(Answer::Picked { id: "keep".to_owned(), length: None }));
    let view = app.view();
    assert!(view.sidebar.iter().all(|e| e.title != "Garden"));
    assert!(view.sidebar_held.landing > side);
    assert_eq!(view.landing, main, "the main list's row moved on quietly");
}

#[test]
fn an_action_on_a_device_is_refused_in_the_cores_words_for_that_device() {
    use lumenna_records::{DeviceList, DeviceView};
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    let this = DeviceView {
        name: "This PC".to_owned(),
        platform: "windows".to_owned(),
        node_id: "ab12".to_owned(),
        this_device: true,
        paired_at: "2026-10-20T00:00:00Z".to_owned(),
        last_attempt: None,
        last_success: None,
        last_error: None,
        connected: None,
        schema_version: lumenna_core::model::SCHEMA_VERSION,
        status: Vec::new(),
        actions: lumenna_records::actions::device("This PC", "ab12", true, &[]),
        offered: Vec::new(),
    };
    let list = DeviceList { announcement: String::new(), notices: Vec::new(), devices: vec![this], empty: String::new() };
    app.send(Event::Answered(lumenna_app::HostAnswer::Devices(Ok(list))));
    let device = app.view().devices.unwrap().list.unwrap().devices.remove(0);
    let mut unpair = short(&device.offered, ActionKind::Rename);
    unpair.kind = ActionKind::Unpair;
    unpair.title = "Unpair".to_owned();
    let shell = app.send(Event::ActOn(ActingOn::Held(lumenna_app::Side::Devices, "ab12".to_owned()), unpair));
    assert!(said(&shell).iter().any(|s| s.starts_with("This is the device you are using")), "{shell:?}");
}

#[test]
fn an_action_on_the_details_runs_on_the_task_they_show() {
    let mut app = App::new();
    app.add("Write the report");
    app.add("Buy milk");
    let task = app.id_of("Write the report");
    app.send(Event::Focus(app.id_of("Buy milk")));
    app.send(Event::Details(DetailsEvent::Show(task)));
    let details = app.view().details.unwrap();
    app.send(Event::ActOn(ActingOn::Details, short(&details.task.offered, ActionKind::MarkDone)));
    assert_eq!(app.titles(), ["Buy milk"]);
}

#[test]
fn an_action_on_the_reminder_list_runs_its_own() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.send(Event::Open(Place::Blocks));
    app.send(Event::Run(vec![ActionKind::Reminders]));
    let list = app.view().reminders.expect("the list is open");
    app.send(Event::ActOn(ActingOn::Reminders, list.offered[0].clone()));
    app.send(Event::Answer(Answer::Text { text: "10m after end".to_owned() }));
    assert_eq!(app.view().reminders.unwrap().announcement, "1 reminder");
}

#[test]
fn no_row_in_a_view_carries_its_actions_whole_only_in_short() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.add("Write the report");
    let task = app.id_of("Write the report");
    app.send(Event::Details(DetailsEvent::Show(task)));
    let view = app.view();
    assert!(view.sidebar.iter().all(|e| e.actions.is_empty()) && view.sidebar.iter().any(|e| !e.offered.is_empty()));
    let details = view.details.unwrap().task;
    assert!(details.actions.is_empty() && !details.offered.is_empty());
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Next));
    let day = app.view().day.unwrap();
    assert!(day.actions.is_empty() && !day.offered.is_empty(), "the day's own");
    for item in &day.items {
        assert!(item.actions.is_empty(), "{item:?}");
        assert!(item.block.as_ref().is_none_or(|b| b.actions.is_empty()) && item.sitting.as_ref().is_none_or(|s| s.actions.is_empty()));
    }
    let block = day.items.iter().find(|i| i.key.starts_with("block:")).unwrap();
    app.send(Event::ActOn(ActingOn::Row(block.key.clone()), short(&block.offered, ActionKind::Reminders)));
    let reminders = app.view().reminders.expect("the list is open");
    assert!(reminders.reminders.iter().all(|r| r.actions.is_empty()));
    assert_eq!(reminders.actions.len(), reminders.offered.len(), "Add Reminder, whole for its question's words, and in short");
}

// MARK: - Writes and what waits on them

/// The core alone, its store requests answered by hand, so a write's answer can come after
/// whatever the person does next.
struct ByHand {
    core: crux_core::Core<lumenna_app::Lumenna>,
    lumenna: Arc<Lumenna>,
    /// The writes and reads sent and not yet answered, in order.
    held: Vec<Effect>,
    _dir: tempfile::TempDir,
}

impl ByHand {
    /// Started over a store `seed` has filled.
    fn new(seed: impl FnOnce(&Lumenna)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(dir.path().join("profile").to_str().unwrap()).unwrap();
        seed(&lumenna);
        let mut app = Self { core: crux_core::Core::new(), lumenna, held: Vec::new(), _dir: dir };
        app.send(Event::Start);
        app.answer_all();
        app
    }

    /// Takes in what the app asked: the store at once, the host's answers held.
    fn run(&mut self, effects: Vec<Effect>) {
        let mut effects = effects;
        while !effects.is_empty() {
            let mut next = Vec::new();
            for effect in effects {
                match effect {
                    Effect::Watch(mut request) => {
                        let (arrival, _) = lumenna_bridge::arrival(&self.lumenna).unwrap();
                        next.extend(self.core.resolve(&mut request, arrival).unwrap());
                    }
                    Effect::Host(request) => self.held.push(Effect::Host(request)),
                    _ => {}
                }
            }
            effects = next;
        }
    }

    fn send(&mut self, event: Event) {
        let effects = self.core.process_event(event);
        self.run(effects);
    }

    /// Answers the request held at `at`, as the host would.
    fn answer(&mut self, at: usize) {
        let Effect::Host(request) = self.held.remove(at) else { panic!("not a host request") };
        let (operation, mut handle) = request.split();
        let effects = self.core.resolve(&mut handle, lumenna_bridge::answer(&self.lumenna, operation)).unwrap();
        self.run(effects);
    }

    fn answer_all(&mut self) {
        while !self.held.is_empty() {
            self.answer(0);
        }
    }

    fn view(&self) -> ViewModel {
        self.core.view().screen(0)
    }

    fn id_of(&self, title: &str) -> String {
        self.view().list.unwrap().items.into_iter().find(|i| i.row.title == title).unwrap().row.id
    }
}

#[test]
fn a_write_answered_while_a_question_is_open_leaves_the_question_open_and_where_it_is() {
    let mut app = ByHand::new(|store| {
        store.add_project("Work", None).unwrap();
        store.add_task("Buy milk").unwrap();
    });
    app.send(Event::Focus(app.id_of("Buy milk")));
    app.send(Event::Run(vec![ActionKind::MarkDone]));
    let entry = app.view().sidebar.into_iter().find(|e| e.title == "Work").unwrap();
    let delete = entry.offered.iter().find(|o| o.kind == ActionKind::Delete).unwrap().clone();
    app.send(Event::ActOn(ActingOn::Held(lumenna_app::Side::Sidebar, entry.key), delete));
    assert!(app.view().asking.is_some(), "Delete asks first");
    app.answer(0);
    let view = app.view();
    assert!(view.asking.is_some(), "Mark Done's answer leaves Delete's question open");
    assert_eq!(view.place, Some(Place::Tasks));
    assert!(view.list.unwrap().items.is_empty(), "the task was marked done");
}

#[test]
fn a_write_answered_while_a_line_is_being_added_leaves_the_line_to_its_own_answer() {
    let mut app = ByHand::new(|store| {
        store.add_task("Buy milk").unwrap();
    });
    app.send(Event::Focus(app.id_of("Buy milk")));
    app.send(Event::Run(vec![ActionKind::MarkDone]));
    app.send(Event::Typing(Typing::Open));
    app.send(Event::Typing(Typing::Text { text: "p1".to_owned(), cursor: 2 }));
    app.send(Event::QuickAdd("p1".to_owned()));
    app.answer(0);
    assert!(app.view().line.is_some(), "Mark Done's answer takes nothing of quick add's");
    app.answer(0);
    assert!(app.view().line.is_none(), "its own answer takes the line it added");
}

#[test]
fn a_failed_dismiss_says_why_and_leaves_the_reminder_listed_and_the_question_alone() {
    let mut app = ByHand::new(|_| {});
    let reminder = lumenna_records::reminders::DueReminder {
        key: "not-a-reminder".to_owned(),
        occurrence: "2030-01-15".to_owned(),
        at: "2030-01-15T09:00:00Z".to_owned(),
        target: "nothing".to_owned(),
        kind: "task".to_owned(),
        title: "Pay rent".to_owned(),
        text: "Pay rent is due".to_owned(),
        missed: String::new(),
        dismiss: "Dismiss".to_owned(),
        snooze: "Snooze".to_owned(),
        carry: String::new(),
        replan: String::new(),
        stop: String::new(),
        sitting: String::new(),
        low: String::new(),
    };
    app.send(Event::Answered(lumenna_app::HostAnswer::Found(Ok(lumenna_records::reminders::DueReminders {
        announcement: String::new(),
        notices: Vec::new(),
        due: vec![reminder],
        missed: Vec::new(),
        missed_summary: String::new(),
        elsewhere: false,
    }), None)));
    let due = app.view().due;
    assert_eq!(due.len(), 1);
    let ids: Vec<&str> = due[0].buttons.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["dismiss", "snooze"], "in the order every platform shows them");
    app.send(Event::Day(DayMove::Ask));
    app.send(Event::Due(lumenna_app::DueEvent::Press { id: due[0].id.clone(), button: "dismiss".to_owned() }));
    assert_eq!(app.view().due.len(), 1, "listed until the host has dealt with it");
    app.answer(0);
    let view = app.view();
    assert_eq!(view.due.len(), 1, "it could not be dismissed, so it stays");
    assert_eq!(view.asking.and_then(|a| a.refusal), None, "Go to Day's question is not where the failure goes");
}

#[test]
fn deleting_a_place_from_the_sidebar_while_another_is_shown_stays_where_the_person_is() {
    let mut app = App::new();
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Work", None).unwrap();
    app.session.tick();
    app.send(Event::Open(Place::Today));
    app.send(sidebar_action(&app, "Work", ActionKind::Delete));
    app.send(Event::Answer(Answer::Picked { id: "keep".to_owned(), length: None }));
    assert!(app.view().sidebar.iter().all(|e| e.title != "Work"));
    assert_eq!(app.view().place, Some(Place::Today), "Today was shown, not Work");
}

#[test]
fn a_reminder_dismissed_on_another_device_leaves_the_list_when_the_store_says_so() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    let since = jiff::Timestamp::now().to_string();
    let tz = jiff::tz::TimeZone::system();
    let now = jiff::ZonedDateTime::now().date().tomorrow().unwrap().at(8, 56, 0, 0).to_zoned_datetime(tz).unwrap().timestamp().to_string();
    app.send(Event::Due(lumenna_app::DueEvent::Look { since, now: Some(now) }));
    let due = app.view().due;
    assert_eq!(due.len(), 1);
    let firing = &due[0].firings[0];
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().dismiss_reminder(firing.key.clone(), firing.occurrence.clone()).unwrap();
    app.session.tick();
    assert!(app.view().due.is_empty(), "dismissed elsewhere, dealt with here");
}

#[test]
fn a_reminder_given_again_after_its_block_moved_later_stays_listed_though_the_first_was_dismissed() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    let look = |app: &mut App, hour: i8| {
        let day = jiff::ZonedDateTime::now().date().tomorrow().unwrap();
        let now = day.at(hour, 56, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().timestamp();
        app.send(Event::Due(lumenna_app::DueEvent::Look { since: jiff::Timestamp::now().to_string(), now: Some(now.to_string()) }))
    };
    look(&mut app, 8);
    let due = app.view().due;
    app.send(Event::Due(lumenna_app::DueEvent::Press { id: due[0].id.clone(), button: "dismiss".to_owned() }));
    assert!(app.view().due.is_empty());
    let edit = lumenna_host::BlockEdit { at: Some("10:00".to_owned()), ..Default::default() };
    let other = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    other.edit_block(&due[0].firings[0].target, edit, lumenna_host::BlockScope::Series).unwrap();
    app.session.tick();
    look(&mut app, 9);
    assert_eq!(app.view().due.len(), 1, "said again before ten");
    app.add("Buy milk");
    assert_eq!(app.view().due.len(), 1, "and it stays, whatever the store says next");
}

#[test]
fn snoozing_a_reminder_takes_it_off_the_list_and_puts_what_took_its_place_in_hand_there() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    block(&mut app, "Writing", "09:00", "tomorrow", None);
    let since = jiff::Timestamp::now().to_string();
    let tz = jiff::tz::TimeZone::system();
    let now = jiff::ZonedDateTime::now().date().tomorrow().unwrap().at(8, 56, 0, 0).to_zoned_datetime(tz).unwrap().timestamp().to_string();
    app.send(Event::Due(lumenna_app::DueEvent::Look { since, now: Some(now) }));
    let due = app.view().due;
    assert_eq!(due.len(), 2, "{due:?}");
    let landing = app.view().due_held.landing;
    let shell = app.send(Event::Due(lumenna_app::DueEvent::Press { id: due[0].id.clone(), button: "snooze".to_owned() }));
    assert!(!said(&shell).is_empty(), "the snooze is said");
    let view = app.view();
    assert_eq!(view.due.len(), 1);
    assert_eq!(view.due_held.focus.as_deref(), Some(due[1].id.as_str()), "the next is in hand");
    assert!(view.due_held.landing > landing, "and focus is the list's to move");
}

#[test]
fn an_overruns_replan_opens_on_today_and_its_warning_stays_when_nothing_is_replanned() {
    let mut app = ByHand::new(|_| {});
    let overrun = lumenna_records::reminders::DueReminder {
        key: "overrun".to_owned(),
        occurrence: "2030-01-15".to_owned(),
        at: "2030-01-15T09:00:00Z".to_owned(),
        target: "series".to_owned(),
        kind: "block".to_owned(),
        title: "Deep work".to_owned(),
        text: "Deep work's tasks need more time than it has".to_owned(),
        missed: String::new(),
        dismiss: "Dismiss".to_owned(),
        snooze: "Snooze".to_owned(),
        carry: String::new(),
        replan: "Replan".to_owned(),
        stop: String::new(),
        sitting: String::new(),
        low: String::new(),
    };
    app.send(Event::Answered(lumenna_app::HostAnswer::Found(Ok(lumenna_records::reminders::DueReminders {
        announcement: String::new(),
        notices: Vec::new(),
        due: vec![overrun],
        missed: Vec::new(),
        missed_summary: String::new(),
        elsewhere: false,
    }), None)));
    let due = app.view().due;
    assert_eq!(due[0].buttons[0].id, "replan", "what it offers of its own comes first");
    app.send(Event::Open(Place::Tasks));
    app.send(Event::Due(lumenna_app::DueEvent::Press { id: due[0].id.clone(), button: "replan".to_owned() }));
    let view = app.view();
    assert_eq!(view.place, Some(Place::Today), "Replan from Now is the day's");
    assert_eq!(view.proposal.map(|p| p.kind), Some(ActionKind::Replan));
    app.send(Event::Proposal(ProposalEvent::Close));
    assert!(app.held.is_empty(), "nothing replanned, nothing dismissed");
    assert_eq!(app.view().due.len(), 1);
}

#[test]
fn an_overruns_replan_from_a_notification_the_system_showed_opens_replan_from_now_on_today() {
    // A platform that schedules its reminders with the system never looks for them here, so the
    // warning pressed is none the app holds.
    let mut app = ByHand::new(|_| {});
    app.send(Event::Open(Place::Tasks));
    app.send(Event::Due(lumenna_app::DueEvent::Press { id: "overrun-2030-01-15".to_owned(), button: "replan".to_owned() }));
    let view = app.view();
    assert_eq!(view.place, Some(Place::Today), "Replan from Now is the day's");
    assert_eq!(view.proposal.map(|p| p.kind), Some(ActionKind::Replan));
    app.send(Event::Proposal(ProposalEvent::Close));
    assert!(app.held.is_empty(), "nothing of its own to dismiss");
}

#[test]
fn a_task_deleted_on_one_screen_is_not_left_in_hand_on_another() {
    let mut app = App::new();
    app.add("Buy milk");
    app.add("Call Sam");
    app.send(Event::Open(Place::Tasks));
    let milk = app.id_of("Buy milk");
    app.send(Event::Focus(milk.clone()));
    app.send_on(1, Event::Open(Place::Tasks));
    app.send_on(1, Event::Focus(milk.clone()));
    app.send_on(1, Event::Key("delete".to_owned()));
    let first = app.view();
    assert!(first.list.unwrap().items.iter().all(|i| i.row.id != milk));
    assert_eq!(first.focus, Some(app.id_of("Call Sam")), "the row that took its place is in hand");
}

#[test]
fn redo_puts_back_what_undo_took() {
    let mut app = App::new();
    app.add("Buy milk");
    app.send(Event::Undo);
    assert!(app.titles().is_empty());
    let shell = app.send(Event::Redo);
    assert_eq!(app.titles(), ["Buy milk"]);
    assert!(!said(&shell).is_empty(), "the redo is said");
}

#[test]
fn a_launch_opens_what_it_names_and_what_now_asks_its_question_on_today() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Work", None).unwrap();
    store.add_filter("Urgent", "p1").unwrap();
    app.session.tick();
    app.add("Buy milk @errands");
    app.send(Event::Launch("project:Work".to_owned()));
    assert_eq!(app.view().place, Some(app.place("Work")));
    app.send(Event::Launch("label:errands".to_owned()));
    assert_eq!(app.view().place, Some(app.place("errands")));
    app.send(Event::Launch("filter:Urgent".to_owned()));
    assert!(matches!(app.view().place, Some(Place::Filter { name, .. }) if name == "Urgent"));
    store.delete_filter("Urgent").unwrap();
    app.session.tick();
    app.send(Event::Open(Place::Tasks));
    app.send(Event::Launch("filter:Urgent".to_owned()));
    assert_eq!(app.view().place, Some(Place::Tasks), "a filter deleted is no way in");
    app.send(Event::Launch("what-now".to_owned()));
    assert_eq!(app.view().place, Some(Place::Today));
}

#[test]
fn going_to_now_shows_today_from_any_day() {
    let mut app = App::new();
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Next));
    assert!(!app.view().day.unwrap().today);
    app.send(Event::Day(DayMove::Now));
    let view = app.view();
    assert!(view.day.unwrap().today);
    assert!(view.focus.is_some());
}

#[test]
fn sync_now_says_so_and_then_what_the_round_found() {
    let mut app = App::new();
    app.network();
    let shell = app.send(Event::Devices(lumenna_app::DevicesEvent::SyncNow));
    assert_eq!(said(&shell), ["Syncing"]);
    let asked = app.network();
    let [(id, NetworkRequest::SyncNow)] = &asked[..] else { panic!("{asked:?}") };
    let shell = app.answer_network(*id, NetworkAnswer::Said("Synced with Kitchen Mac.".to_owned()));
    assert!(said(&shell).contains(&"Synced with Kitchen Mac."));
}

#[test]
fn cancelling_a_pairing_gives_it_up_and_waiting_twice_waits_once() {
    use lumenna_app::PairEvent;
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    pair(&mut app, PairEvent::Open("Test browser".to_owned()));
    app.network();
    pair(&mut app, PairEvent::Wait);
    pair(&mut app, PairEvent::Wait);
    let asked = app.network();
    let [(wait, NetworkRequest::Pair { .. })] = &asked[..] else { panic!("one pairing at a time: {asked:?}") };
    let wait = *wait;
    app.answer_network(wait, NetworkAnswer::Code("ab12".to_owned()));
    let pairing = app.view().devices.unwrap().pairing.unwrap();
    assert!(pairing.mine_line.unwrap().ends_with(": ab12"));
    app.answer_network(wait, NetworkAnswer::Words { number: 5, words: vec!["apple".to_owned(), "river".to_owned(), "stone".to_owned()] });
    assert!(app.view().devices.unwrap().pairing.unwrap().matching.unwrap().ends_with(" apple, river, stone."));
    pair(&mut app, PairEvent::Cancel);
    assert!(matches!(app.network()[..], [(_, NetworkRequest::CancelPairing)]));
    app.answer_network(wait, NetworkAnswer::Paired(Err("The pairing was given up.".to_owned())));
    let pairing = app.view().devices.unwrap().pairing.unwrap();
    assert!(!pairing.running);
    pair(&mut app, PairEvent::Cancel);
    assert!(app.view().devices.unwrap().pairing.is_none(), "nothing under way: Cancel closes the screen");
}

#[test]
fn a_new_reminder_from_its_list_is_in_hand_there_and_delete_there_never_trashes_the_task() {
    let mut app = App::new();
    app.add("Pay rent tomorrow");
    app.send(Event::Run(vec![ActionKind::Reminders]));
    let list = app.view().reminders.expect("the list is open");
    assert_eq!(app.view().reminders_title.as_deref(), Some("Reminders for Pay rent"));
    let landing = app.view().reminders_held.landing;
    app.send(Event::ActOn(ActingOn::Reminders, list.offered[0].clone()));
    app.send(Event::Answer(Answer::Text { text: "1h before".to_owned() }));
    let view = app.view();
    let added = view.reminders.unwrap().reminders.into_iter().find(|r| r.own).expect("its own reminder");
    assert_eq!(view.reminders_held.focus, Some(added.id));
    assert!(view.reminders_held.landing > landing, "it lands in the reminder list");
    app.send(Event::Key("delete".to_owned()));
    assert_eq!(app.titles(), ["Pay rent"], "Delete in the reminder list is the reminder's");
}

#[test]
fn typing_in_one_tasks_details_keeps_anothers_and_typing_after_save_survives_its_answer() {
    let mut app = App::new();
    app.add("Buy milk");
    app.add("Call Sam");
    let (milk, sam) = (app.id_of("Buy milk"), app.id_of("Call Sam"));
    app.send(Event::Focus(milk.clone()));
    app.send(Event::Details(DetailsEvent::Field { key: "notes".to_owned(), value: "semi-skimmed".to_owned() }));
    app.send(Event::Focus(sam.clone()));
    app.send(Event::Details(DetailsEvent::Field { key: "notes".to_owned(), value: "about the car".to_owned() }));
    app.send(Event::Focus(milk));
    let details = app.view().details.unwrap();
    assert_eq!(details.fields.notes, "semi-skimmed");
    assert!(details.dirty, "Buy milk's typing was kept");
    app.send(Event::Details(DetailsEvent::Save));
    assert!(!app.view().details.unwrap().dirty);
    app.send(Event::Focus(sam));
    assert_eq!(app.view().details.unwrap().fields.notes, "about the car");
}

#[test]
fn a_question_is_numbered_as_it_opens_and_keeps_what_was_typed_beside_a_refusal() {
    let mut app = App::new();
    app.send(Event::Day(DayMove::Ask));
    let first = app.view().asking.unwrap();
    assert!(first.number > 0);
    app.send(Event::Answer(Answer::Text { text: "the day after never".to_owned() }));
    let refused = app.view().asking.unwrap();
    assert_eq!(refused.number, first.number, "the same question, refused");
    assert_eq!(refused.typed.as_deref(), Some("the day after never"));
    app.send(Event::Cancel);
    app.send(Event::Day(DayMove::Ask));
    assert!(app.view().asking.unwrap().number > first.number, "asked again, it is a new question");
}

#[test]
fn a_length_question_offers_the_usual_lengths_in_words() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.add("Write the report");
    app.send(Event::Run(vec![ActionKind::PutInBlock]));
    let choices = app.view().asking.unwrap().choices.unwrap();
    let block = choices.choices.iter().find(|c| c.title == "Deep work").unwrap().id.clone();
    app.send(Event::Answer(Answer::Picked { id: block, length: None }));
    let asking = app.view().asking.unwrap();
    assert!(asking.lengths.iter().any(|l| l.id == "45m" && l.title == "45 minutes"), "{:?}", asking.lengths);
}

#[test]
fn every_command_key_runs_what_the_table_says_and_a_menu_names_mark_done_as_the_row_has_it() {
    let mut app = App::new();
    app.add("Buy milk");
    app.send(Event::Key("go-today".to_owned()));
    assert_eq!(app.view().place, Some(Place::Today));
    app.send(Event::Key("go-tasks".to_owned()));
    let mark = |app: &App| app.view().commands.into_iter().find(|c| c.id == "mark-done").unwrap();
    assert_eq!(mark(&app).title, "Mark Done");
    assert!(mark(&app).enabled);
    app.send(Event::Key("mark-done".to_owned()));
    assert!(app.titles().is_empty(), "done");
    app.send(Event::Open(Place::History));
    app.send(Event::Focus(app.id_of("Buy milk")));
    assert_eq!(mark(&app).title, "Mark Not Done", "the row's own name for it");
    let shell = app.send(Event::Key("stop-waiting".to_owned()));
    assert!(!said(&shell).is_empty(), "a command the row does not offer is refused in the core's words");
    app.send(Event::Key("new-task".to_owned()));
    assert!(app.view().line.is_some(), "quick add opens");
}

#[test]
fn a_menu_names_what_deletes_as_the_row_in_hand_has_it() {
    let mut app = App::new();
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Work", None).unwrap();
    app.session.tick();
    app.add("Buy milk");
    app.send(Event::Open(Place::Tasks));
    app.send(Event::Focus(app.id_of("Buy milk")));
    let delete = |app: &App| {
        let state = app.view().commands.into_iter().find(|c| c.id == "trash-task").unwrap();
        (state.title, state.enabled)
    };
    assert_eq!(delete(&app), ("Move to Trash".to_owned(), true));
    let work = app.view().sidebar.into_iter().find(|e| e.title == "Work").unwrap().key;
    app.send(Event::Hold(lumenna_app::Side::Sidebar, work));
    assert_eq!(delete(&app), ("Delete".to_owned(), true), "a project goes to no trash");
    app.send(Event::Open(Place::Trash));
    assert_eq!(delete(&app), ("Move to Trash".to_owned(), false), "nothing in hand: the menu's own name");
}

#[test]
fn every_setting_is_on_exactly_one_settings_page() {
    let mut app = App::new();
    let listed = |app: &App| app.view().settings.unwrap().settings.iter().any(|shown| shown.setting.key.starts_with("link"));
    app.send(Event::Settings(SettingsEvent::Open));
    assert!(!listed(&app), "a shell no link reaches is not offered them");
    app.send(Event::Abilities(lumenna_app::Abilities { links: true, ..Default::default() }));
    app.send(Event::Settings(SettingsEvent::Set { key: "links".to_owned(), value: "true".to_owned() }));
    app.send(Event::Background(lumenna_app::BackgroundEvent::Offered { kind: lumenna_records::background::BackgroundKind::WindowsSignIn, on: false }));
    app.send(Event::Settings(SettingsEvent::Open));
    let settings = app.view().settings.unwrap();
    let pages = lumenna_records::fields::settings_pages(false, false);
    assert!(settings.pages.iter().any(|p| p.keys.contains(&"clock".to_owned())), "a shell without a clock of its own is offered it");
    for shown in &settings.settings {
        let on: Vec<&str> = pages.iter().filter(|p| p.keys.contains(&shown.setting.key)).map(|p| p.id.as_str()).collect();
        assert_eq!(on.len(), 1, "{} is on {on:?}", shown.setting.key);
    }
    for page in &pages {
        for key in &page.keys {
            assert!(settings.settings.iter().any(|s| &s.setting.key == key), "{} lists {key}, which is no setting", page.id);
        }
    }
    app.send(Event::Clock(lumenna_records::proposals::TimeStyle::TwentyFourHour));
    let pages = app.view().settings.unwrap().pages;
    assert!(!pages.iter().any(|p| p.keys.contains(&"clock".to_owned())), "a shell with its own clock is not offered it");
    app.send(Event::ClockSetting(lumenna_records::proposals::TimeStyle::TwelveHour));
    let pages = app.view().settings.unwrap().pages;
    assert!(pages.iter().any(|p| p.keys.contains(&"clock".to_owned())), "a shell that follows the setting keeps it");
}

#[test]
fn a_braille_devices_menu_bar_holds_what_applies_now_under_the_name_it_has_there() {
    let mut app = App::new();
    app.add("Buy milk");
    let named = |app: &App, place: &Place, id: &str| {
        lumenna_app::braille::offered_now(lumenna_app::braille::menu_bar(Some(place), false, false), &app.view())
            .into_iter()
            .flat_map(|menu| menu.items)
            .find(|item| item.id == id)
            .map(|item| item.title)
    };
    app.send(Event::Open(Place::Tasks));
    assert_eq!(named(&app, &Place::Tasks, "mark-done").as_deref(), Some("Mark Done"));
    app.send(Event::Key("mark-done".to_owned()));
    assert_eq!(named(&app, &Place::Tasks, "mark-done"), None, "no row left to mark");
    assert!(named(&app, &Place::Tasks, "undo").is_some(), "the screen's own stay");
    app.send(Event::Open(Place::History));
    assert_eq!(named(&app, &Place::History, "mark-done").as_deref(), Some("Mark Not Done"), "the row's own name for it");
}

#[test]
fn a_sidebar_row_with_rows_under_it_says_whether_they_are_shown_and_its_level_where_it_changes() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Work", None).unwrap();
    store.add_project("Reports", Some("Work".to_owned())).unwrap();
    app.session.tick();
    let entry = |app: &App, title: &str| app.view().sidebar.into_iter().find(|e| e.title == title).unwrap();
    assert_eq!(entry(&app, "Work").expanded, Some(true));
    assert_eq!(entry(&app, "Reports").level.as_deref(), Some("level 3"));
    app.send(sidebar_action(&app, "Work", ActionKind::Collapse));
    assert_eq!(entry(&app, "Work").expanded, Some(false));
    assert!(entry(&app, "Reports").hidden);
}

#[test]
fn another_option_of_replan_from_now_is_proposed_in_place_at_the_moment_pinned() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let add = |title: &str, at: &str, minutes: u32, kind: &str| {
        store
            .add_block(lumenna_host::NewBlock {
                title: title.to_owned(),
                at: at.to_owned(),
                minutes,
                date: Some("2026-05-06".to_owned()),
                kind: kind.to_owned(),
                ..lumenna_host::NewBlock::default()
            })
            .unwrap();
    };
    add("Deep work", "09:00", 120, "work");
    add("Lunch", "10:30", 30, "break");
    add("Review", "11:00", 60, "work");
    // Today has a block, so Today offers Replan from Now; its proposal is of the day pinned.
    store
        .add_block(lumenna_host::NewBlock {
            title: "All day".to_owned(),
            at: "00:00".to_owned(),
            minutes: 1440,
            date: Some("today".to_owned()),
            kind: "work".to_owned(),
            ..lumenna_host::NewBlock::default()
        })
        .unwrap();
    app.session.tick();
    app.send(Event::PlanFrom(Some("2026-05-06T10:40".to_owned())));
    app.send(Event::Open(Place::Today));
    app.send(day_action(&app, ActionKind::Replan));
    let proposal = app.view().proposal.expect("Replan from Now's screen");
    let skip = proposal.others.iter().position(|o| o.starts_with("Skip Lunch today")).expect("skipping Lunch is another option");
    let shown = proposal.shown;
    app.send(Event::Proposal(ProposalEvent::Take(skip as u32)));
    let taken = app.view().proposal.unwrap();
    assert!(taken.shown > shown, "a new proposal, in place");
    assert!(taken.changes.iter().any(|c| c.sentence.starts_with("Lunch is skipped") && c.state == "checked"), "{:?}", taken.changes);
}

#[test]
fn an_overrun_the_platform_gave_itself_opens_replan_and_is_dismissed_once_something_is_replanned() {
    let mut app = ByHand::new(|_| {});
    app.send(Event::Open(Place::Tasks));
    app.send(Event::Due(lumenna_app::DueEvent::ReplanFiring {
        key: "0199a000-0000-7000-8000-000000000001".to_owned(),
        occurrence: "2030-01-15".to_owned(),
    }));
    let view = app.view();
    assert_eq!(view.place, Some(Place::Today), "Replan from Now is the day's");
    assert_eq!(view.proposal.map(|p| p.kind), Some(ActionKind::Replan), "never refused, though this list never held it");
    app.answer_all();
    app.send(Event::Proposal(ProposalEvent::Close));
    assert!(app.held.is_empty(), "nothing replanned: nothing dismissed");
}

#[test]
fn a_reminder_dealt_with_elsewhere_leaves_the_list_at_the_next_look_though_the_store_was_never_ticked() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    let since = jiff::Timestamp::now().to_string();
    let tz = jiff::tz::TimeZone::system();
    let at = |minute| jiff::ZonedDateTime::now().date().tomorrow().unwrap().at(8, minute, 0, 0).to_zoned_datetime(tz.clone()).unwrap().timestamp().to_string();
    app.send(Event::Due(lumenna_app::DueEvent::Look { since: since.clone(), now: Some(at(56)) }));
    let due = app.view().due;
    assert_eq!(due.len(), 1);
    let firing = &due[0].firings[0];
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().dismiss_reminder(firing.key.clone(), firing.occurrence.clone()).unwrap();
    app.send(Event::Due(lumenna_app::DueEvent::Look { since: at(56), now: Some(at(57)) }));
    assert!(app.view().due.is_empty(), "the look brought the store as it is");
}

#[test]
fn a_summary_of_missed_reminders_refuses_snooze_in_the_cores_words() {
    let mut app = ByHand::new(|_| {});
    let missed = lumenna_records::reminders::DueReminder {
        key: "0199a000-0000-7000-8000-000000000002".to_owned(),
        occurrence: "2030-01-15".to_owned(),
        at: "2030-01-15T09:00:00Z".to_owned(),
        target: "nothing".to_owned(),
        kind: "task".to_owned(),
        title: "Pay rent".to_owned(),
        text: "Pay rent was due".to_owned(),
        missed: "Pay rent was due".to_owned(),
        dismiss: "Dismiss".to_owned(),
        snooze: "Snooze".to_owned(),
        carry: String::new(),
        replan: String::new(),
        stop: String::new(),
        sitting: String::new(),
        low: String::new(),
    };
    app.send(Event::Answered(lumenna_app::HostAnswer::Found(
        Ok(lumenna_records::reminders::DueReminders {
            announcement: String::new(),
            notices: Vec::new(),
            due: Vec::new(),
            missed: vec![missed],
            missed_summary: "1 reminder missed: Pay rent".to_owned(),
            elsewhere: false,
        }),
        None,
    )));
    let due = app.view().due;
    assert_eq!(due.len(), 1);
    assert!(due[0].buttons.iter().all(|b| b.id != "snooze"));
    app.send(Event::Due(lumenna_app::DueEvent::Press { id: due[0].id.clone(), button: "snooze".to_owned() }));
    assert!(app.held.is_empty(), "nothing is snoozed");
    assert_eq!(app.view().due.len(), 1);
}

#[test]
fn a_second_start_watches_the_store_once() {
    use crux_core::Core;
    let core: Core<lumenna_app::Lumenna> = Core::new();
    let watches = |effects: &[Effect]| effects.iter().filter(|e| matches!(e, Effect::Watch(_))).count();
    assert_eq!(watches(&core.process_event(Event::Start)), 1);
    assert_eq!(watches(&core.process_event(Event::Start)), 0, "a second Start watches nothing more");
}

#[test]
fn a_repeating_block_with_no_day_asks_which_occurrences_in_the_cores_words() {
    let question = lumenna_records::fields::edit_which_question("Standup", "", false);
    let Question::Choose { answers, .. } = question else { panic!() };
    assert_eq!(answers[0].title, "This Day Only");
    let Question::Choose { answers, .. } = lumenna_records::fields::edit_which_question("Standup", "", true) else { panic!() };
    assert_eq!(answers[0].title, "This day only");
}

#[test]
fn levels_are_said_where_they_change_among_the_rows_a_shell_shows() {
    assert_eq!(
        lumenna_app::lines::levels(&[0, 1, 1, 0, 2]),
        [None, Some("level 2".to_owned()), None, Some("level 1".to_owned()), Some("level 3".to_owned())]
    );
}


/// A device's clock, for lines read back in a test.
struct PlainClock;

impl lumenna_app::speech::Clock for PlainClock {
    fn time(&self, clock: &str) -> String {
        clock.to_owned()
    }

    fn day(&self, iso: &str) -> String {
        iso.to_owned()
    }
}

/// What the screen is now and what changed since `before`, as a turn carries it.
fn described(before: Option<&ViewModel>, view: &ViewModel, refusals: &[String]) -> lumenna_app::screen::ScreenView {
    lumenna_app::screen::screen_view(before, view, &lumenna_app::lines::lines(view, &PlainClock), refusals)
}

#[test]
fn a_letter_runs_the_rows_action_of_that_letter_through_the_shared_command() {
    let mut app = App::new();
    app.add("Buy milk");
    app.send(Event::Letter("c".to_owned()));
    assert!(app.titles().is_empty(), "c marks the row done, as the shared table's mark-done does");
}

#[test]
fn a_letter_the_row_does_not_offer_is_refused_in_the_cores_words() {
    let mut app = App::new();
    app.add("Buy milk");
    let shell = app.send(Event::Letter("o".to_owned()));
    assert_eq!(said(&shell).len(), 1, "a task row offers no Restore This Day, and says so");
    assert_eq!(app.titles(), ["Buy milk"]);
}

#[test]
fn a_capital_letter_runs_the_same_as_a_small_one() {
    let mut app = App::new();
    app.add("Buy milk");
    app.send(Event::Letter("C".to_owned()));
    assert!(app.titles().is_empty(), "letters are compared as small letters");
}

#[test]
fn a_letter_for_a_place_runs_the_places_own_command_and_says_what_it_does() {
    let mut app = App::new();
    app.add("Buy milk");
    let shell = app.send(Event::Letter("a".to_owned()));
    assert!(app.view().line.is_some(), "a is New Task on a list of tasks");
    assert!(said(&shell).is_empty());
    app.send(Event::Cancel);
    app.send(Event::Open(Place::Today));
    app.send(Event::Letter("n".to_owned()));
    assert_ne!(app.view().day.as_ref().unwrap().date, "", "n is the next day");
}

#[test]
fn a_letter_that_runs_nothing_here_says_so() {
    let mut app = App::new();
    app.add("Buy milk");
    let shell = app.send(Event::Letter("p".to_owned()));
    assert_eq!(said(&shell), ["Nothing here runs on p."]);
}

#[test]
fn a_letter_undoes_from_wherever_the_person_is() {
    let mut app = App::new();
    app.add("Buy milk");
    let shell = app.send(Event::Letter("u".to_owned()));
    assert!(!said(&shell).is_empty(), "u undoes, wherever the person is");
    assert_eq!(app.titles().len(), 0);
}

#[test]
fn first_letter_moves_the_row_in_hand_and_landing_rises() {
    let mut app = App::new();
    app.add("Apples");
    app.add("Bread");
    app.add("Avocado");
    let first = app.id_of("Apples");
    app.send(Event::Focus(first));
    let before = app.view().landing;
    app.send(Event::FindLetter("b".to_owned()));
    assert_eq!(app.view().focus.as_deref(), Some(app.id_of("Bread").as_str()));
    assert!(app.view().landing > before, "the app moved the row, so the shell lands on it");
}

#[test]
fn first_letter_wraps_round_and_says_when_there_is_none() {
    let mut app = App::new();
    app.add("Apples");
    app.add("Avocado");
    let last = app.id_of("Avocado");
    app.send(Event::Focus(last));
    app.send(Event::FindLetter("a".to_owned()));
    assert_eq!(app.view().focus.as_deref(), Some(app.id_of("Apples").as_str()), "wrapped round to the first");
    let shell = app.send(Event::FindLetter("z".to_owned()));
    assert_eq!(said(&shell), ["No row starts with z."]);
    assert_eq!(app.view().focus.as_deref(), Some(app.id_of("Apples").as_str()), "the row stays where it was");
}

#[test]
fn first_letter_passes_what_is_folded_away() {
    let mut app = App::new();
    app.add("Parent");
    app.add("Sibling");
    let parent = app.id_of("Parent");
    app.send(Event::Focus(parent.clone()));
    app.send(Event::Run(vec![ActionKind::MakeSubtaskOf]));
    let sibling = app.id_of("Sibling");
    app.send(Event::Answer(Answer::Picked { id: sibling.clone(), length: None }));
    app.send(Event::Focus(app.id_of("Sibling")));
    app.send(Event::Run(vec![ActionKind::Collapse]));
    let shell = app.send(Event::FindLetter("p".to_owned()));
    assert_eq!(said(&shell), ["No row starts with p."], "Parent is folded away under Sibling");
}

#[test]
fn the_screen_says_what_is_shown_where_the_row_is_and_what_can_be_done_to_it() {
    let mut app = App::new();
    app.add("Apples");
    app.add("Bread");
    let row = app.id_of("Bread");
    app.send(Event::Focus(row));
    let view = app.view();
    let screen = described(Some(&view), &view, &[]);
    let lumenna_app::screen::Shown::List(list) = screen.shown else { panic!("a list: {:?}", screen.shown) };
    assert_eq!(list.name, "Tasks");
    assert_eq!(list.count, 2);
    let row = list.row.expect("a row in hand");
    assert_eq!(row.line.title, "Bread");
    assert_eq!(row.place, "2 of 2");
    assert!(row.actions.iter().any(|action| action.name == "Mark done" && action.letter == "c"));
    assert!(row.actions.iter().all(|action| action.offered.kind != ActionKind::ErasePermanently || action.letter.is_empty()));
    assert!(screen.changes.is_empty(), "nothing moved between these two looks");
}

#[test]
fn the_screen_says_a_place_was_entered_and_names_it() {
    let mut app = App::new();
    app.add("Apples");
    let before = app.view();
    app.send(Event::Open(Place::Trash));
    let screen = described(Some(&before), &app.view(), &[]);
    assert!(matches!(screen.changes.first(), Some(lumenna_app::screen::ScreenChange::Entered { name, .. }) if *name == Place::Trash.title()), "{:?}", screen.changes);
}

#[test]
fn the_screen_says_a_move_only_when_landing_rose() {
    let mut app = App::new();
    app.add("Apples");
    app.add("Bread");
    let before = app.view();
    app.send(Event::Focus(app.id_of("Apples")));
    let moved_by_person = described(Some(&before), &app.view(), &[]);
    assert!(!moved_by_person.changes.iter().any(|c| matches!(c, lumenna_app::screen::ScreenChange::Moved(_))), "the person's own move is no move to say");
    let before = app.view();
    app.send(Event::FindLetter("b".to_owned()));
    let found = described(Some(&before), &app.view(), &[]);
    assert!(matches!(found.changes.first(), Some(lumenna_app::screen::ScreenChange::Moved(row)) if row.line.title == "Bread"), "{:?}", found.changes);
}

#[test]
fn the_screen_says_a_question_opened_and_a_refusal_in_it() {
    let mut app = App::new();
    app.send(Event::Day(DayMove::Ask));
    let before = app.view();
    assert!(before.asking.is_some());
    let screen = described(None, &before, &[]);
    assert!(screen.changes.iter().any(|c| matches!(c, lumenna_app::screen::ScreenChange::Asked)));
    assert_eq!(screen.shown, lumenna_app::screen::Shown::Question);
    let dialog = screen.dialog.expect("the question, described");
    assert!(dialog.controls.iter().any(|control| control.kind == lumenna_app::dialog::ControlType::Line), "Go to Day asks for a line of text");
    assert!(dialog.controls.iter().any(|control| control.key == "cancel"));
    app.send(Event::Answer(Answer::Text { text: "nonsense day".to_owned() }));
    let refused = described(Some(&before), &app.view(), &[]);
    assert!(refused.changes.iter().any(|c| matches!(c, lumenna_app::screen::ScreenChange::Refused { said: false, .. })));
}

#[test]
fn a_refusal_of_a_letter_is_marked_as_one_for_the_screen() {
    let mut app = App::new();
    app.add("Buy milk");
    let mut effects = app.session.stack.update(Event::Letter("o".to_owned()), app.session.later());
    app.session.store.busy().wait();
    effects.append(&mut app.session.later.lock().unwrap());
    let refused: Vec<String> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Announce(request) if request.operation.refusal => Some(request.operation.text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(refused.len(), 1, "said, and marked as a refusal");
}

// ---------------------------------------------------------------------------------------
// Home and each screen's own actions
// ---------------------------------------------------------------------------------------

#[test]
fn home_lists_the_places_then_what_is_done_from_anywhere_and_enter_opens_the_place_in_hand() {
    use lumenna_app::Side;
    let mut app = App::new();
    app.send(Event::Home);
    let view = app.view();
    let home = view.home.clone().expect("Home is shown");
    assert_eq!(home.title, "Home");
    assert_eq!(home.places[0].entry.title, "Today");
    assert_eq!(home.places[0].letter, "t");
    let ids: Vec<&str> = home.actions.iter().map(|action| action.id.as_str()).collect();
    assert_eq!(ids, ["new-task", "undo", "redo", "what-now", "time-left", "energy-today", "sync-now", "settings", "keyboard-help", "about"]);
    assert_eq!(view.screen_actions, home.actions, "Home's own actions are the screen's");
    assert_eq!(view.sidebar_held.focus.as_ref(), Some(&home.places[0].entry.key), "Home opens on its first place");
    let tasks = home.places.iter().find(|place| place.entry.title == "Tasks").unwrap().entry.key.clone();
    app.send(Event::Hold(Side::Sidebar, tasks));
    app.send(Event::Key("open".to_owned()));
    let view = app.view();
    assert_eq!(view.place, Some(Place::Tasks));
    assert!(view.home.is_none(), "a place opened leaves Home");
    assert_eq!(view.screen_actions.iter().map(|action| action.id.as_str()).collect::<Vec<_>>(), ["new-task", "filter", "undo", "redo"]);
}

#[test]
fn a_letter_on_home_opens_its_place_or_runs_homes_own_action() {
    let mut app = App::new();
    app.send(Event::Home);
    app.send(Event::Letter("k".to_owned()));
    assert_eq!(app.view().place, Some(Place::Tasks));
    assert!(app.view().home.is_none());
    app.send(Event::Home);
    app.send(Event::Letter("a".to_owned()));
    assert!(app.view().line.is_some(), "New Task opens quick add");
}

#[test]
fn a_key_on_one_of_homes_own_actions_never_acts_on_the_place_last_in_hand() {
    use lumenna_app::Side;
    use lumenna_app::key_help::{KeyDevice, letter_event};
    let mut app = App::new();
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Garden", None).unwrap();
    app.session.tick();
    app.send(Event::Home);
    let garden = sidebar_key(&app, "Garden");
    app.send(Event::Hold(Side::Sidebar, garden.clone()));
    // Space with D there deletes a row on a reader and the Speak: refused, no Time Left and no
    // question about the project.
    for device in [KeyDevice::Reader, KeyDevice::OrbitSpeak] {
        let shell = app.send(letter_event(device, "d", ActingOn::ScreenAction).into());
        assert_eq!(said(&shell), ["That does not apply here."], "{device:?}");
        assert_eq!(app.view().asking, None, "{device:?}");
    }
    // Nor does the project's own letter, Rename; one of Home's runs all the same.
    let shell = app.send(letter_on(ActingOn::ScreenAction, "r"));
    assert_eq!((said(&shell), app.view().asking), (vec!["Nothing here runs on r."], None));
    assert_eq!(app.view().sidebar_held.focus, Some(garden), "the place stays in hand");
    app.send(letter_on(ActingOn::ScreenAction, "k"));
    assert_eq!(app.view().place, Some(Place::Tasks));
}

#[test]
fn enter_on_a_heading_on_home_folds_it() {
    use lumenna_app::Side;
    let mut app = App::new();
    app.send(Event::Home);
    app.send(Event::Hold(Side::Sidebar, "group:Projects".to_owned()));
    let shell = app.send(Event::Key("open".to_owned()));
    assert_eq!(said(&shell), ["Collapsed"]);
    assert!(app.view().home.is_some(), "a heading is no place to go");
}

#[test]
fn a_place_renamed_or_made_from_home_leaves_home_shown_its_row_in_hand() {
    let mut app = App::new();
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Wrok", None).unwrap();
    app.session.tick();
    app.send(Event::Open(app.place("Wrok")));
    app.send(Event::Home);
    app.send(sidebar_action(&app, "Wrok", ActionKind::Rename));
    app.send(Event::Answer(Answer::Text { text: "Work".to_owned() }));
    let view = app.view();
    assert!(view.home.is_some(), "renaming a place on Home is not opening it");
    assert_eq!(view.place, Some(app.place("Work")), "the place beneath follows it");
    let work = lumenna_records::places::SidebarEntry::key_of(&lumenna_records::places::SidebarKind::Place(app.place("Work")));
    assert_eq!(view.sidebar_held.focus.as_ref(), Some(&work), "its row in hand follows it");
    let heading = app.view().sidebar.into_iter().find(|e| e.title == "Projects").unwrap();
    let new = heading.offered.into_iter().find(|a| a.kind == ActionKind::New).unwrap();
    app.send(Event::ActOn(ActingOn::Held(lumenna_app::Side::Sidebar, heading.key), new));
    app.send(Event::Answer(Answer::Text { text: "Garden".to_owned() }));
    assert!(app.view().home.is_some(), "a place made from Home is not opened");
}

#[test]
fn what_should_i_work_on_goes_to_today_from_any_place() {
    let mut app = App::new();
    app.send(Event::Open(Place::Trash));
    app.send(Event::Key("what-now".to_owned()));
    assert_eq!(app.view().place, Some(Place::Today));
    let ids: Vec<String> = app.view().screen_actions.into_iter().map(|action| action.id).collect();
    assert!(!ids.contains(&"what-now".to_owned()), "the day offers it of its own, not twice: {ids:?}");
}

#[test]
fn new_project_inside_is_the_project_shown_offering_it() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Work", None).unwrap();
    app.session.tick();
    app.send(Event::Open(app.place("Work")));
    let action = app.view().screen_actions.into_iter().find(|action| action.id == "new-project-inside").expect("offered");
    assert!(action.enabled && action.asks && !action.shell);
    app.send(Event::Key("new-project-inside".to_owned()));
    assert_eq!(app.view().asking.unwrap().action.unwrap().kind, ActionKind::NewInside);
}

#[test]
fn enter_restores_a_task_in_the_trash() {
    let mut app = App::new();
    app.add("Buy milk");
    app.send(Event::Key("delete".to_owned()));
    app.send(Event::Open(Place::Trash));
    assert_eq!(app.titles(), ["Buy milk"]);
    app.send(Event::Key("open".to_owned()));
    assert!(app.titles().is_empty(), "restored");
    app.send(Event::Open(Place::Tasks));
    assert_eq!(app.titles(), ["Buy milk"]);
}

#[test]
fn a_reminders_button_is_pressed_by_its_id() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    let since = jiff::Timestamp::now().to_string();
    let tz = jiff::tz::TimeZone::system();
    let now = jiff::ZonedDateTime::now().date().tomorrow().unwrap().at(8, 56, 0, 0).to_zoned_datetime(tz).unwrap().timestamp().to_string();
    app.send(Event::Due(lumenna_app::DueEvent::Look { since, now: Some(now) }));
    let due = app.view().due;
    assert_eq!(due.len(), 1);
    let shell = app.send(Event::Due(lumenna_app::DueEvent::Press { id: due[0].id.clone(), button: "dismiss".to_owned() }));
    assert!(app.view().due.is_empty(), "{:?}", said(&shell));
}

#[test]
fn reminders_due_look_back_over_the_last_day_by_the_apps_own_clock() {
    let mut app = App::new();
    let started = jiff::ZonedDateTime::now().checked_sub(jiff::SignedDuration::from_mins(90)).unwrap();
    let at = format!("{:02}:{:02}", started.hour(), started.minute());
    block(&mut app, "Deep work", &at, &started.date().to_string(), None);
    app.send(Event::Due(lumenna_app::DueEvent::LookBack));
    let due = app.view().due;
    assert!(!due.is_empty(), "a block's reminder 95 minutes ago is found");
}

#[test]
fn a_settings_page_with_nothing_on_it_for_this_device_is_not_listed() {
    let mut app = App::new();
    app.send(Event::Clock(lumenna_records::proposals::TimeStyle::TwentyFourHour));
    app.send(Event::Settings(SettingsEvent::Open));
    let pages: Vec<String> = app.view().settings.unwrap().pages.into_iter().map(|page| page.id).collect();
    assert!(!pages.contains(&"general".to_owned()), "nothing runs in the background here and the clock is the shell's: {pages:?}");
    assert!(pages.contains(&"devices".to_owned()) && pages.contains(&"export".to_owned()), "a page of buttons stays: {pages:?}");
    app.send(Event::Background(lumenna_app::BackgroundEvent::Offered { kind: lumenna_records::background::BackgroundKind::WindowsSignIn, on: false }));
    let pages = app.view().settings.unwrap().pages;
    let general = pages.iter().find(|page| page.id == "general").expect("the background setting is on General");
    assert_eq!(general.keys, [lumenna_records::background::KEY]);
}

#[test]
fn a_pairing_code_typed_with_spaces_is_dialled_as_one() {
    use lumenna_app::PairEvent;
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    pair(&mut app, PairEvent::Open("Test browser".to_owned()));
    app.network();
    pair(&mut app, PairEvent::Code("ab12 cd34\tef56 ".to_owned()));
    pair(&mut app, PairEvent::Join);
    let dialled = app.network();
    assert!(matches!(&dialled[..], [(_, NetworkRequest::Pair { by: PairBy::Join(code), .. })] if code == "ab12cd34ef56"), "{dialled:?}");
}

// ---------------------------------------------------------------------------------------
// Dialogs as their controls
// ---------------------------------------------------------------------------------------

use lumenna_app::dialog::{ControlMove, ControlSends, ControlShown, ControlType, DialogShown, control_event};

/// The dialog the app has open, as a turn describes it.
fn open_dialog(app: &App) -> DialogShown {
    let view = app.view();
    described(None, &view, &[]).dialog.expect("a dialog is open")
}

/// The control `key` of `dialog`.
fn control(dialog: &DialogShown, key: &str) -> ControlShown {
    dialog.controls.iter().find(|control| control.key == key).cloned().unwrap_or_else(|| panic!("no {key} in {dialog:?}"))
}

/// Does `how` to `control` holding `value`, sending what the core says it sends.
fn work(app: &mut App, control: &ControlShown, value: &str, how: ControlMove) -> Vec<Shell> {
    let mut shell = Vec::new();
    for event in control_event(&control.sends, value, how) {
        shell.extend(app.send(event.into()));
    }
    shell
}

#[test]
fn a_confirmation_is_its_message_then_cancel_and_its_answer_which_is_the_default() {
    let mut app = App::new();
    app.add("Buy milk");
    app.send(Event::Key("delete".to_owned()));
    app.send(Event::Open(Place::Trash));
    app.send(Event::Key("delete".to_owned()));
    let dialog = open_dialog(&app);
    let kinds: Vec<ControlType> = dialog.controls.iter().map(|control| control.kind).collect();
    assert_eq!(kinds, [ControlType::Text, ControlType::Button, ControlType::Button]);
    assert!(control(&dialog, "cancel").cancel);
    assert_eq!(dialog.cancel.len(), 1, "Escape sends its Cancel");
    let yes = control(&dialog, "yes");
    assert!(yes.default);
    assert_eq!(dialog.focus, 1, "it opens on its first button");
    work(&mut app, &yes, "", ControlMove::Pressed);
    assert!(app.titles().is_empty(), "deleted from the trash");
}

#[test]
fn a_question_that_asks_for_a_line_answers_with_what_is_typed_when_pressed() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Work", None).unwrap();
    app.session.tick();
    app.send(sidebar_action(&app, "Work", ActionKind::Rename));
    let dialog = open_dialog(&app);
    let line = control(&dialog, "line");
    assert_eq!((line.kind, line.value.as_str()), (ControlType::Line, "Work"));
    assert!(work(&mut app, &line, "Office", ControlMove::Typed { cursor: 6 }).is_empty(), "typing sends nothing yet");
    let yes = control(&dialog, "yes");
    assert_eq!(yes.sends, ControlSends::Answer, "its button answers with the line's text");
    work(&mut app, &yes, "Office", ControlMove::Pressed);
    assert_eq!(app.view().place, Some(app.place("Office")));
}

#[test]
fn a_pick_is_a_list_of_its_choices_answered_by_the_one_chosen() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Work", None).unwrap();
    app.session.tick();
    app.add("Buy milk");
    app.send(Event::Key("move-to-project".to_owned()));
    let dialog = open_dialog(&app);
    let list = control(&dialog, "choices");
    assert_eq!(list.kind, ControlType::List);
    let work_id = list.options.iter().find(|option| option.title.starts_with("Work")).expect("Work is offered").id.clone();
    work(&mut app, &list, &work_id, ControlMove::Set);
    assert!(app.view().asking.is_none());
    app.send(Event::Open(app.place("Work")));
    assert_eq!(app.titles(), ["Buy milk"]);
}

#[test]
fn quick_add_is_its_line_then_add_which_adds_what_is_typed() {
    let mut app = App::new();
    app.send(Event::Typing(Typing::Open));
    let dialog = open_dialog(&app);
    assert_eq!(dialog.id, "quick-add");
    let line = control(&dialog, "line");
    work(&mut app, &line, "Buy milk", ControlMove::Typed { cursor: 8 });
    let dialog = open_dialog(&app);
    assert!(dialog.controls.iter().any(|control| control.key == "readback"), "what it will add is read back");
    let add = control(&dialog, "add");
    assert!(add.default);
    work(&mut app, &add, "Buy milk", ControlMove::Pressed);
    assert_eq!(app.titles(), ["Buy milk"]);
}

#[test]
fn the_block_form_is_its_fields_then_save_and_cancel() {
    let mut app = App::new();
    app.send(Event::Open(Place::Today));
    app.send(Event::Key("new-block".to_owned()));
    let dialog = open_dialog(&app);
    assert_eq!(dialog.id, "block");
    let title = control(&dialog, "field:title");
    assert_eq!(title.kind, ControlType::Line);
    assert!(dialog.controls.iter().any(|control| control.kind == ControlType::Check), "a block's flags are checks");
    assert_eq!(control(&dialog, "field:start").field, Some(lumenna_records::fields::FieldKind::Time));
    work(&mut app, &title, "Gym", ControlMove::Set);
    let save = control(&open_dialog(&app), "save");
    work(&mut app, &save, "", ControlMove::Pressed);
    assert!(app.view().block_form.is_none(), "saved");
    app.send(Event::Open(Place::Blocks));
    assert_eq!(app.titles(), ["Gym"]);
}

#[test]
fn an_emoji_typed_in_the_task_form_is_drawn_on_its_row_and_said_in_no_line() {
    let mut app = App::new();
    app.add("Water the plants");
    let view = app.view();
    let form = lumenna_app::dialog::task_form(&view, &lumenna_app::lines::lines(&view, &PlainClock)).expect("the task in hand");
    let emoji = control(&form, "field:emoji");
    assert_eq!((emoji.kind, emoji.label.as_str()), (ControlType::Line, "Emoji"));
    work(&mut app, &emoji, "🪴🪴", ControlMove::Typed { cursor: 2 });
    let shell = work(&mut app, &control(&form, "save"), "", ControlMove::Pressed);
    assert!(said(&shell).iter().any(|s| s.contains("one emoji alone")), "two are refused: {shell:?}");
    work(&mut app, &emoji, "🪴", ControlMove::Typed { cursor: 1 });
    let shell = work(&mut app, &control(&form, "save"), "", ControlMove::Pressed);
    assert!(!said(&shell).iter().any(|s| s.contains('🪴')), "the change is said without it: {shell:?}");
    let view = app.view();
    assert_eq!(view.list.as_ref().unwrap().items[0].row.emoji.as_deref(), Some("🪴"));
    let lines = lumenna_app::lines::lines(&view, &PlainClock);
    assert_eq!(lines.list[0].text(), "Water the plants");
    assert!(!lines.list[0].braille.contains('🪴'));
    let details = view.details.unwrap();
    assert!(!details.field_lines.iter().any(|line| line.contains('🪴')), "the details read aloud leave it out: {:?}", details.field_lines);
}

/// Presses the task form's Save.
fn save_task_form(app: &mut App) -> Vec<Shell> {
    let save = control(&task_form_now(app), "save");
    work(app, &save, "", ControlMove::Pressed)
}

/// Sets the open dialog's control `key`, or presses it given nothing.
fn work_open(app: &mut App, key: &str, value: &str) -> Vec<Shell> {
    let found = control(&open_dialog(app), key);
    work(app, &found, value, if value.is_empty() { ControlMove::Pressed } else { ControlMove::Set })
}

/// The task form of the task in hand.
fn task_form_now(app: &App) -> lumenna_app::dialog::DialogShown {
    let view = app.view();
    lumenna_app::dialog::task_form(&view, &lumenna_app::lines::lines(&view, &PlainClock)).expect("the task in hand")
}

#[test]
fn a_field_of_ones_own_added_in_the_task_form_is_a_line_of_it_and_goes_when_emptied() {
    let mut app = App::new();
    app.add("Send the bill");
    let another = control(&task_form_now(&app), "field:another_field");
    assert_eq!((another.kind, another.label.as_str(), another.example.as_str()), (ControlType::Line, "Another field", "Client=Acme"));
    assert_eq!(another.syntax, Some(lumenna_records::Syntax::Field), "the names in use are offered as it is typed");
    work(&mut app, &another, "Client", ControlMove::Typed { cursor: 6 });
    let shell = save_task_form(&mut app);
    assert!(said(&shell).iter().any(|s| s.contains("'Client' is not a field: write its name, an equals sign")), "{shell:?}");
    work(&mut app, &another, "Client = Acme Corp, of Leeds", ControlMove::Typed { cursor: 28 });
    let shell = save_task_form(&mut app);
    assert!(said(&shell).iter().any(|s| s.contains("Set Client to Acme Corp, of Leeds on Send the bill")), "{shell:?}");

    let form = task_form_now(&app);
    let client = control(&form, "field:field:client");
    assert_eq!((client.label.as_str(), client.value.as_str()), ("Client", "Acme Corp, of Leeds"));
    assert_eq!(control(&form, "field:another_field").value, "", "taken in");
    let details = app.view().details.unwrap();
    assert!(details.field_lines.contains(&"Client: Acme Corp, of Leeds".to_owned()), "{:?}", details.field_lines);
    assert_eq!(app.view().list.unwrap().items[0].row.title, "Send the bill");
    let lines = lumenna_app::lines::lines(&app.view(), &PlainClock);
    assert_eq!(lines.list[0].text(), "Send the bill", "a row says none");

    // Another task is offered the name, and takes it as it is spelled.
    app.add("Call them client=Beta");
    assert_eq!(app.view().details.unwrap().task.fields[0], lumenna_records::CustomField { name: "Client".to_owned(), text: "Beta".to_owned() });

    app.send(Event::Focus(app.id_of("Send the bill")));
    work(&mut app, &client, " ", ControlMove::Typed { cursor: 1 });
    let shell = save_task_form(&mut app);
    assert!(said(&shell).iter().any(|s| s.contains("Took Client off Send the bill")), "{shell:?}");
    assert!(app.view().details.unwrap().task.fields.is_empty());
    let shell = app.send(Event::Key("undo".to_owned()));
    assert!(!app.view().details.unwrap().task.fields.is_empty(), "{shell:?}");
}

#[test]
fn a_field_typed_while_a_save_is_on_its_way_is_kept_over_what_was_saved() {
    let mut app = App::new();
    app.add("Send the bill \"Client\"=Acme");
    let id = app.id_of("Send the bill");
    // Another device gives it a field and changes nothing else.
    app.send(Event::Details(DetailsEvent::Field { key: "field:client".to_owned(), value: "Acme Corp".to_owned() }));
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.edit_task(&id, lumenna_host::TaskEdit { fields: Some(vec!["Budget=500".to_owned()]), ..Default::default() }).unwrap();
    app.session.tick();
    app.send(Event::Details(DetailsEvent::Save));
    let fields = app.view().details.unwrap().task.fields;
    assert_eq!(fields.iter().map(|f| format!("{}={}", f.name, f.text)).collect::<Vec<_>>(), ["Budget=500", "Client=Acme Corp"]);
}

#[test]
fn a_projects_fields_are_picked_then_asked_what_they_say() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Work", None).unwrap();
    store.add_task("Call them \"Client\"=Beta").unwrap();
    app.session.tick();
    let entry = app.view().sidebar.into_iter().find(|entry| entry.title == "Work").unwrap();
    app.send(Event::Hold(lumenna_app::Side::Sidebar, entry.key));
    app.send(Event::Letter("f".to_owned()));
    let offered = |app: &App| app.view().asking.unwrap().choices.unwrap().choices.iter().map(|c| (c.title.clone(), c.detail.clone())).collect::<Vec<_>>();
    assert_eq!(offered(&app), [("Client".to_owned(), None), ("New Field".to_owned(), None)]);
    // A name in use is only asked what it says.
    app.send(Event::Answer(Answer::Picked { id: "Client".to_owned(), length: None }));
    let asking = app.view().asking.unwrap();
    assert!(asking.lengths.is_empty(), "no length is asked");
    let Question::Text { title, label, initial, .. } = &asking.question else { panic!("{:?}", asking.question) };
    assert_eq!((title.as_str(), label.as_str(), initial.as_str()), ("Client", "Client", ""));
    let shell = app.send(Event::Answer(Answer::Text { text: "\"Acme\"".to_owned() }));
    assert!(said(&shell).contains(&"Set Client to \"Acme\" on project Work"), "exactly as typed: {shell:?}");
    assert!(app.view().asking.is_none());

    app.send(Event::Letter("f".to_owned()));
    assert_eq!(offered(&app)[0], ("Client".to_owned(), Some("\"Acme\"".to_owned())));
    app.send(Event::Answer(Answer::Picked { id: lumenna_records::custom::NEW_FIELD.to_owned(), length: None }));
    app.send(Event::Answer(Answer::Text { text: "Budget".to_owned() }));
    assert!(app.view().asking.unwrap().refusal.unwrap().contains("is not a field"), "it stays open with why");
    app.send(Event::Answer(Answer::Text { text: "Budget=500".to_owned() }));
    app.send(Event::Letter("f".to_owned()));
    app.send(Event::Answer(Answer::Picked { id: "Client".to_owned(), length: None }));
    let shell = app.send(Event::Answer(Answer::Text { text: String::new() }));
    assert!(said(&shell).contains(&"Took Client off project Work"), "{shell:?}");
    let row = store.list_projects().unwrap().rows.into_iter().find(|row| row.title == "Work").unwrap();
    assert_eq!(row.fields, [lumenna_records::CustomField { name: "Budget".to_owned(), text: "500".to_owned() }]);
}

#[test]
fn a_block_has_fields_of_ones_own_in_its_form_but_not_in_one_days() {
    let mut app = App::new();
    app.send(Event::Open(Place::Today));
    app.send(Event::Key("new-block".to_owned()));
    work_open(&mut app, "field:title", "Gym");
    work_open(&mut app, "field:repeat", "every day");
    work_open(&mut app, "field:another_field", "Trainer=Sam");
    work_open(&mut app, "save", "");
    app.send(Event::Open(Place::Blocks));
    app.send(Event::Key("open".to_owned()));
    let trainer = control(&open_dialog(&app), "field:field:trainer");
    assert_eq!((trainer.label.as_str(), trainer.value.as_str()), ("Trainer", "Sam"));
    work(&mut app, &trainer, "Ada", ControlMove::Set);
    let shell = work_open(&mut app, "save", "");
    assert!(said(&shell).contains(&"Set Trainer to Ada on block Gym"), "{shell:?}");
    let one_day = lumenna_records::block_form().into_iter().find(|field| field.key == "another_field").unwrap().one_day;
    assert!(!one_day);
}

#[test]
fn the_task_form_is_its_fields_then_save_and_cancel_and_comes_up_for_enter() {
    let mut app = App::new();
    app.add("Buy milk");
    let view = app.view();
    let form = lumenna_app::dialog::task_form(&view, &lumenna_app::lines::lines(&view, &PlainClock)).expect("the task in hand");
    let title = control(&form, "field:title");
    assert_eq!(title.value, "Buy milk");
    let priority = control(&form, "field:priority");
    assert_eq!(priority.kind, ControlType::Choice);
    assert!(priority.selected.is_some());
    work(&mut app, &title, "Buy oat milk", ControlMove::Typed { cursor: 12 });
    let save = control(&form, "save");
    work(&mut app, &save, "", ControlMove::Pressed);
    assert_eq!(app.titles(), ["Buy oat milk"]);
    // Enter asks for the task's form: the dialog is the form, its Cancel closing the question too.
    app.send(Event::Key("open".to_owned()));
    let dialog = open_dialog(&app);
    assert!(dialog.id.starts_with("question:"));
    assert!(dialog.controls.iter().any(|control| control.key == "field:title"));
    let cancel = control(&dialog, "cancel");
    work(&mut app, &cancel, "", ControlMove::Pressed);
    assert!(app.view().asking.is_none());
}

#[test]
fn enter_on_a_task_is_its_form_whatever_task_the_details_showed() {
    let mut app = App::new();
    app.add("Write the report");
    app.add("Buy milk");
    app.send(Event::Details(DetailsEvent::Show(app.id_of("Write the report"))));
    app.send(Event::Focus(app.id_of("Buy milk")));
    app.send(Event::Key("open".to_owned()));
    let dialog = open_dialog(&app);
    assert_eq!(control(&dialog, "field:title").value, "Buy milk", "no shell shows the task first");
}

#[test]
fn a_refused_save_leaves_the_task_form_open_and_a_saved_one_closes_it() {
    let mut app = App::new();
    app.add("Buy milk");
    app.send(Event::Key("open".to_owned()));
    let dialog = open_dialog(&app);
    work(&mut app, &control(&dialog, "field:due"), "not a date at all", ControlMove::Set);
    work(&mut app, &control(&dialog, "save"), "", ControlMove::Pressed);
    assert!(app.view().asking.is_some(), "refused: the form stays, with why");
    let dialog = open_dialog(&app);
    assert_eq!(dialog.controls[0].key, "refusal", "{dialog:?}");
    assert!(dialog.prompt.contains(&dialog.controls[0].value), "{dialog:?}");
    work(&mut app, &control(&dialog, "field:due"), "", ControlMove::Set);
    work(&mut app, &control(&dialog, "field:title"), "Buy oat milk", ControlMove::Set);
    work(&mut app, &control(&dialog, "save"), "", ControlMove::Pressed);
    assert!(app.view().asking.is_none(), "saved: the question is answered");
    assert_eq!(app.titles(), ["Buy oat milk"]);
}

#[test]
fn a_settings_page_is_its_settings_as_controls_each_applied_as_it_changes() {
    let mut app = App::new();
    app.send(Event::Settings(SettingsEvent::Open));
    let view = app.view();
    let page = lumenna_app::dialog::settings_page(&view, "planning").expect("the planning page");
    assert!(page.cancel.is_empty(), "nothing to undo: a setting applies as it changes");
    let start = control(&page, "setting:day-start");
    assert_eq!(start.kind, ControlType::Line);
    assert_eq!(start.field, Some(lumenna_records::fields::FieldKind::Time));
    work(&mut app, &start, "07:30", ControlMove::Typed { cursor: 5 });
    work(&mut app, &start, "07:30", ControlMove::Set);
    let view = app.view();
    let page = lumenna_app::dialog::settings_page(&view, "planning").unwrap();
    assert_eq!(control(&page, "setting:day-start").value, "07:30");
    let devices = lumenna_app::dialog::settings_page(&view, "devices").unwrap();
    assert_eq!(control(&devices, "sync-now").sends, ControlSends::Press(vec![lumenna_app::ShellEvent::Key("sync-now".to_owned())]));
    assert_eq!(control(&devices, "pair").sends, ControlSends::Shell("pair".to_owned()));
}

#[test]
fn settings_list_only_what_the_shell_can_do_with_files_and_a_backup_folder() {
    let mut app = App::new();
    app.send(Event::Abilities(lumenna_app::Abilities { files: false, backup_folder: false, own_about: true, ..Default::default() }));
    app.send(Event::Settings(SettingsEvent::Open));
    let settings = app.view().settings.unwrap();
    let pages: Vec<String> = settings.pages.iter().map(|page| page.id.clone()).collect();
    assert!(!pages.contains(&"backups".to_owned()), "a watch saves and keeps nothing: {pages:?}");
    // What was deleted can still be erased from there, on a page that says so and no more.
    let left = page(&app, "export");
    assert_eq!((left.title.as_str(), left.caption.as_str(), left.buttons.len()), ("What Was Deleted", "", 0));
    assert_eq!(left.offered[0].title, "Erase Everything Deleted");
    assert!(settings.exports.is_empty());
    assert!(!settings.settings.iter().any(|shown| shown.setting.key.starts_with("backup-")));
    // A browser saves and picks files, and keeps no folder of backups.
    app.send(Event::Abilities(lumenna_app::Abilities { files: true, backup_folder: false, own_about: true, ..Default::default() }));
    let settings = app.view().settings.unwrap();
    let backups = settings.pages.iter().find(|page| page.id == "backups").expect("a backup can be saved and restored");
    assert!(backups.keys.is_empty(), "no schedule or folder: {:?}", backups.keys);
    let buttons: Vec<&str> = backups.buttons.iter().map(|button| button.id.as_str()).collect();
    assert_eq!(buttons, ["back-up", "restore-backup"]);
    assert!(!settings.exports.is_empty());
    assert!(!settings.settings.iter().any(|shown| shown.setting.key.starts_with("backup-")));
}

#[test]
fn only_a_shell_that_comes_with_lum_offers_to_add_lumenna_to_claude_desktop() {
    let mut app = App::new();
    let offered = |app: &mut App| {
        let pages = app.view().settings.unwrap().pages;
        pages.into_iter().find(|page| page.buttons.iter().any(|button| button.id == "claude-desktop")).map(|page| page.id)
    };
    app.send(Event::Settings(SettingsEvent::Open));
    assert_eq!(offered(&mut app), None, "none said it can");
    app.send(Event::Abilities(lumenna_app::Abilities { claude_desktop: true, ..Default::default() }));
    assert_eq!(offered(&mut app).as_deref(), Some("general"));
}

#[test]
fn enter_names_what_it_runs_on_each_row() {
    let mut app = App::new();
    app.add("Buy milk");
    let list = app.view().list.unwrap();
    let offered: Vec<lumenna_records::Offered> = list.items[0].actions.iter().map(|at| list.offered[*at as usize].clone()).collect();
    assert_eq!(lumenna_app::keys::runs_on("open", &offered).map(|action| action.kind), Some(ActionKind::Edit));
    app.send(Event::Key("delete".to_owned()));
    app.send(Event::Open(Place::Trash));
    let list = app.view().list.unwrap();
    let offered: Vec<lumenna_records::Offered> = list.items[0].actions.iter().map(|at| list.offered[*at as usize].clone()).collect();
    assert_eq!(lumenna_app::keys::runs_on("open", &offered).map(|action| action.kind), Some(ActionKind::Restore));
}

#[test]
fn a_headings_letter_on_home_does_what_enter_does_there() {
    let mut app = App::new();
    app.send(Event::Home);
    let shell = app.send(Event::Letter("p".to_owned()));
    assert_eq!(said(&shell), ["Collapsed"]);
    assert_eq!(app.view().sidebar_held.focus.as_deref(), Some("group:Projects"));
    let shell = app.send(Event::Letter("p".to_owned()));
    assert_eq!(said(&shell), ["Expanded"]);
    assert!(app.view().home.is_some());
}

#[test]
fn new_task_from_home_starts_in_the_inbox_whatever_place_is_beneath() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Work", None).unwrap();
    app.session.tick();
    app.send(Event::Open(app.place("Work")));
    app.send(Event::Home);
    assert_eq!(app.view().quick_add, "");
    app.send(Event::Letter("a".to_owned()));
    assert_eq!(app.view().line.unwrap().text, "", "no project's prefix from Home");
}

#[test]
fn the_lines_a_shell_reads_come_composed() {
    let mut app = App::new();
    app.add("Buy milk p1");
    let details = app.view().details.unwrap();
    assert!(details.field_lines.iter().any(|line| line.starts_with("Priority: ")), "{:?}", details.field_lines);
    assert!(!details.field_lines.iter().any(|line| line.starts_with("Title")), "the title is the details' own heading");
    app.send(Event::Capitals(lumenna_app::Capitals::Sentence));
    app.send(Event::Settings(SettingsEvent::Open));
    let settings = app.view().settings.unwrap();
    let day_start = settings.settings.iter().find(|shown| shown.setting.key == "day-start").unwrap();
    assert_eq!(day_start.line, format!("{}, {}", day_start.setting.title, day_start.typed));
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    let words = app.view().devices.unwrap().words;
    assert_eq!(words.heading, format!("{}. {}", words.title, words.intro_sentence));
    assert!(words.heading.starts_with("Pair a device. "), "{}", words.heading);
    assert_eq!(lumenna_app::screen::prompt(&["Name is taken.", "Rename Work"]), "Name is taken. Rename Work");
    let about = lumenna_app::words::shell_words(lumenna_app::Capitals::Sentence, lumenna_app::words::ThisDevice::Computer).about_lines;
    assert!(about[1].starts_with("Version "), "{about:?}");
}

#[test]
fn a_phones_browse_and_a_watchs_root_come_from_the_sidebar() {
    let app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Work", None).unwrap();
    app.session.tick();
    let arranged = lumenna_app::arrangement::arrangement(&app.view().sidebar, lumenna_app::arrangement::WatchKind::SyncsItself, true);
    let browse: Vec<&str> = arranged.browse.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(browse, ["Upcoming", "Weeks and Months", "Looking Ahead", "Projects", "Labels", "Saved Filters", "Calendars", "Blocks", "Review", "History", "Time Report", "Trash"], "in the view's own capitals");
    let projects = arranged.groups.iter().find(|group| group.group == lumenna_records::places::SidebarGroup::Projects).unwrap();
    assert_eq!(arranged.browse[3].detail, lumenna_records::places::SidebarGroup::Projects.count(projects.entries.len()), "counts what it holds");
    assert!(projects.entries.iter().any(|place| place.title == "Work"));
    assert!(projects.heading.offered.iter().any(|action| action.kind == ActionKind::New), "its New is the heading's");
    assert!(arranged.watch.iter().any(|row| matches!(row, lumenna_app::arrangement::RootRow::Place(place) if place.title == "Work")));
}

#[test]
fn about_is_a_settings_page_only_where_the_shell_has_none_of_its_own() {
    let mut app = App::new();
    app.send(Event::Settings(SettingsEvent::Open));
    let pages = app.view().settings.unwrap().pages;
    assert!(!pages.iter().any(|page| page.id == "about"), "a desktop's menu bar has About, a braille device's Home");
    app.send(Event::Abilities(lumenna_app::Abilities { files: true, backup_folder: false, own_about: false, ..Default::default() }));
    let view = app.view();
    let about = view.settings.as_ref().unwrap().pages.iter().find(|page| page.id == "about").cloned().expect("a phone's About");
    assert!(about.keys.is_empty() && about.buttons.is_empty());
    assert_eq!(about.lines, lumenna_records::words::about_lines());
    assert!(about.lines.iter().any(|line| line.starts_with("Version ")));
    let dialog = lumenna_app::dialog::settings_page(&view, "about").unwrap();
    assert!(dialog.controls.iter().all(|control| control.kind == ControlType::Text), "lines to read and nothing else");
    assert_eq!(dialog.controls.len(), about.lines.len());
}

#[test]
fn upcoming_lists_each_day_ahead_with_its_blocks_then_the_tasks_falling_on_it() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.add("Draft the essay from tomorrow");
    app.add("Pay rent tomorrow");
    app.add("Learn the cello someday");
    app.send(Event::Open(Place::Upcoming));
    let view = app.view();
    let list = view.list.unwrap();
    assert_eq!(list.announcement, "7 days, 1 block and 2 tasks");
    let rows: Vec<(String, String, u32)> = list.items.iter().map(|i| (i.row.role.clone(), i.row.title.clone(), i.row.depth)).collect();
    assert_eq!(rows[0], ("group".to_owned(), "Today".to_owned(), 0));
    assert_eq!(list.items[0].row.value.as_deref(), Some("nothing planned"));
    assert_eq!(rows[1], ("group".to_owned(), "Tomorrow".to_owned(), 0));
    assert_eq!(list.items[1].row.value.as_deref(), Some("1 block and 2 tasks"));
    assert_eq!((rows[2].0.as_str(), rows[2].1.as_str(), rows[2].2), ("block", "Deep work", 1), "the day's blocks first");
    let block = &list.items[2].row;
    assert_eq!((block.due_time.as_deref(), block.ends.as_deref()), (Some("09:00"), Some("10:00")));
    let tasks: Vec<&str> = rows[3..5].iter().map(|(_, title, _)| title.as_str()).collect();
    assert!(tasks.contains(&"Draft the essay") && tasks.contains(&"Pay rent"), "{rows:?}");
    assert!(!rows.iter().any(|(_, title, _)| title == "Learn the cello"), "Someday is on no day");
    assert_eq!(rows.iter().filter(|(role, ..)| role == "group").count(), 7);
    let lines = lumenna_app::lines::lines(&app.view(), &PlainClock);
    assert!(lines.list[2].text().starts_with("09:00 to 10:00, Deep work"), "{}", lines.list[2].text());
    assert_eq!(lines.list[0].title, list.items[0].row.id, "a day is said in the device's own words");
}

/// The Weeks and Months row holding `day`, where a day is a row.
fn on(app: &App, day: jiff::civil::Date) -> lumenna_app::Item {
    app.items().into_iter().find(|item| item.row.id == day.to_string()).unwrap()
}

#[test]
fn weeks_and_months_opens_on_this_week_with_today_in_hand_each_day_saying_what_it_holds() {
    let mut app = App::new();
    let today = jiff::ZonedDateTime::now().date();
    block(&mut app, "Deep work", "09:00", "today", None);
    app.add("Pay rent today");
    app.add("Learn the cello someday");
    app.send(Event::Key("go-weeks".to_owned()));
    let view = app.view();
    assert_eq!((view.place.clone(), view.title.as_str()), (Some(Place::Weeks), "Weeks and Months"));
    assert_eq!(app.items().len(), 7);
    assert_eq!(view.focus, Some(today.to_string()), "today in hand");
    assert_eq!(on(&app, today).row.value.as_deref(), Some("1 block and 1 task"));
    assert!(view.list.unwrap().announcement.ends_with(", 1 block and 1 task"));
    let lines = lumenna_app::lines::lines(&app.view(), &PlainClock);
    assert!(lines.list.iter().any(|line| line.text() == format!("{today}, 1 block and 1 task")), "a day is said in the device's own words");
    app.send(Event::Key("open".to_owned()));
    assert_eq!(app.view().day.map(|day| day.date), Some(today.to_string()), "Enter shows the day");
}

#[test]
fn a_month_is_moved_through_by_the_days_own_commands_which_are_called_by_it() {
    let mut app = App::new();
    let today = jiff::ZonedDateTime::now().date();
    app.send(Event::Key("show-month".to_owned()));
    let titles = |app: &App| app.view().screen_actions.into_iter().map(|action| (action.title, action.enabled)).collect::<Vec<_>>();
    let shown = titles(&app);
    for title in ["Previous Month", "Next Month", "This Month", "Week", "Year"] {
        assert!(shown.contains(&(title.to_owned(), true)), "{title}: {shown:?}");
    }
    assert!(shown.contains(&("Month".to_owned(), false)), "it is shown already");
    let menu = app.view().commands.into_iter().find(|command| command.id == "next-day").unwrap();
    assert_eq!(menu.title, "Next Month");
    assert_eq!(app.items().len(), usize::try_from(today.days_in_month()).unwrap());

    let went = app.view().went;
    let before = app.view();
    let left = app.send(Event::Key("next-day".to_owned()));
    let entered = described(Some(&before), &app.view(), &[]).changes;
    assert!(matches!(entered[..], [lumenna_app::screen::ScreenChange::Entered { .. }]), "another month is another screen: {entered:?}");
    let first = today.first_of_month().checked_add(jiff::Span::new().months(1)).unwrap();
    let view = app.view();
    assert_eq!((view.focus.clone(), view.went), (Some(first.to_string()), went + 1), "its first day in hand, and focus goes there");
    assert!(said(&left).iter().any(|said| said.ends_with(", nothing planned")), "{left:?}");
    app.send(Event::Key("previous-day".to_owned()));
    assert_eq!(app.view().focus, Some(today.to_string()), "back where today is, today is in hand");
    app.send(Event::Key("next-day".to_owned()));
    app.send(Event::Key("go-to-now".to_owned()));
    assert_eq!(app.view().focus, Some(today.to_string()));

    app.send(Event::Key("go-today".to_owned()));
    let menu = app.view().commands.into_iter().find(|command| command.id == "next-day").unwrap();
    assert_eq!(menu.title, "Next Day", "a day's again where a day is shown");
}

#[test]
fn a_year_opens_a_month_and_a_quarter_a_week_and_going_from_one_to_another_keeps_the_day_in_hand() {
    let mut app = App::new();
    app.send(Event::Key("show-year".to_owned()));
    app.send(Event::Key("go-to-day".to_owned()));
    app.send(Event::Answer(Answer::Text { text: "2031-06-18".to_owned() }));
    let view = app.view();
    assert_eq!((view.place, view.focus), (Some(Place::Weeks), Some("month:2031-06-01".to_owned())), "the day asked for, in the year that has it");
    assert_eq!(app.items().len(), 12);
    app.send(Event::Key("open".to_owned()));
    assert_eq!(app.items().len(), 30, "its month");
    assert_eq!(app.view().focus, Some("2031-06-01".to_owned()));
    app.send(Event::Focus("2031-06-18".to_owned()));
    app.send(Event::Key("show-quarter".to_owned()));
    assert_eq!(app.view().focus, Some("week:2031-06-16".to_owned()));
    app.send(Event::Key("open".to_owned()));
    assert_eq!((app.items().len(), app.view().focus), (7, Some("2031-06-16".to_owned())));
    app.send(Event::Key("open".to_owned()));
    assert_eq!(app.view().day.map(|day| day.date), Some("2031-06-16".to_owned()));
    app.send(Event::Open(Place::Weeks));
    assert_eq!(app.view().focus, Some("2031-06-16".to_owned()), "gone back to, as it was left");
    app.send(Event::Key("go-today".to_owned()));
    app.send(Event::Key("show-month".to_owned()));
    assert_eq!(app.view().focus, Some(jiff::ZonedDateTime::now().date().to_string()), "from the day shown, the month that has it");
}

#[test]
fn weeks_are_numbered_where_the_person_has_them_numbered_and_open_on_what_they_chose() {
    let mut app = App::new();
    let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    host.set_setting("week-numbers", "true").unwrap();
    host.set_setting("period", "month").unwrap();
    app.session.tick();
    app.send(Event::Open(Place::Weeks));
    app.send(Event::Key("go-to-day".to_owned()));
    app.send(Event::Answer(Answer::Text { text: "2026-12-30".to_owned() }));
    assert_eq!(app.items().len(), 31, "a month, as chosen");
    let value = |app: &App, id: &str| app.items().into_iter().find(|item| item.row.id == id).unwrap().row.value.unwrap();
    assert_eq!(value(&app, "2026-12-01"), "week 49, nothing planned", "said on the first of each week");
    assert_eq!(value(&app, "2026-12-02"), "nothing planned");
    assert_eq!(value(&app, "2026-12-07"), "week 50, nothing planned");
    app.send(Event::Key("show-week".to_owned()));
    assert!(app.view().list.unwrap().announcement.starts_with("Week 53, 28 December"), "{:?}", app.view().list.unwrap().announcement);
}

#[test]
fn print_asks_which_what_is_shown_first_and_whether_as_braille() {
    use lumenna_app::FilePurpose;
    let mut app = App::new();
    app.send(Event::Clock(lumenna_records::proposals::TimeStyle::TwelveHour));
    block(&mut app, "Write", "09:00", "2031-06-16", None);
    app.send(Event::Key("go-to-day".to_owned()));
    app.send(Event::Answer(Answer::Text { text: "2031-06-16".to_owned() }));
    let asked = |app: &mut App| {
        app.send(Event::Key("print".to_owned()));
        app.view().asking.unwrap().choices.unwrap().choices.into_iter().map(|choice| (choice.id, choice.title)).collect::<Vec<_>>()
    };
    let choice = |id: &str, title: &str| (id.to_owned(), title.to_owned());
    let (day, week, month) = ("Monday 16 June 2031", "16 to 22 June 2031", "June 2031");
    assert_eq!(
        asked(&mut app),
        [choice("day", day), choice("week", week), choice("month", month), choice("day braille", day), choice("week braille", week), choice("month braille", month), choice("day timeline", day), choice("week timeline", week)]
    );
    let print = |app: &mut App, id: &str| {
        let shell = app.send(Event::Answer(Answer::Picked { id: id.to_owned(), length: None }));
        assert!(app.view().asking.is_none());
        let file = shell.iter().find_map(|effect| if let Shell::Save(file) = effect { Some(file.clone()) } else { None }).unwrap();
        (file.name, file.purpose, String::from_utf8(file.bytes).unwrap(), said(&shell).first().map(|said| (*said).to_owned()))
    };
    // Where nothing prints it, it is a page to keep.
    let (name, purpose, page, words) = print(&mut app, "day");
    assert_eq!((name.as_str(), purpose), ("Lumenna 2031-06-16.html", FilePurpose::Keep));
    assert!(page.contains("9:00 AM to 10:00 AM, Write"), "{page}");
    assert_eq!(words.unwrap(), "Made Lumenna 2031-06-16.html, a page to print from a browser");
    app.send(Event::Abilities(lumenna_app::Abilities { prints: true, ..Default::default() }));
    asked(&mut app);
    let (_, purpose, _, words) = print(&mut app, "day");
    assert_eq!((purpose, words), (FilePurpose::Print, None), "the platform's dialog says it is there");
    asked(&mut app);
    let (name, purpose, brf, words) = print(&mut app, "week braille");
    assert_eq!((name.as_str(), purpose), ("Lumenna week of 2031-06-16.brf", FilePurpose::Keep));
    assert!(brf.is_ascii() && brf.contains(",WRITE"), "{brf}");
    assert_eq!(words.unwrap(), "Made Lumenna week of 2031-06-16.brf, 2 braille pages");
    asked(&mut app);
    let (name, purpose, brf, _) = print(&mut app, "day timeline");
    assert_eq!((name.as_str(), purpose), ("Lumenna 2031-06-16 timeline.brf", FilePurpose::Keep));
    assert!(brf.contains("#JI3#JJ = ,WRITE\r\n#JI3#CJ =\r\n"), "{brf}");

    app.send(Event::Key("show-quarter".to_owned()));
    let titles: Vec<String> = asked(&mut app).into_iter().map(|(id, _)| id).collect();
    assert_eq!(titles[..4], ["quarter", "day", "week", "month"], "what is shown first");
    app.send(Event::Cancel);
    // A watch keeps no files, so has nothing to print.
    let offers = |app: &App| app.view().screen_actions.iter().any(|action| action.id == "print");
    assert!(offers(&app));
    app.send(Event::Abilities(lumenna_app::Abilities { files: false, ..Default::default() }));
    assert!(!offers(&app));
}

#[test]
fn the_day_and_the_weeks_are_drawn_for_a_shell_that_draws_and_a_block_dragged_there_is_moved_as_its_form_moves_it() {
    use lumenna_records::drawing::{BoxLook, Grip, dragged};
    let mut app = App::new();
    block(&mut app, "Write", "09:00", "2031-06-16", None);
    block(&mut app, "Standup", "11:00", "2031-06-16", Some("every weekday"));
    app.send(Event::Key("go-to-day".to_owned()));
    app.send(Event::Answer(Answer::Text { text: "2031-06-16".to_owned() }));
    assert_eq!(app.view().drawing, None, "only for a shell that draws");
    app.send(Event::Abilities(lumenna_app::Abilities { draws: true, ..Default::default() }));
    let drawn = |app: &App, title: &str| app.view().drawing.unwrap().boxes.into_iter().find(|b| b.title == title).unwrap();
    let write = drawn(&app, "Write");
    app.send(Event::Focus(write.key.clone()));
    assert!(drawn(&app, "Write").held && !drawn(&app, "Standup").held, "the row in hand is marked");
    // An hour and a half later, and let go of.
    let drop = |drawn: &lumenna_records::drawing::DrawnBox, grip| Event::MoveBlock { block: drawn.block.clone().unwrap(), grip, start: drawn.start, end: drawn.end };
    app.send(drop(&dragged(&write, Grip::Whole, 90.0 / 1440.0, false), Grip::Whole));
    assert_eq!(drawn(&app, "Write").detail, "10:30 to 11:30");
    assert_eq!(app.view().focus, Some(write.key.clone()), "still in hand");
    let left = app.send(drop(&drawn(&app, "Write"), Grip::Whole));
    assert_eq!(said(&left), Vec::<String>::new(), "let go of where it was, nothing changes");
    app.send(Event::Undo);
    assert_eq!(drawn(&app, "Write").detail, "09:00 to 10:00");
    // Made longer on another device while it was dragged: moved, it is still as long.
    let moved = dragged(&drawn(&app, "Write"), Grip::Whole, 60.0 / 1440.0, false);
    let series = write.block.clone().unwrap().split_once('@').unwrap().0.to_owned();
    let longer = lumenna_records::types::BlockEdit { minutes: Some(90), ..Default::default() };
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().edit_block(&series, longer, lumenna_records::types::BlockScope::Series).unwrap();
    app.session.tick();
    app.send(drop(&moved, Grip::Whole));
    assert_eq!(drawn(&app, "Write").detail, "10:00 to 11:30");
    // One that repeats asks for which days.
    let longer = dragged(&drawn(&app, "Standup"), Grip::End, 30.0 / 1440.0, false);
    app.send(drop(&longer, Grip::End));
    assert!(matches!(app.view().asking.unwrap().question, Question::Choose { .. }));
    app.send(Event::Answer(Answer::Picked { id: "day".to_owned(), length: None }));
    assert_eq!((app.view().asking, drawn(&app, "Standup").end), (None, longer.end));
    // The week has it too, and its next day as it was.
    app.send(Event::Key("show-week".to_owned()));
    let week = app.view().drawing.unwrap();
    assert_eq!(week.columns.len(), 7);
    let standups: Vec<u32> = week.boxes.iter().filter(|b| b.title == "Standup").map(|b| b.end).collect();
    assert_eq!(standups, [longer.end, 720, 720, 720, 720]);
    assert!(week.boxes.iter().all(|b| b.look != BoxLook::Free));
    app.send(Event::Home);
    assert_eq!(app.view().drawing, None);
    app.send(Event::Open(Place::Today));
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().set_setting("drawing", "never").unwrap();
    app.session.tick();
    assert_eq!(app.view().drawing, None, "nor where the person has it off");
}

#[test]
fn how_long_a_meeting_of_a_calendars_went_on_is_dragged_for_its_day_alone_and_nothing_is_asked() {
    use lumenna_records::drawing::{Grip, dragged};
    let mut app = App::new();
    let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    host.keep_accounts_with(|| Some(vec![7; 32]));
    host.act_online_now(lumenna_records::calendars::add(), Answer::Text { text: published_as("RRULE:FREQ=DAILY\r\n") }).unwrap();
    app.session.tick();
    app.send(Event::Abilities(lumenna_app::Abilities { draws: true, ..Default::default() }));
    app.send(Event::Key("next-day".to_owned()));
    let drawn = |app: &App| app.view().drawing.unwrap().boxes.into_iter().find(|b| b.title == "Standup").unwrap();
    let longer = dragged(&drawn(&app), Grip::End, 30.0 / 1440.0, false);
    app.send(Event::MoveBlock { block: longer.block.clone().unwrap(), grip: Grip::End, start: longer.start, end: longer.end });
    assert_eq!((app.view().asking, drawn(&app).end), (None, longer.end), "every day of it is the calendar's");
    app.send(Event::Key("next-day".to_owned()));
    assert_eq!(drawn(&app).end, longer.end - 30);
}

#[test]
fn enter_on_a_day_of_upcoming_shows_that_day_and_on_a_block_puts_it_in_hand_there() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.send(Event::Open(Place::Upcoming));
    let tomorrow = app.items()[1].row.id.clone();
    app.send(Event::Focus(tomorrow.clone()));
    app.send(Event::Key("open".to_owned()));
    let view = app.view();
    assert_eq!(view.place, Some(Place::Today));
    assert_eq!(view.day.as_ref().map(|d| d.date.clone()), Some(tomorrow.clone()), "that day is shown");
    app.send(Event::Open(Place::Upcoming));
    let block = app.items()[2].row.id.clone();
    app.send(Event::Focus(block.clone()));
    app.send(Event::Key("open".to_owned()));
    let view = app.view();
    assert_eq!(view.day.map(|d| d.date), Some(tomorrow));
    assert_eq!(view.focus, Some(format!("block:{block}")), "the block in hand on its day");
}

#[test]
fn a_task_not_yet_started_or_someday_is_left_out_of_tasks_but_kept_in_its_project() {
    let mut app = App::new();
    app.add("Draft the essay from next week");
    app.add("Learn the cello someday");
    app.add("Buy milk");
    app.send(Event::Open(Place::Tasks));
    assert_eq!(app.titles(), ["Buy milk"]);
    app.send(Event::Open(app.place("Inbox")));
    let titles = app.titles();
    assert!(titles.contains(&"Draft the essay".to_owned()) && titles.contains(&"Learn the cello".to_owned()), "{titles:?}");
    let cello = app.items().into_iter().find(|i| i.row.title == "Learn the cello").unwrap();
    assert!(cello.row.state.contains(&"someday".to_owned()));
    let essay = app.items().into_iter().find(|i| i.row.title == "Draft the essay").unwrap();
    assert!(essay.row.value.as_deref().is_some_and(|v| v.starts_with("starts ")), "{:?}", essay.row.value);
}

#[test]
fn the_task_form_saves_a_start_and_a_deadline_and_a_date_ends_someday() {
    let mut app = App::new();
    app.add("Learn the cello someday");
    let id = Lumenna::open(app.profile.to_str().unwrap()).unwrap().list_tasks("someday").unwrap().rows[0].id.clone();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let shown = store.show_task(&id).unwrap().task;
    assert_eq!(shown.start.as_deref(), Some("someday"));
    let fields = lumenna_records::form::task_fields(shown.clone());
    assert_eq!(fields.start, "someday");
    let edit = lumenna_records::form::task_edit(shown, lumenna_records::form::TaskFields { due: "friday".to_owned(), ..fields }).unwrap();
    store.edit_task(&id, edit).unwrap();
    let after = store.show_task(&id).unwrap().task;
    assert_eq!(after.start, None, "given a date, it is Someday no longer");
    let edit = lumenna_records::TaskEdit { start: Some("next monday".to_owned()), deadline: Some("2027-01-15".to_owned()), ..Default::default() };
    store.edit_task(&id, edit).unwrap();
    let after = store.show_task(&id).unwrap().task;
    assert!(after.start.as_deref().is_some_and(|s| s.parse::<jiff::civil::Date>().is_ok()), "{:?}", after.start);
    assert_eq!(after.deadline.as_deref(), Some("2027-01-15"));
}

#[test]
fn going_back_to_upcoming_from_the_day_it_showed_finds_the_day_in_hand() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    app.send(Event::Open(Place::Upcoming));
    let tomorrow = app.items()[1].row.id.clone();
    app.send(Event::Focus(tomorrow.clone()));
    app.send(Event::Key("open".to_owned()));
    assert_eq!(app.view().place, Some(Place::Today));
    app.send(Event::Open(Place::Upcoming));
    assert_eq!(app.view().focus, Some(tomorrow));
}

#[test]
fn a_task_put_off_five_times_is_asked_about_in_the_review_and_answered_there_and_its_details_say_the_question() {
    let mut app = App::new();
    app.add("Call the dentist tomorrow");
    let id = app.id_of("Call the dentist");
    let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    for days in 2..=6 {
        let edit = lumenna_records::TaskEdit { due: Some(format!("in {days} days")), ..Default::default() };
        host.edit_task(&id, edit).unwrap();
    }
    app.session.tick();
    app.send(Event::Open(Place::Review));
    let list = app.view().list.unwrap();
    assert_eq!(list.announcement, "1 task to reconsider");
    let row = &list.items[0].row;
    assert_eq!(row.title, "Call the dentist");
    assert!(row.value.as_deref().unwrap().starts_with("put off 5 times"), "{:?}", row.value);
    let reconsider = list.items[0].actions.iter().map(|at| list.offered[*at as usize].clone()).find(|o| o.kind == ActionKind::Reconsider).unwrap();
    assert!(reconsider.primary, "the answer is shown by itself");
    let details = app.view().details.expect("its details show it");
    let asking = details.lines.iter().find(|line| line.key == "asking").expect("its question is among its lines");
    assert_eq!(asking.value, "Call the dentist has been put off 5 times. Take its date away, or drop it?");

    app.send(Event::ActOn(ActingOn::Row(id.clone()), reconsider));
    let asked = app.view().asking.expect("its question is open");
    let Question::Choose { answers, .. } = asked.question else { panic!("a choice: {:?}", asked.question) };
    assert_eq!(answers.iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), ["Keep It", "Take Its Date Away", "Drop It"]);
    let shell = app.send(Event::Answer(Answer::Picked { id: "no-date".to_owned(), length: None }));
    assert!(said(&shell).iter().any(|s| s.contains("has no due date now")), "{shell:?}");
    assert!(app.view().list.unwrap().items.is_empty(), "answered, it leaves the review");
    assert_eq!(app.view().list.unwrap().empty, lumenna_records::review::review(&Default::default(), &jiff::ZonedDateTime::now()).unwrap().empty);
}

#[test]
fn a_repeating_tasks_streak_is_said_in_its_details_and_the_review_is_a_place_of_its_own() {
    let mut app = App::new();
    app.add("Stretch every day");
    app.send(Event::Open(Place::Tasks));
    let id = app.id_of("Stretch");
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().complete_task(&id).unwrap();
    app.session.tick();
    app.send(Event::Focus(id.clone()));
    let details = app.view().details.expect("its details show it");
    let streak = details.lines.iter().find(|line| line.key == "streak").expect("a streak line");
    assert_eq!((streak.label.as_str(), streak.value.as_str()), ("Streak", "done last time"));
    assert_eq!(details.task.streak.as_deref(), Some("done last time"));

    app.send(Event::Key("go-review".to_owned()));
    assert_eq!(app.view().place, Some(Place::Review));
    let ids: Vec<String> = app.view().screen_actions.iter().map(|a| a.id.clone()).collect();
    assert_eq!(ids, ["undo", "redo"], "nothing is added to the review");
}

#[test]
fn a_running_timer_says_once_when_its_planned_length_runs_out_and_its_stop_timer_stops_it() {
    let mut app = App::new();
    let today = jiff::ZonedDateTime::now().date().to_string();
    block(&mut app, "Deep work", "00:00", &today, None);
    app.add("Write report");
    {
        let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
        let block = host.list_blocks().unwrap().rows[0].id.clone();
        let task = host.list_tasks("").unwrap().rows[0].id.clone();
        host.assign(&task, &block, Some(today.clone()), Some(25)).unwrap();
        let sitting = host.plan(None).unwrap().blocks[0].assignments[0].id.clone();
        host.start_timer(&sitting).unwrap();
    }
    app.session.tick();
    let shell = app.send(Event::Key("time-left".to_owned()));
    assert!(
        said(&shell).iter().any(|s| s.starts_with("The timer is running on Write report") && s.contains("25 minutes left of 25 minutes")),
        "{shell:?}"
    );
    let since = jiff::Timestamp::now().to_string();
    let later = jiff::Timestamp::now().checked_add(jiff::SignedDuration::from_mins(26)).unwrap().to_string();
    let shell = app.send(Event::Due(lumenna_app::DueEvent::Look { since, now: Some(later.clone()) }));
    assert!(said(&shell).contains(&"Write report's 25 minutes are up"), "{shell:?}");
    // Only the running out: the block's own reminders may fall in the window too, by the clock.
    let up = |app: &App| app.view().due.into_iter().filter(|d| d.text.ends_with("are up")).collect::<Vec<_>>();
    let due = up(&app);
    assert_eq!(due.len(), 1);
    let ids: Vec<&str> = due[0].buttons.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["stop", "dismiss"], "Stop Timer first, and no Snooze: it is said once");
    assert_eq!(due[0].buttons[0].title, "Stop Timer");
    let shell = app.send(Event::Due(lumenna_app::DueEvent::Press { id: due[0].id.clone(), button: "snooze".to_owned() }));
    assert!(said(&shell).contains(&"Time running out is said once, not snoozed."), "{shell:?}");
    app.send(Event::Due(lumenna_app::DueEvent::Press { id: due[0].id.clone(), button: "stop".to_owned() }));
    assert!(up(&app).is_empty(), "dealt with");
    let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    assert!(!host.timer_now(None).unwrap().running, "its timer stopped");
    let again = host.reminders_due(jiff::Timestamp::now().to_string(), Some(later)).unwrap();
    assert!(!again.due.iter().any(|d| d.text.ends_with("are up")), "never said again");
}

#[test]
fn the_time_report_is_a_place_after_history_reading_what_sittings_logged_by_week_project_and_label() {
    let mut app = App::new();
    let today = jiff::ZonedDateTime::now().date().to_string();
    block(&mut app, "Deep work", "00:00", &today, None);
    app.add("Write report");
    {
        let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
        let block = host.list_blocks().unwrap().rows[0].id.clone();
        let task = host.list_tasks("").unwrap().rows[0].id.clone();
        host.assign(&task, &block, Some(today), None).unwrap();
        let sitting = host.plan(None).unwrap().blocks[0].assignments[0].id.clone();
        host.stop_timer(&sitting, Some(40)).unwrap();
    }
    app.session.tick();
    app.send(Event::Key("go-report".to_owned()));
    let view = app.view();
    assert_eq!((view.place, view.title.as_str()), (Some(Place::Report), "Time Report"));
    let list = view.list.unwrap();
    assert_eq!(list.announcement, "40 minutes logged in the last 4 weeks");
    let lines: Vec<(u32, String, Option<String>)> =
        list.items.iter().map(|i| (i.row.depth, i.row.title.clone(), i.row.value.clone())).collect();
    assert_eq!(lines[0], (0, "By Week".to_owned(), Some("40 minutes logged, 1 task without an estimate".to_owned())));
    assert_eq!(lines[1], (1, "This week".to_owned(), Some("40 minutes logged, 1 task without an estimate".to_owned())));
    assert!(lines.iter().any(|(depth, title, _)| *depth == 1 && title == "Inbox"), "{lines:?}");
    let sidebar = app.view().sidebar;
    let at = |title: &str| sidebar.iter().position(|e| e.title == title).unwrap();
    assert_eq!((at("Time Report"), at("Trash")), (at("History") + 1, at("History") + 2));
    app.send(Event::Capitals(lumenna_app::Capitals::Sentence));
    let view = app.view();
    assert_eq!((view.title.as_str(), view.list.unwrap().items[0].row.title.as_str()), ("Time report", "By week"));
}

#[test]
fn looking_ahead_says_how_full_the_weeks_are_what_would_be_late_and_when_a_project_is_done() {
    let mut app = App::new();
    let today = jiff::ZonedDateTime::now().date();
    {
        let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
        host.add_project("Shed", None).unwrap();
        host.add_block(lumenna_host::NewBlock { title: "Deep work".to_owned(), at: "09:00".to_owned(), minutes: 120, kind: "work".to_owned(), date: Some(today.tomorrow().unwrap().to_string()), repeat: Some("every day".to_owned()), ..Default::default() }).unwrap();
        host.add_task("Paint the shed #Shed 1h").unwrap();
        let book = host.add_task("Write a book 90h by tomorrow").unwrap().affected.tasks[0].clone();
        let part = host.add_task("Choose a title 1h").unwrap().affected.tasks[0].clone();
        host.move_task(&part, lumenna_host::MoveTarget::Parent { id: book }).unwrap();
    }
    app.session.tick();
    app.send(Event::Key("go-ahead".to_owned()));
    let view = app.view();
    assert_eq!((view.place, view.title.as_str()), (Some(Place::Ahead), "Looking Ahead"));
    let list = view.list.unwrap();
    let headings: Vec<&str> = list.items.iter().filter(|i| i.row.depth == 0).map(|i| i.row.title.as_str()).collect();
    assert_eq!(headings, ["Workload", "Would Be Late", "Projects"], "{:?}", list.announcement);
    assert!(list.items.iter().any(|i| i.row.title == "Write a book"), "late");
    let shed = list.items.iter().find(|i| i.row.title == "Shed").expect("the project");
    assert!(shed.row.value.as_deref().unwrap().starts_with("done "), "{:?}", shed.row);

    // A task in it is a task's row: Enter shows it, and its details say what is foreseen of it with its subtask.
    let late = list.items.iter().find(|i| i.row.title == "Write a book").unwrap().clone();
    app.send(Event::KeyOn(ActingOn::Row(late.key.clone()), "open".to_owned()));
    let details = app.view().details.expect("its details");
    let ahead = details.lines.iter().find(|line| line.key == "ahead").expect("told of in the details");
    assert!(ahead.value.starts_with("Done about ") && ahead.value.ends_with(", Choose a title last"), "{ahead:?}");

    app.send(Event::Capitals(lumenna_app::Capitals::Sentence));
    let view = app.view();
    assert_eq!((view.title.as_str(), view.list.unwrap().items[0].row.title.as_str()), ("Looking ahead", "Workload"));
}

#[test]
fn energy_today_asks_from_any_place_and_the_answer_is_said_and_marked() {
    let mut app = App::new();
    app.send(Event::Open(Place::Trash));
    app.send(Event::Key("energy-today".to_owned()));
    assert_eq!(app.view().place, Some(Place::Today));
    let asked = app.view().asking.expect("the check-in is asked");
    let Question::Choose { title, answers, .. } = asked.question else { panic!("a choice: {:?}", asked.question) };
    assert_eq!(title, "How Is Your Energy Today?");
    assert_eq!(answers.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["low", "medium", "high"]);
    let shell = app.send(Event::Answer(Answer::Picked { id: "low".to_owned(), length: None }));
    assert!(said(&shell).iter().any(|s| s.starts_with("You are low today.")), "{shell:?}");
    assert!(app.view().asking.is_none(), "answered, it closes");
    // Asked again, what was said is marked.
    app.send(Event::Key("energy-today".to_owned()));
    let Question::Choose { answers, .. } = app.view().asking.unwrap().question else { panic!("a choice") };
    assert_eq!(answers[0].detail.as_deref(), Some("as you said"));
}

#[test]
fn a_tasks_energy_is_rated_from_its_row() {
    let mut app = App::new();
    app.add("Write the essay");
    let id = app.id_of("Write the essay");
    let list = app.view().list.unwrap();
    let energy = list.items[0].actions.iter().map(|at| list.offered[*at as usize].clone()).find(|o| o.kind == ActionKind::Energy).expect("offered");
    app.send(Event::ActOn(ActingOn::Row(id.clone()), energy));
    let Question::Choose { answers, .. } = app.view().asking.unwrap().question else { panic!("a choice") };
    assert_eq!(answers.iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), ["Not Rated", "Low", "Medium", "High"]);
    app.send(Event::Answer(Answer::Picked { id: "high".to_owned(), length: None }));
    let shown = Lumenna::open(app.profile.to_str().unwrap()).unwrap().show_task(&id).unwrap();
    assert_eq!(shown.task.energy.as_deref(), Some("high"));
}

// ---------------------------------------------------------------------------------------
// Sections: the task form's field, the menus' command, the headings
// ---------------------------------------------------------------------------------------

/// A store with Work, sectioned Drafts and Final, and Home with none; "Write report" in Work,
/// in hand, with Work shown.
fn sectioned() -> App {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Work", None).unwrap();
    store.add_project("Home", None).unwrap();
    store.add_section("Work", "Drafts").unwrap();
    store.add_section("Work", "Final").unwrap();
    app.session.tick();
    app.add("Write report #Work");
    app.send(Event::Open(app.place("Work")));
    app.send(Event::Focus(app.id_of("Write report")));
    app
}

#[test]
fn the_task_forms_section_offers_its_projects_sections_and_saves_the_one_chosen() {
    let mut app = sectioned();
    let view = app.view();
    let form = lumenna_app::dialog::task_form(&view, &lumenna_app::lines::lines(&view, &PlainClock)).expect("the task in hand");
    let section = control(&form, "field:section");
    assert_eq!((section.kind, section.label.as_str(), section.selected), (ControlType::Choice, "Section", Some(0)), "under none");
    let offered: Vec<&str> = section.options.iter().map(|option| option.title.as_str()).collect();
    assert_eq!(offered, ["No Section", "Drafts", "Final"]);
    let keys: Vec<&str> = form.controls.iter().map(|control| control.key.as_str()).collect();
    let at = |key: &str| keys.iter().position(|k| *k == key).unwrap();
    assert_eq!(at("field:section"), at("field:project") + 1, "beside the project whose sections it offers");

    work(&mut app, &section, "Drafts", ControlMove::Set);
    work(&mut app, &control(&form, "save"), "", ControlMove::Pressed);
    let details = app.view().details.unwrap();
    assert_eq!(details.task.section.as_deref(), Some("Drafts"));
    assert_eq!(details.fields.section, "Drafts");
    assert!(details.field_lines.contains(&"Section: Drafts".to_owned()), "{:?}", details.field_lines);

    // Another project's form holds none of Work's sections, and Home has none to offer. The
    // details stay on the task as it leaves the list shown.
    app.send(Event::Details(DetailsEvent::Show(app.id_of("Write report"))));
    app.send(Event::Details(DetailsEvent::Field { key: "project".to_owned(), value: "Home".to_owned() }));
    let details = app.view().details.unwrap();
    assert_eq!(details.fields.section, "");
    assert!(!details.form.iter().any(|field| field.key == "section"), "a project with no sections has no Section field");
    app.send(Event::Details(DetailsEvent::Save));
    let details = app.view().details.unwrap();
    assert_eq!((details.task.project.as_deref(), details.task.section.as_deref()), (Some("Home"), None));
    assert!(!details.field_lines.iter().any(|line| line.starts_with("Section")), "no section is no line");
}

#[test]
fn a_new_project_and_one_of_its_sections_saved_together_put_the_task_under_it() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Work", None).unwrap();
    store.add_section("Work", "Drafts").unwrap();
    app.session.tick();
    app.add("Write report");
    assert!(!app.view().details.unwrap().form.iter().any(|field| field.key == "section"), "the Inbox has no sections");
    app.send(Event::Details(DetailsEvent::Field { key: "project".to_owned(), value: "Work".to_owned() }));
    let section = app.view().details.unwrap().form.into_iter().find(|field| field.key == "section").expect("Work's sections offered");
    assert_eq!(section.options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["", "Drafts"]);
    app.send(Event::Details(DetailsEvent::Field { key: "section".to_owned(), value: "Drafts".to_owned() }));
    app.send(Event::Details(DetailsEvent::Save));
    let task = app.view().details.unwrap().task;
    assert_eq!((task.project.as_deref(), task.section.as_deref()), (Some("Work"), Some("Drafts")));
}

#[test]
fn move_to_section_is_on_the_task_menu_and_runs_the_rows_own() {
    let task_menu = lumenna_app::keys::MENUS.iter().find(|menu| menu.group == lumenna_app::keys::Group::Task).unwrap();
    let at = |id: &str| task_menu.items.iter().position(|item| *item == id).unwrap();
    assert_eq!(at("move-to-section"), at("move-to-project") + 1);

    let mut app = sectioned();
    let state = app.view().commands.into_iter().find(|command| command.id == "move-to-section").expect("its state");
    assert_eq!((state.title.as_str(), state.enabled), ("Move to Section", true));
    app.send(Event::Key("move-to-section".to_owned()));
    let dialog = open_dialog(&app);
    let list = control(&dialog, "choices");
    let drafts = list.options.iter().find(|option| option.title.starts_with("Drafts")).expect("Drafts offered").id.clone();
    work(&mut app, &list, &drafts, ControlMove::Set);
    assert!(app.view().asking.is_none());
    assert_eq!(app.view().details.unwrap().task.section.as_deref(), Some("Drafts"));

    // A task in a project with no sections has nothing to move to.
    app.add("Water the plants #Home");
    app.send(Event::Open(app.place("Home")));
    app.send(Event::Focus(app.id_of("Water the plants")));
    let state = app.view().commands.into_iter().find(|command| command.id == "move-to-section").unwrap();
    assert!(!state.enabled);
}

#[test]
fn in_sentence_case_the_choice_of_no_section_is_too_and_the_sections_keep_their_names() {
    let mut app = sectioned();
    app.send(Event::Capitals(lumenna_app::Capitals::Sentence));
    let section = app.view().details.unwrap().form.into_iter().find(|field| field.key == "section").unwrap();
    assert_eq!(section.options.iter().map(|o| o.title.as_str()).collect::<Vec<_>>(), ["No section", "Drafts", "Final"]);
    let energy = app.view().details.unwrap().form.into_iter().find(|field| field.key == "energy").unwrap();
    assert_eq!(energy.options[0].title, "Not rated");
}

#[test]
fn a_section_heading_is_a_heading_and_its_tasks_are_not() {
    let mut app = sectioned();
    app.send(Event::Key("move-to-section".to_owned()));
    let list = control(&open_dialog(&app), "choices");
    let drafts = list.options.iter().find(|option| option.title.starts_with("Drafts")).unwrap().id.clone();
    work(&mut app, &list, &drafts, ControlMove::Set);
    let headings: Vec<(String, bool)> = app.items().into_iter().map(|item| (item.row.title, item.heading)).collect();
    assert_eq!(
        headings,
        [("Drafts".to_owned(), true), ("Write report".to_owned(), false), ("Final".to_owned(), true)],
    );
}

// MARK: - The row a key is for

/// The sidebar's row called `title`, by key.
fn sidebar_key(app: &App, title: &str) -> String {
    app.view().sidebar.into_iter().find(|entry| entry.title == title).expect("the place").key
}

#[test]
fn going_to_a_place_by_a_command_makes_the_next_key_the_lists_whatever_the_sidebar_held() {
    let mut app = App::new();
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Garden", None).unwrap();
    app.add("Buy milk");
    app.session.tick();
    app.send(Event::Home);
    app.send(Event::Hold(lumenna_app::Side::Sidebar, sidebar_key(&app, "Garden")));
    app.send(Event::Key("go-tasks".to_owned()));
    app.send(Event::Letter("r".to_owned()));
    assert!(app.view().reminders.is_some(), "the task's Reminders, not the project's Rename");
    app.send(Event::CloseReminders);
    app.send(Event::Open(Place::Blocks));
    app.send(Event::Hold(lumenna_app::Side::Sidebar, sidebar_key(&app, "Garden")));
    let landing = app.view().landing;
    app.send(Event::Key("go-tasks".to_owned()));
    assert!(app.view().landing > landing, "focus is the list's to take");
    app.send(Event::Key("delete".to_owned()));
    assert_eq!(app.view().asking, None, "the project is not asked about");
    assert!(app.titles().is_empty(), "the task is in the trash");
}

#[test]
fn a_key_in_an_empty_reminder_list_is_refused_as_a_reminders_and_leaves_the_task_alone() {
    let mut app = App::new();
    app.add("Buy milk");
    app.send(Event::Run(vec![ActionKind::Reminders]));
    assert!(app.view().reminders.expect("the list is open").reminders.is_empty(), "a task with no due date has none");
    let deleted = app.send(Event::Key("delete".to_owned()));
    let done = app.send(Event::Letter("c".to_owned()));
    assert_eq!(app.titles(), ["Buy milk"], "neither trashed nor done");
    assert_eq!((said(&deleted).len(), said(&done).len()), (1, 1), "each says why");
    app.send(Event::Undo);
    app.send(Event::CloseReminders);
    app.add("Buy milk");
    app.send(Event::Key("delete".to_owned()));
    assert!(app.titles().is_empty(), "closed, a key is the task's again: {:?}", app.titles());
}

#[test]
fn an_undo_while_a_reminder_list_is_open_leaves_its_keys_the_reminders() {
    let mut app = App::new();
    app.add("Call Sam");
    app.add("Buy milk");
    app.send(Event::Run(vec![ActionKind::Reminders]));
    app.send(Event::Undo);
    app.send(Event::Redo);
    app.send(Event::Key("delete".to_owned()));
    assert_eq!(app.titles().len(), 2, "{:?}", app.titles());
}

#[test]
fn every_action_home_offers_is_enabled_in_the_menus_too_whatever_place_is_beneath() {
    let mut app = App::new();
    app.send(Event::Open(Place::Tasks));
    app.send(Event::Home);
    let view = app.view();
    for action in view.screen_actions.iter().filter(|action| action.enabled) {
        if let Some(state) = view.commands.iter().find(|state| state.id == action.id) {
            assert!(state.enabled, "{} is offered on Home and left out of its menu", action.id);
        }
    }
    assert!(view.commands.iter().any(|state| state.id == "energy-today" && state.enabled));
}

#[test]
fn the_details_follow_the_row_an_action_leaves_in_hand() {
    let mut app = App::new();
    app.add("Buy milk");
    app.add("Call Sam");
    let first = app.items()[0].row.id.clone();
    app.send(Event::Focus(first.clone()));
    app.send(Event::Details(DetailsEvent::Show(first.clone())));
    app.send(Event::Key("mark-done".to_owned()));
    let view = app.view();
    assert_eq!(view.details.map(|details| details.task.id), view.focus, "the row now in hand, not the task done");
    app.send(Event::Details(DetailsEvent::Show(first.clone())));
    app.send(Event::Day(DayMove::Next));
    assert_eq!(app.view().details.map(|details| details.task.id), None, "a day's summary has no task");
}

#[test]
fn a_search_result_outside_the_filter_kept_is_the_row_in_hand() {
    let mut app = App::new();
    app.send(Event::Open(Place::Tasks));
    app.add("Write the report p1");
    app.add("Buy milk");
    let milk = app.id_of("Buy milk");
    app.send(Event::Filter("p1".to_owned()));
    assert_eq!(app.titles(), ["Write the report"]);
    app.send(Event::Launch(format!("task:{milk}")));
    let view = app.view();
    assert_eq!(view.focus.as_deref(), Some(milk.as_str()));
    assert_eq!(view.details.map(|details| details.task.id), Some(milk));
    app.send(Event::Key("mark-done".to_owned()));
    assert_eq!(app.titles(), ["Write the report"], "the task it named was done");
}

#[test]
fn a_search_result_folded_away_or_finished_is_shown_where_it_is_listed() {
    let mut app = App::new();
    app.add("Plan the trip");
    app.add("Book the train");
    let (parent, child) = (app.id_of("Plan the trip"), app.id_of("Book the train"));
    app.send(Event::Focus(child.clone()));
    app.send(Event::Run(vec![ActionKind::MakeSubtaskOf]));
    app.send(Event::Answer(Answer::Picked { id: parent.clone(), length: None }));
    app.send(Event::Focus(parent.clone()));
    app.send(Event::Run(vec![ActionKind::Collapse]));
    app.send(Event::Launch(format!("task:{child}")));
    assert_eq!(app.view().focus.as_deref(), Some(child.as_str()), "unfolded");
    app.send(Event::Key("mark-done".to_owned()));
    app.send(Event::Launch(format!("task:{child}")));
    let view = app.view();
    assert_eq!((view.place, view.focus), (Some(Place::History), Some(child)), "what was done is in the history");
    let shell = app.send(Event::Launch("task:0199a000-0000-7000-8000-000000000001".to_owned()));
    assert_eq!(said(&shell), ["That is no longer here."]);
}

// MARK: - A place follows what it names

#[test]
fn undoing_a_rename_follows_the_project_shown_back_to_its_name() {
    let mut app = App::new();
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Work", None).unwrap();
    app.session.tick();
    app.send(sidebar_action(&app, "Work", ActionKind::Rename));
    app.send(Event::Answer(Answer::Text { text: "Office".to_owned() }));
    assert_eq!(app.view().place, Some(app.place("Office")));
    app.send(Event::Undo);
    assert_eq!(app.view().place, Some(app.place("Work")));
}

#[test]
fn a_place_renamed_requeried_or_deleted_elsewhere_is_followed_and_keeps_its_row_and_filter() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Work", None).unwrap();
    store.add_label("errand").unwrap();
    store.add_filter("Soon", "p1").unwrap();
    app.add("Buy milk #Work p1");
    app.add("Call Sam #Work p1");
    app.send(Event::Open(app.place("Work")));
    app.send(Event::Filter("#Work p1".to_owned()));
    let last = app.items()[1].row.id.clone();
    app.send(Event::Focus(last.clone()));
    app.send_on(1, Event::Open(app.place("Work")));

    store.rename_project("Work", "Office").unwrap();
    app.session.tick();
    let view = app.view();
    assert_eq!(view.place, Some(app.place("Office")));
    assert_eq!((view.focus, view.title.as_str()), (Some(last), "Office"));
    assert_eq!(app.view_on(1).place, Some(app.place("Office")), "on every screen");
    assert_eq!(app.view_on(1).list.unwrap().items.len(), 2);

    // Left while another is shown, it opens again as it was left.
    app.send(Event::Open(Place::Blocks));
    store.rename_project("Office", "Studio").unwrap();
    app.session.tick();
    app.send(Event::Open(app.place("Studio")));
    assert_eq!(app.view().query, "#Work p1", "its filter kept");

    let soon = |app: &App| app.view().sidebar.into_iter().find(|e| e.title == "Soon").unwrap().kind;
    let lumenna_records::places::SidebarKind::Place(filter) = soon(&app) else { panic!("a place") };
    app.send(Event::Open(filter));
    app.send(sidebar_action(&app, "Soon", ActionKind::Rename));
    app.send(Event::Answer(Answer::Text { text: "Sooner".to_owned() }));
    assert!(matches!(app.view().place, Some(Place::Filter { name, .. }) if name == "Sooner"));
    store.delete_filter("Sooner").unwrap();
    app.session.tick();
    assert_eq!(app.view().place, Some(Place::Tasks), "one deleted goes to the tasks");
}

// MARK: - What is typed or opened while a write is under way

impl ByHand {
    /// Sends the quick-add line `text`, typed as a person would.
    fn quick_add(&mut self, text: &str) {
        self.typed(text);
        self.send(Event::QuickAdd(text.to_owned()));
    }

    fn typed(&mut self, text: &str) {
        self.send(Event::Typing(Typing::Text { text: text.to_owned(), cursor: u32::try_from(text.len()).unwrap() }));
    }

    fn block_field(&mut self, key: &str, value: &str) {
        self.send(Event::Block(BlockEvent::Field { key: key.to_owned(), value: value.to_owned() }));
    }

    fn detail(&mut self, key: &str, value: &str) {
        self.send(Event::Details(DetailsEvent::Field { key: key.to_owned(), value: value.to_owned() }));
    }
}

#[test]
fn an_add_answered_after_quick_add_reopens_or_is_typed_in_keeps_the_new_line() {
    let mut app = ByHand::new(|_| {});
    app.send(Event::Typing(Typing::Open));
    app.quick_add("Buy milk");
    app.send(Event::Typing(Typing::Close));
    app.send(Event::Typing(Typing::Open));
    app.typed("Call");
    app.answer(0);
    assert_eq!(app.view().line.map(|line| line.text), Some("Call".to_owned()), "the line opened since");
    app.quick_add("Call Sam");
    app.typed("Write to Ann");
    app.answer_all();
    assert_eq!(app.view().line.map(|line| line.text), Some("Write to Ann".to_owned()), "what was typed since");
    app.quick_add("Write to Ann");
    app.send(Event::QuickAdd("Write to Ann".to_owned()));
    app.answer_all();
    assert_eq!(app.view().line, None);
    let titles: Vec<String> = app.view().list.unwrap().items.into_iter().map(|item| item.row.title).collect();
    assert_eq!(titles, ["Buy milk", "Call Sam", "Write to Ann"], "Add pressed twice added one");
}

#[test]
fn notes_typed_on_after_a_save_keep_what_the_save_was_joined_with() {
    let mut app = ByHand::new(|store| {
        store.add_task("Write report").unwrap();
    });
    let id = app.id_of("Write report");
    app.send(Event::Focus(id.clone()));
    app.detail("notes", "Ask Sam.");
    app.send(Event::Details(DetailsEvent::Save));
    app.detail("notes", "Ask Sam. Ask Ann.");
    let elsewhere = lumenna_records::types::TaskEdit { notes: Some("An outline. ".to_owned()), ..Default::default() };
    app.lumenna.edit_task(&id, elsewhere).unwrap();
    app.answer_all();
    app.send(Event::Details(DetailsEvent::Save));
    app.answer_all();
    let notes = app.lumenna.show_task(&id).unwrap().task.notes;
    assert!(notes.contains("An outline.") && notes.contains("Ask Sam. Ask Ann."), "{notes}");
}

#[test]
fn a_field_of_ones_own_typed_after_a_save_that_takes_it_off_is_given_again() {
    let mut app = ByHand::new(|store| {
        store.add_task("Send the bill \"Client\"=Acme").unwrap();
    });
    let id = app.id_of("Send the bill");
    app.send(Event::Focus(id.clone()));
    app.detail("field:client", "");
    app.send(Event::Details(DetailsEvent::Save));
    app.detail("field:client", "Beta");
    app.answer_all();
    assert_eq!(app.view().details.unwrap().value("field:client"), "Beta");
    app.send(Event::Details(DetailsEvent::Save));
    app.answer_all();
    let fields = app.lumenna.show_task(&id).unwrap().task.fields;
    assert_eq!(fields, [lumenna_records::CustomField { name: "Client".to_owned(), text: "Beta".to_owned() }]);
}

#[test]
fn typing_after_save_keeps_a_change_made_elsewhere_to_a_field_not_typed_in() {
    let mut app = ByHand::new(|store| {
        store.add_task("Write report").unwrap();
    });
    let id = app.id_of("Write report");
    app.send(Event::Focus(id.clone()));
    app.detail("title", "Write the report");
    app.send(Event::Details(DetailsEvent::Save));
    app.detail("notes", "For Sam");
    // Another device raises it before the save is answered.
    app.lumenna.edit_task(&id, lumenna_records::types::TaskEdit { priority: Some(1), ..Default::default() }).unwrap();
    app.answer_all();
    app.send(Event::Details(DetailsEvent::Save));
    app.answer_all();
    let task = app.lumenna.show_task(&id).unwrap().task;
    assert_eq!((task.title.as_str(), task.notes.as_str()), ("Write the report", "For Sam"));
    assert_eq!(task.priority, 1, "the change made elsewhere stays");
}

#[test]
fn two_tasks_details_and_two_settings_saved_in_a_row_each_take_their_own_answer() {
    let mut app = ByHand::new(|store| {
        store.add_task("Buy milk").unwrap();
        store.add_task("Call Sam").unwrap();
    });
    for (title, notes) in [("Buy milk", "Two pints"), ("Call Sam", "After six")] {
        app.send(Event::Focus(app.id_of(title)));
        app.detail("notes", notes);
        app.send(Event::Details(DetailsEvent::Save));
    }
    app.answer_all();
    for title in ["Buy milk", "Call Sam"] {
        app.send(Event::Focus(app.id_of(title)));
        assert!(!app.view().details.unwrap().dirty, "{title}'s draft went with its save");
    }

    app.send(Event::Settings(SettingsEvent::Open));
    app.answer_all();
    let set = |key: &str, value: &str| Event::Settings(SettingsEvent::Set { key: key.to_owned(), value: value.to_owned() });
    app.send(set("day-start", "breakfast"));
    app.send(set("day-end", "teatime"));
    app.send(Event::Settings(SettingsEvent::Type { key: "day-end".to_owned(), value: "21:".to_owned() }));
    app.answer_all();
    let settings = app.view().settings.unwrap().settings;
    let problem = |key: &str| settings.iter().find(|s| s.setting.key == key).unwrap().problem.is_some();
    assert!(problem("day-start") && problem("day-end"), "each refused beside its own line");
    app.send(set("day-end", "21:00"));
    app.send(Event::Settings(SettingsEvent::Type { key: "day-end".to_owned(), value: "21:3".to_owned() }));
    app.answer_all();
    let settings = app.view().settings.unwrap().settings;
    assert_eq!(settings.iter().find(|s| s.setting.key == "day-end").unwrap().typed, "21:3", "typed since");
}

#[test]
fn a_new_blocks_typing_after_add_survives_its_answer_and_saves_to_the_block_made() {
    let mut app = ByHand::new(|_| {});
    app.send(Event::Block(BlockEvent::New { start: Some("09:00".to_owned()), minutes: Some(60) }));
    app.block_field("title", "Deep work");
    app.send(Event::Block(BlockEvent::Save));
    app.block_field("notes", "Door shut");
    app.send(Event::Block(BlockEvent::Save));
    app.answer_all();
    let form = app.view().block_form.expect("still open, with what was typed since");
    assert_eq!(form.values.notes, "Door shut");
    app.send(Event::Block(BlockEvent::Save));
    app.answer_all();
    assert!(app.view().block_form.is_none());
    let blocks = app.lumenna.list_blocks().unwrap().rows;
    assert_eq!(blocks.len(), 1, "one block, not two");
    assert_eq!(app.lumenna.show_block(&blocks[0].id).unwrap().notes, "Door shut");
}

#[test]
fn a_blocks_notes_typed_after_save_survive_its_answer() {
    let mut app = ByHand::new(|store| {
        store.add_block(new_gym()).unwrap();
    });
    app.send(Event::Open(Place::Blocks));
    app.send(Event::Key("open".to_owned()));
    app.block_field("title", "Swim");
    app.send(Event::Block(BlockEvent::Save));
    app.block_field("notes", "Bring a towel");
    app.answer_all();
    let form = app.view().block_form.expect("still open, with what was typed since");
    assert_eq!(form.values.notes, "Bring a towel");
    app.send(Event::Block(BlockEvent::Save));
    app.answer_all();
    let block = app.lumenna.show_block(&app.lumenna.list_blocks().unwrap().rows[0].id).unwrap();
    assert_eq!((block.title.as_str(), block.notes.as_str()), ("Swim", "Bring a towel"));
}

/// A block tomorrow at 9.
fn new_gym() -> lumenna_records::types::NewBlock {
    let fields = lumenna_records::BlockFields {
        title: "Gym".to_owned(),
        start: "09:00".to_owned(),
        minutes: "60".to_owned(),
        kind: "work".to_owned(),
        accepts_tasks: true,
        counts_capacity: true,
        ..Default::default()
    };
    lumenna_records::new_block(fields, Some("tomorrow".to_owned())).unwrap()
}

#[test]
fn an_apply_answered_after_another_proposal_opens_leaves_that_one_alone() {
    let mut app = ByHand::new(|store| {
        store.add_block(new_gym()).unwrap();
        store.add_task("Write report p1").unwrap();
    });
    app.send(Event::Day(DayMove::Next));
    app.send(Event::Key("plan-day".to_owned()));
    app.answer_all();
    assert_eq!(app.view().proposal.expect("the plan").changes.len(), 1);
    app.send(Event::Proposal(ProposalEvent::Apply));
    app.send(Event::Proposal(ProposalEvent::Close));
    app.send(Event::Due(lumenna_app::DueEvent::Press { id: "overrun-2030-01-15".to_owned(), button: "replan".to_owned() }));
    let before = app.view().proposal.expect("Replan from Now is open");
    app.answer(0);
    let after = app.view().proposal.expect("the first's answer leaves it open");
    assert_eq!((after.kind, after.heading), (ActionKind::Replan, before.heading));
    app.answer_all();
    app.send(Event::Proposal(ProposalEvent::Close));
    assert_eq!(app.view().proposal, None);
}

#[test]
fn a_replan_applied_as_its_screen_closes_still_dismisses_the_overrun_it_came_from() {
    let mut app = ByHand::new(|store| {
        for (title, at, minutes, kind) in [("Deep work", "09:00", 120, "work"), ("Lunch", "10:30", 30, "break"), ("Review", "11:00", 60, "work")] {
            store
                .add_block(lumenna_host::NewBlock { title: title.to_owned(), at: at.to_owned(), minutes, date: Some("2026-05-06".to_owned()), kind: kind.to_owned(), ..Default::default() })
                .unwrap();
        }
    });
    app.send(Event::PlanFrom(Some("2026-05-06T10:40".to_owned())));
    let key = "0199a000-0000-7000-8000-000000000001".to_owned();
    app.send(Event::Due(lumenna_app::DueEvent::ReplanFiring { key, occurrence: "2026-05-06".to_owned() }));
    assert!(!app.view().proposal.unwrap().changes.is_empty());
    app.send(Event::Proposal(ProposalEvent::Apply));
    app.send(Event::Proposal(ProposalEvent::Close));
    let dismissed = |app: &ByHand| !app.lumenna.snapshot().unwrap().0.acks.is_empty();
    assert!(!dismissed(&app), "not before it has made something");
    app.answer_all();
    assert!(dismissed(&app), "the warning goes once something was replanned");
    app.send(Event::Undo);
    app.answer_all();
    assert!(!dismissed(&app), "in one change with what was replanned");
}

#[test]
fn a_device_renamed_or_unpaired_or_put_back_by_undo_is_listed_so_at_once() {
    let mut app = ByHand::new(|lumenna| {
        let now = lumenna_core::time::now();
        let laptop = lumenna_core::model::Device {
            node_id: lumenna_core::id::NodeId::from_bytes([3; 32]),
            name: "Laptop".to_owned(),
            platform: "macos".to_owned(),
            paired_at: now,
            last_seen: now,
            schema: lumenna_core::model::SCHEMA_VERSION,
            accounts: Vec::new(),
        };
        lumenna.store().write(|docs| docs.put_device(&laptop, None)).unwrap();
    });
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    app.answer_all();
    let names = |app: &ByHand| app.view().devices.unwrap().list.unwrap().devices.into_iter().map(|d| d.name).collect::<Vec<_>>();
    assert_eq!(names(&app), ["Laptop"]);
    let act = |app: &ByHand, kind| {
        let device = app.view().devices.unwrap().list.unwrap().devices.remove(0);
        Event::ActOn(ActingOn::Held(lumenna_app::Side::Devices, device.node_id), short(&device.offered, kind))
    };
    app.send(act(&app, ActionKind::Rename));
    app.send(Event::Answer(Answer::Text { text: "Work Laptop".to_owned() }));
    app.answer_all();
    assert_eq!(names(&app), ["Work Laptop"]);
    app.send(Event::Undo);
    app.answer_all();
    assert_eq!(names(&app), ["Laptop"], "undone");
    app.send(act(&app, ActionKind::Unpair));
    app.send(Event::Answer(Answer::Yes));
    app.answer_all();
    assert!(names(&app).is_empty(), "{:?}", names(&app));
}

#[test]
fn the_same_refused_answer_sent_twice_is_refused_twice() {
    let mut app = App::new();
    app.send(Event::Key("go-to-day".to_owned()));
    for time in ["the first time", "the second"] {
        let before = app.view();
        app.send(Event::Answer(Answer::Text { text: "whenever".to_owned() }));
        let changes = described(Some(&before), &app.view(), &[]).changes;
        assert!(changes.iter().any(|change| matches!(change, lumenna_app::screen::ScreenChange::Refused { .. })), "{time}: {changes:?}");
    }
}

// MARK: - A key or a letter for the row it was pressed on

fn key_on(on: ActingOn, id: &str) -> Event {
    Event::KeyOn(on, id.to_owned())
}

fn letter_on(on: ActingOn, letter: &str) -> Event {
    Event::LetterOn(on, letter.to_owned())
}

const GONE: &str = "That is no longer here.";

#[test]
fn a_key_or_a_letter_pressed_on_a_row_as_it_goes_is_refused_and_leaves_the_row_in_its_place_alone() {
    let mut app = App::new();
    app.add("Buy milk");
    app.add("Call Sam");
    let milk = app.id_of("Buy milk");
    app.send(Event::Focus(milk.clone()));
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.trash_task(&milk).unwrap();
    app.session.tick();
    assert_eq!(app.view().focus, Some(app.id_of("Call Sam")), "the row that took its place is in hand");
    for event in [key_on(ActingOn::Row(milk.clone()), "delete"), key_on(ActingOn::Row(milk.clone()), "open"), letter_on(ActingOn::Row(milk.clone()), "c")] {
        let shell = app.send(event.clone());
        assert_eq!(said(&shell), [GONE], "{event:?}");
        assert_eq!(app.titles(), ["Call Sam"], "{event:?}");
        assert_eq!(app.view().asking, None, "{event:?}");
    }
    app.send(key_on(ActingOn::Row(milk.clone()), "go-blocks"));
    assert_eq!(app.view().place, Some(Place::Blocks), "a command of no row's runs all the same");
}

#[test]
fn a_key_names_its_row_without_a_word_first_of_which_is_in_hand() {
    let mut app = App::new();
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Garden", None).unwrap();
    app.add("Buy milk");
    app.add("Call Sam");
    let garden = sidebar_key(&app, "Garden");
    // The sidebar acted from last, a key on a task is the task's.
    app.send(Event::Hold(lumenna_app::Side::Sidebar, garden.clone()));
    app.send(key_on(ActingOn::Row(app.id_of("Call Sam")), "delete"));
    assert_eq!(app.titles(), ["Buy milk"]);
    // And the list, a key on a place is the place's.
    app.send(letter_on(ActingOn::Held(lumenna_app::Side::Sidebar, garden.clone()), "r"));
    let renames = app.view().asking.and_then(|asking| asking.action).map(|action| (action.kind, action.subject));
    assert_eq!(renames, Some((ActionKind::Rename, lumenna_records::Subject::Project)));
    app.send(Event::Cancel);
    app.send(key_on(ActingOn::Held(lumenna_app::Side::Sidebar, garden), "open"));
    assert_eq!(app.view().place, Some(app.place("Garden")), "Enter opens it");
    let shell = app.send(key_on(ActingOn::Held(lumenna_app::Side::Sidebar, "place:gone".to_owned()), "delete"));
    assert_eq!(said(&shell), [GONE]);
}

#[test]
fn a_key_on_the_details_the_day_or_a_reminder_list_runs_what_that_offers() {
    let mut app = App::new();
    app.add("Buy milk");
    app.add("Call Sam");
    let sam = app.id_of("Call Sam");
    app.send(Event::Focus(app.id_of("Buy milk")));
    app.send(Event::Details(DetailsEvent::Show(sam)));
    app.send(key_on(ActingOn::Details, "mark-done"));
    assert_eq!(app.titles(), ["Buy milk"], "the task the details show, not the row in hand");
    app.send(Event::Run(vec![ActionKind::Reminders]));
    app.send(letter_on(ActingOn::Reminders, "a"));
    assert_eq!(app.view().asking.and_then(|asking| asking.action).map(|action| action.kind), Some(ActionKind::New), "Add Reminder");
    app.send(Event::Cancel);
    app.send(Event::CloseReminders);
    app.send(Event::Open(Place::Today));
    app.send(key_on(ActingOn::Day, "energy-today"));
    assert_eq!(app.view().asking.and_then(|asking| asking.action).map(|action| action.kind), Some(ActionKind::CheckIn));
}

#[test]
fn a_command_that_goes_to_a_place_or_a_day_is_counted_even_where_that_is_shown() {
    let mut app = App::new();
    let mut went = app.view().went;
    for id in ["go-tasks", "go-tasks", "next-day", "previous-day", "go-to-now", "go-today"] {
        app.send(Event::Key(id.to_owned()));
        let now = app.view().went;
        assert!(now > went, "{id}");
        went = now;
    }
    app.send(Event::Key("go-to-day".to_owned()));
    assert_eq!(app.view().went, went, "nowhere until it is answered");
    app.send(Event::Answer(Answer::Text { text: "tomorrow".to_owned() }));
    assert!(app.view().went > went);
    let went = app.view().went;
    for event in [Event::Key("sync-now".to_owned()), Event::Open(Place::Tasks), Event::Day(DayMove::Next), Event::Undo] {
        app.send(event);
    }
    assert_eq!(app.view().went, went, "a place or a day opened by its own row or button leaves focus where it is");
}

#[test]
fn new_block_from_any_place_but_today_and_blocks_goes_to_today_first() {
    let mut app = App::new();
    let mut new_block = |place: Option<Place>, day: Option<DayMove>| {
        app.send(place.map_or(Event::Home, Event::Open));
        day.map(|day| app.send(Event::Day(day)));
        app.send(Event::Key("new-block".to_owned()));
        let view = app.view();
        app.send(Event::Block(BlockEvent::Cancel));
        (view.place.unwrap(), view.home.is_some(), view.block_form.expect("its form").date)
    };
    assert_eq!(new_block(Some(Place::Tasks), None), (Place::Today, false, "today".to_owned()));
    assert_eq!(new_block(Some(Place::Blocks), None).0, Place::Blocks);
    assert_eq!(new_block(None, None), (Place::Today, false, "today".to_owned()), "from Home over Blocks");
    let (place, _, date) = new_block(Some(Place::Today), Some(DayMove::Next));
    assert_eq!(place, Place::Today);
    assert_ne!(date, "today", "the day shown stays, and is the block's");
}

#[test]
fn the_menus_projects_labels_and_saved_filters_open_home_on_that_heading_unfolded() {
    use lumenna_records::places::SidebarKind;
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Garden", None).unwrap();
    store.add_label("errand").unwrap();
    store.add_filter("Soon", "p1").unwrap();
    app.session.tick();
    for (id, group, inside) in [
        ("projects", lumenna_records::places::SidebarGroup::Projects, "Garden"),
        ("labels", lumenna_records::places::SidebarGroup::Labels, "errand"),
        ("filters", lumenna_records::places::SidebarGroup::Filters, "Soon"),
    ] {
        let heading = lumenna_records::places::SidebarEntry::key_of(&SidebarKind::Group(group));
        app.send(Event::Home);
        app.send(key_on(ActingOn::Held(lumenna_app::Side::Sidebar, heading.clone()), "collapse"));
        assert!(app.view().sidebar.into_iter().find(|entry| entry.title == inside).unwrap().hidden, "{id}");
        app.send(Event::Open(Place::Tasks));
        let landing = app.view().sidebar_held.landing;
        app.send(Event::Key(id.to_owned()));
        let view = app.view();
        assert!(view.home.is_some(), "{id}");
        assert_eq!(view.sidebar_held.focus.as_ref(), Some(&heading), "{id}");
        assert!(view.sidebar_held.landing > landing, "{id}");
        assert!(!view.sidebar.into_iter().find(|entry| entry.title == inside).unwrap().hidden, "{id}");
    }
}

#[test]
fn a_reminders_buttons_carry_their_letters() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    let at = |hour, minute| jiff::ZonedDateTime::now().date().tomorrow().unwrap().at(hour, minute, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().timestamp().to_string();
    app.send(Event::Due(lumenna_app::DueEvent::Look { since: jiff::Timestamp::now().to_string(), now: Some(at(8, 56)) }));
    let due = app.view().due.remove(0);
    assert!(!due.buttons.is_empty());
    for button in &due.buttons {
        assert_eq!(button.letter, lumenna_app::braille::due_letter(&button.id).unwrap_or_default(), "{}", button.id);
    }
    // The key that deletes a row dismisses the reminder it is pressed on.
    app.send(key_on(ActingOn::Held(lumenna_app::Side::Due, due.id), "delete"));
    assert!(app.view().due.is_empty());
    app.add("Buy milk");
    app.send(Event::Key("delete".to_owned()));
    assert!(app.view().due.is_empty());
}

#[test]
fn a_form_says_what_each_of_its_fields_holds_by_its_key() {
    let mut app = App::new();
    app.send(Event::Block(BlockEvent::New { start: None, minutes: None }));
    let fields = app.view().block_form.unwrap().fields;
    for shown in &fields {
        // A toggle flipped, a choice its last option, a line something to read back.
        let was = app.view().block_form.unwrap().value(&shown.key);
        let value = match shown.kind {
            lumenna_records::FieldKind::Toggle => (was != "true").to_string(),
            _ => shown.options.last().map_or_else(|| format!("{} typed", shown.key), |option| option.id.clone()),
        };
        field(&mut app, &shown.key, &value);
        assert_eq!(app.view().block_form.unwrap().value(&shown.key), value, "{}", shown.key);
    }
    app.send(Event::Block(BlockEvent::Cancel));
    app.add("Buy milk p2");
    let details = app.view().details.unwrap();
    for shown in &details.form {
        assert_eq!(details.value(&shown.key), lumenna_app::details::get(&details.fields, &shown.key), "{}", shown.key);
    }
    assert_eq!(details.value("priority"), "2");
}

#[test]
fn a_dialog_says_what_each_control_holds_and_which_one_a_button_takes() {
    use lumenna_app::dialog::{holds, takes};
    let mut app = App::new();
    app.add("Buy milk");
    app.send(Event::Key("go-to-day".to_owned()));
    let dialog = open_dialog(&app);
    assert_eq!(takes(&dialog, "yes").as_deref(), Some("line"), "its line is what the button sends");
    assert_eq!(takes(&dialog, "cancel"), None);
    app.send(Event::Cancel);

    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Garden", None).unwrap();
    app.session.tick();
    app.send(Event::Run(vec![ActionKind::MoveToProject]));
    let dialog = open_dialog(&app);
    let list = takes(&dialog, "yes").expect("the pick's list");
    let value = holds(&control(&dialog, &list));
    assert!(!value.is_empty(), "the first choice's id");
    work(&mut app, &control(&dialog, "yes"), &value, ControlMove::Pressed);
    assert_eq!(app.view().asking, None, "moved to it");

    app.send(Event::Block(BlockEvent::New { start: None, minutes: None }));
    let dialog = open_dialog(&app);
    assert_eq!(holds(&control(&dialog, "field:accepts_tasks")), "true");
    assert_eq!(holds(&control(&dialog, "field:kind")), "work", "the option's id, not its title");
    app.send(Event::Block(BlockEvent::Cancel));

    app.send(Event::Typing(Typing::Open));
    let dialog = open_dialog(&app);
    let add = dialog.controls.iter().find(|c| c.kind == ControlType::Button && c.default).expect("Add");
    assert!(takes(&dialog, &add.key).is_some(), "quick add's line");
}

// MARK: - A reminder and what its button does are one change

/// A profile where Deep work, on 6 May 2026, leaves an hour of Essay to do at its end, which a
/// reminder of its own says, with Admin the next day to take it.
fn left_short(app: &mut App) {
    let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let add = |title: &str, date: &str, at: &str| {
        host.add_block(lumenna_host::NewBlock {
            title: title.to_owned(),
            at: at.to_owned(),
            minutes: 60,
            date: Some(date.to_owned()),
            kind: "work".to_owned(),
            ..lumenna_host::NewBlock::default()
        })
        .unwrap()
        .affected
        .blocks[0]
            .clone()
    };
    let deep = add("Deep work", "2026-05-06", "09:00");
    add("Admin", "2026-05-07", "09:00");
    host.add_reminder(deep.clone(), "end".to_owned(), 0).unwrap();
    let essay = host.add_task("Essay").unwrap().affected.tasks[0].clone();
    host.assign(&essay, &deep, Some("2026-05-06".to_owned()), Some(60)).unwrap();
    app.session.tick();
}

fn on_the_sixth(civil: &str) -> String {
    let civil: jiff::civil::DateTime = format!("2026-05-06T{civil}").parse().unwrap();
    civil.to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().timestamp().to_string()
}

#[test]
fn one_undo_after_a_reminders_carry_forward_takes_back_the_carrying_and_the_dismissal() {
    let mut app = App::new();
    left_short(&mut app);
    let look = lumenna_app::DueEvent::Look { since: on_the_sixth("09:59"), now: Some(on_the_sixth("10:01")) };
    app.send(Event::Due(look.clone()));
    let due = app.view().due;
    let carry = lumenna_app::DueEvent::Press { id: due[0].id.clone(), button: "carry".to_owned() };
    let shell = app.send(Event::Due(carry));
    assert!(said(&shell).contains(&"Carried forward Essay to Admin"), "{shell:?}");
    assert!(app.view().due.is_empty());
    let shell = app.send(Event::Undo);
    assert!(said(&shell).contains(&"Undid: Carried forward Essay to Admin"), "{shell:?}");
    let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    assert!(host.plan(Some("2026-05-07".to_owned())).unwrap().blocks[0].assignments.is_empty(), "back where it was");
    app.send(Event::Due(look));
    assert_eq!(app.view().due.len(), 1, "and due again");
}

#[test]
fn one_undo_after_an_overruns_replan_takes_back_the_replanning_and_the_dismissal() {
    let mut app = App::new();
    left_short(&mut app);
    let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    // At 9:30 half of Essay's hour no longer fits.
    app.send(Event::PlanFrom(Some("2026-05-06T09:30".to_owned())));
    app.send(Event::Due(lumenna_app::DueEvent::Look { since: on_the_sixth("09:00"), now: Some(on_the_sixth("10:01")) }));
    let deep = app.view().due[0].firings[0].clone();
    app.send(Event::Due(lumenna_app::DueEvent::ReplanFiring { key: deep.key.clone(), occurrence: deep.occurrence.clone() }));
    assert!(!app.view().proposal.unwrap().changes.is_empty(), "something to replan");
    app.send(Event::Proposal(ProposalEvent::Apply));
    app.send(Event::Proposal(ProposalEvent::Close));
    assert!(app.view().due.iter().all(|d| d.firings[0].key != deep.key), "dealt with once replanned");
    let shell = app.send(Event::Undo);
    assert!(said(&shell).iter().any(|s| s.starts_with("Undid: Replanned")), "{shell:?}");
    let due = host.reminders_due(on_the_sixth("09:00"), Some(on_the_sixth("10:01"))).unwrap();
    assert!(due.due.iter().chain(&due.missed).any(|d| d.key == deep.key), "due again");
}

#[test]
fn upcoming_keeps_the_due_day_row_in_hand_when_the_same_task_also_starts_earlier() {
    let mut app = App::new();
    app.add("Essay in 3 days");
    app.add("Email in 3 days");
    let elsewhere = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let starting = |start: &str| lumenna_host::TaskEdit { start: Some(start.to_owned()), ..Default::default() };
    elsewhere.edit_task(&app.id_of("Essay"), starting("tomorrow")).unwrap();
    app.session.tick();
    app.send(Event::Open(Place::Upcoming));
    let rows = |app: &App| app.view().list.unwrap().items;
    let essays = |app: &App| rows(app).into_iter().filter(|i| i.row.title == "Essay").collect::<Vec<_>>();
    let [first, second] = <[Item; 2]>::try_from(essays(&app)).unwrap();
    assert_eq!(first.row.id, second.row.id, "one task");
    assert_eq!(first.key, first.row.id, "its first row is known by the task alone");
    assert_ne!(first.key, second.key, "each row is its own");

    app.send(Event::Focus(second.key.clone()));
    assert_eq!(app.view().focus, Some(second.key.clone()));
    assert_eq!(app.view().details.map(|d| d.task.id), Some(second.row.id.clone()), "the details show the task");
    app.add("Buy milk");
    assert_eq!(app.view().focus, Some(second.key.clone()), "though the list changed");

    // Its earlier row gone, it is the task's only one, and still in hand.
    elsewhere.edit_task(&second.row.id, starting("none")).unwrap();
    app.session.tick();
    let only = essays(&app);
    assert_eq!((only.len(), app.view().focus), (1, Some(only[0].key.clone())));

    // Handed back with its row, an action is the task's, from either.
    elsewhere.edit_task(&second.row.id, starting("tomorrow")).unwrap();
    app.session.tick();
    app.send(Event::KeyOn(ActingOn::Row(second.key), "toggle".to_owned()));
    assert!(essays(&app).is_empty(), "marked done, off every day");
}

#[test]
fn opening_a_block_search_result_holds_the_matching_block_even_when_it_is_not_first() {
    let mut app = App::new();
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    block(&mut app, "Lunch", "12:00", "tomorrow", Some("every day"));
    block(&mut app, "Study", "14:00", "tomorrow", None);
    app.session.tick();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    for title in ["Study", "Lunch"] {
        let found = store.search_results(title).unwrap().remove(0);
        app.send(Event::Launch(found.launch));
        let view = app.view();
        let held = view.list.unwrap().items.into_iter().find(|i| Some(&i.key) == view.focus.as_ref()).map(|i| i.row.title);
        assert_eq!((view.place, held.as_deref()), (Some(Place::Blocks), Some(title)));
    }
    let gone = store.search_results("Study").unwrap().remove(0);
    let study = app.items().into_iter().find(|i| i.row.title == "Study").unwrap().row.id;
    store.delete_block(study.split('@').next().unwrap()).unwrap();
    app.session.tick();
    let shell = app.send(Event::Launch(gone.launch));
    assert_eq!(said(&shell), [lumenna_records::no_longer_here()], "one deleted since is said to be gone");
}

// MARK: - Two of one name

/// Two projects, two labels and two saved filters of one name, as two devices each making one
/// leave them, in the order they were made.
fn twins(app: &App) -> [[String; 2]; 3] {
    use lumenna_core::model::{Label, Project, SavedFilter};
    use lumenna_core::order::OrderKey;
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let (first, second) = (OrderKey::middle(), OrderKey::after(&OrderKey::middle()));
    let projects = [Project::new("Work", first.clone()), Project::new("Work", second.clone())];
    let labels = [Label::new("calls", first.clone()), Label::new("calls", second.clone())];
    let filters = [first, second].map(|order| SavedFilter {
        id: lumenna_core::id::FilterId::new(),
        name: "Urgent".to_owned(),
        query: "p1".to_owned(),
        order,
        color: None,
        deleted_at: None,
    });
    store
        .store()
        .write(|docs| {
            for project in &projects {
                docs.put_project(project, None)?;
            }
            for label in &labels {
                docs.put_label(label, None)?;
            }
            for filter in &filters {
                docs.put_filter(filter, None)?;
            }
            Ok(())
        })
        .unwrap();
    app.session.tick();
    [projects.map(|p| p.id.to_string()), labels.map(|l| l.id.to_string()), filters.map(|f| f.id.to_string())]
}

/// The sidebar's rows called `title`.
fn called(app: &App, title: &str) -> Vec<lumenna_records::places::SidebarEntry> {
    app.view().sidebar.into_iter().filter(|entry| entry.title == title).collect()
}

/// Which of `ids` are not deleted, and for a project not archived.
fn live(app: &App, ids: &[String; 2]) -> [bool; 2] {
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let (snapshot, _) = store.store().snapshot();
    ids.each_ref().map(|id| {
        snapshot.projects.values().any(|p| &p.id.to_string() == id && p.deleted_at.is_none() && !p.archived)
            || snapshot.labels.values().any(|l| &l.id.to_string() == id && l.deleted_at.is_none())
            || snapshot.saved_filters.values().any(|f| &f.id.to_string() == id && f.deleted_at.is_none())
    })
}

#[test]
fn archiving_the_second_of_two_projects_with_the_same_name_archives_only_the_second() {
    let mut app = App::new();
    let [projects, ..] = twins(&app);
    let second = called(&app, "Work").remove(1);
    let archive = short(&second.offered, ActionKind::Archive);
    app.send(Event::ActOn(ActingOn::Held(lumenna_app::Side::Sidebar, second.key.clone()), archive));
    assert_eq!(live(&app, &projects), [true, false]);
    assert_eq!(app.view().sidebar_held.focus, Some(second.key), "and stays in hand");
    app.send(Event::Undo);
    assert_eq!(live(&app, &projects), [true, true]);
}

#[test]
fn what_is_done_to_either_of_two_places_of_one_name_is_done_to_it_alone() {
    for (kind, title) in ["Work", "calls", "Urgent"].into_iter().enumerate() {
        for at in [0, 1] {
            let mut app = App::new();
            let ids = twins(&app)[kind].clone();
            let both = called(&app, title);
            assert_eq!(both.len(), 2);
            assert_ne!(both[0].key, both[1].key, "{title}: each row is its own");
            app.send(Event::KeyOn(ActingOn::Held(lumenna_app::Side::Sidebar, both[at].key.clone()), "delete".to_owned()));
            let asking = app.view().asking.expect("asked first");
            let answer = match asking.question {
                Question::Choose { answers, .. } => Answer::Picked { id: answers[0].id.clone(), length: None },
                _ => Answer::Yes,
            };
            app.send(Event::Answer(answer));
            assert_eq!(live(&app, &ids), [at != 0, at != 1], "{title}, {at}");
        }
    }
}

#[test]
fn the_place_in_hand_in_the_sidebar_stays_its_own_though_an_older_one_of_its_name_arrives() {
    let mut app = App::new();
    let older = lumenna_core::model::Project::new("Garden", lumenna_core::order::OrderKey::middle());
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Garden", None).unwrap();
    app.session.tick();
    let mine = store.list_projects().unwrap().rows.into_iter().find(|r| r.title == "Garden").unwrap().id;
    app.send(Event::Hold(lumenna_app::Side::Sidebar, sidebar_key(&app, "Garden")));
    store.store().write(|docs| docs.put_project(&older, None)).unwrap();
    app.session.tick();
    assert!(older.id.to_string() < mine);
    app.send(Event::Key("delete".to_owned()));
    let Some(Question::Choose { answers, .. }) = app.view().asking.map(|asking| asking.question) else { panic!("asked first") };
    app.send(Event::Answer(Answer::Picked { id: answers[0].id.clone(), length: None }));
    assert_eq!(live(&app, &[older.id.to_string(), mine]), [true, false], "the one in hand");
}

/// The two places called `name`, in the order the sidebar has them.
fn twin_places(app: &App, name: &str) -> [Place; 2] {
    let places: Vec<Place> = called(app, name)
        .into_iter()
        .map(|entry| match entry.kind {
            SidebarKind::Place(place) => place,
            SidebarKind::Group(_) => panic!("{name} is a heading"),
        })
        .collect();
    places.try_into().unwrap()
}

#[test]
fn a_search_result_opens_its_own_of_two_places_of_one_name_and_an_old_one_of_a_name_alone_still_opens() {
    let mut app = App::new();
    let ids = twins(&app);
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Garden", None).unwrap();
    app.session.tick();
    let mut seen = std::collections::BTreeSet::new();
    for (title, ids) in ["Work", "calls", "Urgent"].into_iter().zip(&ids) {
        let places = twin_places(&app, title);
        for ((found, id), place) in store.search_results(title).unwrap().into_iter().zip(ids).zip(places) {
            assert!(seen.insert(found.id.clone()), "{} is one document alone", found.id);
            assert_eq!(found.title, title);
            assert!(found.launch.ends_with(id.as_str()), "by its identifier: {}", found.launch);
            app.send(Event::Launch(found.launch));
            assert_eq!(app.view().place, Some(place));
        }
    }
    assert_eq!(seen.len(), 6);
    // What an older build gave out or kept holds the name: one record has it, and it opens.
    app.send(Event::Launch("project:Garden".to_owned()));
    assert_eq!(app.view().place, Some(app.place("Garden")));
    // Two have it: neither is guessed at.
    let shell = app.send(Event::Launch("project:Work".to_owned()));
    assert_eq!(app.view().place, Some(app.place("Garden")));
    assert_eq!(said(&shell), ["More than one project is called Work. Open the one you mean from the list of places."]);
}

#[test]
fn each_of_two_places_of_one_name_shows_only_its_own_and_a_task_added_there_lands_there() {
    let mut app = App::new();
    twins(&app);
    for name in ["Work", "calls"] {
        let [first, second] = twin_places(&app, name);
        for (place, title) in [(&second, "Second"), (&first, "First")] {
            app.send(Event::Open(place.clone()));
            let start = app.view().quick_add;
            app.send(Event::QuickAdd(format!("{start}{title} {name}")));
        }
        for (place, title) in [(&first, "First"), (&second, "Second")] {
            app.send(Event::Open(place.clone()));
            assert_eq!(app.titles(), [format!("{title} {name}")], "{title} of {name} shows only its own");
        }
        app.send(Event::Open(Place::Tasks));
        app.send(Event::Filter(first.query()));
        assert_eq!(app.titles().len(), 2, "elsewhere a filter's name is every record's that has it");
    }
}

#[test]
fn a_new_section_goes_to_the_one_shown_of_two_projects_of_one_name_and_heads_only_its_list() {
    let mut app = App::new();
    let [projects, ..] = twins(&app);
    for (place, id) in twin_places(&app, "Work").iter().zip(&projects) {
        app.send(Event::Open(place.clone()));
        app.send(Event::Key("new-section".to_owned()));
        assert_eq!(app.view().asking.unwrap().action.unwrap().target, *id);
        app.send(Event::Answer(Answer::Text { text: format!("Of {id}") }));
        assert_eq!(app.titles(), [format!("Of {id}")], "its own section, not the other's");
    }
}

#[test]
fn two_projects_of_one_name_offer_to_be_merged_and_one_alone_does_not() {
    let mut app = App::new();
    let [projects, ..] = twins(&app);
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Garden", None).unwrap();
    app.session.tick();
    let [first, second] = twin_places(&app, "Work");
    for place in [&first, &second] {
        app.send(Event::Open(place.clone()));
        let start = app.view().quick_add;
        app.send(Event::QuickAdd(format!("{start}From {}", place.id())));
    }
    let offers = |app: &App| app.view().sidebar.iter().filter(|e| e.offered.iter().any(|o| o.kind == ActionKind::MergeInto && o.subject == lumenna_records::Subject::Project)).count();
    assert_eq!(offers(&app), 2, "Garden and the Inbox share their names with none");
    // Its letter is Move Under's too: pressed, it asks which.
    let keys: Vec<String> = called(&app, "Work").into_iter().map(|e| e.key).collect();
    app.send(letter_on(ActingOn::Held(lumenna_app::Side::Sidebar, keys[0].clone()), "m"));
    let Some(Question::Choose { answers, .. }) = app.view().asking.map(|asking| asking.question) else { panic!("which") };
    assert_eq!(answers.iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), ["Move Under", "Merge Into"]);
    app.send(Event::Answer(Answer::Picked { id: answers[1].id.clone(), length: None }));
    let choices = app.view().asking.expect("the pick").choices.expect("what it offers").choices;
    assert_eq!(choices.iter().map(|c| (c.id.as_str(), c.title.as_str(), c.detail.as_deref())).collect::<Vec<_>>(), [(projects[1].as_str(), "Work", Some("1 open task"))]);
    app.send(Event::Cancel);
    for (from, into, shown) in [(0, 1, &first), (0, 1, &second), (1, 0, &second)] {
        app.send(Event::Open(shown.clone()));
        let merge = app.view().sidebar.iter().find(|e| e.key == keys[from]).unwrap().offered.iter().find(|o| o.kind == ActionKind::MergeInto).unwrap().clone();
        app.send(Event::ActOn(ActingOn::Held(lumenna_app::Side::Sidebar, keys[from].clone()), merge));
        let shell = app.send(Event::Answer(Answer::Picked { id: projects[into].clone(), length: None }));
        assert_eq!(said(&shell), ["Merged project Work into the other Work"]);
        assert_eq!(app.view().place, Some(first.clone()), "it goes on to the one kept, the older whichever was picked");
        assert_eq!(app.titles().len(), 2, "with all that was in both");
        assert_eq!((called(&app, "Work").len(), offers(&app)), (1, 0));
        app.send(Event::Undo);
        assert_eq!((called(&app, "Work").len(), offers(&app)), (2, 2));
    }
}

#[test]
fn a_label_offers_the_other_of_its_name_first_to_be_merged_into() {
    let mut app = App::new();
    let [_, labels, _] = twins(&app);
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_label("alone").unwrap();
    store.reorder_label("alone", lumenna_host::Direction::Up).unwrap();
    store.reorder_label("alone", lumenna_host::Direction::Up).unwrap();
    app.session.tick();
    app.send(letter_on(ActingOn::Held(lumenna_app::Side::Sidebar, called(&app, "calls")[0].key.clone()), "m"));
    let choices = app.view().asking.expect("the pick").choices.expect("what it offers").choices;
    assert_eq!(
        choices.iter().map(|c| (c.id.as_str(), c.title.as_str(), c.detail.as_deref())).collect::<Vec<_>>()[0],
        (labels[1].as_str(), "calls", Some("no open tasks"))
    );
    assert_eq!((choices[1].title.as_str(), choices[1].detail.as_deref()), ("alone", None));
}

#[test]
fn no_row_but_a_project_to_merge_offers_two_kinds_of_one_letter() {
    use lumenna_app::braille::action_letter;
    use lumenna_records::Subject;
    let mut app = App::new();
    twins(&app);
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_project("Garden", None).unwrap();
    store.add_project("Beds", Some("Garden".to_owned())).unwrap();
    store.add_section("Garden", "Spring").unwrap();
    app.session.tick();
    for line in ["Essay p1 tomorrow at 9am #Garden /Spring", "Water every day #Garden", "Call Sam @calls", "Old"] {
        app.add(line);
    }
    block(&mut app, "Deep work", "09:00", "tomorrow", None);
    block(&mut app, "Standup", "08:00", "today", Some("every day"));
    let (essay, old) = (app.id_of("Essay"), app.id_of("Old"));
    store.trash_task(&old).unwrap();
    app.session.tick();
    app.send(Event::Launch(format!("task:{essay}")));
    let mut rows: Vec<(String, Vec<lumenna_records::Offered>)> = Vec::new();
    for place in [Place::Tasks, Place::Upcoming, Place::Blocks, Place::Trash, Place::History, Place::Review, app.place("Garden"), Place::Today] {
        app.send(Event::Open(place));
        let view = app.view();
        if let Some(list) = &view.list {
            rows.extend(list.items.iter().map(|item| (item.row.title.clone(), item.actions.iter().map(|at| list.offered[*at as usize].clone()).collect())));
        }
        if let Some(day) = &view.day {
            rows.extend(day.items.iter().map(|item| (item.key.clone(), item.offered.clone())));
        }
    }
    rows.extend(app.view().sidebar.into_iter().map(|entry| (entry.title, entry.offered)));
    assert!(rows.len() > 30, "{}", rows.len());
    for (title, offered) in rows {
        let mut seen: std::collections::BTreeMap<&str, ActionKind> = std::collections::BTreeMap::new();
        for action in &offered {
            let Some(letter) = action_letter(action.kind) else { continue };
            if let Some(other) = seen.insert(letter, action.kind) {
                let merging = action.subject == Subject::Project && action.kind == ActionKind::MergeInto && other == ActionKind::MoveUnder;
                assert!(merging || other == action.kind, "{title}: {other:?} and {:?} are both {letter}", action.kind);
            }
        }
    }
}

#[test]
fn a_task_in_the_second_of_two_projects_of_one_name_is_shown_in_it_and_moves_between_them_by_its_form() {
    let mut app = App::new();
    let [projects, ..] = twins(&app);
    let [first, second] = twin_places(&app, "Work");
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store.add_section(&projects[1], "Drafts").unwrap();
    app.session.tick();
    app.send(Event::Open(second));
    app.send(Event::QuickAdd("#Work Letter".to_owned()));
    let letter = app.id_of("Letter");
    app.send(Event::Focus(letter));
    let details = app.view().details.unwrap();
    assert_eq!(details.projects.iter().filter(|p| p.title == "Work").count(), 2);
    let held = details.projects.iter().find(|p| p.id == details.fields.project).unwrap();
    assert_eq!((held.id.as_str(), held.title.as_str()), (projects[1].as_str(), "Work"));
    assert!(details.form.iter().any(|field| field.key == "section"), "the sections of its own project");
    assert!(!details.dirty);
    app.send(Event::Details(DetailsEvent::Field { key: "project".to_owned(), value: "Work".to_owned() }));
    app.send(Event::Details(DetailsEvent::Save));
    app.send(Event::Open(first));
    assert_eq!(app.titles(), ["Letter"]);
}

#[test]
fn the_second_of_two_labels_of_one_name_stays_worn_when_the_form_changes_another() {
    let mut app = App::new();
    twins(&app);
    let [_, second] = twin_places(&app, "calls");
    app.send(Event::Open(second.clone()));
    app.send(Event::QuickAdd("@calls Ring Sam".to_owned()));
    let task = app.id_of("Ring Sam");
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    store
        .edit_task(&task, lumenna_host::TaskEdit { labels: Some(vec!["calls".to_owned(), "soon".to_owned()]), ..Default::default() })
        .unwrap();
    app.session.tick();
    app.send(Event::Open(second));
    assert_eq!(app.titles(), ["Ring Sam"]);
}

#[test]
fn a_place_stays_its_own_records_though_another_takes_its_name_and_one_gone_is_refused() {
    let mut app = App::new();
    twins(&app);
    let [first, second] = twin_places(&app, "Work");
    app.send(Event::Open(second.clone()));
    let action = short(&called(&app, "Work")[1].offered, ActionKind::Delete);
    app.send(Event::ActOn(ActingOn::Held(lumenna_app::Side::Sidebar, called(&app, "Work")[1].key.clone()), action));
    app.send(Event::Answer(Answer::Picked { id: "trash".to_owned(), length: None }));
    assert_eq!(app.view().place, Some(Place::Tasks), "never the other of its name");
    let shell = app.send(Event::Open(second));
    assert_eq!(app.view().place, Some(Place::Tasks));
    assert_eq!(said(&shell), [lumenna_records::no_longer_here()]);
    app.send(Event::Open(first.clone()));
    assert_eq!(app.view().place, Some(first));
}

#[test]
fn marking_a_task_listed_on_two_days_done_puts_the_next_task_in_hand_not_the_row_after_it() {
    let mut app = App::new();
    app.add("Essay in 3 days at 9am");
    app.add("Email in 3 days at 10am");
    let elsewhere = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let starting = lumenna_host::TaskEdit { start: Some("tomorrow".to_owned()), ..Default::default() };
    elsewhere.edit_task(&app.id_of("Essay"), starting).unwrap();
    app.session.tick();
    app.send(Event::Open(Place::Upcoming));
    let later = app.items().into_iter().rfind(|item| item.row.title == "Essay").unwrap().key;
    let email = app.items().into_iter().find(|item| item.row.title == "Email").unwrap().key;
    app.send(Event::KeyOn(ActingOn::Row(later), "mark-done".to_owned()));
    assert!(!app.titles().contains(&"Essay".to_owned()), "off both days");
    assert_eq!(app.view().focus, Some(email), "the next task that day, though a row went above it too");
}

/// Five tasks listed, the store open a second time as another device's changes arrive, and the
/// tasks' keys in the order shown.
fn five_listed() -> (App, Arc<Lumenna>, Vec<String>) {
    let mut app = App::new();
    for title in ["One", "Two", "Three", "Four", "Five"] {
        app.add(title);
    }
    let elsewhere = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let keys = app.items().into_iter().map(|item| item.key).collect();
    (app, elsewhere, keys)
}

#[test]
fn a_row_gone_with_others_above_it_leaves_the_one_after_it_in_hand() {
    let (mut app, elsewhere, keys) = five_listed();
    app.send(Event::Focus(keys[2].clone()));
    for gone in [0, 1, 2] {
        elsewhere.trash_task(&keys[gone]).unwrap();
    }
    app.session.tick();
    assert_eq!(app.view().focus, Some(keys[3].clone()));
}

#[test]
fn a_row_gone_as_others_come_above_it_leaves_the_one_after_it_in_hand() {
    let (mut app, elsewhere, keys) = five_listed();
    app.send(Event::Focus(keys[2].clone()));
    elsewhere.add_task("Urgent p1").unwrap();
    elsewhere.add_task("Pressing p1").unwrap();
    elsewhere.trash_task(&keys[2]).unwrap();
    app.session.tick();
    let now: Vec<String> = app.items().into_iter().map(|item| item.key).collect();
    assert_eq!(now[2..4], keys[..2], "two came above");
    assert_eq!(app.view().focus, Some(keys[3].clone()));
}

#[test]
fn the_last_row_gone_with_others_leaves_the_last_there_is_in_hand() {
    let (mut app, elsewhere, keys) = five_listed();
    app.send(Event::Focus(keys[4].clone()));
    for gone in [0, 3, 4] {
        elsewhere.trash_task(&keys[gone]).unwrap();
    }
    app.session.tick();
    assert_eq!(app.view().focus, Some(keys[2].clone()));
}

#[test]
fn a_place_gone_back_to_has_what_now_holds_the_place_of_a_row_gone_with_others_above_it() {
    let (mut app, elsewhere, keys) = five_listed();
    app.send(Event::Open(Place::Tasks));
    app.send(Event::Focus(keys[2].clone()));
    app.send(Event::Open(Place::Review));
    for gone in [0, 2] {
        elsewhere.trash_task(&keys[gone]).unwrap();
    }
    app.session.tick();
    app.send(Event::Open(Place::Tasks));
    assert_eq!(app.view().focus, Some(keys[3].clone()));
}

#[test]
fn a_sidebar_row_gone_with_others_above_it_leaves_the_one_after_it_in_hand() {
    let mut app = App::new();
    let elsewhere = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    for name in ["Calls", "Errands", "Garden", "Writing"] {
        elsewhere.add_label(name).unwrap();
    }
    app.session.tick();
    let garden = sidebar_key(&app, "Garden");
    app.send(Event::Hold(lumenna_app::Side::Sidebar, garden));
    for name in ["Calls", "Errands", "Garden"] {
        elsewhere.delete_label(name).unwrap();
    }
    app.session.tick();
    assert_eq!(app.view().sidebar_held.focus, Some(sidebar_key(&app, "Writing")));
}

#[test]
fn a_filter_typed_that_hides_the_row_in_hand_puts_the_next_match_after_it_in_hand_else_the_last_before() {
    let mut app = App::new();
    for line in ["One", "Two @home", "Three", "Four @home", "Five @home"] {
        app.add(line);
    }
    app.send(Event::Focus(app.id_of("Three")));
    app.send(Event::Filter("@home".to_owned()));
    assert_eq!(app.titles(), ["Two", "Four", "Five"]);
    assert_eq!(app.view().focus, Some(app.id_of("Four")), "the next match after Three");
    app.send(Event::Filter(String::new()));
    app.send(Event::Focus(app.id_of("Five")));
    app.send(Event::Filter("search: t".to_owned()));
    assert_eq!(app.titles(), ["Two", "Three"]);
    assert_eq!(app.view().focus, Some(app.id_of("Three")), "none after Five: the last before it");
    // A filter with no match yet, on the way to one that has some, loses no place.
    app.send(Event::Filter(String::new()));
    app.send(Event::Focus(app.id_of("Three")));
    app.send(Event::Filter("@hom".to_owned()));
    assert!(app.titles().is_empty());
    app.send(Event::Filter("@home".to_owned()));
    assert_eq!(app.view().focus, Some(app.id_of("Four")));
}

#[test]
fn a_command_with_no_row_in_hand_acts_on_the_task_the_details_show() {
    let mut app = App::new();
    app.add("Essay");
    let essay = app.id_of("Essay");
    app.send(Event::Open(Place::Trash));
    assert_eq!(app.view().focus, None);
    let commands = |app: &App| app.view().commands.into_iter().filter(|c| c.enabled).map(|c| c.title).collect::<Vec<_>>();
    assert!(!commands(&app).contains(&"Mark Done".to_owned()));
    app.send(Event::Details(DetailsEvent::Show(essay.clone())));
    assert!(commands(&app).contains(&"Mark Done".to_owned()), "{:?}", commands(&app));
    app.send(Event::Key("mark-done".to_owned()));
    let details = app.view().details.unwrap();
    assert_eq!((details.task.id.as_str(), details.task.state.iter().any(|s| s == "completed")), (essay.as_str(), true), "done, and still shown");
    assert!(commands(&app).contains(&"Mark Not Done".to_owned()), "{:?}", commands(&app));
    // Put away, by a shell that shows them on a screen of their own, they show nothing to act on.
    app.send(Event::Details(DetailsEvent::Close));
    assert_eq!(app.view().details, None);
    assert!(!commands(&app).contains(&"Mark Not Done".to_owned()), "{:?}", commands(&app));
}

#[test]
fn a_command_is_the_details_tasks_where_focus_is_there_and_the_row_in_hands_elsewhere() {
    let mut app = App::new();
    app.add("Essay");
    app.add("Letter");
    let (essay, letter) = (app.id_of("Essay"), app.id_of("Letter"));
    app.send(Event::Focus(essay.clone()));
    app.send(Event::Details(DetailsEvent::Show(letter.clone())));
    app.send(Event::KeyOn(ActingOn::Details, "mark-done".to_owned()));
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let done = |id: &str| store.show_task(id).unwrap().task.state.iter().any(|s| s == "completed");
    assert_eq!((done(&essay), done(&letter)), (false, true));
    // What a menu names there is the details' own, and elsewhere the row in hand's.
    let title = |commands: &[lumenna_app::keys::CommandState]| commands.iter().find(|c| c.id == "mark-done").unwrap().title.clone();
    let view = app.view();
    assert_eq!((title(&view.details.unwrap().commands), title(&view.commands)), ("Mark Not Done".to_owned(), "Mark Done".to_owned()));
    app.send(Event::Key("mark-done".to_owned()));
    assert_eq!((done(&essay), done(&letter)), (true, true));
}

/// A sitting of Write report, in a project with a section, in hand on tomorrow.
fn a_sitting_in_hand(app: &mut App) -> (Lumenna, String, String) {
    block(app, "Deep work", "09:00", "tomorrow", None);
    let host = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    host.add_project("Work", None).unwrap();
    host.add_section("Work", "Soon").unwrap();
    app.session.tick();
    app.add("Write report #Work");
    let task = app.id_of("Write report");
    let block = host.list_blocks().unwrap().rows[0].id.clone();
    host.assign(&task, &block, Some("tomorrow".to_owned()), None).unwrap();
    app.session.tick();
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Next));
    let key = app.view().day.unwrap().items.into_iter().find(|i| i.sitting.is_some()).unwrap().key;
    app.send(Event::Focus(key.clone()));
    let host = std::sync::Arc::try_unwrap(host).ok().unwrap();
    (host, task, key)
}

#[test]
fn a_command_a_sitting_lacks_goes_to_its_task_and_a_destructive_one_never_does() {
    let mut app = App::new();
    let (store, task, key) = a_sitting_in_hand(&mut app);
    let state = |app: &App, id: &str| {
        let state = app.view().commands.into_iter().find(|c| c.id == id).unwrap();
        (state.title, state.enabled)
    };
    let on = |id: &str| Event::KeyOn(ActingOn::Row(key.clone()), id.to_owned());
    let done = || store.show_task(&task).unwrap().task.state.iter().any(|s| s == "completed");

    assert_eq!(state(&app, "mark-done"), ("Mark Done".to_owned(), true));
    app.send(on("mark-done"));
    assert!(done());
    assert_eq!(app.view().focus.as_deref(), Some(key.as_str()), "the sitting stays in hand");
    assert_eq!(state(&app, "mark-done"), ("Mark Not Done".to_owned(), true));
    app.send(Event::Key("mark-done".to_owned()));
    assert!(!done(), "from a menu as from its key");

    app.send(on("move-to-project"));
    assert_eq!(app.view().asking.unwrap().action.unwrap().target, task);
    app.send(Event::Cancel);

    assert!(!state(&app, "trash-task").1);
    let shell = app.send(on("trash-task"));
    assert_eq!(said(&shell), ["That does not apply here."]);
    assert!(!store.show_task(&task).unwrap().task.state.iter().any(|s| s == "deleted"));

    // The sitting's own come first, whatever of its task's the same key runs.
    app.send(on("toggle"));
    assert!(!done());
    let sitting = |app: &App| app.view().day.unwrap().items.into_iter().find(|i| i.key == key).and_then(|i| i.sitting);
    assert!(sitting(&app).unwrap().running, "Space is its timer");
    app.send(on("delete"));
    assert!(sitting(&app).is_none(), "unassigned");
    assert!(!store.show_task(&task).unwrap().task.state.iter().any(|s| s == "deleted"));
}

#[test]
fn a_block_or_free_time_lacks_what_a_task_has_still() {
    let mut app = App::new();
    let (_, _, sitting) = a_sitting_in_hand(&mut app);
    for item in app.view().day.unwrap().items.into_iter().filter(|item| item.key != sitting) {
        app.send(Event::Focus(item.key.clone()));
        assert!(!app.view().commands.iter().find(|c| c.id == "mark-done").unwrap().enabled, "{}", item.key);
        let shell = app.send(Event::KeyOn(ActingOn::Row(item.key.clone()), "mark-done".to_owned()));
        assert_eq!(said(&shell).len(), 1, "{}: refused, in words: {shell:?}", item.key);
    }
}

#[test]
fn a_braille_menu_bar_over_a_tasks_details_names_its_commands_for_that_task_whatever_row_is_in_hand() {
    use lumenna_app::braille::{menu_bar, offered_in_details, offered_now};
    let mut app = App::new();
    app.add("Essay");
    let done = app.items()[0].row.id.clone();
    app.send(Event::KeyOn(ActingOn::Row(app.items()[0].key.clone()), "mark-done".to_owned()));
    app.add("Call Sam");
    let row = app.items().into_iter().find(|item| item.row.title == "Call Sam").unwrap().key;
    app.send(Event::Focus(row));
    app.send(Event::Details(DetailsEvent::Show(done.clone())));
    let named = |bar: Vec<lumenna_app::braille::LetteredMenu>| {
        bar.into_iter().flat_map(|menu| menu.items).find(|item| item.id == "mark-done").map(|item| item.title)
    };
    let bar = || menu_bar(None, false, false);
    assert_eq!(named(offered_now(bar(), &app.view())).as_deref(), Some("Mark Done"), "the row in hand's");
    assert_eq!(named(offered_in_details(bar(), &app.view())).as_deref(), Some("Mark Not Done"), "the task's shown");
    app.send(Event::KeyOn(ActingOn::Details, "mark-done".to_owned()));
    assert!(app.items().iter().any(|item| item.row.id == done), "not done again");
}

#[test]
fn a_letter_a_sitting_lacks_is_its_tasks_but_where_the_sitting_or_the_day_has_one_of_it() {
    use lumenna_app::braille::{menu_bar, offered_now};
    use lumenna_app::key_help::{KeyDevice, key_help};
    let mut app = App::new();
    let (store, task, key) = a_sitting_in_hand(&mut app);
    let row = || ActingOn::Row(key.clone());
    let help = |app: &App| key_help(KeyDevice::BtSpeak, &app.view(), lumenna_app::Capitals::Title).lines;
    let hot = |app: &App, id: &str| {
        let bar = offered_now(menu_bar(Some(&Place::Today), false, false), &app.view());
        bar.into_iter().filter(|menu| menu.id != "screen").flat_map(|menu| menu.items).find(|item| item.id == id).map(|item| item.hot_key)
    };
    app.send(letter_on(row(), "b"));
    let action = app.view().asking.unwrap().action.unwrap();
    assert_eq!((action.kind, action.target.as_str()), (ActionKind::PutInBlock, task.as_str()));
    app.send(Event::Cancel);
    assert!(help(&app).iter().any(|line| line.starts_with("b: ")), "{:?}", help(&app));
    assert_eq!(hot(&app, "put-in-block"), Some(true));
    app.send(letter_on(row(), "m"));
    assert_eq!(app.view().asking.unwrap().action.unwrap().kind, ActionKind::LogMinutes, "the sitting's own");
    app.send(Event::Cancel);
    // Stop Timer's with none running, What Should I Work On?'s on another day, and Print's.
    for (letter, id) in [("h", "move-to-section"), ("t", "move-to-top"), ("w", "wait-for"), ("m", "move-to-project"), ("s", "make-subtask")] {
        assert!(matches!(hot(&app, id), None | Some(false)), "{id} is in the menu without {letter}");
    }
    app.send(letter_on(row(), "w"));
    assert!(app.view().asking.is_none());
    app.send(letter_on(row(), "c"));
    assert!(store.show_task(&task).unwrap().task.state.iter().any(|s| s == "completed"));
    assert!(help(&app).contains(&"c: Mark Not Done".to_owned()), "{:?}", help(&app));

    let offered: Vec<ActionKind> = app.view().day.unwrap().items.into_iter().filter(|i| i.sitting.is_some()).flat_map(|i| i.offered).map(|o| o.kind).collect();
    assert!(offered.iter().all(|kind| lumenna_app::braille::A_SITTINGS.contains(kind)), "{offered:?}");
}

/// Two blocks of today as long as a length can be, one of them every day, a task as big worked
/// in each, and reminders as far off as one can be: as another device could have made them, past
/// everything this one's forms would say, and the length past what this one would make.
fn the_longest_blocks_there_can_be(app: &App) {
    use lumenna_core::model::{BlockAssignment, BlockKind, BlockRef, BlockSeries, ReminderAnchor, Task, Trigger};
    use lumenna_core::order::OrderKey;
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let today = jiff::ZonedDateTime::now().date();
    let block = |title: &str| BlockSeries {
        duration_mins: u32::MAX,
        ..BlockSeries::one_off(title, BlockKind::Work, today, jiff::civil::Time::midnight(), 60).unwrap()
    };
    let once = block("Once");
    let daily = BlockSeries { rrule: Some("FREQ=DAILY".to_owned()), end_date: None, ..block("Daily") };
    let task = |title: &str| Task {
        estimate_mins: Some(u32::MAX),
        ..Task::new(lumenna_core::id::ProjectId::INBOX, title, OrderKey::middle())
    };
    let (essay, thesis) = (task("Essay"), task("Thesis"));
    let sitting = |block: BlockRef, task: &Task| BlockAssignment {
        planned_mins: Some(u32::MAX),
        accumulated_mins: u32::MAX - 1,
        ..BlockAssignment::new(block, task.id, OrderKey::middle())
    };
    let year = today.year();
    let every = BlockRef::Occurrence(daily.id, today);
    let sittings = [&essay, &thesis].map(|task| [sitting(BlockRef::OneOff(once.id), task), sitting(every, task)]).concat();
    store
        .store()
        .write(|docs| {
            for task in [&essay, &thesis] {
                docs.put_task(task, None)?;
            }
            for series in [&once, &daily] {
                docs.put_series(series, None)?;
            }
            for sitting in &sittings {
                docs.put_assignment(year, sitting, None)?;
            }
            let before = docs.snapshot().0.settings;
            let mut settings = before.clone();
            settings.default_block_reminders = [i32::MIN + 1, 0, i32::MAX].map(|mins| Trigger::after(ReminderAnchor::BlockEnd, mins)).to_vec();
            settings.default_task_reminders = vec![Trigger::after(ReminderAnchor::Due, i32::MAX)];
            settings.energy_check_in = Some(jiff::civil::Time::midnight());
            docs.put_settings(&settings, Some(&before))
        })
        .unwrap();
    app.session.tick();
}

#[test]
fn a_block_as_long_as_a_length_can_be_keeps_no_device_from_starting_and_is_deleted_like_any_other() {
    let mut app = App::new();
    the_longest_blocks_there_can_be(&app);
    let lumenna = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let now = jiff::ZonedDateTime::now();
    let days = |n: i64| now.checked_add(jiff::SignedDuration::from_hours(24 * n)).unwrap().timestamp().to_string();
    // What a device asks as it starts, of its own store, before anybody can do a thing about it.
    let coming = lumenna.upcoming_reminders(days(7)).unwrap();
    assert!(!coming.due.is_empty(), "the check-in still comes: {coming:?}");
    lumenna.reminders_due(days(-1), None).unwrap();
    lumenna.reminders_missed(Vec::new(), false).unwrap();
    assert!(!lumenna.glance(48).unwrap().is_empty());
    assert_eq!(lumenna.plan(None).unwrap().blocks.len(), 2);
    let style = lumenna_records::proposals::TimeStyle::TwelveHour;
    lumenna.replan(style, Default::default(), None).unwrap();
    lumenna.propose_day_plan(None, style, Default::default(), None).unwrap();
    lumenna.what_should_i_work_on(None).unwrap();
    lumenna.report().unwrap();

    for place in [Place::Today, Place::Tasks, Place::Upcoming, Place::Weeks, Place::History, Place::Review, Place::Report, Place::Blocks] {
        app.send(Event::Open(place.clone()));
        assert_eq!(app.view().refusals, 0, "{place:?}");
    }
    for _ in 0..2 {
        assert!(!app.view().list.unwrap().items.is_empty());
        app.send(Event::Key("delete".to_owned()));
        if app.view().asking.is_some() {
            app.send(Event::Answer(Answer::Yes));
        }
    }
    assert_eq!(app.view().list.unwrap().items.len(), 0, "both deleted from their list");
}

#[test]
fn a_block_as_long_as_a_length_can_be_is_made_no_longer_and_ends_with_the_day() {
    let app = App::new();
    the_longest_blocks_there_can_be(&app);
    let lumenna = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let blocks = lumenna.plan(None).unwrap().blocks;
    for block in &blocks {
        assert_eq!(lumenna.extend_block(&block.id, 15).unwrap_err().message(), "a block can last at most 24 hours");
        lumenna.carry_rest_forward(&block.id).expect_err("no block comes after it, and it says so");
    }
    lumenna.end_day(true).unwrap();
    let left = lumenna.plan(None).unwrap().blocks;
    assert!(left.iter().all(|block| block.duration_mins <= 24 * 60), "each under way ends now: {left:?}");
}

#[test]
fn a_block_whose_days_cannot_be_worked_out_is_named_on_today_and_deleted_from_blocks() {
    use lumenna_core::model::{BlockKind, BlockSeries};
    let mut app = App::new();
    let start = jiff::civil::date(202, 6, 1);
    let old = BlockSeries {
        rrule: Some("FREQ=DAILY;COUNT=900000".to_owned()),
        end_date: None,
        ..BlockSeries::one_off("Morning", BlockKind::Work, start, jiff::civil::time(9, 0, 0, 0), 60).unwrap()
    };
    let elsewhere = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    elsewhere.store().write(|docs| docs.put_series(&old, None)).unwrap();
    app.session.tick();
    app.send(Event::Open(Place::Today));
    let day = app.view().day.unwrap();
    assert_eq!(day.summary, "No blocks. Morning is left out: the days it repeats on cannot be worked out. Blocks lists it, to change or delete.");
    assert!(day.items.iter().any(|item| item.kind == lumenna_app::day::DayKind::Free || item.kind == lumenna_app::day::DayKind::Now), "the day is shown");
    app.send(Event::Open(Place::Blocks));
    assert_eq!(app.titles(), ["Morning"]);
    app.send(Event::Focus(app.id_of("Morning")));
    app.send(Event::Key("delete".to_owned()));
    app.send(Event::Answer(Answer::Yes));
    app.send(Event::Open(Place::Today));
    assert_eq!(app.view().day.unwrap().summary, "No blocks");
}

#[test]
fn a_block_held_to_another_place_is_opened_changed_cancelled_and_restored_on_the_day_it_starts_here() {
    let mut app = App::new();
    let today = jiff::ZonedDateTime::now().date();
    let date = today.checked_add(jiff::Span::new().days(3)).unwrap();
    block(&mut app, "Standup", "00:30", "today", Some("every day"));
    let elsewhere = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let series = elsewhere.list_blocks().unwrap().rows[0].id.split('@').next().unwrap().to_owned();
    // Half past midnight on Christmas Island is the day before nearly everywhere else.
    elsewhere.set_block_zone(&series, Some("Pacific/Kiritimati".to_owned())).unwrap();
    app.session.tick();
    app.send(Event::ShowBlock { series: series.clone(), date: date.to_string() });
    let key = format!("block:{series}@{date}");
    let day = app.view().day.unwrap();
    assert_eq!(day.date, date.yesterday().unwrap().to_string());
    assert_eq!(app.view().focus, Some(key.clone()));
    let shown = |app: &App| app.view().day.unwrap().items.into_iter().find(|i| i.key == key).and_then(|i| i.block);
    let start = shown(&app).unwrap().start;

    // One day of it is changed by its own clock, and stays where it was.
    app.send(Event::Run(vec![ActionKind::Edit]));
    let lumenna_records::Question::Choose { answers, .. } = app.view().asking.unwrap().question else { panic!() };
    assert!(!answers[0].title.contains(&date.day().to_string()), "the day it is here: {}", answers[0].title);
    app.send(Event::Answer(Answer::Picked { id: "day".to_owned(), length: None }));
    assert_eq!(app.view().block_form.unwrap().values.start, "00:30");
    field(&mut app, "minutes", "15");
    app.send(Event::Block(BlockEvent::Save));
    let block = shown(&app).unwrap();
    assert_eq!((block.start, block.duration_mins), (start, 15));

    elsewhere.cancel_occurrence(&series, &date.to_string()).unwrap();
    app.session.tick();
    assert!(shown(&app).is_none());
    app.send(Event::Focus(format!("cancelled:{series}")));
    app.send(Event::Run(vec![ActionKind::RestoreDay]));
    assert!(shown(&app).is_some());
}

/// The reminder list of the block Deep work, 9:00 tomorrow, opened over the Blocks list.
fn deep_works_reminders(app: &mut App) -> lumenna_records::reminders::ReminderList {
    block(app, "Deep work", "09:00", "tomorrow", None);
    app.send(Event::Open(Place::Blocks));
    app.send(Event::Run(vec![ActionKind::Reminders]));
    app.view().reminders.expect("the list is open")
}

#[test]
fn enter_or_e_on_a_reminder_asks_its_time_from_what_it_is_set_for_and_changes_it_where_it_stands() {
    let mut app = App::new();
    let list = deep_works_reminders(&mut app);
    app.send(Event::ActOn(ActingOn::Reminders, list.offered[0].clone()));
    app.send(Event::Answer(Answer::Text { text: "10m before start".to_owned() }));
    let id = app.view().reminders.unwrap().reminders[0].id.clone();
    let on = ActingOn::Held(lumenna_app::Side::Reminders, id.clone());
    for (press, from, to) in [
        (key_on(on.clone(), "open"), "10m before start", "at end"),
        (letter_on(on, "e"), "at end", "5m after end"),
    ] {
        app.send(press);
        let lumenna_records::Question::Text { initial, .. } = app.view().asking.expect("it asks").question else { panic!() };
        assert_eq!(initial, from);
        app.send(Event::Answer(Answer::Text { text: "when it feels right".to_owned() }));
        assert!(app.view().asking.expect("still asking").refusal.unwrap().contains("is not a reminder"));
        app.send(Event::Answer(Answer::Text { text: to.to_owned() }));
        let view = app.view();
        assert_eq!((view.asking.is_none(), view.reminders_held.focus.as_deref()), (true, Some(id.as_str())));
        assert_eq!(view.reminders.unwrap().reminders.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), [id.as_str()]);
    }
    assert_eq!(app.view().reminders.unwrap().reminders[0].words, "5 minutes after it ends");
    app.send(Event::Undo);
    assert_eq!(app.view().reminders.unwrap().reminders[0].words, "when it ends");
}

#[test]
fn a_default_reminder_says_why_it_is_not_changed_or_removed_from_one_block() {
    let mut app = App::new();
    let list = deep_works_reminders(&mut app);
    let default = &list.reminders[0];
    assert!(!default.own && default.offered.is_empty());
    let on = ActingOn::Held(lumenna_app::Side::Reminders, default.id.clone());
    for press in [key_on(on.clone(), "open"), letter_on(on.clone(), "e"), key_on(on, "delete")] {
        let shell = app.send(press);
        assert_eq!(said(&shell), [lumenna_records::reminders::DEFAULT]);
    }
    assert_eq!(app.view().asking, None);
}

#[test]
fn a_reminder_due_and_set_for_later_leaves_the_list_and_comes_again_then() {
    let mut app = App::new();
    let list = deep_works_reminders(&mut app);
    app.send(Event::ActOn(ActingOn::Reminders, list.offered[0].clone()));
    app.send(Event::Answer(Answer::Text { text: "10m before start".to_owned() }));
    let id = app.view().reminders.unwrap().reminders[0].id.clone();
    let day = jiff::ZonedDateTime::now().date().tomorrow().unwrap();
    let look = |app: &mut App, minute: i8| {
        let at = |minute| day.at(8, minute, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().timestamp();
        app.send(Event::Due(lumenna_app::DueEvent::Look { since: at(minute - 1).to_string(), now: Some(at(minute).to_string()) }))
    };
    look(&mut app, 50);
    assert_eq!(app.view().due.len(), 1);
    app.add("Buy milk");
    assert_eq!(app.view().due.len(), 1, "it stays until something is done about it");
    let elsewhere = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    elsewhere.change_reminder(id, Some("5m before start"), None).unwrap();
    app.session.tick();
    assert!(app.view().due.is_empty(), "nothing is left to dismiss that would dismiss the later one");
    let shell = look(&mut app, 55);
    assert_eq!((app.view().due.len(), said(&shell)), (1, vec!["Deep work starts in 5 minutes — nothing assigned yet"]));
}

#[test]
fn a_key_help_over_a_reminder_list_names_the_lists_own_keys() {
    use lumenna_app::key_help::{KeyDevice, key_help};
    let mut app = App::new();
    let list = deep_works_reminders(&mut app);
    app.send(Event::ActOn(ActingOn::Reminders, list.offered[0].clone()));
    app.send(Event::Answer(Answer::Text { text: "10m before start".to_owned() }));
    let keys = |device| {
        let help = key_help(device, &app.view(), lumenna_app::Capitals::Sentence);
        help.sections[1..].iter().flat_map(|section| &section.keys).map(|key| key.line.clone()).collect::<Vec<_>>()
    };
    assert_eq!(keys(KeyDevice::BtSpeak), ["u: Undo", "y: Redo", "a: Add reminder", "e: Change time"]);
    // A reader keeps Space with E and Enter with E for itself: there it is Enter's, or a menu away.
    assert_eq!(keys(KeyDevice::Reader), ["Space+U: Undo", "Space+Y: Redo", "Enter+A: Add reminder"]);
}

#[test]
fn a_blocks_meeting_and_place_are_handed_to_the_shell_to_open() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let block = lumenna_host::NewBlock {
        location: Some("Smith Hall".to_owned()),
        link: Some("meet.example.com/abc".to_owned()),
        date: Some("today".to_owned()),
        ..new_gym()
    };
    store.add_block(block).unwrap();
    app.session.tick();
    app.send(Event::Abilities(lumenna_app::Abilities { maps: lumenna_records::maps::Maps::Apple, ..Default::default() }));
    app.send(Event::Open(Place::Today));
    let day = app.view().day.unwrap();
    let row = day.items.iter().find(|item| item.block.as_ref().is_some_and(|b| b.title == "Gym")).unwrap().clone();
    app.send(Event::Focus(row.key.clone()));
    let opened = |shell: &[Shell]| shell.iter().find_map(|s| if let Shell::Open(opening) = s { Some(opening.clone()) } else { None });
    let link = opened(&app.send(Event::Letter("j".to_owned()))).expect("the meeting");
    assert_eq!(link.addresses, ["https://meet.example.com/abc"]);
    let place = opened(&app.send(Event::Letter("v".to_owned()))).expect("the place");
    assert_eq!(place.addresses[0], "maps://?q=Smith%20Hall");
    assert_eq!(place.unopened, "Nothing on this device can show Smith Hall on a map.");
}

#[test]
fn a_block_form_shows_what_a_block_with_or_without_a_time_of_day_has() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let earlier = lumenna_host::NewBlock { location: Some("Smith Hall".to_owned()), travel_minutes: Some(25), ..new_gym() };
    store.add_block(earlier).unwrap();
    app.session.tick();
    app.send(Event::Block(lumenna_app::BlockEvent::New { start: None, minutes: None }));
    let keys = |app: &App| app.view().block_form.unwrap().fields.into_iter().map(|f| f.key).collect::<Vec<_>>();
    let set = |app: &mut App, key: &str, value: &str| {
        app.send(Event::Block(lumenna_app::BlockEvent::Field { key: key.to_owned(), value: value.to_owned() }));
    };
    let shows = |keys: &[String], key: &str| keys.iter().any(|k| k == key);
    let timed = keys(&app);
    assert!(["start", "minutes", "travel_minutes", "min_minutes", "location", "link"].iter().all(|k| shows(&timed, k)), "{timed:?}");
    assert!(!shows(&timed, "days"));
    set(&mut app, "location", "smith hall");
    let travel = app.view().block_form.unwrap().fields.into_iter().find(|f| f.key == "travel_minutes").unwrap();
    assert!(travel.hint.ends_with("It is 25 minutes for Gym, at the same place."), "{}", travel.hint);
    set(&mut app, "all_day", "true");
    let whole = keys(&app);
    assert!(!["start", "minutes", "travel_minutes", "min_minutes"].iter().any(|k| shows(&whole, k)), "{whole:?}");
    assert!(shows(&whole, "days") && shows(&whole, "day_minutes"));
    set(&mut app, "title", "Conference");
    set(&mut app, "days", "2");
    app.send(Event::Block(lumenna_app::BlockEvent::Save));
    assert!(app.view().block_form.is_none(), "{:?}", app.view().block_form.map(|form| form.refusal));
    let id = store.list_blocks().unwrap().rows.into_iter().find(|row| row.title == "Conference").unwrap().id;
    assert_eq!(store.show_block(&id).unwrap().days, Some(2));
}

#[test]
fn a_block_with_no_time_of_day_reads_all_day_wherever_blocks_are_listed() {
    let mut app = App::new();
    let store = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let holiday = lumenna_host::NewBlock {
        title: "Holiday".to_owned(),
        kind: "break".to_owned(),
        days: Some(2),
        date: Some("today".to_owned()),
        ..Default::default()
    };
    store.add_block(holiday).unwrap();
    app.session.tick();
    let clock = lumenna_app::speech::Spoken(lumenna_app::speech::English { twelve_hour: true });
    let lines = |app: &App| lumenna_app::lines::lines(&app.view(), &clock);
    app.send(Event::Open(Place::Today));
    assert!(lines(&app).day.iter().any(|line| line.text == "All day, Holiday, day 1 of 2, break block"), "{:?}", lines(&app).day);
    app.send(Event::Open(Place::Upcoming));
    let upcoming: Vec<String> = lines(&app).list.into_iter().map(|line| line.text).collect();
    assert!(upcoming.iter().any(|line| line == "All day, Holiday, day 2 of 2, break block"), "{upcoming:?}");
    app.send(Event::Open(Place::Blocks));
    assert_eq!(lines(&app).list[0].text, "Holiday, today, 2 days");
}

#[test]
fn how_syncing_with_a_device_goes_is_shown_as_it_changes_though_no_document_did() {
    let mut app = App::new();
    app.send(Event::Devices(lumenna_app::DevicesEvent::Show));
    app.network();
    // Written by whichever process holds the endpoint, as `lum daemon run` beside an app.
    let holder = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let peer = "ab".repeat(32);
    let changes: [&dyn Fn(); 2] = [
        &|| holder.store().record_peer(&peer, Some("could not reach it")).unwrap(),
        &|| holder.store().record_peer(&peer, None).unwrap(),
    ];
    for change in changes {
        assert!(app.session.tick().is_empty(), "nothing moved");
        change();
        assert!(app.session.tick().contains(&Shell::Render));
        assert!(app.network().iter().any(|(_, request)| matches!(request, NetworkRequest::Status)), "and asks how syncing goes again");
    }
}

/// What was said, in order, and what the shell was handed to open.
fn said_and_opened(left: Vec<Shell>) -> (Vec<String>, Vec<Vec<String>>) {
    let (mut said, mut opened) = (Vec::new(), Vec::new());
    for one in left {
        match one {
            Shell::Announce(text) => said.push(text),
            Shell::Open(opening) => opened.push(opening.addresses),
            _ => {}
        }
    }
    (said, opened)
}

fn title_of(app: &App) -> Vec<String> {
    let lumenna = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    lumenna.list_tasks("").unwrap().rows.into_iter().map(|row| row.title).collect()
}

#[test]
fn a_link_adds_tasks_and_opens_places_with_no_token() {
    let mut app = App::new();
    let (said, opened) = said_and_opened(app.send(Event::Launch("lumenna://add?text=Buy%20milk%20%2F%2F%20oat&x-success=drafts://done".to_owned())));
    assert_eq!(said, ["Buy milk, notes oat"]);
    assert!(opened.is_empty(), "any page could have made it, and would have Lumenna open any app at all: {opened:?}");
    let (said, _) = said_and_opened(app.send(Event::Launch("lumenna://add?text=One%0ATwo".to_owned())));
    assert_eq!(said, ["Added 2 tasks"]);
    assert_eq!(title_of(&app).len(), 3);

    app.send(Event::Launch("lumenna://open/tasks".to_owned()));
    assert_eq!(app.view().place, Some(Place::Tasks));
    app.send(Event::Launch("lumenna://open/new-task?text=Call%20mum%20%23Nope".to_owned()));
    let line = app.view().line.expect("quick add is open on it");
    assert_eq!((line.text.as_str(), line.has_errors), ("Call mum #Nope", true));
    assert_eq!(title_of(&app).len(), 3, "and nothing is added until the person says so");

    for link in ["lumenna://open/nowhere", "lumenna://erase", "web+lumenna:add"] {
        let (said, _) = said_and_opened(app.send(Event::Launch(link.to_owned())));
        assert_eq!(said.len(), 1, "{link}: {said:?}");
    }
}

#[test]
fn what_another_app_shares_opens_quick_add_on_it() {
    use lumenna_records::links::capture_link;
    let mut app = App::new();
    app.send(Event::Launch(capture_link("A page", "a passage", "https://example.com/#top")));
    let line = app.view().line.unwrap();
    assert_eq!(line.text, "A page https://example.com/#top // a passage");
    assert_eq!(line.cursor as usize, line.text.len());
    assert!(!line.has_errors, "{}", line.readback);

    for launch in ["today", "new-task", "project:gone"] {
        let asks = format!("lumenna://open/{launch}?text=x&x-success=shortcuts://run-shortcut&x-error=smb://example.com");
        assert!(said_and_opened(app.send(Event::Launch(asks))).1.is_empty(), "{launch}");
    }

    // A shell opening its quick add finds it so, and nothing from outside takes its place.
    app.send(Event::Typing(Typing::Open));
    app.send(Event::Launch("new-task".to_owned()));
    let (said, _) = said_and_opened(app.send(Event::Launch(capture_link("Another", "", ""))));
    assert_eq!(said, ["Quick add is open already. Add that task or close it, then try again."]);
    assert_eq!(app.view().line.unwrap().text, line.text);
    app.send(Event::Typing(Typing::Close));
    app.send(Event::Typing(Typing::Open));
    assert_eq!(app.view().line.unwrap().text, "");
}

#[test]
fn a_link_runs_a_command_only_with_this_devices_token() {
    let mut app = App::new();
    let run = |token: &str| Event::Launch(format!("lumenna://x-callback-url/run/add_task?text=From%20a%20script&token={token}&x-success=drafts://done&x-error=drafts://oops"));
    let (said, _) = said_and_opened(app.send(run("")));
    assert!(said[0].contains("cannot run commands here"), "{said:?}");

    let lumenna = Lumenna::open(app.profile.to_str().unwrap()).unwrap();
    let token = |lumenna: &Lumenna| lumenna.settings(Some("link-token".to_owned())).map(|list| list.settings[0].value.clone());
    assert!(token(&lumenna).is_err(), "none until it is turned on");
    lumenna.set_setting("links", "on").unwrap();
    let first = token(&lumenna).unwrap();
    let (said, opened) = said_and_opened(app.send(run("guess")));
    assert!(said[0].contains("does not have this device's link token") && opened.is_empty(), "{said:?} {opened:?}");
    assert!(title_of(&app).is_empty());

    let (said, opened) = said_and_opened(app.send(run(&first)));
    assert_eq!(said, ["From a script"]);
    assert!(opened[0][0].starts_with("drafts://done?announcement=From%20a%20script&") && opened[0][0].contains("&task_id="), "{opened:?}");
    let (said, opened) = said_and_opened(app.send(Event::Launch(format!("lumenna://add?text=Another&token={first}&x-success=drafts://done"))));
    assert_eq!((said, opened), (vec!["Another".to_owned()], vec![vec!["drafts://done".to_owned()]]), "answered wherever it is, having the token");
    app.send(Event::Launch("lumenna://add?text=A%20third&token=guess".to_owned()));
    // What asks first is never run by a link.
    let (said, opened) = said_and_opened(app.send(Event::Launch(format!("lumenna://run/erase_everything_deleted?token={first}&x-error=drafts://oops"))));
    assert_eq!(said.len(), 1);
    assert!(opened[0][0].starts_with("drafts://oops?errorCode=1&errorMessage="), "{opened:?}");

    lumenna.set_setting("links", "true").unwrap();
    assert_eq!(token(&lumenna).unwrap(), first, "on already");
    lumenna.set_setting("link-token", "").unwrap();
    assert_ne!(token(&lumenna).unwrap(), first, "a new one");
    assert!(lumenna.set_setting("link-token", "short").is_err());
    app.send(run(&first));
    assert_eq!(title_of(&app).len(), 2, "the old one is out");
    lumenna.set_setting("links", "off").unwrap();
    assert!(token(&lumenna).is_err());
}

#[test]
fn a_copy_is_in_hand_once_made_whatever_it_is_of() {
    let mut app = App::new();
    app.add("Pack for a trip");
    let original = app.id_of("Pack for a trip");
    let shell = app.send(Event::Key("duplicate".to_owned()));
    assert_eq!(said(&shell), ["Duplicated Pack for a trip"]);
    assert_eq!(app.titles(), ["Pack for a trip", "Pack for a trip"]);
    assert_eq!(app.items().iter().position(|item| Some(&item.key) == app.view().focus.as_ref()), Some(1), "right after the original");
    assert_ne!(app.view().focus, Some(original));

    // A block, on its day: the copy that follows it.
    block(&mut app, "Focus", "9am", "tomorrow", Some("every day"));
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(lumenna_app::DayMove::Next));
    let focus = day_keys(&app).into_iter().find(|key| key.starts_with("block:")).unwrap();
    app.send(Event::Focus(focus.clone()));
    let shell = app.send(Event::Letter("k".to_owned()));
    assert_eq!(said(&shell), ["Duplicated block Focus"]);
    let held = app.view().focus.unwrap();
    assert!(held.starts_with("block:") && held != focus, "{held}");

    // A project, from the sidebar: on to the copy, in hand there.
    Lumenna::open(app.profile.to_str().unwrap()).unwrap().add_project("Trip", None).unwrap();
    app.session.tick();
    let key = sidebar_key(&app, "Trip");
    app.send(Event::Hold(lumenna_app::Side::Sidebar, key.clone()));
    app.send(Event::Key("duplicate".to_owned()));
    assert_eq!(app.view().sidebar.iter().filter(|entry| entry.title == "Trip").count(), 2);
    let held = app.view().sidebar_held.focus.unwrap();
    assert_ne!(held, key);
    assert!(app.view().sidebar.iter().any(|entry| entry.key == held && entry.title == "Trip"));
}

// MARK: - Templates

fn text(text: &str) -> Event {
    Event::Answer(Answer::Text { text: text.to_owned() })
}

/// Picks the choice called `title` of the pick open.
fn pick(app: &mut App, title: &str) -> Vec<String> {
    let choices = app.view().asking.expect("a pick is open").choices.expect("it offers choices").choices;
    let id = choices.iter().find(|c| c.title == title).unwrap_or_else(|| panic!("{title} among {choices:?}")).id.clone();
    said(&app.send(Event::Answer(Answer::Picked { id, length: None }))).into_iter().map(ToOwned::to_owned).collect()
}

fn screen_action_shown(app: &App, id: &str) -> bool {
    app.view().screen_actions.iter().any(|action| action.id == id)
}

#[test]
fn a_task_saved_as_a_template_is_made_again_on_the_day_asked() {
    let mut app = App::new();
    app.send(Event::Open(Place::Tasks));
    app.add("Pack for a trip tomorrow");
    assert!(!screen_action_shown(&app, "new-from-template"), "none to make one from yet");
    let shell = app.send(Event::Key("new-from-template".to_owned()));
    assert_eq!(said(&shell), ["There are no templates yet. Any task, project or block can be saved as one."]);
    assert!(app.view().asking.is_none(), "nothing to pick, so nothing asked");

    app.send(Event::Key("save-as-template".to_owned()));
    let asking = app.view().asking.unwrap();
    let Question::Text { initial, .. } = &asking.question else { panic!("{asking:?}") };
    assert_eq!(initial, "Pack for a trip");
    assert_eq!(said(&app.send(text("Trip"))), ["Saved Pack for a trip as the template Trip"]);
    assert!(app.view().asking.is_none());
    assert!(screen_action_shown(&app, "new-from-template"));

    app.send(Event::Key("new-from-template".to_owned()));
    let choices = app.view().asking.unwrap().choices.unwrap().choices;
    let offered: Vec<(&str, Option<&str>)> = choices.iter().map(|c| (c.title.as_str(), c.detail.as_deref())).collect();
    assert_eq!(offered, [("Trip", Some("task")), ("Rename or Delete a Template", None)]);
    pick(&mut app, "Trip");
    let asking = app.view().asking.unwrap();
    let Question::Text { title, initial, .. } = &asking.question else { panic!("{asking:?}") };
    assert_eq!((title.as_str(), initial.as_str()), ("When does Trip begin?", "today"));
    assert_eq!(asking.day, Some(jiff::ZonedDateTime::now().date().to_string()), "a day, so a platform's picker can fill it");
    assert!(asking.lengths.is_empty(), "no length is asked");
    app.send(text("the twelfth of never"));
    assert!(app.view().asking.unwrap().refusal.is_some(), "a day it cannot read stays asked");
    let shell = app.send(text("in 3 days"));
    let made = said(&shell);
    assert!(made[0].starts_with("Added Pack for a trip from the template Trip, starting "), "{made:?}");
    let view = app.view();
    assert!(view.asking.is_none());
    let rows = view.list.unwrap().items;
    assert_eq!(rows.len(), 2);
    let held = rows.iter().find(|item| Some(&item.key) == view.focus.as_ref()).unwrap();
    assert_ne!(held.row.due.as_deref(), Some("due tomorrow"), "what was made is in hand");
}

#[test]
fn a_template_of_a_name_in_use_is_replaced_only_after_asking() {
    let mut app = App::new();
    app.send(Event::Open(Place::Tasks));
    for title in ["First", "Second"] {
        app.add(title);
        app.send(Event::Key("save-as-template".to_owned()));
        app.send(text("Thing"));
    }
    let asking = app.view().asking.expect("the second asks before it replaces the first");
    let Question::Confirm { title, yes, .. } = &asking.question else { panic!("{asking:?}") };
    assert_eq!((title.as_str(), yes.as_str()), ("Replace the template Thing?", "Replace"));
    assert_eq!(said(&app.send(Event::Answer(Answer::Yes))), ["Replaced the template Thing with Second"]);
    app.send(Event::Key("new-from-template".to_owned()));
    assert_eq!(app.view().asking.unwrap().choices.unwrap().choices.len(), 2, "one template, and managing them");
    let made = pick(&mut app, "Thing");
    assert_eq!(made, ["Added Second from the template Thing"], "no day in it, so none asked");
}

#[test]
fn templates_are_renamed_and_deleted_from_the_picks_last_choice() {
    let mut app = App::new();
    app.send(Event::Open(Place::Tasks));
    app.add("Water plants");
    app.send(Event::Key("save-as-template".to_owned()));
    app.send(text("Plants"));
    for (action, answer, after) in [("Rename", text("Garden"), "Renamed the template Plants to Garden"), ("Delete", Event::Answer(Answer::Yes), "Deleted the template Garden")] {
        app.send(Event::Key("new-from-template".to_owned()));
        pick(&mut app, "Rename or Delete a Template");
        let only = app.view().asking.unwrap().choices.unwrap().choices[0].title.clone();
        pick(&mut app, &only);
        let Question::Choose { answers, .. } = app.view().asking.unwrap().question else { panic!("which of the two") };
        let id = answers.iter().find(|a| a.title == action).unwrap().id.clone();
        app.send(Event::Answer(Answer::Picked { id, length: None }));
        assert_eq!(said(&app.send(answer)), [after]);
    }
    assert!(!screen_action_shown(&app, "new-from-template"));
}

#[test]
fn a_screen_offers_the_templates_that_belong_on_it_and_what_they_make_goes_there() {
    let mut app = App::new();
    block(&mut app, "Class", "09:00", "tomorrow", None);
    app.send(Event::Day(lumenna_app::DayMove::Next));
    let class = app.view().day.unwrap().items.iter().find(|i| i.block.as_ref().is_some_and(|b| b.title == "Class")).map(|i| i.key.clone());
    app.send(Event::Focus(class.unwrap()));
    app.send(Event::Key("save-as-template".to_owned()));
    app.send(text("A class"));
    app.send(Event::Open(Place::Tasks));
    app.add("Read a paper");
    app.send(Event::Key("save-as-template".to_owned()));
    app.send(text("A paper"));

    let offered = |app: &mut App| {
        app.send(Event::Key("new-from-template".to_owned()));
        let titles: Vec<String> = app.view().asking.unwrap().choices.unwrap().choices.into_iter().map(|c| c.title).collect();
        app.send(Event::Cancel);
        titles
    };
    assert_eq!(offered(&mut app), ["A paper", "Rename or Delete a Template"]);
    app.send(Event::Key("go-today".to_owned()));
    assert_eq!(offered(&mut app), ["A class", "Rename or Delete a Template"]);
    app.send(Event::Home);
    assert_eq!(offered(&mut app), ["A class", "A paper", "Rename or Delete a Template"]);

    // On another day shown, that day is filled in, and the block made is in hand there.
    let far = jiff::ZonedDateTime::now().date().checked_add(jiff::Span::new().days(20)).unwrap().to_string();
    app.send(Event::Key("go-to-day".to_owned()));
    app.send(text(&far));
    app.send(Event::Key("new-from-template".to_owned()));
    pick(&mut app, "A class");
    let Question::Text { initial, .. } = app.view().asking.unwrap().question else { panic!("its day") };
    assert_eq!(initial, far);
    app.send(text(&far));
    let view = app.view();
    let held = view.day.unwrap().items.into_iter().find(|item| Some(&item.key) == view.focus.as_ref()).expect("a row in hand");
    assert_eq!(held.block.expect("a block").title, "Class");
}

#[test]
fn a_project_from_a_template_is_gone_on_to_inside_the_one_shown() {
    let mut app = App::new();
    app.send(Event::Capitals(lumenna_app::Capitals::Sentence));
    for name in ["Client", "Clients"] {
        app.send(Event::Key("new-project".to_owned()));
        app.send(text(name));
    }
    let client = sidebar_key(&app, "Client");
    app.send(Event::Hold(lumenna_app::Side::Sidebar, client));
    app.send(Event::Key("save-as-template".to_owned()));
    app.send(text("New client"));
    let clients = app.view().sidebar.into_iter().find(|entry| entry.title == "Clients").unwrap();
    let lumenna_records::places::SidebarKind::Place(place) = clients.kind else { panic!("a place") };
    app.send(Event::Open(place));
    app.send(Event::Key("new-from-template".to_owned()));
    let last = app.view().asking.unwrap().choices.unwrap().choices.pop().unwrap();
    assert_eq!(last.title, "Rename or delete a template", "in the shell's capitals");
    pick(&mut app, "New client");
    let view = app.view();
    assert_eq!(view.title, "Client");
    let depths: Vec<(String, u32)> = view.sidebar.into_iter().filter(|e| e.title.starts_with("Client")).map(|e| (e.title, e.depth)).collect();
    assert_eq!(depths, [("Client".to_owned(), 1), ("Clients".to_owned(), 1), ("Client".to_owned(), 2)]);
}

/// What the windows `shell` is asked to open show.
fn windows(shell: &[Shell]) -> Vec<String> {
    shell.iter().filter_map(|s| if let Shell::Window(shows) = s { Some(shows.clone()) } else { None }).collect()
}

/// Lets `app` open windows, as the Mac, Windows and GTK do.
fn with_windows(app: &mut App) {
    app.send(Event::Abilities(lumenna_app::Abilities { windows: true, ..Default::default() }));
}

#[test]
fn a_new_window_keeps_the_row_in_hand_its_details_and_the_filter() {
    let mut app = App::new();
    with_windows(&mut app);
    for title in ["Essay p1", "Laundry", "Sweep p1"] {
        app.add(title);
    }
    app.send(Event::Filter("p1".to_owned()));
    let sweep = app.id_of("Sweep");
    app.send(Event::Focus(sweep.clone()));
    let asked = app.send(Event::Key("new-window".to_owned()));
    let [shows] = windows(&asked).try_into().expect("one window");
    let opened = app.send_on(1, Event::Window(shows));
    assert!(said(&opened).is_empty(), "a window says its own name");
    let view = app.view_on(1);
    assert_eq!(view.focus, Some(sweep));
    assert_eq!(view.details.unwrap().task.title, "Sweep");
    assert_eq!(view.list.unwrap().items.len(), 2, "filtered as the first is");
    // Each goes its own way from there.
    app.send_on(1, Event::Open(Place::Upcoming));
    assert_eq!(app.view().place, Some(Place::Tasks));
}

#[test]
fn a_new_window_on_a_day_shows_that_day_with_the_block_in_hand() {
    let mut app = App::new();
    with_windows(&mut app);
    let tomorrow = jiff::ZonedDateTime::now().date().tomorrow().unwrap().to_string();
    block(&mut app, "Deep work", "09:00", &tomorrow, None);
    app.send(Event::Open(Place::Today));
    app.send(Event::Day(DayMove::Next));
    let deep = app.view().day.unwrap().items.iter().find(|item| item.block.is_some()).unwrap().key.clone();
    app.send(Event::Focus(deep.clone()));
    let [shows] = windows(&app.send(Event::Key("new-window".to_owned()))).try_into().expect("one window");
    app.send_on(1, Event::Window(shows));
    let view = app.view_on(1);
    assert_eq!(view.day.unwrap().date, tomorrow);
    assert_eq!(view.focus, Some(deep));
}

#[test]
fn a_day_a_week_and_a_project_listed_open_in_windows_of_their_own() {
    let mut app = App::over(|lumenna| {
        lumenna.add_project("Work", None).unwrap();
    });
    with_windows(&mut app);
    app.add("Essay #Work friday");
    // A week of the quarter, from Weeks and Months: that week.
    app.send(Event::Key("show-quarter".to_owned()));
    let week = app.items().last().unwrap().key.clone();
    let open = |app: &mut App, screen: ScreenId, key: &str| {
        let list = app.view().list.unwrap();
        let item = list.items.iter().find(|item| item.key == key).unwrap();
        let offered = item.actions.iter().map(|at| list.offered[*at as usize].clone()).find(|o| o.kind == ActionKind::OpenWindow).expect("offered");
        assert_eq!(offered.title, "Open in New Window");
        let asked = app.send(Event::ActOn(ActingOn::Row(key.to_owned()), offered));
        let [shows] = windows(&asked).try_into().expect("one window");
        app.send_on(screen, Event::Window(shows));
        app.view_on(screen)
    };
    let place = app.view().place;
    let shown = open(&mut app, 1, &week);
    assert_eq!(app.view().place, place, "this window stays");
    assert_eq!(shown.place, Some(Place::Weeks));
    let first = week.strip_prefix("week:").unwrap();
    assert!(shown.list.unwrap().items.iter().any(|item| item.key == first), "the week's own days");
    // A day of it.
    app.send(Event::Key("show-week".to_owned()));
    let day = app.items().into_iter().map(|item| item.key).find(|key| *key != jiff::ZonedDateTime::now().date().to_string()).unwrap();
    assert_eq!(open(&mut app, 2, &day).day.unwrap().date, day);
    // A project that Looking Ahead lists.
    app.send(Event::Open(Place::Ahead));
    let work = app.items().into_iter().find(|item| item.row.role == "project" && item.row.title == "Work");
    let Some(work) = work else { panic!("Work is among the projects: {:?}", app.titles()) };
    assert_eq!(open(&mut app, 3, &work.key).title, "Work");
}

#[test]
fn a_place_of_the_sidebar_opens_in_a_window_only_where_the_shell_has_windows() {
    let mut app = App::over(|lumenna| {
        lumenna.add_project("Work", None).unwrap();
    });
    let offers = |app: &App| {
        let sidebar = app.view().sidebar;
        sidebar.into_iter().filter(|entry| entry.offered.iter().any(|o| o.kind == ActionKind::OpenWindow)).map(|entry| entry.title).collect::<Vec<_>>()
    };
    assert!(offers(&app).is_empty());
    assert!(windows(&app.send(Event::Key("new-window".to_owned()))).is_empty());
    with_windows(&mut app);
    let titles = offers(&app);
    assert!(titles.contains(&"Today".to_owned()) && titles.contains(&"Work".to_owned()), "{titles:?}");
    assert!(!titles.contains(&"Projects".to_owned()), "a heading is no place");
    let entry = app.view().sidebar.into_iter().find(|entry| entry.title == "Work").unwrap();
    let offered = entry.offered.iter().find(|o| o.kind == ActionKind::OpenWindow).unwrap().clone();
    let asked = app.send(Event::ActOn(ActingOn::Held(lumenna_app::Side::Sidebar, entry.key), offered));
    let [shows] = windows(&asked).try_into().expect("one window");
    app.send_on(1, Event::Window(shows));
    assert_eq!(app.view_on(1).title, "Work");
}

#[test]
fn a_window_kept_on_a_place_gone_since_opens_on_today() {
    let mut app = App::new();
    with_windows(&mut app);
    let gone = lumenna_core::id::ProjectId::new();
    app.send_on(1, Event::Window(format!("project:{gone}\nrow x")));
    assert_eq!(app.view_on(1).place, Some(Place::Today));
}
