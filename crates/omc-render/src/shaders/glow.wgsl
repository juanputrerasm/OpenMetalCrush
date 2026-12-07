// The trucks' lamps as the base look draws them (render/truck-object.js `createLamps`, render/light-beam.js): light
// added to the view, not writing depth. A lens is a camera-facing sprite in its own bitmap at its opacity (three.js
// `SpriteMaterial`, additive); a beam is an open cone with its fuzz texture repeated around and along it, brightest at
// the lamp and fading to nothing at the rim and toward its edges as seen (`beamMaterial`). At the default settings the
// fog does not dim them (render/atmosphere.js `classicFogDims` with "Volumetric weather" off). As three.js draws them,
// the colour is encoded to sRGB here (`colorspace_fragment`) and added to the picture in gamma space: the pass draws
// through the target's view without the sRGB encoding. LINEAR_OUT (the lens's half float picture, TAA's): the colour is
// added as light, as three.js's materials write into a target of their own. With "Truck lamps" (truck-object.js
// `createRichLamps`) a lens glows past white in its colour, a soft round glow where the lamp has no bitmap, and a beam
// is light in the air (`fs_shaft`); the fog dims them as `fogDims` does. With RT_LAMP_SHADOWS (an OpenMetalCrush
// desktop addition, docs/RAY_TRACING.md) a beam's light in the air is cut where something stands between it and its lamp,
// as its map by rays says (rt_beams.wgsl).
enable wgpu_ray_query;
#import omc::view::view
#ifdef RT_LAMP_SHADOWS
#import omc::rt::{rt_blocked, rt_noise, RT_MASK_ALL}
#endif
#ifdef VOLUMETRIC
// Volumetric weather: the fog between the eye and a lamp dims it (render/atmosphere.js `fogDims`, `setLightsInFog`).
#import omc::view::view_depth
#import omc::fog::fog_dims
#endif

@group(1) @binding(0) var art: texture_2d_array<f32>;
@group(1) @binding(1) var art_sampler: sampler;

struct VertexIn {
    @location(0) position: vec3<f32>,
    // The texture's coordinates, already repeated (a beam's `repeat`).
    @location(1) uv: vec2<f32>,
    // A beam's share of its length from the lamp (0) to its rim (1).
    @location(2) along: f32,
    // A lens's opacity; a beam's intensity.
    @location(3) strength: f32,
    @location(4) layer: u32,
    // 0 a lens, 1 a beam; with "Truck lamps" 2 a lens without a bitmap (a soft round glow), 3 a lens in its bitmap,
    // each glowing in its colour (`strength` its glow against white); a Community Patch 3 track light's 4 cone and 5
    // glow (render/track-lights.js).
    @location(5) kind: u32,
    // A beam's cone's normal; a soft lens's tone.
    @location(6) normal: vec3<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) along: f32,
    @location(2) strength: f32,
    @location(3) @interpolate(flat) layer: u32,
    @location(4) @interpolate(flat) kind: u32,
    @location(5) facing: f32,
    @location(6) @interpolate(flat) tone: vec3<f32>,
    @location(7) world: vec3<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip = view.view_proj * vec4<f32>(v.position, 1.0);
    out.uv = v.uv;
    out.along = v.along;
    out.strength = v.strength;
    out.layer = v.layer;
    out.kind = v.kind;
    // How squarely the cone's side faces the eye (`vFacing`).
    let to_eye = view.eye.xyz - v.position;
    out.facing = abs(dot(normalize(v.normal + vec3<f32>(0.0, 1e-6, 0.0)), to_eye / max(length(to_eye), 1e-4)));
    out.tone = v.normal;
    if v.kind == 4u {
        // A track light's cone: its colour, ten bits a channel (0 to 2) packed in `layer` (track_lights.rs `pack_tint`),
        // and the white layer 0 sampled.
        out.tone = vec3<f32>(f32(v.layer & 1023u), f32((v.layer >> 10u) & 1023u), f32((v.layer >> 20u) & 1023u)) * (2.0 / 1023.0);
        out.layer = 0u;
    }
    out.world = v.position;
    return out;
}

