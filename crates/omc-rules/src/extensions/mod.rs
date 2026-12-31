//! The extension modes' registry, ported from OpenMTM2 `src/game/extensions/loader.js` (docs/EXTENSIONS.md): each
//! shipped mode's manifest (what the Races screen, the race and a room read of it) and the generic choices made from
//! them. Core code asks these functions and never a concrete mode. The settings each mode declares are
//! `crate::extension_settings` (the manifests' `settings` schemas).
//!
//! The modes' own rules are the submodules, each naming its JS file; their simulation runtimes are `omc-sim`'s
//! `extensions` (`session-loader.js`). A mode is offered in the menus only once it is ported (`PORTED`); the rest
//! stay in the registry so a stored setting, an Options page or a browser room's mode is understood.

pub mod combat;
pub mod combat_ai;
pub mod combat_debris;
pub mod combat_race;
pub mod deathmatch;
pub mod deathmatch_ai;
pub mod format;
pub mod cops_robbers;
pub mod freestyle;
pub mod freestyle_race;
pub mod hockey;
pub mod loose_wheels;
pub mod mutators;
pub mod net_wire;
pub mod party_race;
pub mod race_loader;
pub mod race_rumble;
pub mod soccer;
pub mod tag;
pub mod start_places;
pub mod teams;
pub mod time_attack;
pub mod track_kinds;

use crate::catalog::CatalogTrack;
use crate::extension_settings::{self, settings_for_extension, Extension};
use crate::settings::Settings;
use serde_json::{Map, Value};

/// The Races screen's length box for a mode (`length`): the setting it is kept as, its label and range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Length {
    pub key: &'static str,
    pub label: &'static str,
    pub default: u32,
    pub min: u32,
    pub max: u32,
}

/// What the Computer Opponents dialog asks of each truck in a team mode (`teamPicker(settings)`, teams.js
/// `TWO_TEAM_PICKER`'s shape): `teams` team colours to choose from (0: none) with their names and colours, `roles` the
/// role names (none: no role), and `role_colours` a role's colour when the role is the side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TeamPicker {
    pub teams: u32,
    pub team_names: &'static [&'static str],
    pub team_colours: &'static [&'static str],
    pub roles: Option<&'static [&'static str]>,
    pub role_colours: Option<&'static [&'static str]>,
}

/// A mode's `teamPicker(settings)`.
pub type PickerOf = fn(&Map<String, Value>) -> TeamPicker;

/// A mode's manifest (the extension pseudo-format of docs/EXTENSIONS.md).
#[derive(Clone, Copy)]
pub struct Manifest {
    pub id: &'static str,
    pub name: &'static str,
    /// The Races screen's length; `None` greys the box out (Time Attack).
    pub length: Option<Length>,
    /// The tracks it is played on, also the Races screen's filter (`acceptsTrack`).
    pub accepts_track: fn(&CatalogTrack) -> bool,
    /// The mode owns the track choice (Hockey, Soccer).
    pub track_locked: bool,
    /// Played on the track's own race: its checkpoints, laps and ending (Race & Rumble, Combat, Time Attack).
    pub keeps_race: bool,
    /// The trucks it needs, the player counting unless spectating (`minEntrants`).
    pub min_entrants: Option<u32>,
    /// 1: driven alone, no opponents, no spectator mode, no online rooms (`maxEntrants`).
    pub max_entrants: Option<u32>,
    /// With `keeps_race` and no length: the laps the race is given (Time Attack's 99).
    pub fixed_laps: Option<u32>,
    /// false: the race starts with the Names key's last choice, not the drivers' names (`names`).
    pub names: bool,
    /// A team mode's picks in the Computer Opponents dialog, by its settings.
    pub team_picker: Option<PickerOf>,
    /// A weather it locks (`weather`), and a detail level (`detailLevel`).
    pub weather: Option<u32>,
    pub detail_level: Option<u32>,
    /// "repair": the Crash Damage key is the mode's, damage always on (`damageKey`).
    pub damage_key: Option<&'static str>,
    /// A player out of the race watches it on (`watchWhenOut`).
    pub watch_when_out: bool,
    /// Fights with Combat's damage, scene and labels (`combatDamage`).
    pub combat_damage: bool,
    /// Wheels damage rides on it (`looseWheels`).
    pub loose_wheels: bool,
    /// The trucks' size against their own (`truckScale`; Tiny trucks).
    pub truck_scale: f64,
}

