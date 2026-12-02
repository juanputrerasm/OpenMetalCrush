//! Ports `src/pod/types.ts`.

/// The POD container generations: `PodFormat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PodFormat {
    /// The original archive (MTM1 and 2, CPR, TV, Fury3, Hellbender): no signature, 40-byte records.
    Pod1,
    /// 4x4 Evolution 1 and 2: `"POD2"`, 20-byte records and a name table.
    Pod2,
    /// Fly!: `"dtxe"`, 80-byte records.
    Epd,
}

impl PodFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pod1 => "pod1",
            Self::Pod2 => "pod2",
            Self::Epd => "epd",
        }
    }
}

/// One file in an archive: `PodEntry`. Plain data; read its payload with `read_pod_entry`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PodEntry {
    /// Zero-based position in the directory.
    pub index: usize,
    /// The path as stored, trimmed of NULs, spaces and control bytes at either end.
    pub name: String,
    /// `name` with `\` as `/`, trimmed and upper-cased: the lookup key.
    pub normalized_name: String,
    /// The last path component of `normalized_name`.
    pub title: String,
    /// Payload length in bytes.
    pub length: u32,
    /// Absolute file offset of the payload.
    pub offset: u32,
    /// Absolute file offset of this entry's directory record.
    pub record_offset: u32,
    /// POD1 only: the `.ACT` palette a `.RAW` names as a second string in its name field.
    pub palette_name: Option<String>,
    /// POD2 and EPD: the stored Unix timestamp.
    pub timestamp: Option<u32>,
    /// POD2 only: the stored payload CRC-32/MPEG-2, not verified.
    pub crc: Option<u32>,
}

/// A parsed directory: `PodArchive`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PodArchive {
    pub format: PodFormat,
    /// The header comment (EPD: its title).
    pub comment: String,
    /// The entries, in directory order.
    pub entries: Vec<PodEntry>,
    /// Size of the archive the directory was read from.
    pub byte_length: u64,
    /// Absolute offset of the first directory record.
    pub directory_offset: u32,
    /// First byte after all directory metadata.
    pub directory_end: u64,
    /// POD2 only: the stored archive CRC-32/MPEG-2, not verified.
    pub checksum: Option<u32>,
    /// POD2 only: the audit record count from the header.
    pub audit_count: Option<u32>,
}
