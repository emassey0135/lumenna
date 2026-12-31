//! What a day, a week, a month, a quarter or a year looks like drawn: where everything goes, as
//! shares of the space a platform has, for it to draw beside the list of the same rows.
//!
//! A day and a week are to scale, midnight to midnight down the page, blocks at one time beside
//! each other. A month and a quarter are grids of days, a year one of months. A platform draws
//! what it is given and decides nothing: which row each part stands for is its `key`, and a block
//! dragged is worked out here ([`dragged`]).
//!
//! It is never the only way to see anything, nor read aloud: a screen reader has the list.

use std::collections::BTreeMap;

use jiff::{SignedDuration, ToSpan, ZonedDateTime};
use jiff::civil::{Date, Time};
use jiff::tz::{AmbiguousOffset, TimeZone};
use lumenna_core::model::{BlockSeries, Task};
use lumenna_core::period::{Period, week_number};
use lumenna_core::snapshot::Snapshot;
use lumenna_core::time::{clock_of_minutes, minutes_of_day, month_words};
use serde::{Deserialize, Serialize};

use crate::agenda::{AgendaDay, agenda};
use crate::proposals::TimeStyle;
use crate::types::{Plan, PlanBlock, PlanItem, Rows, Swatch};
use crate::words::to_u32;

/// The minutes of a day.
const DAY: i64 = 24 * 60;
/// What a block dragged is rounded to, in minutes.
const STEP: i64 = 5;
/// A block shorter than this, in minutes, is drawn as tall as one this long, or its name could not be
/// read; so what overlaps is worked out as they are drawn.
const LEAST: i64 = 20;
/// How many lines of text an hour takes, in a day and in a week.
const DAYS_LINES: u32 = 4;
const WEEKS_LINES: u32 = 3;
/// How many rows what has no time of day takes over a day or a week, at most.
const BANNER: usize = 4;
/// How many lines a month's day holds under its number, at most.
const CELL: usize = 4;

/// A day, a week, a month, a quarter or a year, drawn.
///
/// Every `left`, `top`, `width` and `height` is a share, from 0 to 1, of the space for the
/// drawing: what is left of the platform's once the marks have a margin of their own at its start,
/// as wide as the widest of them. The columns' titles and then the banner stay put above it as it
/// scrolls.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    /// Which day, week, month, quarter or year it is of: `week 2026-12-28`. Where it goes on to
    /// another, it is scrolled to `open_at` again, and otherwise left as the person has it.
    pub shows: String,
    /// How tall it is drawn at least, in lines of small text: taller than the platform's space, it
    /// scrolls; shorter, it is drawn over the whole of it.
    pub lines: u32,
    /// Where it is scrolled to as it opens: this share of it at the top.
    pub open_at: f32,
    /// Its columns, each with a title: a week's days, a month's weekdays. None for a day or a year.
    pub columns: Vec<DrawnColumn>,
    /// What has no time of day, over a day or a week drawn to scale: `top` and `height` shares of
    /// the banner.
    pub banner: Vec<DrawnBox>,
    /// How many lines of small text the banner is tall: none, no banner.
    pub banner_lines: u32,
    /// What its margin says: the hours, or a month's week numbers. None, no margin.
    pub marks: Vec<DrawnMark>,
    /// The line for now, where now is in it.
    pub now: Option<DrawnNow>,
    /// Everything in it, what is drawn over another later.
    pub boxes: Vec<DrawnBox>,
    /// Whether it is drawn too while the screen is explored by touch with a screen reader (VoiceOver,
    /// TalkBack), where its part of the screen would say nothing.
    pub over_touch_reader: bool,
    /// Whether its times are on the 12-hour clock, for [`dragged`].
    pub twelve_hour: bool,
}

impl Drawing {
    /// Marks the row called `key` as the one in hand: its boxes, and in a week its column rather than
    /// everything in it.
    pub fn hold(&mut self, key: &str) {
        for column in &mut self.columns {
            column.held = column.key == key;
        }
        for drawn in self.boxes.iter_mut().chain(&mut self.banner) {
            drawn.taken = drawn.key == key && drawn.look != BoxLook::Travel;
        }
        if self.columns.iter().any(|column| column.held) {
            return;
        }
        for drawn in self.boxes.iter_mut().chain(&mut self.banner) {
            drawn.held = drawn.taken;
        }
    }
}

/// A column of a drawing.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DrawnColumn {
    /// The row it stands for, taken in hand by a click on it: a week's day. Empty for a month's
    /// weekday.
    pub key: String,
    /// Its title: "Mon 28", "Mon".
    pub title: String,
    /// Where it starts.
    pub left: f32,
    /// How wide it is.
    pub width: f32,
    /// Whether it is today.
    pub today: bool,
    /// Whether its row is the one in hand.
    pub held: bool,
}

/// What a drawing's margin says beside a place in it.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DrawnMark {
    /// Where.
    pub top: f32,
    /// "9 AM", "09:00", or a week's number.
    pub title: String,
    /// Whether a faint line is drawn across from it: an hour's.
    pub line: bool,
}

