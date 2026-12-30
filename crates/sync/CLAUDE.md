# Sync

Read when working in `crates/sync/`, or on driving sync in `crates/host/src/sync.rs`. The root
`CLAUDE.md` holds what every part of Lumenna shares; this is what is easy to get wrong here.

`crates/sync`: `session` reconciles every document with Automerge's sync protocol over any
byte stream; `pairing` is the word comparison; `node` is the device's Iroh endpoint;
`invite` is the short-lived endpoint a pairing runs on; `exchange` is the Apple Watch's link
to its iPhone, and `introduce` a Wear OS watch's to its phone. Driving sync (pairing through a
`PairingAnswers`, `sync_now`, status, devices, the `SyncService` loop) is the host's `sync.rs`;
the CLI adds only the terminal prompt, the daemon's socket and signals.

- **Say whose failure it was**: `SyncError::Protocol` is the other device's ("sent something
  unexpected"), `SyncError::Local` this one's. A refusal names a device by its key's first eight
  digits, not all 64.
- **Membership in `devices` is the trust boundary.** `Node` refuses, in both directions, any
  key not listed there. The ways in are a pairing whose words were confirmed on both sides
  (`edit::enroll_devices`), and the first sync over a Wear OS watch's link to its phone, which
  only Google's pairing of the two can open (`introduce`). Both go through `pairing::enroll`. A
  link marks the peer introduced as it enrolls it, before syncing, so a session that fails
  after can never leave a watch unpaired since free to be enrolled again.
- **A connection to each device is kept between sessions** (`Node::kept`), whichever side
  dialled it, and both sides answer the streams the other opens on it (`answer_streams`), so
  either side's next session skips a new connection's handshake. Trust is asked again at each
  session, not only when it connected, and again once a dial has connected, of the list as it is
  on disk (`require_trusted` refreshes first, since another process may have unpaired it; a list
  that cannot be read trusts nobody): a device unpaired since is refused on the connection it
  holds and let go of. A kept connection on which nothing moves for `KEPT_TIMEOUT` is
  dropped and the device dialled afresh, since one whose device just went to sleep looks open
  until Iroh's idle timeout. Iroh's heartbeats (every five seconds) keep it open only while
  the service runs.
- **Which devices can be reached now is whether a connection is open** (`Node::connected`), which the
  loop keeps in the store's local values (`CONNECTED`) for every process that lists devices, and says
  as it changes: "connected now", "not connected now". It means nothing while nobody holds the
  endpoint, as after a crash. A screen of the devices is told of it, whoever holds the endpoint, by
  comparing `Lumenna::syncing_stands` at each tick (`crates/bridge`), since no document moves with
  it. `Device::last_seen` is written at pairing and never again.
- **A sign-in is handed over on a protocol of its own** (`ALPN_HAND`, `Node::hand`), to a device paired
  and trusted alone, asked again as at each session. A build from before it does not answer it, which is
  said as such, and a device that cannot keep one says why (`Handed::Refused`).
- **A session is timed by silence, not by length** (`moving.rs`): given up once no byte has
  moved either way for its limit, so a device catching up on months over a slow relay finishes.
  Reaching a device is bounded as a whole.
- **Pairing never uses the device key.** It runs on a key of that one pairing, so it needs no
  daemon and no IPC; device keys are exchanged only after the words are confirmed. The exchange
  is written out below.
- **A token stands in place of the words, for a device nobody is at** (`Code::token`,
  `Lumenna::pair_by_token`): a code twice as long, made ahead (`lum pair --new-token`), put in a file
  the headless daemon reads (`lum sync-daemon --pair-token-file`) and given to any app or `lum pair` as
  a code is. Both ends of the connection prove they have it, so there are no words. It works once, and
  only on a device paired with none, so a file left behind never lets back in one unpaired since: it
  is spent in one step, once the other is known and before it is told it is let in (`agree_once`), so of two
  processes or two devices one is, and every one spent is remembered. Only `lum`
  makes one, as only `lum` runs where nobody is.
