// Community Patch 4 beta 0.53 hotfix 3's waterfall droplets (OpenMTM2 src/render/waterfall-spray.js `VERTEX`,
// `FRAGMENT`; docs/CP4_EXE_ANALYSIS.md 16.5): each burst 83 sprites, 80 streaked drops and 3 round blobs, scattered by
// the renderer DLL's sprite hash, thrown with drag 0.5/s and 32 ft/s^2 of gravity, alive 2 s at most and gone below the
// landing's height, faded by the fog. Every burst is a record of a ring, its sprites worked out here from the record and
// the clock.
#import omc::view::{view, view_depth}
#import omc::light::tone

struct Spray {
    // x: the clock (s), y: the scene's ambient light (0 to 1).
    at: vec4<f32>,
};
@group(1) @binding(0) var<uniform> spray: Spray;

struct In {
    // The corner (along -1..1, across -1..1) and the sprite (0..79 drops, 80..82 blobs).
    @location(0) corner: vec3<f32>,
    // The burst: position (scene ft) and spawn time; velocity (scene ft/s) and intensity; waterY, half width, size
    // scale; the seed.
    @location(1) pos: vec4<f32>,
    @location(2) vel: vec4<f32>,
    @location(3) more: vec4<f32>,
    @location(4) seed: u32,
};

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) blob: f32,
    @location(2) alpha: f32,
    @location(3) colour: vec3<f32>,
    @location(4) depth: f32,
};

fn spray_hash(x0: u32) -> u32 {
    var x = x0;
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    x ^= x >> 16u;
    return x;
}
fn unit(h: u32) -> f32 {
    return f32(h & 0xffffffu) / 16777216.0;
}

fn culled() -> Out {
    var o: Out;
    o.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    o.alpha = 0.0;
    return o;
}

