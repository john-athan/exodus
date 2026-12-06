//! The `SYSTEM` node of a dataset's attribute record: a copy of the column's labels.
//!
//! The first raw record after a dataset's value blob is an attribute tree (see
//! [`crate::opju_strings`] for its `_MSER_STRINGS_PSET` node). Its `SYSTEM` node is the name
//! with its length byte (`0b "SYSTEM"`), then `03 00 8e 02 01`, then entries in rising tag
//! order: `<varint tag> <u8 type> <value>`, ended by tag 0. Type 3 is a string (`<varint n>
//! <n bytes>`, UTF-8), type 6 a list of strings (`<varint count>`, then each as type 3). Tags
//! seen: 0x126 long name, 0x128 units, 0x12A comments, 0x130 short name, 0x148 book name,
//! 0x14A book long name, 0x14C sheet name, 0x132 the user parameter rows `D1`, `D2`, ...
//! (type 6; `22828403__Solubility Data.opju` `Book1BAAHN_B` "PBI-G M1", `=max(B300:B1400)`).
//! Other types (4 after 0x162) end the reading.
//!
//! Over the public corpus, of the 2 432 windowed columns with labels in both places, 2 423
//! agree and 9 differ (the node is a stale copy there: `22937353__AchE_docking.opju`
//! `Book15_A` "Wavelenght" where the column says "Wavelength"), so a windowed column keeps
//! the labels of its own label record. A dataset with no window has no other record of its
//! labels: 2 727 such datasets in 36 files carry them only here
//! (`24688792__TGA_DTG_with_KOH.opju` `Book5A_C`: "DTG", "[\g(m)V/mg]", comments "P0",
//! which the thumbnail of Graph13 shows as y title and legend).

use crate::blob::varint;

const NAME: &[u8] = b"\x0bSYSTEM\x03\x00\x8e\x02\x01";
const LONG_NAME: u64 = 0x126;
const UNITS: u64 = 0x128;
const COMMENTS: u64 = 0x12A;
const USER_PARAMS: u64 = 0x132;
/// A column keeps at most this many user parameter rows from its node.
const MAX_PARAMS: usize = 256;

/// Long name, units and comments of a column, as its `SYSTEM` node stores them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Labels {
    pub long_name: String,
    pub units: String,
    pub comments: String,
}

impl Labels {
    pub fn is_empty(&self) -> bool {
        self.long_name.is_empty() && self.units.is_empty() && self.comments.is_empty()
    }
}

/// The labels of the first record holding a `SYSTEM` node with any of them, or `None`.
pub(crate) fn labels(records: &[&[u8]]) -> Option<Labels> {
    records
        .iter()
        .filter_map(|r| parse(r))
        .find(|l| !l.is_empty())
}

/// The user parameter rows of a column (Origin's `D1`, `D2`, ...: tag 0x132, a list of
/// strings; the module header's "free text"), from the first record with a `SYSTEM` node that has them. A row may hold a
/// formula: `22828403__Solubility Data.opju` `Book1BAAHN_B` stores "PBI-G M1" and
/// `=max(B300:B1400)`, which the cell formulas of its `Calibration` sheet read as `B[D2]`.
pub(crate) fn user_params(records: &[&[u8]]) -> Vec<String> {
    records
        .iter()
        .find_map(|r| {
            let mut i = r.windows(NAME.len()).position(|w| w == NAME)? + NAME.len();
            loop {
                let (tag, j) = varint(r, i)?;
                if tag == 0 || tag > USER_PARAMS {
                    return None;
                }
                match *r.get(j)? {
                    3 => i = string(r, j + 1)?.1,
                    6 => {
                        let (count, mut q) = varint(r, j + 1)?;
                        if count > (r.len() - q.min(r.len())) as u64 {
                            return None;
                        }
                        let mut out = Vec::new();
                        for _ in 0..count {
                            let (s, next) = string(r, q)?;
                            if out.len() < MAX_PARAMS {
                                out.push(String::from_utf8_lossy(s).into_owned());
                            }
                            q = next;
                        }
                        if tag == USER_PARAMS {
                            return Some(out);
                        }
                        i = q;
                    }
                    _ => return None,
                }
            }
        })
        .unwrap_or_default()
}

/// A string at `at`: its bytes and the position after it. The length must fit the record.
fn string(p: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let (n, q) = varint(p, at)?;
    let end = q.checked_add(usize::try_from(n).ok()?)?;
    Some((p.get(q..end)?, end))
}

