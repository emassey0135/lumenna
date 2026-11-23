//! A place over Home: a list of tasks, or a day. Its rows are the app's, worded by its lines; Enter
//! is `Key("open")` on every row, and a row's actions are on the menu key.

use bread_ui::{Ctx, Item, Screen, View};
use lumenna_app::{ActingOn, DayKind};

use crate::rows;
use crate::state::Lumenna;

pub struct PlaceScreen;

impl Screen<Lumenna> for PlaceScreen {
    fn view(&mut self, lumenna: &Lumenna) -> View<Lumenna> {
        if lumenna.view.day.is_some() {
            return View::List { items: day(lumenna), empty: String::new() };
        }
        let empty = lumenna.view.list.as_ref().map(|list| list.refusal.clone().unwrap_or_else(|| list.empty.clone())).unwrap_or_default();
        View::List { items: list(lumenna), empty }
    }

    fn loaded(&self, lumenna: &Lumenna) -> bool {
        lumenna.view.list.is_some() || lumenna.view.day.is_some()
    }

    fn closed(&mut self, lumenna: &mut Lumenna, _ui: &mut Ctx<Lumenna>) {
        lumenna.place_shown = false;
    }
}

fn list(lumenna: &Lumenna) -> Vec<Item<Lumenna>> {
    let Some(list) = &lumenna.view.list else { return Vec::new() };
    let mut items = Vec::new();
    for (index, item) in list.items.iter().enumerate().filter(|(_, item)| !item.hidden) {
        let line = lumenna.lines.list.get(index);
        let row = &item.row;
        let key = row.id.to_string();
        let title = line.map_or_else(|| row.title.clone(), |line| line.title.clone());
        let detail = rows::state(line.map_or("", |line| line.detail.as_str()), row.expanded, item.level.as_deref());
        let opening = key.clone();
        let offered: Vec<_> = item.actions.iter().filter_map(|at| list.offered.get(*at as usize).cloned()).collect();
        let shown = Item::new(key.clone(), title).detail(detail).open(move |lumenna: &mut Lumenna, _| rows::open(lumenna, &opening));
        items.push(rows::with_actions(shown, &ActingOn::Row(key), &offered));
    }
    items
}

fn day(lumenna: &Lumenna) -> Vec<Item<Lumenna>> {
    let Some(day) = &lumenna.view.day else { return Vec::new() };
    let mut items = Vec::new();
    for (index, item) in day.items.iter().enumerate().filter(|(_, item)| !item.hidden) {
        let line = lumenna.lines.day.get(index);
        let heading = item.kind == DayKind::Summary;
        let (on, offered) = if heading { (ActingOn::Day, &day.offered) } else { (ActingOn::Row(item.key.clone()), &item.offered) };
        let text = line.map_or_else(String::new, |line| line.text.clone());
        let opening = item.key.clone();
        let shown = Item::new(item.key.clone(), text)
            .detail(rows::state("", item.expanded, item.level.as_deref()))
            .open(move |lumenna: &mut Lumenna, _| rows::open(lumenna, &opening));
        items.push(rows::with_actions(shown, &on, offered));
    }
    items
}
