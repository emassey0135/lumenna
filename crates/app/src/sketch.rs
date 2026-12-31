//! What the core drew ([`Drawing`]) as rows of text, for a client whose canvas is one: Emacs, beside its
//! list. Every place in it is a cell of a monospaced font, so a block is a bar as many rows tall as it is
//! long, its name beside the bar's start.

use lumenna_records::drawing::{BoxLook, Drawing, DrawnBox, Grip, dragged};
use lumenna_records::types::Swatch;
use serde::Serialize;
use unicode_width::UnicodeWidthChar;

/// The fewest cells wide a drawing is made.
const LEAST: usize = 20;
/// Down the start of a block, and of the time it takes to get to one.
const BAR: char = '│';
const TRAVEL: char = '┊';
/// Along the top of a day of a grid, and where now is.
const EDGE: char = '─';
const NOW: char = '╌';

/// A drawing as text.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Sketch {
    /// What it is of (`Drawing::shows`): where it goes on to another it is scrolled to `open_at` again.
    pub shows: String,
    /// The titles of its columns, which stay put above it as it scrolls; none for a day or a year.
    pub titles: Option<SketchRow>,
    /// The row at the top as it opens.
    pub open_at: usize,
    /// Its rows, what has no time of day over the rest.
    pub rows: Vec<SketchRow>,
}

/// A row of a sketch.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SketchRow {
    /// What is written in it.
    pub text: String,
    /// What each part of that is, the rest being empty.
    pub parts: Vec<SketchPart>,
}

/// A part of a row, in characters of its text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SketchPart {
    /// Where it starts.
    pub start: usize,
    /// Where it ends.
    pub end: usize,
    /// What it is.
    #[serde(flatten)]
    pub ink: SketchInk,
}

/// What a part of a sketch is of.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SketchInk {
    /// How it is shown.
    pub look: SketchLook,
    /// The list's row it stands for; empty for none.
    pub key: String,
    /// Its colour, a bar's alone.
    pub swatch: Option<Swatch>,
    /// The block it is of, where that can be dragged ([`dropped`]).
    pub block: Option<String>,
}

/// How a part of a sketch is shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SketchLook {
    /// An hour, a week's number, a line of a grid: less than the rest.
    #[default]
    Quiet,
    /// A column's title.
    Column,
    /// What today's column or day is called.
    Today,
    /// The bar down the start of a block.
    Bar,
    /// What a block, a task or a day is called.
    Title,
    /// What is under that.
    Text,
    /// What is over already, or of the month beside.
    Faded,
    /// The line for now.
    Now,
}

/// The cells a sketch is made on.
struct Canvas {
    /// What is in each: a character with what combines with it, or nothing after one two cells wide.
    cells: Vec<Vec<(String, Option<usize>)>>,
    inks: Vec<SketchInk>,
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        Self { cells: vec![vec![(" ".to_owned(), None); width]; height], inks: Vec::new() }
    }

    fn ink(&mut self, look: SketchLook, key: &str, swatch: Option<&Swatch>) -> usize {
        self.inks.push(SketchInk { look, key: key.to_owned(), swatch: swatch.cloned(), block: None });
        self.inks.len() - 1
    }

    /// Of a box, whose block it carries.
    fn ink_of(&mut self, look: SketchLook, drawn: &DrawnBox, swatch: Option<&Swatch>) -> usize {
        let ink = self.ink(look, &drawn.key, swatch);
        self.inks[ink].block = drawn.block.clone().filter(|_| drawn.moves || drawn.stretches);
        ink
    }

    /// Writes `text` in `row` from `from` to before `to`, an ellipsis ending what does not fit.
    fn write(&mut self, row: usize, (from, to): (usize, usize), text: &str, ink: usize) {
        let Some(cells) = self.cells.get_mut(row) else { return };
        let to = to.min(cells.len());
        let whole = cells_of(text) <= to.saturating_sub(from);
        let end = if whole { to } else { to.saturating_sub(1) };
        let mut at = from;
        for character in text.chars().filter(|character| !character.is_control()) {
            let wide = character.width().unwrap_or(0);
            if wide == 0 {
                if at > from
                    && let Some(cell) = cells[from..at].iter_mut().rev().find(|(held, _)| !held.is_empty())
                {
                    cell.0.push(character);
                }
                continue;
            }
            if at + wide > end {
                break;
            }
            cells[at] = (character.to_string(), Some(ink));
            for after in &mut cells[at + 1..at + wide] {
                *after = (String::new(), Some(ink));
            }
            at += wide;
        }
        if !whole && at < to {
            cells[at] = ("…".to_owned(), Some(ink));
        }
    }

    /// Fills what is still empty of `row` from `from` to before `to`.
    fn fill(&mut self, row: usize, (from, to): (usize, usize), with: char, ink: usize) {
        let Some(cells) = self.cells.get_mut(row) else { return };
        let to = to.min(cells.len());
        for cell in cells[from.min(to)..to].iter_mut().filter(|(_, inked)| inked.is_none()) {
            *cell = (with.to_string(), Some(ink));
        }
    }

    /// Empties a box, so nothing under it shows between its words.
    fn clear(&mut self, rows: std::ops::Range<usize>, (from, to): (usize, usize), ink: usize) {
        for row in rows {
            let Some(cells) = self.cells.get_mut(row) else { return };
            let to = to.min(cells.len());
            cells[from.min(to)..to].fill((" ".to_owned(), Some(ink)));
        }
    }

    fn rows(self) -> Vec<SketchRow> {
        let Self { cells, inks } = self;
        cells
            .into_iter()
            .map(|cells| {
                let mut row = SketchRow::default();
                let mut at = 0;
                let mut last: Option<usize> = None;
                for (held, ink) in cells {
                    let long = held.chars().count();
                    if let Some(ink) = ink {
                        match row.parts.last_mut() {
                            Some(part) if last == Some(ink) => part.end = at + long,
                            _ => row.parts.push(SketchPart { start: at, end: at + long, ink: inks[ink].clone() }),
                        }
                    }
                    last = ink;
                    at += long;
                    row.text.push_str(&held);
                }
                row
            })
            .collect()
    }
}

