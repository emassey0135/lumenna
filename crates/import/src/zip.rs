//! Just enough of the ZIP format to read the files another app put in one: stored or deflated,
//! never encrypted, and never more than [`LARGEST`](crate::LARGEST) of them unpacked, however little
//! they are packed into.

use std::io::Read;

use crate::{LARGEST, Refusal};

/// The most files looked at in one.
const MOST_FILES: usize = 10_000;

/// One file in a ZIP.
#[derive(Debug)]
pub(crate) struct Entry {
    /// Its path in the ZIP: "Takeout/Tasks/Tasks.json".
    pub path: String,
    locked: bool,
    method: u16,
    crc: u32,
    packed: usize,
    header: usize,
}

/// A ZIP's files, from its directory at the end.
pub(crate) struct Zip<'a> {
    bytes: &'a [u8],
    /// Its files, in its order.
    pub entries: Vec<Entry>,
    /// How much more may be unpacked.
    left: usize,
}

/// Whether `bytes` are a ZIP's.
pub(crate) fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06")
}

fn number(bytes: &[u8], at: usize, long: usize) -> Option<usize> {
    let part = bytes.get(at..at.checked_add(long)?)?;
    Some(part.iter().rev().fold(0, |sum, byte| sum << 8 | usize::from(*byte)))
}

fn damaged() -> Refusal {
    Refusal::new("this ZIP file is damaged, or of a kind that cannot be read here")
}

impl<'a> Zip<'a> {
    pub(crate) fn open(bytes: &'a [u8]) -> Result<Self, Refusal> {
        // The directory's own end is the last thing in the file, but for a comment of at most 64 KiB.
        let from = bytes.len().saturating_sub(22 + 0xffff);
        let end = bytes[from..].windows(4).rposition(|four| four == b"PK\x05\x06").ok_or_else(damaged)? + from;
        number(bytes, end + 20, 2).ok_or_else(damaged)?;
        let count = number(bytes, end + 10, 2).ok_or_else(damaged)?;
        let mut at = number(bytes, end + 16, 4).ok_or_else(damaged)?;
        if count > MOST_FILES {
            return Err(Refusal::new("this ZIP file holds more files than Lumenna looks through"));
        }
        let mut entries = Vec::new();
        for _ in 0..count {
            let entry = Self::entry(bytes, &mut at).ok_or_else(damaged)?;
            if !entry.path.ends_with('/') {
                entries.push(entry);
            }
        }
        Ok(Self { bytes, entries, left: LARGEST })
    }

    fn entry(bytes: &[u8], at: &mut usize) -> Option<Entry> {
        if bytes.get(*at..at.checked_add(46)?)?.get(..4)? != b"PK\x01\x02" {
            return None;
        }
        let (name, extra, comment) = (number(bytes, *at + 28, 2)?, number(bytes, *at + 30, 2)?, number(bytes, *at + 32, 2)?);
        let entry = Entry {
            path: String::from_utf8_lossy(bytes.get(*at + 46..(*at + 46).checked_add(name)?)?).into_owned(),
            locked: number(bytes, *at + 8, 2)? & 1 == 1,
            method: u16::try_from(number(bytes, *at + 10, 2)?).ok()?,
            crc: u32::try_from(number(bytes, *at + 16, 4)?).ok()?,
            packed: number(bytes, *at + 20, 4)?,
            header: number(bytes, *at + 42, 4)?,
        };
        *at = at.checked_add(46 + name + extra + comment)?;
        Some(entry)
    }

