// Hardware ray tracing (an OpenMetalCrush desktop addition: OpenMTM2 draws through WebGPU, which has no ray queries;
// docs/RAY_TRACING.md). The race's scenery is in two top-level structures (rt.rs): what stands still (the ground, the
// placed models and the plants, in each copy of the world in reach) and what moves (the trucks, their wheels, the
// helicopters, what came loose and the keyframed models), the second rebuilt each frame. A cut-out's see-through texels
// let rays through: its triangle's texel is read from the track's own vertices and indices as world.wgsl reads it, and
// from the art as the rays keep it (rt_texels.wgsl). Bound in the view's group (group 0, bindings 20 to 25), or with
// RT_IN_POST in group 1 of the ray-traced ambient occlusion's pass. Nothing here reads the view, so the post pass can
// import it too.
enable wgpu_ray_query;
#define_import_path omc::rt

// One geometry of a bottom-level structure (rt.rs `GeomRecord`): a draw's run of the track's indices, its base vertex,
// its texture array's first layer among the rays' texels (0 the white one) and its flags.
struct RtGeom {
    first_index: u32,
    base_vertex: i32,
    texels: u32,
    flags: u32,
};

// The words before the rays' texels (rt_texels.wgsl `HEAD`): the first holds a layer's side, in texels.
const RT_TEXELS_HEAD: u32 = 4u;
// A geometry's flags (rt.rs): some of its texels are cut out; it is the ground.
const RT_GEOM_CUTOUT: u32 = 1u;
const RT_GEOM_GROUND: u32 = 4u;
// The instances' masks (rt.rs `MASK_*`): the world, the camera-facing cards (turned to the sun), the trucks.
const RT_MASK_WORLD: u32 = 1u;
const RT_MASK_CARDS: u32 = 2u;
const RT_MASK_TRUCKS: u32 = 4u;
const RT_MASK_ALL: u32 = 255u;
// The words of a vertex (renderer.rs `Vertex`, 48 bytes): position 0 to 2, uv 3 and 4, colour 5, flags 6, normal 7 to 9.
const RT_VERTEX_WORDS: u32 = 12u;
// Where a ray starts counting, feet: past the face it leaves.
const RT_T_MIN: f32 = 0.002;

#ifdef RT_IN_POST
@group(1) @binding(20) var rt_static: acceleration_structure;
@group(1) @binding(21) var rt_moving: acceleration_structure;
@group(1) @binding(22) var<storage, read> rt_geoms: array<RtGeom>;
@group(1) @binding(23) var<storage, read> rt_vertices: array<u32>;
@group(1) @binding(24) var<storage, read> rt_indices: array<u32>;
@group(1) @binding(25) var<storage, read> rt_texels: array<u32>;
#else
@group(0) @binding(20) var rt_static: acceleration_structure;
@group(0) @binding(21) var rt_moving: acceleration_structure;
@group(0) @binding(22) var<storage, read> rt_geoms: array<RtGeom>;
@group(0) @binding(23) var<storage, read> rt_vertices: array<u32>;
@group(0) @binding(24) var<storage, read> rt_indices: array<u32>;
@group(0) @binding(25) var<storage, read> rt_texels: array<u32>;
#endif

// A hit: where on which triangle of which geometry, how far, and the instance's frame.
struct RtHit {
    // 0: nothing hit before the ray's end.
    hit: u32,
    t: f32,
    geom: u32,
    primitive: u32,
    barycentrics: vec2<f32>,
    object_to_world: mat4x3<f32>,
};

// The vertex a corner `k` of triangle `primitive` of `g` is.
fn rt_corner(g: RtGeom, primitive: u32, k: u32) -> u32 {
    return u32(i32(rt_indices[g.first_index + primitive * 3u + k]) + g.base_vertex);
}

fn rt_word_f(v: u32, w: u32) -> f32 {
    return bitcast<f32>(rt_vertices[v * RT_VERTEX_WORDS + w]);
}

fn rt_position(v: u32) -> vec3<f32> {
    return vec3<f32>(rt_word_f(v, 0u), rt_word_f(v, 1u), rt_word_f(v, 2u));
}

fn rt_uv(v: u32) -> vec2<f32> {
    return vec2<f32>(rt_word_f(v, 3u), rt_word_f(v, 4u));
}

fn rt_colour(v: u32) -> vec4<f32> {
    return unpack4x8unorm(rt_vertices[v * RT_VERTEX_WORDS + 5u]);
}

