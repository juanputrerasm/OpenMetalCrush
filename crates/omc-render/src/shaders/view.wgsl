// The frame's view, fog and start lamps, shared by every world shader (omc::view).
// With RT_SHADOWS the sun's shadow is a ray to the sun (rt.wgsl) instead of the cascades. The directive is here as the
// ray tracing's import needs it; a shader without ray queries is not changed by it.
enable wgpu_ray_query;
#define_import_path omc::view
#ifdef RT_SHADOWS
#import omc::rt::{rt_blocked, rt_cone, rt_noise, RT_MASK_ALL, RT_MASK_CARDS, RT_MASK_GRASS}
#endif

struct View {
    view_proj: mat4x4<f32>,
    // The eye, scene feet; w holds the TAAU texture mip bias (log2(render_scale), 0 when inactive).
    eye: vec4<f32>,
    // The way the camera looks (the fog's depth is along it).
    forward: vec4<f32>,
    // Linear RGB.
    fog_color: vec4<f32>,
    // near, far, on (0 or 1), unused.
    fog: vec4<f32>,
    lamp_red: vec4<f32>,
    lamp_green: vec4<f32>,
    // The way to the sun (scene), and its strength in w.
    sun: vec4<f32>,
    // x: the ambient light's strength; y: unused; z: the instances in a world copy; w: the
    // classic look's unlit ground's brightness by the weather's light.
    light: vec4<f32>,
    // The nine copies of the world (render/track-scene.js `WORLD_COPIES`): x, z offset in scene feet, w 1 when drawn.
    copies: array<vec4<f32>, 9>,
    // The sun's shadow cascades (render/sun-shadows.js): each one's light matrix, the view depth its band ends at
    // (feet), its normal offset (feet) and depth bias; x of `shadow` their strength (0: none), y the map's texels.
    shadow_matrices: array<mat4x4<f32>, 4>,
    shadow_ends: vec4<f32>,
    shadow_normal_bias: vec4<f32>,
    shadow_depth_bias: vec4<f32>,
    shadow: vec4<f32>,
    // The 3D cockpit's own map (shadows.rs `cab_fit`): its light's matrix; x 1 where the cab has one, y its normal
    // offset (feet), z its depth bias, w its layer.
    cab_shadow_matrix: mat4x4<f32>,
    cab_shadow: vec4<f32>,
    // Natural light (render/light-rig.js, light.wgsl): the sun's colour times its strength, w 1 where the materials
    // apply the curve themselves; the hemisphere light's sky colour from above and ground colour from below.
    sun_light: vec4<f32>,
    sky_light: vec4<f32>,
    ground_light: vec4<f32>,
    // Glossy paint (render/gloss.js, gloss.wgsl): the sky art's colours overhead (w: how much more paint shines wet)
    // and at the horizon, the ground's below the horizon, and the sun's light for the glint.
    gloss_zenith: vec4<f32>,
    gloss_horizon: vec4<f32>,
    gloss_ground: vec4<f32>,
    gloss_sun: vec4<f32>,
    // The lights on the ground (light.wgsl `pools_light`; renderer.rs `PoolLight`): each one's place (scene) and strength,
    // its aim and reach (0 without end), the cosines of its edge (three.js `coneCos`, `penumbraCos`) and its decay, its
    // colour; x of `pools` how many are summed (0 while none is lit), y 1 where the classic ground is lit (the weathers
    // that light the lamps: weather-scene.js `set`), z their light on a model as a share of the ground's (light.wgsl
    // `pools_light_of`, lamps.wgsl `lamp_knee`; light_rig.rs `model_glow`).
    pool_at: array<vec4<f32>, 32>,
    pool_way: array<vec4<f32>, 32>,
    pool_cone: array<vec4<f32>, 32>,
    pool_beacon_up: array<vec4<f32>, 32>,
    // rgb: lamp colour; w: 1 if its own cockpit is shielded.
    pool_colour: array<vec4<f32>, 32>,
    pools: vec4<f32>,
    // The start gantry with "Truck lamps" (world.wgsl `START_LAMPS`, start-lamps.js): the red and the green bar's face
    // (`uLampBar`: from x, to x, its middle's height, how many lamps, in the model's frame) and lit colour (`uLampLit`).
    gantry_face: array<vec4<f32>, 2>,
    gantry_lit: array<vec4<f32>, 2>,
    // Each bar's own box in its model's frame (start-lamps.js: a `uLampBar` a bar; start_lamps.rs `GANTRY_BARS`):
    // min.xyz and its lamps, max.xyz and its colour (1 red, 2 green); how many in `gantry_bar_count.x`.
    gantry_bars: array<vec4<f32>, 16>,
    gantry_bar_count: vec4<f32>,
    // OMC: a backdrop's weather tint in rgb and its share of its own colour in w (light_rig.rs `backdrop_look`,
    // track-scene.js `BACKDROP_WEATHER`).
    backdrop: vec4<f32>,
    // The track's own light tint (its .TXV's `lightTint`; weather-scene.js `applyLight`), rgb, 1 without one: the white
    // sun and ambient light without Natural light and the classic look's unlit ground take it here (the Natural light
    // colours above come tinted, renderer.rs `light_rig::tint_light`).
    tint: vec4<f32>,
    // Hardware ray tracing (rt.wgsl, renderer.rs `ViewUniform::rt`): x 1 where the temporal anti-aliasing gathers the
    // frames, so a ray may go a little aside each frame (0: each to its middle), y the frame (the rays' noise), z and w
    // the picture's width and height, pixels.
    rt: vec4<f32>,
    // The truck each light on the ground belongs to (renderer.rs `pool_owners`): its centre (scene) and reach, feet, 0
    // for none. Its rays leave it out (light.wgsl `pools_light` with RT_LAMP_SHADOWS): the game's own pool stands
    // inside its truck.
    pool_owner: array<vec4<f32>, 32>,
    // The lamps as lights with ray-traced lamp shadows (lamps.wgsl, glow.wgsl `lamp_air`): x 1 where a beam's light in
    // the air stops at the scene's depth (the race camera's view), y and z the projection's depth terms (the distance
    // ahead at a depth is y / (depth + z)), w how much of the lamps' light the air scatters a foot (renderer.rs
    // `LAMP_AIR`).
    lamps_air: vec4<f32>,
    // PBR material layers (pbr.wgsl, docs/PBR_MATERIALS.md): x weather wetness (0..1), y night factor (0..1) for
    // night-only emissives, z environment reflection strength, w surface relief strength scale.
    pbr: vec4<f32>,
    // Desktop cockpit part transforms (cab and four animated parts); zero enable in secondary/XR views.
    cab_relative: array<mat4x4<f32>, 5>,
    cab_clip: array<mat4x4<f32>, 5>,
    cab_enabled: vec4<f32>,
    // Each texture cycle's frame now, four a vector, by its number in the vertices' flags (0: no cycle, always 0).
    cycles: array<vec4<f32>, 8>,
    // The snow on props (world.wgsl `PROP_SNOW`): x how much of the snow is down, y its clock, seconds.
    snow: vec4<f32>,
    // Further parts (Phase 5's ground, water, weather, particles) add their fields after these, and the same at the end
    // of renderer.rs `ViewUniform`.
};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(2) var shadow_maps: texture_depth_2d_array;
@group(0) @binding(3) var shadow_sampler: sampler_comparison;

