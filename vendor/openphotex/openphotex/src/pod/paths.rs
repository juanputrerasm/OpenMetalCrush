//! Ports `src/pod/paths.ts`.

use crate::text::js_trim;

/// The lookup key for an archive path: `\` as `/`, trimmed, upper-cased.
pub fn normalize_pod_path(name: &str) -> String {
    js_trim(&name.replace('\\', "/")).to_uppercase()
}

/// The last component of a normalized path: `ART/GRASS.RAW` gives `GRASS.RAW`.
pub fn pod_path_title(name: &str) -> String {
    let normalized = normalize_pod_path(name);
    match normalized.rfind('/') {
        Some(slash) => normalized[slash + 1..].to_string(),
        None => normalized,
    }
}
