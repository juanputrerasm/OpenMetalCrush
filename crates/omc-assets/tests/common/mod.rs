//! The reference tracks as `tools/sim-traces.mjs` mounts and builds them (and `tools/render-build.mjs`): retail MTM2's
//! archives in their POD.INI order with GAME.POD, an add-on track POD before them, and the other games' folders beside
//! them, each track built in its game's scope. Skips when the games or the fixtures are absent.
#![allow(dead_code)]

use omc_assets::install::{find_case_insensitive, mount_file, mount_game_folder};
use omc_assets::pod_set::{Mount, PodSet};
use base64::Engine;
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const RETAIL: [&str; 20] = [
    "STARTUP.POD", "MUSIC.POD", "SOUND.POD", "TRUCK2.POD", "COCKPIT.POD", "UI.POD", "TPARK.POD", "ALASKA.POD", "JUNK.POD", "CRAZY98.POD",
    "SNAKE.POD", "MAIN.POD", "AZTEC.POD", "OUTBACK.POD", "ROCKQRY.POD", "BAJA.POD", "SUMMIT1.POD", "SUMMIT2.POD", "SUMMIT3.POD", "GAME.POD",
];
pub const FALLBACK_TRUCK: &str = "BIGFOOT.TRK";

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}
pub fn games() -> PathBuf {
    std::env::var_os("OPENMTM2_GAMES").map(PathBuf::from).unwrap_or_else(|| home().join("games"))
}
pub fn track_pods() -> PathBuf {
    std::env::var_os("OMC_TRACK_PODS").map(PathBuf::from).unwrap_or_else(|| home().join("dev"))
}
pub fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// Retail MTM2's archives, or `None` without the install.
pub fn retail() -> Option<Vec<Mount>> {
    let stock = games().join("mtm2");
    let mut out = Vec::new();
    for n in RETAIL {
        let path = find_case_insensitive(&stock, n)?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        out.push(mount_file(&path, &name).ok()?);
    }
    Some(out)
}

/// A reference track: its POD when it is an add-on, the SIT (None: the POD's one level), the game and the grid's
/// vehicles for another game's track.
pub struct RefTrack {
    pub name: &'static str,
    pub sit: Option<&'static str>,
    pub pod: Option<PathBuf>,
    pub game: Option<(&'static str, &'static str)>,
    pub vehicles: Option<Vec<String>>,
}

fn list(game: &str, files: &[&str]) -> Vec<String> {
    files.iter().map(|f| format!("{game}:{f}")).collect()
}

