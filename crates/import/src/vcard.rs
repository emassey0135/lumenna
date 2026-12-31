//! Reading contacts as address books hand them over, vCards (RFC 2426 and 6350), for the days to be
//! remembered in them and nothing else.

use jiff::civil::Date;

use crate::ics::{Line, Part};

/// A day of each year: the year it began in, where that is said, the month and the day.
pub type Yearly = (Option<i16>, i8, i8);

/// Somebody in an address book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    /// Their name.
    pub name: String,
    /// When they were born.
    pub birthday: Option<Yearly>,
    /// Their anniversary.
    pub anniversary: Option<Yearly>,
}

/// Those in `text`, one vCard after another.
#[must_use]
pub fn read_contacts(text: &str) -> Vec<Contact> {
    let day = |card: &Part, names: &[&str]| names.iter().find_map(|name| yearly(card.line(name)?));
    let cards = Part::read(text).parts;
    let read = |card: &Part| Contact {
        name: card.text("FN"),
        birthday: day(card, &["BDAY"]),
        // Before vCard 4 had one, each program had a name of its own for it.
        anniversary: day(card, &["ANNIVERSARY", "X-EVOLUTION-ANNIVERSARY", "X-ANNIVERSARY"]),
    };
    cards.iter().filter(|card| card.kind == "VCARD").map(read).collect()
}

/// The day `line` says: `1990-05-12`, `19900512`, or `--0512` where the year is not said. One with no day
/// (`1990-05`), or in words, is none.
fn yearly(line: &Line) -> Option<Yearly> {
    // What a person wrote in words is no day, whatever figures are in it.
    if line.param("VALUE").is_some_and(|kind| kind.eq_ignore_ascii_case("text")) {
        return None;
    }
    let said = line.value.trim().split(['T', 't', ' ']).next()?;
    if !said.chars().all(|char| char.is_ascii_digit() || char == '-') {
        return None;
    }
    let digits: String = said.chars().filter(char::is_ascii_digit).collect();
    let (year, rest) = match (said.starts_with("--"), digits.len()) {
        (true, 4) => (None, digits.as_str()),
        (false, 8) => (Some(digits[..4].parse::<i16>().ok()?), &digits[4..]),
        _ => return None,
    };
    let (month, day) = (rest[..2].parse().ok()?, rest[2..].parse().ok()?);
    // A leap year has every day there is.
    Date::new(year.unwrap_or(2000), month, day).ok()?;
    // Apple writes a year not known as one that it names beside it.
    let left_out = line.param("X-APPLE-OMIT-YEAR").and_then(|left_out| left_out.parse().ok());
    Some((year.filter(|year| Some(*year) != left_out), month, day))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_to_be_remembered_is_read_however_an_address_book_writes_it() {
        let day = |line: &str| read_contacts(&format!("BEGIN:VCARD\r\nFN:Kim\r\n{line}\r\nEND:VCARD\r\n")).remove(0).birthday;
        for whole in ["BDAY:1990-05-12", "BDAY;VALUE=date:19900512", "item1.BDAY:1990-05-12T00:00:00Z"] {
            assert_eq!(day(whole), Some((Some(1990), 5, 12)), "{whole}");
        }
        for yearless in ["BDAY:--0229", "BDAY:--02-29", "BDAY;X-APPLE-OMIT-YEAR=1604:1604-02-29"] {
            assert_eq!(day(yearless), Some((None, 2, 29)), "{yearless}");
        }
        for none in ["BDAY:1990", "BDAY:1990-05", "BDAY:---12", "BDAY;VALUE=text:circa 1800", "BDAY;VALUE=text:1990-05-12", "BDAY:1990-05-12?", "BDAY:1990-02-30", "BDAY:", "NOTE:x"] {
            assert_eq!(day(none), None, "{none}");
        }
    }

    #[test]
    fn each_card_is_somebody_and_a_long_name_is_one_line() {
        let text = "BEGIN:VCARD\nVERSION:3.0\nFN:Lee\\, Kim of a\n  long name\nX-EVOLUTION-ANNIVERSARY:2015-06-01\nEND:VCARD\nBEGIN:VCARD\nFN:Sam\nEND:VCARD\nBEGIN:VCALENDAR\nEND:VCALENDAR";
        let read = read_contacts(text);
        assert_eq!(read.iter().map(|contact| contact.name.as_str()).collect::<Vec<_>>(), ["Lee, Kim of a long name", "Sam"]);
        assert_eq!((read[0].anniversary, read[1].birthday), (Some((Some(2015), 6, 1)), None));
        assert!(read_contacts("no").is_empty());
    }
}