/// How many cells wide `text` is.
fn cells_of(text: &str) -> usize {
    text.chars().filter(|character| !character.is_control()).map(|character| character.width().unwrap_or(0)).sum()
}

/// Which cell of `count` the share `at` of them is.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
fn cell(at: f32, count: usize) -> usize {
    ((at * count as f32).round().max(0.0) as usize).min(count)
}

/// Where on a canvas each thing of a drawing goes.
#[derive(Clone, Copy)]
struct Plan {
    width: usize,
    /// The marks' own cells at the start of each row.
    margin: usize,
    /// The rows of what has no time of day, and those of the rest under them.
    head: usize,
    body: usize,
}

impl Plan {
    fn of(drawing: &Drawing, width: usize) -> Self {
        // The widest mark, where now is said, and a space.
        let margin = drawing.marks.iter().map(|mark| cells_of(&mark.title)).max().map_or(0, |widest| widest + 2);
        let rows = |lines| usize::try_from(lines).unwrap_or(0);
        Self { width: width.max(LEAST), margin, head: rows(drawing.banner_lines), body: rows(drawing.lines) }
    }

    /// From which cell to before which what starts at the share `left` and is `wide` of the width goes.
    fn across(self, left: f32, wide: f32) -> (usize, usize) {
        let room = self.width - self.margin;
        (self.margin + cell(left, room), self.margin + cell(left + wide, room))
    }

    /// The rows of a box that has a time of day.
    fn down(self, drawn: &DrawnBox) -> std::ops::Range<usize> {
        let (from, to) = (cell(drawn.top, self.body), cell(drawn.top + drawn.height, self.body));
        // Every block is at least a row; the time it takes to get to one can be less.
        let to = if drawn.look == BoxLook::Travel { to } else { to.max(from + 1) };
        self.head + from..self.head + to
    }
}

/// `block` dragged from the row `row` of `drawing`'s sketch to the row `to`: by its last row its end is,
/// for another length, and by any other the whole of it. None where it is not in that row (it moved since
/// the person saw it there), cannot be dragged, or would be as it was.
#[must_use]
pub fn dropped(drawing: &Drawing, block: &str, row: usize, to: usize) -> Option<(Grip, DrawnBox)> {
    let plan = Plan::of(drawing, LEAST);
    let drawn = drawing.boxes.iter().find(|drawn| drawn.block.as_deref() == Some(block) && plan.down(drawn).contains(&row))?;
    let rows = plan.down(drawn);
    let grip = if drawn.stretches && rows.len() > 1 && row + 1 == rows.end { Grip::End } else { Grip::Whole };
    #[allow(clippy::cast_precision_loss)]
    let by = (to as f32 - row as f32) / plan.body.max(1) as f32;
    let moved = dragged(drawn, grip, by, true);
    ((moved.start, moved.end) != (drawn.start, drawn.end)).then_some((grip, moved))
}

