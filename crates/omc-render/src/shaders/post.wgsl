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
    // Half-resolution temporal 1-bounce global illumination lighting (rtgi.wgsl):
    // gi_sun: xyz unit direction to sun, w shadow strength;
    // gi_sun_light: rgb sun radiance (without Natural light the classic sun in the track's tint), w 1 if Natural light
    // else 0;
    // gi_sky: rgb sky hemisphere light, w classic unlit ground brightness (view.light.w);
    // gi_ground: rgb ground hemisphere light (without Natural light the classic ambient in the track's tint), w classic
    // sun strength.
    gi_sun: vec4<f32>,
    gi_sun_light: vec4<f32>,
    gi_sky: vec4<f32>,
    gi_ground: vec4<f32>,
    // TAA and the realistic sky (taa.wgsl `before`): xy, this frame's shift, of the picture's width and height (aa.rs
    // `TaaFrame::shift`); z, 1 where the sky has the realistic sky's clouds, drawn unshifted. w holds the independent 32-frame AO phase.
    sky: vec4<f32>,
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

// The ambient occlusion's share of the light it shuts off (GTAO's and the ray-traced occlusion's: gtao.wgsl).
const AO_STRENGTH: f32 = 0.72;

// Multi-bounce color approximation (Jimenez et al. 2016) so dark crevices keep natural saturation.
fn multibounce_ao(vis: f32, albedo: vec3<f32>) -> vec3<f32> {
    let a = 2.0404 * albedo - 0.3324;
    let b = -4.7951 * albedo + 0.6417;
    let c = 2.7552 * albedo + 0.6903;
    return max(vec3<f32>(vis), ((vis * a + b) * vis + c) * vis);
}

// What the occlusion `ao` leaves of the light `c`, each colour's share.
fn ao_share(c: vec3<f32>, ao: f32) -> vec3<f32> {
    return mix(vec3<f32>(1.0), multibounce_ao(ao, clamp(c, vec3<f32>(0.0), vec3<f32>(1.0))), AO_STRENGTH);
}

// The light `c` with the occlusion `ao` laid on.
fn ao_lit(c: vec3<f32>, ao: f32) -> vec3<f32> {
    return c * ao_share(c, ao);
}

// The occlusion at the point `uv` of the scene's picture (`d` its depth, short of the far plane) from the half-resolution
// occlusion `ao` (visibility, linear depth): a depth-aware cross-bilateral filter over the 4x4 texels about it, the
// edge repeated past the picture's edge. Gathered four texels at a time: the 2x2 blocks whose top left texels are
// (-1, -1), (1, -1), (-1, 1) and (1, 1) from the nearest texel short of the point, each gathered at the corner its four
// texels share (a gather's texels: x at (0, 1), y (1, 1), z (1, 0), w (0, 0) of its block). Laid on by gtao.wgsl's
// `fs_gtao_apply`, or by TAA's pass where it follows (post.rs `Chain::ao_in_taa`).
fn ao_seen(ao: texture_2d<f32>, uv: vec2<f32>, d: f32) -> f32 {
    let h = post.inv_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    let z_center = max(-h.z / h.w, 0.1);
    let size = vec2<f32>(textureDimensions(ao));
    let base = floor(uv * size - 0.5);
    let inv_sigma = 1.0 / max(0.35, z_center * 0.04);
    var ao_sum = 0.0;
    var w_sum = 0.0;
    for (var b = 0u; b < 4u; b++) {
        let o = vec2<f32>(f32(b & 1u), f32(b >> 1u)) * 2.0 - 1.0;
        let at = (base + o + 1.0) / size;
        let vis = textureGather(0, ao, nearest_sampler, at);
        let z = textureGather(1, ao, nearest_sampler, at);
        let ox = vec4<f32>(o.x, o.x + 1.0, o.x + 1.0, o.x);
        let oy = vec4<f32>(o.y + 1.0, o.y + 1.0, o.y, o.y);
        let dz = (z - z_center) * inv_sigma;
        let w = exp(-dz * dz * 1.5 - (ox * ox + oy * oy) * 0.25);
        ao_sum += dot(vis, w);
        w_sum += w.x + w.y + w.z + w.w;
    }
    return select(1.0, clamp(ao_sum / w_sum, 0.0, 1.0), w_sum > 1e-5);
}