/// The line for now.
#[boltffi::data]
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DrawnNow {
    /// Where it starts.
    pub left: f32,
    /// How wide it is: today's column.
    pub width: f32,
    /// Where it is.
    pub top: f32,
}

/// How a box is drawn.
#[boltffi::data]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxLook {
    /// A block: filled lightly with its colour, or the platform's own accent, a bar of it at the start.
    #[default]
    Block,
    /// The time it takes to get to the block under it, faint, with nothing written.
    Travel,
    /// Free time: nothing drawn but the mark of the row in hand.
    Free,
    /// A task, in the banner: a line of text with no fill.
    Task,
    /// A day or a month of a grid: its edges, its title at the top.
    Cell,
}

/// Something in a drawing.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DrawnBox {
    /// The row it stands for, taken in hand by a click on it, and opened by a double click.
    pub key: String,
    /// The block it is, `<series>@<date>`, where it is one.
    pub block: Option<String>,
    /// How it is drawn.
    pub look: BoxLook,
    /// Where it starts.
    pub left: f32,
    /// Where its top is.
    pub top: f32,
    /// How wide it is.
    pub width: f32,
    /// How tall it is.
    pub height: f32,
    /// What it is called: a block's or a task's title, a day's number, a month's name.
    pub title: String,
    /// What is under that: "9:00 AM to 10:00 AM".
    pub detail: String,
    /// What is in it, a line each, as many as fit: a block's place and tasks, a day's blocks and tasks.
    pub lines: Vec<DrawnLine>,
    /// Its colour.
    pub swatch: Option<Swatch>,
    /// Its emoji, drawn before its title.
    pub emoji: Option<String>,
    /// Whether it is drawn fainter: over already, or of the month beside.
    pub faded: bool,
    /// Whether it is today, or this month.
    pub today: bool,
    /// Whether it is marked as the row in hand.
    pub held: bool,
    /// Whether the row it stands for is in hand, though it is not what is marked (a block of the day in
    /// hand, of a week): a finger drags only these, and scrolls over the rest.
    pub taken: bool,
    /// When it starts by the clock, in minutes from midnight, where it has a time.
    pub start: u32,
    /// When it ends by the clock, in minutes from the same midnight.
    pub end: u32,
    /// Whether it can be dragged to another time.
    pub moves: bool,
    /// Whether its end can be dragged, for another length.
    pub stretches: bool,
}

/// A line in a box.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DrawnLine {
    /// What it says.
    pub text: String,
    /// A mark of this colour before it.
    pub swatch: Option<Swatch>,
    /// An emoji before it.
    pub emoji: Option<String>,
}

/// What of a block is dragged.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grip {
    /// The whole of it, to another time.
    Whole,
    /// Its end, for another length.
    End,
}

/// `drawn` as it is with `grip` dragged down by the share `by` of the drawing's height (up, below
/// zero): what is drawn as it is dragged, and what `MoveBlock` sends as it is let go of. Its times are
/// rounded to five minutes, and it stays within its day.
#[must_use]
pub fn dragged(drawn: &DrawnBox, grip: Grip, by: f32, twelve_hour: bool) -> DrawnBox {
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let by = if by.is_finite() { (by.clamp(-1.0, 1.0) * DAY as f32).round() as i64 } else { 0 };
    let (start, end) = (i64::from(drawn.start), i64::from(drawn.end));
    // Where it was, until it is dragged far enough to be anywhere else.
    let rounded = |was: i64| if by.abs() * 2 < STEP { was } else { (was + by + STEP / 2).div_euclid(STEP) * STEP };
    let (start, end) = match grip {
        Grip::Whole if drawn.moves => {
            let to = rounded(start).clamp(0, DAY - STEP);
            (to, to + end - start)
        }
        Grip::End if drawn.stretches => {
            let longest = i64::from(BlockSeries::LONGEST_MINS).min(DAY - start).max(end - start);
            (start, rounded(end).clamp(start + STEP, start + longest.max(STEP)))
        }
        _ => return drawn.clone(),
    };
    let (top, height) = placed(start, end);
    DrawnBox { top, height, detail: times(start, end, twelve_hour), start: small(start), end: small(end), ..drawn.clone() }
}

fn small(n: i64) -> u32 {
    u32::try_from(n).unwrap_or(0)
}

fn share(part: i64, whole: i64) -> f32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let share = (part as f64 / whole.max(1) as f64) as f32;
    share
}

/// Where the minutes `from..to` of a day are drawn: at least [`LEAST`] of them, within the day.
fn drawn_as(from: i64, to: i64) -> (i64, i64) {
    let from = from.clamp(0, DAY - LEAST);
    (from, to.clamp(from + LEAST, DAY.max(from + LEAST)))
}

/// The top and height of what lasts from `from` to `to`, in minutes from its day's midnight.
fn placed(from: i64, to: i64) -> (f32, f32) {
    let (from, to) = drawn_as(from, to);
    (share(from, DAY), share(to - from, DAY))
}

fn times(from: i64, to: i64, twelve_hour: bool) -> String {
    format!("{} to {}", clock_of_minutes(from, twelve_hour), clock_of_minutes(to, twelve_hour))
}

