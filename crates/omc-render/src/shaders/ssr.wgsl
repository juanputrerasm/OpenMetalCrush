// Screen-Space Reflections (SSR) module for Reflective water (`water.wgsl`) and Rain puddles (`ground.wgsl`).
// Marches reflected rays in world space against the previous frame's linear color and linear depth snapshot
// (`prev_view_proj` / `prev_view`), with binary refinement and smooth edge/distance/roughness falloff.
// Returns (rgb, confidence) where confidence = 0 falls back seamlessly to `land_map` and `sky_along`.
#define_import_path omc::ssr

struct Ssr {
    prev_view_proj: mat4x4<f32>,
    prev_view: mat4x4<f32>,
    // x: 1 when snapshot is valid (0 on first frame, camera cut, mirror/VR pass),
    // y: max ray distance in feet,
    // z: minimum depth hit thickness in feet,
    // w: roughness cutoff beyond which SSR fades out completely.
    params: vec4<f32>,
    // xy: snapshot dimensions, zw: inverse snapshot dimensions.
    size: vec4<f32>,
};

@group(3) @binding(0) var<uniform> ssr: Ssr;
@group(3) @binding(1) var ssr_color: texture_2d<f32>;
@group(3) @binding(2) var ssr_depth: texture_2d<f32>;
@group(3) @binding(3) var ssr_sampler: sampler;

fn ssr_ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

fn ssr_load_depth(uv: vec2<f32>) -> f32 {
    let dim = vec2<i32>(ssr.size.xy);
    let px = clamp(vec2<i32>(floor(uv * ssr.size.xy)), vec2<i32>(0), max(dim - 1, vec2<i32>(0)));
    return textureLoad(ssr_depth, px, 0).r;
}

// Trace a screen-space reflection ray from `world` along unit direction `ray` for surface roughness `rough`.
// Returns vec4(hit_rgb, weight) where weight in [0, 1] blends over the sky/land fallback.
fn ssr_trace(world: vec3<f32>, ray: vec3<f32>, rough: f32, frag: vec2<f32>) -> vec4<f32> {
    if ssr.params.x < 0.5 || rough >= ssr.params.w {
        return vec4<f32>(0.0);
    }
    let max_dist = ssr.params.y;
    let min_step = 1.5;
    let ratio = max_dist / min_step;
    let jitter = ssr_ign(frag);

    var prev_t = 0.0;
    var hit = false;
    var hit_t = 0.0;
    var hit_uv = vec2<f32>(0.0);

    for (var i = 0u; i < 24u; i++) {
        let u = (f32(i) + 0.35 + 0.65 * jitter) / 24.0;
        let t = min_step * pow(ratio, u);
        let p = world + ray * t;
        let clip = ssr.prev_view_proj * vec4<f32>(p, 1.0);
        if clip.w <= 0.25 {
            break;
        }
        let uv = vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
        if uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0 {
            break;
        }
        let ray_z = -(ssr.prev_view * vec4<f32>(p, 1.0)).z;
        let scene_z = ssr_load_depth(uv);
        let diff = ray_z - scene_z;
        let thickness = max(ssr.params.z, (t - prev_t) * 0.9);
        if scene_z < 50000.0 && diff > 0.08 && diff < thickness {
            // 4-step binary refinement between `prev_t` and `t` for crisp contact reflections.
            var lo = prev_t;
            var hi = t;
            var best_uv = uv;
            var best_t = t;
            for (var r = 0u; r < 4u; r++) {
                let mid = 0.5 * (lo + hi);
                let mp = world + ray * mid;
                let mc = ssr.prev_view_proj * vec4<f32>(mp, 1.0);
                if mc.w <= 0.25 {
                    break;
                }
                let muv = vec2<f32>(mc.x / mc.w * 0.5 + 0.5, 0.5 - mc.y / mc.w * 0.5);
                if muv.x <= 0.0 || muv.x >= 1.0 || muv.y <= 0.0 || muv.y >= 1.0 {
                    break;
                }
                let mz = -(ssr.prev_view * vec4<f32>(mp, 1.0)).z;
                let sz = ssr_load_depth(muv);
                if sz < 50000.0 && mz > sz + 0.04 {
                    hi = mid;
                    best_uv = muv;
                    best_t = mid;
                } else {
                    lo = mid;
                }
            }
            hit = true;
            hit_uv = best_uv;
            hit_t = best_t;
            break;
        }
        prev_t = t;
    }

    if !hit {
        return vec4<f32>(0.0);
    }

    let edge = min(min(hit_uv.x, 1.0 - hit_uv.x), min(hit_uv.y, 1.0 - hit_uv.y));
    let edge_fade = smoothstep(0.0, 0.10, edge);
    let dist_fade = 1.0 - smoothstep(max_dist * 0.65, max_dist, hit_t);
    let rough_fade = 1.0 - smoothstep(ssr.params.w * 0.45, ssr.params.w, rough);
    let weight = clamp(edge_fade * dist_fade * rough_fade * 0.92, 0.0, 0.92);
    if weight <= 1e-3 {
        return vec4<f32>(0.0);
    }
    let rgb = max(textureSampleLevel(ssr_color, ssr_sampler, hit_uv, 0.0).rgb, vec3<f32>(0.0));
    return vec4<f32>(rgb, weight);
}
