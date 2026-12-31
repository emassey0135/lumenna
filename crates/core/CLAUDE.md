# The core

Read when working in `crates/core/` (and on reminders, the planner and urgency in `crates/records`). The root `CLAUDE.md` holds what every part of Lumenna shares; this is what is easy to get wrong here.

## Mutations and undo

`core::edit` computes an `Edit` (before/after record pairs) and `store` applies it. Core
writes nothing, so every rule is testable against plain structs.

- **What the app does for the person** (folding a legacy Inbox, restoring a backup) is not
  recorded; everything the person does is, through `Store::apply_recorded`, a whole JSON import
  one step of it (`Store::import`).
- **Undo never rewinds**: Automerge gives history, not undo, and rewinding would discard
  concurrent remote changes. **Rebased**: only fields still holding what the edit set go back;
  the rest are kept and reported, so the stack never jams on a conflict. What another device put in
  the trash too still holds it, whichever moment the merge kept, so undo brings it back.
- **The undo history is per device and never syncs**: an `undo` table in the profile's
  SQLite file, so `lum undo` undoes what the BTSpeak app did too. The change an undo makes
  syncs like any other. Entries are the model serialised with serde; one a later version
  cannot read is dropped with a notice, not guessed at.
- **Operations own the multi-record rules.** Completing a task writes a completion,
  cascades to subtasks per the setting, and advances a recurring due date.
- A cascaded completion of a **recurring** subtask must name that subtask's own occurrence,
  or it reads as unfinished the moment it is written. A recurring subtask *advances* only when
  its parent comes round too, past what the parent closed, or nothing would ever open it again;
  under a parent finished for good that would resurrect what was just closed out. One already
  past this round is left alone.
