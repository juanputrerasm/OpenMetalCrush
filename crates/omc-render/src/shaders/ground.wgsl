// The ground and the ground boxes (render/track-scene.js `createTerrain`, `createGroundBoxes`), drawn by ground.rs in
// each copy of the world, the copy being the instance (view.copies). It is world.wgsl's lit or unlit surface, with:
//  - the tiles read from a stack of their own, each filtered down for the distance by itself (render/ground-detail.js
//    `createGroundTiles`, `stackLayers`), at every preset: an atlas cannot be shrunk without its tiles' neighbours
//    running in;
//  - GROUND_DETAIL, "Ground detail" (render/ground-detail.js `createGroundDetail`): the grain, the cliffs and the
//    patches;
//  - GROUND_WET, "Rain puddles", and GROUND_SNOW, "Snow cover" (render/ground-surface.js): the ground in the weather;
//  - BOXES: the ground boxes, whose walls are buildings' fronts, which hold no puddle and are their own cover;
//  - GROUND_PBR, PBR material layers (an OpenMetalCrush desktop addition with no OpenMTM2 counterpart,
//    docs/PBR_MATERIALS.md): each slot's physical values, the terrain maps a pack gives its texture, and the ground the
//    tires pressed down in soft ground (the soft ground's map, "Ruts in soft ground").
// Without the three switches this is the Off preset's ground.
#import omc::view::{view, fog_mix, view_depth, sun_shadow}
#ifdef REALISTIC_SKY
#import omc::view::sky_round_uv
#endif
#import omc::light::{lambert, tone}
#ifdef VOLUMETRIC
#import omc::fog::{fog_volume, fog_dissolve}
#endif
#ifdef POOLS
// The lights on the ground (light.wgsl): the headlights' pools, the start gantry's light.
#import omc::light::pools_light
#endif
#ifdef WATER_BED
// "Reflective water": the ground under the water as its bed (water_bed.wgsl, group 2).
#import omc::water_bed::bed_dress
#endif
#ifdef GROUND_RIPPLES
// The waves the trucks stir in the puddles (water_ripples.rs through water_bed.wgsl, group 2: ground-surface.js
// `GFX_RIPPLES`).
#import omc::water_bed::{ripples_at, ripple_slope}
var<private> puddle_ripple_slope: vec2<f32>;
#endif
#ifdef SSR
#import omc::ssr::ssr_trace
#endif
#ifdef RT_REFLECTIONS
// Hardware ray tracing's reflections in the puddles (rt_shade.wgsl, docs/RAY_TRACING.md), an OpenMetalCrush desktop
// addition.
#import omc::rt_shade::rt_seen
#endif
#ifdef GROUND_PBR
// Physically based terrain material layers (pbr.wgsl, docs/PBR_MATERIALS.md).
#import omc::pbr::{PbrSurface, pbr_wet_surface, pbr_sun_light, pbr_indirect_light}
#ifdef POOLS
#import omc::pbr::pbr_pools_light
#endif
#endif

struct Ground {
    // The atlas's width and height in texels, a slot's pitch, the padding round a tile (`atlasUniforms` `layout`).
    atlas: vec4<f32>,
    // A tile's side in texels, slots a row; z 1 where the tiles are read from the stack (0: the atlas itself); w 1 in
    // the classic look, which keeps its square texels close up (`magFilter` Nearest).
    tile: vec4<f32>,
    // "Ground detail": the way to the sun (scene), and how strongly the grain's slopes are lit by it (`uDetSun`).
    det_sun: vec4<f32>,
    // The weather on the ground (`uGfx`): wet 0 to 1, puddles filled 0 to 1, snow down 0 to 1, seconds.
    gfx: vec4<f32>,
    // The way to the sun, and how much of the light is the sun's own (`uGfxSun`).
    gfx_sun: vec4<f32>,
    // x the weather's brightness (`uGfxLight`), y the sky is shown (`uGfxSkyOn`), z how dark the weather makes its
    // horizon (`uGfxDark`), w the fog's veil over the sky (`uGfxSkyVeil`).
    gfx_sky: vec4<f32>,
    // x it rains (`uGfxRain`); y the ground's mesh carries the snow's depth (`GFX_SNOW_VOLUME`), or on the boxes their
    // snow's share (`GFX_SNOW_SHARE`); z 1 where there is a puddle map (`GFX_POOLS`); w 1 where there is a shelter map
    // (`GFX_SHELTER`).
    gfx_has: vec4<f32>,
    // The sky's colour over its top and at its horizon (`uGfxSkyCap`, `uGfxHorizon`), the silt's (`uGfxMud`), linear.
    sky_cap: vec4<f32>,
    horizon: vec4<f32>,
    mud: vec4<f32>,
    // Each stack's tile side in texels (`buildTileStacks`).
    stack_sides: vec4<f32>,
    // The grain's share map (ground.rs `share_map`): its corner (x, z), 1 over its width and depth in feet; z 0: none.
    share_map: vec4<f32>,
#ifdef GROUND_PBR
    // OMC only: the soft ground's map (tire_tracks.rs `SoftMap`): its corner (scene x, z), 1 while it is drawn, 1 over
    // its width (feet).
    ruts: vec4<f32>,
#endif
};

@group(1) @binding(0) var tiles: texture_2d_array<f32>;
@group(1) @binding(1) var tile_sampler: sampler;
@group(1) @binding(2) var<uniform> ground: Ground;
// The noises the port's scenery shares (render/noise-textures.js `cloudNoise`, `detailNoise`), repeating.
@group(1) @binding(3) var cloud_noise: texture_2d<f32>;
@group(1) @binding(4) var detail_noise: texture_2d<f32>;
@group(1) @binding(5) var noise_sampler: sampler;
@group(1) @binding(6) var detail_sampler: sampler;
// OMC only: the grain's share over the ground, a texel a 32 ft cell, blended between them (ground.rs `share_map`: red
// the share times green, green 1 where the ground is). Each slot's own share (`uDetShare`) is the alpha of `place`.
@group(1) @binding(7) var shares: texture_2d<f32>;
// Where rain stands (`uGfxPuddles`) and where the ground is under cover (`uGfxShelter`), over the world, repeating.
@group(1) @binding(8) var puddles: texture_2d<f32>;
@group(1) @binding(9) var shelter: texture_2d<f32>;
@group(1) @binding(10) var map_sampler: sampler;
// The sky's dome picture a puddle mirrors (`uGfxSkyMap`), and its sampler.
@group(1) @binding(11) var sky_art: texture_2d_array<f32>;
@group(1) @binding(12) var sky_sampler: sampler;
// The other stacks, one a tile width (`uDetTiles1` to 3), and which stack and layer each slot is in, a texel a slot
// (`uDetPlace`: red the stack, green and blue the layer, low byte first).
@group(1) @binding(13) var tiles1: texture_2d_array<f32>;
@group(1) @binding(14) var tiles2: texture_2d_array<f32>;
@group(1) @binding(15) var tiles3: texture_2d_array<f32>;
@group(1) @binding(16) var place: texture_2d<f32>;
#ifdef GROUND_PBR
// OMC only: the terrain maps (ground.rs `upload_terrain_maps`), a pair a map: the normal at layer 2i, the ORM at 2i + 1.
// Row 3 of `place` says which pair a slot reads and how it lies.
@group(1) @binding(17) var terrain_maps: texture_2d_array<f32>;
// OMC only: the soft ground's map (tire_tracks.rs `SoftMap`, omc-rules pbr_ruts.rs `SOFT_MAP`): red how deep a trench
// lies, as the root of its share of `RUT_CUT_FT`; green how high a berm stands, its share of `RUT_BERM_FT`; blue how much
// is a mud rut's trench; alpha how much of the ground's light the ruts leave.
@group(1) @binding(18) var rut_map: texture_2d<f32>;
#endif

