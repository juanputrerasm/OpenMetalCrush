// Ripples and wakes (OpenMTM2 src/render/water-ripples.js `STEP`; game/water.js `WATER_RIPPLES`): one step of the
// field of waves about the eye, a point every 0.6 ft, 512 square: the surface's height now and a step ago, its foam
// and its silt. Each point moves by the wave equation at the speed of a shallow water wave over the water there (the
// level's over the ground map), so waves slow in the shallows and are thrown back from the shore; a crest high for
// the depth breaks, a trough bares the bed and goes no lower; the wheels hold the water down, strike it, beat it white
// and stir up silt along their way since the last step; foam and silt spread, the thick foam collapses and the thin
// lingers. The puddles of "Rain puddles" share the field: where there is a puddle map (`counts.z`) the water is the
// level's or a puddle's, the deeper, a puddle standing `counts.w` under its full level while it fills.

const SIDE: i32 = 512;
const TEXEL_FT: f32 = 0.6;
const STEP_S: f32 = 0.016666668;
const FASTEST: f32 = 12.0;
const STIRS: u32 = 32u;

struct Step {
    // The window's corner (the map's x and z, feet), how far it moved since the last step (points).
    window: vec4<f32>,
    // The ground map's reference height, 1 / the world's width, the water's level against the reference, and whether
    // there is water with a map under it (1), water without one (2), or none (0).
    ground_at: vec4<f32>,
    // x: how many wheels stir it; y: the decays per step: calm (e^-step/calmS), break (1 - e^-step/breakS), foam
    // lingering, z: foam collapsing, w: silt.
    counts: vec4<f32>,
    decay: vec4<f32>,
    // Each wheel: where (the map's x and z, feet), how far about it, how deep it holds the water down; how fast it
    // churns the water white, whether it struck, how far about it it churns (feet), how fast it stirs up silt; where it
    // was when the field last stepped.
    stir: array<vec4<f32>, 32>,
    more: array<vec4<f32>, 32>,
    trail: array<vec4<f32>, 32>,
};

@group(0) @binding(0) var<uniform> step: Step;
@group(0) @binding(1) var field: texture_2d<f32>;
@group(0) @binding(2) var next_field: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var ground: texture_2d<f32>;
@group(0) @binding(4) var ground_sampler: sampler;
@group(0) @binding(5) var puddles: texture_2d<f32>;

// The field as it was at point `at` of the window as it is now; calm outside what it held.
fn was(at: vec2<i32>) -> vec4<f32> {
    let source = at + vec2<i32>(step.window.zw);
    if any(source < vec2<i32>(0)) || any(source >= vec2<i32>(SIDE)) {
        return vec4<f32>(0.0);
    }
    return textureLoad(field, source, 0);
}

@compute @workgroup_size(8, 8)
fn cs_step(@builtin(global_invocation_id) id: vec3<u32>) {
    let point = vec2<i32>(id.xy);
    if any(point >= vec2<i32>(SIDE)) {
        return;
    }
    let here = was(point);
    var h = here.r;
    let before = here.g;
    var foam = here.b;
    var silt = here.a;
    let near = was(point + vec2<i32>(1, 0)) + was(point - vec2<i32>(1, 0)) + was(point + vec2<i32>(0, 1)) + was(point - vec2<i32>(0, 1));
    let uv = (vec2<f32>(point) + 0.5) / f32(SIDE);
    let at = step.window.xy + uv * (f32(SIDE) * TEXEL_FT);
    // How deep the water is here, and so how fast its waves run (`waveSpeed`).
    var depth = -1.0;
    if step.ground_at.w > 1.5 {
        depth = 8.0;
    } else if step.ground_at.w > 0.5 {
        depth = step.ground_at.z - textureSampleLevel(ground, ground_sampler, at * step.ground_at.y, 0.0).r;
    }
    // A puddle's water (ground-maps.js `PUDDLE_WATERLINE`, `PUDDLE_RANGE_FT`), the deeper of the two.
    if step.counts.z > 0.5 {
        let byte = textureSampleLevel(puddles, ground_sampler, at / 8192.0, 0.0).r * 255.0;
        depth = max(depth, (byte - 128.0) / 127.0 * 0.25 - step.counts.w);
    }
    let speed = min(FASTEST, sqrt(32.17 * max(depth, 0.0)));
    let courant = speed * (STEP_S / TEXEL_FT);
    var next = 2.0 * h - before + courant * courant * (near.r - 4.0 * h);
    next *= step.decay.x;
    if depth > 0.01 {
        next *= 1.0 - step.decay.y * smoothstep(0.35, 0.7, next / depth);
        next = max(next, -1.2 * depth);
    }
    let n = u32(step.counts.x);
    for (var i = 0u; i < STIRS; i++) {
        if i >= n {
            break;
        }
        let stir = step.stir[i];
        let more = step.more[i];
        let start = step.trail[i].xy;
        let way = stir.xy - start;
        let off = at - start - way * clamp(dot(at - start, way) / max(dot(way, way), 1e-4), 0.0, 1.0);
        let reach_ft = 2.5 * max(stir.z, more.z);
        if dot(off, off) > reach_ft * reach_ft {
            continue;
        }
        let reach = exp(-dot(off, off) / (stir.z * stir.z) * 2.0);
        if more.y > 0.5 {
            next -= stir.w * reach;
        } else {
            next = mix(next, -stir.w * reach, reach * 0.6);
        }
        let churns = exp(-dot(off, off) / (more.z * more.z) * 2.0);
        foam += more.x * churns * (STEP_S * 6.0);
        silt += more.w * churns * (STEP_S * 6.0);
    }
    foam = mix(foam, near.b * 0.25, 0.12);
    silt = mix(silt, near.a * 0.25, 0.12);
    foam *= mix(step.decay.z, step.decay.w, smoothstep(0.12, 0.45, foam));
    silt *= step.counts.y;
    // The shore throws the waves back; toward the window's edges they die away.
    if depth <= 0.01 {
        next = 0.0;
        foam *= 0.9;
        silt *= 0.9;
    }
    let edge = min(uv, 1.0 - uv);
    next *= smoothstep(0.0, 0.08, min(edge.x, edge.y));
    textureStore(next_field, point, vec4<f32>(clamp(next, -3.0, 3.0), h, clamp(foam, 0.0, 1.0), clamp(silt, 0.0, 1.0)));
}
