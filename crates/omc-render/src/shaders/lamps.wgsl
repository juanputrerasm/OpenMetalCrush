// The lamps as lights, with ray-traced lamp shadows (an OpenMetalCrush desktop addition, docs/RAY_TRACING.md): each
// beam of the frame (rt.rs `BeamFrame`, `trace_beams`) is a spot light whose lamp is its lens, the light coming
// through the lens from a point behind it (`lamp_back`), falling off as the square of the distance from there, across
// its beam by `lamp_profile`, thinned by the air it crosses, and cut where its map by rays (rt_beams.wgsl) says
// something stands in the way. The light in the air (glow.wgsl `fs_shaft`) is what the air
// scatters of it toward the eye (`air_phase`); the light on what it falls on (light.wgsl `pools_light`) is
// `lamps_light`. One lamp, one light: the beam in the air and the patch it throws on the ground are the same light.
enable wgpu_ray_query;
#define_import_path omc::lamps
#import omc::view::view

// A beam (rt.rs `BeamFrame`): its lamp and its own frame's axes in the scene (the beam along `z`); its shape (how far
// its light reaches, its lens's radius, the radius its light fills at that reach, the spread of its light, which is
// the spread of the ways its map holds: glow.rs `lamp_shaft`, `shaft_frame`); its light (colour times strength,
// glow.rs `lamp_strength`; w 1 where it lights what it falls on, 0 for a track light's, whose pool does).
struct Beam {
    lamp: vec4<f32>,
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
    shape: vec4<f32>,
    light: vec4<f32>,
};

// The beams' maps (rt.rs `BEAM_BINDING`): after a head of four words (how many beams are mapped this frame and how many
// of them, the first, light what they fall on, u32s), each mapped beam's `LAMP_SIDE` texels square, how far from where
// its light comes from (`lamp_back`) it gets along each way out of there, (x * spread, y * spread, 1) in the beam's
// frame with x and y spread evenly over -1 to 1. Then the beams themselves.
@group(0) @binding(26) var<storage, read> lamp_maps: array<f32>;
@group(0) @binding(27) var<storage, read> lamp_beams: array<Beam>;
// rt.rs `BEAM_SIDE`, `BEAM_HEAD`, `BEAM_MAX`.
const LAMP_SIDE: u32 = 256u;
const LAMP_HEAD: u32 = 4u;
const LAMP_MAX: u32 = 64u;

// A beam's light across it (glow.rs `LAMP_OUTER`): a bell, exp(-2 (way / way of its drawn cone)^2), which at its drawn
// cone's edge is about an eighth of its middle's, let down to nothing at `LAMP_OUTER` times that way, where its light
// ends. `u2` is the square of the way's share of that last way. The bell's value there, and the bell in those units.
const LAMP_FLOOR: f32 = 0.034047455;
const LAMP_BELL: f32 = 3.38;
fn lamp_profile(u2: f32) -> f32 {
    return max(exp(-LAMP_BELL * u2) - LAMP_FLOOR, 0.0) / (1.0 - LAMP_FLOOR);
}

// What of a lamp's light gets `d` feet from it, its reach `reach`: thinned by the air between (the air's own share,
// `view.lamps_air.w`, scattered out of its way), and let down to nothing by its reach as three.js lets a spot light's
// down (`getDistanceAttenuation`'s window), so its light and its pools end where its drawn light ends.
fn lamp_falloff(d: f32, reach: f32) -> f32 {
    let r = d / reach;
    let window = clamp(1.0 - r * r * r * r, 0.0, 1.0);
    return window * window * exp(-view.lamps_air.w * d);
}

// How far behind its lamp a beam's light comes from, feet (glow.rs `lamp_back`): its lamp is a lens of radius `lens`,
// not a point, the light the cone of spread `spread` through it from a point that far back, so the beam leaves the lamp
// as wide as the lens and its light there is finite. The points of a beam's frame its light is reckoned from are
// moved back by it (z plus `lamp_back`).
fn lamp_back(lens: f32, spread: f32) -> f32 {
    return lens / max(spread, 1e-4);
}

// How much more strongly the air shows a lamp's light than its thinning of the light says (as engines give each light
// a volumetric scattering intensity): the haze and dust lit about a race's lamps, more than the weather's air holds,
// shown without dimming the light on the ground as so much air would (glow.wgsl `lamp_air`).
const AIR_GLOW: f32 = 4.0;

