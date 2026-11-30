// 4x4 Evolution's grass (OpenMTM2 src/render/evo-grass.js; evo_grass.rs): a tuft a quad about its centre, turned to the
// camera, pressed down under the trucks, shrinking away over the outer fifth of its reach, cut out at half alpha. Lit
// as the ground under it: GRASS_LIT (the enhanced look) by the sun and the sky as flat ground facing up, the sun's
// shadows falling on it; else unlit, by the level's painted shade map's light.
#import omc::view::{view, fog_mix, view_depth, sun_shadow}
#import omc::light::{lambert, tone}
#ifdef VOLUMETRIC
#import omc::fog::fog_volume
#endif

struct Grass {
    // The camera's right and up (scene axes).
    right: vec4<f32>,
    up: vec4<f32>,
    // x: how far the grass reaches from the camera, scene feet (`grassFar`).
    far: vec4<f32>,
    // Each truck that presses the grass: scene x, z and its reach; a reach of 0 is no truck (`grassPressers`).
    pressers: array<vec4<f32>, 16>,
};

@group(1) @binding(0) var art: texture_2d<f32>;
@group(1) @binding(1) var art_sampler: sampler;
@group(1) @binding(2) var<uniform> grass: Grass;

// The quadrant UVs inside a slot (0x6356fc, 0x635700): an inset of 1/128 from each edge.
const UV_LO: f32 = 0.0078125;
const UV_HI: f32 = 0.4921875;

struct TuftIn {
    // The tuft's centre, scene feet.
    @location(0) centre: vec3<f32>,
    // Its half-size and how far a truck presses it down (`grassTuft`).
    @location(1) tuft: vec2<f32>,
    // The ground's light under it (`grassShade`) and its slot.
    @location(2) look: vec2<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) shade: f32,
    @location(2) world: vec3<f32>,
    @location(3) depth: f32,
};

@vertex
fn vs_main(t: TuftIn, @builtin(vertex_index) vi: u32) -> VertexOut {
    var corners = array<vec2<f32>, 6>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
    let corner = corners[vi];
    var p = t.centre;
    for (var i = 0; i < 16; i++) {
        let presser = grass.pressers[i];
        let off = t.centre.xz - presser.xy;
        if presser.z > 0.0 && dot(off, off) < presser.z * presser.z {
            p.y += t.tuft.y;
            break;
        }
    }
    let from_eye = t.centre.xz - view.eye.xz;
    let fade = 1.0 - smoothstep(grass.far.x * 0.8, grass.far.x, max(abs(from_eye.x), abs(from_eye.y)));
    p += (grass.right.xyz * corner.x + grass.up.xyz * corner.y) * t.tuft.x * fade;
    // Bit 0 of the slot moves u by a half, bit 1 v; rows of the art run from the top, so v grows downward.
    let slot = u32(t.look.y);
    let at = vec2<f32>(select(0.0, 0.5, (slot & 1u) != 0u), select(0.0, 0.5, (slot & 2u) != 0u));
    var out: VertexOut;
    out.clip = view.view_proj * vec4<f32>(p, 1.0);
    out.uv = at + vec2<f32>(select(UV_HI, UV_LO, corner.x < 0.0), select(UV_LO, UV_HI, corner.y < 0.0));
    out.shade = t.look.x;
    out.world = p;
    out.depth = view_depth(p);
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let c = textureSample(art, art_sampler, in.uv);
    // `alphaTest: 0.5`.
    if c.a < 0.5 {
        discard;
    }
    var rgb = c.rgb * in.shade;
#ifdef GRASS_LIT
    // Every tuft faces up for the light, as the flat ground it stands on.
    let n = vec3<f32>(0.0, 1.0, 0.0);
    var shadow = 1.0;
    if view.sun.y > 0.0 {
        shadow = sun_shadow(in.world, n, in.depth);
    }
    rgb = lambert(rgb, n, shadow);
#endif
    rgb = tone(rgb);
#ifdef VOLUMETRIC
    return vec4<f32>(fog_volume(rgb, in.world, in.depth, in.clip.xy), 1.0);
#else
    return vec4<f32>(fog_mix(rgb, in.depth), 1.0);
#endif
}