fn rt_flags(v: u32) -> u32 {
    return rt_vertices[v * RT_VERTEX_WORDS + 6u];
}

fn rt_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

// A texel of `layer` at `uv`, repeating, its colour linear: filtered between the four nearest (`filtered`), or the
// nearest's alone.
fn rt_texel(layer: u32, uv: vec2<f32>, filtered: bool) -> vec4<f32> {
    let size = max(rt_texels[0], 1u);
    let n = i32(size);
    let base = RT_TEXELS_HEAD + layer * size * size;
    if !filtered {
        let q = min(vec2<u32>(fract(uv) * f32(size)), vec2<u32>(size - 1u));
        let c = unpack4x8unorm(rt_texels[base + q.y * size + q.x]);
        return vec4<f32>(rt_linear(c.rgb), c.a);
    }
    let p = fract(uv) * f32(size) - 0.5;
    let i = vec2<i32>(floor(p));
    let x0 = u32((i.x % n + n) % n);
    let y0 = u32((i.y % n + n) % n);
    let x1 = u32(((i.x + 1) % n + n) % n);
    let y1 = u32(((i.y + 1) % n + n) % n);
    let f = fract(p);
    let a = unpack4x8unorm(rt_texels[base + y0 * size + x0]);
    let b = unpack4x8unorm(rt_texels[base + y0 * size + x1]);
    let c = unpack4x8unorm(rt_texels[base + y1 * size + x0]);
    let d = unpack4x8unorm(rt_texels[base + y1 * size + x1]);
    let t = mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
    return vec4<f32>(rt_linear(t.rgb), t.a);
}

// What the surface of a hit is (world.wgsl's material): its texel times its colour, its flags (the first corner's: one
// part's), and its face's normal in the world.
struct RtSurface {
    colour: vec4<f32>,
    flags: u32,
    geom_flags: u32,
    normal: vec3<f32>,
};

fn rt_surface(h: RtHit) -> RtSurface {
    let g = rt_geoms[h.geom];
    let i0 = rt_corner(g, h.primitive, 0u);
    let i1 = rt_corner(g, h.primitive, 1u);
    let i2 = rt_corner(g, h.primitive, 2u);
    let w = vec3<f32>(1.0 - h.barycentrics.x - h.barycentrics.y, h.barycentrics.x, h.barycentrics.y);
    let uv = rt_uv(i0) * w.x + rt_uv(i1) * w.y + rt_uv(i2) * w.z;
    let colour = rt_colour(i0) * w.x + rt_colour(i1) * w.y + rt_colour(i2) * w.z;
    let flags = rt_flags(i0);
    var s: RtSurface;
    s.flags = flags;
    s.geom_flags = g.flags;
    s.colour = rt_texel(g.texels + (flags & 0xffu), uv, true) * colour;
    let p0 = rt_position(i0);
    let n = cross(rt_position(i1) - p0, rt_position(i2) - p0);
    let wn = h.object_to_world * vec4<f32>(n, 0.0);
    s.normal = normalize(wn + vec3<f32>(0.0, 1e-9, 0.0));
    return s;
}

// Whether a candidate's texel is cut away (world.wgsl's alpha test: half, or MRGL_MATERIAL's ALPHAREF in sixteenths),
// so the ray goes on through it. Only a cut-out part's triangles are tested.
fn rt_cut_away(geom: u32, primitive: u32, barycentrics: vec2<f32>) -> bool {
    let g = rt_geoms[geom];
    if (g.flags & RT_GEOM_CUTOUT) == 0u {
        return false;
    }
    let i0 = rt_corner(g, primitive, 0u);
    let flags = rt_flags(i0);
    if ((flags >> 18u) & 1u) == 0u {
        return false;
    }
    let i1 = rt_corner(g, primitive, 1u);
    let i2 = rt_corner(g, primitive, 2u);
    let w = vec3<f32>(1.0 - barycentrics.x - barycentrics.y, barycentrics.x, barycentrics.y);
    let uv = rt_uv(i0) * w.x + rt_uv(i1) * w.y + rt_uv(i2) * w.z;
    let alpha = rt_colour(i0).a * w.x + rt_colour(i1).a * w.y + rt_colour(i2).a * w.z;
    let cut_k = (flags >> 8u) & 15u;
    let cut = select(0.5, f32(cut_k) / 16.0, cut_k != 0u);
    let texel = rt_texel(g.texels + (flags & 0xffu), uv, false);
    return texel.a * alpha < cut;
}

