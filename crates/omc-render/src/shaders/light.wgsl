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
// here cast none. The trucks' lamps are lights of their own then (lamps.wgsl `lamps_light_of`), in place of their pools.
#import omc::rt::{rt_blocked, RT_MASK_ALL, RT_MASK_CARDS}
#import omc::lamps::lamps_light_of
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

// The sun's light on dust and what else flies low over the ground. With Natural light it falls off with the sun's height
// as it does on the ground the dust rose from: whole from 45 degrees up (the stock levels' sun), a quarter at Dusk's 11
// degrees. Lit square on whatever the hour, dust at Dusk stood out several times brighter than its road (user, 2026-12-22).
fn sun_on_dust() -> vec3<f32> {
#ifdef NATURAL_LIGHT
    return sun_light() * clamp(view.sun.y * 1.41421356, 0.0, 1.0);
#else
    return sun_light();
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

// The light with no direction inside the 3D cockpit: a cab has a roof, which hides about half of the sky, and what comes in has been round
// its metal and padding. So it keeps `CAB_SKY_SHARE` of its strength and `CAB_SKY_TINT` of its colour. With all of the
// open sky's light the black padding and the wheel stood out pale and blue-gray wherever the sun did not reach (OpenMTM2
// cockpit-shadows.js `shadeByCab`).
const CAB_SKY_SHARE: f32 = 0.5;
const CAB_SKY_TINT: f32 = 0.15;
fn cab_tint(light: vec3<f32>) -> vec3<f32> {
    return CAB_SKY_SHARE * mix(vec3<f32>(dot(light, vec3<f32>(0.2126, 0.7152, 0.0722))), light, CAB_SKY_TINT);
}

// `ambient_light`, or inside the 3D cockpit (`cab`) that light as it is there: with Natural light alone, whose sky and
// ground have a colour.
fn ambient_at(n: vec3<f32>, cab: bool) -> vec3<f32> {
    let light = ambient_light(n);
#ifdef NATURAL_LIGHT
    if cab {
        return cab_tint(light);
    }
#endif
    return light;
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
// `cab`: a part of the 3D cockpit (`ambient_at`).
fn lambert_foliage(c: vec3<f32>, n: vec3<f32>, shadow: f32, t: f32, ao: f32, cab: bool) -> vec3<f32> {
    let nl = dot(n, view.sun.xyz);
    let cosine = mix(max(nl, 0.0), abs(nl), t);
#ifdef NATURAL_LIGHT
    return c * (ambient_at(n, cab) * ao + sun_light() * cosine * shadow) / PI;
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

// The pools' light on a model (`model`): `view.pools.z` of the ground's (two thirds times Options' "Night glow",
// light_rig.rs `model_glow`), as the traced lamps' levels off (lamps.wgsl `lamp_knee`): a face turned to a truck's
// lamps glowed in their pool's light (user 2026-12-18).
fn model_pools() -> f32 {
    return view.pools.z;
}

#ifdef POOLS
// The spot lights on what is lit (three.js `SpotLight` in a Lambert material; render/weather-scene.js's headlight pools,
// start-lamps.js's light): each one's irradiance at `world` on a face turned to `n`, no shadow, summed for every light
// shown, put out or not (game/truck-lights.js `placeHeadlightPools`). It goes through the Lambert BRDF as the rest:
// `c * pools_light(world, n) / PI` beside `lambert`.
fn pools_light(world: vec3<f32>, n: vec3<f32>, plane: vec3<f32>) -> vec3<f32> {
    return pools_light_of(world, n, false, false, false, plane);
}

// Both the visual beacon flash and its projected light use the same azimuthal lobe. The
// projected direction is measured relative to the tilted truck, not a separate downward cone.
fn pool_spot(i: u32, toward: vec3<f32>) -> f32 {
    let cone = view.pool_cone[i];
    let up = view.pool_beacon_up[i];
    let aim = view.pool_way[i].xyz;
    if up.w > 0.5 {
        let horizontal = toward - up.xyz * dot(toward, up.xyz);
        let len = length(horizontal);
        if len < 1e-5 { return 0.0; }
        return smoothstep(cone.x, cone.y, dot(horizontal / len, aim));
    }
    return smoothstep(cone.x, cone.y, dot(toward, aim));
}

// `pools_light` on a model (`model`: the lamps' light levels off, lamps.wgsl `LAMP_KNEE`), or a camera-facing card
// (`card`): its rays leave the cards out, as the sun's do (view.wgsl
// `sun_shadow_of`), for its own tree stands turned to the sun in the scene the rays see and crosses it down its middle.
fn pools_light_of(world: vec3<f32>, n: vec3<f32>, card: bool, model: bool, cockpit: bool, plane: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
#ifdef RT_LAMP_SHADOWS
    let mask = select(RT_MASK_ALL, RT_MASK_ALL & ~RT_MASK_CARDS, card);
#endif
    let count = u32(view.pools.x);
    for (var i = 0u; i < count; i++) {
        // The seated truck's roof shields its interior even without the exterior mesh.
        if cockpit && view.pool_colour[i].w > 0.5 { continue; }
        let to = view.pool_at[i].xyz - world;
        let d = max(length(to), 1e-4);
        let l = to / d;
        let cone = view.pool_cone[i];
        // three.js `getSpotAttenuation` and `getDistanceAttenuation`.
        let spot = pool_spot(i, -l);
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
            if reach > 0.0 && rt_blocked(world + lift * 0.03 + l * 0.03, l, reach, mask) {
                continue;
            }
        }
#endif
        sum += view.pool_colour[i].rgb * lit;
    }
    sum *= select(1.0, model_pools(), model);
#ifdef RT_LAMP_SHADOWS
    sum += lamps_light_of(world, n, card, model, cockpit, plane);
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
