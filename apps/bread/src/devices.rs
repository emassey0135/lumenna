//! The devices and pairing, of the core's records and words, as a list: what syncing is doing and
//! Sync Now, each device with its actions on the menu key, then pairing's lines and buttons and the
//! code typed in place. A code is sent as typed, spaces and all (`PairEvent::Code`).

use bread_ui::{Ctx, Item, Screen, View};
use lumenna_app::words::ThisDevice;
use lumenna_app::{ActingOn, DevicesEvent, PairEvent, Side};
use lumenna_ffi::ShellEvent;

use crate::{menus, rows};
use crate::state::{List, Lumenna};

/// The devices, from anywhere: pairing opened as this reader calls itself.
pub fn open(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    lumenna.send(ShellEvent::Devices(DevicesEvent::Show));
    lumenna.send(pair(PairEvent::Open(device_name())));
    lumenna.push(ui, DevicesScreen);
}

/// `event` of a pairing, one begun first where none is open: the last ended as it paired.
fn pairing(lumenna: &Lumenna, event: PairEvent) {
    if lumenna.view.devices.as_ref().is_none_or(|devices| devices.pairing.is_none()) {
        lumenna.send(pair(PairEvent::Open(device_name())));
    }
    lumenna.send(pair(event));
}

/// The words the two devices show, asked about over whatever is shown as they come: the other
/// device waits for the answer.
pub fn ask_words(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    let question = lumenna.view.devices.as_ref().and_then(|devices| devices.pairing.as_ref()).and_then(|pairing| pairing.question.clone());
    let Some(question) = question else {
        lumenna.words_asked = false;
        return;
    };
    if !lumenna.words_asked {
        lumenna.words_asked = true;
        ui.confirm(question, |lumenna: &mut Lumenna, _, matched| lumenna.send(pair(PairEvent::Confirm(matched))));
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
        lumenna.send(pair(PairEvent::Cancel));
        lumenna.left(List::Side(Side::Devices));
        lumenna.closed_screen(ui);
    }
}

fn items(lumenna: &Lumenna) -> Vec<Item<Lumenna>> {
    let Some(devices) = &lumenna.view.devices else { return Vec::new() };
    let words = &devices.words;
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
        items.push(menus::with_letters(rows::with_actions(item, &on, &device.offered), Some(&on), &device.offered));
    }
    let shown = devices.pairing.as_ref();
    items.push(Item::new("pairing", words.title.clone()));
    let status = devices.pairing_status.clone();
    items.push(Item::new("pairing-status", status));
    if let Some(mine) = shown.and_then(|p| p.mine_line.clone()) {
        items.push(Item::new("mine", mine));
    }
    let running = shown.is_some_and(|p| p.running);
    if !running {
        items.push(Item::new("wait", words.wait.clone()).open(|lumenna: &mut Lumenna, _| pairing(lumenna, PairEvent::Wait)));
    }
    if !running || shown.is_some_and(|p| p.waiting) {
        let theirs = shown.map(|p| p.theirs.clone()).unwrap_or_default();
        items.push(Item::new("code", words.their_code.clone()).field(theirs, bread_app::TextFlags::default(), |lumenna: &mut Lumenna, _, code| {
            pairing(lumenna, PairEvent::Code(code));
            pairing(lumenna, PairEvent::Join);
        }));
    }
    if let Some(question) = shown.and_then(|p| p.question.clone()) {
        items.push(Item::new("match", question));
        items.push(Item::new("match-yes", words.match_yes.clone()).open(|lumenna: &mut Lumenna, _| lumenna.send(pair(PairEvent::Confirm(true)))));
        items.push(Item::new("match-no", words.match_no.clone()).open(|lumenna: &mut Lumenna, _| lumenna.send(pair(PairEvent::Confirm(false)))));
    }
    items
}
