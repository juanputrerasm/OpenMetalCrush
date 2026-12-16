// The rays' texture atlas (an OpenMetalCrush desktop addition, docs/RAY_TRACING.md; rt.rs `Texels`): each layer of the
// track's texture arrays resampled once, as the track loads, into a single hardware `texture_2d_array` (`Rgba8UnormSrgb`
// read view, `Rgba8Unorm` storage write view) so every ray hit gets hardware bilinear filtering and sRGB decode.

// One array's pass: its first layer in the atlas, its layers, the square's side, the art's mip level that is about
// that side.
struct Job {
    first: u32,
    layers: u32,
    size: u32,
    level: f32,
};

@group(0) @binding(0) var art: texture_2d_array<f32>;
@group(0) @binding(1) var art_sampler: sampler;
@group(0) @binding(2) var atlas: texture_storage_2d_array<rgba8unorm, write>;
@group(0) @binding(3) var<uniform> job: Job;

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

@compute @workgroup_size(8, 8, 1)
fn resample(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= job.size || id.y >= job.size || id.z >= job.layers {
        return;
    }
    let uv = (vec2<f32>(id.xy) + 0.5) / f32(job.size);
    let c = textureSampleLevel(art, art_sampler, uv, id.z, job.level);
    textureStore(atlas, vec2<i32>(id.xy), i32(job.first + id.z), vec4<f32>(to_srgb(c.rgb), c.a));
}
