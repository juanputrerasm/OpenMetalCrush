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
// desktop addition, docs/RAY_TRACING.md) a beam is its lamp's light scattered by the air toward the eye (lamps.wgsl,
// `lamp_air`), cut where something stands between a point of it and its lamp, as its map by rays says (rt_beams.wgsl),
// and the renderer draws "Truck lamps"' lenses as that light shows them (kinds 6 and 7, glow.rs `lamp_glare`).
enable wgpu_ray_query;
#import omc::view::view
#ifdef RT_LAMP_SHADOWS
#import omc::rt::{rt_blocked, rt_noise, RT_MASK_ALL}
#import omc::lamps::{lamp_profile, lamp_falloff, lamp_back, air_phase, lamp_seen_near, AIR_GLOW}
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
    // glow (render/track-lights.js); with ray-traced lamp shadows besides, 6 a lamp's lit glass and glare and 7 a lens
    // in its bitmap's shape, each in its lamp's colour (glow.rs `lamp_glare`).
    @location(5) kind: u32,
    // A beam's cone's normal; a soft, glaring or toned lens's tone.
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

// A lamp's glass and glare with ray-traced lamp shadows (glow.rs `GLARE_SPAN`, `lamp_glare`): its quad's half side in
// lenses, where its lit glass fades out (in lenses: the reflector lit inside the lens's rim), the glare's share of the
// glass's light at its middle, and how fast it falls off by the square of the way out in lenses.
const GLARE_SPAN: f32 = 3.0;
const GLASS_EDGE: vec2<f32> = vec2<f32>(0.4, 0.75);
const GLARE_SHARE: f32 = 0.2;
const GLARE_FALL: f32 = 3.0;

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
    if in.kind == 6u || in.kind == 7u {
        // With ray-traced lamp shadows, "Truck lamps"' lens as its lamp's light shows it, in the lamp's colour (`tone`)
        // at its glow (`strength`), dimmed by the fog as the lenses above.
        let rich = rich_seen(in.world, in.clip.xy);
        if in.kind == 7u {
            // A lamp without a beam: its bitmap's shape lit in its lamp's colour, not the art's (a tail lamp's red, not
            // the game's pink).
            let shape = max(t.r, max(t.g, t.b));
            return vec4<f32>(srgb(in.tone * (shape * in.strength)) * rich, t.a);
        }
        // A lamp with a beam: its glass, a disc within the lens its light leaves by, and a glare about it, gone by the
        // quad's edge.
        let r = length(in.uv - vec2<f32>(0.5)) * 2.0 * GLARE_SPAN;
        let glass = 1.0 - smoothstep(GLASS_EDGE.x, GLASS_EDGE.y, r);
        let edge = max(1.0 - r / GLARE_SPAN, 0.0);
        let glare = GLARE_SHARE * edge * edge / (1.0 + GLARE_FALL * r * r);
        return vec4<f32>(srgb(in.tone * (in.strength * (glass + glare))) * rich, 1.0);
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
// The scene's depth (renderer.rs `draw_glow`): where the view is the race camera's (`view.lamps_air.x`), a beam's light
// in the air stops where something stands in the line of sight.
#ifdef SHAFT_DEPTH_MS
@group(2) @binding(0) var shaft_depth: texture_depth_multisampled_2d;
#else
@group(2) @binding(0) var shaft_depth: texture_depth_2d;
#endif

// How far along the line of sight through the point `world` of a beam's face the scene stands, feet (y and z of
// `view.lamps_air` the projection's depth terms: the distance ahead is y / (depth + z)); far where nothing stands.
fn scene_reach(frag: vec2<f32>, world: vec3<f32>) -> f32 {
    if view.lamps_air.x < 0.5 {
        return 1e9;
    }
    let depth = textureLoad(shaft_depth, vec2<i32>(frag), 0);
    if depth >= 1.0 {
        return 1e9;
    }
    let ahead = view.lamps_air.y / (depth + view.lamps_air.z);
    let seen = normalize(world - view.eye.xyz);
    return ahead / max(dot(seen, view.forward.xyz), 1e-3);
}

// The stretch of the line from `eye` along `way` (the frame of the point the lamp's light comes from, lamps.wgsl
// `lamp_back`) inside the cone its light fills from there, `widest` its slope, between `near` and `far` along it (the
// lens and the light's reach): where the light is (lamps.wgsl `lamp_profile`), so that every point `lamp_air` sums is
// lit. Empty where x > y.
fn lamp_span(eye: vec3<f32>, way: vec3<f32>, widest: f32, near: f32, far: f32) -> vec2<f32> {
    var t0 = -1e9;
    var t1 = 1e9;
    if abs(way.z) > 1e-6 {
        let a = (near - eye.z) / way.z;
        let b = (far - eye.z) / way.z;
        t0 = min(a, b);
        t1 = max(a, b);
    } else if eye.z < near || eye.z > far {
        return vec2<f32>(1.0, 0.0);
    }
    // Inside where x^2 + y^2 <= (widest z)^2: qa t^2 + qb t + qc <= 0.
    let w2 = widest * widest;
    let qa = dot(way.xy, way.xy) - w2 * way.z * way.z;
    let qb = 2.0 * (dot(eye.xy, way.xy) - w2 * eye.z * way.z);
    let qc = dot(eye.xy, eye.xy) - w2 * eye.z * eye.z;
    let disc = qb * qb - 4.0 * qa * qc;
    if abs(qa) < 1e-7 {
        // Along the cone's side: inside on one side of where it crosses.
        if abs(qb) > 1e-9 {
            let r = -qc / qb;
            if qb > 0.0 {
                t1 = min(t1, r);
            } else {
                t0 = max(t0, r);
            }
        } else if qc > 0.0 {
            return vec2<f32>(1.0, 0.0);
        }
    } else if qa > 0.0 {
        // Across the cone: inside between the two crossings.
        if disc <= 0.0 {
            return vec2<f32>(1.0, 0.0);
        }
        let root = sqrt(disc);
        t0 = max(t0, (-qb - root) / (2.0 * qa));
        t1 = min(t1, (-qb + root) / (2.0 * qa));
    } else if disc > 0.0 {
        // Steeper than the cone: inside past where it crosses the front half (in front of the lamp), either way.
        let root = sqrt(disc);
        if way.z > 0.0 {
            t0 = max(t0, (-qb - root) / (2.0 * qa));
        } else {
            t1 = min(t1, (-qb + root) / (2.0 * qa));
        }
    }
    return vec2<f32>(t0, t1);
}

// The light the air scatters toward the eye along the line of sight from `t0` to `t1` (from the eye `eye` along `way`,
// in the beam's frame, whose feet are `scale` scene feet): at each point the lamp's light (lamps.wgsl) times what the
// air scatters of it toward the eye (`air_phase`, `view.lamps_air.w`). The points are spread evenly in the angle they
// make at where the light comes from (equi-angular sampling, Kulla and Fajardo 2012), which puts them where the light
// is strong and takes out its falling off by the distance, so `LAMP_STEPS` points a pixel sum it smoothly; each
// pixel's are shifted from frame to frame, for the temporal anti-aliasing to gather. With RT_BEAM_MAPPED a point's
// light is cut as its beam's map says; without (the beams past rt.rs `BEAM_MAX`), by a ray back to the lamp.
const LAMP_STEPS: i32 = 6;
// The nearest a line of sight is taken to pass where a lamp's light comes from, feet, so a line through it still sums.
const LAMP_NEAREST: f32 = 0.1;
fn lamp_air(in: ShaftOut, eye: vec3<f32>, way: vec3<f32>, t0: f32, t1: f32, scale: f32) -> vec3<f32> {
    let reach = in.shape.x;
    let widest = (in.shape.z - in.shape.y) / reach;
    // The eye from where the light comes from, behind the lens (`lamp_back`): the frustum drawn is its cone.
    let back = lamp_back(in.shape.y, widest);
    let start = eye + vec3<f32>(0.0, 0.0, back);
    // Only the stretch inside the light's own cone is summed (`lamp_span`): a steep line of sight through the frustum's
    // end goes out of its side.
    let span = lamp_span(start, way, widest, back, reach + back);
    let s0 = max(t0, span.x);
    let s1 = min(t1, span.y);
    if s1 <= s0 {
        return vec3<f32>(0.0);
    }
    // Where the line passes nearest where the light comes from, and how near (no nearer than `LAMP_NEAREST`).
    let foot = -dot(start, way);
    let nearest = start + way * foot;
    let h = sqrt(dot(nearest, nearest) + LAMP_NEAREST * LAMP_NEAREST);
    let a0 = atan2(s0 - foot, h);
    let a1 = atan2(s1 - foot, h);
    let shift = rt_noise(in.clip.xy, view.rt.y * view.rt.x);
#ifndef RT_BEAM_MAPPED
    let seen_way = normalize(in.world - view.eye.xyz);
#endif
    var sum = 0.0;
    for (var i = 0; i < LAMP_STEPS; i++) {
        let t = foot + h * tan(mix(a0, a1, (f32(i) + shift) / f32(LAMP_STEPS)));
        let p = start + way * t;
        if p.z <= back {
            continue;
        }
        let u2 = dot(p.xy, p.xy) / (p.z * p.z * widest * widest);
        if u2 >= 1.0 {
            continue;
        }
        let d = length(p);
        // The lamp's light goes out along p; what is scattered toward the eye goes back along the line of sight.
        var lit = lamp_profile(u2) * lamp_falloff(d - back, reach) * air_phase(-dot(p, way) / d);
        if lit < 1e-6 {
            continue;
        }
#ifdef RT_BEAM_MAPPED
        lit *= lamp_seen_near(in.beam, p, d);
#else
        let at = view.eye.xyz + seen_way * (t * scale);
        let to = in.lamp - at;
        let dd = length(to);
        if dd > RT_BEAM_GAP && rt_blocked(at, to / dd, dd - RT_BEAM_GAP, RT_MASK_ALL) {
            lit = 0.0;
        }
#endif
        sum += lit;
    }
    return in.tint * (view.lamps_air.w * AIR_GLOW * sum * (a1 - a0) / (h * f32(LAMP_STEPS)));
}
#endif

@fragment
fn fs_shaft(in: ShaftOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // From outside, the faces toward the eye are where a line of sight enters; from inside, the far ones where it leaves.
    // Truck shafts carry an extra flag in shape.w; track shafts retain their original profile.
    let truck = in.shape.w >= 2.0;
    let eye_inside = select(in.shape.w, in.shape.w - 2.0, truck) > 0.5;
    if front == eye_inside {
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
#ifdef RT_LAMP_SHADOWS
    // The lamp's light in the air, to where the scene stands in the line of sight (scene feet: the beam's frame may be
    // scaled with its truck).
    let scale = length(in.world - view.eye.xyz) / max(length(in.local - eye), 1e-4);
    let t_end = min(t1, scene_reach(in.clip.xy, in.world) / scale);
    if t_end <= t0 {
        discard;
    }
    return vec4<f32>(srgb(lamp_air(in, eye, way, t0, t_end, scale) * rich_seen(in.world, in.clip.xy)), 1.0);
#else
    // The places summed are shifted from point to point of the picture, which trades their steps for a fine grain.
    let shift = fract(52.9829189 * fract(dot(in.clip.xy, vec2<f32>(0.06711056, 0.00583715))));
    var lit = 0.0;
    for (var i = 0; i < SHAFT_STEPS; i++) {
        let t = t0 + (t1 - t0) * (f32(i) + shift) / f32(SHAFT_STEPS);
        let p = eye + way * t;
        let radius = near + widen * p.z;
        let across = max(1.0 - dot(p.xy, p.xy) / (radius * radius), 0.0);
        // Thinner as the beam spreads, and gone by its end.
        let radial = select(across * across, across * across * across * across * across, truck);
        let fade = select(1.0 - smoothstep(0.25, 0.95, p.z / len), 1.0 - smoothstep(0.0, 1.0, p.z / len), truck);
        let step_lit = radial * pow(near / radius, 1.25) * fade * step(0.0, p.z);
        lit += step_lit;
    }
    lit *= (t1 - t0) / f32(SHAFT_STEPS);
    return vec4<f32>(srgb(in.tint * (rich_seen(in.world, in.clip.xy) * (1.0 - exp(-lit)))), 1.0);
#endif
}
