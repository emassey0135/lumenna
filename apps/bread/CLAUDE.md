# Lumenna for the braille readers

Read when working in `apps/bread/`. The root `CLAUDE.md` holds what every part of Lumenna shares.

Lumenna for HumanWare braille readers unlocked with [Leaven](https://git.librebraille.org/LibreBraille/leaven)
(once called Cellshock), whose embedded Linux HumanWare named Bread: the NLS eReader 3.0.1 and 3.1.0
and the Braille Reader 2.6.0 models (Mantis Q40, Chameleon 20, BrailleOne, Brailliant BI 20X and
40X). Never only the eReader: the Mantis has a QWERTY keyboard and no braille keys, and displays are
20 or 40 cells. It is drawn in the reader's own widgets through LibreBraille's crates (bread-ui over
bread-app over bread-sys), on the Bread SDK's runtime (`bread-app-runtime`, from
[bread-sdk](https://git.librebraille.org/LibreBraille/bread-sdk)), all at git.librebraille.org.

**Nothing of the readers' firmware goes into this repository**, in any form: no firmware image,
root filesystem or HumanWare binary or library, nor anything taken out of one (disassembly, the
toolkit's layouts), nor the NLS voices, keys or anything that gets around NLS's DRM. LibreBraille's
own recipes pin firmware by hash and offset, never by its bytes. What the app needs of the firmware
is the SDK's to reach.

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
- **The menu key is the core's `menu_bar_on_row`**, the row in hand's actions first, holding what
  applies now (`braille::offered_now`), and on one of Home's own actions nothing done to a row
  (`braille::off_the_rows`). The app shows a task's details here only while its form is open, so
  with no row in hand they are closed (`DetailsEvent::Close`) as a turn comes, or a command of the
  menu's would act on a task shown nowhere. Letters are pressed as
  `key_help::letter_press(KeyDevice::Reader, …)` says, send what `key_help::letter_event` says and run
  on the row they were pressed on (`ActingOn::ScreenAction` for one of Home's own actions, where
  Space with D is refused), as Enter does (`KeyOn`), on every list: a row gone since it was
  drawn says so, never acting on the next. Settings' pages and buttons have theirs too. Key help is
  the core's (`key_help`), worded for a reader.
- **The reader's cursor follows the app's row in hand in every list** (`Lumenna::land`, `List`): the
  place's, Home's, a reminder list's, the devices' and the reminders due's, each by its own count of
  landings, as its screen comes to the front and as a turn moves it. A new list screen says which it
  is (`Lumenna::show` in `on_top`), what it drew (`drawing`), the person's moves (`moved`) and that it
  closed (`left`). bread-ui puts the cursor only on a row drawn already, so a row the same turn made
  is landed on again once drawn.
- **A form's field says its hint on the menu key** (`LiveForm::actions`), the reader's form having
  nowhere else for one; a line asked alone has it in its label.
- **The clock is Lumenna's own `clock` setting**: the SDK gives an app the reader's language but no
  clock setting. One never set is set to 12-hour at the first start (`clock.rs`); times and dates
  are the core's English (`speech::English`).
- **A line cannot complete as it is typed** (the firmware's text field hands over only the confirmed
  line), so a quick-add or filter line that ends in a name begun is offered what would finish it
  once entered (`complete.rs`, the core's `typing::ends_unfinished`), as BTSpeak's last pass does; so
  is a block's task filter on its form.
  No editor of our own.
- **What the app says after the person's own action is a timed message on the display**; a
  reminder due is the notification centre's question with its alert (first answer opens Lumenna at
  it, Exit dismisses); one offering nothing but Dismiss (a summary of missed reminders) is a toast, told by
  the core's buttons and never by a missing Snooze, since a timer run out has none but its Stop Timer;
  a sync says nothing. The app says each reminder due as well and leaves a `Notice` for it, which are
  both left out here (`state.rs`): the question or the toast has said it. A list has no title on a
  reader, so what a filter found is a message; pairing's words are asked once for each new
  `PairingView::number`, on a form of our own (`devices::ask_words`) since only the person closes a `confirm`: it closes,
  answering nothing, once they are taken back, before the message saying why (a form closed under it would take it
  away). `devices::answer`, the one place that sends `Answer`, sends the number shown. Every screen pushed over the
  devices gives up a pairing there, as leaving them does (`devices::covered`). This reader's code opens in the viewer (`document`), to be read a letter at a time, and the other
  device's is typed uncontracted, whatever braille the person types. The devices screen's
  own letters (`button_letter`: Sync Now's, `find` and `wait`) press from any of its rows.
- **It is a daemon**: started at boot, looking for reminders every half minute whether in front or
  not, first back over the last day for what came due while it was off, and at the first look and
  hourly for an automatic backup. It never wakes a sleeping reader, nor keeps one awake: it takes no
  wake lock and sets no alarm.
- **It syncs behind other apps, from boot, unless that is turned off** (`background.rs`): the core's
  `background` setting as `BackgroundKind::ReaderSync`, kept in the profile's `device-settings`
  (`Device::syncs_behind`), on where it was never set. `App::in_front` is told `foreground ||
  syncs_behind`, so turned off, syncing stops as another app comes to the front. A choice that cannot
  be written is said (`BackgroundEvent::Failed`) and changes nothing. Reminders are given either way.
- **Nothing is said or shown over the app in front but a reminder due**: a list or a screen changed
  behind is drawn as Lumenna comes back (the runtime's), and what the app said meanwhile is kept until
  then (`Lumenna::unsaid`), each sentence once, but for a reminder's dismissal at its question.
- **A reminder dealt with elsewhere takes its question back** (`due::withdraw`): the question is
  closed, and the no it then answers is not the person's. Only the one on the display closes, so those
  waiting behind it are closed again as each is answered and at each look (`close_withdrawn`); never
  one more than sixty questions old, which the runtime has forgotten and refuses, ending the app.
- **No search, controls, launch shortcuts, widgets or assistants**: the firmware has no search across
  apps, no controls or shortcuts outside an app, and no assistant to give them to.
- **The store is `/opt/var/lib/lumenna/profile`** (Entware's tree, on the user partition), which
  removing the package leaves; `LUMENNA_PROFILE` names another.
- **The program is `lumenna-bread`**, since the Windows app's is `lumenna` in this workspace;
  package.yaml installs it on the reader as `lumenna`.
- **Linux alone**: bread-sys links a stub of `libbread-app.so` it builds with the C compiler, as a
  shared library, so the workspace's tests leave this crate out on macOS and Windows
  (`--exclude lumenna-bread` in CI's `rust` matrix).

- **A hook's notification is a toast of LibreBraille's** (`Hooks`, `src/state.rs`), over whatever app is in
  front; one shown before the app's screens are up is lost. Its programs run one at a time.

## Tests

`src/tests`: the shell over a real store on a fake reader (`tests/reader.rs`, bread-ui's `Native`
kept as the firmware would show it), events in as the firmware sends them, then what the reader
shows, as Lumenna's own flow tests are. No firmware is needed, so they run with the workspace's on
Linux. Whether syncing may run is `App::may_sync`; no test pairs a device, so none reaches the
network. The firmware itself (bread-uitest) is bread-ui's and the Bread SDK's to test, not Lumenna's.

## Building and trying it

```
cd apps/bread && breadpkg build   # on the Mac: breadpkg, cargo-bread, nightly with rust-src and llvm-tools, Zig, cargo-zigbuild
cargo clippy -p lumenna-bread --all-targets && cargo test -p lumenna-bread   # on Linux
```

cargo-bread (`cargo install --git https://git.librebraille.org/LibreBraille/bread-app.git
cargo-bread`) rebuilds std for the readers' FPU (no NEON, no d16-d31), keeping the symbols the
workspace's release profile would strip, and refuses a program that uses them; ring's NEON code,
which it runs only after checking the CPU, is `checked-simd` in `Cargo.toml`. The program needs the
runtime's run path (`build.rs`). `package.yaml` is the breadpkg recipe: its pipeline runs
`cargo bread build`, its menu step registers the app with bread-menu (`app_id`, an allocated
activity), and its boot step starts it at boot. bread-menu's launcher passes the activity, name and
D-Bus name (`BREAD_ACTIVITY`, `BREAD_APP_NAME`, `BREAD_SERVICE`), which `Options::from_env` reads.
Its version is the workspace's with the package's own release after it (`0.1.0-11`), raised for every
package built from a change, so opkg upgrades it; `records`' metadata test holds the rest of it to
the workspace's. Install with `opkg install`; the menu row appears after a reboot. The app's log is
`/tmp/lumenna-shell.log`.
