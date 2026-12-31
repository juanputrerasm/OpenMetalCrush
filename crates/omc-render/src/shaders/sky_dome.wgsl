// The realistic sky's dome (docs/SKY.md; real_sky.rs `RealSky::draw`), in the game's dome's place (sky.wgsl): the same
// rings round the eye, each fragment the air's colour along its way, the sun's or the moon's disc, the stars where the
// sky is dark, and the clouds over them; with Volumetric weather veiled by the fog as the game's dome is (`veilSky`).
// `fs_main` lays the clouds the eye's own picture of them holds over it (sky_passes.wgsl `fs_gather`); `fs_both`, for
// the headset's eyes, those of the picture marched once for both; `fs_round`, for a picture from another eye (the
// mirror, the water's mirrored picture), the sky's round picture's.
#import omc::view::{view, sky_round_uv}
#import omc::sky_model::{sky, air_seen, past_picture, clamp_sampler, repeat_sampler, PI}
#ifdef VOLUMETRIC
#import omc::fog::fog_sky
#endif

// The clouds gathered for the eye (`fs_gather`) and the sky's round picture (`fs_round`).
@group(2) @binding(0) var cloud_picture: texture_2d<f32>;
@group(2) @binding(1) var round_picture: texture_2d<f32>;

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
};

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>) -> VertexOut {
    var out: VertexOut;
    // On the sphere: the cap's corners (sky.rs `dome`, its flat square over the rings) are some 1.27 radii out, and the
    // dome is 0.95 of the far plane where the race sees less than 6000 ft, so they went past it and a sliver of the
    // cap was cut away: black overhead (The Heights, user 2026-12-17). A point moved along its own way covers the same
    // ways from the eye, so the sky drawn is the same.
    out.world = view.eye.xyz + normalize(position) * sky.eye.w;
    out.clip = view.view_proj * vec4<f32>(out.world, 1.0);
    return out;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// A hash of a whole-numbered cell, three numbers 0 to 1.
fn hash3(c: vec3<f32>) -> vec3<f32> {
    var p = fract(c * vec3<f32>(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return fract((p.xxy + p.yxx) * p.zyx);
}

// The stars along `dir`: a point in a few of the cells of a fine grid over the way's cube face (about the 5000 an eye
// sees over the whole sky), most faint and a few bright, each a little colour, a pixel across, twinkling near the
// horizon.
fn stars(dir: vec3<f32>) -> vec3<f32> {
    let a = abs(dir);
    var face: vec2<f32>;
    var axis = 0.0;
    if a.x >= a.y && a.x >= a.z {
        face = dir.yz / a.x;
        axis = sign(dir.x);
    } else if a.y >= a.z {
        face = dir.xz / a.y;
        axis = 2.0 + sign(dir.y);
    } else {
        face = dir.xy / a.z;
        axis = 4.0 + sign(dir.z);
    }
    let cells = 260.0;
    let g = face * cells;
    // A pixel's width in cells, taken before any branch.
    let pixel = max(length(fwidth(g)), 1e-4);
    let cell = floor(g);
    let h = hash3(vec3<f32>(cell, axis * 17.0));
    let lit = 0.988;
    if h.z < lit {
        return vec3<f32>(0.0);
    }
    let at = cell + 0.25 + 0.5 * h.xy;
    let d = length(g - at) / max(pixel, 0.05);
    let bright = pow((h.z - lit) / (1.0 - lit), 5.0) * 2.4 + 0.12;
    let twinkle = 1.0 - 0.35 * (1.0 - smoothstep(0.0, 0.25, dir.y)) * (0.5 + 0.5 * sin(sky.air.z * (3.0 + h.x * 5.0) + h.y * 40.0));
    let tint = mix(vec3<f32>(0.75, 0.85, 1.0), vec3<f32>(1.0, 0.85, 0.7), h.x);
    return tint * bright * twinkle * exp(-2.0 * d * d);
}

// The sun's or the moon's disc along `dir`.
fn disc(dir: vec3<f32>) -> vec3<f32> {
    let r = sky.disc.w;
    let cosine = dot(dir, sky.sun.xyz);
    let off = acos(clamp(cosine, -1.0, 1.0));
    if off > r * 1.6 {
        return vec3<f32>(0.0);
    }
    let edge = 1.0 - smoothstep(r * 0.92, r * 1.04, off);
    if sky.sun.w > 0.5 {
        // The moon: lit on the side away from where the sun would be, by its phase, with darker seas.
        let x = clamp(off / r, 0.0, 1.0);
        let side = normalize(cross(sky.sun.xyz, vec3<f32>(0.0, 1.0, 0.0)) + vec3<f32>(1e-4));
        let across = dot(dir - sky.sun.xyz * cosine, side) / max(r, 1e-5);
        let lit = smoothstep(-0.1, 0.1, across - (1.0 - 2.0 * sky.misc.y));
        let seas = 0.82 + 0.18 * sin(across * 7.0 + 1.3) * sin(dot(dir, vec3<f32>(9.0, 13.0, 5.0)) / r);
        return sky.disc.rgb * edge * mix(0.03, 1.0, lit) * seas * (1.0 - 0.25 * x * x);
    }
    // The sun: darker toward its rim, as it looks.
    let x = clamp(off / r, 0.0, 1.0);
    let limb = 1.0 - 0.45 * (1.0 - sqrt(max(1.0 - x * x, 0.0)));
    return sky.disc.rgb * edge * limb;
}

// The sky behind the clouds along `dir`: the air (as `sky.misc.w` draws it), the disc and the stars where it is dark
// enough to see them (as `sky.lights.x` draws them), `past` of them past the track's picture.
fn behind(dir: vec3<f32>, past: f32) -> vec3<f32> {
    let air = air_seen(dir);
    let dark = 1.0 - smoothstep(0.015, 0.12, luma(air));
    return air * sky.misc.w + (disc(dir) + stars(dir) * sky.air.y * dark) * sky.lights.x * past;
}

// The clouds over the sky behind them, and the track's picture before both.
fn clouded(dir: vec3<f32>, clouds: vec4<f32>) -> vec3<f32> {
    let past = past_picture(dir);
    return behind(dir, past) * mix(1.0, clouds.a, past) + clouds.rgb * sky.misc.w * past;
}

fn finish(c: vec3<f32>, world: vec3<f32>) -> vec4<f32> {
#ifdef VOLUMETRIC
    return vec4<f32>(fog_sky(c, world), 1.0);
#else
    return vec4<f32>(c, 1.0);
#endif
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let dir = normalize(in.world - view.eye.xyz);
    let clouds = textureSampleLevel(cloud_picture, clamp_sampler, in.clip.xy / sky.size.zw, 0.0);
    return finish(clouded(dir, clouds), in.world);
}

// The headset's eyes: the clouds marched once for both (real_sky.rs, xr `both_eyes_fov`), each fragment's way found in
// that picture through its lens. They are so far off that the eyes' few inches apart do not move them.
@fragment
fn fs_both(in: VertexOut) -> @location(0) vec4<f32> {
    let dir = normalize(in.world - view.eye.xyz);
    let at = sky.view_proj * vec4<f32>(dir, 0.0);
    let ndc = at.xy / max(at.w, 1e-4);
    let clouds = textureSampleLevel(cloud_picture, clamp_sampler, vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5), 0.0);
    return finish(clouded(dir, clouds), in.world);
}

// The round picture holds the air with the clouds over it (a: how much shows behind them).
@fragment
fn fs_round(in: VertexOut) -> @location(0) vec4<f32> {
    let dir = normalize(in.world - view.eye.xyz);
    // Round the horizon it repeats, so there is no seam where the turn starts again.
    let r = textureSampleLevel(round_picture, repeat_sampler, sky_round_uv(dir, 0.0), 0.0);
    let dark = 1.0 - smoothstep(0.015, 0.12, luma(r.rgb));
    return finish(r.rgb * sky.misc.w + (disc(dir) + stars(dir) * sky.air.y * dark) * r.a * sky.lights.x, in.world);
}
