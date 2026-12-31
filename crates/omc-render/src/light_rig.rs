//! The scene's lights each frame (OpenMTM2 `src/render/light-rig.js` with "Natural light", `src/render/gloss.js`
//! `update` with "Glossy paint"; the rules are omc-rules `lighting`): the sun in the colour of its hour, the sky's light
//! from above and the ground's from below as one hemisphere light, how dark the sun's shadows are, and what paint
//! mirrors. Without Natural light the scene keeps the white sun and white ambient light race.js always had.
//!
//! The level's tones are read once, when the track loads, as OpenMTM2 reads them when the rig is made: the sky art's
//! colours overhead and at the horizon (`skyTones`) and the ground art's mean (`meanTone`).

use crate::renderer::Light;
use crate::scene::TrackScene;
use glam::Vec3;
use omc_rules::lighting::{light_rig, mean_tone, sky_tones, sun_direction, RigScene, SkyTones, DEFAULT_GROUND, PAINT};
use omc_rules::weather::weather_look;

/// What a track gives its lights: the sky art's tones, the ground art's colour, and whether it is a stadium.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightScene {
    pub tones: SkyTones,
    pub ground: [f64; 3],
    pub indoor: bool,
}

impl LightScene {
    /// The tones of `scene`'s sky art and ground art (`createLightRig`, `createGloss`).
    pub fn new(scene: &TrackScene) -> LightScene {
        let tones = sky_tones(scene.sky.as_ref().filter(|s| !s.rgba.is_empty()).map(|s| (s.rgba.as_slice(), s.width, s.height)));
        let ground = scene
            .ground_art
            .and_then(|t| scene.textures.arrays.get(t.array as usize).and_then(|a| a.layers.get(t.layer as usize)))
            .map(|px| mean_tone(Some(px)))
            .unwrap_or(DEFAULT_GROUND);
        LightScene { tones, ground, indoor: scene.indoor }
    }
}

/// One frame's lights, as the view uniform carries them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameLight {
    /// The way to the sun, scene frame.
    pub to_sun: Vec3,
    /// The sun's colour times its strength.
    pub sun_light: [f32; 3],
    /// The hemisphere light's sky and ground colours (Natural light).
    pub sky: [f32; 3],
    pub ground: [f32; 3],
    /// How dark the sun's shadows are (1 without Natural light).
    pub shadow: f32,
}

/// The lights for this frame (`lightRig.apply`): with `natural` the rig of the weather in `light` for `scene`, the sun
/// put where the weather has it (`set`), else the level's sun (`level_sun`) in white at `light.sun`.
pub fn frame_light(scene: &LightScene, natural: bool, level_sun: Vec3, light: &Light) -> FrameLight {
    if !natural {
        let s = light.sun;
        return FrameLight { to_sun: level_sun, sun_light: [s; 3], sky: [light.ambient; 3], ground: [light.ambient; 3], shadow: 1.0 };
    }
    let level = [level_sun.x as f64, level_sun.y as f64, level_sun.z as f64];
    let way = sun_direction(light.weather, level, scene.indoor);
    let rig = light_rig(
        light.weather,
        &RigScene { zenith: scene.tones.zenith, ground: scene.ground, to_sun: level, flash: light.flash as f64, indoor: scene.indoor },
    );
    let f = |c: [f64; 3]| c.map(|v| v as f32);
    FrameLight {
        to_sun: Vec3::new(way[0] as f32, way[1] as f32, way[2] as f32).normalize_or(level_sun),
        sun_light: f(rig.sun_color.map(|c| c * rig.sun_strength)),
        sky: f(rig.sky),
        ground: f(rig.ground),
        shadow: rig.shadow as f32,
    }
}

/// The track's own light tint on a frame's lights (weather-scene.js `applyLight`: `sun.color.multiply(tint)`, the
/// hemisphere light's `color` and `groundColor`, or the ambient light's): each light's colour times `tint`.
pub fn tint_light(light: &mut FrameLight, tint: [f32; 3]) {
    for k in 0..3 {
        light.sun_light[k] *= tint[k];
        light.sky[k] *= tint[k];
        light.ground[k] *= tint[k];
    }
}

/// What paint mirrors this frame (`createGloss` `update`): the sky's colours overhead and at the horizon, the ground's
/// as bright as the weather leaves it, the sun's light, and how much more everything shines wet (Rain).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlossLight {
    pub zenith: [f32; 4],
    pub horizon: [f32; 4],
    pub ground: [f32; 4],
    pub sun: [f32; 4],
}

