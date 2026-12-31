# The Emacs client

Read when working in `apps/emacs/`. The root `CLAUDE.md` holds what every part of Lumenna shares; this is what is easy to get wrong here.

`apps/emacs/`: Elisp over `jsonrpc.el`, built-in libraries only, drawing the Crux app, which
runs in the process serving RPC (`app.*`). Each Lumenna buffer is one of its screens; a buffer
opened from another — a proposal from a day, a reminder list from a list — draws the same
screen (`lumenna--attach`), and Home's buffer `*Lumenna*` is screen 0. Tests are ERT
against a real `lum rpc`, answering the minibuffer by rebinding the reading functions:
`emacs --batch -Q -L apps/emacs -l apps/emacs/test/lumenna-test.el -f ert-run-tests-batch-and-exit`.
CI byte-compiles every file first with warnings as errors (bar `lumenna-emacsvox.el`, which needs
Emacsvox), so the tests run the compiled code, as `package.el` installs it.

- **The socket, else a child.** `lumenna-profile-directory` repeats `lum`'s rule for the
  default profile, because the socket is found by path before there is anything to ask. A
  socket left by a dead daemon does not answer; then a `lum rpc` is spawned.
- **A buffer draws its screen's turns** (`lumenna/turn`, `lumenna--turned`): its view and the
  lines the app words, point kept where it was in its row or on the heading, in every window
  showing the buffer (`lumenna--draw-listing`), and moved to the row in hand only when the
  view's `landing` or `went` went up (`lumenna--landing`, `lumenna--redraw`). What a turn says goes to
  `lumenna-announce-function`, `lumenna-changed-functions` first with the action that led to it.
- **A project, a label or a saved filter has a buffer by its identifier**
  (`lumenna--place-buffer-name`, `lumenna--same-place-p`), since two can share a name: the buffer
  whose screen shows it already is shown again, renamed as the place now is, and a second of one
  name is `*Lumenna: Work*<2>`, as Emacs tells buffers apart.
- **A list's row is known by the app's key** (`Item::key`, the row's `:key`), never its `:id`: a
  task is on two days of Upcoming, and by its `:id` a redraw took point from the later to the
  earlier.
- **A command waits for the app and answers what it opens** (`lumenna--follow`): it sends its
  events (`lumenna-send`), waits until the app is still (`app.still`; still at work after half a
  minute, `lumenna--settle` says so as an error, so nothing is made of the old screen, sends nothing
  again, and follows the screen once it is still), then asks each question
  the screen has open in the minibuffer, a refusal asking again with why (the same one twice is
  told by `refusals`, its words being no change), fills in the block form (a new one asks its
  essentials, or every field with a prefix argument), and opens what the app opened as a screen of its own (a proposal, a reminder list,
  `lumenna-followed-hook`). The row is put in hand only as it is acted on (`ActOn`), never as
  point moves. A form a question names (`lumenna-define-form`) is the client's: a task's
  details, a screen of its own holding the task (`Details(Show)`).
- **Settings' own buttons are rows** (`lumenna--store-rows`, from `settings.offered`): RET or
  `.` hands the action back naming `Settings`, the row's `:on`, which `lumenna--acting-on`
  takes before any list's name for a row. Never a key: erasing is a line chosen, then asked.
  The settings listed are those on the app's `pages`, which leave out what this device has not
  (the clock, Emacs's own); never a filter of this client's.
- **Home is screen 0** (`Home`, the view's `home`; `lumenna-home-mode`, what `M-x lumenna`
  opens): its places, then its own actions as lines. Its row in hand is the sidebar's, held as
  a line is acted on (`Hold(Sidebar)`), and RET on a place or heading is the core's Enter
  (`KeyOn(row, "open")`): a heading folds, and a place the app goes to *on screen 0*, where here every
  place is a buffer of its own, so `lumenna--home-open` opens that place's buffer as any other
  is opened and puts screen 0 back over Tasks with Home shown (`lumenna--home-again`, saying
  nothing). Anything else that takes screen 0 off Home (a project made or renamed there goes to
  it) is put back after the command (`lumenna--home-kept`, last on `lumenna-followed-hook`).
  Over Tasks, so a task added from anywhere, which goes through screen 0, starts with no project.
  The group buffers (Projects, Labels, Saved Filters) are screen 0 too and inherit its RET;
  opening one unfolds its heading (`Key("projects")`), which folded would list nothing.
- **A screen's own actions are the app's** (`screen_actions`): `,` chooses one by title
  (`lumenna-screen-action`), the mode's menu ends in them (a `:filter` submenu read as it is
  drawn), and Home lists them as lines. Each is sent as `Key(id)` but those in
  `lumenna-screen-action-commands`: the shell's own (`shell`: filter, keyboard help, About,
  reminders due) and those whose screen is a buffer of its own here or whose line is the
  minibuffer (New Task is `lumenna-add`, Settings, Sync Now, What Should I Work On? in today's
  buffer). They are named together as every app names them (`ShellWords::screen_actions`). The hand-made keys stay (`a`, `[`, `w`…): Emacs binds a key per command. A row's key
  on one of Home's action lines refuses (`lumenna-press`), since it would run on the place the
  app last held.
