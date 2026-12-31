// TAA and TAAU (OpenMTM2 src/render/aa.js `TAA`, game/aa.js, plus desktop TAAU):
//  - Native temporal pass: fixed grid followed by SMAA, with vehicle motion and static
//    depth reprojection and 3x3 YCoCg neighbourhood clipping.
//  - TAAU (`#ifdef TAAU`): native-resolution history accumulation from a scaled scene picture, 3x3 closest-depth
//    per-object motion vector dilation (`t2`), 5-tap Catmull-Rom bicubic history sampling, and YCoCg variance clipping.
// t0 is the scene's picture, t1 the steady picture before, t2 motion plus previous and current linear depth;
// the depth is the scene's. TAA_OUT (no lens): the same colour also goes to the screen or RCAS input.
// TAA_AO: the ambient occlusion (t3, gtao.wgsl's half-resolution picture) is laid on here instead of by a pass of its
// own over the whole picture (post.rs `Chain::ao_in_taa`, an OpenMetalCrush desktop change for speed). Its filter is
// some eight pixels wide, so over the 3x3 the pass reads it is the centre's: laid on the frame's light once it is
// gathered, and the neighbourhood's bounds the frame before is held to scaled by its share of the light.
// The sky with OpenMetalCrush's realistic sky's clouds in it is taken from the frame before as `before` says.
#import omc::post::{post, Quad, quad, clean, t0, t1, t2, t3, linear_sampler, scene_depth, ao_seen, ao_share}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Quad {
    return quad(i);
}

fn safe(c: vec3<f32>) -> vec3<f32> {
    if any(c != c) || any(abs(c) > vec3<f32>(3.0e38)) {
        return vec3<f32>(0.0);
    }
    return max(c, vec3<f32>(0.0));
}

// The scene at point `p` (the edge repeated past the picture's edge), cleaned where it comes raw through the lens.
fn scene_at(p: vec2<i32>, uv: vec2<f32>) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(t0));
    let c = textureLoad(t0, clamp(p, vec2<i32>(0), size - 1), 0).rgb;
    if post.flags.x > 0.5 {
        return clean(c, uv);
    }
    return c;
}

// What the occlusion at the scene's point `p` (`size` the picture's) leaves of the light `c` there, each colour's
// share: all of it without TAA_AO and on the sky.
fn ao_left(p: vec2<i32>, size: vec2<i32>, c: vec3<f32>) -> vec3<f32> {
#ifdef TAA_AO
    let at = clamp(p, vec2<i32>(0), size - 1);
    let d = textureLoad(scene_depth, at, 0);
    if d < 0.99999 {
        return ao_share(c, ao_seen(t3, (vec2<f32>(at) + 0.5) / vec2<f32>(size), d));
    }
#endif
    return vec3<f32>(1.0);
}

fn to_ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(c, vec3<f32>(0.25, 0.5, 0.25)), dot(c, vec3<f32>(0.5, 0.0, -0.5)), dot(c, vec3<f32>(-0.25, 0.5, -0.25)));
}

fn from_ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z);
}

// The realistic sky's clouds are drawn without the shift (real_sky.rs), so where they are in the sky (`post.sky.z`) the
// frame before is taken where the pixel's own place was (`post.sky.xy` from its centre), not where the shifted sample at
// its centre lies: from there their steady picture moved with the shift, by up to half a pixel from frame to frame.
// And as the sky is as far off as can be, it is found by its way from the eye alone, which the eye's own move does not
// change.
// Where the frame before saw the pixel's point `world` (scene), on its screen; `sky` for the sky with those clouds.
fn before(world: vec3<f32>, sky: bool) -> vec4<f32> {
    if sky {
        return post.prev_view_proj * vec4<f32>(world - post.cam_world[3].xyz, 0.0);
    }
    return post.prev_view_proj * vec4<f32>(world, 1.0);
}

// Reject a motion sample from a different visible layer, even when the
// nonlinear depth test in the motion pass cannot separate distant surfaces.
fn matching_depth(expected: f32, actual: f32) -> bool {
    return expected > 0.0 && actual > 0.0 &&
        abs(expected - actual) <= max(post.taa.x, expected * post.taa.y);
}

