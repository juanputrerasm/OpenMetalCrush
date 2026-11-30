// Community Patch 4's fog volumes (OpenMTM2 src/render/fog-volumes.js `VERTEX`, `FRAGMENT`; docs/CP4_EXE_ANALYSIS.md
// 15.11): each pixel sums the fog along its line of sight through the box in 12 jittered steps, up to where the line
// meets the ground under the box (its 32 x 32 map); the density halves every `half` ft upward, the wisps' drifting 3D
// noise breaks it up and frays the outline inward, the footprint is a superellipse, the sides, top and bottom fade in
// with a smootherstep, the opacity is held to maxOp. Then the scene's fog over it.
#import omc::view::{view, fog_mix, view_depth}
#ifdef VOLUMETRIC
#import omc::fog::fog_volume
#endif

struct Volume {
    // The box's centre (scene feet), its half extents across, up and along, its colour (linear, times the weather's light).
    centre: vec4<f32>,
    half: vec4<f32>,
    color: vec4<f32>,
    // The turn (cosine, sine) from the scene into the box.
    turn: vec4<f32>,
    // Extinction a foot, height falloff (1 / half), max opacity, roundness.
    shape: vec4<f32>,
    // Soft edge, soft top, soft bottom (feet), 1 when the eye is inside.
    soft: vec4<f32>,
    // Wisp, the noise's tiles a foot, its drift phase (0 to 1), 1 when the ground map is there.
    wisp: vec4<f32>,
    // This volume's tile in the ground maps' atlas: offset, size (uv).
    ground_tile: vec4<f32>,
};

@group(1) @binding(0) var<uniform> vol: Volume;
@group(1) @binding(1) var noise: texture_3d<f32>;
@group(1) @binding(2) var noise_sampler: sampler;
@group(1) @binding(3) var ground: texture_2d<f32>;
@group(1) @binding(4) var ground_sampler: sampler;

const STEPS: i32 = 12;
const GROUND_SIDE: f32 = 32.0;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
};

@vertex
fn vs_main(@location(0) p: vec3<f32>) -> Out {
    // The unit box scaled to the half extents and turned with the box (three.js `rotation.y = -heading`).
    let q = p * vol.half.xyz;
    let c = vol.turn.x;
    let s = vol.turn.y;
    let world = vol.centre.xyz + vec3<f32>(q.x * c + q.z * s, q.y, -q.x * s + q.z * c);
    var o: Out;
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    o.world = world;
    return o;
}

fn vf_local(v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(vol.turn.x * v.x - vol.turn.y * v.z, v.y, vol.turn.y * v.x + vol.turn.x * v.z);
}

fn vf_smoother(x: f32) -> f32 {
    return x * x * x * (x * (x * 6.0 - 15.0) + 10.0);
}

// The ground's height at the box's local p.xz, up from the box's centre.
fn vf_ground(p: vec2<f32>) -> f32 {
    let uv = clamp(p / vol.half.xz * 0.5 + 0.5, vec2<f32>(0.5 / GROUND_SIDE), vec2<f32>(1.0 - 0.5 / GROUND_SIDE));
    return textureSampleLevel(ground, ground_sampler, vol.ground_tile.xy + uv * vol.ground_tile.zw, 0.0).r * 2.0 * vol.half.y - vol.half.y;
}

// The fog's density at p (box frame, feet from the centre), before the extinction.
fn vf_density(p: vec3<f32>) -> f32 {
    let h = vol.half.xyz;
    var dens = exp2(-vol.shape.y * (p.y + h.y));
    var nz = 0.5;
    if vol.wisp.x > 0.001 {
        let q = p * vol.wisp.y;
        let n1 = textureSampleLevel(noise, noise_sampler, q - vec3<f32>(0.0, 0.0, 1.0) * vol.wisp.z, 0.0).r;
        let n2 = textureSampleLevel(noise, noise_sampler, q * 2.7 - vec3<f32>(1.0, 0.0, 2.0) * vol.wisp.z, 0.0).r;
        nz = 0.65 * n1 + 0.35 * n2;
        dens *= mix(1.0, smoothstep(0.25, 0.75, nz) * 1.6, vol.wisp.x);
    }
    let edge = max(vol.soft.x, 1.0);
    let top = max(vol.soft.y, 1.0);
    // How far inside the footprint's outline: a superellipse, exponent 16 (near a rectangle) to 2 (an ellipse).
    var sd: f32;
    if vol.shape.w < 0.001 {
        sd = min(h.x - abs(p.x), h.z - abs(p.z));
    } else {
        let ne = mix(16.0, 2.0, vol.shape.w);
        let qx = abs(p.x) / h.x;
        let qz = abs(p.z) / h.z;
        let m = max(max(qx, qz), 1e-6);
        let rx = qx / m;
        let rz = qz / m;
        let sr = max(pow(pow(rx, ne) + pow(rz, ne), 1.0 / ne), 1e-6);
        let gx = pow(rx / sr, ne - 1.0) / h.x;
        let gz = pow(rz / sr, ne - 1.0) / h.z;
        sd = (1.0 - m * sr) / max(length(vec2<f32>(gx, gz)), 1e-9);
    }
    // The wisps fray the outline, inward only.
    sd = min(sd, sd + (nz - 0.5) * edge * vol.wisp.x * 1.5);
    let side = clamp(sd / edge, 0.0, 1.0);
    let tf = clamp((h.y - p.y) / top, 0.0, 1.0);
    let bs = clamp((p.y + h.y) / max(vol.soft.z, 1.0), 0.0, 1.0);
    let bf = select(1.0, vf_smoother(bs), vol.soft.z > 0.5);
    return dens * vf_smoother(side) * vf_smoother(tf) * bf;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    let eye = vf_local(view.eye.xyz - vol.centre.xyz);
    let dir = vf_local(normalize(in.world - view.eye.xyz));
    // Where the line enters and leaves the box.
    let inv = 1.0 / (dir + select(vec3<f32>(0.0), vec3<f32>(1e-6), dir == vec3<f32>(0.0)));
    let a = (-vol.half.xyz - eye) * inv;
    let b = (vol.half.xyz - eye) * inv;
    let near3 = min(a, b);
    let far3 = max(a, b);
    let t0 = max(max(max(near3.x, near3.y), near3.z), 0.0);
    let t1 = min(min(far3.x, far3.y), far3.z);
    if t1 <= t0 {
        discard;
    }
    let dt = (t1 - t0) / f32(STEPS);
    let jitter = fract(52.9829189 * fract(dot(in.clip.xy, vec2<f32>(0.06711056, 0.00583715))));
    var depth = 0.0;
    for (var i = 0; i < STEPS; i++) {
        let p = eye + dir * (t0 + (f32(i) + jitter) * dt);
        // The line ends where it meets the ground.
        if vol.wisp.w > 0.5 && p.y < vf_ground(p.xz) {
            break;
        }
        depth += vf_density(p);
    }
    let alpha = min(vol.shape.z, 1.0 - exp(-depth * vol.shape.x * dt));
    if alpha < 0.002 {
        discard;
    }
    // The DLL's dither against banding on an 8-bit picture.
    let rgb = max(vol.color.rgb + (jitter - 0.5) / 255.0, vec3<f32>(0.0));
#ifdef VOLUMETRIC
    return vec4<f32>(fog_volume(rgb, in.world, view_depth(in.world), in.clip.xy), alpha);
#else
    return vec4<f32>(fog_mix(rgb, view_depth(in.world)), alpha);
#endif
}
