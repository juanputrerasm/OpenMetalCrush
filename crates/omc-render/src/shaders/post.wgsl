// What every pass over the finished picture shares (render/lens.js, render/aa.js; post.rs): the frame's numbers, the
// pass's own, two samplers, up to six pictures and the scene's depth, and the triangle that covers the screen. Texture
// coordinates run down the picture, as wgpu's do.
#define_import_path omc::post

struct Post {
    // x: 1 when the pass reads the scene raw and cleans it (render/lens.js `uClean`); y: 1 to apply the curve
    // (Natural light, `uTone`); z: the corners' darkening (`LENS.corners`); w: the brightest light kept (`LENS.brightest`).
    flags: vec4<f32>,
    // x: where light begins to glow (`LENS.glowFrom`); y: how much further it glows in full (`glowFull - glowFrom`);
    // z: the glow's strength; w: its radius (UnrealBloomPass `strength`, `radius`).
    glow: vec4<f32>,
    // xy: one texel of the scene's picture; z: how much of the frame before TAA keeps (0 after a cut); w: how far under
    // water the eye is (the water's hook: 0 until it is drawn).
    texel: vec4<f32>,
    // x, y: TAA's depth limits (`TAA_DEPTH_FT`, `TAA_DEPTH_SHARE`); z: 1 when the particles' picture is laid over the
    // scene (`uOver`, the particles' hook: t2 of the passes that clean the scene).
    taa: vec4<f32>,
    // TAA: the jittered projection's inverse, the camera's world matrix, the frame before's view-projection and view.
    inv_proj: mat4x4<f32>,
    cam_world: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    prev_view: mat4x4<f32>,
    // Current projection (for GTAO screen radius), extra (x: RCAS sharpness, y: render_scale, z: frame index, w: motion valid),
    // and native output texel/size (xy: 1 / output_size, zw: output_size).
    proj: mat4x4<f32>,
    extra: vec4<f32>,
    out_texel: vec4<f32>,
};

// One pass's own numbers (a blur's size and direction and its weights, the composite's factors).
struct Stage {
    // xy: one texel of the pass's target; zw: the blur's direction.
    size: vec4<f32>,
    // x: the blur's kernel radius, in texels.
    kernel: vec4<u32>,
    // The Gaussian weights, four to a vector (UnrealBloomPass `gaussianCoefficients`, up to 11).
    weights: array<vec4<f32>, 3>,
    // The composite's five bloom factors, lerped by the radius (`lerpBloomFactor`).
    factors: array<vec4<f32>, 2>,
};

@group(0) @binding(0) var<uniform> post: Post;
@group(0) @binding(1) var<uniform> stage: Stage;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var nearest_sampler: sampler;
@group(0) @binding(4) var t0: texture_2d<f32>;
@group(0) @binding(5) var t1: texture_2d<f32>;
@group(0) @binding(6) var t2: texture_2d<f32>;
@group(0) @binding(7) var t3: texture_2d<f32>;
@group(0) @binding(8) var t4: texture_2d<f32>;
@group(0) @binding(9) var t5: texture_2d<f32>;
#ifdef DEPTH_MS
@group(0) @binding(10) var scene_depth: texture_depth_multisampled_2d;
#else
@group(0) @binding(10) var scene_depth: texture_depth_2d;
#endif

struct Quad {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// One triangle over the whole target, `uv` 0 to 1 across it and down it.
fn quad(i: u32) -> Quad {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var q: Quad;
    q.clip = vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    q.uv = p;
    return q;
}

// A picture read at level 0, filtered.
fn read(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t, linear_sampler, uv, 0.0);
}

// The scene's light made safe to blur (render/lens.js): what is over it laid on, a point that is not a number made
// black, nothing kept brighter than `brightest`.
fn clean(c: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    var color = c;
    if post.taa.z > 0.5 {
        let over = read(t2, uv);
        color = color * (1.0 - over.a) + over.rgb;
    }
    if any(color != color) || any(abs(color) > vec3<f32>(3.0e38)) {
        color = vec3<f32>(0.0);
    }
    return clamp(color, vec3<f32>(0.0), vec3<f32>(post.flags.w));
}
