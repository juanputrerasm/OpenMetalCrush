//! POD directory parsing. Ports `src/pod/parse.ts`, check for check: see that file and `docs/POD.md` for why
//! each one is there.

use super::paths::{normalize_pod_path, pod_path_title};
use super::types::{PodArchive, PodEntry, PodFormat};
use crate::errors::{PodError, PodErrorCode as Code, PodFormatError};
use crate::text::{decode_latin1, js_trim, trim_pod_string};

const POD1_HEADER_SIZE: u64 = 84;
const POD1_NAME_SIZE: usize = 32;
const POD1_ENTRY_SIZE: u64 = 40;
const POD1_MAX_ITEMS: i32 = 8192;
const COMMENT_OFFSET: usize = 4;
const COMMENT_SIZE: usize = 80;

const POD2_SIGNATURE: &[u8] = b"POD2";
const POD2_CHECKSUM_OFFSET: usize = 0x04;
const POD2_COMMENT_OFFSET: usize = 0x08;
const POD2_COUNT_OFFSET: usize = 0x58;
const POD2_AUDIT_COUNT_OFFSET: usize = 0x5c;
const POD2_TABLE_OFFSET: u64 = 0x60;
const POD2_ENTRY_SIZE: u64 = 20;
const POD2_MAX_ITEMS: u32 = 65536;

