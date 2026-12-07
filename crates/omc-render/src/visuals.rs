//! The port's own scenery a race or a replay is drawn with (OpenMTM2 `src/render/scenery.js`): the switches as they are
//! when it loads (`game/visuals.js` `visualSettings`, `game/aa.js` `aaFor`, `game/graphics.js` `renderScale`), which
//! the renderer builds its pipelines and its passes for in `Renderer::load_track`. A change takes effect from the next
//! race, as in OpenMTM2.
//!
//! Every part is carried, so the parts that plug in later (the ground, the water, the weather, the particles and the
//! lamps: docs/RENDER_HOOKS.md) read their switch here.

use omc_rules::aa::{aa_for, AaChoice};
use omc_rules::graphics::render_scale;
use omc_rules::settings::Settings;
use omc_rules::visuals::{visual_settings, weather_level, Visuals};

/// The switches a track is drawn with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderVisuals {
    /// Every part's switch (`visualSettings`), as the settings have it.
    pub on: Visuals,
    /// Natural light as drawn: it is the enhanced look's (scenery.js: `on.light && look === "enhanced"`).
    pub light: bool,
    /// The anti-aliasing (`aaFor`): never `Auto`.
    pub aa: AaChoice,
    /// The share of the window's points the race is drawn at, each way (`renderScale`).
    pub render_scale: f32,
    /// The Volumetric weather slider's step (`weatherLevel`), 0 when the part is off.
    pub weather_level: u32,
    /// With Ground detail, the grain on the ground boxes too (settings `groundBoxGrain`, scenery.js `boxes`).
    pub box_grain: bool,
    /// MTM2's own reflections (Options, Advanced; VISUALS.md "MTM2's reflections"): the world mirrored in the game's
    /// water (water.rs `MirrorPass`) and CLOUDENV on the trucks' bodies (truck_reflection.rs).
    pub water_reflections: bool,
    pub truck_reflections: bool,
    /// The lit materials sum the lights on the ground (light.wgsl `pools_light`, define `POOLS`): with "Truck lamps",
    /// whose headlights light the ground in any weather by each truck's switch, or in a race begun in a weather that
    /// lights the lamps (game/truck-lights.js `placeHeadlightPools`: the game's own pools). Without it the shaders are
    /// as they were: a clear day at Off pays nothing for the pools (VISUALS.md, "Cost").
    pub pools: bool,
    /// The track's backdrops are drawn this race (Options' "Track backdrops"): with the volume the far world dissolves
    /// into them, which takes the ground's faded pipelines (ground.rs `GroundKey::fade`).
    pub backdrops: bool,
    /// The weather the race begins in (`in_weather`): the rain's and snow's fields are built at the start in rain or
    /// snow, else as a weather first needs them (precipitation.rs `FieldRecipe`).
    pub weather: i32,
    /// Ground-Truth Ambient Occlusion (half-res horizon integration + depth-aware bilateral apply).
    pub gtao: bool,
    /// Screen-Space Reflections on Reflective water and Rain puddles (active only when water or puddles is enabled).
    pub ssr: bool,
    /// Temporal Super Resolution (per-object motion vectors, native-res history accumulation, mip bias, RCAS).
    pub taau: bool,
    /// RCAS sharpening strength (0.0 to 1.0) when `taau` is active.
    pub sharpness: f32,
}

impl Default for RenderVisuals {
    /// The game's own picture, drawn straight to the window: what the menus' truck previews draw.
    fn default() -> Self {
        RenderVisuals { on: Visuals::default(), light: false, aa: AaChoice::Off, render_scale: 1.0, weather_level: 0, box_grain: false, water_reflections: false, truck_reflections: false, pools: false, backdrops: false, weather: 0, gtao: false, ssr: false, taau: false, sharpness: 0.0 }
    }
}

impl RenderVisuals {
    /// The switches of `settings` for a race in the enhanced look (`enhanced`) or the classic one.
    pub fn from_settings(settings: &Settings, enhanced: bool) -> RenderVisuals {
        let on = visual_settings(settings);
        let taau = settings.taau;
        RenderVisuals {
            on,
            light: on.light && enhanced,
            aa: if taau { AaChoice::Taa } else { aa_for(settings) },
            render_scale: render_scale(settings.render_scale) as f32,
            weather_level: weather_level(settings),
            box_grain: settings.ground_box_grain,
            water_reflections: settings.water_reflections,
            truck_reflections: settings.truck_reflections,
            pools: on.lamps,
            backdrops: settings.backdrops,
            weather: 0,
            gtao: settings.ambient_occlusion,
            ssr: settings.screen_space_reflections && (on.water || on.puddles),
            taau,
            sharpness: if taau { omc_rules::options_lists::sharpness_amount(settings.sharpness) } else { 0.0 },
        }
    }

