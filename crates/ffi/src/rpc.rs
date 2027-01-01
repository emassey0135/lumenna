//! The app over JSON-RPC, for a client that cannot link it: Emacs.
//!
//! The host's server opens a session at a client's first `app.*` call ([`Apps`]), over the
//! client's own store connection, and drops it with the connection. The session is an [`App`],
//! as every native shell has, each of the client's windows or buffers a screen of it: the client
//! sends what the person did (`app.send`, ShellEvent as its serde shape) and every turn comes
//! back as a `lumenna/turn` notification, the view and its lines worded in English in the
//! client's clock (`app.clock`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use base64::Engine;
use boltffi::export;
use lumenna_app::screen::ScreenChange;
use lumenna_app::speech::{self, Formats as _};
use lumenna_host::Lumenna;
use lumenna_host::rpc::{AppSession, Notify};
use lumenna_records::{LumennaError, Syntax};
use lumenna_records::proposals::TimeStyle;
use serde_json::{Value, json};

use crate::{App, Device, Locale, Shell, ShellEvent, Turn};

/// Makes the Claude Desktop extension that runs the `lum` beside this app, and says where it is, for
/// the shell to open with Claude Desktop (`ShellWords::claude_desktop_opening`, `claude_desktop_unopened`
/// where nothing took it).
///
/// # Errors
///
/// If there is no `lum` beside the app, or the extension cannot be written: the sentence to say.
#[export]
pub fn claude_desktop_extension() -> Result<String, LumennaError> {
    lumenna_host::claude_desktop::write_for_the_app().map(|file| file.display().to_string())
}

/// The app for each client that asks for it.
pub struct Apps {
    /// What this device says it runs, in pairing.
    pub platform: String,
    /// What this device is called, when a client's app keeps it in sync: a `lum rpc` of the
    /// client's own, which then holds the endpoint once paired, as every app does, and serves
    /// the profile's address while it does, as the holder must. None inside a process whose own
    /// service syncs, the daemon or a desktop app.
    pub keeps_in_sync: Option<String>,
}

impl lumenna_host::rpc::Apps for Apps {
    fn open(&self, lumenna: Arc<Lumenna>, notify: Notify) -> lumenna_host::Result<Box<dyn AppSession>> {
        let device = Device::over(lumenna);
        let clock = Arc::new(English::default());
        let app = App::new(&device, self.platform.clone(), Arc::clone(&clock) as Arc<dyn Locale>, Arc::new(Notifying(notify)))?;
        match &self.keeps_in_sync {
            Some(device_name) => app.serve_commands("lum rpc".to_owned(), device_name.clone()),
            None => app.in_front(false),
        }
        Ok(Box::new(Session { app, clock, _device: device }))
    }
}

/// The number `name` among `params`, a place in what is drawn in text.
fn cell(params: &Value, name: &str) -> Result<usize, String> {
    let given = params.get(name).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
    given.map(|n| n.min(1000)).ok_or_else(|| format!("no {name}"))
}

/// One client's app.
struct Session {
    app: App,
    clock: Arc<English>,
    _device: Device,
}