const EPD_SIGNATURE: &[u8] = b"dtxe";
const EPD_TITLE_OFFSET: usize = 0x04;
const EPD_TITLE_SIZE: usize = 9;
const EPD_COUNT_OFFSET: usize = 0x104;
const EPD_TABLE_OFFSET: u64 = 0x110;
const EPD_ENTRY_SIZE: u64 = 80;
const EPD_PREFIX_SIZE: usize = 4;
const EPD_REMAINDER_SIZE: usize = 60;
const EPD_MAX_ITEMS: u32 = 65536;

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn i32_at(b: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// Parse a whole archive's header and directory. Payloads are not read.
pub fn parse_pod(bytes: &[u8]) -> Result<PodArchive, PodError> {
    parse_pod_prefix(bytes, bytes.len() as u64)
}

/// Parse the directory from the archive's first bytes, `byte_length` being the size of the whole file
/// (`parsePod(bytes, { byteLength })`). Payload bounds are checked against `byte_length`.
pub fn parse_pod_prefix(bytes: &[u8], byte_length: u64) -> Result<PodArchive, PodError> {
    let size = byte_length;
    if size < bytes.len() as u64 {
        // The TypeScript throws a RangeError here: a caller's mistake, not a bad archive.
        return Err(PodError::ByteLengthTooSmall { byte_length, given: bytes.len() });
    }
    if size < 4 {
        return Err(PodFormatError::new(Code::TooSmall, "File too small to be a POD archive.").into());
    }
    require_prefix(bytes, 4)?;
    if bytes.starts_with(EPD_SIGNATURE) {
        read_epd(bytes, size)
    } else if bytes.starts_with(POD2_SIGNATURE) {
        read_pod2(bytes, size)
    } else {
        read_pod1(bytes, size)
    }
}

/// How many leading bytes `parse_pod_prefix` needs, judged from the prefix read so far. Never fails.
pub fn pod_directory_end(prefix: &[u8], byte_length: u64) -> u64 {
    if prefix.len() < 4 {
        return POD2_TABLE_OFFSET.min(byte_length);
    }
    let len = prefix.len() as u64;
    if prefix.starts_with(EPD_SIGNATURE) {
        let count_end = (EPD_COUNT_OFFSET + 4) as u64;
        if len < count_end {
            return count_end.min(byte_length);
        }
        let count = u32_at(prefix, EPD_COUNT_OFFSET);
        if !(1..=EPD_MAX_ITEMS).contains(&count) {
            return count_end;
        }
        return (EPD_TABLE_OFFSET + count as u64 * EPD_ENTRY_SIZE).min(byte_length);
    }
    if prefix.starts_with(POD2_SIGNATURE) {
        if len < POD2_TABLE_OFFSET {
            return POD2_TABLE_OFFSET.min(byte_length);
        }
        let count = u32_at(prefix, POD2_COUNT_OFFSET);
        if !(1..=POD2_MAX_ITEMS).contains(&count) {
            return POD2_TABLE_OFFSET;
        }
        let name_table = POD2_TABLE_OFFSET + count as u64 * POD2_ENTRY_SIZE;
        if name_table > byte_length {
            return POD2_TABLE_OFFSET;
        }
        if len < name_table {
            return name_table;
        }
        return pod2_first_payload(prefix, count, name_table, byte_length);
    }
    let count = i32_at(prefix, 0);
    if !(1..=POD1_MAX_ITEMS).contains(&count) {
        return POD1_HEADER_SIZE.min(byte_length);
    }
    (POD1_HEADER_SIZE + count as u64 * POD1_ENTRY_SIZE).min(byte_length)
}

fn require_prefix(bytes: &[u8], length: u64) -> Result<(), PodError> {
    if (bytes.len() as u64) < length {
        return Err(PodError::PrefixTooShort { given: bytes.len(), needed: length as usize });
    }
    Ok(())
}

fn entry(name: String, index: usize, length: u32, offset: u32, record_offset: u64) -> PodEntry {
    PodEntry {
        index,
        normalized_name: normalize_pod_path(&name),
        title: pod_path_title(&name),
        name,
        length,
        offset,
        record_offset: record_offset as u32,
        palette_name: None,
        timestamp: None,
        crc: None,
    }
}

fn payload_outside(offset: u32, length: u32, size: u64) -> bool {
    offset as u64 > size || length as u64 > size - offset as u64
}

fn read_pod1(bytes: &[u8], size: u64) -> Result<PodArchive, PodError> {
    if size < POD1_HEADER_SIZE {
        return Err(PodFormatError::new(Code::TooSmall, "File too small to be a POD archive.").into());
    }
    require_prefix(bytes, POD1_HEADER_SIZE)?;
    let count = i32_at(bytes, 0);
    if !(1..=POD1_MAX_ITEMS).contains(&count) {
        return Err(PodFormatError::new(Code::BadEntryCount, format!("Suspicious POD item count: {count}")).into());
    }
    let comment = decode_null_terminated(&bytes[COMMENT_OFFSET..COMMENT_OFFSET + COMMENT_SIZE]);
    let directory_end = POD1_HEADER_SIZE + count as u64 * POD1_ENTRY_SIZE;
    if directory_end > size {
        return Err(PodFormatError::new(Code::DirectoryOutOfBounds, "POD1 directory exceeds the file.").into());
    }
    require_prefix(bytes, directory_end)?;
    let mut entries = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let record = POD1_HEADER_SIZE as usize + i * POD1_ENTRY_SIZE as usize;
        let (name, palette_name, terminated) = decode_pod1_name_field(bytes, record, POD1_NAME_SIZE);
        let length = u32_at(bytes, record + POD1_NAME_SIZE);
        let offset = u32_at(bytes, record + POD1_NAME_SIZE + 4);
        let bad = |message: String| PodError::from(PodFormatError::entry(Code::BadEntryName, message, i));
        if !terminated {
            return Err(bad(format!("POD1 entry {i} has an unterminated path.")));
        }
        if name.is_empty() {
            return Err(bad(format!("POD1 entry {i} has an empty path.")));
        }
        if !is_plausible_archive_path(&name) {
            return Err(bad(format!("POD1 entry {i} is not a plausible archive path.")));
        }
        if payload_outside(offset, length, size) {
            return Err(PodFormatError::entry(
                Code::EntryOutOfBounds,
                format!("POD1 entry {i} payload lies outside the file."),
                i,
            )
            .into());
        }
        let mut e = entry(name, i, length, offset, record as u64);
        e.palette_name = palette_name;
        entries.push(e);
    }
    Ok(PodArchive {
        format: PodFormat::Pod1,
        comment,
        entries,
        byte_length: size,
        directory_offset: POD1_HEADER_SIZE as u32,
        directory_end,
        checksum: None,
        audit_count: None,
    })
}

