//! Labels and stock UI artwork names the menu screens use, ported from OpenMTM2 `src/game/menu-data.js`.

use crate::catalog::CatalogTrack;
use crate::profile::Garage;
use crate::weather::{allowed_weathers, WEATHER_NAMES};

/// `RACE_TYPE_NAMES`, by the catalogue's `raceType`.
pub fn race_type_name(race_type: &str) -> &'static str {
    match race_type {
        "circuit" => "Circuit Race",
        "rally" => "Rally Race",
        "summit" => "Summit Rumble",
        "drag" => "Drag Race",
        "freeroam" => "Free Roam",
        _ => "Unsupported",
    }
}

/// Each game a track can come from, in full (`TRACK_GAME_NAMES`).
pub fn track_game_name(game: &str) -> &str {
    match game {
        "MTM2" => "Monster Truck Madness 2",
        "MTM1" => "Monster Truck Madness",
        "CPR" => "CART Precision Racing",
        "EVO1" => "4x4 Evolution",
        "EVO2" => "4x4 Evolution 2",
        "TV" => "Terminal Velocity / Fury3",
        "HB" => "Hellbender",
        other => other,
    }
}

/// The Races screen's core modes (`GAME_MODES`): `(id, name)`. The extension modes come with Phase 7.
pub const GAME_MODES: [(&str, &str); 3] = [("default", "Default"), ("freeroam", "Free Roam"), ("flyby", "Fly-by")];

/// What the core length box counts: a Rumble's minutes or a race's laps.
pub fn race_length_label(race_type: &str) -> &'static str {
    if race_type == "summit" {
        "Minutes"
    } else {
        "Laps"
    }
}

/// `trackPreviewBmp`: the stem of the `UI\<name>.BMP` the SIT names, or `None`.
pub fn track_preview_bmp(track: Option<&CatalogTrack>) -> Option<&str> {
    track?.logo_bmp.as_deref().filter(|s| !s.is_empty())
}

/// `1234567` as `1,234,567` (`toLocaleString("en-US")`).
fn thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// The Races screen's tabs, `(id, label, games)`: the games whose tracks are listed together (`TRACK_GROUPS`).
pub const TRACK_GROUPS: [(&str, &str, &[&str]); 5] =
    [("MTM2", "MTM2", &["MTM2", "MTM1"]), ("EVO", "EVO", &["EVO1", "EVO2"]), ("CPR", "CPR", &["CPR"]), ("TV", "TV/F3", &["TV"]), ("HB", "HB", &["HB"])];

/// The tab a track is listed under (`trackGroup`).
pub fn track_group(track: &CatalogTrack) -> &'static str {
    TRACK_GROUPS.iter().find(|(_, _, games)| games.contains(&track.game.as_str())).map_or(TRACK_GROUPS[0].0, |g| g.0)
}

/// The tabs with a track to list among `tracks`, `(id, label)` (`trackGroups`).
pub fn track_groups(tracks: &[CatalogTrack]) -> Vec<(&'static str, &'static str)> {
    TRACK_GROUPS.iter().filter(|g| tracks.iter().any(|t| track_group(t) == g.0)).map(|g| (g.0, g.1)).collect()
}

/// A track's type in a word, without its game: "Circuit", "Short Oval", "Mission" (`trackTypeText`).
pub fn track_type_text(track: &CatalogTrack, t: &dyn Fn(&str) -> String) -> String {
    if let Some(own) = track.type_label.as_deref() {
        let own = own.trim_end();
        return t(own.strip_suffix(')').and_then(|s| s.rfind('(').map(|i| s[..i].trim_end())).unwrap_or(own));
    }
    t(match track.race_type.as_str() {
        "circuit" => "Circuit",
        "rally" => "Rally",
        "summit" => "Rumble",
        "drag" => "Drag",
        other => race_type_name(other),
    })
}

/// The situation file an MTM track comes from, which is its format's version: "SIT", "SI2" or "SI3"; none for another
/// game's (`trackVersion`).
pub fn track_version(track: &CatalogTrack) -> Option<&'static str> {
    if !matches!(track.game.as_str(), "MTM1" | "MTM2") {
        return None;
    }
    let file = if track.path.is_empty() { &track.file } else { &track.path }.to_uppercase();
    ["SIT", "SI2", "SI3"].into_iter().find(|v| file.ends_with(&format!(".{v}")))
}

