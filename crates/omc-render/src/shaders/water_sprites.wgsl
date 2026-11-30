// The base look's spray and ripples on the water (OpenMTM2 src/render/water-effects.js `createWaterEffects` through
// render/billboards.js `createBillboards`): `WAKEBLOB` blobs facing the eye and `SPLATRIP` rings laid flat on the
// water, each a position, a size in feet and a brightness, added to the picture (black is background). With
// Volumetric weather each is dimmed by the fog between it and the eye (`mtmFogVeil`).
#import omc::view::{view, view_depth}
#ifdef VOLUMETRIC
#import omc::fog::fog_dims
#endif

@group(1) @binding(0) var sheet: texture_2d_array<f32>;
@group(1) @binding(1) var sheet_sampler: sampler;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) light: f32,
    @location(2) @interpolate(flat) layer: u32,
    @location(3) world: vec3<f32>,
};

// `place`: the middle (scene feet), w the brightness; `size`: width, height (feet), z 1 laid flat, w the sheet's layer.
@vertex
fn vs_main(@location(0) place: vec4<f32>, @location(1) size: vec4<f32>, @builtin(vertex_index) vi: u32) -> Out {
    let p = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u)) - 0.5;
    var world: vec3<f32>;
    if size.z > 0.5 {
        world = place.xyz + vec3<f32>(p.x * size.x, 0.0, -p.y * size.y);
    } else {
        // Facing the eye: the view's right and up (three.js adds to the view position).
        let fwd = normalize(view.forward.xyz);
        var right = cross(fwd, vec3<f32>(0.0, 1.0, 0.0));
        right = select(vec3<f32>(1.0, 0.0, 0.0), normalize(right), length(right) > 1e-4);
        let up = cross(right, fwd);
        world = place.xyz + right * (p.x * size.x) + up * (p.y * size.y);
    }
    var o: Out;
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    o.uv = vec2<f32>(p.x + 0.5, 0.5 - p.y);
    o.light = place.w;
    o.layer = u32(size.w);
    o.world = world;
    return o;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    var light = in.light;
#ifdef VOLUMETRIC
    light *= fog_dims(in.world, view_depth(in.world), in.clip.xy);
#endif
    return vec4<f32>(textureSample(sheet, sheet_sampler, in.uv, in.layer).rgb * light, 1.0);
}