fn read_pod2(bytes: &[u8], size: u64) -> Result<PodArchive, PodError> {
    if size < POD2_TABLE_OFFSET {
        return Err(PodFormatError::new(Code::TooSmall, "File too small to be a POD2 archive.").into());
    }
    require_prefix(bytes, POD2_TABLE_OFFSET)?;
    let comment = decode_null_terminated(&bytes[POD2_COMMENT_OFFSET..POD2_COMMENT_OFFSET + COMMENT_SIZE]);
    let count = u32_at(bytes, POD2_COUNT_OFFSET);
    if !(1..=POD2_MAX_ITEMS).contains(&count) {
        return Err(PodFormatError::new(Code::BadEntryCount, format!("Suspicious POD2 item count: {count}")).into());
    }
    let name_table_offset = POD2_TABLE_OFFSET + count as u64 * POD2_ENTRY_SIZE;
    if name_table_offset > size {
        return Err(PodFormatError::new(Code::DirectoryOutOfBounds, "POD2 directory exceeds the file.").into());
    }
    require_prefix(bytes, name_table_offset)?;
    let first_payload = pod2_first_payload(bytes, count, name_table_offset, size);
    require_prefix(bytes, first_payload)?;
    let table = &bytes[name_table_offset as usize..first_payload as usize];

    let mut entries = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let record = POD2_TABLE_OFFSET as usize + i * POD2_ENTRY_SIZE as usize;
        let path_offset = u32_at(bytes, record) as usize;
        let length = u32_at(bytes, record + 4);
        let offset = u32_at(bytes, record + 8);
        let timestamp = u32_at(bytes, record + 12);
        let crc = u32_at(bytes, record + 16);
        let bad = |message: String| PodError::from(PodFormatError::entry(Code::BadEntryName, message, i));
        if path_offset >= table.len() {
            return Err(bad(format!("POD2 entry {i} names a path outside the name table.")));
        }
        if payload_outside(offset, length, size) {
            return Err(PodFormatError::entry(
                Code::EntryOutOfBounds,
                format!("POD2 entry {i} payload lies outside the file."),
                i,
            )
            .into());
        }
        let end = match table[path_offset..].iter().position(|&b| b == 0) {
            Some(n) => path_offset + n,
            None => return Err(bad(format!("POD2 entry {i} has an unterminated path."))),
        };
        let name = trim_pod_string(&decode_latin1(&table[path_offset..end])).to_string();
        if name.is_empty() {
            return Err(bad(format!("POD2 entry {i} has an empty path.")));
        }
        let mut e = entry(name, i, length, offset, record as u64);
        e.timestamp = Some(timestamp);
        e.crc = Some(crc);
        entries.push(e);
    }
    Ok(PodArchive {
        format: PodFormat::Pod2,
        comment,
        entries,
        byte_length: size,
        directory_offset: POD2_TABLE_OFFSET as u32,
        directory_end: first_payload,
        checksum: Some(u32_at(bytes, POD2_CHECKSUM_OFFSET)),
        audit_count: Some(u32_at(bytes, POD2_AUDIT_COUNT_OFFSET)),
    })
}

