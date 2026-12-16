// "Realistic water" (docs/WATER.md): OpenMetalCrush's own, not in OpenMTM2. The open water of "Reflective water"
// (water.wgsl, which ports OpenMTM2's src/render/water-surface.js) with what OpenMTM2's water leaves out to need no
// second view of the scene:
//
// - What the water mirrors is the world itself, drawn mirrored in the water's plane as a picture of its own (renderer.rs
//   "water mirror", half the screen's size, with its smaller pictures): the banks, the trucks, the trees and the clouds
//   stand upside down in it, whole. The waves bend each point's reflected way, so the picture is read where that way
//   leads (as far off as the mirror's depth says what is mirrored stands, and short of the bank the way meets), broken
//   up near and drawn out in streaks far off, and blurred as much as the water is rough. Where the plane is not the
//   mirror's (a lake of its own, the eye under the water) the water mirrors as water.wgsl does.
// - The waves' crests let the light through: looking toward the sun the thin tops of the waves glow in the water's
//   colour.
// - Clearer water, so the shallows show their bed (water_bed.wgsl `WATER_BED_REAL` with the waves' light on it) and the
//   colour deepens from the shore out.
// - Foam that runs in to the shore in bands and breaks up, over the shore's lace.
//
// The waves, the ripples and wakes, the rain's rings, Normal-Water, the glint, the shadows and the fog are water.wgsl's.
#import omc::view::{view, view_depth, sun_shadow}
#import omc::light::tone
#import omc::water_common::{surface, WaterOut, plane_vertex, lake_vertex, wave_field, noise_sampler, ripples, clamp_sampler, land_map, land_sampler, cloud, cloud_at, sky_along, rain_rings, depth_at, shore_fade, water_kept, water_fog, water_detail, water_mask, detail_sampler, mirror_pic, mirror_sampler}
#ifdef SSR
#import omc::ssr::ssr_trace
#endif
#ifdef RT_REFLECTIONS
#import omc::rt_shade::rt_seen
#endif
// The mirror's depth (renderer.rs "water mirror"), with the scene's samples.
#ifdef MIRROR_DEPTH_MS
@group(1) @binding(18) var mirror_depth: texture_depth_multisampled_2d;
#else
@group(1) @binding(18) var mirror_depth: texture_depth_2d;
#endif

@vertex
fn vs_plane(@builtin(vertex_index) i: u32) -> WaterOut {
    return plane_vertex(i);
}

@vertex
fn vs_lake(@location(0) position: vec3<f32>, @location(1) info: vec2<f32>, @builtin(instance_index) ii: u32) -> WaterOut {
    return lake_vertex(position, info, ii);
}

// water.wgsl's numbers.
const SLOPE_RANGE: f32 = 0.45;
const SLOPE_RMS: f32 = 0.1;
const FINEST_FT: f32 = 180.0;
const SNELL: f32 = 0.66147;
const INDEX: f32 = 1.333;
const GRAZING: f32 = 0.15;
const GLINT_MOST: f32 = 1.2;
const RIPPLE_TEXEL: f32 = 0.001953125;
const RIPPLE_SPAN_FT: f32 = 1.2;
const LAND_COLUMNS_A_RADIAN: f32 = 81.48733;
const RT_REFLECT_REACH: f32 = 4000.0;
// What a foot of the clearer water takes of red, green and blue (pond water takes 0.42, 0.115, 0.08: water.wgsl): a
// lake's, so a truck's depth still shows its bed.
const TAKES: vec3<f32> = vec3<f32>(0.3, 0.075, 0.055);
// How far off what the water mirrors stands at most, feet (the sky, and what is past the mirror's far plane): far enough
// that a wave's tilt moves it in the picture as it moves the sky.
const MIRROR_REACH_FAR: f32 = 3000.0;
// How much of the reflection's spread blurs the mirror's picture: the waves drawn already break it up, and what is too
// small to draw blurs a glancing reflection far less than its spread of slopes would (the facets seen at a glance are
// the flatter ones).
const MIRROR_BLUR: f32 = 0.3;
// How much of the waves' turn of the reflected way moves what the picture shows: the whole of it breaks a bank's
// reflection into strips of sky at a glance; less keeps the trees and trucks standing whole in the water, wavering.
const MIRROR_BEND: f32 = 0.4;

