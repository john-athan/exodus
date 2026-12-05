//! Bounds-checked reads of fixed offsets inside a record payload. A short record is an error
//! naming the record's offset and the role it was expected to have.

use crate::error::{Error, Result};
use crate::records::Record;

#[derive(Clone, Copy)]
pub(crate) struct Fields<'a> {
    pub rec: &'a Record,
    pub what: &'static str,
}

impl<'a> Fields<'a> {
    pub fn new(rec: &'a Record, what: &'static str) -> Self {
        Fields { rec, what }
    }

    pub fn len(&self) -> usize {
        self.rec.payload.len()
    }

    /// Absolute file offset of payload byte `off` (for messages).
    pub fn at(&self, off: usize) -> usize {
        self.rec.payload_offset() + off
    }

    pub fn bytes(&self, off: usize, n: usize) -> Result<&'a [u8]> {
        self.rec.payload.get(off..off + n).ok_or_else(|| {
            Error::bad_size(
                self.rec.offset,
                self.what,
                format!("at least {}", off + n),
                self.len(),
            )
        })
    }

    pub fn u8(&self, off: usize) -> Result<u8> {
        Ok(self.bytes(off, 1)?[0])
    }

    pub fn u16(&self, off: usize) -> Result<u16> {
        let b = self.bytes(off, 2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn i16(&self, off: usize) -> Result<i16> {
        Ok(self.u16(off)? as i16)
    }

    pub fn u32(&self, off: usize) -> Result<u32> {
        let b = self.bytes(off, 4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn i32(&self, off: usize) -> Result<i32> {
        Ok(self.u32(off)? as i32)
    }

    pub fn f64(&self, off: usize) -> Result<f64> {
        let b = self.bytes(off, 8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(f64::from_le_bytes(a))
    }

    /// A NUL-terminated text field running to the end of the record, from `off`.
    pub fn cstr_to_end(&self, off: usize) -> &'a [u8] {
        let b = self.rec.payload.get(off..).unwrap_or(&[]);
        let end = b.iter().position(|&x| x == 0).unwrap_or(b.len());
        &b[..end]
    }
}