/// The picture's Type line: the track's type, then its game and version, "Circuit (MTM2, SI2)" (`trackTypeLine`).
pub fn track_type_line(track: &CatalogTrack, t: &dyn Fn(&str) -> String) -> String {
    let game = if track.game == "TV" { "TV/F3" } else { track.game.as_str() };
    let kind = track_type_text(track, t);
    let from: Vec<&str> = [Some(game).filter(|g| !g.is_empty()), track_version(track)].into_iter().flatten().collect();
    match (kind.is_empty(), from.is_empty()) {
        (_, true) => kind,
        (true, _) => from.join(", "),
        _ => format!("{kind} ({})", from.join(", ")),
    }
}

/// What a `.TXV`'s keys are called, by the key in lower case (`TXV_LABELS`).
const TXV_LABELS: [(&str, &str); 21] = [
    ("formatversion", "Format version"),
    ("tool", "Made with"),
    ("toolversion", "Tool version"),
    ("built", "Built"),
    ("worldcells", "World size"),
    ("terraingrid", "Terrain grid"),
    ("terrainheights", "Terrain heights"),
    ("terrainheightmap", "Height map"),
    ("terrainheightstep", "Height steps per foot"),
    ("terrainheightbase", "Lowest height"),
    ("fogvolumes", "Fog volumes"),
    ("vegetation", "Vegetation"),
    ("vegtrees", "Trees"),
    ("vegclumps", "Grass clumps"),
    ("waterfalls", "Waterfalls"),
    ("hdtextures", "HD textures"),
    ("legacyfallback", "Plays on older versions"),
    ("racerules", "Race rules"),
    ("uismall", "Small picture"),
    ("uilarge", "Large picture"),
    ("logo", "Logo"),
];

/// A track's `.TXV` as `(label, value)` rows, in the file's order; none without one (`txvRows`). The labels are
/// translated by `t`; a key not known is shown by its own name.
pub fn txv_rows(track: &CatalogTrack, t: &dyn Fn(&str) -> String) -> Vec<(String, String)> {
    let row = |(key, value): &(String, String)| {
        let (lower, value) = (key.to_lowercase(), value.trim());
        let number = value.parse::<i64>().ok();
        let text = match (lower.as_str(), number) {
            ("legacyfallback" | "hdtextures" | "vegetation", Some(n)) => t(if n != 0 { "Yes" } else { "No" }),
            ("worldcells", Some(n)) => format!("{n} x {n} ({:.2} mi)", n as f64 * 32.0 / 5280.0),
            ("terrainheightbase", Some(n)) => format!("{n} ft"),
            _ => value.to_string(),
        };
        (TXV_LABELS.iter().find(|(k, _)| *k == lower).map_or_else(|| key.clone(), |(_, label)| t(label)), text)
    };
    track.txv.iter().map(row).filter(|(_, v)| !v.is_empty()).collect()
}

/// `trackInfoRows`: what a track's SIT (or level) says of it, for the track's details, `(label, value)` rows, the
/// empty ones left out. `type_label` is the type as the list shows it; `t` translates the values that are words.
pub fn track_info_rows(track: &CatalogTrack, type_label: &str, units: &str, t: &dyn Fn(&str) -> String) -> Vec<(&'static str, String)> {
    let mut rows: Vec<(&'static str, String)> = vec![
        ("Type", type_label.to_string()),
        ("Game", track_game_name(&track.game).to_string()),
        ("Version", track_version(track).unwrap_or_default().to_string()),
        ("Location", track.locale.trim().to_string()),
        ("Author", track.author.clone().unwrap_or_default()),
    ];
    if let Some(len) = track.track_length.filter(|&l| l > 0.0) {
        let miles = len / 5280.0;
        let dist = if units == "kph" { format!("{:.2} km", miles * 1.609344) } else { format!("{miles:.2} mi") };
        rows.push(("Length", format!("{} ft ({dist})", thousands(len.round() as i64))));
    }
    if track.checkpoints > 0 {
        rows.push(("Checkpoints", track.checkpoints.to_string()));
    }
    if track.race_type == "circuit" && !track.free_roam_only && track.default_laps > 0 {
        rows.push(("Laps", track.default_laps.to_string()));
    }
    if let Some(p) = track.drag_par_time.filter(|&p| p > 0.0) {
        rows.push(("Par time", format!("{p:.2} s")));
    }
    if track.sonic {
        rows.push(("Sonic", t("Yes")));
    }
    if let Some(mask) = track.weather_mask {
        let names: Vec<String> = allowed_weathers(Some(mask)).iter().map(|&w| t(WEATHER_NAMES[w as usize])).collect();
        rows.push(("Weather", names.join(", ")));
    }
    rows.push(("Level", track.level.clone()));
    rows.push(("Ambient sound", track.ambient_sound.map(|n| n.to_string()).unwrap_or_default()));
    rows.push(("File", track.file.clone()));
    rows.push(("Pod", track.pod.clone()));
    rows.retain(|(_, v)| !v.trim().is_empty());
    rows
}

