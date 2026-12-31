// Community Patch 4's waterfalls as beta 0.53 hotfix 3 builds them (OpenMTM2 src/render/waterfalls.js `VERTEX`,
// `FRAGMENT`, render/waterfall-water.js `FALL_NOISE_GLSL`; docs/CP4_EXE_ANALYSIS.md 12 and 16): the renderer DLL's look 0
// (Original) and look 3 (Ice, a FREEZE fall in Snow). The draped water lifted off the ground and pulled toward the eye,
// the texture flowing down the sheet with a second layer, the ragged sides and foot from the DLL's value noise, the foam
// strip where the water lands (SPLASH), the back face faded by its air; then the scene's light and the fog.
#import omc::view::{view, fog_mix, view_depth}
#ifdef REALISTIC_SKY
#import omc::view::sky_round_uv
#else
#import omc::view::sky_turns
#endif
#import omc::light::tone
#ifdef VOLUMETRIC
#import omc::fog::{fog_volume, fog_sky}
#endif

struct Fall {
    // The fall's anchor at the copy of the world nearest the eye (scene feet), w the shader's time (s).
    anchor: vec4<f32>,
    // x opacity, y crest speed (ft/s), z SPLASH, w ice.
    look: vec4<f32>,
    // x wfEdge / 100, y wfLift (ft), z wfDepthPull, w the texture's layer (the ripple's frame).
    tuning: vec4<f32>,
    // The scene's light on a matt face: the sun's (colour over pi), the way to the sun, the sky's and the ground's.
    sun: vec4<f32>,
    sun_way: vec4<f32>,
    sky: vec4<f32>,
    ground: vec4<f32>,
    // The enhanced look's water (render/waterfall-water.js `FALL_WATER_UNIFORMS`): the daylight on the water (w: the sky
    // is shown), the water's own colour (w: how far the dark weathers darken the horizon), the sun's light for the glint
    // (w: the fog's veil over the sky), the sky's cap and horizon, and the fall's roughFrom (`uRough`).
    daylight: vec4<f32>,
    scatter: vec4<f32>,
    glint: vec4<f32>,
    sky_cap: vec4<f32>,
    horizon: vec4<f32>,
    rough: vec4<f32>,
    // Normal-Water (waterfall-water.js `uWaterDetailAt`, the Reflective water's): on, the strength, the detail's clock,
    // the mask's period in feet. Off (x 0) without the Reflective water.
    detail: vec4<f32>,
};

@group(1) @binding(0) var<uniform> fall: Fall;
@group(1) @binding(1) var map: texture_2d_array<f32>;
@group(1) @binding(2) var map_sampler: sampler;
// The sky's art the enhanced look mirrors (water-common.js `skyAlongGlsl`).
@group(1) @binding(3) var sky_art: texture_2d_array<f32>;
@group(1) @binding(4) var sky_sampler: sampler;
// Normal-Water's detail normal and its mask over the world (the Reflective water's own, water_surface.rs), and their
// sampler.
@group(1) @binding(5) var water_detail: texture_2d<f32>;
@group(1) @binding(6) var water_mask: texture_2d<f32>;
@group(1) @binding(7) var detail_sampler: sampler;

struct In {
    @location(0) position: vec3<f32>,
    @location(1) flow: vec4<f32>,
    @location(2) sheet: vec4<f32>,
    @location(3) drop: f32,
    @location(4) normal: vec3<f32>,
    @location(5) path: f32,
};

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) flow: vec4<f32>,
    @location(1) sheet: vec3<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) anchored: vec2<f32>,
    @location(4) world: vec3<f32>,
    // The drop below the crest (ft) and the path from it (ft, 0 on the foam strip), for the enhanced look.
    @location(5) drop_path: vec2<f32>,
};

@vertex
fn vs_main(v: In) -> Out {
    // The game's axes in 1/256 ft from the anchor, to the scene's feet (z mirrored).
    let local = vec3<f32>(v.position.x, v.position.y, -v.position.z) / 256.0;
    let n = normalize(vec3<f32>(v.normal.x, v.normal.y, -v.normal.z));
    var world = fall.anchor.xyz + local;
    let eye = distance(world, view.eye.xyz);
    // Draped water (the sheet and the back face, not the foam), off the ground and toward the eye.
    let draped = (1.0 - v.flow.w) * step(0.5, abs(v.sheet.z - 1.0));
    let lift = select(n, -n, v.sheet.z > 1.5);
    world += lift * draped * (fall.tuning.y + 0.0005 * eye);
    world += normalize(view.eye.xyz - world) * draped * fall.tuning.z * eye;
    var o: Out;
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    o.flow = v.flow;
    o.sheet = v.sheet.xyz;
    o.normal = n;
    o.anchored = v.position.xz / 256.0;
    o.world = world;
    o.drop_path = vec2<f32>(v.drop, v.path);
    return o;
}

