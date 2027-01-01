# Lumenna

A cross-platform task manager and day planner: Todoist's model (projects, labels,
priorities, subtasks, recurrence, quick add) joined to Structured's timeline of time blocks.
The defining feature is that **tasks are assigned to blocks repeatedly across multiple
sittings** until they are done.

`ROADMAP.md` lists what is still to build, with the decisions already made about it.

This file holds what every part shares. Each app, and each crate with rules of its own, has a
`CLAUDE.md` beside its code with what is easy to get wrong there: `apps/*/CLAUDE.md`, and
`crates/app`, `core`, `host`, `parse`, `store` and `sync`. Read the one for the code being
changed before changing it.

`AGENTS.md` is for the agents of other makers that review a change (`codex review --commit <sha>`,
or `--base master`): it sends them to these files and says what weighs most, and holds no rule of
its own.

## Standing decisions

- **Rust core, native UI per platform.** Native controls are what give real screen-reader
  accessibility; a cross-platform toolkit does not.
- **The core owns every rule.** An app words what the core returns and decides nothing
  else. A rule kept in eleven apps drifts eleven ways.
- **Automerge is the source of truth**, stored as change chunks in SQLite. Any SQLite read
  model is a rebuildable index, never truth.
- **Peer-to-peer sync over Iroh.** No server sees the data. Pairing is one mechanism, word
  comparison on both devices, for everything a person does; a token made ahead stands in place of the
  words only for a device nobody is at.
- **Accessibility is architectural, not a pass at the end.**
- **No platform is a cut-down version of another** because it shipped later.

## Workspace

```
crates/core/    domain model, queries, mutations, row projection. No I/O, no Automerge.
crates/parse/   quick-add and filter parsers, and the completion they share.
crates/store/   Automerge documents + the SQLite file they live in.
crates/records/ what a person is told, as records built from a snapshot alone: rows and their
                actions, questions, forms, the listings, the day, what a pick offers, the
                proposals, the words. No store.
crates/import/  the files other task managers export, and calendars' (.ics, and one followed: `feed`): told apart by what they
                hold, read into one shape, and what that makes of a store as it stands. Pure: no store, no words said
                but its notices.
crates/print/   a day, a week, a month or longer on paper: one HTML page, or braille for an embosser.
crates/host/    the command surface: the `Lumenna` object, one method per operation, over the
                store; re-exports records under the paths it always had.
crates/app/     the Crux app: the screens' state (place, row in hand, folding, the question
                open) as events in and view models out; every write an effect. No host. Also
                how every line reads (`speech`, `lines`), the shared keyboard table (`keys`),
                flat rows as a tree (`outline`) and device wording (`devices`), for every app.
crates/bridge/  the app beside its store: Crux middleware answering the app's store effects.
crates/ffi/     the app for the Apple apps, Android and BTSpeak through BoltFFI, and for Windows
                and GTK linked as Rust: `App`, its turns, and `Device`, the store for what runs
                without the screens. The web's is apps/web/core, through BoltFFI too.
crates/sync/    Iroh endpoints, the document sync session, and pairing.
apps/cli/       `lum`, `lum rpc` for clients that cannot link Rust, `lum mcp`, and `lum assist`.
apps/powershell/ the PowerShell module: a cmdlet per assistant operation, over one `lum rpc`,
                for Windows PowerShell 5.1 and PowerShell 7.
apps/btspeak/   the BTSpeak app, in Python, over the app in-process (crates/ffi).
apps/emacs/     the Emacs client, in Elisp, drawing the Crux app over `lum rpc` or the profile's
                socket, a screen per buffer.
apps/android/   Jetpack Compose over the Crux app's Kotlin bindings: the phone (app/), Wear OS
                (wear/), the HIMS BrailleSense 7 (braillesense/), the Orbit Speak and Player (orbit/),
                which draw no Compose and speak for themselves, what those two share (braille/: the
                dialog controller among it), and what every app shares (shared/); and the unofficial
                Orbit and BrailleSense SDKs (orbit-sdk/, braillesense-sdk/), each the device itself,
                depending on nothing of Lumenna's: git submodules, each its own repository under
                Apache-2.0 (github.com/emassey0135/orbit-sdk, …/braillesense-sdk). Clone with
                `--recurse-submodules`, or `git submodule update --init` in a checkout made before.
apps/apple/     the iOS, macOS and watchOS apps over the Crux app's Swift bindings, Shared/
                between them.
apps/windows/   the Win32 app, over the Crux app (crates/ffi, linked as Rust).
apps/gtk/       the Linux app, GTK 4, drawn from the Crux app.
apps/bread/     the HumanWare braille readers' app (unlocked with Leaven), over the Crux app (crates/ffi,
                linked as Rust) in the readers' own widgets through LibreBraille's bread-ui.
apps/web/       the web client: the core in WASM (core/), TypeScript and React Aria over it.
```

## The command surface

`crates/host` is every operation, once, typed. `Lumenna` holds the open store; its
methods take text identifiers and plain records and return records (`lumenna_records`:
`types.rs`, and `actions.rs`, `form.rs`, `fields.rs` and `words.rs` named below). The CLI
calls it, `lum rpc` serialises what it returns, and the bridge answers the Crux app's writes
with it; `Device` (`crates/ffi`) exports what runs without the screens over BoltFFI. No JSON
crosses the FFI.

- **Every returned record carries `announcement` and `notices`** (the `Announced` trait).
  The announcement is one composed sentence, and only because the core wrote it: an
  `Edit`'s description or a quick-add readback. Rows stay components (`role`, `state`,
  `title`, `value`) because speech and braille assemble them differently.
- **Composed phrases are the core's, as parts**: `PlanBlock::details`,
  `PlanAssignment::details` and `DeviceView::status`, built in `words.rs`. An app adds its
  own time format and title and joins the parts as its screen reader wants; it never
  composes them itself.
- **A time of day goes out as `HH:MM`, for the app's clock.** A task row's `due` is words
  without the time ("due tomorrow") and `due_time` the time, which each app says as its
  platform's setting has it.
