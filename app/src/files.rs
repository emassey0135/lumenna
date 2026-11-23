//! Files the app leaves to save (a backup, an export), saved where the person chooses in the
//! reader's own storages, through the file picker.

use bread_ui::{Ctx, Picker};
use lumenna_app::SaveFile;

use crate::state::{Lumenna, MESSAGE_TIME};

/// Asks where to save `file`, named as the app names it, and saves it there.
pub fn save(ui: &mut Ctx<Lumenna>, file: SaveFile) {
    let extension = file.name.rsplit_once('.').map(|(_, ext)| ext.to_owned()).unwrap_or_default();
    let picker = if extension.is_empty() { Picker::save(file.name.clone()) } else { Picker::save(file.name.clone()).extensions(&[extension.as_str()]) };
    ui.pick(picker, move |_: &mut Lumenna, ui, path| {
        let Some(path) = path else { return };
        if let Err(error) = std::fs::write(&path, &file.bytes) {
            ui.message(lumenna_app::words::could_not_save(&path.display().to_string(), &error.to_string()), Some(MESSAGE_TIME));
        }
    });
}
