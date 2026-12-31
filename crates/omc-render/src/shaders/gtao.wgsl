// Ground-Truth Ambient Occlusion (GTAO, Jimenez et al. 2016):
//  - `fs_gtao`: half-resolution horizon-based ambient occlusion from the scene depth buffer, writing (visibility, linear_depth).
//  - `fs_gtao_apply`: full-resolution depth-aware cross-bilateral filter and multi-bounce modulation over the scene picture
//    (post.wgsl `ao_seen`, `ao_lit`), where no TAA follows: TAA's pass lays it on itself (post.rs `Chain::ao_in_taa`).
//  - `fs_rtao` with RTAO: the half-resolution pass's (visibility, linear_depth) by rays into the scene (rt.wgsl, its
//    group 1 with RT_IN_POST), an OpenMetalCrush desktop addition (docs/RAY_TRACING.md), applied as GTAO's is. It
//    keeps a separate depth and normal checked history in all AA modes.
// Supports both single-sample depth and MSAA depth (`DEPTH_MS`).
enable wgpu_ray_query;
#import omc::post::{post, Quad, quad, t0, t1, t2, linear_sampler, scene_depth, ao_seen, ao_lit}
#ifdef RTAO
#import omc::rt::{rt_nearest, rt_hemisphere, RT_MASK_ALL, RT_MASK_CARDS, RT_MASK_UNCAST}
#endif

const PI: f32 = 3.14159265;
const HALF_PI: f32 = 1.57079633;
// World-space occlusion radius in feet (proportioned for 14 ft trucks and 32 ft terrain cells).
const RADIUS_FT: f32 = 6.0;
const SLICES: u32 = 2u;
const STEPS: u32 = 4u;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Quad {
    return quad(i);
}

fn load_depth(p: vec2<i32>, size: vec2<i32>) -> f32 {
    return textureLoad(scene_depth, clamp(p, vec2<i32>(0), size - 1), 0);
}

fn view_pos(uv: vec2<f32>, d: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    let h = post.inv_proj * ndc;
    return h.xyz / h.w;
}

fn view_pos_px(p: vec2<i32>, size: vec2<i32>) -> vec3<f32> {
    let cp = clamp(p, vec2<i32>(0), size - 1);
    let d = textureLoad(scene_depth, cp, 0);
    let uv = (vec2<f32>(cp) + 0.5) / vec2<f32>(size);
    return view_pos(uv, d);
}

// Interleaved gradient noise (Jimenez 2014).
fn ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

fn integrate_arc(h1: f32, h2: f32, n: f32, cos_n: f32) -> f32 {
    let sin_n = sin(n);
    let a = -cos(2.0 * h1 - n) + cos_n + 2.0 * h1 * sin_n;
    let b = -cos(2.0 * h2 - n) + cos_n + 2.0 * h2 * sin_n;
    return 0.25 * (a + b);
}

