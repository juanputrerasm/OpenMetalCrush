// Lines (the debug view's course), in the haze.
#import omc::view::{view, fog_mix, view_depth}
#ifdef VOLUMETRIC
// Volumetric weather: the lines in the volume as the world is (fog.wgsl).
#import omc::fog::fog_volume
#endif

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) depth: f32,
#ifdef VOLUMETRIC
    @location(2) world: vec3<f32>,
#endif
};

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) color: vec4<f32>) -> VertexOut {
    var out: VertexOut;
    out.clip = view.view_proj * vec4<f32>(position, 1.0);
    out.color = color;
    out.depth = view_depth(position);
#ifdef VOLUMETRIC
    out.world = position;
#endif
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
#ifdef VOLUMETRIC
    return vec4<f32>(fog_volume(in.color.rgb, in.world, in.depth, in.clip.xy), 1.0);
#else
    return vec4<f32>(fog_mix(in.color.rgb, in.depth), 1.0);
#endif
}
