// The realistic sky's passes each frame before the world (docs/SKY.md; real_sky.rs): the air's colour for every way
// (`fs_air`), the sky's round picture that the water, the puddles and the paint mirror (`fs_round`, its smaller
// pictures by `fs_halve`), and the clouds marched at a fraction of the scene's size (`fs_clouds`), gathered over the
// frames (`fs_gather`).
#import omc::sky_model::{sky, SkyParams, air, air_dir, air_seen, past_picture, march_clouds, march_noise, clamp_sampler, reach, PI}

struct FullOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// One triangle over the whole picture.
@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> FullOut {
    var out: FullOut;
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    out.clip = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2<f32>(p.x, 1.0 - p.y);
    return out;
}

// What a pass reads besides the sky's group: the picture before it (a smaller picture's, the clouds' this frame), and
// the clouds gathered so far.
@group(0) @binding(0) var before: texture_2d<f32>;
@group(0) @binding(1) var gathered: texture_2d<f32>;

// The air's colour along each way (sky_model.wgsl `air_uv`), as drawn.
@fragment
fn fs_air(in: FullOut) -> @location(0) vec4<f32> {
    let dir = air_dir(in.uv);
    return vec4<f32>(air(dir, sky.sun.xyz, sky.air.x) * sky.sun_light.rgb, 1.0);
}

// The way a texel of the round picture holds: across, the bearing (the water's `atan2(x, -z)`); down, from straight up
// at the top to the horizon at the bottom.
fn round_dir(uv: vec2<f32>) -> vec3<f32> {
    let a = uv.x * 2.0 * PI;
    let e = (1.0 - uv.y) * 0.5 * PI;
    return vec3<f32>(sin(a) * cos(e), sin(e), -cos(a) * cos(e));
}

// The sky's round picture: the air and the clouds over it, coarser than the eye's; a, how much of the sky behind the
// clouds shows (the sun's disc and the stars, drawn by those that read it).
@fragment
fn fs_round(in: FullOut) -> @location(0) vec4<f32> {
    let dir = round_dir(in.uv);
    let behind = air_seen(dir);
    let steps = i32(sky.gather.z);
    let c = march_clouds(dir, steps, 3, 0.5, false);
    // The track's picture before the clouds, the disc and the stars.
    let past = past_picture(dir);
    return vec4<f32>(behind * mix(1.0, c.through, past) + c.light * past, c.through * past);
}

// How much of the sun shows through the clouds, for the lens flare (sun_flare.rs): one texel, marched as the eye's
// clouds are.
@fragment
fn fs_sun_seen(in: FullOut) -> @location(0) vec4<f32> {
    let steps = max(max(i32(sky.march.x), i32(sky.gather.z)), 8);
    let c = march_clouds(sky.sun.xyz, steps, 0, 0.5, sky.march.z > 0.5);
    return vec4<f32>(c.through * past_picture(sky.sun.xyz));
}

// A smaller picture of the round one: the mean of four texels.
@fragment
fn fs_halve(in: FullOut) -> @location(0) vec4<f32> {
    return textureSampleLevel(before, clamp_sampler, in.uv, 0.0);
}

// The way through a pixel of the clouds' picture (its lens is from the eye: the points are the eye's own).
fn pixel_dir(uv: vec2<f32>) -> vec3<f32> {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let far = sky.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    let near = sky.inv_view_proj * vec4<f32>(ndc, 0.0, 1.0);
    return normalize(far.xyz / far.w - near.xyz / near.w);
}

// The clouds along each pixel's way this frame: the light they give (as drawn) and how much of the sky behind shows.
@fragment
fn fs_clouds(in: FullOut) -> @location(0) vec4<f32> {
    let dir = pixel_dir(in.uv);
    let jitter = march_noise(in.clip.xy, sky.air.w);
    let c = march_clouds(dir, i32(sky.march.x), i32(sky.march.y), jitter, sky.march.z > 0.5);
    return vec4<f32>(c.light, c.through);
}

// The clouds gathered over the frames: this frame's, and last frame's picture where the same clouds were then (moved by
// the turn of the eye: the clouds are far enough off that the truck's own motion moves them by much less than a pixel),
// kept within what this frame's neighbours span so a moving edge leaves no trail.
@fragment
fn fs_gather(in: FullOut) -> @location(0) vec4<f32> {
    let size = vec2<i32>(sky.size.xy);
    let px = vec2<i32>(in.clip.xy);
    let now = textureLoad(before, px, 0);
    if sky.gather.x > 0.5 {
        return now;
    }
    var low = now;
    var high = now;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let n = textureLoad(before, clamp(px + vec2<i32>(x, y), vec2<i32>(0), size - 1), 0);
            low = min(low, n);
            high = max(high, n);
        }
    }
    let dir = pixel_dir(in.uv);
    // Where the way met the clouds' base, or far off where it does not.
    let h0 = sky.eye.y - sky.wind.y;
    var t = reach(h0, max(dir.y, 0.0), sky.layer.x);
    if t <= 0.0 {
        t = 20000.0;
    }
    let was = sky.last_view_proj * vec4<f32>(dir * t, 1.0);
    if was.w <= 0.0 {
        return now;
    }
    let ndc = was.xy / was.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return now;
    }
    let kept = clamp(textureSampleLevel(gathered, clamp_sampler, uv, 0.0), low, high);
    return mix(kept, now, sky.gather.y);
}