// three.js's linear Fog, by the view depth.
fn fog_mix(color: vec3<f32>, depth: f32) -> vec3<f32> {
    let f = clamp((depth - view.fog.x) / max(view.fog.y - view.fog.x, 1e-3), 0.0, 1.0) * view.fog.z;
    return mix(color, view.fog_color.rgb, f);
}

fn view_depth(world: vec3<f32>) -> f32 {
    return dot(world - view.eye.xyz, view.forward.xyz);
}

// The lit materials' light and the curve are light.wgsl's (omc::light).

// One compared read of cascade `i` at `uv`: the share of the four texels about it that the point at depth `z` is not
// behind (bilinear, as the graphics card weighs a compared read).
fn shadow_read(uv: vec2<f32>, i: u32, z: f32) -> f32 {
    return textureSampleCompareLevel(shadow_maps, shadow_sampler, uv, i, z);
}

// How much of the sun reaches `world` (normal `n`, view depth `depth`): 1 in the open.
fn sun_shadow(world: vec3<f32>, n: vec3<f32>, depth: f32) -> f32 {
    return sun_shadow_of(world, n, depth, false);
}

// The pixel `world` is drawn at, for the rays' noise.
fn view_pixel(world: vec3<f32>) -> vec2<f32> {
    let c = view.view_proj * vec4<f32>(world, 1.0);
    let ndc = c.xy / max(abs(c.w), 1e-6);
    return floor(vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * view.rt.zw);
}

