//! What the core drew ([`Drawing`]) painted, for an app linked as Rust that has a canvas and no more: the
//! GTK and Windows apps. Where every line, bar and word goes is worked out here, and what is under a
//! pointer; a [`Pen`] puts them on the platform's canvas, in its font and its colours.
//!
//! It is in two parts: what stays as the rest scrolls (the columns' titles and the banner), and what
//! scrolls. An app with views of its own (SwiftUI, Compose, a browser) lays the same record out in them.

use lumenna_records::drawing::{BoxLook, Drawing, DrawnBox, Grip};
use lumenna_records::types::Swatch;

/// How far from its end a block is taken by it, to be longer or shorter.
const END: f32 = 6.0;
/// The room beside a mark, and the corner of a block.
const ROOM: f32 = 6.0;
const CORNER: f32 = 4.0;

/// A place on a canvas, in its own units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    /// How far along its start is.
    pub left: f32,
    /// How far down its top is.
    pub top: f32,
    /// How wide it is.
    pub width: f32,
    /// How tall it is.
    pub height: f32,
}

impl Area {
    /// One from its corner and its size.
    pub fn new(left: f32, top: f32, width: f32, height: f32) -> Self {
        Self { left, top, width, height }
    }

    fn holds(&self, x: f32, y: f32) -> bool {
        (self.left..self.left + self.width).contains(&x) && (self.top..self.top + self.height).contains(&y)
    }
}

/// What something is painted in: the platform's colour for it, in its appearance now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ink<'a> {
    /// What is written.
    Text,
    /// Text that is less than the rest: an hour, a block that is over.
    Quiet,
    /// The lines of the hours and of a grid.
    Edge,
    /// Around the row in hand.
    Held,
    /// The line for now.
    Now,
    /// A palette's colour, or a quiet one for none, this much of it: 1 is all.
    Swatch(Option<&'a Swatch>, f32),
}

/// A platform's font, for what has to be known before anything is painted.
pub trait Ruler {
    /// How wide and how tall a line of `text` is.
    fn measure(&self, text: &str, bold: bool) -> (f32, f32);

    /// How many of the canvas's own units a pixel at the usual size is: more than one where the canvas
    /// is measured in a sharper screen's.
    fn unit(&self) -> f32 {
        1.0
    }
}

/// A platform's canvas.
pub trait Pen: Ruler {
    /// Writes one line of `text` from the start of `at`, whatever is past its width cut off: with an
    /// ellipsis where it `says_so`.
    fn write(&mut self, text: &str, bold: bool, at: Area, ink: Ink, says_so: bool);
    /// Fills `at`, its corners rounded by `corner`.
    fn fill(&mut self, at: Area, corner: f32, ink: Ink);
    /// Draws a border inside `at`.
    fn border(&mut self, at: Area, corner: f32, thick: f32, ink: Ink);
    /// Has only what is within `at` painted until [`Pen::unclip`].
    fn clip(&mut self, at: Area);
    /// Ends what the last [`Pen::clip`] began.
    fn unclip(&mut self);
}

/// How a drawing is laid out in a platform's font.
#[derive(Debug, Clone, Copy, Default)]
pub struct Page {
    /// How tall a line is.
    line: f32,
    /// How wide the marks are, the widest of them, with room either side.
    margin: f32,
    /// How tall the columns' titles are, where there are any.
    titles: f32,
    /// [`Ruler::unit`], which every line and gap is given in.
    unit: f32,
}

impl Page {
    /// `drawing` laid out in the font `ruler` measures.
    pub fn of(drawing: &Drawing, ruler: &impl Ruler) -> Self {
        let line = ruler.measure("9", false).1.max(1.0);
        let (unit, room) = (ruler.unit(), ROOM * ruler.unit());
        let widest = drawing.marks.iter().map(|mark| ruler.measure(&mark.title, false).0).fold(0.0, f32::max);
        Self {
            line,
            margin: if drawing.marks.is_empty() { 0.0 } else { widest + 2.0 * room },
            titles: if drawing.columns.is_empty() { 0.0 } else { line + room },
            unit,
        }
    }

