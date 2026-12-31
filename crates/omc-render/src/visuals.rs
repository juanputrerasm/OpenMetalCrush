//! The port's own scenery a race or a replay is drawn with (OpenMTM2 `src/render/scenery.js`): the switches as they are
//! when it loads (`game/visuals.js` `visualSettings`, `game/aa.js` `aaFor`, `game/graphics.js` `renderScale`), which
//! the renderer builds its pipelines and its passes for in `Renderer::load_track`. A change takes effect from the next
//! race, as in OpenMTM2.
//!
//! Every part is carried, so the parts that plug in later (the ground, the water, the weather, the particles and the
//! lamps: docs/RENDER_HOOKS.md) read their switch here.

use omc_rules::aa::{aa_for, AaChoice};
use omc_rules::graphics::render_scale;
use omc_rules::settings::{LightingSettings, Settings};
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
    /// Hardware ray tracing's parts (rt.rs, docs/RAY_TRACING.md), as the graphics card can draw them (`traced`).
    pub rt: RtSwitches,
    /// The realistic sky in the painted one's place (real_sky.rs, docs/SKY.md), and its clouds' step (omc-rules
    /// `sky::cloud_level`: 0 none).
    pub sky: bool,
    pub clouds: u32,
    /// "Random clouds", "Cloud cover" and "Cloud size" (omc-rules `sky::cloud_shape`).
    pub cloud_options: omc_rules::sky::CloudOptions,
    /// Physically based material layers (pbr.wgsl, docs/PBR_MATERIALS.md), and surface relief scale percent.
    pub pbr: bool,
    pub pbr_relief_percent: u32,
    /// "Realistic water" (water_real.wgsl, docs/WATER.md): with Reflective water in the enhanced look, the water mirrors
    /// the world drawn mirrored in its plane, and its bed takes the waves' light.
    pub water_real: bool,
    /// Options' "Night sky brightness" and "Night glow", shares of OMC's own (1 its own; user, 2026-12-18):
    /// light_rig.rs `real_sky_shade`, `dark_glow`.
    pub night_sky: f32,
    pub night_glow: f32,
    /// "Vegetation shadows": Community Patch 4's plants and 4x4 Evolution's trees cast in the shadow maps.
    pub vegetation_shadows: bool,
    /// Custom Patch: lighting sliders captured for this race, including its replays.
    pub lighting: LightingSettings,
}

/// Hardware ray tracing's switches (Options, Advanced; an OpenMetalCrush desktop addition): the sun's shadow, the
/// reflections, the ambient occlusion, one-bounce global illumination and the lamps' shadows, each by rays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RtSwitches {
    pub shadows: bool,
    pub reflections: bool,
    pub ambient_occlusion: bool,
    pub gi: bool,
    pub gi_quality: u8,
    pub lamp_shadows: bool,
    /// "Ray-traced vegetation shadows": the plants and trees stand in the way of the sun's, the lamps', the bounced
    /// light's and the ambient occlusion's rays. No part by itself (`any`); without it only the reflections see them.
    pub vegetation: bool,
}

impl RtSwitches {
    /// Whether any part traces rays.
    pub fn any(&self) -> bool {
        self.shadows || self.reflections || self.ambient_occlusion || self.gi || self.lamp_shadows
    }
}

impl Default for RenderVisuals {
    /// The game's own picture, drawn straight to the window: what the menus' truck previews draw.
    fn default() -> Self {
        RenderVisuals { on: Visuals::default(), light: false, aa: AaChoice::Off, render_scale: 1.0, weather_level: 0, box_grain: false, water_reflections: false, truck_reflections: false, pools: false, backdrops: false, weather: 0, gtao: false, ssr: false, taau: false, sharpness: 0.0, rt: RtSwitches::default(), sky: false, clouds: 0, cloud_options: omc_rules::sky::CloudOptions::default(), pbr: false, pbr_relief_percent: omc_rules::materials::DEFAULT_PBR_STRENGTH, water_real: false, night_sky: 1.0, night_glow: 1.0, vegetation_shadows: true, lighting: LightingSettings::default() }
    }
}

