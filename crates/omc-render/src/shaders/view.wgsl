// The frame's view, fog and start lamps, shared by every world shader (omc::view).
#define_import_path omc::view

#ifdef RT_SHADOWS
enable wgpu_ray_query;
#endif

struct View {
    view_proj: mat4x4<f32>,
    // The eye, scene feet; w unused.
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
    // x: the ambient light's strength; y: the texture cycles' frame (15 a second); z: the instances in a world copy; w: the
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
    // that light the lamps: weather-scene.js `set`).
    pool_at: array<vec4<f32>, 16>,
    pool_way: array<vec4<f32>, 16>,
    pool_cone: array<vec4<f32>, 16>,
    pool_colour: array<vec4<f32>, 16>,
    pools: vec4<f32>,
    // The start gantry with "Truck lamps" (world.wgsl `START_LAMPS`, start-lamps.js): the red and the green bar's face
    // (`uLampBar`: from x, to x, its middle's height, how many lamps, in the model's frame) and lit colour (`uLampLit`).
    gantry_face: array<vec4<f32>, 2>,
    gantry_lit: array<vec4<f32>, 2>,
    // Each bar's own box in its model's frame (start-lamps.js: a `uLampBar` a bar; start_lamps.rs `GANTRY_BARS`):
    // min.xyz and its lamps, max.xyz and its colour (1 red, 2 green); how many in `gantry_bar_count.x`.
    gantry_bars: array<vec4<f32>, 16>,
    gantry_bar_count: vec4<f32>,
    // OMC: a backdrop's shade where the sun does not light it, by the weather (light_rig.rs `backdrop_shade`): rgb.
    backdrop: vec4<f32>,
    // Further parts (Phase 5's ground, water, weather, particles) add their fields after these, and the same at the end
    // of renderer.rs `ViewUniform`.
};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(2) var shadow_maps: texture_depth_2d_array;
@group(0) @binding(3) var shadow_sampler: sampler_comparison;
#ifdef RT_SHADOWS
// OMC only: what casts the sun's shadow by ray queries (rt_shadows.rs): the solid placed models, the ground with Natural
// light, the trucks and what the simulation moved.
@group(0) @binding(4) var rt_scene: acceleration_structure;
#endif
#ifdef RT_HIT
// OMC only: what a ray reads of the surface it hits, for the bounced light and the reflections (rt_shadows.rs
// `HitTables`): the track's vertices (renderer.rs `Vertex`, 12 words) and indices, each traced run's first index, base
// vertex, first layer in the atlas and whether it has no texture (w 1), found by the instance's custom data (its mesh's
// first run) and the hit's geometry; the atlas holds every texture of the track at 256, 128 or 64 a side.
@group(0) @binding(5) var<storage, read> rt_vertices: array<u32>;
@group(0) @binding(6) var<storage, read> rt_indices: array<u32>;
@group(0) @binding(7) var<storage, read> rt_runs: array<vec4<u32>>;
@group(0) @binding(16) var rt_atlas: texture_2d_array<f32>;
@group(0) @binding(17) var rt_atlas_sampler: sampler;
#endif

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

