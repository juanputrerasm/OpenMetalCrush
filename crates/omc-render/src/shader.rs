//! WGSL composed with naga_oil (`#import`, `#ifdef`): modules of shared parts imported by each shader (the view and the
//! fog, the light and the curve, the paint, the passes over the picture), and shader defines for the variants. This
//! replaces three.js's chunk patching (OpenMTM2 `src/render/shader-hooks.js`). A Phase 5 part adds its module to
//! `MODULES` (after those it imports) and its define to `visuals::RenderVisuals::defines`.

use naga_oil::compose::{ComposableModuleDescriptor, Composer, NagaModuleDescriptor, ShaderDefValue, ShaderLanguage, ShaderType};
use std::borrow::Cow;
use std::collections::HashMap;

/// The composable modules, each after those it imports: the curve, the view, the light, the paint, the post passes'.
const MODULES: [(&str, &str); 15] = [
    ("tone.wgsl", include_str!("shaders/tone.wgsl")),
    // Hardware ray tracing (rt.rs), imported under its switches by the view, the light, the water, the ground and the
    // ray-traced ambient occlusion.
    ("rt.wgsl", include_str!("shaders/rt.wgsl")),
    ("view.wgsl", include_str!("shaders/view.wgsl")),
    ("lamps.wgsl", include_str!("shaders/lamps.wgsl")),
    // The fog as a volume (atmosphere.rs) and how it reaches the materials.
    ("atmosphere.wgsl", include_str!("shaders/atmosphere.wgsl")),
    ("fog.wgsl", include_str!("shaders/fog.wgsl")),
    ("light.wgsl", include_str!("shaders/light.wgsl")),
    // Physically based material layers (pbr.wgsl, docs/PBR_MATERIALS.md), imported by world.wgsl and ground.wgsl.
    ("pbr.wgsl", include_str!("shaders/pbr.wgsl")),
    // What a ray sees, lit (rt_shade.wgsl): the reflections by rays.
    ("rt_shade.wgsl", include_str!("shaders/rt_shade.wgsl")),
    ("gloss.wgsl", include_str!("shaders/gloss.wgsl")),
    ("post.wgsl", include_str!("shaders/post.wgsl")),
    // What the water and its ice share (water_surface.rs).
    ("water_common.wgsl", include_str!("shaders/water_common.wgsl")),
    // The ground under the water as its bed (water.rs `Bed`), imported by ground.wgsl.
    ("water_bed.wgsl", include_str!("shaders/water_bed.wgsl")),
    // Screen-Space Reflections (ssr.rs), imported by water.wgsl and ground.wgsl under SSR.
    ("ssr.wgsl", include_str!("shaders/ssr.wgsl")),
    // The realistic sky's air and clouds (real_sky.rs), imported by its passes and its dome.
    crate::real_sky::SKY_MODEL,
];
pub const WORLD: (&str, &str) = ("world.wgsl", include_str!("shaders/world.wgsl"));
pub const SKY: (&str, &str) = ("sky.wgsl", include_str!("shaders/sky.wgsl"));
pub const LINE: (&str, &str) = ("line.wgsl", include_str!("shaders/line.wgsl"));
pub const SHADOW: (&str, &str) = ("shadow.wgsl", include_str!("shaders/shadow.wgsl"));
pub const SHADOW_RESTORE: (&str, &str) = ("shadow_restore.wgsl", include_str!("shaders/shadow_restore.wgsl"));
pub const GLOW: (&str, &str) = ("glow.wgsl", include_str!("shaders/glow.wgsl"));
pub const LENS: (&str, &str) = ("lens.wgsl", include_str!("shaders/lens.wgsl"));
pub const FXAA: (&str, &str) = ("fxaa.wgsl", include_str!("shaders/fxaa.wgsl"));
pub const SMAA: (&str, &str) = ("smaa.wgsl", include_str!("shaders/smaa.wgsl"));
pub const TAA: (&str, &str) = ("taa.wgsl", include_str!("shaders/taa.wgsl"));
pub const BLIT: (&str, &str) = ("blit.wgsl", include_str!("shaders/blit.wgsl"));
pub const GTAO: (&str, &str) = ("gtao.wgsl", include_str!("shaders/gtao.wgsl"));
pub const GI_V2: (&str, &str) = ("gi_v2.wgsl", include_str!("shaders/gi_v2.wgsl"));
pub const RTGI: (&str, &str) = ("rtgi.wgsl", include_str!("shaders/rtgi.wgsl"));
pub const RCAS: (&str, &str) = ("rcas.wgsl", include_str!("shaders/rcas.wgsl"));
pub const MOTION: (&str, &str) = ("motion.wgsl", include_str!("shaders/motion.wgsl"));
pub const SSR_CAPTURE: (&str, &str) = ("ssr_capture.wgsl", include_str!("shaders/ssr_capture.wgsl"));
/// The water (water.rs).
pub const WATER_GAME: (&str, &str) = ("water_game.wgsl", include_str!("shaders/water_game.wgsl"));
/// The port's own water and its ice (water_surface.rs).
pub const WATER: (&str, &str) = ("water.wgsl", include_str!("shaders/water.wgsl"));
pub const WATER_ICE: (&str, &str) = ("water_ice.wgsl", include_str!("shaders/water_ice.wgsl"));
/// "Realistic water" (OMC's own, docs/WATER.md): the open water mirroring the world's mirrored picture.
pub const WATER_REAL: (&str, &str) = ("water_real.wgsl", include_str!("shaders/water_real.wgsl"));
/// The land in the water and its smaller pictures (water_land.rs), the ripples' step (water_ripples.rs).
pub const WATER_LAND: (&str, &str) = ("water_land.wgsl", include_str!("shaders/water_land.wgsl"));
pub const WATER_HALF: (&str, &str) = ("water_half.wgsl", include_str!("shaders/water_half.wgsl"));
pub const WATER_RIPPLES: (&str, &str) = ("water_ripples.wgsl", include_str!("shaders/water_ripples.wgsl"));
/// The motes and the sun's shafts under the water (underwater.rs).
pub const UNDERWATER: (&str, &str) = ("underwater.wgsl", include_str!("shaders/underwater.wgsl"));
/// The base look's spray and rings on the water (water_sprites.rs).
pub const WATER_SPRITES: (&str, &str) = ("water_sprites.wgsl", include_str!("shaders/water_sprites.wgsl"));
/// MTM2's truck reflections (truck_reflection.rs).
pub const TRUCK_REFLECTION: (&str, &str) = ("truck_reflection.wgsl", include_str!("shaders/truck_reflection.wgsl"));
/// Community Patch 4's waterfalls (water_falls.rs).
pub const WATERFALLS: (&str, &str) = ("waterfalls.wgsl", include_str!("shaders/waterfalls.wgsl"));
/// Community Patch 4's fog volumes (fog_volumes.rs).
pub const FOG_VOLUMES: (&str, &str) = ("fog_volumes.wgsl", include_str!("shaders/fog_volumes.wgsl"));
/// Community Patch 4's waterfall droplets (waterfall_spray.rs).
pub const WATERFALL_SPRAY: (&str, &str) = ("waterfall_spray.wgsl", include_str!("shaders/waterfall_spray.wgsl"));
pub const PARTICLES: (&str, &str) = ("particles.wgsl", include_str!("shaders/particles.wgsl"));
pub const TRACKS: (&str, &str) = ("tracks.wgsl", include_str!("shaders/tracks.wgsl"));
pub const CLASSIC_EFFECTS: (&str, &str) = ("classic_effects.wgsl", include_str!("shaders/classic_effects.wgsl"));
/// 4x4 Evolution's grass (evo_grass.rs) and AI life's birds (evo_life.rs).
pub const EVO_GRASS: (&str, &str) = ("evo_grass.wgsl", include_str!("shaders/evo_grass.wgsl"));
pub const EVO_LIFE: (&str, &str) = ("evo_life.wgsl", include_str!("shaders/evo_life.wgsl"));
/// The keyframed placed models' poses (keyframed.rs).
pub const KEYFRAMED: (&str, &str) = ("keyframed.wgsl", include_str!("shaders/keyframed.wgsl"));
/// The rays' texels (rt.rs `Texels`): the track's art resampled for the rays.
pub const RT_TEXELS: (&str, &str) = ("rt_texels.wgsl", include_str!("shaders/rt_texels.wgsl"));
/// The beams' maps by rays (rt.rs `trace_beams`).
pub const RT_BEAMS: (&str, &str) = ("rt_beams.wgsl", include_str!("shaders/rt_beams.wgsl"));
/// The ray-traced sun's rays, one a pixel seen (sun_pass.rs).
pub const SUN_PASS: (&str, &str) = ("sun_pass.wgsl", include_str!("shaders/sun_pass.wgsl"));
/// Skip hidden scenery's boxes (occlusion.rs).
pub const OCCLUSION: (&str, &str) = ("occlusion.wgsl", include_str!("shaders/occlusion.wgsl"));
/// What the extension modes draw (extensions/gpu.rs).
pub const EXTENSIONS: (&str, &str) = ("extensions.wgsl", include_str!("shaders/extensions.wgsl"));
/// 4x4 Evolution's and MTM1's tire debris (tire_debris.rs).
pub const TIRE_DEBRIS: (&str, &str) = ("tire_debris.wgsl", include_str!("shaders/tire_debris.wgsl"));