- **Every row's actions are the core's** (`actions.rs`): which apply now, in order, their
  spoken names, `destructive`, and the `Question` each asks (immediate, a confirmation, a line
  of text, a pick, a choice of answers, or the client's own form). What a pick offers is
  `Lumenna::choices`, so no client offers a task as its own parent or a wait that loops.
  `ActionKind` is generic across subjects so a key means one thing on every row (Delete is
  `Delete`), with `Subject` saying what it is done to. Only `Question::Form` is the client's:
  the task and block forms. Never decide in a client which actions a row has. A key pressed on
  a row without that action is the app's to refuse (`Run`, `RunDay`, `DetailsEvent::Run`), in
  `not_offered(kind, subject, …)`'s words.
- **A view's rows name their actions in short** (`lumenna_records::Offered`): kind, subject,
  title, sentence, destructive, primary, `other`, and `asks` (`Nothing`, `Something`, or
  `Form`, the shell's own). A list's rows name theirs by place in `ListView::offered` (each
  `Item::actions`); every other row in a view carries its own `offered`. Host records keep
  `actions` whole, for `lum --json` and RPC. A shell hands one back with
  `Event::ActOn(ActingOn, Offered)`, naming its row: `Row(key)` of the place shown, `Held(side,
  key)` in a side list, `Day`, `Details`, `Reminders`, `Settings`, or `ScreenAction` (one of the
  screen's own actions listed among rows, as on Home, which no row's command acts on). The app puts that row in hand, then
  runs its action as it has it now, or refuses one it no longer offers (`not_offered`) or a row
  gone (`no_longer_here`). A `Form` one is opened by the shell for the row's own record. A shell
  cannot send `Perform` (`ShellEvent` leaves it out): a whole action is the app's own, so
  nothing a shell holds can run against a record as it was.
- **What comes from somewhere else is taken in one way** (`core::external`, `Store::take_in`): a
  record whose source is only read refuses the person's change to what the source sets, in the
  core's words, and offers no action that would make one; everything else about it is theirs. **A
  form leaves out what the source alone sets** (`fields::task_form_in`, `its_sources`): a task's details
  say it as lines instead (`details::lines`), and a block's form says first whose it is
  (`BlockFormView::comes_from`). So a shell with a fixed layout draws a field only where the app's
  form has it, the title too. What a person goes on from is theirs though the source says it
  (`Sourced::goes_on`: which time round of a repeating task is next, how long a meeting went on), until
  the source says something new. No import or calendar writes records of its own.
- **A file another task manager wrote is the opposite** (`crates/import`): its records are the
  person's own from then on, and a file imported again adds what is not here and changes nothing
  that is. So each has an identifier worked out from the file's (`external::file_id`, **frozen**, as
  each reader's keys are), and what cannot be read is kept in the notes or a field, and counted.
  What has to be said of a file first (a column of a CSV no name tells, which way round its dates
  are) is the app's question, a pick (`Purpose::Import`, `ImportQuestion`): each choice's id is the
  answer `lum import --column` and RPC's `columns` take, and nothing is written before the last.
- **A calendar's file is neither** (`import::ics`, the host's `events.rs`): an event is told by a source
  that is not read-only (`"file"`), known by its `UID`, so the person changes the block as they like and
  one sent again after a change updates it, its notes beside what the person added to them; one called off goes to the trash, one day of a repeating
  event changes that day, and the person's own block come back is left alone. Taken in, it is the
  person's change, one undo (`Store::taking_in`, then `apply_recorded`).
- **A calendar followed is a record and a place** (`core::calendars`, `records::calendars`, `Place::Calendar`,
  under the sidebar's Calendars), synced like any other, and its events are blocks taken in by
  `take_in`, their `source` the calendar's identifier, worked out from its address without what is
  secret of it. **The address is this device's alone**, an account like any sign-in
  (`accounts/feeds.rs`), handed over like one: whichever devices have it read the calendar about hourly
  while they sync, one process at a time, and the rest have what they read. **Signing in to a server
  (CalDAV) follows every calendar the person has there** (`records::calendar_accounts`, which asks a thing
  at a time, each question the core's; `accounts/dav.rs`), and to Google or Microsoft in the person's own
  browser (`accounts/online.rs`), any made there later among them, but none they removed here: on a computer,
  whose browser comes back to a port of its own, and on a phone or tablet, or a braille
  device that runs Android, where the page comes back to the app (`Abilities::browser`, `Opening::back`, `Event::CameBack`, or `Event::Launch` where the platform
  hands it over as a link). Either gives the
  same sign-in, which any device it is handed to renews by itself, as the client it was made as
  (`Grant::client`). **Hiding one changes what every
  reader is given, never the store** (`leave_out_hidden`, in the host's `repaired`): no listing, plan,
  reminder or glance asks whether a calendar is hidden, and what compares with its source
  (`take_in`, undo, removing one) takes the store's own snapshot. A meeting two calendars have is one block
  (`ExternalRef::also`), there while either has it and is shown. A set is a name on each calendar
  in it, and showing only one hides the rest: there is no set apart from its calendars.
- **What a device's own apps hold is handed over as they have it** (`records::device`, `accounts/device.rs`,
  `Device::read_apps_with`): its calendars and its contacts' birthdays, followed as an account's are but with
  nothing to sign in with nor hand on, and Apple's Reminders, imported once. The Apple apps, Android's and GTK's
  (Evolution Data Server) have them; Windows, the web and the braille readers offer none. A shell gives neutral records (or
  iCalendar), decides nothing, asks its platform's permission only where it `may_ask`, and gives none where the
  person said no; `Abilities` says which it has. A watch hands over none: its calendars and contacts are its
  phone's, added there, and the Apple Watch signs in with nothing. A repeating event is on the days the platform has it on,
  whatever its rule alone would give.
- **A file opened from outside is read back and asked about first** (`Event::OpenFile`,
  `Lumenna::open_file`), whatever it is, since nobody says who sent it; one the person picks in Settings
  is not. An event added so is then shown on its day. A shell hands over the file's name and bytes and
  decides nothing (an app linked as Rust by `lumenna_ffi::from_outside`, a path being a launch), and
  offers itself for `.ics` beside the person's calendar, never in its place.
- **What a device signs in with is kept in one place** (`lumenna_host::accounts`), sealed under a key
  the platform's keychain holds: never in a document, whose history is for good, nor in an export or
  a backup. Another of the person's devices has one only by being handed it, device to device, where
  the person chose that (Use on Another Device). The device list says which accounts each device has,
  by name alone. No import, calendar or tool keeps a token of its own. Settings' Accounts page is the
  core's (`records::accounts`): a line each, and all that can be done with them as the page's `offered`.
- **A hook does something of the person's when something happens** (`core::hooks`, `records::hooks`, the host's
  `hooks.rs`, `lum hook`, Settings' Hooks page): kept on this device alone and never synced, exported or
  offered to an assistant, a link or an automation, since one that runs a program would run it for whoever can
  write a document. It runs after the change and can refuse nothing. **What happened is told by comparing the
  store with what the hook last saw**, so nothing that writes says so, and a new kind of change reaches hooks
  by being told apart there. A shell sets nothing up: the page's questions are the app's (`HookDraft`), and a
  shell gives only what its platform alone can do (`Hands`, `HookHands` over the FFI: notifications, the
  sandboxed Mac's scripts and shortcuts, a message to an Android app of the person's choosing, whichever it
  is) and says so in its `HookAbilities`; one that never calls `run_hooks_with` has no Hooks page (iOS, the
  watches, the web). What happened is often somebody else's words, an invitation's title: a program is told
  it in its environment (`LUMENNA_TITLE`) and as JSON on its standard input, never in its line, whatever the
  program: a shell, or whatever it hands its arguments to, could run it.
- **Two projects or labels of one name are told apart, and merged only when asked**: a project
  offers Merge Into only while another has its name (`Snapshot::namesakes_of`), its pick those
  others, each with what tells it apart; a label always does, one of its own name first
  (`merge_projects`, `merge_labels`). **Of two of one name the older identifier is kept, whichever
  was chosen** (but one from somewhere else over one made here, or the next fetch would make it again), so two devices merging the pair each way retire the same one, and it looks as the
  chosen one did (name, place, colour, emoji, weight, review), with what only the other had; an app
  goes on to the one still there, never to the one picked. It is a row's action, not a line of the Review: two projects
  under different parents may share a name and mean it, and a line would ask again for good.
- **What every client's forms share is the core's**, as free functions in `form.rs`:
  `task_fields`/`task_edit`, `block_fields`/`block_edit`/`new_block`, `parse_weight`, the
  `#"Home Office"` references. `task_edit` and `block_edit` hold only what changed: sending an
  unchanged field reverts a concurrent edit elsewhere. Notes changed go with what they were typed
  over (`notes_from`), so what another device did to them meanwhile is kept beside the typing. A
  client never keeps its own copy.
- **The forms' and screens' words are the core's** (`fields.rs`): `task_form()` and
  `block_form()` give each field's label, hint, example, control and options;
  `pairing_words(this_device, local)` every sentence and button of pairing; `proposal_words(kind)`
  Replan from Now's and Plan the Day's; `go_to_day_question`, `new_filter_questions` and
  `length_question` what the apps' own commands ask. A field marked `one_day` is what one day of
  a repeating block can change. A new block starts at `new_block_start(date)`. A day or a time a
  client offers its own picker for (`FieldKind::Date`/`Time`, a time setting, a question whose
  `Asking::day` is set) keeps the line first, the picker beside it filling it (ISO, `HH:MM`)
  and showing what is typed in the line, read by `Device::day_typed` and `time_typed`; what the picker says where the platform's control does not is `picker_words()`. A pick and a
  text question name their button (`yes`); "OK" is never the answer. A mnemonic or access key is
  the platform's to add; the words are not.
- **Each action has a `sentence` and a `primary`.** Capitals follow the platform: Title
  Case (`title`) on Apple, Windows, GTK and Emacs; sentence case (`sentence`, and
  `sentence_case()` for a fixed button or question) on Android, Wear OS, the web and BTSpeak,
  where every capital also costs a braille cell. A name keeps its capitals in either: an
  acronym, "I", and Lumenna's own ("About Lumenna"). A row shows its `primary` actions by itself
  and offers the rest a menu away; every client still offers every action.
- **Lines are joined in one order everywhere** (`lumenna_app::speech`), the clock and day
  words being the app's: a block "<start> to <end>, <title>, <details>"; a sitting "<title>,
  <details>"; free time "<title>, <details>, <start> to <end>"; now "<title>, <time>"; a
  cancelled day "<start>, <title>, <details>"; a block to pick "<day>, <start> to <end>,
  <title>"; anything else to pick "<title>, <detail>"; the day's heading "<day>. <summary>". A
  Blocks-list row is a task row: `due` ("every weekday") said with `due_time` ("at 9:00 AM"),
  then `value`. An empty listing says `Rows::empty`.
- **A setting describes itself** (`Setting::title`, `kind`, `options`, `syncs`, `hint`), and
  the priorities are `priorities()`: a settings screen or a priority picker builds its
  controls from them, never from a table of its own. **Which page a setting is on is the
  core's** (`settings_pages`, also `SettingsView::pages`): the pages in order with their titles,
  descriptions, captions and buttons, every setting on exactly one, so a new setting reaches
  every settings screen. A shell matches no key and keeps no page table: the page that is the
  devices screen says so (`SettingsPage::devices`), and the page a menu command opens is
  `keys::settings_page_of` (`settings_page_of`). **Which pages a device
  lists is the core's too**: `SettingsView::pages` holds only those with something on them here
  (a page's `keys` are the settings this device lists; General goes where the shell keeps nothing
  running and has its own clock), so a shell lists them all and filters none. What a shell can
  do is said once as it starts (`Event::Abilities`, `Abilities { files, backup_folder, own_about, links, maps, claude_desktop, calendars, contacts, reminders, draws, prints, browser, windows }`; one
  that never says keeps files, a folder of backups and an About, and opens maps on the web, and can do none of the rest): one that saves and picks no files (a watch) lists no exports,
  imports or restores (of Export and Import only What Was Deleted, to erase), one with no folder of backups (a browser) none of the backup schedule and
  folder settings, and only one that ships a `lum` (the Mac's direct download, Windows) Add to
  Claude Desktop. **About is the last page where a device has no About of its own**
  (`Abilities::own_about` false: a phone, a watch, the iPad, the web): a page of lines alone
  (`SettingsPage::lines`, `ShellWords::about_lines`: name, version, description, website, where to
  report a problem, publisher, licence, whose the braille tables are), with no setting and no button, which a shell draws as
  lines to read. A desktop keeps its menu bar's About, and a braille device and Emacs Home's, so
  the page is not listed there.
- **The task details' words are the core's** (`details_words`; `DetailsView::lines`, also
  `Lines::details`: the state, a rule the form cannot say, what it waits for, its history). The
  buttons a details pane shows by themselves are the task's `primary` offered actions, the rest a
  menu away.
- **Every other fixed word a shell used to write is the core's** too, and **a shell has them all
  in one record**, `lumenna_app::words::ShellWords`, asked for once as it starts in its capitals
  and as it calls itself (`shell_words(capitals, ThisDevice)` over the FFI and the web's core,
  `app.words` over RPC): its panes' and lists' names, its dialogs' buttons, its file dialogs'
  kinds with the extensions each admits, a row's hint, a keyboard help's headings, the words of quick add, the details, the
  file and folder dialogs, notifications and the shortcuts from anywhere, and what the device
  calls itself (`this_device`, what it says as `PairingAs`). A word with parts is a function,
  since it is said with them (`could_not_read(what, reason)`, `press_to_add(key)`,
  `reminders_for(name)`, pairing's `PairingView::matching`); what changes with what is shown
  comes with the view. That includes what only one shell needs today (BTSpeak's menus and file
  prompts, the web's folder backups and tab notices, a watch's placeholders): a shell writes no
  sentence of its own, a key it names being a part. A word a shell finds missing is added to
  the record, never written in the shell. **The one exception is a device SDK's own words**:
  what the device itself says, as its own apps say it, belongs to the SDK that speaks for the
  device and not to Lumenna (the Orbit SDK's `OrbitWords`: its fields' echo and cell names, its
  Editor's selection, T9's modes; the BrailleSense SDK's edit box, cell echo and role words), so
  another app on the device says the same, and the core holds none of them. What Lumenna says
  there (its key help, its menus) stays the core's. A sidebar entry says its
  own folding (`hidden`, `expanded`, `level`), as a list's rows and a pick's lines (`Line::level`)
  do; a list a shell narrows or cuts out itself takes its levels from `lines::levels(depths)`
  (`levels()` over the FFI), so no shell counts them. **No shell joins two of the core's words
  into a line either**: a setting's row is `SettingView::line` ("Clock, 24-hour"), pairing's
  title and intro `PairingWords::heading`, a proposal's title and announcement
  `ProposalView::heading`, a change's line and what its check box says as it changes
  `ChangeView::line` and `toggled`, and with its reason `ChangeView::read`, what does not fit
  `ProposalView::unfit_lines`, where pairing stands and its question about the words
  `PairingView::status` and `question` (and with none open `DevicesView::pairing_status`), a
  settings page's title with its description `SettingsPage::line` and with its caption `heading`,
  a dialog's control as a row reads it `ControlShown::line` ("Clock, 24-hour", a check by its
  state's word) and a choice with why it is offered `option_lines`, for a device whose settings
  are rows (BTSpeak; a device SDK that works a dialog itself says a control in its own roles), a list's name with its
  readback `ListShown::heading` (`screen::heading`, `list_heading`, for a list a shell names
  itself), a reminder list's title with its announcement
  `ViewModel::reminders_heading`, a proposal's Apply with its hint `ProposalView::apply_line`, a
  row's or item's name with the keys that press its letter `key_help::with_press`, the task's fields read rather than edited
  `DetailsView::field_lines` ("Priority: High"), parts of a prompt (a refusal before what is
  asked) `screen::prompt` (`prompt_of`), several things the app said in a row, each a sentence
  ended once, the last keeping its full stop, `screen::said_together` (`said_together`), a line with its level after it `lines::with_level`
  (`line_with_level`), with its folding too `lines::with_state` and `detail_with_state`, a
  dialog's title and the lines before its controls `DialogShown::prompt`, a key help's line
  `DeviceKey::line`, and About's lines `ShellWords::about_lines`, which a device with no About
  page of its own shows as a list of lines, never one sentence. Whether a line entered whole
  ends in a name begun, for a device whose line cannot complete as it is typed, is
  `typing::ends_unfinished` (and `put_in` the completion chosen). A shell drawing a dialog's
  controls (`lumenna_app::dialog`) takes them apart instead: a label and a value, a refusal as a
  line of its own.
- **What a block opens outside Lumenna is the core's, and the shell only opens it**
  (`Turn::opening`, each an `Opening`): Join Meeting (a web address, or a `tel:` number, which reads
  Call to Join) and Open in Maps are row actions like any other, and their answer is addresses, the
  best first, of the maps the shell said it has (`Abilities::maps`). A shell opens the first its
  platform has something for, by the platform's own way (its browser, a meeting's app, its dialler;
  a watch, which has no browser, on its phone, saying so), else says `unopened`. Nothing else is
  ever opened: a link comes from other people's invitations, so `core::outside` admits `https`,
  `http` and `tel` alone.
- **An event block is shared as an `.ics` file, the core's** (`store::export::ics::ics_event`,
  `ActionKind::Share`, letter s, events alone; Share This Day on a day of a repeating one): keyed by
  its own identifier, or what it came with, so one sent again updates itself; its times in the
  person's zone, travel and reminders left out, its notes only where the person says so. It
  arrives as a turn's file for `FilePurpose::Share`, which a shell gives to its platform's share
  sheet; where there is none (GTK, Emacs, the braille devices) it is saved like an export. Not
  offered where a shell keeps no files (`Abilities::files`).
- **What goes on paper is the core's, and the platform prints it** (`crates/print`, `records::paper`,
  `Key("print")`, `lum print`): a day, a week, a month, a quarter or a year, chosen in a pick that has
  what is shown first. It is one HTML page with real headings and tables, no script and nothing loaded
  from anywhere, every word in it escaped, since an event's are other people's; or a braille file (BRF)
  laid out as braille is, never made from the page, in the cells, lines and table of the Braille Files
  settings, a day or a week also to scale (`print::timeline`: a line to each half hour, a bar beside those a
  block lasts). Either is a turn's file, its `FilePurpose` saying where it goes: `Print` to the platform's own print
  dialog where it has one (`Abilities::prints`), `Keep` where the person says: the braille always, and the page
  where nothing here prints it. Both are offered wherever files are kept. The translator is let go of once the file is made: contracted braille
  takes some 23 MB while it is loaded, of a braille reader's 256.
- **Which fields a form shows can change as it is filled** (`FormField::shown_while`: a repeating
  block's, a timed one's, one with no time of day's): the app's form lists those shown now, so a
  shell draws what the view holds each turn, keeps focus where it was, and decides none.
- **What Lumenna is is said once** (`[workspace.metadata.lumenna]` in the workspace's
  `Cargo.toml`: name, description, version, homepage, issues, publisher, the identifier `id` in
  freedesktop's and Windows' capitals and `package_id` lowercase for Apple's bundles and Android's
  packages, with the licence from `[workspace.package]`): `records`' build reads it into
  `words::metadata()` (`app_metadata()` over the FFI), which `lum`'s about, the About boxes and
  the autostart entry say. The Apple apps read their version, name and bundle identifier from it
  as they build (`apps/apple/metadata.sh`), and Android's Gradle its version, name and package.
  Every other platform file that must say it ahead (the desktop entry and metainfo, the MSIX and
  Inno Setup, Android's Gradle files and strings, the web's package and manifest, the PowerShell
  module, BTSpeak's pyproject, the apps' crate versions) is held to it by `records`' metadata
  test: change it there, then each file.
- **Colours are the core's palette** (`lumenna_core::colour`, `records::colours`): eleven named
  colours, each with a value for a light background and one for a dark, both of 3:1 contrast.
  A project, label, saved filter or calendar takes one by its Colour pick (`colour_choices`, "No colour"
  first), a block by its form's choice; a name outside the palette is refused. What is drawn
  carries a `Swatch`: a client draws it beside the name in the platform's light or dark
  appearance, never in place of it, since the name is said and shown too. A stored name the
  palette lacks is said, not drawn.
- **An emoji is drawn, never said** (`lumenna_core::emoji`): a task, a block or a project wears
  one (`emoji`, a single grapheme the core checks, `colours::emoji_given` refusing anything else
  in its words), chosen with the platform's own picker through the forms' Emoji line and a
  project's Emoji action. What is drawn carries it apart from the line, as a swatch
  (`RowView`, `SidebarEntry`, `PlanBlock`, `PlanAssignment`, the glance's parts and
  `GlanceEntry::headline_emoji`); no `Line`, `text`, `braille`, announcement, glance sentence or
  details' `field_lines` holds it, and a change of it alone is said without it ("Gave project
  Work an emoji"). A shell
  draws it before the name, hidden from the screen reader; the CLI, Emacs and BTSpeak show none.
- **Terse announcements** (the synced `verbosity`, `terse` or `full`) leave out what the person
  knows already, never what the change was. Rows are components either way.
- **The Claude Desktop extension is made in one place** (`lumenna_host::claude_desktop`, a `.mcpb`):
  for the apps' button and `lum mcp bundle`, one that runs the `lum` installed, by its whole path;
  for the release, one that carries `lum`. An app opens the file it is given
  (`claude_desktop_extension`) with Claude Desktop, which asks, and never touches Claude Desktop's
  own settings. Its Allow changes box, off at first, reaches `lum mcp` as `LUMENNA_MCP_WRITES`.
- **Every assistant does what `lum mcp` does, from one table** (`records::assistant`): each
  operation's names, description, category, keywords, parameters and what it does to the
  store, run through one dispatcher (`Lumenna::assist`, over the FFI `Device::assist`). MCP's
  tools are built from it; App Intents (Siri, Shortcuts, Apple Intelligence) and Android App
  Functions (Gemini) are declared from it and checked against `assistant_operations()` (and App
  Intents' entities, their properties and Open intents against `assistant_entities()`), so an
  operation added there reaches every assistant and none is worded twice. **Which days a change to
  a repeating block is for is asked, never guessed**: `edit_block` refuses a title, time or
  length with neither `date` nor `every_day`, and cancelling or restoring a day always names it.
  What another app sets up once and runs unattended (Tasker's actions) is `records::automation` over the same table:
  never an operation that `confirms`, every value as text the core types, and the answer as
  variables, so a platform words nothing. `lum assist` runs one from the command line and RPC's
  `assist` for a client that stays; the PowerShell module's cmdlets are written from
  `assist.list` (`apps/powershell/Write-Operations.ps1`, run again when the table changes) and
  checked against it.
- **A glance is the core's** (`records::glance`, worded by `lumenna_app::glance`; `App::glance`
  in the platform's clock, `Device::glance` without the screens): what a widget, complication,
  tile or Smart Stack shows, as a timeline of moments. A platform draws it and decides nothing.
  Which moment to show now and when to draw again are the core's too (`glance::current`,
  `redraw_at`, `logged`; `glance_current`, `glance_redraw_at` over the FFI).
  The widgets themselves are the core's too (`glance::widgets`, `glance_widgets()`): Now and
  Today, their names and descriptions in the picker and the parts each shows; a platform's
  files written ahead (Android's strings, Windows' manifest) are checked against them. A watch's
  complications of the glance are `watch_complications()`: Now, and Timer, whose line is
  `glance::timer_line` (`glance_timer_line`): the task and what is left or how long so far, or that
  no timer runs, over the glance's own moments and `redraw_at`.
- **A control outside the app is the core's** (`records::controls`, `controls()`): Control
  Center's, a Quick Settings tile, a watch's button or complication. The timer's shows
  `Device::timer_control` (running, what runs or would start, else why nothing would) and a press
  is `Device::toggle_timer`: it stops the timer running, else starts on What Should I Work On?'s
  first choice. New Task is its launch shortcut. No platform decides what a press starts. A
  control that cannot reach its store reads the app's `timer_control_file` instead, as a widget
  reads the glance's.
- **A running timer outside the app is the core's too**: `TimerControl::timer` and a glance's
  `GlanceTimer` carry when it counts from and, with a planned length, when that runs out
  (`runs_out_at`); what is left is `glance::countdown` (`glance_countdown`), drawn again at
  `redraw_at`. A Live Activity, an ongoing notification, a watch's ongoing activity, a tray or a
  menu bar item shows the task, counts down to `runs_out_at` (else up from `counting_from`), and
  offers the core's Pause Timer and Stop Timer (`Device::pause_timer`, `stop_timer` of
  `timer.sitting`). Running out is a reminder (`DueReminder::stop`, `sitting`; no `snooze`),
  said once where the platform notifies, its Stop Timer answered as any reminder's button.
  Inside the app a sitting's line says what is left, and Time Left (`Key("time-left")`) says the
  timer on request from anywhere.
- **Energy is the person's, weighed where they gave it** (`core::energy`, `records::energy`): a
  task's Energy (its row's Energy, letter g, and the task form's field), a block's "Energy then"
  (the block form's `hours`), the Energy settings page (the last but About, its letter n), and Energy Today (`Key("energy-today")`,
  letter z, Ctrl+Shift+E, a day action, on Home and every watch, a launch shortcut, a control
  and the Today widget's `GlancePart::Energy`), whose answered low opens Replan from Now where it
  has something to lighten. Its daily reminder is `kind` `day` with `DueReminder::low` (I'm Low
  Today, `Device::check_in_energy`), opened as the `energy-today` launch. A platform words none of it.
- **A field of the person's own is text the planner never reads** (`core::custom`,
  `records::custom`): a task, a block or a project has as many as they give it, each a name and a
  line of text, for what Lumenna only keeps, shows, finds and filters by; what it acts on is a field
  of its own in the model. `client=Acme` everywhere: quick add (a name not in use yet only in
  quotation marks, `"Client"=Acme`, or it stays in the title and a notice says why), the filter
  language (`client=*` for any), an edit's `fields` (each a line, nothing after the `=` taking it
  off), the forms, `lum`'s `--field`. A name is one however it is cased, spelled as most spell it.
  The task and block forms list a line for each, keyed `field:<name>`, labelled with the name as
  typed, then the one that adds another (`another_field`, `Syntax::Field`, which completes): a
  shell that lays its form out by hand draws them between its own fields and that line, and holds
  no list of them. A project's are its Fields action, a pick then what it says. No row says one;
  the details do, and `task_field_value` reads one.
- **The time report is a place** (`Place::Report`, `records::report`, `lum report`, the
  assistants' `report`): headings By Week, By Project and By Label over their sums, each row
  "<what>, <logged>, <estimated>", read as any listing is.
- **Weeks and Months is a place** (`Place::Weeks`, `core::period`, `records::period`, the app's
  `weeks`, `lum weeks`, RPC's `weeks`): a week or a month as a row per day, a quarter per week, a year
  per month, each saying what it holds ("Tuesday 15 December, 3 blocks and 2 tasks"). Enter goes down: a
  month, a week, the day itself. The day's own moves move it, so a shell sends the same `previous-day`,
  `next-day`, `go-to-now` and `go-to-day` there and takes their names from `ViewModel::commands` and
  `screen_actions` ("Next Month"); `show-week`, `show-month`, `show-quarter` and `show-year` choose
  which, from any place. Which it opens on, and whether weeks are numbered, are settings.
- **What a day, a week, a month, a quarter or a year looks like is the core's** (`records::drawing`,
  `ViewModel::drawing` where the shell `draws`): every block, day and line of now as shares of the space,
  each box's `key` the row it stands for, the one in hand `held`. A shell puts it beside or over the list
  and decides nothing: a click is `Focus(key)`, a double click `KeyOn(Row(key), "open")`, a right-click the
  row's menu, a block dragged is drawn as `dragged(box, grip, by, twelve_hour)` says and moved as it is let
  go of by `MoveBlock { block, grip, start, end }`, which is the block form's own change of its start or of
  its length alone, and asks which days as the form does. A finger drags only a box that is `taken` (the
  block in hand, or any of the day in hand), or it could not scroll. The GTK and Windows apps paint it from
  one layout (`lumenna_app::paint`, each with its `Pen`), Emacs shows it as text (`lumenna_app::sketch`, over
  `app.drawn`); the others lay the record out in views. It is a second way to
  see the list, **always hidden from a screen reader** and out of the tab order; where a screen is
  explored by touch, a shell leaves it out while a screen reader runs, unless `over_touch_reader`
  (the `drawing` setting's Always). It is scrolled to `open_at` as `shows` changes and never otherwise.
- **Looking Ahead is a place** (`Place::Ahead`, `core::forecast`, `records::ahead`, `lum ahead`, the
  assistants' `look_ahead`, Ctrl+0): Workload (today and the next four weeks, hours booked in blocks against
  hours free), Would Be Late, Projects, and Tasks with Subtasks, each saying when it would be done with the
  blocks as they are and what holds it back. Told, never written: no date is set by it. A task that waits
  or has subtasks says its own in its details (`TaskDetail::ahead`), and the day's briefing (the synced
  `briefing` setting, none until given a time) is a reminder of kind `day` that opens it. **A `day`
  reminder's `target` is the launch it opens**: a shell sends `Event::Launch(target)` and tells none apart.
- **Templates are managed from New from Template's own pick** (`records::templates`,
  `core::template`), whose last choice goes on to renaming or deleting one: they have no place in the
  sidebar. Save as Template is a row's action beside Duplicate and keeps what Duplicate copies
  (`core::copy`); New from Template is the screen's own (`Key("new-from-template")`), offering what
  belongs on the place shown, then asking the day the first thing in it is for where anything has
  one. It is among the screens' own actions only while there is a template; the menu bar and a
  watch's root list have it always, and with none it says so.
- **What a platform's search finds is the core's** (`records::search`: `search_documents` for an
  index such as Spotlight's or AppSearch, `search_results(text)` for one that asks as the person
  types, such as GNOME Shell or KRunner): each a `SearchDocument` opened by its `launch`
  (`task:<id>`, `project:<id>`, …) through `Event::Launch`. No platform decides what matches.
- **The ways in from outside are the core's** (`records::launch`, `Event::Launch(id)`): the
  icon's shortcuts, the Dock's menu, the Jump List, the desktop entry's actions, the manifest's
  shortcuts, in its order and words; the files written ahead are checked against it.
- **Links into Lumenna are the core's** (`records::links`: `lumenna://open/<launch>`,
  `add?text=`, `run/<operation>?…&token=`, x-callback-url's `x-success` and `x-error`), and a
  platform hands one over whole as it does a launch (`Event::Launch`). Nobody says who opened a
  link, so what needs no token is what any page may do; running an operation needs the token this
  device made when the person turned links on (its `links` and `link-token` settings, listed where
  `Abilities::links`: not a watch, where no other app opens a link), and none runs an operation that asks first. Only
  a link with the token has its `x-success` or `x-error` opened, or any page could have Lumenna open
  whatever app it likes. **What another app shares is
  a link too** (`capture_link`): quick add opens on it, for the person to read back and add.
- **Wording stays client-neutral.** Nothing in the surface names a `lum` command or flag;
  the CLI adds those.
- **Identifiers are text**: a whole UUID or a prefix that names one record. A bare number is
  refused. Row numbers are the CLI's: `Profile::row` turns them into identifiers first.
- **Every method refreshes first** (`Lumenna::with`), so an answer is never staler than the
  last change on disk.
- **Reshaping a record breaks `--json`, `lum rpc`, and the Swift, Kotlin and Python types at
  once.** That is the point: they cannot drift apart.
- **A surface error's field must not be called `message`**: Kotlin exceptions already have
  one, and a generated class would declare it twice. `LumennaError`'s field is `reason`.

## The app

`crates/app` is the screens as a Crux 0.20 app; `crates/bridge` runs it beside a store. Every
platform's app is drawn from it entirely, Emacs over RPC; only the CLI still calls the host
directly (8805659 is the last commit before the move). How the app works inside is
`crates/app/CLAUDE.md`; this is its contract with every shell.

- **The app never depends on the host.** It holds the snapshot the host last sent (`Watch`)
  and works out from it, with `lumenna-records`, everything that is a function of the store:
  the listings, the sidebar, the day, a task's details, a reminder list, completion and the
  quick-add preview, what a pick offers, What Should I Work On?, and the planner's proposals.
  Every write is a `HostRequest`, whose answer comes back carrying the store as the write left
  it. What only the host can answer is asked of it the same way: settings, devices, reminders
  due, backups and exports.
- **What is left for a shell** is drawing, saying (`Shell::Announce`, and `Heading` for a day
  newly shown), saving a file, showing a notification and keeping Lumenna running in the
  background. Each batch the app leaves arrives through the layer's callback, and a shell draws
  it as it comes, never waiting on the thread it draws on. What a turn
  is for is its `Turn::screen`'s to draw and to say.
- **A window is a screen of the app's** (`Event::On(screen, event)`, `App::send_on`, `view_on`,
  `close_screen`), with a place, row in hand, folding, filter, question and forms of its own; the store,
  the clock, the settings, reminders and syncing are every screen's. Screen 0 is the first window's, and
  is there as long as the app runs: closed, it is kept with nothing open on it, for the window that has it next. **Which window to open is the app's** (`crates/app/src/windows.rs`): New Window (`new-window`), on
  what this one shows, its day, its filter and its row in hand with it, so a task's details are beside its list there
  too; and Open in New Window (`ActionKind::OpenWindow`), which a sidebar place, a project listed and a day, a week or
  a month offer where the shell has windows (`Abilities::windows`). Either answers with text (`Turn::windows`), which a
  shell opens a window with and hands back as its first event (`Event::Window`), reading nothing in it: one that shows
  details only once they are opened asks `window_keeps_row`. Windows are the Mac's, Windows', GTK's, the iPad's and
  Android's where there is room for two; the iPhone, the watches, the braille devices and the web (one tab
  owns the store) have one, and Emacs a screen per buffer. **A screen opens with the first of the person's events
  on it, so nothing is sent once it is closed**: a view going sends its last as it goes, and would open it again
  for good. No number is used twice, or a window new there would draw a turn of the one before.
- **Keeping Lumenna running in the background is a device setting whose value is the
  platform's** (`records::background`, key `background`). A shell that can says so with
  `BackgroundEvent::Offered { kind, on }` at start and whenever it changes; the app lists it,
  worded for its `BackgroundKind` (`background_words`), hands what the person chose to the shell
  (`Effect::Background`, a `Turn`'s `background`), and says the core's sentence once the shell
  answers `Offered`, or its `failed` and the platform's reason after `Failed`. A shell that keeps
  nothing running (the web, the phones) never sends it, and nothing is offered. A braille
  reader's app always runs, so its kind (`ReaderSync`) is only whether it goes on syncing behind
  the others.
- **What every app decided for itself is the app's now**: the row in hand after a change (the
  same row, else whatever holds its place); a place gone back to, which opens on the row in
  hand and the filter it was left with; folding, the sidebar's too (Expand and Collapse are row
  actions; a folded row comes marked `hidden`); the question open, a refusal staying in it;
  where a place's action leads (renamed, made, deleted); the day shown and today opening on
  now; the details' draft, saved as only what changed; the quick-add line and its completion;
  the block form; the proposal screens; settings, a refused line kept beside why; pairing; when
  to start syncing; reminders due and their buttons; and what to say.