    /// These switches for a race begun in `weather` (game/weather.js): the pools are summed too where the weather lights
    /// the lamps.
    pub fn in_weather(mut self, weather: i32) -> RenderVisuals {
        self.pools |= omc_rules::weather::weather_look(weather).headlights;
        self.weather = weather;
        self
    }

    /// These switches with the track's backdrops drawn or not (the `--track` path's `--backdrops`).
    pub fn with_backdrops(mut self, backdrops: bool) -> RenderVisuals {
        self.backdrops = backdrops;
        self
    }

    /// The world shaders' defines for these switches (shader.rs, naga_oil): each part's code is in the shader only
    /// while its switch is on, so a switch off draws the picture as it was drawn before.
    pub fn defines(&self) -> Vec<&'static str> {
        let mut d = Vec::new();
        if self.light {
            d.push("NATURAL_LIGHT");
        }
        if self.on.gloss {
            d.push("GLOSS");
        }
        // Volumetric weather (atmosphere.rs): the fog as a volume, the sky's veil, the lamps dimmed by the fog.
        if self.weather_level > 0 {
            d.push("VOLUMETRIC");
        }
        // The lights on the ground (light.wgsl `pools_light`): the headlights' pools and the start gantry's light.
        if self.pools {
            d.push("POOLS");
        }
        // "Truck lamps"' start gantry: its bars' faces as rows of round lamps (start-lamps.js).
        if self.on.lamps {
            d.push("START_LAMPS");
        }
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_is_the_games_picture_and_natural_light_needs_the_enhanced_look() {
        let s = Settings::default();
        let v = RenderVisuals::from_settings(&s, true);
        assert_eq!(v.on, Visuals::default());
        assert!(v.defines().is_empty());
        assert_eq!(v.aa, AaChoice::Msaa);
        let lit = Settings { natural_light: true, glossy_paint: true, lens_effects: true, ..Default::default() };
        assert_eq!(RenderVisuals::from_settings(&lit, true).defines(), ["NATURAL_LIGHT", "GLOSS"]);
        assert_eq!(RenderVisuals::from_settings(&lit, false).defines(), ["GLOSS"]);
        assert_eq!(RenderVisuals::from_settings(&lit, true).aa, AaChoice::Fxaa);
        assert_eq!(RenderVisuals::from_settings(&Settings { render_scale: 0.75, ..Default::default() }, true).render_scale, 0.75);
    }

    #[test]
    fn the_race_weather_and_backdrops_are_carried_and_add_no_defines() {
        let v = RenderVisuals::from_settings(&Settings::default(), true).in_weather(4).with_backdrops(true);
        assert_eq!((v.weather, v.backdrops), (4, true));
        assert!(v.defines().is_empty(), "rain at Off compiles the game's picture");
    }

    #[test]
    fn the_pools_are_in_the_shaders_with_truck_lamps_or_in_a_weather_that_lights_the_lamps() {
        let off = RenderVisuals::from_settings(&Settings::default(), false);
        assert!(off.in_weather(0).defines().is_empty(), "a clear day at Off pays nothing for the pools");
        assert_eq!(off.in_weather(7).defines(), ["POOLS"]);
        let lamps = RenderVisuals::from_settings(&Settings { truck_lamps: true, ..Default::default() }, true);
        assert_eq!(lamps.in_weather(0).defines(), ["POOLS", "START_LAMPS"]);
    }

    #[test]
    fn desktop_enhancements_default_off_and_gate_cleanly() {
        let off = RenderVisuals::from_settings(&Settings::default(), true);
        assert!(!off.gtao && !off.ssr && !off.taau && off.sharpness == 0.0);

        let taau = RenderVisuals::from_settings(&Settings { aa: AaChoice::Msaa, taau: true, sharpness: 60, ..Default::default() }, true);
        assert!(taau.taau && taau.aa == AaChoice::Taa && (taau.sharpness - 0.6).abs() < 1e-6);

        let ssr_no_water = RenderVisuals::from_settings(&Settings { screen_space_reflections: true, ..Default::default() }, true);
        assert!(!ssr_no_water.ssr);
        let ssr_water = RenderVisuals::from_settings(&Settings { screen_space_reflections: true, enhanced_water: true, ..Default::default() }, true);
        assert!(ssr_water.ssr);
        let ssr_puddles = RenderVisuals::from_settings(&Settings { screen_space_reflections: true, rain_puddles: true, ..Default::default() }, true);
        assert!(ssr_puddles.ssr);
    }
}