impl AppSession for Session {
    fn call(&self, method: &str, params: &Value) -> Result<Value, String> {
        let screen = || params.get("screen").and_then(Value::as_u64).map_or(Ok(0), |n| u32::try_from(n).map_err(|e| e.to_string()));
        Ok(match method {
            "send" => {
                let event = params.get("event").cloned().ok_or("no event")?;
                let event: ShellEvent = serde_json::from_value(event).map_err(|e| format!("not an event: {e}"))?;
                self.app.send_on(screen()?, event);
                Value::Null
            }
            "close" => {
                self.app.close_screen(screen()?);
                Value::Null
            }
            "view" => {
                let screen = screen()?;
                json!({ "view": self.app.view_on(screen), "lines": self.app.lines_on(screen) })
            }
            "still" => Value::Bool(self.app.is_still()),
            // Every fixed word the client draws, asked for once: in Title Case unless `capitals`
            // says "Sentence", for a device that is `device` ("Computer" unless it says).
            "words" => {
                let given = |key: &str, default: &str| params.get(key).cloned().unwrap_or_else(|| json!(default));
                let capitals: lumenna_app::Capitals =
                    serde_json::from_value(given("capitals", "Title")).map_err(|e| format!("not capitals: {e}"))?;
                let device: lumenna_app::words::ThisDevice =
                    serde_json::from_value(given("device", "Computer")).map_err(|e| format!("not a device: {e}"))?;
                serde_json::to_value(lumenna_app::words::shell_words(capitals, device)).map_err(|e| e.to_string())?
            }
            "tick" => {
                self.app.tick();
                Value::Null
            }
            "in_front" => {
                self.app.in_front(params.get("in_front").and_then(Value::as_bool).unwrap_or(true));
                Value::Null
            }
            // The clock the client says times in: its words, and the sentences the core composes
            // whole.
            "clock" => {
                let twenty_four = params.get("twenty_four").and_then(Value::as_bool).unwrap_or(false);
                self.clock.twenty_four.store(twenty_four, Ordering::Relaxed);
                let style = if twenty_four { TimeStyle::TwentyFourHour } else { TimeStyle::TwelveHour };
                self.app.send(ShellEvent::Clock(style));
                Value::Null
            }
            // What could go at the cursor of a line the client has open outside quick add: a
            // filter. At keystroke rate, so straight from the store.
            "complete" => {
                let text = params.get("text").and_then(Value::as_str).unwrap_or_default().to_owned();
                let cursor = params.get("cursor").and_then(Value::as_u64).and_then(|c| u32::try_from(c).ok()).unwrap_or(0);
                let syntax: Syntax = params
                    .get("syntax")
                    .cloned()
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(|e| e.to_string())?
                    .unwrap_or(Syntax::Filter);
                let completions = self.app.complete(text, cursor, syntax).map_err(|e: LumennaError| e.message().to_owned())?;
                serde_json::to_value(completions).map_err(|e| e.to_string())?
            }
            // The day, week, month, quarter or year the screen shows, drawn in text so many cells wide:
            // asked for by a client while it shows one, so no turn carries it.
            "drawn" => {
                let drawing = self.app.drawing_on(screen()?);
                let width = cell(params, "width")?;
                serde_json::to_value(drawing.map(|drawing| lumenna_app::sketch::sketch(&drawing, width))).map_err(|e| e.to_string())?
            }
            // A block dragged from one row of that to another, and whether it is moved there or made longer
            // or shorter by it. It is named, since what is at a place may be another by now.
            "dragged" => {
                let drawing = self.app.drawing_on(screen()?);
                let block = params.get("block").and_then(Value::as_str).ok_or("no block")?;
                let (row, to) = (cell(params, "row")?, cell(params, "to")?);
                let dropped = drawing.and_then(|drawing| lumenna_app::sketch::dropped(&drawing, block, row, to));
                let sent = dropped.and_then(|(grip, moved)| Some(ShellEvent::MoveBlock { block: moved.block?, grip, start: moved.start, end: moved.end }));
                let moves = sent.is_some();
                if let Some(event) = sent {
                    self.app.send_on(screen()?, event);
                }
                json!(moves)
            }
            // A file to read in, by its path: what comes of it, a question among it, is the app's, as
            // when a shell hands it the file.
            "import" => {
                let file = params.get("file").and_then(Value::as_str).ok_or("no file")?;
                let bytes = crate::read_file(file.to_owned()).map_err(|error| error.message().to_owned())?;
                let name = std::path::Path::new(file).file_name().map_or_else(|| file.to_owned(), |name| name.to_string_lossy().into_owned());
                self.app.send_on(screen()?, ShellEvent::Settings(lumenna_app::SettingsEvent::Import { name, bytes }));
                Value::Null
            }
            other => return Err(format!("no app method called '{other}'")),
        })
    }
}

/// Each turn, as the client's notification.
struct Notifying(Notify);

impl Shell for Notifying {
    fn turn(&self, turn: Turn) {
        let files: Vec<Value> = turn
            .files
            .iter()
            .map(|file| json!({ "name": file.name, "kind": file.kind, "data": base64::engine::general_purpose::STANDARD.encode(&file.bytes) }))
            .collect();
        // Told apart from what else is said, for a client that reports a refusal its own way.
        let refused = turn.described.changes.iter().any(|change| matches!(change, ScreenChange::Refused { .. }));
        (self.0)(json!({
            "screen": turn.screen,
            "seq": turn.seq,
            "view": turn.view,
            "lines": turn.lines,
            "said": turn.said,
            "refused": refused,
            "files": files,
            "notices": turn.notices,
            "background": turn.background,
            "opening": turn.opening,
            "windows": turn.windows,
        }));
    }
}

/// The client's locale: the core's own English, in the clock it last asked for.
#[derive(Default)]
struct English {
    twenty_four: AtomicBool,
}

impl English {
    fn formats(&self) -> speech::English {
        speech::English { twelve_hour: !self.twenty_four.load(Ordering::Relaxed) }
    }
}

impl Locale for English {
    fn time(&self, hour: i8, minute: i8) -> String {
        self.formats().time(hour, minute)
    }

    fn date(&self, year: i16, month: i8, day: i8, with_year: bool) -> String {
        self.formats().date(year, month, day, with_year)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_says_a_time_in_either_clock_and_a_date_with_its_weekday() {
        let english = English::default();
        assert_eq!(english.time(14, 30), "2:30 PM");
        assert_eq!(english.time(0, 5), "12:05 AM");
        english.twenty_four.store(true, Ordering::Relaxed);
        assert_eq!(english.time(9, 5), "09:05");
        assert_eq!(english.date(2026, 10, 20, false), "Tuesday 20 October");
        assert_eq!(english.date(2027, 1, 1, true), "Friday 1 January 2027");
    }
}
