# The GTK app

Read when working in `apps/gtk/`. The root `CLAUDE.md` holds what every part of Lumenna shares; this is what is easy to get wrong here.

`apps/gtk/`: Rust over `gtk4-rs`, binary `lumenna-gtk`, drawn from the Crux app:
`lumenna-ffi` as an rlib (`App` and `Device`, as the Mac runs them), with `lumenna-app` for
the view model's types and how every line reads and `lumenna-records` for the records it is
made of. It names neither `lumenna-host` nor a connection of its own to the store.

- **No word is GTK's own** (`crate::words()`, the core's `ShellWords` in Title Case on a
  computer, taken once; `crate::command_title` for a command's name; the functions beside it
  for a word with parts): this app adds only mnemonics, the "…" of a button that asks, and
  GNOME's sentence case for a label (`sentence_case`). A word missing goes in `ShellWords`
  (`crates/app/src/words.rs`, after its `// GTK's.` comment), never here.
- **The app's turns go to GTK's main thread** (`model.rs`, `glib::MainContext::invoke`) and
  are taken in order (`window::take`): the screens draw, then what the turn says is said, on
  the status line of whichever of its windows is in front. The screens: the task list and the
  Blocks list (`tasks.rs`, one list for every listing), the sidebar (`sidebar.rs`), the day
  (`day.rs`), the details (`detail.rs`), the block form (`block_form.rs`), the proposals
  (`proposal.rs`), Settings with the Devices page and pairing (`settings.rs`, `pairing.rs`), a
  reminder list (`reminders.rs`) and quick add (`quick_add.rs`). In a list and
  the day alike (`actions::connect`) a move sends `Focus`, every one, since the last turn drawn may
  be from before the move ahead of it; Space, Delete and Enter send `KeyOn` with the row's key
  (`Item::key`, never the task's `row.id`: Upcoming can hold a task twice); its menu and Left and
  Right (the row's Collapse and Expand, `Tree::connect_fold`, `Item::expanded`) run the row's action. The
  app's "Expanded" or "Collapsed" after a fold the tree asked for is not said (`QUIET_FOLD`):
  the tree item reports its state. The one form the app hands back is a task's details.
- **A window is a screen of the app's** (`windows.rs`), each an `App` with a `Model` of its own; all are on GTK's one
  thread. `windows::app()` is the one what runs now is for: whoever waits (a dialog's future, a timeout) keeps
  the window it began in (`within`, `kept`, `later`), or what it does next would be done in whichever is in front,
  and a dialog's own signal (its closing) runs in its window's (`windows::owner`, `Owner::run`), which may have gone.
  `window::take` takes a turn to its screen's window. The menu bar's items are the application's, so they are
  named for the window in front, again as another comes there. The first hides as it closes; the rest go for good.
- **The sidebar is the app's places** (`view.sidebar`, `sidebar_held`): a move opens a place
  and then holds the row (`Hold(Side::Sidebar, …)`: opening one puts its list's own row in hand),
  focus coming in with no move made holds it again, and focus coming into the main list hands
  commands back to that list's (`Sidebar::left`); a row's actions are held there, so a change
  made there lands there. The middle pane follows the app's place (`window::follow_place`) as
  the app holds it now, since a turn made before the person last went somewhere still names
  where they were. The window opens before the places come, so the first drawn take focus
  from their empty pane. A place is
  the same place while its `id()` is, never its whole value: a renamed one keeps its list, which
  is only called by its new name, with focus and a filter being typed left alone, and two projects
  of one name are two places. The details' Project choices are held by the core's `Choice::id` for the same.
- **A command that goes somewhere is the app's** (a place, a day's move, New Block: `Key(id)`),
  and focus goes into the list when `view.went` goes up (`App::draw`), wherever it was, but not
  from a toolbar button, which is pressed again. A reminder's block (`ShowBlock`) does not count
  it, and moves focus itself.
- **The place shown's own actions are a toolbar over the middle pane** (`toolbar.rs`,
  `view.screen_actions`): a box with the toolbar role named by `ShellWords::screen_actions`
  ("Commands"), a button each in the core's order and title, insensitive where not `enabled`,
  "…" after one that `asks`. A button is sent as `Key(id)`, but a `shell` one (the filter, Key
  Help), which runs as the window's command. It is one Tab stop, between the places and the
  filter: only the button last used is focusable, and Left, Right, Home and End are ours, as
  the ARIA toolbar has it. **Its buttons go on to another row where the pane is too narrow**
  (`toolbar::Rows`, a layout manager of its own): in one row they pushed the details out of the
  window. libadwaita's `AdwWrapBox` is 1.7's, above the 1.5 the AppImage is built on. F6 passes it (from it, F6 goes to the view, Shift+F6 to the places).
  The buttons are made again only when the ids change; otherwise relabelled and resensitised in
  place, so focus stays. The day and the Blocks list have no buttons of their own beside it, and
  the menu bar still holds every command.
- **The filter is shown where the core offers it** (`filter` among `screen_actions`; at first
  `screen_action_ids` for the place, before its view comes): not the trash, History or Blocks.
- **The day is the app's** (`view.day`, `lines.day`, `lines.day_title` as the window's
  title). Its own actions are its heading row's (the summary) and the Day menu's, sent as
  `Key(id)`, going to Today first from another place.
- **The details are the app's** (`view.details`): each field is sent as `Details(Field)` and
  refilled from the app. Focus coming into them sends `Details(Show)`,
  so they keep their task while the person works there. Their words are `details_words`, what
  they say of the task `DetailsView::lines` (a read-only line each under About), and their
  buttons, after Save, the task's `primary` offered actions, the same button relabelled (Mark
  Done, Mark Not Done); Actions… opens every action it offers, as a row's menu does. The Task
  menu sends its command to them (`KeyOn(ActingOn::Details, id)`) where focus is in them, and is
  named by their `commands`; in the sidebar the place in hand's (`KeyOn(ActingOn::Held(…), id)`), and
  anywhere else `Key(id)`, the row in hand's. No item is greyed: a disabled action would silence
  its key too, which then could not say why not.