// The field at one of its sizes (water.wgsl `wave_at`), and its height there (the field's spreads, about 0 the mean)
// times `crest` onto `height`.
fn wave_at(size: u32, at: vec2<f32>, gain: f32, crest: f32, slope: ptr<function, vec2<f32>>, rough: ptr<function, f32>, height: ptr<function, f32>) {
    let way = surface.wave_ways[size];
    let across = vec2<f32>(-way.y, way.x);
    let p = vec3<f32>(vec2<f32>(dot(way.xy, at), dot(across, at)) * way.z, surface.wave_loop[size]);
    let field = textureSample(wave_field, noise_sampler, p);
    let s = (field.rg - 0.5) * (2.0 * SLOPE_RANGE);
    let mean_square = field.a * (2.0 * SLOPE_RANGE * SLOPE_RANGE);
    *slope += gain * (way.xy * s.x + across * s.y);
    *rough += gain * gain * max(mean_square - dot(s, s), 0.0);
    *height += gain * crest * (field.b - 0.5) * 8.0;
}

// The land a line leaving the water along `way` meets, as the map holds it (water.wgsl `land_along`).
fn land_along(way: vec3<f32>, blur: f32, on: f32) -> vec4<f32> {
    if on < 0.5 || surface.land.x < 0.5 {
        return vec4<f32>(0.0);
    }
    return textureSampleLevel(land_map, land_sampler, vec2<f32>(atan2(way.x, -way.z) / 6.2831853, sqrt(clamp(way.y, 0.0, 1.0))), blur);
}

// Where the mirror's picture shows the scene point `p`: its place (0 to 1) and how far ahead of the mirrored eye.
fn mirror_place(p: vec3<f32>) -> vec3<f32> {
    let c = surface.mirror * vec4<f32>(p, 1.0);
    let w = max(c.w, 1e-4);
    return vec3<f32>(c.x / w * 0.5 + 0.5, 0.5 - c.y / w * 0.5, c.w);
}

// How far from the still water's point `world` what it mirrors stands: the mirror's depth where its picture shows the
// point, taken back into the world (the mirrored camera looks through the point at it).
fn mirror_reach(world: vec3<f32>) -> f32 {
    let at = mirror_place(world).xy;
    let size = vec2<i32>(surface.mirror_at.zw);
    let texel = clamp(vec2<i32>(at * surface.mirror_at.zw), vec2<i32>(0), size - 1);
    let depth = textureLoad(mirror_depth, texel, 0);
    if depth >= 1.0 {
        return MIRROR_REACH_FAR;
    }
    let p = surface.mirror_back * vec4<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, depth, 1.0);
    return clamp(length(p.xyz / max(p.w, 1e-6) - world), 1.0, MIRROR_REACH_FAR);
}

// Where the way `back` off the water at `world` meets the ground (the ground map), if before `reach`: a wave turned from
// the still water's way can meet the bank short of what the still water mirrors, and past it the mirror's picture shows
// nothing (the ground is drawn from above only). Six steps, closer near the water, and the crossing between two.
fn ground_reach(world: vec3<f32>, back: vec3<f32>, reach: f32) -> f32 {
    if surface.ground_at.z < 0.5 {
        return reach;
    }
    var last = 0.0;
    var last_over = max(depth_at(world), 0.0);
    for (var k = 1; k <= 6; k++) {
        let t = reach * f32(k * k) / 36.0;
        let over = depth_at(world + back * t);
        if over < 0.0 {
            return max(mix(last, t, last_over / max(last_over - over, 1e-4)), 1.0);
        }
        last = t;
        last_over = over;
    }
    return reach;
}