@vertex
fn vs_main(v: In) -> Out {
    let s = v.corner.z;
    let blob = s > 79.5;
    let idx = select(s, s - 80.0, blob);
    let count = select(80.0, 3.0, blob);
    let h = spray_hash(v.seed ^ (u32(s) * 0x9e3779b9u));
    let h2 = spray_hash(h);
    let h3 = spray_hash(h2);
    let h4 = spray_hash(h3);
    let h5 = spray_hash(h4);
    let h6 = spray_hash(h5);
    let h7 = spray_hash(h6);
    let h8 = spray_hash(h7);
    let h9 = spray_hash(h8);
    let vel = v.vel.xyz;
    let speed = length(vel);
    // Fast bursts thin their drops: |v| from 1500 to 7700 units/s.
    let sfv = clamp((speed * 256.0 - 1500.0) / 6200.0, 0.0, 1.0);
    if idx + 0.5 > count * v.vel.w * select(0.55 + 0.45 * sfv, 1.0, blob) {
        return culled();
    }
    let age = spray.at.x - v.pos.w - 0.06 * unit(h9);
    let life = 2.0 * select(0.65 + 0.35 * unit(h6), 1.0, blob);
    if age < 0.0 || age >= life {
        return culled();
    }
    let hv = vel.xz;
    let lat = select(vec2<f32>(1.0, 0.0), normalize(vec2<f32>(-hv.y, hv.x)), dot(hv, hv) > 1e-8);
    let spawn = v.pos.xyz + vec3<f32>(lat.x, 0.0, lat.y) * (unit(h2) - 0.5) * 2.0 * v.more.y;
    let spd = max(speed, 3.0);
    let angle = 6.2831853 * unit(h3);
    let radius = sqrt(unit(h4));
    let cone = vec3<f32>(cos(angle), 0.0, sin(angle)) * radius;
    var v0: vec3<f32>;
    if blob {
        v0 = vel * (0.8 + 0.5 * unit(h6)) + cone * spd * 0.12 + vec3<f32>(0.0, spd * 0.75 * (0.5 + 0.5 * unit(h8)), 0.0);
    } else {
        v0 = vel * (0.6 + 0.4 * unit(h6)) + cone * spd * 0.2 + vec3<f32>(0.0, spd * 0.5 * unit(h8), 0.0);
    }
    // Drag k = 0.5 /s and gravity 32 ft/s^2.
    let k = 0.5;
    let decay = exp(-k * age);
    let carried = (1.0 - decay) / k;
    var p = spawn + v0 * carried;
    p.y -= 32.0 * (age - carried) / k;
    let water_y = v.more.x;
    if p.y < water_y && age > 0.03 {
        return culled();
    }
    let v_now = v0 * decay - vec3<f32>(0.0, 32.0 * (1.0 - decay) / k, 0.0);
    let way = normalize(p - view.eye.xyz);
    let vs = v_now - dot(v_now, way) * way;
    let sv = length(vs) * 256.0;
    let sc = v.more.z;
    // Widths and lengths in units of 1/256 ft, as the DLL sizes them.
    let w = select(12.0 * (0.8 + 0.4 * unit(h7)) * sc, 44.0 * (0.8 + 0.5 * unit(h7)) * sc, blob);
    let len = select(clamp(0.025 * sv, 2.0 * w, 2.0 * w + 520.0 * sc), clamp(0.00875 * sv, 2.0 * w, 3.0 * w), blob);
    let along = select(normalize(cross(way, vec3<f32>(1.0, 0.0, 0.0))), vs / max(length(vs), 1e-9), sv > 1e-3);
    let across = normalize(cross(along, way));
    // The quad trails the head along the screen velocity: uv.x 1 at the head, -1 at the tail.
    let at = p - along * (len / 256.0) * (1.0 - v.corner.x) * 0.5 + across * (w / 512.0) * v.corner.y;
    var o: Out;
    o.clip = view.view_proj * vec4<f32>(at, 1.0);
    o.uv = v.corner.xy;
    o.blob = select(0.0, 1.0, blob);
    o.alpha = select(0.9, 1.0, blob) * clamp((p.y - water_y) * 256.0 / 96.0, 0.0, 1.0) * clamp(age / 0.03, 0.0, 1.0);
    let light = clamp(0.22 + 1.15 * spray.at.y, 0.0, 1.0);
    o.colour = select(vec3<f32>(0.92, 0.97, 1.0), vec3<f32>(0.86, 0.94, 1.0), blob) * light;
    o.depth = view_depth(at);
    return o;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    let amb2 = spray.at.y * spray.at.y;
    var rgb: vec3<f32>;
    var a: f32;
    if in.blob > 0.5 {
        let r = length(in.uv);
        let disc = 1.0 - smoothstep(0.7, 1.0, r);
        let g = in.uv - vec2<f32>(-0.30, 0.35);
        let glint = exp(-14.0 * dot(g, g));
        rgb = clamp(in.colour * (0.85 + 0.15 * (1.0 - r)) + 0.7 * amb2 * glint, vec3<f32>(0.0), vec3<f32>(1.0));
        a = clamp(disc * (0.7 + 0.3 * glint), 0.0, 1.0);
    } else {
        let body = (1.0 - smoothstep(0.3, 1.0, abs(in.uv.y))) * (1.0 - smoothstep(0.65, 1.0, in.uv.x)) * smoothstep(-1.0, 0.15, in.uv.x);
        let core = (1.0 - abs(in.uv.y)) * smoothstep(-0.6, 0.5, in.uv.x);
        rgb = clamp(1.12 * in.colour + (0.10 + 0.9 * amb2) * core, vec3<f32>(0.0), vec3<f32>(1.0));
        a = clamp(body * (0.75 + 0.35 * core), 0.0, 1.0);
    }
    a *= in.alpha;
    // The fog fades the drops; it does not colour them.
    if view.fog.z > 0.5 {
        a *= 1.0 - smoothstep(view.fog.x, view.fog.y, in.depth);
    }
    if a < 0.003 {
        discard;
    }
    return vec4<f32>(tone(rgb), a);
}