pub fn ref_track(name: &str) -> Option<RefTrack> {
    let stock = games().join("mtm2");
    let pods = track_pods();
    let evo1 = list("EVO1", &["CBLS24.TRK", "DDRT.TRK", "GJST4D4.TRK", "LRX300A.TRK", "PATHXE4.TRK", "T4SR54.TRK", "TTAX4.TRK", "CBLS2D2.TRK"]);
    let evo2 = list("EVO2", &["AJWS.TRK", "AMT.TRK", "CBK54.TRK", "DR1RS4.TRK", "FRSC4.TRK", "JGCRSUV.TRK", "IQX441.TRK", "CBLS2D2.TRK"]);
    let cpr = list("CPR", &["DAVIS.CAR", "PENSKE1.CAR", "RAHAL1.CAR", "TARGET1.CAR", "NEWMAN1.CAR", "WALKER.CAR", "PACWEST1.CAR", "GREEN.CAR"]);
    let t = |name, sit, pod: Option<PathBuf>, game, vehicles| RefTrack { name, sit, pod, game, vehicles };
    Some(match name {
        "TPARK" => t("TPARK", Some("WORLD\\TPARK.SIT"), None, None, None),
        "SNAKE" => t("SNAKE", Some("WORLD\\SNAKE.SIT"), None, None, None),
        "CIRC5" => t("CIRC5", Some("WORLD\\CIRC5.SIT"), None, None, None),
        "DEMO" => t("DEMO", Some("WORLD\\DEMO.SIT"), None, None, None),
        "ZO0NKITC" => t("ZO0NKITC", Some("WORLD\\ZO0NKITC.SIT"), Some(stock.join("Zo0NKitchen2.pod")), None, None),
        "BEAVER" => t("BEAVER", None, Some(pods.join("carma2conversion/out/BEAVER.POD")), None, None),
        "CHICAGO" => t("CHICAGO", None, Some(pods.join("mm1conversion/out/CHICAGO.POD")), None, None),
        "LIBCITY" => t("LIBCITY", None, Some(pods.join("gta3conversion/out/LIBCITY.POD")), None, None),
        "CTARCADE" => t("CTARCADE", None, Some(pods.join("crazytaxiconversion/out/CTARCADE.POD")), None, None),
        "ASPEN" => t("ASPEN", Some("WORLD\\ASPEN.SIT"), None, Some(("EVO1", "evo1")), Some(evo1)),
        "THEHILL" => t("THEHILL", Some("WORLD\\THEHILL.SIT"), None, Some(("EVO1", "evo1")), Some(evo1)),
        "QUARRY" => t("QUARRY", Some("WORLD\\QUARRY.SIT"), None, Some(("EVO2", "evo2")), Some(evo2)),
        "DESERT" => t("DESERT", Some("WORLD\\DESERT.SIT"), None, Some(("EVO2", "evo2")), Some(evo2)),
        "EGYPT" => t("EGYPT", Some("WORLD\\EGYPT.SIT"), None, Some(("EVO2", "evo2")), Some(evo1)),
        "FM109" => t("FM109", Some("WORLD\\FM109.SIT"), None, Some(("EVO2", "evo2")), Some(evo2)),
        "LAGUNA" => t("LAGUNA", Some("WORLD\\LAGUNA.SIT"), None, Some(("CPR", "cpr")), Some(cpr)),
        "MICHIGAN" => t("MICHIGAN", Some("WORLD\\MICHIGAN.SIT"), None, Some(("CPR", "cpr")), Some(cpr)),
        _ => return None,
    })
}

/// The track's view of the archives and its SIT path, or `None` when its files are absent.
pub fn mount_track(t: &RefTrack) -> Option<(PodSet, String)> {
    let mut mounts = Vec::new();
    if let Some(pod) = &t.pod {
        if !pod.exists() {
            return None;
        }
        let name = pod.file_name()?.to_string_lossy().into_owned();
        mounts.push(mount_file(pod, &name).ok()?);
    }
    let pod_sit = mounts.first().and_then(|m| {
        m.archive.entries.iter().map(|e| e.name.clone()).find(|n| {
            let u = n.to_uppercase();
            u.starts_with("WORLD\\") && u[6..].find('\\').is_none() && (u.ends_with(".SIT") || u.ends_with(".SI2") || u.ends_with(".SI3"))
        })
    });
    mounts.extend(retail()?);
    if let Some((game, dir)) = t.game {
        // Every game folder present, beside the MTM2 install, as tools/sim-traces.mjs mounts them.
        for (game, dir) in [("EVO1", "evo1"), ("EVO2", "evo2"), ("CPR", "cpr")] {
            if let Some(m) = mount_game_folder(&games().join(dir), game) {
                mounts.extend(m);
            }
        }
        if !games().join(dir).exists() {
            return None;
        }
        return Some((PodSet::new(mounts).scoped(game), t.sit?.to_string()));
    }
    let sit = t.sit.map(String::from).or(pod_sit)?;
    Some((PodSet::new(mounts), sit))
}

/// The race's trucks for a track: its grid's vehicles, else the fallback truck.
pub fn truck_files(t: &RefTrack) -> Vec<String> {
    t.vehicles.clone().unwrap_or_else(|| vec![FALLBACK_TRUCK.to_string()])
}

pub fn exists(p: &Path) -> bool {
    p.exists()
}

// ---- JSON compared within the tolerances ----