fn parse(p: &[u8]) -> Option<Labels> {
    let mut i = p.windows(NAME.len()).position(|w| w == NAME)? + NAME.len();
    let mut out = Labels::default();
    loop {
        let (tag, j) = varint(p, i)?;
        if tag == 0 {
            break;
        }
        match *p.get(j)? {
            3 => {
                let (s, next) = string(p, j + 1)?;
                let s = String::from_utf8_lossy(s).into_owned();
                match tag {
                    LONG_NAME => out.long_name = s,
                    UNITS => out.units = s,
                    COMMENTS => out.comments = s,
                    _ => {}
                }
                i = next;
            }
            6 => {
                let (count, mut q) = varint(p, j + 1)?;
                // Each string takes one byte at least: a count the record cannot hold ends
                // the reading before the loop runs.
                if count > (p.len() - q.min(p.len())) as u64 {
                    break;
                }
                for _ in 0..count {
                    q = string(p, q)?.1;
                }
                i = q;
            }
            _ => break,
        }
        if tag > COMMENTS {
            break;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(entries: &[u8]) -> Vec<u8> {
        let mut p = vec![0x01];
        p.extend(NAME);
        p.extend(entries);
        p.extend([0, 0, 0]);
        p
    }

    #[test]
    fn reads_long_name_units_and_comments() {
        // `24688792__TGA_DTG_with_KOH.opju` Book5A_C, from the tag of the long name on.
        let p = node(
            b"\xa6\x02\x03\x03DTG\xa8\x02\x03\x0b[\\g(m)V/mg]\xaa\x02\x03\x02P0\xb0\x02\x03\x01C",
        );
        let l = labels(&[&p]).unwrap();
        assert_eq!(l.long_name, "DTG");
        assert_eq!(l.units, "[\\g(m)V/mg]");
        assert_eq!(l.comments, "P0");
    }

    #[test]
    fn skips_a_string_list_before_the_labels() {
        // `19114867__PL.opju`: a free text list (tag 0x132 there; any tag below the labels
        // is skipped the same way).
        let p = node(b"\x90\x02\x06\x02\x02ab\x01c\xaa\x02\x03\x0210");
        assert_eq!(labels(&[&p]).unwrap().comments, "10");
    }

    #[test]
    fn a_node_without_labels_is_none() {
        let p = node(b"\xb0\x02\x03\x01B\xc8\x02\x03\x05Book1");
        assert_eq!(labels(&[&p]), None);
        assert_eq!(labels(&[b"\x01\x23_MSER_STRINGS_PSET"]), None);
    }

    #[test]
    fn user_parameter_rows() {
        // `22828403__Solubility Data.opju` Book1BAAHN_B: long name, then the parameter rows.
        let p = node(
            b"\xa6\x02\x03\x0aAbsorbance\x90\x02\x06\x01\x01x\xb2\x02\x06\x02\x08PBI-G M1\x10=max(B300:B1400)",
        );
        assert_eq!(user_params(&[&p]), ["PBI-G M1", "=max(B300:B1400)"]);
        assert!(user_params(&[&node(b"\xa6\x02\x03\x01X")]).is_empty());
        // a count past the record, a length past it: nothing
        let mut e = b"\xb2\x02\x06".to_vec();
        e.extend([0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x40]);
        assert!(user_params(&[&node(&e)]).is_empty());
        assert!(user_params(&[&node(b"\xb2\x02\x06\x01\xff\x0fX")]).is_empty());
        // at most MAX_PARAMS rows are kept
        let mut many = b"\xb2\x02\x06\xe8\x07".to_vec();
        for _ in 0..1000 {
            many.extend(b"\x01a");
        }
        assert_eq!(user_params(&[&node(&many)]).len(), MAX_PARAMS);
    }

    #[test]
    fn a_length_past_the_record_is_refused() {
        let p = node(b"\xa6\x02\x03\xff\xff\xff\xff\x0fDTG");
        assert_eq!(labels(&[&p]), None);
    }

    #[test]
    fn a_list_count_the_record_cannot_hold_ends_the_reading() {
        // A count of 2^62 strings: refused before any of them is read.
        let mut e = b"\x90\x02\x06".to_vec();
        e.extend([0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x40]);
        e.extend(b"\xa6\x02\x03\x01X");
        assert_eq!(labels(&[&node(&e)]), None);
    }
}
