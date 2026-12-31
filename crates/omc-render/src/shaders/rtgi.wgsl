// Half-resolution temporal one-bounce ray-traced global illumination (OpenMetalCrush desktop addition,
// docs/RAY_TRACING.md):
//  - `fs_rtgi` (compiled with RTGI, RT_IN_POST): traces one cosine-weighted hemisphere bounce ray per half-resolution
//    pixel into the hardware RT scene (rt.wgsl), evaluates direct sun + ambient radiance at the hit surface using the
//    hardware texture atlas, and accumulates over up to `RTGI_KEEP` frames via motion vectors (when TAAU is on) or
//    camera reprojection with depth-agreement disocclusion rejection. Writes (gi_r, gi_g, gi_b, frames) to location 0
//    and (linear_depth, 0, 0, 1) to location 1.
//  - `fs_rtgi_apply`: full-resolution depth-aware cross-bilateral upscale of the half-res GI buffer, modulated by a
//    bounded surface reflectance estimate derived from the lit scene color so dark rubber stays dark while painted
//    bodies and shaded walls take rich color bleed.
enable wgpu_ray_query;
#import omc::post::{post, Quad, quad, t0, t1, t2, linear_sampler, scene_depth}
#ifdef RTGI
#import omc::rt::{rt_nearest, rt_surface, rt_blocked, rt_hemisphere, rt_noise, RT_MASK_ALL, RT_MASK_CARDS, RT_MASK_UNCAST}
#endif

const RTGI_PI: f32 = 3.14159265;
const RTGI_REACH_FT: f32 = 60.0;
const RTGI_FAR_FT: f32 = 400.0;
// The bounce as the rays find it: their ways are cosine-weighted, so their mean is the bounce itself. It was doubled,
// on top of the ambient light that already stands in for the bounces: the clear day's world too bright (user,
// 2026-12-17).
const RTGI_STRENGTH: f32 = 1.0;
const RTGI_KEEP: f32 = 8.0;
const RTGI_SUN_REACH: f32 = 10000.0;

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

#ifdef RTGI
struct GiOut {
    @location(0) gi: vec4<f32>,
    @location(1) depth: vec4<f32>,
};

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

// Reprojects `world` into the previous frame's half-resolution GI history (`t0`: rgb + frames, `t1`: linear depth),
// returning `(kept_rgb, kept_frames)` with `kept_frames = 0` on disocclusion or camera cut.
fn rtgi_kept(world: vec3<f32>, dist: f32, p: vec2<i32>, uv: vec2<f32>, facing: f32) -> vec4<f32> {
    if post.texel.z <= 0.0 {
        return vec4<f32>(0.0);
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
            return vec4<f32>(0.0);
        }
        prev_uv = vec2<f32>(prev_clip.x / prev_clip.w * 0.5 + 0.5, 0.5 - prev_clip.y / prev_clip.w * 0.5);
        prev_dist = -(post.prev_view * vec4<f32>(world, 1.0)).z;
    }
    if prev_uv.x < 0.0 || prev_uv.x > 1.0 || prev_uv.y < 0.0 || prev_uv.y > 1.0 {
        return vec4<f32>(0.0);
    }
    let full = vec2<f32>(textureDimensions(scene_depth));
    let kept = vec2<i32>(textureDimensions(t0));
    let scale = full / vec2<f32>(kept);
    let f = prev_uv * vec2<f32>(kept) - 0.5 - 0.5 / scale;
    let base = vec2<i32>(floor(f));
    let w = f - floor(f);
    let px = 2.0 * scale.y / (abs(post.proj[1][1]) * full.y);
    var give = max(0.5, prev_dist * (0.04 + 4.0 * px / max(facing, 0.05)));
    if moving {
        give = give * 2.0 + 0.5;
    }
    var sum = vec4<f32>(0.0);
    var weight = 0.0;
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let at = base + vec2<i32>(i, j);
            if all(at >= vec2<i32>(0)) && all(at < kept) {
                let g = textureLoad(t0, at, 0);
                let kd = textureLoad(t1, at, 0).r;
                let near = select(1.0 - w.x, w.x, i == 1) * select(1.0 - w.y, w.y, j == 1);
                let wt = near * clamp(1.0 - abs(kd - prev_dist) / give, 0.0, 1.0);
                sum += g * wt;
                weight += wt;
            }
        }
    }
    if weight < 0.05 {
        return vec4<f32>(0.0);
    }
    return sum / weight;
}