const SNOW_DEPTH_SCALE_FT: f32 = 2.0;
#ifdef GROUND_PBR
// The numbers below are omc-rules' (ground.rs checks them): `SOFT_MAP`, `PLOUGH_MAP.edge`, `SOFT_LOOK` (pbr_ruts.rs),
// `RUT.under_water` (particles.rs).
const RUT_CUT_FT: f32 = 0.6;
const RUT_BERM_FT: f32 = 0.25;
const RUT_TEXEL_FT: f32 = 0.25;
const RUT_EDGE: f32 = 0.06;
const RUT_AO_PER_FT: f32 = 0.4;
const RUT_SMOOTHER: f32 = 0.05;
const RUT_PRESSED_DARK: f32 = 0.2;
const RUT_MUD_WET: f32 = 0.6;
const RUT_POOL_RAMP: f32 = 0.06;
const RUT_UNDER_WATER_0: f32 = 0.6;
const RUT_UNDER_WATER_1: f32 = 0.97;
const RUT_UNDER_WATER_FT: f32 = 0.08;

// What the tires' ruts in soft ground left at a point, as much as the soft ground's map has it there: how high the
// ground stands over the ground about it (less than nothing in a trench), feet; its slope along scene x and z; how much
// the ruts darken it; how much of it is a mud rut's trench.
struct Rut {
    height: f32,
    slope: vec2<f32>,
    dark: f32,
    mud: f32,
};
#endif

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // The baked shade in rgb; a the snow's settled depth over SNOW_DEPTH_SCALE_FT (the ground's mesh in a race begun in
    // Snow), or the boxes' share of the open ground's snow, 1 where neither.
    @location(2) color: vec4<f32>,
    @location(3) flags: u32,
    @location(4) normal: vec3<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // The atlas place read at a covered sample (`SLOT_UV`: centroid), for which tile a point reads.
    @location(1) @interpolate(perspective, centroid) slot_uv: vec2<f32>,
    @location(2) color: vec3<f32>,
    @location(3) @interpolate(flat) flags: u32,
    @location(4) depth: f32,
    @location(5) world: vec3<f32>,
    @location(6) normal: vec3<f32>,
    // The snow's depth (feet) or share, as `color.a` says.
    @location(7) snow: f32,
    // Where the point is in its own copy of the world (x, z), for the grain's share map.
    @location(8) local_xz: vec2<f32>,
};

@vertex
fn vs_main(v: VertexIn, @builtin(instance_index) ii: u32) -> VertexOut {
    let copy = view.copies[ii];
    var local = v.position;
    var out: VertexOut;
    out.snow = v.color.a;
#ifdef GROUND_SNOW
#ifndef BOXES
    // The snow's depth lifts the ground, by as much of it as is down (ground-surface.js `VERTEX_LIFT`).
    if ground.gfx_has.y > 0.5 {
        out.snow = v.color.a * SNOW_DEPTH_SCALE_FT;
        local.y += out.snow * ground.gfx.z;
    }
#endif
#endif
    let world = local + vec3<f32>(copy.x, 0.0, copy.y);
    out.clip = view.view_proj * vec4<f32>(world, 1.0);
    out.uv = v.uv;
    out.slot_uv = v.uv;
    out.color = v.color.rgb;
    out.flags = v.flags;
    out.depth = view_depth(world);
    out.world = world;
    out.local_xz = local.xz;
    out.normal = normalize(v.normal + vec3<f32>(0.0, 1e-6, 0.0));
    return out;
}

// A tile at `local` (its own square, 0 to 1) of `slot`, read across the screen by `across` and `down` (ground-detail.js
// `stacksGlsl`): from the stack and layer the slot's place says. The classic look keeps its square texels close up:
// magnified, the read is put on the texel's centre (`magFilter` Nearest; filtered for the distance, as three.js lets a
// nearest magnification take a filtered minification).
fn tile_read(local: vec2<f32>, slot: f32, across: vec2<f32>, down: vec2<f32>) -> vec4<f32> {
    let at_slot = floor(textureLoad(place, vec2<i32>(i32(slot + 0.5), 0), 0) * 255.0 + 0.5);
    let stack = u32(at_slot.r);
    let layer = i32(at_slot.g + at_slot.b * 256.0);
    var at = local;
    if ground.tile.w > 0.5 {
        let side = ground.stack_sides[min(stack, 3u)];
        let a = length(across * side);
        let b = length(down * side);
        // The level the card would take with sixteen samples across a slant.
        if max(min(a, b), max(a, b) / 16.0) <= 1.0 {
            at = (floor(local * side) + 0.5) / side;
        }
    }
    if stack == 3u {
        return textureSampleGrad(tiles3, tile_sampler, at, layer, across, down);
    } else if stack == 2u {
        return textureSampleGrad(tiles2, tile_sampler, at, layer, across, down);
    } else if stack == 1u {
        return textureSampleGrad(tiles1, tile_sampler, at, layer, across, down);
    }
    return textureSampleGrad(tiles, tile_sampler, at, layer, across, down);
}

#ifdef GROUND_DETAIL
// One face of the grain seen `weight` of the whole (ground-detail.js `detFace`): its noise at `at`, lit by the sun along
// `sun`. A face seen under FACE_UNSEEN of the whole gives its mean without being read.
fn det_face(at: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, sun: vec2<f32>, weight: f32) -> vec2<f32> {
    if weight < 0.00391 {
        return vec2<f32>(0.5, 0.0) * weight;
    }
    let noise = textureSampleGrad(detail_noise, detail_sampler, at, dx, dy);
    return vec2<f32>(noise.r, -dot(noise.gb - 0.5, sun)) * weight;
}