- **A subtask of a recurring task recurs with it.** `Snapshot::occurrence_of` gives the
  occurrence a completion is scoped to: the task's own due date if it recurs, else its
  nearest recurring ancestor's. With none, a completion naming an occurrence counts only for
  the date the repetition was left at (its own or an ancestor's); a subtask leaving a repeating
  parent has this occurrence's completion made to name none (`leave_occurrence`).
- **Ask many tasks through `Facts`.** `Snapshot::has_state` and friends scan every
  completion and assignment per call; loops use `Context::new` or `Snapshot::facts()`.
- Every operation returns `Edit::nothing()` when nothing differs, so the undo stack does not
  fill with entries that appear to do nothing.

- **What a copy leaves behind is one list** (`core::copy`, `Contents::gathered`): what became of a
  record (completions, sittings, when it was reviewed or kept) and where it came from. A field added
  to the model that says such a thing is cleared there; one that is part of how it is set up is not.

## Records from somewhere else

`core::external` takes in what a calendar, a feed or an employer's tool holds, and is the one way
any of them does: a source gives `Fetched`, and `take_in` gives the edit, which `Store::take_in`
applies outside the undo history.

- **A source sets only the fields it says** (`Told::says`), and only when what it says of one is
  not what it said last (`ExternalRef::said`, a hash of each): the rest is the person's, and so is
  one they changed until the source moves on. The hashes and the identifiers are kept in every
  store, so how each is worked out never changes (its test pins both).
- **What a source that is only read says is refused to the person** (`external::refused`, asked by
  `Store::apply_recorded`, so by every client): "X comes from Y: change its Z there". A row leaves
  out an action that would only be refused, and a task's details say what its source sets
  (`TaskDetail::source`). Cancelling a day of a read-only block and how long it lasted that day
  stay the person's, and so does the trash.
- **Nothing moves a block whose time its source sets** (`BlockSeries::is_anchored`): ask that and
  never `flags.anchored`.
- **What its source no longer has goes to the trash and comes back with it** (`gone`), only among
  the days asked for whole (`Fetched::whole`); what the person deleted stays deleted, and a task
  done is left alone.
- **Of one day of a repeating block, what the source says of it and how long it goes on are kept
  apart** (`day_said`): the person's length, the way there and whatever the source says nothing of
  stay as they have them, whatever it says next of the day.
- **Two devices may hold what a source said at different moments**: as they meet, the merge keeps
  either's, field by field, not the later fetch's, and the next fetch by either puts a source only
  read right. Before anything is written back to a source, that has to be told from the person's
  change (ROADMAP, two-way calendar sync). A record another source has too is the first's until it
  is gone from there.

## Lengths and dates

**A length, an offset or a day can be anything its field holds**: nothing validates what merge or
another build brings, and every device works from it at every start, so a panic there locks the
person out of the app that could delete it. A sum of lengths is `time::total_mins` (or
`saturating_*`), when a block starts and ends `Snapshot::span`, a civil time an
instant only by `remind::instant`: each stops at the last moment there is. Never `+` on a civil
date, a moment or stored minutes. `crates/bridge/tests/extremes.rs` asks everything a device works
out by itself of stores holding the worst: a new one joins its `reads`.

**A block may be made at most 24 hours long** (`BlockSeries::LONGEST_MINS`): repeating works by
days, so what lasts longer is a daily block of 24 hours. `BlockSeries::length` is asked wherever a
length is set (`one_off`, the host's `set_length`) and nowhere else, so a longer one stored, by an
older build or an import, loads, shows and has everything but its length changed.

**A block with no time of day** (`BlockSeries::days`, asked through `all_day()`: 1 for an all-day
one, more for one over several days) takes no time on the timeline and stands before the day's timed
blocks. Its start time and length stay stored and say nothing: they are what it goes back to, and
what a build from before the field shows. So nothing reads `start_time` or `duration_mins` without
asking `all_day()` first, and an occurrence's times are optional on every record. It holds sittings as
any block does; Plan the Day gives it `day_mins` of each of its days, or whatever is free.

**The way to a block is time it takes** (`travel_mins`, always the person's, never worked out): kept
free before it by free time, Replan and Plan the Day, a block of last night's tomorrow included
(`lived.rs` keeps a span whose leaving time falls in the days asked for), and what its reminder to
leave counts back by. A place, a way and a link are fields of one day too (`DayChange`), where an
empty one means none that day.

## Recurrence

Recurring **tasks** are one task whose due date advances: no generated series. Recurring
**blocks** are a series plus sparse exceptions, expanded on read. They share a syntax and
nothing else.

- **Expansion runs in UTC**, always: recurrence is a civil-calendar question, and UTC has no
  transitions to perturb it. What a block in a skipped DST hour does belongs where an
  occurrence meets a real zone.
- **A rule is gone through from near the days asked for** (`Rule::nearer`, whole intervals on from its
  anchor) but where it counts or ends: a followed calendar can hold thousands begun long ago. The
  property tests hold it equal to going through it all.
- **An anchor that does not match the rule is not an occurrence** (RFC 5545): "every
  Monday, starting Tuesday" never occurs on its start date.
- **A block whose days cannot be worked out is left out, never an error** (a rule from outside
  that does not read, or one whose count runs past `MAX_SEARCH`): `Snapshot::occurrences`
  returns the rest, `Spans::unreadable` the ones left out, and a day's `Plan::notices` names
  each, said with the day's summary, so it can be found in Blocks and corrected.
- **`advance` re-anchors the rule** on each completion, because the model keeps only the
  current due date. Exact for `UNTIL` and every `BY*` part, *not* for `COUNT`, which is why
  the caller passes `occurrences_completed`.
- Sub-daily frequencies are refused: a block has one start time.
- All contact with `rrule` (which brings `chrono`, `chrono-tz`, `regex`) is in
  `recur/convert.rs`, so the engine can be replaced without touching callers.

## Reminders

`core::remind::firings` works out every firing between two instants from the synced records
alone; each device asks of its own store and delivers its own, with no coordinator. The
surface's `reminders.rs` words them and answers the apps.

- **A due time or a block can be held to one place's time zone** (`set_task_zone`,
  `set_block_zone`): normally absent, so times float with the device; set, stored as the tzdb
  spells it, its reminders fired at that zone's moment. A task's time is shown as that zone's,
  which the row names; a block's, in a day, as this device's (below).
- **Which blocks are in a day, and when, is one answer** (`core::lived`: `Snapshot::spans`,
  `lived`, `block_span`, `block_day`), for Today, Upcoming, the glance, Now, free time, Plan the
  Day, Replan, carrying forward and the overrun's free time. A block is in the day its start falls
  on by this device's clock, at this device's times, whatever zone it is held to; today holds
  besides one begun earlier and still under way, first in the list, until it ends; the hours of a
  day any block takes are never free (`Spans::taken`), though its block is in the day before.
  Never `Snapshot::day` for that: it is by the date a block's own series gives it, which is what
  names it (`<series>@<date>`, `BlockRef`), and what an exception is keyed by. So a day's block is
  not always named by the day it is in, and a form for that day starts from `PlanBlock::own_start`,
  the block's own time where the two differ; `PlanBlock::date` is the day it starts here. Re-flow never moves one held to a place whose clock
  differs, nor one begun yesterday.
- **A civil time becomes an instant only in `remind::instant`**, by RFC 5545's rule: a time a
  daylight-saving change skips moves forward by the gap (2:30 becomes 3:30 on the spring
  day), a time that happens twice is the first. A block keeps its real length across a
  change: its end is its start plus its minutes. Expansion stays in UTC.
- **A target's own reminders replace the defaults** (`default_task_reminders`,
  `default_block_reminders`); a default fires under `remind::default_key`, derived from the
  target and trigger and fixed forever, so a dismissal of it syncs and holds everywhere.
- **What fires**: an open task at its due time or, date-only, the all-day hour; each block
  occurrence at its start or end, a cancelled one never; snoozed at the snooze's end;
  dismissed never, unless moved later since. Windows are `(from, until]`, so checks in any
  steps fire each once, across the spring change too. A series whose rule cannot be expanded fires nothing and is named
  (`Firings::unreadable`), which the host says; every other block's reminders still fire. Blocks
  are looked for only on the days each offset and each snooze reaches (`days_to_look`), never on
  all between, so one reminder thousands of years off costs the rest nothing.
- **The text is the whole message** ("Deep work starts in 5 minutes — 3 tasks assigned, first
  is Review PR"). `missed` is the same said of the past, for the one summary of what came
  while nothing ran (`STALE_MINS`).
- **One process per device delivers** (`take_reminders`, a lock on `reminders.lock`): a
  running app or `lum notify` holds it and calls `deliver_reminders`, which remembers when it
  last delivered (`reminders-delivered`, a device setting) and goes back at most a day; over
  RPC, `reminder.deliver` takes it for its connection. A system that schedules notifications
  itself asks `upcoming_reminders(until)` instead.
- **A reminder is a phrase the core reads** (`parse_reminder`, `trigger_phrase`): "5m before
  start", "at end", "30m before" (a task's due time needs no saying), or a moment of its own,
  "tomorrow at 9am" (`ReminderAnchor::Absolute`, refused without a time or once past). The
  defaults, settings in the same phrases separated by commas, are counted phrases only
  (`parse_trigger`). A task with no due date takes no defaults: a reminder for it is a moment.
- **A system that schedules ahead also asks what it missed** (`reminders_missed`), on launch,
  on returning to the front and after a restart: iOS and watchOS keep what they were handed,
  so only what they were never handed was missed (`kept`): what came past the window last handed
  over, or was left out of it, past the most the system takes or refused by it. A shell says so
  once it has handed them (`reminders_handed_over(until, left)`); asking `upcoming_reminders`
  records nothing; Android and Wear OS lose their alarms on a restart, so they pass what they
  showed (`<key>@<occurrence>`) and the rest since the last ask was missed.
- **Who delivers, per client**: the resident desktop apps through `deliver_reminders`; iOS,
  watchOS, Android and Wear OS by scheduling `upcoming_reminders`; `lum notify` on a console;
  Emacs through `reminder.deliver`; BTSpeak's background service (`background.py`) through
  `Device::deliver_reminders`, whose `elsewhere` says another process has it, so ask again
  soon. The web's one tab asks `reminders_due` with a "since" of its own, and keeps
  "Reminders on this device" in local storage: a browser has no device-settings file.
- **A reminder of its own can fire on some devices only** (`Delivery`, `delivery_choices`,
  `deliver_reminder`): every device, only one, or all but one. The delivery is one nested map,
  replaced whole, so two devices changing it at once leave one whole choice, never a mix. So is
  when it goes off (`Trigger`): set for another time (`edit::change_reminder`), a reminder keeps
  its identifier and its devices.
- **A reminder set for another time leaves what was done with the old behind**, in the same change
  and so in one undo: an acknowledgement of a day whose new time is still to come is taken away,
  since an older build reads any it finds as the day's, and one of a day whose new time has gone by
  is a dismissal of that, so neither comes due at once nor a snooze ends at the old time
  (`settle_acks`). A dismissal made meanwhile where the change was not known is told by its
  `set_for`, which a moment of its own has too (in UTC). A snooze made so is told only where the
  new time is a moment: one counted from its target may have moved with it instead, and stands.
- **Dismissing and snoozing write a `ReminderAck`**, which syncs: best effort, since a sleeping
  device may still show it. It names the reminder and the day, so a dismissal answers only what
  had gone off by its `acked_at` (`ReminderAck::answers`, a few minutes over for a clock
  behind; the firing's own moment when dealt with ahead, `dealt_with_at`): a task or block moved
  later that day is said again. It names too what the firing was set for on the clock
  (`ReminderAck::set_for`, `remind::set_for`), so one dealt with stays so in a zone where that
  time comes later; one from a build before that is told by `acked_at` alone. An overrun, a length used up and the check-in, whose moments
  move by themselves, are dismissed for the day; a snooze stands though its task or block moves. "Reminders on this device" is
  a device setting and never syncs.

## The planner's rules

Urgency, suggestions, re-flow and the whole-day plan all keep these:

- **Pure, deterministic functions over the day's state**, in the core, property-tested.
- **A proposal, never a mutation**: a day that reorganises itself unannounced disorients,
  above all someone who cannot glance at it.
- **Every proposal can be said in full before it is accepted**: for this audience the
  description *is* the verification.
- **Constraints bind the planner, never the person.** A block's minimum, `anchored` and the day
  window say what may be *proposed*; no operation consults them, and someone can still shorten
  a break to five minutes or delete it.
- **No language model**: it cannot explain itself or be property-tested, and it would send the
  day to a server.

## Urgency and history

`core::urgency` scores a task, computed and never stored, after Taskwarrior's: additive terms,
the sum **multiplied** by the project's weight, so the order within a project holds and only
the scale between projects changes. `core::history` counts what the records already hold, and
one fact only the history holds: how often a due date was moved later by hand
(`Snapshot::postponed`, kept by the store as the core document grows, `store::postponed`; a
move made by the change that completed a repeating task is not counted).

- **Suggestions exclude nothing for not fitting** (`core::suggestions`): the open tasks a
  block's filter admits, by urgency, a task whose estimate fits the time left raised. Assign a
  Task offers them in that order, each `Choice::reason` said; Put in a Block offers only the
  blocks whose filter admits the task.
- **Planning against a dependency is allowed, and said** (`records::waits`): a task put in a
  block before the block holding a task it waits for, or while that task is in no block and
  not done, is told so in the assignment's notices, and Put in a Block gives each such block
  that reason; one in an earlier or the same block says nothing.
- **The day's own commands are the person's decisions, not proposals** (the surface's
  `day.rs`), each one undoable change: End Now and Add 15 Minutes (`EXTEND_MINS`) change a
  repeating block's day alone, a one-off itself; End the Day and Clear the Rest of the Day
  cancel later repeating blocks for today and trash one-offs; Carry Forward marks the old
  sitting Deferred.
- **A sitting counts down to its planned length** (`BlockAssignment::left_secs`, below zero once
  over, never capped), polled as its line's "12 minutes left", Time Left (`Key("time-left")`, the
  assistants' `timer`) or a glance's `countdown`, never announced as it ticks. **Running out is
  said once** (`runs_out_at`, `Firing::time_up` under `time_up_key(sitting)`): a reminder firing
  while the timer runs, with Stop Timer and Dismiss and no Snooze; paused it never fires, and a
  sitting resumed already over its plan says nothing again.
- **Time reports are summed, never stored** (`core::report`, `records::report`,
  `Place::Report`, `lum report`): each sitting's logged seconds over the last `REPORT_WEEKS`,
  by week (the `week_start` setting's), project and label, each with the estimates of the tasks
  worked, each task once, and how many had none.
- **A block's end offers Carry Forward** (`remind::falls_short`, `Firing::carry`): the
  earliest reminder at or after the end says it, whatever order they were made in, or, with
  none, a firing of its own under `carry_key`, which scheduling devices re-arm as the sittings
  change. Its button runs
  `carry_rest_forward(<series>@<date>)`: every short sitting to its next block in one change,
  which dismisses the reminder too (`Lumenna::answer_reminder`), or its own at the end, still
  true of the day, would come again. A sitting whose timer still runs is carried less what it
  ran (`edit::time_had`), its timer stopped in the same change.
- **What Should I Work On?** (`whatnow.rs`, `lum next`) is a Pick whose answer starts at once,
  timer running, in the block under way or a block of its own in free time: one change.
- **Re-flow moves the work first** (`core::reflow`, `records::replan`, the surface's
  `replan.rs`): a block's last sittings beyond its time left go to the next block of the week
  that takes them, else back to the list; where the block still has a sitting's worth of room
  (`SHORTEST_SITTING`) for the last one, it keeps that part and only the rest goes
  (`Proposed::SplitSitting`, the surface's `split`; a rest too short to be a sitting goes back
  to the list); then the walk from now, anchored and kept blocks
  fixed, a pushed block shrinking to its minimum keeping its end, then moving later. A block
  pushed against an anchored one shrinks to the gap before it when its floor allows. No block
  starts past midnight; a day planned past its window runs to midnight. Every change is a
  whole sentence in the clock the app passes (`TimeStyle`).
- **Applying proposes again** (`apply_replan`, `Replanned::next`): it refuses any change the
  day no longer matches and is one undo; a change taken alone can leave the day crowded, so
  what was not accepted becomes a pin (a block kept where it is, a sitting kept in its block)
  and the day is proposed afresh. A proposal carries its pins and clock, so a client hands it
  back whole.
- **Other options** (`Replan::alternatives`, at most three) each let one block not yet over
  shorten below its minimum (`Pin::Floor`, `ReplanPins::floors`: a work block to 15 minutes, a
  break to half and at least 10) or skip it, offered only where that does better (less unfit,
  then fewer minutes moved and shrunk), shortening first as the cheaper, each saying its cost.
  The minimum binds the main proposal, never an option.
- **The overrun warning** (`remind::overrun_at`, `Firing::overrun`, under `overrun_key`) comes
  before the clock says it: when a block's planned work first outruns its time by more than the
  free time after it, or `FEW_MINS`. Idle, that moment is fixed by the records; with a timer
  running, work and time shrink together, so it outruns from the timer's start or never.
- **The whole-day plan is greedy** (`core::dayplan`, the surface's `dayplan.rs`): each work
  block still to come takes the tasks its suggestions rank first until the estimates fill it;
  none with a sitting still to come that day (one missed, cancelled or deleted is no longer:
  `Snapshot::stands`), none blocked. A task worked earlier and still
  open is planned again, for what is left of its estimate (`spent_mins`: a repeating task's
  since it was last done); one without an estimate, or past it, counted as 30 minutes and said
  so. **A task is never given up for being big**: one bigger than every block's free time takes
  all the room there is where no later block that takes it has more, the rest left for another sitting.
  **A task with a sitting length** (`Task::sitting_mins`, quick add's `in 45m sittings`, the
  form's own field) is planned a sitting of that length at a time, even where more would fit.
  Either way one sitting a day, unless its due date leaves too few days for one a day
  (`sittings_today`); due that day, all of it. Each sitting says what part it is (`rest`,
  `sitting`). What is due by then and fits nowhere is named; what fits only in part, how much
  is short (`DayProposal::short`). Applying
  is one undo, refused where a task was done or put in that block since (a sitting already
  worked there is no obstacle), and plans again
  (`DayPlanned::next`), each sitting turned down kept out of its block alone.
- **A wait may have days after it** (`Task::gaps`, by the task waited for; `edit::wait_after`,
  `Snapshot::gap_ends`): the task stays blocked until that many days after the other was last done. Each is
  a key of its own in the store (`gap:<id>`), and one whose wait is gone says nothing.
- **The forecast is Plan the Day carried on** (`core::forecast`, half a year, `LOOK_DAYS`): each day's
  blocks filled by `dayplan::propose_in` over a copy of the store in which what was planned is done, so it
  never promises what planning would not propose. A task passed over for a week is worked in parts
  (`PASSED_OVER`), or one bigger than any block beside a daily habit would never be. It plans some 180 days,
  tens of milliseconds for hundreds of tasks: the app keeps it for each change to the store and each hour
  (`Screen::forecast`), and no list or reminder but the place, the details of a task that waits or has
  subtasks, and a request asks for it.
- **Energy is the person's own estimate, weighed only where they gave one** (`core::energy`): a
  task's `energy` (low, medium, high; unrated is medium), a block's `hours` (best or worst, else
  the `best_hours`/`worst_hours` settings' time of day holding its start), a usual day's room
  (`energy_capacity`, none by default) and a check-in for one day (`energy_today`, a
  `CheckIn` naming its date, so it lapses by itself). Rating nothing, marking nothing and
  setting nothing changes no proposal: a test holds it. A low day has half the usual room, or
  with none half its work blocks' time; a high one half again. A sitting spends its minutes
  times its task's weight (high double, low half: `energy::cost`). Suggestions raise and lower
  by `Fit`, each a `Reason::Energy` said in words (`records::energy::fit_words`); Plan the Day
  fills the best blocks first, says its sittings in the order of the day, and leaves out
  (`spared`) what the day's room cannot take; Replan from Now lightens only a day checked in
  low (`Proposed::Lighten`, the most demanding sitting first, then the latest), to a block from
  tomorrow or back to the list, said as a `sitting` change. The check-in's daily question is a
  firing of the day itself (`ReminderTarget::Day`, `check_in_key`, `Firing::check_in`), at
  `energy_check_in` until the person says, never a reminder record's. A filter asks for a rating
  as it was given (`energy: low`, `Predicate::Energy`), so `energy: medium` leaves out the
  unrated, which are `no energy`.
- **A task's history is said only when asked about that task** (`task_history`,
  `TaskDetail::history`), never in a list or a live region.
- **History is a place** (`Place::History`, `lists::history`, `lum history`): each task once,
  at its last completion or sitting in two weeks, newest first, its row a task's row, so the
  details, a row's actions and focus by identifier work as on any list.
- **A task's three dates say three things** (`core::when`): its start (`Task::start`, quick
  add's "from monday"), before which it is kept out, or Someday ("someday"), kept but never
  offered until it is given a date (`given_a_date`, in `edit::update_task` and the host's edit);
  its due date, when it is meant to be done; its deadline ("by friday"), when it can wait no
  longer. Neither a start to come nor Someday is in a listing (states `later` and `someday`,
  out unless a query names them or `starts:`, as `completed` is), but a project's own listing
  shows everything not done in it (`Expr::select_shown`), and a pick of tasks offers them.
  Neither is suggested for a block, What Should I Work On? or Plan the Day (`offered_on`, on
  the block's own day). The urgency's due term is the nearer of the due date and the deadline;
  the planner spreads sittings to, and names what is due by, the first of the two (`done_by`).
  A deadline passed is overdue.
- **Upcoming is a place** (`Place::Upcoming`, `lists::upcoming`, `lum upcoming`): a week, today
  first, each day a heading (`RowId::Day`, role `group`, said in the device's own day words),
  under it its blocks (`RowView::ends` with `due_time`, said as the day says a block) then the
  open tasks due, starting or with their deadline then (`falls_on`). Enter on a day shows it;
  on a block, shows it on its day in hand (`ActionKind::ShowDay`).
- **A week, a month, a quarter and a year are counted in one pass** (`core::period::held`), whatever
  the length: a block on each day it is lived on (`Spans::on_days`), a task on each day it falls on,
  each counted once in the whole. A quarter's rows are whole weeks, so its first and last have days of
  the quarters beside it, which its own count leaves out. Weeks are numbered as ISO 8601 does where they
  begin on Monday, else from the one with 1 January.
- **The planner asks, never acts** (`core::review`, `records::review`): a task among the five
  most urgent with nothing done on it for three weeks is stale; one put off five times (its date
  moved later by hand, or planned and left undone, `Facts::was_left`) since last answered is asked about, a repeating one
  offered half as often (`less_often`). A project comes up for review at its interval
  (`review_every_days`, a week unless set, `Some(0)` never) after it was last reviewed or made,
  its making read from its UUIDv7. Every answer is an ordinary change that settles the
  question (`kept_at`, `kept_put_off`). The askings reach the person one way, never
  interrupting: the Review place (`Place::Review`) lists them, each with its answer as a primary
  row action, and a task's details say its question.
- **A streak is counted, never stored** (`core::streak`): a repeating task's latest occurrences
  done on or before their day, from the completions that name them, ended by one missed (gone
  by undone, done late, or skipped by a date moved past it). Said in its details, its glance
  line and its search document.
- **The weights are a synced setting with a key per weight** (`Settings::urgency`), so
  concurrent edits of different weights both hold; said and read as one line,
  `urgency-weights`.
- **Task lists are most urgent first by default** (`Settings::task_order`, the synced
  `task-order`: `urgency` or `added`): siblings by urgency, a subtask kept under its parent,
  the order added breaking ties. Tasks have no order of their own, so nothing is lost. A
  parent's row counts its subtasks done, and the synced `show-completed-subtasks` shows the
  done ones under it in a list that leaves completed tasks out.
- **A list's query may end in `sort: urgency` or `sort: added`** (`parse_query`, `Sort`). A
  block's filter selects and never orders, so `parse_filter` refuses `sort:` rather than
  search for it.

## Sections

A project's headings (`model::Section`, `Snapshot::sections_of`), a record of their own in
`core`'s `sections` map (made by the store's third frozen change).

- **A task's section is believed only while it is live and its own project's**
  (`Snapshot::section_of`): merge can leave one naming a section deleted elsewhere, or a project
  it has left; it then sits in its project under none. Nothing repairs it on read.
- **A section is its project's**: moving a task to another project leaves its section
  (`MoveTo::Project`), joining a parent takes the parent's, and `MoveTo::Section` joins the
  section's project, subtasks and all, a subtask leaving its parent.
- **Deleting one keeps or trashes its tasks** (`SectionDeletion`), the kept ones' section cleared
  in the same edit, so one undo puts every task back under it; a project trashed takes its
  sections.
- **A project's own listing is headed by them** (`Snapshot::project_rows`, the records'
  `lists::tasks` when the query is exactly the project's reference): the tasks under no section,
  then each section's heading (`Role::Section`, every one, an empty one too) with its tasks a
  level deeper, headings and loose tasks siblings. Any other query lists tasks alone.
