//! Everything the screens hold, and how the rows of whatever is shown are found again.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use crux_core::Command;
use crux_core::render::render;
use jiff::civil::Date;
use lumenna_records::{Action, ActionKind};
use lumenna_records::places::Place;

use crate::asking::Open;
use crate::held::Spot;
use crate::host::{Arrival, For, Writing};
use crate::{Announce, DayView, Effect, Event, Item, blockform, day, details, due, list, network, proposal, settings, typing, view, windows};

/// A screen's identifier: the window, buffer or tab showing it. Screen 0 is every shell's first.
pub type ScreenId = u32;

/// Everything the app holds: its screens, each over what the device holds alike.
#[derive(Debug)]
pub struct Model {
    /// The screens open, by identifier; screen 0 from the start.
    pub screens: BTreeMap<ScreenId, Screen>,
}

impl Default for Model {
    fn default() -> Self {
        Self { screens: BTreeMap::from([(0, Screen::default())]) }
    }
}

impl Model {
    /// Screen `id`, opened if it is not open yet, over what the device holds as another screen
    /// has it.
    pub(crate) fn screen(&mut self, id: ScreenId) -> &mut Screen {
        if !self.screens.contains_key(&id) {
            let mut screen = Screen::default();
            if let Some(other) = self.screens.values().next() {
                screen.share(other);
            }
            self.screens.insert(id, screen);
        }
        self.screens.get_mut(&id).expect("just opened")
    }

    /// Closes screen `id`, and gives it as it was. The first is the app's own and is always there: it begins
    /// again where it was, with nothing open on it, its counts going on, since a shell compares them.
    pub(crate) fn close(&mut self, id: ScreenId) -> Option<Screen> {
        let was = self.screens.remove(&id)?;
        if id == 0 {
            let mut screen = Screen {
                place: was.place.clone(),
                background_asked: was.background_asked,
                watching: was.watching,
                writes: was.writes,
                questions: was.questions,
                landing: was.landing,
                went: was.went,
                refusals: was.refusals,
                closings: was.closings + 1,
                ..Screen::default()
            };
            screen.share(&was);
            screen.settle();
            self.screens.insert(id, screen);
        }
        Some(was)
    }

    /// What the device holds alike, as screen `id` left it, given to every other screen, each
    /// keeping its rows in hand where they belong in the store as it now is: a task deleted on
    /// one screen is not left in hand on another.
    pub(crate) fn share(&mut self, id: ScreenId) {
        let Some(from) = self.screens.remove(&id) else { return };
        for screen in self.screens.values_mut() {
            let moved = screen.store != from.store;
            screen.share(&from);
            if moved {
                screen.settle();
                screen.settle_sides(false, None);
            }
        }
        self.screens.insert(id, from);
    }
}

