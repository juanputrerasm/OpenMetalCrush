// The beams' maps (an OpenMetalCrush desktop addition, docs/RAY_TRACING.md; rt.rs `trace_beams`): for each beam of the
// frame, how far its lamp's light gets along each way it goes, traced once from the lamp instead of back to it from
// every point its light reaches. The light comes through the lamp's lens from a point behind it (lamps.wgsl
// `lamp_back`). A texel is a way from there: in the beam's frame, (s * spread, 1) with `s` its texel's place (-1 to 1
// each way, the beam's x and y) and `spread` the widest way the lamp's light goes (glow.rs `shaft_frame`,
// `lamp_shaft`): every point the light reaches has its way in the map. Its ray leaves 1 ft out of the lens, where the
// way crosses it, as the rays back to the lamp stop 1 ft short of it, so the lamp's own glass and housing do not cut
// it, and stops at the first solid thing (rt.wgsl `rt_nearest`, cut-outs let through) or past the light's reach; the
// texel keeps how far from where the light comes from that is, or the far value where nothing stands in the way. The
// ways outside the light's round cone (the map's corners) are not traced. lamps.wgsl `lamp_seen` reads a point at its
// own way: lit where it is nearer than that.
enable wgpu_ray_query;
#import omc::rt::{rt_nearest_but, RT_MASK_ALL, RT_MASK_UNCAST}

struct Beam {
    // xyz: lens center; w: actual visible shaft reach.
    lamp: vec4<f32>,
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
    // How far its light reaches, its lens's radius, the radius its light fills at that reach, the spread of its light
    // (the ways the map holds).
    shape: vec4<f32>,
    // Its light (lamps.wgsl `Beam`), not read here.
    light: vec4<f32>,
};

@group(0) @binding(27) var<storage, read_write> beam_map: array<f32>;
@group(0) @binding(28) var<storage, read> beams: array<Beam>;

// rt.rs `BEAM_SIDE`, `BEAM_HEAD`.
const SIDE: u32 = 256u;
const HEAD: u32 = 4u;
// How far out of the lens a ray starts, feet (glow.wgsl `RT_BEAM_GAP`).
const GAP: f32 = 1.0;
// Where nothing stands in the way.
const CLEAR: f32 = 1e9;
// The square of the farthest texel's place traced (`s`): the cone's side and two texels more.
const OUTSIDE: f32 = 1.032;

@compute @workgroup_size(8, 8, 1)
fn trace(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= SIDE || id.y >= SIDE {
        return;
    }
    let b = beams[id.z];
    // Cover both surface light and longer visible beams without changing surface falloff.
    let len = max(max(b.shape.x, b.lamp.w), 1e-3);
    let s = (vec2<f32>(id.xy) + 0.5) / f32(SIDE) * 2.0 - 1.0;
    var far = CLEAR;
    // The ways a texel or so past the cone's side are read only by its edge's blend.
    if dot(s, s) <= OUTSIDE {
        let way_local = normalize(vec3<f32>(s * b.shape.w, 1.0));
        let way = normalize(b.x.xyz * way_local.x + b.y.xyz * way_local.y + b.z.xyz * way_local.z);
        // Where the way crosses the lens (its radius `shape.y`), and how far that is from where the light comes from.
        let lens = s * b.shape.y;
        let start = b.lamp.xyz + b.x.xyz * lens.x + b.y.xyz * lens.y;
        let behind = length(vec3<f32>(lens, b.shape.y / max(b.shape.w, 1e-4)));
        // To the light's reach, a little past, from 1 ft out.
        let reach = len / way_local.z + 1.0 - GAP;
        // Through the lamp's own truck (x.w to before y.w among what moves: rt.rs `truck_instances`).
        let h = rt_nearest_but(start + way * GAP, way, reach, RT_MASK_ALL & ~RT_MASK_UNCAST, u32(b.x.w), u32(b.y.w));
        if h.hit != 0u {
            far = behind + GAP + h.t;
        }
    }
    beam_map[HEAD + (id.z * SIDE + id.y) * SIDE + id.x] = far;
}
