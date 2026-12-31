# The host

Read when working in `crates/host/`: the command surface's operations, the RPC server, and
driving sync (`sync.rs`; the sync crate's own rules are in `crates/sync/CLAUDE.md`). The root
`CLAUDE.md` holds what every part of Lumenna shares; this is what is easy to get wrong here.

## Accounts

What this device signs in with (`accounts`, the `sync` feature): a token, a private address, or a
sign-in. No import and no calendar keeps one of its own, or asks a service without
`account_access`, which renews a sign-in about to run out.

- **They are never in a document, an export or a backup**: local values of the store
  (`account:<id>`), each sealed under one key kept apart from the file. What a device writes of its own
  into the device list is their names alone (`note_own_accounts`), so the others can say who has what.
- **One is handed to another of the person's devices over the connection they sync on** (`uses.rs`,
  `Node::hand`), never through a document, and sealed there under that device's own key. It waits in the
  account (`Held::handing`) until both are awake, tried again as the service runs (`follow_handing`), and
  left alone a while after a refusal. Unpairing takes none back, and says so (`kept_by_unpaired`),
  and what was still to be handed over is not (`forget_handing`), or it would be, unasked, once the
  device is paired again.
- **A calendar's address is one too** (`feeds.rs`, service "Calendar"), known by the address and not its
  name, which two calendars can share. What is known of the last answer (its ETag, when, why not since)
  is a local value beside it, `calendar:<account>`; a process says there that it is reading, by a write
  only one can make. The identifier of the calendar leaves out a name and password in the address.
  One followed no more is let go of a day later, so that undoing its removal asks for nothing.
  Adding one is put on the undo history as the opposite of removing it (`calendars::added`,
  `Store::take_in_recorded`), so that undone it can be followed again.
  **An account can hold many calendars** (`State::calendars`, each `Known` by itself): one that cannot be
  read holds up no other, and one the server lists no more stays, saying so. What a server sends is taken
  only whole: an answer cut short, or with one event it could not give, would have the rest look removed.
  Following several is one write and one undo (`Store::take_in_recorded`).
  An address holds no sign-in, so it alone is sent on where it is redirected (`Redirects::Followed`),
  never from https to http.
- **Google's and Microsoft's are read by each one's own interface** (`online.rs`, `google.rs`, `graph.rs`), signed
  in to in the person's browser (`sign_in_calendars`, given how to open a page; RPC and the web have none and are
  refused). It waits there up to 15 minutes, one at a time, a new one letting the last go with nothing said, and
  asks only to read. Where the page comes back to the app (`ComesBack::to_the_app`), there is no port: the app is
  given the address (`came_back`), or none where it was closed; anything can open such an address, so one that is
  not this sign-in's leaves it waiting. Google knows the app on Apple's devices and on Android as a client each of
  its own, so a sign-in keeps the client it was made as (`Grant::client`), and is renewed as that one on every device.
  A developer's build has both services answered for where `LUMENNA_TEST_SIGN_IN` says, a port of this device's, for
  the apps' own tests. What either has is written as iCalendar and read as any calendar is (`device::written`), so no
  service has rules of its own. A next page is asked for only of the service itself, since the sign-in goes with
  it. The tests' stand-in is `online::answered_at`, for the thread that asks.
- **The app reads the calendars each minute they could be due, syncing or not** (`NetworkRequest::ReadCalendars`),
  as the sync service does for a daemon: a person with one device never syncs. One process reads at a time.
- **What the device's own apps hold is read by the app alone** (`device.rs`, `Secret::Here`): a process with no
  reader (the daemon, `lum`) leaves it, and `device_changed` has it read a minute on, not an hour. A calendar
  there is known by this device's identity and its own, so two devices with one calendar have two, whose
  meetings are one block.
  Being no secret it is kept unsealed, so no keychain is asked for it nor has to be there.
- **A password goes only over https, or to a server on the person's own network** (`dav.rs`), wherever the
  server sends the question on to. `LUMENNA_TEST_CALDAV="<address> <user> <password>"` runs the one test
  against a real server, in a container.
- **What asks a service first runs apart from the store's thread** (`act_online`): the answer is fetched
  with nothing held, then taken in as one edit. An account is kept only once its service took it.
- **Where that key is, is said beside it** (`accounts-key`): the platform's keychain (`keychain.rs`:
  Apple's, Windows' Credential Manager, the Secret Service), the app's
  (`keep_accounts_with`, for Android's Keystore and a browser, which only the app's own language
  reaches; asked only once there is something to seal or open), or the file itself, on a device
  with none. **Never the file because a keychain is shut or failed**: that is said, and nothing is
  kept.
- **A keychain is asked only as an account is added or opened**: a Mac or a desktop may ask the
  person first, which nothing may cause as Lumenna starts.