/// When `block` starts and ends in minutes from the midnight `day` begins at; none with no time of day.
#[must_use]
pub fn minutes_on(block: &PlanBlock, day: Date) -> Option<(i64, i64)> {
    let of = |time: &Option<String>| Some(minutes_of_day(time.as_deref()?.parse::<Time>().ok()?));
    let (start, end) = (of(&block.start)?, of(&block.end)?);
    let before = block.date.parse::<Date>().ok().and_then(|on| on.until(day).ok()).map_or(0, |span| i64::from(span.get_days()));
    let start = start - before * DAY;
    // Its length, but for the hour the clocks change by: it ends when its clock says.
    let ends = start + i64::from(block.duration_mins);
    let off = (end - ends).rem_euclid(DAY);
    Some((start, ends + if off > DAY / 2 { off - DAY } else { off }))
}

/// How many minutes `block` lasts where it ends `end` minutes by the clock from the midnight of its day in
/// `zone`: an hour more or fewer than the clock says where the clocks change in it.
#[must_use]
pub fn lasting(block: &PlanBlock, end: u32, zone: &TimeZone) -> Option<u32> {
    let day = block.date.parse::<Date>().ok()?;
    let at = |minutes: i64| Some(zone.to_ambiguous_zoned_datetime(day.at(0, 0, 0, 0).checked_add(minutes.minutes()).ok()?));
    let starts = at(minutes_of_day(block.start.as_deref()?.parse::<Time>().ok()?))?.compatible().ok()?;
    let ends = at(i64::from(end))?;
    // Of an hour there is twice, the one nearer to where it ends now.
    let ends = if matches!(ends.offset(), AmbiguousOffset::Fold { .. }) {
        let now = starts.timestamp() + SignedDuration::from_mins(i64::from(block.duration_mins));
        let far = |ends: &ZonedDateTime| ends.timestamp().duration_since(now).abs();
        [ends.clone().earlier().ok()?, ends.later().ok()?].into_iter().min_by_key(far)?
    } else {
        ends.compatible().ok()?
    };
    u32::try_from(ends.timestamp().duration_since(starts.timestamp()).as_mins()).ok().filter(|minutes| *minutes > 0)
}

/// Which of how many lanes each of `spans` is in, in the order they start: those that overlap, one
/// through another too, are beside each other, and share the width alike.
#[must_use]
pub fn lanes(spans: &[(i64, i64)]) -> Vec<(usize, usize)> {
    let mut placed: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    // When what is in each lane ends, and where the ones that overlap begin.
    let mut ends: Vec<i64> = Vec::new();
    let mut first = 0;
    for (at, (from, to)) in spans.iter().enumerate() {
        if ends.iter().all(|end| end <= from) {
            ends.clear();
            first = at;
        }
        let lane = ends.iter().position(|end| end <= from).unwrap_or(ends.len());
        if lane == ends.len() { ends.push(*to) } else { ends[lane] = *to }
        placed.push((lane, 0));
        for (_, of) in &mut placed[first..] {
            *of = ends.len();
        }
    }
    placed
}

/// What a drawing is made for: the store at a moment, in a clock.
struct Maker<'a> {
    snapshot: &'a Snapshot,
    now: &'a ZonedDateTime,
    twelve_hour: bool,
}

