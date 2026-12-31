//! A day to scale for braille: which half hours each block's bar is beside, and where its name goes. How
//! it is put in cells is `braille.rs`'s.

use lumenna_core::time::clock_of_minutes;
use lumenna_records::drawing::lanes;

use crate::page::Entry;

/// The minutes of a line.
const STEP: i64 = 30;

/// A day's blocks, a line to each half hour from the first one's start to the last one's end.
pub struct Scale {
    /// When it is from and to, which says what the lines leave out, morning or afternoon: "9:00 AM to 5:00 PM".
    pub title: String,
    /// How many bars there are beside each other at most.
    pub bars: usize,
    /// Whether a block begins right under another's bar.
    pub under: bool,
    /// Whether a block starts between two lines.
    pub between: bool,
    /// Its lines.
    pub lines: Vec<Line>,
}

/// What of a bar is beside a line.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// None of one.
    Nothing,
    /// Some of one.
    Bar,
    /// The last of one that another begins right under, which would be felt as one bar.
    End,
}

/// Half an hour.
pub struct Line {
    /// When it begins, in as many characters whatever the hour, so that the bars are under each other: "09:00".
    pub time: String,
    /// What there is of each bar.
    pub bars: Vec<Part>,
    /// What the blocks that begin in it are called, those that do not begin with it after when they do:
    /// "9:45 AM, Read".
    pub names: Vec<String>,
}

/// The blocks among `entries` that have a time of day, to scale; none where none has.
pub fn scale(entries: &[Entry], twelve_hour: bool) -> Option<Scale> {
    struct Bar<'a> {
        entry: &'a Entry,
        from: i64,
        /// Its first line, and the one after its last, counted from midnight: every half hour it is in any of.
        lines: (i64, i64),
    }
    let mut bars: Vec<Bar> = entries
        .iter()
        .filter_map(|entry| {
            let (from, to) = entry.span?;
            let first = from.div_euclid(STEP);
            Some(Bar { entry, from, lines: (first, (to + STEP - 1).div_euclid(STEP).max(first + 1)) })
        })
        .collect();
    bars.sort_by_key(|bar| (bar.lines.0, -bar.lines.1));
    let spans: Vec<(i64, i64)> = bars.iter().map(|bar| bar.lines).collect();
    let lanes: Vec<usize> = lanes(&spans).into_iter().map(|(lane, _)| lane).collect();
    let (first, last) = (spans.iter().map(|span| span.0).min()?, spans.iter().map(|span| span.1).max()?);
    let count = lanes.iter().max()? + 1;
    let clock = |minutes: i64| clock_of_minutes(minutes, twelve_hour);
    let begins = |at: i64, lane: usize| spans.iter().zip(&lanes).any(|(span, of)| *of == lane && span.0 == at);
    let lines: Vec<Line> = (first..last).map(|at| {
        let time = clock(at * STEP);
        let time = time.split(' ').next().unwrap_or_default();
        let mut line = Line { time: format!("{time:0>5}"), bars: vec![Part::Nothing; count], names: Vec::new() };
        for (bar, lane) in bars.iter().zip(&lanes).filter(|(bar, _)| (bar.lines.0..bar.lines.1).contains(&at)) {
            line.bars[*lane] = if bar.lines.1 == at + 1 && begins(at + 1, *lane) { Part::End } else { Part::Bar };
            if bar.lines.0 == at {
                let title = &bar.entry.title;
                line.names.push(if bar.from == at * STEP { title.clone() } else { format!("{}, {title}", clock(bar.from)) });
            }
        }
        line
    }).collect();
    Some(Scale {
        title: format!("{} to {}", clock(first * STEP), clock(last * STEP)),
        bars: count,
        between: bars.iter().any(|bar| bar.from != bar.lines.0 * STEP),
        under: lines.iter().any(|line| line.bars.contains(&Part::End)),
        lines,
    })
}