// What "Truck lamps"' light keeps of itself through the fog (atmosphere.js `fogDims`, `MTM_FOG_DIMS`): dimmed by the
// linear fog's smoothstep, or with the volume by what of it lies between.
fn rich_seen(world: vec3<f32>, frag: vec2<f32>) -> f32 {
#ifdef VOLUMETRIC
    return fog_dims(world, view_depth(world), frag);
#else
    let depth = dot(world - view.eye.xyz, view.forward.xyz);
    return 1.0 - smoothstep(view.fog.x, view.fog.y, depth) * view.fog.z;
#endif
}

// three.js's `LinearTosRGB`, or the light itself into a linear picture.
fn srgb(c: vec3<f32>) -> vec3<f32> {
#ifdef LINEAR_OUT
    return c;
#else
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
#endif
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let t = textureSample(art, art_sampler, in.uv, in.layer);
#ifdef VOLUMETRIC
    let seen = fog_dims(in.world, view_depth(in.world), in.clip.xy);
#else
    let seen = 1.0;
#endif
    if in.kind == 0u {
        return vec4<f32>(srgb(t.rgb) * seen, t.a * in.strength);
    }
    if in.kind == 2u || in.kind == 3u {
        // Lit past white so the lens flares it: the glow is in the colour, not the opacity (three.js's `SpriteMaterial`
        // colour), so on the plain screen a lamp saturates to its colour's white rather than its bitmap's shade.
        let rich = rich_seen(in.world, in.clip.xy);
        if in.kind == 3u {
            return vec4<f32>(srgb(t.rgb * in.strength) * rich, t.a);
        }
        // truck-object.js `lensTexture`: a small hot middle in a wide soft glow, worked out here rather than kept.
        let r = length(in.uv - vec2<f32>(0.5)) * 2.0;
        let v = min(1.0, exp(-(r / 0.17) * (r / 0.17)) + 0.3 * pow(max(0.0, 1.0 - r), 2.5));
        return vec4<f32>(srgb(in.tone * (v * in.strength)) * rich, 1.0);
    }
    if in.kind == 5u {
        // A Community Patch 3 track light's glow (render/track-lights.js `glowTexture`): (1 - r)^2 round its middle, in
        // the light's colour (`tone`) at its opacity (`strength`), added to the view; with the volume the fog dims it
        // (`classicFogDims`).
        let r = length(in.uv - vec2<f32>(0.5)) * 2.0;
        let v = pow(max(0.0, 1.0 - r), 2.0);
        return vec4<f32>(srgb(in.tone * v) * seen, in.strength);
    }
    let along = pow(max(1.0 - in.along, 0.0), 2.2);
    let edge = pow(max(in.facing, 0.0), 1.5);
    if in.kind == 4u {
        // A track light's cone (light-beam.js `beamMaterial(null, ..., tint)`): a white map in the light's colour.
        return vec4<f32>(srgb(in.tone * in.strength * along * edge) * seen, 1.0);
    }
    return vec4<f32>(srgb(t.rgb * in.strength * along * edge) * seen, 1.0);
}

// A beam as light in the air, with "Truck lamps" (light-beam.js `shaftMaterial`): the beam's frustum drawn as what fills
// it. For each point of the picture the line of sight is followed through the frustum and what the light does to the
// air along it is summed in ten steps, brightest on the axis, strongest by the lamp, gone by the beam's end: no edge,
// no surface, brighter looked along than across, glowing round the eye inside it. `local` is the point in the beam's
// own frame (the lamp at its origin, the beam along +z), `eye` the eye in it, `shape` its length, radius at the lamp
// and at its end, and 1 when the eye is inside it; `tint` its colour times its intensity.
struct ShaftIn {
    @location(0) position: vec3<f32>,
    @location(1) local: vec3<f32>,
    @location(2) eye: vec3<f32>,
    @location(3) shape: vec4<f32>,
    @location(4) tint: vec3<f32>,
    @location(5) lamp: vec3<f32>,
};

