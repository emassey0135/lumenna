# The web client

Read when working in `apps/web/`. The root `CLAUDE.md` holds what every part of Lumenna shares; this is what is easy to get wrong here.

`apps/web/`: TypeScript, React and React Aria Components over the core compiled to
`wasm32-unknown-unknown` (`apps/web/core`, crate `lumenna-web`), exported through BoltFFI as
Android's is. `npm run core:dev` (`scripts/build-core.mjs`) has BoltFFI build it, with the
web's own Cargo profile through `cargo_args` (built by `cargo rustc` outside BoltFFI, the
crate's own exports are left out), and pack it into `src/core/` (not committed): the module,
its loader, the wasm-bindgen half its dependencies need (BoltFFI runs a wasm-bindgen CLI
matching `Cargo.lock`'s, building one if none is on `PATH`), and the TypeScript types, which
need `@boltffi/runtime` at the crates' version. The `web` profile is `opt-level = "s"`: `"z"`
is little smaller and much slower. wasm-opt is off: its smaller module is larger once
compressed, which is what a visit fetches. Tests are Playwright over the accessibility tree
with axe: `npm test`; `LUMENNA_NETWORK=1` adds pairing over n0's relays, `LUMENNA_LUM=<lum>`
pairing with `lum`.

- **The same store, in OPFS.** rusqlite builds for the browser on `sqlite-wasm-rs`; the
  `sahpool` VFS needs sync access handles, which only a dedicated worker may use, so the
  core runs in `src/worker.ts` behind Comlink. No WAL there.
- **One tab owns a store** (a Web Lock named for the profile). Opening is idempotent per
  worker, because React's development mode runs effects twice. Another tab says where Lumenna is
  open (`open`'s `waiting`) and waits its turn for the lock, opening the store once the first
  tab is closed.
- **Records are typed as BoltFFI writes them**, from the crates' own: fields in camelCase,
  data enums as tagged unions (`{ tag: "Open", value0: place }`), absent values `null`, and
  enums with no data as numbers (`ActionKind.MarkDone`), compared by their constants, never
  by value; `core.ts` re-exports the constants. A form field keeps the core's name for itself
  (`accepts_tasks`), which its edit sends back, so a form reads its value by BoltFFI's spelling
  (`fieldOf`). An event the page sends is `ShellEvent` (`lumenna_app::shell`), Android's too.
- **BoltFFI asks every export to be `Send`**, and what only a browser holds (the store's `Rc`
  state, its promises) is not: `Local` (`core/src/app.rs`) says it is, which a browser's one
  thread, built without atomics, makes true. The page's bundle takes only the enumerations'
  constants from the bindings (`treeshake` in `vite.config.ts`); the worker runs them whole.
- **Spans cross as UTF-8 bytes**; the worker converts to the UTF-16 offsets an input counts.
- **A React Aria tree builds its collection in a pass of its own**, so rows can lag the
  data by a render: focus after a change waits for current rows (`TaskList`).
- **Every line in the filter or quick-add language is one combobox** (`CompletingField`,
  `Completing.tsx`), completing mid-line, an answer for a line since typed on let go, its filter off (the core decides what fits): quick
  add, the list's filter, a saved filter's query (`Asking::syntax`) and a block's Tasks from
  (`FormField::syntax`), on Down or Ctrl+Space, never by itself, asking the core at the
  keystroke (`App::complete`) for where the cursor is *now*, the list opened once its candidates
  have rendered (opened as they are set, it opens on none). Quick add's offer is the app's own
  (`offers`, from the line told it with the cursor), worded as its lines are ("Inbox, project");
  the others' labels are the completion's own, worded the same by the core.
- **What cannot be undone is an `alertdialog` with Cancel focused first**, never `confirm()`.
  A refused answer stays in its dialog.
- **A row's action runs after its menu has closed** and focus is back on the row, so a
  dialog it opens returns focus there.
- **Every menu, key and button sends the row's action in short to the app** (`ActOn`, naming
  the row, `actions.ts`), and nothing waits on the answer: the question the app opens is drawn
  from the screen (`Questions.tsx`: a confirmation or a choice of answers as an `alertdialog`, a
  line of text with the app's refusal at the field, a pick from the lines the worker words), and
  answering it is another event. Space and Delete are the core's shared keys (`Key("toggle")`,
  `Key("delete")`), sent as `KeyOn` naming the row they were pressed on (`keyOn` in `actions.ts`),
  never as a move there and then a key, so what they run is `keys::runs`, never a list of kinds
  here. What the tasks', the day's and the blocks' trees do with their rows is one hook
  (`useRows`, `rows.ts`). A row is known by `Item::key`, never `row.id`: a task is on two days of
  Upcoming, and two rows of one key are an error React Aria throws, which takes the whole page
  away (`Drawn`, below). A Mac's Delete key is
  Backspace to a browser: on a row there, it and Command+Backspace are the delete key too
  (`isDelete`). Enter and the Task menu's commands are the table's too: `Key("open")` on a row,
  `KeyOn(Details, "mark-done")` and the rest while focus is in the details, `Key("mark-done")`
  anywhere else (`App.tsx`), the app having been told as focus came into a list from beside it
  (`Focus` in `rows.ts`, `Hold` in the places), though on the row already in hand, so
  what each runs, or why it runs nothing, is the core's (`keys::what_runs`); only with no task in
  hand does the page say so, in the details' own words. A place is told from another by its
  identifier (`placeId`), never its name, which two can share. A reminder due's button is handed back
  by the reminder's id and the button's (`DueEvent::Press`), never mapped to an event here. Its
  text is a button before them that opens what it is about (its task, its block's day, the energy
  check-in, or Looking Ahead for the day's briefing), as the other platforms' notifications do; focus still lands on the first of the
  reminder's own (`data-button`). A summary of what was missed is about no one thing, and is text.
- **Every fixed word is the core's, read once as the app starts** (`words.ts`, `loadWords`):
  its record of what a shell draws (`shell_words`, `ShellWords`, in sentence case as a browser
  calls itself), the shared keys and their groups among it (`keyGroups`, which name the
  banner's two buttons and the keyboard help), with the few that take a part
  (`backingUpToFolder` and the rest, which name the folder). A word found missing goes in
  `ShellWords` (`crates/app/src/words.rs`), never here. What comes with the screen (a
  setting's, Settings' pages, pairing's, a reminder's buttons) is the screen's. The words need
  the module, not the store, so they are read before the store's lock: the tab already open
  and "Opening Lumenna…" are the core's as well. A project offered in the details says the core's level
  where it changes (`Lines::projects`), never one worded here.
- **Settings' tabs are the core's pages** (`SettingsView::pages`), in its order and never
  filtered here (the core lists only the pages with something on them for this device), a page's
  settings by its keys, its caption and its buttons by id (`back-up` a download here,
  `restore-backup`, `import`), all of them drawn: the worker says what a browser can do as the
  app starts (`Abilities`: files yes, the core's backup folder no, no About of its own), and the
  core leaves out what that rules out. So About is the last page: its `lines` each a paragraph to read, an
  address in one a link (`Linked`).
  The forms are drawn from the app's: the details, the block form, quick add, Settings, a
  proposal, pairing's words.
- **Each screen's own actions are the core's buttons** (`ViewModel::screen_actions`,
  `ScreenActions.tsx`), above its rows, in its order and under its titles, disabled where it says
  (`enabled`): the day's toolbar, the Blocks list's and a list's button row, beside the row's
  Actions menu. Each is sent as `Key(id)`, but for what the core marks the shell's (`shell`: the
  filter field, the keyboard help), which runs as its key does (`runCommand`), and New task, which
  goes through the page's own command so quick add opens at once, then sends the same key. One
  that `asks` has `aria-haspopup="dialog"` and an `aria-hidden` "…", its name the core's alone. A
  list's filter field is there where its actions offer `filter`. The banner holds only Settings
  and Keyboard shortcuts: the app's own, which a desktop's menu bar holds, and the core lists only
  on Home (`ViewModel::home`), which a page with a sidebar never shows. A row's actions stay its
  menu's.
- **A dialog that is the app's is open while the screen says so**, and closes when the app lets
  it go.
- **Quick add opens at once and closes at once**: open from the moment it is asked for, before
  the app's turn, so what is typed straight away goes in; kept closed after Escape until asked
  for again, so the app's late answer does not open it a second time. Its answer can come
  before the turn that draws its line, so `opening` holds until the screen has a line, or the
  dialog closes and reopens with focus off the field (Firefox).
- **The sidebar's row in hand is the one focus was last on**, not the selection: its
  headings (Projects, Labels, Saved Filters) are never selected.
- **A React Aria check box's input is visually hidden**, so Playwright's `check()` waits for
  it forever: tests focus it and press Space.
- **A browser is an ordinary Iroh peer, always through a relay** (no UDP from a sandbox),
  and pairs by code. Its randomness is the browser's, through getrandom's `wasm_js` feature.
- **A pairing goes on only while the Devices page shows it**: another Settings page gives it up
  (`DevicesPage`, as it goes), as closing Settings does in the core, and closing the tab ends the
  worker it runs in. The words are a dialog per question (`PairingQuestion`, keyed by
  `PairingView::number`), whose answer names the question drawn. `sync.spec.ts` tests this with a
  stand-in for the network's answers (`standIn`), a real pairing needing the internet.
- **The page's listener reaches the core through the worker**: the core calls a `Listener`
  object (`turn`), which the worker makes around the page's Comlink proxy, never the proxy
  itself, which answers any property.
- **The core's error crosses Comlink by a `throw` handler in the worker**, which keeps its
  `reason`; without it the reason is lost (WebKit).
- **Replan from Now and Plan the Day are the app's screen, drawn** (`Proposal.tsx`): each change
  its line with a check box named by the core's `item` and described by the line, as a
  reminder's buttons are by its text; a new proposal is a new list (`shown`), whose first box
  takes focus. The browser's clock (`Intl`'s `hour12`) is told the app at start.
- **React Aria gives a component its default class only when no `className` is passed**, so
  a class of our own names the default too (`"react-aria-Dialog wide"`), or the dialog loses its
  background and a menu item its padding.
- **A day or a time has the browser's own picker beside its line** (`Pickers.tsx`: `<input
  type="date">` and `type="time"`, named by `picker_words`), in the block form, Go to Day and a
  time setting, where it is grouped with its line under the setting's name, so each clock is
  told from the others; a time picked there is applied at once. Chrome makes each a textbox, so
  a test naming a field "Day" names it exactly.
- **The launch shortcuts are the manifest's `shortcuts`** (`/?launch=<id>`, kept as
  `launch_shortcuts()` says, in sentence case, by a test of the core): opened with one, the page
  sends `Launch(id)` once the app has started (`launchFromAddress` in `App.tsx`), taking `launch`
  out of the address first with `history.replaceState`, so a reload or a bookmark does not do it
  again, and React's development mode, which starts the app twice, finds it gone the second time.
- **Links into Lumenna and what is shared with it** come the same way: the manifest's
  `protocol_handlers` (`web+lumenna`, a browser taking only `web+` schemes) puts the link in
  `launch`, and its `share_target` what was shared in `shared-title`, `-text` and `-url`, which
  `captureLink` makes one. Any page can open these addresses with nothing asked, so an `add` without
  the token only opens quick add here (`lumenna_records::links`). A calendar file opened with the
  installed app (`file_handlers`) comes through the browser's `launchQueue` (`openFiles`).
- **The drawing** (`Timeline.tsx`, `ViewModel::drawing`) is beside the list where the pane is wide enough
  and over it where it is not (a container query on `main`), its places all percentages the core gave. It
  is `aria-hidden` with `tabIndex={-1}`, or Chrome makes what scrolls a Tab stop, and a press on it takes no
  focus: the row in hand gets it (`focusList`). A browser cannot say whether a screen reader is
  exploring by touch, so it is drawn there too, and Settings' Never is the way out. Its tests find it by its
  class, being out of the accessibility tree.
- **No widgets**: no browser offers a widget a web app could fill worth targeting, so the glance
  (`records::glance`) has no client here; the installed app's badge counts what is due.
- **Installed, it is a PWA** (`manifest.json`, served as `/manifest.webmanifest`, its name and description the workspace's
  `[workspace.metadata.lumenna]`, which `vite.config.ts` reads and writes in, as it serves it in
  development; `package.json` has no version, so a bump is one edit; `public/sw.js`, registered only in a
  production build): the page is fetched afresh while online and kept for when there is none, and
  every other file of the origin taken from what was kept, its name carrying its hash, so the app
  opens offline with its store; the manifest and the icons, named without a hash, are fetched
  afresh too, and a page that is not a whole answer is never kept as the page. Each build
  registers the worker as `/sw.js?build=<__BUILD__>` (`vite.config.ts`), so a new build installs
  it afresh, its cache named by the build, and the caches before it are deleted as it activates:
  they share the quota with the store, which a browser short of space may evict with them. The
  new worker keeps **every file of its build as it installs**, from the list the build writes
  (`/files.json`, `files()` in `vite.config.ts`): kept only as the page fetched them, a first
  visit's files were kept nowhere, and a new build's went into the cache deleted next, so the app
  opened blank offline until loaded once more. It is registered once the page has the core's
  module (`main.tsx`), whose fetch the same one beside it could fail.
  Other origins (the relays) are never touched. Notifications go
  through the service worker where there is one (an installed app on Android shows them no other
  way), a click handed back to the tab that has the store (the worker asks each: one waiting for
  it knows of no reminder); what is due is the app icon's badge, that tab's alone to set. `npm run test:pwa`
  builds and tests it (`playwright.pwa.config.ts`, against `vite preview`); CI runs it on its
  release build.
- **A row's braille is `aria-braillelabel`** (`braille.ts`), which JAWS and NVDA read: the app's
  `Line::braille`, set on the row from inside it, since React Aria passes on only the attributes
  it knows, and left off where braille and speech are the same.
- **Backups go into a folder chosen once** (`backups.ts`, the File System Access API, Chromium's),
  in a tab as much as installed: its handle kept in IndexedDB and in memory, a backup taken as the
  app opens and hourly when the core says one is due among the folder's names (`backup_due`,
  `backups_to_remove`: the core's naming and policy), written through a writable stream so an
  interrupted one never looks whole. A folder the browser asks about again after a restart is
  written to only once allowed, a button's press. A file is made before it is written, so an empty
  one is one interrupted: it counts as no backup, for what is due or kept, and goes at the next.
  A backup taken by itself that fails is said (`backupFailed`), once until one is taken. **Each
  profile keeps its own** (`?profile=`): its folder and what is known of it are kept under its
  name, and its backups go in a folder of its own within the one chosen (`lumenna-<profile>`; the
  default's in the folder itself), since a backup's name does not say whose it is.
  Playwright's Chromium crashes reading an OPFS folder's handle back from IndexedDB, so the tests'
  stand-in (`pickFolders`) is kept there by name.
- **The folder follows a real erasure itself**, since the host's `follow_erasure` cannot reach
  it: beside the handle it keeps which generation its backups were taken of (`backed-up-of`,
  none being the first), and when the store's (`App::generation`, looked at every five seconds
  and before every backup) is another, every backup there (`folder_backups`, the core's naming)
  is deleted and one taken afresh, one write to the folder at a time. One whose removal fails (a
  file another program holds) is kept beside the handle (`erasure-left`) and tried again at each
  look, while backups go on. Both stay with their folder when another is chosen or backing up is
  stopped (`folders-before`), so what is left is retried there, never in the folder chosen since,
  and a folder gone back to is not taken for new. A folder newly chosen starts at the store's
  generation as it is: an erasure from before is nothing to do with the backups already in it,
  which may be another device's. **A folder an erasure could not be followed in is said to hold,
  perhaps, what was erased** (`erased_may_be_in`): not allowed, out of reach, a removal that
  failed, or left for another with the erasure still owed (`owed`). It is said once, when that is
  found (`told`, kept with the folder), and shown on the Backups page until it is no longer so, or
  until the person has a folder no longer backed up to forgotten, which one gone for good needs.
- **Whether reminders are on is kept in the browser's storage**, which can refuse it: the choice
  then stands for the page alone (`remindersUnkept`), which is said, and shown in Settings, only
  where opened again the browser would give the other.
- **What is done to the store as a whole is Settings'** (`SettingsView::offered`: Erase
  Everything Deleted), a destructive button each on the Backups page, `offered_caption` beneath
  and describing each (`aria-describedby`), handed back as `ActOn(ActingOn::Settings, …)`; its
  question opens over Settings like any other. A trashed task's Erase Permanently is its menu's
  alone: the core's Delete key never runs it.
- **A colour is a mark beside the name** (`Swatch.tsx`): a dot in the sidebar, the lists, the
  day, a pick's choices and the block form's colour, `aria-hidden`, its value
  `light-dark(light, dark)` by the page's scheme, left out under forced colours.
- **An emoji is drawn beside the name too** (`Emoji.tsx`): after the swatch, before the name, in
  the lists, the sidebar and the day (a sitting's is its task's, `sitting.emoji`, not its block's),
  `aria-hidden`, so a row's name stays the core's line, which never holds it. The forms' Emoji is
  an ordinary line the system's own picker types into: a page can open no picker, and keeps no set.
- **What the app says is shown too**, on a status line at the foot of the page (`useSaid`,
  `StatusLine`), kept in view however long the page: not a live region, since React Aria's
  announcer has said it already.
- **A task row's check box is for a pointer alone** (`.done-box`): `aria-hidden`, never focused,
  its pointer events stopped so the row is not selected or opened behind it. It runs the row's
  Mark Done or Mark Not Done, which Space and the row's menu already offer to everyone else.
- **Selected and highlighted text are `contrast-color()` of their background**
  (`--selected-text`, `--highlight-text`) where the browser has it, outside forced colours: the
  system's pair can be a stand-in that fails contrast (Playwright's Firefox, and browsers that
  resist fingerprinting). The destructive red is `#930000`, dark enough under Safari's button
  grey.
- **`npm run screens`** takes a screenshot of every screen into `screens/out`, light and dark, at a
  desktop and a phone width, for a visual review: the tests read the accessibility tree and never
  look at the page. The layout stacks to two columns below 64rem and one below 40rem.
- **The app runs in the worker beside the store** (`core/src/app.rs`, `src/session.ts`). The
  page sends what the person did and draws the screen that comes back, each line as the turn's
  `lines` word it, the capitals sentence case (`Event::Capitals`). The store worker runs as a
  task, and the network middleware hands each request to a runner on the browser's event loop.
  Whatever the app leaves, at once or later, goes through one outbox to the listener the page
  gave (`listen`), a turn per batch; a call's reply is only the screen once the app is still,
  with nothing to say, for a field that keeps its own value. The reply can come before the turns
  it follows (Firefox), so an event is answered only once they are drawn (`drawnTo`). Every turn is applied one way
  (`apply`): drawn, its files saved, its notifications shown, focus landed if `landing` went up,
  then said, after focus so the move does not cut it off. Turns are numbered (`seq`), and an
  older screen is never drawn over a newer one. The page listens before it reads the first
  screen (`now`, numbered too), holding what arrives meanwhile until that is drawn, so a turn
  between the two is not lost. The one-second poll ticks the store, for another
  tab's or process's writes and new minutes, one tick at a time: a clock that jumps would fire a
  burst that holds up what follows. Reminders' looks are never skipped by the page; the app takes
  those asked for while one is under way as one after it.
- **Landing is judged against where focus was when the turn arrived**, never later: a turn can
  arrive while the person has already moved on. It lands on the main list's row in hand while
  focus is still on the same row of that list, or lost, or wherever React Aria put it when that
  row went; or, for a turn that closed a dialog, given back to where the dialog was opened from
  (`opener`, noted as each dialog takes focus); or from anywhere, after a command that went to a
  place or a day (`ViewModel::went`), once any question it asked is closed, but never from one of
  the screen's own buttons (`data-screen-actions`), which keeps focus to be pressed again. Each frame it waits asks again, so a move to another row, the
  details or the sidebar meanwhile stays where the person took it, a row clicked that focus was on
  already among them (`moves`, counted as each `Focus` is sent). It lands on the row in hand
  in the latest screen, which a move reported since may have changed.
- **Focus lost as a dialog closes is given back by the page** (`session.ts`, once it has stayed
  lost): React Aria does not always (WebKit).
- **A form keeps its own value while its typing is on its way**, and takes the last answer's
  values once none is: an answer for earlier typing would otherwise undo later typing, and a
  kind's flags would never arrive. One hook does it for every form and field (`useTyped`,
  `typed.ts`). `tests/typing.spec.ts` serves the worker with its answers late (`slowWorker`).
- **Turns are said in the order they came** (`speaking`, `session.ts`): each one's words wait for
  the landing and the words of the one before, while it is drawn at once.
- **A refusal is said each time** (`ViewModel::refusals`, a count): the same answer refused again
  leaves the same words at the field, which a screen reader is told nothing of. A question's is
  said, the block form's is a new alert.
- **A core that traps is said, not waited for** (`onStopped`): its module is poisoned and the call
  may never answer, so the worker, which alone hears of it, posts `STOPPED` (`stopped.ts`), and
  the page shows the core's Lumenna Stopped Responding with a Start Again button, a reload, and
  nothing left to type in. An event sent that fails is the same.
- **An error while drawing is said the same way** (`Drawn.tsx`, an error boundary around the page
  within `App`, so the reminders, the ticks and the backups go on, and another around `App`): the
  app is alive in the worker, holding the drafts, the lines and the dialogs, so nothing is loaded
  again. The page is drawn again only as Start Again is pressed, never by itself, and each press
  the error comes straight back from does more: the page as it was, then from Tasks, then loaded
  afresh, which alone loses what was typed. Each time it is a new alert, or it would not be said.
  The page's keys do nothing meanwhile (`keyed`), since an undo would be neither seen nor heard.
  `tests/stopped.spec.ts` throws in a component by name (`window.breaks`).
- **The page's title says the running timer** (`App::timer_line`, the menu bar item's own words),
  from any place and in another tab's strip, and is the app's name with none running.