- **The block form is a window the app opens and closes** (`view.block_form`): every field
  the core's form has for its purpose is made once, and shown or hidden as the app lists them
  (Until while it repeats). A refusal is told once, and again when `view.refusals` goes up.
- **A field being typed in is written only once the app is still** (`fields.rs`, the details' and
  the block form's alike, and quick add's line): before then a turn can come from typing a moment old. Until then it is
  left and looked at again every 50 ms (`App::draw_forms`), then takes what the app holds, a
  change made elsewhere among it. Another task's fields are all written at once, focus in them or
  not. A field's value is `DetailsView::value` and `BlockFormView::value`, by its key.
- **Replan from Now and Plan the Day are a window the app opens and closes**
  (`view.proposal`): a new proposal (`shown` moving) is a new list of check boxes whose first
  takes focus. What the app says while it is open is said on its own status line
  (`proposal::say`), the first held until the window is in front. An overrun's Replan button
  sends `Due(ReplanFiring)` with its firing: the app opens today with Replan from Now and
  dismisses the warning once something is replanned, so other devices stop showing it.
- **A reminder list is a dialog the app opens and closes** (`view.reminders`), named as
  `view.reminders_title` names it; its buttons are titled from `offered`; its rows' actions are held there
  (`KeyOn(Held(Side::Reminders, …))`), and focus goes to a reminder just added, or to Add Reminder
  once the last is removed.
- **Quick add is a window the app opens and closes** (`view.line`): each keystroke is
  `Typing(Text)`, a completion chosen `Typing(Choose)`, Add `QuickAdd`; a refused line stays,
  told once. The filter's completion asks `App::complete` at keystroke rate.
- **Focus moves only when `view.landing` goes up** (`tree::Landing`, shared by every list; or
  once a list gone to from a key has rows), and only if focus is in the list or nowhere; a
  rebuild for a sync or a minute puts the selection back without moving focus.
- **The app's open question is asked as it comes, by its number** (`asking.rs`,
  `Asking::number`): one answered here and still open waits until the app is still (polled
  every 50 ms), since it stays open while the write is under way; refused, the refusal is said
  and it is asked again, a line starting from `Asking::typed`. A pick with nothing to offer says
  `nothing_to_choose`. An answer to a question the app has closed since (a launch from outside
  goes elsewhere, perhaps to a question of its own) is dropped and what is open now asked. A key a row
  lacks is the app's to refuse; nothing here words a refusal.