fn valid_motion(m: vec4<f32>, depth: f32) -> bool {
    return all(abs(m.xy) < vec2<f32>(2.0)) && m.z > 0.0 && matching_depth(depth, m.w);
}

fn stable_uv(uv: vec2<f32>, prev: vec2<f32>) -> vec2<f32> {
    let delta = (prev - uv) * vec2<f32>(textureDimensions(t1));
    return select(prev, uv, all(abs(delta) < vec2<f32>(0.015625)));
}

fn history_matches(uv: vec2<f32>, expected: f32) -> bool {
    if !all(uv >= vec2<f32>(0.0)) || !all(uv < vec2<f32>(1.0)) { return false; }
    let size = vec2<i32>(textureDimensions(t1));
    let p = min(vec2<i32>(uv * vec2<f32>(size)), size - 1);
    return matching_depth(expected, textureLoad(t1, p, 0).a);
}

#ifdef TAAU
// 5-tap Catmull-Rom bicubic filter over the native-resolution history texture to preserve sharpness across frames.
fn sample_history_catmull_rom(uv: vec2<f32>) -> vec3<f32> {
    let tex_size = vec2<f32>(textureDimensions(t1));
    let inv_size = 1.0 / tex_size;
    let sample_pos = uv * tex_size;
    let tex_pos1 = floor(sample_pos - 0.5) + 0.5;
    let f = sample_pos - tex_pos1;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let offset12 = w2 / max(w12, vec2<f32>(1e-5));
    let tex_pos0 = (tex_pos1 - 1.0) * inv_size;
    let tex_pos3 = (tex_pos1 + 2.0) * inv_size;
    let tex_pos12 = (tex_pos1 + offset12) * inv_size;

    var result = vec3<f32>(0.0);
    result += safe(textureSampleLevel(t1, linear_sampler, vec2<f32>(tex_pos12.x, tex_pos0.y), 0.0).rgb) * (w12.x * w0.y);
    result += safe(textureSampleLevel(t1, linear_sampler, vec2<f32>(tex_pos0.x, tex_pos12.y), 0.0).rgb) * (w0.x * w12.y);
    result += safe(textureSampleLevel(t1, linear_sampler, vec2<f32>(tex_pos12.x, tex_pos12.y), 0.0).rgb) * (w12.x * w12.y);
    result += safe(textureSampleLevel(t1, linear_sampler, vec2<f32>(tex_pos3.x, tex_pos12.y), 0.0).rgb) * (w3.x * w12.y);
    result += safe(textureSampleLevel(t1, linear_sampler, vec2<f32>(tex_pos12.x, tex_pos3.y), 0.0).rgb) * (w12.x * w3.y);
    let weight_sum = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    return max(result / max(weight_sum, 1e-4), vec3<f32>(0.0));
}
#endif

struct Out {
    @location(0) steady: vec4<f32>,
#ifdef TAA_OUT
    @location(1) screen: vec4<f32>,
#endif
};