/// Everything one screen holds: where the person is on it, and, alike on every screen, what
/// the device holds (`Screen::share`).
#[derive(Debug, Default)]
pub struct Screen {
    /// The store as last sent, once it has been. The device's.
    pub store: Option<Arrival>,
    /// Where the person is.
    pub place: Option<Place>,
    /// The row in hand, by identifier.
    pub focus: Option<String>,
    /// Where it was in the rows shown, for whatever takes its place if it goes.
    pub spot: Spot,
    /// Rows folded away, by identifier.
    pub folded: BTreeSet<String>,
    /// The question open, if any.
    pub open: Option<Open>,
    /// The filter typed above the list, while the person stays in this place.
    pub filter: Option<String>,
    /// The last filter typed that read, whose rows stay shown while one being typed does not.
    pub read: Option<String>,
    /// The write the quick-add line open went out as, while the line is as it was sent: its
    /// answer closes that line, and never one opened or typed since.
    pub adding: Option<u64>,
    /// How many writes this screen has sent: each is numbered, so its answer goes only to what
    /// waits on it.
    pub writes: u64,
    /// The writes sent and not yet answered, each with what it is for.
    pub under_way: Vec<Writing>,
    /// Why the last quick-add line was refused: the line stays, to be put right.
    pub add_refused: Option<String>,
    /// What each place left held, put back when it opens again (`Screen::go`).
    pub left: HashMap<Place, Left>,
    /// The day shown, when it is not today; today follows the clock.
    pub day: Option<Date>,
    /// Which week, month, quarter or year Weeks and Months shows.
    pub weeks: crate::weeks::Weeks,
    /// Whether today has been shown yet: the first time, it opens on now.
    pub day_opened: bool,
    /// The details of the task in hand.
    pub details: details::Details,
    /// The quick-add line, while quick add is open.
    pub line: Option<typing::Line>,
    /// The block form, while it is open.
    pub block_form: Option<blockform::Form>,
    /// A proposal's screen, while it is open.
    pub proposal: Option<proposal::Sheet>,
    /// The clock the shell says times in.
    pub style: Option<lumenna_records::proposals::TimeStyle>,
    /// Whether that clock is the platform's, so that this device's own `clock` setting is not
    /// offered: not once a shell follows the setting (`Event::ClockSetting`).
    pub own_clock: bool,
    /// How the shell writes its buttons, headings and questions.
    pub capitals: crate::capitals::Capitals,
    /// Whether the shell's list shows each task's checkbox.
    pub checkboxes: bool,
    /// What the shell is called in pairing's sentences, and whether it finds devices nearby.
    pub pairing_as: Option<(String, bool)>,
    /// What the shell keeps running in the background and whether it is on, where it offers it.
    pub background: Option<(lumenna_records::background::BackgroundKind, bool)>,
    /// What this screen asked the shell to turn background running to, until it answers.
    pub background_asked: Option<(lumenna_records::background::BackgroundKind, bool)>,
    /// Whether the proposal's screen last closed had made anything.
    pub proposal_made: bool,
    /// The task or block whose reminders are listed, while the list is open.
    pub reminders: Option<String>,
    /// Settings, while open.
    pub settings: Option<settings::Settings>,
    /// The Devices page, while shown.
    pub devices: Option<network::Devices>,
    /// A pairing, while its screen is open.
    pub pairing: Option<network::Pairing>,
    /// Whether this device keeps in sync now.
    pub syncing: bool,
    /// Whether keeping in sync has been asked for.
    pub sync_asked: bool,
    /// Whether keeping in sync failed to start: asked again once the person shows the devices or
    /// pairs one.
    pub sync_failed: bool,
    /// Reminders due, not yet dealt with.
    pub due: Vec<due::Due>,
    /// The moment proposals are made against, when the shell pins it (`Event::PlanFrom`).
    pub plan_from: Option<String>,
    /// Whether a look for reminders due is with the host now.
    pub looking: bool,
    /// The looks asked for meanwhile, as one: the earliest `since`, and the latest moment.
    pub look_next: Option<(String, Option<String>)>,
    /// The overrun warning whose Replan from Now is open: dismissed by the change that replans
    /// something, so that one undo takes both back.
    pub replanning: Vec<lumenna_records::reminders::ReminderFiring>,
    /// Counted: each time the app moves focus itself, which is when a shell moves it.
    pub landing: u32,
    /// Counted: each time a command of the person's went to a place or a day (`ViewModel::went`).
    pub went: u32,
    /// Counted: each time something the person sent was refused where it was asked
    /// (`ViewModel::refusals`).
    pub refusals: u32,
    /// How many times the person has moved the row in hand themselves (`Event::Focus`).
    pub moves: u64,
    /// How many times they had moved it when they last did something: a write answered after
    /// a later move leaves the row in hand where they moved it.
    pub acted_at: u64,
    /// Sidebar rows folded away, by their key: a heading, or a project with projects inside.
    pub sidebar_folded: BTreeSet<String>,
    /// The sidebar's row in hand.
    pub sidebar_held: crate::held::Held,
    /// The open reminder list's row in hand.
    pub reminders_held: crate::held::Held,
    /// The devices list's row in hand.
    pub devices_held: crate::held::Held,
    /// The reminders due's row in hand.
    pub due_held: crate::held::Held,
    /// How many questions this screen has asked: each is numbered as it is shown.
    pub questions: u32,
    /// The side list the person last moved in, until they move in the main list or open a
    /// place: a change it makes lands there, not in the main list.
    pub acting: Option<crate::held::Side>,
    /// Whether this screen watches the store already: Start is taken once.
    pub watching: bool,
    /// How many times the first screen has been closed: what it asked for before then is not for whoever
    /// has it now (`Event::Back`).
    pub closings: u64,
    /// What the shell can do that settings depend on (`Event::Abilities`). The device's.
    pub abilities: crate::settings::Abilities,
    /// Whether Home is shown (`Event::Home`), over the place left: until a place is opened.
    pub home: bool,
    /// What this screen read last from the store it holds: the listing and the day's plan.
    pub(crate) worked: Worked,
}