- **The clock setting reaches the app's thread as a number** (`clock::Locale::twelve`, kept
  from GSettings' change signal): the app's `Locale` (`clock::Formats`) is called off the main
  thread, where a `gio::Settings` cannot go. A change sends `Clock` again, so the core's whole
  sentences follow it. Only a time and a date are written here (`speech::Formats`); "Today",
  "Tomorrow" and when to give the year are `speech::Spoken`'s, which `clock::Locale` wraps.
- **What reads the store at length runs off the main thread** (`crate::off_main`, GIO's
  blocking pool, answered back on it): Back Up Now, the look for reminders due, and every
  search the desktop asks for at each keystroke, whose D-Bus call is answered once it is done.
- **A control turned off while focus is in it hands focus on first** (`prompts::set_sensitive`):
  GTK 4 leaves focus nowhere then (`gtk_root_set_focus` with none). Apply while the store
  works and pairing's buttons go to Cancel; a details button to the title.
- **Syncing and the command surface are the app's** (`in_front(true)` for as long as it runs,
  `serve_commands`): it syncs once the device list shows another device, and serves the
  socket only while it syncs, so an unpaired app holds no endpoint and `lum rpc` answers
  itself (`test_commands.py`). Quit takes it out of the front first, which stops serving, then
  syncing. The automatic backup is the device's (`Device::back_up_if_due`), on a thread.
- **Settings are the app's** (`view.settings`): the pages are those the app lists here
  (`SettingsView::pages`, their titles, buttons, captions and settings in order; no About, which
  the menu bar has), each control made from the setting's description with this app's mnemonics
  (`settings::MNEMONICS`); a toggle or choice is
  `Settings(Set)` as it changes, a line `Settings(Type)` as typed and `Set` when left. The
  Devices page sends `Devices(Show)` as it is shown, its rows held there
  (`Hold(Side::Devices, …)`). Pairing is a dialog over `view.devices.pairing`: Find a
  Device and Wait with a Code are on while the view's `waiting` allows. The words are asked about
  once for each `number`, the answer naming it (`PairEvent::Answer`), opening on the no, which
  Enter gives; when they go by themselves the question is closed and answers nothing, focus going
  back where it was, so what is under it is left as it is meanwhile. Cancel while a pairing runs gives it up and then closes.
  Its tests pair with `lum pair` by code and never press Find, which would look on the network.
  An export's file is chosen first, then the app's `SaveFile` written there, whole or not at all
  (`lumenna_ffi::save_file`), Settings closed since or not, each format to its own; Back Up Now is
  the device's. What the store as a whole offers (`SettingsView::offered`: Erase Everything
  Deleted) is a button each after Import or Restore, in its `title`, libadwaita's
  `destructive-action` where destructive, handed back with `ActOn(ActingOn::Settings, …)`; its
  question is asked over Settings. The core's `offered_caption` is a `caption` label under them
  (not `dim-label`, which loses contrast) and each button's description, for Orca.
- **Opening at sign-in is the app's background setting** (`autostart.rs`,
  `BackgroundKind::DesktopSignIn`): this profile's XDG autostart entry. The app is told at
  start whether it is there; a turn's `background` makes or removes it (`window::take`). The
  UI tests give each session its own `XDG_CONFIG_HOME`, so none writes the desktop's
  autostart folder. **In a sandbox (`crate::sandboxed`, a Flatpak) it is the Background
  portal's**, which a sandbox's own autostart folder never reaches: asked over the window with
  the core's reason (`BackgroundWords::asking`), and since the portal never says whether it is
  on, the app keeps the choice granted in the sandbox's configuration. At each start while that
  says on it asks again (`renew`), which asks the person nothing once allowed, keeps the
  portal's command current, and is the one reading of the value: refused, as when the person
  turned it off in the desktop's settings, the record is forgotten and the setting told it is
  off. A portal that cannot be reached changes nothing.
