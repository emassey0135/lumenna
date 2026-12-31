# The app's inner workings

Read when working in `crates/app/` or `crates/bridge/`. The root `CLAUDE.md` holds the app's
contract with every shell; this is how the app keeps it.

- **The store's effects are Crux middleware** (`crates/bridge`, Crux pinned at 0.20.0, whose
  middleware is marked experimental): `Watching` (the `Watch` stream) and `Writing`
  (`HostRequest`) hand both to one `StoreWorker`, which answers them in order off the caller's
  thread, a thread of its own natively and a task on the event loop in a browser, and answers
  every watch again when a `Store::tick` finds the heads or the minute moved. A network request that
  wrote is answered by the same worker (`Store::answer`), the store told first: `tick` only asks. What reaches other
  devices (`NetworkRequest`: syncing, pairing) is a third middleware, the platform's, since each
  syncs on its own runtime (`bridge::stack` takes it); a pairing answers its request more than
  once, and so does a sign-in made in the browser: where that is (`NetworkAnswer::Browse`), then what came of it. A resolver must never be called inside `try_process_effect` (Crux asserts it): every
  middleware hands its work on through a channel. **One step of the app at a time, what it left
  handed on before the next** (`bridge::Steps`): whatever sends an event (`bridge::update`) or
  resolves an answer off the event loop does it in a `step`, or a quick answer is said before what it
  answers. `Busy` counts the store's work under way, so a
  test can wait until the app is still: the flow tests' own `Session` waits on every call.
- **The app is screens** (`Model::screens`, each a `Screen`): a window, an Emacs buffer, a tab,
  each with its own place, row in hand, folding, filter, question open, forms and landing. An
  event goes to one (`Event::On(screen, event)`; screen 0 without one), and what it asks for
  comes back to it (`map_event`, `Event::Back`), as what it says is said there (`Announce::screen`,
  `bridge::shell_on`). What the device holds alike — the store, the clock and capitals, what the
  shell keeps running in the background, the moment proposals are made against, reminders due,
  syncing — every screen holds a copy of, given to the others after each turn
  (`Screen::share`); the store, the clock and the capitals arriving are taken in by every
  screen. A screen opens with the person's first event on it, over the store as another holds
  it, and `CloseScreen` closes it: an answer that comes back for it afterwards goes nowhere,
  but the store it carries is given to all, and what it asked for the device (a look for reminders, a
  sync) goes to the first. The
  first is only put back to how a new one opens (`Model::close`), and what it had asked for itself is dropped alike (`Screen::closings`). The
  view is every screen's (`Views`); a shell draws its own (`Views::screen`). Through
  `lumenna-ffi` a shell addresses a screen with `App::send_on`, `view_on`, `lines_on` and
  `close_screen`, and each `Turn` names its screen: one per screen with a view it has not drawn
  or something to say or save, so a batch that left a screen as it was draws nothing there.
- **The person can move on before a write is answered**: a write's answer that comes after an
  `Event::Focus` the person made since they last acted leaves the row they moved to in hand
  (`Screen::moves`, `acted_at`), rather than pulling them to the row the write would have put
  there.
- **A write's answer goes only to what waits on it**: every write goes out with `write`, numbered
  among the screen's (`Screen::writes`), is kept with what it is for until it is answered
  (`Screen::under_way`, each a `Writing` with its `For`), and comes back as
  `Event::Wrote(number, answer)`. Only what was sent with it is closed, cleared or refused: the
  question (`Open::writing`), the quick-add line (`adding`), the block form (`Form::saving`), the
  proposal's screen (`Sheet::applying`), the task's details, the setting, the reminder. What was
  typed since is kept, over what was sent: a details draft becomes the task as it now is with only
  those fields changed, a new block's form the form of the block made. The same Save or Add
  pressed twice sends once. `host` is for reads alone.
- **A place shown follows its record** (`Screen::take`, which every new store goes through): a
  place is held by its record's identifier with its name and query beside it, so when the store
  moves, one renamed, or a filter given another query, here, on another device or by Undo, is
  read again (`Place::found`) with its row and its filter kept, and one deleted goes to the
  tasks, never to another of its name. Opening one already gone is refused. Only what a person goes on to (a place
  renamed or made from the sidebar) is `after_place`'s.
- **What a turn reads again is read once per store** (`Screen::worked`): the listing of the
  place shown and the day's plan, kept with the store they were read from until it, the place or
  the query moves. `Views::one` builds one screen's view alone, for a shell drawing one of
  several. When the store moves, every other screen settles its rows in hand (`Model::share`).
