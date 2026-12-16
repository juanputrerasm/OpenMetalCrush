// The light every lit material takes (OpenMTM2 src/render/light-rig.js with "Natural light"; race.js's white sun of
// 2.2 and ambient light of 0.9, scaled by the weather, without it), and the curve. The hook the other parts call: a
// surface that shades itself (the ground's detail and weather, the water) takes `lambert`, `ambient_light` and
// `sun_light` from here and `tone` before its fog, so it is lit and rolled off as the rest of the world is.
enable wgpu_ray_query;
#define_import_path omc::light
#import omc::view::view
#ifdef RT_VEHICLE_LIGHTS
#import omc::view::vehicle_light_visibility
#endif
#import omc::tone::tone_curve
#ifdef RT_LAMP_SHADOWS
// The lamps' shadows by rays (rt.wgsl, docs/RAY_TRACING.md), an OpenMetalCrush desktop addition: three.js's spot lights
// here cast none. The trucks' lamps are lights of their own then (lamps.wgsl `lamps_light`), in place of their pools.
#import omc::rt::{rt_blocked, RT_MASK_ALL}
#import omc::lamps::lamps_light
#endif

const PI: f32 = 3.14159265;

// The sun's light on a face square to it: its colour times its strength (`sun.color * sun.intensity`).
fn sun_light() -> vec3<f32> {
#ifdef NATURAL_LIGHT
    return view.sun_light.rgb;
#else
    return vec3<f32>(view.sun.w) * view.tint.rgb;
#endif
}

// The light with no direction on a face turned to `n`: the white ambient light, or with Natural light the hemisphere
// light (three.js `HemisphereLight`: the ground's colour from below, the sky's from above, mixed by the face's lean).
fn ambient_light(n: vec3<f32>) -> vec3<f32> {
#ifdef NATURAL_LIGHT
    return mix(view.ground_light.rgb, view.sky_light.rgb, 0.5 * n.y + 0.5);
#else
    return vec3<f32>(view.light.x) * view.tint.rgb;
#endif
}

// three.js's Lambert of a surface of colour `c` facing `n` at the scene's lights, the sun let through by `shadow`
// (CSM: `directLight.color *= getShadow(...)`): each light's irradiance through the Lambert BRDF (c / pi).
fn lambert(c: vec3<f32>, n: vec3<f32>, shadow: f32) -> vec3<f32> {
    return lambert_ao(c, n, shadow, 1.0);
}

// `lambert` with the light with no direction let through by `ao` (view.wgsl `ambient_occlusion`).
fn lambert_ao(c: vec3<f32>, n: vec3<f32>, shadow: f32, ao: f32) -> vec3<f32> {
#ifdef NATURAL_LIGHT
    let direct = max(dot(n, view.sun.xyz), 0.0) * shadow;
    return c * (ambient_light(n) * ao + sun_light() * direct) / PI;
#else
    let direct = max(dot(n, view.sun.xyz), 0.0) * view.sun.w * shadow;
    return c * (view.light.x * ao + direct) * view.tint.rgb / PI;
#endif
}

// `lambert` with Community Patch 4's foliage (track-scene.js `foliage`, CP4_EXE_ANALYSIS.md 15.12): a translucency `t`
// lights a face by `mix(I, max(I, I_back), t)`, the sun's cosine taken as `mix(max(n.l, 0), |n.l|, t)`, so a leaf lit
// from behind glows instead of going dark. With `t` 0 it is `lambert_ao`.
fn lambert_foliage(c: vec3<f32>, n: vec3<f32>, shadow: f32, t: f32, ao: f32) -> vec3<f32> {
    let nl = dot(n, view.sun.xyz);
    let cosine = mix(max(nl, 0.0), abs(nl), t);
#ifdef NATURAL_LIGHT
    return c * (ambient_light(n) * ao + sun_light() * cosine * shadow) / PI;
#else
    return c * (view.light.x * ao + cosine * view.sun.w * shadow) * view.tint.rgb / PI;
#endif
}

// The curve, where the materials go to the screen themselves (light-rig.js: three.js's custom tone mapping, applied on
// the way to the screen): with the lens its final pass applies it, and the mirror's picture, a target of its own, takes
// none (`view.sun_light.w` 0). Without Natural light nothing is curved.
fn tone(color: vec3<f32>) -> vec3<f32> {
#ifdef NATURAL_LIGHT
    if view.sun_light.w > 0.5 {
        return tone_curve(color);
    }
#endif
    return color;
}

#ifdef POOLS
// The spot lights on what is lit (three.js `SpotLight` in a Lambert material; render/weather-scene.js's headlight pools,
// start-lamps.js's light): each one's irradiance at `world` on a face turned to `n`, no shadow, summed for every light
// shown, put out or not (game/truck-lights.js `placeHeadlightPools`). It goes through the Lambert BRDF as the rest:
// `c * pools_light(world, n) / PI` beside `lambert`.
fn pools_light(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let count = u32(view.pools.x);
    for (var i = 0u; i < count; i++) {
        let to = view.pool_at[i].xyz - world;
        let d = max(length(to), 1e-4);
        let l = to / d;
        let cone = view.pool_cone[i];
        // three.js `getSpotAttenuation` and `getDistanceAttenuation`.
        let spot = smoothstep(cone.x, cone.y, dot(-l, view.pool_way[i].xyz));
        var fall = 1.0;
        if cone.z > 0.0 {
            fall = 1.0 / max(pow(d, cone.z), 0.01);
        }
        let cutoff = view.pool_way[i].w;
        if cutoff > 0.0 {
            let r = d / cutoff;
            let s = clamp(1.0 - r * r * r * r, 0.0, 1.0);
            fall *= s * s;
        }
        let lit = view.pool_at[i].w * spot * fall * max(dot(n, l), 0.0);
#ifdef RT_LAMP_SHADOWS
        // A ray to the lamp from the face's lit side, stopping short of it so its own glass and housing do not cover it,
        // and short of its own truck (`pool_owner`).
        if lit > 1e-4 {
            let lift = select(-n, n, dot(n, l) >= 0.0);
            let reach = d - max(RT_LAMP_GAP, owner_exit(view.pool_owner[i], view.pool_at[i].xyz, -l));
            if reach > 0.0 && rt_blocked(world + lift * 0.03 + l * 0.03, l, reach, RT_MASK_ALL) {
                continue;
            }
        }
#endif
        sum += view.pool_colour[i].rgb * lit;
    }
#ifdef RT_LAMP_SHADOWS
    sum += lamps_light(world, n);
#endif
    return sum;
}

#ifdef RT_LAMP_SHADOWS
// How far short of a lamp its shadow ray stops, feet.
const RT_LAMP_GAP: f32 = 1.0;

// How far from a lamp at `lamp` along unit `way` its owner (`owner`: centre and reach, 0 for none) lies: to where the
// line leaves the owner's sphere when the lamp is inside it, else 0.
fn owner_exit(owner: vec4<f32>, lamp: vec3<f32>, way: vec3<f32>) -> f32 {
    let o = lamp - owner.xyz;
    let c = dot(o, o) - owner.w * owner.w;
    if owner.w <= 0.0 || c >= 0.0 {
        return 0.0;
    }
    let b = dot(o, way);
    return -b + sqrt(max(b * b - c, 0.0));
}
#endif
#endif