#ifdef SUN_SEEN
// The sun's rays of this picture, a bit a pixel, set where something stands in the way (sun_pass.wgsl).
@group(0) @binding(29) var<storage, read> sun_bits: array<u32>;
#endif

// `sun_shadow_of` for what is drawn at `px` of the picture. With SUN_SEEN (the solid world with the ray-traced sun) the
// ray was traced before the world was drawn, once for what is seen there (sun_pass.wgsl), and its answer is read here,
// so nothing hidden behind it asks for one.
fn sun_shadow_at(px: vec2<f32>, world: vec3<f32>, n: vec3<f32>, depth: f32, card: bool) -> f32 {
#ifdef SUN_SEEN
    if view.shadow.x <= 0.0 || depth < 0.0 {
        return 1.0;
    }
    let p = vec2<u32>(px);
    let word = sun_bits[(p.y >> 2u) * ((u32(view.rt.z) + 7u) >> 3u) + (p.x >> 3u)];
    return select(1.0, 1.0 - view.shadow.x, ((word >> (((p.y & 3u) << 3u) + (p.x & 7u))) & 1u) != 0u);
#else
    return sun_shadow_of(world, n, depth, card);
#endif
}

// Off a face on the sun's side, whichever way its normal was made.
fn sun_side(n: vec3<f32>) -> vec3<f32> {
    return select(-n, n, dot(n, view.sun.xyz) >= 0.0);
}

#ifdef SUN_PRE
// Where the sun's rays start (sun_pass.wgsl), drawn before the world: how far the surface is (view depth `depth`), and
// which way off it (`sun_side`), ten bits a number, with 1 above them where its shadow is read, 2 for a camera-facing
// card. The distance is written as it is: the depth picture's own, a perspective's, is feet off by the far side of a
// town, more than the rays are lifted. The side is told here too: ten bits hold no zero, and a wall along the sun's rays
// would start them on either side of itself.
fn sun_from(n: vec3<f32>, depth: f32, card: bool) -> vec2<u32> {
    let way = vec3<u32>(round((sun_side(n) * 0.5 + 0.5) * 1023.0));
    return vec2<u32>(bitcast<u32>(depth), way.x | (way.y << 10u) | (way.z << 20u) | (select(1u, 2u, card) << 30u));
}
#endif

#ifdef RT_SHADOWS
// Pair opposite points on the solar disc so a straight edge through the centre
// sees one lit and one blocked ray per pair. Reverse the five radial bits for
// coverage over short histories. The odd angular step visits all 32 bins.
// The two rotations use different pixel axes to avoid locking angle to radius.
fn sun_disc_sample(pixel: vec2<f32>, frame: u32) -> vec2<f32> {
    let phase = frame & 63u;
    let pair_index = phase >> 1u;
    let radius_sq = f32(reverseBits(pair_index) >> 27u) / 32.0;
    let angle = f32((pair_index * 5u) & 31u) / 32.0 + f32(phase & 1u) * 0.5;
    let rotation = vec2<f32>(rt_noise(pixel, 0.0), rt_noise(pixel.yx, 17.0));
    return fract(rotation + vec2<f32>(radius_sq, angle));
}

