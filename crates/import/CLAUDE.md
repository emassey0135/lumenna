# lumenna-import

Reads other task managers' files, and calendars'. `read` tells which app wrote one from what it holds
and gives a `Found`; `place` says what records that makes in a store. The host writes them and says so.

- **What a record is known by never changes** (`System::space`, the keys in `place.rs`, the order a
  reader lists things in where two have one name): another key, and a file imported before comes in
  a second time.
- **Nothing is dropped without a word**: `FoundTask::keep` for a value Lumenna has nothing for (a
  field, or the notes where a field cannot hold it), `note` for one that does not read, with an
  `Odd` to count it, and `System::leaves_out` for what the format never holds.
- **A day in numbers that could be two is not guessed** (`Clock::day_first`, `values::order_of`).
- **What comes in is bounded** (`LARGEST`, unpacked; `MOST_TASKS`), and before it is read: every shell but
  a browser's, which is handed one whole, reads a file through `read_file` (the host's, over the FFI
  too). A braille reader has 256 MB, so a 32-bit ARM device takes fewer tasks at once.
- **Todoist's API gives the same `Found` as its files** (`todoist_api.rs`, one answer of `/api/v1/sync`),
  fetched by the host. Its tasks are known by Todoist's own identifiers, which its CSV does not give, so
  the same tasks taken in each way come in twice.
- **A calendar gives `Events`, not a `Found`** (`ics.rs`): each event is `Told` as a source tells it, so
  `core::external` takes it in, and what a block cannot hold of it (a day moved to another day, a day
  added) is a block of its own beside it (`apart_of`), which goes when the event does or no longer has that
  day so, counted in `EventOdd`. A time zone is found by its name, by
  what Windows calls it (`windows_zones.rs`, from the CLDR) or by the rules the file explains it with; a
  moment in Greenwich's time is put on the person's clock, but one that repeats keeps it. Whatever a
  file holds, reading it never panics.
- **A calendar followed gives a `Feed`** (`feed.rs`), read whole each time it is asked: what is past is left
  out, a `VTODO` and Canvas's assignments are tasks, known by the UID as an event is, and a page that is
  no calendar is refused, never read as one with nothing in it, which would take every event away.
- **todo.txt is written in `crates/store` (`export/todotxt.rs`) and read here**: a line ending in
  Lumenna's own `id:` has everything after its title said in order, its names' spaces as `_`; change
  one with the other (`crates/host/tests/files.rs` goes round). A line of another tool's is read as
  the format has it, a `_` left alone but to find what is here already.
- The fixtures are written by hand. `ROADMAP.md` says which formats have not been checked against a
  file the app itself made.
