//! Key help: the core's for a reader (`key_help`), over the screen under it: the reader's own
//! keys, Home's places, the screen's commands and the rows' actions, each by the keys that press
//! it here.

use bread_ui::{Ctx, Item, Screen, View};
use lumenna_app::Capitals;
use lumenna_app::key_help::{KeyDevice, key_help};

use crate::state::Lumenna;

pub fn open(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    let lines = key_help(KeyDevice::Reader, &lumenna.view, Capitals::Sentence).lines;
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
