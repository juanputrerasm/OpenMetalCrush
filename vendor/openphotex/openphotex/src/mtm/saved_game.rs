//! Ports `src/mtm/saved-game.ts`: Monster Truck Madness 2's saved game (`*.mtm`), text reader and writer.
//!
//! A race in progress, written by `CRace` in RACE.CPP (0x41ae80 / 0x41aea2) and read back by 0x41a557, then
//! resumed (0x418c20). Text, one value per line:
//!
//! ```text
//! MonsterTruckMadness 2.00          the version line; another is refused ("Invalid saved game version string")
//! <player's truck>                  a truck catalogue name (the TRK's file name), matched ignoring case
//! <race>                            the race's index in the game's track catalogue (CRace + 0xa548)
//! <laps>                            the race's laps (+0xa54c; a Summit Rumble's minutes)
//! <trucks>                          how many trucks race (+0xa0f8), then for each:
//!   <truck>                           its catalogue name
//!   <tire cut>, <suspension>, <transfer>   its Garage setup, one per line (0x4c11e0, 0x4c1210, 0x4c1300)
//! <weather>                         the weather (0x657878)
//! <a SIT>                           the whole situation as the "Save situation" writer prints it (0x553230):
//!                                   the level's header with the race clock, every truck's record with its motion,
//!                                   damage and race progress, then the level's objects, course, stadium, backdrop
//! ```
//!
//! The game reads the head with fgets and fscanf and hands the rest of the file to its SIT loader (0x551f90). Pure
//! text, windows-1252, lines CR LF as the game writes them on Windows. Format only: what a port does with the race
//! is its own.
//!
//! Community Patch 4 2.0.52.4 adds, only when needed (OpenMTM2 docs/CP4_ENGINE_UPDATES.md 11):
//!
//! ```text
//! @si3 <situation file name>        right after the weather line, on a track format version 6 (.SI3) track
//! *** CPX Race State ***            after the saved situation, while a .CPX governs the level, then a count and
//! <count>                           one `<penalty ms>,<course being followed>` line a truck in saved vehicle order
//! ```

use super::ghost::js;
use crate::text::{encode_windows1252, js_trim};
use serde::{Deserialize, Serialize};

pub const MTM2_SAVED_GAME_HEADER: &str = "MonsterTruckMadness 2.00";
pub const MTM2_SAVED_GAME_SI3: &str = "@si3 ";
pub const MTM2_SAVED_GAME_CPX: &str = "*** CPX Race State ***";

/// One truck of a saved game: its catalogue name and Garage setup.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2SavedTruck {
    pub file: String,
    /// 0, 1, 2: shallow, medium, deep.
    pub tire_cut: f64,
    /// 0, 1, 2: soft, medium, hard.
    pub suspension: f64,
    /// The transfer slider, 0..2000.
    pub transfer: f64,
}

/// CP4's `.CPX` race state of one truck.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2SavedCpxTruck {
    pub penalty_ms: f64,
    pub course: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2SavedGame {
    pub player_truck: String,
    pub race_index: f64,
    pub laps: f64,
    pub trucks: Vec<Mtm2SavedTruck>,
    pub weather: f64,
    /// The situation, a SIT's text.
    pub sit: String,
    /// A .SI3 track's situation file name (CP4's `@si3` line).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub si3: Option<String>,
    /// CP4's `.CPX` race state, a truck each in saved vehicle order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpx_state: Option<Vec<Mtm2SavedCpxTruck>>,
}

/// `String(Math.trunc(Number(v) || 0))`.
fn int_text(v: f64) -> String {
    js::num(if v.is_nan() { 0.0 } else { v.trunc() })
}

