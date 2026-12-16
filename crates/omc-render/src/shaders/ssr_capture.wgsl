// Captures the resolved scene color (linear, clamped for stability) and linear view-space depth (feet)
// into the SSR ping-pong snapshot textures read by water and rain puddles on the next frame.
// Supports single-sample and multisampled (`DEPTH_MS`) depth textures.

struct CaptureUniform {
    inv_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> cap: CaptureUniform;
@group(0) @binding(1) var scene_color: texture_2d<f32>;
#ifdef DEPTH_MS
@group(0) @binding(2) var scene_depth: texture_depth_multisampled_2d;
#else
@group(0) @binding(2) var scene_depth: texture_depth_2d;
#endif

struct Quad {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Quad {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var q: Quad;
    q.clip = vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    q.uv = p;
    return q;
}

struct Out {
    @location(0) color: vec4<f32>,
    @location(1) depth: f32,
};

@fragment
fn fs_main(q: Quad) -> Out {
    let csize = vec2<i32>(textureDimensions(scene_color));
    let dsize = vec2<i32>(textureDimensions(scene_depth));
    let p = clamp(vec2<i32>(q.clip.xy), vec2<i32>(0), csize - 1);
    let dp = clamp(vec2<i32>(q.clip.xy), vec2<i32>(0), dsize - 1);
    var rgb = textureLoad(scene_color, p, 0).rgb;
    if any(rgb != rgb) || any(abs(rgb) > vec3<f32>(3.0e38)) {
        rgb = vec3<f32>(0.0);
    }
    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(4.0));

    let d = textureLoad(scene_depth, dp, 0);
    var linear_z = 60000.0;
    if d < 0.99999 {
        let uv = (vec2<f32>(dp) + 0.5) / vec2<f32>(dsize);
        let h = cap.inv_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
        linear_z = clamp(-h.z / h.w, 0.1, 60000.0);
    }
    var out: Out;
    out.color = vec4<f32>(rgb, 1.0);
    out.depth = linear_z;
    return out;
}
