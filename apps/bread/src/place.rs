//! A place over Home: a list of tasks, or a day. Its rows are the app's, worded by its lines; Enter
//! is `Key("open")` on every row, the menu key is the core's menu bar with the row in hand's
//! actions first, and a letter runs through the app.

use bread_ui::{Ctx, Item, MenuItem, Screen, View};
use lumenna_app::{ActingOn, DayKind, Offered};
use lumenna_ffi::ShellEvent;

use crate::menus;
use crate::rows;
use crate::state::{List, Lumenna};

pub struct PlaceScreen;

impl Screen<Lumenna> for PlaceScreen {
    fn view(&mut self, lumenna: &Lumenna) -> View<Lumenna> {
        let shown = lumenna.view.list.as_ref().filter(|_| lumenna.view.day.is_none());
        let empty = shown.map(|list| list.refusal.clone().unwrap_or_else(|| list.empty.clone())).unwrap_or_default();
        let items = if lumenna.view.day.is_some() { day(lumenna) } else { list(lumenna) };
        lumenna.drawing(&items);
        View::List { items, empty }
    }

    fn loaded(&self, lumenna: &Lumenna) -> bool {
        lumenna.view.list.is_some() || lumenna.view.day.is_some()
    }

    fn on_top(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        lumenna.show(ui, List::Place, None);
    }

    fn menu(&self, lumenna: &Lumenna, in_hand: Option<&str>) -> Option<Vec<MenuItem<Lumenna>>> {
        let held = in_hand;
        let row = held.and_then(|key| row_offered(lumenna, key));
        let row = row.as_ref().map(|(title, on, offered)| (title.as_str(), on, offered.as_slice()));
        Some(menus::menu_bar(lumenna, row))
    }

    fn back(&mut self, _lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) -> bool {
        crate::log::log(format!("place back {:?}", ui.this()));
        false
    }

    fn moved(&mut self, lumenna: &mut Lumenna, _ui: &mut Ctx<Lumenna>, key: Option<&str>) {
        lumenna.moved(List::Place, key);
    }

    fn closed(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        lumenna.place_shown = false;
        lumenna.left(List::Place);
        lumenna.closed_screen(ui);
    }
}

/// The row `key` of the place shown: its title, what it is acted on as, and its actions.
fn row_offered(lumenna: &Lumenna, key: &str) -> Option<(String, ActingOn, Vec<Offered>)> {
    if let Some(day) = &lumenna.view.day {
        let (index, item) = day.items.iter().enumerate().find(|(_, item)| item.key == key)?;
        let title = lumenna.lines.day.get(index).map(|line| line.title.clone()).unwrap_or_default();
        return Some(if item.kind == DayKind::Summary {
            (title, ActingOn::Day, day.offered.clone())
        } else {
            (title, ActingOn::Row(item.key.clone()), item.offered.clone())
        });
    }
    let list = lumenna.view.list.as_ref()?;
    let (index, item) = list.items.iter().enumerate().find(|(_, item)| item.key == key)?;
    let title = lumenna.lines.list.get(index).map_or_else(|| item.row.title.clone(), |line| line.title.clone());
    let offered = item.actions.iter().filter_map(|at| list.offered.get(*at as usize).cloned()).collect();
    Some((title, ActingOn::Row(key.to_owned()), offered))
}

fn list(lumenna: &Lumenna) -> Vec<Item<Lumenna>> {
    let Some(list) = &lumenna.view.list else { return Vec::new() };
    let mut items = Vec::new();
    for (index, item) in list.items.iter().enumerate().filter(|(_, item)| !item.hidden) {
        let line = lumenna.lines.list.get(index);
        let row = &item.row;
        let key = item.key.clone();
        let title = line.map_or_else(|| row.title.clone(), |line| line.title.clone());
        let detail = line.map(|line| lumenna_app::lines::detail_with_state(line, row.expanded)).unwrap_or_default();
        let on = ActingOn::Row(key.clone());
        let opening = on.clone();
        let offered: Vec<Offered> = item.actions.iter().filter_map(|at| list.offered.get(*at as usize).cloned()).collect();
        let shown = Item::new(key.clone(), title).detail(detail).open(move |lumenna: &mut Lumenna, _| rows::open(lumenna, &opening));
        items.push(menus::with_letters(shown, Some(&on), &offered));
    }
    items
}

fn day(lumenna: &Lumenna) -> Vec<Item<Lumenna>> {
    let Some(day) = &lumenna.view.day else { return Vec::new() };
    let mut items = Vec::new();
    for (index, item) in day.items.iter().enumerate().filter(|(_, item)| !item.hidden) {
        let line = lumenna.lines.day.get(index);
        let heading = item.kind == DayKind::Summary;
        let offered = if heading { &day.offered } else { &item.offered };
        let text = line.map(|line| lumenna_app::lines::with_state(line, item.expanded)).unwrap_or_default();
        let on = ActingOn::Row(item.key.clone());
        let opening = on.clone();
        let shown = Item::new(item.key.clone(), text)
            .open(move |lumenna: &mut Lumenna, _| rows::open(lumenna, &opening));
        items.push(menus::with_letters(shown, Some(&on), offered));
    }
    items
}

/// The filter of the list shown: a line, taken as it is confirmed; left empty, the filter is
/// cleared. Only a list shown is filtered: not Home, a day, nor a list of this app's own.
pub fn filter(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    if lumenna.view.list.is_none() || lumenna.view.day.is_some() || lumenna.view.home.is_some() {
        ui.message(lumenna.words.braille.no_list_to_filter.clone(), Some(crate::state::MESSAGE_TIME));
        return;
    }
    let label = lumenna.words.quick_add.filter.clone();
    ui.ask_line(label, lumenna.view.query.clone(), false, |lumenna: &mut Lumenna, ui, text| {
        if let Some(text) = text {
            // What would finish its last word first, as for any line in the filter language.
            let filter = lumenna_records::Syntax::Filter;
            crate::complete::finished(lumenna, ui, text, Some(filter), |lumenna: &mut Lumenna, ui, text| {
                lumenna.send(ShellEvent::Filter(text));
                // How it was read and what it found: a list has no title on a reader to say it. One
                // that does not read is refused, which is said as any refusal is.
                if let lumenna_app::screen::Shown::List(shown) = lumenna.app.screen_view().shown
                    && lumenna.app.view().list.is_some_and(|list| list.refusal.is_none())
                {
                    ui.message(shown.heading, Some(crate::state::MESSAGE_TIME));
                }
            });
        }
    });
}
