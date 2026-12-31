// The realistic sky and its clouds (docs/SKY.md; OpenMetalCrush's own, not in OpenMTM2): the air's colour along a way
// (`air`, as omc-rules `sky::air_radiance` sums it), the cloud layer's density (`cloud_density`) and the march through
// it (`march_clouds`), shared by the sky's passes (sky_passes.wgsl) and its dome (sky_dome.wgsl). Its uniform and
// noises are group 1 of each of those pipelines (real_sky.rs `RealSky`).
#define_import_path omc::sky_model

struct SkyParams {
    // The way to the sun (scene axes, y up); w 1 where it is the moon (Night).
    sun: vec4<f32>,
    // The sun's (or the moon's) light at the top of the air, as the sky is drawn (times the exposure); w the exposure.
    sun_light: vec4<f32>,
    // x how hazy the air is (aerosols against a clear day's), y how much of the stars shows, z the race's clock,
    // seconds, w the frame (the march's noise).
    air: vec4<f32>,
    // The cloud layer: x its base, y its top, feet over the ground (`wind.y`); z how much of the sky it covers; w how
    // much a deck it is rather than heaps.
    layer: vec4<f32>,
    // x its thickness (light lost a foot at full density), y its heaps' size across, feet, z how much the fine noise
    // eats their edges, w how much of the sky's light reaches into it.
    cloud: vec4<f32>,
    // xz how far the wind has carried the clouds, feet; y the ground the layer's heights are over (scene y); w how dark
    // its underside is (a storm's).
    wind: vec4<f32>,
    // The light the clouds take: from the sky above, from the ground below, the sun's where they are (each as drawn);
    // the sky's colour at the horizon, w how far off things fade into it by half, feet.
    light_above: vec4<f32>,
    light_below: vec4<f32>,
    light_sun: vec4<f32>,
    horizon: vec4<f32>,
    // The sun's light at the eye (through all the air), as drawn: its disc's colour; w the disc's half width, radians.
    disc: vec4<f32>,
    // The eye (scene feet); w the dome's radius, feet.
    eye: vec4<f32>,
    // The eye's turn and lens for the clouds' picture (unshifted), from the eye (not where it stands: real_sky.rs
    // `frame`), inverted; last frame's, for a point from this frame's eye, not inverted; and this frame's, not inverted
    // (the headset's eyes find their ways in the picture by it: sky_dome.wgsl `fs_both`).
    inv_view_proj: mat4x4<f32>,
    last_view_proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
    // x, y the clouds' picture, pixels; z, w the scene's.
    size: vec4<f32>,
    // The march: x its steps, y the steps toward the sun, z 1 with the fine noise, w how far it looks, feet.
    march: vec4<f32>,
    // x 1 where the clouds' picture starts again (no history: the first frame, a cut), y the share of this frame in the
    // gathered picture, z the steps of the sky's round picture, w 1 where there are clouds at all.
    gather: vec4<f32>,
    // x 1 where the picture is light (half floats, through the lens), 0 where it is the screen's encoding; y the moon's
    // lit share (0 new, 1 full); z the weather's heap size, feet; w how bright the sky is drawn (light_rig.rs
    // `real_sky_shade`: Dusk, Night and Pitch Black darker).
    misc: vec4<f32>,
    // x how bright the stars and the sun's or the moon's disc are drawn (light_rig.rs `real_sky_lights`: Night's sky
    // is darker than its stars, `real_sky_shade`).
    lights: vec4<f32>,
    // The track's own sky (omc-rules `ambience`): x 1 where it is drawn, in Clear weather; y 1 where it has colours of
    // its own, 0 where its picture alone lies over the air.
    track: vec4<f32>,
};

@group(1) @binding(0) var<uniform> sky: SkyParams;
// The clouds' noises (sky_noise.wgsl): their shapes (r: Perlin-Worley; g, b, a: Worley at three sizes), 128 texels a
// side, and the fine noise that eats their edges (r, g, b: Worley), 32.
@group(1) @binding(1) var shape_noise: texture_3d<f32>;
@group(1) @binding(2) var detail_noise: texture_3d<f32>;
@group(1) @binding(3) var repeat_sampler: sampler;
@group(1) @binding(4) var clamp_sampler: sampler;
// The air's colour for every way (sky_passes.wgsl `fs_air`), worked out each frame. Not in the group the air's own pass
// binds (it draws this picture), which reads none of it.
@group(1) @binding(5) var air_map: texture_2d<f32>;