- **What a shell used to ask the core for itself is the app's too.** Put in a Block's pick ends
  in the app's Another Day (`ANOTHER_DAY`), which asks Go to Day's question and offers that
  day's blocks. Pairing's words come with the Devices view, worded as the shell says it is
  called (`Event::PairingAs`, sent once like the clock). **Pairing has two ways, a button each**:
  Find a Device on This Network (`PairEvent::Find`, `PairingWords::find`, none where the shell hears
  no network), which both devices choose and which shows no code, and Wait with a Code
  (`PairEvent::Wait`), whose code the other device is given (`Join`). Choosing one while another is
  under way goes over to it; a no to the words goes back to it. Each set of words is a question with a
  number of its own (`PairingView::number`), which its answer names (`PairEvent::Answer`), so a yes
  never reaches the words of another device: a shell asks once for each new number, and closes the
  question when `words` go by themselves, the other device's person having said no first or it having
  gone. A pairing is given up as its screen closes or opens again. A pairing code is taken as typed, spaces
  between its groups and all (`PairEvent::Code`, `lum pair`): no shell strips it.
- **Each screen's own actions are the core's** (`ViewModel::screen_actions`, `ScreenAction`,
  `screen_actions.rs`): what the place shown offers beside its rows, in order (New Task, the
  filter, New Project Inside, New Block, the day's moves, Undo, Redo; the trash and the history
  only Undo and Redo; the day's own actions, What Should I Work On? among them, are the day's
  `offered`, never a second time here),
  each with its title in the shell's capitals, its braille letter, whether it `asks`, whether it
  is the shell's own to run (`shell`: the filter field, Key Help, About, the reminders due list)
  and whether it is `enabled` now. Every one not the shell's runs as `Event::Key(id)`, so no shell
  hand-picks a toolbar: a desktop or a phone draws them as its buttons, a braille device lists
  them on its screen's menu after the row's actions. Their group is named `ShellWords::screen_actions`
  ("Commands"), and About's line is `ShellWords::about`.
  `Key("what-now")` goes to Today from any place and asks, as the launch shortcut does.