@fragment
fn fs_gtao(q: Quad) -> @location(0) vec4<f32> {
    let depth_size = vec2<i32>(textureDimensions(scene_depth));
    let half_px = vec2<i32>(q.clip.xy);
    let p = clamp(half_px * 2, vec2<i32>(0), depth_size - 1);
    let d = load_depth(p, depth_size);
    if d >= 0.99999 {
        return vec4<f32>(1.0, 1.0e5, 0.0, 1.0);
    }
    let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(depth_size);
    let pos = view_pos(uv, d);
    let dist = max(-pos.z, 0.1);
    let fade = 1.0 - smoothstep(350.0, 700.0, dist);
    if fade <= 0.001 {
        return vec4<f32>(1.0, dist, 0.0, 1.0);
    }
    let view_dir = normalize(-pos);

    // Reconstruct view-space normal using minimum-depth-difference neighbors to prevent silhouette halos.
    let p_l = view_pos_px(p + vec2<i32>(-1, 0), depth_size);
    let p_r = view_pos_px(p + vec2<i32>(1, 0), depth_size);
    let p_u = view_pos_px(p + vec2<i32>(0, -1), depth_size);
    let p_d = view_pos_px(p + vec2<i32>(0, 1), depth_size);
    let dx = select(pos - p_l, p_r - pos, abs(p_r.z - pos.z) < abs(pos.z - p_l.z));
    let dy = select(pos - p_u, p_d - pos, abs(p_d.z - pos.z) < abs(pos.z - p_u.z));
    var normal = cross(dy, dx);
    let n_len = length(normal);
    normal = select(vec3<f32>(0.0, 0.0, 1.0), normal / n_len, n_len > 1e-6);
    if dot(normal, view_dir) < 0.0 {
        normal = -normal;
    }

    // Screen-space sampling radius in full-res pixels.
    let proj_scale = abs(post.proj[1][1]) * 0.5 * f32(depth_size.y);
    let screen_r = clamp(RADIUS_FT * proj_scale / dist, 3.0, 48.0);
    let temporal = post.extra.z * 0.61803399;
    let noise_phi = fract(ign(q.clip.xy) + temporal);
    let noise_step = fract(ign(q.clip.xy + vec2<f32>(17.0, 31.0)) + temporal * 1.32471796);
    let inv_radius2 = 1.0 / (RADIUS_FT * RADIUS_FT);

    var vis_sum = 0.0;
    for (var s = 0u; s < SLICES; s++) {
        let phi = (f32(s) + noise_phi) * (PI / f32(SLICES));
        // Screen-space step direction (note: screen +y is view -y).
        let omega = vec2<f32>(cos(phi), sin(phi));
        let slice_dir = vec3<f32>(omega.x, -omega.y, 0.0);
        let ortho_dir = slice_dir - dot(slice_dir, view_dir) * view_dir;
        let axis = cross(slice_dir, view_dir);
        let axis_len = length(axis);
        let axis_n = select(vec3<f32>(0.0, 1.0, 0.0), axis / axis_len, axis_len > 1e-5);
        let proj_n = normal - axis_n * dot(normal, axis_n);
        let proj_n_len = max(length(proj_n), 1e-4);
        let cos_n = clamp(dot(proj_n, view_dir) / proj_n_len, -1.0, 1.0);
        let sign_n = select(-1.0, 1.0, dot(ortho_dir, proj_n) >= 0.0);
        let n_angle = sign_n * acos(cos_n);

        var cos_h1 = -1.0;
        var cos_h2 = -1.0;
        for (var k = 0u; k < STEPS; k++) {
            let t = (f32(k) + 0.25 + 0.75 * noise_step) / f32(STEPS);
            let step_px = max(1.0, t * t * screen_r);
            let off = omega * step_px;

            // Positive direction along the slice.
            let q1 = p + vec2<i32>(round(off));
            if all(q1 >= vec2<i32>(0)) && all(q1 < depth_size) {
                let d1 = load_depth(q1, depth_size);
                if d1 < 0.99999 {
                    let s1 = view_pos((vec2<f32>(q1) + 0.5) / vec2<f32>(depth_size), d1) - pos;
                    let len2 = dot(s1, s1);
                    if len2 > 1e-4 {
                        let inv_len = inverseSqrt(len2);
                        let falloff = clamp(1.0 - len2 * inv_radius2, 0.0, 1.0);
                        let c = dot(s1, view_dir) * inv_len;
                        // Pull distant samples smoothly back toward the unoccluded horizon so foreground edges do not halo.
                        cos_h2 = max(cos_h2, mix(-1.0, c, falloff * falloff));
                    }
                }
            }

            // Negative direction along the slice.
            let q2 = p - vec2<i32>(round(off));
            if all(q2 >= vec2<i32>(0)) && all(q2 < depth_size) {
                let d2 = load_depth(q2, depth_size);
                if d2 < 0.99999 {
                    let s2 = view_pos((vec2<f32>(q2) + 0.5) / vec2<f32>(depth_size), d2) - pos;
                    let len2 = dot(s2, s2);
                    if len2 > 1e-4 {
                        let inv_len = inverseSqrt(len2);
                        let falloff = clamp(1.0 - len2 * inv_radius2, 0.0, 1.0);
                        let c = dot(s2, view_dir) * inv_len;
                        cos_h1 = max(cos_h1, mix(-1.0, c, falloff * falloff));
                    }
                }
            }
        }

        let h1 = n_angle + max(-acos(clamp(cos_h1, -1.0, 1.0)) - n_angle, -HALF_PI);
        let h2 = n_angle + min(acos(clamp(cos_h2, -1.0, 1.0)) - n_angle, HALF_PI);
        vis_sum += proj_n_len * integrate_arc(h1, h2, n_angle, cos_n);
    }

    let ao = clamp(vis_sum / f32(SLICES), 0.0, 1.0);
    return vec4<f32>(mix(1.0, ao, fade), dist, 0.0, 1.0);
}

