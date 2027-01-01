# The store

Read when working in `crates/store/`. The root `CLAUDE.md` holds what every part of Lumenna
shares; this is what is easy to get wrong here.

## Store rules that are easy to break

**Writes take the version the user edited.** `put(record, before)` writes only the fields
that differ. Passing a freshly read `before`, or `None` on an update, writes every field,
and each write wins a last-write-wins race against a concurrent edit from another device,
silently reverting it.

**Containers must not be created concurrently.** Automerge object identity comes from the
creating operation, so two devices creating a map at the same key create two maps, and on
merge one loses everything written into it. Root collections come from a deterministic
genesis change (`Doc::new`); per-record sets are created with the record. Any *new*
container needs the same care. So does anything several devices write into one history from
what each holds apart, as adoption does (`Doc::fold`, `Maker`): a map is made by a change every
device makes byte for byte alike (an actor named from the generation, document, parent object
and key, on the change that made the parent, at time zero), a field's value as the chain of the
values the device's history gave it, link on link, so devices with the same history make the
same changes and the one that went further replaces the others' as its history did. A text is
the same chain of whole texts, each link the splices from the last, so edits made apart merge
as text rather than one whole text replacing the other.

**A text goes in word by word** (`texts.rs`), never character by character: every piece put in is
an operation each open reads again and holds, and at 10,000 tasks with notes of 30 words that is
0.13 s and 73 MB on a Mac (44 MB on Linux) against 1 s and over 550 MB. Every write of a text goes through `texts::write` (never `update_text`,
which cannot take a word put in whole apart; `texts::edited`'s scratch document alone is by
characters, where only the text that comes out is kept). A write
finds where what is there may be cut from how it was put in, but the rule for a word is frozen
(`texts::begins` says why). Whole sentences were tried and lost:
two devices adding a word each to one sentence had that sentence twice.