// The track's own sky (omc-rules `ambience::ambient_sky`): its colours and its picture, a how much of each texel is the
// picture's.
@group(1) @binding(6) var track_sky: texture_2d_array<f32>;

const PI: f32 = 3.14159265;
// The air, as omc-rules `sky` (per kilometre).
const PLANET_KM: f32 = 6360.0;
const AIR_TOP_KM: f32 = 6460.0;
const RAYLEIGH: vec3<f32> = vec3<f32>(5.802e-3, 13.558e-3, 33.1e-3);
const RAYLEIGH_HEIGHT: f32 = 8.0;
const MIE_SCATTER: f32 = 3.996e-3;
const MIE_EXTINCTION: f32 = 4.44e-3;
const MIE_HEIGHT: f32 = 1.2;
const MIE_G: f32 = 0.8;
const OZONE: vec3<f32> = vec3<f32>(0.650e-3, 1.881e-3, 0.085e-3);
const EYE_KM: f32 = 0.2;
const MULTIPLE: f32 = 0.35;
// The planet's radius in feet, for the cloud layer's curve.
const PLANET_FT: f32 = 20866000.0;

fn sphere(o: vec3<f32>, d: vec3<f32>, r: f32) -> vec2<f32> {
    let b = dot(o, d);
    let c = dot(o, o) - r * r;
    let disc = b * b - c;
    if disc < 0.0 {
        return vec2<f32>(-1.0, -1.0);
    }
    let s = sqrt(disc);
    return vec2<f32>(-b - s, -b + s);
}

fn densities(h: f32) -> vec3<f32> {
    return vec3<f32>(exp(-h / RAYLEIGH_HEIGHT), exp(-h / MIE_HEIGHT), max(1.0 - abs(h - 25.0) / 15.0, 0.0));
}

fn extinction(d: vec3<f32>, haze: f32) -> vec3<f32> {
    return RAYLEIGH * d.x + vec3<f32>(MIE_EXTINCTION * haze * d.y) + OZONE * d.z;
}

// How much of the sunlight is left at `p` (km about the planet's centre) on its way from `to_sun`.
fn transmittance(p: vec3<f32>, to_sun: vec3<f32>, haze: f32) -> vec3<f32> {
    let ground = sphere(p, to_sun, PLANET_KM);
    if ground.x > 0.0 {
        return vec3<f32>(0.0);
    }
    let far = sphere(p, to_sun, AIR_TOP_KM).y;
    let dt = far / 8.0;
    var depth = vec3<f32>(0.0);
    for (var i = 0; i < 8; i++) {
        let q = p + to_sun * ((f32(i) + 0.5) * dt);
        depth += extinction(densities(length(q) - PLANET_KM), haze) * dt;
    }
    return exp(-depth);
}

fn rayleigh_phase(mu: f32) -> f32 {
    return 3.0 / (16.0 * PI) * (1.0 + mu * mu);
}

fn mie_phase(mu: f32, g: f32) -> f32 {
    let g2 = g * g;
    return 3.0 / (8.0 * PI) * ((1.0 - g2) * (1.0 + mu * mu)) / ((2.0 + g2) * pow(1.0 + g2 - 2.0 * g * mu, 1.5));
}

// The air's light along `dir` for sunlight of 1 at the top of the air (omc-rules `sky::air_radiance`).
fn air(dir: vec3<f32>, to_sun: vec3<f32>, haze: f32) -> vec3<f32> {
    let o = vec3<f32>(0.0, PLANET_KM + EYE_KM, 0.0);
    let top = sphere(o, dir, AIR_TOP_KM).y;
    let ground = sphere(o, dir, PLANET_KM);
    let end = select(top, ground.x, ground.x > 0.0);
    let mu = dot(dir, to_sun);
    let pr = rayleigh_phase(mu);
    let pm = mie_phase(mu, MIE_G);
    var seen = vec3<f32>(1.0);
    var sum = vec3<f32>(0.0);
    var t0 = 0.0;
    let steps = 24;
    for (var i = 0; i < steps; i++) {
        let f = (f32(i) + 1.0) / f32(steps);
        let t1 = end * f * f;
        let dt = t1 - t0;
        let p = o + dir * (0.5 * (t0 + t1));
        t0 = t1;
        let d = densities(length(p) - PLANET_KM);
        let sun = transmittance(p, to_sun, haze);
        let ext = extinction(d, haze);
        let scatter = RAYLEIGH * d.x * pr + vec3<f32>(MIE_SCATTER * haze * d.y * pm);
        let iso = (RAYLEIGH * d.x + vec3<f32>(MIE_SCATTER * haze * d.y)) / (4.0 * PI);
        let lit = sun * (scatter + MULTIPLE * iso);
        let step = exp(-ext * dt);
        sum += seen * lit * (1.0 - step) / max(ext, vec3<f32>(1e-9));
        seen *= step;
    }
    return sum;
}