// Whether anything solid of structure `moving` (0 what stands still, 1 what moves) lies on the ray from `origin` along
// unit `dir` before `t_max`, among the instances of `mask`.
fn rt_blocked_in(moving: u32, origin: vec3<f32>, dir: vec3<f32>, t_max: f32, mask: u32) -> bool {
    var rq: ray_query;
    let desc = RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, mask, RT_T_MIN, t_max, origin, dir);
    if moving == 0u {
        rayQueryInitialize(&rq, rt_static, desc);
    } else {
        rayQueryInitialize(&rq, rt_moving, desc);
    }
    while rayQueryProceed(&rq) {
        let c = rayQueryGetCandidateIntersection(&rq);
        if !rt_cut_away(c.instance_custom_data + c.geometry_index, c.primitive_index, c.barycentrics) {
            rayQueryConfirmIntersection(&rq);
        }
    }
    return rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE;
}

// Whether the ray is blocked by anything, still or moving.
fn rt_blocked(origin: vec3<f32>, dir: vec3<f32>, t_max: f32, mask: u32) -> bool {
    return rt_blocked_in(1u, origin, dir, t_max, mask) || rt_blocked_in(0u, origin, dir, t_max, mask);
}

// The nearest solid hit of structure `moving` on the ray.
fn rt_nearest_in(moving: u32, origin: vec3<f32>, dir: vec3<f32>, t_max: f32, mask: u32) -> RtHit {
    var rq: ray_query;
    let desc = RayDesc(RAY_FLAG_NONE, mask, RT_T_MIN, t_max, origin, dir);
    if moving == 0u {
        rayQueryInitialize(&rq, rt_static, desc);
    } else {
        rayQueryInitialize(&rq, rt_moving, desc);
    }
    while rayQueryProceed(&rq) {
        let c = rayQueryGetCandidateIntersection(&rq);
        if !rt_cut_away(c.instance_custom_data + c.geometry_index, c.primitive_index, c.barycentrics) {
            rayQueryConfirmIntersection(&rq);
        }
    }
    let c = rayQueryGetCommittedIntersection(&rq);
    var h: RtHit;
    h.hit = select(0u, 1u, c.kind != RAY_QUERY_INTERSECTION_NONE);
    h.t = select(t_max, c.t, h.hit != 0u);
    h.geom = c.instance_custom_data + c.geometry_index;
    h.primitive = c.primitive_index;
    h.barycentrics = c.barycentrics;
    h.object_to_world = c.object_to_world;
    return h;
}

// The nearest solid hit, still or moving.
fn rt_nearest(origin: vec3<f32>, dir: vec3<f32>, t_max: f32, mask: u32) -> RtHit {
    let moving = rt_nearest_in(1u, origin, dir, t_max, mask);
    let still = rt_nearest_in(0u, origin, dir, select(t_max, moving.t, moving.hit != 0u), mask);
    if still.hit != 0u {
        return still;
    }
    return moving;
}

// Interleaved gradient noise (Jimenez 2014), stepped by the frame for the temporal anti-aliasing to settle.
fn rt_noise(p: vec2<f32>, frame: f32) -> f32 {
    return fract(52.9829189 * fract(dot(p + frame * vec2<f32>(5.588238, 5.588238), vec2<f32>(0.06711056, 0.00583715))));
}

// A unit way within `spread` radians of `dir`, picked by the two numbers `u` (0 to 1): a disc's point, square-root
// spaced, on the plane square to it.
fn rt_cone(dir: vec3<f32>, spread: f32, u: vec2<f32>) -> vec3<f32> {
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(dir.y) > 0.9);
    let a = normalize(cross(up, dir));
    let b = cross(dir, a);
    let r = sqrt(u.x) * tan(spread);
    let phi = u.y * 6.2831853;
    return normalize(dir + (a * cos(phi) + b * sin(phi)) * r);
}

// A cosine-weighted way about the unit normal `n`, picked by `u`.
fn rt_hemisphere(n: vec3<f32>, u: vec2<f32>) -> vec3<f32> {
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9);
    let a = normalize(cross(up, n));
    let b = cross(n, a);
    let r = sqrt(u.x);
    let phi = u.y * 6.2831853;
    return normalize(a * (r * cos(phi)) + b * (r * sin(phi)) + n * sqrt(max(1.0 - u.x, 0.0)));
}
