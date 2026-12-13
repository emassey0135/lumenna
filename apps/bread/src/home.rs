//! Home: the places, folded as the sidebar is, then Home's own actions. The app's screen for a
//! device with no sidebar (`ViewModel::home`), where the reader's Lumenna opens and the bottom of
//! its stack. Its row in hand is the sidebar's.

use bread_ui::{Ctx, Item, MenuItem, Screen, View};
use lumenna_app::{ActingOn, Side};
use lumenna_ffi::ShellEvent;
use lumenna_records::ActionKind;
use lumenna_records::places::{SidebarEntry, SidebarGroup, SidebarKind};

use crate::menus;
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
        crate::log::log("home on top");
        if !self.started {
            self.started = true;
            lumenna.attach(ui.sender());
            crate::due::start(lumenna, ui);
        }
        // Back from a place, or opening: Home is asked for again.
        lumenna.awaiting_home = true;
        lumenna.send(ShellEvent::Home);
    }

    fn menu(&self, lumenna: &Lumenna, in_hand: Option<&str>) -> Option<Vec<MenuItem<Lumenna>>> {
        let home = lumenna.view.home.as_ref()?;
        let held = in_hand;
        let place = held.and_then(|key| home.places.iter().find(|place| place.entry.key == key));
        let on = place.map(|place| ActingOn::Held(Side::Sidebar, place.entry.key.clone()));
        let row = place.zip(on.as_ref()).map(|(place, on)| (place.entry.title.as_str(), on, place.entry.offered.as_slice()));
        Some(menus::menu_bar(lumenna, row))
    }

    fn moved(&mut self, lumenna: &mut Lumenna, _ui: &mut Ctx<Lumenna>, key: Option<&str>) {
        if let Some(key) = key.filter(|key| !key.starts_with("action:")) {
            lumenna.send(ShellEvent::Hold(Side::Sidebar, key.to_owned()));
        }
    }

    fn foreground(&mut self, lumenna: &mut Lumenna, _ui: &mut Ctx<Lumenna>, foreground: bool) {
        crate::log::log(format!("foreground {foreground}"));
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
            .detail(lumenna_app::lines::detail_with_state(&rows::entry_line(entry), entry.expanded))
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
        items.push(menus::with_letters(item, Some(&on), &entry.offered));
    }
    for action in home.actions.iter().filter(|action| action.enabled) {
        let id = action.id.clone();
        let item = Item::new(format!("action:{id}"), action.title.clone()).open(move |lumenna: &mut Lumenna, ui| run_action(lumenna, ui, &id));
        items.push(menus::with_letters(item, None, &[]));
    }
    items
}

/// One of Home's own actions: what is the shell's run here, every other as `Key(id)`.
fn run_action(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, id: &str) {
    let shell = lumenna.view.home.as_ref().and_then(|home| home.actions.iter().find(|a| a.id == id)).is_some_and(|a| a.shell);
    if shell || id == "settings" { menus::run_command(lumenna, ui, id) } else { lumenna.send(ShellEvent::Key(id.to_owned())) }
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

/// A heading's places, from anywhere: Home, on the heading, unfolded.
pub fn open_group(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, id: &str) {
    let group = match id {
        "projects" => SidebarGroup::Projects,
        "labels" => SidebarGroup::Labels,
        _ => SidebarGroup::Filters,
    };
    go_home(lumenna, ui);
    let key = SidebarEntry::key_of(&SidebarKind::Group(group));
    lumenna.send(ShellEvent::Hold(Side::Sidebar, key.clone()));
    let expand = lumenna.view.sidebar.iter().find(|entry| entry.key == key).and_then(|entry| entry.offered.iter().find(|o| o.kind == ActionKind::Expand)).cloned();
    if let Some(expand) = expand {
        lumenna.send(ShellEvent::ActOn(ActingOn::Held(Side::Sidebar, key), expand));
    }
}
