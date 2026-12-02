//! Ports `src/mtm/trn.ts`: Monster Truck Madness tournaments (`TOURNEY\*.TRN`), text reader and writer.
//!
//! Written by MONSTER.EXE 1.00 at 0x4c6960: text, a label line then its value, CRLF line ends, some files closed
//! by a Ctrl+Z.
//!
//! ```text
//! == Tournament Name ==
//! Monster Truck Triathlon
//! == Tournament Description File ==
//! tri.txt
//! == Has Drag Race Flag ==
//! 1
//! == Number Of Tracks ==
//! 3
//! == Track Entry #1 ==
//! DRAG5.SIT,0
//! ...
//! ```
//!
//! A track entry is `file,laps`; laps is 0 for a drag strip or a rally. The description file is plain text beside
//! the tournament. The game takes at most 16 events (`TRN_MAX_EVENTS`) and a circuit's laps from 1 to 20. The drag
//! flag says whether any event is a drag race, which is what makes the game ask for 2, 4 or 8 trucks. MTM2 ships
//! the three stock files and reads none.

use super::ghost::js;
use crate::text::{is_js_whitespace, js_trim};
use serde::{Deserialize, Serialize};

pub const TRN_MAX_EVENTS: usize = 16;
pub const TRN_MAX_LAPS: u32 = 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmTrnEvent {
    /// The track's SIT, as written (upper or lower case).
    pub file: String,
    /// Laps for a circuit; 0 for a drag strip or a rally.
    pub laps: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmTrn {
    pub name: String,
    /// The description's text file, beside the tournament; "" when none.
    pub description_file: String,
    pub has_drag: bool,
    pub events: Vec<MtmTrnEvent>,
    /// Not read by `write_trn`.
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// `/^==.*==\s*$/`: "==", then anything but a line terminator up to a later "==" followed only by whitespace.
fn is_label(line: &str) -> bool {
    if !line.starts_with("==") {
        return false;
    }
    let rest = &line[2..];
    // Every "==", overlapping ones included ("===" holds two).
    for (j, c) in rest.char_indices() {
        if matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
            return false;
        }
        if rest[j..].starts_with("==") && rest[j + 2..].chars().all(is_js_whitespace) {
            return true;
        }
    }
    false
}

/// `line.replace(/^==\s*|\s*==\s*$/g, "")` for a label line.
fn label_text(line: &str) -> &str {
    let s = line[2..].trim_start_matches(is_js_whitespace);
    // The first place from which whitespace, "==" and only whitespace run to the end.
    for (p, _) in s.char_indices() {
        let q = s[p..].trim_start_matches(is_js_whitespace);
        if let Some(after) = q.strip_prefix("==") {
            if after.chars().all(is_js_whitespace) {
                return &s[..p];
            }
        }
    }
    s
}

/// Read a .TRN; `None` when it has no tournament name label. `parseTrn` on bytes.
pub fn parse_trn(input: &[u8]) -> Option<MtmTrn> {
    parse_trn_text(&crate::text::decode_latin1(input))
}

/// `parseTrn` on a string.
pub fn parse_trn_text(text: &str) -> Option<MtmTrn> {
    // A Ctrl+Z ends a DOS text file; what follows is not read.
    let text = match text.find('\x1a') {
        Some(cut) => &text[..cut],
        None => text,
    };
    let lines = js::split_lines(text);
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut entries: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if is_label(lines[i]) {
            let label = label_text(lines[i]).to_lowercase();
            let value = if i + 1 < lines.len() && !is_label(lines[i + 1]) {
                i += 1;
                js_trim(lines[i]).to_string()
            } else {
                String::new()
            };
            if label.starts_with("track entry") {
                entries.push(value);
            } else if let Some(f) = fields.iter_mut().find(|(k, _)| *k == label) {
                f.1 = value;
            } else {
                fields.push((label, value));
            }
        }
        i += 1;
    }
    let get = |k: &str| fields.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    let name = get("tournament name")?.to_string();
    let mut warnings = Vec::new();
    let mut events = Vec::new();
    for entry in &entries {
        let comma = entry.rfind(',');
        let file = js_trim(comma.map_or(entry.as_str(), |c| &entry[..c]));
        if file.is_empty() {
            warnings.push("An empty track entry was skipped".to_string());
            continue;
        }
        let laps = comma.map_or(0.0, |c| js::parse_int(&entry[c + 1..]));
        events.push(MtmTrnEvent { file: file.to_string(), laps: if laps.is_finite() && laps > 0.0 { laps } else { 0.0 } });
    }
    let count = js::parse_int(get("number of tracks").unwrap_or(""));
    if count.is_finite() && count != events.len() as f64 {
        warnings.push(format!("Number Of Tracks says {}, the file lists {}", js::num(count), events.len()));
    }
    if events.len() > TRN_MAX_EVENTS {
        warnings.push(format!("More than {TRN_MAX_EVENTS} events: the game takes no more"));
    }
    Some(MtmTrn {
        name,
        description_file: get("tournament description file").unwrap_or("").to_string(),
        has_drag: js::parse_int(get("has drag race flag").unwrap_or("0")) > 0.0,
        events,
        warnings,
    })
}

/// Write a .TRN as the game does: CRLF lines, no closing Ctrl+Z. `warnings` is not written. `writeTrn`.
pub fn write_trn(trn: &MtmTrn) -> String {
    let mut lines = vec![
        "== Tournament Name ==".to_string(),
        trn.name.clone(),
        "== Tournament Description File ==".to_string(),
        trn.description_file.clone(),
        "== Has Drag Race Flag ==".to_string(),
        if trn.has_drag { "1" } else { "0" }.to_string(),
        "== Number Of Tracks ==".to_string(),
        trn.events.len().to_string(),
    ];
    for (index, event) in trn.events.iter().enumerate() {
        lines.push(format!("== Track Entry #{} ==", index + 1));
        lines.push(format!("{},{}", event.file, js::num(js::max(0.0, event.laps.trunc()))));
    }
    format!("{}\r\n", lines.join("\r\n"))
}