    /// How tall what stays put is.
    pub fn head(&self, drawing: &Drawing) -> f32 {
        self.titles + 1.3 * self.line * drawing.banner_lines as f32
    }

    /// How tall what scrolls is at least.
    pub fn body(&self, drawing: &Drawing) -> f32 {
        self.line * drawing.lines as f32
    }

    /// Where a share of the space is, in one `width` by `height` with the marks' margin at its start.
    fn place(&self, (left, top, wide, tall): (f32, f32, f32, f32), width: f32, height: f32) -> Area {
        let across = (width - self.margin).max(0.0);
        Area::new(self.margin + left * across, top * height, wide * across, tall * height)
    }

    fn column(&self, (left, wide): (f32, f32), width: f32) -> Area {
        Area { height: self.titles, ..self.place((left, 0.0, wide, 0.0), width, 0.0) }
    }

    fn banner(&self, drawn: &DrawnBox, width: f32, height: f32) -> Area {
        let at = self.place((drawn.left, drawn.top, drawn.width, drawn.height), width, height - self.titles);
        Area { top: at.top + self.titles, ..at }
    }

    /// Where a box is: a block is never less tall than a line.
    fn boxed(&self, drawn: &DrawnBox, width: f32, height: f32) -> Area {
        let at = self.place((drawn.left, drawn.top, drawn.width, drawn.height), width, height);
        if drawn.look == BoxLook::Block { Area { height: at.height.max(self.line), ..at } } else { at }
    }

    /// The row that what is at a point of what stays put stands for.
    pub fn head_key(&self, drawing: &Drawing, (x, y): (f32, f32), (width, height): (f32, f32)) -> Option<String> {
        let column = drawing.columns.iter().find(|column| self.column((column.left, column.width), width).holds(x, y)).map(|column| &column.key);
        let banner = || drawing.banner.iter().rev().find(|drawn| self.banner(drawn, width, height).holds(x, y)).map(|drawn| &drawn.key);
        column.or_else(banner).filter(|key| !key.is_empty()).cloned()
    }