#ifdef RTAO
const RTAO_RADIUS_FT: f32 = 12.0;

// The view-space normal at full-resolution pixel `p` (`pos` its point, `view_dir` the way to the eye) from the nearer
// of its neighbours each way, as `fs_gtao` takes it, so a silhouette's edge takes no halo.
fn normal_at(p: vec2<i32>, size: vec2<i32>, pos: vec3<f32>, view_dir: vec3<f32>) -> vec3<f32> {
    let p_l = view_pos_px(p + vec2<i32>(-1, 0), size);
    let p_r = view_pos_px(p + vec2<i32>(1, 0), size);
    let p_u = view_pos_px(p + vec2<i32>(0, -1), size);
    let p_d = view_pos_px(p + vec2<i32>(0, 1), size);
    let dx = select(pos - p_l, p_r - pos, abs(p_r.z - pos.z) < abs(pos.z - p_l.z));
    let dy = select(pos - p_u, p_d - pos, abs(p_d.z - pos.z) < abs(pos.z - p_u.z));
    var normal = cross(dy, dx);
    let n_len = length(normal);
    normal = select(vec3<f32>(0.0, 0.0, 1.0), normal / n_len, n_len > 1e-6);
    if dot(normal, view_dir) < 0.0 {
        normal = -normal;
    }
    return normal;
}

// Octahedral encoding. The ten-bit integer survives a round trip through RGBA16F.
fn fold_oct(v: vec2<f32>) -> vec2<f32> {
    return (1.0 - abs(v.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), v >= vec2<f32>(0.0));
}

fn pack_normal(n: vec3<f32>) -> f32 {
    let v = n.xy / dot(abs(n), vec3<f32>(1.0));
    let bits = floor(select(v, fold_oct(v), n.z < 0.0) * 15.5 + 16.0);
    return bits.x + 32.0 * bits.y;
}

fn unpack_normal(code: f32) -> vec3<f32> {
    let y = floor(code / 32.0);
    let v = vec2<f32>(code - 32.0*y, y) / 15.5 - 1.0;
    let z = 1.0 - abs(v.x) - abs(v.y);
    return normalize(vec3<f32>(select(v, fold_oct(v), z < 0.0), z));
}