/// `drawing` as text `width` cells wide.
#[must_use]
pub fn sketch(drawing: &Drawing, width: usize) -> Sketch {
    let plan = Plan::of(drawing, width);
    let Plan { width, margin, head, body } = plan;
    let across = |left: f32, wide: f32| plan.across(left, wide);
    let mut canvas = Canvas::new(width, head + body);

    let mut titles = Canvas::new(width, 1);
    for column in &drawing.columns {
        let ink = titles.ink(if column.today { SketchLook::Today } else { SketchLook::Column }, &column.key, None);
        let (from, to) = across(column.left, column.width);
        // From over the names under it, which start after a bar.
        titles.write(0, (from + 1, to), &column.title, ink);
    }
    for drawn in &drawing.banner {
        let from = cell(drawn.top, head);
        put(&mut canvas, drawn, from..from + 1, across(drawn.left, drawn.width));
    }
    let hour = canvas.ink(SketchLook::Quiet, "", None);
    for mark in &drawing.marks {
        canvas.write(head + cell(mark.top, body), (0, margin), &mark.title, hour);
    }
    for drawn in &drawing.boxes {
        put(&mut canvas, drawn, plan.down(drawn), across(drawn.left, drawn.width));
    }
    if let Some(now) = &drawing.now {
        let ink = canvas.ink(SketchLook::Now, "", None);
        let row = head + cell(now.top, body).min(body.saturating_sub(1));
        canvas.write(row, (margin.saturating_sub(2), margin.saturating_sub(1)), ">", ink);
        canvas.fill(row, across(now.left, now.width), NOW, ink);
    }
    let titles = if drawing.columns.is_empty() { None } else { titles.rows().pop() };
    // What has no time of day is seen as it opens where the day opens at its start.
    let open_at = if drawing.open_at > 0.0 { head + cell(drawing.open_at, body) } else { 0 };
    Sketch { shows: drawing.shows.clone(), titles, open_at, rows: canvas.rows() }
}

/// Puts one box on the canvas.
fn put(canvas: &mut Canvas, drawn: &DrawnBox, rows: std::ops::Range<usize>, (from, to): (usize, usize)) {
    if rows.is_empty() || from >= to || drawn.look == BoxLook::Free {
        return;
    }
    let looks = |look| if drawn.faded { SketchLook::Faded } else { look };
    let bar = canvas.ink_of(if drawn.look == BoxLook::Block { SketchLook::Bar } else { SketchLook::Quiet }, drawn, drawn.swatch.as_ref());
    if drawn.look == BoxLook::Travel {
        rows.for_each(|row| canvas.fill(row, (from, from + 1), TRAVEL, bar));
        return;
    }
    let text = canvas.ink_of(looks(SketchLook::Text), drawn, None);
    let title = canvas.ink_of(looks(if drawn.today && drawn.look == BoxLook::Cell { SketchLook::Today } else { SketchLook::Title }), drawn, None);
    canvas.clear(rows.clone(), (from, to), text);
    if drawn.look != BoxLook::Task {
        rows.clone().for_each(|row| canvas.write(row, (from, from + 1), &BAR.to_string(), bar));
    }
    let across = (from + 1, to);
    if drawn.look == BoxLook::Cell {
        let ends = (from + 1 + cells_of(&drawn.title)).min(to);
        canvas.write(rows.start, (ends, to), &EDGE.to_string().repeat(to - ends), bar);
    }
    // In one row its times go after its name, where there is room for both.
    let both = format!("{}, {}", drawn.title, drawn.detail);
    let one = rows.len() == 1 && !drawn.detail.is_empty() && cells_of(&both) <= to.saturating_sub(from + 1);
    canvas.write(rows.start, across, if one { &both } else { &drawn.title }, title);
    let under = std::iter::once(&drawn.detail).filter(|detail| !detail.is_empty()).chain(drawn.lines.iter().map(|line| &line.text));
    for (row, line) in rows.skip(1).zip(under) {
        canvas.write(row, across, line, text);
    }
}

#[cfg(test)]
mod tests {
    use lumenna_records::drawing::{DrawnColumn, DrawnLine, DrawnMark, DrawnNow};

    use super::*;

    fn texts(sketch: &Sketch) -> Vec<&str> {
        sketch.rows.iter().map(|row| row.text.trim_end()).collect()
    }

    fn block(title: &str, (left, width): (f32, f32), (top, height): (f32, f32)) -> DrawnBox {
        DrawnBox { key: format!("block:{title}"), title: title.to_owned(), detail: "9 to 10".to_owned(), left, width, top, height, ..DrawnBox::default() }
    }