    /// The box at a point of what scrolls that stands for a row, by its place among them, and what is
    /// taken hold of there.
    pub fn box_at<'a>(&self, drawing: &'a Drawing, (x, y): (f32, f32), (width, height): (f32, f32)) -> Option<(usize, &'a DrawnBox, Grip)> {
        let here = |drawn: &DrawnBox| !drawn.key.is_empty() && self.boxed(drawn, width, height).holds(x, y);
        let (at, found) = drawing.boxes.iter().enumerate().rev().find(|(_, drawn)| here(drawn))?;
        let area = self.boxed(found, width, height);
        let end = found.stretches && area.top + area.height - y <= (END * self.unit).min(area.height / 3.0);
        Some((at, found, if end { Grip::End } else { Grip::Whole }))
    }

    /// Paints what stays put, over the whole of a canvas `width` by `height`.
    pub fn paint_head(&self, drawing: &Drawing, (width, height): (f32, f32), pen: &mut impl Pen) {
        for column in &drawing.columns {
            let at = self.column((column.left, column.width), width);
            // Its start where it is too narrow for all of it: a day's name before its number.
            let spare = at.width - pen.measure(&column.title, column.today).0;
            let inset = (spare / 2.0).max(self.unit);
            let title = Area::new(at.left + inset, at.top + ROOM * self.unit / 2.0, at.width - inset, self.line);
            pen.write(&column.title, column.today, title, Ink::Text, false);
            if column.held {
                pen.border(at, CORNER * self.unit, 3.0 * self.unit, Ink::Held);
            }
        }
        for drawn in &drawing.banner {
            self.paint_box(drawn, self.banner(drawn, width, height), pen);
        }
    }

    /// Paints what scrolls, over the whole of a canvas `width` by `height`, with `moved` where a box
    /// being dragged is now, by its place among them.
    pub fn paint_body(&self, drawing: &Drawing, (width, height): (f32, f32), moved: Option<&(usize, DrawnBox)>, pen: &mut impl Pen) {
        let (unit, room) = (self.unit, ROOM * self.unit);
        for mark in &drawing.marks {
            let wide = pen.measure(&mark.title, false).0;
            let at = mark.top * height;
            let top = if mark.line { at - self.line / 2.0 } else { at + unit };
            pen.write(&mark.title, false, Area::new(self.margin - room - wide, top, wide + room, self.line), Ink::Quiet, false);
            if mark.line {
                pen.fill(Area::new(self.margin, at, width - self.margin, unit), 0.0, Ink::Edge);
            }
        }
        for column in drawing.columns.iter().skip(1) {
            pen.fill(Area { width: unit, ..self.place((column.left, 0.0, 0.0, 1.0), width, height) }, 0.0, Ink::Edge);
        }
        for (at, drawn) in drawing.boxes.iter().enumerate() {
            if moved.is_none_or(|(moving, _)| *moving != at) {
                self.paint_box(drawn, self.boxed(drawn, width, height), pen);
            }
        }
        if let Some((_, drawn)) = moved {
            self.paint_box(drawn, self.boxed(drawn, width, height), pen);
        }
        if let Some(now) = &drawing.now {
            let at = self.place((now.left, now.top, now.width, 0.0), width, height);
            pen.fill(Area { top: at.top - unit, height: 2.0 * unit, ..at }, 0.0, Ink::Now);
        }
    }

    /// One box: a block filled lightly in its colour with a bar of it at its start, the way there
    /// faint, a day or a month of a grid by its edges.
    fn paint_box(&self, drawn: &DrawnBox, at: Area, pen: &mut impl Pen) {
        let swatch = drawn.swatch.as_ref();
        let (unit, corner) = (self.unit, CORNER * self.unit);
        match drawn.look {
            BoxLook::Block => {
                let inside = Area::new(at.left + unit / 2.0, at.top + unit / 2.0, at.width - unit, at.height - unit);
                pen.fill(inside, corner, Ink::Swatch(swatch, if drawn.faded { 0.1 } else { 0.22 }));
                pen.clip(Area { width: 4.0 * unit, ..at });
                pen.fill(inside, corner, Ink::Swatch(swatch, 1.0));
                pen.unclip();
            }
            BoxLook::Travel => pen.fill(Area { width: 2.0 * unit, ..at }, 0.0, Ink::Swatch(swatch, 0.5)),
            BoxLook::Cell if drawn.today => pen.border(at, 0.0, 2.0 * unit, Ink::Quiet),
            BoxLook::Cell => pen.border(at, 0.0, unit, Ink::Edge),
            BoxLook::Free | BoxLook::Task => {}
        }
        if !matches!(drawn.look, BoxLook::Free | BoxLook::Travel) {
            pen.clip(at);
            let left = if drawn.look == BoxLook::Block { 8.0 * unit } else { 4.0 * unit };
            let place = |row: usize, inset: f32| {
                let left = left + inset;
                Area::new(at.left + left, at.top + unit + row as f32 * self.line, (at.width - left - 2.0 * unit).max(0.0), self.line)
            };
            // What does not fit is cut off, never squeezed.
            let fits = |row: usize| unit + row as f32 * self.line < at.height;
            let ink = if drawn.faded { Ink::Quiet } else { Ink::Text };
            pen.write(&said(&drawn.title, drawn.emoji.as_deref()), drawn.look != BoxLook::Task, place(0, 0.0), ink, true);
            let mut row = 1;
            if !drawn.detail.is_empty() && fits(row) {
                pen.write(&drawn.detail, false, place(row, 0.0), ink, true);
                row += 1;
            }
            for line in &drawn.lines {
                if !fits(row) {
                    break;
                }
                let dot = if line.swatch.is_some() { 9.0 * unit } else { 0.0 };
                if line.swatch.is_some() {
                    let beside = place(row, 0.0);
                    let round = Area::new(beside.left, beside.top + self.line / 2.0 - 3.0 * unit, 6.0 * unit, 6.0 * unit);
                    pen.fill(round, 3.0 * unit, Ink::Swatch(line.swatch.as_ref(), 1.0));
                }
                pen.write(&said(&line.text, line.emoji.as_deref()), false, place(row, dot), ink, true);
                row += 1;
            }
            pen.unclip();
        }
        if drawn.held {
            pen.border(at, CORNER * self.unit, 3.0 * self.unit, Ink::Held);
        }
    }
}

