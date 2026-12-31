//! The page as a BRF file: braille laid out for an embosser, or for a display to read, in lines and
//! pages of the person's own size, translated by louis-rs.
//!
//! It is not the printed page made into braille but laid out as braille is: the title centred, a day's
//! heading at the fifth cell, a line to each thing with its time first and what runs over it indented
//! further than anything under it begins, and the page's number at the end of its last line. A month is a
//! grid of its dates, those with something on them marked, then what is on each. A timeline is a day to
//! scale instead (`scale.rs`): a line to each half hour, its time, then a bar of full cells down the lines
//! each block lasts.

use lumenna_core::model::BraillePage;
use lumenna_records::paper::{marked_days, nothing, timeline_key, too_many_bars};
use louis::{Direction, TableProvider, Translator};

use crate::page::{Day, Entry, Month, Page};
use crate::scale::{Part, Scale, scale};

/// A file made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Embossed {
    /// What is in it: braille ASCII, each line ended by CR LF and each page by a form feed.
    pub brf: String,
    /// How many pages it has.
    pub pages: usize,
    /// How many characters no braille is known for here, each a question mark in it.
    pub unknown: usize,
}

/// The tables of those offered, as liblouis has them, by name.
const TABLES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/tables.rs"));

struct Offered;

impl TableProvider for Offered {
    fn table(&self, name: &str) -> Option<String> {
        TABLES.iter().find(|(offered, _)| *offered == name).map(|(_, text)| (*text).to_owned())
    }
}

/// A cell with nothing in it, one with all six dots, and one without the lowest two.
const BLANK: char = '\u{2800}';
const FULL: char = '\u{283f}';
const SHORT: char = '\u{281b}';

/// Words as braille cells, and how many characters it had none for.
struct Translated {
    translator: Translator,
    unknown: usize,
}

impl Translated {
    fn new(contracted: bool) -> Self {
        let table = if contracted { "en-ueb-g2.ctb" } else { "en-ueb-g1.ctb" };
        let translator = Translator::with_provider(&[table], Direction::Forward, &Offered).expect("the tables built in are read by the tests");
        Self { translator, unknown: 0 }
    }

    /// `text` in cells, words between blanks. Emoji are left out, as every line said leaves them, and
    /// anything else the table does not know is a question mark, once for a run of it.
    fn cells(&mut self, text: &str) -> String {
        let mut known = String::with_capacity(text.len());
        let mut missed = false;
        for c in text.chars() {
            let spoken = if c.is_whitespace() || c.is_control() { ' ' } else { c };
            if spoken.is_ascii() || self.knows(spoken) {
                known.push(spoken);
                missed = false;
            } else if c.is_alphanumeric() {
                self.unknown += 1;
                if !missed {
                    known.push('?');
                }
                missed = true;
            }
        }
        // What is left out leaves no blank before a comma.
        let words = known.split_whitespace().collect::<Vec<_>>().join(" ").replace(" ,", ",");
        self.translator.translate(&words)
    }

    /// Whether the table has `c`: one it has not comes out by its number, in cells of eight dots.
    fn knows(&self, c: char) -> bool {
        self.translator.translate(c.encode_utf8(&mut [0; 4])).chars().all(|cell| ascii(cell).is_some())
    }
}

/// The character braille ASCII has for a six-dot cell, by its dots.
fn ascii(cell: char) -> Option<char> {
    const ASCII: &[u8; 64] = b" A1B'K2L@CIF/MSP\"E3H9O6R^DJG>NTQ,*5<-U8V.%[$+X!&;:4\\0Z7(_?W]#Y)=";
    let dots = u32::from(cell).checked_sub(u32::from(BLANK))?;
    ASCII.get(usize::try_from(dots).ok()?).map(|&c| char::from(c))
}

/// The pages as they fill.
struct Sheets {
    /// Cells in a line.
    cells: usize,
    /// Lines on a page.
    lines: usize,
    /// The lines of each page, in cells.
    pages: Vec<Vec<String>>,
}

impl Sheets {
    /// How many lines of a page hold anything: the last is its number's.
    fn room(&self) -> usize {
        self.lines - 1
    }

    fn page(&mut self) -> &mut Vec<String> {
        if self.pages.is_empty() {
            self.pages.push(Vec::new());
        }
        self.pages.last_mut().expect("there is one")
    }

    /// How many lines are left on the page.
    fn left(&mut self) -> usize {
        self.room() - self.page().len()
    }

    /// `lines` on the page, going on to another where they do not fit: whole where a page can hold them
    /// all, with `with` more lines after them, and otherwise the first `together` on one.
    fn put(&mut self, lines: Vec<String>, together: usize, with: usize) {
        let whole = lines.len() + with;
        let least = if whole <= self.room() { whole } else { together.min(self.room()) };
        if least > self.left() {
            self.turn();
        }
        for line in lines {
            if self.left() == 0 {
                self.turn();
            }
            self.page().push(line);
        }
    }