/// What a store was read for: the store itself (held, so no other store is ever taken for it),
/// the place, and the query or the day.
#[derive(Debug)]
pub(crate) struct Read {
    store: Arrival,
    place: Place,
    query: String,
}

impl Read {
    fn is(&self, store: &Arrival, place: &Place, query: &str) -> bool {
        &self.store == store && &self.place == place && self.query == query
    }
}

/// What a screen read last, kept until the store, the place or the query moves.
#[derive(Debug, Default)]
pub(crate) struct Worked {
    listing: Mutex<Option<ListingRead>>,
    plan: Mutex<Option<(Read, Arc<lumenna_records::types::Plan>)>>,
    drawing: Mutex<Option<(Read, lumenna_records::drawing::Drawing)>>,
    /// The forecast, of the store and the hour it was worked out at.
    forecast: Mutex<Option<(Arrival, Arc<lumenna_core::forecast::Forecast>)>>,
}

type ListingRead = (Read, Result<Arc<lumenna_records::Rows>, lumenna_records::LumennaError>);


/// The rows a place shows, as its keys and their actions.
pub(crate) struct Rows {
    /// The rows shown, folded ones left out: their keys and actions.
    pub(crate) shown: Vec<(String, Vec<Action>)>,
}


impl Screen {
    /// Takes what the device holds alike on every screen as `from` has it: the store, the
    /// shell's clock and capitals, what it keeps running in the background, the moment proposals
    /// are made against, reminders due and the look for them, and syncing.
    fn share(&mut self, from: &Screen) {
        if self.store != from.store
            && let Some(store) = &from.store
        {
            self.take(store.clone());
        }
        self.style = from.style;
        self.own_clock = from.own_clock;
        self.capitals = from.capitals;
        self.checkboxes = from.checkboxes;
        self.pairing_as.clone_from(&from.pairing_as);
        self.background = from.background;
        self.abilities = from.abilities;
        self.plan_from.clone_from(&from.plan_from);
        self.due.clone_from(&from.due);
        self.looking = from.looking;
        self.look_next.clone_from(&from.look_next);
        self.syncing = from.syncing;
        self.sync_asked = from.sync_asked;
        self.sync_failed = from.sync_failed;
        // What the host listed last, where both have it open: what one changes there, the other shows.
        if let (Some(mine), Some(theirs)) = (&mut self.settings, &from.settings)
            && theirs.list.is_some()
        {
            mine.list.clone_from(&theirs.list);
            mine.accounts.clone_from(&theirs.accounts);
            mine.hooks.clone_from(&theirs.hooks);
        }
        if let (Some(mine), Some(theirs)) = (&mut self.devices, &from.devices)
            && theirs.list.is_some()
        {
            mine.clone_from(theirs);
        }
    }

    /// Pairing's words, as this shell is called in them.
    pub(crate) fn pairing_words(&self) -> lumenna_records::PairingWords {
        let (called, nearby) = self.pairing_as.clone().unwrap_or_else(|| ("this device".to_owned(), true));
        lumenna_records::pairing_words(called, nearby)
    }

    /// Whether a write `wanted` takes is on its way.
    pub(crate) fn sending(&self, wanted: impl Fn(&For) -> bool) -> bool {
        self.under_way.iter().any(|writing| wanted(&writing.what))
    }

    /// The write `number` answered: under way no more, and what it was for.
    pub(crate) fn answered(&mut self, number: u64) -> For {
        self.under_way.iter().position(|writing| writing.number == number).map_or(For::Nothing, |at| self.under_way.remove(at).what)
    }

    pub(crate) fn place(&self) -> Place {
        self.place.clone().unwrap_or(Place::Tasks)
    }

    /// The query typed: the filter, or the place's own.
    pub(crate) fn query(&self) -> String {
        self.filter.clone().unwrap_or_else(|| self.place().query())
    }

    /// The query whose rows are shown: the last that read.
    pub(crate) fn shown_query(&self) -> String {
        self.read.clone().unwrap_or_else(|| self.place().query())
    }

