//! Home: the places, folded as the sidebar is, then Home's own actions. The app's screen for a
//! device with no sidebar (`ViewModel::home`), where the reader's Lumenna opens and the bottom of
//! its stack. Its row in hand is the sidebar's.

use bread_ui::{Ctx, Item, MenuItem, Screen, View};
use lumenna_app::{ActingOn, Side};
use lumenna_ffi::ShellEvent;

use crate::menus;
use crate::rows;
use crate::state::{List, Lumenna};

#[derive(Default)]
pub struct HomeScreen {
    started: bool,
}

impl Screen<Lumenna> for HomeScreen {
    fn view(&mut self, lumenna: &Lumenna) -> View<Lumenna> {
        let items = items(lumenna);
        lumenna.drawing(&items);
        View::List { items, empty: String::new() }
    }

    fn loaded(&self, lumenna: &Lumenna) -> bool {
        lumenna.view.home.is_some()
    }

    fn on_top(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        crate::log::log("home on top");
        if !self.started {
            self.started = true;
            lumenna.attach(ui.sender());
            crate::background::start(lumenna, ui);
            crate::due::start(lumenna, ui);
        }
        // Back from a place, or opening: Home is asked for again.
        lumenna.awaiting_home = true;
        lumenna.send(ShellEvent::Home);
        lumenna.show(ui, List::Side(Side::Sidebar), None);
    }

    fn menu(&self, lumenna: &Lumenna, in_hand: Option<&str>) -> Option<Vec<MenuItem<Lumenna>>> {
        let home = lumenna.view.home.as_ref()?;
        let place = in_hand.and_then(|key| home.places.iter().find(|place| place.entry.key == key));
        Some(match place {
            Some(place) => {
                let on = ActingOn::Held(Side::Sidebar, place.entry.key.clone());
                menus::menu_bar(lumenna, Some((&place.entry.title, &on, &place.entry.offered)))
            }
            // One of Home's own actions: no row of the app's, so nothing done to one is offered.
            None => menus::menu_bar(lumenna, Some(("", &ActingOn::ScreenAction, &[]))),
        })
    }

    fn moved(&mut self, lumenna: &mut Lumenna, _ui: &mut Ctx<Lumenna>, key: Option<&str>) {
        lumenna.moved(List::Side(Side::Sidebar), key.filter(|key| !key.starts_with("action:")));
    }

    fn foreground(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, foreground: bool) {
        crate::log::log(format!("foreground {foreground}"));
        crate::background::follow(lumenna, foreground);
        if foreground {
            lumenna.app.tick();
            lumenna.say_unsaid(ui);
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
        let opening = on.clone();
        let mut item = Item::new(key.clone(), entry.title.clone())
            .detail(lumenna_app::lines::detail_with_state(&rows::entry_line(entry), entry.expanded))
            .open(move |lumenna: &mut Lumenna, _| {
                rows::open(lumenna, &opening);
            });
        if let Some(expanded) = entry.expanded {
            let folding = on.clone();
            item = item.fold(expanded, move |lumenna: &mut Lumenna, _, _| {
                rows::open(lumenna, &folding);
            });
        }
        items.push(menus::with_letters(item, &on, &entry.offered));
    }
    for action in home.actions.iter().filter(|action| action.enabled) {
        let id = action.id.clone();
        let item = Item::new(format!("action:{id}"), action.title.clone()).open(move |lumenna: &mut Lumenna, ui| run_action(lumenna, ui, &id));
        items.push(menus::with_letters(item, &ActingOn::ScreenAction, &[]));
    }
    items
}

/// One of Home's own actions: what is the shell's run here, every other as `Key(id)`.
fn run_action(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, id: &str) {
    let shell = lumenna.view.home.as_ref().and_then(|home| home.actions.iter().find(|a| a.id == id)).is_some_and(|a| a.shell);
    if shell || id == "settings" { menus::run_command(lumenna, ui, id, None) } else { lumenna.send(ShellEvent::Key(id.to_owned())) }
}

/// Back to Home from anywhere: every screen over it closed, and Home asked for again as it shows.
pub fn go_home(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    match lumenna.over_home.take() {
        Some(screen) => ui.close_screen(screen),
        None => {
            lumenna.awaiting_home = true;
            lumenna.send(ShellEvent::Home);
        }
    }
}
