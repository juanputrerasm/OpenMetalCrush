// The tires' ruts, with "Rich particles" (OpenMTM2 src/render/tire-tracks.js `TRACK_FUNCTIONS`, `VERTEX`, `ALBEDO`,
// `OUTPUT_GLSL`): a ribbon laid on the ground behind each tire that darkens what is there (earth, mud, rubber, snow the
// tire cuts through) or lays its own lit colour over it (ice scuffed pale). Drawn in the world's pass, after what is seen
// through, blended as "its colour, plus what is there times its alpha".
#import omc::view::view
#import omc::light::{lambert, tone}

struct Tracks {
    // x: the ring's next place; y: unused (the snow that is down); z, w: between which distances from the eye tracks
    // fade out, feet.
    ring: vec4<f32>,
    // x: 1 while the level's water is ice; y: the ring's size; z: the pieces over which the oldest fade; w: how full the
    // puddles are (the ground's `uGfx.y`).
    more: vec4<f32>,
};

@group(1) @binding(0) var<uniform> tracks: Tracks;
@group(1) @binding(1) var tread: texture_2d<f32>;
@group(1) @binding(2) var tread_sampler: sampler;
#ifdef TRACK_POOLS
// Where water stands, as the ground draws it (render/ground-surface.js `POOL_GLSL`): its puddle map and cloud noise.
@group(1) @binding(3) var puddles: texture_2d<f32>;
@group(1) @binding(4) var cloud_noise: texture_2d<f32>;
@group(1) @binding(5) var map_sampler: sampler;
#endif

// A track lies this far over the ground, feet, so the ground does not cut it.
const LIFT_FT: f32 = 0.06;
// Each piece of track is four points: two across it at either end.
const EACH: u32 = 4u;

// The `RUT` numbers (game/particles.js), as particles.rs gives them.
const EARTH_0: f32 = 0.2;
const EARTH_1: f32 = 0.42;
const MUD_0: f32 = 0.3;
const MUD_1: f32 = 0.5;
const WALL: f32 = 0.1;
const RUBBER: f32 = 0.5;
const UNDER_WATER_0: f32 = 0.6;
const UNDER_WATER_1: f32 = 0.97;
const UNDER_WATER_FT: f32 = 0.08;

struct In {
    @builtin(vertex_index) index: u32,
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // What it was laid on (`TRACK_KINDS`), how hard the tire pressed, 1 where it lies on the ice over the water.
    @location(2) mark: vec4<f32>,
    // The ground's lie under the piece.
    @location(3) lie: vec4<f32>,
};

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // The kind, how hard it pressed times how whole it is.
    @location(1) mark: vec2<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) depth: f32,
    // Game (x, z).
    @location(4) at: vec2<f32>,
};

// How whole the piece is, 0 to 1: whole until the ring comes near it, nothing by the time its place is taken
// (game/tire-effects.js `trackShown`).
fn life(index: u32) -> f32 {
    let pool = u32(tracks.more.y);
    let behind = (u32(tracks.ring.x + 0.5) + pool - 1u - index / EACH) % pool;
    return clamp((f32(pool - 1u) - f32(behind)) / tracks.more.z, 0.0, 1.0);
}