**A record from somewhere else is made alike by every device that fetches it**
(`core::external`, `Store::take_in`). Its identifier is worked out from its source's (UUIDv5,
`external::is_derived`), so two devices fetching one meeting name one record, and the store makes
the record's map, its sets and its first text by changes of their own that every device makes byte
for byte (`Alike`: an actor named from the document, collection and key, at time zero); its fields
are then written as any are. **Frozen**, as the genesis is. The fold makes them the same way in a
newer generation (`Maker::make_external`, `begin_external`), or two histories would each have one. A
block that changes year begins its text there with what it was first made with, and one that comes
back is made again, the next of its name (`Alike`'s `nth`), so what another device did meanwhile to
the map it left is lost, as with any block moved. Notes only the source sets are one plain value,
not a text: two devices that each fetched new ones would splice both in. The person's first edit of
them, once they are theirs, makes them a text alike too (`Doc::text_from_value`). A text is named
from what it begins with, so two devices that first fetched one thing on either side of a change to
its notes have one of the two texts, with what the person had put in it: one shared by both would
say the notes twice every time that happens, edited or not.
**What a source gives next of notes the person may change too goes in beside what they did** (`Doc::tell`;
a file opened, whose source is not only read). The record keeps what its source last said of them, whole
(`external::NOTES_SAID`, in `said`), and what it says next is a change on that alone, byte for byte the same
wherever it is made: two devices opening one file apart have it once. On the one before, and not on the text
as it was first made, or a word the person took out would be back with every version that still has it, and
what they put in moved. It is made even where the notes say it already, the person having changed them so, and then
changes nothing they see: what the source says after that follows on from it. Where devices were told otherwise apart (two versions of a file, or one missed), what
arrives by a sync leaves both there: what the record says was said last is then left alone by a change each
device makes alike (`Doc::settle_arrived`, whichever way changes come), by the very words that version had and
never by what they say (`texts::leave`), or two devices could each take out the one the other kept. **Frozen**, as `Alike` is. `Store::as_taken_in` works out what the notes come to before the edit
is made, so undo knows them. A rebuild and a move to another year begin the text with what its source last
said. What a build before this kept only a hash of is found among what the text has been (`Doc::given`);
found nowhere, all of the notes stay and the new go after them. Two devices that each open such a file's
next version, where that older build had itself taken a change in, may have its new words twice: left so,
since no released build wrote one. A whole calendar is such records, so nothing
here may walk the history or fork the document once for each (`Followers`, `beside_the_persons`). `tests/external.rs` has the random test of it (`a_files_notes_…`).
One deleted from the trash is not made again by the next fetch: the change that made it says it was
once here (`Documents::once_had`), so a rebuild makes such maps the same way, and a history that
never had one gone takes it in as gone (`Doc::take_gone`). What was erased permanently is named. `tests/external.rs` holds the random test of it (`PROPTEST_CASES=20000` when any
of this changes).

A file's records (`external::file_id`, `crates/import`) are made the same way, labels and
completions among them, but all in one change taken in together (`Doc::make_all_alike`): one at a
time, ten thousand tasks take minutes.

**A record keyed by something two devices can produce on their own is inline.** Exceptions
(series and date) and reminder acks (reminder and date) store each field as its own key,
`<record>/<field>`, so nothing is created for merge to choose between. Set `Record::INLINE`
for any new record keyed that way.

**Things that must exist once per store come from deterministic changes.** The genesis
creates the root collections; `Doc::ensure_schema` creates the Inbox under the fixed
`ProjectId::INBOX` and the `series_years` map, then one map for each collection that came after
the genesis's were fixed (`LATER`: `sections`, `templates`, `calendars`), a change each. All are
frozen bytes, whose hashes a test holds: never edit what they write; a new collection goes at the
end of `LATER`, which chains its change on the last by the genesis actor (two of that actor's
changes on one parent would share a sequence number). A write brings in no map after its own
(`collection_for_write`), so what is made alike on it has the same parents in every build. Clients never create an Inbox;
`edit::adopt_inbox` folds a pre-existing one into the shared one.

**A template is one text, written whole** (`export/json.rs`: `template_of`, `template_contents`), in
the export's own records, so a field added to those reaches templates by itself. Its kind and first
day are read from that text, never written beside it, so two devices replacing one never leave the
kind of one with the contents of the other. Raise `TEMPLATE_VERSION` when an older build would make
something else of a template than the one that saved it: that build still lists, renames and deletes
it, and says a newer version made it when asked to use it.

**A calendar's identifier is worked out from its address** (`external::calendar_id`), so two devices
following one make one record, its map by a change alike (`Alike`) as any record's from elsewhere.
Each set it is in is a key of its own, so what two devices each do with its sets stays. Its address
is a secret and is never in a document.

**A series lives in its start year's document, and recurs into later ones.**
A sitting lives in the year of the day it names, and one in a one-off block, which names none,
in the year the block starts: `put_series` takes those along when that year changes.
`series_years` records which years hold recurring series, and `Store::load_year` loads
those too. Without it a routine vanishes on 1 January.

**Change rowids are `AUTOINCREMENT` and compaction holds the write lock.** Reused rowids
make running processes skip changes. `Db::compact` folds everything on disk into the
document in an immediate transaction before deleting anything, refused there when the file
holds another generation, and `refresh` reads in one transaction and loads a snapshot whose
heads it lacks. **One write is one transaction**: `persist` appends every document's changes
together (`Db::append_documents`), one generation check for them all, and with them what the
edit does to the undo history (`History`: its entry, or the entry it undoes moved). A write
that fails has the store read again, so nothing said to have failed stays in memory to go out
with the next one; a compaction that fails after it does not fail the write.

**Each document's heads are kept as it is written** (`kept_heads`, local, never synced), so a
sync says what a year holds without loading it (`Store::sync_heads`): a session or exchange
leaves out every document both sides hold at the same heads, and loads a year only when the
other side lacks something in it or sends something for it. That is what keeps lazy years true
on a watch. A row is believed only while nothing has written the document since without saying
so (`through`, the document's highest rowid then, and its snapshot's heads then), so a build
from before the table, writing beside this one, costs a load, never a skipped change; an append
keeps the heads only when the heads kept before are among what the writer holds, and otherwise
forgets them. A year whose heads are not kept is loaded once and kept (`Db::note_heads`, with
every change on disk checked to be held).

**The snapshot is kept, per document, and followed record by record** (`Store::snapshot`,
`Hydrated`, `Doc::part`, `Doc::refresh_part`), since materializing is most of what an answer
costs. Each loaded document's part is kept with its heads; when they move, Automerge's diff
from the kept heads names the collections and records touched (`touched`: a patch's path begins
at the collection, then the record's key, an inline record's cut at its `/`), and only those
are read again, else the whole document. Keyed by heads, so no write can forget to invalidate
it. `Documents::snapshot` is the uncached reading, which `tests/hydration.rs` compares the kept
one with after every step of random histories. **Parts are kept on disk too** (the local
`hydrated` table, `doc::encode_part`, a rebuildable cache never synced or backed up), so a
process opening the store follows the changes since the last one's parts: used only by the
build that wrote them (`HYDRATION_BUILD`, `build.rs`'s hash of every source in `core` and
`store`, so a change to how records read invalidates them unasked) and only where the document
holds their heads; written after a whole reading or a following from disk, and at most a minute
apart while followed (`SAVE_EVERY`); never with a record unread. The postponements' tally
(`postponed`), which reads the core document's history from its start, is kept beside the
core's part, and read on only when the core's heads move. `HYDRATION_BUILD` hashes
`Cargo.lock` too: a new Automerge can read the same document into other records. A document's
changes load in one `load_incremental`, Automerge ordering them.

**The change cursor only advances in `refresh`.** `PRAGMA data_version` does not move for
your own connection's writes, and other processes' rows can interleave with yours. A cursor
that lags re-reads a change already held (a no-op); one that skips loses an edit.

## Generations: real erasure

History is never pruned, except by a real erasure (`generation.rs`, `Store::erase`): every
document begun again from its genesis holding the current state, less what was erased, as a
new **generation** (a UUIDv7; newest wins). What is easy to break:

- **Two generations' histories must never meet.** A generation's documents sync, link and back up
  as `core@<generation>` (`SyncName`), which a build from before generations does not read, and
  whose sessions (protocol 0) a build that knows generations (protocol 2) refuses. `take_changes`
  and `changes_since` ignore another generation; `restore` refuses one, older or newer.
- **A rebuild writes into the genesis's collections and the Inbox** (`Doc::copy_into`,
  `Raw::write_into`), never over them: a year's document another device begins from its
  genesis in the new generation must still share them.