impl Manifest {
    /// The mode's declared settings (the manifest's `settings`).
    pub fn settings(&self) -> &'static Extension {
        extension_settings::extension_by_id(self.id).expect("every manifest has its settings")
    }
}

impl std::fmt::Debug for Manifest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Manifest").field("id", &self.id).finish()
    }
}

impl PartialEq for Manifest {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

const fn length(key: &'static str, label: &'static str, default: u32, min: u32, max: u32) -> Option<Length> {
    Some(Length { key, label, default, min, max })
}

const BASE: Manifest = Manifest {
    id: "",
    name: "",
    length: None,
    accepts_track: |_| true,
    track_locked: false,
    keeps_race: false,
    min_entrants: None,
    max_entrants: None,
    fixed_laps: None,
    names: true,
    team_picker: None,
    weather: None,
    detail_level: None,
    damage_key: None,
    watch_when_out: false,
    combat_damage: false,
    loose_wheels: false,
    truck_scale: 1.0,
};

/// hockey.js `HOCKEY_TRACK`, `HOCKEY_WEATHER` (Snow: the lake is frozen) and `isHockeyTrack`.
pub const HOCKEY_TRACK: &str = "ROCKQRY.SIT";
pub const HOCKEY_WEATHER: u32 = 5;
pub fn is_hockey_track(t: &CatalogTrack) -> bool {
    t.file.to_uppercase() == HOCKEY_TRACK && (t.game.is_empty() || t.game == "MTM2")
}
/// soccer.js `SOCCER_TRACK` and `isSoccerTrack`: Highlands Rally in MTM1's GAME.POD.
pub const SOCCER_TRACK: &str = "CASTLE.SIT";
pub fn is_soccer_track(t: &CatalogTrack) -> bool {
    t.file.to_uppercase() == SOCCER_TRACK && t.game == "MTM1"
}

fn two_teams(_: &Map<String, Value>) -> TeamPicker {
    teams::TWO_TEAM_PICKER
}

/// The shipped extensions, in the registry's order (`EXTENSIONS`); a new one is registered here.
pub const EXTENSIONS: &[Manifest] = &[
    // hockey.js
    Manifest { id: "hockey", name: "Hockey", length: length("goals", "Goals", 3, 1, 99), accepts_track: is_hockey_track, track_locked: true, min_entrants: Some(2), team_picker: Some(two_teams), weather: Some(HOCKEY_WEATHER), detail_level: Some(2), ..BASE },
    // soccer.js
    Manifest { id: "soccer", name: "Soccer", length: length("goals", "Goals", 3, 1, 99), accepts_track: is_soccer_track, track_locked: true, min_entrants: Some(2), team_picker: Some(two_teams), ..BASE },
    // tag.js
    Manifest { id: "tag", name: "Tag", length: length("minutes", "Minutes", 5, 1, 99), min_entrants: Some(2), ..BASE },
    // cops-robbers.js
    Manifest { id: "cops-robbers", name: "Cops & Robbers", length: length("minutes", "Minutes", 20, 1, 99), min_entrants: Some(2), ..BASE },
    // race-rumble.js
    Manifest { id: "race-rumble", name: "Race & Rumble", length: length("laps", "Laps", race_rumble::DEFAULT_RNR_LAPS, 1, 99), accepts_track: track_kinds::has_checkpoints, keeps_race: true, min_entrants: Some(2), team_picker: Some(race_rumble::rnr_team_picker), loose_wheels: true, ..BASE },
    // combat.js
    Manifest { id: "combat", name: "Combat", length: length("laps", "Laps", 3, 1, 99), accepts_track: track_kinds::has_checkpoints, keeps_race: true, min_entrants: Some(2), damage_key: Some("repair"), watch_when_out: true, combat_damage: true, ..BASE },
    // deathmatch.js
    Manifest { id: "deathmatch", name: "Deathmatch", length: length("minutes", "Minutes", 5, 1, 99), min_entrants: Some(2), damage_key: Some("repair"), watch_when_out: true, combat_damage: true, ..BASE },
    // freestyle.js
    Manifest { id: "freestyle", name: "Freestyle", length: length("minutes", "Minutes", 2, 1, 10), max_entrants: Some(1), ..BASE },
    // time-attack.js
    Manifest { id: "time-attack", name: "Time attack", length: None, accepts_track: track_kinds::has_checkpoints, keeps_race: true, max_entrants: Some(1), fixed_laps: Some(time_attack::TIME_ATTACK_LAPS), names: false, ..BASE },
    // tiny.js
    Manifest { id: "tiny", name: "Tiny trucks", length: length("laps", "Laps", DEFAULT_TINY_LAPS, 1, 99), accepts_track: track_kinds::has_checkpoints, keeps_race: true, truck_scale: TINY_SCALE, ..BASE },
];

/// tiny.js: a tiny truck's size against its own. The track's own race otherwise, so it needs no runtime: the race hands
/// the scale to the simulation (omc-sim `truck_scale`) and to what draws the trucks and places the cameras.
pub const TINY_SCALE: f64 = 0.25;
pub const DEFAULT_TINY_LAPS: u32 = 3;

/// The modes whose rules and runtime are ported (Phase 7, docs/PARITY.md); the others are not offered in the menus,
/// and a room's mode that is not here is raced as the track.
pub const PORTED: &[&str] = &["race-rumble", "time-attack", "freestyle", "hockey", "soccer", "tag", "cops-robbers", "combat", "deathmatch", "tiny"];

/// Whether a mode's rules and runtime are ported.
pub fn is_ported(id: &str) -> bool {
    PORTED.contains(&id)
}

/// A manifest by id, or `None` for a core mode or an unknown id (`extensionById`).
pub fn extension_by_id(id: &str) -> Option<&'static Manifest> {
    EXTENSIONS.iter().find(|e| e.id == id)
}

