//! Ports `src/mtm/series.ts`: Community Patch 4 tournament files (`Tournaments\*.trn` presets, `*.trs` seasons).
//!
//! Community Patch 4 2.0.52.4's tournament files, `Tournaments\*.trn` (presets) and `*.trs` (a season in progress;
//! `autosave.trs` the running one), OpenMTM2 docs/CP4_ENGINE_UPDATES.md 9.4. Text `key=value` lines after a first
//! line `MTM2 Series 1.0`; unknown keys are ignored and absent keys keep their defaults.
//!
//! ```text
//! .trn   NAME, DESCR, FORMAT (0 standard: at most 8 entrants, circuits and rallies; 1 drags only: 16),
//!        SCORING (0 classic, 1 championship), SONIC, AISPEED (absent: the player's), FIELD (opponents),
//!        ROUNDS (at most 128), R=<track file>,<pod>,<laps>,<weather> a round (weather 0 random; -2 reads as 0)
//! .trs   adds PROGRESS=1, CURROUND, PLAYERTRUCK, BANKED, ENTRANTS (at most 16),
//!        E=<truck file>,<pod>,<isPlayer>,<total points>,<name> an entrant,
//!        RP=<points>/<place>/<contested> a round's result for each entrant (the entrants' order, round after round),
//!        X=<hex> an entrant's opaque computer state (kept as written; may be ignored)
//! ```
//!
//! This module is the text codec only; what a game does with a season is its own.

use super::ghost::js;
use crate::text::js_trim;
use serde::{Deserialize, Serialize};