impl Maker<'_> {
    /// `blocks`, what `day` holds of a time of day, in the column from `left`, `width` wide: each
    /// standing for the row `key` gives it.
    fn timed(&self, blocks: &[PlanBlock], day: Date, (left, width): (f32, f32), key: &dyn Fn(&PlanBlock) -> String) -> Vec<DrawnBox> {
        let mut timed: Vec<(&PlanBlock, (i64, i64))> = blocks.iter().filter_map(|block| Some((block, minutes_on(block, day)?))).collect();
        timed.sort_by_key(|(_, (from, to))| (drawn_as(*from, *to).0, -to));
        let spans: Vec<(i64, i64)> = timed.iter().map(|(_, (from, to))| drawn_as(*from, *to)).collect();
        let mut boxes = Vec::new();
        for ((block, (from, to)), (lane, of)) in timed.iter().zip(lanes(&spans)) {
            let each = width / f32::from(u16::try_from(of).unwrap_or(1));
            let left = left + each * f32::from(u16::try_from(lane).unwrap_or(0));
            let (top, height) = placed(*from, *to);
            let faded = day < self.now.date() || block.when == "past";
            let place = DrawnBox { key: key(block), left, width: each, swatch: block.swatch.clone(), faded, today: day == self.now.date(), ..DrawnBox::default() };
            if let Some(travel) = block.travel_mins.map(i64::from).filter(|travel| *travel > 0 && *from > 0) {
                let leaves = (from - travel).max(0);
                boxes.push(DrawnBox { look: BoxLook::Travel, top: share(leaves, DAY), height: share(from - leaves, DAY), ..place.clone() });
            }
            let (moves, stretches) = self.gives(block, *from, *to);
            let line = |text: &str, emoji: Option<String>| DrawnLine { text: text.to_owned(), emoji, swatch: None };
            boxes.push(DrawnBox {
                block: Some(block.id.clone()),
                top,
                height,
                title: block.title.clone(),
                detail: times(*from, *to, self.twelve_hour),
                lines: block
                    .location
                    .iter()
                    .map(|location| line(location, None))
                    .chain(block.assignments.iter().map(|sitting| line(&sitting.title, sitting.emoji.clone())))
                    .collect(),
                emoji: block.emoji.clone(),
                start: small((*from).max(0)),
                end: small(*to),
                moves,
                stretches,
                ..place
            });
        }
        boxes
    }

    /// Whether `block`, which starts `from` minutes into the day shown, can be dragged to another
    /// time, and its end for another length: not where its source sets them, nor one held to another
    /// place's clock, whose day there the move could change, nor one of last night's.
    fn gives(&self, block: &PlanBlock, from: i64, to: i64) -> (bool, bool) {
        if block.own_start.is_some() || from < 0 {
            return (false, false);
        }
        // The clocks change in it: moved, it would end at another hour than it is drawn to.
        let changes = to - from != i64::from(block.duration_mins);
        let Some(series) = block.series.parse().ok().and_then(|id| self.snapshot.series.get(&id)) else { return (false, false) };
        let its_sources = crate::fields::its_sources(series, block.repeats);
        let given = |key: &str| !its_sources.iter().any(|sources| sources == key);
        (given("start") && !changes, given("minutes"))
    }

    /// The hours down the side, midnight left out: it is the top edge.
    fn hours(&self) -> Vec<DrawnMark> {
        (1..24).map(|hour| DrawnMark { top: share(hour * 60, DAY), title: self.hour(hour), line: true }).collect()
    }

    /// "9 AM", or "09:00".
    fn hour(&self, hour: i64) -> String {
        clock_of_minutes(hour * 60, self.twelve_hour).replace(":00 ", " ")
    }

    /// Where a drawing to scale opens: an hour before now, or before the first thing in it, or where the
    /// person's day starts.
    fn opens(&self, today: bool, boxes: &[DrawnBox]) -> f32 {
        let hour = share(60, DAY);
        let day_starts = share(minutes_of_day(self.snapshot.settings.day_window.0), DAY);
        let first = boxes.iter().filter(|b| b.look != BoxLook::Free).map(|b| b.top).reduce(f32::min);
        let at = if today { share(minutes_of_day(self.now.time()), DAY) - hour } else { first.map_or(day_starts, |top| top - hour) };
        at.max(0.0)
    }

    fn task_line(&self, task: &Task) -> DrawnLine {
        DrawnLine { text: task.title.clone(), swatch: None, emoji: lumenna_core::emoji::shown(task.emoji.as_deref()) }
    }
}

/// `n` as a whole of shares.
fn whole(n: usize) -> f32 {
    f32::from(u16::try_from(n).unwrap_or(u16::MAX))
}

/// Something of the banner: the columns it is over, from the first to the last, and how it looks.
struct Over {
    from: usize,
    to: usize,
    drawn: DrawnBox,
}

/// `over`, what has no time of day over `columns` columns, in rows, and how many: past [`BANNER`]
/// rows, the last says how many more each column has.
fn banner(over: Vec<Over>, columns: usize) -> (Vec<DrawnBox>, u32) {
    let mut rows: Vec<Vec<bool>> = Vec::new();
    let mut placed: Vec<(usize, Over)> = Vec::new();
    for item in over {
        let row = rows.iter().position(|taken| !taken[item.from..=item.to].contains(&true)).unwrap_or(rows.len());
        if row == rows.len() {
            rows.push(vec![false; columns]);
        }
        rows[row][item.from..=item.to].fill(true);
        placed.push((row, item));
    }
    let shown = rows.len().min(BANNER);
    let kept = if rows.len() > BANNER { BANNER - 1 } else { shown };
    let (wide, tall) = (1.0 / whole(columns), 1.0 / whole(shown.max(1)));
    let mut boxes = Vec::new();
    // How many each column has left out, and the row it stands for.
    let mut more: BTreeMap<usize, (usize, String)> = BTreeMap::new();
    for (row, Over { from, to, drawn }) in placed {
        if row < kept {
            boxes.push(DrawnBox { left: wide * whole(from), width: wide * whole(to + 1 - from), top: tall * whole(row), height: tall, ..drawn });
        } else {
            for column in from..=to {
                more.entry(column).or_insert_with(|| (0, drawn.key.clone())).0 += 1;
            }
        }
    }
    boxes.extend(more.into_iter().map(|(column, (count, key))| DrawnBox {
        key,
        look: BoxLook::Task,
        title: more_words(count),
        left: wide * whole(column),
        width: wide,
        top: tall * whole(kept),
        height: tall,
        ..DrawnBox::default()
    }));
    (boxes, to_u32(shown))
}

/// "3 more".
fn more_words(count: usize) -> String {
    format!("{count} more")
}