- **A row in hand that goes leaves its place to another** (`held::Spot`, the main list's and each
  side list's): the place is just after the nearest row that was above it and is still shown,
  never an index, so rows that went or came above it in the same change do not move it. Something
  new put right there has it; with none left above it is the first row, with nothing after it the
  last. A filter typed that hides the row in hand is no different: the next match after it is in
  hand, else the last before.
- **A side list acted from holds what a write made there** (`settle_sides`), else the row in
  hand, else its first; while the person acts from one, a key is that list's and never falls back
  to the main list's row, an empty list's too. Going to a place or a day hands acting back to the
  main list (`Screen::leave`).
- **A key or a letter names its row** (`Event::KeyOn`, `LetterOn`; `asking::key_on`): `turn` puts
  the row in hand first, as for `ActOn`, and one gone is refused (`no_longer_here`) rather than
  run on the row now in its place. A command that is no row's runs all the same.
- **A new effect or shell event reaches every shell's code at once**: `bridge::Shell`, the
  ffi's `Turn` and `deliver`, the RPC turn notification (`crates/ffi/src/rpc.rs`), the web's
  core (`apps/web/core/src/app.rs`) and the flow tests all match on them. BoltFFI cannot leave a
  variant out, so the shell's events are `ShellEvent` (`shell.rs`), the app's `Event` less what
  its own effects answer, converted each way by exhaustive matches.
- **In a view no row carries its actions whole**: `view::offer` takes them, and the app works out
  the row's own again (`asking::actions_on`) when a shell's `ActOn` names it. The exceptions are the
  reminder list's own Add Reminder, whose question's words a shell draws as its field, and
  `asking.action`. `Run` works on a side list's row while the person acts from it, so a key a
  row does not offer is refused in the core's words on every list. A default in a reminder list
  offers nothing, and what a reminder of its own offers is refused there with why
  (`Screen::holds_a_default`, `records::reminders::DEFAULT`).
- **A reminder due and set for later since leaves the list** (`due::set_for_later`): its own time
  changed, or its task or block moved. Listed still, its Dismiss would silence the later one, which
  is under the same key.
- **What the app decides, in full**: besides the root's list, a new saved filter's two
  questions, Go to Day, a reminder's block shown on its day and put in hand (`ShowBlock`),
  a pick's length asked once one is picked, which occurrences of a repeating block a change is
  for (asked first), a proposal's checks, partial applies and other options, a code typed while
  pairing waits, and an overrun's Replan dismissing it once something is replanned. A place
  gone back to opens as `Screen::left` keeps it. Applying a proposal is a `HostRequest`, since
  the host checks the day has not moved.
- **A letter is the core's** (`braille.rs`): `Event::Letter` runs the row's action of that
  letter, the shared table's command where `ACTION_COMMANDS` names one, a row with several of
  the kind asking which (`Purpose::Which`), else the reminder list's own, the day's and the
  place's own (`screen_actions::place_action_ids`); only the screen in front's, so a side list
  does not fall back to the place behind it. On Home (`Screen::home`, acting from the sidebar) a
  letter is Home's places' and its own actions' first (`home_letter`), then the sidebar row's. Refusals go through `refuse`, so `Announce::refusal` is set
  (`screen::ScreenChange::Refused`). `Event::FindLetter` searches row *names* (`Screen::names`):
  a day's line starts with a time, so a block is found by what it is called.
- **A screen's own actions and Home are `screen_actions.rs`**: which ids each place offers
  (`place_action_ids`) and Home's (`HOME_ACTIONS`), their records built as the view is (after the
  capitals, over the sidebar as cased), and Home a flag on the screen (`Screen::home`) that
  opening a place (`Screen::go`, `show_day`) clears. Home acts from the sidebar (`acting =
  Side::Sidebar`), so `Key("open")` there opens the held place (`open_held_place`). A new screen
  action needs a letter in `braille::COMMAND_LETTERS` and a way to run in `Lumenna::command`; its
  tests hold every one in the braille menu bar with its hot key, and every menu bar command
  reachable without one.
- **A dialog's controls are `dialog.rs`**, built from the view and its lines like the rest of the
  screen's description, one builder per form (`question`, `task_form`, `block_form`,
  `quick_add`, `settings_page`). A field added to `TaskFields` or `BlockFields` is read by its key
  in `details::get` or `blockform::get`, as `details::set` and `Form::set` write it; a
  new way a control sends needs its arm in `control_event`, which every shell goes through.
  BoltFFI scans field types by their imported names: a field's type written as a path
  (`crate::dialog::DialogShown`) fails its scan.
- **The screen is built beside the lines** (`screen.rs`, `Turn::described`), not on the view: a
  row's line is the device's clock's, and what changed needs the view before (`deliver`'s
  `drawn`).
- **Every turn carries its screen's lines** (the ffi's `deliver`, the web's core), and a day
  newly shown (`Shell::Heading`) is said as "<day>. <summary>" (`speech::summary`) before it
  reaches the shell.
