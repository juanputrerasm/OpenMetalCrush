// The ground under the water as its bed (OpenMTM2 src/render/water-surface.js `BED`, `dressBed`; game/water.js
// `WATER_BED`), with "Reflective water": the ground's colour before its baked shade (three.js `color_fragment`) darkened
// and blued by the water over it, light dancing on it in the shallows (none under ice), what comes back up to an eye
// over the water losing its red along the eye's bent line, and the ground just over the waterline wet. The ground's
// shader (ground.wgsl) calls `bed_dress` under WATER_BED; its numbers are group 2 (water.rs `Bed`). The same group
// carries the ripples' field (water_ripples.rs) for the puddles (ground-surface.js `GFX_RIPPLES`): `ripples_at`.
#define_import_path omc::water_bed
#import omc::view::view

struct Bed {
    // The water's level now, the clock, 1 where the water is open (0 frozen), unused.
    at: vec4<f32>,
    // The ripples' field: its corner on the map (feet), 1 / its width (feet), whether it runs (`uRippleAt`).
    ripple_at: vec4<f32>,
    // "Realistic water" (OMC's own, `WATER_BED_REAL`): the waves' light on the bed laid at the waves' two finest sizes,
    // each its way on the map, 1 / its size (feet) and how far through its loop (water_surface.rs `caustic_frame`); the
    // way the sun's light runs down through the water (scene), w how strongly it falls (the sun, the weather, the wind).
    caustic_fine: vec4<f32>,
    caustic_broad: vec4<f32>,
    sun_down: vec4<f32>,
};

@group(2) @binding(0) var<uniform> bed: Bed;
@group(2) @binding(1) var bed_waves: texture_2d<f32>;
@group(2) @binding(2) var bed_sampler: sampler;
@group(2) @binding(3) var ripples: texture_2d<f32>;
@group(2) @binding(4) var ripple_sampler: sampler;
// The waves' light on the bed under each picture of their field (omc-rules `caustics`), repeating every way.
@group(2) @binding(5) var bed_caustics: texture_3d<f32>;
@group(2) @binding(6) var caustic_sampler: sampler;

// The field at map point `at` (`uRipples`): the water's height (feet), a step before, its foam, its silt, weighed out
// toward the window's edges; and the slope its waves give a puddle's face (x 4 / (2 texels), as ground-surface.js has
// it). Zero where it does not run or does not reach.
fn ripples_at(at: vec2<f32>) -> vec4<f32> {
    let uv = (at - bed.ripple_at.xy) * bed.ripple_at.z;
    if bed.ripple_at.w < 0.5 || any(uv <= vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) {
        return vec4<f32>(0.0);
    }
    let edge = min(uv, 1.0 - uv);
    return textureSampleLevel(ripples, ripple_sampler, uv, 0.0) * smoothstep(0.0, 0.1, min(edge.x, edge.y));
}

fn ripple_slope(at: vec2<f32>) -> vec2<f32> {
    let uv = (at - bed.ripple_at.xy) * bed.ripple_at.z;
    if bed.ripple_at.w < 0.5 || any(uv <= vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) {
        return vec2<f32>(0.0);
    }
    let edge = min(uv, 1.0 - uv);
    let t = vec2<f32>(0.001953125, 0.0);
    return vec2<f32>(
        textureSampleLevel(ripples, ripple_sampler, uv + t.xy, 0.0).r - textureSampleLevel(ripples, ripple_sampler, uv - t.xy, 0.0).r,
        textureSampleLevel(ripples, ripple_sampler, uv + t.yx, 0.0).r - textureSampleLevel(ripples, ripple_sampler, uv - t.yx, 0.0).r,
    ) * (3.3333 * smoothstep(0.0, 0.1, min(edge.x, edge.y)));
}

#ifdef WATER_BED_REAL
// The clearer water of "Realistic water" (water_real.wgsl `TAKES`).
const TAKES: vec3<f32> = vec3<f32>(0.3, 0.075, 0.055);