/// The extensions that are switched on (Options, Extensions) and can be offered for at least one installed track
/// (`availableExtensions`), of those ported.
pub fn available_extensions(tracks: &[CatalogTrack], settings: &crate::settings::Settings) -> Vec<&'static Manifest> {
    EXTENSIONS.iter().filter(|e| is_ported(e.id) && mutators::extension_enabled(settings, e.id) && tracks.iter().any(|t| (e.accepts_track)(t))).collect()
}

/// Whether a mode fights with Combat's damage (`usesCombatDamage`).
pub fn uses_combat_damage(id: &str) -> bool {
    extension_by_id(id).is_some_and(|e| e.combat_damage)
}

/// The size a mode's trucks are of their own (`extensionTruckScale`), 1 in any other race.
pub fn extension_truck_scale(extension: Option<&Manifest>) -> f64 {
    extension.map_or(1.0, |e| e.truck_scale)
}

/// Whether an id names a registered extension (`isExtensionMode`).
pub fn is_extension_mode(id: &str) -> bool {
    extension_by_id(id).is_some()
}

/// The track an extension needs, or the current one when it can use it (`trackForExtension`).
pub fn track_for_extension<'t>(extension: Option<&Manifest>, tracks: &'t [CatalogTrack], current: &'t CatalogTrack) -> Option<&'t CatalogTrack> {
    let Some(e) = extension else { return Some(current) };
    if (e.accepts_track)(current) {
        return Some(current);
    }
    tracks.iter().find(|t| (e.accepts_track)(t))
}

/// The trucks a race would have against the extension's minimum: `None` when it has none or the field reaches it,
/// else the minimum (`entrantsShortfall`). The player counts unless spectating.
pub fn entrants_shortfall(extension: Option<&Manifest>, opponents: usize, spectator: bool) -> Option<u32> {
    let min = extension.and_then(|e| e.min_entrants).unwrap_or(0);
    let count = opponents as u32 + if spectator { 0 } else { 1 };
    (count < min).then_some(min)
}

/// Whether an extension is driven alone (`soloExtension`).
pub fn solo_extension(extension: Option<&Manifest>) -> bool {
    extension.is_some_and(|e| e.max_entrants == Some(1))
}

/// The computer opponents an extension takes from those picked (`opponentsFor`).
pub fn opponents_for(extension: Option<&Manifest>, opponents: &[String]) -> Vec<String> {
    match extension.and_then(|e| e.max_entrants) {
        Some(most) if most >= 1 => opponents.iter().take(most as usize - 1).cloned().collect(),
        _ => opponents.to_vec(),
    }
}

/// The settings the Extension Manager lists for a mode: all but its length (laps, minutes, goals), which the Races screen
/// sets (`optionsOf`). No value is set in two places.
pub fn options_of(e: &Manifest) -> impl Iterator<Item = &'static crate::extension_settings::ExtSetting> {
    let length = e.length.map(|l| l.key);
    e.settings().settings.iter().filter(move |s| Some(s.key) != length)
}