- **Enter is the core's `open`** wherever RET was a row's own action: the day, a series in
  Blocks, the trash (restore), a device (rename), Home, a project's section (folded). A task's
  RET in a list opens the details directly: the core's `open` there is Edit, whose form is this
  client's, and a form opened through a question leaves the list's buffer current.
- **Depth is an outline level**: `outline-level` reads the `lumenna-level` text property, for
  Emacspeak's level announcements; the folding is the app's (TAB runs Collapse or Expand).
- **Every fixed word is the core's** (`app.words`, asked once as the connection opens, in
  Title Case as a computer calls itself; `lumenna-words`, `lumenna-word`): a key's description,
  a help's heading, a prompt, a refusal, a buffer's and a mode's name (`lumenna--buffer-name`,
  `lumenna--mode-name`, from Lumenna's name and a command's or a place's). A word with a part
  is a template, `%s` where each goes. A word found missing goes in `ShellWords` (`EmacsWords`
  for Emacs's alone, `crates/app/src/words.rs`), never here. Only what is said before there is
  a connection to ask stays here: `lum` not found, a contract `lum` does not speak, and the
  menu's name before Lumenna is first opened.
- **A list's keys are defined once** (`lumenna-define-keys`), which binds them, builds the
  menu, and lists them for `?` in an ordinary buffer. Each names its words as `lumenna-word`
  takes them: Emacs's own (`:next_line`), a command's (`(command "undo")`), a group's, or the
  row action kinds it runs (`(kinds "rename")`); the menu reads them as it is drawn (`:label`). A row's key runs the row's action of
  that kind (`lumenna-define-action`, `lumenna-act-kind`); `.` offers them all by title, and a
  key the row does not offer is still the app's to run (`Run`, `lumenna--run-kinds`), since a
  sitting's lacks go to its task: only what it refuses (a turn's `refused`) is an error, in its
  sentence. A key
  of the shared table is the core's whole: `d` sends `KeyOn(row, "delete")`, naming the
  row at point, so a key never runs on the row that took the place of one gone
  (`lumenna-press`), and what it runs (`keys::what_runs`) is never listed here; so do RET on the
  day (`open`) and a task's `b`, `m`, `s` and `w` (`lumenna-define-command`). In a task's own
  buffer the command names the details' task (`KeyOn(Details, id)`), and a refusal there is the
  details' (`Details(Run)`). `W` stays the row's own action, one Stop Waiting per task waited
  for, so the person chooses which. Sounds key on the
  action's `subject/kind`; a key's is learnt from the question it opens (`asking.action`), so an
  immediate one plays none until a turn names what ran. Not transient: Emacsvox reads a transient by asking
  whether its command was called interactively, and Emacs 31's transient wraps each command, so
  moving through one is silent.
- **A task's priority is its face** (`lumenna-priority-1` to `-3`, from the row's `priority`),
  read in a voice of its own (`lumenna-voice-map`).
- **A colour is two spaces in it** (`lumenna--swatch`), before a row's name and in a pick's
  annotation: blank to speech and braille, which hear the colour's word in the line, its light
  or dark value by the frame's `background-mode`, and nothing where the display has no colour.
- **No line shows an emoji**: the core's lines never hold one, and a task's buffer, which words
  its form's fields itself, leaves the Emoji field out (`lumenna--task-rows`); `e` still changes
  it, the block form asks it among the rest, and a project's is `E`, its row action.
- **Booleans come back as `:json-false`**, which is non-nil: test them with `lumenna--true`.
- **The clock is Emacs's**: `display-time-24hr-format`, told the app as it changes
  (`app.clock`), which words every time in it.
- **Three speech layers, each skipped where it would double up**: echo-area text; faces
  through `voice-setup-add-map` plus Emacspeak auditory icons; and under Emacsvox, facts on
  each line and events on the notification lane, whose rules are one per role and event (a
  rule per method plays the sound twice). Which change makes which sound, and what it is to
  Emacsvox, is one table (`lumenna-voice-events`). The Emacsvox layer is tested against Emacsvox
  itself (`test/lumenna-emacsvox-test.el`, skipped without it).
- **The day's own actions are its heading's**: the heading is the day's summary row, so `.`
  on it offers the plan's `actions`; `P`, `r`, `w`, `E` and `C` run them from anywhere in the
  day.
- **A proposal is the app's screen, drawn as checkable lines** (`lumenna-proposal.el`): SPC
  checks one (`Proposal(Check)`), C-c C-c applies, and the app's next proposal takes its place
  until it closes. `lumenna-proposal--now` fixes the moment for tests (`PlanFrom`). A
  reminder's `replan` button, and `r` in the due list, open Replan from Now.
