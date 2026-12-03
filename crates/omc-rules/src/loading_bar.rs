//! MTM2's loading bar as the loading screen draws it, ported from OpenMTM2 `src/game/loading-bar.js`
//! (MONSTER_EXE_ANALYSIS.md, "The loading bar"): in 640 x 480 terms, with the step's message centred in it and the race
//! and skill over it. The step counts the session reads are `omc_sim::loading_bar`'s.

/// The bar's black box `[x0, y0, x1, y1]`, inclusive.
pub const BOX: [u32; 4] = [33, 415, 605, 445];
pub const X: u32 = 34;
pub const Y: u32 = 416;
pub const WIDTH: u32 = 570;
pub const HEIGHT: u32 = 28;
/// A race load's steps; the game's eight messages stop one short of full.
pub const LOAD_STEPS: u32 = 9;
/// "Determining times for remaining trucks": a step every 32 of 960 frames.
pub const FINISH_STEPS: u32 = 30;

/// The race load's messages, in the game's order.
pub const LOAD_MESSAGES: [&str; 8] = [
    "Loading world database",
    "Initializing phototexture system",
    "Loading terrain database",
    "Loading vehicles",
    "Loading scenery",
    "Loading courses",
    "Preparing simulator",
    "Loading additional graphics",
];

/// The skill over the bar, by the race's difficulty (0x4dbaf0).
pub const SKILL_NAMES: [&str; 3] = ["Rookie", "Intermediate", "Professional"];

/// "Race : <name>" and "Skill : <level>" as the game words them, translated with `t` (a tag and its `<<n>>`
/// arguments; `crate::strings::fill` for English).
pub fn race_and_skill(name: &str, difficulty: i32, t: &dyn Fn(&str, &[&str]) -> String) -> (String, String) {
    let race = if name.is_empty() { String::new() } else { t("Race : <<1>>", &[name]) };
    let skill = usize::try_from(difficulty).ok().and_then(|d| SKILL_NAMES.get(d)).map(|l| t("Skill : <<1>>", &[&t(l, &[])])).unwrap_or_default();
    (race, skill)
}

/// The filled width of the bar after `count` of `steps` steps, in 640 x 480 pixels.
pub fn bar_fill(count: i64, steps: u32) -> u32 {
    if steps == 0 {
        return 0;
    }
    let c = count.clamp(0, steps as i64) as u32;
    c * WIDTH / steps
}

/// What a race is, for the lines at the top left of the loading screen; each already worded, an empty one left out.
#[derive(Debug, Clone, Default)]
pub struct RaceInfo {
    pub track: String,
    pub track_type: String,
    pub truck: String,
    pub mode: String,
    pub physics: String,
    pub ai: String,
    pub cameras: String,
}

/// `raceInfoLines`.
pub fn race_info_lines(r: &RaceInfo, t: &dyn Fn(&str) -> String) -> Vec<String> {
    let mut lines = Vec::new();
    let track = if !r.track.is_empty() && !r.track_type.is_empty() { format!("{} ({})", r.track, r.track_type) } else { r.track.clone() };
    for (label, value) in [("Track:", track), ("Truck:", r.truck.clone()), ("Game mode:", r.mode.clone()), ("Physics:", r.physics.clone()), ("Computer AI:", r.ai.clone()), ("Cameras:", r.cameras.clone())] {
        if !value.is_empty() {
            lines.push(format!("{} {value}", t(label)));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/loading-bar.test.mjs.
    use super::*;

    #[test]
    fn the_bar_sits_where_mtm2_draws_it() {
        assert_eq!([X, Y, WIDTH, HEIGHT], [34, 416, 570, 28]);
        assert_eq!(BOX, [33, 415, 605, 445]);
    }

    #[test]
    fn the_bar_fills_by_steps() {
        assert_eq!(bar_fill(0, 9), 0);
        assert_eq!(bar_fill(9, 9), 570);
        assert_eq!(bar_fill(8, 9), 8 * 570 / 9);
        assert_eq!(bar_fill(40, 30), 570);
        assert_eq!(bar_fill(-2, 30), 0);
        assert_eq!(bar_fill(3, 0), 0);
        assert_eq!(LOAD_MESSAGES.len(), 8);
    }

    #[test]
    fn race_and_skill_lines() {
        let en = crate::strings::fill;
        assert_eq!(race_and_skill("Farm Road 29", 2, &en), ("Race : Farm Road 29".into(), "Skill : Professional".into()));
        assert_eq!(race_and_skill("", 0, &en), (String::new(), "Skill : Rookie".into()));
        assert_eq!(race_and_skill("X", 7, &en).1, "");
        // Translated as a template, the name in its slot (game/loading-bar.js `raceAndSkill`).
        let es = crate::strings::Strings::new(crate::strings::language_table("es"));
        let (race, skill) = race_and_skill("Farm Road 29", 0, &|tag, args| es.t(tag, args));
        assert!(race.ends_with("Farm Road 29") && race != "Race : Farm Road 29", "{race}");
        assert_ne!(skill, "Skill : Rookie");
    }

    #[test]
    fn the_top_left_lines() {
        let all = RaceInfo { track: "Farm Road 29".into(), track_type: "Circuit Race".into(), truck: "Bigfoot".into(), mode: "Default".into(), physics: "Monster Truck Madness 2".into(), ai: "OMTM2".into(), cameras: "OMTM2".into() };
        assert_eq!(race_info_lines(&all, &|s| s.to_string()), ["Track: Farm Road 29 (Circuit Race)", "Truck: Bigfoot", "Game mode: Default", "Physics: Monster Truck Madness 2", "Computer AI: OMTM2", "Cameras: OMTM2"]);
        let few = RaceInfo { track: "Aztec".into(), truck: "Rex".into(), ..Default::default() };
        assert_eq!(race_info_lines(&few, &|s| s.to_string()), ["Track: Aztec", "Truck: Rex"]);
    }
}
