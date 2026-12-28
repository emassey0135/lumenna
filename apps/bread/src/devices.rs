//! The devices and pairing, of the core's records and words, as a list: what syncing is doing and
//! Sync Now, each device with its actions on the menu key, then pairing's lines and buttons and the
//! code typed in place. A code is sent as typed, spaces and all (`PairEvent::Code`), and this
//! reader's own is opened to be read a letter at a time, which a list's row cannot be.

use std::rc::Rc;

use bread_ui::{Ctx, Field, Item, LiveForm, Screen, View};
use lumenna_app::braille::button_letter;
use lumenna_app::words::ThisDevice;
use lumenna_app::{ActingOn, DevicesEvent, PairEvent, Side};
use lumenna_ffi::ShellEvent;

use crate::settings::{self, Pressed};
use crate::{menus, rows};
use crate::state::{List, Lumenna};

/// The devices, from anywhere: pairing opened as this reader calls itself.
pub fn open(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    lumenna.send(ShellEvent::Devices(DevicesEvent::Show));
    // Shown before pairing is opened: another devices screen under this one gives up its own.
    lumenna.push(ui, DevicesScreen);
    lumenna.devices_open += 1;
    lumenna.send(pair(PairEvent::Open(device_name())));
}

/// Another screen comes over those shown: a pairing on the devices is given up, as when they close,
/// so that none goes on unseen. The form asking about its words goes first, unanswered: closed later,
/// it would take the new screen off the display with it.
pub fn covered(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    if lumenna.devices_open > 0 {
        if let Some((_, form)) = lumenna.words_form.take() {
            ui.close_form(form);
        }
        lumenna.send(pair(PairEvent::Cancel));
    }
}

/// `event` of a pairing, one begun first where none is open: the last ended as it paired.
fn pairing(lumenna: &Lumenna, event: PairEvent) {
    if lumenna.view.devices.as_ref().is_none_or(|devices| devices.pairing.is_none()) {
        lumenna.send(pair(PairEvent::Open(device_name())));
    }
    lumenna.send(pair(event));
}

/// Whether the words of question `number` match: the number it was shown with, so that the app takes
/// the answer for no other.
fn answer(lumenna: &Lumenna, number: u32, matched: bool) {
    lumenna.send(pair(PairEvent::Answer { number, matched }));
}

/// The words the two devices show, asked about over whatever is shown as they come, once for each
/// question: the other device waits for the answer, and a pairing that looks or waits goes on after
/// a no. A form and not `confirm`, which only the person closes: once its question is no longer asked
/// it is closed, answering nothing, before what the app says of why is shown.
pub fn ask_words(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    let asked = lumenna.view.devices.as_ref().and_then(|devices| {
        let pairing = devices.pairing.as_ref()?;
        Some((pairing.number, pairing.question.clone()?, devices.words.match_yes.clone(), devices.words.match_no.clone()))
    });
    let now = asked.as_ref().map(|(number, ..)| *number);
    if let Some((_, form)) = lumenna.words_form.take_if(|(number, _)| Some(*number) != now) {
        ui.close_form(form);
    }
    let Some((number, question, yes, no)) = asked else { return };
    if lumenna.words_asked == Some(number) {
        return;
    }
    lumenna.words_asked = Some(number);
    let form = LiveForm::new(question.clone(), move |_: &Lumenna| vec![Field::text("words", &question)])
        .buttons(yes, no)
        .on_confirm(move |lumenna: &mut Lumenna, _| answered(lumenna, number, true))
        .on_cancel(move |lumenna: &mut Lumenna, _| answered(lumenna, number, false));
    lumenna.words_form = Some((number, ui.live_form(form)));
}

/// The form asking question `number` answered: nothing where it closed with the devices under it,
/// which gave the pairing up.
fn answered(lumenna: &mut Lumenna, number: u32, matched: bool) {
    if lumenna.words_form.take_if(|(asked, _)| *asked == number).is_some() {
        answer(lumenna, number, matched);
    }
}

/// What another device calls this reader: its host name, else the core's word for a reader.
fn device_name() -> String {
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    lumenna_app::words::device_named(host.trim(), ThisDevice::BrailleReader)
}

fn pair(event: PairEvent) -> ShellEvent {
    ShellEvent::Devices(DevicesEvent::Pair(event))
}

/// What a device's row is known by here before its own key, among this screen's other rows.
const DEVICE: &str = "device:";

/// The row of the device `node_id`.
pub fn row_key(node_id: &str) -> String {
    format!("{DEVICE}{node_id}")
}

struct DevicesScreen;

impl Screen<Lumenna> for DevicesScreen {
    fn view(&mut self, lumenna: &Lumenna) -> View<Lumenna> {
        let items = items(lumenna);
        lumenna.drawing(&items);
        View::List { items, empty: String::new() }
    }

    fn loaded(&self, lumenna: &Lumenna) -> bool {
        lumenna.view.devices.is_some()
    }

