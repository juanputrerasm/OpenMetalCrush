// The shade under a truck with Natural light (OpenMTM2 src/render/contact-shade.js): one soft dark patch a truck, laid
// on the drawn ground under it and turned with it, black through the fog, as faint as the truck is off the ground.
#import omc::view::{view, fog_mix, view_depth}
#ifdef VOLUMETRIC
#import omc::fog::fog_volume
#endif

struct In {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) opacity: f32,
};

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) opacity: f32,
    @location(2) world: vec3<f32>,
    @location(3) depth: f32,
};

@vertex
fn vs_main(v: In) -> Out {
    var o: Out;
    o.clip = view.view_proj * vec4<f32>(v.position, 1.0);
    o.uv = v.uv;
    o.opacity = v.opacity;
    o.world = v.position;
    o.depth = view_depth(v.position);
    return o;
}

// The patch (`patchTexture`): a radial gradient from a tenth of the square out to its edge, wholly dark inside the
// first, 0.55 dark at 0.55 of the way, nothing at the square's inscribed circle.
fn patch_shade(uv: vec2<f32>) -> f32 {
    let t = clamp((length(uv - 0.5) - 0.12) / 0.38, 0.0, 1.0);
    return select(0.55 * (1.0 - (t - 0.55) / 0.45), 1.0 - 0.45 * t / 0.55, t <= 0.55);
}

@fragment
fn fs_main(i: Out) -> @location(0) vec4<f32> {
    let a = patch_shade(i.uv) * i.opacity;
#ifdef VOLUMETRIC
    return vec4<f32>(fog_volume(vec3<f32>(0.0), i.world, i.depth, i.clip.xy), a);
#else
    return vec4<f32>(fog_mix(vec3<f32>(0.0), i.depth), a);
#endif
}
