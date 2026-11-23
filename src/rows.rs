//! A row's actions, in short, on the menu key: each handed back to the app naming its row, which
//! the app puts in hand and runs as it has it now.

use bread_ui::Item;
use lumenna_app::{ActingOn, Offered};
use lumenna_ffi::ShellEvent;

use crate::state::Lumenna;

/// `item` with `offered` as its actions on the menu key, the primary ones first, each run on `on`.
pub fn with_actions(mut item: Item<Lumenna>, on: &ActingOn, offered: &[Offered]) -> Item<Lumenna> {
    let mut ordered: Vec<&Offered> = offered.iter().collect();
    ordered.sort_by_key(|action| !action.primary);
    for action in ordered {
        let (on, action) = (on.clone(), action.clone());
        let name = action.sentence.clone();
        item = item.action(name, move |lumenna: &mut Lumenna, _| lumenna.send(ShellEvent::ActOn(on.clone(), action.clone())));
    }
    item
}

/// What a row says after its title: its folding and its level where they apply, as no reader's
/// own list says either.
pub fn state(detail: &str, expanded: Option<bool>, level: Option<&str>) -> String {
    let fold = expanded.map(lumenna_records::words::fold_state);
    [Some(detail.to_owned()).filter(|d| !d.is_empty()), fold, level.map(str::to_owned)].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// Puts `key` in hand in the list shown and runs Enter on it, as the app has Enter.
pub fn open(lumenna: &Lumenna, key: &str) {
    lumenna.send(ShellEvent::Focus(key.to_owned()));
    lumenna.send(ShellEvent::Key("open".to_owned()));
}