    fn on_top(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        lumenna.show(ui, List::Side(Side::Devices), None);
    }

    fn moved(&mut self, lumenna: &mut Lumenna, _ui: &mut Ctx<Lumenna>, key: Option<&str>) {
        lumenna.moved(List::Side(Side::Devices), key.and_then(|key| key.strip_prefix(DEVICE)));
    }

    fn closed(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        lumenna.devices_open = lumenna.devices_open.saturating_sub(1);
        lumenna.words_form = None;
        lumenna.send(pair(PairEvent::Cancel));
        lumenna.left(List::Side(Side::Devices));
        lumenna.closed_screen(ui);
    }
}

/// The rows, each with the letters of this screen's buttons on it (`button_letter`), those shown
/// now, ahead of a device's own.
fn items(lumenna: &Lumenna) -> Vec<Item<Lumenna>> {
    let Some(devices) = &lumenna.view.devices else { return Vec::new() };
    let words = &devices.words;
    let shown = devices.pairing.as_ref();
    let running = shown.is_some_and(|p| p.running);
    let finding = shown.is_some_and(|p| p.finding);
    // While it looks or waits the other way may be chosen instead, or a code entered.
    let either = shown.is_some_and(|p| p.waiting);
    let find = words.find.clone().filter(|_| !running || either && !finding);
    let wait = (!running || either && finding).then(|| words.wait.clone());
    let mut letters: Vec<(String, Pressed)> = Vec::new();
    let mut lettered = |id: &str, run: Pressed| letters.extend(button_letter(id).map(|letter| (letter.to_owned(), run)));
    lettered("sync-now", Rc::new(|lumenna, _| lumenna.send(ShellEvent::Key("sync-now".to_owned()))));
    if find.is_some() {
        lettered("find", Rc::new(|lumenna, _| pairing(lumenna, PairEvent::Find)));
    }
    if wait.is_some() {
        lettered("wait", Rc::new(|lumenna, _| pairing(lumenna, PairEvent::Wait)));
    }
    let mut items = Vec::new();
    if !devices.status.is_empty() {
        items.push(Item::new("status", devices.status.clone()));
    }
    let sync = lumenna.words.commands.iter().find(|c| c.id == "sync-now").map(|c| c.title.clone()).unwrap_or_default();
    items.push(Item::new("sync", sync).open(|lumenna: &mut Lumenna, _| lumenna.send(ShellEvent::Key("sync-now".to_owned()))));
    for (index, device) in devices.list.iter().flat_map(|list| list.devices.iter()).enumerate() {
        let said = lumenna.lines.devices.get(index).map_or_else(|| device.name.clone(), |line| line.text.clone());
        let on = ActingOn::Held(Side::Devices, device.node_id.clone());
        let opening = on.clone();
        let item = Item::new(row_key(&device.node_id), said).open(move |lumenna: &mut Lumenna, _| {
            rows::open(lumenna, &opening);
        });
        let item = settings::with_letters(vec![rows::with_actions(item, &on, &device.offered)], letters.clone()).remove(0);
        items.push(menus::with_letters(item, &on, &device.offered));
    }
    items.push(Item::new("pairing", words.title.clone()));
    let status = devices.pairing_status.clone();
    items.push(Item::new("pairing-status", status));
    if let Some(mine) = shown.and_then(|p| p.mine_line.clone()) {
        let code = shown.and_then(|p| p.mine.clone()).unwrap_or_default();
        items.push(Item::new("mine", mine).open(move |_: &mut Lumenna, ui| ui.document(code.clone())));
    }
    if let Some(find) = find {
        items.push(Item::new("find", find).open(|lumenna: &mut Lumenna, _| pairing(lumenna, PairEvent::Find)));
    }
    if let Some(wait) = wait {
        items.push(Item::new("wait", wait).open(|lumenna: &mut Lumenna, _| pairing(lumenna, PairEvent::Wait)));
    }
    if !running || either {
        let theirs = shown.map(|p| p.theirs.clone()).unwrap_or_default();
        // A letter a cell, whatever braille the person types: contracted, some of a code's letters
        // together are a word ("qk", quick).
        let letters = bread_app::TextFlags { uncontracted: true, ..bread_app::TextFlags::default() };
        items.push(Item::new("code", words.their_code.clone()).field(theirs, letters, |lumenna: &mut Lumenna, _, code| {
            pairing(lumenna, PairEvent::Code(code));
            pairing(lumenna, PairEvent::Join);
        }));
    }
    if let Some(question) = shown.and_then(|p| p.question.clone()) {
        items.push(Item::new("match", question));
        for (key, title, matched) in [("match-yes", &words.match_yes, true), ("match-no", &words.match_no, false)] {
            let number = shown.map_or(0, |p| p.number);
            items.push(Item::new(key, title.clone()).open(move |lumenna: &mut Lumenna, _| answer(lumenna, number, matched)));
        }
    }
    // On a device's row its own come after these, a key pressing the first it has.
    settings::with_letters(items, letters)
}