pub struct Shaders {
    composer: Composer,
}

/// A dev check (not stored): `OMC_SHADER_SALT=<word>` renames the shared modules (`omc::` to `omc<word>::`), so every
/// shader that imports one is new to the driver's own shader cache and the load measures cold compiles.
fn salted(source: &str) -> Cow<'_, str> {
    match std::env::var("OMC_SHADER_SALT") {
        Ok(salt) if !salt.is_empty() => Cow::Owned(source.replace("omc::", &format!("omc{salt}::"))),
        _ => Cow::Borrowed(source),
    }
}

impl Shaders {
    pub fn new() -> Result<Shaders, String> {
        // What naga checks the composed shaders against: its own defaults, and ray queries (rt.rs). The device checks
        // them again against what it has, and only a ray-traced variant uses them.
        let mut composer = Composer::default().with_capabilities(crate::rt::shader_capabilities());
        for (file_path, source) in MODULES {
            let source = salted(source);
            let added = composer
                .add_composable_module(ComposableModuleDescriptor { source: &source, file_path, language: ShaderLanguage::Wgsl, ..Default::default() })
                .map(|_| ());
            added.map_err(|e| e.emit_to_string(&composer))?;
        }
        Ok(Shaders { composer })
    }

    /// A composer with no modules, held while the renderer's own is lent (renderer_load.rs `Renderer::loader`): it
    /// composes nothing, and is never asked to.
    pub(crate) fn none() -> Shaders {
        Shaders { composer: Composer::default() }
    }

