//! The tracks and trucks an install offers, as plain data: the entries OpenMTM2's `src/worker/catalog.js`
//! (`buildCatalog`) returns, which the menus and the race rules read. `omc-assets::catalog` builds them from the
//! mounted archives; they are here so the pure rules (menu-data, race-setup, demo-pick, tournaments) can take them.

use crate::truck_files::{listed_truck, truck_stem};
use serde::{Deserialize, Serialize};

/// A track, as `buildCatalog` lists it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogTrack {
    /// Its SIT in the archives, `WORLD\TPARK.SIT`.
    pub path: String,
    /// The archive it is in.
    pub pod: String,
    /// The SIT's file name, `TPARK.SIT`.
    pub file: String,
    /// `<GAME>:<file>` on a track whose file name an earlier track of another game has (`key_tracks`); read by `key()`.
    #[serde(default)]
    pub own_key: Option<String>,
    pub name: String,
    pub locale: String,
    pub author: Option<String>,
    /// "MTM2", "MTM1", "CPR", "EVO1", "EVO2", "TV", "HB".
    pub game: String,
    /// The lookup family for another game's track (`scope`), `None` for MTM's own.
    pub scope: Option<String>,
    /// The type as the list shows it when it is not MTM's own ("Oval (CPR)").
    pub type_label: Option<String>,
    pub type_code: f64,
    /// "circuit", "rally", "summit", "drag", "freeroam", "unsupported".
    pub race_type: String,
    pub free_roam_only: bool,
    pub no_tournament: bool,
    pub logo_bmp: Option<String>,
    pub map_bmp: Option<String>,
    pub description_txt: Option<String>,
    pub ui_small: Option<String>,
    pub ui_large: Option<String>,
    pub race_rules: Option<String>,
    pub drag_par_time: Option<f64>,
    pub sonic: bool,
    pub checkpoints: u32,
    pub weather_mask: Option<u32>,
    pub track_length: Option<f64>,
    pub default_laps: u32,
    pub ambient_sound: Option<f64>,
    pub level: String,
    pub hidden: bool,
    /// 6 for a track format version 6 track (`.SI3`).
    pub format_version: Option<u32>,
    /// Every key its `.TXV` holds, `(key, value)` in the file's order, each once (`txvPairs`): for the track's details.
    #[serde(default)]
    pub txv: Vec<(String, String)>,
}

/// A truck, as `buildCatalog` lists it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogTruck {
    pub path: String,
    pub pod: String,
    /// `BIGFOOT.TRK`, or `<GAME>:<file>` for another game's vehicle, `MTM1:<file>` for an MTM1 truck kept apart.
    pub file: String,
    pub name: String,
    pub dialect: Option<String>,
    /// `None` for MTM's own trucks; "MTM1", "CPR", "EVO1", "EVO2".
    pub game: Option<String>,
    pub waves: Vec<String>,
    pub hidden: bool,
    /// An MTM1 truck an MTM2 truck of the same file shadows (offered only with "Keep MTM1 trucks apart").
    pub apart: bool,
    /// A destructible truck (`.TR2`) with a `.TRK` beside it, for a game that knows no parts (docs of OpenMTM2,
    /// DESTRUCTIBLE_TRUCKS.md).
    #[serde(default)]
    pub twin: bool,
}

impl CatalogTrack {
    /// What the menus, settings, records and races know the track by: its file name, or `<GAME>:<file>` where an earlier
    /// track has that name (Evolution 2's `CASTLE.SIT` beside Monster Truck Madness 1's). `trackKey`.
    pub fn key(&self) -> &str {
        self.own_key.as_deref().unwrap_or(&self.file)
    }
}

/// Gives each track whose file name an earlier one has a key of its own. The first keeps the plain name, so settings,
/// records and tournaments made before stay with it. `keyTracks`.
pub fn key_tracks(tracks: &mut [CatalogTrack]) {
    let mut taken = std::collections::HashSet::new();
    for t in tracks.iter_mut() {
        t.own_key = (!taken.insert(t.file.to_uppercase())).then(|| format!("{}:{}", t.game, t.file));
    }
}