@vertex
fn vs_main(v: In) -> Out {
    let world = v.pos + vec3<f32>(0.0, LIFT_FT, 0.0);
    let dist = length(world - view.eye.xyz);
    // Whole until the ring comes round near it, and then fades; far off it is not drawn. One on the ice goes with the ice
    // when it thaws.
    let shown = life(v.index) * (1.0 - smoothstep(tracks.ring.z, tracks.ring.w, dist)) * (1.0 - step(0.5, v.mark.z) * (1.0 - tracks.more.x));
    var o: Out;
    o.uv = v.uv;
    o.mark = vec2<f32>(v.mark.x, v.mark.y * shown);
    o.normal = v.lie.xyz;
    o.depth = dot(world - view.eye.xyz, view.forward.xyz);
    o.at = vec2<f32>(world.x, -world.z);
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    if shown <= 0.0 {
        o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return o;
}

#ifdef TRACK_POOLS
// The puddle map read through a cubic kernel (ground.wgsl `puddle_depth`, ground-surface.js `gfxPuddleDepth`).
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

// The water standing at game (x, z) `at` now, at rest (ground-surface.js `gfxPoolAt`, ground.wgsl `pool_rest` and
// `pool_lifted`): how much of the point a puddle covers, and how deep it is (feet).
fn pool_at(at: vec2<f32>) -> vec2<f32> {
    let filled = tracks.more.w;
    if filled <= 0.0 {
        return vec2<f32>(0.0);
    }
    let line = 0.50196 + (1.0 - filled) * 0.19922 + (textureSample(cloud_noise, map_sampler, at / 41.0).b - 0.5) * 0.03
        + (textureSample(cloud_noise, map_sampler, at / 9.0).a - 0.5) * 0.02 - 0.012;
    let depth = puddle_depth(at / 8192.0);
    return vec2<f32>(smoothstep(line - 0.003, line + 0.01, depth), max(depth - line, 0.0) * 0.50197);
}
#endif

@fragment
fn fs_main(i: Out) -> @location(0) vec4<f32> {
    let u = i.uv.x;
    // The floor of the rut, and where its walls stand: toward the middle from either side.
    let floor_in = smoothstep(0.02, 0.2, u) * smoothstep(0.98, 0.8, u);
    let left = exp(-pow((u - 0.12) / 0.08, 2.0));
    let right = exp(-pow((u - 0.88) / 0.08, 2.0));
    let lug = textureSample(tread, tread_sampler, i.uv).r;
    let kind = i.mark.x;
    let press = i.mark.y;
    var cover = 0.0;
    var dark = 0.0;
    var own = vec3<f32>(1.0);
    if kind < 0.5 {
        // Earth pressed dark, darkest where the lugs bit and at the foot of the walls.
        dark = floor_in * mix(EARTH_0, EARTH_1, lug) + WALL * (left + right);
    } else if kind < 1.5 {
        // Snow the tire cuts through: it darkens what is there, as on earth.
        dark = floor_in * mix(EARTH_0, EARTH_1, lug) + WALL * (left + right);
    } else if kind < 2.5 {
        // Mud: pressed darker and wetter than the wet ground.
        dark = floor_in * mix(MUD_0, MUD_1, lug) + WALL * (left + right);
    } else if kind < 3.5 {
        // Ice scuffed pale, in streaks along the way.
        own = vec3<f32>(0.84, 0.9, 0.94);
        cover = floor_in * (0.08 + 0.3 * textureSample(tread, tread_sampler, vec2<f32>(u * 3.0, i.uv.y * 0.06)).r);
    } else {
        // Rubber a sliding tire leaves on hard ground: dark, drawn out along the slide, with no tread in it.
        dark = floor_in * RUBBER * (0.6 + 0.4 * textureSample(tread, tread_sampler, vec2<f32>(u * 2.0, i.uv.y * 0.05)).r);
    }
    cover *= press;
    dark = min(dark * press, 0.9);
#ifdef TRACK_POOLS
    // Under standing water a rut is seen through it, the less the deeper it lies: the water's face, which the ground has
    // drawn already, lies over it (tire-tracks.js `TRACK_POOLS`).
    let pool = pool_at(i.at);
    let under = pool.x * mix(UNDER_WATER_0, UNDER_WATER_1, smoothstep(0.0, UNDER_WATER_FT, pool.y));
    cover *= 1.0 - under;
    dark *= 1.0 - under;
#endif
    // The fog at the rut: what is there is the ground seen through it, and only the ground's share is darkened.
    let f = clamp((i.depth - view.fog.x) / max(view.fog.y - view.fog.x, 1e-3), 0.0, 1.0) * view.fog.z;
    let fog = view.fog_color.rgb * f;
    var lit = vec3<f32>(0.0);
    if cover > 0.0 {
        lit = tone(lambert(own, normalize(i.normal), 1.0));
        lit = mix(lit, view.fog_color.rgb, f);
    }
    let keep = 1.0 - dark;
    return vec4<f32>(lit * cover + (1.0 - cover) * (1.0 - keep) * fog, (1.0 - cover) * keep);
}
