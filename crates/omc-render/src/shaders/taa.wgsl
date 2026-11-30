// TAA (OpenMTM2 src/render/aa.js `TAA`, game/aa.js): one sample this frame, shifted by less than half a pixel, blended
// with the frame before where the new frame agrees with it. The new point is clipped to the colours around it, in YCoCg;
// where the clip had to pull it back, less of the frame before is kept. It writes the steady picture, kept for the next
// frame, with the distance of the surface at each point (feet) in its fourth number, which the next frame reads at the
// point nearest where the surface was. t0 is the scene's picture, t1 the steady picture before, t2 what is drawn over
// the scene; the depth is the scene's. TAA_OUT (no lens): the same colour also goes to the screen.
#import omc::post::{post, Quad, quad, clean, t0, t1, linear_sampler, scene_depth}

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

fn to_ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(c, vec3<f32>(0.25, 0.5, 0.25)), dot(c, vec3<f32>(0.5, 0.0, -0.5)), dot(c, vec3<f32>(-0.25, 0.5, -0.25)));
}

fn from_ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z);
}

struct Out {
    @location(0) steady: vec4<f32>,
#ifdef TAA_OUT
    @location(1) screen: vec4<f32>,
#endif
};

@fragment
fn fs_main(q: Quad) -> Out {
    let p = vec2<i32>(q.clip.xy);
    var current = safe(scene_at(p, q.uv));
    let depth = textureLoad(scene_depth, p, 0);
    var view_h = post.inv_proj * vec4<f32>(q.uv.x * 2.0 - 1.0, 1.0 - q.uv.y * 2.0, depth, 1.0);
    view_h /= view_h.w;
    let distance = -view_h.z;
    var keep = post.texel.z;
    if keep > 0.0 {
        let world = (post.cam_world * vec4<f32>(view_h.xyz, 1.0)).xyz;
        let prev_clip = post.prev_view_proj * vec4<f32>(world, 1.0);
        let prev_uv = vec2<f32>(prev_clip.x / prev_clip.w * 0.5 + 0.5, 0.5 - prev_clip.y / prev_clip.w * 0.5);
        let z_point = -(post.prev_view * vec4<f32>(world, 1.0)).z;
        let kept = vec2<i32>(textureDimensions(t1));
        let z_hist = textureLoad(t1, clamp(vec2<i32>(floor(prev_uv * vec2<f32>(kept))), vec2<i32>(0), kept - 1), 0).a;
        if prev_clip.w <= 1e-4 || prev_uv.x < 0.0 || prev_uv.y < 0.0 || prev_uv.x > 1.0 || prev_uv.y > 1.0
            || abs(z_point - z_hist) > max(post.taa.x, abs(z_point) * post.taa.y) {
            keep = 0.0;
        }
        if keep > 0.0 {
            var mn = vec3<f32>(1e9);
            var mx = vec3<f32>(-1e9);
            for (var j = -1; j <= 1; j++) {
                for (var i = -1; i <= 1; i++) {
                    let c = to_ycocg(safe(scene_at(p + vec2<i32>(i, j), q.uv + vec2<f32>(f32(i), f32(j)) * post.texel.xy)));
                    mn = min(mn, c);
                    mx = max(mx, c);
                }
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
}