// The DLL's hash on an integer lattice and its value noise.
fn wf_hash_u(c: vec2<i32>) -> u32 {
    var h = (u32(c.x) * 0x8da6b343u) ^ (u32(c.y) * 0xd8163841u);
    h ^= h >> 13u;
    h *= 0x5bd1e995u;
    h ^= h >> 15u;
    return h;
}
fn wf_hash(cell: vec2<f32>) -> f32 {
    return f32(wf_hash_u(vec2<i32>(cell)) & 0xffffffu) / 16777215.0;
}
fn wf_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    return mix(mix(wf_hash(i), wf_hash(i + vec2<f32>(1.0, 0.0)), s.x), mix(wf_hash(i + vec2<f32>(0.0, 1.0)), wf_hash(i + vec2<f32>(1.0, 1.0)), s.x), s.y);
}
fn wf_octave(p: vec2<f32>, w: f32) -> f32 {
    return (wf_noise(p) - 0.5) * (1.0 - smoothstep(0.5, 1.0, w));
}
fn wf_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c < vec3<f32>(0.04045));
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    let u = in.flow.x;
    let tau = in.flow.y;
    let edge = in.sheet.x;
    let end = in.sheet.y;
    let kind = in.sheet.z;
    let ice = fall.look.w > 0.5;
    let time = select(fall.anchor.w, 0.0, ice);
    let flow = (tau - time) * fall.look.y;
    // The ice's fbm reads each octave faded as its cells shrink under a pixel (derivatives in uniform control flow).
    let fp = vec2<f32>(u / 1.5, flow / 16.0);
    let fw = fwidth(fp);
    let fbm = 0.5 + 0.55 * wf_octave(fp, max(fw.x, fw.y)) + 0.30 * wf_octave(2.03 * fp + vec2<f32>(17.1, 3.7), 2.03 * max(fw.x, fw.y))
        + 0.15 * wf_octave(4.11 * fp + vec2<f32>(5.3, 31.7), 4.11 * max(fw.x, fw.y));
    let foam_c = textureSample(map, map_sampler, in.anchored / 16.0 + vec2<f32>(0.0, time * 0.03), u32(fall.tuning.w)).rgb;
    let c = textureSample(map, map_sampler, vec2<f32>(u / 16.0, flow / 16.0), u32(fall.tuning.w)).rgb;
    let c2 = textureSample(map, map_sampler, vec2<f32>(u / 21.92 + 0.31, (tau * fall.look.y - time * fall.look.y * 0.85) / 21.92 + 0.17), u32(fall.tuning.w)).rgb;
    let back = kind > 1.5;
    let back_alpha = select(1.0, clamp(in.flow.w, 0.0, 1.0), back);
    var colour: vec4<f32>;
    if abs(kind - 1.0) < 0.5 {
        // The foam strip where the water lands: only with SPLASH, never on ice.
        if fall.look.z < 0.5 || ice {
            discard;
        }
        colour = vec4<f32>(clamp(foam_c * 1.6 + 0.12, vec3<f32>(0.0), vec3<f32>(1.0)), fall.look.x * clamp(end * 1.5, 0.0, 1.0));
    } else {
        // Ragged sides and a ragged foot.
        let ns = 0.65 * wf_noise(vec2<f32>(u / 0.8, flow / 4.0)) + 0.35 * wf_noise(vec2<f32>(u / 0.35 + 3.1, flow / 1.7));
        let nf = 0.6 * wf_noise(vec2<f32>(u / 1.3 + 7.3, flow / 3.0)) + 0.4 * wf_noise(vec2<f32>(u / 0.5 + 1.7, flow / 1.4));
        let mask = smoothstep(0.0, 0.25, sqrt(edge) * 1.1 + 0.08 - fall.tuning.x * (0.15 + 0.75 * ns)) * smoothstep(0.0, 0.3, end + 0.15 - 0.65 * nf);
        if ice {
            let l = dot(c, vec3<f32>(0.30, 0.59, 0.11));
            let g = clamp(0.5 + (l - 0.35) * 2.5, 0.0, 1.0);
            colour = vec4<f32>(mix(vec3<f32>(0.62, 0.72, 0.80), vec3<f32>(0.84, 0.90, 0.95), g) * (0.82 + 0.36 * fbm), mask);
        } else {
            colour = vec4<f32>(mix(c, c2, 0.3) * select(1.0, 0.6, back), fall.look.x * mask);
        }
    }
    colour.a *= back_alpha;
    if colour.a < 0.004 {
        discard;
    }
    let n = normalize(in.normal);
    let light = mix(fall.ground.rgb, fall.sky.rgb, n.y * 0.5 + 0.5) + fall.sun.rgb * max(dot(n, fall.sun_way.xyz), 0.0);
    let rgb = tone(wf_linear(colour.rgb) * light);
