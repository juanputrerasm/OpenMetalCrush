// SMAA 1x Medium with colour edge detection, as three.js's SMAAPass (SMAAShader.js v2.8 port; OpenMTM2 src/render/aa.js
// `filter`, game/aa.js "smaa"): three passes, the edges, the blending weights (with the area and search lookup
// textures), and the blend. The WebGL port's coordinates run up the picture: `gl` turns ours into them, and a render
// target is read through `rt`, which turns them back, so the port's signs stand as they are. The lookup textures were
// uploaded unflipped in both, and are read as they are.
#import omc::post::{post, Quad, quad, t0, t1, t3, t4, linear_sampler, nearest_sampler}

const THRESHOLD: f32 = 0.1;
const MAX_SEARCH_STEPS: i32 = 8;
const AREATEX_MAX_DISTANCE: f32 = 16.0;
const AREATEX_PIXEL_SIZE: vec2<f32> = vec2<f32>(1.0 / 160.0, 1.0 / 560.0);
const AREATEX_SUBTEX_SIZE: f32 = 1.0 / 7.0;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Quad {
    return quad(i);
}

fn gl(uv: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(uv.x, 1.0 - uv.y);
}

fn rt(t: texture_2d<f32>, c: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t, linear_sampler, vec2<f32>(c.x, 1.0 - c.y), 0.0);
}

fn delta(a: vec3<f32>, b: vec3<f32>) -> f32 {
    let t = abs(a - b);
    return max(max(t.r, t.g), t.b);
}

// SMAAColorEdgeDetectionPS, t0 the encoded picture.
@fragment
fn fs_edges(q: Quad) -> @location(0) vec4<f32> {
    let tc = gl(q.uv);
    let r = post.texel.xy;
    let o0 = tc.xyxy + r.xyxy * vec4<f32>(-1.0, 0.0, 0.0, 1.0);
    let o1 = tc.xyxy + r.xyxy * vec4<f32>(1.0, 0.0, 0.0, -1.0);
    let o2 = tc.xyxy + r.xyxy * vec4<f32>(-2.0, 0.0, 0.0, 2.0);
    let c = rt(t0, tc).rgb;
    var d = vec4<f32>(delta(c, rt(t0, o0.xy).rgb), delta(c, rt(t0, o0.zw).rgb), 0.0, 0.0);
    var edges = step(vec2<f32>(THRESHOLD), d.xy);
    if dot(edges, vec2<f32>(1.0)) == 0.0 {
        discard;
    }
    d.z = delta(c, rt(t0, o1.xy).rgb);
    d.w = delta(c, rt(t0, o1.zw).rgb);
    var max_delta = max(max(max(d.x, d.y), d.z), d.w);
    d.z = delta(c, rt(t0, o2.xy).rgb);
    d.w = delta(c, rt(t0, o2.zw).rgb);
    max_delta = max(max(max_delta, d.z), d.w);
    edges *= step(vec2<f32>(0.5 * max_delta), d.xy);
    return vec4<f32>(edges, 0.0, 0.0);
}

fn search_length(e: vec2<f32>, bias: f32, scale: f32) -> f32 {
    let c = vec2<f32>(bias + e.x * scale, e.y);
    return 255.0 * textureSampleLevel(t4, nearest_sampler, c, 0.0).r;
}

fn search_x_left(start: vec2<f32>, end: f32) -> f32 {
    let r = post.texel.xy;
    var tc = start;
    var e = vec2<f32>(0.0, 1.0);
    for (var i = 0; i < MAX_SEARCH_STEPS; i++) {
        e = rt(t0, tc).rg;
        tc -= vec2<f32>(2.0, 0.0) * r;
        if !(tc.x > end && e.g > 0.8281 && e.r == 0.0) {
            break;
        }
    }
    tc.x += 0.25 * r.x;
    tc.x += r.x;
    tc.x += 2.0 * r.x;
    tc.x -= r.x * search_length(e, 0.0, 0.5);
    return tc.x;
}

fn search_x_right(start: vec2<f32>, end: f32) -> f32 {
    let r = post.texel.xy;
    var tc = start;
    var e = vec2<f32>(0.0, 1.0);
    for (var i = 0; i < MAX_SEARCH_STEPS; i++) {
        e = rt(t0, tc).rg;
        tc += vec2<f32>(2.0, 0.0) * r;
        if !(tc.x < end && e.g > 0.8281 && e.r == 0.0) {
            break;
        }
    }
    tc.x -= 0.25 * r.x;
    tc.x -= r.x;
    tc.x -= 2.0 * r.x;
    tc.x += r.x * search_length(e, 0.5, 0.5);
    return tc.x;
}

fn search_y_up(start: vec2<f32>, end: f32) -> f32 {
    let r = post.texel.xy;
    var tc = start;
    var e = vec2<f32>(1.0, 0.0);
    for (var i = 0; i < MAX_SEARCH_STEPS; i++) {
        e = rt(t0, tc).rg;
        tc += vec2<f32>(0.0, 2.0) * r;
        if !(tc.y > end && e.r > 0.8281 && e.g == 0.0) {
            break;
        }
    }
    tc.y -= 0.25 * r.y;
    tc.y -= r.y;
    tc.y -= 2.0 * r.y;
    tc.y += r.y * search_length(e.gr, 0.0, 0.5);
    return tc.y;
}