/// The track of a key. One kept as `<GAME>:<file>` is still found when the track it shared its name with is no longer
/// mounted. `trackByKey`.
pub fn track_by_key<'a>(tracks: &'a [CatalogTrack], key: &str) -> Option<&'a CatalogTrack> {
    tracks.iter().find(|t| t.key().eq_ignore_ascii_case(key)).or_else(|| {
        let (game, file) = key.split_once(':')?;
        tracks.iter().find(|t| t.game.eq_ignore_ascii_case(game) && t.file.eq_ignore_ascii_case(file))
    })
}

/// The track a network game names, which sends its file and title: of several of one file, the one of that title, else
/// the first. `trackByTitle`.
pub fn track_by_title<'a>(tracks: &'a [CatalogTrack], file: &str, title: &str) -> Option<&'a CatalogTrack> {
    let mut same = tracks.iter().filter(|t| t.file.eq_ignore_ascii_case(file));
    same.clone().find(|t| t.name == title).or_else(|| same.next())
}

/// The track a replay's `level` names, its file alone: the one at its `WORLD\` path, else the first of that file (a
/// Terminal Velocity, Fury3 or Hellbender level is under `LEVELS\`). `replayTrack` (game/replay.js).
pub fn replay_track<'a>(tracks: &'a [CatalogTrack], level: &str) -> Option<&'a CatalogTrack> {
    let path = crate::replay::level_path(level);
    let file = path.trim_start_matches("WORLD\\");
    tracks.iter().find(|t| t.path.eq_ignore_ascii_case(&path)).or_else(|| tracks.iter().find(|t| t.file.eq_ignore_ascii_case(file)))
}

impl CatalogTruck {
    /// One of Monster Truck Madness's own (no other game's vehicle): `!t.game || t.game === "MTM"`.
    pub fn is_mtm(&self) -> bool {
        self.game.as_deref().is_none_or(|g| g == "MTM")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    pub tracks: Vec<CatalogTrack>,
    pub trucks: Vec<CatalogTruck>,
    pub problems: Vec<String>,
    /// The MTM1 trucks kept apart, set aside (with where they were listed) while "Keep MTM1 trucks apart" is off.
    #[serde(skip)]
    pub set_aside: Vec<(usize, CatalogTruck)>,
}

impl Catalog {
    /// "Keep MTM1 trucks apart": on, the `MTM1:<file>` trucks are listed; off, they are set aside, as OpenMTM2's
    /// `catalog` call filters `!truck.apart` out (worker/asset-worker.js). Either way back and forth, in the same order.
    pub fn keep_mtm1_apart(&mut self, on: bool) {
        if on {
            for (i, t) in std::mem::take(&mut self.set_aside) {
                self.trucks.insert(i.min(self.trucks.len()), t);
            }
        } else if self.trucks.iter().any(|t| t.apart) {
            let mut kept = Vec::with_capacity(self.trucks.len());
            for (i, t) in std::mem::take(&mut self.trucks).into_iter().enumerate() {
                if t.apart {
                    self.set_aside.push((i, t));
                } else {
                    kept.push(t);
                }
            }
            self.trucks = kept;
        }
    }

    /// The track of this key (`CatalogTrack::key`).
    pub fn track(&self, key: &str) -> Option<&CatalogTrack> {
        track_by_key(&self.tracks, key)
    }

    /// The truck of this file, else the other one of its `.TRK` and `.TR2` pair (truck_files.rs).
    pub fn truck(&self, file: &str) -> Option<&CatalogTruck> {
        listed_truck(&self.trucks, file)
    }

    /// The truck's name, or its file without the extension when the catalogue does not have it.
    pub fn truck_name(&self, file: &str) -> String {
        self.truck(file).map(|t| t.name.clone()).unwrap_or_else(|| truck_stem(file).to_string())
    }
}

/// The race types by the SIT's track type code (MONSTER_EXE_ANALYSIS.md section 6).
pub fn race_type_of(code: f64) -> &'static str {
    if code.fract() != 0.0 {
        return "unsupported";
    }
    match code as i64 {
        0 => "freeroam",
        1 => "drag",
        2 => "circuit",
        3 => "rally",
        4 => "summit",
        _ => "unsupported",
    }
}

/// `defaultLaps` (MONSTER_EXE_ANALYSIS.md 3): a Circuit `trunc(15000 / length + 1)` with 6000 ft when the SIT has
/// none; 5 for a Summit Rumble (minutes); 1 otherwise.
pub fn default_laps(race_type: &str, track_length: Option<f64>) -> u32 {
    match race_type {
        "circuit" => (15000.0 / track_length.unwrap_or(6000.0) + 1.0).trunc().max(0.0) as u32,
        "summit" => 5,
        _ => 1,
    }
}