struct ShaftOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec3<f32>,
    @location(1) @interpolate(flat) eye: vec3<f32>,
    @location(2) @interpolate(flat) shape: vec4<f32>,
    @location(3) @interpolate(flat) tint: vec3<f32>,
    @location(4) world: vec3<f32>,
    @location(5) @interpolate(flat) lamp: vec3<f32>,
    // Which of the frame's beams this is (glow.rs `SHAFT_VERTS` vertices each, drawn from the first).
    @location(6) @interpolate(flat) beam: u32,
};

const SHAFT_STEPS: i32 = 10;
// glow.rs `SHAFT_VERTS`.
const SHAFT_VERTS: u32 = 288u;

@vertex
fn vs_shaft(v: ShaftIn, @builtin(vertex_index) index: u32) -> ShaftOut {
    var out: ShaftOut;
    out.beam = index / SHAFT_VERTS;
    out.clip = view.view_proj * vec4<f32>(v.position, 1.0);
    out.local = v.local;
    out.eye = v.eye;
    out.shape = v.shape;
    out.tint = v.tint;
    out.world = v.position;
    out.lamp = v.lamp;
    return out;
}

#ifdef RT_LAMP_SHADOWS
// How far short of its lamp a beam's ray stops, feet, so the lamp's own glass and housing do not cut it (light.wgsl's).
const RT_BEAM_GAP: f32 = 1.0;
// The beams' maps (rt.rs `BEAM_BINDING`, rt_beams.wgsl): after a head of four words, each mapped beam's `RT_BEAM_SIDE`
// texels square: how far from the lamp its light gets along each way out of it in front of it, (x * spread, 1) in the
// beam's frame, `spread` `RT_BEAM_SPREAD` times the beam's widest slope at its end and `x` spread evenly over the inner
// `RT_BEAM_CORE` of the map (|x| up to 1), then ever wider out to the lamp's plane at its edge (`map_place`). With
// RT_BEAM_MAPPED the pass draws the mapped beams, which read their maps alone; without, the beams past them (rt.rs
// `BEAM_MAX`), which trace a ray back to the lamp from each step.
@group(0) @binding(26) var<storage, read> rt_beam_map: array<f32>;
const RT_BEAM_SIDE: u32 = 256u;
const RT_BEAM_HEAD: u32 = 4u;
// glow.rs `BEAM_SPREAD`; rt_beams.wgsl `CORE`.
const RT_BEAM_SPREAD: f32 = 2.0;
const RT_BEAM_CORE: f32 = 0.8;

// The map's place (-1 to 1) of the way `x` along one axis (rt_beams.wgsl `way_of`, inverted).
fn map_place(x: f32) -> f32 {
    let a = abs(x);
    if a <= 1.0 {
        return x * RT_BEAM_CORE;
    }
    return sign(x) * (1.0 - (1.0 - RT_BEAM_CORE) / a);
}

// How much of the point `p` of the beam (its frame, the lamp at its origin, in front of it) its lamp's light reaches,
// from the map (`spread` the core's ways): the four texels nearest its way, each lit where the point is nearer the lamp
// than what stops that way, blended by how near each is.
fn beam_lit(beam: u32, p: vec3<f32>, spread: f32) -> f32 {
    let x = p.xy / (max(p.z, 1e-4) * spread);
    let s = vec2<f32>(map_place(x.x), map_place(x.y));
    let side = f32(RT_BEAM_SIDE);
    let f = clamp((s * 0.5 + 0.5) * side - 0.5, vec2<f32>(0.0), vec2<f32>(side - 1.0));
    let i0 = vec2<u32>(floor(f));
    let i1 = min(i0 + vec2<u32>(1u), vec2<u32>(RT_BEAM_SIDE - 1u));
    let w = f - floor(f);
    let base = RT_BEAM_HEAD + beam * RT_BEAM_SIDE * RT_BEAM_SIDE;
    let d = length(p);
    let a = step(d, rt_beam_map[base + i0.y * RT_BEAM_SIDE + i0.x]);
    let b = step(d, rt_beam_map[base + i0.y * RT_BEAM_SIDE + i1.x]);
    let c = step(d, rt_beam_map[base + i1.y * RT_BEAM_SIDE + i0.x]);
    let e = step(d, rt_beam_map[base + i1.y * RT_BEAM_SIDE + i1.x]);
    return mix(mix(a, b, w.x), mix(c, e, w.x), w.y);
}
#endif

