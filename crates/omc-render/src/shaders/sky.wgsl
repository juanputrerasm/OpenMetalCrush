// The sky dome the game draws (0x42bca0, render/track-scene.js `skyGeometry`, `createSky`): rings of quads round the
// eye, and the flat cap over the hole in the colour of the art's top rows. No fog, depth tested and not written.
// OMC: drawn at the weather's shade (`view.sky_light.w`: Night's darker).
// Or the flat sky (track-scene.js `createFlatSky`): MTM1's ceiling a fixed height over the camera, or a Terminal Velocity,
// Fury3 or Hellbender level's fixed in the world (which can be flown up to), its art fixed to the world so it slides past
// overhead, fading into the horizon colour (`cap`) with distance.
#import omc::view::{view, sky_turns}
#ifdef VOLUMETRIC
// Volumetric weather veils the dome and its cap by the fog along each way (render/atmosphere.js `veilSky`).
#import omc::fog::fog_sky
#endif

struct Sky {
    // The dome's radius, feet; yzw unused.
    radius: vec4<f32>,
    cap: vec4<f32>,
    // A flat sky: x 1 for one, y its ceiling, feet (below -1e8: hung over the camera), z the feet a tile of its art spans.
    flat: vec4<f32>,
};

@group(1) @binding(0) var art: texture_2d_array<f32>;
@group(1) @binding(1) var art_sampler: sampler;
@group(1) @binding(2) var<uniform> sky: Sky;

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
#ifdef VOLUMETRIC
    @location(1) world: vec3<f32>,
#endif
    // A flat sky's distance from the camera along the ground, feet.
    @location(2) distance: f32,
};

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>) -> VertexOut {
    var out: VertexOut;
    var world = view.eye.xyz + position * sky.radius.x;
    out.uv = uv;
    out.distance = 0.0;
    if sky.flat.x > 0.5 {
        // `placeSky`: the plane goes with the camera across the world; a sky fixed in the world keeps its height.
        let free = sky.flat.y < -1.0e8;
        let base = select(0.0, max(0.0, view.eye.y - 200.0), free);
        world = vec3<f32>(view.eye.x + position.x, base + position.y, view.eye.z + position.z);
        world.y += select(sky.flat.y, view.eye.y, free);
        out.uv = world.xz / sky.flat.z;
        out.distance = length(world.xz - view.eye.xz);
    }
    out.clip = view.view_proj * vec4<f32>(world, 1.0);
#ifdef VOLUMETRIC
    out.world = world;
#endif
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    if sky.flat.x > 0.5 {
        // The art repeats across the world; it fades into the horizon from 0.4 of the view's reach to all of it.
        let art_c = textureSampleLevel(art, art_sampler, fract(in.uv), 0u, 0.0).rgb;
        // Not veiled by the fog as a volume: createFlatSky's material takes no `veilSky`.
        return vec4<f32>(mix(art_c, sky.cap.rgb, smoothstep(sky.radius.x * 0.4, sky.radius.x, in.distance)) * view.sky_light.w, 1.0);
    }
    // The dome's uvs go four times round; the cap's (x below 0) stay below.
    let c = textureSample(art, art_sampler, vec2<f32>(in.uv.x * 0.25 * sky_turns(textureDimensions(art)), in.uv.y), 0u);
#ifdef VOLUMETRIC
    return vec4<f32>(fog_sky(select(c.rgb, sky.cap.rgb, in.uv.x < 0.0) * view.sky_light.w, in.world), 1.0);
#else
    if in.uv.x < 0.0 {
        return vec4<f32>(sky.cap.rgb * view.sky_light.w, 1.0);
    }
    return vec4<f32>(c.rgb * view.sky_light.w, 1.0);
#endif
}
