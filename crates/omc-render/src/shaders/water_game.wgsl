// The game's own water (OpenMTM2 src/render/water-effects.js `createWaterSurface`, the "Reflective water" switch off):
// the eight RIPPL frames in their ping-pong order, one copy of a frame each 32 ft cell, at the weather's translucency,
// lit as three.js's MeshLambertMaterial lights it (render/track-scene.js `createWater`: from both sides, the sun's
// shadow on it in the enhanced look), and the scene's fog. vs_plane is the track's water (three worlds wide, moved by
// whole worlds with the camera), vs_lake a Community Patch 4 lake's sheet in each copy of the world drawn
// (render/lakes.js). fs_ice is the game's ice overlay in Snow (`SNOW0-3`, one image a cell parity, a tile every 64 ft,
// unlit), over the first copy of the world only, as OpenMTM2's one plane of it.
#import omc::view::{view, fog_mix, view_depth, sun_shadow}
#import omc::light::{lambert, tone}
#ifdef VOLUMETRIC
// Volumetric weather: the fog as a volume (fog.wgsl), as every material has it.
#import omc::fog::{fog_volume, fog_dissolve}
#endif

struct Water {
    // x: the track's water now (bob and all), y: the frames' opacity, z: the frame's layer, w: the ice's opacity.
    at: vec4<f32>,
    // xy: the plane's corner (scene x, z), z: its side (feet); w: the world's side (the ice's plane).
    plane: vec4<f32>,
    // MTM2's water reflections (water-mirror.js): the mirrored camera's projection times its view, and x 1 where its
    // picture is drawn this frame.
    mirror: mat4x4<f32>,
    mirror_on: vec4<f32>,
};

@group(1) @binding(0) var<uniform> water: Water;
@group(1) @binding(1) var frames: texture_2d_array<f32>;
@group(1) @binding(2) var frame_sampler: sampler;
@group(1) @binding(3) var ice: texture_2d<f32>;
@group(1) @binding(4) var ice_sampler: sampler;
@group(1) @binding(5) var mirror: texture_2d<f32>;
@group(1) @binding(6) var mirror_sampler: sampler;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) depth: f32,
};

fn out_at(world: vec3<f32>) -> Out {
    var o: Out;
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    o.world = world;
    o.depth = view_depth(world);
    return o;
}

// The track's water: a quad over three worlds about the camera's (`createWater`, `placeBlocks`), at its level.
@vertex
fn vs_plane(@builtin(vertex_index) i: u32) -> Out {
    // A strip whose first face looks up.
    let corner = vec2<f32>(f32((i >> 1u) & 1u), f32(i & 1u));
    let p = water.plane.xy + corner * water.plane.z;
    return out_at(vec3<f32>(p.x, water.at.x, p.y));
}

// The ice: one world's plane at the level and a little over it (0.04 ft), in the first copy of the world.
@vertex
fn vs_ice(@builtin(vertex_index) i: u32) -> Out {
    let corner = vec2<f32>(f32(i & 1u), f32((i >> 1u) & 1u));
    let side = water.plane.w;
    return out_at(vec3<f32>(corner.x * side, water.at.x + 0.04, -corner.y * side));
}

// A lake's sheet in copy `ii` of the world, where that copy is drawn.
@vertex
fn vs_lake(@location(0) position: vec3<f32>, @builtin(instance_index) ii: u32) -> Out {
    let copy = view.copies[ii];
    var o = out_at(position + vec3<f32>(copy.x, 0.0, copy.y));
    if copy.w == 0.0 {
        o.clip = vec4<f32>(0.0, 0.0, -1.0, 1.0);
    }
    return o;
}

@fragment
fn fs_main(in: Out, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // A frame a 32 ft cell (`texture.repeat` 8192 / 32 over a world's uv), game z down the picture.
    let uv = vec2<f32>(in.world.x, -in.world.z) / 32.0;
    let c = textureSample(frames, frame_sampler, uv, u32(water.at.z));
    // Seen from below the face is lit as its back (three.js DoubleSide flips the normal).
    let n = select(vec3<f32>(0.0, -1.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), front);
    var shadow = 1.0;
    if dot(n, view.sun.xyz) > 0.0 {
        shadow = sun_shadow(in.world, n, in.depth);
    }
    var lit = lambert(c.rgb, n, shadow);
    var alpha = c.a * water.at.y;
    // MTM2's water reflections: the water's colour at its own opacity over the world mirrored, and opaque.
    let m = water.mirror * vec4<f32>(in.world, 1.0);
    let muv = vec2<f32>(m.x / m.w * 0.5 + 0.5, 0.5 - m.y / m.w * 0.5);
    let mirrored = textureSampleLevel(mirror, mirror_sampler, muv, 0.0).rgb;
    if water.mirror_on.x > 0.5 && front {
        lit = mix(mirrored, lit, alpha);
        alpha = 1.0;
    }
    let rgb = tone(lit);
#ifdef VOLUMETRIC
    return vec4<f32>(fog_volume(rgb, in.world, in.depth, in.clip.xy), alpha * (1.0 - fog_dissolve(in.world)));
#else
    return vec4<f32>(fog_mix(rgb, in.depth), alpha);
#endif
}

@fragment
fn fs_ice(in: Out) -> @location(0) vec4<f32> {
    // The mosaic a tile every 64 ft (`texture.repeat` worldFt / 64), game z down the picture.
    let uv = vec2<f32>(in.world.x, -in.world.z) / 64.0;
    let c = textureSample(ice, ice_sampler, uv);
#ifdef VOLUMETRIC
    return vec4<f32>(fog_volume(tone(c.rgb), in.world, in.depth, in.clip.xy), c.a * water.at.w * (1.0 - fog_dissolve(in.world)));
#else
    return vec4<f32>(fog_mix(tone(c.rgb), in.depth), c.a * water.at.w);
#endif
}