/// The day `plan` is of, drawn at `now`: its keys are the day's rows'.
#[must_use]
pub fn day(snapshot: &Snapshot, plan: &Plan, now: &ZonedDateTime, style: TimeStyle) -> Drawing {
    let maker = Maker { snapshot, now, twelve_hour: style == TimeStyle::TwelveHour };
    let Ok(date) = plan.date.parse::<Date>() else { return Drawing::default() };
    let today = date == now.date();
    let key = |block: &PlanBlock| format!("block:{}", block.id);
    let free = plan.timeline.iter().filter_map(|item| match item {
        PlanItem::Free { start, minutes, .. } => {
            let from = minutes_of_day(start.parse::<Time>().ok()?);
            let minutes = i64::from(*minutes);
            Some(DrawnBox { key: format!("free:{start}"), look: BoxLook::Free, top: share(from, DAY), height: share(minutes, DAY), width: 1.0, start: small(from), end: small(from + minutes), ..DrawnBox::default() })
        }
        _ => None,
    });
    let mut boxes: Vec<DrawnBox> = free.collect();
    boxes.extend(maker.timed(&plan.blocks, date, (0.0, 1.0), &key));
    let over = plan
        .blocks
        .iter()
        .filter(|block| block.days.is_some())
        .map(|block| Over { from: 0, to: 0, drawn: DrawnBox { key: key(block), block: Some(block.id.clone()), title: block.title.clone(), swatch: block.swatch.clone(), emoji: block.emoji.clone(), today, ..DrawnBox::default() } })
        .collect();
    let (banner, banner_lines) = banner(over, 1);
    Drawing {
        shows: format!("day {date}"),
        lines: 24 * DAYS_LINES,
        open_at: maker.opens(today, &boxes),
        columns: Vec::new(),
        banner,
        banner_lines,
        marks: maker.hours(),
        now: today.then(|| DrawnNow { left: 0.0, width: 1.0, top: share(minutes_of_day(now.time()), DAY) }),
        boxes,
        over_touch_reader: over_touch_reader(snapshot),
        twelve_hour: maker.twelve_hour,
    }
}

fn over_touch_reader(snapshot: &Snapshot) -> bool {
    snapshot.settings.drawing == lumenna_core::model::Drawn::Always
}

/// "Mon".
fn short_weekday(day: Date) -> &'static str {
    lumenna_core::time::weekday_name(day.weekday()).get(..3).unwrap_or_default()
}

/// The `period` holding `day`, drawn at `now`: its keys are the rows' of [`crate::period::period`],
/// `rows`.
#[must_use]
pub fn period(snapshot: &Snapshot, period: Period, day: Date, rows: &Rows, now: &ZonedDateTime, style: TimeStyle) -> Drawing {
    let maker = Maker { snapshot, now, twelve_hour: style == TimeStyle::TwelveHour };
    let drawn = match period {
        Period::Week => maker.week(day),
        Period::Month | Period::Quarter => maker.grid(period, day),
        Period::Year => maker.year(day, rows),
    };
    let shows = format!("{} {}", period.as_str(), period.first(day, snapshot.settings.week_start));
    Drawing { shows, over_touch_reader: over_touch_reader(snapshot), twelve_hour: maker.twelve_hour, ..drawn }
}