    fn turn(&mut self) {
        self.pages.push(Vec::new());
    }

    /// A blank line, but at the top of a page or after another.
    fn gap(&mut self) {
        if self.left() > 0 && self.page().last().is_some_and(|line| !line.is_empty()) {
            self.page().push(String::new());
        }
    }

    /// `cells` in lines, the first begun after `first` blanks and the rest after `rest`.
    fn wrapped(&self, cells: &str, first: usize, rest: usize) -> Vec<String> {
        let blanks = |n: usize| String::from(BLANK).repeat(n);
        let mut lines = Vec::new();
        let (mut line, mut used, mut fresh) = (blanks(first), first, true);
        for word in cells.split(BLANK).filter(|word| !word.is_empty()) {
            let mut word: Vec<char> = word.chars().collect();
            if !fresh && used + 1 + word.len() > self.cells {
                lines.push(std::mem::replace(&mut line, blanks(rest)));
                (used, fresh) = (rest, true);
            }
            if !fresh {
                line.push(BLANK);
                used += 1;
            }
            // One longer than a line, an address, is cut where the line ends.
            while used + word.len() > self.cells {
                let after = word.split_off(self.cells - used);
                line.extend(word);
                lines.push(std::mem::replace(&mut line, blanks(rest)));
                (word, used) = (after, rest);
            }
            used += word.len();
            line.extend(word);
            fresh = false;
        }
        if !fresh {
            lines.push(line);
        }
        lines
    }

    /// `cells` centred, three blanks at least at each side.
    fn centred(&self, cells: &str) -> Vec<String> {
        let within = Sheets { cells: self.cells - 6, lines: self.lines, pages: Vec::new() };
        let centre = |line: String| format!("{}{line}", String::from(BLANK).repeat((self.cells - line.chars().count()) / 2));
        within.wrapped(cells, 0, 0).into_iter().map(centre).collect()
    }
}

/// How many cells further in than what it is under each thing begins.
const IN: usize = 2;
/// How many blanks a day's heading begins after.
const HEADING: usize = 4;
/// How many cells a day takes in a month's grid: its number, its mark, and one between.
const DATE: usize = 5;
/// How many cells a timeline leaves for names at least: with fewer, the day is a list.
const NAMES: usize = 6;

struct Maker {
    words: Translated,
    sheets: Sheets,
}

/// `page` as a BRF file laid out as `size` says, within what a page may be.
#[must_use]
pub fn brf(page: &Page, size: BraillePage) -> Embossed {
    made(size, |maker| maker.page(page))
}

/// The days of `page` to scale as a BRF file laid out as `size` says, a line to each half hour.
#[must_use]
pub fn timeline(page: &Page, size: BraillePage) -> Embossed {
    made(size, |maker| maker.timeline(page))
}

/// What `make` lays out in pages of `size`, each with its number.
fn made(size: BraillePage, make: impl FnOnce(&mut Maker)) -> Embossed {
    let within = |n: u32, taken: std::ops::RangeInclusive<u32>| n.clamp(*taken.start(), *taken.end()) as usize;
    let (cells, lines) = (within(size.cells, BraillePage::CELLS), within(size.lines, BraillePage::LINES));
    let mut maker = Maker { words: Translated::new(size.contracted), sheets: Sheets { cells, lines, pages: Vec::new() } };
    make(&mut maker);
    let pages = std::mem::take(&mut maker.sheets.pages);
    let mut brf = String::new();
    let count = pages.len();
    for (at, mut page) in pages.into_iter().enumerate() {
        let number = maker.words.cells(&(at + 1).to_string());
        page.resize(lines - 1, String::new());
        page.push(format!("{}{number}", String::from(BLANK).repeat(cells - number.chars().count())));
        for line in page {
            brf.extend(line.trim_end_matches(BLANK).chars().filter_map(ascii));
            brf.push_str("\r\n");
        }
        brf.push('\u{c}');
    }
    Embossed { brf, pages: count, unknown: maker.words.unknown }
}

/// A day's timeline in cells.
struct Scaled {
    lines: Vec<String>,
    /// Whether names run over onto lines of their own.
    over: bool,
}

/// A line of it, before it is put together.
struct Row {
    /// None for one names run over onto.
    time: String,
    bars: Vec<Part>,
    name: String,
}

impl Maker {
    /// The title, `summary` of what is under it, and what is left out.
    fn opening(&mut self, page: &Page, summary: &str) {
        let title = self.words.cells(&page.title);
        let title = self.sheets.centred(&title);
        self.sheets.put(title, 1, 0);
        self.sheets.gap();
        self.line(summary, 0);
        page.left_out.iter().for_each(|left_out| self.line(left_out, 0));
    }