/// A saved game's text as bytes, CR LF line ends; `sit` is appended as given (its own line ends made CR LF).
/// `Err` with the TS `RangeError` message for a character windows-1252 cannot hold. `writeMtm2SavedGame`.
pub fn write_mtm2_saved_game(game: &Mtm2SavedGame) -> Result<Vec<u8>, String> {
    let mut head = vec![
        MTM2_SAVED_GAME_HEADER.to_string(),
        game.player_truck.clone(),
        int_text(game.race_index),
        int_text(game.laps),
        game.trucks.len().to_string(),
    ];
    for t in &game.trucks {
        head.extend([t.file.clone(), int_text(t.tire_cut), int_text(t.suspension), int_text(t.transfer)]);
    }
    head.push(int_text(game.weather));
    if let Some(si3) = game.si3.as_deref().filter(|s| !s.is_empty()) {
        head.push(format!("{MTM2_SAVED_GAME_SI3}{si3}"));
    }
    let sit = game.sit.replace("\r\n", "\n").replace('\r', "\n");
    let cpx = match &game.cpx_state {
        Some(state) => format!(
            "{MTM2_SAVED_GAME_CPX}\n{}\n{}{}",
            state.len(),
            state.iter().map(|t| format!("{},{}", int_text(t.penalty_ms), int_text(t.course))).collect::<Vec<_>>().join("\n"),
            if state.is_empty() { "" } else { "\n" }
        ),
        None => String::new(),
    };
    let sit = if sit.ends_with('\n') { sit } else { format!("{sit}\n") };
    let text = format!("{}\n{sit}{cpx}", head.join("\n")).replace('\n', "\r\n");
    encode_windows1252(&text).map_err(|i| {
        format!("\"{}\" cannot be written in a saved game.", text.chars().nth(i).map(String::from).unwrap_or_default())
    })
}

/// `parseInt(s, 10) || 0`.
fn int_or0(s: &str) -> f64 {
    let v = js::parse_int(s);
    if v.is_nan() || v == 0.0 { 0.0 } else { v }
}

/// Read a saved game. `Err` with the TS `Error` message on a file whose first line is not the version line, as
/// the game refuses it. `parseMtm2SavedGame` on bytes.
pub fn parse_mtm2_saved_game(input: &[u8]) -> Result<Mtm2SavedGame, String> {
    parse_mtm2_saved_game_text(&crate::text::decode_latin1(input))
}

/// `parseMtm2SavedGame` on a string.
pub fn parse_mtm2_saved_game_text(text: &str) -> Result<Mtm2SavedGame, String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    if js_trim(lines[0]) != MTM2_SAVED_GAME_HEADER {
        return Err(format!("Invalid saved game version string ({})", lines[0]));
    }
    let mut at = 1;
    // `(lines[at++] ?? "").trim()`.
    let line = |at: &mut usize| {
        let v = js_trim(lines.get(*at).copied().unwrap_or(""));
        *at += 1;
        v
    };
    let player_truck = line(&mut at).to_string();
    let race_index = int_or0(line(&mut at));
    let laps = int_or0(line(&mut at));
    let count = js::max(0.0, js::min(64.0, int_or0(line(&mut at))));
    let mut trucks = Vec::new();
    for _ in 0..count as usize {
        let file = line(&mut at).to_string();
        let tire_cut = int_or0(line(&mut at));
        let suspension = int_or0(line(&mut at));
        let transfer = int_or0(line(&mut at));
        trucks.push(Mtm2SavedTruck { file, tire_cut, suspension, transfer });
    }
    let weather = int_or0(line(&mut at));
    let mut si3 = None;
    if lines.get(at).is_some_and(|l| l.starts_with(MTM2_SAVED_GAME_SI3)) {
        let l = line(&mut at);
        si3 = Some(js_trim(l.get(MTM2_SAVED_GAME_SI3.len()..).unwrap_or("")).to_string());
    }
    let rest = lines.get(at..).unwrap_or(&[]);
    let block = rest.iter().position(|l| js_trim(l) == MTM2_SAVED_GAME_CPX);
    let cpx_state = block.map(|b| {
        let n = js::max(0.0, js::min(64.0, int_or0(rest.get(b + 1).copied().unwrap_or(""))));
        (0..n as usize)
            .map(|k| {
                let v: Vec<f64> = rest.get(b + 2 + k).copied().unwrap_or("").split(',').map(int_or0).collect();
                Mtm2SavedCpxTruck { penalty_ms: v.first().copied().unwrap_or(0.0), course: v.get(1).copied().unwrap_or(0.0) }
            })
            .collect()
    });
    let sit = match block {
        Some(b) => format!("{}\n", rest[..b].join("\n")),
        None => rest.join("\n"),
    };
    Ok(Mtm2SavedGame {
        player_truck,
        race_index,
        laps,
        trucks,
        weather,
        sit,
        si3: si3.filter(|s| !s.is_empty()),
        cpx_state,
    })
}