- **Home is for a shell without a sidebar or tabs** (`Event::Home`, `Key("home")`,
  `ViewModel::home`, `HomeView`): a braille device opens on it, and Emacs may. It is the places
  (the sidebar's entries, folded as the sidebar is, each with its letter but Calendars, which there
  was none left for, C and M being a project's Colour and Move Under: `HomePlace`), then
  Home's own actions (`HomeView::actions`, also `screen_actions` while it is shown): Reminders Due
  while any are due, New Task, New from Template while there is one, Undo, Redo, What Should I Work On?, Sync Now, Settings, Key Help
  and About. Its row in hand is the sidebar's (`Hold(Side::Sidebar, key)`); `Key("open")` opens a
  place and folds or unfolds a heading, and a place's letter does the same as Enter on it; an
  action's letter runs it. New Task from Home starts an empty line (the Inbox), whatever place
  Home was opened over. Opening a place leaves Home; acting on one there (renaming it, making one)
  does not, the place beneath following it. A desktop or a phone never shows Home: its places are
  its sidebar or tabs, and its app-wide actions the menu bar's or the Browse tab's.
- **Where a phone and a watch put the places is the core's** (`lumenna_app::arrangement`,
  `place_arrangement(sidebar, watch, capitals)` over the FFI, from the view's own sidebar): a phone's
  tabs in order (`Tab`: a place, Browse or Settings, with its title), Browse's rows (every place
  not a tab, in the sidebar's order with its detail and swatch, and each group with the count of
  every place under it), each group's own screen (`GroupScreen`: its heading, whose `offered`
  holds its New, its places a level shallower with their levels said where they change, and what
  it says with none), and a watch's root list (`RootRow`), which is Home as a watch has it: New
  Task first, every place shown as the sidebar has it, then the rest of Home's actions in Home's
  order, each run as `Event::Key(id)`, but one that needs what the watch lacks (`arrangement::needs`,
  `watch_has`): a keyboard (Key Help), reminders listed in the app (Reminders Due: a watch gives
  them as notifications), an About beside Settings (a watch's is its Settings page), and syncing
  itself (Sync Now, only on a watch that does: `WatchKind::SyncsItself` for Wear OS,
  `ThroughItsPhone` for the Apple Watch). A new action on Home reaches the watches unless a rule
  leaves it out, which a test holds. A place added to the sidebar reaches every phone and watch
  with no shell edit; no shell picks places out of the sidebar by kind or titles them itself.
- **A settings page offers actions beside its settings** (`SettingsPage::offered`: Erase Everything
  Deleted on Export and Import, an account's on Accounts), a button each over `offered_caption`,
  handed back with `Event::ActOn(ActingOn::Settings, offered)`; the app asks its question as any
  row's. They and the page's `lines` change while it is open, so a shell draws them from the view
  each turn, on whichever pages have them. One that asks a service something first
  (`accounts::needs_network`) is a request of the network's, not the host's, so nothing waits on it.
- **What every command does is the core's** (`keys::what_runs`): every app, whatever key its
  platform calls Delete (the Mac's Delete, the iPad's Command-Delete, BTSpeak's chord), sends
  `Event::Key("delete")`, Enter `Key("open")`, a menu's Mark Done `Key("mark-done")`, and never a
  list of kinds of its own, so a command does the same everywhere: a row's action, the day's, or
  the app's own (quick add, a place, undo, a day). One the row lacks is refused in
  `not_offered`'s words. **Enter is `Key("open")` on every
  row of every platform**, never a choice per place: a task's details, a block's form, free
  time's new block, a cancelled day back, a trashed task restored, a device renamed, when a
  reminder of its own goes off, a project's
  section heading folded (an empty one renamed); on a place in the sidebar or on Home, the place
  opened (a heading folded). On a task, Enter runs its Edit
  Details, which asks for the task's form (`Question::Form`), the app showing that task's details
  as it asks: every shell opens its task form for
  it, as for any action asking that, `ScreenView::dialog` describing it to one that speaks for
  itself. What Enter does on a row, for a screen reader to name its default action (TalkBack's
  double tap), is `keys::runs_on("open", offered)` (`key_runs_on` over the FFI). The menu bar and the tray's menu
  are the core's (`keys::MENUS`, `TRAY`, `menus()`, `tray_menu()`), and each row or day command's
  name and whether it applies now are `ViewModel::commands` (Mark Not Done on a task done,
  Delete for Move to Trash on a project; `DetailsView::commands` while focus is in the details). A
  platform adds only what is its own (Cut, Copy and Paste).
- **A key or a letter pressed on a row is sent with its row** (`Event::KeyOn(ActingOn, id)`,
  `LetterOn(ActingOn, letter)`): the app puts that row in hand and runs it there, whatever list was
  acted from last, or refuses it (`no_longer_here`) where the row went as the key was pressed. Bare
  `Key` and `Letter` are for a menu, a toolbar and a shell with no row to name.
- **Where a command goes is one rule, the app's** (`Screen::acted_on`), so a menu's command and its
  key do the same on every platform: the details' task where focus is in the details; else the row in
  hand, in the side list focus is in or the main list; else, with no row in hand, the details' task.
  A shell says only where focus is, and never decides by the place shown: `KeyOn(ActingOn::Details,
  id)` for a key or a menu's command while focus is in the details, bare `Key(id)` otherwise,
  having sent `Focus` or `Hold` as focus moved in a list. **What a sitting lacks goes to its own
  task** (`Screen::held_task`: Mark Done, Put in a Block, Move to Project), as `commands` names and
  greys it, the sitting's own first (Space is its timer) and a destructive one never (Delete
  unassigns, Move to Trash is refused); its row's `offered` stays its own. A shell that shows the
  details only while their form is open (a braille device) says they are put away
  (`DetailsEvent::Close`) before a command with no row in hand, or it is done to the task shown last.
- **A command that goes somewhere says so** (`ViewModel::went`, a count): a go-to, a day's move, Go
  to Day's answer, a reminder's block shown (`ShowBlock`), a launch, and New Block, which from any place but Today and Blocks goes to today
  first. When it goes up a shell puts focus in the list, wherever focus was, though the place was
  shown already and `landing` stayed.
- **A refusal is counted** (`ViewModel::refusals`): the same reason again, from the same question,
  line or form, is said again.
- **A reminder due carries its buttons in order** (`Due::buttons`, each with its braille `letter`),
  and a button pressed holds
  the next reminder (`Side::Due`, `ViewModel::due_held`). An overrun's Replan is
  the button's press for one the app's list holds, and `DueEvent::ReplanFiring { key,
  occurrence }` for one the platform gave itself (`Device::deliver_reminders`, the system's
  notification): today, Replan from Now open, the warning dismissed once something is replanned.
  An overrun never sends `ProposalEvent::Replan`. A reminder dealt with elsewhere leaves the list
  once the store says so, at the next look for reminders as at the next tick; a summary of what was
  missed refuses Snooze in the core's words. **A button is handed back by its id**
  (`DueEvent::Press { id, button }`, `DueButton::id`): no shell maps `dismiss`, `snooze`, `carry`
  or `replan` to an event itself. **What a reminder is about is
  `DueEvent::Open`**, where it is about one thing (`Due::opens`): the app goes there, which raises `went`.
  **A press is one change, wherever it is made**
  (`Lumenna::answer_reminder(button, firings)`): what the button does with the reminder's dismissal
  or snooze beside it, so one undo takes both back, and a replan dismisses its warning in the same
  change (`apply_replan_answering`). A notification's button, pressed without the app, is
  `Device::answer_reminder` with the button's id and the firings it stands for (`ReminderFiring`,
  kept with the notification), for every button but Replan. A list of reminders due opening looks back over the last day by
  the app's own clock (`DueEvent::LookBack`), never by the shell's arithmetic.
- **A braille device's letters are the core's** (`lumenna_app::braille`): a letter per kind of
  action (`action_letter`; a row offering two of one letter, a project to merge, asks which), per settings page and button (`page_letter`,
  `button_letter`, which has pairing's two ways too, `find` and `wait`), per
  reminder's button (`due_letter`), per screen's own action and Home's place (`ScreenAction::letter`,
  `HomePlace::letter`, `command_letter`), each asked for over the FFI by what a shell already
  holds: a shell shows it beside the thing, and presses it with `Event::Letter`, which runs the
  row's action of that letter (the shared table's command where it has one, asking which where a
  row has several), else the reminder list's, the day's or the screen's own (on Home its places'
  and its actions' first), else what a sitting has from its task (`held_letter`: Mark Done's c, but
  no letter a sitting or the day has a use for, whether or not it is offered now), else says why; a letter of an action that is the shell's own
  (`ScreenAction::shell`) the shell runs itself. First-letter moving is `Event::FindLetter`
  (`first_letter` for a list a shell draws). **Which key presses a letter is one rule, the
  core's** (`lumenna_app::key_help`, by `KeyDevice`): on a BTSpeak a plain letter is the command
  and a capital (Dot 7 with the letter) moves by first letter, never Space with one; on a
  braille reader, the Orbit Speak and the BrailleSense, Space with the letter is the command,
  Enter with it where the device keeps Space's while the app is in front (the Speak's Enter is
  dot 8), and the letter alone moves; the Orbit Player presses none. `letter_press(device,
  letter)` says which, `press_name` how the device names the keys ("Space+U" on a reader,
  "Enter-C" on the BrailleSense, "dot 8 c" on the Speak, "u" on a BTSpeak) and `press_instead`
  what to press where Space reaches the app but Enter is the command. **A braille device's key
  help is one, made from that rule** (`key_help(device, view, words)`, `App::key_help_on` over
  the FFI, `KeyHelp`: its sections and the same as lines): the device's own keys (how it moves,
  opens, goes back, deletes and types, and how a row is found by letter, alone or as a capital),
  Home's places, the screen's own commands and the actions the rows shown offer, each by the
  keys that press its letter there; one whose letter has no press there, or whose press deletes
  the row there (Space with D on a reader and the Speak), is a menu away and left out: there Time Left is
  the menu's alone. What a letter's press sends is `letter_event(device, letter, on)`, that deleting
  among it, refused on one of Home's own actions. No shell writes a key help.
  A device reporting dots turns them into a letter by `braille_letter`, the core's own a to z and
  never the person's table: dot 7 or 8 in a chord is no letter. Erase Permanently has no letter. How the BrailleSense reads a line (its role in
  speech and on the cells, where its settings put it, a shortcut letter, a sign for a dialog or a
  submenu, a control's label and place) is the device's own convention, in its SDK
  (`deviceReading`, `apps/android/braillesense-sdk`), not the core's.
  A braille device's menu bar is the shared one with its letters (`braille::menu_bar`, over
  `keys::MENUS`), and what a letter gives where none is set is `braille::menu_shortcuts`. **Its
  first menu is the screen's own** (`braille::SCREEN_MENU`), ahead of File: named for the screen
  ("Tasks", "Today", a project's name, "Home"), its letter the first of that name free of the
  shared menus', holding the screen's `screen_actions` (Home's on Home) in order, each with its
  letter as a real hot key; the same commands stay under File, Edit and Day too. How it is opened
  is each device's: BTSpeak's M chord opens straight into it, Tab and Shift-Tab moving to the other
  menus as its editor's menu bar does; the BrailleSense's Space-M opens the bar on it. **A device
  whose one menu key is both the bar and a row's actions** (the Orbit's Space with M, as its own
  apps have it) **has the row's menu first** (`braille::menu_bar_on_row`, `braille_menu_bar_on_row`
  over the FFI, `ROW_MENU`): named for the row in hand, its `offered` actions in order, each with
  its `action_letter` and its `action` to hand back with `ActOn`, the menu's letter the first of the
  row's name the others leave free; on a place an item of another menu whose letter the row's
  action takes is no hot key (but the shared command that is that action), and on Home a row's
  action of one of Home's letters is none. The screen's own menu follows it. Over one of Home's own
  actions, listed among its rows, nothing done to a row is offered (`braille::off_the_rows`,
  `braille_off_the_rows` over the FFI), and what is picked is sent with `ActingOn::ScreenAction`. The bar holds
  every one of the screen's own actions (Home's on Home), each with its letter as a real hot key,
  and everything the menu bar offers but a window's or a pane's own is reachable without it: on
  Home, among a place's actions, as a row's or the day's, on a heading, or as a settings page or
  its button (both held by `screen_actions`' tests).
- **What a shell that speaks for itself needs is the core's** (`lumenna_app::screen`,
  `Turn::described`, `App::screen_view`): what is shown (a list with its name, the row in hand's
  line, its place, "3 of 12", and its actions with their letters; a question or a form, which
  the dialog describes) and what changed since the turn before (`ScreenChange`: entered, a move only when `landing` rose, a question asked, a refusal). A refusal also marked
  on `Announce::refusal`, so a shell can mark it apart from what else is said. **A form or a
  dialog comes as its controls in tab order** (`lumenna_app::dialog`, `DialogShown`): the one the
  app has open is `ScreenView::dialog` (a question, the block form, quick add), and the two a shell
  opens itself are `App::task_form_on(screen)` and `App::settings_page_on(screen, page)`. Each
  control (`ControlShown`) says what it is in Lumenna's own terms (`ControlType`: a line, several
  lines, a choice, a check, a list, a button, a line to read), which each device maps to its own
  roles, with its label, value, options, hint, letter, whether it is the default or the Cancel,
  and what it sends (`ControlSends`). A shell builds no event for a control: it hands
  `control_event(sends, value, how)` what the person did (`ControlMove`: typed, set, pressed) and
  sends what comes back; a button that sends what a line or a list holds (`Answer`, `Pick`,
  `QuickAdd`) is pressed with that control's value, which `dialog::takes` names; what a control
  holds, as it is sent, is `dialog::holds` (`control_holds`). Escape is the dialog's `cancel`. A form asked
  for by a question (`Question::Form`, a task's Edit) is the task form, closing the question as it
  saves or cancels. What a dialog's button leaves to the shell (a file to pick, a backup into the
  folder, pairing, a folder setting) is `ControlSends::Shell(id)`.