// The waves' light at map point `at` from the field laid as `c` says, as a share of its mean (0 to 4).
fn caustic_light(at: vec2<f32>, c: vec4<f32>, dx: vec2<f32>, dy: vec2<f32>) -> f32 {
    let across = vec2<f32>(-c.y, c.x);
    let p = vec2<f32>(dot(c.xy, at), dot(across, at)) * c.z;
    let gx = vec2<f32>(dot(c.xy, dx), dot(across, dx)) * c.z;
    let gy = vec2<f32>(dot(c.xy, dy), dot(across, dy)) * c.z;
    return textureSampleGrad(bed_caustics, caustic_sampler, vec3<f32>(p, c.w), vec3<f32>(gx, 0.0), vec3<f32>(gy, 0.0)).r * 4.0;
}
#else
const TAKES: vec3<f32> = vec3<f32>(0.42, 0.115, 0.08);
#endif

// `albedo` at `world`, the derivatives of the world point `wx`, `wy` for the waves' noise.
fn bed_dress(albedo: vec3<f32>, world: vec3<f32>, wx: vec3<f32>, wy: vec3<f32>) -> vec3<f32> {
    let deep = bed.at.x - world.y;
    if deep <= -0.7 {
        return albedo;
    }
    var c = albedo;
    let under = smoothstep(0.0, 0.3, deep);
    // Wet from the water, just over the waterline.
    c *= 1.0 - 0.28 * smoothstep(-0.7, 0.0, deep) * mix(1.0, 0.5, under);
    // Light dancing on the bed where the water is shallow.
    let at = vec2<f32>(world.x, -world.z);
    let dx = vec2<f32>(wx.x, -wx.z);
    let dy = vec2<f32>(wy.x, -wy.z);
#ifdef WATER_BED_REAL
    // The waves' light: read where the sun's light reaching this point came in through the surface, from the finest
    // waves' field under a little water and the next size's deeper, as sharp as each is there; none under ice.
    let down = bed.sun_down.xyz;
    let entry = world.xz - down.xz * (max(deep, 0.0) / max(-down.y, 0.3));
    let at_entry = vec2<f32>(entry.x, -entry.y);
    let fine = caustic_light(at_entry, bed.caustic_fine, dx, dy);
    let broad = caustic_light(at_entry, bed.caustic_broad, dx, dy);
    let focus = mix(fine, broad, smoothstep(1.2, 5.0, deep));
    let falls = bed.sun_down.w * bed.at.z * smoothstep(0.05, 0.9, deep) * (1.0 - smoothstep(7.0, 16.0, deep));
    let dance = mix(1.0, 0.45 + 0.55 * focus, falls);
#else
    let t = bed.at.y;
    let lace = textureSampleGrad(bed_waves, bed_sampler, at / 9.0 + t * vec2<f32>(0.031, 0.017), dx / 9.0, dy / 9.0).b
        * textureSampleGrad(bed_waves, bed_sampler, at / 6.1 - t * vec2<f32>(0.019, 0.027), dx / 6.1, dy / 6.1).b;
    let dance = 1.0 + 0.5 * (smoothstep(0.2, 0.34, lace) * 2.0 - 0.8) * bed.at.z * (1.0 - smoothstep(0.0, 9.0, deep));
#endif
    // The light that reaches it has come down through the water over it.
    var lit = exp(-TAKES * max(deep, 0.0)) * dance;
    // And what comes back up to an eye over the water passes through the water on the eye's bent line.
    if view.eye.y > bed.at.x {
        let sine = clamp(normalize(view.eye.xyz - world).y, 0.0, 1.0);
        let up = exp(-TAKES * max(deep, 0.0) / sqrt(1.0 - (1.0 - sine * sine) / (1.333 * 1.333)));
        lit *= up / max(dot(up, vec3<f32>(0.2126, 0.7152, 0.0722)), 1e-3);
    }
    return c * mix(vec3<f32>(1.0), lit, under);
}