// The ray-traced sun (docs/RAY_TRACING.md): a ray from just off the surface to the sun, through the cut-outs'
// see-through texels, the sun's disc spread over the frames where the temporal anti-aliasing gathers them. A
// camera-facing card (`card`) is not shadowed by the cards, which stand turned to the sun in the scene the rays see.
fn sun_shadow_of(world: vec3<f32>, n: vec3<f32>, depth: f32, card: bool) -> f32 {
    let strength = view.shadow.x;
    if strength <= 0.0 || depth < 0.0 {
        return 1.0;
    }
    return select(1.0, 1.0 - strength, sun_blocked(view_pixel(world), world, sun_side(n), depth, card));
}

// Whether something stands between `world`, drawn at pixel `px`, and the sun. `lift`: which way off the surface.
fn sun_blocked(px: vec2<f32>, world: vec3<f32>, lift: vec3<f32>, depth: f32, card: bool) -> bool {
    let origin = world + lift * (RT_SHADOW_LIFT + depth * RT_SHADOW_LIFT_FAR);
    var dir = view.sun.xyz;
    if view.rt.x > 0.0 {
        dir = rt_cone(dir, RT_SUN_SPREAD, sun_disc_sample(px, u32(view.rt.y)));
    }
    var mask = select(RT_MASK_ALL, RT_MASK_ALL & ~RT_MASK_CARDS, card);
    // Grass casts near the eye alone (rt.rs): its shadows thin out before the scene the rays see has no more of it.
    let away = (distance(world, view.eye.xyz) - RT_GRASS_NEAR) / (RT_GRASS_FAR - RT_GRASS_NEAR);
    if away > 0.0 && away > rt_noise(px, view.rt.x * view.rt.y) {
        mask &= ~RT_MASK_GRASS;
    }
    return rt_blocked(origin, dir, RT_SUN_REACH, mask);
}

// How far off its surface a shadow ray starts, feet, and more by the view depth.
const RT_SHADOW_LIFT: f32 = 0.04;
const RT_SHADOW_LIFT_FAR: f32 = 0.0006;
// How far a ray to the sun looks, feet, and the sun's disc's half width, radians, a little over its own 0.27 degrees
// for the soft edge three.js's soft shadow has.
const RT_SUN_REACH: f32 = 20000.0;
const RT_SUN_SPREAD: f32 = 0.008;
// Where grass's shadows start to thin out and where the last goes (vegetation.rs `GRASS_SHADOW_FT`), feet from the eye.
const RT_GRASS_NEAR: f32 = 300.0;
const RT_GRASS_FAR: f32 = 500.0;
#endif

// The cascade is the one whose band of view depth the point lies in (sun-shadows.js COMPARED_PARS); past the last,
// none. Cascade 0 is read as three.js's soft shadow in four compared reads (game/shadow-cache.js `softShadowReads`),
// the others in one. Readable from a vertex shader too (the dust's light): 1 where no cascades are drawn, as with the
// ray-traced sun alone.
fn cascade_shadow(world: vec3<f32>, n: vec3<f32>, depth: f32) -> f32 {
    let strength = view.shadow.x;
    if strength <= 0.0 || depth < 0.0 || depth >= view.shadow_ends.w {
        return 1.0;
    }
    var i = 3u;
    if depth < view.shadow_ends.x {
        i = 0u;
    } else if depth < view.shadow_ends.y {
        i = 1u;
    } else if depth < view.shadow_ends.z {
        i = 2u;
    }
    let c = view.shadow_matrices[i] * vec4<f32>(world + n * view.shadow_normal_bias[i], 1.0);
    let ndc = c.xyz / c.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let z = ndc.z + view.shadow_depth_bias[i];
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || z > 1.0 {
        return 1.0;
    }
    var s: f32;
    if i == 0u {
        // Along each axis the texels left of the point's lower neighbour weigh 1 - f, 1, 1 and f: two pairs, each one read.
        let size = view.shadow.y;
        let t = uv * size + 0.5;
        let f = fract(t);
        let m = t - f;
        let first = 2.0 - f;
        let second = 1.0 + f;
        let a = (m - 1.5 + 1.0 / first) / size;
        let b = (m + 0.5 + f / second) / size;
        s = (first.x * first.y * shadow_read(a, i, z) + second.x * first.y * shadow_read(vec2<f32>(b.x, a.y), i, z)
            + first.x * second.y * shadow_read(vec2<f32>(a.x, b.y), i, z) + second.x * second.y * shadow_read(b, i, z)) / 9.0;
    } else {
        s = shadow_read(uv, i, z);
    }
    return mix(1.0, s, strength);
}

