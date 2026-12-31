// What the port's water and its ice share ("Reflective water"): OpenMTM2 src/render/water-surface.js `PRELUDE`,
// `SETUP` and `FINISH`, and src/render/water-common.js (`skyAlongGlsl`, `RAIN_RINGS_GLSL`): the frame's numbers, the
// textures, the sky a ray off the water meets, the rain's rings, the hashes, and the fog. The puddles of "Rain puddles"
// may import `rain_rings` and `sky_along` from here as OpenMTM2's ground surface does.
#define_import_path omc::water_common
#import omc::view::{view, view_depth}
#ifdef REALISTIC_SKY
#import omc::view::sky_round_uv
#else
#import omc::view::sky_turns
#endif
#ifdef VOLUMETRIC
// Volumetric weather: the fog as a volume (fog.wgsl, render/atmosphere.js `mtmFogApply`), and its veil over the sky.
#import omc::fog::{fog_volume, fog_sky, fog_dissolve}
#endif

struct Surface {
    // x: the clock (wraps at 4096 s, held in Snow), y: the weather's light, z: how much of the ice snow covers, w: Rain.
    time: vec4<f32>,
    // x: the sky is shown, y: how far the dark weathers darken its horizon, z: the sun's share of the daylight, w: the
    // fog's veil over the sky (none with the linear fog).
    sky: vec4<f32>,
    // The way to the sun (scene), w unused; the sun's colour as the water's glint and the ice take it.
    sun: vec4<f32>,
    sun_color: vec4<f32>,
    // The light that falls on the water from the sky and the sun together; the water's own colour (WATER_SCATTER).
    daylight: vec4<f32>,
    scatter: vec4<f32>,
    // The sky's cap colour and the horizon's (linear).
    sky_cap: vec4<f32>,
    horizon: vec4<f32>,
    // The ground map: its reference height (feet), 1 / the world's width, whether there is one.
    ground_at: vec4<f32>,
    // The ripples' field (water-ripples.js): its corner on the map (feet), 1 / its width (feet), whether it runs.
    ripple_at: vec4<f32>,
    // Each of the four sizes the wave field is laid at: its way on the map, 1 / its size (feet).
    wave_ways: array<vec4<f32>, 4>,
    // How far through its loop each size is; how strongly each is laid; x: the roughness below them.
    wave_loop: vec4<f32>,
    wave_gain: vec4<f32>,
    wave_rough: vec4<f32>,
    // Where the gusts' pattern lies (feet) and 1 / their size; the sun's light for its glint.
    gust_at: vec4<f32>,
    sun_glint: vec4<f32>,
    // The silt the trucks stir up: the level's ground's colour.
    silt_tone: vec4<f32>,
    // x: the land in the water is worked out this frame.
    land: vec4<f32>,
    // The track's plane: its corner (scene x, z) and side (three worlds about the camera's); w: its level now.
    plane: vec4<f32>,
    // Community Patch 4's Normal-Water (`uWaterDetailAt`): on, the strength, the detail's clock (s), the mask's world (ft).
    detail: vec4<f32>,
    // "Realistic water" (OMC's own, water_real.wgsl): the mirrored camera's projection times its view and the way back,
    // and x 1 where its picture is drawn this frame, y its smallest picture's level, z and w its size in texels.
    mirror: mat4x4<f32>,
    mirror_back: mat4x4<f32>,
    mirror_at: vec4<f32>,
};

@group(1) @binding(0) var<uniform> surface: Surface;
@group(1) @binding(1) var sky_art: texture_2d_array<f32>;
@group(1) @binding(2) var sky_sampler: sampler;
@group(1) @binding(3) var cloud: texture_2d<f32>;
@group(1) @binding(4) var noise_sampler: sampler;
@group(1) @binding(5) var wave_field: texture_3d<f32>;
@group(1) @binding(6) var ground: texture_2d<f32>;
@group(1) @binding(7) var ripples: texture_2d<f32>;
@group(1) @binding(8) var land_map: texture_2d<f32>;
@group(1) @binding(9) var land_sampler: sampler;
@group(1) @binding(10) var clamp_sampler: sampler;
// Normal-Water's detail normal (the track's _WDTL or the generated map) and its mask over the world (red).
@group(1) @binding(11) var water_detail: texture_2d<f32>;
@group(1) @binding(12) var water_mask: texture_2d<f32>;
@group(1) @binding(13) var detail_sampler: sampler;
// "Realistic water": the world mirrored in the water's plane and its smaller pictures (renderer.rs "water mirror").
@group(1) @binding(16) var mirror_pic: texture_2d<f32>;
@group(1) @binding(17) var mirror_sampler: sampler;

struct WaterOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    // A lake's shore: 0 at the lake's tiles to 1 at its reach; 0 on every other plane.
    @location(1) dry: f32,
    // 1 where this plane mirrors the land (a lake the engine gives its own pass mirrors the sky alone).
    @location(2) @interpolate(flat) land_on: f32,
};

fn water_out(world: vec3<f32>, dry: f32, land_on: f32) -> WaterOut {
    var o: WaterOut;
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    o.world = world;
    o.dry = dry;
    o.land_on = land_on;
    return o;
}

// The track's water: three worlds about the camera's, at its level now (a strip whose first face looks up).
fn plane_vertex(i: u32) -> WaterOut {
    let corner = vec2<f32>(f32((i >> 1u) & 1u), f32(i & 1u));
    let p = surface.plane.xy + corner * surface.plane.z;
    return water_out(vec3<f32>(p.x, surface.plane.w, p.y), 0.0, 1.0);
}

