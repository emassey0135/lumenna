//! Settings: the core's pages (`SettingsView::pages`, only those with something on them here),
//! every one listed, then a page as the readers' own settings are, a row per control committing as
//! it changes: a check box, a text field edited in place, a choice; its buttons and the store's own
//! actions after. Each control's change goes through the core's `control_event`.

use bread_ui::{Ctx, Item, Picker, Screen, View};
use lumenna_app::dialog::{ControlMove, ControlSends, ControlShown, ControlType, control_event};
use lumenna_app::{ActingOn, SettingsEvent};
use lumenna_ffi::ShellEvent;

use crate::state::Lumenna;

/// Settings, from anywhere: the app asked for them unless they are open already.
pub fn open(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    if lumenna.view.settings.is_none() {
        lumenna.send(ShellEvent::Key("settings".to_owned()));
    }
    lumenna.settings_open += 1;
    lumenna.push(ui, SettingsScreen);
}

/// One settings page, from anywhere (Export and Import, Restore from a Backup).
pub fn open_page(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, id: &str) {
    if lumenna.view.settings.is_none() {
        lumenna.send(ShellEvent::Key("settings".to_owned()));
    }
    lumenna.settings_open += 1;
    lumenna.push(ui, PageScreen { id: id.to_owned() });
}

/// A settings screen left: settings close when the last of them goes.
fn leaving(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    lumenna.settings_open = lumenna.settings_open.saturating_sub(1);
    if lumenna.settings_open == 0 {
        lumenna.send(ShellEvent::Settings(SettingsEvent::Close));
    }
    lumenna.closed_screen(ui);
}

struct SettingsScreen;

impl Screen<Lumenna> for SettingsScreen {
    fn view(&mut self, lumenna: &Lumenna) -> View<Lumenna> {
        let pages = lumenna.view.settings.as_ref().map(|s| s.pages.clone()).unwrap_or_default();
        let items = pages
            .into_iter()
            .map(|page| {
                let id = page.id.clone();
                Item::new(page.id.clone(), page.title.clone()).detail(page.description.clone()).open(move |lumenna: &mut Lumenna, ui| {
                    if id == "devices" {
                        crate::devices::open(lumenna, ui);
                    } else {
                        lumenna.settings_open += 1;
                        lumenna.push(ui, PageScreen { id: id.clone() });
                    }
                })
            })
            .collect();
        View::List { items, empty: String::new() }
    }

    fn loaded(&self, lumenna: &Lumenna) -> bool {
        lumenna.view.settings.is_some()
    }

    fn closed(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        leaving(lumenna, ui);
    }
}

struct PageScreen {
    id: String,
}

impl Screen<Lumenna> for PageScreen {
    fn view(&mut self, lumenna: &Lumenna) -> View<Lumenna> {
        let Some(page) = lumenna.app.settings_page_on(0, self.id.clone()) else { return View::List { items: Vec::new(), empty: String::new() } };
        let mut items: Vec<Item<Lumenna>> = page.controls.iter().map(row).collect();
        // The store's own actions (Erase Everything Deleted), on the page that exports and imports.
        if self.id == "export"
            && let Some(settings) = &lumenna.view.settings
        {
            for offered in &settings.offered {
                let offered = offered.clone();
                let item = Item::new(format!("offered:{:?}", offered.kind), offered.sentence.clone())
                    .detail(settings.offered_caption.clone())
                    .open(move |lumenna: &mut Lumenna, _| lumenna.send(ShellEvent::ActOn(ActingOn::Settings, offered.clone())));
                items.push(item);
            }
        }
        View::List { items, empty: String::new() }
    }

    fn loaded(&self, lumenna: &Lumenna) -> bool {
        lumenna.view.settings.is_some()
    }

    fn closed(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        leaving(lumenna, ui);
    }
}

/// A control as a row of the readers' own settings: its change sent as it is made.
fn row(control: &ControlShown) -> Item<Lumenna> {
    let key = control.key.clone();
    let sends = control.sends.clone();
    let item = Item::new(key.clone(), control.label.clone());
    match control.kind {
        ControlType::Check => item.check(control.checked, move |lumenna: &mut Lumenna, _, on| send(lumenna, &sends, &on.to_string(), ControlMove::Set)),
        ControlType::Line | ControlType::Lines => {
            item.detail(control.hint.clone()).field(control.value.clone(), bread_app::TextFlags::default(), move |lumenna: &mut Lumenna, _, text| {
                send(lumenna, &sends, &text, ControlMove::Set);
            })
        }
        ControlType::Choice | ControlType::List => {
            let options: Vec<String> = control.options.iter().map(|o| o.title.clone()).collect();
            let ids: Vec<String> = control.options.iter().map(|o| o.id.clone()).collect();
            let selected = control.selected.map_or(0, |at| at as usize);
            item.choice(options, selected, move |lumenna: &mut Lumenna, _, at| {
                if let Some(id) = ids.get(at) {
                    send(lumenna, &sends, id, ControlMove::Set);
                }
            })
        }
        ControlType::Button => item.open(move |lumenna: &mut Lumenna, ui| match &sends {
            ControlSends::Shell(id) => shell_button(lumenna, ui, id),
            sends => send(lumenna, sends, "", ControlMove::Pressed),
        }),
        ControlType::Text => Item::new(key, control.value.clone()),
    }
}

fn send(lumenna: &Lumenna, sends: &ControlSends, value: &str, how: ControlMove) {
    for event in control_event(sends, value, how) {
        lumenna.send(event);
    }
}

/// What a settings page's button leaves to the reader: a file to read, pairing, a backup now, a
/// folder chosen.
pub fn shell_button(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, id: &str) {
    match id {
        "back-up" => lumenna.send(ShellEvent::Key("back-up".to_owned())),
        "pair" => crate::devices::open(lumenna, ui),
        "import" | "restore-backup" => ui.pick(Picker::file().extensions(&["json", "lumenna", "zip"]), |lumenna: &mut Lumenna, ui, path| {
            let Some(path) = path else { return };
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    lumenna.send(ShellEvent::Settings(SettingsEvent::Import { name, bytes }));
                }
                Err(error) => ui.message(lumenna_app::words::could_not_read(&path.display().to_string(), &error.to_string()), Some(crate::state::MESSAGE_TIME)),
            }
        }),
        // A folder setting (`backup-dir`): chosen, and set to the folder chosen.
        key => {
            let key = key.to_owned();
            ui.pick(Picker::folder(), move |lumenna: &mut Lumenna, _, path| {
                if let Some(path) = path {
                    lumenna.send(ShellEvent::Settings(SettingsEvent::Set { key: key.clone(), value: path.display().to_string() }));
                }
            });
        }
    }
}