// The cascades' share of the sun at `world` (normal `n`, view depth `depth`), before the strength: 1 in the open
// (sun-shadows.js COMPARED_PARS). The cascade is the one whose band of view depth the point lies in; past the last, none.
// Cascade 0 is read as three.js's soft shadow in four compared reads (game/shadow-cache.js `softShadowReads`), the
// others in one.
fn cascade_shadow(world: vec3<f32>, n: vec3<f32>, depth: f32) -> f32 {
    if depth >= view.shadow_ends.w {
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
    return s;
}

#ifdef RT_SHADOWS
// How far a shadow ray reaches toward the sun, feet: the cascades' reach without Natural light (shadows.rs MAX_FAR_FT).
const RT_REACH_FT: f32 = 10240.0;
// The sun's disc the shadow rays spread over, radians: a little wider than the real sun's (0.0047) so the edges soften
// with the distance from what casts them, sharp at a wheel's foot, soft at the end of a long shadow.
const RT_SUN_RADIUS: f32 = 0.012;
// Rays a point sends toward the sun's disc; past `RT_SOFT_FAR_FT` from the eye an edge is under a pixel and one does.
const RT_SHADOW_RAYS: u32 = 4u;
const RT_SOFT_FAR_FT: f32 = 400.0;
// The golden angle: each ray turned by it from the last spreads them evenly round a disc (Vogel's spiral).
const RT_GOLDEN: f32 = 2.39996323;

// A number from 0 to 1 for a point (Hoskins' hash), which turns each pixel's rays: the edges' few rays read as fine
// grain, not as bands.
fn rt_hash(p: vec3<f32>) -> f32 {
    var q = fract(p * 64.0 * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Two ways square to `d` and `d` itself, as a matrix's columns.
fn rt_basis(d: vec3<f32>) -> mat3x3<f32> {
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(d.y) > 0.9);
    let t = normalize(cross(up, d));
    return mat3x3<f32>(t, cross(d, t), d);
}

// The distance along `dir` from `origin` to the first solid thing within `reach`, or -1 where there is none. `first`
// takes any hit and ends the search (a shadow), else the nearest (the occlusion weighs it).
fn rt_trace(origin: vec3<f32>, dir: vec3<f32>, near: f32, reach: f32, first: bool) -> f32 {
    // Ray flags: 0x1 force opaque, 0x4 accept the first hit and end the search; the mask 0x1 what is solid (the sun's
    // shadow of the cut-outs is the cascades').
    var rq: ray_query;
    rayQueryInitialize(&rq, rt_scene, RayDesc(select(0x1u, 0x5u, first), 0x1u, near, reach, origin, dir));
    rayQueryProceed(&rq);
    let hit = rayQueryGetCommittedIntersection(&rq);
    return select(-1.0, hit.t, hit.kind != 0u);
}

#ifdef RT_HIT
// The atlas's texel under a hit: the triangle's uv blended by `bary` and its run's layer (`run` from `rt_runs`, `first`
// its first index).
fn rt_texel(run: vec4<u32>, first: u32, bary: vec2<f32>) -> vec4<f32> {
    let w = vec3<f32>(1.0 - bary.x - bary.y, bary.x, bary.y);
    var uv = vec2<f32>(0.0);
    var flags = 0u;
    for (var k = 0u; k < 3u; k++) {
        let v = (rt_indices[first + k] + run.y) * RT_VERTEX_WORDS;
        uv += w[k] * vec2<f32>(bitcast<f32>(rt_vertices[v + 3u]), bitcast<f32>(rt_vertices[v + 4u]));
        if k == 0u {
            flags = rt_vertices[v + 6u];
        }
    }
    let layer = run.z + select(flags & 0xffffu, 0u, run.w != 0u);
    return textureSampleLevel(rt_atlas, rt_atlas_sampler, uv, layer, 0.0);
}

// Whether a candidate hit on a cut-out (rt_shadows.rs `MASK_CUT`) is on a texel that is not see-through.
fn rt_cut_solid(c: RayIntersection) -> bool {
    let run = rt_runs[c.instance_custom_data + c.geometry_index];
    if run.w != 0u {
        return true;
    }
    return rt_texel(run, run.x + c.primitive_index * 3u, c.barycentrics).a >= 0.5;
}

// The nearest thing along `dir` from `origin` between `near` and `reach` that a ray reading hits sees: what is solid and
// the cut-outs where their texture is not see-through (`first`: any such, ending the search).
fn rt_query(origin: vec3<f32>, dir: vec3<f32>, near: f32, reach: f32, first: bool) -> RayIntersection {
    var rq: ray_query;
    rayQueryInitialize(&rq, rt_scene, RayDesc(select(0x0u, 0x4u, first), 0x3u, near, reach, origin, dir));
    loop {
        if !rayQueryProceed(&rq) {
            break;
        }
        if rt_cut_solid(rayQueryGetCandidateIntersection(&rq)) {
            rayQueryConfirmIntersection(&rq);
        }
    }
    return rayQueryGetCommittedIntersection(&rq);
}
#endif

// The share of the sun's disc seen from `world`: 0 where something solid stands in front of it all, 1 in the open, in
// between along the edges. The rays leave from a little off the surface along `n`, further with the distance from the
// eye as the depth's precision falls, so a face never shades itself.
fn rt_shadow(world: vec3<f32>, n: vec3<f32>, depth: f32) -> f32 {
    let to_sun = normalize(view.sun.xyz);
    let lift = 0.15 + depth * 0.0004;
    let origin = world + n * lift;
    if depth > RT_SOFT_FAR_FT {
        return select(1.0, 0.0, rt_trace(origin, to_sun, lift * 0.5, RT_REACH_FT, true) >= 0.0);
    }
    let basis = rt_basis(to_sun);
    let turn = rt_hash(world) * 6.2831853;
    var open = 0.0;
    for (var k = 0u; k < RT_SHADOW_RAYS; k++) {
        let r = sqrt((f32(k) + 0.5) / f32(RT_SHADOW_RAYS)) * RT_SUN_RADIUS;
        let a = f32(k) * RT_GOLDEN + turn;
        let dir = normalize(basis * vec3<f32>(cos(a) * r, sin(a) * r, 1.0));
        open += select(1.0, 0.0, rt_trace(origin, dir, lift * 0.5, RT_REACH_FT, true) >= 0.0);
    }
    return open / f32(RT_SHADOW_RAYS);
}
#endif

#ifdef RT_AO
// OMC's ray-traced ambient occlusion (`RT_AO`, with the ray-traced shadows): how much of the sky a point sees past what
// stands close round it, from rays spread over its side of the surface as the sky's light falls (by the cosine). The
// cut-outs hide it too: under a tree, beside a fence.
const RT_AO_RAYS: u32 = 6u;
// How far a ray looks, feet: past a monster truck's body over the ground, so a truck darkens the ground under it and
// its own wheel wells, and a hill's far side does not darken a valley.
const RT_AO_REACH_FT: f32 = 14.0;
// The darkest a point gets (1 black where every ray hits at once, close).
const RT_AO_STRENGTH: f32 = 1.0;
// Past this distance from the eye none, faded out over its last fifth: what it shows is under a pixel by then.
const RT_AO_FAR_FT: f32 = 500.0;

fn rt_ao(world: vec3<f32>, n: vec3<f32>, depth: f32) -> f32 {
    if depth < 0.0 || depth >= RT_AO_FAR_FT {
        return 1.0;
    }
    let lift = 0.05 + depth * 0.0004;
    let origin = world + n * lift;
    let basis = rt_basis(n);
    let turn = rt_hash(world + vec3<f32>(17.0, 5.0, 3.0)) * 6.2831853;
    var hidden = 0.0;
    for (var k = 0u; k < RT_AO_RAYS; k++) {
        let u = (f32(k) + 0.5) / f32(RT_AO_RAYS);
        let r = sqrt(u);
        let a = f32(k) * RT_GOLDEN + turn;
        let hit = rt_query(origin, basis * vec3<f32>(cos(a) * r, sin(a) * r, sqrt(1.0 - u)), lift * 0.5, RT_AO_REACH_FT, false);
        let t = select(-1.0, hit.t, hit.kind != 0u);
        // What is nearer hides more of the sky, falling off only toward the reach.
        let f = t / RT_AO_REACH_FT;
        hidden += select(0.0, 1.0 - f * f, t >= 0.0);
    }
    let fade = 1.0 - smoothstep(RT_AO_FAR_FT * 0.8, RT_AO_FAR_FT, depth);
    return 1.0 - RT_AO_STRENGTH * fade * hidden / f32(RT_AO_RAYS);
}
#endif

#ifdef RT_HIT
// The words of a vertex (renderer.rs `Vertex`): position 0-2, uv 3-4, colour 5, flags 6, normal 7-9, CP3's 10-11.
const RT_VERTEX_WORDS: u32 = 12u;

// The surface a ray hit: how far along it (-1 for none), where, its normal turned to the ray, its colour.
struct RtSurface {
    t: f32,
    at: vec3<f32>,
    n: vec3<f32>,
    albedo: vec3<f32>,
};

// The nearest surface along `dir` from `origin`, between `near` and `reach` (`rt_query`: the cut-outs' solid texels
// too): its triangle's vertices read from the track's buffers, blended by the hit's barycentrics, its colour the
// texture's (the atlas) times the vertex colour, as world.wgsl colours a face.
fn rt_surface(origin: vec3<f32>, dir: vec3<f32>, near: f32, reach: f32) -> RtSurface {
    let hit = rt_query(origin, dir, near, reach, false);
    var s: RtSurface;
    s.t = -1.0;
    if hit.kind == 0u {
        return s;
    }
    let run = rt_runs[hit.instance_custom_data + hit.geometry_index];
    let first = run.x + hit.primitive_index * 3u;
    var w = vec3<f32>(1.0 - hit.barycentrics.x - hit.barycentrics.y, hit.barycentrics.x, hit.barycentrics.y);
    var uv = vec2<f32>(0.0);
    var color = vec4<f32>(0.0);
    var n = vec3<f32>(0.0);
    var flags = 0u;
    for (var k = 0u; k < 3u; k++) {
        let v = (rt_indices[first + k] + run.y) * RT_VERTEX_WORDS;
        uv += w[k] * vec2<f32>(bitcast<f32>(rt_vertices[v + 3u]), bitcast<f32>(rt_vertices[v + 4u]));
        color += w[k] * unpack4x8unorm(rt_vertices[v + 5u]);
        n += w[k] * vec3<f32>(bitcast<f32>(rt_vertices[v + 7u]), bitcast<f32>(rt_vertices[v + 8u]), bitcast<f32>(rt_vertices[v + 9u]));
        if k == 0u {
            flags = rt_vertices[v + 6u];
        }
    }
    let layer = run.z + select(flags & 0xffffu, 0u, run.w != 0u);
    let tex = textureSampleLevel(rt_atlas, rt_atlas_sampler, uv, layer, 0.0).rgb;
    var wn = -dir;
    if dot(n, n) > 1e-8 {
        wn = normalize((hit.object_to_world * vec4<f32>(n, 0.0)).xyz);
    }
    if dot(wn, dir) > 0.0 {
        wn = -wn;
    }
    s.t = hit.t;
    s.at = origin + dir * hit.t;
    s.n = wn;
    s.albedo = tex * color.rgb;
    return s;
}

// The light a hit surface sends back along the ray: Lambert's under the sun (a shadow ray toward it, no soft edge) and
// the light with no direction, as light.wgsl `lambert` has them (not imported: light.wgsl imports this module).
fn rt_hit_light(s: RtSurface) -> vec3<f32> {
    let nl = max(dot(s.n, view.sun.xyz), 0.0);
    var open = 0.0;
    if nl > 0.0 {
        open = select(1.0, 0.0, rt_trace(s.at + s.n * 0.1, normalize(view.sun.xyz), 0.05, RT_REACH_FT, true) >= 0.0);
    }
#ifdef NATURAL_LIGHT
    let ambient = mix(view.ground_light.rgb, view.sky_light.rgb, 0.5 * s.n.y + 0.5);
    let sun = view.sun_light.rgb;
#else
    let ambient = vec3<f32>(view.light.x);
    let sun = vec3<f32>(view.sun.w);
#endif
    return s.albedo * (ambient + sun * (nl * open)) / 3.14159265;
}
#endif

#ifdef RT_GI
// OMC's one bounce of light (`RT_GI`, with the ray-traced shadows): rays spread over a point's side of the surface by
// the cosine; each that hits something near brings back the light that surface sends (`rt_hit_light`), so the sunlit
// ground tints a truck's flank and a lit wall the ground before it. The light with no direction is left as it is (the
// occlusion darkens it); this adds to it, `RT_GI_STRENGTH` times what a plain bounce gives, so it reads in the picture.
const RT_GI_RAYS: u32 = 2u;
const RT_GI_STRENGTH: f32 = 2.0;
// How far a ray looks, feet, and the view depth past which no point sends any (faded out over the last fifth).
const RT_GI_REACH_FT: f32 = 60.0;
const RT_GI_FAR_FT: f32 = 400.0;

fn rt_bounce(world: vec3<f32>, n: vec3<f32>, depth: f32) -> vec3<f32> {
    if depth < 0.0 || depth >= RT_GI_FAR_FT {
        return vec3<f32>(0.0);
    }
    let lift = 0.15 + depth * 0.0004;
    let origin = world + n * lift;
    let basis = rt_basis(n);
    let turn = rt_hash(world + vec3<f32>(3.0, 11.0, 7.0)) * 6.2831853;
    let shift = rt_hash(world + vec3<f32>(29.0, 2.0, 13.0));
    var sum = vec3<f32>(0.0);
    for (var k = 0u; k < RT_GI_RAYS; k++) {
        let u = (f32(k) + shift) / f32(RT_GI_RAYS);
        let r = sqrt(u);
        let a = f32(k) * RT_GOLDEN + turn;
        let s = rt_surface(origin, basis * vec3<f32>(cos(a) * r, sin(a) * r, sqrt(1.0 - u)), lift * 0.5, RT_GI_REACH_FT);
        if s.t >= 0.0 {
            sum += rt_hit_light(s) * (1.0 - smoothstep(RT_GI_REACH_FT * 0.6, RT_GI_REACH_FT, s.t));
        }
    }
    let fade = 1.0 - smoothstep(RT_GI_FAR_FT * 0.8, RT_GI_FAR_FT, depth);
    return sum * (RT_GI_STRENGTH * fade / f32(RT_GI_RAYS));
}
#endif

// The light bounced once onto `world` (normal `n`) from what is near, to be multiplied by the surface's colour and added
// to its light: OMC's ray-traced global illumination where it is on, else none.
fn bounced_light(world: vec3<f32>, n: vec3<f32>, depth: f32) -> vec3<f32> {
#ifdef RT_GI
    return rt_bounce(world, n, depth);
#else
    return vec3<f32>(0.0);
#endif
}

#ifdef RT_REFLECT
// OMC's traced reflections (`RT_REFLECT`, with the ray-traced shadows): what a shiny surface mirrors along `dir` is the
// nearest solid thing within `RT_REFLECT_REACH_FT`, lit and fogged by its distance, else what the material mirrored
// before (the sky). Faded into that toward the reach and past `RT_REFLECT_FAR_FT` from the eye.
const RT_REFLECT_REACH_FT: f32 = 300.0;
const RT_REFLECT_FAR_FT: f32 = 600.0;

fn rt_reflect(world: vec3<f32>, n: vec3<f32>, dir: vec3<f32>, open: vec3<f32>, depth: f32) -> vec3<f32> {
    if depth < 0.0 || depth >= RT_REFLECT_FAR_FT || dot(dir, n) <= 0.0 {
        return open;
    }
    let lift = 0.15 + depth * 0.0004;
    let s = rt_surface(world + n * lift, normalize(dir), lift * 0.5, RT_REFLECT_REACH_FT);
    if s.t < 0.0 {
        return open;
    }
    let fade = max(smoothstep(RT_REFLECT_REACH_FT * 0.7, RT_REFLECT_REACH_FT, s.t), smoothstep(RT_REFLECT_FAR_FT * 0.8, RT_REFLECT_FAR_FT, depth));
    return mix(fog_mix(rt_hit_light(s), s.t), open, fade);
}
#endif

// What a shiny surface at `world` (normal `n`) mirrors along `dir`, where `open` is what it mirrors with nothing in the
// way (its sky): OMC's traced reflections where they are on, else `open`.
fn reflected_light(world: vec3<f32>, n: vec3<f32>, dir: vec3<f32>, open: vec3<f32>, depth: f32) -> vec3<f32> {
#ifdef RT_REFLECT
    return rt_reflect(world, n, dir, open, depth);
#else
    return open;
#endif
}

// The share of the light with no direction (the ambient, or Natural light's sky and ground) that reaches `world`:
// OMC's ray-traced ambient occlusion where it is on, else 1.
fn ambient_occlusion(world: vec3<f32>, n: vec3<f32>, depth: f32) -> f32 {
#ifdef RT_AO
    return rt_ao(world, n, depth);
#else
    return 1.0;
#endif
}

// How much of the sun reaches `world` (normal `n`, view depth `depth`): 1 in the open. OMC's ray-traced shadows
// (`RT_SHADOWS`) multiply in a ray toward the sun for what is solid; the cascades still hold the cut-outs.
fn sun_shadow(world: vec3<f32>, n: vec3<f32>, depth: f32) -> f32 {
    let strength = view.shadow.x;
    if strength <= 0.0 || depth < 0.0 {
        return 1.0;
    }
    var s = cascade_shadow(world, n, depth);
#ifdef RT_SHADOWS
    if s > 0.0 {
        s = s * rt_shadow(world, n, depth);
    }
#endif
    return mix(1.0, s, strength);
}