    /// The day shown on Today, at the moment the store was read.
    pub(crate) fn day_shown(&self) -> Option<Date> {
        let store = self.store.as_ref()?;
        Some(self.day.unwrap_or_else(|| store.now.date()))
    }

    /// The rows of the list shown, the task list's or a task place's.
    pub(crate) fn items(&self) -> Option<Vec<Item>> {
        let rows = self.listing()?.ok()?;
        Some(self.items_of(&rows))
    }

    /// `rows` as this screen shows them: folded as they are here, each that opens a place or a day offering
    /// it in a window of its own too, where the shell can open one.
    pub(crate) fn items_of(&self, rows: &lumenna_records::Rows) -> Vec<Item> {
        let mut items = list::items(rows, &self.folded);
        if self.abilities.windows {
            items.iter_mut().for_each(|item| windows::offer(&mut item.row.actions));
        }
        items
    }

    /// The sidebar as it is folded here, its places opening in windows of their own where the shell can open
    /// one. Empty until the store has come.
    pub(crate) fn sidebar(&self) -> Vec<lumenna_records::places::SidebarEntry> {
        let Some(store) = &self.store else { return Vec::new() };
        let mut entries = lumenna_records::places::sidebar(&store.snapshot, &store.now);
        if self.abilities.windows {
            windows::offer_places(&mut entries);
        }
        view::folded_sidebar(entries, &self.sidebar_folded)
    }

    /// When each task would be done, worked out once for each change to the store and each hour of the day: it
    /// plans every day of half a year, so never as each minute passes.
    fn forecast(&self) -> Option<Arc<lumenna_core::forecast::Forecast>> {
        let store = self.store.as_ref()?;
        let hour = |now: &jiff::ZonedDateTime| (now.date(), now.hour(), now.time_zone().clone());
        let mut cached = self.worked.forecast.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((read, forecast)) = cached.as_ref()
            && Arc::ptr_eq(&read.snapshot, &store.snapshot)
            && hour(&read.now) == hour(&store.now)
        {
            return Some(Arc::clone(forecast));
        }
        let forecast = Arc::new(lumenna_records::ahead::forecast(&store.snapshot, &store.now));
        *cached = Some((store.clone(), Arc::clone(&forecast)));
        Some(forecast)
    }

    /// The rows the place shown lists under the query shown, worked out once for each store
    /// that arrives: a turn asks for them several times, and a list of thousands of tasks costs
    /// a small device (the BTSpeak's) dearly each time. `None` for the day.
    pub(crate) fn listing(&self) -> Option<Result<Arc<lumenna_records::Rows>, lumenna_records::LumennaError>> {
        let store = self.store.as_ref()?;
        let place = self.place();
        let weeks = (self.period(), self.period_day()?);
        let query = if place == Place::Weeks { format!("{:?} {}", weeks.0, weeks.1) } else { self.shown_query() };
        let mut cached = self.worked.listing.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((read, rows)) = cached.as_ref()
            && read.is(store, &place, &query)
        {
            return Some(rows.clone());
        }
        let rows = match place {
            Place::Ahead => lumenna_records::ahead::ahead(&store.snapshot, &store.now, &*self.forecast()?),
            _ => view::listing(&store.snapshot, &place, &query, weeks, &store.now)?,
        }
        .map(Arc::new);
        *cached = Some((Read { store: store.clone(), place, query }, rows.clone()));
        Some(rows)
    }

    /// The plan of the day shown, worked out once for each store that arrives.
    fn plan(&self) -> Option<Arc<lumenna_records::types::Plan>> {
        let store = self.store.as_ref()?;
        let date = self.day_shown()?.to_string();
        let mut cached = self.worked.plan.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((read, plan)) = cached.as_ref()
            && read.is(store, &Place::Today, &date)
        {
            return Some(Arc::clone(plan));
        }
        let plan = Arc::new(lumenna_records::plan::plan(&store.snapshot, self.day_shown()?, &store.now).ok()?);
        *cached = Some((Read { store: store.clone(), place: Place::Today, query: date }, Arc::clone(&plan)));
        Some(plan)
    }

