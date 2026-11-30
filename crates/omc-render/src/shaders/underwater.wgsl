// What fills the water about the eye while it is under the level's water with "Reflective water" (OpenMTM2
// src/render/underwater.js; game/water.js `UNDERWATER_LOOK`): motes of silt in a box about the eye, drifting with the
// water and swaying, lit as the water about them, fading out toward the box's edge; and by day the sun's shafts down
// through the waves, slanting as the surface bends the light, fading with depth, brightening and dimming as the waves
// gather and spread it. Both go with the eye and come round on the far side as it moves. three.js draws the motes as
// points; here each is a quad facing the eye, as wide as the point would be.
#import omc::view::view

struct Under {
    // The water's level (scene y), seconds, the picture's height in pixels, how far under the eye is (0 to 1).
    at: vec4<f32>,
    // The motes' colour; the shafts' light; the way the sunlight runs down through the water; x: the projection's
    // vertical scale (1 / tan of half the field of view).
    tone: vec4<f32>,
    light: vec4<f32>,
    way: vec4<f32>,
    lens: vec4<f32>,
};

@group(1) @binding(0) var<uniform> under: Under;

// UNDERWATER_LOOK.
const MOTE_BOX_FT: f32 = 56.0;
const DRIFT_FT_S: f32 = 0.3;
const MOTE_GONE_FT: f32 = 26.0;
const SHAFT_BOX_FT: f32 = 110.0;
const SHAFT_REACH_FT: f32 = 48.0;
const SHAFT_FADE_FT: f32 = 14.0;

fn wrap(v: vec3<f32>, m: f32) -> vec3<f32> {
    return v - m * floor(v / m);
}

struct MoteOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) shown: f32,
};

// A mote: where in the box (0 to 1 each way) and how wide (feet), a quad's corner of it.
@vertex
fn vs_mote(@location(0) mote: vec4<f32>, @builtin(vertex_index) vi: u32) -> MoteOut {
    let corner = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u)) * 2.0 - 1.0;
    let seed = fract(mote.x * 7.13 + mote.y * 3.71 + mote.z * 5.17);
    let t = under.at.y;
    let sway = vec3<f32>(sin(t * 0.7 + seed * 40.0), sin(t * 0.5 + seed * 23.0) * 0.6, cos(t * 0.6 + seed * 31.0)) * 0.4;
    let at = mote.xyz * MOTE_BOX_FT + vec3<f32>(1.0, 0.15, 0.6) * DRIFT_FT_S * t + sway;
    let eye = view.eye.xyz;
    let centre = eye + wrap(at - eye, MOTE_BOX_FT) - MOTE_BOX_FT / 2.0;
    let away = max(length(centre - eye), 0.1);
    // As wide as it is, and never under a pixel and a half: fainter instead.
    let pixels = mote.w * under.lens.x * under.at.z * 0.5 / away;
    let wide = max(pixels, 1.5) / max(pixels, 1e-4) * mote.w;
    let forward = normalize(centre - eye);
    var right = cross(forward, vec3<f32>(0.0, 1.0, 0.0));
    right = select(vec3<f32>(1.0, 0.0, 0.0), normalize(right), length(right) > 1e-4);
    let up = cross(right, forward);
    let world = centre + (right * corner.x + up * corner.y) * (wide * 0.5);
    var o: MoteOut;
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    o.corner = corner * 0.5;
    o.shown = under.at.w * step(centre.y, under.at.x) * (1.0 - smoothstep(MOTE_GONE_FT * 0.5, MOTE_GONE_FT, away)) * min(1.0, pixels / 1.5);
    return o;
}

@fragment
fn fs_mote(in: MoteOut) -> @location(0) vec4<f32> {
    let round_ = 1.0 - smoothstep(0.2, 0.5, length(in.corner));
    let alpha = in.shown * round_ * 0.75;
    if alpha < 0.004 {
        discard;
    }
    // Premultiplied over what is behind (One, OneMinusSrcAlpha).
    return vec4<f32>(under.tone.rgb * alpha, alpha);
}

struct ShaftOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) down: f32,
    @location(2) away: f32,
    @location(3) @interpolate(flat) phase: f32,
};

// A shaft: where in the square (0 to 1 each way), how wide (feet), and a phase of its own; a quad's corner of it.
@vertex
fn vs_shaft(@location(0) shaft: vec4<f32>, @builtin(vertex_index) vi: u32) -> ShaftOut {
    let p = vec2<f32>(f32(vi & 1u) - 0.5, f32((vi >> 1u) & 1u));
    let eye = view.eye.xyz;
    let corner = shaft.xy * SHAFT_BOX_FT;
    let top = eye.xz + (corner - eye.xz - SHAFT_BOX_FT * floor((corner - eye.xz) / SHAFT_BOX_FT)) - SHAFT_BOX_FT / 2.0;
    let down = p.y * SHAFT_REACH_FT;
    let axis = vec3<f32>(top.x, under.at.x, top.y) + under.way.xyz * down;
    var across = cross(under.way.xyz, eye - axis);
    let wide = length(across);
    across = select(vec3<f32>(1.0, 0.0, 0.0), across / wide, wide > 1e-4);
    let world = axis + across * (p.x * shaft.z);
    var o: ShaftOut;
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    o.at = vec2<f32>(p.x * 2.0, p.y);
    o.down = down;
    o.away = length(world - eye);
    o.phase = shaft.w;
    return o;
}

@fragment
fn fs_shaft(in: ShaftOut) -> @location(0) vec4<f32> {
    let t = under.at.y;
    let across = 1.0 - in.at.x * in.at.x;
    let waves = 0.55 + 0.45 * sin(t * (0.9 + in.phase * 0.6) + in.phase * 6.2832) * sin(t * 0.37 + in.phase * 17.0);
    let strength = across * across * smoothstep(0.0, 2.0, in.down) * exp(-in.down / SHAFT_FADE_FT)
        * (1.0 - smoothstep(SHAFT_BOX_FT * 0.25, SHAFT_BOX_FT * 0.5, in.away)) * waves;
    if strength < 0.002 {
        discard;
    }
    // Light, added to what is behind it.
    return vec4<f32>(under.light.rgb * strength, 1.0);
}
