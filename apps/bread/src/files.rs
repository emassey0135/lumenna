//! Files the app leaves to save (a backup, an export), saved where the person chooses in the
//! reader's own storages, through the reader's own file picker (the stock editors').

use bread_ui::{Ctx, Picker};
use lumenna_app::SaveFile;

use crate::state::{Lumenna, MESSAGE_TIME};

/// Asks where to save `file`, named as the app names it, and saves it there.
pub fn save(ui: &mut Ctx<Lumenna>, file: SaveFile) {
    // The reader's Save As keeps the name's extension (a backup's, an export's).
    ui.pick(Picker::save(file.name.clone()), move |_: &mut Lumenna, ui, picked| {
        let Some(path) = picked.path else { return };
        let path = path.display().to_string();
        // Whole or not at all: a full storage leaves the file it would have replaced as it was.
        let said = match lumenna_ffi::save_file(path.clone(), file.bytes) {
            Ok(()) => lumenna_app::words::saved(&path),
            Err(error) => error.to_string(),
        };
        ui.message(said, Some(MESSAGE_TIME));
    });
}
