//! Ports `src/pod/lookup.ts`.

use super::paths::{normalize_pod_path, pod_path_title};
use super::types::{PodArchive, PodEntry};
use crate::errors::{PodErrorCode, PodFormatError};

/// The entry at `path`, ignoring case and with `/` and `\` alike.
pub fn find_pod_entry<'a>(archive: &'a PodArchive, path: &str) -> Option<&'a PodEntry> {
    let key = normalize_pod_path(path);
    archive.entries.iter().find(|e| e.normalized_name == key)
}

/// The first entry, in directory order, whose file name matches the last component of `name`.
pub fn find_pod_entry_by_title<'a>(archive: &'a PodArchive, name: &str) -> Option<&'a PodEntry> {
    let title = pod_path_title(name);
    archive.entries.iter().find(|e| e.title == title)
}

/// Every entry whose file name ends with `suffix`, ignoring case, in directory order.
pub fn find_pod_entries_by_extension<'a>(archive: &'a PodArchive, suffix: &str) -> Vec<&'a PodEntry> {
    let upper = suffix.to_uppercase();
    archive.entries.iter().filter(|e| e.title.ends_with(&upper)).collect()
}

/// An entry's payload: a borrowed slice of `bytes` (the TypeScript copies; a slice is the Rust equivalent
/// and the caller can `to_vec` it).
pub fn read_pod_entry(bytes: &[u8], offset: u32, length: u32) -> Result<&[u8], PodFormatError> {
    let (start, len) = (offset as usize, length as usize);
    match start.checked_add(len) {
        Some(end) if end <= bytes.len() => Ok(&bytes[start..end]),
        _ => Err(PodFormatError::new(
            PodErrorCode::EntryOutOfBounds,
            format!("Entry range {offset}+{length} lies outside the {}-byte archive.", bytes.len()),
        )),
    }
}