    fn page(&mut self, page: &Page) {
        self.opening(page, &page.summary);
        if let [day] = page.days.as_slice() {
            self.sheets.gap();
            self.entries(Vec::new(), &day.entries);
        } else {
            page.days.iter().for_each(|day| self.day(Vec::new(), day));
        }
        for (at, month) in page.months.iter().enumerate() {
            // Each month of several on a page of its own, as on paper.
            if page.months.len() > 1 {
                if at > 0 {
                    self.sheets.turn();
                } else {
                    self.sheets.gap();
                }
                let heading = self.heading(&month.title);
                self.month(heading, month);
            } else {
                self.month(Vec::new(), month);
            }
        }
    }

    /// A line of its own, what runs over it two cells in.
    fn line(&mut self, text: &str, first: usize) {
        let cells = self.words.cells(text);
        let lines = self.sheets.wrapped(&cells, first, first + IN);
        self.sheets.put(lines, 1, 0);
    }

    /// A heading, at the fifth cell.
    fn heading(&mut self, text: &str) -> Vec<String> {
        let cells = self.words.cells(text);
        self.sheets.wrapped(&cells, HEADING, HEADING)
    }

    /// A day of several, under its heading, after what goes `before` it on its page.
    fn day(&mut self, before: Vec<String>, day: &Day) {
        self.sheets.gap();
        let mut heading = before;
        heading.extend(self.heading(&day.title));
        self.entries(heading, &day.entries);
    }

    /// The days of `page` to scale, how they are read before the first of them. No summary: a working day's
    /// bars then fit under that on one page.
    fn timeline(&mut self, page: &Page) {
        self.opening(page, "");
        let scales: Vec<Option<Scale>> = page.days.iter().map(|day| scale(&day.entries, page.twelve_hour)).collect();
        let drawn: Vec<Option<Scaled>> = scales.iter().map(|scale| self.scaled(scale.as_ref()?)).collect();
        let any = |is: &dyn Fn(&Scale, &Scaled) -> bool| scales.iter().zip(&drawn).any(|(scale, drawn)| scale.as_ref().zip(drawn.as_ref()).is_some_and(|(scale, drawn)| is(scale, drawn)));
        if any(&|_, _| true) {
            self.sheets.gap();
            self.line(&timeline_key(any(&|scale, _| scale.bars > 1), any(&|scale, _| scale.under), any(&|scale, _| scale.between), any(&|_, drawn| drawn.over)), 0);
        }
        for ((day, scale), drawn) in page.days.iter().zip(scales).zip(drawn) {
            self.sheets.gap();
            let mut heading = if page.days.len() > 1 { self.heading(&day.title) } else { Vec::new() };
            let (Some(scale), Some(drawn)) = (&scale, drawn) else {
                if scale.is_some() {
                    let cells = self.words.cells(&too_many_bars(self.sheets.cells));
                    heading.extend(self.sheets.wrapped(&cells, 0, IN));
                }
                self.entries(heading, &day.entries);
                continue;
            };
            // What has no time of day goes before the bars or after them, as in the list.
            let first = day.entries.iter().position(|entry| entry.span.is_some()).unwrap_or(0);
            let after: Vec<Entry> = day.entries[first..].iter().filter(|entry| entry.span.is_none()).cloned().collect();
            if first > 0 {
                self.entries(std::mem::take(&mut heading), &day.entries[..first]);
                self.sheets.gap();
            }
            let cells = self.words.cells(&scale.title);
            heading.extend(self.sheets.wrapped(&cells, 0, IN));
            let together = heading.len() + 1;
            heading.extend(drawn.lines);
            self.sheets.put(heading, together, 0);
            if !after.is_empty() {
                self.sheets.gap();
                self.entries(Vec::new(), &after);
            }
        }
    }