/// The 4x4 Evolution tire cuts (EVO2_PHYSICS.md 11; the game's Tire Type).
pub const EVO_TREADS: [&str; 4] = ["Shallow", "Medium", "Deep", "Studded"];

/// One of the 4x4 Evolution Garage's sliders (`EVO_GARAGE_SLIDERS`), each 0..1.
pub struct EvoSlider {
    pub key: &'static str,
    pub label: &'static str,
    pub ends: [&'static str; 2],
    /// `None` reads the vehicle's own figure.
    pub stock: bool,
    pub help: &'static str,
}

pub const EVO_GARAGE_SLIDERS: [EvoSlider; 5] = [
    EvoSlider { key: "springs", label: "Suspension", ends: ["Stiff", "Soft"], stock: true, help: "How stiff the springs and dampers are. Soft rides over bumps and keeps the tires down; stiff answers the steering sooner." },
    EvoSlider { key: "axleRatio", label: "Axle Ratio", ends: ["Acceleration", "Top speed"], stock: false, help: "The final drive. Left for acceleration on tight, twisty tracks; right for top speed on fast ones." },
    EvoSlider { key: "brakeBalance", label: "Brake Balance", ends: ["Front", "Rear"], stock: false, help: "More front braking is stable but hard to turn while braking; more rear braking turns easily but is unstable." },
    EvoSlider { key: "torqueSplit", label: "Torque Split", ends: ["Front", "Rear"], stock: true, help: "How the engine's torque is shared between the axles in four-wheel drive. Front helps steering; rear accelerates harder but spins sooner." },
    EvoSlider { key: "handling", label: "Handling Balance", ends: ["Understeer", "Oversteer"], stock: false, help: "Toward understeer the vehicle is easy to control but hard to turn; toward oversteer it turns quickly but can get sideways." },
];

/// A slider's reading as the game's garage shows it (`show`); `None` is the vehicle's own ("Stock").
pub fn evo_slider_reading(key: &str, v: Option<f64>) -> String {
    let pct = |x: f64| (x * 100.0).round() as i64;
    match (key, v) {
        ("springs" | "torqueSplit", None) => "Stock".into(),
        ("springs" | "handling", Some(x)) => pct(x).to_string(),
        ("axleRatio", Some(x)) => format!("x{:.2}", (1.0 - x) * 1.5 + 0.25),
        ("brakeBalance" | "torqueSplit", Some(x)) => format!("F{}/{}R", pct(1.0 - x), pct(x)),
        (_, x) => x.map(|x| pct(x).to_string()).unwrap_or_default(),
    }
}

/// `garageSummary`: "1500 m/s", the transfer gear, the tire cut and the suspension.
pub fn garage_summary(setup: &Garage) -> String {
    let tire = ["s", "m", "d"].get(setup.tire_cut as usize).unwrap_or(&"s");
    let suspension = ["s", "m", "h"].get(setup.suspension as usize).unwrap_or(&"s");
    format!("{} {tire}/{suspension}", setup.transfer_setting)
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/menu-data.test.mjs.
    use super::*;
    use crate::profile::default_garage;

    #[test]
    fn a_track_without_a_picture_shows_its_facts() {
        let track = CatalogTrack {
            name: "Mud Run".into(),
            game: "EVO2".into(),
            locale: " ".into(),
            author: Some("Somebody".into()),
            race_type: "circuit".into(),
            track_length: Some(10560.0),
            checkpoints: 12,
            default_laps: 2,
            weather_mask: Some(0b11),
            level: "MUD.LVL".into(),
            file: "MUD.SIT".into(),
            pod: "MUD.POD".into(),
            ..Default::default()
        };
        let rows = track_info_rows(&track, "Circuit (EVO2)", "mph", &|s| s.to_string());
        let get = |k: &str| rows.iter().find(|(l, _)| *l == k).map(|(_, v)| v.clone());
        assert_eq!(get("Type").as_deref(), Some("Circuit (EVO2)"));
        assert_eq!(get("Game").as_deref(), Some("4x4 Evolution 2"));
        assert_eq!(get("Location"), None);
        assert_eq!(get("Author").as_deref(), Some("Somebody"));
        assert_eq!(get("Length").as_deref(), Some("10,560 ft (2.00 mi)"));
        assert_eq!(get("Laps").as_deref(), Some("2"));
        assert_eq!(get("Weather").as_deref(), Some("Clear, Cloudy"));
        assert_eq!(get("File").as_deref(), Some("MUD.SIT"));
        assert_eq!(get("Pod").as_deref(), Some("MUD.POD"));
        assert_eq!(get("Version"), None);
    }

    #[test]
    fn labels() {
        assert_eq!(race_type_name("summit"), "Summit Rumble");
        assert_eq!(race_type_name("freeroam"), "Free Roam");
        assert_eq!(race_length_label("summit"), "Minutes");
        assert_eq!(race_length_label("rally"), "Laps");
        let g = Garage { transfer_setting: 1500, tire_cut: 1, suspension: 0, ..default_garage() };
        assert_eq!(garage_summary(&g), "1500 m/s");
    }

    #[test]
    fn the_preview_is_what_the_sit_names() {
        let t = |logo: Option<&str>| CatalogTrack { logo_bmp: logo.map(String::from), ..Default::default() };
        assert_eq!(track_preview_bmp(Some(&t(Some("ZO0NKITS")))), Some("ZO0NKITS"));
        assert_eq!(track_preview_bmp(Some(&t(None))), None);
        assert_eq!(track_preview_bmp(None), None);
    }

    #[test]
    fn evo_readings() {
        assert_eq!(evo_slider_reading("springs", None), "Stock");
        assert_eq!(evo_slider_reading("axleRatio", Some(0.5)), "x1.00");
        assert_eq!(evo_slider_reading("brakeBalance", Some(0.3)), "F70/30R");
    }

    #[test]
    fn a_tab_per_game_with_a_track_to_list() {
        let of = |game: &str| CatalogTrack { game: game.into(), ..Default::default() };
        let tracks = [of("HB"), of("EVO2"), of("MTM1"), of("EVO1")];
        assert_eq!(tracks.iter().map(track_group).collect::<Vec<_>>(), ["HB", "EVO", "MTM2", "EVO"]);
        assert_eq!(track_groups(&tracks).iter().map(|g| g.1).collect::<Vec<_>>(), ["MTM2", "EVO", "HB"]);
        assert!(track_groups(&[]).is_empty());
    }

    #[test]
    fn a_tracks_type_line() {
        let line = |race_type: &str, label: Option<&str>, game: &str, path: &str| {
            let t = CatalogTrack { race_type: race_type.into(), type_label: label.map(String::from), game: game.into(), path: path.into(), ..Default::default() };
            track_type_line(&t, &|s| s.to_string())
        };
        assert_eq!(line("circuit", None, "MTM2", "WORLD\\X.SI2"), "Circuit (MTM2, SI2)");
        assert_eq!(line("rally", None, "MTM1", "WORLD\\X.SIT"), "Rally (MTM1, SIT)");
        assert_eq!(line("circuit", Some("Short Oval (CPR)"), "CPR", "WORLD\\X.SIT"), "Short Oval (CPR)");
        assert_eq!(line("freeroam", Some("Level (TV/F3)"), "TV", ""), "Level (TV/F3)");
        assert_eq!(line("circuit", Some("Circuit, Lite (EVO1)"), "EVO1", ""), "Circuit, Lite (EVO1)");
    }

    #[test]
    fn a_txvs_keys_in_words() {
        let txv = [("formatVersion", "6"), ("worldCells", "512"), ("hdTextures", "0"), ("terrainHeightBase", "150"), ("newKey", "x"), ("logo", "")];
        let track = CatalogTrack { txv: txv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ..Default::default() };
        let rows = txv_rows(&track, &|s| s.to_string());
        let want = [("Format version", "6"), ("World size", "512 x 512 (3.10 mi)"), ("HD textures", "No"), ("Lowest height", "150 ft"), ("newKey", "x")];
        assert_eq!(rows.iter().map(|(l, v)| (l.as_str(), v.as_str())).collect::<Vec<_>>(), want);
    }
}
