// The ray-traced sun's rays, one a pixel for what is seen there (sun_pass.rs, docs/RAY_TRACING.md "Sun shadows"): the
// solid world is drawn first with no light, only how far it is and its normals (world.wgsl and ground.wgsl with SUN_PRE,
// view.wgsl `sun_from`); each pixel's ray starts from there, and what it meets is kept as a bit the world's shaders read
// as they light it (view.wgsl `sun_shadow_at`). A ray asked for as the world is lit is asked for by all that is drawn,
// what something nearer then hides too: grass asked for several a pixel.
enable wgpu_ray_query;
#import omc::view::{view, sun_blocked}

struct Place {
    // From the eye to what a pixel shows, a foot of view depth away: through the picture's top left corner, and what a
    // pixel across and one down add to it.
    corner: vec4<f32>,
    across: vec4<f32>,
    down: vec4<f32>,
    // The picture's width and height, pixels.
    size: vec4<u32>,
};

// A bit a pixel, eight across by four down a word, the words row by row (view.wgsl `sun_shadow_at` reads them).
@group(0) @binding(29) var<storage, read_write> sun_bits: array<u32>;
@group(0) @binding(30) var starts: texture_2d<u32>;
@group(0) @binding(31) var<uniform> place: Place;

var<workgroup> word: atomic<u32>;

@compute @workgroup_size(8, 4)
fn trace(@builtin(global_invocation_id) at: vec3<u32>, @builtin(workgroup_id) tile: vec3<u32>, @builtin(local_invocation_index) bit: u32) {
    if all(at.xy < place.size.xy) {
        let start = textureLoad(starts, vec2<i32>(at.xy), 0).xy;
        // 0: the sky, or what does not take the sun.
        let what = start.y >> 30u;
        if what != 0u {
            let px = vec2<f32>(at.xy);
            let depth = bitcast<f32>(start.x);
            let world = view.eye.xyz + (place.corner.xyz + place.across.xyz * (px.x + 0.5) + place.down.xyz * (px.y + 0.5)) * depth;
            let way = vec3<f32>(vec3<u32>(start.y, start.y >> 10u, start.y >> 20u) & vec3<u32>(1023u)) / 1023.0;
            if sun_blocked(px, world, normalize(way * 2.0 - 1.0), depth, what == 2u) {
                atomicOr(&word, 1u << bit);
            }
        }
    }
    workgroupBarrier();
    if bit == 0u {
        sun_bits[tile.y * ((place.size.x + 7u) >> 3u) + tile.x] = atomicLoad(&word);
    }
}
