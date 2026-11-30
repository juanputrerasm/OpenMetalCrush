// Puts a cascade's kept copy back over the patches what moves was drawn in (render/sun-shadows.js `_blit` with
// patches): WebGPU copies a depth texture only whole, so the kept depths are drawn, a scissored triangle over the map.

struct Caster {
    view_proj: mat4x4<f32>,
    turn: vec4<f32>,
    mode: vec4<u32>,
};

@group(0) @binding(0) var<uniform> caster: Caster;
@group(0) @binding(1) var kept: texture_depth_2d_array;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) p: vec4<f32>) -> @builtin(frag_depth) f32 {
    return textureLoad(kept, vec2<i32>(p.xy), i32(caster.mode.y), 0);
}
