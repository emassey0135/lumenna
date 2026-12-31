//! The page as a BRF file: braille laid out for an embosser, or for a display to read, in lines and
//! pages of the person's own size, translated by louis-rs.
//!
//! It is not the printed page made into braille but laid out as braille is: the title centred, a day's
//! heading at the fifth cell, a line to each thing with its time first and what runs over it indented
//! further than anything under it begins, and the page's number at the end of its last line. A month is a
//! grid of its dates, those with something on them marked, then what is on each.

use lumenna_core::model::BraillePage;
use lumenna_records::paper::{marked_days, nothing};
use louis::{Direction, TableProvider, Translator};

use crate::page::{Day, Entry, Month, Page};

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

/// A cell with nothing in it, and one with all six dots.
const BLANK: char = '\u{2800}';
const FULL: char = '\u{283f}';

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

struct Maker {
    words: Translated,
    sheets: Sheets,
}

/// `page` as a BRF file laid out as `size` says, within what a page may be.
#[must_use]
pub fn brf(page: &Page, size: BraillePage) -> Embossed {
    let within = |n: u32, taken: std::ops::RangeInclusive<u32>| n.clamp(*taken.start(), *taken.end()) as usize;
    let (cells, lines) = (within(size.cells, BraillePage::CELLS), within(size.lines, BraillePage::LINES));
    let mut maker = Maker { words: Translated::new(size.contracted), sheets: Sheets { cells, lines, pages: Vec::new() } };
    maker.page(page);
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

impl Maker {
    fn page(&mut self, page: &Page) {
        let title = self.words.cells(&page.title);
        let title = self.sheets.centred(&title);
        self.sheets.put(title, 1, 0);
        self.sheets.gap();
        self.line(&page.summary, 0);
        page.left_out.iter().for_each(|left_out| self.line(left_out, 0));
        if let [day] = page.days.as_slice() {
            self.sheets.gap();
            self.entries(Vec::new(), day);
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
        self.entries(heading, day);
    }

    /// What is on `day` under its `heading`, which stays with the first of it: it is never the last thing
    /// on a page.
    fn entries(&mut self, heading: Vec<String>, day: &Day) {
        // What runs over begins further in than anything of the day does.
        let over = if day.entries.iter().any(|entry| !entry.under.is_empty() || !entry.notes.trim().is_empty()) { 2 * IN } else { IN };
        let mut before = heading;
        if day.entries.is_empty() {
            let cells = self.words.cells(nothing());
            let together = before.len() + 1;
            before.extend(self.sheets.wrapped(&cells, 0, over));
            self.sheets.put(std::mem::take(&mut before), together, 0);
        }
        for entry in &day.entries {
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