    /// `scale` in cells: each line its time, a cell for each bar in a column of its own, and the names
    /// that begin there, which run over beside the lines after it while those have none, and then onto lines
    /// with no time. None where the bars leave no room for names.
    fn scaled(&mut self, scale: &Scale) -> Option<Scaled> {
        let times: Vec<String> = scale.lines.iter().map(|line| self.words.cells(&line.time)).collect();
        let times_take = times.iter().map(|time| time.chars().count()).max()? + 1;
        let room = self.sheets.cells.checked_sub(times_take + 2 * scale.bars).filter(|room| *room >= NAMES)?;
        let column = Sheets { cells: room, lines: self.sheets.lines, pages: Vec::new() };
        let mut rows: Vec<Row> = Vec::new();
        // Names left over, onto lines of their own beside the bars of the line above, which end with the last.
        let run_over = |rows: &mut Vec<Row>, names: std::vec::IntoIter<String>| {
            for name in names {
                let Some(above) = rows.last_mut() else { return };
                let bars = above.bars.clone();
                above.bars.iter_mut().filter(|part| **part == Part::End).for_each(|part| *part = Part::Bar);
                rows.push(Row { time: String::new(), bars, name });
            }
        };
        let mut names = Vec::new().into_iter();
        for (line, time) in scale.lines.iter().zip(times) {
            if !line.names.is_empty() {
                let cells = self.words.cells(&line.names.join(", "));
                let begun = column.wrapped(&cells, 0, IN).into_iter();
                run_over(&mut rows, std::mem::replace(&mut names, begun));
            }
            rows.push(Row { time, bars: line.bars.clone(), name: names.next().unwrap_or_default() });
        }
        run_over(&mut rows, names);
        let over = rows.len() > scale.lines.len();
        let line = |row: Row| {
            let blanks = String::from(BLANK).repeat(times_take - row.time.chars().count());
            let cell = |part: &Part| match part {
                Part::Nothing => BLANK,
                Part::Bar => FULL,
                Part::End => SHORT,
            };
            let bars: String = row.bars.iter().flat_map(|part| [cell(part), BLANK]).collect();
            format!("{}{blanks}{bars}{}", row.time, row.name)
        };
        Some(Scaled { lines: rows.into_iter().map(line).collect(), over })
    }

    /// `entries`, what is on a day, under its `heading`, which stays with the first of it: it is never the last thing
    /// on a page.
    fn entries(&mut self, heading: Vec<String>, entries: &[Entry]) {
        // What runs over begins further in than anything of the day does.
        let over = if entries.iter().any(|entry| !entry.under.is_empty() || !entry.notes.trim().is_empty()) { 2 * IN } else { IN };
        let mut before = heading;
        if entries.is_empty() {
            let cells = self.words.cells(nothing());
            let together = before.len() + 1;
            before.extend(self.sheets.wrapped(&cells, 0, over));
            self.sheets.put(std::mem::take(&mut before), together, 0);
        }
        for entry in entries {
            self.entry(std::mem::take(&mut before), entry, 0, over);
        }
    }

    fn entry(&mut self, before: Vec<String>, entry: &Entry, first: usize, over: usize) {
        let cells = self.words.cells(&entry.line.text);
        let mut lines = before;
        let together = lines.len() + 1;
        lines.extend(self.sheets.wrapped(&cells, first, over));
        for line in entry.notes.lines().filter(|line| !line.trim().is_empty()) {
            let cells = self.words.cells(line);
            lines.extend(self.sheets.wrapped(&cells, first + IN, over));
        }
        self.sheets.put(lines, together, usize::from(!entry.under.is_empty()));
        for under in &entry.under {
            self.entry(Vec::new(), under, first + IN, over);
        }
    }

    /// A month under its `heading`, which has one only among others.
    fn month(&mut self, heading: Vec<String>, month: &Month) {
        let mut before = heading;
        if 7 * DATE <= self.sheets.cells {
            self.sheets.gap();
            let cells = self.words.cells(marked_days());
            before.extend(self.sheets.wrapped(&cells, 0, IN));
            before.push(String::new());
            // What is over the dates stays with the first week of them.
            let together = before.len() + 2;
            before.extend(self.grid(month));
            self.sheets.put(std::mem::take(&mut before), together, 0);
        } else if month.days.iter().all(|day| day.entries.is_empty()) {
            let cells = self.words.cells(nothing());
            before.extend(self.sheets.wrapped(&cells, 0, IN));
        }
        for day in month.days.iter().filter(|day| !day.entries.is_empty()) {
            self.day(std::mem::take(&mut before), day);
        }
        let together = before.len();
        self.sheets.put(before, together, 0);
    }

    /// The month's dates in weeks, each marked where something is on it, under its weekdays.
    fn grid(&mut self, month: &Month) -> Vec<String> {
        let row = |cells: Vec<String>| {
            let mut line = String::new();
            for cell in cells {
                line.push_str(&cell);
                line.extend(std::iter::repeat_n(BLANK, DATE.saturating_sub(cell.chars().count())));
            }
            line
        };
        let names = month.weekdays.iter().map(|day| self.words.cells(day.get(..3).unwrap_or(day))).collect();
        let mut lines = vec![row(names)];
        let days = month.days.iter().map(|day| {
            let number = self.words.cells(&day.date.day().to_string());
            if day.entries.is_empty() { number } else { format!("{number}{FULL}") }
        });
        let cells: Vec<String> = std::iter::repeat_n(String::new(), month.before).chain(days).collect();
        lines.extend(cells.chunks(7).map(|week| row(week.to_vec())));
        lines
    }
}
