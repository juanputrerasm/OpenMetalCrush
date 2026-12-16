// Ground-Truth Ambient Occlusion (GTAO, Jimenez et al. 2016):
//  - `fs_gtao`: half-resolution horizon-based ambient occlusion from the scene depth buffer, writing (visibility, linear_depth).
//  - `fs_gtao_apply`: full-resolution depth-aware cross-bilateral filter and multi-bounce modulation over the scene picture
//    (post.wgsl `ao_seen`, `ao_lit`), where no TAA follows: TAA's pass lays it on itself (post.rs `Chain::ao_in_taa`).
//  - `fs_rtao` with RTAO: the half-resolution pass's (visibility, linear_depth) by rays into the scene (rt.wgsl, its
//    group 1 with RT_IN_POST), an OpenMetalCrush desktop addition (docs/RAY_TRACING.md), applied as GTAO's is. With
//    TAA (`RTAO_KEPT`) it keeps its own frames: one ray a frame, averaged with what the frames before found there.
// Supports both single-sample depth and MSAA depth (`DEPTH_MS`).
enable wgpu_ray_query;
#import omc::post::{post, Quad, quad, t0, t1, t2, linear_sampler, scene_depth, ao_seen, ao_lit}
#ifdef RTAO
#import omc::rt::{rt_nearest, rt_hemisphere, rt_noise, RT_MASK_ALL}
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
// How far a ray looks for what shuts the sky off, feet, and how many rays a point casts a frame: one where the frames
// before are kept (`RTAO_KEPT`), two where they are not.
const RTAO_RADIUS_FT: f32 = 12.0;
#ifdef RTAO_KEPT
const RTAO_RAYS: u32 = 1u;
// At most this many frames are averaged (at 400 frames a second, 10 ms; at 60, 67 ms).
const RTAO_KEEP: f32 = 4.0;
#else
const RTAO_RAYS: u32 = 2u;
#endif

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

#ifdef RTAO_KEPT
// What the frames before found at the point `world` (`dist` from the eye now, `p` its full-resolution pixel and `uv`
// its place in the picture, `facing` how squarely its face looks at the eye), from the kept half-resolution picture
// (t0: visibility, distance, frames averaged): where the point was in the frame before (by the camera's move, or by
// a truck's own, its motion vector in t2), the four kept texels about it, each counted as far as the distance it kept
// agrees with the point's then. (visibility, frames), the frames 0 where none agrees or the frame before is dropped.
fn rtao_kept(world: vec3<f32>, dist: f32, p: vec2<i32>, uv: vec2<f32>, facing: f32) -> vec2<f32> {
    if post.texel.z <= 0.0 {
        return vec2<f32>(0.0);
    }
    var prev_uv = uv;
    var prev_dist = dist;
    var moving = false;
    if post.extra.w > 0.5 {
        let vel = textureLoad(t2, p, 0).rg;
        if abs(vel.x) < 100.0 && abs(vel.y) < 100.0 {
            prev_uv = uv + vel;
            moving = true;
        }
    }
    if !moving {
        let prev_clip = post.prev_view_proj * vec4<f32>(world, 1.0);
        if prev_clip.w <= 1e-4 {
            return vec2<f32>(0.0);
        }
        prev_uv = vec2<f32>(prev_clip.x / prev_clip.w * 0.5 + 0.5, 0.5 - prev_clip.y / prev_clip.w * 0.5);
        prev_dist = -(post.prev_view * vec4<f32>(world, 1.0)).z;
    }
    let full = vec2<f32>(textureDimensions(scene_depth));
    let kept = vec2<i32>(textureDimensions(t0));
    // Kept texel `h` holds full-resolution pixel 2h.
    let f = (prev_uv * full - 0.5) * 0.5;
    let base = vec2<i32>(floor(f));
    let w = f - floor(f);
    // The give in distance: TAA's, more where the face is seen edge on (its distance changes fast from texel to texel),
    // and a truck's own move.
    let px = 2.0 / (abs(post.proj[1][1]) * full.y);
    var give = max(0.5, prev_dist * (0.03 + 4.0 * px / max(facing, 0.05)));
    if moving {
        give = give * 2.0 + 0.5;
    }
    var sum = vec2<f32>(0.0);
    var weight = 0.0;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let at = base + vec2<i32>(i, j);
            if all(at >= vec2<i32>(0)) && all(at < kept) {
                let k = textureLoad(t0, at, 0);
                let near = select(1.0 - w.x, w.x, i == 1) * select(1.0 - w.y, w.y, j == 1);
                let wt = near * clamp(1.0 - abs(k.g - prev_dist) / give, 0.0, 1.0);
                sum += vec2<f32>(k.r, k.b) * wt;
                weight += wt;
            }
        }
    }
    if weight < 0.05 {
        return vec2<f32>(0.0);
    }
    return sum / weight;
}
#endif

// Ray-traced ambient occlusion: from the point a pixel shows, cosine-weighted rays into the open half of the world over
// its face; what one meets within `RTAO_RADIUS_FT` shuts that share of the sky off, the nearer the more. The rays turn
// each frame; with `RTAO_KEPT` the pass averages them over the last `RTAO_KEEP` frames itself, else the temporal
// anti-aliasing gathers them.
@fragment
fn fs_rtao(q: Quad) -> @location(0) vec4<f32> {
    let depth_size = vec2<i32>(textureDimensions(scene_depth));
    let p = clamp(vec2<i32>(q.clip.xy) * 2, vec2<i32>(0), depth_size - 1);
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
    let normal = normal_at(p, depth_size, pos, view_dir);
    let world = (post.cam_world * vec4<f32>(pos, 1.0)).xyz;
    let n = normalize((post.cam_world * vec4<f32>(normal, 0.0)).xyz);
    let origin = world + n * (0.04 + dist * 0.001);
    var open = 0.0;
    for (var i = 0u; i < RTAO_RAYS; i++) {
        let k = vec2<f32>(f32(i) * 17.0, f32(i) * 31.0);
        let u = vec2<f32>(rt_noise(q.clip.xy + k, post.extra.z), rt_noise(q.clip.xy + k + vec2<f32>(43.0, 7.0), post.extra.z));
        let h = rt_nearest(origin, rt_hemisphere(n, u), RTAO_RADIUS_FT, RT_MASK_ALL);
        let f = h.t / RTAO_RADIUS_FT;
        open += select(1.0, f * f, h.hit != 0u);
    }
    var ao = mix(1.0, open / f32(RTAO_RAYS), fade);
    var frames = 1.0;
#ifdef RTAO_KEPT
    let k = rtao_kept(world, dist, p, uv, dot(normal, view_dir));
    frames = min(k.y + 1.0, RTAO_KEEP);
    ao = mix(k.x, ao, 1.0 / frames);
#endif
    return vec4<f32>(ao, dist, frames, 1.0);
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