fn search_y_down(start: vec2<f32>, end: f32) -> f32 {
    let r = post.texel.xy;
    var tc = start;
    var e = vec2<f32>(1.0, 0.0);
    for (var i = 0; i < MAX_SEARCH_STEPS; i++) {
        e = rt(t0, tc).rg;
        tc -= vec2<f32>(0.0, 2.0) * r;
        if !(tc.y < end && e.r > 0.8281 && e.g == 0.0) {
            break;
        }
    }
    tc.y += 0.25 * r.y;
    tc.y += r.y;
    tc.y += 2.0 * r.y;
    tc.y -= r.y * search_length(e.gr, 0.5, 0.5);
    return tc.y;
}

fn area(dist: vec2<f32>, e1: f32, e2: f32, offset: f32) -> vec2<f32> {
    var tc = AREATEX_MAX_DISTANCE * round(4.0 * vec2<f32>(e1, e2)) + dist;
    tc = AREATEX_PIXEL_SIZE * tc + 0.5 * AREATEX_PIXEL_SIZE;
    tc.y += AREATEX_SUBTEX_SIZE * offset;
    return textureSampleLevel(t3, linear_sampler, tc, 0.0).rg;
}

// SMAABlendingWeightCalculationPS, t0 the edges, t3 the area texture, t4 the search texture.
@fragment
fn fs_weights(q: Quad) -> @location(0) vec4<f32> {
    let tc = gl(q.uv);
    let r = post.texel.xy;
    let pix = tc / r;
    let o0 = tc.xyxy + r.xyxy * vec4<f32>(-0.25, 0.125, 1.25, 0.125);
    let o1 = tc.xyxy + r.xyxy * vec4<f32>(-0.125, 0.25, -0.125, -1.25);
    let o2 = vec4<f32>(o0.xz, o1.yw) + vec4<f32>(-2.0, 2.0, -2.0, 2.0) * r.xxyy * f32(MAX_SEARCH_STEPS);
    var weights = vec4<f32>(0.0);
    let e = rt(t0, tc).rg;
    if e.g > 0.0 {
        var coords = vec2<f32>(search_x_left(o0.xy, o2.x), o1.y);
        var d = vec2<f32>(coords.x, 0.0);
        let e1 = rt(t0, coords).r;
        coords.x = search_x_right(o0.zw, o2.y);
        d.y = coords.x;
        d = d / r.x - pix.x;
        let sqrt_d = sqrt(abs(d));
        coords.y -= r.y;
        let e2 = rt(t0, coords + vec2<f32>(1.0, 0.0) * r).r;
        let w = area(sqrt_d, e1, e2, 0.0);
        weights.r = w.x;
        weights.g = w.y;
    }
    if e.r > 0.0 {
        var coords = vec2<f32>(o0.x, search_y_up(o1.xy, o2.z));
        var d = vec2<f32>(coords.y, 0.0);
        let e1 = rt(t0, coords).g;
        coords.y = search_y_down(o1.zw, o2.w);
        d.y = coords.y;
        d = d / r.y - pix.y;
        let sqrt_d = sqrt(abs(d));
        coords.y -= r.y;
        let e2 = rt(t0, coords + vec2<f32>(0.0, 1.0) * r).g;
        let w = area(sqrt_d, e1, e2, 0.0);
        weights.b = w.x;
        weights.a = w.y;
    }
    return weights;
}

// SMAANeighborhoodBlendingPS, t0 the encoded picture, t1 the weights.
@fragment
fn fs_blend(q: Quad) -> @location(0) vec4<f32> {
    var tc = gl(q.uv);
    let r = post.texel.xy;
    let o1 = tc.xyxy + r.xyxy * vec4<f32>(1.0, 0.0, 0.0, -1.0);
    var a = vec4<f32>(0.0);
    let xz = rt(t1, tc);
    a.x = xz.x;
    a.z = xz.z;
    a.y = rt(t1, o1.zw).g;
    a.w = rt(t1, o1.xy).a;
    if dot(a, vec4<f32>(1.0)) < 1e-5 {
        return rt(t0, tc);
    }
    var off = vec2<f32>(select(-a.b, a.a, a.a > a.b), select(a.r, -a.g, a.g > a.r));
    if abs(off.x) > abs(off.y) {
        off.y = 0.0;
    } else {
        off.x = 0.0;
    }
    var c = rt(t0, tc);
    tc += sign(off) * r;
    var cop = rt(t0, tc);
    let s = select(abs(off.y), abs(off.x), abs(off.x) > abs(off.y));
    // The WebGL port's gamma correction.
    c = vec4<f32>(pow(c.rgb, vec3<f32>(2.2)), c.a);
    cop = vec4<f32>(pow(cop.rgb, vec3<f32>(2.2)), cop.a);
    let mixed = mix(c, cop, s);
    return vec4<f32>(pow(mixed.rgb, vec3<f32>(1.0 / 2.2)), mixed.a);
}
