// 4x4 Evolution's and MTM1's tire debris (OpenMTM2 src/render/evo-particles.js, src/render/mtm1-particles.js): the
// Evo particles as small squares facing the camera in their ground colour, a chunk or a leaf by their shape
// (`shapeTexture`: the shape worked out here, as the alpha test keeps it); MTM1's particles as points a pixel or two
// across (three.js `PointsMaterial`, `sizeAttenuation` false), and the marks on the ground as one 32 by 32 texture a
// marked cell laid over it. All unlit (`MeshBasicMaterial`) with the scene's fog, in the world's pass.
#import omc::view::{view, fog_mix, view_depth}
#import omc::light::tone
#ifdef VOLUMETRIC
#import omc::fog::fog_volume
#endif

struct Debris {
    // x, y: the picture's size in pixels; z: an MTM1 point's side in pixels.
    size: vec4<f32>,
};

@group(1) @binding(0) var<uniform> debris: Debris;
@group(1) @binding(1) var marks: texture_2d_array<f32>;
@group(1) @binding(2) var marks_sampler: sampler;

fn fogged(rgb: vec3<f32>, world: vec3<f32>, clip: vec2<f32>) -> vec3<f32> {
    let c = tone(rgb);
#ifdef VOLUMETRIC
    return fog_volume(c, world, view_depth(world), clip);
#else
    return fog_mix(c, view_depth(world));
#endif
}

struct SquareOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) colour: vec3<f32>,
    // The corner in -1 to 1, and z 1 for a leaf.
    @location(2) shape: vec3<f32>,
};

@vertex
fn vs_square(@location(0) pos: vec3<f32>, @location(1) colour: vec3<f32>, @location(2) shape: vec3<f32>) -> SquareOut {
    var o: SquareOut;
    o.world = pos;
    o.colour = colour;
    o.shape = shape;
    o.clip = view.view_proj * vec4<f32>(pos, 1.0);
    return o;
}

@fragment
fn fs_square(i: SquareOut) -> @location(0) vec4<f32> {
    if i.shape.z > 0.5 {
        // The leaf (`shapeTexture`'s right half): pointed at both ends, fuller toward its stem.
        let u = i.shape.x;
        let v = i.shape.y;
        let half = 0.42 * sqrt(max(0.0, 1.0 - u * u)) * (1.0 - 0.25 * u);
        let stem = u < -0.8 && abs(v) < 0.05;
        if abs(v) > half && !stem {
            discard;
        }
    }
    return vec4<f32>(fogged(i.colour, i.world, i.clip.xy), 1.0);
}

struct PointOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) colour: vec3<f32>,
};

@vertex
fn vs_point(@builtin(vertex_index) k: u32, @location(0) place: vec4<f32>, @location(1) colour: vec4<f32>) -> PointOut {
    var c = array<vec2<f32>, 6>(vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, -0.5), vec2<f32>(0.5, 0.5), vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, 0.5), vec2<f32>(-0.5, 0.5));
    var o: PointOut;
    o.world = place.xyz;
    o.colour = colour.rgb;
    let clip = view.view_proj * vec4<f32>(place.xyz, 1.0);
    // A square `size.z` pixels a side whatever its distance.
    let px = c[k] * debris.size.z * 2.0 / max(debris.size.xy, vec2<f32>(1.0));
    o.clip = vec4<f32>(clip.xy + px * clip.w, clip.zw);
    return o;
}

@fragment
fn fs_point(i: PointOut) -> @location(0) vec4<f32> {
    return vec4<f32>(fogged(i.colour, i.world, i.clip.xy), 1.0);
}

struct MarkOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) layer: u32,
};

@vertex
fn vs_mark(@location(0) pos: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) layer: u32) -> MarkOut {
    var o: MarkOut;
    o.world = pos;
    o.uv = uv;
    o.layer = layer;
    o.clip = view.view_proj * vec4<f32>(pos, 1.0);
    return o;
}

@fragment
fn fs_mark(i: MarkOut) -> @location(0) vec4<f32> {
    let c = textureSample(marks, marks_sampler, i.uv, i.layer);
    if c.a <= 0.0 {
        discard;
    }
    return vec4<f32>(fogged(c.rgb, i.world, i.clip.xy), c.a);
}