/// The anti-aliasing a race with ray tracing (`rays`) is drawn with. On Apple's graphics chips (`apple`) rays traced from
/// a multisampled picture take some 60 times as long: a third of a second a frame on an M5, until the system stops the
/// work and the picture stays black. SMAA takes MSAA's place there; TAA, SMAA, FXAA and no anti-aliasing are not slowed.
fn traced_aa(aa: AaChoice, rays: bool, apple: bool) -> AaChoice {
    if apple && rays && matches!(aa, AaChoice::Msaa | AaChoice::Auto) { AaChoice::Smaa } else { aa }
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
            rt: RtSwitches {
                shadows: settings.rt_shadows,
                reflections: settings.rt_reflections,
                ambient_occlusion: settings.rt_ambient_occlusion,
                gi: settings.rt_gi,
                gi_quality: if settings.rt_gi { settings.rt_gi_quality.min(4) } else { 0 },
                lamp_shadows: settings.rt_lamp_shadows,
                vegetation: settings.rt_vegetation_shadows,
            },
            sky: settings.realistic_sky,
            clouds: omc_rules::sky::cloud_level(settings),
            cloud_options: omc_rules::sky::CloudOptions::of(settings),
            pbr: settings.pbr_materials && enhanced,
            pbr_relief_percent: settings.pbr_material_strength.min(omc_rules::materials::MAX_PBR_STRENGTH),
            water_real: settings.realistic_water && on.water && enhanced,
            night_sky: settings.night_sky.clamp(omc_rules::settings::NIGHT_SKY_RANGE.0, omc_rules::settings::NIGHT_SKY_RANGE.1) as f32 / 100.0,
            night_glow: settings.night_glow.min(omc_rules::settings::NIGHT_GLOW_MAX) as f32 / 100.0,
            vegetation_shadows: settings.cp4_vegetation_shadows,
            lighting: settings.lighting.clamped(),
        }
    }

    /// These switches as a graphics card draws them that can trace rays (`can`) or not (rt.rs `can_trace`): without, no
    /// part of ray tracing; with, the traced reflections take the screen-space ones' place.
    pub fn traced(mut self, can: bool) -> RenderVisuals {
        if !can {
            self.rt = RtSwitches::default();
        }
        if self.rt.reflections {
            self.ssr = false;
        }
        self.aa = traced_aa(self.aa, self.rt.any(), cfg!(target_vendor = "apple"));
        self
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
        // Hardware ray tracing (rt.wgsl): the sun's shadow, the reflections, the lamps' shadows by rays.
        if self.rt.shadows {
            d.push("RT_SHADOWS");
        }
        if self.rt.ambient_occlusion {
            d.push("RT_AO");
        }
        if self.rt.reflections {
            d.push("RT_REFLECTIONS");
        }
        if self.rt.lamp_shadows && self.pools {
            d.push("RT_LAMP_SHADOWS");
        }
        // The realistic sky (real_sky.rs): what mirrors the sky reads its round picture in the painted one's place.
        if self.sky {
            d.push("REALISTIC_SKY");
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

    /// Hardware ray tracing switches work independently and add their defines.
    #[test]
    fn rt_switches_add_defines_independently() {
        let s = Settings { rt_shadows: true, ..Default::default() };
        assert_eq!(RenderVisuals::from_settings(&s, true).defines(), ["RT_SHADOWS"]);
        assert!(!RenderVisuals::from_settings(&Settings::default(), true).rt.any(), "off by default");
        let ao = Settings { rt_ambient_occlusion: true, ..Default::default() };
        assert_eq!(RenderVisuals::from_settings(&ao, true).defines(), ["RT_AO"]);
        let gi = Settings { rt_gi: true, ..Default::default() };
        assert!(RenderVisuals::from_settings(&gi, true).rt.gi);
        let refl = Settings { rt_reflections: true, ..Default::default() };
        assert_eq!(RenderVisuals::from_settings(&refl, true).defines(), ["RT_REFLECTIONS"]);
        assert!(RenderVisuals::from_settings(&refl, true).traced(false).defines().is_empty());
    }

    /// "Realistic water" is Reflective water's by default: it needs Reflective water and the enhanced look (so the
    /// game's own picture, the default, has none), and adds no world define (only the water's and the bed's own programs
    /// change).
    #[test]
    fn realistic_water_is_reflective_waters_by_default() {
        assert!(!RenderVisuals::from_settings(&Settings::default(), true).water_real, "not without Reflective water");
        let on = Settings { enhanced_water: true, ..Default::default() };
        assert!(RenderVisuals::from_settings(&on, true).water_real);
        assert!(!RenderVisuals::from_settings(&on, false).water_real, "the classic look draws the game's water");
        assert!(RenderVisuals::from_settings(&on, true).defines().is_empty());
        let off = Settings { realistic_water: false, ..on.clone() };
        assert!(!RenderVisuals::from_settings(&off, true).water_real, "switched off, Reflective water's own");
        let mut max = Settings::default();
        omc_rules::settings::apply_open_mtm2(&mut max);
        assert!(RenderVisuals::from_settings(&max, true).water_real, "Setup's Enhanced graphics");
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

    /// Ray tracing is off by default, each part its own switch, nothing of it on a card that cannot trace, and the
    /// traced reflections take the screen-space ones' place.
    #[test]
    fn ray_tracing_is_off_by_default_and_only_where_the_card_traces() {
        let off = RenderVisuals::from_settings(&Settings::default(), true);
        assert!(!off.rt.any());
        let all = Settings { rt_shadows: true, rt_reflections: true, rt_ambient_occlusion: true, rt_lamp_shadows: true, enhanced_water: true, screen_space_reflections: true, truck_lamps: true, ..Default::default() };
        let v = RenderVisuals::from_settings(&all, true);
        assert!(v.rt.shadows && v.rt.reflections && v.rt.ambient_occlusion && v.rt.lamp_shadows && v.ssr);
        let traced = v.traced(true);
        assert!(!traced.ssr && traced.rt == v.rt);
        for d in ["RT_SHADOWS", "RT_REFLECTIONS", "RT_LAMP_SHADOWS"] {
            assert!(traced.defines().contains(&d), "{d}");
        }
        let plain = v.traced(false);
        assert!(!plain.rt.any() && plain.ssr);
        assert!(!plain.defines().iter().any(|d| d.starts_with("RT_")));
        // Reflections also apply to glossy paint and CP3 materials even without water or puddles; the lamps' shadows need
        // the lamps' light.
        let dry = RenderVisuals::from_settings(&Settings { rt_reflections: true, ..Default::default() }, true);
        assert!(dry.rt.reflections);
        let unlit = RenderVisuals::from_settings(&Settings { rt_lamp_shadows: true, ..Default::default() }, true).traced(true);
        assert!(unlit.rt.lamp_shadows && !unlit.defines().contains(&"RT_LAMP_SHADOWS"));
    }

    /// The vegetation casts unless its switches are off, one for the shadow maps and one for the rays; neither traces.
    #[test]
    fn vegetation_shadows_are_on_by_default_and_switch_apart() {
        let v = RenderVisuals::from_settings(&Settings::default(), true);
        assert!(v.vegetation_shadows && v.rt.vegetation && !v.rt.any());
        let maps = RenderVisuals::from_settings(&Settings { cp4_vegetation_shadows: false, ..Default::default() }, true);
        assert!(!maps.vegetation_shadows && maps.rt.vegetation);
        let rays = RenderVisuals::from_settings(&Settings { rt_vegetation_shadows: false, rt_shadows: true, ..Default::default() }, true);
        assert!(rays.vegetation_shadows && !rays.rt.vegetation && rays.rt.any());
    }

    /// MSAA and rays are never drawn together on a Mac, where they turn the picture black.
    #[test]
    fn msaa_gives_way_to_smaa_with_rays_on_apple_chips() {
        assert_eq!(traced_aa(AaChoice::Msaa, true, true), AaChoice::Smaa);
        assert_eq!(traced_aa(AaChoice::Msaa, false, true), AaChoice::Msaa);
        assert_eq!(traced_aa(AaChoice::Msaa, true, false), AaChoice::Msaa);
        for aa in [AaChoice::Off, AaChoice::Fxaa, AaChoice::Smaa, AaChoice::Taa] {
            assert_eq!(traced_aa(aa, true, true), aa);
        }
        let v = RenderVisuals::from_settings(&Settings { aa: AaChoice::Msaa, rt_shadows: true, ..Default::default() }, true);
        assert_eq!(v.traced(false).aa, AaChoice::Msaa, "a card that traces no rays keeps MSAA");
        if cfg!(target_vendor = "apple") {
            assert_eq!(v.traced(true).aa, AaChoice::Smaa);
        }
    }

    /// The realistic sky is off by default; on, it has the clouds' step the settings ask for, and what mirrors the sky
    /// takes its define.
    #[test]
    fn the_realistic_sky_is_off_by_default_and_carries_its_clouds() {
        let off = RenderVisuals::from_settings(&Settings::default(), true);
        assert!(!off.sky && off.clouds == 0 && !off.defines().contains(&"REALISTIC_SKY"));
        let on = RenderVisuals::from_settings(&Settings { realistic_sky: true, cloud_quality: 3, ..Default::default() }, false);
        assert!(on.sky && on.clouds == 3 && on.defines().contains(&"REALISTIC_SKY"));
        let clear = RenderVisuals::from_settings(&Settings { realistic_sky: true, cloud_quality: 0, ..Default::default() }, true);
        assert!(clear.sky && clear.clouds == 0);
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

    #[test]
    fn pbr_materials_are_off_by_default_and_enable_rt_reflections() {
        let off = RenderVisuals::from_settings(&Settings::default(), true);
        assert!(!off.pbr);
        let on = RenderVisuals::from_settings(&Settings { pbr_materials: true, rt_reflections: true, pbr_material_strength: 140, ..Default::default() }, true);
        assert!(on.pbr && on.rt.reflections && on.pbr_relief_percent == 140);
        let classic = RenderVisuals::from_settings(&Settings { pbr_materials: true, ..Default::default() }, false);
        assert!(!classic.pbr, "classic look stays faithful without PBR");
    }
}
