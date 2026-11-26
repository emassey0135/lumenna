//! The menu key and the letters.
//!
//! The menu key opens the core's braille menu bar for a device whose one menu key is both the bar
//! and a row's actions (`braille::menu_bar_on_row`): the row in hand's actions first, named for the
//! row, then the screen's own menu, then File, Edit, View, Task, Day and Help. What does not apply
//! now is left out, as the readers' own menus leave theirs.
//!
//! A letter is pressed as the core says for the readers (`key_help::letter_press` for a reader: Space with it,
//! or Enter where the firmware keeps Space), and runs through the app (`Event::Letter`), which
//! decides what it does on the row in hand and says why when it does nothing; a letter of one of
//! the screen's actions that is the shell's own runs here.

use std::rc::Rc;

use bread_ui::{Ctx, Item, Key, MenuItem};
use lumenna_app::braille::{self, LetteredMenu, RowMenu};
use lumenna_app::key_help::{KeyDevice, LetterPress, letter_press};
use lumenna_app::{ActingOn, Offered};
use lumenna_ffi::ShellEvent;

use crate::state::Lumenna;

/// The key that presses `letter` on a reader, if one does.
pub fn key_of(letter: &str) -> Option<Key> {
    let c = letter.chars().next()?;
    match letter_press(KeyDevice::Reader, letter) {
        LetterPress::Space => Some(Key::space(c)),
        LetterPress::Enter => Some(Key::enter(c)),
        LetterPress::Alone | LetterPress::Neither => None,
    }
}

/// Every letter a reader can press, with its key.
fn every_letter() -> impl Iterator<Item = (String, Key)> {
    ('a'..='z').filter_map(|c| {
        let letter = c.to_string();
        key_of(&letter).map(|key| (letter, key))
    })
}

/// `item` with every letter on its keys, each run through the app with the row put in hand first
/// (`holding`; none for a row of this app's own): the row's action of that letter, else the
/// screen's, as the app has them.
pub fn with_letters(mut item: Item<Lumenna>, holding: Option<&ActingOn>, offered: &[Offered]) -> Item<Lumenna> {
    let own: Rc<Vec<String>> = Rc::new(offered.iter().filter_map(|o| braille::action_letter(o.kind)).map(str::to_owned).collect());
    let on = Rc::new(holding.cloned());
    for (letter, key) in every_letter() {
        let (own, on) = (own.clone(), on.clone());
        item = item.hotkey(key, move |lumenna: &mut Lumenna, ui| {
            if let Some(on) = on.as_ref() {
                hold(lumenna, on);
                // Space-D is the readers' Delete, as on HumanWare's other braille devices: the
                // app's Delete on the row (`keys::what_runs`), which has no letter of its own.
                if letter == DELETE {
                    lumenna.send(ShellEvent::Key("delete".to_owned()));
                    return;
                }
            }
            press_letter(lumenna, ui, &letter, own.contains(&letter));
        });
    }
    item
}

/// The letter whose chord is the readers' Delete key.
const DELETE: &str = "d";

/// Puts the row `on` names in hand, as the app holds it.
pub fn hold(lumenna: &Lumenna, on: &ActingOn) {
    match on {
        ActingOn::Row(key) => lumenna.send(ShellEvent::Focus(key.clone())),
        ActingOn::Held(side, key) => lumenna.send(ShellEvent::Hold(*side, key.clone())),
        _ => {}
    }
}

/// A letter pressed: the shell's own screen action of that letter where the row has none, else
/// the app's.
fn press_letter(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, letter: &str, row_has: bool) {
    let shells = lumenna.view.screen_actions.iter().find(|a| a.letter == letter && a.shell && a.enabled).map(|a| a.id.clone());
    match shells {
        Some(id) if !row_has => run_command(lumenna, ui, &id),
        _ => lumenna.send(ShellEvent::Letter(letter.to_owned())),
    }
}

/// The menu key's menu on a place, the day or Home: the core's menu bar, the row in hand's
/// actions first.
pub fn menu_bar(lumenna: &Lumenna, row: Option<(&str, &ActingOn, &[Offered])>) -> Vec<MenuItem<Lumenna>> {
    let home = lumenna.view.home.is_some();
    let place = if home { None } else { lumenna.view.place.as_ref() };
    let row_menu = row.map(|(title, _, offered)| RowMenu { title, offered });
    let on = row.map(|(_, on, _)| on.clone());
    let bar = braille::menu_bar_on_row(place, home, true, row_menu);
    bar.into_iter().filter_map(|menu| menu_of(lumenna, menu, on.as_ref())).collect()
}

fn menu_of(lumenna: &Lumenna, menu: LetteredMenu, on: Option<&ActingOn>) -> Option<MenuItem<Lumenna>> {
    let children: Vec<MenuItem<Lumenna>> = menu
        .items
        .into_iter()
        .filter_map(|item| {
            if let Some(action) = item.action {
                let on = on?.clone();
                return Some(MenuItem::new(action.sentence.clone(), move |lumenna: &mut Lumenna, _| {
                    hold(lumenna, &on);
                    lumenna.send(ShellEvent::ActOn(on.clone(), action.clone()));
                }));
            }
            let state = lumenna.view.commands.iter().find(|c| c.id == item.id);
            let screen = lumenna.view.screen_actions.iter().find(|a| a.id == item.id);
            if state.is_some_and(|s| !s.enabled) || screen.is_some_and(|s| !s.enabled) {
                return None;
            }
            let title = state.map(|s| s.title.clone()).filter(|t| !t.is_empty()).or_else(|| screen.map(|s| s.title.clone())).unwrap_or(item.title);
            let id = item.id;
            Some(MenuItem::new(title, move |lumenna: &mut Lumenna, ui| run_command(lumenna, ui, &id)))
        })
        .collect();
    (!children.is_empty()).then(|| MenuItem::submenu(menu.title, children))
}

/// A command of the menu bar or one of a screen's own actions: what is the shell's run here,
/// every other as `Key(id)`.
pub fn run_command(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, id: &str) {
    match id {
        "about" => ui.document(lumenna.words.about_lines.join("\n")),
        "home" => crate::home::go_home(lumenna, ui),
        "projects" | "labels" | "filters" => crate::home::open_group(lumenna, ui, id),
        "settings" => crate::settings::open(lumenna, ui),
        "devices" => crate::devices::open(lumenna, ui),
        // A command that is a settings page (Export and Import, Restore from a Backup): that page.
        _ if let Some(page) = lumenna_app::keys::settings_page_of(id) => crate::settings::open_page(lumenna, ui, page),
        "reminders-due" => crate::due::open(lumenna, ui),
        "filter" => crate::place::filter(lumenna, ui),
        "keyboard-help" => crate::help::open(lumenna, ui),
        // The app keeps running, as the readers' apps do: Exit leaves it for Home.
        "close-window" | "quit" => ui.home(),
        _ => lumenna.send(ShellEvent::Key(id.to_owned())),
    }
}