- **Adoption keeps what the device did that the rebuild never saw**: a newer generation syncs into
  documents held aside, each session or exchange holding its own (`Adoption`, owned by its
  `Rounds`, so one never takes in or throws away another's, and one cut short, cancelled or
  abandoned drops it with itself), and `finish_adoption` folds this device's changes into it field
  by field against the base the two share (`Doc::fold`), the newer history winning where both
  changed, but a text, which keeps both edits. Only once whole: every document of it the two sides
  named heard from, and its core saying it is that generation; a year folded before it arrived
  would be rewritten whole, as maps of this device's own.
- **The base is what this device holds of all the rebuild had** (`seen`, in `rebuilt_from`:
  each actor's highest sequence number, through every generation before), so a device behind by
  any change or any erasure still finds it. An actor is named by six bytes, about seven in the
  file, and each run of `lum` is one: 10,000 add some 65 KB to a document, for good. Builds
  from before read `heads` alone, and a device lacking one of those compares with less, so its
  edits lose to values nobody else touched: the same goes for a rebuild made by one. So `erase`
  needs nothing removed first, and the host removes nothing first (`Store::erase_all`).
- **A fold's changes are one per value, on the change that made what holds it**, or on the
  rebuild where that was the genesis (`Maker::value_base`): two devices write the same. They
  carry no word of the change they stand for, so a value written into one generation and again
  into the next is known only by being the same (`Maker::gave`).
- **Where the rebuild had not seen this device's own** (two devices erasing at once), the base
  holds what this device alone had made before its own rebuild. A whole record the newer one lacks
  and does not name as erased is therefore written in (`Doc::fold`'s `apart`): one the other
  device removed without erasing comes back, but nothing it never had is lost. Never a device,
  which would be trusted again after being unpaired. What this device had changed of a record both
  have still goes to the newer history's value.
- **One step, and a fresh fork each try**: `finish_adoption` forks what it received, folds, and
  where this device's own erasures are missing begins the generation again in memory, then
  replaces once. Nothing half taken in is ever on disk, and a try another process's write undid
  leaves nothing in what the next folds into.
- **What erasing can still lose**, all of it said by the random test in `tests/erasure.rs`
  (`devices_erasing_editing_and_syncing_apart_agree_and_lose_nothing`; `PROPTEST_CASES=20000` when
  any of this changes). Where two devices each erased before hearing of the other: which change to
  a record both had stands, and what one had removed without erasing may be back. Where a change
  the erasure had not heard of reached a third device, and its maker then took it back or, for a
  due date (written whole, with no chain), changed it again: the first change may stand, a
  deletion undone among them. After a second erasure: a word added to notes edited on two devices
  may be there twice. With a build from before `seen` among them: what a device changed offline of
  a record both have. Otherwise nothing: never a whole record, but by such a deletion. **These are
  rare, known and accepted.** Two ways to be rid of them were tried and turned down. *Blanking* what
  is erased within the history kept, with no new generation, leaves a trace of each record erased
  and the earlier wording of every one kept, saves little space, and needs every build to blank to
  the same bytes for good. *Replaying each device's unseen changes one by one* onto the rebuild,
  each value named by the change it came from, is some 700 intricate lines more, grows what syncs,
  and still loses one device's notes where two edited them and each then erased something.
- **A rebuild never deletes what another process wrote meanwhile**: `erase` and
  `finish_adoption` read the sequence before reading the store, and `Db::replace_generation`
  replaces the documents only while the file holds the generation read and nothing has been
  appended since; otherwise everything is read again and rebuilt (`REBUILD_TRIES`, then
  `StoreError::Busy`).
- **Changes every device makes alike go across as they are**: a rebuild and a fold copy every
  change of the genesis actor first (`Doc::genesis_changes`), a newer build's schema among
  them, rather than make what they made again under a random actor.
- **Nothing erased comes back**: core's `erased` names every record erased so far, and
  `Gone::keeps` leaves out those and every completion, sitting and reminder of an erased task,
  and every acknowledgement of a reminder that went or of something erased (an acknowledgement
  says what it was for, `ReminderAck::target`; one from before that, by the default reminders'
  keys as they are set now), in a rebuild,
  a fold and an import (which counts them in `Imports::erased`). A device whose own erasure the
  newer generation lacks erases again on top of it, in the same step. **But a calendar followed
  anew, and its events, have the names they had**: what is here again is named still
  (`generation::named`, for backups to be deleted by) and is not erased (`generation::erased`).
  One erased again is named once more, which is how two devices' histories tell that from an erasure
  before it was had again (`generation::More::lacking`).
  A device that has one again goes over to a history that only knows it erased with all it has had of it
  since, none of which counts as in the base (`fold_in`'s `again`), its map the next of its name.
  Only the person's own asking brings a source back (`Store::take_in_recorded`), never a reading of it.
- **What only the history held is carried**: core's `postponed`, the tally `Store::tally`
  adds to. Anything else read from history needs the same.
- **Every process follows**: the file's generation is in `local_state`, replaced with the
  documents in one transaction (`Db::replace_generation`, which also clears undo, the parts, the
  kept heads and the watch's agreed heads), the watch cursor going to the sequence read before it,
  never the file's highest after, which may be another process's news; `refresh` reloads on seeing
  another (asked inside its read transaction, so it never reads the new generation's changes into
  the old history), and a write or compaction from the history before is refused
  (`StoreError::Rebuilt`, checked inside its transaction), the process reading the new history
  then, so the write can be made again.
- `tests/erasure.rs` is where this is proved, against stores synced in every order.

## Versions and fields this build does not know

Builds of different versions sync with each other for good: nothing can make every device
update. So:

- **`SCHEMA_VERSION`** (core) is the stored format this build writes. Every document records
  the highest that has written it (`Doc::stamp_version`, on the way to disk), and every
  device its own in the device list (`edit::note_own_version`, on open; pairing says it
  too). A device on another version says so in its status. A change to the format waits for
  `Snapshot::all_devices_at_least`.
- **Never drop what you cannot read.** An edit writes only the fields it changed, so a field
  a newer build added survives. The store's own whole-record rewrites — a series moving to
  another year's document, a record becoming inline — copy the old record as it stands
  (`Raw`) and write only the changes over it, so an unknown field, or a value read as a
  default (an unknown block kind reads as work), survives those too. A new rewrite must do
  the same. So does a small composite written whole (`Writer::set_nested`: a due date, a
  trigger, a delivery): what the edit writes is found by writing its `before` and `now` into a
  scratch document (`Known`), and anything else that stood there, at any depth (a field inside a
  due date's recurrence), is carried over, bar what `before` wrote and `now` does not, which the
  edit took away with what was inside it.
- **A field a newer build added beside one an older build still writes** is believed only while
  the two agree: a sitting's `accumulated_secs` (every second logged) beside `accumulated_mins`,
  which a build from before writes alone; when its minutes no longer match the seconds, the
  minutes stand, with none over. So do the two places that build a record from the model alone: an
  undo that creates again what its edit removed writes the record back as it stood first
  (`Documents::removed_by`, kept in the undo entry, format 2), and the JSON export carries what
  each record holds beyond what this build reads, at any depth (`export_json_keeping`, its
  `unknown` list: a field it does not name, a value it reads as a default), which an import reads
  with the record, since it may name what the build exporting did not (`Documents::filled`), and
  writes back whole into each record it creates (`Documents::revive`), reminders included. Not
  kept: a record stored a key per field (an exception, an acknowledgement, a device), and a
  block's sittings in an export.

## Backup and export

Kept apart in code, commands and wording, because confusing them is how someone sends a
"task list" holding everything they ever deleted.

- **A backup** (`store::backup`) is every document's Automerge `save()` in one file: the
  whole history, trash included. Restoring **merges**, and can never take back a later
  change. One of another generation is refused, since it would bring back what was erased; a
  real erasure has every device delete its automatic backups, one a crash cut short among them,
  and take one afresh (the host's `follow_erasure`). One dated after now, by a clock that was
  ahead, neither counts as the newest nor outlives those taken since.
- **The device list is never in a backup**, and an older backup's is passed over on restoring.
  Do not add it back: the device's key is never in a backup, so devices restored from one
  could not sync until paired again, and pairing again with any one of them brings the list
  back. Merging another store's backup's devices was the only thing it did, and that adds
  devices to trust that nobody compared words with.
- **A folder of backups the person chose may be shared** by profiles (`Policy::shared`), so there
  one is due, pruned and removed after an erasure by what it holds, never by its name alone
  (`Store::backups`, `remove_backups`): it is this store's when it holds any record the store has
  (but the Inbox, every store's the same), or any it erased. What was found of each is kept in the
  store's local values, so a due check reads none twice. The folder beside the profile is its own.
- **A backup taken is reported taken** even when pruning the oldest failed
  (`backup::Written::pruning_failed`, which the host says as a notice).
- **An export** (`store::export`) is current state only. JSON is complete and versioned
  (`export::VERSION`), keeps identifiers, and is what import reads; Markdown, org and ics
  are for reading only. An import is one edit, one step to undo, whose entry in the history holds
  every record it changed, before and after (about 530 bytes a task). **A field added to the
  model must be added to `export/json.rs`**, or `crates/store/tests/export.rs`, which
  round-trips every field, fails.
- Automatic backups go to `<profile>-backups` beside the profile, never inside it, `0600`,
  pruned beyond `backup-keep`. `backup-dir`, `backup-keep` and `backup-every` are **device
  settings** (`<profile>/device-settings`, the host's `DEVICE_KEYS`) and never sync.
  `LUMENNA_BACKUP_DIR` overrides the directory; every test harness sets it.