#ifdef VOLUMETRIC
    return vec4<f32>(fog_volume(rgb, in.world, view_depth(in.world), in.clip.xy), colour.a);
#else
    return vec4<f32>(fog_mix(rgb, view_depth(in.world)), colour.a);
#endif
}

// ---- The enhanced look (render/waterfall-water.js `FALL_WATER_FRAGMENT`): built on OpenMTM2's water, with hotfix 3's
// whitewater at the renderer DLL's defaults (game/waterfalls.js `FALL_WHITEWATER`) and OpenMTM2's own numbers
// (`FALL_WATER_LOOK`). Normal-Water on the sheet is not drawn here (see PARITY.md).

const WW_WALL: f32 = 0.22;
const WW_CELL_A: f32 = 1.0;
const WW_ANISO: f32 = 3.5;
const WW_CELL_B: f32 = 0.8;
const WW_FROTH_MEAN: f32 = 0.577;
const WW_CELL_AMP: f32 = 1.2;
const WW_DENSITY_AMP: f32 = 1.3;
const WW_FLOW_CYCLE_S: f32 = 0.8;
const WW_LIP_BLEND_FT: f32 = 4.0;
const WW_BREAKUP: f32 = 1.0;
const WW_DEPTH_SCALE: f32 = 1.0;
const WW_CALM_SPEED: f32 = 4.0;
const WW_ROUGH_SPEED: f32 = 16.0;
const WW_FOAM: f32 = 1.0;
const WW_DROP_FROM_FT: f32 = 27.0;
const WW_DROP_OVER_FT: f32 = 30.0;
const WW_SPEED_OVER_FT: f32 = 20.0;
const WW_WHITE: f32 = 1.0;
const WW_SOFT: f32 = 0.22;
const WW_FOAM_AMBIENT: f32 = 0.65;
const WW_FOAM_ALPHA: f32 = 0.95;
const WW_GAP_AER: f32 = 0.25;
const WW_GAP_CLEAR: f32 = 0.25;
const WW_WHITE_RGB: vec3<f32> = vec3<f32>(0.86, 0.9, 0.94);
const OWN_RIPPLE_SLOPE: f32 = 0.05;
const OWN_RIPPLE_FT: f32 = 2.4;
const OWN_RIPPLE_STRETCH: f32 = 3.0;
const OWN_ROUGH_CALM: f32 = 0.003;
const OWN_ROUGH_CHURNED: f32 = 0.03;
const OWN_CHURN_MILK: f32 = 0.65;
const OWN_CHURN_HIDES: f32 = 0.55;
const OWN_BELOW_DARK: f32 = 0.55;
const OWN_GLINT_ROUGH: f32 = 0.35;
// game/water.js `WATER_TAKES`, `WATER_GLINT`.
const WATER_TAKES: vec3<f32> = vec3<f32>(0.42, 0.115, 0.08);
const GLINT_MOST: f32 = 1.2;
const GLINT_GRAZING: f32 = 0.15;

