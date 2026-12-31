// What a ray sees (an OpenMetalCrush desktop addition, docs/RAY_TRACING.md): the reflections on the water and in the
// puddles with RT_REFLECTIONS, each a ray into the scene the rays see (rt.wgsl) and the surface it meets lit as
// world.wgsl lights it.
enable wgpu_ray_query;
#define_import_path omc::rt_shade
#import omc::view::{view, fog_mix}
#import omc::light::lambert_foliage
#import omc::rt::{rt_nearest, rt_surface, rt_blocked, rt_cone, rt_noise, RT_MASK_ALL}

// How far a ray to the sun from a surface met looks, feet, and how far off that surface it starts.
const RT_SEEN_SUN_REACH: f32 = 20000.0;
const RT_SEEN_LIFT: f32 = 0.05;
// The widest a rough surface spreads its rays, radians.
const RT_SEEN_SPREAD: f32 = 0.3;

// What a ray from `origin` along unit `dir` meets before `reach` (feet): the light the nearest solid surface sends back
// along it and 1, or 0 where it meets nothing. A rough surface (`spread`, radians) sends each frame's ray a little
// aside, by the pixel `pixel`, where the temporal anti-aliasing gathers the frames (`view.rt.x`). The surface is lit as
// world.wgsl lights it: its texel times its colour, the sun (through a ray of its own) and the light with no
// direction, Community Patch 4's foliage, MRGL_MATERIAL's emissive light; the classic look's unlit ground as bright as
// the weather's light lets it.
fn rt_seen(origin: vec3<f32>, dir: vec3<f32>, reach: f32, spread: f32, pixel: vec2<f32>) -> vec4<f32> {
    var way = dir;
    if view.rt.x > 0.0 && spread > 1e-3 {
        let u = vec2<f32>(rt_noise(pixel, view.rt.y), rt_noise(pixel + vec2<f32>(23.0, 61.0), view.rt.y));
        way = rt_cone(dir, min(spread, RT_SEEN_SPREAD), u);
        if way.y < 0.0 {
            way = normalize(vec3<f32>(way.x, 0.0, way.z) + vec3<f32>(0.0, 1e-3, 0.0));
        }
    }
    let h = rt_nearest(origin, way, reach, RT_MASK_ALL);
    if h.hit == 0u {
        return vec4<f32>(0.0);
    }
    let s = rt_surface(h);
    var rgb = s.colour.rgb;
    let flags = s.flags;
    let lit = ((flags >> 19u) & 1u) != 0u;
    if ((flags >> 26u) & 1u) != 0u && !lit {
        rgb *= view.light.w;
    }
    if lit {
        let at = origin + way * h.t;
        var n = s.normal;
        if dot(n, way) > 0.0 {
            n = -n;
        }
        let foliage = f32((flags >> 27u) & 31u) / 16.0;
        var shadow = 1.0;
        if view.shadow.x > 0.0 && (dot(n, view.sun.xyz) > 0.0 || foliage > 0.0) {
            if rt_blocked(at + n * RT_SEEN_LIFT, view.sun.xyz, RT_SEEN_SUN_REACH, RT_MASK_ALL) {
                shadow = 1.0 - view.shadow.x;
            }
        }
        rgb = lambert_foliage(rgb, n, shadow, foliage, 1.0, false) + vec3<f32>(f32((flags >> 12u) & 15u) / 15.0);
    }
    return vec4<f32>(fog_mix(rgb, h.t), 1.0);
}
