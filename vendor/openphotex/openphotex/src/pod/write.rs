//! POD1 writing. Ports `src/pod/write.ts`: the 40-byte record is never widened, and a name that does not fit
//! is refused, never truncated (`docs/POD.md`, "Writing POD1").

use crate::text::{encode_windows1252, js_trim};
use std::fmt;

const HEADER_SIZE: usize = 84;
const COMMENT_SIZE: usize = 80;
const NAME_SIZE: usize = 32;
const ENTRY_SIZE: usize = 40;
const MAX_ENTRIES: usize = 8192;
/// The engine reads sizes and offsets as signed 32-bit.
const MAX_ARCHIVE_SIZE: u64 = 0x7fff_ffff;

/// `PodWriteErrorCode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PodWriteErrorCode {
    BadEntryCount,
    BadName,
    NameTooLong,
    DuplicateName,
    BadPalette,
    BadText,
    TooLarge,
}

impl PodWriteErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BadEntryCount => "BAD_ENTRY_COUNT",
            Self::BadName => "BAD_NAME",
            Self::NameTooLong => "NAME_TOO_LONG",
            Self::DuplicateName => "DUPLICATE_NAME",
            Self::BadPalette => "BAD_PALETTE",
            Self::BadText => "BAD_TEXT",
            Self::TooLarge => "TOO_LARGE",
        }
    }
}

/// `PodWriteError`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PodWriteError {
    pub code: PodWriteErrorCode,
    pub message: String,
    pub entry_index: Option<usize>,
}

impl fmt::Display for PodWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for PodWriteError {}

fn fail(code: PodWriteErrorCode, message: String, entry_index: Option<usize>) -> PodWriteError {
    PodWriteError { code, message, entry_index }
}

/// One entry of a POD1 to be written: `Pod1DirectoryEntry`.
#[derive(Clone, Debug)]
pub struct Pod1DirectoryEntry<'a> {
    pub name: &'a str,
    pub length: u32,
    /// Only to preserve one read from an existing archive; never invent one.
    pub palette_name: Option<&'a str>,
}

/// A POD1 header and directory; the payloads follow it in the same order. `buildPod1Directory`.
pub fn build_pod1_directory(comment: &str, entries: &[Pod1DirectoryEntry]) -> Result<Vec<u8>, PodWriteError> {
    use PodWriteErrorCode::*;
    if entries.is_empty() || entries.len() > MAX_ENTRIES {
        return Err(fail(BadEntryCount, format!("A POD1 holds 1 to {MAX_ENTRIES} entries, not {}.", entries.len()), None));
    }
    let comment_bytes = encode_text(comment, "The comment", None)?;
    if comment_bytes.len() > COMMENT_SIZE - 1 {
        return Err(fail(
            BadText,
            format!("The comment is {} bytes; the field holds {}.", comment_bytes.len(), COMMENT_SIZE - 1),
            None,
        ));
    }
    let directory_end = HEADER_SIZE + entries.len() * ENTRY_SIZE;
    let mut out = vec![0u8; directory_end];
    out[0..4].copy_from_slice(&(entries.len() as i32).to_le_bytes());
    out[4..4 + comment_bytes.len()].copy_from_slice(&comment_bytes);

    let mut seen = std::collections::HashMap::new();
    let mut payload_offset = directory_end as u64;
    for (i, entry) in entries.iter().enumerate() {
        let field = encode_name_field(entry, i)?;
        let key = entry.name.replace('\\', "/").to_uppercase();
        if let Some(first) = seen.get(&key) {
            return Err(fail(DuplicateName, format!("Entry {i} ({}) repeats the path of entry {first}.", entry.name), Some(i)));
        }
        seen.insert(key, i);
        if entry.length as u64 > MAX_ARCHIVE_SIZE - payload_offset {
            return Err(fail(
                TooLarge,
                format!("The archive would exceed {MAX_ARCHIVE_SIZE} bytes at entry {i} ({}).", entry.name),
                Some(i),
            ));
        }
        let record = HEADER_SIZE + i * ENTRY_SIZE;
        out[record..record + NAME_SIZE].copy_from_slice(&field);
        out[record + NAME_SIZE..record + NAME_SIZE + 4].copy_from_slice(&entry.length.to_le_bytes());
        out[record + NAME_SIZE + 4..record + NAME_SIZE + 8].copy_from_slice(&(payload_offset as u32).to_le_bytes());
        payload_offset += entry.length as u64;
    }
    Ok(out)
}

/// One entry with its payload, for `write_pod1`.
pub struct Pod1Entry<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
    pub palette_name: Option<&'a str>,
}

/// A complete POD1: the directory followed by every payload. `writePod1`.
pub fn write_pod1(comment: &str, entries: &[Pod1Entry]) -> Result<Vec<u8>, PodWriteError> {
    let dir: Vec<_> = entries
        .iter()
        .map(|e| Pod1DirectoryEntry { name: e.name, length: e.data.len() as u32, palette_name: e.palette_name })
        .collect();
    let mut out = build_pod1_directory(comment, &dir)?;
    for e in entries {
        out.extend_from_slice(e.data);
    }
    Ok(out)
}

/// path NUL [palette NUL] zeros: 32 bytes.
fn encode_name_field(entry: &Pod1DirectoryEntry, index: usize) -> Result<[u8; NAME_SIZE], PodWriteError> {
    use PodWriteErrorCode::*;
    let name = entry.name;
    if name.is_empty() || name.chars().any(|c| (c as u32) <= 0x1f) || name.contains(':') || name != js_trim(name) {
        return Err(fail(BadName, format!("Entry {index} has an unusable name: {name:?}"), Some(index)));
    }
    let path = encode_text(name, &format!("Entry {index} name"), Some(index))?;
    if path.len() + 1 > NAME_SIZE {
        return Err(fail(
            NameTooLong,
            format!("Entry {index} ({name}) is {} bytes; a POD1 name holds {}.", path.len(), NAME_SIZE - 1),
            Some(index),
        ));
    }
    let mut field = [0u8; NAME_SIZE];
    field[..path.len()].copy_from_slice(&path);
    if let Some(palette_name) = entry.palette_name.filter(|p| !p.is_empty()) {
        if !name.to_uppercase().ends_with(".RAW")
            || !palette_name.to_uppercase().ends_with(".ACT")
            || palette_name.chars().any(|c| (c as u32) <= 0x1f || matches!(c, '\\' | '/' | ':'))
        {
            return Err(fail(
                BadPalette,
                format!("Entry {index} ({name}): a palette record is a bare .ACT name on a .RAW entry, not {palette_name:?}."),
                Some(index),
            ));
        }
        let palette = encode_text(palette_name, &format!("Entry {index} palette"), Some(index))?;
        if path.len() + 1 + palette.len() + 1 > NAME_SIZE {
            return Err(fail(
                NameTooLong,
                format!("Entry {index} ({name}) and its palette {palette_name} do not fit the {NAME_SIZE}-byte name field."),
                Some(index),
            ));
        }
        field[path.len() + 1..path.len() + 1 + palette.len()].copy_from_slice(&palette);
    }
    Ok(field)
}

fn encode_text(text: &str, what: &str, index: Option<usize>) -> Result<Vec<u8>, PodWriteError> {
    encode_windows1252(text).map_err(|at| {
        let c = text.chars().nth(at).unwrap();
        fail(
            PodWriteErrorCode::BadText,
            format!("{what} contains {c:?}, which the archive's 8-bit text cannot store."),
            index,
        )
    })
}
