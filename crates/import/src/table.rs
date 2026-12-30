//! Text as other apps write it, and the rows of a CSV: whatever its encoding, its separator and
//! what comes before its header.

use std::collections::BTreeSet;

use crate::{MOST_TASKS, Refusal};

/// The most fields a table is read with, those a short row lacks among them: a hundred for each task
/// there may be. Each takes memory with nothing in it, and a line of commas alone could ask for all
/// there is.
const MOST_FIELDS: usize = 100 * MOST_TASKS;

fn too_wide() -> Refusal {
    Refusal::new(format!("it is a table of more than {MOST_FIELDS} fields, the most Lumenna reads"))
}

/// What `bytes` say as text, and whether that was guessed: UTF-8 or UTF-16, or else what Windows'
/// older programs write (Excel's plain CSV), every byte of which is some letter.
pub(crate) fn text_of(bytes: &[u8]) -> Option<(String, bool)> {
    let wide = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|two| read(*two)).collect();
        String::from_utf16(&units).ok().map(|text| (text, false))
    };
    if let Some(rest) = bytes.strip_prefix(b"\xff\xfe") {
        return wide(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(b"\xfe\xff") {
        return wide(rest, u16::from_be_bytes);
    }
    // UTF-16 with nothing to say so: one of the first two letters' bytes is nothing.
    match bytes {
        [low, 0, _, 0, ..] if *low != 0 => return wide(bytes, u16::from_le_bytes),
        [0, low, 0, _, ..] if *low != 0 => return wide(bytes, u16::from_be_bytes),
        _ => {}
    }
    if bytes.contains(&0) {
        return None;
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Some((text.to_owned(), false));
    }
    Some((bytes.iter().map(|byte| windows_letter(*byte)).collect(), true))
}

/// The letter `byte` is in Windows' Western European encoding.
fn windows_letter(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—',
        '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9f => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// A CSV: its header and the rows under it, each as long as the header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Table {
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// Reads `text`, whose header is the first row `is_header` knows, by its place and what it holds (what is written before it, as
    /// TickTick's date and version, passed over), else the first row there is.
    pub(crate) fn read(text: &str, is_header: impl Fn(usize, &[String]) -> bool) -> Result<Self, Refusal> {
        let (text, told) = match text.split_once('\n') {
            // What Excel writes above a table whose separator is not the usual one.
            Some((first, rest)) if first.trim_end().len() == 5 && first.to_lowercase().starts_with("sep=") => (rest, first.chars().nth(4)),
            _ => (text, None),
        };
        let mut unknown = None;
        let separators: Vec<char> = told.map_or_else(|| usual_separators(text), |one| vec![one]);
        for separator in separators {
            let rows = rows_of(text, separator)?;
            let at = rows.iter().take(20).enumerate().position(|(at, row)| is_header(at, row));
            if at.is_some() || unknown.is_none() {
                let found = at.is_some();
                let table = Self::of(rows, at.unwrap_or(0))?;
                if found {
                    return Ok(table);
                }
                unknown = Some(table);
            }
        }
        Ok(unknown.unwrap_or(Self { header: Vec::new(), rows: Vec::new() }))
    }

    fn of(rows: Vec<Vec<String>>, header: usize) -> Result<Self, Refusal> {
        let mut rows = rows.into_iter().skip(header);
        let mut header: Vec<String> = rows.next().unwrap_or_default().iter().map(|name| name.trim().to_owned()).collect();
        let mut rows: Vec<Vec<String>> = rows.collect();
        // A row longer than its header has columns nobody named.
        let long = rows.iter().map(Vec::len).max().unwrap_or(0).max(header.len());
        if long.saturating_mul(rows.len()) > MOST_FIELDS {
            return Err(too_wide());
        }
        header.resize(long, String::new());
        for row in &mut rows {
            row.resize(long, String::new());
        }
        // Two of one name, however it is cased, or of none, are told apart by their place.
        let mut names = BTreeSet::new();
        for (at, name) in header.iter_mut().enumerate() {
            if name.is_empty() {
                *name = format!("Column {}", at + 1);
            }
            while !names.insert(name.to_lowercase()) {
                *name = format!("{name} {}", at + 1);
            }
        }
        Ok(Self { header, rows })
    }

    /// Which column is called `name`, however it is cased.
    pub(crate) fn column(&self, name: &str) -> Option<usize> {
        self.header.iter().position(|column| column.to_lowercase() == name.to_lowercase())
    }

    /// What `row` has in the column called `name`, trimmed: nothing where there is none.
    pub(crate) fn at<'a>(&self, row: &'a [String], name: &str) -> &'a str {
        self.column(name).and_then(|at| row.get(at)).map_or("", |text| text.trim())
    }
}

/// What separates the columns of `text`, the likeliest first: whichever its first line has most of,
/// quoted parts apart.
fn usual_separators(text: &str) -> Vec<char> {
    let mut quoted = false;
    // Where it has as many of two, the comma is the likelier to be part of a name.
    let mut counts = [(';', 0), ('\t', 0), (',', 0)];
    for letter in text.trim_start().chars() {
        match letter {
            '"' => quoted = !quoted,
            '\n' | '\r' if !quoted => break,
            _ if quoted => {}
            _ => {
                if let Some((_, count)) = counts.iter_mut().find(|(separator, _)| *separator == letter) {
                    *count += 1;
                }
            }
        }
    }
    counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    counts.map(|(separator, _)| separator).to_vec()
}

