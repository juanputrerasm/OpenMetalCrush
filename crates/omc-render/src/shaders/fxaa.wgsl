// FXAA 3.11 as three.js's FXAAShader (OpenMTM2 src/render/aa.js `filter`, game/aa.js "fxaa"): one pass over the
// encoded picture (t0, read through a view without the sRGB encoding), written to a target that does not encode again.
#import omc::post::{post, Quad, quad, t0, linear_sampler}

const SAMPLES: i32 = 5;
const EDGE: f32 = 0.2;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Quad {
    return quad(i);
}

fn at(p: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t0, linear_sampler, p, 0.0);
}

fn contrast(a: vec4<f32>, b: vec4<f32>) -> f32 {
    let d = abs(a - b);
    return max(max(max(d.r, d.g), d.b), d.a);
}

@fragment
fn fs_main(q: Quad) -> @location(0) vec4<f32> {
    let pos = q.uv;
    let r = post.texel.xy;
    let inv_edge = 1.0 / EDGE;
    let m = at(pos);
    var n = at(pos + vec2<f32>(0.0, -1.0) * r);
    var s = at(pos + vec2<f32>(0.0, 1.0) * r);
    let e = at(pos + vec2<f32>(1.0, 0.0) * r);
    let w = at(pos + vec2<f32>(-1.0, 0.0) * r);
    let cn = contrast(m, n);
    let cs = contrast(m, s);
    let ce = contrast(m, e);
    let cw = contrast(m, w);
    if max(max(max(cn, cs), ce), cw) < EDGE {
        return m;
    }
    var relative = ((cn + cs) - (ce + cw)) * inv_edge;
    var horz = relative > 0.0;
    if abs(relative) < 0.3 {
        let dx = select(-1.0, 1.0, ce > cw);
        let dy = select(-1.0, 1.0, cs > cn);
        let along_h = at(pos + vec2<f32>(dx, -dy) * r);
        let along_v = at(pos + vec2<f32>(-dx, dy) * r);
        relative = (contrast(m, along_v) - contrast(m, along_h)) * inv_edge;
        if abs(relative) < 0.3 {
            // A 45 degree edge.
            return mix(m, (n + s + e + w) * 0.25, 0.4);
        }
        horz = relative > 0.0;
    }
    if !horz {
        n = w;
        s = e;
    }
    if contrast(m, n) <= contrast(m, s) {
        n = s;
    }
    let off = vec2<f32>(select(0.0, r.x, horz), select(r.y, 0.0, horz));
    var done_n = false;
    var done_p = false;
    var nd = 0.0;
    var pd = 0.0;
    var used_n = 0;
    var used_p = 0;
    for (var i = 0; i < SAMPLES; i++) {
        let inc = f32(i + 1);
        if !done_n {
            nd += inc;
            let end_n = at(pos + off * nd);
            done_n = contrast(end_n, m) > contrast(end_n, n);
            used_n = i;
        }
        if !done_p {
            pd += inc;
            let end_p = at(pos - off * pd);
            done_p = contrast(end_p, m) > contrast(end_p, n);
            used_p = i;
        }
        if done_n || done_p {
            break;
        }
    }
    if !done_p && !done_n {
        return m;
    }
    var dist = min(select(1.0, f32(used_n) / f32(SAMPLES - 1), done_n), select(1.0, f32(used_p) / f32(SAMPLES - 1), done_p));
    dist = 1.0 - pow(dist, 0.5);
    return mix(m, n, dist * 0.5);
}