// A lake's sheet or shore in copy `ii` of the world where that copy is drawn; `info.x` its dry share, `info.y` whether
// it mirrors the land.
fn lake_vertex(position: vec3<f32>, info: vec2<f32>, ii: u32) -> WaterOut {
    let copy = view.copies[ii];
    var o = water_out(position + vec3<f32>(copy.x, 0.0, copy.y), info.x, info.y);
    if copy.w == 0.0 {
        o.clip = vec4<f32>(0.0, 0.0, -1.0, 1.0);
    }
    return o;
}

fn hash1(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}
fn hash2(p: vec2<f32>) -> vec2<f32> {
    return fract(sin(vec2<f32>(dot(p, vec2<f32>(127.1, 311.7)), dot(p, vec2<f32>(269.5, 183.3)))) * 43758.5453);
}

// The cloud noise (render/noise-textures.js `cloudNoise`) at `p`, mipmapped by the derivatives of the map point
// (`dx`, `dy`, feet) over `scale` feet a repeat: read with explicit derivatives so it may be read in any branch.
fn cloud_at(p: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, scale: f32) -> vec4<f32> {
    return textureSampleGrad(cloud, noise_sampler, p, dx / scale, dy / scale);
}

// The sky a ray leaving the water along `way` meets (water-common.js `skyAlongGlsl`): the dome's own picture read
// `blur` levels down, never its last rows, veiled toward the horizon as the sky itself is.
fn sky_along(way: vec3<f32>, blur: f32) -> vec3<f32> {
    if surface.sky.x < 0.5 {
        return surface.horizon.rgb;
    }
#ifdef REALISTIC_SKY
    // The realistic sky's round picture in the art's place (real_sky.rs), whole to straight up.
    var shown = textureSampleLevel(sky_art, sky_sampler, sky_round_uv(way, blur), 0, blur).rgb;
#else
    let elevation = max(asin(clamp(way.y, 0.0, 1.0)), 0.07);
    let around = atan2(way.x, -way.z) / 6.2831853;
    // Four turns of the picture around the horizon (`sky_turns`); its rows from the bottom at the horizon to the top at 67.5 degrees.
    let uv = vec2<f32>(around * sky_turns(textureDimensions(sky_art)), (254.0 - 252.0 * clamp(elevation / 1.1780972, 0.0, 1.0)) / 256.0);
    var shown = mix(textureSampleLevel(sky_art, sky_sampler, uv, 0, blur).rgb, surface.sky_cap.rgb, smoothstep(1.0, 1.178, elevation));
#endif
    shown = mix(shown, surface.horizon.rgb, surface.sky.y * (1.0 - smoothstep(0.0, 0.22, way.y)));
#ifdef VOLUMETRIC
    // The fog's veil, as the sky itself has it (`mtmFogSkyHidden`): the volume's own veil of the dome along that way.
    return fog_sky(shown, view.eye.xyz + way * 1000.0);
#else
    return mix(shown, surface.horizon.rgb, 1.0 - exp(-min(surface.sky.w / max(way.y, 1e-3), 60.0)));
#endif
}

fn rain_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

// The slope the rain's rings give the water at `p` (feet) (water-common.js `mtmRainRings`): drops in two grids of
// cells, one at a time in each cell, each sending a ring out that spreads and fades.
fn rain_rings(p: vec2<f32>, seconds: f32) -> vec2<f32> {
    var slope = vec2<f32>(0.0);
    for (var layer = 0; layer < 2; layer++) {
        let q = p / (2.4 + f32(layer) * 1.9) + f32(layer) * 13.7;
        let cell = floor(q);
        let seed = rain_hash(cell);
        let age = fract(seconds * (0.8 + seed * 0.7) + seed * 9.0);
        let off = fract(q) - (0.3 + 0.4 * vec2<f32>(rain_hash(cell + 7.3), rain_hash(cell + 19.1)));
        let r = length(off);
        let front = age * 0.42;
        let band = exp(-pow((r - front) / 0.035, 2.0)) * (1.0 - age);
        slope += (off / max(r, 1e-3)) * (sin((r - front) * 60.0) * band);
    }
    return slope;
}

// How deep the water is at `world` (the ground map, else everywhere deep), and how much of a foot-thick look it hides.
fn depth_at(world: vec3<f32>) -> f32 {
    if surface.ground_at.z > 0.5 {
        let at = vec2<f32>(world.x, -world.z);
        return world.y - (textureSampleLevel(ground, clamp_sampler, at * surface.ground_at.y, 0.0).r + surface.ground_at.x);
    }
    return 8.0;
}

// The end of each one (`FINISH`): the shore's fade, the curve's done by the caller, and the scene's fog as the water
// mixes it (a smoothstep over the linear fog's range).
fn shore_fade(dry: f32, cloud_g: f32) -> f32 {
    if dry > 0.0 {
        return 1.0 - smoothstep(0.3, 0.9, dry + (cloud_g - 0.5) * 0.5);
    }
    return 1.0;
}

// How much of the water at `world` stays (`FINISH`: `1 - mtmFogDissolve`): with a track's backdrop drawn through the
// volume the world dissolves into it at the far fade, as the game's ground stops in front of it.
fn water_kept(world: vec3<f32>) -> f32 {
#ifdef VOLUMETRIC
    return 1.0 - fog_dissolve(world);
#else
    return 1.0;
#endif
}

// The scene's fog as the water takes it (`FINISH`): the volume with Volumetric weather, else a smoothstep over the
// linear fog's range; `frag` the fragment's position.
fn water_fog(color: vec3<f32>, world: vec3<f32>, frag: vec2<f32>) -> vec3<f32> {
    let d = view_depth(world);
#ifdef VOLUMETRIC
    return fog_volume(color, world, d, frag);
#else
    return mix(color, view.fog_color.rgb, smoothstep(view.fog.x, view.fog.y, d) * view.fog.z);
#endif
}
