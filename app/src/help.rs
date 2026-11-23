//! Key help: the commands of the screen under it, each by the key that runs it on a reader, under
//! the core's headings. The keys' names are the reader's own, as its firmware's help names them.

use bread_ui::{Ctx, Item, Screen, View};

use crate::menus;
use crate::state::Lumenna;

pub fn open(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    let mut lines = Vec::new();
    let words = &lumenna.words.braille;
    lines.push(words.with_space.clone());
    for action in &lumenna.view.screen_actions {
        if let Some(key) = menus::key_of(&action.letter) {
            lines.push(format!("{key}: {}", action.title));
        }
    }
    lines.push(words.letter_alone.clone());
    lines.push(words.finds_a_row.clone());
    lumenna.push(ui, HelpScreen { lines });
}

struct HelpScreen {
    lines: Vec<String>,
}

impl Screen<Lumenna> for HelpScreen {
    fn view(&mut self, _lumenna: &Lumenna) -> View<Lumenna> {
        let items = self.lines.iter().enumerate().map(|(at, line)| Item::new(at.to_string(), line.clone())).collect();
        View::List { items, empty: String::new() }
    }

    fn closed(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        lumenna.closed_screen(ui);
    }
}