// How much of the sun reaches a point of the 3D cockpit past the cab itself (its own map, nine reads round the point),
// `n` its face's normal: 1 without the map.
fn cab_sun(world: vec3<f32>, n: vec3<f32>) -> f32 {
    if view.cab_shadow.x == 0.0 {
        return 1.0;
    }
    // Off the face on the driver's side of it, whichever way its normal points.
    let off = select(n, -n, dot(n, view.eye.xyz - world) < 0.0);
    let c = view.cab_shadow_matrix * vec4<f32>(world + off * view.cab_shadow.y, 1.0);
    let uv = vec2<f32>(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || c.z > 1.0 {
        return 1.0;
    }
    let step = 1.5 / f32(textureDimensions(shadow_maps).x);
    var s = 0.0;
    for (var i = -1; i <= 1; i++) {
        for (var j = -1; j <= 1; j++) {
            s += shadow_read(uv + vec2<f32>(f32(i), f32(j)) * step, u32(view.cab_shadow.w), c.z + view.cab_shadow.z);
        }
    }
    return mix(1.0, s / 9.0, view.shadow.x);
}

#ifndef RT_SHADOWS
// The sun's shadow by the cascades. `card` is the ray-traced shadow's alone.
fn sun_shadow_of(world: vec3<f32>, n: vec3<f32>, depth: f32, card: bool) -> f32 {
    return cascade_shadow(world, n, depth);
}
#endif

// How much of the sun reaches a point in the air (a puff of dust), read a puff's corner at a time in the vertex stage:
// a ray to the sun's middle with the ray-traced sun, which draws no cascades, else the cascades.
fn air_shadow(at: vec3<f32>, depth: f32) -> f32 {
#ifdef RT_SHADOWS
    let strength = view.shadow.x;
    if strength <= 0.0 || depth < 0.0 {
        return 1.0;
    }
    return select(1.0, 1.0 - strength, rt_blocked(at, view.sun.xyz, RT_SUN_REACH, RT_MASK_ALL));
#else
    return cascade_shadow(at, view.sun.xyz, depth);
#endif
}

// How many times the painted sky's art goes round the horizon: four, or once for a track's own picture of the whole
// horizon, which is wider than high (omc-rules `ambience::sky_turns`).
fn sky_turns(size: vec2<u32>) -> f32 {
    return select(4.0, 1.0, size.x > size.y);
}

// Where along `way` the realistic sky's round picture is (real_sky.rs `round_view`), read `blur` levels down: in the
// painted sky's place for what mirrors it. One turn round the horizon; its 128 rows from straight up at the top to the
// horizon at the bottom, kept to the middles of that level's first and last rows so the top never reads the bottom.
fn sky_round_uv(way: vec3<f32>, blur: f32) -> vec2<f32> {
    let around = atan2(way.x, -way.z) / 6.2831853;
    let elevation = asin(clamp(way.y, 0.0, 1.0));
    let half_row = 0.5 * exp2(max(blur, 0.0)) / 128.0;
    return vec2<f32>(around, clamp(1.0 - elevation / 1.5707963, half_row, 1.0 - half_row));
}