fn ww_sat(a: f32) -> f32 {
    return clamp(a, 0.0, 1.0);
}
fn ww_lum(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.30, 0.59, 0.11));
}
// The sky a ray off the sheet meets (water-common.js `skyAlongGlsl`, as water_common.wgsl `sky_along`).
fn ww_sky_along(way: vec3<f32>, blur: f32) -> vec3<f32> {
    if fall.daylight.w < 0.5 {
        return fall.horizon.rgb;
    }
#ifdef REALISTIC_SKY
    var shown = textureSampleLevel(sky_art, sky_sampler, sky_round_uv(way, blur), 0, blur).rgb;
#else
    let elevation = max(asin(clamp(way.y, 0.0, 1.0)), 0.07);
    let around = atan2(way.x, -way.z) / 6.2831853;
    let uv = vec2<f32>(around * sky_turns(textureDimensions(sky_art)), (254.0 - 252.0 * clamp(elevation / 1.1780972, 0.0, 1.0)) / 256.0);
    var shown = mix(textureSampleLevel(sky_art, sky_sampler, uv, 0, blur).rgb, fall.sky_cap.rgb, smoothstep(1.0, 1.178, elevation));
#endif
    shown = mix(shown, fall.horizon.rgb, fall.scatter.w * (1.0 - smoothstep(0.0, 0.22, way.y)));
#ifdef VOLUMETRIC
    return fog_sky(shown, view.eye.xyz + way * 1000.0);
#else
    return mix(shown, fall.horizon.rgb, 1.0 - exp(-min(fall.glint.w / max(way.y, 1e-3), 60.0)));
#endif
}
// The value noise faded to its mean as its cells shrink under a pixel (`fw` the footprint in cells), and the fbm so faded.
fn ww_noise_f(p: vec2<f32>, fw: vec2<f32>) -> f32 {
    return 0.5 + (wf_noise(p) - 0.5) * ww_sat(1.5 - max(fw.x, fw.y));
}
fn ww_fbm_f(p: vec2<f32>, fw: vec2<f32>) -> f32 {
    return ww_sat(0.5 + 0.55 * (ww_noise_f(p, fw) - 0.5) + 0.30 * (ww_noise_f(2.03 * p + vec2<f32>(17.1, 3.7), 2.03 * fw) - 0.5)
        + 0.15 * (ww_noise_f(4.11 * p + vec2<f32>(5.3, 31.7), 4.11 * fw) - 0.5));
}
// The sheet's outline: x the side noise, y the foot's.
fn ww_mask_noise(q: vec2<f32>, fq: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(
        0.65 * ww_noise_f(vec2<f32>(q.x / 0.8, q.y / 4.0), fq / vec2<f32>(0.8, 4.0)) + 0.35 * ww_noise_f(vec2<f32>(q.x / 0.35 + 3.1, q.y / 1.7), fq / vec2<f32>(0.35, 1.7)),
        0.6 * ww_noise_f(vec2<f32>(q.x / 1.3 + 7.3, q.y / 3.0), fq / vec2<f32>(1.3, 3.0)) + 0.4 * ww_noise_f(vec2<f32>(q.x / 0.5 + 1.7, q.y / 1.4), fq / vec2<f32>(0.5, 1.4)));
}
// Ragged sides, deeper with `fray`, and a ragged foot.
fn ww_mask(n: vec2<f32>, edge: f32, end: f32, fray: f32) -> f32 {
    return smoothstep(0.0, 0.25, sqrt(ww_sat(edge)) * 1.1 + 0.08 - fall.tuning.x * (0.15 + 0.75 * n.x) * (1.0 + fray)) * smoothstep(0.0, 0.3, end + 0.15 - 0.65 * n.y);
}
// The flow map's two layers of one noise by their weights, its spread kept.
fn ww_mix2(a: f32, b: f32, w: f32) -> f32 {
    let w2 = 1.0 - w;
    return ww_sat(0.5 + (w * (a - 0.5) + w2 * (b - 0.5)) * inverseSqrt(w * w + w2 * w2));
}
// Worley cells on the hash: the nearest and the next nearest feature point.
fn ww_cells(p: vec2<f32>) -> vec2<f32> {
    let ip = floor(p);
    let f = p - ip;
    let c = vec2<i32>(ip);
    var d1 = 8.0;
    var d2 = 8.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let h = wf_hash_u(c + vec2<i32>(x, y));
            let r = vec2<f32>(f32(x), f32(y)) + vec2<f32>(f32(h & 0xffffu), f32(h >> 16u)) * (0.8 / 65535.0) + 0.1 - f;
            let d = dot(r, r);
            if d < d1 {
                d2 = d1;
                d1 = d;
            } else if d < d2 {
                d2 = d;
            }
        }
    }
    return sqrt(vec2<f32>(d1, d2));
}
fn ww_froth(f: vec2<f32>) -> f32 {
    return max(0.30 + 0.40 * smoothstep(0.05, 0.70, f.x), 1.0 - smoothstep(0.0, WW_WALL, f.y - f.x));
}
fn ww_foam_density(q: vec2<f32>, fq: vec2<f32>, an: f32, det: f32) -> f32 {
    let size_a = vec2<f32>(WW_CELL_A, WW_CELL_A * WW_ANISO);
    let fa = det * ww_sat(1.6 - 2.0 * max(fq.x / size_a.x, fq.y / size_a.y));
    let fb = det * ww_sat(1.6 - 2.0 * max(fq.x, fq.y) / WW_CELL_B);
    var ca = WW_FROTH_MEAN;
    var cb = WW_FROTH_MEAN;
    if fa > 0.0 {
        ca = mix(WW_FROTH_MEAN, ww_froth(ww_cells(q / size_a)), fa);
    }
    if fb > 0.0 {
        cb = mix(WW_FROTH_MEAN, ww_froth(ww_cells(q / WW_CELL_B + vec2<f32>(7.31, 2.17))), fb);
    }
    let cells = mix(cb, ca, mix(0.15, 0.85, an));
    let density_ft = vec2<f32>(3.5, 8.0);
    let broad = ww_fbm_f(q / density_ft + vec2<f32>(23.1, 11.9), fq / density_ft);
    return ww_sat(0.5 + WW_CELL_AMP * (cells - WW_FROTH_MEAN) + WW_DENSITY_AMP * (broad - 0.5));
}