// How much of the light the air scatters along a way at `c` (the cosine) from the way it came: two Henyey-Greenstein
// lobes, mostly forward (haze and fog send most of it on) and some back, as fog lights up before a car's own lamps.
const AIR_FORWARD: f32 = 0.65;
const AIR_BACK: f32 = -0.25;
const AIR_BACK_SHARE: f32 = 0.3;
fn henyey_greenstein(c: f32, g: f32) -> f32 {
    let k = 1.0 + g * g - 2.0 * g * c;
    return (1.0 - g * g) / (12.566371 * k * sqrt(k));
}
fn air_phase(c: f32) -> f32 {
    return mix(henyey_greenstein(c, AIR_FORWARD), henyey_greenstein(c, AIR_BACK), AIR_BACK_SHARE);
}

// How many beams light what they fall on this frame: the first mapped.
fn lamp_count() -> u32 {
    return min(bitcast<u32>(lamp_maps[1]), min(bitcast<u32>(lamp_maps[0]), LAMP_MAX));
}

// The texel of beam `beam`'s map holding the way to the point `p` of its frame, from where its light comes from.
fn lamp_texel(beam: u32, p: vec3<f32>) -> vec2<f32> {
    let spread = lamp_beams[beam].shape.w;
    let s = clamp(p.xy / (max(p.z, 1e-4) * spread), vec2<f32>(-1.0), vec2<f32>(1.0));
    let side = f32(LAMP_SIDE);
    return clamp((s * 0.5 + 0.5) * side - 0.5, vec2<f32>(0.0), vec2<f32>(side - 1.0));
}

// Whether beam `beam`'s light reaches the point `p` of its frame `d` feet from where it comes from (`lamp_back`), by
// the one texel nearest its way: for the light in the air, whose points move from frame to frame for the temporal
// anti-aliasing to blend.
fn lamp_seen_near(beam: u32, p: vec3<f32>, d: f32) -> f32 {
    let i = vec2<u32>(lamp_texel(beam, p) + 0.5);
    return step(d, lamp_maps[LAMP_HEAD + beam * LAMP_SIDE * LAMP_SIDE + i.y * LAMP_SIDE + i.x]);
}

// How much of beam `beam`'s light reaches the point `p` of its frame (from where its light comes from, `lamp_back`)
// `d` feet from there, from its map: the four texels nearest its way, each lit where the point is nearer than what
// stops that way, by `bias` feet, blended by how near each is.
fn lamp_seen(beam: u32, p: vec3<f32>, d: f32, bias: f32) -> f32 {
    let f = lamp_texel(beam, p);
    let i0 = vec2<u32>(floor(f));
    let i1 = min(i0 + vec2<u32>(1u), vec2<u32>(LAMP_SIDE - 1u));
    let w = f - floor(f);
    let base = LAMP_HEAD + beam * LAMP_SIDE * LAMP_SIDE;
    let far = d - bias;
    let a = step(far, lamp_maps[base + i0.y * LAMP_SIDE + i0.x]);
    let b = step(far, lamp_maps[base + i0.y * LAMP_SIDE + i1.x]);
    let c = step(far, lamp_maps[base + i1.y * LAMP_SIDE + i0.x]);
    let e = step(far, lamp_maps[base + i1.y * LAMP_SIDE + i1.x]);
    return mix(mix(a, b, w.x), mix(c, e, w.x), w.y);
}

// The light the trucks' lamps throw on a face at `world` turned to `n` (irradiance, through the Lambert BRDF as
// `pools_light`'s): each mapped beam that lights what it falls on (`lamp_count`), where the face is in its light. A
// face is itself what stops its own way in its beam's map, so its own distance is let by as far as a texel of the map
// spans along it at its slant.
fn lamps_light(world: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let count = lamp_count();
    for (var i = 0u; i < count; i++) {
        let b = lamp_beams[i];
        let q = world - b.lamp.xyz;
        let z = dot(q, b.z.xyz);
        let reach = b.shape.x;
        if z <= 0.0 || z >= reach {
            continue;
        }
        // From where its light comes from, behind the lens.
        let spread = b.shape.w;
        let back = lamp_back(b.shape.y, spread);
        let p = vec3<f32>(dot(q, b.x.xyz), dot(q, b.y.xyz), z + back);
        let u2 = dot(p.xy, p.xy) / (p.z * p.z * spread * spread);
        if u2 >= 1.0 {
            continue;
        }
        let d2 = dot(p, p);
        let d = sqrt(d2);
        let nl = -dot(n, q + b.z.xyz * back) / d;
        if nl <= 0.0 {
            continue;
        }
        let texel = d * 2.0 * spread / f32(LAMP_SIDE);
        let slant = sqrt(max(1.0 - nl * nl, 0.0)) / max(nl, 0.05);
        let seen = lamp_seen(i, p, d, 0.3 + 1.5 * texel * (1.0 + slant));
        if seen <= 0.0 {
            continue;
        }
        sum += b.light.rgb * (lamp_profile(u2) * lamp_falloff(d - back, reach) * nl * seen / d2);
    }
    return sum;
}