// Reproject onto the previous half-resolution grid. Check each tap before interpolation
// so a truck silhouette never pulls the road's dark contact shadow into its body.
fn ao_history(world: vec3<f32>, n: vec3<f32>, p: vec2<i32>, uv: vec2<f32>, facing: f32, dist: f32) -> vec2<f32> {
    if post.texel.z <= 0.0 { return vec2<f32>(0.0); }
    let clip = post.prev_view_proj * vec4<f32>(world, 1.0);
    if clip.w <= 0.0001 { return vec2<f32>(0.0); }
    var old = vec2<f32>(0.5) + clip.xy / clip.w * vec2<f32>(0.5, -0.5);
    var z = -(post.prev_view * vec4<f32>(world, 1.0)).z;
    var dynamic = false;
    if post.extra.w > 0.5 {
        let v = textureLoad(t2, p, 0).rg;
        if all(abs(v) < vec2<f32>(2.0)) {
            old = uv - post.sky.xy + v;
            z = dist;
            dynamic = true;
        }
    }
    if any(old < vec2<f32>(0.0)) || any(old >= vec2<f32>(1.0)) { return vec2<f32>(0.0); }
    let full = vec2<f32>(textureDimensions(scene_depth));
    let grid = (old * full - 0.5) * 0.5;
    let base = vec2<i32>(floor(grid));
    let dims = vec2<i32>(textureDimensions(t0));
    let footprint = 2.0 * z / (abs(post.proj[1][1]) * full.y);
    let tolerance = clamp(3.0 * footprint / max(facing, 0.15), 0.08, 2.0) + select(0.0, 0.45, dynamic);
    var sum = vec2<f32>(0.0);
    var weight = 0.0;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let at = base + vec2<i32>(i, j);
            if any(at < vec2<i32>(0)) || any(at >= dims) { continue; }
            let h = textureLoad(t0, at, 0);
            let dz = abs(h.g - z);
            if h.b < 1.0 || dz >= tolerance { continue; }
            let align = smoothstep(0.78, 0.97, dot(n, unpack_normal(h.a)));
            let bilinear = 1.0 - abs(grid - vec2<f32>(at));
            let w = bilinear.x * bilinear.y * align * (1.0 - smoothstep(0.25, 1.0, dz / tolerance));
            sum += w * h.rb;
            weight += w;
        }
    }
    if weight < 0.1 { return vec2<f32>(0.0); }
    let speed = length((old - uv + post.sky.xy) * full);
    let limit = mix(31.0, 4.0, smoothstep(0.5, 12.0, speed));
    return vec2<f32>(sum.x / weight, min(sum.y, min(limit, select(31.0, 6.0, dynamic))));
}

@fragment
fn fs_rtao(q: Quad) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(scene_depth));
    let p = vec2<i32>(q.clip.xy) * 2;
    let d = load_depth(p, size);
    if d >= 0.99999 { return vec4<f32>(1.0, 65504.0, 0.0, 0.0); }
    let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(size);
    let pos = view_pos(uv, d);
    let dist = max(-pos.z, 0.1);
    if dist >= 700.0 { return vec4<f32>(1.0, min(dist, 65504.0), 0.0, 0.0); }
    let eye = normalize(-pos);
    let normal = normal_at(p, size, pos, eye);
    let world = (post.cam_world * vec4<f32>(pos, 1.0)).xyz;
    let n = normalize((post.cam_world * vec4<f32>(normal, 0.0)).xyz);
    let origin = world + n * (0.04 + dist * 0.001);
    // Rotate a stratified pair per pixel. The phase advances independently of GI and AA.
    let phase = u32(post.sky.w);
    let rot = vec2<f32>(ign(q.clip.xy), ign(q.clip.yx + vec2<f32>(29.0, 73.0)));
    let sequence = vec2<f32>(f32(reverseBits(phase) >> 27u) / 32.0, f32(phase) * 0.618033989);
    var visibility = 0.0;
    for (var i = 0u; i < 2u; i++) {
        let u = fract(rot + sequence + vec2<f32>(0.5, 0.5) * f32(i));
        let h = rt_nearest(origin, rt_hemisphere(n, u), RTAO_RADIUS_FT, RT_MASK_ALL & ~(RT_MASK_CARDS | RT_MASK_UNCAST));
        let f = clamp(h.t / RTAO_RADIUS_FT, 0.0, 1.0);
        visibility += 0.5 * select(1.0, f * f, h.hit != 0u);
    }
    let current = mix(visibility, 1.0, smoothstep(350.0, 700.0, dist));
    let prev = ao_history(world, n, p, uv, dot(normal, eye), dist);
    let frames = prev.y + 1.0;
    return vec4<f32>(mix(prev.x, current, 1.0 / frames), dist, frames, pack_normal(n));
}
#endif

@fragment
fn fs_gtao_apply(q: Quad) -> @location(0) vec4<f32> {
    let p = vec2<i32>(q.clip.xy);
    let color_size = vec2<i32>(textureDimensions(t0));
    let scene = textureLoad(t0, clamp(p, vec2<i32>(0), color_size - 1), 0);
    let depth_size = vec2<i32>(textureDimensions(scene_depth));
    let d = load_depth(p, depth_size);
    if d >= 0.99999 {
        return scene;
    }
    return vec4<f32>(ao_lit(scene.rgb, ao_seen(t1, q.uv, d)), scene.a);
}