- **Two processes agree on one key** (`replace_local_value`), and one renews a sign-in at a time
  (`accounts.lock`): a service that gives a new refresh token takes the old one back.
- **Nothing a service says reaches an error, a log or `Debug`**, and an answer is read no longer than
  `LONGEST`.
- **The tests touch no real keychain and no service unless told**: `LUMENNA_TEST_KEYCHAIN=1` (`none`
  on a machine with none) and `LUMENNA_TEST_ONLINE=1`, in the test machines and containers alone,
  never on a computer in use.

## The RPC server

The surface over JSON-RPC (`crates/host/src/rpc`, the `rpc` feature), for Emacs, and for the
BTSpeak tests to seed and check a store. `lum rpc` serves it on stdio to one client. Whichever
process holds the device's sync endpoint — `lum`'s daemon, the Mac, GTK or Windows app, or a
process with no screens through `Device::keep_in_sync` (BTSpeak's background service) — serves
it at the profile's address (`endpoint::address`: `<profile>/lumenna.sock`, or on Windows a
named pipe named from the profile's path) to any number of clients, for as long as it holds the
endpoint (`Endpoint::serve`, `Lumenna::serve_commands`).

- **A method calls the surface's operation and returns its record in the `rpc::api`
  envelope**, the one `lum --json` writes, so no transport drifts from another.
- **Each client gets a store connection of its own**, so what it writes is another
  connection's write to the process serving it, which already redraws for those by
  `outside_version`.
- **`sync` runs on the holder's own service**; `Lumenna::sync_now` anywhere else on the
  device asks the holder over this address, with `local_only` when that was asked for, which a
  holder open to the internet refuses. `initialize` says what is answering
  (`process`: `daemon`, an app's name, `lum rpc`); a second daemon is refused by it, while a
  daemon finding an app waits its turn.
- **`lum rpc` relays to a running holder** (`rpc::relay`) before serving on its own. Emacs on
  Windows cannot open a local socket or a named pipe, so it starts `lum rpc`, which reaches the
  running app this way.
- **Three ways to ask "did something change"**, for three questions. `refresh` says whether
  *that call* took anything in, so any other call can use the answer up. `version` moves for
  every write, this connection's included: for a sync loop. `outside_version` (`PRAGMA
  data_version`) moves only when another connection commits: for redrawing after `lum` or
  the daemon wrote. `lumenna/changed` is pushed from `outside_version`, polled once a
  second; built on `refresh`, a request just after another process wrote would take the
  change in and the push would never go.
- **No row numbers**: the server addresses records by identifier only. The last listing is
  one file per profile, so a resident server and a shell would overwrite each other's
  numbering.
- **`task.erase`, `task.erase_permanently` and `erase_everything_deleted` require
  `"confirm": true`**: nothing here can prompt.
- **A method refuses a parameter it does not take** (`TAKES`, checked before it runs), as
  `assist` does: a typo must not pass for a parameter left out. `TAKES` is the
  list of methods too, every one `answer` has an arm for, which a test reads from the source to
  hold them equal.
- **A path is refused unless whole** (`backup.to`, `restore.file`, `export.output`,
  `import.file`, `config.set backup-dir`): a relative one would be the server's working
  directory's, not the client's.
- **`reminder.give` gives this device's reminders** (`deliver_reminders`, taking the reminder
  lock for the connection); `reminder.deliver {id, on}` is `lum reminder deliver`'s, which
  devices one fires on. `reminder.deliver` without an `id` still gives them, its name before
  `reminder.give`, for clients built before it (Emacs's). `reminder.edit {id, when, on}` changes
  when one goes off, or where, or both in one change (`Lumenna::change_reminder`).
- **`assist {operation, args}` runs an operation of the assistant table** through
  `Lumenna::assist`, its arguments read by `rpc::assist` (`arguments_of`, which `lum mcp` and
  `lum assist` read theirs with too) and a name the operation does not take refused. One that
  `confirms` needs `"confirm": true` among its `args`. `assist.list` is the table, the
  `Operations` record `lum assist --list --json` writes (`api::Operations::all`, one for both,
  and a test in `apps/cli/tests/rpc.rs` holds them equal). `complete {kind, text}` is
  `Lumenna::complete_typed`: what could come next at the end of a line, a filter, a project's
  or a label's name. The PowerShell module speaks only these three, over one `lum rpc` for its
  session; a holder from before them (an app or daemon `lum rpc` relays to) answers none.
- **A real erasure is followed by every process** (`follow_erasure`, around every operation in
  `Lumenna::with`): when the store's generation is not the one its automatic backups were last
  taken of (`backups-of`), they are deleted (this store's alone, where
  another profile's share the folder) and one is taken afresh. It is refused while a
  paired device runs a version from before generations (`too_old_to_follow`). It never fails
  the operation it runs beside: a backup folder it cannot clear is said as a notice, not
  tried again by this process, and `backups-of` is left for the next process to try.
- **Two framings, chosen per message by what arrived**: newline-delimited JSON (MCP's stdio
  transport) and `Content-Length` headers (`jsonrpc.el`). A reply is framed as its request. A
  byte order mark where a message starts is passed over: .NET Framework writes one into a
  child's input when the console's code page is UTF-8, before its client sends anything, so
  Windows PowerShell 5.1's `lum rpc` would otherwise refuse every request on such a console.
  A message, or a line, longer than 64 MiB (`LONGEST`) is passed over and answered as a parse
  error, never read into memory: one bad header used to abort whatever served it.
- **The socket is made where only its user can reach it, then moved to the address**, so it
  is never another user's to open, even for a moment; and a holder giving the address up
  removes it only if it is still its own socket (by device and inode), never the next
  holder's.
- **Spans are UTF-8 byte offsets.** A client that indexes by code point converts both ways.
- **`pair` replies when the pairing ends**, talking in between through `lumenna/pairing`
  notifications (`{code, name}`, then `{words, number}`, and `{note}`, a sentence on what happened as it
  goes on, any words before it no longer asked about); the client answers `pair.confirm {match,
  number}`, the number the words came with and each once, or `pair.cancel`, and the server keeps
  answering everything else. One pairing at a time. `find: true` looks on this network with no
  code, `code` joins, and neither waits with a code. A no goes back to looking or waiting, so
  `{words}` may come more than once. In the host it is `PairingStep` told and `PairingAnswers`
  answered, one made for each pairing before it starts, its numbers never another pairing's.
- **The app, for a client that cannot link it** (`app.*`, `Apps`, `AppSession`): at a client's
  first `app.*` call the server opens an `App` over the client's own connection
  (`lumenna_ffi::rpc`, given by whoever serves: `lum rpc`, the daemon, a desktop app,
  `Device::keep_in_sync`), each of the client's buffers a screen. `app.send {screen, event}`
  takes a `ShellEvent` in its serde shape; every turn comes back as a `lumenna/turn`
  notification (`screen`, `seq`, `view`, `lines`, `said`, `refused` where that says why something was
  refused, `files` with base64 `data`, `notices`, `background`), worded in English in the clock `app.clock {twenty_four}` gave.
  `app.view`, `app.close`, `app.still`, `app.tick`, `app.in_front`, `app.complete` (at
  keystroke rate, straight from the store) and `app.drawn {screen, width}` (what the screen shows
  drawn in text, `lumenna_app::sketch`, asked for only while a client shows it) answer the rest, and
  `app.dragged {screen, block, row, to}` moves a block from a row of that to another, or changes its length. A client keeps no copy of any rule
  and writes no word of its own: there are no form helpers over RPC, since the app's own forms,
  questions and words are what a client draws, and every fixed word around them is
  `app.words {capitals, device}` (`lumenna_app::words::ShellWords`), asked for once. In a `lum rpc` of the client's own (nothing
  else held the endpoint, or it would have relayed) the app keeps the device in sync once
  paired, as every app does, and serves the profile's address while it holds the endpoint
  (`Apps::keeps_in_sync`); wherever the process's own service syncs, it never does.
- **`lum rpc` takes backups at start and hourly** (`Host::backups`), as the CLI takes them
  before a command; a daemon or app serving the address takes its own.
- **Hooks (`hooks.rs`) are run by one process at a time**, by `hooks.lock` (`take_hooks`), never the sync
  lock: an app, the daemon, or `lum rpc` for as long as its client is there. Each hook and what it last saw
  (the documents' heads and the generation, `Store::standing`, read back by `snapshot_at`) are lines of the
  device's own settings, so whichever process takes over goes on from there. What it saw is written before it
  does anything: at most once, never twice. A read of the past that the store cannot make (a restore, an
  erasure) starts afresh rather than tell of everything as new.
- **A hook's own change is its own** (`since`): a hook in the chain that led to it is not set off by it. A
  program's change cannot be told from a person's, so one set off in look after look is turned off and says so
  (`MOST_LOOKS`, counted in `Lumenna::lately` for a platform whose every look is its own), but one that only
  notifies, which changes nothing.
- **`hook.list`, `hook.try {hook}` and `hook.follow {ahead, happened, notify}`** are RPC's: with `happened`,
  each thing that happens from then on is a `lumenna/happened` notification (a `Told`, as a program is given
  it), and with `notify`, what a hook shows is `lumenna/notify {text}` where the server is the client's own.
  Adding one is `lum hook add`'s and the app's alone.
