// 4x4 Evolution's AI life drawn (OpenMTM2 src/render/evo-life.js; evo_life.rs): each bird the level's BIRD.SMF from the
// track's vertices, turned along its flight, its wing frame a blend of the model's two nearest frames (three.js's morph
// targets), lit and fogged as world.wgsl lights and fogs a placed model.
#import omc::view::{view, fog_mix, view_depth, sun_shadow}
#import omc::light::{lambert, tone}
#ifdef VOLUMETRIC
#import omc::fog::fog_volume
#endif

struct Bird {
    model: mat4x4<f32>,
    // Up to four frames and their weights (two for a bird; the pterodactyl's spline through four, heli-object.js).
    frames: vec4<f32>,
    weights: vec4<f32>,
};

struct Life {
    // x: the mesh's first vertex in the track's vertex buffer; y: its vertices; z: how many birds.
    mesh: vec4<u32>,
};

@group(1) @binding(0) var art: texture_2d_array<f32>;
@group(1) @binding(1) var art_sampler: sampler;
// Every frame's positions, then every frame's normals: frame f's vertex v at f * vertices + v.
@group(2) @binding(0) var<storage, read> frames: array<vec4<f32>>;
@group(2) @binding(1) var<storage, read> birds: array<Bird>;
@group(2) @binding(2) var<uniform> life: Life;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) flags: u32,
    @location(4) normal: vec3<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) flags: u32,
    @location(3) depth: f32,
    @location(4) world: vec3<f32>,
    @location(5) normal: vec3<f32>,
};

@vertex
fn vs_main(v: VertexIn, @builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VertexOut {
    let bird = birds[ii];
    let n = life.mesh.y;
    let k = vi - life.mesh.x;
    let normals = arrayLength(&frames) / 2u;
    var local = vec3<f32>(0.0);
    var normal = vec3<f32>(0.0);
    for (var j = 0u; j < 4u; j++) {
        let w = bird.weights[j];
        if w != 0.0 {
            let f = u32(bird.frames[j]);
            local += w * frames[f * n + k].xyz;
            normal += w * frames[normals + f * n + k].xyz;
        }
    }
    let world = (bird.model * vec4<f32>(local, 1.0)).xyz;
    var out: VertexOut;
    out.clip = view.view_proj * vec4<f32>(world, 1.0);
    out.uv = v.uv;
    out.color = v.color;
    out.flags = v.flags;
    out.depth = view_depth(world);
    out.world = world;
    out.normal = normalize((bird.model * vec4<f32>(normal, 0.0)).xyz + vec3<f32>(0.0, 1e-6, 0.0));
    return out;
}

@fragment
fn fs_main(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // The layer is bits 0 to 7 (renderer.rs `material_vertex`).
    let layer = in.flags & 0xffu;
    let c = textureSample(art, art_sampler, in.uv, layer) * in.color;
    if ((in.flags >> 18u) & 1u) != 0u && c.a < 0.5 {
        discard;
    }
    var rgb = c.rgb;
    if ((in.flags >> 19u) & 1u) != 0u {
        var n = normalize(in.normal);
        if !front {
            n = -n;
        }
        var shadow = 1.0;
        if dot(n, view.sun.xyz) > 0.0 {
            shadow = sun_shadow(in.world, n, in.depth);
        }
        rgb = lambert(rgb, n, shadow);
    }
    rgb = tone(rgb);
#ifdef VOLUMETRIC
    return vec4<f32>(fog_volume(rgb, in.world, in.depth, in.clip.xy), c.a);
#else
    return vec4<f32>(fog_mix(rgb, in.depth), c.a);
#endif
}
