# Roadmap

What Lumenna does not do yet, with the decisions already made about it, in the order it is
to be done. What is built is not listed: the code says how it works, and `CLAUDE.md` says
what is easy to get wrong. Packaging is the exception: each platform's packages are said
beside what they still lack.

**What Lumenna is for** (decided 2026-12-28): one person's time, managed better than anything else
does it. A feature belongs if it helps that person decide what to do and when, and get it done.
Managing projects among people, keeping notes and keeping a journal are other apps' work: Lumenna
takes from them what a plan needs, and links to the rest.

Every client gets every feature. A platform may get it later, never a smaller version of it.

The order (decided 2026-12-28): what other things rest on first, then what rests on it, and the
easier before the harder. A change that reaches every app is made in all of them at once, so
what touches the same forms and rows is grouped.

1. **Foundations**: done.
2. **Small features**: done, but for checks against other apps' own files.
3. **Calendars and views**: calendars read, then weeks, months and the timeline.
4. **Larger features that need no server**: hooks, several windows, the app inside an assistant,
   looking ahead, the Monarch and the Dot Pad.
5. **Servers**: a relay of our own, `lum mcp` at a public address, the encrypted store, the
   enclave peer, and the subscription that pays for them.
6. **Two-way connections**: calendars, then the tools employers use.
7. **Before the beta**: a full review, the manual, packages, and what only a hand can check.
8. **The beta and the release.**

Everything through 6 that is possible without waiting on another company's approval is built before
the beta, so that the beta tests it. **Alongside all of it**, since they take others' time and not
ours: the store accounts and their verification, the domain, and signing (Packaging, under 7).
Builds put on a device of our own from Xcode, good for a year on the paid account, serve for trying
the Apple apps meanwhile.

## 2. Small features

Done, but for what needs files or accounts of other companies' apps:

- **Check the importers against files the apps themselves made** (`crates/import`). On 2026-12-30 they
  were held to what is published of each: Todoist's own table of its columns and its API's reference,
  todo.txt's rules, Taskwarrior's description of its JSON, VantagePM's own export code, and samples other
  importers test with for Todoist, TickTick, OmniFocus and Google Takeout, none of which describes its
  file. Still to see in a real one: Todoist's backup (a repeat in another language, a reminder's
  columns) and its API with a real account; OmniFocus' since 4.7, with a planned date; TickTick's (a
  checklist's marks, the last day of several); and a Google Takeout with a repeating task, stopped and
  not. Taskwarrior's own export (2.6.2), a repeating task part done in it, was read back whole.
- **Apple Reminders** come with the device's calendars (3), and **Microsoft To Do** with Microsoft's
  sign-in (6). **Not Things 3**: it has no export of its own, only AppleScript on a Mac, so an import
  would read another app's private data; revisit if Cultured Code ships one.

## 3. Calendars and views

- **Calendar import**, read-only first (so the planner knows about real meetings); `lum calendar
  add|list|rm`. In this order:
  - A whole `.ics` file imports already (`crates/import`'s `ics`), but its fixtures are written by
    hand: check one Google Calendar exported, an invitation of Outlook's and of Apple's, and one
    called off.
  - Subscribed calendars, by their address (holidays, a team's published calendar).
  - The calendars a device already has: EventKit on Apple's devices, Android's calendar provider.
  - **Apple Reminders imported** (decided 2026-12-29), on the iPhone, iPad and Mac, since EventKit
    hands over reminders too, with a permission of their own: lists to projects, notes, priority,
    due dates, how they repeat and what is done. An import, not a sync: the person's tasks are
    copied once and are Lumenna's from then on, on every device (keeping a list in step: 6). Expect
    no subtasks, sections or tags, which EventKit is not known to give; check when building, and
    say what is left out.
  - What a source sets is refused when changed and offered by no action (`core::external`), but
    the forms still show it as theirs to change: the task and block forms leave out what
    `external::holds`, the block form says where the block comes from, and what only a source
    can do is worked out: ending a one-off meeting early (its length is the source's, though a
    repeating one's day is the person's), and marking done a repeating task whose date is.
  - CalDAV, Google and Exchange accounts, signed in to on one device and handed to others, which the
    accounts page does already for what is typed (`lumenna_host::accounts`).
  - **The sign-in in a browser**, with the first service registered that needs one: `Turn::opening`
    with a way back: ASWebAuthenticationSession on the Apple apps, a Custom Tab and an intent on
    Android, a loopback address on the desktops and the BTSpeak, the page itself on the web; a code
    typed on another device (`WithCode`) on a watch and the braille readers, where the service allows
    it. Google does not for calendars (its device flow admits sign-in, Drive's own files and YouTube
    alone), so there one is handed over. **One handed over is renewed by each device on its own**, for
    services that leave the older one good: Microsoft says it does, and Google's answer to a renewal
    shows no new one; try both. A service that takes the old one back is signed in to on each device.
    Google Calendar's API is open to any project, but its scopes are sensitive: an app used by the
    public needs Google's OAuth verification (no paid audit), and an unverified one is limited to
    100 people and warns them.
- **Canvas's calendar feed**, a student's private ICS address (Calendar, then Calendar Feed),
  subscribed to as any calendar is, but its assignments made tasks. Not Canvas's API: it needs
  a personal token (as good as the password, and some schools forbid putting one in an app)
  or a developer key from each school. What Canvas writes (`app/models/calendar_event.rb`):
  - Each entry's UID names its kind: `event-assignment-<id>`, `event-assignment-override-<id>`
    (a date of its own for some students) and `event-sub-assignment-<id>` are assignments, made
    tasks with a due date and time; `event-calendar-event-<id>` is an event, made an event block
    (anchored, taking no tasks), all-day where Canvas writes a date alone. Any other feed's
    entries go by the standard: a `VTODO` is a task, a `VEVENT` an event block.
  - Each title ends in its course's code (`Lab report 3 [BIOS 101]`): cut from the title, it
    names a project made the first time it is seen, which the person may rename.
  - Times come in UTC.

  Taken in through `core::external`: Canvas says an assignment's title and due date and an event's
  whole, and is only read. Done is the person's: the feed says nothing of submissions. The feed
  keeps only 30 days back, so what is asked for whole (`Fetched::whole`) begins today.
  The address is a secret, kept as a credential and shown only in its own setting. Moodle has
  a calendar export of the same kind; Blackboard and D2L Brightspace are unchecked.
- **Birthdays and anniversaries** from the platform's own contacts, as a read-only calendar of
  all-day events, where the platform keeps contacts (Apple's, Android's, GNOME's through
  Evolution's address book).
- **Sets of calendars**, shown or hidden together, as filters over blocks and imported events.
- **Week, month, quarter and year views**, with week numbers where the person turns them on
  (counted from the `week_start` setting): listings of days, each row the core's summary of a day
  ("Tuesday 15 December, 3 blocks, 2 tasks due"), Enter opening that day's view, moved
  through by day, week and month in words. A platform that draws grids draws one, each cell
  one stop saying its row; a screen reader is read the listing, as an agenda, which is what
  blind users of Google Calendar and Thunderbird are pointed to.
- **A visual, proportional timeline** on every platform, Tiimo or Structured style: the day
  drawn to scale beside the list every day view is now, perhaps the most valuable addition for
  people with ADHD. A second way to see the day, never in place of the list: a screen reader
  and the keyboard move through the same rows either way. The layout is the core's, as
  records (where each block starts and ends as a share of the day, lanes beside each other
  where blocks overlap, the line for now, a month's grid of days), so a platform only draws it,
  each with its own: SwiftUI's and Compose's layouts or a canvas, CSS positioning on the web, a
  custom GTK 4 widget, a Direct2D window on Windows (which already draws emoji with it), a
  watch's narrow bar, and in Emacs a text timeline of a line per quarter or half hour. No
  renderer is shared (Vello): it would draw rectangles, which every platform does, and leave
  focus, text and the screen reader to be made again on each. The drawing marks the row in hand.
  A block is moved and resized on it by pointer as well, which is the same Move and Length the
  keyboard's actions are.
- **Printing** a day, a week or a month. The core writes one HTML document, with real headings
  and tables and the timeline to scale; no script, nothing loaded from anywhere, every word
  escaped, since an event's are other people's. The platform prints it: the system's web view on
  Apple and Android (Android's gives no page numbers and takes no landscape from the page), the
  browser's own print on the web, WebView2's print dialog on Windows, or the browser where a
  Windows 10 has no WebView2; the browser on GTK, whose own printing is drawn page by page with
  Cairo. `lum`, Emacs and the braille devices save the file. HTML rather than PDF (decided
  2026-12-30): the system finds the fonts, emoji and other alphabets, it is read at any size, and
  most print dialogs save a PDF anyway. First try a month's grid across pages on every platform;
  if it breaks badly, the core makes tagged PDFs with Typst instead.
- **The same as braille**, a BRF file laid out for braille and not made from the page: a day is a
  line per block, its time first, what runs over indented; a week a heading per day; a month a
  grid of dates (seven columns of five cells, within 40) marking the days that hold something,
  then those days listed; and, if asked for, a proportional timeline: a line per half hour (or quarter
  hour, or hour), its time first, then a solid bar as long as the block lasts, the title beside
  its start, a second bar beside the first where blocks overlap, and nothing where time is free. The
  bars keep to columns of their own, explained in a key, or their dots would be read as letters.
  Made of ordinary cells, so any embosser takes it; smooth lines need a graphics embosser or swell
  paper, and wait until someone who has one asks (then BANA's tactile graphics guidelines). The
  list is still what a one-line display opens on. A sample day is read by a braille reader before
  it is built. Cells in a line, lines on a page (40 and 25 at first) and the braille table are
  settings, the tables English alone at first (UEB, contracted and uncontracted). Translated by
  **louis-rs**, which replaces liblouis (0.4.4, in beta, tried on 2026-12-30): UEB contracted takes
  23 MB while it is loaded and uncontracted 8, German, French and Japanese up to 30, so it is let
  go of once the file is made, on the 256 MB readers above all; it loads in a hundredth of a
  second on a Mac, runs in WebAssembly, and adds some 4 MB with every table, less with only those
  offered. It is LGPL, which an app whose source is open may link, its notice and licence shown
  with the app's.
  Still to try: its memory and speed on a reader itself. Not eBraille (`.ebrl`), which leaves
  embossing to a later version.
- **Invitations**, shown and answered, are two-way calendar sync's (6), since they need the
  person's calendar account. Until then an invitation is accepted in
  the account's own app, and read-only import shows it beside the blocks.

Calendar export stays decided against: Lumenna's blocks are not mirrored onto a calendar.
What goes out is one meeting the person shares, or an event block they write through
two-way sync to a calendar they chose.

## 4. Larger features that need no server

- **Hooks**, `lum hook add|list|test|rm`:
  - **Reactive, never interceptive**: a change can arrive already committed from an
    unreachable device, and convergence cannot be vetoed. Hooks fire after a change is
    durable, see before and after, may make further changes, and cannot report failure to
    the person who made the change (log it; show it in sync status).
  - Change events: task created, completed, uncompleted, updated, deleted; assignment
    created, removed; timer started, stopped; block edited. Time events, from the scheduler:
    block started, ended, upcoming(offset); day start, end; task due. A time event past its
    hook's maximum lateness (a few minutes by default) is dropped and logged: Do Not Disturb
    40 minutes late is wrong.
  - `Hook { event, filter, action, max_lateness_secs }`, the filter in the filter language.
  - **Local only, never synced**: a hook running `ssh` belongs to one machine, and synced
    hooks would be remote code execution for anyone who can write the document. On one
    machine only the sync-lock holder runs them.
  - The event is JSON on stdin in `lum --json`'s shape, common fields in the environment.
    argv is run directly, without a shell unless asked. Windows: `pwsh -NoProfile
    -ExecutionPolicy Bypass -File` (without Bypass, unsigned scripts fail silently).
    Android: a broadcast, `com.lumenna.EVENT`, for Tasker and the like.
  - With nothing resident, hooks run late over the backlog; there is no ordering across
    devices; an always-on peer is the best host.
  - The time events run on the scheduler reminders use, where the planner's overrun warning runs
    already.
- **More than one window**, each with a place of its own: the Crux app already holds screens
  (`Event::On(screen, event)`, `Views::screen`, `App::send_on`, `close_screen`), each with its own
  place, row in hand, folding, filter and question, and Emacs uses a screen per buffer; every
  native shell still uses screen 0 alone. A New Window command on the Mac, Windows and GTK; the
  iPad's and the Mac's scenes (and a place opened in a new window from its context menu);
  Android's multi-window and a phone's split screen where it allows. Not the web client: one tab
  owns the store (a Web Lock), so a second tab is a Crux app of its own with no store to show.
  What a screen announces goes to its own window's live region; what the device holds alike (the
  store, the clock, reminders) is already shared between screens.
- **MCP Apps** (the extension, official since January 2026; Claude and ChatGPT draw them): the
  whole app inside the assistant's conversation, so a person who asked for today sees the day
  and acts on it there. Decided:
  - **The Crux app runs in `lum mcp`**, as it runs in `lum rpc` for Emacs: each MCP App on
    screen is one of its screens (`Event::On`). The page is the web client's drawing layer,
    the same React Aria components over the same `ViewModel`, fed each turn as a tool's result
    instead of by the WASM core; a key or a click goes back as one tool (an `app_event(screen,
    event)`, offered to the page and not the model), which answers with that screen's turn.
    What is announced goes to the page's live region, as on the web. The page carries no WASM
    and no store, so the store never leaves the device and the snapshot never enters the
    assistant's page.
  - **One page for every tool, opened at a place** by `records::launch` (`today`, `task:<id>`,
    a proposal): every view and form is there, because the whole app is, and the person moves
    anywhere from where it opened.
  - **The model is told what the person did** (`updateModelContext`, the core's announcement),
    so "move it to tomorrow" after a change in the page means the row just changed.
  - **Proposals are the first use**: the model asks for Plan the Day or Replan from Now, the
    page shows the whole proposal, and the person accepts it there, as the planner's rule asks.

  Before building past a first page: whether Claude asks the person to approve each tool call
  the page makes (if it does, a key press each is unusable); whether Claude's page gives a
  screen reader the iframe's focus and live region (check VoiceOver and NVDA first); and the
  sandbox's limits on a bundled page. A page is not pushed what changed: it asks for its
  screen's turn when shown and on a slow timer. Through cloud MCP every event crosses the
  assistant's cloud, so moving through a list stays in the page and only a write or a new
  place makes a round trip.
- **Looking ahead** (decided 2026-12-28), what a project's planning comes to for one person's time:
  - A daily briefing, beside the glance and Energy Today.
  - Workload: hours booked in blocks against hours free.
  - Looking forward across weeks: with the blocks as they are, when a project or a task with
    its subtasks would be done ("about 3 March"), from the estimates left, the blocks' capacity
    that admits them and what each waits for, said with the tasks that hold the finish back.
    The planner's own reckoning carried past today, still only told, never written: no date is
    set by it. Two things it would add to waiting:
    - The earliest a waiting task can start, worked out from when what it waits for is forecast
      done ("not before about 24 February, after Order Part") and told, never stored as its
      start date, which would go stale when the other slips.
    - A gap after a wait ("5 days after Order Part is done"), for what passes without the
      person's work (a delivery, a reply, paint drying), which a start date cannot say. The
      forecast names the chain of such gaps that holds the finish back.

- **The APH Monarch** (planned 2026-12-30): HumanWare's Android tablet with ten lines of 32 cells,
  a grid of 96 by 40 pins, braille keys and a surface that feels taps. The person has one, and
  `monarch-dotpad-emulator` (theirs) already draws on the pins, takes the keys and hears taps.
  Left until the rest of this phase is done, as the Dot Pad is.
  - **Samples come first**, before any app or SDK: screens of invented tasks, sent from a computer
    to the emulator over Bluetooth (its mode with the whole panel for graphics), with nothing new to
    install. The person feels each and says what works: the list in columns, the two panes, planning
    by touch and the week, then the rest below.
  - **KeySoft is a screen reader**, unlike what the Orbit devices and the BrailleSense have: it lays
    an ordinary Android screen out over the ten lines, in the person's braille table and voice, and
    takes typing. Forms, questions and settings are such screens, as plain lines to choose rather
    than buttons, which it reads at length (a button's name twice). The phone app is tried on the
    device first, for how KeySoft reads each kind of control.
  - **The main screens are laid out in space and drawn by us** (the person's idea, 2026-12-30; no
    app of the Monarch's own does it, and JAWS' split view goes only part of the way): what stays in
    one place is found by hand, not by moving through everything before it. To try, on the device
    and with more than one braille reader, before any is promised (the person likes them all):
    - a list in columns (marks, time, title), so a finger goes down the times alone; a tree by
      its indentation;
    - the places on the left and the place shown on the right, or a list and its details, as a mode
      turned on and off, since each column is then narrow;
    - tasks not planned yet on the left and the day to scale on the right: tap a task, then the free
      time it goes in;
    - a week as seven columns, busy and free felt at once; a month's grid; Replan's day before and
      after, side by side;
    - a row of commands, shown when asked for, set apart by lines rather than boxed: a box takes
      nearly two of the ten lines. Arrows and other signs only where they are known by touch.
  - **What it rests on**: a layout library in Rust, a repository of its own under Apache-2.0 with
    nothing of Lumenna's in it: panes, lists, trees, columns, rules and bars on a grid of pins of
    any size, saying what is under each pin, so the Dot Pad and later displays use it too. Every
    screen still works by keys alone, in one order, and is spoken in that order; a tap is a
    shortcut. What is shown does not move under a reading hand but for what the person did.
  - **An unofficial Monarch SDK**, another such repository: the pins (`display`, `speak`, taps), the
    app's `commands.xml` (keys to commands, and the context menu that lists them), first-letter
    moving, Home and End, and KeySoft's settings. HumanWare's own KeySoftSDK needs a token from
    them and is proprietary, so none of it is included or taken apart; its demo and documentation
    are Apache-2.0 (`technologieshumanware/KeySoftSDKDemo`), and the rest is learned from the
    device. To find out there: whether an app can learn where the fingers are and not only of taps
    (HumanWare's SDK can: a key could then act on what is under the finger), and which table to
    translate with, since what we draw KeySoft does not translate.
  - **The timeline to scale**, from the core's layout (3): a line of braille per hour is a row of
    pins per quarter hour, so ten hours show at once; a tap puts its block in hand.
- **The Dot Pad**, as a second display for the timeline beside an app on a computer or a phone
  (planned 2026-12-30, after the Monarch's, whose layout library it shares).
  - **A Rust crate for its protocol**, under Apache-2.0: packets, checksums, what the device says of
    itself, lines sent and answered, keys; no I/O, so each platform brings its own Bluetooth
    (`btleplug` on the desktops, the system's own elsewhere) or serial port. Not Dot's SDK, whose
    libraries are proprietary, for Dot's devices alone and not to be taken apart: an AGPL app could
    not ship it. Written from the emulator, once it is tested with more
    clients: BRLTTY's driver speaks serial alone and lacks some of what the emulator found.
  - **A display has one owner**: while a screen reader drives the Dot Pad, Lumenna cannot. On Apple's
    devices VoiceOver lets an app draw (`AXBrailleMap`), so there that is used and the crate is not.
  - The emulator on the Monarch stands in for one in tests; a real Dot Pad is still needed once.

## 5. Servers

All of it but the enclave peer, a confidential VM, is made to run on one small server (the site and
the web client on Cloudflare Pages, free), and whoever runs any of it can read nobody's tasks.

- **A relay of Lumenna's own**, or n0's paid ones (shared or dedicated relays through Iroh
  Services). n0's public relays are for development and hobby use, rate-limited by limits it
  does not publish, and every device away from its own network syncs through a relay, every
  browser always. `node.rs` uses n0's: a relay of our own (`iroh-relay`, which sees only
  encrypted traffic) needs a name of its own and TLS, and a device on an older build, which
  knows only n0's relays, must still reach one on a newer build.
- **`lum mcp` without a command line** or a bundle, for Claude on the web and phone and Meta's
  Muse, which reach a server from their own cloud: an HTTPS address and OAuth (a bearer token
  cannot be typed in there), each client approved by the person. Muse has no button for adding
  one; asked in words, it adds a server by its address and goes through its sign-in.
  - **The sign-in is the device's own**, built first: `lum mcp --listen` holds the certificate and is
    its own authorization server. With an address of the person's own (Tailscale Funnel, a server
    and a domain) that is all it takes, and it is free.
  - **An address at `lumenna.app`**, for a device always on, comes with an account and so with the
    subscription (decided 2026-12-28), after the encrypted store: a relay there gives each account
    an address and forwards the connection by its name, still encrypted, to the person's device.
    The relay sees that connections happen and how much passes, never what.
  - Someone with no device always on is what the enclave peer is for (below).
- **An always-on peer**, documented: `lum daemon install --at-boot` on hardware the person
  controls, a Raspberry Pi say; and, for a server where Lumenna has an account of its own, an
  example of a system unit running `lum daemon run --pair-token-file`, which no command writes. A VPS
  works, but say the provider can read the data, and make no encryption claim: unattended
  boot and provider-proof encryption conflict. What resolves that conflict is attestation, not
  encryption at rest: the enclave peer (below) is the always-on peer for someone
  with no hardware of their own.

### The encrypted store and accounts

Storage for change chunks that are encrypted before they leave a device, addressed by hash and
served on request. It never runs Automerge and never holds a key, so it is encrypted at rest by
construction. Clients find what they lack by exchanging hash lists. It must store, not just
forward: forwarding helps only when two devices are already awake. It is what a web client alone
syncs through, and what hosting the operator cannot read is. Call it the *encrypted store* (`lum
store`), never a "blind store" or a "relay" (Iroh's word). It must be cheap to run for many
people. Meanwhile, the sync layer must gain no assumption that makes a hash-addressed,
opaque-chunk transport hard to add.

**Keys.** One `account_key`, 32 random bytes made once, encrypts chunks. The password is
never the key: changing it would mean re-encrypting every append-only chunk and breaking
other devices until done. The key is stored in wrappers, each `{kind, salt, kdf params,
wrapped key, label}` with its own salt and KDF, so each credential rotates alone and only the
password is stretched:

- **Password**: Argon2id, about 64 MiB, t=3. Required: joining with no other device
  reachable needs something memorable.
- **Recovery phrase**: 12 BIP39 words (128 bits) through HKDF, made at setup and never
  offered again, for when every device is gone. A phrase, not a QR code: it can be read
  aloud, copied or saved to a file (offer all three), and its checksum catches
  transcription errors. Never shown or accepted in a browser.
- **Key file**: a random wrapping key through HKDF, for unattended setups. Not the account
  key on disk, so a leaked file can be revoked. `label` tells them apart.

**Authenticating.** `auth_value = HKDF(account_key, "store-auth")`; the store keeps only its
hash. Derived from the key, not the password, so it never changes and a password change is
invisible to the store. `account_key` and `auth_value` live in `local_state` and never sync;
the password is never kept. Joining with a password: fetch the wrappers by account name
without authenticating, run Argon2id, unwrap the key, derive `auth_value`, authenticate,
fetch chunks.

**The key never goes in a document**: Automerge history is permanent, so it would survive any
rotation. It reaches a new device over the pairing channel after the words are confirmed, or
by unwrapping from the store.

**Joining by account.** `lum store add <url>`. A device that signs in can read and write
through the store and learns every device from the device list, then dials the first one
awake for the ordinary word comparison. Until then it is pending: not in the device list,
no direct connections. An unexpected prompt elsewhere is the alarm that someone enrolled with
the password. A store is never paired with; it has no device identity.

**Rotation.** A credential (new password, key file or phrase) is re-wrapped with a fresh salt
and its wrapper replaced: cheap, local, needing no old password, from any enrolled device;
the normal recovery path, offered before the phrase. Rotating `account_key` itself is what
truly revokes a stolen device, and means re-encrypting everything and moving every other
device to the new key. **Unsolved, and to be worked out before the store is built**, since it
decides how chunks and wrappers are laid out. Keep saying which is which: unpair a device you
replaced, rotate the key for one that was stolen. A lost `auth_value` makes the store
disposable: a device with the key makes a new account and uploads again.

**Accounts.** A plain username the person chooses. Wrappers are fetchable without
authenticating, so offline guessing is possible regardless; a random identifier would only
get written down beside the password. No email: the store never sends mail, a reset is
impossible by construction, and an address is personal data for nothing. Billing, if any,
stays with the payment processor.

**Passwords.** At about 10⁶ guesses a second offline: 40 bits takes days, four words decades,
five words about 10⁵ years. Offer a generated five-word passphrase, and make accepting it the
easy path. A chosen password has a floor, estimated zxcvbn-style and stated in words ("about
six days to guess"), never a coloured bar. Rate-limit wrapper fetches per account.

**Say plainly**, once, at setup: against a hostile operator, the password is the only
protection. "We cannot read your tasks" is true; "we learn nothing" is not (identity, chunk
counts and sizes, timing, which devices connect when).

**Wake-up pushes** (optional, can be turned off): the store sends one as it takes a change, or the
enclave peer does: a silent APNs push, FCM's on Android, on top of background refresh, never
instead; Web Push with VAPID for an installed web client. The push server learns timing, so say
so, and batch with jitter. A sync wake-up needs no data; a reminder does, which is why the
encrypted store can never send reminders.

**The Apple Watch away from its phone** syncs with the store itself: watchOS lets every app use
HTTPS and no sockets (TN3135), and the store is plain HTTPS, so a watch on known Wi-Fi or
cellular needs no relay. Its phone hands it the account key over the link they share; near the
phone it goes on through the phone.

What the web client gains from it:

- **Reminders**: only as an installed PWA, through a classic service-worker push (not
  Declarative Web Push, which needs plaintext at the sender). The wake-up carries no
  content: the service worker syncs, works out what is due, and shows it, within Chrome's
  budget for pushes that show nothing. The sender is an awake peer that can decrypt (the
  person's own, or the enclave peer, which works out from the store when each reminder is due and
  wakes the browser then), or, for someone with neither, the encrypted store sending a
  content-free wake-up on a schedule the person chose to give it (off by default, the
  trade-off stated: the schedule tells the operator when reminders fall).
- **Keys**: the account key as a non-extractable WebCrypto key.
- **Verifiability**: subresource integrity and a published bundle hash, and a one-time plain
  notice at sign-in that a web client is harder to verify than a native one.
- **Background Sync for the web client**. A service worker
  cannot open the store (OPFS's synchronous handles, which `sahpool` needs, are a dedicated
  worker's alone, and a service worker can start none), and Iroh needs a peer awake at the same
  moment. The encrypted store needs neither: syncing with it is plain HTTPS to something always
  there. So the store's worker writes each change, encrypted as it commits, to an outbox in
  IndexedDB; on a `sync` event the service worker sends the outbox with `fetch` and fetches what
  is new into an inbox, which the store takes in the next time a tab opens. The account key is a
  non-extractable WebCrypto key in IndexedDB, which a service worker can use. Working out a
  reminder in the service worker (the push wake-up below) further needs the store readable
  there: OPFS's asynchronous API, which a service worker has, into an in-memory copy.

### The enclave peer

An always-on peer for someone with no device of their own always on, whose operator still cannot
read it. One confidential VM serves many people, so its cost is one machine's shared among them:
about $60 a month for the smallest at list price (December 2026), how many it holds unmeasured.
Whoever has one, a computer or a small server of their own, needs none of this: `lum daemon` and
`lum mcp --listen` there do all it would. It comes after the encrypted store, which it keeps its
state in, and is paid for by the hour while it is built, by the month once the beta opens.

- **What it is**: `lum mcp` in an attested confidential VM (AMD SEV-SNP or Intel TDX, or AWS Nitro
  Enclaves), its memory unreadable to the operator and the host, its build reproducible (with the
  Rust toolchain pinned for it) and its measurement published. The person's own app checks the
  attestation before it hands the enclave the key to their store, so only that published code ever
  reads it. It is a device that syncs like any other, and keeps nothing once stopped but what
  syncs. Claude's or Meta's cloud cannot check the attestation itself, so what protects the person
  is that their app did. The assistant sees what it asks for, as with any cloud assistant.

  Being a device that is always awake, it is more than an MCP server: it is the sender of the web
  client's reminder wake-ups, at the moment each is due, and a peer every device can reach to sync
  without two of the person's own being awake at once. It keeps its copy of the store in the
  encrypted store, so a stopped or moved enclave loses nothing and the operator still holds only
  ciphertext.
- **Beside the encrypted store**, which stays: the two do different work. The encrypted store
  holds; it trusts no hardware, runs no code over the data, and costs little per person, so it is
  what everyone syncs, backs up and joins through. The enclave peer computes (MCP, reminders,
  being awake), costs a running VM shared by everyone on it, and asks the person to trust the
  attestation chain of AMD, Intel or AWS. It keeps its state in the encrypted store and gets the
  account key only after its attestation checks. Someone who wants nothing in the cloud that can
  read their tasks uses the store and no enclave.
- **Sign-ins are handed to it as to any device** (2), each only where the person chooses it and only
  after their app has checked the attestation, so that calendars are fetched with none of their
  devices awake. They are kept as the person's key is, and lost with it.
- **To work out, since people share it**: the hardware keeps the operator and the host out, and
  only Lumenna's own code keeps one person's tasks from another's, so each person's store and key
  want a process of their own; and how a person's key comes back after a restart or a new build,
  whose measurement differs, without every person having to be there.

### The subscription

Decided 2026-12-28: $5 a month for the encrypted store and the enclave peer as we host them, with
what rests on them (syncing with no other device awake, the web client's reminders and syncing by
itself, the watch away from its phone, wake-up pushes, an assistant reaching Lumenna with no device
of the person's on, an address for one that is), and to support the work. One price for all of it.

- **An account is the subscription's**: it is the encrypted store's, and nothing else asks for one.
- **Everything else stays free**, with no account: every app, syncing between a person's own devices
  (our relay for it among them), `lum mcp` on the computer it runs on or at an address of one's own,
  and running the store or an always-on peer oneself, which the licence allows anyone.
- **Bought inside the app** on Apple's devices and Android, where the stores ask it (15% to each for
  a small developer), and on the web everywhere else. Either works on every platform a person has:
  Apple allows one bought elsewhere where the app sells it too.
- **On the web, through Paddle**, a merchant of record: it is the seller and settles each country's
  sales tax, and takes an individual, who proves who they are (an ID, perhaps a short video of the
  face) and has a live site with prices, terms, a refund policy and a privacy policy. Its sandbox
  needs no approval: its checkout is tried with a screen reader there before signing up.
- **The store learns only that an account is paid for**: who paid stays with the payment processor.
- **To work out**: who pays while it is a beta, what a lapsed subscription keeps and for how long
  (a person's devices always hold everything), a free trial, and a yearly price, which loses less
  to fees fixed per payment.

## 6. Two-way connections

The hardest, resting on the records from elsewhere and the sign-ins (1), the calendars read (3), and
the encrypted store's public address for being told of changes (5).

- **Lists kept in step** (decided 2026-12-29), with one engine under them and the calendars. Each list
  or project is copied once, as the imports do, or kept in step, for one shared with someone or
  still used elsewhere: the other app does the sharing, and Lumenna plans the person's own time
  around it. In this order: Apple Reminders, the engine's first use since nobody is invited and no
  single day differs; the calendars; Microsoft To Do; and a shared Todoist project with the
  employer's tools, all below.
  - **What is common to all**: records matched across devices, the person's change told from the
    source's, and only what the person changed written back. Each source adds how its fields are
    read and written.
  - **Apple Reminders**, through EventKit, so what is done on another platform reaches the list when
    Lumenna next runs on the person's iPhone, iPad or Mac, which is said as it is set up. EventKit
    does not say whom a reminder is assigned to, so the whole list comes in.
  - **Default reminders for shared tasks are a setting of their own**, beside those for tasks and for
    blocks, the same as other tasks' until changed. Lumenna is never silent for them by a rule: the
    person may want another time than the other app's, or be away from the device it is on.
  - **Deleting from a shared list asks first**, since it goes for everyone in it.
  - **A repeating task is moved on by one side alone** when it is done, or it would skip one.
  - **A task made in Lumenna is made there once**, though two devices sync at the same moment. Where
    the source lets a record's identifier be chosen, it is worked out from the task's; EventKit does
    not, so that needs working out.
  - What the source has no place for (energy, estimates, sittings) stays Lumenna's.
- **Two-way calendar sync**, after read-only import, on the same accounts: the person's events
  edited in Lumenna and written back, invitations accepted or declined, and an event block made
  in Lumenna written to a calendar the person chooses (never every block: calendar export stays
  decided against). What makes it a project of its own:
  - **Where the platform syncs, it is the platform's**: EventKit on Apple's devices and Android's
    calendar provider hand over every account the device already has, protocol, sign-in and
    invitations included, so those come first. Elsewhere (Windows, GTK, `lum`) each account is
    three protocols: CalDAV with its scheduling extension (iCloud, Fastmail, Nextcloud), Google
    Calendar's API and Microsoft Graph, each with its own sign-in (Google's verification above;
    Microsoft's app registration, which some organisations' administrators must approve).
  - **Two sources of truth**: the server keeps whole events, last writer winning by ETag, where
    Lumenna merges field by field. Every device of the person's could talk to the server, so
    each event is keyed by its UID and the occurrence it changes (`RECURRENCE-ID`), and what a
    device fetched is written with `put` against the version it fetched before, so two devices
    syncing at once agree; a server's refusal of a stale ETag is fetched again, never forced.
    Two that fetched it at different times do not, until one fetches again: the merge may keep the
    earlier's title beside the later's word of it, which `external::settled` would then take for the
    person's own and write back. So nothing is written back before a fetch since the last sync, or
    each value is kept with the fetch it came of.
  - **Repetition**: an RRULE with exceptions and changed occurrences maps onto a series and
    its `BlockException`s, but "this and later ones" splits a series in two, time zones and
    all-day dates must round-trip exactly, and Graph's repetition cannot say every RRULE, so
    one it cannot is kept read-only and said so.
  - **Fields each side lacks**: what Lumenna has (kind, accepting tasks, the task filter,
    energy then, sittings) stays Lumenna's, or rides in the server's own extension fields;
    what the server has and Lumenna does not (attendees, organiser, alarms, conference data,
    attachments, free or busy, tentative) is kept untouched and written back as it came, as
    Lumenna never drops what it cannot read.
  - **Invitations** are shown with who else is asked, and answered. An event someone else organises
    is only answered, never changed. Inviting people and collecting their answers is the calendar
    app's (decided 2026-12-28); a change to one the person organises there reaches the others
    through the server, never through Lumenna.
  - **Knowing what changed**: sync tokens (Google's, Graph's delta, CalDAV's `sync-collection`),
    over a window of time (the past month and the year ahead) rather than every event ever.
    Polled at first; once the encrypted store exists, it is the public address Google's watch
    channels and Graph's change notifications call (answering Graph's validation, the device
    renewing Graph's subscriptions, which last about three days), passing each on as a wake-up
    with no content. Neither carries an event, only that a calendar changed, which the store
    learns of its own syncing anyway. CalDAV has no push of its own, so it stays polled.
  - **Verification**, the one step that is not implementation. Google: Calendar's scopes are
    sensitive, not restricted, so no paid security assessment, only Google's review (3 to 5
    working days, as it says): `lumenna.app` verified as ours, a homepage and a privacy policy
    on it, each scope's need explained, and an unlisted video of the sign-in and of what each
    scope is used for; and again whenever a scope is added. Microsoft: an app registration,
    and publisher verification (free, through a Partner Center account whose email is on
    `lumenna.app`), without which most organisations' people cannot consent to it themselves.
    That account is a business's: Partner Center verifies a legally registered business from
    its formation documents, and Microsoft documents no path for an individual, so work and
    school accounts wait on Lumenna having one; a personal Microsoft account (Outlook.com)
    consents to an unverified app, and an organisation's administrator can approve one for
    everyone there. An organisation that blocks outside apps blocks Lumenna too, as it would
    any.
  - Undo of a synced change writes the other side back to the server like any edit; erasing
    permanently erases Lumenna's copy and offers to delete the server's.
- **Microsoft To Do** (decided 2026-12-29), through Microsoft Graph with the sign-in the calendars
  use, since it has no export of its own: lists to projects, notes, importance, due dates, how they
  repeat, steps to subtasks and what is done. Copied once or kept in step, list by list.
- **Tasks from the tool an employer uses**: Jira, Asana, Linear, GitHub and Microsoft Planner,
  which `ExternalRef` was shaped for. A blind worker uses the project manager the employer
  chose, and its accessibility is the trouble, so this reaches more people than any team tool
  of Lumenna's would: the tasks assigned to the person come in and are planned into blocks, and
  that one is done goes back, nothing else (decided 2026-12-28). Lumenna's own fields (estimate,
  sittings, energy) stay Lumenna's. Each through its own API and the
  person's own sign-in (OAuth, or a token where the tool gives one), from a device that
  holds the sign-in; a record keyed by the tool's identifier, so devices agree. **A shared Todoist
  project** is the same: the tasks assigned to the person come in, and that one is done goes back.

## 7. Before the beta

- **One more full review** of every part, as was done in December 2026: correctness, every platform
  having everything, and what could be simpler.
- **The manual**: every feature and every platform, written once as Markdown topics (one per
  file, linked as BTSpeak's help already is), built in CI with Pandoc into each platform's own
  help, platform passages marked as Pandoc's fenced divs. Every key and command table is made
  from the core's own (`keys::MENUS`, `key_help`, `ShellWords`), never written by hand, and a
  test holds the manual to them. Where each goes:
  - HTML pages in the app, opened in the browser by F1 or Help, on Windows (not CHM: unmaintained,
    and locked down until its contents break) and GTK (not Mallard and Yelp, which GNOME no
    longer maintains), and from the web client's Help.
  - The Mac's own help window over the same HTML (not a Help Book, which now opens in the Tips
    app, reported barely usable with VoiceOver), and a web view inside the app on the iPhone,
    the iPad and Android; a watch hands off to its phone.
  - An Info manual through Texinfo for Emacs (`C-h i`), `man lum` for `lum`, and
    `about_Lumenna.help.txt` for the PowerShell module, whose topic says what Windows PowerShell
    5.1 needs first (it runs no module until the execution policy is `RemoteSigned`) and how to
    import the MSIX's by its path.
  - BTSpeak's help topics (H-Chord); the Orbit devices, the BrailleSense and the braille readers
    show the same topics as lines.
  - EPUB 3, and braille-ready BRF through liblouis, to download.

- **Packaging**, platform by platform. `release.yml` builds every app unsigned, each checked
  as a person would get it; nothing is signed or published yet. A command-line user has no app
  to prompt for updates, so packages matter most for `lum`.
  - **For all of them**: a version tag making a GitHub Release that carries the builds; the
    domain, `lumenna.app` (its DNS on Cloudflare), with the site and the web client on
    Cloudflare Pages; one appcast there (`lumenna.app/updates/…`), each entry signed with an
    EdDSA key, read by Sparkle, WinSparkle and the AppImage's updater; a `lumenna` alias for
    `lum`.
  - **The licence** (decided 2026-12-28) stays the AGPL, with an added permission (its section 7)
    for the app stores whose terms conflict with it, Apple's first. A sole copyright holder can
    publish there regardless, but the permission is to be in place before a contribution is accepted
    from anyone else: added later, it needs every contributor's consent, as VLC's move to a dual
    licence did. Then a contribution carries it, and no contributor agreement is needed.
  - **Windows.** Built, for x64 and arm64: the Inno Setup installer (per user, `lum` on the
    path, an uninstaller that asks whether to delete the data), an MSIX (a profile of its own,
    opening at sign-in through a startup task, `lum` through an alias) installed and tested in
    CI, and `lum` alone as a zip. Still to come: winget manifests, one for the installer and one
    for `lum` alone; WinSparkle in the installed app; the Store, with Partner Center's identity
    in place of CI's stand-in (`MSIX_*` variables) and a submission; signing the installer and
    `lum` (Artifact Signing), without which SmartScreen warns; once signing exists, a package
    with an external location (a sparse package, signed, registered by the installer) giving the
    installed app the identity the Widgets board needs, which only the MSIX has now; and trying by
    hand what CI cannot: the packaged app's startup task, toasts and widget on the board (drawn
    in both sizes, kept up to date, Mark Done), the Jump List in both installs, the packaged and
    installed apps side by side, and the uninstaller's question.
  - **macOS.** Built: the app for both architectures on a disk image, `lum` inside it, and `lum`
    universal alone as a tarball. Still to come: Developer ID signing and notarization, with the
    paid account, without which the app opens only once allowed in System Settings; Sparkle; a
    Homebrew tap, a cask for the app linking the `lum` inside it, and a formula for `lum` alone
    (`brew services start lum`); and trying the login item by hand.

    Two editions, decided: the **direct download** (Developer ID, Sparkle) as it is now,
    unsandboxed, its store in `~/Library/Application Support/lumenna` shared with the `lum`
    inside it and with Emacs over its socket; and a **Mac App Store** edition, sandboxed, its
    store in its App Group container, with no `lum` inside (a sandboxed `lum` could not open the
    files named to it, nor be put on the path by the app). Someone using the App Store edition
    installs `lum` apart (Homebrew, the tarball) and pairs it with the app like another device,
    so the two sync on the Mac rather than share a file; Emacs goes through that `lum`. The
    App Store edition updates through the store, needs the sandbox's network entitlements for
    Iroh and discovery, and its global shortcuts and login item checked under the sandbox.
    Widgets read the glance file every Apple app writes to its App Group, in either edition.
    Built: the App Store edition as a configuration of the Mac target (scheme
    `LumennaMacAppStore`, `apps/apple/CLAUDE.md`), its entitlements, store, socket and backup
    folder bookmark. Still to come: signing it with a provisioning profile for its group,
    trying it signed under the sandbox (pairing, discovery, the socket, the login item, the
    shortcuts, a chosen backup folder after a restart), App Store Connect and the review.
  - **iPhone and Apple Watch.** Built: the iPhone app with its watch app, for devices,
    unsigned. Still to come, with the paid account: signing, App Store Connect, TestFlight, the
    privacy manifest and the export-compliance answer.
  - **Android and Wear OS.** Built: App Bundles, and an APK for each processor type, unsigned. Still to come: an upload
    key and Play App Signing; the Play Console account and the closed test a new personal
    account runs before production; the Wear app in the same listing.
  - **Linux.** Built, for x86_64 and arm64: the GTK app as an AppImage, GTK and libadwaita inside
    it (glibc 2.39 or newer), and as a Flatpak bundle (GNOME 51, opening at sign-in through the
    Background portal), the AppImage offering once to add itself to the applications menu, its
    entry following it when it moves; and `lum` alone as a tarball, built on Debian 12. Still to
    come: the Flatpak from a repository of our own, signed with the project's GPG key (Flatter, on
    GitHub Pages) and offered by `.flatpakrepo` and `.flatpakref` files, so updates come through
    `flatpak update` and the software centres; not Flathub, which refuses manifests a language
    model wrote and asks that generated code be disclosed; the metainfo's release entries and
    screenshots; the AppImage's own updater; the AUR; and trying on a real desktop what CI cannot:
    the portal's question, the tray, the shortcuts, Orca, and finding devices from inside the
    sandbox.
  - **A Nix flake**, `flake.nix` in this repository, for Linux and macOS: `lum` as a package and an
    app (`nix run github:emassey0135/lumenna`), the GTK app on Linux, a shell with what building
    Lumenna needs, and modules for NixOS and Home Manager that run `lum daemon run`: Home Manager's
    as the person's own service, NixOS's as a system one for a computer nobody is at, under a user
    of its own, paired by a token file. Built in `release.yml` as the other packages are, so a
    dependency it lacks is found there. Updates come with the flake's own (`nix flake update`).
  - **The PowerShell module.** Built: put where both PowerShells find it by the Windows installer,
    carried by the MSIX, which no PowerShell finds by itself, and kept as an artifact. Still to
    come: publishing it to the PowerShell Gallery from a version tag, with a key of the publisher's
    account there, which is also how someone with the Store's Lumenna gets one that is found.
  - **The Claude Desktop extension.** Built: the one that carries `lum` for macOS (universal) and
    Windows x64, for someone without the app, updated only when reinstalled. Still to come: the
    signed `lum` in it, and offering it for download, saying that on Windows it is added from Claude
    Desktop's own settings (Extensions), which registers no file type there.
  - **BTSpeak.** Built: the app and its core as a tarball, on Debian 12 for arm64. Still to
    come: the App Store's package, below.
  - **The braille readers.** Built: the `.ipk` for Entware's opkg, which Leaven installs with,
    linted and checked to hold the readers' ARM hard-float program. Still to come: a feed opkg
    finds it in, so a reader updates it with `opkg upgrade` rather than from a copied file.
  - **The web client.** Built: the static site. Still to come: serving it, from Cloudflare Pages.
- **BTSpeak's App Store**, Blazie's, once it ships (nothing of it was in `btspeak-dev` on
  2026-10-23): an ordinary Debian package for arm64 (`Section: btspeak-apps`), named
  `lumenna`. `/opt/lumenna` holds the app, its core and `lum`, the background service's unit
  among them; the manifest is `/usr/share/btspeak/apps/lumenna.app` (`Self-Voice: yes`, its
  `Help` the app's own topics); the profile stays in `~/.local/share/lumenna`, and nothing goes
  under `/BTSpeak`. Built in CI on the oldest Debian release the devices run, since the core
  is an extension for that release's Python and links its glibc. Submitted to Blazie with the
  catalogue's note (Title, Category, `Uses: network`); updates then reach every device that
  has it. Not BT Code's Code Store: that is for source anyone with BT Code can change and send
  back, and a core built for one Python breaks when a release moves to another.

### Tried by hand

What CI cannot check, on real devices and with real screen readers. The beta tries it too.

- **BTSpeak**: Control-L (dots 7-8 with L) inside the input dialog completes at the cursor,
  through the dialog's own `hotkeys` (no subclass needed); no dialog or device key claims it.
  Tested against the stub only: try it on the device, in computer and in literary braille.
- **iPad**, found by its UI tests:
  - In the simulator, the first tap on a button of an alert with an untouched text field
    only ends editing (Skip when assigning a task). Try it on a real iPad; VoiceOver, which
    activates rather than taps, is not affected.
  - ⌘F never reaches the app in the simulator; try it on a real iPad too.
  - On the 11-inch iPad simulator in portrait, the first ⌘, after launch opens the system's
    Settings app instead of ours (the menu bar does replace that item); try a real iPad.
  - Since the lists became SwiftUI, a test under load (CI, or three simulators at once) now
    and then tapped a sidebar place a second after showing the sidebar, and the app never said
    its animations were done: every step after waited a minute. The app was idle (a spindump
    showed no work). UI tests now launch with animations off (`LUMENNA_NO_ANIMATIONS`), and the
    first full run after had no stall; what was left animating was never found, and is worth
    finding if anyone sees the sidebar misbehave.
- **Android**: pairing on the local network untried on a real phone (the emulator's NAT
  passes no multicast): `LumennaTest#pairingOnTheLocalNetworkNeedsNoCode` with
  `INSTRUMENT_ARGS="PAIR_LOCAL=1"` beside a `lum pair` on the same network. The keyboard
  commands and the wide layout are tested in the emulator, not yet with TalkBack and a real
  keyboard.
- **GTK**: "expanded" said twice on first focus of a row with subtasks; the shortcuts' X11 grab
  unchecked with Orca under a real X11 window manager.
- **Braille apart from speech on Windows**, only if braille users there ask: only through JAWS
  scripts or an NVDA add-on, since UI Automation gives a control one name.
- **Screen readers not yet tried by a person**: JAWS, Narrator, ChromeVox, Emacspeak and
  speechd-el. NVDA (Windows and the web), Orca, VoiceOver on the Mac and iPhone, TalkBack,
  Emacsvox and the BTSpeak have been.
- **watchOS**: TN3135 is not enforced in the simulator, nor is memory, and Automerge loads whole
  documents.
- **A 32-bit Apple Watch** (Series 6 to 8, the second SE, the first Ultra), on watchOS 26, through
  TestFlight: the watch app has run on none, since no simulator runs that processor. The app, its
  complications and controls, syncing with the phone, and memory with a full store.
- **Wear OS**, on a real watch: rotary scrolling with TalkBack, and pairing over the network.
- **The Orbit Speak and the Orbit Player**: CI has no Orbit, and all of it rests
  on unofficial behaviour that an Orbit update, or Orbit's own SDK (promised with no date), may
  change.
  - Syncing over Iroh on Wi-Fi.
  - Whether DuraSpeed keeps Lumenna's background use allowed once set on its page in Android's
    settings (DuraSpeed's own list is closed to other apps; every alarm is held back while it is
    off).
  - A backup into a folder chosen once all-files access is allowed; and why the File Manager
    lists no folders under Documents as one is chosen on the Speak.
- **Orbit's Strata**, which has cells: its output API is unknown.
- **The BrailleSense 7 and 6**, which CI has none of:
  - On a BrailleSense 6 (Android 12) at all: the SDK's sample runs on a Mini, Lumenna has not been tried.
  - Settings' Global options, on firmware that refuses the device's own.
  - The F-keys and routing keys, read so far only from the shell's injection.
  - A 32-cell (H732B) or 20-cell display: measured from the service, and its line laid out again
    once it is; tried on 40 cells alone.
  - Syncing over Iroh on Wi-Fi.
- **Apple's controls, tried as a person gets them** (`apps/apple/CLAUDE.md`), on a signed build
  and a device, since CI cannot: each added from the gallery under the core's names; the Timer
  pressed on and off and with nothing to start (dimmed, saying why), on the store in the group
  (the iPhone, iPad, App Store edition and watch) and handed to the app in the direct download;
  New Task opening quick add on each, from a cold start too; the complication on a face opening
  quick add; a press on the watch reaching the phone once the watch app next runs; and
  VoiceOver on each.
- **Claude Desktop**, which CI has none of: Add to Claude Desktop in the Mac's direct download, the
  installed Windows app and the packaged one (whose `lum` is run by its alias), and the extension that
  carries `lum` opened on each: it asks, is added, answers about today, and changes nothing until
  Allow changes is on.
- **Widgets, tried as a person gets them**, since CI cannot: Apple's on a signed build (the
  group's glance read, Mark Done in the widget on the iPhone and the App Store edition, and for
  the direct download handed to the app through the group's `requests/`, taken within a second
  while it runs and at its next start otherwise, a complication on a face and in the Smart Stack),
  the Windows board drawing the cards and pressing Mark Done (`apps/windows/CLAUDE.md`), and
  VoiceOver, TalkBack and Narrator on each.

## 8. The beta and the release

- **One public beta**, on every platform at once: TestFlight, Google Play's closed test, and the
  other stores and installers marked as beta, its link shared publicly. A new personal Google account
  must keep 12 testers in a closed test for 14 days running before it may release, so that test is
  joined from the same link.
- **What is reported is fixed**, and then the public release, with CI's full run started and
  finished on the commit that is tagged.

## 9. After the first public release

- **A trial of the shells as a library for other apps** (decided 2026-12-28). Many blind
  developers use wxWidgets, from Rust or Python, which reaches Windows, macOS and Linux; phones
  are left out or written separately, and the web, Emacs and the braille devices are left out
  altogether. A library would let someone write an app once in Rust, as screens, rows, forms and
  actions, perhaps through a simpler layer over Crux, and have Lumenna's native shells draw it,
  accessible from the start. It is for apps made of lists and forms, not ones with a layout of
  their own.
  - **The trial** is a small notes app on three unlike shells: Windows, iPhone and BTSpeak. It
    succeeds if a new screen can be added in Rust with no shell touched. If so, the other
    platforms follow one at a time; if not, it shows what is missing before anything is promised.
  - **It waits for the release** because people using Lumenna will show which parts of the shells
    are solid enough to share, and because a library is a promise to others: every change then
    needs care on every platform.
  - **What is there already**: `ScreenView` and `DialogShown` describe lists, questions and
    dialogs in general terms, but what a control sends (`ControlSends`) names Lumenna's own
    fields, and the desktop and phone shells draw many screens written for Lumenna alone.
  - **What is harder than the UI**: one command that sets up building, signing and packaging for
    every platform; services such as audio, downloads, files and notifications on each; and a way
    to write one screen natively where the library cannot describe it.

- **Other languages** (decided 2026-12-30): English alone until the first release, then one at a
  time as people ask. What a person writes may be in any language already.
  - Nearly every word is the core's, so one translation reaches every app, but sentences are put
    together from English parts (a plural by adding "s"). They become whole messages with their
    plurals and genders, in Fluent or what serves better by then; and quick add, dates and the
    filter language need words of their own in each.
  - **A made-up language first**: English, accented and a third longer, which shows a word not
    translated or cut off to someone who reads only English. Tests hold that every message is there
    with the same parts.
  - **Nothing is offered that a native speaker has not used and approved**, a machine's draft
    least of all; ideally one who uses a screen reader, and one who reads that language's braille,
    whose tables come with it.

## Waiting on others

Not built for the beta, and not holding it up.

- **Gemini through App Functions**: every assistant operation is an App Function
  (`apps/android/CLAUDE.md`), but Gemini calls only the apps in Google's early access programme
  (a private preview with trusted testers as of May 2026). Register interest; until then a
  function is checked by `adb shell cmd app_function`, not through Gemini.
- **Alexa+**, which reaches `lum mcp` at a public address (5) as any cloud assistant does, as an
  MCP client from Amazon's cloud, once its MCP Toolkit is open to more than chosen partners (in
  preview for partners alone, in the United States, as of July 2026). It asks a round trip under
  500 ms, which the enclave meets more surely than a forwarded home connection. No classic Alexa
  skill: Amazon's new tools are all for Alexa+, where a skill is invoked directly only if Amazon
  picks it after an evaluation form.
- **Work and school Microsoft calendars** in the two-way sync (6), until Lumenna has a registered
  business to be verified as; a personal Microsoft account needs none.

## Decided against

- **Notes and a journal** (decided 2026-12-28), linked and tagged as Obsidian's or a day's as Day
  One's: other apps' work, and an accessible one where there is none is an app of its own.
- **Shared projects** (decided 2026-12-28), for a household or a small group, with assignees and
  comments: Lumenna is one person's, and its device list, erasure and planner all assume it.
- **Milestones, a project's status and health, and a critical path** (decided 2026-12-28): managing
  a project, where Looking ahead (4) is managing the time it takes.
- **Location reminders** (decided 2026-12-28): phones alone could have them, against no platform
  being a lesser one, and Google allows location in the background only where an app's core needs it.
- **Attachments** (decided 2026-12-28): the files would have to be hosted, growing without end, and
  carried or left out by the watches and the braille devices. A link in the notes does as well.
- **Pairing by a short spoken code** (decided 2026-12-28), a server holding the long one under it:
  joining by account serves devices far apart, and the network those beside each other.
- **Watching the store's file** in place of looking at `data_version` every second (decided
  2026-12-28): a look costs some two millionths of a second.
- **Leaving finished years out of sync** (decided 2026-12-28): a year neither side changed is
  already passed over by its heads, unloaded.
- **An Outlook add-in** (decided 2026-12-28): sharing from other apps and MCP serve email.
- **A web client for browsers without sync access handles** (decided 2026-12-28): every main engine
  has had them since March 2023.
- **A team project manager** (decided 2026-10-25, narrowed 2026-12-14): roles, workload across
  people, reports per member, a project manager of Lumenna's own beside it. Team tools are
  chosen by organisations, which rarely adopt one from a single developer, so a blind worker is
  reached through the employer's tool (6).
- **Calendar export** (decided 2026-10-25): every block mirrored onto a calendar would bury the
  meetings there, and reminders already do the alerting. Calendar import, for the planner to
  know real meetings, stays (3), as do opening one meeting's `.ics` and two-way
  sync of the person's events.
- **Contexts** (decided 2026-10-25), Taskwarrior's or OmniFocus' focus: one filter applied
  everywhere until switched off. Saved filters are views a person chooses, and a block's task
  filter is a context bound to the time it applies; a hidden filter left on would make every
  list quietly show less than it says.
- **A timeline of every field's history** (decided 2026-10-21): a task's history counts the one
  fact the records forget, how often its due date was moved later; the rest says nothing a
  person acts on.
- **Reordering tasks among siblings** (decided 2026-10-20): task lists are most urgent
  first, or in the order added (`task-order`, `sort:`), so a task has no place of its own to
  move to. Projects, labels, saved filters and a block's sittings are reordered.
- **Windows search integration** (decided 2026-10-26): Windows has no supported way for an
  app's own records to appear in Start's search, as Spotlight, AppSearch, GNOME Shell and
  KRunner allow. The Windows App SDK's App Content Search is limited-access and searches inside
  the app, and a Windows Search protocol handler reaches File Explorer, not Start. The Jump
  List covers the ways in Windows offers; revisit if App Content Search reaches Start.
- **AppleScript, WSH/COM**: Shortcuts, PowerShell and `lum --json` cover scripting.
- **A hosted MCP endpoint that can read the store**: cloud MCP is forwarded to the person's own
  device (5) or run in the enclave peer (5), never on a server its operator reads.
- **Interceptive or synced hooks**, and hooks on iOS, watchOS, Wear OS and the web.
- **A language model in the planner, optimal packing, a strategy menu, automatic
  carry-forward.**
- **A daemon that delivers reminders, or that coordination requires.**
- **Pruning Automerge history**; saved per-peer sync state.
- **A second pairing mechanism** (a PAKE, short typed codes): one mechanism for everything
  a person does.
- **An email or random identifier for accounts; a QR code for recovery.**
- **Comparison operators in filters.**
- **A TUI** for `lum`.
- **A projected view for display glasses**: Gemini, through App Functions, serves glasses
  as it serves the phone; what glasses add to an app like this is speech.
- **Scripts for braille display keys**: the apps' keyboard commands already reach them
  through each screen reader's keystroke emulation, and a key that is hard to send from a
  braille keyboard is fixed in the app, for everyone.