- **A build's page has a policy** (`policy()` in `vite.config.ts`, a meta tag: this origin's own
  files alone, no script inline), tested by `npm run test:pwa`. The worker's own, and who may
  frame the page (`frame-ancestors`), can only be response headers, so they are the host's to
  send; the worker's must allow WASM (`wasm-unsafe-eval`) and the relays (`connect-src`).
- **A tree's `selectedKeys` is memoized by the key it holds**: React Aria says "… selected"
  whenever it is handed a new selection while the tree has focus, so a fresh array each draw
  says it again and again.
- **A command key waits for what is on its way** (`settled`): going to a place is a round trip,
  and a key pressed straight after Go to Trash must act in the trash. Keys run in the order
  pressed, each after what the one before it sent (`commands` in `App.tsx`), or a later key
  acts on the screen before the first has changed it. A deferred command keeps trying each frame
  for a moment once it has gone to its screen, which may not have drawn or cannot act yet (a day
  still loading), and gives way to a command run since; no component mounting runs one, since
  Trash, History and Tasks are one component, mounted all along.
- **Three engines**, each in CI: `npm test` is Chromium, `npm run test:webkit` Safari's engine and
  `npm run test:firefox` Firefox (whose ephemeral contexts open the store as they are;
  Playwright's Firefox may not start on a Mac, so run it on Windows or Linux). **Playwright is
  pinned exactly**, and `playwright-core` with it (axe's peer, which npm would otherwise take
  newest, a second copy whose `Page` the tests' is not). Each version brings its own browsers: 1.65's Firefox crashed the
  page as axe ran its audit (`frame.evaluate: Page crashed`), where 1.66.1's (162) passes, so try a newer one
  with `npx playwright test --project=firefox tests/app.spec.ts` before moving to it (on a Mac, in
  `mcr.microsoft.com/playwright:v<version>-noble`). CI runs WebKit on a
  Mac (each browser is a job of its own, given the core `web-build` made, as it ships), since Linux's MiniBrowser aborts at every launch
  with a persistent profile; there a test that fails once and then passes is reported flaky, for
  WebKit's timing. A WebKit test gets a persistent context (`tests/fixtures.ts`): an ephemeral
  one is a private window, which refuses the private file system the store is in. WebKit's
  persistent contexts share one origin's storage, so each test empties it first and they run one
  at a time.
- **Playwright's clock does not reach the worker**, where the core reads the time. Tests that
  need a fixed day serve `worker.ts` with a shifted `Date` in front (`at` in
  `tests/planner.spec.ts`).
- **A page is printed from a hidden frame** (`print` in `session.ts`, `iframe[data-print]`), so what is printed
  is the page alone; Ctrl+P is the app's own Print, which asks what first.
