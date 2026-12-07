// Robust Contrast Adaptive Sharpening (RCAS, based on AMD FidelityFX FSR 1.0 RCAS):
// 5-tap cross sharpening in display/gamma space with local contrast-limited negative lobe to restore
// detail after temporal upscaling (TAAU) without haloing or ringing.
#import omc::post::{post, Quad, quad, t0}

// Maximum sharpening limit (0.25 - 1/16, matching FidelityFX FSR_RCAS_LIMIT).
const RCAS_LIMIT: f32 = 0.1875;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Quad {
    return quad(i);
}

fn luma(c: vec3<f32>) -> f32 {
    return c.g * 0.5 + (c.r + c.b) * 0.25;
}

@fragment
fn fs_main(q: Quad) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(t0));
    let p = clamp(vec2<i32>(q.clip.xy), vec2<i32>(0), size - 1);
    let e = textureLoad(t0, p, 0).rgb;
    let strength = clamp(post.extra.x, 0.0, 1.0);
    if strength <= 0.001 {
        return vec4<f32>(e, 1.0);
    }

    let b = textureLoad(t0, clamp(p + vec2<i32>(0, -1), vec2<i32>(0), size - 1), 0).rgb;
    let d = textureLoad(t0, clamp(p + vec2<i32>(-1, 0), vec2<i32>(0), size - 1), 0).rgb;
    let f = textureLoad(t0, clamp(p + vec2<i32>(1, 0), vec2<i32>(0), size - 1), 0).rgb;
    let h = textureLoad(t0, clamp(p + vec2<i32>(0, 1), vec2<i32>(0), size - 1), 0).rgb;

    // Luma noise suppression so flat noisy areas do not amplify grain.
    let lb = luma(b);
    let ld = luma(d);
    let le = luma(e);
    let lf = luma(f);
    let lh = luma(h);
    var nz = 0.25 * (lb + ld + lf + lh) - le;
    let lmax = max(max(lb, ld), max(le, max(lf, lh)));
    let lmin = min(min(lb, ld), min(le, min(lf, lh)));
    nz = clamp(abs(nz) / max(lmax - lmin, 1e-4), 0.0, 1.0);
    let noise_fade = 1.0 - 0.5 * nz;

    // Per-channel min/max of the 4-neighbour cross (without centre).
    let mn4 = min(min(b, d), min(f, h));
    let mx4 = max(max(b, d), max(f, h));

    // Peak limits for a non-clipping negative lobe.
    let hit_min = min(mn4, e) / max(4.0 * mx4, vec3<f32>(1e-4));
    let hit_max = (vec3<f32>(1.0) - max(mx4, e)) / min(4.0 * mn4 - vec3<f32>(4.0), vec3<f32>(-1e-4));
    let lobe_rgb = max(-hit_min, hit_max);
    let lobe = max(-RCAS_LIMIT, min(max(lobe_rgb.r, max(lobe_rgb.g, lobe_rgb.b)), 0.0)) * strength * noise_fade;

    let out_rgb = clamp((lobe * (b + d + f + h) + e) / (4.0 * lobe + 1.0), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(out_rgb, 1.0);
}