@fragment
fn fs_main(q: Quad) -> Out {
#ifdef TAAU
    let in_size = vec2<i32>(textureDimensions(t0));
    let in_size_f = vec2<f32>(in_size);
    // Centre the finite reconstruction footprint on the projected output point.
    // Without the phase offset, scaled pixels can lose a nearby tap on one side.
    let in_pos = (q.uv + post.sky.xy) * in_size_f;
    let p = clamp(vec2<i32>(floor(in_pos)), vec2<i32>(0), in_size - 1);

    // 3x3 closest-depth dilation for sharp moving-truck silhouettes and accurate velocity lookup.
    var best_d = 1.0;
    var best_p = p;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let sp = clamp(p + vec2<i32>(i, j), vec2<i32>(0), in_size - 1);
            let sd = textureLoad(scene_depth, sp, 0);
            if sd < best_d {
                best_d = sd;
                best_p = sp;
            }
        }
    }

    let best_uv = (vec2<f32>(best_p) + 0.5) / in_size_f;
    // The sky all about the pixel (nothing drawn in its 3x3) with the realistic sky's clouds in it (`before`).
    let sky = post.sky.z > 0.5 && best_d >= 1.0;
    let at_uv = select(best_uv, q.uv + post.sky.xy, sky);
    var view_h = post.inv_proj * vec4<f32>(at_uv.x * 2.0 - 1.0, 1.0 - at_uv.y * 2.0, best_d, 1.0);
    view_h /= view_h.w;
    let distance = -view_h.z;

    // 3x3 subpixel spatial reconstruction and YCoCg variance moments.
    var accum = vec3<f32>(0.0);
    var w_sum = 0.0;
    var m1 = vec3<f32>(0.0);
    var m2 = vec3<f32>(0.0);
    var mn = vec3<f32>(1e9);
    var mx = vec3<f32>(-1e9);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let sp = clamp(p + vec2<i32>(i, j), vec2<i32>(0), in_size - 1);
            let suv = (vec2<f32>(sp) + 0.5) / in_size_f;
            let sc = safe(scene_at(sp, suv));
            // The realistic sky is drawn on an unshifted grid.
            let centre = select(in_pos, q.uv * in_size_f, sky);
            let delta = (vec2<f32>(sp) + 0.5) - centre;
            let w = exp(-2.2 * dot(delta, delta));
            accum += sc * w;
            w_sum += w;
            let yc = to_ycocg(sc);
            m1 += yc;
            m2 += yc * yc;
            mn = min(mn, yc);
            mx = max(mx, yc);
        }
    }
    var current = accum / max(w_sum, 1e-4);
    // At native resolution keep the original centre detail for RCAS. The
    // neighbourhood still supplies bounds for temporal history clipping.
    if all(in_size == vec2<i32>(textureDimensions(t1))) {
        current = safe(scene_at(p, q.uv));
    }
    // The occlusion (TAA_AO), on the frame's light and its neighbourhood's bounds.
    let left = ao_left(p, in_size, current);
    current *= left;
    let shade = dot(left, vec3<f32>(0.25, 0.5, 0.25));
    m1 *= shade;
    m2 *= shade * shade;
    mn *= shade;
    mx *= shade;

    let scale = clamp(post.extra.y, 0.25, 1.0);
    // Scale history retention up when upscaling so jittered low-res samples converge to native detail.
    var keep = select(0.0, clamp(1.0 - (1.0 - post.texel.z) * scale * scale, 0.85, 0.96), post.texel.z > 0.0);
    if keep > 0.0 {
        var prev_uv = q.uv;
        var is_dynamic = false;
        var z_point = distance;
        if post.extra.w > 0.5 {
            let vel = textureLoad(t2, best_p, 0);
            if valid_motion(vel, distance) {
                prev_uv = q.uv + vel.xy;
                z_point = vel.z;
                is_dynamic = true;
            }
        }
        if !is_dynamic {
            let world = (post.cam_world * vec4<f32>(view_h.xyz, 1.0)).xyz;
            let prev_clip = before(world, sky);
            // The nearest point of the 3x3 gives the move (as the motion vectors are read there), laid on the pixel's own
            // place: taken as the frame before's place of that point itself, a still camera read the steady picture up to
            // a pixel and a half off, a different way each frame as the shift went round (user 2026-12-17).
            let then = vec2<f32>(prev_clip.x / prev_clip.w * 0.5 + 0.5, 0.5 - prev_clip.y / prev_clip.w * 0.5);
            prev_uv = q.uv + then - (at_uv - post.sky.xy);
            z_point = -(post.prev_view * vec4<f32>(world, 1.0)).z;
            if prev_clip.w <= 1e-4 { keep = 0.0; }
        }
        prev_uv = stable_uv(q.uv, prev_uv);
        if !history_matches(prev_uv, z_point) { keep = 0.0; }
        if keep > 0.0 {
            let mean = m1 / 9.0;
            let sigma = sqrt(max(m2 / 9.0 - mean * mean, vec3<f32>(0.0)));
            // A motion vector also exists on a parked truck. For stationary
            // samples with matching depth avoid clipping to each jitter phase.
            let stationary = all(prev_uv == q.uv);
            let gamma = select(select(1.15, 0.85, is_dynamic), 2.0, stationary);
            let v_min = max(mn, mean - gamma * sigma);
            let v_max = min(mx, mean + gamma * sigma);
            let centre = 0.5 * (v_min + v_max);
            let extent = max(0.5 * (v_max - v_min), vec3<f32>(1e-4));
            var offset = to_ycocg(sample_history_catmull_rom(prev_uv)) - centre;
            let outside = max(abs(offset.x) / extent.x, max(abs(offset.y) / extent.y, abs(offset.z) / extent.z));
            if outside > 1.0 {
                offset /= outside;
            }
            let clamped_hist = max(from_ycocg(centre + offset), vec3<f32>(0.0));
            current = mix(current, clamped_hist, keep / max(outside, 1.0));
        }
    }
    var out: Out;
    out.steady = vec4<f32>(current, distance);
