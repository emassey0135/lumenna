//! Home: the places, folded as the sidebar is, then Home's own actions. The app's screen for a
//! device with no sidebar (`ViewModel::home`), where the reader's Lumenna opens. Its row in hand is
//! the sidebar's.

use bread_ui::{Ctx, Item, Screen, View};
use lumenna_app::{ActingOn, Side};
use lumenna_ffi::ShellEvent;

use crate::rows;
use crate::state::Lumenna;

#[derive(Default)]
pub struct HomeScreen {
    started: bool,
}

impl Screen<Lumenna> for HomeScreen {
    fn view(&mut self, lumenna: &Lumenna) -> View<Lumenna> {
        View::List { items: items(lumenna), empty: String::new() }
    }

    fn loaded(&self, lumenna: &Lumenna) -> bool {
        lumenna.view.home.is_some()
    }

    fn on_top(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        if !self.started {
            self.started = true;
            lumenna.attach(ui.sender());
        }
        // Back from a place, or opening: Home is asked for again.
        lumenna.awaiting_home = true;
        lumenna.send(ShellEvent::Home);
    }

    fn foreground(&mut self, lumenna: &mut Lumenna, _ui: &mut Ctx<Lumenna>, foreground: bool) {
        lumenna.app.in_front(foreground);
        if foreground {
            lumenna.app.tick();
        }
    }
}

fn items(lumenna: &Lumenna) -> Vec<Item<Lumenna>> {
    let Some(home) = &lumenna.view.home else { return Vec::new() };
    let mut items = Vec::new();
    for place in home.places.iter().filter(|place| !place.entry.hidden) {
        let entry = &place.entry;
        let key = entry.key.clone();
        let on = ActingOn::Held(Side::Sidebar, key.clone());
        let opening = key.clone();
        let mut item = Item::new(key.clone(), entry.title.clone())
            .detail(rows::state(&entry.detail, entry.expanded, entry.level.as_deref()))
            .open(move |lumenna: &mut Lumenna, _| {
                lumenna.send(ShellEvent::Hold(Side::Sidebar, opening.clone()));
                lumenna.send(ShellEvent::Key("open".to_owned()));
            });
        if let Some(expanded) = entry.expanded {
            let folding = key.clone();
            item = item.fold(expanded, move |lumenna: &mut Lumenna, _, _| {
                lumenna.send(ShellEvent::Hold(Side::Sidebar, folding.clone()));
                lumenna.send(ShellEvent::Key("open".to_owned()));
            });
        }
        items.push(rows::with_actions(item, &on, &entry.offered));
    }
    for action in home.actions.iter().filter(|action| action.enabled) {
        let id = action.id.clone();
        let item = Item::new(format!("action:{id}"), action.title.clone()).open(move |lumenna: &mut Lumenna, ui| run_action(lumenna, ui, &id));
        items.push(item);
    }
    items
}

/// One of Home's own actions: what is the shell's run here, every other as `Key(id)`.
fn run_action(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, id: &str) {
    match id {
        "about" => ui.document(lumenna.words.about_lines().join("\n")),
        _ => lumenna.send(ShellEvent::Key(id.to_owned())),
    }
}