- **Erasing permanently is never what deleting does**: a trashed task's Erase Permanently
  (`ErasePermanently`) is a menu away, after Delete from Trash, and no key runs it. It begins the
  store's history again without what it erased, on every device (`crates/store/CLAUDE.md`). Erase
  Everything Deleted takes what is left of everything else deleted with it (`edit::purge_everything`:
  projects, sections, labels, filters, templates, blocks), but what something kept still names: a
  block a sitting was planned in, which the time report counts.
- **A question says when it asks for a day** (`Asking::day`), with the day a calendar opens on,
  so a shell offers its own picker beside the line without comparing questions. It says too
  which question it is (`Asking::number`: a new number is a new question, the same one refused
  is the same), what was typed in it (`typed`, where a refused field starts), and, when it asks
  how long, the usual lengths in words (`lengths`): a shell neither waits for the app to be still
  before asking nor keeps the text itself. A question open is never `Question::Immediate`: an
  action that asks nothing runs as it is handed back, so no shell answers one Yes itself.
- **A question says when its answer is a secret** (`Asking::secret`, a service's token): a shell hides
  it as it is typed, as its platform hides a password, and keeps it in no history and no saved state;
  the app keeps no `typed` of one. A field still open over a refusal may keep it until it closes, since
  the service may only have been out of reach; one asked again afresh starts empty. A braille device shows it, since
  only its person reads the cells.
- **A list's first row is in hand as soon as it opens**, so the details show it.
- **The view says when focus is the app's to move** (`ViewModel::landing`, a count): it moves
  when a turn wrote or moved the row in hand, and never for `Event::Focus`, the person's own
  move. A shell lands focus on the row in hand when the count goes up and leaves it alone
  otherwise, so focus never jumps because a sync or a minute redrew the list.
- **The lists beside the main one have their rows in hand too** (`held.rs`: the sidebar, a
  reminder list, the devices). A shell reports a move there with `Event::Hold(side, key)` (a
  sidebar row by its entry's `key`, a reminder by `id`, a device by `node_id`). A change made
  from one lands there; it stays where changes land only while the person goes on acting from
  it, and anything else hands landing back to the main list.
- **Where the person was is kept as text the core reads** (`lumenna_app::route`: `route_id(route)`
  for each screen open, `App::reopened(texts)` as the app starts again), for a platform that ends
  the app in the background: a place by its record's identifier, a heading, a task's details,
  settings and one of its pages, or a screen of the shell's own by its own text; what has gone, and
  what was opened from it, is not opened. A shell opens a place with `Open` and a task with
  `Details(Show)`, never with `Launch`, which moves focus and speaks as a way in from outside does.
- **A shell follows the app's own moves between places**: when the app goes on from the place
  shown (a rename, a merge, a delete), the screen showing it goes too.
- **A shell's clock is the shell's** (`Event::Clock`), for the sentences the core composes
  whole, and when to look for reminders. Where the platform has no clock setting to follow (a
  braille reader), it is the device's own `clock` setting (`Device::clock_setting`,
  `Event::ClockSetting`, sent again as it changes), which then stays among the settings. A shell whose clock is pinned for tests says the
  moment proposals are made against (`Event::PlanFrom`).
- **So are its capitals** (`Event::Capitals`): a shell that writes sentence case says so and
  the view comes cased (`capitals.rs`).
- **So is whether its list has checkboxes** (`Event::Checkboxes`): the list's lines then leave
  "completed" to the checkbox.
- **A sidebar entry carries its `title` and `detail` beside its one line** (`SidebarEntry`,
  `text`), so a sidebar that shows two lines never cuts the line apart, and its `key`
  (`SidebarEntry::key_of`, `sidebar_key` over the FFI), which names its place or heading and a
  shell hands back.
- **A project, a label, a saved filter and a calendar are places by identifier** (`Place`, its `name` beside
  it): two devices can each make a project called Work, and each is a place of its own, listing,
  counting and taking new tasks for itself alone. A shell never finds a place by its name and
  never makes a `Place` of one: it hands back the one a sidebar entry, a tab or the view gave it,
  and keeps one as its text (`Place::id`, "project:<id>"; `Place::of_id` back). A text an older
  build kept holds the name, which opens the one record that has it. The filter language and quick
  add still go by name, as a person types them: in a place a shared name is that place's own
  (`Place::named`, `filter::Named`), and elsewhere a query's is every record's, a line's the first
  made's.
- **A list's rows are named by `Item::key`**, not `row.id`: Upcoming has a task on each day it
  falls on, and each row is its own. `ViewModel::focus`, `Event::Focus` and `ActingOn::Row` are
  this key; `row.id` is the record's.
- **A view's lines are worded once** (`lumenna_app::lines`, over the `speech` functions): the
  list's rows, the day's, a pick's choices, the devices. A `Line` is its first part (`title`),
  the rest (`detail`), the two joined (`text`), for a list that shows two lines and one that
  reads one, and `braille` where a display shows it apart from speech. The platform gives only
  its locale's formatting of a time and a date (`speech::Formats`); "Today", "Tomorrow", and
  when to give the year are `speech::Spoken`'s.
- Flow tests are `crates/bridge/tests/flows.rs`: events in, view models and sentences out,
  against a real store; a stand-in middleware takes the network's requests, and the test
  answers them.

## The core and the store

`core` holds **materialized** records and knows nothing about Automerge; `store` hydrates
documents into `Snapshot` and translates edits back into Automerge operations, so every rule is
testable without a CRDT. Nothing validates on construction that merge could violate: dangling
references and cycles must load, not be refused. What is easy to break is in
`crates/store/CLAUDE.md` and `crates/core/CLAUDE.md`; these four apply to any change that
writes:

- **Writes take the version the user edited.** `put(record, before)` writes only the fields
  that differ; a fresh `before`, or `None` on an update, writes every field and silently
  reverts a concurrent edit from another device.
- **Everything a person does is an `Edit` through `Store::apply_recorded`**, or it cannot be
  undone. Undo applies the edit's other side, rebased, and never rewinds.
- **Never drop what you cannot read**: builds of different versions sync with each other for
  good, so a field a newer build added must survive every write. **A field added to the model
  must be added to `export/json.rs`**, or the export round-trip test fails.
- **A new container, collection, or record keyed by something two devices can produce on their
  own** needs the care in `crates/store/CLAUDE.md` (deterministic changes, `Record::INLINE`),
  or one device's writes vanish on merge.

The planner (urgency, suggestions, Replan, Plan the Day) only ever proposes: an accepted
proposal goes through the ordinary operations, every proposal can be said in full before it is
accepted, and no language model is involved.

## Conventions

- `jiff`, not `chrono`. The civil/absolute distinction is load-bearing throughout.
- Timestamps are **millisecond precision**; use `lumenna_core::time::now()`. Automerge's
  timestamp scalar is milliseconds, so anything finer stops equalling itself once saved.
- All identifiers are UUIDv7, so `Ord` is creation order. Several repairs rely on this to
  pick "the newest" deterministically on every replica.
- Sibling ordering is fractional indexing on a single LWW string, never a list CRDT.
- Tests are named as the sentence they assert. Comments say *why*.
- `missing_docs` and `clippy::all` are warnings at the workspace level. Keep them at zero.
- **Run `git config core.hooksPath .githooks` once in every checkout.** Its `commit-msg` hook
  strips any `Claude-Session:` line: links to the conversations that made commits do not
  belong in this public history.

## Commands

```
cargo test --workspace
cargo clippy --workspace --all-targets
PROPTEST_CASES=20000 cargo test -p lumenna-core --test properties
```

CI (`.github/workflows/ci.yml`) has **two runs**. **A push runs the Rust workspace alone**, on Linux
and Windows, each on x86_64 and arm64 (the GTK and Windows apps' own tests but not their UI's, and
the web's and the watch's core checked); a branch that touches no Rust runs Linux's alone, whose
`records` tests hold the apps' files to the core. **Everything else is the full run's** (`full`):
every app's build and UI tests, the BTSpeak and Emacs clients, the PowerShell module, the web client
in three browsers, and Rust on macOS, each night on master if anything but notes changed since the
last, on a pull request, and when asked for (`gh workflow run ci.yml --ref <branch>`; ask for one
before a release). **So nothing on a push says an app is broken**: an app changed, or a core record,
word or operation an app's own code reads, is built and tested on this machine, its simulators and
its VMs before it is merged. A full run builds each mobile app once and tests it on several devices
in parallel jobs that share the build; one with a job no Mac took is tried again for some hours by
`retry.yml`. What has held on GitHub's machines blocks; the rest reports: the iPhone's, iPad's and
Mac's UI suites, and **the oldest systems** (the phone app on Android 8.1, its minimum, and Wear OS 4,
the iPhone app on iOS 18.5 and the Windows app on Server 2022, each as near its app's minimum as a
runner can be had). **Its caches must fit in GitHub's 10 GB**: a new job sets Rust up with
`.github/actions/rust`, naming the cache of a job that builds the same thing, and the release builds
keep none. Its release cores are built without whole-program optimization, which `release.yml`'s have.

