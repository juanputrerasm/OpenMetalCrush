// The smaller pictures of the land in the water's map (OpenMTM2 src/render/water-reflection.js: its target's
// `generateMipmaps` after each pass), each the mean of the four points it covers, read bilinearly at their middle.

struct Quad {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var larger: texture_2d<f32>;
@group(0) @binding(1) var larger_sampler: sampler;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Quad {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var q: Quad;
    q.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    q.uv = vec2<f32>(p.x, 1.0 - p.y);
    return q;
}

@fragment
fn fs_main(q: Quad) -> @location(0) vec4<f32> {
    return textureSampleLevel(larger, larger_sampler, q.uv, 0.0);
}