/// A typed array of the fixture as numbers: `$typed` names its element type; an ArrayBuffer's comes from its key.
pub fn decode_typed(v: &Value, key: &str) -> Option<Vec<f64>> {
    let o = v.as_object()?;
    let ty = o.get("$typed")?.as_str()?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(o.get("base64")?.as_str()?).ok()?;
    let ty = if ty == "ArrayBuffer" {
        match key {
            "heights" | "tileMap" | "ra0" | "ra1" => "Uint8Array",
            "heightsFt" | "fineFt" | "levelFt" => "Float32Array",
            "clr" => "Uint16Array",
            "textureValues" => "Int32Array",
            _ => "Uint8Array",
        }
    } else {
        ty
    };
    Some(match ty {
        "Uint8Array" | "Uint8ClampedArray" => bytes.iter().map(|&b| b as f64).collect(),
        "Int8Array" => bytes.iter().map(|&b| b as i8 as f64).collect(),
        "Uint16Array" => bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c) as f64).collect(),
        "Int16Array" => bytes.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f64).collect(),
        "Uint32Array" => bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c) as f64).collect(),
        "Int32Array" => bytes.as_chunks::<4>().0.iter().map(|c| i32::from_le_bytes(*c) as f64).collect(),
        "Float32Array" => bytes.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c) as f64).collect(),
        "Float64Array" => bytes.as_chunks::<8>().0.iter().map(|c| f64::from_le_bytes(*c)).collect(),
        _ => return None,
    })
}

pub fn close(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() <= 1e-6_f64.max(1e-5 * a.abs().max(b.abs()))
}

pub fn numbers_equal(a: f64, b: f64) -> bool {
    if a.fract() == 0.0 && b.fract() == 0.0 {
        a == b
    } else {
        close(a, b)
    }
}

pub fn compare_numbers(rust: &[f64], ts: &[f64], path: &str) -> Result<(), String> {
    if rust.len() != ts.len() {
        return Err(format!("{path}.length: rust {} ts {}", rust.len(), ts.len()));
    }
    for (i, (a, b)) in rust.iter().zip(ts).enumerate() {
        if !numbers_equal(*a, *b) {
            return Err(format!("{path}[{i}]: rust {a} ts {b}"));
        }
    }
    Ok(())
}

/// `rust` against the fixture's `ts`. Rust's typed arrays are `{ "$rust": n }`, an index into `side`.
pub fn compare(rust: &Value, ts: &Value, path: &str, key: &str, side: &[Vec<f64>]) -> Result<(), String> {
    if let Some(i) = rust.as_object().and_then(|o| o.get("$rust")).and_then(Value::as_u64) {
        let ts = match decode_typed(ts, key) {
            Some(t) => t,
            None => ts.as_array().ok_or_else(|| format!("{path}: the fixture has no array"))?.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect(),
        };
        return compare_numbers(&side[i as usize], &ts, path);
    }
    if let Some(t) = decode_typed(ts, key) {
        let r: Vec<f64> = rust.as_array().ok_or_else(|| format!("{path}: rust {} where the fixture has a typed array", short(rust)))?
            .iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect();
        return compare_numbers(&r, &t, path);
    }
    match (rust, ts) {
        (Value::Number(a), Value::Number(b)) => {
            if numbers_equal(a.as_f64().unwrap(), b.as_f64().unwrap()) { Ok(()) } else { Err(format!("{path}: rust {a} ts {b}")) }
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                return Err(format!("{path}.length: rust {} ts {}", a.len(), b.len()));
            }
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                compare(x, y, &format!("{path}[{i}]"), key, side)?;
            }
            Ok(())
        }
        (Value::Object(a), Value::Object(b)) => {
            let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                let (x, y) = (a.get(k).unwrap_or(&Value::Null), b.get(k).unwrap_or(&Value::Null));
                compare(x, y, &format!("{path}.{k}"), k, side)?;
            }
            Ok(())
        }
        (a, b) if a == b => Ok(()),
        (a, b) => Err(format!("{path}: rust {} ts {}", short(a), short(b))),
    }
}

pub fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 200 { format!("{}...", &s[..200]) } else { s }
}