/// The configured length for an extension, held to its range (`extensionLength`); `None` without a length.
pub fn extension_length(extensions: &Map<String, Value>, extension: Option<&Manifest>) -> Option<u32> {
    let e = extension?;
    let spec = e.length?;
    let v = settings_for_extension(extensions, e.id).get(spec.key).and_then(Value::as_f64).map(f64::trunc).filter(|v| *v != 0.0 && v.is_finite());
    Some((v.unwrap_or(spec.default as f64)).clamp(spec.min as f64, spec.max as f64) as u32)
}

/// The length box's label: the extension's, else a Rumble's minutes or a race's laps (`lengthLabel`).
pub fn length_label(race_type: &str, mode: &str) -> &'static str {
    match extension_by_id(mode).and_then(|e| e.length) {
        Some(l) => l.label,
        None if race_type == "summit" => "Minutes",
        None => "Laps",
    }
}

/// The mode a race plays (app/flow.js `resolveGameMode`): the extension when the track takes it, else `None`.
pub fn resolve_game_mode(game_mode: &str, track: &CatalogTrack) -> Option<&'static str> {
    extension_by_id(game_mode).filter(|e| (e.accepts_track)(track)).map(|e| e.id)
}

/// The mode a room plays (app/net.js `roomMode`): an extension the track takes, never one driven alone.
pub fn room_mode(game_mode: &str, track: &CatalogTrack) -> Option<&'static str> {
    resolve_game_mode(game_mode, track).filter(|id| !solo_extension(extension_by_id(id)))
}

/// The team choices an extension offers the Computer Opponents dialog, with its settings (`teamPickerFor`).
pub fn team_picker_for(extensions: &Map<String, Value>, id: &str) -> Option<TeamPicker> {
    let e = extension_by_id(id)?;
    e.team_picker.map(|p| p(&settings_for_extension(extensions, id)))
}

/// The key the player's own pick is kept under; a computer truck's is its file (`PLAYER_PICK`).
pub const PLAYER_PICK: &str = "@player";

/// A truck's team and role in the dialog (`{ team?, role? }`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TeamPick {
    pub team: Option<u32>,
    pub role: Option<u32>,
}

impl TeamPick {
    fn from_value(v: &Value) -> TeamPick {
        let int = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.fract() == 0.0 && *x >= 0.0).map(|x| x as u32);
        TeamPick { team: int("team"), role: int("role") }
    }
}

/// The dialog's picks for a mode, kept below `settings.teamPicks.<id>` (`storedTeamPicks`).
pub fn stored_team_picks(team_picks: &Map<String, Value>, id: &str) -> Map<String, Value> {
    team_picks.get(id).and_then(Value::as_object).cloned().unwrap_or_default()
}

/// Keep one truck's pick (`setTeamPick`): its given parts merged into what is kept; `None` clears it.
pub fn set_team_pick(team_picks: &mut Map<String, Value>, id: &str, key: &str, pick: Option<TeamPick>) {
    let mut picks = stored_team_picks(team_picks, id);
    match pick {
        Some(p) => {
            let mut now = picks.get(key).and_then(Value::as_object).cloned().unwrap_or_default();
            if let Some(t) = p.team {
                now.insert("team".into(), Value::from(t));
            }
            if let Some(r) = p.role {
                now.insert("role".into(), Value::from(r));
            }
            picks.insert(key.to_string(), Value::Object(now));
        }
        None => {
            picks.remove(key);
        }
    }
    team_picks.insert(id.to_string(), Value::Object(picks));
}

/// One entrant as the picks know it: its truck file, and whether it is the player.
#[derive(Debug, Clone)]
pub struct PickEntrant {
    pub file: String,
    pub player: bool,
}

/// Each entrant's pick for a race, with only what the mode's picker asks and within its range, `None` for an entrant
/// with none; `None` for a mode without teams (`entrantTeamPicks`).
pub fn entrant_team_picks(settings: &Settings, id: &str, entrants: &[PickEntrant]) -> Option<Vec<Option<TeamPick>>> {
    let picker = team_picker_for(&settings.extensions, id)?;
    let stored = stored_team_picks(&settings.team_picks, id);
    Some(
        entrants
            .iter()
            .map(|e| {
                let p = TeamPick::from_value(stored.get(if e.player { PLAYER_PICK } else { &e.file })?);
                let out = TeamPick {
                    team: p.team.filter(|&t| picker.teams > 0 && t < picker.teams),
                    role: p.role.filter(|&r| picker.roles.is_some_and(|roles| (r as usize) < roles.len())),
                };
                (out != TeamPick::default()).then_some(out)
            })
            .collect(),
    )
}