pub const SERIES_MAGIC: &str = "MTM2 Series 1.0";
pub const SERIES_MAX_ROUNDS: usize = 128;
pub const SERIES_MAX_ENTRANTS: usize = 16;
pub const SERIES_MAX_FILES: usize = 64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesRound {
    pub track: String,
    pub pod: String,
    pub laps: f64,
    pub weather: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesEntrant {
    pub truck: String,
    pub pod: String,
    pub player: bool,
    pub points: f64,
    pub name: String,
    pub ai: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesResult {
    pub points: f64,
    pub place: f64,
    pub contested: bool,
}

/// A season in progress (.trs).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesProgress {
    pub current_round: f64,
    pub player_truck: String,
    pub banked: f64,
    pub entrants: Vec<SeriesEntrant>,
    /// `results[round][entrant]`.
    pub results: Vec<Vec<SeriesResult>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Series {
    pub name: String,
    pub description: String,
    /// 0 standard, 1 drags only.
    pub format: u8,
    /// 0 classic, 1 championship.
    pub scoring: u8,
    pub sonic: bool,
    /// Percent, or `None` to keep the player's.
    pub ai_speed: Option<f64>,
    /// Opponents.
    pub field: f64,
    pub rounds: Vec<SeriesRound>,
    /// A season in progress (.trs), or `None` for a preset.
    pub progress: Option<SeriesProgress>,
}

/// `parseInt(v, 10)`, or `d` when that is not finite.
fn int(v: Option<&str>, d: f64) -> f64 {
    let n = js::parse_int(v.unwrap_or(""));
    if n.is_finite() { n } else { d }
}

fn int0(v: Option<&str>) -> f64 {
    int(v, 0.0)
}

/// `parseSeries` on bytes; `Err` with the TS `RangeError` message when the first line is not the magic.
pub fn parse_series(input: &[u8]) -> Result<Series, String> {
    parse_series_text(&crate::text::decode_latin1(input))
}

/// `parseSeries` on a string.
pub fn parse_series_text(text: &str) -> Result<Series, String> {
    let lines = js::split_lines(text);
    if js_trim(lines[0]) != SERIES_MAGIC {
        return Err(format!("series: the first line must be \"{SERIES_MAGIC}\""));
    }
    let mut out = Series {
        name: String::new(),
        description: String::new(),
        format: 0,
        scoring: 0,
        sonic: false,
        ai_speed: None,
        field: 7.0,
        rounds: Vec::new(),
        progress: None,
    };
    let mut entrants: Vec<SeriesEntrant> = Vec::new();
    let mut rp: Vec<SeriesResult> = Vec::new();
    let mut ai: Vec<String> = Vec::new();
    let (mut progress, mut current_round, mut player_truck, mut banked, mut entrant_count, mut round_count) =
        (false, 0.0, String::new(), 0.0, 0.0, -1.0);
    for raw in &lines[1..] {
        let Some(eq) = raw.find('=') else { continue };
        let key = js_trim(&raw[..eq]).to_uppercase();
        let value = js_trim(&raw[eq + 1..]);
        match key.as_str() {
            "NAME" => out.name = value.to_string(),
            "DESCR" => out.description = value.to_string(),
            "FORMAT" => out.format = if int0(Some(value)) == 1.0 { 1 } else { 0 },
            "SCORING" => out.scoring = if int0(Some(value)) == 1.0 { 1 } else { 0 },
            "SONIC" => out.sonic = int0(Some(value)) != 0.0,
            "AISPEED" => out.ai_speed = Some(int(Some(value), 100.0)),
            "FIELD" => out.field = js::max(0.0, int0(Some(value))),
            "ROUNDS" => round_count = js::min(SERIES_MAX_ROUNDS as f64, js::max(0.0, int0(Some(value)))),
            "R" => {
                if out.rounds.len() >= SERIES_MAX_ROUNDS {
                    continue;
                }
                let parts: Vec<&str> = value.split(',').map(js_trim).collect();
                let w = int0(parts.get(3).copied());
                out.rounds.push(SeriesRound {
                    track: parts.first().unwrap_or(&"").to_string(),
                    pod: parts.get(1).unwrap_or(&"").to_string(),
                    laps: js::max(1.0, int(parts.get(2).copied(), 1.0)),
                    weather: if w == -2.0 { 0.0 } else { w },
                });
            }
            "PROGRESS" => progress = int0(Some(value)) == 1.0,
            "CURROUND" => current_round = js::max(0.0, int0(Some(value))),
            "PLAYERTRUCK" => player_truck = value.to_string(),
            "BANKED" => banked = int0(Some(value)),
            "ENTRANTS" => entrant_count = js::min(SERIES_MAX_ENTRANTS as f64, js::max(0.0, int0(Some(value)))),
            "E" => {
                if entrants.len() >= SERIES_MAX_ENTRANTS {
                    continue;
                }
                let parts: Vec<&str> = value.split(',').collect();
                entrants.push(SeriesEntrant {
                    truck: js_trim(parts.first().unwrap_or(&"")).to_string(),
                    pod: js_trim(parts.get(1).unwrap_or(&"")).to_string(),
                    player: int0(parts.get(2).copied()) != 0.0,
                    points: int0(parts.get(3).copied()),
                    name: js_trim(&parts.get(4..).map(|p| p.join(",")).unwrap_or_default()).to_string(),
                    ai: None,
                });
            }
            "RP" => {
                let parts: Vec<&str> = value.split('/').collect();
                rp.push(SeriesResult {
                    points: int0(parts.first().copied()),
                    place: int0(parts.get(1).copied()),
                    contested: int0(parts.get(2).copied()) != 0.0,
                });
            }
            "X" => ai.push(value.to_string()),
            _ => {}
        }
    }
    if round_count >= 0.0 && out.rounds.len() as f64 > round_count {
        out.rounds.truncate(round_count as usize);
    }
    if progress {
        let mut list = if entrant_count != 0.0 {
            entrants.into_iter().take(entrant_count as usize).collect()
        } else {
            entrants
        };
        for (i, e) in list.iter_mut().enumerate() {
            e.ai = ai.get(i).cloned();
        }
        let results = if list.is_empty() { Vec::new() } else { rp.chunks(list.len()).map(<[_]>::to_vec).collect() };
        out.progress = Some(SeriesProgress { current_round, player_truck, banked, entrants: list, results });
    }
    Ok(out)
}

/// `writeSeries`: CRLF lines. `Err` with the TS `RangeError` message for more rounds or entrants than allowed.
pub fn write_series(s: &Series) -> Result<String, String> {
    if s.rounds.len() > SERIES_MAX_ROUNDS {
        return Err(format!("series: at most {SERIES_MAX_ROUNDS} rounds"));
    }
    let clean = |v: &str| v.replace(['\r', '\n'], " ");
    let mut out = vec![
        SERIES_MAGIC.to_string(),
        format!("NAME={}", clean(&s.name)),
        format!("DESCR={}", clean(&s.description)),
        format!("FORMAT={}", s.format),
        format!("SCORING={}", s.scoring),
        format!("SONIC={}", if s.sonic { 1 } else { 0 }),
    ];
    if let Some(ai) = s.ai_speed {
        out.push(format!("AISPEED={}", js::num(crate::js::round(ai))));
    }
    out.push(format!("FIELD={}", js::num(s.field)));
    out.push(format!("ROUNDS={}", s.rounds.len()));
    for r in &s.rounds {
        out.push(format!("R={},{},{},{}", clean(&r.track), clean(&r.pod), js::num(r.laps), js::num(r.weather)));
    }
    if let Some(p) = &s.progress {
        if p.entrants.len() > SERIES_MAX_ENTRANTS {
            return Err(format!("series: at most {SERIES_MAX_ENTRANTS} entrants"));
        }
        out.push("PROGRESS=1".to_string());
        out.push(format!("CURROUND={}", js::num(p.current_round)));
        out.push(format!("PLAYERTRUCK={}", clean(&p.player_truck)));
        out.push(format!("BANKED={}", js::num(p.banked)));
        out.push(format!("ENTRANTS={}", p.entrants.len()));
        for e in &p.entrants {
            out.push(format!(
                "E={},{},{},{},{}",
                clean(&e.truck),
                clean(&e.pod),
                if e.player { 1 } else { 0 },
                js::num(crate::js::round(e.points)),
                clean(&e.name)
            ));
        }
        for round in &p.results {
            for r in round {
                out.push(format!(
                    "RP={}/{}/{}",
                    js::num(crate::js::round(r.points)),
                    js::num(crate::js::round(r.place)),
                    if r.contested { 1 } else { 0 }
                ));
            }
        }
        for e in &p.entrants {
            if let Some(ai) = &e.ai {
                out.push(format!("X={ai}"));
            }
        }
    }
    Ok(format!("{}\r\n", out.join("\r\n")))
}