    fn day(boxes: Vec<DrawnBox>) -> Drawing {
        let mark = |at: f32, title: &str| DrawnMark { top: at / 2.0, title: title.to_owned(), line: true };
        Drawing { shows: "day".to_owned(), lines: 8, open_at: 0.5, marks: vec![mark(0.0, "9 AM"), mark(1.0, "10 AM")], boxes, ..Drawing::default() }
    }

    #[test]
    fn a_block_is_a_bar_as_tall_as_it_is_long_with_what_overlaps_beside_it() {
        let mut report = block("Report", (0.0, 0.5), (0.0, 0.75));
        report.lines = vec![DrawnLine { text: "Draft the introduction".to_owned(), ..DrawnLine::default() }];
        let mut drawing = day(vec![report, block("Call", (0.5, 0.5), (0.5, 0.125))]);
        drawing.now = Some(DrawnNow { left: 0.0, width: 1.0, top: 0.8 });
        let sketch = sketch(&drawing, 37);
        assert_eq!(
            texts(&sketch),
            [
                "9 AM   │Report",
                "       │9 to 10",
                "       │Draft the int…",
                "       │",
                "10 AM  │              │Call, 9 to 10",
                "       │",
                "     > ╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌",
                "",
            ]
        );
        assert_eq!((sketch.titles, sketch.open_at), (None, 4));
        let call = sketch.rows[4].parts.iter().find(|part| part.ink.look == SketchLook::Title).expect("its name");
        assert_eq!(call.ink.key, "block:Call");
        assert_eq!(&sketch.rows[4].text.chars().collect::<String>().chars().skip(call.start).take(4).collect::<String>(), "Call");
    }

    #[test]
    fn a_block_dragged_by_its_last_row_is_as_long_as_that_goes_and_by_any_other_is_moved() {
        let mut report = DrawnBox { block: Some("a".to_owned()), moves: true, stretches: true, start: 540, end: 660, ..block("Report", (0.0, 1.0), (540.0 / 1440.0, 120.0 / 1440.0)) };
        // A whole day, two rows to an hour.
        let drawing = |report: &DrawnBox| Drawing { lines: 48, boxes: vec![report.clone()], ..Drawing::default() };
        let times = |drawing: &Drawing, row, to| dropped(drawing, "a", row, to).map(|(grip, moved)| (grip, moved.start, moved.end));
        assert_eq!(times(&drawing(&report), 18, 20), Some((Grip::Whole, 600, 720)));
        assert_eq!(times(&drawing(&report), 21, 23), Some((Grip::End, 540, 720)));
        assert_eq!((times(&drawing(&report), 18, 18), times(&drawing(&report), 30, 20)), (None, None));
        assert_eq!(dropped(&drawing(&report), "b", 18, 20), None, "another is there now");
        (report.moves, report.stretches) = (false, false);
        assert_eq!(times(&drawing(&report), 18, 20), None);
    }

    #[test]
    fn what_is_two_cells_wide_or_combines_with_the_letter_before_keeps_the_columns_true() {
        let wide = sketch(&day(vec![block("会議とそのほか", (0.0, 0.5), (0.0, 0.125)), block("Jose\u{301}", (0.5, 0.5), (0.0, 0.125))]), 27);
        // Ten cells for the first: a bar, four characters of two cells, and an ellipsis.
        assert_eq!(texts(&wide)[0], "9 AM   │会議とそ…│Jose\u{301}");
    }

    #[test]
    fn a_grids_days_have_an_edge_and_a_week_the_titles_of_its_days_over_what_has_no_time() {
        let day = |at: f32, title: &str| DrawnBox { key: title.to_owned(), look: BoxLook::Cell, title: title.to_owned(), left: at / 2.0, width: 0.5, height: 1.0, ..DrawnBox::default() };
        let month = sketch(&Drawing { lines: 2, boxes: vec![day(0.0, "30"), day(1.0, "31")], ..Drawing::default() }, 20);
        assert_eq!(texts(&month), ["│30───────│31───────", "│         │"]);

        let column = |at: f32, title: &str| DrawnColumn { key: title.to_owned(), title: title.to_owned(), left: at / 2.0, width: 0.5, ..DrawnColumn::default() };
        let trip = DrawnBox { title: "Trip".to_owned(), left: 0.5, width: 0.5, height: 1.0, ..DrawnBox::default() };
        let week = sketch(&Drawing { lines: 1, columns: vec![column(0.0, "Wed 30"), column(1.0, "Thu 31")], banner: vec![trip], banner_lines: 1, ..Drawing::default() }, 20);
        assert_eq!(week.titles.as_ref().map(|titles| titles.text.trim_end()), Some(" Wed 30    Thu 31"));
        assert_eq!(texts(&week), ["          │Trip", ""]);
    }
}
