//! POD archives (`src/pod/`): POD1, POD2 and EPD directories, and lookups by path.

mod lookup;
mod parse;
mod paths;
mod types;
mod write;

pub use lookup::{find_pod_entries_by_extension, find_pod_entry, find_pod_entry_by_title, read_pod_entry};
pub use parse::{parse_pod, parse_pod_prefix, pod_directory_end};
pub use paths::{normalize_pod_path, pod_path_title};
pub use types::{PodArchive, PodEntry, PodFormat};
pub use write::{build_pod1_directory, write_pod1, Pod1DirectoryEntry, Pod1Entry, PodWriteError, PodWriteErrorCode};