pub fn gloss_light(scene: &LightScene, frame: &FrameLight, weather: i32) -> GlossLight {
    let look = weather_look(weather);
    let wet = if look.rain { PAINT.wet } else { 1.0 } as f32;
    let f = |c: [f64; 3], k: f64, w: f32| [(c[0] * k) as f32, (c[1] * k) as f32, (c[2] * k) as f32, w];
    GlossLight {
        zenith: f(scene.tones.zenith, 1.0, wet),
        horizon: f(scene.tones.horizon, 1.0, 0.0),
        ground: f(scene.ground, look.light, 0.0),
        sun: [frame.sun_light[0], frame.sun_light[1], frame.sun_light[2], 0.0],
    }
}

/// The sun's (or the moon's) glint on shiny paint in a weather (OMC only): how strong it is against the sun's light and
/// how tight (the power its lobe is raised to). Clear keeps a small hot point instead of OpenMTM2's broad round spot;
/// an overcast weather hides the sun, so nothing glints; Dusk's low sun and Night's moon are smaller points still.
pub fn sun_glint(weather: i32) -> (f32, f32) {
    match weather {
        0 => (0.6, 1200.0),
        6 => (0.5, 4000.0),
        7 => (0.4, 4000.0),
        _ => (0.0, 1200.0),
    }
}

/// How much bright paint glows at Dusk, Night and Pitch Black (OMC only): two thirds of the lens's glow (post.rs
/// `PostLight::glow_cut`) and of the lamps' light on a model (view.wgsl `pools.z`: light.wgsl `pools_light_of`,
/// lamps.wgsl `lamp_knee`), where yellow paint and signs glowed as if lit from within (user 2026-12-18), times
/// Options' "Night glow" (`amount`, 1 for OMC's own).
pub const DARK_GLOW: f32 = 2.0 / 3.0;
/// The share of the lens's glow cut in `weather`, 0 none.
pub fn glow_cut(weather: i32, amount: f32) -> f32 {
    match omc_rules::weather::dark_of(weather) {
        6..=8 => (1.0 - DARK_GLOW * amount.max(0.0)).max(-1.0),
        _ => 0.0,
    }
}
/// The lamps' light on a model as a share of the ground's (view.wgsl `pools.z`).
pub fn model_glow(amount: f32) -> f32 {
    DARK_GLOW * amount.max(0.0)
}

/// How bright the scenery is lit at Night (OMC only): the terrain, the surface meshes, the models, the ground boxes and
/// the trucks, the sun's and the sky's light on them and the lamps' (their pools and beams), 30% darker than the
/// weather's own light, which read as too bright for a night (user 2026-12-18). The sky is `dark_sky`'s.
pub fn night_scene(weather: i32) -> f32 {
    if omc_rules::weather::dark_of(weather) == 7 {
        0.7
    } else {
        1.0
    }
}

/// How much darker the sky is drawn at Dusk, Night and Pitch Black, painted or realistic (OMC only; a quarter darker,
/// user 2026-12-17).
pub fn dark_sky(weather: i32) -> f32 {
    match omc_rules::weather::dark_of(weather) {
        6..=8 => 0.75,
        _ => 1.0,
    }
}

/// How bright the realistic sky is drawn (real_sky.rs, sky_dome.wgsl): `dark_sky`, and at Dusk and Night a quarter
/// darker again (user 2026-12-18); at Night and Pitch Black a tenth of that, which at a quarter still read as too
/// bright (user 2026-12-18), times Options' "Night sky brightness" (`amount`, 1 for OMC's own).
/// The stars and the moon keep `real_sky_lights`.
pub const NIGHT_SKY: f32 = 0.1;
pub fn real_sky_shade(weather: i32, amount: f32) -> f32 {
    let night = if matches!(omc_rules::weather::dark_of(weather), 7 | 8) { NIGHT_SKY * amount.max(0.0) } else { 1.0 };
    real_sky_lights(weather) * night
}
/// How bright the realistic sky's stars and sun or moon are drawn: `dark_sky`, and at Dusk and Night a quarter darker
/// again, not Night's tenth (`real_sky_shade`), which would put them out.
pub fn real_sky_lights(weather: i32) -> f32 {
    dark_sky(weather) * if matches!(omc_rules::weather::dark_of(weather), 6 | 7) { 0.75 } else { 1.0 }
}

/// How bright the sky dome is drawn in a weather (OMC only): Night's art darkened, the rest as painted, and Dusk, Night
/// and Pitch Black a quarter darker again (`dark_sky`).
pub fn sky_shade(weather: i32) -> f32 {
    // An overcast sky at a time of day keeps its day's art, so that is drawn as dark as the time.
    let own = weather >= omc_rules::weather::FIRST_PAIR;
    let art = match omc_rules::weather::dark_of(weather) {
        6 if own => 0.5,
        7 if own => 0.2,
        8 if own => 0.06,
        7 => 0.35,
        _ => 1.0,
    };
    art * dark_sky(weather)
}

