//! The switches of the port's own scenery (docs/VISUALS.md). Ports OpenMTM2 `src/game/visuals.js` (and the Volumetric
//! weather slider's levels, `src/game/atmosphere.js` `weatherLevel`).
//!
//! Each is a setting of its own, off unless a preset (`graphics`) or the player turns it on in Options; each off leaves
//! that part of the picture as the game drew it.

use crate::settings::Settings;
use crate::weather::allowed_weathers;

/// The Volumetric weather slider's steps (`WEATHER_LEVEL_NAMES`).
pub const WEATHER_LEVEL_NAMES: [&str; 4] = ["None", "Few", "Default", "Max"];
/// Its step where a preset turns it on (`DEFAULT_WEATHER_LEVEL`).
pub const DEFAULT_WEATHER_LEVEL: u32 = 2;
/// The fog's share at each step (`FOG_AMOUNTS`).
pub const FOG_AMOUNTS: [f64; 4] = [0.0, 0.3, 0.55, 1.0];

/// The level the settings ask for (`weatherLevel`): `weatherAmount` while Volumetric weather is on, else 0.
pub fn weather_level(settings: &Settings) -> u32 {
    if !settings.volumetric_weather {
        return 0;
    }
    if settings.weather_amount <= 3 {
        settings.weather_amount
    } else {
        DEFAULT_WEATHER_LEVEL
    }
}

/// A part with a slider instead of a switch (Volumetric weather): its levels and the setting that holds the level.
pub struct VisualAmount {
    pub levels: &'static [&'static str],
    pub default_level: u32,
    pub level: fn(&Settings) -> u32,
    pub set_level: fn(&mut Settings, u32),
}

/// One switch as Options lists it (`VISUAL_OPTIONS`): the setting's JSON key, its name, what it does.
pub struct VisualOption {
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub get: fn(&Settings) -> bool,
    pub set: fn(&mut Settings, bool),
    pub amount: Option<VisualAmount>,
}

macro_rules! part {
    ($key:literal, $field:ident, $label:literal, $hint:literal) => {
        VisualOption { key: $key, label: $label, hint: $hint, get: |s| s.$field, set: |s, v| s.$field = v, amount: None }
    };
}

pub const VISUAL_OPTIONS: &[VisualOption] = &[
    part!("terrainSmoothing", terrain_smoothing, "Smooth terrain", "Rounds the ground's 32 ft facets and gives steep slopes and cliffs relief on MTM1, MTM2 and CART Precision Racing tracks, as a look only: trucks still drive on the game's facets. 4x4 Evolution tracks and Community Patch 4 Spline tracks are always drawn as the smoothed ground their game drives on."),
    part!("enhancedWater", enhanced_water, "Reflective water", "Wind waves that gust, the sky and the hills mirrored in it, the sun's glint, a shore that shallows, wakes and rings where the trucks stir it, and solid ice in Snow."),
    VisualOption {
        key: "volumetricWeather",
        label: "Volumetric weather",
        hint: "Fog that lies in layers and drifts, a sea of cloud in the valleys with a lit top, and rain and snow that fall through the air around you. The slider sets how thick the fog is: None is the game's own fog, Max the thickest.",
        get: |s| s.volumetric_weather,
        set: |s, v| s.volumetric_weather = v,
        amount: Some(VisualAmount {
            levels: &WEATHER_LEVEL_NAMES,
            default_level: DEFAULT_WEATHER_LEVEL,
            level: weather_level,
            set_level: |s, v| s.weather_amount = v,
        }),
    },
    part!("rainPuddles", rain_puddles, "Rain puddles", "In Rain the ground is wet, and water stands where the ground has a low point, which the trucks splash through and stir."),
    part!("snowCover", snow_cover, "Snow cover", "In Snow the ground lies under snow that deepens as it settles: deep on level ground, thin on slopes and along the track."),
    part!("groundDetail", ground_detail, "Ground detail", "Ground that stays sharp close up and steady far off: fine grain over the game's textures, cliffs without smeared texels, and no shimmer in the distance."),
    part!("naturalLight", natural_light, "Natural light", "Sunlight in the colour of its hour, light from the sky and off the ground, shadows cast by the hills, and bright light that rolls off instead of clipping. Needs the enhanced look."),
    part!("glossyPaint", glossy_paint, "Glossy paint", "Trucks mirror the sky and throw the sun back as a glint, more so when wet."),
    part!("lensEffects", lens_effects, "Lens effects", "Bright lights glow: the sun, its glints on water and paint, headlights, lightning. On the flat screen only; a headset draws without it."),
    part!("truckLamps", truck_lamps, "Truck lamps", "Lamps that glow in their own colour, headlight beams as light in the air (plain in fog and at night, faint by day), tail lamps that run dim and brake bright, headlights that light the ground whenever they are on, and a start gantry of real lamps."),
    part!("richParticles", rich_particles, "Rich particles", "Dust that billows along behind a truck as thick as the ground there is dry and bare, and takes the light, powder and chips off snow and ice, sheets of spray out of water and puddles, sparks that glow and cool as they fly, and tracks pressed into the ground, ploughed through deep snow where ruts that cross make one snow, and gone under standing water. Which of them are thrown at all is under Effects."),
    part!("replayEffects", replay_effects, "Replay effects", "Dust, tire tracks and sparks in replays, as in the race, read off the recorded film, and the enhanced look's sun shadows. Which of them are thrown at all is under Effects."),
];