#ifdef TAA_OUT
    out.screen = vec4<f32>(current, 1.0);
#endif
    return out;
#else
    let p = vec2<i32>(q.clip.xy);
    let depth = textureLoad(scene_depth, p, 0);
    let sky = post.sky.z > 0.5 && depth >= 1.0;
    // Keep the scene grid fixed. SMAA smooths edges after temporal integration.
    let size = vec2<i32>(textureDimensions(t0));
    var current = safe(scene_at(p, q.uv));
    let left = ao_left(p, size, current);
    current *= left;
    let at_uv = q.uv;
    var view_h = post.inv_proj * vec4<f32>(at_uv.x * 2.0 - 1.0, 1.0 - at_uv.y * 2.0, depth, 1.0);
    view_h /= view_h.w;
    let distance = -view_h.z;
    var keep = post.texel.z;
    if keep > 0.0 {
        let world = (post.cam_world * vec4<f32>(view_h.xyz, 1.0)).xyz;
        let prev_clip = before(world, sky);
        let projected = vec2<f32>(prev_clip.x / prev_clip.w * 0.5 + 0.5, 0.5 - prev_clip.y / prev_clip.w * 0.5);
        var prev_uv = projected;
        var z_point = -(post.prev_view * vec4<f32>(world, 1.0)).z;
        var projected_ok = prev_clip.w > 1e-4;
        var moving = false;
        if post.extra.w > 0.5 {
            let velocity = textureLoad(t2, p, 0);
            if valid_motion(velocity, distance) {
                prev_uv = q.uv + velocity.xy;
                z_point = velocity.z;
                projected_ok = true;
                moving = any(abs(velocity.xy * vec2<f32>(size)) >= vec2<f32>(0.015625));
            }
        }
        prev_uv = stable_uv(q.uv, prev_uv);
        if !projected_ok || !history_matches(prev_uv, z_point) { keep = 0.0; }
        if keep > 0.0 {
            var m1 = vec3<f32>(0.0);
            var m2 = vec3<f32>(0.0);
            var mn = vec3<f32>(1e9);
            var mx = vec3<f32>(-1e9);
            for (var j = -1; j <= 1; j++) {
                for (var i = -1; i <= 1; i++) {
                    let delta = vec2<i32>(i, j);
                    let c = to_ycocg(safe(scene_at(p + delta, q.uv + vec2<f32>(delta) * post.texel.xy)) * left);
                    m1 += c;
                    m2 += c * c;
                    mn = min(mn, c);
                    mx = max(mx, c);
                }
            }
            // Tighten history bounds only on moving geometry. Keep native
            // static lighting and SMAA unchanged.
            if moving {
                let mean = m1 / 9.0;
                let sigma = sqrt(max(m2 / 9.0 - mean * mean, vec3<f32>(0.0)));
                mn = max(mn, mean - 0.85 * sigma);
                mx = min(mx, mean + 0.85 * sigma);
            }
            let centre = 0.5 * (mn + mx);
            let extent = max(0.5 * (mx - mn), vec3<f32>(1e-4));
            var offset = to_ycocg(safe(textureSampleLevel(t1, linear_sampler, prev_uv, 0.0).rgb)) - centre;
            let outside = max(abs(offset.x) / extent.x, max(abs(offset.y) / extent.y, abs(offset.z) / extent.z));
            if outside > 1.0 {
                offset /= outside;
            }
            current = mix(current, from_ycocg(centre + offset), keep / max(outside, 1.0));
        }
    }
    var out: Out;
    out.steady = vec4<f32>(current, distance);
#ifdef TAA_OUT
    out.screen = vec4<f32>(current, 1.0);
#endif
    return out;
#endif
}
