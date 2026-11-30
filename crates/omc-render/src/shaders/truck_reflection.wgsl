// MTM2's truck reflections (OpenMTM2 src/render/truck-reflection.js; MONSTER_EXE_ANALYSIS.md "Reflections", 0x5225d0):
// each body face that faces the eye drawn again in CLOUDENV, at 128 of 255, its texel worked out from the view and not
// from the face: `e` the way from the eye to the vertex, `n` the camera's view axis, `r = 2 (e . n) e - n`, the texel
// `(0.5 + 0.5 r.x, 0.5 - 0.5 r.z)` (the game's z is the scene's mirrored). A screen blend over the body (One,
// OneMinusSrcColor, premultiplied), so it never darkens a body brighter than the game's.
#import omc::view::{view, fog_mix, view_depth}
#import omc::light::tone

struct Instance {
    model: mat4x4<f32>,
    info: vec4<u32>,
};

@group(0) @binding(1) var<storage, read> instances: array<Instance>;
@group(1) @binding(0) var env: texture_2d<f32>;
@group(1) @binding(1) var env_sampler: sampler;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) depth: f32,
};

@vertex
fn vs_main(@location(0) position: vec3<f32>, @builtin(instance_index) ii: u32) -> Out {
    let world = (instances[ii].model * vec4<f32>(position, 1.0)).xyz;
    let way = normalize(world - view.eye.xyz);
    let axis = view.forward.xyz;
    let back = 2.0 * dot(way, axis) * way - axis;
    var o: Out;
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    o.uv = 0.5 + 0.5 * vec2<f32>(back.x, -back.z);
    o.depth = view_depth(world);
    return o;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    let a = 128.0 / 255.0;
    let c = fog_mix(tone(textureSample(env, env_sampler, in.uv).rgb), in.depth);
    return vec4<f32>(c * a, a);
}
