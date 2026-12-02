//! Ports `src/mtm/player-pro.ts`: MTM2's drivers (`player.pro` in the game folder), text reader and writer.
//!
//! OpenMTM2 docs/MONSTER_EXE_ANALYSIS.md 16: text, one value a line, CR LF. The file version, the number of
//! drivers, the selected driver (1-based), then each driver. A driver's lines depend on the version (the game
//! writes 103 and refuses anything newer):
//!
//! ```text
//! name                                   every version
//! an integer                             103
//! an integer, then seven text lines      102 and 103
//! a count, then a text line and an integer for each   101 to 103
//! three integers, a truck, a track, four integers     every version
//! ```
//!
//! The four integers at the end default to 1, 1, 600, 1; read as the Garage setup they are the tire cut, the
//! suspension and the transfer setting, then one more setting (a hypothesis in the analysis).

use super::ghost::js;
use crate::text::js_trim;
use serde::{Deserialize, Serialize};

/// The version MTM2 2.00.42 writes; the reader takes 100 to this.
pub const PLAYER_PRO_VERSION: u32 = 103;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmDriverPair {
    pub text: String,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmDriver {
    pub name: String,
    /// Version 103's integer (`+0x88`).
    pub extra: f64,
    /// Version 102's integer (`+0xa0`, kept as a byte).
    pub flag: f64,
    /// Version 102's seven text lines.
    pub texts: Vec<String>,
    /// Version 101's pairs.
    pub pairs: Vec<MtmDriverPair>,
    /// The three integers before the truck (`+0x40`, `+0x30`, `+0x44`).
    pub numbers: [f64; 3],
    pub truck: String,
    pub track: String,
    /// The last four integers (`+0x78`, `+0x7c`, `+0x80`, `+0x84`).
    pub settings: [f64; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtmPlayerPro {
    pub version: f64,
    /// 1-based, as the file keeps it.
    pub selected: f64,
    pub drivers: Vec<MtmDriver>,
}

/// A driver as the game makes a new one (`0x4da110`). `newMtmDriver`.
pub fn new_mtm_driver(name: &str, truck: &str, track: &str) -> MtmDriver {
    MtmDriver {
        name: name.to_string(),
        extra: 0.0,
        flag: 0.0,
        texts: vec![String::new(); 7],
        pairs: Vec::new(),
        numbers: [0.0; 3],
        truck: truck.to_string(),
        track: track.to_string(),
        settings: [1.0, 1.0, 600.0, 1.0],
    }
}

/// `parseInt(line.trim(), 10)`, 0 when not finite.
fn int(line: Option<&str>) -> f64 {
    let v = js::parse_int(js_trim(line.unwrap_or("")));
    if v.is_finite() { v } else { 0.0 }
}

/// Read `player.pro`; `None` when the file is not one (no version line, or a version the game would refuse).
/// `parseMtmPlayerPro` on bytes.
pub fn parse_mtm_player_pro(input: &[u8]) -> Option<MtmPlayerPro> {
    parse_mtm_player_pro_text(&crate::text::decode_latin1(input))
}

/// `parseMtmPlayerPro` on a string.
pub fn parse_mtm_player_pro_text(text: &str) -> Option<MtmPlayerPro> {
    let lines = js::split_lines(text);
    let mut i = 0;
    // `lines[i++]`.
    let next = |i: &mut usize| {
        let l = lines.get(*i).copied();
        *i += 1;
        l
    };
    let version = int(next(&mut i));
    if !(100.0..=PLAYER_PRO_VERSION as f64).contains(&version) {
        return None;
    }
    let count = int(next(&mut i));
    let selected = int(next(&mut i));
    let selected = if selected == 0.0 { 1.0 } else { selected };
    let mut drivers = Vec::new();
    let mut d = 0.0;
    while d < count && i < lines.len() {
        let mut driver = new_mtm_driver(next(&mut i).unwrap_or(""), "", "");
        if version >= 103.0 {
            driver.extra = int(next(&mut i));
        }
        if version >= 102.0 {
            driver.flag = (crate::js::to_int32(int(next(&mut i))) & 0xff) as f64;
            driver.texts = (0..7).map(|_| next(&mut i).unwrap_or("").to_string()).collect();
        }
        if version >= 101.0 {
            let pairs = js::max(0.0, int(next(&mut i)));
            let mut p = 0.0;
            while p < pairs && i < lines.len() {
                let text = next(&mut i).unwrap_or("").to_string();
                driver.pairs.push(MtmDriverPair { text, value: int(next(&mut i)) });
                p += 1.0;
            }
        }
        driver.numbers = [int(next(&mut i)), int(next(&mut i)), int(next(&mut i))];
        driver.truck = next(&mut i).unwrap_or("").to_string();
        driver.track = next(&mut i).unwrap_or("").to_string();
        driver.settings = [int(next(&mut i)), int(next(&mut i)), int(next(&mut i)), int(next(&mut i))];
        drivers.push(driver);
        d += 1.0;
    }
    Some(MtmPlayerPro { version, selected, drivers })
}

/// The file's text, version 103, as the game writes it (CR LF lines). `selected` defaults to 1.
/// `writeMtmPlayerPro`.
pub fn write_mtm_player_pro(selected: Option<f64>, drivers: &[MtmDriver]) -> String {
    let mut out: Vec<String> =
        vec![PLAYER_PRO_VERSION.to_string(), drivers.len().to_string(), js::num(selected.unwrap_or(1.0))];
    for d in drivers {
        out.push(d.name.clone());
        out.push(js::num(d.extra.trunc()));
        out.push((crate::js::to_int32(d.flag.trunc()) & 0xff).to_string());
        for t in 0..7 {
            out.push(d.texts.get(t).cloned().unwrap_or_default());
        }
        out.push(d.pairs.len().to_string());
        for p in &d.pairs {
            out.push(p.text.clone());
            out.push(js::num(p.value.trunc()));
        }
        out.extend(d.numbers.iter().map(|n| js::num(n.trunc())));
        out.push(d.truck.clone());
        out.push(d.track.clone());
        out.extend(d.settings.iter().map(|n| js::num(n.trunc())));
    }
    format!("{}\r\n", out.join("\r\n"))
}