/// The rows of `text`, those with nothing in them left out. A field in quotation marks holds
/// whatever is between them, line breaks among it, a mark in it written twice.
fn rows_of(text: &str, separator: char) -> Result<Vec<Vec<String>>, Refusal> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut fields = 0;
    let mut field = String::new();
    let mut letters = text.chars().peekable();
    let (mut line, mut opened) = (1, None);
    while let Some(letter) = letters.next() {
        line += usize::from(letter == '\n');
        if opened.is_some() {
            match letter {
                '"' if letters.peek() == Some(&'"') => {
                    letters.next();
                    field.push('"');
                }
                '"' => opened = None,
                _ => field.push(letter),
            }
            continue;
        }
        match letter {
            '"' if field.trim().is_empty() => {
                field.clear();
                opened = Some(line);
            }
            '\r' if letters.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut field));
                let row = std::mem::take(&mut row);
                // One with nothing in it, of which a spreadsheet may write thousands, is none.
                if row.iter().any(|field| !field.trim().is_empty()) {
                    fields += row.len();
                    if fields > MOST_FIELDS {
                        return Err(too_wide());
                    }
                    rows.push(row);
                }
            }
            _ if letter == separator => {
                row.push(std::mem::take(&mut field));
                if fields + row.len() > MOST_FIELDS {
                    return Err(too_wide());
                }
            }
            _ => field.push(letter),
        }
    }
    if let Some(line) = opened {
        return Err(Refusal::new(format!("line {line} opens a quotation mark that is never closed, so the rest of the file cannot be read")));
    }
    row.push(field);
    rows.push(row);
    rows.retain(|row| row.iter().any(|field| !field.trim().is_empty()));
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(text: &str) -> Table {
        Table::read(text, |_, _| false).unwrap()
    }

    #[test]
    fn a_table_is_read_whatever_separates_its_columns_and_whatever_a_field_holds() {
        let expected = Table {
            header: vec!["Title".to_owned(), "Notes".to_owned()],
            rows: vec![vec!["Say \"hello\"".to_owned(), "one\r\ntwo".to_owned()], vec!["Plain".to_owned(), String::new()]],
        };
        for separator in [",", ";", "\t"] {
            let text = format!("Title{separator}Notes\r\n\"Say \"\"hello\"\"\"{separator}\"one\r\ntwo\"\r\n\r\nPlain\r\n");
            assert_eq!(table(&text), expected, "{separator:?}");
        }
        assert_eq!(table("sep=;\r\nTitle;Notes\r\n\"a,b\";c").rows, [["a,b", "c"]]);
        assert_eq!(table("Title;Notes, all\rBuy;x").header, ["Title", "Notes, all"]);
    }

    #[test]
    fn columns_with_no_name_or_the_same_one_are_told_apart() {
        assert_eq!(table("Title,,Tag,tag\na,b,c,d,e").header, ["Title", "Column 2", "Tag", "tag 4", "Column 5"]);
        assert_eq!(table("Tag 2,Tag,TAG,Tag 3").header, ["Tag 2", "Tag", "TAG 3", "Tag 3 4"]);
    }

    #[test]
    fn a_table_wider_than_any_task_list_is_refused_before_it_takes_memory() {
        let commas = ",".repeat(MOST_FIELDS + 1);
        // One wide row makes every other as wide.
        let wide = format!("Title,Notes\n{}x\n{}", ",".repeat(MOST_FIELDS / 100), "Buy\n".repeat(200));
        // Rows of one field each, with nothing to separate.
        let long = "x\n".repeat(MOST_FIELDS + 1);
        assert!(rows_of(&long, ',').is_err());
        for text in [commas, wide, long] {
            assert!(Table::read(&text, |_, _| false).is_err_and(|refused| refused.to_string().contains("fields")));
        }
    }

    #[test]
    fn a_quotation_mark_never_closed_is_refused_with_its_line() {
        let refused = Table::read("Title\nOne\n\"Two\nThree", |_, _| false).unwrap_err();
        assert!(refused.to_string().contains("line 3"), "{refused}");
    }

    #[test]
    fn text_is_read_in_every_encoding_spreadsheets_write() {
        let wide: Vec<u8> = "Café".encode_utf16().flat_map(u16::to_le_bytes).collect();
        for (bytes, guessed) in [
            ("Café".as_bytes().to_vec(), false),
            (["\u{feff}Café".as_bytes()].concat(), false),
            ([b"\xff\xfe".to_vec(), wide.clone()].concat(), false),
            (wide, false),
            (["\u{feff}", "Café"].concat().encode_utf16().flat_map(u16::to_be_bytes).collect(), false),
            (b"Caf\xe9".to_vec(), true),
        ] {
            assert_eq!(text_of(&bytes), Some(("Café".to_owned(), guessed)), "{bytes:?}");
        }
        assert_eq!(text_of(b"\x89PNG\0\0\0\x0d"), None);
    }
}
