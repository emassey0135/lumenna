//! Adding Lumenna to Claude Desktop: what the apps' button says, and what the extension
//! (`lumenna_host::claude_desktop`) says of itself where Claude Desktop shows it.

/// The settings button that does it, by its `id` (`fields::SettingsButton`).
pub const BUTTON: &str = "claude-desktop";

/// Its name, Title Case.
pub const TITLE: &str = "Add to Claude Desktop";

/// The extension's one setting, a check box, off until the person turns it on.
pub const ALLOW_CHANGES: &str = "Allow changes";

/// What that check box does.
pub const ALLOW_CHANGES_HINT: &str = "Lets Claude add, edit, complete, plan and time your tasks. Each change can be undone, \
    but for erasing permanently, which Claude has to ask you about first. While this is off, Claude only reads.";

/// What the extension is, as Claude Desktop shows it before adding it, `carried` where it holds a
/// `lum` of its own rather than running the app's.
#[must_use]
pub fn about_the_extension(carried: bool) -> String {
    let updates = if carried {
        "This extension carries Lumenna's command-line program and is updated only by installing a newer one. The Lumenna app's \
         settings can add one that is updated with the app instead."
    } else {
        "This extension runs the command-line program that comes with the Lumenna installed here, so it is updated with it."
    };
    format!(
        "Claude reads your tasks, your day and its time blocks, says what to work on, and proposes how to plan or replan the day. \
         With {ALLOW_CHANGES} on, it can also change them.\n\n{updates}\n\nYour tasks stay on this computer and the devices you \
         sync with, but what Claude reads of them goes to Anthropic with the conversation."
    )
}

/// Said once Claude Desktop is given the extension.
#[must_use]
pub fn opening() -> String {
    "Claude Desktop is opening. It asks before it adds Lumenna.".to_owned()
}

/// Said where nothing took the extension, `this_device` as the shell calls it: "this PC".
#[must_use]
pub fn unopened(this_device: &str) -> String {
    format!("Claude Desktop did not open. If it is not on {this_device}, it can be had from claude.ai/download.")
}

/// Why the Mac's app makes none while it runs from where it was downloaded.
pub const MOVE_THE_APP_FIRST: &str = "Move Lumenna to the Applications folder and open it from there first: Claude Desktop \
    needs it to stay where it is.";

/// Why there is no extension to give it: the program it would run is not there, as in a build
/// that carries none.
#[must_use]
pub fn no_lum(path: &str) -> String {
    format!("There is no command-line program at {path} for Claude Desktop to run.")
}
