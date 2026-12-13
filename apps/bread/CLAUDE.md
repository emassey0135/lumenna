# Lumenna for the braille readers

Lumenna (`lumenna/`, a submodule: its root `CLAUDE.md` holds what every part of Lumenna shares) for
HumanWare braille readers running Cellshock's Bread runtime: the NLS eReader 3.1.0 and the Braille
Reader 2.6.0 models (Mantis Q40, Chameleon 20, BrailleOne, Brailliant BI 20X and 40X). Never only
the eReader: the Mantis has a QWERTY keyboard and no braille keys, and displays are 20 or 40 cells.

**This repository is private** because bread-ui, bread-app and bread-sys (LibreBraille) and Cellshock
are. When Cellshock is public, `app/` moves into Lumenna as `apps/bread/`, a member of its workspace.
Until then nothing from here, or naming Cellshock or the Bread runtime, goes into Lumenna's public
repository: core changes the app needs go there in the readers' terms ("a HumanWare braille reader").

- **`app/` is the crate, beside the submodule, never over it**: Cargo took Lumenna's crates for this
  workspace's while its root sat above them, and found none of the fields they inherit.
- **A shell and nothing else**, as every Lumenna app: the Crux app (`lumenna-ffi`, linked as Rust as
  the Windows and GTK apps link it) decides; this lays its view out on bread-ui's screen stack.
  Turns come on the app's thread and are handed to bread-ui's through its `Sender` (`state.rs`).
- **Dialogs are BTSpeak's way** (`dialogs.rs`): the core's `DialogShown` asked with the reader's
  modal `confirm`, `ask_line` or `choose`, or the reader's form worked live (bread-ui's
  `LiveForm`): each change sent through `control_event` as it is made, as Orbit's dialog sends it,
  held until the core describes it (`Lumenna::held`), and the form kept in line with the core's
  description, so a refusal stays on it among its lines; the confirm row presses the default
  button. A refused save asks it again, on what the core kept. Lines (a task's notes) are an
  action row on the form (bread-ui's `Field::button`, bread-app-runtime 0.4-5): Enter opens the
  firmware's full-screen editor over the form, which keeps their line breaks, and the form stays
  as the person left it; the form's own line is one line. A dialog's other buttons (neither its
  default nor its cancel) are action rows too. Settings pages are rows committing as they
  change.
- **The menu key is the core's `menu_bar_on_row`**, the row in hand's actions first. Letters are
  pressed as `key_help::letter_press(KeyDevice::Reader, …)` says and run through `Event::Letter` on every
  row. Key help is the core's (`key_help`), worded for a reader.
- **A line cannot complete as it is typed** (the firmware's text field hands over only the confirmed
  line), so a quick-add or filter line that ends in a name begun is offered what would finish it
  once entered (`complete.rs`, the core's `typing::ends_unfinished`), as BTSpeak's last pass does.
  No editor of our own.
- **What the app says after the person's own action is a timed message on the display**; a
  reminder due is the notification centre's question with its alert (first answer opens Lumenna at
  it, Exit dismisses); one offering nothing but Dismiss (a summary of missed reminders) is a toast, told by
  the core's buttons and never by a missing Snooze, since a timer run out has none but its Stop Timer;
  a sync says nothing.
- **It is a daemon**: started at boot, looking for reminders every half minute whether in front or
  not, taking the hourly automatic backup. It never wakes a sleeping reader.
- **The store is `/opt/var/lib/lumenna/profile`** (Entware's tree, on the user partition), which
  removing the package leaves; `LUMENNA_PROFILE` names another.

## Tests

`app/src/tests`: the shell over a real store on a fake reader (`tests/reader.rs`, bread-ui's `Native`
kept as the firmware would show it), events in as the firmware sends them, then what the reader
shows, as Lumenna's own flow tests are. No firmware is needed, so they run in this repository's CI
(`.github/workflows/ci.yml`, with clippy), the LibreBraille crates fetched over HTTPS with the
read-only token in the `LIBREBRAILLE_TOKEN` secret. The firmware itself (bread-uitest) is
bread-ui's and Cellshock's to test, not this repository's.

## Building and trying it

```
cd app && breadpkg build          # on the Mac: breadpkg, cargo-bread, nightly with rust-src and llvm-tools, Zig, cargo-zigbuild
cargo clippy --all-targets && cargo test   # on Linux (bread-sys's stub library does not build on macOS)
```

cargo-bread rebuilds std for the readers' FPU (no NEON, no d16-d31) and refuses a program that uses
them; ring's NEON code, which it runs only after checking the CPU, is `checked-simd` in `Cargo.toml`.
The program needs the runtime's run path (`build.rs`). `app/package.yaml` is the breadpkg recipe: its
pipeline runs `cargo bread build`, its menu step registers the app with bread-menu (`app_id`, an
allocated activity), and its boot step starts it at boot. bread-menu's launcher passes the activity,
name and D-Bus name (`BREAD_ACTIVITY`, `BREAD_APP_NAME`, `BREAD_SERVICE`), which `Options::from_env`
reads. Install with `opkg install`;
the menu row appears after a reboot. The app's log is `/tmp/lumenna.log`.
