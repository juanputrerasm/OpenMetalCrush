//! Ports `src/mtm/loc.ts`: the TRI Message System (`.LOC`, MONSTER.EXE 0x522f50), message replacements.
//!
//! MTM2's UI.POD carries MTM2-FUN.LOC (joke wordings) and MTM2-PIG.LOC (Pig Latin).
//!
//! ```text
//! TRI Message System
//! 256
//! LOC
//! @@TAG        the message as the game writes it (one or more lines)
//! @@STRING     what to show instead (one or more lines)
//! @@COMMENT    ignored lines
//! ...
//! @@END        stops reading (so does the end of the file)
//! ```
//!
//! Lines inside a TAG or STRING block are joined with "\n" (a leading empty line vanishes). A pair is stored when
//! the next @@TAG, @@END or the end of the file arrives. Files whose first three lines differ are ignored.

use super::sun::{js_parse_int, split_js_lines};
use crate::text::decode_latin1;
use serde::Serialize;

/// One replacement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocMessage {
    pub tag: String,
    pub text: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Tag,
    String,
    Comment,
}

/// Read a .LOC (bytes, latin1); `None` when its header is not the TRI Message System's. `parseLoc`.
pub fn parse_loc(input: &[u8]) -> Option<Vec<LocMessage>> {
    parse_loc_text(&decode_latin1(input))
}

/// `parseLoc` on a string.
pub fn parse_loc_text(text: &str) -> Option<Vec<LocMessage>> {
    let rows = split_js_lines(text);
    if rows[0] != "TRI Message System"
        || js_parse_int(rows.get(1).copied().unwrap_or("")) != 256.0
        || rows.get(2).copied() != Some("LOC")
    {
        return None;
    }
    let mut out = Vec::new();
    let mut mode: Option<Mode> = None;
    let (mut tag, mut body) = (String::new(), String::new());
    // A line is appended after a "\n" only once the block holds something, as the game does.
    let append = |block: &mut String, row: &str| {
        if !block.is_empty() {
            block.push('\n');
        }
        block.push_str(row);
    };
    let flush =
        |mode: Option<Mode>, tag: &mut String, body: &mut String, out: &mut Vec<LocMessage>| {
            if mode.is_some() {
                out.push(LocMessage {
                    tag: tag.clone(),
                    text: body.clone(),
                });
            }
            tag.clear();
            body.clear();
        };
    for row in rows.iter().skip(3) {
        if row.starts_with("@@TAG") {
            flush(mode, &mut tag, &mut body, &mut out);
            mode = Some(Mode::Tag);
            continue;
        }
        if row.starts_with("@@STRING") {
            mode = Some(Mode::String);
            continue;
        }
        if row.starts_with("@@COMMENT") {
            mode = Some(Mode::Comment);
            continue;
        }
        if row.starts_with("@@END") {
            break;
        }
        match mode {
            Some(Mode::Tag) => append(&mut tag, row),
            Some(Mode::String) => append(&mut body, row),
            _ => {}
        }
    }
    flush(mode, &mut tag, &mut body, &mut out);
    Some(out)
}