    /// What the file `at` in [`entries`](Self::entries) holds.
    pub(crate) fn read(&mut self, at: usize) -> Result<Vec<u8>, Refusal> {
        let entry = &self.entries[at];
        if entry.locked {
            return Err(Refusal::new("this ZIP file is locked with a password: unpack it first"));
        }
        let start = (|| {
            let (name, extra) = (number(self.bytes, entry.header.checked_add(26)?, 2)?, number(self.bytes, entry.header.checked_add(28)?, 2)?);
            entry.header.checked_add(30 + name + extra)
        })();
        let packed = start.and_then(|start| self.bytes.get(start..start.checked_add(entry.packed)?)).ok_or_else(damaged)?;
        let mut held = Vec::new();
        // One byte more than there is room for says there is more.
        let room = self.left as u64 + 1;
        match entry.method {
            0 => packed.take(room).read_to_end(&mut held),
            8 => flate2::read::DeflateDecoder::new(packed).take(room).read_to_end(&mut held),
            _ => return Err(damaged()),
        }
        .map_err(|_| damaged())?;
        if held.len() > self.left {
            return Err(crate::too_big());
        }
        let mut sum = flate2::Crc::new();
        sum.update(&held);
        if sum.sum() != entry.crc {
            return Err(damaged());
        }
        self.left -= held.len();
        Ok(held)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use super::*;

    /// A ZIP of `files`, deflated.
    pub(crate) fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
        let le = |n: usize, long: usize| n.to_le_bytes()[..long].to_vec();
        let (mut out, mut directory) = (Vec::new(), Vec::new());
        for (name, holds) in files {
            let mut packer = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            packer.write_all(holds).unwrap();
            let packed = packer.finish().unwrap();
            let mut sum = flate2::Crc::new();
            sum.update(holds);
            let about = [le(8, 2), le(0, 4), sum.sum().to_le_bytes().to_vec(), le(packed.len(), 4), le(holds.len(), 4), le(name.len(), 2), le(0, 2)].concat();
            directory.extend([b"PK\x01\x02".to_vec(), le(20, 2), le(20, 2), le(0, 2), about.clone(), le(0, 10 - 2), le(0, 2), le(out.len(), 4), name.as_bytes().to_vec()].concat());
            out.extend([b"PK\x03\x04".to_vec(), le(20, 2), le(0, 2), about, name.as_bytes().to_vec(), packed].concat());
        }
        let at = out.len();
        out.extend(&directory);
        out.extend([b"PK\x05\x06".to_vec(), le(0, 4), le(files.len(), 2), le(files.len(), 2), le(directory.len(), 4), le(at, 4), le(0, 2)].concat());
        out
    }

    #[test]
    fn a_zip_gives_back_what_was_put_in_it() {
        let made = zipped(&[("Work.csv", b"one"), ("folder/Home.csv", "two\n".repeat(500).as_bytes())]);
        let mut zip = Zip::open(&made).unwrap();
        assert_eq!(zip.entries.iter().map(|entry| entry.path.as_str()).collect::<Vec<_>>(), ["Work.csv", "folder/Home.csv"]);
        assert_eq!(zip.read(0).unwrap(), b"one");
        assert_eq!(zip.read(1).unwrap(), "two\n".repeat(500).as_bytes());
    }

    #[test]
    fn a_zip_that_unpacks_to_far_more_than_it_is_is_refused() {
        let made = zipped(&[("One.csv", &[b'a'; 600]), ("Two.csv", &[b'a'; 600]), ("Three.csv", &[b'a'; 6000])]);
        assert!(made.len() < 1000);
        let limited = || Zip { left: 1000, ..Zip::open(&made).unwrap() };
        assert_eq!(limited().read(2).unwrap_err(), crate::too_big());
        // Nor many that are each small enough.
        let mut zip = limited();
        zip.read(0).unwrap();
        assert_eq!(zip.read(1).unwrap_err(), crate::too_big());
        assert_eq!(Zip::open(&made).unwrap().left, LARGEST);
    }

    #[test]
    fn a_zip_cut_short_or_changed_is_refused_and_never_a_panic() {
        let whole = zipped(&[("Work.csv", b"one two three")]);
        for end in 0..whole.len() {
            assert!(Zip::open(&whole[..end]).is_err());
        }
        for at in 0..whole.len() {
            let mut changed = whole.clone();
            changed[at] ^= 0xff;
            if let Ok(mut zip) = Zip::open(&changed) {
                for entry in 0..zip.entries.len() {
                    let _ = zip.read(entry);
                }
            }
        }
    }
}
