// The rays' texels (an OpenMetalCrush desktop addition, docs/RAY_TRACING.md; rt.rs `Texels`): each layer of the
// track's texture arrays resampled once, as the track loads, to a square of `size` texels in a storage buffer the
// rays read (rt.wgsl `rt_texel`). A bind group cannot hold a texture array per array beside the view's uniform, so the
// rays read the art from here. Each texel is sRGB-encoded RGBA, 8 bits a channel, as the art is stored.

// One array's pass: its first layer in the buffer, its layers, the square's side, the art's mip level that is about
// that side.
struct Job {
    first: u32,
    layers: u32,
    size: u32,
    level: f32,
};

// The words before the texels (rt.wgsl `RT_TEXELS_HEAD`): the first holds the side.
const HEAD: u32 = 4u;

@group(0) @binding(0) var art: texture_2d_array<f32>;
@group(0) @binding(1) var art_sampler: sampler;
@group(0) @binding(2) var<storage, read_write> texels: array<u32>;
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
    if id.x == 0u && id.y == 0u && id.z == 0u && job.first == 0u {
        texels[0] = job.size;
    }
    let uv = (vec2<f32>(id.xy) + 0.5) / f32(job.size);
    let c = textureSampleLevel(art, art_sampler, uv, id.z, job.level);
    let at = HEAD + ((job.first + id.z) * job.size + id.y) * job.size + id.x;
    texels[at] = pack4x8unorm(vec4<f32>(to_srgb(c.rgb), c.a));
}