// Where the air's picture holds the way `dir` (`fs_air`): its bearing across, and its height down from the top, the
// rows packed toward the horizon (Hillaire's), the lower half for the ways under it.
fn air_uv(dir: vec3<f32>) -> vec2<f32> {
    let around = atan2(dir.x, -dir.z) / (2.0 * PI);
    let e = asin(clamp(dir.y, -1.0, 1.0)) / (0.5 * PI);
    let v = 0.5 - 0.5 * sign(e) * sqrt(abs(e));
    return vec2<f32>(fract(around), v);
}

fn air_dir(uv: vec2<f32>) -> vec3<f32> {
    let a = uv.x * 2.0 * PI;
    let k = (0.5 - uv.y) * 2.0;
    let e = sign(k) * k * k * 0.5 * PI;
    return vec3<f32>(sin(a) * cos(e), sin(e), -cos(a) * cos(e));
}

// The track's own sky along `dir` (its rows from the horizon to 67.5 degrees up, as the painted dome's: sky.wgsl); a how
// much of it is the picture's.
fn track_seen(dir: vec3<f32>) -> vec4<f32> {
    let around = atan2(dir.x, -dir.z) / (2.0 * PI);
    let up = clamp(asin(clamp(dir.y, -1.0, 1.0)) / 1.1780972, 0.0, 1.0);
    // Four times round, or once (view.wgsl `sky_turns`).
    let size = textureDimensions(track_sky);
    let uv = vec2<f32>(around * select(4.0, 1.0, size.x > size.y), (254.0 - 252.0 * up) / 256.0);
    return textureSampleLevel(track_sky, repeat_sampler, uv, 0, 0.0);
}

// The sky's light along `dir`, as drawn: the air's picture, or the track's own sky in its place.
fn air_seen(dir: vec3<f32>) -> vec3<f32> {
    let air_c = textureSampleLevel(air_map, clamp_sampler, air_uv(dir), 0.0).rgb;
    if sky.track.x < 0.5 {
        return air_c;
    }
    let own = track_seen(dir);
    return mix(air_c, own.rgb, max(own.a, sky.track.y));
}

// How much of the sky along `dir` is not behind the track's picture: the clouds, the sun's disc and the stars are.
fn past_picture(dir: vec3<f32>) -> f32 {
    if sky.track.x < 0.5 {
        return 1.0;
    }
    return 1.0 - track_seen(dir).a;
}

// --- The clouds ---

fn remap(v: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    return c + (v - a) / max(b - a, 1e-5) * (d - c);
}

// How high a point is on the layer's curve: `t` feet along a line that climbs `s` (the sine of its elevation) from
// `h0` over the ground (the curve as a parabola, which a line of a few miles cannot tell from the sphere).
fn height_along(h0: f32, s: f32, t: f32) -> f32 {
    return h0 + s * t + t * t * (1.0 - s * s) / (2.0 * PLANET_FT);
}

// How far along such a line it reaches height `h` going up (or, from over it, coming down), -1 where it never does.
fn reach(h0: f32, s: f32, h: f32) -> f32 {
    let a = (1.0 - s * s) / (2.0 * PLANET_FT);
    let c = h0 - h;
    let disc = s * s - 4.0 * a * c;
    if disc < 0.0 {
        return -1.0;
    }
    let root = sqrt(disc);
    // Each root by the form that does not take two near numbers from each other.
    let t_far = select((-s + root) / (2.0 * a), -2.0 * c / (s + root), s > 0.0);
    let t_near = select(-2.0 * c / (-s + root), (-s - root) / (2.0 * a), s > 0.0);
    if c < 0.0 {
        // Under it: the line reaches it once on its way up.
        return t_far;
    }
    // Over it: it comes down to it first where it does.
    return select(-1.0, t_near, t_near > 0.0);
}

