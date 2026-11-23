//! The devices and pairing, of the core's records and words, as a list: what syncing is doing and
//! Sync Now, each device with its actions on the menu key, then pairing's lines and buttons and the
//! code typed in place. A code is sent as typed, spaces and all (`PairEvent::Code`).

use bread_ui::{Ctx, Item, Screen, View};
use lumenna_app::words::ThisDevice;
use lumenna_app::{ActingOn, DevicesEvent, PairEvent, Side};
use lumenna_ffi::ShellEvent;

use crate::rows;
use crate::state::Lumenna;

/// The devices, from anywhere: pairing opened as this reader calls itself.
pub fn open(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    lumenna.send(ShellEvent::Devices(DevicesEvent::Show));
    lumenna.send(ShellEvent::Devices(DevicesEvent::Pair(PairEvent::Open(device_name()))));
    lumenna.push(ui, DevicesScreen);
}

/// What another device calls this reader: its host name, else the core's word for a reader.
fn device_name() -> String {
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    lumenna_app::words::device_named(host.trim(), ThisDevice::BrailleReader)
}

fn pair(event: PairEvent) -> ShellEvent {
    ShellEvent::Devices(DevicesEvent::Pair(event))
}

struct DevicesScreen;

impl Screen<Lumenna> for DevicesScreen {
    fn view(&mut self, lumenna: &Lumenna) -> View<Lumenna> {
        View::List { items: items(lumenna), empty: String::new() }
    }

    fn loaded(&self, lumenna: &Lumenna) -> bool {
        lumenna.view.devices.is_some()
    }

    fn moved(&mut self, lumenna: &mut Lumenna, _ui: &mut Ctx<Lumenna>, key: Option<&str>) {
        if let Some(key) = key.and_then(|key| key.strip_prefix("device:")) {
            lumenna.send(ShellEvent::Hold(Side::Devices, key.to_owned()));
        }
    }

    fn closed(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        lumenna.send(pair(PairEvent::Cancel));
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
    let sync = lumenna.view.commands.iter().find(|c| c.id == "sync-now").map_or_else(|| "sync now".to_owned(), |c| c.title.clone());
    items.push(Item::new("sync", sync).open(|lumenna: &mut Lumenna, _| lumenna.send(ShellEvent::Key("sync-now".to_owned()))));
    for (index, device) in devices.list.iter().flat_map(|list| list.devices.iter()).enumerate() {
        let said = lumenna.lines.devices.get(index).map_or_else(|| device.name.clone(), |line| line.text.clone());
        let on = ActingOn::Held(Side::Devices, device.node_id.clone());
        let opening = device.node_id.clone();
        let item = Item::new(format!("device:{}", device.node_id), said).open(move |lumenna: &mut Lumenna, _| {
            lumenna.send(ShellEvent::Hold(Side::Devices, opening.clone()));
            lumenna.send(ShellEvent::Key("open".to_owned()));
        });
        items.push(rows::with_actions(item, &on, &device.offered));
    }
    let pairing = devices.pairing.as_ref();
    items.push(Item::new("pairing", words.title.clone()));
    let status = pairing.and_then(|p| p.problem.clone()).unwrap_or_else(|| match pairing {
        Some(p) if p.mine.is_some() => words.waiting.clone(),
        Some(p) if p.running => words.connecting.clone(),
        _ if words.intro_sentence.is_empty() => words.intro.clone(),
        _ => words.intro_sentence.clone(),
    });
    items.push(Item::new("pairing-status", status));
    if let Some(mine) = pairing.and_then(|p| p.mine_line.clone()) {
        items.push(Item::new("mine", mine));
    }
    let running = pairing.is_some_and(|p| p.running);
    if !running {
        items.push(Item::new("wait", words.wait.clone()).open(|lumenna: &mut Lumenna, _| lumenna.send(pair(PairEvent::Wait))));
    }
    if !running || pairing.is_some_and(|p| p.waiting) {
        let theirs = pairing.map(|p| p.theirs.clone()).unwrap_or_default();
        items.push(Item::new("code", words.their_code.clone()).field(theirs, bread_app::TextFlags::default(), |lumenna: &mut Lumenna, _, code| {
            lumenna.send(pair(PairEvent::Code(code)));
            lumenna.send(pair(PairEvent::Join));
        }));
    }
    if let Some(three) = pairing.and_then(|p| p.words.clone()) {
        let matching = pairing.and_then(|p| p.matching.clone()).unwrap_or_else(|| three.join(", "));
        items.push(Item::new("match", format!("{} {matching}", words.match_title)));
        items.push(Item::new("match-yes", words.match_yes.clone()).open(|lumenna: &mut Lumenna, _| lumenna.send(pair(PairEvent::Confirm(true)))));
        items.push(Item::new("match-no", words.match_no.clone()).open(|lumenna: &mut Lumenna, _| lumenna.send(pair(PairEvent::Confirm(false)))));
    }
    items
}