    /// What is shown, drawn, for a shell that draws it: worked out once for each store that arrives,
    /// the row in hand marked as it is now.
    pub(crate) fn drawing(&self) -> Option<lumenna_records::drawing::Drawing> {
        use lumenna_records::drawing;
        let store = self.store.as_ref()?;
        let snapshot = &store.snapshot;
        let drawn = self.abilities.draws && snapshot.settings.drawing != lumenna_core::model::Drawn::Never;
        if self.home || !(drawn || crate::DRAWN.get()) {
            return None;
        }
        let place = self.place();
        let style = self.style.unwrap_or(crate::proposal::default_style());
        let query = match place {
            Place::Today => format!("{} {style:?}", self.day_shown()?),
            Place::Weeks => format!("{:?} {} {style:?}", self.period(), self.period_day()?),
            _ => return None,
        };
        let mut cached = self.worked.drawing.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = cached.as_ref().filter(|(read, _)| read.is(store, &place, &query)).map(|(_, drawing)| drawing.clone());
        let mut drawing = match kept {
            Some(drawing) => drawing,
            None => {
                let drawing = match place {
                    Place::Today => drawing::day(snapshot, &*self.plan()?, &store.now, style),
                    _ => drawing::period(snapshot, self.period(), self.period_day()?, &*self.listing()?.ok()?, &store.now, style),
                };
                *cached = Some((Read { store: store.clone(), place, query }, drawing.clone()));
                drawing
            }
        };
        drop(cached);
        if let Some(focus) = &self.focus {
            // A sitting in hand is marked by its block.
            let sitting = focus.starts_with("sitting:").then(|| self.day_view()).flatten();
            let block = sitting.and_then(|day| Some(format!("block:{}", day.items.into_iter().find(|item| item.key == *focus)?.block?.id)));
            drawing.hold(block.as_ref().unwrap_or(focus));
        }
        Some(drawing)
    }

    /// The day shown, as rows.
    pub(crate) fn day_view(&self) -> Option<DayView> {
        let store = self.store.as_ref()?;
        let date = self.day_shown()?;
        let plan = self.plan()?;
        Some(day::day(&plan, date == store.now.date(), &self.folded))
    }

    /// Today, as rows, whatever day is shown: what today offers from any place.
    pub(crate) fn today_view(&self) -> Option<DayView> {
        if self.day.is_none() {
            return self.day_view();
        }
        let store = self.store.as_ref()?;
        let plan = lumenna_records::plan::plan(&store.snapshot, store.now.date(), &store.now).ok()?;
        Some(day::day(&plan, true, &self.folded))
    }

    /// The rows of whatever the place shows.
    pub(crate) fn rows(&self) -> Option<Rows> {
        let shown = if self.place() == Place::Today {
            self.day_view()?.items.into_iter().filter(|i| !i.hidden).map(|i| (i.key, i.actions)).collect()
        } else {
            self.items()?.into_iter().filter(|i| !i.hidden).map(|i| (i.key, i.row.actions)).collect()
        };
        Some(Rows { shown })
    }

    /// Keeps the row in hand where the person left it, after the list changed under it: the same
    /// row, else whatever now holds its place ([`Spot`]).
    pub(crate) fn settle(&mut self) {
        let Some(rows) = self.rows() else { return };
        let keys: Vec<String> = rows.shown.into_iter().map(|(key, _)| key).collect();
        let find = |wanted: &str| keys.iter().position(|key| key == wanted);
        // One of several rows of a record, the first of them gone: the record's own is there still.
        let same = self.focus.as_ref().and_then(|focus| find(focus).or_else(|| find(list::record_of(focus))));
        let at = same.or_else(|| self.spot.now_at(&keys));
        self.focus = at.map(|at| keys[at].clone());
        if let Some(at) = at {
            self.spot = Spot::of(&keys, at);
        }
    }

    /// Takes the store as it now is. The place shown, and each left to be gone back to, is its
    /// record's, whatever that is called now ([`Place::found`]): renamed here or on another
    /// device, or put back by Undo, its row in hand and its filter stay; one deleted leaves the
    /// tasks.
    pub(crate) fn take(&mut self, store: Arrival) {
        let new = Arc::clone(&store.snapshot);
        let first = self.store.is_none();
        if self.store.replace(store).is_some_and(|old| Arc::ptr_eq(&old.snapshot, &new)) {
            return;
        }
        self.left = std::mem::take(&mut self.left).into_iter().filter_map(|(place, left)| Some((place.found(&new).ok()?, left))).collect();
        self.read_filter();
        let Some(shown) = self.place.clone() else { return };
        match shown.found(&new) {
            Ok(place) => self.place = Some(place),
            Err(_) => {
                self.follow(Place::Tasks);
                self.left.remove(&shown);
            }
        }
        // A place opened before there was anything to open it on.
        if first {
            self.open_on_now();
        }
    }