- **The words** come from the connection's TLS exporter secret plus a commit-then-reveal
  nonce exchange: three PGP words. Without the commitment, 24 bits could be ground offline.
- **One endpoint per device**, decided by an advisory lock on `<profile>/sync.lock`. A
  `SyncService` holds it, or, started while another process does, waits its turn (trying
  every five seconds) and takes over when that process stops. The holder serves the profile's
  address with the whole RPC surface (`crates/host/CLAUDE.md`), so `sync_now` anywhere else on
  the device runs its round there; only when nothing answers is it
  `LumennaError::SyncElsewhere`. The reach asked for goes with it, and an endpoint open to the
  internet refuses a round kept to the local network (`SyncLoop::honours`), since its relay
  cannot be shut for one round.
- **A loop merging makes is written down once and said once** (`edit::repair`, through
  `Lumenna::told`): looked for whenever the documents' heads moved from outside, or right
  after an operation that called `merged()` (restore, import).
- **The service shares the operations' connection**, so it notices local edits by
  `Store::version()`; `refresh` cannot see a connection's own writes. What counts as sent is the
  version as a round **began**: a round waits for a device that is off long after the others
  were done, and an edit made meanwhile has gone to nobody. The loop also follows an erasure
  taken in (`follow_erasure`), since nothing else may ask a daemon's store anything for days. The device key lives
  in the store's `local_state` table and never syncs.
- **Async underneath, blocking on top.** `pair_async` and `keep_in_sync` are the
  implementation; `pair`, `sync_now` and `SyncService` run them on a runtime of their own and
  are native only. The browser runs them on its event loop, so the sync crate uses
  n0-future for time and spawning, never tokio's runtime.
- **A round that misses a device is retried**, after 5 seconds and doubling to the full
  round's five minutes; otherwise a change sent while a device is briefly unreachable waits
  for the next full round. **A device that slept syncs as it wakes** (`slept`, in
  `crates/host/src/sync.rs`): the clock those waits count by stands still in a sleep on every
  system but Windows, so the loop compares it with the wall clock at each tick.