- **The Flatpak** (`flatpak/dev.emassey0135.Lumenna.yml`, GNOME 51, `lum` beside the app,
  `data/…metainfo.xml` for app stores) is for a repository of our own: it fetches crates, and Rust
  through rustup, as it builds, which Flathub refuses (the SDK's rust-stable extension lags
  the workspace's `rust-version`). Its store is the sandbox's, `~/.var/app/<id>/data/lumenna`;
  its tray serves without a well-known name (`disable_dbus_name`), which a sandbox cannot own.
  `flatpak-builder` needs `--disable-rofiles-fuse` where FUSE mounts are refused (a VM's
  shared folder). `release.yml` builds its bundle in Flatpak's own container (GNOME 51) on each
  architecture's runner, installs it, and has `lum` add a task in the sandbox; uninstalling it
  there wants a session bus, which a CI container lacks, and the container goes anyway. The
  image's `/var/lib/flatpak` is a volume of the job's, since on the image's overlay updating a
  runtime it installed fails ("Invalid cross-device link").
- **The AppImage** (`release.yml`'s GTK job), the release beside the Flatpak. No tarball: the
  AppImage is the program alone with GTK inside, and `install.sh` is for a checkout.
  `linuxdeploy`'s GTK plugin gathers GTK 4 and libadwaita into the AppDir, `appimagetool` packs it with the static runtime, which needs no
  FUSE 2, in zstd at level 19 with 1 MiB blocks (42 MB; its own settings made 45, and xz's 38
  starts slower). Built on Ubuntu 24.04, it needs glibc 2.39 (Ubuntu 24.04, Debian 13, Fedora 40 and
  later); older systems have the Flatpak. The job starts it under `xvfb-run` with
  `--background` and requires it still running, its store made. The tools run as AppImages
  themselves, so the job sets `APPIMAGE_EXTRACT_AND_RUN`. Not yet: its updater.
- **Run from an AppImage, the first window shown offers the applications menu, once**
  (`appimage.rs`, the core's `launch::menu_entry_words`): on yes, the desktop entry the build was
  made with (`include_str!`), every `Exec` naming the AppImage by its own path (`$APPIMAGE`, not
  the program inside, whose mount is gone once it stops), its actions with it, a `TryExec` so the
  entry hides while the file is gone, and `X-Lumenna-AppImage=true`; written to
  `~/.local/share/applications` with the icon from the AppDir's hicolor theme, as `install.sh`
  does, beside KRunner's runner and the search's D-Bus service naming the AppImage (not GNOME
  Shell's provider: see the search below). The answer is kept in `~/.config/lumenna/applications-menu` (`added` or `declined`), so
  it is never asked again; a failed write keeps nothing, and is offered again. Once added, each
  start writes the entry again when it no longer says what it would (the AppImage moved, or a
  newer one lists other actions), only if it is still the AppImage's own: one the person removed
  stays gone, and one `install.sh` or a package wrote is never touched, nor offered over. Only
  the usual profile's copy offers, since the entry is named by the plain identifier; one in
  `--background` offers when its window is first shown. This entry is what the shortcuts portal
  needs for an unsandboxed app. The autostart entry names the AppImage too
  (`appimage::program`). Once the AppImage an entry of its own names is gone, a start that is
  not an AppImage (a checkout's build) takes away the entry, KRunner's runner, the service and the
  answer (`forget_if_gone`): the entry hid itself, but KRunner went on starting a missing program.
- **Links into Lumenna** (`x-scheme-handler/lumenna` in the desktop entry, whose `Exec` takes `%u`)
  come as an argument by themselves and go the launch shortcuts' way. So does a calendar file opened
  with Lumenna (`text/calendar`), as an address or a path, handed on by its whole path and read by the
  copy that shows it (`lumenna_ffi::from_outside`).
- **The launch shortcuts are the desktop entry's actions** (`data/….desktop`, `Exec=lumenna-gtk
  --launch <id>`, kept as `launch_shortcuts()` says by a test of the core): `--launch <id>`
  (`profile::Arguments::launch`) is sent as `ShellEvent::Launch(id)` with the window shown
  (`window::launch`), on a first start once the window is up, and from a later start through
  the running copy's `app.launch` action (a string), which the second process activates over
  the bus after `register` finds it remote, then ends. `install.sh` rewrites every `Exec`,
  actions included; the Flatpak installs the entry as it is, and `flatpak build-export` rewrites
  every group's `Exec` to `flatpak run --command=lumenna-gtk …`, the manifest's `command`, with
  the arguments kept. `test_launch.py` starts the app with one and starts it again with another.
- **GNOME's calendars and contacts** (`device_data.rs`, `Device::read_apps_with`) come from Evolution Data
  Server over the session bus, with no library: its names carry a version (`Sources5`, `Calendar8`,
  `AddressBook10`), so each is found by its prefix among the names that can be started, and a desktop with
  none has no such calendars offered (`Abilities`). A calendar is handed over as the server's own
  iCalendar with its time zones, a contact as its vCard (`people_in`): nothing here reads either. Each is opened once
  and kept open with a view, whose signals say what changed. The Flatpak asks to talk to those names.
  **The UI tests have configuration, cache and data folders of their own** (`tests/ui/headless.sh`), so none ever
  reads the calendars of whoever runs them.
- **The desktop's search is the core's** (`search.rs`, `records::search`): GNOME Shell's
  `org.gnome.Shell.SearchProvider2` and KRunner's `org.kde.krunner1`, objects on the app's own
  bus connection (`/dev/emassey0135/Lumenna/SearchProvider` and `/KRunner`), registered as it
  starts up, before its name is answered on. Both answer from `Device::search_results` in its
  order and words: a result's `title` is its name, its `line` the shell's description and
  KRunner's subtext; KRunner's relevance falls from 1 down the core's order, every match a
  possible one (category 30). Activating a result (`ActivateResult`, `Run`) sends
  `Launch(document.launch)`; the shell's own Launch Search shows the window. The shell names
  results by identifier alone, so what was found is kept (`FOUND`) for its `GetResultMetas`.
  Their files are `data/`'s `…search-provider.ini`, `…krunner.desktop` (installed as
  `krunner/dbusplugins/<id>.desktop`) and `….service`, a session D-Bus service that starts the
  app with `--background` to answer when it is not running. **GNOME Shell reads providers only
  from the system's data folders** (`collectFromDatadirs('search-providers', false)`:
  `XDG_DATA_DIRS`, never `~/.local/share`), so only the Flatpak, whose exports are among them,
  gets the GNOME provider; `install.sh` and the AppImage install KRunner's runner and the service,
  which KRunner and the bus read from `~/.local/share`, and leave GNOME's out. Only the usual
  profile's copy owns the name the files give; `test_search.py` asks another profile's by its own.
- **No widgets on Linux**: GNOME has no desktop widgets, and KDE's are QML plasmoids, outside
  GTK; so the glance (`records::glance`) has no client here. The ways in from outside are the
  desktop entry's actions, the desktop's search, the tray and the shortcuts from anywhere.

- **Every list is a `GtkListView` that says it is a tree** (`tree.rs`). `GtkTreeView`
  exposes no rows to AT-SPI in GTK 4, and a list view with `TreeExpander` reports a flat
  list. So the view has `AccessibleRole::Tree`, the list item is not focusable, and a
  `TreeExpander` with `AccessibleRole::TreeItem` is, given its level and position in
  `bind`. Left and Right are ours, and `ListTabBehavior::Item` makes Tab leave the tree
  rather than go through every row. Every list is one, the Devices list and the chooser
  dialog's included; a `GtkListBox` has no such setting. A row the app marks `heading` (a
  section, a day of Upcoming) is bound to a `TreeExpander` made with `AccessibleRole::Heading`
  instead, its content moved across (a role is fixed as a widget is made). Type-ahead is ours too
  (`Tree::type_ahead`): letters typed within a second are one prefix, one letter again steps
  on, and a space only partway through a prefix, so a pause gives Space back to the row's
  action. A row's `description` (`Item::description`) is how a choice's reason reaches Orca,
  after its name.
- **GTK gives AT-SPI a tree item's level from 4.16, and its position and set size from
  4.22.** Below 4.16 (Ubuntu 24.04, Debian 13) a row says "level 2" in its text where the
  level changes against the row shown before (`lines::levels`, as the project drop-down's
  description too); position is left to the platform. Decided at
  run time; `LUMENNA_LEVEL_IN_TEXT=1` forces it for tests. CI runs the UI tests on Arch, so
  the native path is what it covers by default.
- **Space, Delete and Enter are the core's keys** ("toggle", "delete", "open", what `keys::what_runs` names), in every list, the sidebar, a reminder list and
  the devices, each sent with its row (`KeyOn`). **Every command is the window's action
  `win.<id>`** for each of `keys::COMMANDS` (`App::command`): a row's or the day's is handed on
  as `Key(id)` (the day's going to Today first), the rest are this window's own. The menu bar is
  `keys::menus` (`menus.rs`), made once, since GTK reads it only as the window is made, an item
  replaced where it stands when `ViewModel::commands` renames it (Mark Not Done, Delete), never while the
  bar is open; its accelerators are the shared keys, plus GNOME's own for Properties and help; the
  mnemonics are `menus::MNEMONICS`. The tray is `keys::tray`, with the timer's control
  (`Device::timer_control`, read every two seconds off the main thread) before its separator,
  named as the core reads it (`glance::control_line`: "Stop Timer, Essay, 12 minutes left"), and
  Pause Timer over it while one runs,
  given to the tray again whenever that line changes. No key runs Erase Permanently: a trashed task's menu
  offers it, and so does the Task menu's item, which has no accelerator. A menu's item, folding, a details button and
  Add Reminder send the row's action in short with `ActOn`. The question it asks is asked over
  the window it came from.
- **A dialog's buttons are GNOME's order**: Cancel first and the default, the answer last
  and a verb (`Question::Text.yes`, a pick's action title, a form's Save). A yes-or-no
  question puts the safe answer where Cancel would be (`prompts::yes_or_no`). Alerts are
  `AdwAlertDialog`, a destructive answer drawn as one. It lays its answers side by side or
  stacked as they fit, and Tab follows the layout, so tests `tab_to` a button by name. Its
  message is a nameless Tab stop ("scroll pane") that libadwaita makes focusable once shown;
  making it unfocusable loses focus altogether, so it stays.
- **libadwaita 1.5 is the floor** (Ubuntu 24.04), for `AdwAlertDialog` and `AdwAboutDialog`.
  Not used, by what Orca says: `AdwShortcutsDialog` (1.8) reads its items by title alone,
  never their keys, so the keyboard help (`help.rs`, from `lumenna_app::keys`) is a tree of
  ours; `AdwPreferencesDialog` drops each entry row's hint, opens a page only on Space, and
  does not say which page opened; a toast is announced as "A toast appeared: …" beside the
  status line. `AdwApplicationWindow` does not show a menu bar, which is how commands are
  found here.
- **Orca does not say a tree item's checked state**, so a done task says "completed" in its
  text.
- **Focus into a row waits for the row's widget**, which does not exist until GTK lays the
  list out. `Tree::move_to` retries each frame until it lands. `scroll_to(FOCUS)` also
  does not move focus into a list from outside it, so `land` grabs it too; and a rebuild
  takes focus out of the list for a moment, so a tree that had focus before one still
  counts as having it. `App::say` waits behind it (`tree::when_settled`): Orca reads an
  announcement as a message, and a later focus change cuts it off. A list destroyed before it
  landed lets go of the wait (`tree::Moving`), or nothing would be said again.
- **Announcements are `gtk_accessible_announce` from the window**, not from a label: one
  from a label in Settings never arrives.
- **GTK's accessible names need help**: a mnemonic check box keeps the underscore in its
  name (`prompts::check`); a button is named by its text whatever label it is given;
  read-only text is a non-editable entry, since a label named by the label above reads as
  that name.
- **Settings' tabs are a `GtkStackSwitcher`, not a notebook**, in a column beside the page: every page's name in
  a row was wider than a small screen, where a drop-down then cannot open. A notebook keeps focus
  itself, so Orca reaches its tab bar as an unnamed "grouping". Only the current tab is
  focusable, so the row is one Tab stop; the arrows and Ctrl+Tab/Page Up/Down are ours.
- **GTK adds "Alt+" and the mnemonic to a menu item's key shortcuts**, after whatever the
  property holds, so Orca reads "Control+N Alt+N". Alt+N does nothing; the letter alone works
  in an open menu. Only dropping the mnemonic removes it.
- **A text view keeps Tab**; `prompts::leaves_on_tab` steps it out of the focus chain.
- **A short list is a tree sized to its rows** (`Tree::fit`), hidden when empty. A list box
  in a scroller makes the scroller a nameless Tab stop, and making the scroller
  non-focusable breaks Tab for the whole page.
- **A day or a time has GTK's own picker beneath its line** (`pickers.rs`), filling it: a
  `GtkCalendar` for a block's day and Go to Day's, for a pointer alone (a named group out of
  the focus chain: GTK 4 gives AT-SPI its month and year buttons and none of its days), and,
  since GTK has no time picker, two spin buttons, hours and minutes, for a block's start and a
  time setting, each described by `picker_words` after the line's name where a page has
  several. Not a named group: Orca says a group's name twice going into a spin button. Orca
  says "Text unselected" after a spin button's value as it comes in (GTK selects its text on
  focus and then sets it); neither a non-editable spin button (its arrows then say nothing)
  nor clearing the selection on focus stops it. A setting's clock is applied when it is left,
  as its line is.
- **Orca says "opens popup" on every entry** (GTK reports a text field's context menu) and a
  field's mnemonic letter before its hint ("A A time, such as 9am"): both Orca's and GTK's own.
- **Dialogs are futures** (GTK 4 has no blocking `run`). While a popover menu is open,
  `window::spawn` waits for it to close, so a dialog is not mapped under a closing menu.
- **The pointer counts in a row's menu only as it moves** (`window::only_as_it_moves`): GTK gives its place
  again at every layout of the window, and the item under it takes focus, so a pointer left resting there
  undid the arrow keys.
- **A keyboard context menu opens when its keys are let go**: a popover opened on
  Shift+F10's press is closed by the releases.
- **Reminders are `GNotification`s** (`reminders.rs`), so GNOME Shell shows them and Orca
  reads them as it reads any other; their buttons and opening are application actions
  (`app.reminder-answer` with the button's id and the firings it answers, `app.reminder-open`),
  which reach the app with its window closed. The buttons are the core's in its order
  (`due::arrived`'s `Due::buttons`), each what `Device::answer_reminder` does, which says it and
  deals with the reminder on every device; Replan alone opens a screen
  (`DueEvent::ReplanFiring`). One dealt with elsewhere is taken away at the next look
  (`Device::reminders_dealt_with`). The
  summary of what was missed is one notification (`reminders-missed`) with the core's Dismiss,
  which dismisses every firing it stands for. Opening a task's reminder is
  the app's `Launch("task:<id>")`, a block's `ShowBlock`.
  It asks `Device::deliver_reminders` every five seconds while another process gives them
  (`elsewhere`), and every 20 once it gives them itself. The UI tests stand in for the shell with a
  notification server on the private bus (`harness.Notifications`), started before the app,
  which picks its backend at the first notification.
- **`LUMENNA_NOW`** (a local date and time, `clock::pinned_now`) pins the now proposals
  (`PlanFrom`) and reminder delivery (`clock::pinned_instant`) pass the core, for tests of the
  rest of a day at any hour.
- **The core words a whole sentence in `Locale::style()`**: the desktop's clock setting,
  else whether the locale's own time says 13:00 as 13.
- **One instance per profile** through GApplication's bus name, tagged per profile.
  `--no-shortcuts` leaves the shortcuts from anywhere to another copy; the UI tests pass it.
- **First focus on an expandable row says "expanded" twice**: GTK reports the new
  accessible object's initial state as a change.
- **An address is opened only once the desktop is known to have something for it**
  (`window::something_opens`): GTK opens through the portal wherever there is one, sandbox or not,
  and the portal puts up a window of its own for an address nothing takes, so trying one and going
  on to the next never gets to the next. The tests' desktop has one app for addresses, a browser
  that writes down what it was opened with (`headless.sh`).
- **The global shortcuts go through the GlobalShortcuts portal**, which knows an
  unsandboxed app only by an installed desktop entry (`install.sh`, or the AppImage's own), so it is always asked
  under the app's own identifier. Without the portal, on X11 (Xfce, GNOME before 48), the same
  keys are grabbed on the root window over an X connection of the app's own (x11rb), Caps Lock
  and Num Lock either way. The tray (`ksni`) waits quietly for a host; GNOME has none without
  an extension.
- **A colour is a dot before a row's text** (`Item::swatch`, `tree::swatches`): a
  `Presentation` box styled `.swatch-<name>` from the core's palette, the light or dark value
  by libadwaita's `StyleManager::is_dark`, restyled as that changes; the row's name is its
  text alone. The block form's Colour is a drop-down of the core's options, as Kind is. **An
  emoji is drawn after it** (`Item::emoji`, `tree::Emoji`): a widget of ours that lays its text
  out and paints it in `snapshot`, with the presentation role and no text to give, never a
  `GtkLabel`, whose text a tree item's name can take in from its content. The forms' Emoji is a
  line, filled by GNOME's picker (Ctrl+.).
- **What the desktop entry and the metainfo say of Lumenna is the workspace's**
  (`[workspace.metadata.lumenna]`): `data/metadata fill` writes their name, description, icon,
  licence, developer, links and a release for the version as they are installed (`install.sh`,
  the Flatpak's build, the AppImage job), and `metadata get version` names the bundles. The files
  as committed say the same but the release, which `records`' metadata test holds them to; so a
  version bump is Cargo.toml's line alone. POSIX `sh` and `awk`, since mawk is Ubuntu's.
  About is `words::metadata` too.
- **The icon** (`data/icons`, an SVG and PNGs drawn from it) goes into the user's hicolor
  theme with `install.sh`; a build run from the checkout adds `data/icons` to the icon
  theme's search path (`icons_here`).
- **The drawing** (`timeline.rs`, `ViewModel::drawing`) is two canvases of the app's own, what stays put
  and what scrolls, painted as `lumenna_app::paint` lays it out, over the list or beside it by an
  `AdwBreakpointBin`. It is a presentation to a screen reader, and `can_focus` is off for the whole of it:
  a `GtkScrolledWindow` takes focus from Shift+Tab whatever its `focusable` says. A gesture denied ends
  as if let go of, so what was dragged is forgotten first. A test presses it by where the list is
  (`Keyboard.point`, `drag`), since nothing of it is in the accessible tree.
- **What a pane asks for at least is what its neighbour loses**: two buttons side by side in the details
  once left the list 188 pixels. A row of buttons whose words are the core's goes one over the other.
- **Where a turn's file goes is `files.rs`'s**: an export asked for from Settings to the file chosen there, a
  page to print opened in the browser from `~/.cache/lumenna/printing` (its own folder, a day kept), and
  anything else asks where with the desktop's save dialog, which is the portal's window and not the app's.
  Outside a sandbox the browser is opened by `gio`, since `gtk::FileLauncher` asks which app first.
- **UI tests** (`tests/ui/`, Python): `apps/gtk/tests/ui/run` starts a private runtime
  directory, D-Bus session, headless mutter and accessibility bus, presses keys through
  mutter's RemoteDesktop API and reads AT-SPI. **The runtime directory must be private, and
  made before the bus**: a run in the desktop's own `/run/user/<uid>` replaces the desktop's
  accessibility socket, leaving every app started afterwards without a screen reader.
  `ORCA=1` runs Orca too. A new window takes well over half a second to show in the
  headless compositor: wait with `Session.wait_for_window`.
- **`apps/gtk/test-container.sh`, on a Mac, runs the UI tests in a throwaway Linux container** of
  OrbStack's: this checkout, uncommitted changes too, each test file in a session of its own, all
  at once: some two minutes, and twenty seconds for one test (`test-container.sh
  test_tasks.TaskListTest.test_…`). `ORCA=1` as above. Ubuntu 26.04's GTK 4.22, where CI has Arch's.
- **What hooks do here** is `src/hooks.rs`: notifications through `GApplication`, and any program, but in a
  Flatpak none, since only the right to talk to `org.freedesktop.Flatpak` would let one start, which opens the
  whole system. A program run from the AppImage is not given the AppImage's own library folders.