/// Which parts are on (`visualSettings`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Visuals {
    pub smoothing: bool,
    pub water: bool,
    pub weather: bool,
    pub puddles: bool,
    pub snow: bool,
    pub detail: bool,
    pub light: bool,
    pub gloss: bool,
    pub lens: bool,
    pub lamps: bool,
    pub particles: bool,
    pub replay: bool,
}

pub fn visual_settings(s: &Settings) -> Visuals {
    Visuals {
        smoothing: s.terrain_smoothing,
        water: s.enhanced_water,
        weather: s.volumetric_weather,
        puddles: s.rain_puddles,
        snow: s.snow_cover,
        detail: s.ground_detail,
        light: s.natural_light,
        gloss: s.glossy_paint,
        lens: s.lens_effects,
        lamps: s.truck_lamps,
        particles: s.rich_particles,
        replay: s.replay_effects,
    }
}

/// What the track build makes for a race (`trackVisuals`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackVisuals {
    pub smoothing: bool,
    pub ground_map: bool,
    pub puddles: bool,
    pub snow: bool,
    pub cover: bool,
}

const RAIN: i32 = 4;
const SNOW: i32 = 5;

/// `trackVisuals(settings, { weather, weatherMask })`.
pub fn track_visuals(settings: &Settings, weather: i32, weather_mask: Option<u32>) -> TrackVisuals {
    let on = visual_settings(settings);
    let allowed = allowed_weathers(weather_mask);
    let puddles = on.puddles && (crate::weather::plain_weather(weather) == RAIN || allowed.contains(&RAIN));
    let falls = crate::weather::plain_weather(weather) == RAIN || crate::weather::plain_weather(weather) == SNOW || allowed.contains(&RAIN) || allowed.contains(&SNOW);
    TrackVisuals {
        smoothing: on.smoothing,
        ground_map: on.water || on.weather || puddles,
        puddles,
        snow: on.snow && crate::weather::plain_weather(weather) == SNOW,
        cover: falls,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_is_off_by_default_and_the_slider_reads_none() {
        let s = Settings::default();
        assert!(VISUAL_OPTIONS.iter().all(|o| !(o.get)(&s)));
        assert_eq!(visual_settings(&s), Visuals::default());
        assert_eq!(weather_level(&s), 0);
        let mut on = s.clone();
        on.volumetric_weather = true;
        assert_eq!(weather_level(&on), 2);
    }

    #[test]
    fn snow_depth_only_for_a_race_that_begins_in_snow() {
        let s = Settings { snow_cover: true, ..Default::default() };
        assert!(track_visuals(&s, SNOW, None).snow);
        assert!(!track_visuals(&s, RAIN, None).snow);
    }

    fn with(f: impl Fn(&mut Settings)) -> Settings {
        let mut s = Settings::default();
        f(&mut s);
        s
    }

    /// tests/visuals.test.mjs: the switches in Options' order, off by default, all on reading all on.
    #[test]
    fn every_part_has_a_switch_in_options_order() {
        let keys: Vec<&str> = VISUAL_OPTIONS.iter().map(|o| o.key).collect();
        assert_eq!(keys, ["terrainSmoothing", "enhancedWater", "volumetricWeather", "rainPuddles", "snowCover", "groundDetail", "naturalLight", "glossyPaint", "lensEffects", "truckLamps", "richParticles", "replayEffects"]);
        assert!(VISUAL_OPTIONS.iter().all(|o| !o.label.is_empty() && !o.hint.is_empty()));
        let on = with(|s| VISUAL_OPTIONS.iter().for_each(|o| (o.set)(s, true)));
        let v = visual_settings(&on);
        assert!(v.smoothing && v.water && v.weather && v.puddles && v.snow && v.detail && v.light && v.gloss && v.lens && v.lamps && v.particles && v.replay);
        let sliders: Vec<&str> = VISUAL_OPTIONS.iter().filter(|o| o.amount.is_some()).map(|o| o.key).collect();
        assert_eq!(sliders, ["volumetricWeather"]);
    }

    /// tests/visuals.test.mjs: the track is built with what the switches ask for.
    #[test]
    fn the_track_is_built_with_what_the_switches_ask_for() {
        let all = with(|s| VISUAL_OPTIONS.iter().for_each(|o| (o.set)(s, true)));
        let tv = |smoothing, ground_map, puddles, snow, cover| TrackVisuals { smoothing, ground_map, puddles, snow, cover };
        assert_eq!(track_visuals(&all, 0, Some(0x90)), tv(true, true, true, false, true));
        assert_eq!(track_visuals(&all, 0, Some(1)), tv(true, true, false, false, false));
        assert!(track_visuals(&all, RAIN, Some(0)).puddles);
        assert!(!track_visuals(&with(|s| { VISUAL_OPTIONS.iter().for_each(|o| (o.set)(s, true)); s.rain_puddles = false; }), RAIN, Some(0x90)).puddles);
        assert!(track_visuals(&all, SNOW, Some(0xffff)).snow);
        assert!(!track_visuals(&all, 0, Some(0xffff)).snow);
        let off = Settings::default();
        assert_eq!(track_visuals(&off, RAIN, Some(0xffff)), TrackVisuals { cover: true, ..Default::default() });
        assert_eq!(track_visuals(&off, SNOW, Some(0xffff)), TrackVisuals { cover: true, ..Default::default() });
        assert_eq!(track_visuals(&off, 0, Some(1)), TrackVisuals::default());
        assert!(track_visuals(&with(|s| s.enhanced_water = true), 0, Some(1)).ground_map);
        assert!(track_visuals(&with(|s| s.volumetric_weather = true), 0, Some(1)).ground_map);
        assert!(track_visuals(&with(|s| s.rain_puddles = true), RAIN, Some(1)).ground_map);
        assert!(!track_visuals(&with(|s| s.snow_cover = true), SNOW, Some(1)).ground_map);
        assert_eq!(track_visuals(&with(|s| s.snow_cover = true), SNOW, Some(1)), tv(false, false, false, true, true));
        assert!(track_visuals(&all, RAIN, Some(0)).cover);
        assert!(track_visuals(&all, 0, Some(0x20)).cover);
        for f in [|s: &mut Settings| s.volumetric_weather = true, |s: &mut Settings| s.rain_puddles = true, |s: &mut Settings| s.snow_cover = true] {
            assert!(track_visuals(&with(f), RAIN, Some(1)).cover);
        }
        assert!(!track_visuals(&with(|s| { s.terrain_smoothing = true; s.enhanced_water = true; }), 0, Some(1)).cover);
    }
}
