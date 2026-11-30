// The boxes asked of the GPU (OpenMTM2 src/render/occlusion.js `VERTEX`, `FRAGMENT`; occlusion.rs): each box, its middle
// and half its size, drawn into nothing so the occlusion query counts what of it passes the scene's depth.
#import omc::view::view

struct Box {
    centre: vec4<f32>,
    half: vec4<f32>,
};

@group(1) @binding(0) var<storage, read> boxes: array<Box>;

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> @builtin(position) vec4<f32> {
    // `CORNERS` and `FACES`.
    var corners = array<vec3<f32>, 8>(
        vec3<f32>(-1.0, -1.0, -1.0), vec3<f32>(1.0, -1.0, -1.0), vec3<f32>(1.0, 1.0, -1.0), vec3<f32>(-1.0, 1.0, -1.0),
        vec3<f32>(-1.0, -1.0, 1.0), vec3<f32>(1.0, -1.0, 1.0), vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(-1.0, 1.0, 1.0),
    );
    var faces = array<u32, 36>(0u, 2u, 1u, 0u, 3u, 2u, 4u, 5u, 6u, 4u, 6u, 7u, 0u, 1u, 5u, 0u, 5u, 4u, 3u, 7u, 6u, 3u, 6u, 2u, 0u, 4u, 7u, 0u, 7u, 3u, 1u, 2u, 6u, 1u, 6u, 5u);
    let b = boxes[ii];
    return view.view_proj * vec4<f32>(b.centre.xyz + corners[faces[vi]] * b.half.xyz, 1.0);
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}