- **The session is lockstep, every document in each round** (`rounds.rs`, which the exchange
  shares): both sides send one frame (every document's next message, or empty) and read one, at
  once (`swap_frames`), or two frames larger than the stream holds would wait on each other;
  both empty ends the session, so both stop together. A round per document made a session
  over a relay cost every document's round trips in turn. Sync state is per session, not
  saved. **A document both sides hold at the same heads is left out**: the hello names each
  document's heads (a build from before them sends none, and everything is synced), and the
  exchange's messages do too (link protocol 1), so a year neither side needs anything in is
  never loaded (`Store::sync_heads`, `crates/store/CLAUDE.md`).
- **Only the newest generation either side holds is synced** (a store erased for good,
  `crates/store/CLAUDE.md`), worked out alike on both sides from the hellos' names
  (`SyncName`), and the side holding the older takes the newer in when the session ends
  (`Summary::adopted`); the exchange does the same once settled (`Exchange::finish`), and a
  parcel of another generation is ignored, as is a session's or an exchange's message for a
  document the two did not agree on. What a newer generation sends is held aside by that
  session or exchange alone (`Rounds`' `Adoption`): a fresh exchange, a failed or cancelled
  session, drops it. Every build speaking session protocol 2 knows generations; builds from
  before (0, and 1 from an erased store) are refused, and refuse it, with "update the older
  one".
- **What a link agreed on is what the other side said, not what this side has by now**: an
  exchange records the heads the other side last named (`Exchange::note_agreed`), and a session
  the heads as both last spoke (`Summary::agreed`, for `Store::note_linked`), empty after taking
  a newer generation in. An edit made as the last message crossed, or written into that
  generation, is still to be sent.
- **Local discovery is standard DNS-SD** (`discovery/`): `_lumenna._udp` (devices) and
  `_lumenna-pair._udp` (pairing), TXT `id` plus `a0`… addresses, and a pairing's `pair` (`look`
  or `code`; none is a build from before the two were told apart). Apple uses the system
  responder (on iOS, Bonjour, needing only `NSBonjourServices`, no multicast entitlement).
  Linux uses Avahi over D-Bus when it runs: beside Avahi, `mdns-sd` hears nothing, not even
  itself. `mdns-sd` covers Windows and Linux without Avahi. Iroh's own mDNS is not used: no
  standard browser can see it (no PTR record, every TTL zero).
- **A local lookup ends** (`LISTEN`, three seconds): iroh reports a device's lookup only
  once every service has finished, and starts no other while one runs. One waiting for good,
  as it does in a browser, which hears no network, keeps a failed relay lookup from ever being
  reported, and no dial follows a later look: two browsers pair and never sync.
- **Bonjour reports an instance once per interface**, and a gone device's record can
  linger. So an instance is read once, on a thread of its own, and lost only when gone from
  every interface. One not read in time (a busy network, a dozen sessions at once) is read again,
  sooner at first, for as long as it is announced, here and through Avahi (`read_while_announced`),
  since neither says a second time that it is there; `mdns-sd` asks again by itself; dials to heard pairing sessions give up after three seconds.
- **Only a session that looks dials what it hears**, the smaller key of the two dialling. One
  waiting with a code dials nobody, and one joining by code announces nothing.
- **Tests that look do so under a service name of their own** (`Invitation::look_under`), or two of
  them, or a person pairing on this network, would meet. Tests by code need none.
- Device records are inline (`Record::INLINE`): both sides of a pairing write them.
- Iroh is built without its default features, metrics among them, which nothing reads.
- `lum daemon install` (`service.rs`) writes a systemd user unit plus linger on Linux (a
  BTSpeak the same without linger, since it logs its person in at every start), a LaunchAgent
  on macOS, a logon task on Windows, always with `--profile`. macOS and Linux have been run
  for real; Windows' is unit-tested only.

## Pairing's exchange

What protects the data is who is in `devices`, and nobody is there without both people having said
that the words match. **A device's public key is no secret**: `_lumenna._udp` announces it on the
network whenever the device syncs, as Syncthing announces its device IDs, and knowing it gets nobody
in, since only its owner has the private key and only a paired key is answered. Do not build
anything to hide it. The key, the name and the platform go last in a pairing because nobody has a
use for them sooner.

A person chooses between two ways, `PairBy` in the core:

- **Find a Device on This Network** (`Invitation::look`): both look, on this network alone, and
  nothing is shown or typed. Any other device looking there may be the one met, which the words tell.
- **Wait with a Code** (`Invitation::wait`) on one, and its code given to the other
  (`Invitation::join`), on this network or another. It meets only a device that has the code.

The code is a secret of 24 letters, some 96 bits, with no letter twice running and none of the short
forms contracted braille would read as a word (`SHORT_FORMS`), and the waiting session's key is made from it
(`Code::key`): the one joining finds that key and knows it for the code's, and nobody makes the code
from the key. On one stream, opened by whoever dials, inside a connection both keys authenticate
(ALPN `lumenna/pair/1`):

| | From | What | What it gives away |
|-|------|------|--------------------|
| 0 | both | TLS 1.3, raw public keys | To the other end, this pairing's key; to the network, the dialled key (it is the server name) |
| 1 | dialler | The code's proof, keyed by the code over the connection's exporter secret; empty when looking | That it has the code, to a device that has it too; replayed on another connection it is wrong |
| 2 | dialler | The commitment to its nonce | Nothing |
| 3 | answerer | Its nonce | The words, to the dialler, who has not shown its own yet |
| 4 | dialler | Its nonce; both show the words | The words, to the answerer |
| 5 | each | `yes`, once its own person said so; a no closes the connection (code 2) | The answer |
| 6 | each | `Identity`: device key, name, platform, schema. Only after its own yes **and** the other's | Who it is |
| 7 | both | Both enrolled, then a first sync on the same stream | The store |

- **The answerer sends nothing before message 1**, and closes without a word on one that is wrong,
  so a stranger with no code cannot put words on the screen of a device waiting with one.
- **A no, or the other device going, puts nobody out**: a session that looks or waits goes on, the
  code the same, and the device refused is left for thirty seconds (`REFUSED_FOR`) while others are
  met first. Another device's pairing ends with why, which its person may start again. The ten
  minutes it goes on for begin again once someone here has answered, since a person is there, and not
  because another device went, or a stranger could keep a session open that its person has left.
- **Words are asked about only while the other device stands by them** (`Invitation::ended`): when its
  person says no first, or it goes, the question is taken back and why is said.
- **The words can be known without being shown, so meetings are spaced** (`SPACED`). Whoever dials
  knows them once the answerer's nonce comes, and can go rather than reveal its own; whoever answers
  can take all of the dialler's but a byte, and go knowing them for one of 256 sets. Unspaced, a
  stranger looking for one set of words had 1,300 tries a second. **A meeting is charged for before any of
  this side's nonce is sent, in either role, and forgiven only when the person here answers its words**
  (`Spacing::charge`, `Cost::forgive`), so no way of ending one, an error, a time limit, a future
  dropped, can go uncounted: never count one where it ends instead. A yes or a no puts back what that
  meeting cost and no more; a device dialled that has gone, or never sends its nonce, costs nothing.
  From one charge to the next there are 1, 2, 4, then 8 seconds, over the whole session, dialled and
  answered alike, and not by key, a new key costing nothing. It stops at eight, or a stranger could shut a
  session with ten tries. That is at most some 80 tries in ten minutes.
- **One is met at a time, dialled or answered, and the two take turns** (`next_to_meet`), so that
  strangers of one kind leave room for a device of the other, though they share the waits. Those who
  dial meanwhile are heard out, or the person's own would give up dialling a session busy with a stranger.
- **Whoever lets go of a meeting as soon as it has the words may take them from the other device**: the
  last of the exchange may still be on its way. A test of two that meet keeps both.
- **Nobody is shut out by silence**: another that dials takes the place of the one silent longest
  (`AT_ONCE`), one answered while looking has three seconds to finish (`LOOK_WAIT`; ten by code, for a
  slow relay, where only a device with the code gets so far), and of those waiting, one heard to be
  looking is answered first.
- **Once this device has listed the other they are paired here**, however the first sync goes: it is
  given up when nothing has moved for a while, as any session is, and tried again as the two sync. One
  that goes just after both have said yes can be left listed on one side alone. Nothing follows that
  up: neither syncs until they pair again, which puts both lists right.
- **More than two looking at once**: they meet in pairs, one dial out at a time and nobody answered
  meanwhile, so no device shows words for a meeting the other has left. The person is told once that
  there are others (`Nearby::Several`); two that belong to different people show the same words as
  each other, so what the words must be compared with is the person's own other device.
- **What a stranger can still do**, left so because stopping it would cost more than it is worth.
  On the network: see that a device is pairing, which way, its addresses and its host's name (the
  DNS-SD record needs one). Looking too: have its words shown, again after each no if it takes a new
  key each time; the way out is a code. Dialling over and over: slow a pairing of two that look, or,
  announcing itself as looking too, keep it from happening while it goes on, never join it. Away from this network, n0's lookup service and relay see the
  pairing's key and addresses.
- **There is no going back to the old exchange** (`lumenna/pair/0`), which said who a device was
  before the other person had answered, and whose code was the key it announced. A build from before
  is told why instead: a session of one heard while looking, or whose code was typed, is dialled the old way and
  closed with `UPDATE` as the reason, which it shows ("closed by peer: the other device has a newer
  Lumenna. Update Lumenna on this one, then pair again (code 3)"). A new code typed there gets its
  own "is not a pairing code", which nothing here can change. One waiting with a code says that an older build is there and
  leaves it be: telling it ends its pairing, which may be with a third device. Devices already paired are not
  touched: syncing knows nothing of this.
- **A browser cannot look**, hearing no network, and the Apple Watch pairs through its phone; every
  other device can do both.