// How much of the layer's height a heap fills at `h` (0 its base, 1 its top): a heap rounded under and tapering over;
// a deck flat both ways.
fn profile(h: f32, sheet: f32) -> f32 {
    let heap = smoothstep(0.0, 0.08, h) * smoothstep(1.0, 0.45, h);
    let deck = smoothstep(0.0, 0.12, h) * smoothstep(1.0, 0.7, h);
    return mix(heap, deck, sheet);
}

// The layer's density at `p` (scene feet) `h` up it (0 to 1), `fine` with the fine noise.
fn cloud_density(p: vec3<f32>, h: f32, fine: bool) -> f32 {
    if h <= 0.0 || h >= 1.0 {
        return 0.0;
    }
    let size = sky.cloud.y;
    let q = p + vec3<f32>(sky.wind.x, 0.0, sky.wind.z);
    // Where the heaps gather: the broad noise read flat, very large, moves the share covered about the weather's (less
    // so the nearer the sky is to all clear or all covered), so they come in groups with clear sky between.
    let coverage = sky.layer.z;
    // The heaps' noise is at most 1, so where the layer's profile is under the cut there is no cloud whatever it reads:
    // tried with the most the broad noise can give, then with what it gives, before each of the noises is read.
    let fills = profile(h, sky.layer.w);
    if fills <= 1.0 - (coverage + 0.9 * min(coverage, 1.0 - coverage)) {
        return 0.0;
    }
    let gathered = textureSampleLevel(shape_noise, repeat_sampler, vec3<f32>(q.xz / (size * 7.0), 0.37).xzy, 0.0).g;
    let cover = clamp(coverage + (gathered - 0.5) * 1.8 * min(coverage, 1.0 - coverage), 0.0, 1.0);
    if fills <= 1.0 - cover {
        return 0.0;
    }
    // The heaps: the noise (even from 0 to 1) over the cut at 1 - cover, the share of the sky the cover asks, rounded by
    // the layer's profile; a deck's edges softer.
    // Their height against the weather's own size (sky.misc.z): a race's bigger heaps (Cloud size, Random clouds) spread
    // wide rather than flatten.
    let tall = select(size, sky.misc.z, sky.misc.z > 0.0);
    let heaps = textureSampleLevel(shape_noise, repeat_sampler, q / vec3<f32>(size, tall * 0.5, size), 0.0).r;
    let band = mix(0.18, 0.35, sky.layer.w);
    var d = clamp((heaps * fills - (1.0 - cover)) / band, 0.0, 1.0);
    if d <= 0.0 {
        return 0.0;
    }
    if fine {
        let f = textureSampleLevel(detail_noise, repeat_sampler, q / (size * 0.12), 0.0);
        let fine_n = f.r * 0.625 + f.g * 0.25 + f.b * 0.125;
        // Wisps at the base, billows over it.
        let edge = mix(fine_n, 1.0 - fine_n, clamp(h * 6.0, 0.0, 1.0));
        d = clamp(remap(d, edge * sky.cloud.z, 1.0, 0.0, 1.0), 0.0, 1.0);
    }
    return d;
}

fn hg(mu: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / (4.0 * PI * pow(1.0 + g2 - 2.0 * g * mu, 1.5));
}

// The light a cloud's droplets throw toward the eye: mostly forward, a little back (two lobes of Henyey-Greenstein's).
fn cloud_phase(mu: f32, g_scale: f32) -> f32 {
    return mix(hg(mu, 0.6 * g_scale), hg(mu, -0.3 * g_scale), 0.25);
}

// The march: the line of sight from the eye along `dir` through the layer, `steps` steps (`light_steps` each toward
// the sun), the first `jitter` of a step in, `fine` with the fine noise. The light it gathers (as drawn), how much of
// what is behind still shows (w), and the mean distance of what it met, feet.
struct Clouds {
    light: vec3<f32>,
    through: f32,
    distance: f32,
};

