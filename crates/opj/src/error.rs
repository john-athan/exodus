//! Errors of the codec. Every one names the byte offset it was found at.

use std::fmt;

/// What went wrong, without the offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The file ends inside a record.
    Truncated { wanted: usize, available: usize },
    /// A record size is not followed by `'\n'`, or a payload is not.
    BadDelimiter { found: u8 },
    /// The first line is not `CPYA ... #`.
    BadVersionLine(String),
    /// A record has a different size than its role needs.
    BadSize {
        what: &'static str,
        expected: String,
        got: usize,
    },
    /// A record, list or count is not where the layout puts it.
    Structure(String),
    /// A value is outside what the format allows or what we can hold.
    Value(String),
    /// A requested edit cannot be done without losing information.
    Edit(String),
}

/// An error with the file offset of the byte that did not fit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub offset: usize,
    pub kind: ErrorKind,
}

impl Error {
    pub fn new(offset: usize, kind: ErrorKind) -> Self {
        Error { offset, kind }
    }

    pub(crate) fn structure(offset: usize, msg: impl Into<String>) -> Self {
        Error::new(offset, ErrorKind::Structure(msg.into()))
    }

    pub(crate) fn value(offset: usize, msg: impl Into<String>) -> Self {
        Error::new(offset, ErrorKind::Value(msg.into()))
    }

    pub(crate) fn bad_size(
        offset: usize,
        what: &'static str,
        expected: impl Into<String>,
        got: usize,
    ) -> Self {
        Error::new(
            offset,
            ErrorKind::BadSize {
                what,
                expected: expected.into(),
                got,
            },
        )
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at offset {} (0x{:x}): ", self.offset, self.offset)?;
        match &self.kind {
            ErrorKind::Truncated { wanted, available } => {
                write!(f, "truncated: wanted {wanted} bytes, {available} left")
            }
            ErrorKind::BadDelimiter { found } => {
                write!(f, "expected a newline delimiter, found byte 0x{found:02x}")
            }
            ErrorKind::BadVersionLine(s) => write!(f, "bad version line: {s:?}"),
            ErrorKind::BadSize {
                what,
                expected,
                got,
            } => write!(f, "{what} has {got} bytes, expected {expected}"),
            ErrorKind::Structure(s) => write!(f, "unexpected structure: {s}"),
            ErrorKind::Value(s) => write!(f, "bad value: {s}"),
            ErrorKind::Edit(s) => write!(f, "edit refused: {s}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