impl Maker<'_> {
    fn week(&self, day: Date) -> Drawing {
        let days = Period::Week.days(day, self.snapshot.settings.week_start);
        let (agenda, _) = agenda(self.snapshot, &days, self.now);
        let today = self.now.date();
        let count = agenda.len().max(1);
        let width = 1.0 / whole(count);
        let left = |at: usize| width * whole(at);
        let mut boxes = Vec::new();
        let mut over: Vec<Over> = Vec::new();
        // Where each block of several days is in `over`, to go on through its next.
        let mut going_on: BTreeMap<String, usize> = BTreeMap::new();
        for (at, AgendaDay { date, blocks, .. }) in agenda.iter().enumerate() {
            let key = date.to_string();
            boxes.extend(self.timed(blocks, *date, (left(at), width), &|_| key.clone()));
            for block in blocks.iter().filter(|block| block.days.is_some()) {
                if let Some(before) = going_on.get(&block.id) {
                    over[*before].to = at;
                    continue;
                }
                going_on.insert(block.id.clone(), over.len());
                let drawn = DrawnBox { key: key.clone(), block: Some(block.id.clone()), title: block.title.clone(), swatch: block.swatch.clone(), emoji: block.emoji.clone(), ..DrawnBox::default() };
                over.push(Over { from: at, to: at, drawn });
            }
        }
        // Under the blocks, so that one of several days is never broken by them.
        for (at, AgendaDay { date, tasks, .. }) in agenda.iter().enumerate() {
            over.extend(tasks.iter().map(|task| {
                let DrawnLine { text, emoji, .. } = self.task_line(task);
                Over { from: at, to: at, drawn: DrawnBox { key: date.to_string(), look: BoxLook::Task, title: text, emoji, faded: *date < today, ..DrawnBox::default() } }
            }));
        }
        let (banner, banner_lines) = banner(over, count);
        let columns = agenda
            .iter()
            .enumerate()
            .map(|(at, AgendaDay { date, .. })| DrawnColumn {
                key: date.to_string(),
                title: format!("{} {}", short_weekday(*date), date.day()),
                left: left(at),
                width,
                today: *date == today,
                held: false,
            })
            .collect();
        let now = agenda.iter().position(|on| on.date == today).map(|at| DrawnNow { left: left(at), width, top: share(minutes_of_day(self.now.time()), DAY) });
        Drawing { lines: 24 * WEEKS_LINES, open_at: self.opens(now.is_some(), &boxes), columns, banner, banner_lines, marks: self.hours(), now, boxes, ..Drawing::default() }
    }

    /// A month's days or a quarter's, a week to a row.
    fn grid(&self, period: Period, day: Date) -> Drawing {
        let week_start = self.snapshot.settings.week_start;
        let within = period.days(day, week_start);
        let first = Period::Week.first(*within.start(), week_start);
        let month = period == Period::Month;
        // A quarter's weeks are its rows, whole; a month's days are, and no other's.
        let days = if month { within.clone() } else { first..=*Period::Week.days(*within.end(), week_start).end() };
        let (agenda, _) = agenda(self.snapshot, &days, self.now);
        let today = self.now.date();
        let weeks = first.until(*days.end()).map_or(1, |span| span.get_days() / 7 + 1);
        let weeks = usize::try_from(weeks).unwrap_or(1);
        let (wide, tall) = (1.0 / 7.0, 1.0 / whole(weeks));
        let place = |date: Date| usize::try_from(first.until(date).map_or(0, |span| span.get_days())).map_or((0, 0), |at| (at / 7, at % 7));
        let boxes: Vec<DrawnBox> = agenda
            .iter()
            .map(|AgendaDay { date, blocks, tasks }| {
                let (row, column) = place(*date);
                let held = blocks.len() + tasks.len();
                let mut lines = Vec::new();
                if month {
                    let block = |block: &PlanBlock| DrawnLine { text: block.title.clone(), swatch: block.swatch.clone(), emoji: block.emoji.clone() };
                    lines.extend(blocks.iter().map(block).chain(tasks.iter().map(|task| self.task_line(task))).take(if held > CELL { CELL - 1 } else { CELL }));
                    if held > lines.len() {
                        lines.push(DrawnLine { text: more_words(held - lines.len()), ..DrawnLine::default() });
                    }
                }
                let title = if !month && date.day() == 1 { format!("1 {}", month_words(*date).get(..3).unwrap_or_default()) } else { date.day().to_string() };
                DrawnBox {
                    key: crate::period::row_of(self.snapshot, period, *date),
                    look: BoxLook::Cell,
                    left: wide * whole(column),
                    top: tall * whole(row),
                    width: wide,
                    height: tall,
                    title,
                    detail: if month || held == 0 { String::new() } else { held.to_string() },
                    lines,
                    faded: !within.contains(date),
                    today: *date == today,
                    ..DrawnBox::default()
                }
            })
            .collect();
        let columns = lumenna_core::period::dates(&Period::Week.days(first, week_start))
            .enumerate()
            .map(|(at, date)| DrawnColumn { title: short_weekday(date).to_owned(), left: wide * whole(at), width: wide, ..DrawnColumn::default() })
            .collect();
        let marks = if self.snapshot.settings.week_numbers {
            (0..weeks)
                .filter_map(|row| {
                    let date = first.checked_add(jiff::Span::new().weeks(i64::try_from(row).ok()?)).ok()?;
                    Some(DrawnMark { top: tall * whole(row), title: week_number(date, week_start).to_string(), line: false })
                })
                .collect()
        } else {
            Vec::new()
        };
        Drawing { lines: to_u32(weeks) * if month { 6 } else { 2 }, open_at: on_today(&boxes), columns, marks, boxes, ..Drawing::default() }
    }

    /// A year's months, three to a row, each saying what its row does.
    fn year(&self, day: Date, rows: &Rows) -> Drawing {
        let days = Period::Year.days(day, self.snapshot.settings.week_start);
        let today = self.now.date();
        let boxes: Vec<DrawnBox> = rows
            .rows
            .iter()
            .enumerate()
            .map(|(at, row)| {
                let first = crate::period::day_of(&row.id).unwrap_or(*days.start());
                DrawnBox {
                    key: row.id.clone(),
                    look: BoxLook::Cell,
                    left: whole(at % 3) / 3.0,
                    top: whole(at / 3) / 4.0,
                    width: 1.0 / 3.0,
                    height: 0.25,
                    title: row.title.clone(),
                    detail: row.value.as_deref().and_then(|value| value.rsplit(", ").next()).unwrap_or_default().to_owned(),
                    today: (first.year(), first.month()) == (today.year(), today.month()),
                    faded: (first.year(), first.month()) < (today.year(), today.month()),
                    ..DrawnBox::default()
                }
            })
            .collect();
        Drawing { lines: 4 * 3, open_at: on_today(&boxes), boxes, ..Drawing::default() }
    }
}

