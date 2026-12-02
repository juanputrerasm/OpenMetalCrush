//! Errors. Ports `src/errors.ts`.

use std::fmt;

/// Why a POD could not be read. The same stable identifiers as `PodErrorCode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PodErrorCode {
    /// The input is shorter than the fixed header of the format it looks like.
    TooSmall,
    /// The header's entry count is zero, negative or implausibly large.
    BadEntryCount,
    /// The directory does not fit inside the file.
    DirectoryOutOfBounds,
    /// An entry's name is missing, unterminated, empty or not a plausible archive path.
    BadEntryName,
    /// An entry's payload lies outside the file.
    EntryOutOfBounds,
}

impl PodErrorCode {
    /// The identifier as the TypeScript library and its CLI spell it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TooSmall => "TOO_SMALL",
            Self::BadEntryCount => "BAD_ENTRY_COUNT",
            Self::DirectoryOutOfBounds => "DIRECTORY_OUT_OF_BOUNDS",
            Self::BadEntryName => "BAD_ENTRY_NAME",
            Self::EntryOutOfBounds => "ENTRY_OUT_OF_BOUNDS",
        }
    }
}

/// A POD that could not be read: `PodFormatError`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PodFormatError {
    pub code: PodErrorCode,
    pub message: String,
    /// The directory index of the offending entry, when the error concerns one.
    pub entry_index: Option<usize>,
}

impl PodFormatError {
    pub(crate) fn new(code: PodErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), entry_index: None }
    }

    pub(crate) fn entry(code: PodErrorCode, message: impl Into<String>, index: usize) -> Self {
        Self { code, message: message.into(), entry_index: Some(index) }
    }
}

impl fmt::Display for PodFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for PodFormatError {}

/// What `parse_pod` can fail with: the archive is bad, or the caller gave too short a prefix of it (the
/// TypeScript library throws a `RangeError` for the second).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PodError {
    Format(PodFormatError),
    /// Fewer leading bytes than the directory needs. See `pod_directory_end`.
    PrefixTooShort { given: usize, needed: usize },
    /// A `byte_length` smaller than the bytes given.
    ByteLengthTooSmall { byte_length: u64, given: usize },
}

impl From<PodFormatError> for PodError {
    fn from(e: PodFormatError) -> Self {
        Self::Format(e)
    }
}

impl fmt::Display for PodError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(e) => e.fmt(f),
            Self::PrefixTooShort { given, needed } => write!(
                f,
                "Only {given} leading bytes given; the POD directory needs {needed}. See pod_directory_end()."
            ),
            Self::ByteLengthTooSmall { byte_length, given } => {
                write!(f, "byteLength {byte_length} must be no smaller than the {given} bytes given.")
            }
        }
    }
}

impl std::error::Error for PodError {}
