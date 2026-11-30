// The lens (OpenMTM2 src/render/lens.js, "Lens effects"): three.js's UnrealBloomPass (the bright pass, five blurs and
// the composite) and the final pass that adds the glow and puts the picture on the screen through the curve, its
// corners darkened. t0 is the scene's picture (or TAA's steady one), t1 the glow, t2 what is drawn over the scene.
#import omc::post::{post, stage, Quad, quad, read, clean, t0, t1, t3, t4, t5}
#import omc::tone::tone_curve

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Quad {
    return quad(i);
}

// LuminosityHighPassShader, reading the scene and cleaning it as it reads it (lens.js `materialHighPassFilter`).
@fragment
fn fs_bright(q: Quad) -> @location(0) vec4<f32> {
    var texel = read(t0, q.uv);
    if post.flags.x > 0.5 {
        texel = vec4<f32>(clean(texel.rgb, q.uv), 1.0);
    }
    let v = dot(texel.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let alpha = smoothstep(post.glow.x, post.glow.x + post.glow.y, v);
    return mix(vec4<f32>(0.0), texel, alpha);
}

fn weight(i: u32) -> f32 {
    return stage.weights[i / 4u][i % 4u];
}

// The separable Gaussian of one size (`getSeperableBlurMaterial`), along `stage.size.zw`.
@fragment
fn fs_blur(q: Quad) -> @location(0) vec4<f32> {
    var sum = weight(0u);
    var color = read(t0, q.uv).rgb * sum;
    for (var i = 1u; i < stage.kernel.x; i++) {
        let w = weight(i);
        let off = stage.size.zw * stage.size.xy * f32(i);
        color += (read(t0, q.uv + off).rgb + read(t0, q.uv - off).rgb) * w;
        sum += 2.0 * w;
    }
    return vec4<f32>(color / sum, 1.0);
}

// The five blurs added up, each by its factor (`getCompositeMaterial`; the tints are white).
@fragment
fn fs_composite(q: Quad) -> @location(0) vec4<f32> {
    let f = stage.factors;
    let c = f[0].x * read(t0, q.uv) + f[0].y * read(t1, q.uv) + f[0].z * read(t3, q.uv) + f[0].w * read(t4, q.uv) + f[1].x * read(t5, q.uv);
    return post.glow.z * c;
}

// The final pass (lens.js `FINAL`): the scene cleaned (unless TAA cleaned it), the glow added, the curve or the
// screen's cut at white, the corners darkened. Its target encodes (an sRGB view), so the light is written as it is.
@fragment
fn fs_final(q: Quad) -> @location(0) vec4<f32> {
    var color = read(t0, q.uv).rgb;
    if post.flags.x > 0.5 {
        color = clean(color, q.uv);
    }
    color += read(t1, q.uv).rgb;
    color = max(color, vec3<f32>(0.0));
    // Under water the picture loses its red (game/water.js `UNDERWATER`, lens.js `uUnder`): `post.texel.w`, water.rs.
    color *= mix(vec3<f32>(1.0), vec3<f32>(0.5, 0.86, 0.95), post.texel.w);
    if post.flags.y > 0.5 {
        color = tone_curve(color);
    } else {
        color = min(color, vec3<f32>(1.0));
    }
    let off = (q.uv - 0.5) * 2.0;
    color *= 1.0 - mix(post.flags.z, 0.45, post.texel.w) * smoothstep(0.55, 1.45, length(off));
    return vec4<f32>(color, 1.0);
}
