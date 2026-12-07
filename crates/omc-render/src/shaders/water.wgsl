// The open water of "Reflective water" (OpenMTM2 src/render/water-surface.js `WATER_FRAGMENT`; docs/VISUALS.md,
// "Water", "Waves", "The land in it", "Ripples and wakes", "Under water"): the wave field at four sizes in gusts, its
// slope far off as roughness; the sky and the land mirrored through the Fresnel term; the sun's glint (Cox and Munk);
// the light through the water's depth over the bed; the trucks' ripples, foam and silt; the shore's lace; from below
// Snell's window. One pass over the water; the land in it comes from water_land.wgsl's map. Community Patch 4's
// Normal-Water (beta 0.53 hotfixes 2 and 3) adds its detail normal's drifting layers where its mask or switch says.
#import omc::view::{view, view_depth, sun_shadow}
#import omc::light::tone
#import omc::water_common::{surface, WaterOut, plane_vertex, lake_vertex, wave_field, noise_sampler, ripples, clamp_sampler, land_map, land_sampler, cloud, cloud_at, sky_along, rain_rings, depth_at, shore_fade, water_kept, water_fog, water_detail, water_mask, detail_sampler}
#ifdef SSR
#import omc::ssr::ssr_trace
#endif
#ifdef RT_REFLECTIONS
// Hardware ray tracing's reflections (rt_shade.wgsl, docs/RAY_TRACING.md), an OpenMetalCrush desktop addition.
#import omc::rt_shade::rt_seen
#endif

@vertex
fn vs_plane(@builtin(vertex_index) i: u32) -> WaterOut {
    return plane_vertex(i);
}

@vertex
fn vs_lake(@location(0) position: vec3<f32>, @location(1) info: vec2<f32>, @builtin(instance_index) ii: u32) -> WaterOut {
    return lake_vertex(position, info, ii);
}

// WATER_WAVES.slopeRange, slopeRms; WATER_WAVE_LAYOUT.finestFt, gustReach; game/water.js's numbers.
const SLOPE_RANGE: f32 = 0.45;
const SLOPE_RMS: f32 = 0.1;
const FINEST_FT: f32 = 180.0;
const SNELL: f32 = 0.66147;
const INDEX: f32 = 1.333;
const TAKES: vec3<f32> = vec3<f32>(0.42, 0.115, 0.08);
const GRAZING: f32 = 0.15;
const GLINT_MOST: f32 = 1.2;
const RIPPLE_TEXEL: f32 = 0.001953125;
const RIPPLE_SPAN_FT: f32 = 1.2;
const LAND_COLUMNS_A_RADIAN: f32 = 81.48733;
// How far a reflection's ray looks, feet (RT_REFLECTIONS).
const RT_REFLECT_REACH: f32 = 4000.0;

// The field at one of its sizes at the map point `at`, as strong as `gain`: its slope onto `slope` (the map's axes),
// and the mean square of what of it is too fine to show here onto `rough`.
fn wave_at(size: u32, at: vec2<f32>, gain: f32, slope: ptr<function, vec2<f32>>, rough: ptr<function, f32>) {
    let way = surface.wave_ways[size];
    let across = vec2<f32>(-way.y, way.x);
    let p = vec3<f32>(vec2<f32>(dot(way.xy, at), dot(across, at)) * way.z, surface.wave_loop[size]);
    let field = textureSample(wave_field, noise_sampler, p);
    let s = (field.rg - 0.5) * (2.0 * SLOPE_RANGE);
    let mean_square = field.a * (2.0 * SLOPE_RANGE * SLOPE_RANGE);
    *slope += gain * (way.xy * s.x + across * s.y);
    *rough += gain * gain * max(mean_square - dot(s, s), 0.0);
}

// The land a line leaving the water along `way` meets, as the map holds it, and how much of the line it fills.
fn land_along(way: vec3<f32>, blur: f32, on: f32) -> vec4<f32> {
    if on < 0.5 || surface.land.x < 0.5 {
        return vec4<f32>(0.0);
    }
    return textureSampleLevel(land_map, land_sampler, vec2<f32>(atan2(way.x, -way.z) / 6.2831853, sqrt(clamp(way.y, 0.0, 1.0))), blur);
}