// The grain at one scale (`detGrain`): its height (about a half) and how its slopes face the sun (about zero), seen from
// above and from either side by `weight`.
fn det_grain(world: vec3<f32>, wx: vec3<f32>, wy: vec3<f32>, feet: f32, weight: vec3<f32>) -> vec2<f32> {
    let s = ground.det_sun;
    var grain = det_face(world.xz / feet, wx.xz / feet, wy.xz / feet, s.xz, weight.y);
    grain += det_face(world.zy / feet, wx.zy / feet, wy.zy / feet, s.zy, weight.x) + det_face(world.xy / feet, wx.xy / feet, wy.xy / feet, s.xy, weight.z);
    return grain;
}
#endif

#ifdef GROUND_WEATHER
// The cloud noise at game (x, z) `p` over `scale` feet a repeat, mipmapped by the map point's derivatives `dx`, `dy`
// (read with them so it may be read in any branch).
fn cloud_at(p: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, scale: f32) -> vec4<f32> {
    return textureSampleGrad(cloud_noise, noise_sampler, p / scale, dx / scale, dy / scale);
}
// The detail noise the same way (`uGfxRelief`).
fn relief_at(p: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, scale: f32) -> vec4<f32> {
    return textureSampleGrad(detail_noise, detail_sampler, p / scale, dx / scale, dy / scale);
}
#endif

#ifdef GROUND_WET
// The puddle map read through a cubic kernel (`gfxPuddleDepth`, four smoothed reads): between its samples, 8 ft apart,
// a straight blend would give every small puddle the corners of the samples' grid.
fn puddle_depth(uv: vec2<f32>) -> f32 {
    let side = f32(textureDimensions(puddles).x);
    let st = uv * side - 0.5;
    let f = fract(st);
    let cell = floor(st);
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w3 = f * f * f / 6.0;
    let w1 = (3.0 * f * f * f - 6.0 * f * f + 4.0) / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let g0 = w0 + w1;
    let g1 = w2 + w3;
    let a = (cell + w1 / g0 - 0.5) / side;
    let b = (cell + w3 / g1 + 1.5) / side;
    return g0.y * (g0.x * textureSampleLevel(puddles, map_sampler, a, 0.0).r + g1.x * textureSampleLevel(puddles, map_sampler, vec2<f32>(b.x, a.y), 0.0).r)
        + g1.y * (g0.x * textureSampleLevel(puddles, map_sampler, vec2<f32>(a.x, b.y), 0.0).r + g1.x * textureSampleLevel(puddles, map_sampler, b, 0.0).r);
}

