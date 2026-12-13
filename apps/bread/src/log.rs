//! What the shell decided, one line each, in `/tmp/lumenna-shell.log` on the reader (a RAM disk,
//! gone at the next boot): the app's turns, the dialogs and messages shown, the screens pushed and
//! closed. The app's own stderr goes to the console, where nothing reads it.

use std::io::Write;

const PATH: &str = "/tmp/lumenna-shell.log";

/// Above this the log starts again, so a reader left running never fills its RAM disk.
const LIMIT: u64 = 512 * 1024;

pub fn log(line: impl AsRef<str>) {
    if std::fs::metadata(PATH).is_ok_and(|m| m.len() > LIMIT) {
        let _ = std::fs::remove_file(PATH);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(PATH) {
        let _ = writeln!(file, "{} {}", jiff::Timestamp::now().strftime("%H:%M:%S%.3f"), line.as_ref());
    }
}