// What the mirror's picture shows along the way `back` off the water at `world`, blurred by the reflection's `spread`
// (radians), on a plane that mirrors the land (`on`, else the sky alone as water.wgsl's); w how much of it is the
// picture's (0 off it or without one). A wave's tilt moves what is mirrored as far as it stands off: little at the foot
// of the bank, the sky's way for the sky; and blurs it as much, so a reflection is sharp where a thing meets the water
// and softens up it.
fn mirror_seen(world: vec3<f32>, back: vec3<f32>, spread: f32, on: f32) -> vec4<f32> {
    if surface.mirror_at.x < 0.5 || on < 0.5 {
        return vec4<f32>(0.0);
    }
    let reach = ground_reach(world, back, mirror_reach(world));
    let here = mirror_place(world + back * reach);
    if here.z <= 0.0 {
        return vec4<f32>(0.0);
    }
    // The spread as a blur in the picture: across the way and up it, each a radius in the picture's texels. A rough
    // surface blurs the reflection up and down more than across, so far off it is drawn out in streaks.
    let side_way = normalize(cross(back, vec3<f32>(0.0, 1.0, 0.0)) + vec3<f32>(1e-5, 0.0, 0.0));
    let up_way = normalize(cross(side_way, back));
    let blur = spread * MIRROR_BLUR;
    let across = mirror_place(world + normalize(back + side_way * blur) * reach).xy - here.xy;
    let up = mirror_place(world + normalize(back + up_way * blur) * reach).xy - here.xy;
    let texels = surface.mirror_at.zw;
    let lod = clamp(log2(max(length(across * texels), 1.0)), 0.0, surface.mirror_at.y);
    // Three reads along the streak.
    let streak = up * 0.6;
    let inside = vec2<f32>(0.002, 0.002);
    let a = textureSampleLevel(mirror_pic, mirror_sampler, clamp(here.xy, inside, 1.0 - inside), lod).rgb;
    let b = textureSampleLevel(mirror_pic, mirror_sampler, clamp(here.xy + streak, inside, 1.0 - inside), lod).rgb;
    let c = textureSampleLevel(mirror_pic, mirror_sampler, clamp(here.xy - streak, inside, 1.0 - inside), lod).rgb;
    let edge = min(min(here.x, 1.0 - here.x), min(here.y, 1.0 - here.y));
    return vec4<f32>(max(a * 0.5 + (b + c) * 0.25, vec3<f32>(0.0)), smoothstep(-0.02, 0.03, edge));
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
    let time = surface.time.x;

    // The waves (water.wgsl), and how high the small waves stand at the point (the two finest sizes, in about their
    // spread in a clear day's wind: the crests that glow are theirs, thin).
    let crest_of = 1.0 / 0.7;
    let gusts = cloud_at((at - surface.gust_at.xy) * surface.gust_at.z, dx * surface.gust_at.z * 61.0, dy * surface.gust_at.z * 61.0, 61.0).rg;
    let gust = mix(0.25, 1.45, smoothstep(0.32, 0.68, gusts.r * 0.65 + gusts.g * 0.35));
    let shallow = 0.35 + 0.65 * smoothstep(0.0, 2.0, depth);
    var slope = vec2<f32>(0.0);
    var rough = 0.0;
    var height = 0.0;
    wave_at(0u, at, surface.wave_gain.x * sqrt(gust) * shallow, 0.0, &slope, &rough, &height);
    wave_at(1u, at, surface.wave_gain.y * gust * shallow, 0.0, &slope, &rough, &height);
    wave_at(2u, at, surface.wave_gain.z * gust * shallow, crest_of, &slope, &rough, &height);
    let finest = surface.wave_gain.w * gust * shallow;
    let near = 1.0 - smoothstep(FINEST_FT * 2.0 / 3.0, FINEST_FT, dist);
    wave_at(3u, at, finest * near, crest_of, &slope, &rough, &height);
    rough += finest * finest * (1.0 - near * near) * (2.0 * SLOPE_RMS * SLOPE_RMS);
    rough += surface.wave_rough.x * gust * gust * shallow * shallow;
    if surface.time.w > 0.0 {
        slope += rain_rings(at, time) * (surface.time.w * 0.5 / (1.0 + dist / 450.0));
    }
    // The ripples and wakes (water.wgsl).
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
        rough += 0.05 * churned;
        height += stirred.r * 6.0 * shown;
    }
    // Normal-Water (water.wgsl).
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
    var face = normalize(vec3<f32>(-slope.x, 1.0, slope.y));
    var mirror_face = normalize(vec3<f32>(-(slope.x + 1.5 * detail.x), 1.0, slope.y + 1.5 * detail.y));
    if under {
        face = -face;
        mirror_face = -mirror_face;
    }
    let cos_eye = clamp(dot(eye, face), 0.0, 1.0);
    rough = max(rough, 1e-4);
    let spread = 2.0 * sqrt(0.5 * rough);
    // Schlick's Fresnel with water's 2 %; a rough surface mirrors less at a glance, as its facets turn to the eye.
    let glance_edge = max(1.0 - 1.6 * spread, 0.02);
    let glance = 0.02 + (glance_edge - 0.02) * pow(1.0 - cos_eye, 5.0);
    var back = reflect(-eye, mirror_face);
    var color: vec3<f32>;
    var alpha: f32;
    if under {
        // From below (water.wgsl): Snell's window and the mirror of the water outside it.
        let up = -eye.y + (slope.x + slope.y) * 0.25;
        let window = smoothstep(SNELL - 0.07, SNELL + 0.05, up);
        var through = refract(-eye, face, INDEX);
        through.y = abs(through.y);
        let above = sky_along(normalize(through + vec3<f32>(0.0, 1e-3, 0.0)), 2.0) * 0.85 + surface.sun_color.rgb * pow(max(dot(through, surface.sun.xyz), 0.0), 60.0) * 0.6;
        color = mix(surface.scatter.rgb * surface.daylight.rgb * 4.2, above, window);
        alpha = mix(0.92, 0.8, window);
    } else {
        back.y = max(back.y, 0.004);
        back = normalize(back);
        // The line of sight through the water, bent toward the upright: it takes the bed's light, red first, and gives the
        // water's own, the daylight it scatters (water.wgsl), through the clearer water.
        let path = max(depth, 0.0) / sqrt(1.0 - (1.0 - eye.y * eye.y) / (INDEX * INDEX));
        let passes = exp(-TAKES * path);
        var hides = 1.0 - dot(passes, vec3<f32>(0.2126, 0.7152, 0.0722));
        var body = surface.scatter.rgb * daylight * (1.0 - passes) / max(hides, 1e-3);
        // Seen low over deep water the water's own light comes back along more of it, brighter and greener.
        body *= 1.0 + 0.6 * (1.0 - cos_eye) * smoothstep(1.0, 8.0, depth);
        if churned + silt > 0.002 {
            let aired = smoothstep(0.04, 0.6, churned);
            let silted = smoothstep(0.0, 0.45, silt) * (1.0 - smoothstep(4.0, 14.0, depth));
            body = mix(body, vec3<f32>(0.3, 0.42, 0.41) * daylight, aired * 0.65);
            hides = max(hides, aired * 0.55);
            body = mix(body, (surface.silt_tone.rgb * 1.3 + 0.06) * daylight * 0.8, silted);
            hides = max(hides, silted * 0.97);
        }
        // What it mirrors: the mirror's picture where it has one, else the land the line off the water meets and the sky
        // past it, with the screen's or the rays' reflections where they are on.
        let still = vec3<f32>(-eye.x, eye.y, -eye.z);
        let mirror = mirror_seen(in.world, normalize(mix(still, back, MIRROR_BEND)), spread, in.land_on);
        var mirrored = vec3<f32>(0.0);
        if mirror.w < 0.999 {
            let land = land_along(back, log2(max(1.0, spread * LAND_COLUMNS_A_RADIAN)), in.land_on);
            mirrored = sky_along(back, log2(max(1.0, spread * 700.0))) * (1.0 - land.a) + land.rgb;
            if surface.mirror_at.x < 0.5 {
#ifdef SSR
                let ssr_hit = ssr_trace(in.world, back, rough, in.clip.xy);
                mirrored = mix(mirrored, ssr_hit.rgb, ssr_hit.a);
#endif
#ifdef RT_REFLECTIONS
                let rt_hit = rt_seen(in.world + vec3<f32>(0.0, 0.05, 0.0), back, RT_REFLECT_REACH, spread, in.clip.xy);
                mirrored = mix(mirrored, rt_hit.rgb, rt_hit.a);
#endif
            }
        }
        mirrored = mix(mirrored, mirror.rgb, mirror.w);
        // The sun's glint (water.wgsl, Cox and Munk).
        let half_way = normalize(eye + surface.sun.xyz);
        let off = vec2<f32>(-half_way.x, half_way.z) / max(half_way.y, 0.05) - slope;
        let sigma2 = 0.5 * rough;
        let facets = exp(-dot(off, off) / (2.0 * sigma2)) / (6.2831853 * sigma2);
        let sends = 0.02 + 0.98 * pow(1.0 - max(dot(eye, half_way), 0.0), 5.0);
        let glint = facets * sends / (4.0 * max(cos_eye, GRAZING) * pow(max(dot(half_way, face), 0.05), 4.0));
        let sparkle = surface.sun_glint.rgb * min(glint, GLINT_MOST) * sun_lit;
        // The crests let the sun through: looking toward it, the light that entered a wave's sunward face comes out of its
        // thin top in the water's colour.
        let sun_flat = normalize(vec2<f32>(surface.sun.x, surface.sun.z) + vec2<f32>(1e-5, 0.0));
        let eye_flat = normalize(vec2<f32>(eye.x, eye.z) + vec2<f32>(1e-5, 0.0));
        let toward = pow(clamp(-dot(eye_flat, sun_flat), 0.0, 1.0), 3.0) * (1.0 - smoothstep(0.35, 0.9, surface.sun.y));
        let crest = smoothstep(1.3, 2.6, height) * (0.4 + 0.6 * (1.0 - cos_eye));
        let glow = surface.scatter.rgb * vec3<f32>(0.6, 1.25, 1.0) * surface.sun_glint.rgb * (sun_lit * toward * crest * 1.4 * smoothstep(0.4, 3.0, depth));
        alpha = 1.0 - (1.0 - glance) * (1.0 - hides);
        let detail_shade = clamp(1.0 + 2.4 * dot(detail, vec2<f32>(0.6, 0.8)), 0.7, 1.3);
        let seen = (mirrored * glance + (1.0 - glance) * (hides * body + glow)) * detail_shade + sparkle;
        alpha = max(alpha, clamp(dot(sparkle + glow, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0));
        color = seen / max(alpha, 1e-3);
        // Foam where the water meets the shore (water.wgsl's lace), and bands of it running in to the shore, broken up.
        let lace = cloud_at(at / 40.0 + time * 0.004, dx, dy, 40.0).a * 0.6 + cloud_at(at / 23.0 - time * 0.006, dx, dy, 23.0).b * 0.4;
        let reach = 0.3 + 0.22 * sin(time * 0.7 + cloud_here.r * 9.0);
        var foam = (1.0 - smoothstep(0.0, reach, depth)) * smoothstep(0.25, 0.6, cloud_here.b + 0.25 * sin(time * 1.3 + cloud_here.g * 12.0))
            * smoothstep(0.32, 0.62, lace) * 0.8;
        let band_phase = depth * 5.5 - time * 0.9 + cloud_here.r * 6.0;
        let band = smoothstep(0.55, 1.0, sin(band_phase)) * (1.0 - smoothstep(0.15, 1.3, depth)) * smoothstep(0.0, 0.06, depth);
        foam = max(foam, band * smoothstep(0.45, 0.8, lace + 0.3 * cloud_here.a) * 0.7);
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
        // Foam is lit by the sky and, where it reaches, the sun.
        let foam_light = daylight * (0.76 + 0.16 * clots + 0.12 * bubbles);
        color = mix(color, vec3<f32>(0.9, 0.93, 0.95) * foam_light, foam * 0.94);
        alpha = max(alpha, foam * 0.94) * smoothstep(-0.02, 0.1, depth);
    }
    alpha *= shore_fade(in.dry, cloud_here.g);
    return vec4<f32>(water_fog(tone(color), in.world, in.clip.xy), alpha * water_kept(in.world));
}