@fragment
fn fs_main(in: WaterOut) -> @location(0) vec4<f32> {
    // SETUP: where the point is, how deep the water under it, the light on it.
    let to_eye = view.eye.xyz - in.world;
    let dist = length(to_eye);
    let eye = to_eye / dist;
    let under = eye.y < 0.0;
    let at = vec2<f32>(in.world.x, -in.world.z);
    let dx = dpdx(at);
    let dy = dpdy(at);
    let depth = depth_at(in.world);
    let cloud_here = cloud_at(at / 61.0, dx, dy, 61.0);
    let sun_lit = sun_shadow(in.world, vec3<f32>(0.0, 1.0, 0.0), view_depth(in.world));
    let shade = 1.0 - surface.sky.z * (1.0 - sun_lit);
    let daylight = surface.daylight.rgb * shade;

    // The waves: four sizes, with the wind and gusting; far off their slope becomes roughness; lying down in the shallows.
    let gusts = cloud_at((at - surface.gust_at.xy) * surface.gust_at.z, dx * surface.gust_at.z * 61.0, dy * surface.gust_at.z * 61.0, 61.0).rg;
    let gust = mix(0.25, 1.45, smoothstep(0.32, 0.68, gusts.r * 0.65 + gusts.g * 0.35));
    let shallow = 0.35 + 0.65 * smoothstep(0.0, 2.0, depth);
    var slope = vec2<f32>(0.0);
    var rough = 0.0;
    wave_at(0u, at, surface.wave_gain.x * sqrt(gust) * shallow, &slope, &rough);
    wave_at(1u, at, surface.wave_gain.y * gust * shallow, &slope, &rough);
    wave_at(2u, at, surface.wave_gain.z * gust * shallow, &slope, &rough);
    // The finest only near the eye (read always, weighed out, so its filtering keeps to uniform control flow).
    let finest = surface.wave_gain.w * gust * shallow;
    let near = 1.0 - smoothstep(FINEST_FT * 2.0 / 3.0, FINEST_FT, dist);
    wave_at(3u, at, finest * near, &slope, &rough);
    rough += finest * finest * (1.0 - near * near) * (2.0 * SLOPE_RMS * SLOPE_RMS);
    rough += surface.wave_rough.x * gust * gust * shallow * shallow;
    // Rain's rings, fewer far off.
    if surface.time.w > 0.0 {
        slope += rain_rings(at, surface.time.x) * (surface.time.w * 0.5 / (1.0 + dist / 450.0));
    }
    // The ripples and wakes the trucks stir, the water they beat white and the silt they stir up, about the eye.
    var churned = 0.0;
    var silt = 0.0;
    var stirred = vec4<f32>(0.0);
    let ripple_uv = (at - surface.ripple_at.xy) * surface.ripple_at.z;
    if surface.ripple_at.w > 0.5 && all(ripple_uv > vec2<f32>(0.0)) && all(ripple_uv < vec2<f32>(1.0)) {
        let t = vec2<f32>(RIPPLE_TEXEL, 0.0);
        let ripple_slope = vec2<f32>(
            textureSampleLevel(ripples, clamp_sampler, ripple_uv + t.xy, 0.0).r - textureSampleLevel(ripples, clamp_sampler, ripple_uv - t.xy, 0.0).r,
            textureSampleLevel(ripples, clamp_sampler, ripple_uv + t.yx, 0.0).r - textureSampleLevel(ripples, clamp_sampler, ripple_uv - t.yx, 0.0).r,
        ) / RIPPLE_SPAN_FT;
        let edge = min(ripple_uv, 1.0 - ripple_uv);
        let shown = smoothstep(0.0, 0.1, min(edge.x, edge.y));
        slope += ripple_slope * (1.4 * shown);
        stirred = textureSampleLevel(ripples, clamp_sampler, ripple_uv, 0.0) * shown;
        churned = stirred.b;
        silt = stirred.a;
        // Churned water is rough: what it mirrors blurs, and its glints spread.
        rough += 0.05 * churned;
    }
    // Normal-Water (CP4_EXE_ANALYSIS.md 15.2.5): two layers of the detail normal drifting slowly, one repeating every
    // 64 ft and one every 118.7 ft, scaled by the mask (black the base strength, white 5x), faded where a point covers
    // more than 1.5 to 5 ft and with the fog; added to the slope before the mirror, the Fresnel and the glint read it.
    var detail = vec2<f32>(0.0);
    if surface.detail.x > 0.5 {
        let seen = 1.0 - smoothstep(view.fog.x, view.fog.y, view_depth(in.world)) * view.fog.z;
        let lod = 1.0 - smoothstep(1.5, 5.0, max(length(dx), length(dy)));
        if seen > 0.0 && lod > 0.0 {
            let w = surface.detail.w;
            let mk = textureSampleGrad(water_mask, detail_sampler, at / w, dx / w, dy / w).r;
            let t = surface.detail.z;
            let k = 0.26953125 / 32.0;
            let n_a = textureSampleGrad(water_detail, detail_sampler, at / 64.0 + t * vec2<f32>(0.020, 0.010), dx / 64.0, dy / 64.0).rg * 2.0 - 1.0;
            let n_b = textureSampleGrad(water_detail, detail_sampler, at * k + t * vec2<f32>(-0.010, 0.015), dx * k, dy * k).rg * 2.0 - 1.0;
            detail = -(n_a + n_b) * (0.02 * (1.0 + 4.0 * mk) * lod * seen * surface.detail.y);
        }
    }
    slope += detail;
    // The scene mirrors z, so a slope along the map's second axis leans the other way.
    var face = normalize(vec3<f32>(-slope.x, 1.0, slope.y));
    // What the water mirrors leans with the detail half as much again.
    var mirror_face = normalize(vec3<f32>(-(slope.x + 1.5 * detail.x), 1.0, slope.y + 1.5 * detail.y));
    if under {
        face = -face;
        mirror_face = -mirror_face;
    }
    let glance = 0.02 + 0.98 * pow(clamp(1.0 - dot(eye, face), 0.0, 1.0), 5.0);
    var back = reflect(-eye, mirror_face);
    rough = max(rough, 1e-4);
    let spread = 2.0 * sqrt(0.5 * rough);
    var color: vec3<f32>;
    var alpha: f32;
    if under {
        // From below: within Snell's window the sky through the surface, ruffled and bright; outside it a mirror of the water.
        let up = -eye.y + (slope.x + slope.y) * 0.25;
        let window = smoothstep(SNELL - 0.07, SNELL + 0.05, up);
        var through = refract(-eye, face, INDEX);
        through.y = abs(through.y);
        let above = sky_along(normalize(through + vec3<f32>(0.0, 1e-3, 0.0)), 2.0) * 0.85 + surface.sun_color.rgb * pow(max(dot(through, surface.sun.xyz), 0.0), 60.0) * 0.6;
        color = mix(surface.scatter.rgb * surface.daylight.rgb * 4.2, above, window);
        alpha = mix(0.92, 0.8, window);
    } else {
        back.y = abs(back.y);
        // The line of sight through the water, bent toward the upright: it takes the bed's light, red first, and gives the
        // water's own, the daylight it scatters.
        let path = max(depth, 0.0) / sqrt(1.0 - (1.0 - eye.y * eye.y) / (INDEX * INDEX));
        let passes = exp(-TAKES * path);
        var hides = 1.0 - dot(passes, vec3<f32>(0.2126, 0.7152, 0.0722));
        var body = surface.scatter.rgb * daylight * (1.0 - passes) / max(hides, 1e-3);
        // Churned water: milky and pale where it is beaten full of air, clouded with silt over a shallow bed.
        if churned + silt > 0.002 {
            let aired = smoothstep(0.04, 0.6, churned);
            let silted = smoothstep(0.0, 0.45, silt) * (1.0 - smoothstep(4.0, 14.0, depth));
            body = mix(body, vec3<f32>(0.3, 0.42, 0.41) * daylight, aired * 0.65);
            hides = max(hides, aired * 0.55);
            body = mix(body, (surface.silt_tone.rgb * 1.3 + 0.06) * daylight * 0.8, silted);
            hides = max(hides, silted * 0.97);
        }
        // What it mirrors, blurred by the roughness: the land the line off the water meets, and the sky past it.
        let land = land_along(back, log2(max(1.0, spread * LAND_COLUMNS_A_RADIAN)), in.land_on);
        var mirrored = sky_along(back, log2(max(1.0, spread * 700.0))) * (1.0 - land.a) + land.rgb;
#ifdef SSR
        let ssr_hit = ssr_trace(in.world, back, rough, in.clip.xy);
        mirrored = mix(mirrored, ssr_hit.rgb, ssr_hit.a);
#endif
#ifdef RT_REFLECTIONS
        // What the line off the water meets, traced: the land and what stands on it, the trucks; the sky and the map's
        // land past its reach.
        let rt_hit = rt_seen(in.world + vec3<f32>(0.0, 0.05, 0.0), back, RT_REFLECT_REACH, spread, in.clip.xy);
        mirrored = mix(mirrored, rt_hit.rgb, rt_hit.a);
#endif
        // The sun's glint (Cox and Munk): the share of the facets tipped to send the sun to the eye.
        let half_way = normalize(eye + surface.sun.xyz);
        let off = vec2<f32>(-half_way.x, half_way.z) / max(half_way.y, 0.05) - slope;
        let sigma2 = 0.5 * rough;
        let facets = exp(-dot(off, off) / (2.0 * sigma2)) / (6.2831853 * sigma2);
        let sends = 0.02 + 0.98 * pow(1.0 - max(dot(eye, half_way), 0.0), 5.0);
        let glint = facets * sends / (4.0 * max(dot(eye, face), GRAZING) * pow(max(dot(half_way, face), 0.05), 4.0));
        let sparkle = surface.sun_glint.rgb * min(glint, GLINT_MOST) * sun_lit;
        // What the surface mirrors, as much as it mirrors, and of the rest the water's own light as its depth hides the bed.
        alpha = 1.0 - (1.0 - glance) * (1.0 - hides);
        // The detail reads as light and dark facets from any angle (CP4's brightness at 2.4 times its slope).
        let detail_shade = clamp(1.0 + 2.4 * dot(detail, vec2<f32>(0.6, 0.8)), 0.7, 1.3);
        let seen = (mirrored * glance + (1.0 - glance) * hides * body) * detail_shade + sparkle;
        alpha = max(alpha, clamp(dot(sparkle, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0));
        color = seen / max(alpha, 1e-3);
        // Foam where the water meets the shore, lapping in and out: a lace, broken and thin.
        let time = surface.time.x;
        let lace = cloud_at(at / 40.0 + time * 0.004, dx, dy, 40.0).a * 0.6 + cloud_at(at / 23.0 - time * 0.006, dx, dy, 23.0).b * 0.4;
        let reach = 0.3 + 0.22 * sin(time * 0.7 + cloud_here.r * 9.0);
        var foam = (1.0 - smoothstep(0.0, reach, depth)) * smoothstep(0.25, 0.6, cloud_here.b + 0.25 * sin(time * 1.3 + cloud_here.g * 12.0))
            * smoothstep(0.32, 0.62, lace) * 0.8;
        // And where the trucks have beaten it white: whitewater fresh, ragged patches as it thins, then a lace.
        var clots = 0.5;
        var bubbles = 0.5;
        if churned > 0.004 {
            let froth = cloud_at(at / 9.0 - time * vec2<f32>(0.006, 0.009) + stirred.r * 0.06, dx, dy, 9.0).ba;
            clots = froth.x;
            bubbles = froth.y;
            let patch_ = clamp(0.5 + 2.6 * (0.65 * (clots - 0.5) + 0.35 * (bubbles - 0.5)) + 0.35 * clamp(stirred.r, -0.5, 0.5), 0.0, 1.0);
            let white = smoothstep(0.92 - churned, 1.08 - churned, patch_);
            let lacework = smoothstep(0.25, 0.55, churned * (0.2 + 1.8 * lace)) * smoothstep(0.02, 0.12, churned);
            foam = max(foam, max(white * 0.95, lacework * 0.8));
        }
        color = mix(color, vec3<f32>(0.9, 0.93, 0.95) * daylight * (0.76 + 0.16 * clots + 0.12 * bubbles), foam * 0.94);
        alpha = max(alpha, foam * 0.94) * smoothstep(-0.02, 0.1, depth);
    }
    alpha *= shore_fade(in.dry, cloud_here.g);
    return vec4<f32>(water_fog(tone(color), in.world, in.clip.xy), alpha * water_kept(in.world));
}
