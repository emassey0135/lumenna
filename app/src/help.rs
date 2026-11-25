//! Key help: the commands of the screen under it, each by the keys that press it on a reader
//! (`braille::screen_keys`), under the core's headings.

use bread_ui::{Ctx, Item, Screen, View};
use lumenna_app::braille::{KeyDevice, screen_keys};

use crate::state::Lumenna;

pub fn open(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    let words = &lumenna.words.braille;
    let mut lines = vec![words.with_space.clone()];
    lines.extend(screen_keys(KeyDevice::Reader, &lumenna.view.screen_actions).into_iter().map(|key| key.line));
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