    /// Shows the rows of the filter typed, if it reads; else those of the last that did stay. One
    /// typed before the store has arrived is read as it does.
    pub(crate) fn read_filter(&mut self) {
        let reads = |store: &Arrival| lumenna_records::resolve::list_query(&store.snapshot, &self.query()).is_ok();
        if self.read != self.filter && self.store.as_ref().is_some_and(reads) {
            self.read = self.filter.clone();
        }
    }

    /// Goes to `place` as what was done to it leads there, the person staying where they act: in
    /// the sidebar, or on Home, which stays shown over it.
    pub(crate) fn follow(&mut self, place: Place) {
        let (home, acting) = (self.home, self.acting);
        self.go(place);
        self.home = home;
        self.acting = acting;
    }

    /// Leaves the place shown for another, or for a day: its row in hand and its filter kept for
    /// when it opens again, Home closed, the details following the row in hand again, and the
    /// next key the main list's, whatever side list was acted from.
    fn leave(&mut self) {
        if let Some(from) = self.place.clone() {
            let left = Left { focus: self.focus.take(), spot: self.spot.clone(), filter: self.filter.take(), read: self.read.take() };
            self.left.insert(from, left);
        }
        self.home = false;
        self.details.shown = None;
        self.acting = None;
    }

    /// Goes to `place`. One left before opens again as it was left, its row in hand and its
    /// filter put back, so going to Today and back to a project returns to the same task;
    /// otherwise its rows from the top. Today opens on now the first time, after that on the row
    /// it was left on, or its summary, as any day, and always on today. Going to the place
    /// shown keeps its row in hand and its filter.
    pub(crate) fn go(&mut self, place: Place) {
        self.leave();
        let kept = self.left.remove(&place).unwrap_or_default();
        self.place = Some(place);
        self.filter = kept.filter;
        self.read = kept.read;
        self.read_filter();
        self.focus = kept.focus;
        self.spot = kept.spot;
        self.day = None;
        self.open_on_now();
        self.settle();
    }

    /// Puts in hand what a place opens on where that is a matter of when: now, the first time Today
    /// is shown, and today in Weeks and Months. Nothing before the store has arrived, which does
    /// this as it does ([`Self::take`]).
    fn open_on_now(&mut self) {
        match self.place() {
            Place::Today if !self.day_opened && self.day.is_none() => {
                let Some(view) = self.day_view() else { return };
                self.day_opened = true;
                if let Some(key) = day::opening(&view) {
                    self.hold(&key);
                }
            }
            Place::Weeks if self.focus.is_none() => {
                if let Some(today) = self.period_day() {
                    self.hold_day(today);
                }
            }
            _ => {}
        }
    }

    /// Puts `key` in hand, if it is shown.
    pub(crate) fn hold(&mut self, key: &str) -> bool {
        let Some(rows) = self.rows() else { return false };
        let keys: Vec<String> = rows.shown.into_iter().map(|(key, _)| key).collect();
        let Some(at) = keys.iter().position(|k| k == key) else { return false };
        self.focus = Some(key.to_owned());
        self.spot = Spot::of(&keys, at);
        true
    }

    /// Puts the block `change` made, or changed, in hand where it is shown: a new series under its
    /// first day.
    pub(crate) fn hold_block(&mut self, change: &lumenna_records::Change) {
        let key = change.affected.blocks.first().and_then(|series| {
            self.rows()?.shown.into_iter().map(|(key, _)| key).find(|key| key.strip_prefix("block:").unwrap_or(key).split('@').next() == Some(series.as_str()))
        });
        if let Some(key) = key {
            self.hold(&key);
        }
    }