fn march_clouds(dir: vec3<f32>, steps: i32, light_steps: i32, jitter: f32, fine: bool) -> Clouds {
    var out = Clouds(vec3<f32>(0.0), 1.0, 0.0);
    if sky.gather.w < 0.5 || sky.layer.z <= 0.0 {
        return out;
    }
    let base = sky.layer.x;
    let top = sky.layer.y;
    let h0 = sky.eye.y - sky.wind.y;
    let s = dir.y;
    var t0 = 0.0;
    var t1 = 0.0;
    if h0 < base {
        if s < -0.02 {
            return out;
        }
        t0 = reach(h0, s, base);
        t1 = reach(h0, s, top);
    } else if h0 < top {
        t0 = 0.0;
        t1 = select(reach(h0, s, top), reach(h0, s, base), s < 0.0);
    } else {
        t0 = reach(h0, s, top);
        t1 = reach(h0, s, base);
        if t0 < 0.0 {
            return out;
        }
        if t1 < 0.0 {
            t1 = t0 + 2.0 * (top - base);
        }
    }
    if t0 < 0.0 || t1 <= t0 {
        return out;
    }
    let reach_ft = sky.march.w;
    if t0 > reach_ft {
        return out;
    }
    t1 = min(t1, reach_ft);
    let dt = (t1 - t0) / f32(steps);
    let sigma = sky.cloud.x;
    let to_sun = sky.sun.xyz;
    let mu = dot(dir, to_sun);
    let thick = top - base;
    // The march toward the sun: a short first step, each after longer, over most of the layer's height.
    let light_reach = thick * 0.6;
    var seen = 1.0;
    var gathered = vec3<f32>(0.0);
    var weighted = 0.0;
    var weight = 0.0;
    for (var i = 0; i < steps; i++) {
        let t = t0 + (f32(i) + jitter) * dt;
        let h = (height_along(h0, s, t) - base) / thick;
        let p = sky.eye.xyz + dir * t;
        let d = cloud_density(p, h, fine);
        if d > 0.0 {
            // Toward the sun: how much cloud the light came through.
            var depth = 0.0;
            var lt = 0.0;
            for (var j = 0; j < light_steps; j++) {
                let f0 = f32(j) / f32(light_steps);
                let f1 = f32(j + 1) / f32(light_steps);
                let a = light_reach * f0 * f0;
                let b = light_reach * f1 * f1;
                let lp = p + to_sun * (0.5 * (a + b));
                let lh = (height_along(h0, s, t) + to_sun.y * 0.5 * (a + b) - base) / thick;
                depth += cloud_density(lp, lh, false) * (b - a);
                lt = b;
            }
            let od = depth * sigma;
            // Light scattered many times: each octave dimmed less and spread more (Wrenninge's).
            var sun_lit = 0.0;
            var k = 1.0;
            var g = 1.0;
            var e = 1.0;
            // OMC: four octaves, each keeping more (0.6): a fair-weather heap is white through, its base a light grey,
            // not the slate of a rain cloud the three halving octaves left it.
            for (var o = 0; o < 4; o++) {
                sun_lit += k * cloud_phase(mu, g) * exp(-od * e);
                k *= 0.6;
                g *= 0.5;
                e *= 0.4;
            }
            // Deep inside, a little less light comes back out toward the eye (the "powder" look of a heap's rim).
            let powder = 1.0 - 0.5 * exp(-od * 2.0);
            // OMC: the sky's and the ground's light bounce about inside the cloud before they come out, half as much
            // again as they fall on it (each weather's `ambient` still dims a storm's).
            let ambient = mix(sky.light_below.rgb, sky.light_above.rgb, clamp(h * 1.2 + 0.1, 0.0, 1.0)) * sky.cloud.w * 1.5;
            let underside = 1.0 - sky.wind.w * (1.0 - clamp(h * 2.0, 0.0, 1.0));
            let lit = (sky.light_sun.rgb * sun_lit * 4.0 * PI * powder + ambient) * underside;
            let ext = d * sigma;
            let step = exp(-ext * dt);
            gathered += seen * lit * (1.0 - step);
            weighted += t * seen * (1.0 - step);
            weight += seen * (1.0 - step);
            seen *= step;
            if seen < 0.01 {
                break;
            }
        }
    }
    out.distance = select(t0, weighted / max(weight, 1e-4), weight > 1e-4);
    // Far clouds fade into the sky behind them: the air between the eye and them (aerial perspective), and past most of
    // the march's reach.
    let far = 1.0 - exp(-out.distance / max(sky.horizon.w, 1.0) * 0.6931);
    let gone = smoothstep(reach_ft * 0.6, reach_ft, out.distance);
    let veil = max(far * 0.85, gone);
    let behind = air_seen(dir);
    out.light = mix(gathered, behind * (1.0 - seen), veil);
    out.through = mix(seen, 1.0, gone);
    out.light *= 1.0 - gone;
    return out;
}

// A hash of a pixel and the frame for the march's first step (interleaved gradient noise, moved on each frame).
fn march_noise(px: vec2<f32>, frame: f32) -> f32 {
    let p = px + vec2<f32>(5.588238 * frame, 5.588238 * frame);
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}
