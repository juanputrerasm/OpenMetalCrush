//! Ports `src/tv/lvl.ts`: the level file (.LVL) of Terminal Velocity, Fury3 and Hellbender.
//!
//! Positional: each header line names one side file or holds one value. `NULL.xxx` in a slot means the level has
//! none (see [`is_null_asset_name`]).
//!
//! ```text
//! 1   Hellbender briefing .TXT (null.txt in every TV and Fury3 level)
//! 2   the .RAW heightfield, or a .TNL spine for a tunnel level
//! 3   .CLR colour grid          4   .ACT palette (its fog map: same stem, .MAP)
//! 5   .TEX texture list (its type table: same stem, .TTY)
//! 7   .PUP powerups             8   .ANI texture animations       9   .TDF tunnels
//! 10  the sky: a 64x64 .RAW, or STARS.VOX / SPACE.VOX for a star field
//! 11  the sky's .ACT
//! 12  .DEF object placements    13  .NAV navigation points
//! 14  music                     16  .LTE lighting map
//! 17-21  sun vector, shadow intensity, sun position, sun intensity, level value
//! 22  the display name, in levels that carry one
//! ```
//!
//! Hellbender adds records (its "!New ground additions" block is what identifies it) and reads its side files on
//! its own placement scale; see `coords`.

use crate::js::{or_zero, parse_int};
use crate::pod::{normalize_pod_path, pod_path_title};
use crate::text::{decode_latin1, js_trim};
use serde::Serialize;
use std::convert::Infallible;

/// Which game family wrote a level. Serializes as the TS string. Ports `TvLvlOrigin`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TvLvlOrigin {
    /// Terminal Velocity or Fury3: `"TV/F3"`.
    #[serde(rename = "TV/F3")]
    TvF3,
    /// Hellbender: `"HB"`.
    #[serde(rename = "HB")]
    Hb,
}

impl TvLvlOrigin {
    /// The TS spelling, `"TV/F3"` or `"HB"`, as the `origin` argument of the placement converters takes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TvF3 => "TV/F3",
            Self::Hb => "HB",
        }
    }
}

/// A parsed .LVL header. Ports `TvLvl`. Names are normalized as archive paths (`normalize_pod_path`) and `None`
/// past the end of the file; numbers are JavaScript numbers (a sun triple can hold NaN, as the TS's does).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TvLvl {
    pub origin: TvLvlOrigin,
    pub line_count: usize,
    /// Whether the header runs to line 21; shorter files are not level headers.
    pub complete: bool,
    /// Line 22, when it is a real name (not a label, comment or "null").
    pub display_name: Option<String>,
    pub briefing_name: Option<String>,
    pub raw_or_tnl_name: Option<String>,
    pub clr_name: Option<String>,
    pub act_name: Option<String>,
    pub tex_name: Option<String>,
    pub pup_name: Option<String>,
    pub ani_name: Option<String>,
    pub tdf_name: Option<String>,
    pub sky_name: Option<String>,
    pub sky_act_name: Option<String>,
    pub def_name: Option<String>,
    pub nav_name: Option<String>,
    /// Line 14 as written.
    pub music_line: Option<String>,
    pub lte_name: Option<String>,
    pub sun_vector: Option<[f64; 3]>,
    pub shadow_intensity: Option<f64>,
    pub sun_position: Option<[f64; 3]>,
    pub sun_intensity: Option<f64>,
    pub level_value: Option<f64>,
}

/// `NULL.xxx`, or nothing (`None` or empty): the slot names no file. Case-sensitive, as the TS is; the parsed names
/// are already upper-cased. Ports `isNullAssetName`.
pub fn is_null_asset_name(name: Option<&str>) -> bool {
    match name {
        None => true,
        Some(n) => n.is_empty() || n.starts_with("NULL."),
    }
}

/// Hellbender's .LVL carries a "!New ground additions" block (a line that trims to it); TV and Fury3 never do. Ports
/// `detectTvLvlOrigin`.
pub fn detect_tv_lvl_origin<S: AsRef<str>>(lines: &[S]) -> TvLvlOrigin {
    if lines.iter().any(|line| js_trim(line.as_ref()) == "!New ground additions") {
        TvLvlOrigin::Hb
    } else {
        TvLvlOrigin::TvF3
    }
}

/// Parses a .LVL header. Ports `parseTvLvl` (bytes form; the TS also takes a string). The TS never throws for any
/// input, so neither does this: the error type is [`Infallible`].
pub fn parse_tv_lvl(bytes: &[u8]) -> Result<TvLvl, Infallible> {
    let text = decode_latin1(bytes).replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let at = |i: usize| lines.get(i).copied();
    let name = |i: usize| at(i).map(normalize_pod_path);
    let mut display_name = None;
    if lines.len() > 22 {
        let candidate = js_trim(lines[22]);
        if !candidate.is_empty()
            && !candidate.starts_with('!')
            && !candidate.starts_with(';')
            && candidate.to_lowercase() != "null"
        {
            display_name = Some(candidate.to_string());
        }
    }
    Ok(TvLvl {
        origin: detect_tv_lvl_origin(&lines),
        line_count: lines.len(),
        complete: lines.len() >= 22,
        display_name,
        briefing_name: name(1),
        raw_or_tnl_name: name(2),
        clr_name: name(3),
        act_name: name(4),
        tex_name: name(5),
        pup_name: name(7),
        ani_name: name(8),
        tdf_name: name(9),
        sky_name: name(10),
        sky_act_name: name(11),
        def_name: name(12),
        nav_name: name(13),
        music_line: at(14).map(str::to_string),
        lte_name: name(16),
        sun_vector: at(17).and_then(int_triplet),
        shadow_intensity: at(18).map(leading_int),
        sun_position: at(19).and_then(int_triplet),
        sun_intensity: at(20).map(leading_int),
        level_value: at(21).map(leading_int),
    })
}

/// A level's name from its entry name when the header carries none: the title without `.LVL`. Ports
/// `tvLvlFallbackName`.
pub fn tv_lvl_fallback_name(entry_name: &str) -> String {
    let title = pod_path_title(entry_name);
    match title.strip_suffix(".LVL") {
        Some(stem) => stem.to_string(),
        None => title,
    }
}

/// `intTriplet`: `parseInt` of the first three trimmed parts (NaN kept), or `None` under three parts.
fn int_triplet(value: &str) -> Option<[f64; 3]> {
    let parts: Vec<&str> = value.split(',').collect();
    if parts.len() < 3 {
        return None;
    }
    Some([parse_int(js_trim(parts[0])), parse_int(js_trim(parts[1])), parse_int(js_trim(parts[2]))])
}

/// `leadingInt`: `parseInt(value.trim(), 10) || 0`.
fn leading_int(value: &str) -> f64 {
    or_zero(parse_int(js_trim(value)))
}