/// A track's backdrop weather look: the linear rgb tint and the share of its own colour it keeps (`setBackdropWeather`),
/// ported from OpenMTM2 `src/render/track-scene.js` (`BACKDROP_WEATHER`), with Dusk's and Night's darker shades from
/// `src/game/lighting.js` (`backdropShade`) in their place, as OpenMetalCrush has them. Dusk's matches the far terrain
/// under its low orange light (measured on TPARK: the backdrop at sRGB 57, 52, 49 against the terrain's 30, 23, 20 at
/// 0.2 grey), so the far hills and the backdrop read as one; without this an unlit backdrop stays in full daylight under
/// a rainy or cloudy sky.
pub fn backdrop_look(weather: i32) -> ([f32; 3], f32) {
    // At a time of day of its own the time's.
    match if weather >= omc_rules::weather::FIRST_PAIR { omc_rules::weather::dark_of(weather) } else { weather } {
        6 => ([0.06, 0.045, 0.04], 1.0),
        7 => ([0.06, 0.06, 0.06], 1.0),
        w => {
            const TABLE: [(u32, f32); 9] = [
                (0xffffff, 1.0),
                (0xb4b4b8, 0.45),
                (0x9c9ca2, 0.35),
                (0x8a8a90, 0.25),
                (0x8c8c96, 0.4),
                (0xc6c8cc, 0.4),
                (0x7a6466, 0.9),
                (0x3c3d58, 0.8),
                (0x16161e, 0.6),
            ];
            let (hex, saturation) = TABLE.get(w.max(0) as usize).copied().unwrap_or(TABLE[0]);
            let tint = [(hex >> 16) & 255, (hex >> 8) & 255, hex & 255].map(|c| crate::fog::srgb_to_linear(c as f32 / 255.0));
            (tint, saturation)
        }
    }
}

/// How strongly each part of a truck shines (truck-object.js `userData.gloss`: render/gloss.js `GLOSS`): the body's
/// paint, a tire (none: rubber is matt), the running gear (the axles).
pub const GLOSS_BODY: f32 = PAINT.body as f32;
pub const GLOSS_TIRE: f32 = PAINT.tire as f32;
pub const GLOSS_GEAR: f32 = PAINT.gear as f32;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_natural_light_the_sun_is_white_and_the_shadows_full() {
        let s = LightScene { tones: omc_rules::lighting::DEFAULT_TONES, ground: DEFAULT_GROUND, indoor: false };
        let sun = Vec3::new(-1.0, 1.0, 0.0).normalize();
        let l = Light { ambient: 0.9, sun: 2.2, weather: 6, flash: 0.0 };
        let off = frame_light(&s, false, sun, &l);
        assert_eq!(off.to_sun, sun);
        assert_eq!(off.sun_light, [2.2; 3]);
        assert_eq!(off.shadow, 1.0);
        // Dusk with Natural light: the sun 11 degrees up on the level's bearing, orange.
        let dusk = frame_light(&s, true, sun, &l);
        assert!((dusk.to_sun.y.asin().to_degrees() - 11.0).abs() < 1e-3);
        assert!(dusk.sun_light[0] > dusk.sun_light[2] * 2.0);
        // No glint under a cloud, a smaller one at Dusk than in Clear; Night's sky darker.
        assert_eq!(sun_glint(1).0, 0.0);
        assert!(sun_glint(6).1 > sun_glint(0).1);
        assert!(sky_shade(7) < sky_shade(0));
        let (dusk_tint, dusk_sat) = backdrop_look(6);
        assert!(dusk_tint[0] < 0.1 && dusk_tint[2] < dusk_tint[0], "Dusk's dark and warm");
        assert_eq!(dusk_sat, 1.0);
        assert_eq!(backdrop_look(7), ([0.06; 3], 1.0));
        assert_eq!(backdrop_look(0), ([1.0; 3], 1.0));
        // Rain's backdrop is greyed and dimmed with OpenMTM2's table (0x8c8c96, saturation 0.4).
        let (rain_tint, rain_sat) = backdrop_look(4);
        assert_eq!(rain_sat, 0.4);
        let c = |v: u8| crate::fog::srgb_to_linear(v as f32 / 255.0);
        assert_eq!(rain_tint, [c(0x8c), c(0x8c), c(0x96)]);
        assert!(rain_tint[0] < 0.3);
        let rain = gloss_light(&s, &dusk, 4);
        assert_eq!(rain.zenith[3], 1.5);
        assert_eq!(gloss_light(&s, &dusk, 0).zenith[3], 1.0);
    }
}