- **Its background setting is `lum`'s sync daemon** (`BackgroundKind::SyncDaemon`, Sync in the
  background, `lumenna-settings.el`), since Emacs is not open all the time: `lum --json daemon
  status`'s `service` `installed` is told the app as `Background(Offered)` at connecting and as
  Settings opens, and a turn's `background` runs `lum daemon install` or `uninstall`
  asynchronously, the state read back answering the app, or `Failed` with what `lum` said; the
  sentence is the app's. A status asked before the last install or uninstall is not told
  (`lumenna--daemon-changes`): the app would take it for the answer. Tests stand a script in
  for `lum daemon` (`lumenna--daemon-program`), so nothing is installed.
- **Reminders are given through `reminder.deliver`** (`lumenna-reminders-mode`), which takes
  this device's reminder lock and says what came due; the app is then handed the same moments
  (`Due(Look)`, from just before the earliest firing to the moment delivered at), and lists,
  says and gives notices of what it finds (`ViewModel.due`); never `LookBack`, since what the
  app finds it says and notifies, and another process holding the lock gave it already. The due
  list draws that list from screen 0, each notice is a desktop notification, and every button is
  `DueEvent::Press` by the reminder's id and the button's (`lumenna-reminders--deal`; Replan
  pressed in today's buffer, which it opens over), so which
  are still listed is the app's: one dismissed on another device leaves it, and Snooze on a
  summary of what was missed is the app's to refuse. `lumenna-disconnect` stops the mode (`lumenna-disconnected-hook`),
  whose timer would connect again at once; connecting starts it again. A task's or block's
  reminder list is the app's.
- **A new connection draws every buffer's screen again** (`lumenna--leave-screens`,
  `lumenna--reopen-screens`): the new app has none of the old one's screens, so each buffer that
  opened a screen sends the events that opened it (`lumenna--opened-with`) to the same number,
  screen 0's buffers simply attach, Home's sending `Home` again, then the filter typed over its
  list and the day it was moved to (`lumenna--moved-with`), and a buffer drawing what the app opened on another's (a
  proposal, a reminder list) is closed. The reminders' timer connects again by itself, so it
  moves nothing: each is drawn once it is as it was, point on its row by key, and says nothing.
- **A field left as it was sends no value** (`lumenna-task-edit`, `lumenna-notes-save`): `Field`
  begins the app's draft from the task as it is *then*, so the value a prompt opened on, sent
  back, would be written over an edit that came in meanwhile. A field refused is let go
  (`Discard`) before it is asked again, or it would be saved with the next.
- **Notes are a screen of their own** on their task (`lumenna--edit-notes`), so they save with the
  task's buffer gone and over a new connection. The buffer closes only once they are saved, and
  one being typed in is gone back to, never filled again.
- **A question that comes by itself waits for the minibuffer** (`lumenna--when-minibuffer-free`):
  whether pairing's words match, and where to save a file. C-g on the words gives the pairing up,
  so the other device is told. The answer names its question's number, and a question the other
  device takes back closes unanswered (`lumenna--close-words`).
- **Tests never have the app look for a device**: `lum rpc` looks under the one service name, where
  another test or a person may be looking. What it would say is given (`lumenna-test--with-pairing`).
- **C-c C-r reads a filter on a screen of its own** (`lumenna--filter-readback`), closed again, so
  the list behind is not filtered by a line only read back.
- **The review's screen stays the review**: the core's `open` on a project goes to it on that
  screen, so `lumenna--review-activate` opens the project's own buffer and puts the review back.
- **A choice's reason is its completion annotation**, never part of the line chosen.
- **Tests seed the store through its own methods** (`lumenna-test--seed`), then tick the app
  and wait for it, as another client's write would reach it.
- **The drawing is the core's text** (`lumenna-drawing.el`, `app.drawn`): V in the day and in Weeks and Months puts it in a
  side window, beside the list or under it in a narrower frame, asked for again after each turn of the list's screen, and not a turn's.
  Nothing of it is ever said. The columns' titles are the header line, and the list's line at point is marked
  here, since the app does not hear of point moving. What a drag moves is the core's (`app.dragged`), by the block and row the button went down on, remembered then since the drawing may be drawn again, and the row it was let go of; unlike the other apps' it is not drawn on its way, since the text is the core's, and the app says the new time.
- **Hooks are followed over RPC** (`lumenna--follow-happenings`, `hook.follow`): each thing that happens is
  asked for only while `lumenna-happened-functions` holds something, looked at again at each tick, and every
  function is called from a timer, since one may ask the server something, which inside the reading of a
  notification would wait on itself. What a hook of this device's shows (`lumenna/notify`) comes only from a
  `lum rpc` of Emacs's own; a desktop app or the daemon shows it itself.