fn read_epd(bytes: &[u8], size: u64) -> Result<PodArchive, PodError> {
    let count_end = (EPD_COUNT_OFFSET + 4) as u64;
    if size < count_end {
        return Err(PodFormatError::new(Code::TooSmall, "File too small to be an EPD archive.").into());
    }
    require_prefix(bytes, count_end)?;
    let comment = decode_field(bytes, EPD_TITLE_OFFSET, EPD_TITLE_SIZE);
    let count = u32_at(bytes, EPD_COUNT_OFFSET);
    if !(1..=EPD_MAX_ITEMS).contains(&count) {
        return Err(PodFormatError::new(Code::BadEntryCount, format!("Suspicious EPD item count: {count}")).into());
    }
    let directory_end = EPD_TABLE_OFFSET + count as u64 * EPD_ENTRY_SIZE;
    if directory_end > size {
        return Err(PodFormatError::new(Code::DirectoryOutOfBounds, "EPD directory exceeds the file.").into());
    }
    require_prefix(bytes, directory_end)?;
    let mut entries = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let record = EPD_TABLE_OFFSET as usize + i * EPD_ENTRY_SIZE as usize;
        let name = decode_epd_path(bytes, record);
        let length = u32_at(bytes, record + 64);
        let offset = u32_at(bytes, record + 68);
        if payload_outside(offset, length, size) {
            return Err(PodFormatError::entry(
                Code::EntryOutOfBounds,
                format!("EPD entry {i} payload lies outside the file."),
                i,
            )
            .into());
        }
        let mut e = entry(name, i, length, offset, record as u64);
        e.timestamp = Some(u32_at(bytes, record + 72));
        entries.push(e);
    }
    Ok(PodArchive {
        format: PodFormat::Epd,
        comment,
        entries,
        byte_length: size,
        directory_offset: EPD_TABLE_OFFSET as u32,
        directory_end,
        checksum: None,
        audit_count: None,
    })
}

/// An EPD path: a 4-byte prefix that counts only when it looks like a directory and the remainder starts
/// with `\`; else the remainder; else all 64 bytes as one string.
fn decode_epd_path(bytes: &[u8], record: usize) -> String {
    let prefix = decode_field(bytes, record, EPD_PREFIX_SIZE);
    let remainder = decode_field(bytes, record + EPD_PREFIX_SIZE, EPD_REMAINDER_SIZE);
    let dir_like = !prefix.is_empty() && prefix.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if dir_like && remainder.starts_with('\\') {
        return prefix + &remainder;
    }
    if !remainder.is_empty() {
        return remainder;
    }
    decode_field(bytes, record, EPD_PREFIX_SIZE + EPD_REMAINDER_SIZE)
}

/// A NUL-terminated string in a fixed-width field, trimmed like every POD string.
fn decode_field(bytes: &[u8], offset: usize, width: usize) -> String {
    let limit = (offset + width).min(bytes.len());
    let field = &bytes[offset.min(limit)..limit];
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    trim_pod_string(&decode_latin1(&field[..end])).to_string()
}

fn pod2_first_payload(bytes: &[u8], count: u32, name_table_offset: u64, size: u64) -> u64 {
    let mut first = size;
    for i in 0..count as usize {
        let offset = u32_at(bytes, POD2_TABLE_OFFSET as usize + i * POD2_ENTRY_SIZE as usize + 8) as u64;
        if offset >= name_table_offset && offset < first {
            first = offset;
        }
    }
    first
}

/// A POD1 name field: the path, then for a `.RAW` the `.ACT` palette it was authored against as a second
/// NUL-terminated string. Returns (name, palette, whether the path was terminated inside the field).
fn decode_pod1_name_field(bytes: &[u8], offset: usize, width: usize) -> (String, Option<String>, bool) {
    let limit = (offset + width).min(bytes.len());
    let mut path_end = offset;
    while path_end < limit && bytes[path_end] != 0 {
        path_end += 1;
    }
    let terminated = path_end < limit;
    let name = trim_pod_string(&decode_latin1(&bytes[offset..path_end])).to_string();
    let mut palette = None;
    if name.to_uppercase().ends_with(".RAW") && path_end + 1 < limit {
        let start = path_end + 1;
        let mut end = start;
        while end < limit && bytes[end] != 0 {
            end += 1;
        }
        let candidate = trim_pod_string(&decode_latin1(&bytes[start..end])).to_string();
        if end < limit && candidate.to_uppercase().ends_with(".ACT") {
            palette = Some(candidate);
        }
    }
    (name, palette, terminated)
}

fn is_plausible_archive_path(name: &str) -> bool {
    !name.chars().any(|c| (c as u32) <= 0x1f) && !name.contains(':')
}

fn decode_null_terminated(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    js_trim(&decode_latin1(&field[..end])).to_string()
}