    /// Puts the task `id` in hand where it is listed: among the tasks, else in its project (one
    /// not started yet), the history (one done) or the trash. What hides it there, a filter kept
    /// or a task folded over it, is taken away. False where none lists it, or no such task is.
    pub(crate) fn reveal(&mut self, id: &str) -> bool {
        let Some(snapshot) = self.store.as_ref().map(|store| Arc::clone(&store.snapshot)) else { return false };
        let Some(task) = lumenna_records::resolve::task_id(&snapshot, id).ok().and_then(|id| snapshot.tasks.get(&id)) else { return false };
        let project = snapshot.projects.get(&task.project_id).map(Place::project);
        let key = task.id.to_string();
        let mut over = task.parent_id;
        for _ in 0..snapshot.tasks.len() {
            let Some(parent) = over else { break };
            self.folded.remove(&parent.to_string());
            over = snapshot.tasks.get(&parent).and_then(|task| task.parent_id);
        }
        for place in [Some(Place::Tasks), project, Some(Place::History), Some(Place::Trash)].into_iter().flatten() {
            self.go(place);
            if self.hold(&key) {
                return true;
            }
            let hiding = (self.filter.take(), self.read.take());
            if self.hold(&key) {
                return true;
            }
            (self.filter, self.read) = hiding;
        }
        self.go(Place::Tasks);
        false
    }

    /// The task the details show: one asked for, else the task in hand — a list's row, or on
    /// the day a sitting's task.
    pub(crate) fn details_task(&self) -> Option<String> {
        if let Some(task) = &self.details.shown {
            return Some(task.clone());
        }
        let focus = self.focus.as_ref()?;
        match self.place() {
            Place::Blocks => None,
            Place::Today => {
                let view = self.day_view()?;
                view.items.into_iter().find(|i| &i.key == focus)?.sitting.map(|s| s.task)
            }
            _ => Some(list::record_of(focus).to_owned()),
        }
    }

    /// The task the details show, as the store has it.
    pub(crate) fn details_shown(&self) -> Option<lumenna_records::types::TaskDetail> {
        let store = self.store.as_ref()?;
        let id = self.details_task()?;
        let mut shown = lumenna_records::plan::task_shown(&store.snapshot, &id, &store.now).ok()?.task;
        if let Some(task) = shown.id.parse().ok().and_then(|id| store.snapshot.tasks.get(&id)).filter(|task| lumenna_records::ahead::is_told_of(&store.snapshot, task)) {
            shown.ahead = lumenna_records::ahead::of_task(&store.snapshot, task, &*self.forecast()?, store.now.date());
        }
        Some(shown)
    }

    /// The shown rows' keys beside each one's name, the one first-letter search looks at: a
    /// list row's title, which starts its line; a day's row its own name rather than its line,
    /// which starts with a time.
    pub(crate) fn names(&self) -> Option<Vec<(String, String)>> {
        Some(if self.place() == Place::Today {
            let day = self.day_view()?;
            day.items
                .iter()
                .filter(|item| !item.hidden)
                .map(|item| {
                    let name = item
                        .block
                        .as_ref()
                        .filter(|_| item.sitting.is_none())
                        .map(|block| block.title.clone())
                        .or_else(|| item.sitting.as_ref().map(|sitting| sitting.title.clone()))
                        .or_else(|| item.free.as_ref().map(|free| free.title.clone()))
                        .or_else(|| item.now.as_ref().map(|now| now.title.clone()))
                        .or_else(|| item.cancelled.as_ref().map(|cancelled| cancelled.title.clone()))
                        .unwrap_or_default();
                    (item.key.clone(), name)
                })
                .collect()
        } else {
            self.items()?.into_iter().filter(|item| !item.hidden).map(|item| (item.key, item.row.title)).collect()
        })
    }

    /// The actions of the row in hand.
    pub(crate) fn actions_in_hand(&self) -> Option<Vec<Action>> {
        let focus = self.focus.as_ref()?;
        self.rows()?.shown.into_iter().find(|(key, _)| key == focus).map(|(_, actions)| actions)
    }

    /// The actions a command runs among where nothing is named with it: those of the row in hand (a
    /// side list's while the person acts from it, which hands none on), else of the task the
    /// details show. Where focus is in the details, the shell names them (`ActingOn::Details`).
    pub(crate) fn acted_on(&self) -> Option<Vec<Action>> {
        match self.acting {
            Some(side) => self.side_actions(side),
            None => self.actions_in_hand().or_else(|| self.details_shown().map(|task| task.actions)),
        }
    }