/// Where a grid opens: on the row today is in, else at its top.
fn on_today(boxes: &[DrawnBox]) -> f32 {
    boxes.iter().find(|drawn| drawn.today).map_or(0.0, |today| today.top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, time};
    use lumenna_core::model::{BlockKind, Due, Project};
    use lumenna_core::order::OrderKey;

    fn now() -> ZonedDateTime {
        "2026-10-20T09:30:00[UTC]".parse().unwrap()
    }

    fn with(blocks: &[(&str, Date, i8, u32)]) -> Snapshot {
        let mut snapshot = Snapshot::default();
        for (title, day, hour, minutes) in blocks {
            let series = BlockSeries::one_off(*title, BlockKind::Work, *day, time(*hour, 0, 0, 0), *minutes).unwrap();
            snapshot.series.insert(series.id, series);
        }
        snapshot
    }

    fn drawn_day(snapshot: &Snapshot, on: Date) -> Drawing {
        day(snapshot, &crate::plan::plan(snapshot, on, &now()).unwrap(), &now(), TimeStyle::TwelveHour)
    }

    fn blocks(drawing: &Drawing) -> Vec<&DrawnBox> {
        drawing.boxes.iter().filter(|b| b.look == BoxLook::Block).collect()
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.000_1
    }

    #[test]
    fn a_day_is_drawn_to_scale_with_what_overlaps_beside_each_other() {
        let on = date(2026, 10, 20);
        let snapshot = with(&[("Write", on, 9, 120), ("Call", on, 10, 60), ("Lunch", on, 12, 60)]);
        let drawing = drawn_day(&snapshot, on);
        let drawn = blocks(&drawing);
        assert_eq!(drawn.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["Write", "Call", "Lunch"]);
        assert!(near(drawn[0].top, 9.0 / 24.0) && near(drawn[0].height, 2.0 / 24.0));
        assert_eq!(drawn.iter().map(|b| (b.left, b.width)).collect::<Vec<_>>(), [(0.0, 0.5), (0.5, 0.5), (0.0, 1.0)]);
        assert_eq!(drawn[0].detail, "9:00 AM to 11:00 AM");
        assert!(near(drawing.now.unwrap().top, 9.5 / 24.0));
        assert!(near(drawing.open_at, 8.5 / 24.0), "an hour before now");
        assert_eq!((drawing.marks.len(), drawing.marks[8].title.as_str()), (23, "9 AM"));
    }

    #[test]
    fn a_short_block_is_tall_enough_to_read_and_beside_what_it_is_drawn_over() {
        let on = date(2026, 10, 20);
        let mut snapshot = with(&[("Ring", on, 9, 5), ("Write", on, 9, 60)]);
        let write = snapshot.series.values_mut().find(|s| s.title == "Write").unwrap();
        write.start_time = time(9, 10, 0, 0);
        let drawing = drawn_day(&snapshot, on);
        let drawn = blocks(&drawing);
        assert!(near(drawn[0].height, 20.0 / 1440.0));
        assert_eq!((drawn[0].width, drawn[1].left), (0.5, 0.5));
    }

    #[test]
    fn every_box_is_within_the_drawing_whatever_the_day_holds() {
        let on = date(2026, 10, 20);
        let mut snapshot = with(&[("Late", on, 23, 180), ("Later", on, 23, 5), ("Long", on.yesterday().unwrap(), 20, 14 * 60)]);
        snapshot.series.values_mut().find(|s| s.title == "Late").unwrap().travel_mins = Some(90);
        snapshot.series.values_mut().find(|s| s.title == "Later").unwrap().start_time = time(23, 58, 0, 0);
        let on_day = drawn_day(&snapshot, on);
        let long = blocks(&on_day)[0];
        assert_eq!((long.title.as_str(), long.top, long.moves), ("Long", 0.0, false), "last night's, still under way");
        assert!(near(long.height, 10.0 / 24.0));
        for drawing in [on_day, period(&snapshot, Period::Week, on, &Rows::default(), &now(), TimeStyle::TwentyFourHour)] {
            for drawn in &drawing.boxes {
                for at in [drawn.left, drawn.top, drawn.left + drawn.width, drawn.top + drawn.height] {
                    assert!((-0.000_1..=1.000_1).contains(&at), "{drawn:?}");
                }
            }
        }
    }

    #[test]
    fn a_block_dragged_moves_and_stretches_by_five_minutes_within_its_day() {
        let on = date(2026, 10, 20);
        let mut snapshot = with(&[("Write", on, 9, 60)]);
        snapshot.series.values_mut().next().unwrap().start_time = time(9, 7, 0, 0);
        let drawing = drawn_day(&snapshot, on);
        let write = blocks(&drawing)[0].clone();
        let by = |minutes: f32| minutes / 1440.0;
        let at = |drawn: DrawnBox| (drawn.start, drawn.end - drawn.start);
        assert_eq!(at(dragged(&write, Grip::Whole, by(1.0), true)), (547, 60), "not far enough to be anywhere else");
        let moved = dragged(&write, Grip::Whole, by(64.0), true);
        assert_eq!((at(moved.clone()), moved.detail.as_str()), ((610, 60), "10:10 AM to 11:10 AM"));
        assert!(near(moved.top, 610.0 / 1440.0));
        assert_eq!(at(dragged(&write, Grip::End, by(29.0), true)), (547, 88), "ends at 10:35");
        assert_eq!(at(dragged(&write, Grip::End, by(-600.0), true)), (547, 5));
        assert_eq!(at(dragged(&write, Grip::Whole, by(-1440.0), true)), (0, 60));
        assert_eq!(at(dragged(&write, Grip::Whole, f32::NAN, true)), (547, 60));
        let theirs = DrawnBox { moves: false, stretches: false, ..write.clone() };
        assert_eq!(dragged(&theirs, Grip::Whole, by(60.0), true), theirs);
    }

    #[test]
    fn a_block_over_the_hour_the_clocks_change_lasts_as_long_as_it_does_and_ends_where_it_is_let_go_of() {
        let on = date(2026, 3, 8);
        let snapshot = with(&[("Night", on, 1, 90)]);
        let now: ZonedDateTime = "2026-03-07T09:30:00[America/New_York]".parse().unwrap();
        let plan = crate::plan::plan(&snapshot, on, &now).unwrap();
        let drawn = day(&snapshot, &plan, &now, TimeStyle::TwentyFourHour);
        let night = blocks(&drawn)[0];
        assert_eq!((night.start, night.end), (60, 210), "2:30 is 3:30");
        assert!(!night.moves && night.stretches, "elsewhere in the day it would end as long after as it lasts");
        let lasts = |end| lasting(&plan.blocks[0], end, now.time_zone());
        assert_eq!((lasts(night.end), lasts(240), lasts(115), lasts(60)), (Some(90), Some(120), Some(55), None));

        // From one o'clock to the half past one after it, and the other way on: that hour is there twice.
        let on = date(2026, 11, 1);
        let snapshot = with(&[("Night", on, 1, 90)]);
        let plan = crate::plan::plan(&snapshot, on, &now).unwrap();
        let lasts = |end| lasting(&plan.blocks[0], end, now.time_zone());
        assert_eq!((plan.blocks[0].end.as_deref(), lasts(95), lasts(90), lasts(125)), (Some("01:30"), Some(95), Some(90), Some(125)));
    }

    #[test]
    fn a_week_has_a_column_a_day_and_what_has_no_time_of_day_over_it() {
        let monday = date(2026, 10, 19);
        let mut snapshot = with(&[("Write", monday.tomorrow().unwrap(), 9, 60), ("Trip", monday, 0, 60)]);
        snapshot.series.values_mut().find(|s| s.title == "Trip").unwrap().days = Some(3);
        let inbox = Project::inbox();
        for title in ["a", "b", "c", "d"] {
            let mut task = Task::new(inbox.id, title, OrderKey::middle());
            task.due = Some(Due::on(monday));
            snapshot.tasks.insert(task.id, task);
        }
        let mut drawing = period(&snapshot, Period::Week, monday, &Rows::default(), &now(), TimeStyle::TwentyFourHour);
        assert_eq!(drawing.columns.iter().map(|c| c.title.as_str()).collect::<Vec<_>>()[..2], ["Mon 19", "Tue 20"]);
        assert!(drawing.columns[1].today);
        let write = blocks(&drawing)[0];
        assert_eq!((write.key.as_str(), near(write.left, 1.0 / 7.0)), ("2026-10-20", true));
        let trip = &drawing.banner[0];
        assert!(trip.title == "Trip" && near(trip.width, 3.0 / 7.0));
        assert_eq!(drawing.banner_lines, 4);
        assert_eq!(drawing.banner.last().unwrap().title, "2 more");
        drawing.hold("2026-10-20");
        assert!(drawing.columns[1].held && !drawing.boxes.iter().any(|b| b.held));
        assert!(blocks(&drawing)[0].taken, "its blocks a finger can drag");
    }

    #[test]
    fn a_month_is_a_grid_of_its_own_days_and_a_quarter_of_whole_weeks() {
        let on = date(2026, 10, 20);
        let mut snapshot = with(&[("a", on, 9, 5), ("b", on, 10, 5), ("c", on, 11, 5), ("d", on, 12, 5), ("e", on, 13, 5)]);
        snapshot.settings.week_numbers = true;
        let of = |which, snapshot: &Snapshot| period(snapshot, which, on, &crate::period::period(snapshot, which, on, &now()).unwrap(), &now(), TimeStyle::TwelveHour);
        let month = of(Period::Month, &snapshot);
        assert_eq!((month.boxes.len(), month.marks.len(), month.marks[0].title.as_str()), (31, 5, "40"));
        let first = &month.boxes[0];
        assert!(near(first.left, 3.0 / 7.0) && near(first.top, 0.0), "1 October is a Thursday");
        let today = month.boxes.iter().find(|b| b.today).unwrap();
        assert_eq!(today.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["a", "b", "c", "2 more"]);
        assert!(near(month.open_at, today.top) && today.top > 0.0, "it opens on today's week");
        let quarter = of(Period::Quarter, &snapshot);
        assert_eq!((quarter.boxes.len() % 7, quarter.boxes[0].faded, quarter.boxes[3].title.as_str()), (0, true, "1 Oct"));
        let keys: Vec<String> = crate::period::period(&snapshot, Period::Quarter, on, &now()).unwrap().rows.into_iter().map(|row| row.id).collect();
        assert!(quarter.boxes.iter().all(|b| keys.contains(&b.key)), "each stands for a row");
        let year = of(Period::Year, &snapshot);
        assert_eq!((year.boxes.len(), year.boxes[9].title.as_str(), year.boxes[9].detail.as_str()), (12, "October", "5 blocks"));
    }
}
