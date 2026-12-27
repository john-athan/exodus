//! The mask block of a dataset: which rows of a column Origin masked.
//!
//! The block is the last record of a dataset in `.opj` (`DatasetRec::mask`) and the third of
//! the four records after the value blob in `.opju` (token coded; expanded it is the same
//! bytes). It is empty for a column that never had a mask. Otherwise:
//!
//! ```text
//! u32   an address of the writing process (changes from file to file, no meaning)
//! u32   the block's own length, head included
//! 36 B  zeros in .opj; in .opju the bytes at 10, 11, 40..44 may be set (not understood)
//! rows  one byte per row of the column: 1 masked, 0 not
//! ```
//!
//! So a block is `44 + rows` bytes long, where `rows` is the row count of the column's header,
//! which can be more than the cells the column holds (a blank column of 20 001 rows has none;
//! 181 such blocks in the corpus). Row bytes past the column's cells mark nothing and are
//! ignored. [`read`] uses only the length field and the row bytes. A block that does not fit
//! this form is not guessed at: [`read`] says why, and the caller marks the column's mask
//! unreadable. [`write`] keeps the head of a block and sets the length and the row bytes.

/// Bytes before the row bytes.
pub const HEAD: usize = 44;

/// The masked rows (from 0, rising) among the first `rows` rows of a column, from its mask
/// block, or why the block cannot be read with certainty. An empty block is no mask. The
/// block must cover every row of the column. The allocation is bounded by the block's own
/// length.
pub fn read(block: &[u8], rows: usize) -> Result<Vec<u32>, String> {
    if block.is_empty() {
        return Ok(Vec::new());
    }
    if block.len() < HEAD {
        return Err(format!(
            "{} bytes, shorter than its {HEAD}-byte head",
            block.len()
        ));
    }
    let said = u32::from_le_bytes(block[4..8].try_into().expect("4 bytes")) as usize;
    if said != block.len() {
        return Err(format!(
            "it says it is {said} bytes long, it is {}",
            block.len()
        ));
    }
    let held = block.len() - HEAD;
    if held < rows {
        return Err(format!("it covers {held} rows, the column has {rows}"));
    }
    let mut out = Vec::new();
    for (i, &b) in block[HEAD..].iter().enumerate() {
        match b {
            0 => {}
            1 if i < rows => out.push(u32::try_from(i).map_err(|_| "more than 2^32 rows")?),
            1 => {}
            other => {
                return Err(format!(
                    "row {} holds the byte {other:#04x}, not 0 or 1",
                    i + 1
                ));
            }
        }
    }
    Ok(out)
}

/// The head's first field in a block made here. It is an address of the process that wrote
/// the file, without meaning on read; this is the one in
/// `21914369__KPFM Data (Figure 6).opj`, since every block seen holds a non-zero one.
const ADDRESS: u32 = 0x105d_eed0;

/// The mask block of a dataset whose header counts `rows` rows, of which `cells` hold cells,
/// with `masked` masked. `old` is the dataset's block (empty: it has none): its head is kept,
/// and the bytes past the cells are kept while the row count is the same. Empty when there is
/// no block and nothing to mask.
pub fn write(old: &[u8], rows: usize, cells: usize, masked: &[u32]) -> Vec<u8> {
    if old.len() < HEAD && masked.is_empty() {
        return old.to_vec();
    }
    let mut out = vec![0u8; HEAD + rows];
    if old.len() >= HEAD {
        out[..HEAD].copy_from_slice(&old[..HEAD]);
        if old.len() == HEAD + rows {
            out[HEAD..].copy_from_slice(&old[HEAD..]);
        }
    } else {
        out[..4].copy_from_slice(&ADDRESS.to_le_bytes());
    }
    let len = u32::try_from(out.len()).unwrap_or(u32::MAX);
    out[4..8].copy_from_slice(&len.to_le_bytes());
    for b in out[HEAD..].iter_mut().take(cells) {
        *b = 0;
    }
    for &r in masked {
        if let Some(b) = out.get_mut(HEAD + r as usize) {
            *b = 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block of `rows` rows with these rows masked.
    pub(crate) fn block(rows: usize, masked: &[usize]) -> Vec<u8> {
        let mut b = vec![0u8; HEAD + rows];
        b[..4].copy_from_slice(&0x105d_eed0u32.to_le_bytes());
        b[4..8].copy_from_slice(&((HEAD + rows) as u32).to_le_bytes());
        for &m in masked {
            b[HEAD + m] = 1;
        }
        b
    }

    #[test]
    fn an_empty_block_is_no_mask() {
        assert_eq!(read(&[], 10), Ok(vec![]));
    }

    #[test]
    fn masked_rows_are_the_set_bytes() {
        // The first column of 21914369__KPFM Data (Figure 6).opj: 45 rows, 8 of them masked.
        let m = [7, 11, 15, 18, 21, 28, 32];
        assert_eq!(
            read(&block(45, &m), 45),
            Ok(m.iter().map(|&r| r as u32).collect())
        );
        assert_eq!(read(&block(45, &[]), 45), Ok(vec![]));
    }

    #[test]
    fn the_head_beyond_its_length_fields_is_not_read() {
        let mut b = block(5, &[2]);
        b[10] = 0x3f;
        b[11] = 1;
        b[40] = 1;
        assert_eq!(read(&b, 5), Ok(vec![2]));
    }

    #[test]
    fn a_block_written_reads_back_and_keeps_its_head() {
        assert!(write(&[], 5, 5, &[]).is_empty());
        let new = write(&[], 5, 4, &[1, 3]);
        assert_eq!(new, {
            let mut b = block(5, &[1, 3]);
            b[..4].copy_from_slice(&ADDRESS.to_le_bytes());
            b
        });
        assert_eq!(read(&new, 5), Ok(vec![1, 3]));
        // Unmasking keeps the block, head and all; bytes past the cells stay.
        let mut old = block(6, &[1, 5]);
        old[10] = 0x3f;
        let out = write(&old, 6, 4, &[]);
        assert_eq!((out[10], read(&out, 6)), (0x3f, Ok(vec![5])));
        // Another row count: the block follows it.
        assert_eq!(read(&write(&old, 8, 8, &[7]), 8), Ok(vec![7]));
        assert_eq!(write(&old, 6, 6, &[1, 5]), old);
    }

    #[test]
    fn a_form_not_known_is_refused_with_its_reason() {
        let mut b = block(5, &[2]);
        assert!(read(&b, 6).unwrap_err().contains("covers 5 rows"));
        // A block longer than the column's cells: the bytes past them mark nothing.
        assert_eq!(read(&block(8, &[2, 6]), 5), Ok(vec![2]));
        b[HEAD] = 2;
        assert!(read(&b, 5).unwrap_err().contains("0x02"));
        let mut b = block(5, &[]);
        b[4] = 99;
        assert!(read(&b, 5).unwrap_err().contains("says it is 99"));
        assert!(read(&[1, 2, 3], 5).unwrap_err().contains("shorter"));
    }
}