// The puddle map at game (x, z) `at` as its bytes have it (`gfxPoolRest`): x the ground's depth under its pool's
// surface, y the waterline there now (lower while the puddles fill, frayed by a little noise).
fn pool_rest(at: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec2<f32> {
    let line = 0.50196 + (1.0 - ground.gfx.y) * 0.19922 + (cloud_at(at, dx, dy, 41.0).b - 0.5) * 0.03 + (cloud_at(at, dx, dy, 9.0).a - 0.5) * 0.02 - 0.012;
    return vec2<f32>(puddle_depth(at / 8192.0), line);
}

// The water standing over `rest`, its face lifted `lift_ft` (`gfxPoolLifted`): x how much of the point a puddle
// covers, y how deep it is (feet), z how soaked the ground is by the puddle at rest.
fn pool_lifted(rest: vec2<f32>, lift_ft: f32) -> vec3<f32> {
    let depth = rest.x + lift_ft * 1.99216;
    return vec3<f32>(smoothstep(rest.y - 0.003, rest.y + 0.01, depth), max(depth - rest.y, 0.0) * 0.50197, smoothstep(rest.y - 0.04980, rest.y, rest.x));
}

// The sky a ray leaving the water along `way` meets (water-common.js `skyAlongGlsl`).
fn sky_along(way: vec3<f32>, blur: f32) -> vec3<f32> {
    if ground.gfx_sky.y < 0.5 {
        return ground.horizon.rgb;
    }
#ifdef REALISTIC_SKY
    // The realistic sky's round picture in the art's place (real_sky.rs), whole to straight up.
    var shown = textureSampleLevel(sky_art, sky_sampler, sky_round_uv(way, blur), 0, blur).rgb;
#else
    // Never the art's very last rows, which are the horizon's own line of haze: a hand above it.
    let elevation = max(asin(clamp(way.y, 0.0, 1.0)), 0.07);
    let around = atan2(way.x, -way.z) / 6.2831853;
    // Four turns of the picture around the horizon; its rows from the bottom at the horizon to the top at 67.5 degrees.
    let uv = vec2<f32>(around * 4.0, (254.0 - 252.0 * clamp(elevation / 1.1780972, 0.0, 1.0)) / 256.0);
    var shown = mix(textureSampleLevel(sky_art, sky_sampler, uv, 0, blur).rgb, ground.sky_cap.rgb, smoothstep(1.0, 1.178, elevation));
#endif
    // Toward the horizon the sky is veiled as the land is: by the fog, or in the dark weathers by their darkness.
    shown = mix(shown, ground.horizon.rgb, ground.gfx_sky.z * (1.0 - smoothstep(0.0, 0.22, way.y)));
    return mix(shown, ground.horizon.rgb, 1.0 - exp(-min(ground.gfx_sky.w / max(way.y, 1e-3), 60.0)));
}

fn rain_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

// The slope the rain's rings give the water at `p` (water-common.js `RAIN_RINGS_GLSL` `mtmRainRings`).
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

// What wet ground and a puddle mirror at game (x, z) `at`, seen from the eye (`gfxMirror`): rgb the light they send it,
// a how much of what the eye sees there that is. `span` how much ground one pixel spans, feet.
fn mirror(at: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, span: f32, world: vec3<f32>, wet: f32, pool: f32, snow: f32, level: f32, froth: f32, frag_xy: vec2<f32>) -> vec4<f32> {
    if wet <= 0.0 {
        return vec4<f32>(0.0);
    }
    let eye = normalize(view.eye.xyz - world);
    let t = ground.gfx.w;
    // Rain on standing water: the rain ruffles it, and close to the eye each drop's ring shows, at half the lake's size.
    let ruffle_a = textureSampleGrad(cloud_noise, noise_sampler, at / 4.3 + t * vec2<f32>(0.37, 0.19), dx / 4.3, dy / 4.3).rg;
    let ruffle_b = textureSampleGrad(cloud_noise, noise_sampler, at / 1.9 - t * vec2<f32>(0.23, 0.43), dx / 1.9, dy / 1.9).ba;
    var slope = ((ruffle_a - 0.5) + (ruffle_b - 0.5)) * 0.16;
    let rings = pool * ground.gfx_has.x * (1.0 - smoothstep(0.025, 0.08, span));
    if rings > 0.0 {
        slope += rain_rings(at * 2.0, t) * (0.5 * rings);
    }
#ifdef GROUND_RIPPLES
    slope += puddle_ripple_slope;
#endif
    // The scene mirrors z, so a slope along the map's second axis leans the other way.
    let face = normalize(vec3<f32>(-slope.x, 1.0, slope.y));
    let back = reflect(-eye, face);
    // A puddle mirrors the sky, as much as water does at this angle (Schlick's, from 2% seen straight on), but where
    // froth covers it.
    let shine = pool * (1.0 - froth) * (0.02 + 0.98 * pow(clamp(1.0 - dot(eye, face), 0.0, 1.0), 5.0));
    var sky = vec3<f32>(0.0);
    if shine > 0.0 {
        sky = sky_along(vec3<f32>(back.x, max(back.y, 0.0), back.z), 2.0 + 2.0 * ground.gfx_has.x);
#ifdef SSR
        let puddle_ray = normalize(vec3<f32>(back.x, max(back.y, 0.02), back.z));
        let puddle_rough = 0.02 + 0.06 * ground.gfx_has.x;
        let ssr_hit = ssr_trace(world, puddle_ray, puddle_rough, frag_xy);
        sky = mix(sky, ssr_hit.rgb, ssr_hit.a);
#endif
#ifdef RT_REFLECTIONS
        let rt_ray = normalize(vec3<f32>(back.x, max(back.y, 0.02), back.z));
        let rt_hit = rt_seen(world + vec3<f32>(0.0, 0.05, 0.0), rt_ray, 4000.0, 0.02 + 0.06 * ground.gfx_has.x, frag_xy);
        sky = mix(sky, rt_hit.rgb, rt_hit.a);
#endif
    }
    // Wet ground that holds no pool has a film of water on it, which mirrors the sky a very little from above and
    // somewhat at a low angle, unevenly (`WET`).
    let film = clamp(wet * (1.0 - pool) * (1.0 - snow) * level * (0.015 + 0.155 * pow(clamp(1.0 - eye.y, 0.0, 1.0), 4.0))
        * (0.5 + cloud_at(at, dx, dy, 41.0).a), 0.0, 0.24);
    let sheen = mix(ground.horizon.rgb, ground.sky_cap.rgb, smoothstep(0.0, 0.55, back.y)) * select(1.0, ground.gfx_sky.x, ground.gfx_sky.y > 0.5);
    return vec4<f32>(sky * shine * (1.0 - film) + sheen * film, 1.0 - (1.0 - shine) * (1.0 - film));
}
#endif

#ifdef GROUND_SNOW
// How much of the ground at `at` the snow covers (x), and how far over the depth it must have to show its settled depth
// is, feet (y) (`gfxSnowShown`). `deep` how deep it lies there now; `grain`, `patch_` the cloud noise at 41 and 430 ft.
fn snow_shown(at: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, deep: f32, grain: vec4<f32>, patch_: vec4<f32>) -> vec2<f32> {
    let need = mix(0.05, 0.36, smoothstep(0.3, 0.7, cloud_at(at, dx, dy, 210.0).r * 0.55 + patch_.g * 0.2 + grain.b * 0.25));
    let fray = cloud_at(at, dx, dy, 6.0).b;
    let over = deep / max(ground.gfx.z, 0.1) - need + (fray - 0.5) * 0.14;
    let thin = smoothstep(-0.2, 0.08, over);
    let speck = smoothstep(0.3, 0.7, grain.a * 0.6 + fray * 0.4 + (thin - 0.5) * 1.1);
    return vec2<f32>(thin * mix(speck, 1.0, thin * thin), over);
}

// Crystals of snow close to the eye glint (`gfxGlints`): the light they send the eye.
fn glints(at: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, world: vec3<f32>, snow: f32) -> vec3<f32> {
    if snow <= 0.0 {
        return vec3<f32>(0.0);
    }
    let seen = normalize(view.eye.xyz - world);
    let crystal = textureSampleGrad(cloud_noise, noise_sampler, at / 1.3 + seen.xz * 0.21, dx / 1.3, dy / 1.3).a
        * textureSampleGrad(cloud_noise, noise_sampler, at / 0.47 - seen.zx * 0.33, dx / 0.47, dy / 0.47).a;
    return snow * smoothstep(0.36, 0.46, crystal) * ground.gfx_sky.x * (0.25 + 2.2 * ground.gfx_sun.w) * vec3<f32>(1.0, 0.98, 0.95);
}
#endif

#ifdef GROUND_PBR
// OMC only: a terrain map's normal `m` (tangent space, OpenGL +Y up, its slope already scaled) turned onto the ground of
// normal `n`. Over the world its +X lies along scene +x (game +X) and its +Y along scene -z (game +Z). Over the tile it
// lies along the tile's own texels, however the cell turns and mirrors the tile: from how the point's place (`q0`, `q1`)
// and its texel coordinate in the tile (`st0`, `st1`, rows running down) change across the screen. Either frame is made
// orthonormal about `n`, keeping the way the tile's is handed.
fn ground_map_normal(m: vec3<f32>, n: vec3<f32>, world_space: bool, q0: vec3<f32>, q1: vec3<f32>, st0: vec2<f32>, st1: vec2<f32>) -> vec3<f32> {
    var t = vec3<f32>(1.0, 0.0, 0.0);
    var up = vec3<f32>(0.0, 0.0, -1.0);
    if !world_space {
        let q1perp = cross(q1, n);
        let q0perp = cross(n, q0);
        t = q1perp * st0.x + q0perp * st1.x;
        up = -(q1perp * st0.y + q0perp * st1.y);
    }
    let along = t - n * dot(n, t);
    let along_len = length(along);
    if along_len < 1e-6 {
        return n;
    }
    let tt = along / along_len;
    let across = cross(n, tt) * select(-1.0, 1.0, dot(cross(n, tt), up) >= 0.0);
    return normalize(tt * m.x + across * m.y + n * m.z);
}

#ifndef BOXES
// The ground's height over the ground about it at `uv` on the soft ground's map, feet.
fn rut_height(uv: vec2<f32>) -> f32 {
    let t = textureSampleLevel(rut_map, map_sampler, uv, 0.0);
    return t.g * RUT_BERM_FT - t.r * t.r * RUT_CUT_FT;
}

// OMC only: the ruts at scene (x, z) `xz` from the soft ground's map: nothing off it or while it is not drawn, and less
// over the last `RUT_EDGE` of the way to its edge, where the ruts' ribbons take over (tracks.wgsl `soft_mapped_at`
// reckons it the same way). The slope from the heights a texel either side, read only where a rut has touched the map.
fn rut_read(xz: vec2<f32>) -> Rut {
    var r = Rut(0.0, vec2<f32>(0.0), 0.0, 0.0);
    if ground.ruts.z < 0.5 {
        return r;
    }
    let uv = (xz - ground.ruts.xy) * ground.ruts.w;
    let e = min(uv, 1.0 - uv);
    let mapped = smoothstep(0.01, RUT_EDGE, min(e.x, e.y));
    if mapped <= 0.0 {
        return r;
    }
    let t = textureSampleLevel(rut_map, map_sampler, uv, 0.0);
    if t.r + t.g + (1.0 - t.a) < 0.002 {
        return r;
    }
    let step = RUT_TEXEL_FT * ground.ruts.w;
    let sx = rut_height(uv + vec2<f32>(step, 0.0)) - rut_height(uv - vec2<f32>(step, 0.0));
    let sz = rut_height(uv + vec2<f32>(0.0, step)) - rut_height(uv - vec2<f32>(0.0, step));
    r.height = (t.g * RUT_BERM_FT - t.r * t.r * RUT_CUT_FT) * mapped;
    r.slope = vec2<f32>(sx, sz) / (2.0 * RUT_TEXEL_FT) * mapped;
    r.dark = (1.0 - t.a) * mapped;
    r.mud = t.b * mapped;
    return r;
}
#endif

// Samples the race sky (realistic round sky or painted dome) with roughness-based mip blur for terrain IBL.
fn ground_pbr_env(way: vec3<f32>, roughness: f32) -> vec3<f32> {
    let mip = clamp(roughness * 5.0, 0.0, 5.0);
#ifdef REALISTIC_SKY
    let sky_c = textureSampleLevel(sky_art, sky_sampler, sky_round_uv(way, mip), 0, mip).rgb;
#else
    let elevation = max(asin(clamp(way.y, 0.0, 1.0)), 0.06);
    let around = atan2(way.x, -way.z) / 6.2831853;
    let uv = vec2<f32>(around * 4.0, (254.0 - 252.0 * clamp(elevation / 1.1780972, 0.0, 1.0)) / 256.0);
    let sky_c = mix(textureSampleLevel(sky_art, sky_sampler, uv, 0, mip).rgb, ground.sky_cap.rgb, smoothstep(1.0, 1.178, elevation));
#endif
    let ground_c = mix(view.ground_light.rgb, view.gloss_ground.rgb, 0.5) * 0.45;
    return mix(ground_c, sky_c, smoothstep(-0.2, 0.08, way.y)) * view.pbr.z;
}
#endif

@fragment
fn fs_main(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // Derivatives first, in uniform control flow.
    let flat_n = normalize(cross(dpdx(in.world), dpdy(in.world)));
    let wx = dpdx(in.world);
    let wy = dpdy(in.world);
    let px = in.slot_uv * ground.atlas.xy;
    let mip_scale = exp2(view.eye.w);
    let across = dpdx(in.uv * ground.atlas.xy) / ground.tile.x * mip_scale;
    let down = dpdy(in.uv * ground.atlas.xy) / ground.tile.x * mip_scale;
    // Which tile a point reads, from where it falls in the atlas (`MAP`, `TILES_MAP`).
    let cell = floor(px / ground.atlas.z);
    let slot = cell.y * ground.tile.y + cell.x;
    let local = (px - cell * ground.atlas.z - ground.atlas.w) / ground.tile.x;
    var tex: vec4<f32>;
    if ground.tile.z > 0.5 {
        tex = tile_read(local, slot, across, down);
    } else {
        tex = textureSampleGrad(tiles, tile_sampler, in.slot_uv, 0, dpdx(in.uv), dpdy(in.uv));
    }
    var albedo = tex.rgb;
#ifdef GROUND_PBR
    // Tile micro-relief gradient and noise slope sampled in uniform control flow.
    let pbr_luma = dot(tex.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let pbr_ldx = dpdx(pbr_luma);
    let pbr_ldy = dpdy(pbr_luma);
    let pbr_noise_slope = textureSampleGrad(detail_noise, detail_sampler, in.world.xz / 14.0, wx.xz / 14.0, wy.xz / 14.0).gb - 0.5;
    // OMC only: the slot's terrain maps (row 3 of `place`, ground.rs): r its pair, g which it has (1 the normal, 2 the
    // ORM) and 4 laid over the world, b and a the feet a world map repeats over in 64ths. Read with explicit gradients,
    // the tile's or the world's, so they may be read in a branch. The ground boxes' faces take them as the ground does.
    var map_flags = 0u;
    var map_n = vec3<f32>(0.0, 0.0, 1.0);
    var map_orm = vec4<f32>(1.0);
    var map_feet = 32.0;
    // How much of a world map a face takes: laid over the world from above, it stretches up a steep slope or a box's
    // wall, and there it gives way to the slot's values. A tile's map lies on any face.
    var map_up = 1.0;
    let map_at = floor(textureLoad(place, vec2<i32>(i32(slot + 0.5), 3), 0) * 255.0 + 0.5);
    map_flags = u32(map_at.g);
    if (map_flags & 3u) != 0u {
        map_feet = max((map_at.b + map_at.a * 256.0) / 64.0, 0.015625);
        var map_uv = local;
        var map_dx = across;
        var map_dy = down;
        if (map_flags & 4u) != 0u {
            map_uv = fract(in.world.xz / map_feet);
            map_dx = wx.xz / map_feet * mip_scale;
            map_dy = wy.xz / map_feet * mip_scale;
            map_up = smoothstep(0.45, 0.75, abs(normalize(in.normal).y));
        }
        let pair = i32(map_at.r) * 2;
        if (map_flags & 1u) != 0u {
            map_n = textureSampleGrad(terrain_maps, detail_sampler, map_uv, pair, map_dx, map_dy).xyz * 2.0 - 1.0;
        }
        if (map_flags & 2u) != 0u {
            map_orm = textureSampleGrad(terrain_maps, detail_sampler, map_uv, pair + 1, map_dx, map_dy);
        }
    }
    // OMC only: the ground the tires pressed down in soft ground; the boxes' faces (a bridge's deck) keep their ruts'
    // ribbons.
#ifdef BOXES
    let rut = Rut(0.0, vec2<f32>(0.0), 0.0, 0.0);
#else
    let rut = rut_read(in.world.xz);
#endif
    // How much a puddle over the rut hides its darkening (tracks.wgsl's `under`, from the ground's own water).
    var rut_under = 0.0;
#endif
#ifdef GROUND_DETAIL
    // "Ground detail" (ground-detail.js `MAP`): the grain, the cliffs, the patches.
    var det_share = textureLoad(place, vec2<i32>(i32(slot + 0.5), 0), 0).a;
#ifndef BOXES
    // OMC only (user, 2026-12-05): blended across the cells, so snow beside dirt changes its grain over a cell, not at
    // its edge. Where the map has no ground, the tile's own.
    if ground.share_map.z > 0.0 {
        let m = textureSampleLevel(shares, map_sampler, (in.local_xz - ground.share_map.xy) * ground.share_map.zw, 0.0).rg;
        if m.g > 0.02 {
            det_share = clamp(m.r / m.g, 0.0, 1.0);
        }
    }
#endif
    let det_n = normalize(in.normal);
    let det_cliff = 1.0 - smoothstep(0.50000, 0.82000, det_n.y);
    let det_dist = distance(view.eye.xyz, in.world);
    let det_near = 1.0 - smoothstep(40.0, 170.0, det_dist);
    let det_mid = 1.0 - smoothstep(300.0, 1100.0, det_dist);
    // Broad patches, lighter and darker, which do not fade with distance.
    let det_patch = (textureSampleGrad(cloud_noise, noise_sampler, in.world.xz / 2048.0, wx.xz / 2048.0, wy.xz / 2048.0).r - 0.5)
        + (textureSampleGrad(cloud_noise, noise_sampler, in.world.xz / 630.15385, wx.xz / 630.15385, wy.xz / 630.15385).g - 0.5) * 0.7
        + (textureSampleGrad(cloud_noise, noise_sampler, in.world.xz / 174.29787, wx.xz / 174.29787, wy.xz / 174.29787).b - 0.5) * 0.5;
    let det_far = smoothstep(500.0, 2600.0, det_dist);
    if ground.tile.z > 0.5 {
        // A cliff shows its tile edge on, and far off a tile's own picture shows it repeating: there the tile gives its
        // colour, read three levels further down than the distance asks. A ground box's wall is not a cliff.
#ifdef BOXES
        let flat_share = det_far * 0.75;
#else
        let flat_share = max(det_cliff * 0.7, det_far * 0.75);
#endif
        if flat_share > 0.0 {
            let flat_colour = tile_read(local, slot, across * 8.0, down * 8.0).rgb;
            albedo = mix(albedo, flat_colour, flat_share);
        }
    }
    // Past a scale's fade the grain is the flat value the fade would multiply away, so it is not read.
    var det_fine = vec2<f32>(0.5, 0.0);
    var det_coarse = vec2<f32>(0.5, 0.0);
    if det_near > 0.0 || det_mid > 0.0 {
        var w = abs(det_n);
        w *= w;
        w *= w;
        w /= w.x + w.y + w.z;
        if det_near > 0.0 {
            det_fine = det_grain(in.world, wx, wy, 7.00171, w);
        }
        if det_mid > 0.0 {
            det_coarse = det_grain(in.world, wx, wy, 43.11579, w);
        }
    }
    let det_amount = det_share * (1.0 + 0.5 * det_cliff);
    var det_light = (det_fine.x - 0.5) * 0.6 * det_near + (det_coarse.x - 0.5) * 0.3 * det_mid + (det_fine.y * det_near + det_coarse.y * det_mid) * ground.det_sun.w;
    if det_mid > 0.0 && det_cliff > 0.0 {
        // Beds of rock along the contours of a cliff: the same grain drawn out level. They fade with the coarse grain.
        let bed_a = vec2<f32>((in.world.x + in.world.z) / 310.0, in.world.y / 27.0);
        let bed_b = vec2<f32>((in.world.x - in.world.z) / 140.0, in.world.y / 9.0);
        let beds = textureSampleGrad(detail_noise, detail_sampler, bed_a, vec2<f32>((wx.x + wx.z) / 310.0, wx.y / 27.0), vec2<f32>((wy.x + wy.z) / 310.0, wy.y / 27.0)).a
            + textureSampleGrad(detail_noise, detail_sampler, bed_b, vec2<f32>((wx.x - wx.z) / 140.0, wx.y / 9.0), vec2<f32>((wy.x - wy.z) / 140.0, wy.y / 9.0)).r * 0.5 - 0.75;
        det_light += det_cliff * beds * 0.5 * det_mid;
    }
    // The grain never blacks the ground out nor doubles it; the patches grow stronger where the tile's own picture has gone.
    albedo *= clamp(1.0 + det_amount * det_light, 0.42, 1.75) * (1.0 + det_patch * 0.3 * (1.0 + det_far) * step(0.01, det_share));
#endif
#ifdef GROUND_WEATHER
    // The ground in the weather (ground-surface.js `ALBEDO`), on the texture's colour before the baked shade.
    let at = vec2<f32>(in.world.x, -in.world.z);
    let adx = vec2<f32>(wx.x, -wx.z);
    let ady = vec2<f32>(wy.x, -wy.z);
    let span = length(abs(adx) + abs(ady));
    let up = normalize(in.normal);
    var grain = vec4<f32>(0.5);
    var patch_ = vec4<f32>(0.5);
    let level = smoothstep(0.8, 0.96, up.y);
    var open = 1.0;
    var wet = 0.0;
    var pool = 0.0;
    var snow = 0.0;
    var froth = 0.0;
    if ground.gfx.x > 0.0 || ground.gfx.z > 0.0 {
        grain = cloud_at(at, adx, ady, 41.0);
        patch_ = cloud_at(at, adx, ady, 430.0);
#ifndef BOXES
        if ground.gfx_has.w > 0.5 {
            open = 1.0 - textureSampleLevel(shelter, map_sampler, at / 8192.0, 0.0).r;
        }
#endif
        wet = ground.gfx.x * open;
        // Wet ground is darker and its colours deeper.
        let grey = dot(albedo, vec3<f32>(0.2126, 0.7152, 0.0722));
        albedo = max(mix(vec3<f32>(grey), albedo, 1.0 + 0.3 * wet), vec3<f32>(0.0)) * mix(1.0, 0.74, wet);
#ifdef GROUND_WET
#ifndef BOXES
        if ground.gfx_has.z > 0.5 && ground.gfx.y > 0.0 && level * open > 0.0 {
            let rest = pool_rest(at, adx, ady);
            // The waves the trucks stir here (water-ripples.js): the water's height, a step before, its foam and its silt,
            // read where they could reach, in a puddle or a little way up its bank. They lift and lower the water.
            var stirred = vec4<f32>(0.0);
#ifdef GROUND_RIPPLES
            if rest.x > rest.y - 0.12 * (127.0 / 255.0) / 0.25 {
                stirred = ripples_at(at);
            }
#endif
#ifdef GROUND_PBR
            // OMC only: a rut's trench holds the water deeper, its berms shallower, where the puddle map knows the
            // ground: at its floor it knows only that the ground lies over any puddle's face, and there a rut holds none.
            let pooled = pool_lifted(rest, stirred.r - rut.height * smoothstep(0.0, RUT_POOL_RAMP, rest.x));
#else
            let pooled = pool_lifted(rest, stirred.r);
#endif
            pool = pooled.x * level * open;
            let rim = pooled.z * level * open;
#ifdef GROUND_PBR
            rut_under = pool * mix(RUT_UNDER_WATER_0, RUT_UNDER_WATER_1, smoothstep(0.0, RUT_UNDER_WATER_FT, pooled.y));
#endif
            if rim + pool > 0.0 {
                // The soaked ground at a puddle's edge is darker yet and keeps a film of the muddy water; under standing
                // water the ground is darker again, and the deeper the more its silt hides it (`POOL_LOOK`).
                albedo *= 1.0 - 0.3 * rim * (1.0 - pool);
                albedo = mix(albedo, ground.mud.rgb * 0.6, 0.4 * rim * (1.0 - pool));
                albedo = mix(albedo, albedo * vec3<f32>(0.42, 0.45, 0.48), pool);
                // A wheel through it stirs the silt up: the water clouds over whole and pales (`POOL_LOOK`).
                var silted = 0.0;
                if stirred.b > 0.004 {
                    silted = smoothstep(0.02, 0.3, stirred.b * (0.3 + 1.4 * cloud_at(at + vec2<f32>(ground.gfx.w * 0.09), adx, ady, 9.0).a));
                }
                let murk = pool * max(0.85 * (1.0 - exp(-pooled.y / 0.06)), 0.95 * silted);
                albedo = mix(albedo, ground.mud.rgb * (0.6 + 0.3 * (patch_.g - 0.5) + 0.25 * silted), murk);
                // Where it was churned hardest, a scum of muddy froth rides on the water for a while.
                if stirred.b > 0.1 {
                    froth = pool * 0.55 * smoothstep(0.45, 0.85, stirred.b * (0.3 + 1.4 * cloud_at(at - vec2<f32>(ground.gfx.w * 0.062), adx, ady, 3.1).b));
                    albedo = mix(albedo, ground.mud.rgb * 1.4 + 0.06, froth);
                }
#ifdef GROUND_RIPPLES
                // In a puddle, the wakes and rings the trucks stir tip its face (the mirror reads them).
                if pool > 0.0 {
                    puddle_ripple_slope = ripple_slope(at);
                }
#endif
            }
        }
#endif
#endif
#ifdef GROUND_SNOW
        if ground.gfx.z > 0.0 {
            var deep: f32;
#ifdef BOXES
            // No depth in the mesh: what ground of this slope would hold, drifting from place to place, by the box's
            // share of it (`GFX_SNOW_SHARE`).
            let slope_s = sqrt(max(1.0 - up.y * up.y, 0.0)) / max(up.y, 0.05);
            deep = 0.85 * (1.0 - smoothstep(0.12, 0.8, slope_s)) * (0.72 + 0.28 * (patch_.r * 2.0 - 1.0)) * ground.gfx.z * open * in.snow;
#else
            if ground.gfx_has.y > 0.5 {
                // How deep the snow lies here now: the mesh has its settled depth.
                deep = in.snow * ground.gfx.z * open;
            } else {
                let slope_s = sqrt(max(1.0 - up.y * up.y, 0.0)) / max(up.y, 0.05);
                deep = 0.85 * (1.0 - smoothstep(0.12, 0.8, slope_s)) * (0.72 + 0.28 * (patch_.r * 2.0 - 1.0)) * ground.gfx.z * open;
            }
#endif
            let shown = snow_shown(at, adx, ady, deep, grain, patch_);
            let over = shown.y;
            snow = shown.x;
            // The ground just clear of the snow is damp from it.
            albedo *= 1.0 - 0.18 * smoothstep(-0.3, 0.0, over) * (1.0 - snow);
            // Its surface: hollows and wind-packed ridges, a shade bluer in the hollows, lit by the sun where there is one.
            let drift = relief_at(at, adx, ady, 37.0);
            let ripple = relief_at(at, adx, ady, 6.1);
            let high = drift.r * 0.65 + ripple.r * 0.35;
            let lit = -dot((drift.gb - 0.5) * 0.7 + (ripple.gb - 0.5) * 0.5, vec2<f32>(ground.gfx_sun.x, -ground.gfx_sun.z)) * ground.gfx_sun.w;
            // Deep snow is a clean white; thin snow is greyed by what lies under it.
            var white = mix(vec3<f32>(0.74, 0.78, 0.85), vec3<f32>(0.9, 0.93, 0.97), smoothstep(0.0, 0.35, over));
            white *= mix(vec3<f32>(0.84, 0.89, 0.97), vec3<f32>(1.03), high) * (1.0 + lit);
            albedo = mix(albedo, white, snow);
        }
#endif
    }
    // What wet ground and its puddles mirror, and the snow's glints, are light of their own over the ground's.
    var emitted = vec3<f32>(0.0);
    var mirrored_a = 0.0;
#ifdef GROUND_WET
    let mirrored = mirror(at, adx, ady, span, in.world, wet, pool, snow, level, froth, in.clip.xy);
    emitted += mirrored.rgb;
    mirrored_a = mirrored.a;
#endif
#ifdef GROUND_SNOW
    emitted += glints(at, adx, ady, in.world, snow);
#endif
#endif
    // The baked shade (three.js `color_fragment`, after the map and what the weather did to it).
#ifdef WATER_BED
    albedo = bed_dress(albedo, in.world, wx, wy);
#endif
    var rgb = albedo * in.color;
#ifdef GROUND_PBR
    // OMC only: pressed ground darker, by the ruts' ribbons' own shares between the lugs (the ribbons darken the lugs
    // over it), the less under standing water. As a ribbon darkens what is drawn under it, this darkens all the ground's
    // own light, its sheen too: on glossy mud seen low the sky's reflection would hide a rut whose earth alone was darker.
    let rut_keep = 1.0 - rut.dark * (1.0 - rut_under);
#endif
    var shaded = ((in.flags >> 26u) & 1u) != 0u;
    var lit = ((in.flags >> 19u) & 1u) != 0u;
    var smooth_n = ((in.flags >> 20u) & 1u) != 0u;
#ifdef POOLS
    // In the weathers that light the lamps the classic ground is its lit twin (world.wgsl; weather-scene.js `set`).
    if shaded && view.pools.y > 0.5 {
        shaded = false;
        lit = true;
        smooth_n = true;
    }
#endif
    // The classic look's unlit ground, as bright as the weather's light lets it (weather-scene.js `applyLight`, bit 26).
    if shaded {
        rgb *= view.light.w;
    }
    if lit {
        // Lit as world.wgsl lights a smooth surface: the normal turned with the face drawn.
        var n = select(flat_n, normalize(in.normal), smooth_n);
        if select(dot(n, view.eye.xyz - in.world) < 0.0, !front, smooth_n) {
            n = -n;
        }
        var shadow = 1.0;
        if dot(n, view.sun.xyz) > 0.0 {
            shadow = sun_shadow(in.world, normalize(in.normal), in.depth);
        }
#ifdef GROUND_PBR
        // Per-tile PBR parameters packed in rows 1 and 2 of `place` (ground.rs).
        let slot_i = i32(slot + 0.5);
        let pbr_row1 = textureLoad(place, vec2<i32>(slot_i, 1), 0);
        let pbr_row2 = textureLoad(place, vec2<i32>(slot_i, 2), 0);
        var g_rough = clamp(pbr_row1.r, 0.06, 1.0);
        var g_metal = pbr_row1.g;
        var g_coat = pbr_row1.b;
        let g_nscale = pbr_row1.a * 2.0 * view.pbr.w;
        let g_wet_rough = max(pbr_row2.r, 0.12);
        let g_wet_darken = pbr_row2.g * 0.6;
        let g_ao_str = pbr_row2.b;
        let g_f0 = 0.16 * pbr_row2.a * pbr_row2.a;
        // Distance-faded surface micro-normal perturbation from detail noise and tile relief.
        let pbr_dist = distance(view.eye.xyz, in.world);
        let pbr_fade = 1.0 - smoothstep(45.0, 260.0, pbr_dist);
        // OMC only: snow lying on the ground hides the tile under it, its relief, its maps and its hollows' shade, as
        // much as it covers it (the snow's own values take the rest, below).
#ifdef GROUND_WEATHER
        let bare = 1.0 - snow;
#else
        let bare = 1.0;
#endif
        // OMC only: the slot's normal map in place of that relief, as strong as its normal strength and the relief
        // strength, faded toward flat as that is but over a distance that grows with its repeat (8 ft and under as the
        // relief; a tile's map over its 32 ft cell). Where a face takes a world map only in part, the relief has the rest.
        let has_map_n = (map_flags & 1u) != 0u;
        let relief_w = select(1.0, 1.0 - map_up, has_map_n) * bare;
        if has_map_n {
            let world_space = (map_flags & 4u) != 0u;
            let reach = max(select(32.0, map_feet, world_space) / 8.0, 1.0);
            let map_s = g_nscale * (1.0 - smoothstep(45.0 * reach, 260.0 * reach, pbr_dist)) * map_up * bare;
            if map_s > 0.001 {
                n = ground_map_normal(vec3<f32>(map_n.xy * map_s, max(map_n.z, 0.05)), n, world_space, wx, wy, across, down);
            }
        }
        if relief_w > 0.005 && g_nscale > 0.01 && pbr_fade > 0.005 {
            let ns = pbr_noise_slope * (0.42 * g_nscale * pbr_fade * relief_w);
            let wx_len = max(length(wx), 1e-4);
            let wy_len = max(length(wy), 1e-4);
            let tx = wx / wx_len;
            let ty = wy / wy_len;
            let bump_t = clamp(pbr_ldx * 3.5, -0.5, 0.5) * tx + clamp(pbr_ldy * 3.5, -0.5, 0.5) * ty;
            let relief = vec3<f32>(-ns.x, 0.0, ns.y) - bump_t * (0.35 * g_nscale * pbr_fade * relief_w);
            n = normalize(n + relief);
        }
        // Subtle cavity AO from tile luminance depressions.
        var g_ao = mix(1.0, clamp(0.55 + pbr_luma * 0.65, 0.45, 1.0), g_ao_str * 0.6 * bare);
        if (map_flags & 2u) != 0u {
            // OMC only: the slot's ORM map: its occlusion over that (by the slot's AO strength), and its roughness, metal
            // and clear coat in place of the slot's values, as much as the face takes the map. The weather below works on
            // them as on those.
            g_ao *= mix(1.0, map_orm.r, g_ao_str * map_up * bare);
            g_rough = mix(g_rough, clamp(map_orm.g, 0.06, 1.0), map_up);
            g_metal = mix(g_metal, map_orm.b, map_up);
            g_coat = mix(g_coat, map_orm.a, map_up);
        }
        // OMC only: the ruts in soft ground. Their slopes tip the light as the relief does, faded with it; a trench's
        // floor sees less of the sky; pressed ground is smoother.
        if rut.dark + abs(rut.height) > 0.0 {
            n = normalize(n + vec3<f32>(-rut.slope.x, 0.0, -rut.slope.y) * (pbr_fade * view.pbr.w));
            g_ao *= 1.0 - RUT_AO_PER_FT * max(-rut.height, 0.0);
            g_rough *= 1.0 - RUT_SMOOTHER * clamp(rut.dark / RUT_PRESSED_DARK, 0.0, 1.0);
        }
#ifdef GROUND_WEATHER
        let albedo_lit = rgb * (1.0 - mirrored_a);
        // Snow overrides the underlying tile's PBR properties.
        g_rough = mix(g_rough, 0.70, snow);
        g_metal = mix(g_metal, 0.0, snow);
        g_coat = mix(g_coat, 0.16, snow);
        // A mud rut's trench is wet, at the least.
        let live_wet = max(wet, rut.mud * RUT_MUD_WET) * (1.0 - snow) * (1.0 - pool);
#else
        let albedo_lit = rgb;
        let live_wet = max(view.pbr.x, rut.mud * RUT_MUD_WET);
#endif
        let view_dir = normalize(view.eye.xyz - in.world);
        var g_surf = PbrSurface(albedo_lit, n, g_rough, g_metal, g_coat, 0.12, g_ao, g_f0, 0.0);
        // Ground weather already darkens wet albedo when GROUND_WEATHER is active; avoid double darkening.
#ifdef GROUND_WEATHER
        g_surf = pbr_wet_surface(g_surf, live_wet, g_wet_rough, 0.0);
#else
        g_surf = pbr_wet_surface(g_surf, live_wet, g_wet_rough, g_wet_darken);
#endif
        let refl_dir = reflect(-view_dir, g_surf.normal);
        let env_base = ground_pbr_env(refl_dir, g_surf.roughness);
        let env_coat = ground_pbr_env(refl_dir, g_surf.clearcoat_roughness);
        rgb = pbr_sun_light(g_surf, view_dir, shadow) + pbr_indirect_light(g_surf, view_dir, env_base, env_coat);
#ifdef POOLS
        rgb += pbr_pools_light(g_surf, in.world, view_dir);
#endif
        rgb *= rut_keep;
#ifdef GROUND_WEATHER
        rgb += emitted;
#endif
#else
#ifdef GROUND_WEATHER
        // The ground's own light gives way to what is mirrored, which is added once it is lit (`GFX_LIT`).
        let albedo_lit = rgb * (1.0 - mirrored_a);
        rgb = lambert(albedo_lit, n, shadow) + emitted;
#else
        let albedo_lit = rgb;
        rgb = lambert(rgb, n, shadow);
#endif
#ifdef POOLS
        // The headlights' pools on the ground (weather-scene.js's spot lights, as world.wgsl).
        rgb += albedo_lit * pools_light(in.world, n) / 3.14159265;
#endif
#endif
    } else {
#ifdef GROUND_PBR
        rgb *= rut_keep;
#endif
#ifdef GROUND_WEATHER
        // A ground that is not lit: what it mirrors is laid over what it draws (`SHINE`).
        rgb = rgb * (1.0 - mirrored_a) + emitted;
#endif
    }
    rgb = tone(rgb);
#ifdef VOLUMETRIC
#ifdef FADE_SOLID
    // Faded into a drawn backdrop by distance (atmosphere.js `mtmFogDissolve`, `fadesToBackdrop`): by the fog's cover.
    return vec4<f32>(fog_volume(rgb, in.world, in.depth, in.clip.xy), 1.0 - fog_dissolve(in.world));
#else
    return vec4<f32>(fog_volume(rgb, in.world, in.depth, in.clip.xy), tex.a);
#endif
#else
    return vec4<f32>(fog_mix(rgb, in.depth), tex.a);
#endif
}