pub const HIDDEN_TRACKS: [&str; 2] = ["WAR.SIT", "GRAVEY.SIT"];
pub const HIDDEN_TRUCKS: [&str; 1] = ["CHUCK.TRK"];
/// The most MTM2 tracks Community Patch 4 2.0.52.4 lists (CP4_ENGINE_UPDATES.md 6): a limit of that program, not kept
/// (every track is listed).
pub const MAX_MTM2_TRACKS: usize = 2048;

/// `bmpStem`: a header's bitmap name as the UI archive is asked for it (no folder, no extension, upper case), or
/// `None` when it is no plain name.
pub fn bmp_stem(name: Option<&str>) -> Option<String> {
    let base = name?.rsplit(['\\', '/']).next().unwrap_or("");
    let up = base.to_uppercase();
    let stem = ["BMP", "PNG", "TGA"].iter().find_map(|e| up.strip_suffix(&format!(".{e}"))).unwrap_or(&up).to_string();
    (!stem.is_empty() && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')).then_some(stem)
}

/// A vehicle among others of its game that share its name (`variantLabels`'s input).
#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub base: String,
    pub file: String,
    pub quick_class: f64,
    pub parts: usize,
    pub displacement: f64,
}

/// `variantLabels`: names for vehicles that share one (4x4 Evolution 2's TRUCK.POD lists most trucks three times), in
/// the order given. A version with stock parts fitted is its class, "Class 2" or "Class 3" (`truckQuickClass`), the
/// bare one keeps the name; versions still alike are told apart by the engine ("2.4L"), then by file.
pub fn variant_labels(variants: &[Variant]) -> Vec<String> {
    if variants.len() < 2 {
        return variants.iter().map(|v| v.base.clone()).collect();
    }
    let mut labels: Vec<String> = variants.iter().map(|v| if v.parts > 0 && v.quick_class > 1.0 { format!("{} Class {}", v.base, v.quick_class) } else { v.base.clone() }).collect();
    let steps: [fn(&Variant) -> Option<String>; 2] = [|v| (v.displacement != 0.0).then(|| format!("{:.1}L", v.displacement)), |v| Some(v.file.clone())];
    for step in steps {
        // The groups of versions still alike, in first-seen order.
        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
        for (i, l) in labels.iter().enumerate() {
            match groups.iter_mut().find(|g| &g.0 == l) {
                Some(g) => g.1.push(i),
                None => groups.push((l.clone(), vec![i])),
            }
        }
        for (_, group) in groups {
            if group.len() < 2 {
                continue;
            }
            let extras: Vec<Option<String>> = group.iter().map(|&i| step(&variants[i])).collect();
            let distinct: std::collections::HashSet<&Option<String>> = extras.iter().collect();
            if extras.iter().any(|e| e.as_deref().is_none_or(str::is_empty)) || distinct.len() < 2 {
                continue;
            }
            for (k, &i) in group.iter().enumerate() {
                labels[i] = format!("{} {}", labels[i], extras[k].as_deref().unwrap_or(""));
            }
        }
    }
    labels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laps_and_types() {
        assert_eq!(default_laps("circuit", Some(5000.0)), 4);
        assert_eq!(default_laps("circuit", None), 3);
        assert_eq!(default_laps("summit", None), 5);
        assert_eq!(default_laps("rally", None), 1);
        assert_eq!(race_type_of(4.0), "summit");
        assert_eq!(race_type_of(9.0), "unsupported");
    }

    #[test]
    fn tracks_of_one_file_name_are_told_apart() {
        let t = |file: &str, game: &str, name: &str| CatalogTrack { file: file.into(), game: game.into(), name: name.into(), ..Default::default() };
        let mut tracks = vec![t("CASTLE.SIT", "MTM1", "Highlands Rally"), t("ASPEN.SIT", "EVO1", "Aspen"), t("Castle.sit", "EVO2", "Castle Rock"), t("ASPEN.SIT", "EVO2", "Aspen")];
        key_tracks(&mut tracks);
        let c = Catalog { tracks, ..Default::default() };
        assert_eq!(c.tracks.iter().map(|t| t.key()).collect::<Vec<_>>(), ["CASTLE.SIT", "ASPEN.SIT", "EVO2:Castle.sit", "EVO2:ASPEN.SIT"]);
        // Each key finds its own track, and a plain name kept before finds the one it always did.
        for t in &c.tracks {
            assert_eq!(c.track(t.key()), Some(t));
        }
        assert_eq!(c.track("CASTLE.SIT").unwrap().game, "MTM1");
        // A kept key outlives the track it shared its name with; another game's track never stands in for it.
        let mut alone = vec![t("CASTLE.SIT", "EVO2", "Castle Rock")];
        key_tracks(&mut alone);
        assert_eq!(alone[0].key(), "CASTLE.SIT");
        assert_eq!(track_by_key(&alone, "EVO2:CASTLE.SIT").unwrap().name, "Castle Rock");
        assert_eq!(track_by_key(&alone, "EVO1:CASTLE.SIT"), None);
        // The network's file and title.
        assert_eq!(track_by_title(&c.tracks, "castle.sit", "Castle Rock").unwrap().game, "EVO2");
        assert_eq!(track_by_title(&c.tracks, "CASTLE.SIT", "").unwrap().game, "MTM1");
        assert_eq!(track_by_title(&c.tracks, "NONE.SIT", "Castle Rock"), None);
    }

    #[test]
    fn bitmap_stems() {
        assert_eq!(bmp_stem(Some("ui\\farm.bmp")).as_deref(), Some("FARM"));
        assert_eq!(bmp_stem(Some("VALPO4S.PNG")).as_deref(), Some("VALPO4S"));
        assert_eq!(bmp_stem(Some("bad name.bmp")), None);
        assert_eq!(bmp_stem(None), None);
    }

    #[test]
    fn mtm1_trucks_kept_apart_follow_the_option() {
        let truck = |file: &str, apart: bool| CatalogTruck { file: file.into(), apart, ..Default::default() };
        let mut c = Catalog { trucks: vec![truck("BIGFOOT.TRK", false), truck("MTM1:BIGFOOT.TRK", true), truck("GRAVE.TRK", false), truck("MTM1:GRAVE.TRK", true)], ..Default::default() };
        let all = c.trucks.clone();
        let files = |c: &Catalog| c.trucks.iter().map(|t| t.file.clone()).collect::<Vec<_>>();
        c.keep_mtm1_apart(true);
        assert_eq!(c.trucks, all, "on: listed as built");
        c.keep_mtm1_apart(false);
        assert_eq!(files(&c), ["BIGFOOT.TRK", "GRAVE.TRK"], "off: the MTM2 trucks only");
        assert!(c.truck("MTM1:BIGFOOT.TRK").is_none());
        c.keep_mtm1_apart(false);
        assert_eq!(c.set_aside.len(), 2, "off twice sets nothing aside twice");
        c.keep_mtm1_apart(true);
        assert_eq!(c.trucks, all, "on again: back where they were");
        assert!(c.set_aside.is_empty());
    }

    // OpenMTM2 tests/vfs-catalog.test.mjs.
    #[test]
    fn evo2_trucks_that_share_a_name_are_told_apart() {
        let v = |base: &str, file: &str, quick_class: f64, parts: usize, displacement: f64| Variant { base: base.into(), file: file.into(), quick_class, parts, displacement };
        let blazer = variant_labels(&[v("Chevrolet Blazer", "CBLS24", 1.0, 0, 4.3), v("Chevrolet Blazer", "CBLS242", 2.0, 15, 4.3), v("Chevrolet Blazer", "CBLS243", 3.0, 20, 4.3)]);
        assert_eq!(blazer, ["Chevrolet Blazer", "Chevrolet Blazer Class 2", "Chevrolet Blazer Class 3"]);
        let xterra = variant_labels(&[v("Nissan Xterra XE 2WD", "XTERXE24", 0.0, 0, 2.4), v("Nissan Xterra XE 2WD", "XTERXE26", 0.0, 0, 3.3)]);
        assert_eq!(xterra, ["Nissan Xterra XE 2WD 2.4L", "Nissan Xterra XE 2WD 3.3L"]);
        let same = variant_labels(&[v("A", "A1", 0.0, 0, 2.0), v("A", "A2", 0.0, 0, 2.0)]);
        assert_eq!(same, ["A A1", "A A2"]);
    }
}