/// Wheels damage's payload for a race (`looseWheelsFor`): `Some(repair seconds)` when it rides on it. Not under MTM1
/// physics or another game's model, in a mode only when the mode asks for it, never in a classic session.
pub fn loose_wheels_for(settings: &Settings, extension: Option<&Manifest>, physics: &str, online: bool) -> Option<f64> {
    if !settings.loose_wheels || !settings.crash_damage || online || !["omtm2", "mtm2", "cp4"].contains(&physics) {
        return None;
    }
    if extension.is_some_and(|e| !e.loose_wheels) {
        return None;
    }
    Some(settings.loose_wheels_repair_s as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn track(file: &str, race_type: &str, game: &str, free_roam_only: bool) -> CatalogTrack {
        CatalogTrack {
            file: file.into(),
            own_key: None,
            race_type: race_type.into(),
            game: game.into(),
            free_roam_only,
            path: String::new(),
            pod: String::new(),
            name: String::new(),
            locale: String::new(),
            author: None,
            scope: None,
            type_label: None,
            type_code: 0.0,
            no_tournament: false,
            logo_bmp: None,
            map_bmp: None,
            description_txt: None,
            ui_small: None,
            ui_large: None,
            race_rules: None,
            drag_par_time: None,
            sonic: false,
            checkpoints: 0,
            weather_mask: None,
            track_length: None,
            default_laps: 3,
            ambient_sound: None,
            level: String::new(),
            hidden: false,
            format_version: None,
            txv: Vec::new(),
        }
    }

    // tests/extensions.test.mjs "the Races screen's modes and their length box"
    #[test]
    fn the_races_screen_s_modes_and_their_length_box() {
        let ids: Vec<&str> = EXTENSIONS.iter().map(|e| e.id).collect();
        assert_eq!(ids, ["hockey", "soccer", "tag", "cops-robbers", "race-rumble", "combat", "deathmatch", "freestyle", "time-attack", "tiny"]);
        // Tiny trucks (tests/tiny.test.mjs): the one mode that changes the trucks' size, over the track's own race.
        let tiny = EXTENSIONS.iter().find(|e| e.id == "tiny").unwrap();
        assert!(tiny.keeps_race && extension_truck_scale(Some(tiny)) == 0.25 && extension_truck_scale(None) == 1.0);
        assert!(EXTENSIONS.iter().all(|e| e.id == "tiny" || e.truck_scale == 1.0));
        assert_eq!(length_label("circuit", "hockey"), "Goals");
        assert_eq!(length_label("circuit", "deathmatch"), "Minutes");
        assert_eq!(length_label("circuit", "freestyle"), "Minutes");
        assert_eq!(length_label("circuit", "soccer"), "Goals");
        assert_eq!(length_label("circuit", "cops-robbers"), "Minutes");
        assert_eq!(length_label("circuit", "race-rumble"), "Laps");
        assert_eq!(length_label("circuit", "combat"), "Laps");
        assert_eq!(length_label("rally", "tag"), "Minutes");
        assert_eq!(length_label("summit", "flyby"), "Minutes");
        // Every manifest has its settings schema, in the same order.
        let settings: Vec<&str> = extension_settings::EXTENSIONS.iter().map(|e| e.id).collect();
        assert_eq!(ids, settings);
        assert!(EXTENSIONS.iter().all(|e| e.settings().id == e.id));
    }

    // tests/extensions.test.mjs "Tag and Hockey need two trucks at least: the player counts unless spectating"
    #[test]
    fn tag_and_hockey_need_two_trucks() {
        for id in ["tag", "hockey"] {
            let e = extension_by_id(id);
            assert_eq!(e.unwrap().min_entrants, Some(2));
            assert_eq!(entrants_shortfall(e, 0, false), Some(2));
            assert_eq!(entrants_shortfall(e, 1, false), None);
            assert_eq!(entrants_shortfall(e, 1, true), Some(2));
            assert_eq!(entrants_shortfall(e, 2, true), None);
        }
        assert_eq!(entrants_shortfall(None, 0, false), None);
    }

    // tests/cp4-2052-4.test.mjs "Time Attack is a Mode list extension: alone, on a circuit or a rally, on the
    // track's own race, laps until End Race"
    #[test]
    fn time_attack_is_a_mode_list_extension() {
        let ta = extension_by_id("time-attack");
        assert!(solo_extension(ta));
        assert!(opponents_for(ta, &["A.TRK".into(), "B.TRK".into()]).is_empty());
        let ta = ta.unwrap();
        assert!(ta.keeps_race);
        assert_eq!(ta.length, None);
        assert_eq!(ta.fixed_laps, Some(time_attack::TIME_ATTACK_LAPS));
        assert_eq!(length_label("circuit", "time-attack"), "Laps");
        for (race_type, ok) in [("circuit", true), ("rally", true), ("summit", false), ("drag", false), ("freeroam", false)] {
            assert_eq!((ta.accepts_track)(&track("X.SIT", race_type, "MTM2", false)), ok, "{race_type}");
        }
        assert!(!(ta.accepts_track)(&track("X.SIT", "circuit", "MTM2", true)));
        let all = crate::settings::Settings::default();
        assert!(!available_extensions(&[track("D.SIT", "drag", "MTM2", false)], &all).iter().any(|e| e.id == "time-attack"));
        let rally = [track("R.SIT", "rally", "MTM2", false)];
        assert!(available_extensions(&rally, &all).iter().any(|e| e.id == "time-attack"));
        let off = crate::settings::Settings { disabled_extensions: vec!["time-attack".into()], ..Default::default() };
        assert!(!available_extensions(&rally, &off).iter().any(|e| e.id == "time-attack"));
    }

    // tests/track-kinds.test.mjs "a mode the track cannot take resolves to no mode, so GO refuses it"
    #[test]
    fn a_mode_the_track_cannot_take_resolves_to_none() {
        assert_eq!(resolve_game_mode("combat", &track("D.SIT", "drag", "MTM2", false)), None);
        assert_eq!(resolve_game_mode("combat", &track("S.SIT", "summit", "MTM2", false)), None);
        assert_eq!(resolve_game_mode("combat", &track("R.SIT", "rally", "MTM2", false)), Some("combat"));
        // A room never plays a mode driven alone (app/net.js `roomMode`).
        assert_eq!(room_mode("time-attack", &track("R.SIT", "rally", "MTM2", false)), None);
        assert_eq!(room_mode("race-rumble", &track("R.SIT", "rally", "MTM2", false)), Some("race-rumble"));
    }

    // tests/party-modes.test.mjs "the Computer Opponents dialog's picks: what each team mode asks, kept by player and
    // truck file"
    #[test]
    fn the_dialog_s_picks() {
        let none = Map::new();
        assert_eq!(team_picker_for(&none, "tag"), None);
        assert_eq!(team_picker_for(&none, "hockey").unwrap().teams, 2);
        let rnr = team_picker_for(&none, "race-rumble").unwrap();
        assert_eq!((rnr.teams, rnr.roles.unwrap().len()), (4, 2));
        let mut ext = Map::new();
        ext.insert("race-rumble".into(), serde_json::json!({ "variant": "timed" }));
        let timed = team_picker_for(&ext, "race-rumble").unwrap();
        assert_eq!((timed.teams, timed.roles.unwrap().len()), (0, 2));
        let mut settings = Settings::default();
        set_team_pick(&mut settings.team_picks, "hockey", PLAYER_PICK, Some(TeamPick { team: Some(1), role: None }));
        set_team_pick(&mut settings.team_picks, "hockey", "B", Some(TeamPick { team: Some(7), role: None }));
        let entrants = [PickEntrant { file: "A".into(), player: true }, PickEntrant { file: "B".into(), player: false }, PickEntrant { file: "C".into(), player: false }];
        let picks = entrant_team_picks(&settings, "hockey", &entrants).unwrap();
        assert_eq!(picks, vec![Some(TeamPick { team: Some(1), role: None }), None, None]);
        assert_eq!(teams::picked_teams(4, &[Some(1), None, None, None], 2, &mut || 0.5), vec![1, 0, 0, 1]);
        assert_eq!(teams::picked_teams(3, &[None, None, None], 2, &mut || 0.9), teams::two_teams(3, &mut || 0.9));
    }

    #[test]
    fn the_length_box_takes_the_stored_setting_in_range() {
        let mut ext = Map::new();
        assert_eq!(extension_length(&ext, extension_by_id("race-rumble")), Some(3));
        ext.insert("race-rumble".into(), serde_json::json!({ "laps": 250 }));
        assert_eq!(extension_length(&ext, extension_by_id("race-rumble")), Some(99));
        assert_eq!(extension_length(&ext, extension_by_id("time-attack")), None);
        assert_eq!(extension_length(&ext, None), None);
    }
}