@fragment
fn fs_rtgi(q: Quad) -> GiOut {
    let depth_size = vec2<i32>(textureDimensions(scene_depth));
    let p = clamp(vec2<i32>(floor(q.uv * vec2<f32>(depth_size))), vec2<i32>(0), depth_size - 1);
    let d = load_depth(p, depth_size);
    if d >= 0.99999 {
        return GiOut(vec4<f32>(0.0), vec4<f32>(1.0e5, 0.0, 0.0, 1.0));
    }
    let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(depth_size);
    let pos = view_pos(uv, d);
    let dist = max(-pos.z, 0.1);
    let fade = 1.0 - smoothstep(RTGI_FAR_FT * 0.8, RTGI_FAR_FT, dist);
    if fade <= 0.001 {
        return GiOut(vec4<f32>(0.0), vec4<f32>(dist, 0.0, 0.0, 1.0));
    }
    let view_dir = normalize(-pos);
    let normal = normal_at(p, depth_size, pos, view_dir);
    let world = (post.cam_world * vec4<f32>(pos, 1.0)).xyz;
    let n = normalize((post.cam_world * vec4<f32>(normal, 0.0)).xyz);
    let origin = world + n * (0.08 + dist * 0.0008);

    let u = vec2<f32>(
        rt_noise(q.clip.xy + vec2<f32>(11.0, 29.0), post.extra.z),
        rt_noise(q.clip.xy + vec2<f32>(53.0, 19.0), post.extra.z),
    );
    let dir = rt_hemisphere(n, u);
    // Not the cards: a camera-facing card's ray would hit its own tree, which stands turned to the sun in the scene
    // the rays see and crosses the drawn card down its middle, darkening one half of it.
    let h = rt_nearest(origin, dir, RTGI_REACH_FT, RT_MASK_ALL & ~(RT_MASK_CARDS | RT_MASK_UNCAST));
    var sample_gi = vec3<f32>(0.0);
    if h.hit != 0u {
        let s = rt_surface(h);
        var hit_rgb = s.colour.rgb;
        let flags = s.flags;
        let lit = ((flags >> 19u) & 1u) != 0u;
        if lit {
            let at = origin + dir * h.t;
            var sn = s.normal;
            if dot(sn, dir) > 0.0 {
                sn = -sn;
            }
            let foliage = f32((flags >> 27u) & 31u) / 16.0;
            let sun_dir = post.gi_sun.xyz;
            let nl = dot(sn, sun_dir);
            let cosine = mix(max(nl, 0.0), abs(nl), foliage);
            var shadow = 1.0;
            if post.gi_sun.w > 0.0 && cosine > 0.0 {
                if rt_blocked(at + sn * 0.08, sun_dir, RTGI_SUN_REACH, RT_MASK_ALL) {
                    shadow = 1.0 - post.gi_sun.w;
                }
            }
            var ambient: vec3<f32>;
            var sun_rad: vec3<f32>;
            if post.gi_sun_light.w > 0.5 {
                ambient = mix(post.gi_ground.rgb, post.gi_sky.rgb, 0.5 * sn.y + 0.5);
                sun_rad = post.gi_sun_light.rgb;
            } else {
                // The classic white lights in the track's tint (renderer.rs `PostLight`).
                ambient = post.gi_ground.rgb;
                sun_rad = post.gi_sun_light.rgb;
            }
            hit_rgb = hit_rgb * (ambient + sun_rad * (cosine * shadow)) / RTGI_PI
                + vec3<f32>(f32((flags >> 12u) & 15u) / 15.0);
        } else if ((flags >> 26u) & 1u) != 0u {
            hit_rgb *= post.gi_sky.w;
        }
        let atten = 1.0 - smoothstep(RTGI_REACH_FT * 0.6, RTGI_REACH_FT, h.t);
        sample_gi = hit_rgb * (atten * RTGI_STRENGTH * fade);
    }

    let kept = rtgi_kept(world, dist, p, uv, dot(normal, view_dir));
    let frames = min(kept.a + 1.0, RTGI_KEEP);
    let gi = mix(kept.rgb, sample_gi, 1.0 / frames);
    return GiOut(vec4<f32>(gi, frames), vec4<f32>(dist, 0.0, 0.0, 1.0));
}
#endif

@fragment
fn fs_rtgi_apply(q: Quad) -> @location(0) vec4<f32> {
    let p = vec2<i32>(q.clip.xy);
    let color_size = vec2<i32>(textureDimensions(t0));
    let scene = textureLoad(t0, clamp(p, vec2<i32>(0), color_size - 1), 0);
    let depth_size = vec2<i32>(textureDimensions(scene_depth));
    let d = load_depth(p, depth_size);
    if d >= 0.99999 {
        return scene;
    }
    let z_center = max(-view_pos(q.uv, d).z, 0.1);
    let depth_sigma = max(0.35, z_center * 0.04);
    // Hardware-filtered bilinear upsample of the coarse GI picture, gated by the reprojected depth so colours do not
    // bleed across strong depth discontinuities. Two texture samples per output pixel instead of sixteen.
    let gi_sample = textureSampleLevel(t1, linear_sampler, q.uv, 0.0).rgb;
    let sample_z = textureSampleLevel(t2, linear_sampler, q.uv, 0.0).r;
    let dz = abs(sample_z - z_center) / depth_sigma;
    let gi = gi_sample * exp(-dz * dz * 1.5);

    // Bounded reflectance proxy from the lit scene color so dark surfaces (tires) stay dark while painted bodies and
    // shaded walls take rich bounce color without requiring an extra albedo G-buffer.
    let amb_ref = select(
        dot(post.gi_ground.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)),
        dot(0.5 * (post.gi_sky.rgb + post.gi_ground.rgb), vec3<f32>(0.2126, 0.7152, 0.0722)),
        post.gi_sun_light.w > 0.5,
    ) / RTGI_PI;
    let ref_luma = max(amb_ref, 0.06);
    let est_albedo = clamp(scene.rgb / (ref_luma + 0.5 * scene.rgb), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(scene.rgb + est_albedo * gi, scene.a);
}