/// A name with its emoji before it.
fn said(text: &str, emoji: Option<&str>) -> String {
    emoji.map_or_else(|| text.to_owned(), |emoji| format!("{emoji} {text}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenna_records::drawing::{DrawnColumn, DrawnMark};

    /// A canvas that writes down what is written on it: a letter is 10 wide and 20 tall.
    #[derive(Default)]
    struct Written(Vec<(String, Area)>);

    impl Ruler for Written {
        fn measure(&self, text: &str, _: bool) -> (f32, f32) {
            (10.0 * text.chars().count() as f32, 20.0)
        }
    }

    impl Pen for Written {
        fn write(&mut self, text: &str, _: bool, at: Area, _: Ink, _: bool) {
            self.0.push((text.to_owned(), at));
        }
        fn fill(&mut self, _: Area, _: f32, _: Ink) {}
        fn border(&mut self, _: Area, _: f32, _: f32, _: Ink) {}
        fn clip(&mut self, _: Area) {}
        fn unclip(&mut self) {}
    }

    fn block(key: &str, top: f32, height: f32) -> DrawnBox {
        DrawnBox {
            key: key.to_owned(),
            look: BoxLook::Block,
            top,
            width: 1.0,
            height,
            title: key.to_owned(),
            detail: "9:00".to_owned(),
            moves: true,
            stretches: true,
            ..DrawnBox::default()
        }
    }

    #[test]
    fn a_block_is_found_where_it_is_painted_its_end_apart_and_never_in_the_marks_margin() {
        let drawing = Drawing {
            marks: vec![DrawnMark { title: "9 AM".to_owned(), ..DrawnMark::default() }],
            boxes: vec![block("long", 0.1, 0.2), block("short", 0.5, 0.01)],
            ..Drawing::default()
        };
        let mut pen = Written::default();
        let page = Page::of(&drawing, &pen);
        let size = (452.0, 1000.0);
        let found = |x, y| page.box_at(&drawing, (x, y), size).map(|(at, drawn, grip)| (at, drawn.key.as_str(), grip));
        assert_eq!(found(100.0, 150.0), Some((0, "long", Grip::Whole)));
        assert_eq!(found(100.0, 297.0), Some((0, "long", Grip::End)));
        assert_eq!(found(51.0, 150.0), None, "beside it is the hours'");
        assert_eq!(found(100.0, 515.0), Some((1, "short", Grip::End)), "as tall as a line, however short");
        page.paint_body(&drawing, size, None, &mut pen);
        let words: Vec<&str> = pen.0.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(words, ["9 AM", "long", "9:00", "short"], "a line that does not fit is left out");
        assert_eq!(pen.0[1].1, Area::new(60.0, 101.0, 390.0, 20.0));
    }

    #[test]
    fn a_columns_title_is_in_its_middle_or_from_its_start_where_it_is_too_narrow() {
        let column = |title: &str, left| DrawnColumn { key: title.to_owned(), title: title.to_owned(), left, width: 0.5, ..DrawnColumn::default() };
        let drawing = Drawing { columns: vec![column("Mon", 0.0), column("Wednesday", 0.5)], ..Drawing::default() };
        let mut pen = Written::default();
        let page = Page::of(&drawing, &pen);
        page.paint_head(&drawing, (100.0, page.head(&drawing)), &mut pen);
        assert_eq!((pen.0[0].1.left, pen.0[1].1.left), (10.0, 51.0));
        assert_eq!(page.head_key(&drawing, (60.0, 5.0), (100.0, 26.0)).as_deref(), Some("Wednesday"));
    }
}
