// The beams' maps (an OpenMetalCrush desktop addition, docs/RAY_TRACING.md; rt.rs `trace_beams`): for each beam of the
// frame, how far its lamp's light gets along each way out of the lamp, traced once from the lamp instead of back to it
// from every point its light reaches. A texel is a way: in the beam's frame, (s * spread, 1) with `s` its texel's place
// (-1 to 1 each way, the beam's x and y) and `spread` the widest way the lamp's light goes (glow.rs `shaft_frame`,
// `lamp_shaft`): every point the light reaches has its way in the map. Its ray leaves 1 ft out of the
// lamp, as the rays back to it stop 1 ft short of it, so the lamp's own glass and housing do not cut it, and stops at
// the first solid thing (rt.wgsl `rt_nearest`, cut-outs let through) or where its way leaves the beam (past its reach,
// or out of its side by the lamp); the texel keeps how far from the lamp that is, or the far value where nothing stands
// in the way. lamps.wgsl `lamp_seen` reads a point at its own way: lit where it is nearer the lamp than that.
enable wgpu_ray_query;
#import omc::rt::{rt_nearest, RT_MASK_ALL}

struct Beam {
    lamp: vec4<f32>,
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
    // How far its light reaches, the lamp's radius, the radius its light fills at that reach, the spread of the ways
    // the map holds.
    shape: vec4<f32>,
    // Its light (lamps.wgsl `Beam`), not read here.
    light: vec4<f32>,
};

@group(0) @binding(26) var<storage, read_write> beam_map: array<f32>;
@group(0) @binding(27) var<storage, read> beams: array<Beam>;

// rt.rs `BEAM_SIDE`, `BEAM_HEAD`.
const SIDE: u32 = 256u;
const HEAD: u32 = 4u;
// How far out of the lamp a ray starts, feet (glow.wgsl `RT_BEAM_GAP`).
const GAP: f32 = 1.0;
// Where nothing stands in the way.
const CLEAR: f32 = 1e9;

@compute @workgroup_size(8, 8, 1)
fn trace(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= SIDE || id.y >= SIDE {
        return;
    }
    let b = beams[id.z];
    let len = max(b.shape.x, 1e-3);
    let s = (vec2<f32>(id.xy) + 0.5) / f32(SIDE) * 2.0 - 1.0;
    let slope = s * b.shape.w;
    let way_local = normalize(vec3<f32>(slope, 1.0));
    let way = normalize(b.x.xyz * way_local.x + b.y.xyz * way_local.y + b.z.xyz * way_local.z);
    // To where the way leaves the beam (a little past), from 1 ft out: its end, or its side by the lamp where the way is
    // steeper than the beam widens (the side at near + widen * z, the way at slope * z).
    let widen = (b.shape.z - b.shape.y) / len;
    let steep = length(slope);
    var far_z = len;
    if steep > widen {
        far_z = min(len, b.shape.y * 1.25 / (steep - widen) + 1.0);
    }
    let reach = far_z / way_local.z + 1.0 - GAP;
    var far = CLEAR;
    if reach > 0.0 {
        let h = rt_nearest(b.lamp.xyz + way * GAP, way, reach, RT_MASK_ALL);
        if h.hit != 0u {
            far = GAP + h.t;
        }
    }
    beam_map[HEAD + (id.z * SIDE + id.y) * SIDE + id.x] = far;
}