    /// What a command a row offering `row` lacks goes to: a sitting's own task, as the row offers
    /// editing it, with all it offers but what is destructive, which is only ever done to a row that
    /// says so. Empty for a row that holds no other record's task.
    pub(crate) fn held_task(&self, row: &[Action]) -> Vec<Action> {
        let held = row.iter().find(|action| action.kind == ActionKind::EditTask).zip(self.store.as_ref());
        let Some((edit, store)) = held else { return Vec::new() };
        let shown = lumenna_records::plan::task_shown(&store.snapshot, &edit.target, &store.now);
        let mut actions = shown.map(|shown| shown.task.actions).unwrap_or_default();
        actions.retain(|action| !action.destructive);
        actions
    }

    /// Shows a day: Today shows today, and a new day opens on its summary, which it says.
    pub(crate) fn show_day(&mut self, day: Option<Date>) -> Command<Effect, Event> {
        let changed = self.place() != Place::Today || self.day != day || self.home;
        let focus = self.focus.clone();
        // A place left for a day (Upcoming's Show the Day) keeps its row in hand, as `go` keeps it.
        self.leave();
        self.place = Some(Place::Today);
        self.day = day;
        self.open = None;
        if !changed {
            self.focus = focus;
            return render();
        }
        self.spot = Spot::default();
        self.settle();
        let summary = self.day_view().map(|view| view.summary).unwrap_or_default();
        render().and(Command::notify_shell(Announce { text: summary, heading: true, screen: 0, refusal: false }).into())
    }
}

/// What a place held when the person left it: the row in hand, where it was, and the filter.
#[derive(Debug, Default, Clone)]
pub struct Left {
    /// The row in hand.
    pub focus: Option<String>,
    /// Where it was in the rows shown, for whatever takes its place if it has gone since.
    pub spot: Spot,
    /// The filter typed above the list.
    pub filter: Option<String>,
    /// The last filter typed that read.
    pub read: Option<String>,
}

#[cfg(test)]
mod tests {
    use crux_core::App;

    use super::*;
    use crate::{DueEvent, HostAnswer, Lumenna};

    fn arrival() -> Arrival {
        Arrival { snapshot: Arc::default(), now: jiff::ZonedDateTime::now() }
    }

    /// What `screen` asks the host as `event` happens, answered with `answer` only once the screen is closed;
    /// what that then leaves for the shell.
    fn answered_once_closed(model: &mut Model, screen: ScreenId, event: Event, answer: HostAnswer) -> Vec<Effect> {
        let app = Lumenna;
        let mut asked = app.update(Event::On(screen, Box::new(event)), model);
        let mut request = asked.effects().find_map(|effect| if let Effect::Host(request) = effect { Some(request) } else { None }).expect("asks the host");
        let _ = app.update(Event::CloseScreen(screen), model).effects().count();
        request.resolve(answer).expect("waits for its answer");
        let back: Vec<Event> = asked.events().collect();
        back.into_iter().flat_map(|event| app.update(event, model).effects().collect::<Vec<_>>()).collect()
    }

    #[test]
    fn what_a_closed_screen_asked_for_leaves_the_store_to_the_others_and_says_nothing() {
        for screen in [0, 1] {
            let mut model = Model::default();
            let _ = Lumenna.update(Event::Arrived(arrival()), &mut model);
            let left = arrival();
            let refused = Err(lumenna_records::LumennaError::new("Nothing to undo"));
            let effects = answered_once_closed(&mut model, screen, Event::Undo, HostAnswer::Wrote(Box::new(refused), Some(left.clone())));
            assert!(model.screens[&0].store == Some(left), "the store as the write left it");
            assert!(effects.iter().all(|effect| matches!(effect, Effect::Render(_))), "nothing is said for screen {screen}: {effects:?}");
        }
    }

    #[test]
    fn a_look_for_reminders_from_a_closed_screen_is_not_waited_for_for_good() {
        let mut model = Model::default();
        let _ = Lumenna.update(Event::Arrived(arrival()), &mut model);
        let _ = Lumenna.update(Event::On(1, Box::new(Event::Open(Place::Tasks))), &mut model);
        let failed = HostAnswer::Found(Err(lumenna_records::LumennaError::new("busy")), None);
        answered_once_closed(&mut model, 1, Event::Due(DueEvent::LookBack), failed);
        assert!(!model.screens[&0].looking);
        assert!(!model.screens.contains_key(&1));
    }
}