@fragment
fn fs_water(in: Out) -> @location(0) vec4<f32> {
    let u = in.flow.x;
    let tau = in.flow.y;
    let speed = in.flow.z;
    let air = ww_sat(in.flow.w);
    let edge = in.sheet.x;
    let end = ww_sat(in.sheet.y);
    let kind = in.sheet.z;
    let drop = in.drop_path.x;
    let path = in.drop_path.y;
    let foam = abs(kind - 1.0) < 0.5;
    let back = kind > 1.5;
    let t = fall.anchor.w;
    let spd = fall.look.y;
    let flow = (tau - t) * spd;
    let v = max(speed, 0.5);
    let layer = u32(fall.tuning.w);

    // Every derivative and every implicit texture read here, where every point of the fall takes them.
    let qo = vec2<f32>(u, flow);
    let dqx = dpdx(qo);
    let dqy = dpdy(qo);
    let fqo = abs(dqx) + abs(dqy);
    let ft_per_pixel = max(length(dqx), length(dqy));
    // The flow map (16.7.2): two layers carried down at the local speed through a cycle, jumping back while unseen.
    let va = max(speed, max(spd, 1.0));
    let cycles = max(floor(600.0 / WW_FLOW_CYCLE_S + 0.5), 1.0);
    let cycle_s = 600.0 / cycles;
    let phase = t / cycle_s;
    let p1 = fract(phase);
    let p2 = fract(phase + 0.5);
    let w1 = 1.0 - abs(2.0 * p1 - 1.0);
    var cy1 = floor(phase);
    var cy2 = floor(phase + 0.5);
    cy1 -= cycles * floor(cy1 / cycles);
    cy2 -= cycles * floor(cy2 / cycles);
    let q1 = vec2<f32>(u, path - va * cycle_s * p1) + fract(cy1 * vec2<f32>(0.6180340, 0.7548777)) * vec2<f32>(37.0, 91.0);
    let q2 = vec2<f32>(u, path - va * cycle_s * p2) + fract(cy2 * vec2<f32>(0.6180340, 0.7548777) + vec2<f32>(0.5, 0.25)) * vec2<f32>(37.0, 91.0);
    let fq = fwidth(q1);
    let dpx = dpdx(in.world);
    let dpy = dpdy(in.world);
    // Normal-Water on the sheet (16.7.5): two layers of the detail in the sheet's own (u, flow) feet, their clocks snapped
    // so the 600 s wrap is a whole number of repeats; the mask over the world at the point's own place, as the lakes
    // read it.
    let s_a = floor(600.0 * spd / 48.0 + 0.5) * (48.0 / 600.0);
    let s_b = floor(600.0 * spd / 89.0 + 0.5) * (89.0 / 600.0);
    let detail_a = vec2<f32>(u / 64.0, (tau * spd - t * s_a) / 48.0);
    let detail_b = vec2<f32>(u / 118.72 + 0.37, (tau * spd - t * s_b) / 89.0 + 0.61);
    let detail_ax = dpdx(detail_a);
    let detail_ay = dpdy(detail_a);
    let detail_bx = dpdx(detail_b);
    let detail_by = dpdy(detail_b);
    let at = vec2<f32>(in.world.x, -in.world.z);
    let atx = dpdx(at);
    let aty = dpdy(at);
    // The foam strip's two layers of the fall's texture drifting apart, and the texture's mean (its smallest picture).
    let strip_a = in.anchored / 12.0 + vec2<f32>(0.04, 0.02) * t;
    let strip_b = in.anchored / 8.5 + vec2<f32>(0.50, 0.30) + vec2<f32>(-0.03, 0.035) * t;
    let lum_a = ww_lum(textureSample(map, map_sampler, strip_a, layer).rgb);
    let lum_b = ww_lum(textureSample(map, map_sampler, strip_b, layer).rgb);
    let lum_mean = ww_lum(textureSampleLevel(map, map_sampler, strip_a, layer, 16.0).rgb);

    // The splash off: no foam strip (12.0.1).
    if foam && fall.look.z < 0.5 {
        discard;
    }
    let eye = normalize(view.eye.xyz - in.world);
    var n = select(eye, normalize(in.normal), dot(in.normal, in.normal) > 1e-12);
    if dot(n, eye) < 0.0 {
        n = -n;
    }
    let sun = fall.sun_way.xyz;
    let half_lambert = ww_sat(dot(n, sun) * 0.5 + 0.5);
    let foam_light = WW_WHITE_RGB * fall.daylight.rgb * (WW_FOAM_AMBIENT + (1.0 - WW_FOAM_AMBIENT) * half_lambert * half_lambert);
    let churned_water = vec3<f32>(0.3, 0.42, 0.41) * fall.daylight.rgb;
    var colour: vec3<f32>;
    var alpha: f32;
    var glint = vec3<f32>(0.0);

    if foam {
        let sf = ww_sat(0.5 + 3.0 * (0.55 * (lum_a - lum_mean) + 0.45 * (lum_b - lum_mean)));
        colour = mix(churned_water, foam_light, ww_sat(0.35 + 0.65 * sf));
        alpha = fall.look.x * ww_sat(WW_FOAM * pow(end, 0.6) * (0.30 + 0.70 * sf)) * mix(0.6, 1.0, edge);
    } else {
        let lip = ww_sat(path / WW_LIP_BLEND_FT);
        let brk = ww_sat(WW_BREAKUP * smoothstep(15.0, 100.0, drop) * smoothstep(0.0, 1.0, air));
        let fmx = smoothstep(2.0, 12.0, drop);
        let m1 = ww_mask_noise(q1, fq);
        let m2 = ww_mask_noise(q2, fq);
        let outline = mix(ww_mask_noise(qo, fqo), vec2<f32>(ww_mix2(m1.x, m2.x, w1), ww_mix2(m1.y, m2.y, w1)), fmx);
        let side_noise = mix(ww_noise_f(qo / vec2<f32>(0.8, 4.0), fqo / vec2<f32>(0.8, 4.0)),
            ww_mix2(ww_noise_f(q1 / vec2<f32>(0.8, 4.0), fq / vec2<f32>(0.8, 4.0)), ww_noise_f(q2 / vec2<f32>(0.8, 4.0), fq / vec2<f32>(0.8, 4.0)), w1), fmx);
        let side_k = ww_sat(sqrt(ww_sat(edge)) * 1.3 - 0.35 * fall.tuning.x * (1.0 + 0.6 * brk) * side_noise);
        let clumps = mix(ww_noise_f(qo / vec2<f32>(5.0, 6.0) + vec2<f32>(13.7, 5.1), fqo / vec2<f32>(5.0, 6.0)),
            ww_mix2(ww_noise_f(q1 / vec2<f32>(5.0, 6.0) + vec2<f32>(13.7, 5.1), fq / vec2<f32>(5.0, 6.0)), ww_noise_f(q2 / vec2<f32>(5.0, 6.0) + vec2<f32>(13.7, 5.1), fq / vec2<f32>(5.0, 6.0)), w1), fmx);

        // The water: the sheet as thick as the engine has it, seen through along the eye's line; churned milky.
        let v0 = max(spd, 0.5);
        let thick_ft = max(0.05, v0 * v0 / 32.0 * WW_DEPTH_SCALE * v0 / v) * side_k;
        let churn = smoothstep(WW_CALM_SPEED, WW_ROUGH_SPEED, v) * lip;
        let passes = exp(-WATER_TAKES * thick_ft / max(dot(eye, n), 0.2));
        var hides = 1.0 - dot(passes, vec3<f32>(0.2126, 0.7152, 0.0722));
        var body = fall.scatter.rgb * fall.daylight.rgb * (1.0 - passes) / max(hides, 1e-3);
        body = mix(body, churned_water, churn * OWN_CHURN_MILK);
        hides = max(hides, churn * OWN_CHURN_HIDES);
        var water = body;
        var water_alpha = hides;
        if !back {
            // Ripples riding down with the water; what they would tip below a pixel is roughness.
            let ripple_seen = 1.0 - smoothstep(0.6, 2.4, ft_per_pixel);
            let rq = vec2<f32>(u, flow / OWN_RIPPLE_STRETCH) * (6.2831853 / OWN_RIPPLE_FT);
            let k1 = vec2<f32>(0.80, 0.60);
            let k2 = vec2<f32>(-0.55, 0.835);
            let k3 = vec2<f32>(0.28, -0.96);
            let ripple = cos(dot(k1, rq)) * k1 + 0.6 * cos(dot(k2, rq) * 1.7 + 1.3) * k2 + 0.35 * cos(dot(k3, rq) * 2.9 + 2.1) * k3;
            let ripple_gain = OWN_RIPPLE_SLOPE * mix(0.5, 1.0, churn);
            var slope = ripple * vec2<f32>(1.0, 1.0 / OWN_RIPPLE_STRETCH) * ripple_gain * ripple_seen;
            let rough = mix(OWN_ROUGH_CALM, OWN_ROUGH_CHURNED, churn) + ripple_gain * ripple_gain * (1.0 - ripple_seen * ripple_seen);
            // Normal-Water (16.7.5): 0.02 a layer, 1 + 4 x the mask, faded where a point covers 1.5 to 5 ft and with the
            // fog.
            var detail = vec2<f32>(0.0);
            if fall.detail.x > 0.5 {
                let detail_seen = 1.0 - smoothstep(view.fog.x, view.fog.y, view_depth(in.world)) * view.fog.z;
                let detail_lod = 1.0 - smoothstep(1.5, 5.0, ft_per_pixel);
                if detail_seen > 0.0 && detail_lod > 0.0 {
                    let w = fall.detail.w;
                    let mk = textureSampleGrad(water_mask, detail_sampler, at / w, atx / w, aty / w).r;
                    let n_a = textureSampleGrad(water_detail, detail_sampler, detail_a, detail_ax, detail_ay).rg * 2.0 - 1.0;
                    let n_b = textureSampleGrad(water_detail, detail_sampler, detail_b, detail_bx, detail_by).rg * 2.0 - 1.0;
                    detail = -(n_a + n_b) * (0.02 * (1.0 + 4.0 * mk) * detail_lod * detail_seen * fall.detail.y);
                }
            }
            slope += detail;
            // The sheet's ways across and along the flow on its surface, from the screen's derivatives.
            let r1 = cross(dpy, n);
            let r2 = cross(n, dpx);
            var across = r1 * dqx.x + r2 * dqy.x;
            var along = r1 * dqx.y + r2 * dqy.y;
            across -= n * dot(n, across);
            along -= n * dot(n, along);
            across = select(vec3<f32>(0.0), normalize(across), dot(across, across) > 1e-30);
            along = select(vec3<f32>(0.0), normalize(along), dot(along, along) > 1e-30);
            let face = normalize(n - slope.x * across - slope.y * along);
            // What it mirrors leans with the detail half as much again, as on the lakes.
            let mirror_face = normalize(n - (slope.x + 1.5 * detail.x) * across - (slope.y + 1.5 * detail.y) * along);
            let glance = 0.02 + 0.98 * pow(1.0 - ww_sat(dot(eye, face)), 5.0);
            let mirror_way = reflect(-eye, mirror_face);
            let spread = 2.0 * sqrt(0.5 * rough);
            let mirrored = ww_sky_along(vec3<f32>(mirror_way.x, abs(mirror_way.y), mirror_way.z), log2(max(1.0, spread * 700.0))) * (1.0 - OWN_BELOW_DARK * smoothstep(0.0, 0.5, -mirror_way.y));
            // The sun's glint, as the lake's facets give it, only from the side the sun is on.
            let toward = normalize(eye + sun);
            let cos_h = max(dot(toward, face), 0.05);
            let tan2 = (1.0 - cos_h * cos_h) / (cos_h * cos_h);
            let sigma2 = 0.5 * rough;
            let facets = exp(-tan2 / (2.0 * sigma2)) / (6.2831853 * sigma2);
            let sends = 0.02 + 0.98 * pow(1.0 - max(dot(eye, toward), 0.0), 5.0);
            let shine = facets * sends / (4.0 * max(dot(eye, face), GLINT_GRAZING) * pow(cos_h, 4.0));
            glint = fall.glint.rgb * min(shine, GLINT_MOST) * step(0.0, dot(n, sun)) * mix(1.0, OWN_GLINT_ROUGH, churn);
            water_alpha = 1.0 - (1.0 - glance) * (1.0 - hides);
            // The detail's light and dark facets.
            let detail_shade = clamp(1.0 + 2.4 * dot(detail, vec2<f32>(0.6, 0.8)), 0.7, 1.3);
            water = (mirrored * glance + (1.0 - glance) * hides * body) * detail_shade / max(water_alpha, 1e-3);
        }

        // The whitewater (16.7.2): W from the drop and the speed past roughFrom, and the impact; none on the lip.
        let w = ww_sat((fall.rough.y * max(ww_sat((drop - WW_DROP_FROM_FT) / WW_DROP_OVER_FT) * air, ww_sat((v - fall.rough.x) / WW_SPEED_OVER_FT)) * 0.9
            + (1.0 - smoothstep(0.0, 0.5, end)) * 0.85) * WW_WHITE) * lip;
        let an = ww_sat(max(air, smoothstep(10.0, 35.0, v))) * smoothstep(0.0, 0.5, end);
        var density = 0.5;
        var froth = 0.0;
        if w > 0.001 {
            let cells = select(1.0, 0.0, back);
            var d0 = 0.5;
            var d1 = 0.5;
            var d2 = 0.5;
            if fmx > 0.0 && w1 > 0.001 {
                d1 = ww_foam_density(q1, fq, an, cells);
            }
            if fmx > 0.0 && w1 < 0.999 {
                d2 = ww_foam_density(q2, fq, an, cells);
            }
            if fmx < 1.0 {
                d0 = ww_foam_density(qo, fqo, an, cells);
            }
            density = ww_sat(mix(d0, ww_mix2(d1, d2, w1), fmx) + 0.6 * brk * (clumps - 0.5));
            let soft = WW_SOFT * select(1.0, 1.6, back);
            froth = smoothstep(1.0 - w - soft, 1.0 - w + soft, density) * ww_sat(w * 4.0) * ww_sat(side_k * 1.5) * select(1.0, 0.7, back);
        }
        let foam_colour = foam_light * mix(vec3<f32>(0.84, 0.92, 1.0), vec3<f32>(1.0), smoothstep(0.15, 0.85, froth)) * (0.90 + 0.14 * density);
        let aer = ww_sat(w * 1.25) * ww_sat(side_k * 1.5) * select(1.0, 0.5, back);
        let gap = mix(water, foam_colour * vec3<f32>(0.80, 0.90, 0.96), WW_GAP_AER * aer);
        colour = mix(gap, foam_colour, froth);
        let outline_mask = ww_mask(outline, edge, end, 0.6 * brk);
        alpha = fall.look.x * mix(water_alpha * (1.0 - WW_GAP_CLEAR * aer), max(water_alpha, WW_FOAM_ALPHA), froth) * outline_mask;
        alpha *= 1.0 - 0.4 * brk * (1.0 - 0.75 * froth);
        // The dry foot: water stopping on flat ground after a drop fades out.
        var foot = (1.0 - air) * smoothstep(0.985, 0.998, abs(n.y)) * smoothstep(8.0, 20.0, drop) * smoothstep(0.15, 0.7, tau - sqrt(max(drop, 0.0) / 16.0));
        foot *= 1.0 - smoothstep(3.0, 8.0, v);
        alpha *= 1.0 - smoothstep(0.0, 1.0, foot * (1.0 + 0.6 * (clumps - 0.5)));
        glint *= (1.0 - froth) * fall.look.x * outline_mask;
    }
    // The slab's back face fades by its air (16.7.3); it has no glint.
    alpha *= select(1.0, air, back);
    let shown = max(alpha, ww_sat(dot(glint, vec3<f32>(0.2126, 0.7152, 0.0722))));
    if shown < 0.004 {
        discard;
    }
    let rgb = tone((colour * alpha + glint) / shown);
#ifdef VOLUMETRIC
    return vec4<f32>(fog_volume(rgb, in.world, view_depth(in.world), in.clip.xy), shown);
#else
    return vec4<f32>(fog_mix(rgb, view_depth(in.world)), shown);
#endif
}