    /// A shader module from `(file, source)` with the given defines.
    pub fn module(&mut self, device: &wgpu::Device, (file, source): (&str, &str), defs: &[&str]) -> Result<wgpu::ShaderModule, String> {
        let shader_defs: HashMap<String, ShaderDefValue> = defs.iter().map(|d| (d.to_string(), ShaderDefValue::Bool(true))).collect();
        let source = salted(source);
        let module = self
            .composer
            .make_naga_module(NagaModuleDescriptor { source: &source, file_path: file, shader_type: ShaderType::Wgsl, shader_defs, ..Default::default() })
            .map_err(|e| e.emit_to_string(&self.composer))?;
        Ok(device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(file), source: wgpu::ShaderSource::Naga(Cow::Owned(module)) }))
    }
}

/// A dev check (not stored): with `OMC_PIPE_TRACE` set, how long `what` took from `since`, to stderr.
pub fn trace(what: &str, since: std::time::Instant) {
    if std::env::var_os("OMC_PIPE_TRACE").is_some() {
        eprintln!("pipelines: {what} {:.0} ms", since.elapsed().as_secs_f64() * 1e3);
    }
}

/// `f` over `items`, each on a thread of its own, the results in the items' order. Pipelines are built so: the driver
/// compiles a pipeline's shaders as it is made (Metal's `newLibraryWithSource`, Direct3D's and Vulkan's pipeline
/// compiles), each on one core, and wgpu's device takes pipelines from many threads at once. OpenMTM2 builds its
/// shaders ahead of the first frame the same way (render/scenery.js `compile`), the browser compiling them.
pub fn parallel<T: Send, R: Send>(items: Vec<T>, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    if items.len() < 2 {
        return items.into_iter().map(f).collect();
    }
    let f = &f;
    std::thread::scope(|s| {
        let handles: Vec<_> = items.into_iter().map(|t| s.spawn(move || f(t))).collect();
        handles.into_iter().map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

/// `parallel` for pipelines that share their shaders: the first item of each `key` (the same module and entry points
/// give the driver the same source) is built first, all keys at once, and the others after it, so the driver compiles
/// each source once and finds it in its own cache for the rest (compiled at the same time, each would compile it).
pub fn parallel_shared<T: Send, R: Send, K: PartialEq>(items: Vec<T>, key: impl Fn(&T) -> K, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let mut keys: Vec<K> = Vec::new();
    let (mut first, mut rest) = (Vec::new(), Vec::new());
    for (i, t) in items.into_iter().enumerate() {
        let k = key(&t);
        if keys.contains(&k) {
            rest.push((i, t));
        } else {
            keys.push(k);
            first.push((i, t));
        }
    }
    let f = &f;
    let mut out: Vec<(usize, R)> = parallel(first, |(i, t)| (i, f(t)));
    out.extend(parallel(rest, |(i, t)| (i, f(t))));
    out.sort_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pipelines built on threads come back in the order asked for, each source's first before the rest.
    #[test]
    fn parallel_keeps_the_order_and_builds_a_shared_source_first() {
        assert_eq!(parallel((0..20).collect(), |i: u32| i * 2), (0..20).map(|i| i * 2).collect::<Vec<_>>());
        let first = std::sync::Mutex::new(Vec::new());
        let out = parallel_shared(vec![(0, 'a'), (0, 'b'), (1, 'c'), (0, 'd'), (1, 'e')], |t| t.0, |t| {
            first.lock().unwrap().push(t.1);
            t.1
        });
        assert_eq!(out, ['a', 'b', 'c', 'd', 'e']);
        let order = first.into_inner().unwrap();
        let at = |c| order.iter().position(|&x| x == c).unwrap();
        assert!(at('a') < at('b') && at('a') < at('d') && at('c') < at('e'), "{order:?}");
    }

    /// Every world shader and variant composes and validates (naga), without a device.
    #[test]
    fn the_shaders_compose() {
        let mut s = Shaders::new().unwrap();
        let lit: &[&str] = &["NATURAL_LIGHT", "GLOSS"];
        for (file, defs) in [
            (WORLD, &["WORLD_COPIES"][..]),
            // Community Patch 3's shading (renderer.rs `PipeKey::cp3`), plain, lit, faded and clean-edged.
            (WORLD, &["WORLD_COPIES", "CP3"]),
            (WORLD, &["CP3", "GLOSS", "POOLS"]),
            (WORLD, &["WORLD_COPIES", "FADE_SOLID", "CP3", "VOLUMETRIC"]),
            (WORLD, &["NATURAL_LIGHT", "CLEAN_EDGES", "CP3"]),
            // Physically based material layers (pbr.wgsl, docs/PBR_MATERIALS.md) across world and ground variants.
            (WORLD, &["WORLD_COPIES", "PBR", "NATURAL_LIGHT"]),
            (WORLD, &["PBR", "NATURAL_LIGHT", "POOLS", "REALISTIC_SKY"]),
            (WORLD, &["PBR", "NATURAL_LIGHT", "POOLS", "RT_LAMP_SHADOWS", "RT_REFLECTIONS", "RT_SHADOWS", "REALISTIC_SKY"]),
            (WORLD, &["WORLD_COPIES", "FADE_SOLID", "PBR", "VOLUMETRIC"]),
            (WORLD, &["NATURAL_LIGHT", "CLEAN_EDGES", "PBR"]),
            (crate::ground::GROUND, &["NATURAL_LIGHT", "GROUND_PBR", "POOLS"]),
            (crate::ground::GROUND, &["NATURAL_LIGHT", "GROUND_PBR", "GROUND_DETAIL", "GROUND_WET", "GROUND_WEATHER", "GROUND_SNOW", "POOLS", "REALISTIC_SKY"]),
            (crate::ground::GROUND, &["NATURAL_LIGHT", "GROUND_PBR", "BOXES"]),
            // Terrain maps with every other feature that reads textures in the ground's fragment stage.
            (crate::ground::GROUND, &["NATURAL_LIGHT", "GROUND_PBR", "GROUND_DETAIL", "GROUND_WET", "GROUND_WEATHER", "GROUND_RIPPLES", "POOLS", "WATER_BED", "SSR", "RT_REFLECTIONS", "VOLUMETRIC", "FADE_SOLID"]),
            // "Realistic water"'s bed, with the waves' light on it.
            (crate::ground::GROUND, &["NATURAL_LIGHT", "GROUND_PBR", "GROUND_WET", "GROUND_WEATHER", "GROUND_RIPPLES", "POOLS", "WATER_BED", "WATER_BED_REAL", "RT_SHADOWS", "REALISTIC_SKY"]),
            (crate::ground::GROUND, &["WATER_BED", "WATER_BED_REAL"]),
            // The ground boxes' faces take the terrain maps too, with the weather and their grain.
            (crate::ground::GROUND, &["NATURAL_LIGHT", "GROUND_PBR", "GROUND_DETAIL", "GROUND_WET", "GROUND_SNOW", "GROUND_WEATHER", "POOLS", "REALISTIC_SKY", "VOLUMETRIC", "FADE_SOLID", "BOXES"]),
            (WORLD, &[]),
            (WORLD, &["BACKDROP"]),
            (WORLD, &["WORLD_COPIES", "NATURAL_LIGHT", "GLOSS"]),
            (WORLD, lit),
            (WORLD, &["BACKDROP", "NATURAL_LIGHT"]),
            (WORLD, &["GLOSS"]),
            (WORLD, &["WORLD_COPIES", "POOLS", "START_LAMPS"]),
            (WORLD, &["BACKDROP", "START_LAMPS"]),
            (WORLD, &["NATURAL_LIGHT", "GLOSS", "POOLS", "VOLUMETRIC"]),
            (crate::ground::GROUND, &["POOLS"]),
            (crate::ground::GROUND, &["VOLUMETRIC", "FADE_SOLID", "NATURAL_LIGHT", "GROUND_DETAIL"]),
            (crate::ground::GROUND, &["VOLUMETRIC", "FADE_SOLID", "BOXES"]),
            (crate::ground::GROUND, &["NATURAL_LIGHT", "GROUND_WET", "GROUND_WEATHER", "GROUND_SNOW", "POOLS"]),
            (GLOW, &["VOLUMETRIC"]),
            (EXTENSIONS, &[]),
            (EXTENSIONS, &["NATURAL_LIGHT", "VOLUMETRIC"]),
            (SKY, &[]),
            // The realistic sky (real_sky.rs): its passes, its dome plain and in the fog, the clouds' noises, and what
            // mirrors its round picture.
            (crate::real_sky::SKY_PASSES, &[]),
            (crate::real_sky::SKY_DOME, &[]),
            (crate::real_sky::SKY_DOME, &["VOLUMETRIC"]),
            (crate::real_sky::SKY_NOISE, &[]),
            (WORLD, &["WORLD_COPIES", "CP3", "REALISTIC_SKY"]),
            (crate::ground::GROUND, &["NATURAL_LIGHT", "GROUND_WET", "GROUND_WEATHER", "GROUND_SNOW", "POOLS", "REALISTIC_SKY"]),
            (WATER, &["NATURAL_LIGHT", "VOLUMETRIC", "SSR", "REALISTIC_SKY"]),
            (WATER_REAL, &[]),
            (WATER_REAL, &["NATURAL_LIGHT", "VOLUMETRIC", "SSR", "REALISTIC_SKY"]),
            (WATER_REAL, &["NATURAL_LIGHT", "MIRROR_DEPTH_MS"]),
            (WATER_REAL, &["NATURAL_LIGHT", "VOLUMETRIC", "RT_REFLECTIONS", "RT_SHADOWS", "REALISTIC_SKY"]),
            (WATER_ICE, &["REALISTIC_SKY"]),
            (WATERFALLS, &["VOLUMETRIC", "REALISTIC_SKY"]),
            (LINE, &[]),
            (SHADOW, &[]),
            (SHADOW, &["VEG_SHADOW"]),
            (SHADOW_RESTORE, &[]),
            (GLOW, &[]),
            (GLOW, &["LINEAR_OUT"]),
            (LENS, &[]),
            (FXAA, &[]),
            (SMAA, &[]),
            (TAA, &[]),
            (TAA, &["TAA_OUT"]),
            (TAA, &["TAAU"]),
            (TAA, &["TAAU", "TAA_OUT"]),
            (TAA, &["TAA_AO"]),
            (TAA, &["TAAU", "TAA_AO"]),
            (TAA, &["TAAU", "TAA_OUT", "TAA_AO"]),
            (BLIT, &[]),
            (GTAO, &[]),
            (GTAO, &["DEPTH_MS"]),
            // Ray-traced ambient occlusion (rt.rs), its rays in the pass's group 1.
            (GTAO, &["RTAO", "RT_IN_POST"]),
            (GTAO, &["DEPTH_MS", "RTAO", "RT_IN_POST"]),
            (RCAS, &[]),
            (MOTION, &[]),
            (MOTION, &["DEPTH_MS"]),
            (GI_V2, &[]),
            (GI_V2, &["DEPTH_MS"]),
            (GI_V2, &["GI_TRACE", "RT_IN_POST"]),
            (GI_V2, &["DEPTH_MS", "GI_TRACE", "RT_IN_POST"]),
            (SSR_CAPTURE, &[]),
            (SSR_CAPTURE, &["DEPTH_MS"]),
            (WATER, &["SSR"]),
            (WATER, &["NATURAL_LIGHT", "VOLUMETRIC", "SSR"]),
            (crate::ground::GROUND, &["GROUND_WET", "GROUND_WEATHER", "SSR"]),
            (crate::ground::GROUND, &["GROUND_DETAIL", "GROUND_WET", "GROUND_SNOW", "GROUND_WEATHER", "NATURAL_LIGHT", "VOLUMETRIC", "SSR"]),
            (WATER_GAME, &[]),
            (WATER_GAME, &["NATURAL_LIGHT"]),
            (WATER, &[]),
            (WATER, &["NATURAL_LIGHT"]),
            (WATER_ICE, &[]),
            (WATER_ICE, &["NATURAL_LIGHT"]),
            (WATER, &["NATURAL_LIGHT", "VOLUMETRIC"]),
            (WATER_ICE, &["VOLUMETRIC"]),
            (WATER_GAME, &["VOLUMETRIC"]),
            (WATER_LAND, &[]),
            (EVO_GRASS, &[]),
            (EVO_GRASS, &["GRASS_LIT", "NATURAL_LIGHT", "VOLUMETRIC"]),
            (EVO_LIFE, &[]),
            (EVO_LIFE, &["NATURAL_LIGHT", "VOLUMETRIC"]),
            (KEYFRAMED, &[]),
            (RT_TEXELS, &[]),
            (RT_BEAMS, &[]),
            // The ray-traced sun's rays in a pass of their own (sun_pass.rs): the pass, what is drawn before it, and the
            // solid world that reads it.
            (SUN_PASS, &["RT_SHADOWS"]),
            (WORLD, &["SUN_PRE"]),
            (WORLD, &["WORLD_COPIES", "CLEAN_EDGES", "POOLS", "SUN_PRE"]),
            (WORLD, &["WORLD_COPIES", "POOLS", "SUN_PRE", "SUN_PRE_ALL"]),
            (WORLD, &["VEG_FADE", "CLEAN_EDGES", "SUN_PRE"]),
            (crate::ground::GROUND, &["SUN_PRE"]),
            (crate::ground::GROUND, &["POOLS", "GROUND_SNOW", "GROUND_WEATHER", "SUN_PRE"]),
            (crate::ground::GROUND, &["POOLS", "GROUND_WEATHER", "BOXES", "SUN_PRE"]),
            (WORLD, &["WORLD_COPIES", "NATURAL_LIGHT", "CLEAN_EDGES", "POOLS", "VOLUMETRIC", "RT_SHADOWS", "SUN_SEEN"]),
            (WORLD, &["GLOSS", "NATURAL_LIGHT", "RT_SHADOWS", "SUN_SEEN"]),
            (WORLD, &["PBR", "NATURAL_LIGHT", "POOLS", "RT_LAMP_SHADOWS", "RT_REFLECTIONS", "RT_SHADOWS", "SUN_SEEN"]),
            (WORLD, &["VEG_FADE", "NATURAL_LIGHT", "RT_SHADOWS", "SUN_SEEN"]),
            (crate::ground::GROUND, &["NATURAL_LIGHT", "GROUND_PBR", "POOLS", "RT_SHADOWS", "SUN_SEEN"]),
            (OCCLUSION, &[]),
            (TIRE_DEBRIS, &[]),
            (TIRE_DEBRIS, &["NATURAL_LIGHT", "VOLUMETRIC"]),
            (WATER_HALF, &[]),
            (WATER_RIPPLES, &[]),
            (crate::ground::GROUND, &["WATER_BED"]),
            (crate::ground::GROUND, &["WATER_BED", "NATURAL_LIGHT", "GROUND_WET", "GROUND_WEATHER"]),
            (UNDERWATER, &[]),
            (WATER_SPRITES, &[]),
            (TRUCK_REFLECTION, &[]),
            (WATERFALLS, &[]),
            (WATERFALLS, &["VOLUMETRIC", "NATURAL_LIGHT"]),
            (FOG_VOLUMES, &[]),
            (WATERFALL_SPRAY, &[]),
            (FOG_VOLUMES, &["VOLUMETRIC"]),
            (WORLD, &["VEG_FADE"]),
            (WORLD, &["VEG_FADE", "VOLUMETRIC", "NATURAL_LIGHT", "POOLS"]),
            (TRUCK_REFLECTION, &["NATURAL_LIGHT"]),
            (WATER_SPRITES, &["VOLUMETRIC"]),
            (PARTICLES, &[]),
            (PARTICLES, &["DEPTH_MS"]),
            (PARTICLES, &["LINEAR_OUT", "SOFT", "NATURAL_LIGHT"]),
            (PARTICLES, &["LINEAR_OUT", "SOFT", "DEPTH_MS"]),
            (PARTICLES, &["LINEAR_OUT", "SOFT", "NATURAL_LIGHT", "RT_SHADOWS"]),
            (TRACKS, &[]),
            (TRACKS, &["NATURAL_LIGHT"]),
            (TRACKS, &["NATURAL_LIGHT", "TRACK_POOLS"]),
            // The ploughed snow by the ground's snow line, lit by the lights on the ground, through the fog's volume.
            (TRACKS, &["NATURAL_LIGHT", "TRACK_SNOW_LINE"]),
            (TRACKS, &["NATURAL_LIGHT", "TRACK_POOLS", "TRACK_SNOW_LINE", "POOLS", "VOLUMETRIC"]),
            (TRACKS, &["TRACK_SNOW_LINE", "VOLUMETRIC", "RT_SHADOWS"]),
            // With PBR material layers: the soft ground's map, and ploughed snow lit as the ground's PBR path lights it,
            // under either sky, by the lamps with their shadows by rays.
            (TRACKS, &["NATURAL_LIGHT", "TRACK_PBR"]),
            (TRACKS, &["TRACK_PBR"]),
            (TRACKS, &["NATURAL_LIGHT", "TRACK_POOLS", "TRACK_SNOW_LINE", "TRACK_PBR", "POOLS", "VOLUMETRIC", "REALISTIC_SKY"]),
            (TRACKS, &["NATURAL_LIGHT", "TRACK_SNOW_LINE", "TRACK_PBR", "POOLS", "RT_SHADOWS", "RT_LAMP_SHADOWS"]),
            // The ground's PBR path without the weather (its wetness from the view alone), with the ruts' map.
            (crate::ground::GROUND, &["GROUND_PBR"]),
            (CLASSIC_EFFECTS, &["NATURAL_LIGHT"]),
            (CLASSIC_EFFECTS, &["LINEAR_OUT", "NATURAL_LIGHT"]),
            (CLASSIC_EFFECTS, &["LINEAR_OUT", "NATURAL_LIGHT", "RT_SHADOWS"]),
            (WORLD, &["VOLUMETRIC"]),
            (WORLD, &["WORLD_COPIES", "VOLUMETRIC", "NATURAL_LIGHT"]),
            (WORLD, &["BACKDROP", "VOLUMETRIC"]),
            (WORLD, &["WORLD_COPIES", "VOLUMETRIC", "FADE_SOLID"]),
            (WORLD, &["VOLUMETRIC", "FADE_SOLID"]),
            (LINE, &["VOLUMETRIC"]),
            (SKY, &["VOLUMETRIC"]),
            (GLOW, &["VOLUMETRIC"]),
            (GLOW, &["LINEAR_OUT", "VOLUMETRIC"]),
            (crate::atmosphere::FOG_STATE, &[]),
            (crate::precipitation::PRECIPITATION, &[]),
            (crate::precipitation::PRECIPITATION, &["ENCODED"]),
            (crate::sun_flare::FLARE, &[]),
            // The ground (ground.rs): Off, each switch, all of them, the boxes', with the light and the fog's volume.
            (crate::ground::GROUND, &[]),
            (crate::ground::GROUND, &["BOXES"]),
            (crate::ground::GROUND, &["GROUND_DETAIL"]),
            (crate::ground::GROUND, &["GROUND_WET", "GROUND_WEATHER"]),
            (crate::ground::GROUND, &["GROUND_SNOW", "GROUND_WEATHER"]),
            (crate::ground::GROUND, &["GROUND_DETAIL", "GROUND_WET", "GROUND_SNOW", "GROUND_WEATHER", "NATURAL_LIGHT", "VOLUMETRIC"]),
            (crate::ground::GROUND, &["GROUND_DETAIL", "GROUND_WET", "GROUND_SNOW", "GROUND_WEATHER", "BOXES", "NATURAL_LIGHT"]),
            (crate::ground::GROUND, &["GROUND_SNOW", "GROUND_WEATHER", "BOXES"]),
            (crate::ground::CONTACT, &[]),
            (crate::ground::CONTACT, &["VOLUMETRIC"]),
            // Hardware ray tracing (rt.rs): the sun's shadow by rays everywhere the cascades are read.
            (WORLD, &["WORLD_COPIES", "RT_SHADOWS"]),
            (WORLD, &["WORLD_COPIES", "NATURAL_LIGHT", "GLOSS", "POOLS", "VOLUMETRIC", "RT_SHADOWS"]),
            (WORLD, &["CP3", "GLOSS", "POOLS", "RT_SHADOWS"]),
            (WORLD, &["BACKDROP", "RT_SHADOWS"]),
            (crate::ground::GROUND, &["GROUND_DETAIL", "GROUND_WET", "GROUND_SNOW", "GROUND_WEATHER", "NATURAL_LIGHT", "VOLUMETRIC", "RT_SHADOWS"]),
            (WATER, &["NATURAL_LIGHT", "RT_SHADOWS"]),
            (EVO_GRASS, &["GRASS_LIT", "NATURAL_LIGHT", "RT_SHADOWS"]),
            (EVO_LIFE, &["NATURAL_LIGHT", "RT_SHADOWS"]),
            (EXTENSIONS, &["NATURAL_LIGHT", "RT_SHADOWS"]),
            // The reflections (water, puddles, glossy paint, CP3) and the lamps' shadows by rays.
            (WATER, &["NATURAL_LIGHT", "VOLUMETRIC", "RT_SHADOWS", "RT_REFLECTIONS"]),
            (WATER, &["RT_REFLECTIONS"]),
            (crate::ground::GROUND, &["GROUND_WET", "GROUND_WEATHER", "RT_REFLECTIONS"]),
            (crate::ground::GROUND, &["GROUND_DETAIL", "GROUND_WET", "GROUND_SNOW", "GROUND_WEATHER", "NATURAL_LIGHT", "VOLUMETRIC", "POOLS", "RT_SHADOWS", "RT_REFLECTIONS", "RT_LAMP_SHADOWS"]),
            (WORLD, &["WORLD_COPIES", "NATURAL_LIGHT", "POOLS", "RT_LAMP_SHADOWS"]),
            (WORLD, &["NATURAL_LIGHT", "GLOSS", "POOLS", "RT_SHADOWS", "RT_REFLECTIONS", "RT_LAMP_SHADOWS"]),
            (WORLD, &["NATURAL_LIGHT", "GLOSS", "CP3", "POOLS", "RT_SHADOWS", "RT_AO", "RT_REFLECTIONS", "RT_LAMP_SHADOWS"]),
            (GLOW, &["LINEAR_OUT", "VOLUMETRIC", "RT_LAMP_SHADOWS"]),
            (GLOW, &["RT_LAMP_SHADOWS"]),
            // Half-resolution temporal 1-bounce global illumination (rtgi.wgsl).
            (RTGI, &[]),
            (RTGI, &["DEPTH_MS"]),
            (RTGI, &["RTGI", "RT_IN_POST"]),
            (RTGI, &["DEPTH_MS", "RTGI", "RT_IN_POST"]),
            (GLOW, &["LINEAR_OUT", "VOLUMETRIC", "RT_LAMP_SHADOWS", "RT_BEAM_MAPPED"]),
            (GLOW, &["LINEAR_OUT", "VOLUMETRIC", "RT_LAMP_SHADOWS", "RT_BEAM_MAPPED", "SHAFT_DEPTH_MS"]),
            (GLOW, &["LINEAR_OUT", "RT_LAMP_SHADOWS", "SHAFT_DEPTH_MS"]),
        ] {
            let shader_defs: HashMap<String, ShaderDefValue> = defs.iter().map(|d| (d.to_string(), ShaderDefValue::Bool(true))).collect();
            s.composer
                .make_naga_module(NagaModuleDescriptor { source: file.1, file_path: file.0, shader_type: ShaderType::Wgsl, shader_defs, ..Default::default() })
                .unwrap_or_else(|e| panic!("{} {defs:?}: {}", file.0, e.emit_to_string(&s.composer)));
        }
    }

    /// The ray-traced variants read the scene the rays see (rt.wgsl) and the others do not, so a card without ray
    /// queries never meets them.
    #[test]
    fn only_the_ray_traced_variants_take_ray_queries() {
        use wgpu::naga::TypeInner;
        let mut s = Shaders::new().unwrap();
        for (file, defs, rays) in [
            (WORLD, &["WORLD_COPIES", "NATURAL_LIGHT"][..], false),
            (WORLD, &["WORLD_COPIES", "RT_SHADOWS"], true),
            (WORLD, &["POOLS", "RT_LAMP_SHADOWS"], true),
            (WATER, &["RT_REFLECTIONS"], true),
            (WATER, &["SSR"], false),
            (GLOW, &["LINEAR_OUT"], false),
            (GLOW, &["RT_LAMP_SHADOWS"], true),
            (GTAO, &[], false),
            (GTAO, &["RTAO", "RT_IN_POST"], true),
            (RTGI, &[], false),
            (GI_V2, &[], false),
            (GI_V2, &["GI_TRACE", "RT_IN_POST"], true),
            (RTGI, &["RTGI", "RT_IN_POST"], true),
        ] {
            let shader_defs: HashMap<String, ShaderDefValue> = defs.iter().map(|d| (d.to_string(), ShaderDefValue::Bool(true))).collect();
            let module = s
                .composer
                .make_naga_module(NagaModuleDescriptor { source: file.1, file_path: file.0, shader_type: ShaderType::Wgsl, shader_defs, ..Default::default() })
                .unwrap();
            let has = module.global_variables.iter().any(|(_, g)| matches!(module.types[g.ty].inner, TypeInner::AccelerationStructure { .. }));
            assert_eq!(has, rays, "{} {defs:?}", file.0);
            if (file.0 == GTAO.0 || file.0 == RTGI.0 || file.0 == GI_V2.0) && rays {
                let group = module.global_variables.iter().find(|(_, g)| matches!(module.types[g.ty].inner, TypeInner::AccelerationStructure { .. })).and_then(|(_, g)| g.binding.clone()).map(|b| b.group);
                assert_eq!(group, Some(1), "the post pass's rays are its group 1");
            }
        }
    }

    /// Without PBR material layers the ruts' shader is as it was: nothing bound past the puddle map, no soft ground's map
    /// drawn, the same stages; with them the sky and the soft ground's map's drawing besides.
    #[test]
    fn the_ruts_take_pbr_only_with_its_switch() {
        let mut s = Shaders::new().unwrap();
        let mut module = |defs: &[&str]| {
            let shader_defs: HashMap<String, ShaderDefValue> = defs.iter().map(|d| (d.to_string(), ShaderDefValue::Bool(true))).collect();
            s.composer.make_naga_module(NagaModuleDescriptor { source: TRACKS.1, file_path: TRACKS.0, shader_type: ShaderType::Wgsl, shader_defs, ..Default::default() }).unwrap()
        };
        let stages = ["vs_main", "fs_main", "vs_plough", "fs_plough", "vs_patch", "fs_patch", "vs_patch_plough", "fs_patch_plough"];
        for defs in [&["NATURAL_LIGHT", "TRACK_POOLS", "TRACK_SNOW_LINE", "POOLS", "VOLUMETRIC", "REALISTIC_SKY"][..], &[]] {
            let m = module(defs);
            let most = m.global_variables.iter().filter_map(|(_, g)| g.binding.as_ref().filter(|b| b.group == 1).map(|b| b.binding)).max();
            assert!(most <= Some(8), "{defs:?}: {most:?}");
            assert_eq!(m.entry_points.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), stages, "{defs:?}");
            // The ribbons' fragment stage takes what it always took.
            let fs = m.entry_points.iter().find(|e| e.name == "fs_main").unwrap();
            let wgpu::naga::TypeInner::Struct { members, .. } = &m.types[fs.function.arguments[0].ty].inner else { panic!("RutOut") };
            assert_eq!(members.len(), 8, "{defs:?}");
        }
        let m = module(&["NATURAL_LIGHT", "TRACK_POOLS", "TRACK_PBR", "POOLS"]);
        assert!(m.entry_points.iter().any(|e| e.name == "vs_soft") && m.entry_points.iter().any(|e| e.name == "fs_soft"));
        let bound: Vec<u32> = m.global_variables.iter().filter_map(|(_, g)| g.binding.as_ref().filter(|b| b.group == 1).map(|b| b.binding)).collect();
        assert!(bound.contains(&9) && bound.contains(&10));
    }

    /// The lit world turns a smooth normal by the side of the face drawn (three.js `faceDirection`, gl_FrontFacing),
    /// so its fragment stage reads which side it draws. Turned by the eye instead, the faces along a crest seen edge on
    /// were lit from below: a dark line on every hilltop.
    #[test]
    fn the_world_reads_which_side_of_a_face_it_draws() {
        use wgpu::naga::{Binding, BuiltIn, ShaderStage};
        let mut s = Shaders::new().unwrap();
        for defs in [&["WORLD_COPIES"][..], &[]] {
            let shader_defs: HashMap<String, ShaderDefValue> = defs.iter().map(|d| (d.to_string(), ShaderDefValue::Bool(true))).collect();
            let module = s
                .composer
                .make_naga_module(NagaModuleDescriptor { source: WORLD.1, file_path: WORLD.0, shader_type: ShaderType::Wgsl, shader_defs, ..Default::default() })
                .unwrap();
            let fs = module.entry_points.iter().find(|e| e.stage == ShaderStage::Fragment).expect("a fragment stage");
            assert!(fs.function.arguments.iter().any(|a| a.binding == Some(Binding::BuiltIn(BuiltIn::FrontFacing))), "{defs:?}");
        }
    }
}

#[cfg(test)]
mod metal_rays {
    use super::*;

    /// naga's Metal output starts every ray query in a scope of its own that declares its own `RayDesc desc` (and
    /// `ray`, `params` and others) from the shader's: a shader's ray named the same is read as itself, uninitialised,
    /// and on a Mac every ray went nowhere (no ray-traced shadow, reflection or occlusion). Every ray-traced variant's
    /// Metal source is checked for a local that copies itself.
    #[test]
    fn no_ray_reads_itself_on_metal() {
        use wgpu::naga;
        let mut s = Shaders::new().unwrap();
        let variants: [((&str, &str), &[&str]); 7] = [
            (WORLD, &["WORLD_COPIES", "RT_SHADOWS", "RT_REFLECTIONS", "RT_LAMP_SHADOWS", "POOLS"]),
            (crate::ground::GROUND, &["RT_SHADOWS"]),
            (WATER, &["RT_REFLECTIONS", "RT_SHADOWS"]),
            (GLOW, &["RT_LAMP_SHADOWS"]),
            (GTAO, &["RTAO", "RT_IN_POST"]),
            (RTGI, &["RTGI", "RT_IN_POST"]),
            (TRACKS, &["RT_SHADOWS"]),
        ];
        for (file, defs) in variants {
            let shader_defs: HashMap<String, ShaderDefValue> = defs.iter().map(|d| (d.to_string(), ShaderDefValue::Bool(true))).collect();
            let module = s.composer.make_naga_module(NagaModuleDescriptor { source: file.1, file_path: file.0, shader_type: ShaderType::Wgsl, shader_defs, ..Default::default() }).unwrap();
            let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), crate::rt::shader_capabilities()).validate(&module).unwrap();
            let options = naga::back::msl::Options { lang_version: (3, 1), fake_missing_bindings: true, ..Default::default() };
            let (msl, _) = naga::back::msl::write_string(&module, &info, &options, &naga::back::msl::PipelineOptions::default()).unwrap();
            assert!(msl.contains("intersection_query"), "{} {defs:?}: no ray query", file.0);
            for line in msl.lines() {
                let t = line.trim();
                let Some((left, right)) = t.strip_suffix(';').and_then(|t| t.split_once(" = ")) else { continue };
                let name = left.rsplit(' ').next().unwrap_or("");
                assert!(!name.is_empty() && right.trim() != name, "{} {defs:?}: `{t}` reads itself", file.0);
            }
        }
    }
}