@fragment
fn fs_shaft(in: ShaftOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // From outside, the faces toward the eye are where a line of sight enters; from inside, the far ones where it leaves.
    if front == (in.shape.w > 0.5) {
        discard;
    }
    let eye = in.eye;
    let way = normalize(in.local - eye);
    let len = in.shape.x;
    let near = in.shape.y;
    let widen = (in.shape.z - in.shape.y) / in.shape.x;
    // The stretch of the line between the lamp's own plane and the beam's end...
    var t0 = 0.0;
    var t1 = 1e6;
    if abs(way.z) > 1e-5 {
        let a = -eye.z / way.z;
        let b = (len - eye.z) / way.z;
        t0 = max(t0, min(a, b));
        t1 = min(t1, max(a, b));
    }
    // ...and, where the line crosses the cone, inside it.
    let wide = near + widen * eye.z;
    let qa = dot(way.xy, way.xy) - widen * widen * way.z * way.z;
    let qb = 2.0 * (dot(eye.xy, way.xy) - widen * wide * way.z);
    let qc = dot(eye.xy, eye.xy) - wide * wide;
    let inside = qb * qb - 4.0 * qa * qc;
    if qa > 1e-6 {
        if inside <= 0.0 {
            discard;
        }
        let root = sqrt(inside);
        t0 = max(t0, (-qb - root) / (2.0 * qa));
        t1 = min(t1, (-qb + root) / (2.0 * qa));
    }
    if t1 <= t0 {
        discard;
    }
    // The places summed are shifted from point to point of the picture, which trades their steps for a fine grain.
#ifdef RT_LAMP_SHADOWS
    // Traced, the grain moves from frame to frame where the temporal anti-aliasing gathers the frames. The line of sight
    // in the scene: the eye's, as the beam's frame is the body's turned and moved (`glow.rs` `shaft`).
    let shift = rt_noise(in.clip.xy, view.rt.y * view.rt.x);
#ifdef RT_BEAM_MAPPED
    let spread = RT_BEAM_SPREAD * max(in.shape.z, in.shape.y) / in.shape.x;
#else
    let seen_way = normalize(in.world - view.eye.xyz);
#endif
#else
    let shift = fract(52.9829189 * fract(dot(in.clip.xy, vec2<f32>(0.06711056, 0.00583715))));
#endif
    var lit = 0.0;
    for (var i = 0; i < SHAFT_STEPS; i++) {
        let t = t0 + (t1 - t0) * (f32(i) + shift) / f32(SHAFT_STEPS);
        let p = eye + way * t;
        let radius = near + widen * p.z;
        let across = max(1.0 - dot(p.xy, p.xy) / (radius * radius), 0.0);
        // Thinner as the beam spreads, and gone by its end.
        var step_lit = across * across * pow(near / radius, 1.25) * (1.0 - smoothstep(0.25, 0.95, p.z / len)) * step(0.0, p.z);
#ifdef RT_LAMP_SHADOWS
        // The air lit only where its lamp is in sight: a ray back to it (under the ground, inside a body, behind a truck
        // ahead: none).
        if step_lit > 1e-4 {
#ifdef RT_BEAM_MAPPED
            step_lit *= beam_lit(in.beam, p, spread);
#else
            let at = view.eye.xyz + seen_way * t;
            let to = in.lamp - at;
            let d = length(to);
            if d > RT_BEAM_GAP && rt_blocked(at, to / d, d - RT_BEAM_GAP, RT_MASK_ALL) {
                step_lit = 0.0;
            }
#endif
        }
#endif
        lit += step_lit;
    }
    lit *= (t1 - t0) / f32(SHAFT_STEPS);
    return vec4<f32>(srgb(in.tint * (rich_seen(in.world, in.clip.xy) * (1.0 - exp(-lit)))), 1.0);
}
