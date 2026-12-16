// The sun, the moon and MTM2's lens flare (OpenMTM2 src/render/sun-flare.js), the enhanced look's. The disc (SUN02,
// added; MOON, blended) stands in the sky where the sun is, a quad facing the eye, behind everything the world drew (at
// the far plane, after the sky dome). The flare's layers are drawn over the finished frame in the window's pixels, each
// along the line from the screen's centre through the sun, added to the picture at the share of the rays that reach
// the sun, and of it the share the realistic sky's clouds let through.
#import omc::view::view

struct Flare {
    // The disc's centre in the scene (xyz) and its half size (w); the eye's right and up; the picture's half size in
    // pixels (the layers').
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    d: vec4<f32>,
};

@group(1) @binding(0) var art: texture_2d<f32>;
@group(1) @binding(1) var art_sampler: sampler;
@group(2) @binding(0) var<uniform> flare: Flare;
// How much of the sun shows through the sky's clouds (real_sky.rs `sun_seen_view`): r, 0 to 1.
@group(2) @binding(1) var sun_seen: texture_2d<f32>;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) opacity: f32,
};

fn corner(i: u32) -> vec2<f32> {
    let k = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u)[i % 6u];
    return array<vec2<f32>, 4>(vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, -0.5), vec2<f32>(0.5, 0.5), vec2<f32>(-0.5, 0.5))[k];
}

@vertex
fn vs_disc(@builtin(vertex_index) vi: u32) -> Out {
    let q = corner(vi);
    let p = flare.a.xyz + (flare.b.xyz * q.x + flare.c.xyz * q.y) * flare.a.w * 2.0;
    var out: Out;
    out.clip = view.view_proj * vec4<f32>(p, 1.0);
    // Behind everything the world drew: at the far plane, as the sky.
    out.clip.z = out.clip.w;
    // three.js's sprite: uv y up over art whose rows run from the top (flipY false), as OpenMTM2 draws it.
    out.uv = vec2<f32>(q.x + 0.5, q.y + 0.5);
    out.opacity = 1.0;
    return out;
}

// A layer: its centre in pixels from the picture's middle (y up) and its size in pixels, its texture rectangle (0 to
// 1), its opacity.
struct Layer {
    @location(0) place: vec4<f32>,
    @location(1) rect: vec4<f32>,
    @location(2) opacity: f32,
};

@vertex
fn vs_layer(@builtin(vertex_index) vi: u32, l: Layer) -> Out {
    let q = corner(vi);
    let px = l.place.xy + q * l.place.z;
    var out: Out;
    out.clip = vec4<f32>(px / flare.d.xy, 0.0, 1.0);
    // PlaneGeometry's corners: the texture's rows run down the image, v = y / 256.
    out.uv = vec2<f32>(mix(l.rect.x, l.rect.z, q.x + 0.5), mix(l.rect.w, l.rect.y, q.y + 0.5));
    // Dimmed as the realistic sky's clouds hide the sun (a white texel with the game's sky).
    out.opacity = l.opacity * textureLoad(sun_seen, vec2<i32>(0, 0), 0).r;
    return out;
}

// The art as the window's encoding holds it, added (or blended) at its opacity: the pass draws through the target's
// view without the sRGB encoding, as three.js's materials with `toneMapped: false` add to the canvas.
@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    let t = textureSample(art, art_sampler, in.uv);
    return vec4<f32>(t.rgb, t.a * in.opacity);
}