`crates/core/tests/rows.rs` snapshots the row projection (each row's place, folding, checked
state and the parts it carries; how a line is joined is the app's, tested there) in
`tests/snapshots/`, rewritten with `UPDATE_SNAPSHOTS=1` once a change is meant. `crates/store/tests/convergence.rs` checks replicas reaching the same state
from the same changes in different orders: the slowest suite, and the one worth running before
believing anything about merge.

**Release builds are whole-program** (`[profile.release]`: fat LTO, one codegen unit, symbols
stripped). **An artifact built beside an `rlib` gets none of it**, so `lumenna-ffi`, which the
Rust apps link and other platforms load, is built with `cargo rustc --crate-type …` where it
ships (the Apple and Android scripts; BTSpeak's through BoltFFI's `--cargo-arg`), and the web's
crate is a `cdylib` with no rlib (its static library is BoltFFI's, for the records it reads).

**`release.yml` builds every app for release, unsigned**, each night on master (if anything but
notes or `ci.yml` changed since the last night's that succeeded), on a version tag or when asked
(`platforms`: `all`, or the jobs to build), and keeps each as an artifact for packaging
to build on: `lum` and the BTSpeak app on Debian 12 (the oldest glibc and Python the BTSpeak
devices run), `lum` universal on macOS, the Windows installer (the app and `lum`, Inno
Setup), the MSIX for the Store and a `lum` zip, the GTK app as an AppImage and a Flatpak
bundle, each on both architectures, the iPhone app with
its watch app for devices, the Mac app for both architectures, `lum` inside it, as a disk image,
Android's App Bundles and APKs, the braille readers' package (an `.ipk` for Entware's opkg, built by breadpkg and
cargo-bread), the web client, the PowerShell module, and the Claude Desktop extension carrying the Mac's and
Windows' `lum`. Each is checked as a person would get it
(installed, unpacked or started) before it is kept. A job GitHub found no machine
for (it is short of Macs) is tried again for some hours the same night by `retry.yml`. A new platform's build goes there too.

`[profile.dev]` sets `debug = "line-tables-only"` and `incremental = false` for the BTSpeak's
small disk. There, `cargo clippy --all-targets` and `cargo test` do not share artifacts, so
running both back to back can run out of space; `cargo clean` between them.

The toolchain is not pinned.
