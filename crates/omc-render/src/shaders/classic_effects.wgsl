// What the trucks throw up and leave behind with "Rich particles" off, as OpenMTM2 draws it (src/render/tire-effects.js
// `PUFF_VERTEX`, `PUFF_FRAGMENT`, the tracks' material and its `classic-tracks` hook, the sparks' and the drops'
// `PointsMaterial`): the game's twelve-frame puff sprites facing the camera, the flat tread ribbons that fade over the end
// of their 70 s, and plain points for sparks and drops. A pass of their own after the lamps, blended as three.js blends
// on its canvas.
#import omc::view::{view, fog_mix, view_depth, air_shadow}
#import omc::light::{sun_on_dust, ambient_light}

struct Classic {
    // x: the tracks' clock (s); y: their life (s); z: the end of it they fade over (s); w: the puffs' brightness.
    clock: vec4<f32>,
    // The camera's right and up (scene axes); w of `right`: 1 where the puffs take the scene's light (Natural light);
    // w of `up`: the picture's height over its width.
    right: vec4<f32>,
    up: vec4<f32>,
};

@group(1) @binding(0) var<uniform> fx: Classic;
@group(1) @binding(1) var frames: texture_2d_array<f32>;
@group(1) @binding(2) var tread: texture_2d<f32>;
@group(1) @binding(3) var art_sampler: sampler;

// Light into the picture as three.js writes its canvas: encoded, the blending then in gamma space (glow.wgsl's way);
// light itself into the lens's half floats (LINEAR_OUT).
fn encode(c: vec3<f32>) -> vec3<f32> {
#ifdef LINEAR_OUT
    return c;
#else
    let x = max(c, vec3<f32>(0.0));
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
#endif
}

fn corner_of(i: u32) -> vec2<f32> {
    var c = array<vec2<f32>, 6>(vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, -0.5), vec2<f32>(0.5, 0.5), vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, 0.5), vec2<f32>(-0.5, 0.5));
    return c[i];
}

struct PuffOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) layer: u32,
    @location(2) depth: f32,
    @location(3) light: vec3<f32>,
};

// Rec. 709's weights: a light's brightness.
const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

// A puff's light at `at` (its middle `middle`, view depth `depth`), an OpenMetalCrush addition. Without Natural light
// the game's own: its brightness alone. With it, the scene's light there as a share of the same in the open, so a puff
// in the sun stays as bright as the game draws it while one in a shadow dims and one at dusk takes the sun's colour:
// the sky's and the ground's light, and the sun's as much of it as the scene lets through (half at the middle, half
// at the corner).
fn puff_light(middle: vec3<f32>, at: vec3<f32>, depth: f32) -> vec3<f32> {
    if fx.right.w < 0.5 {
        return vec3<f32>(fx.clock.w);
    }
    let sunlit = 0.5 * (air_shadow(middle, depth) + air_shadow(at, depth));
    let air = mix(ambient_light(vec3<f32>(0.0, -1.0, 0.0)), ambient_light(vec3<f32>(0.0, 1.0, 0.0)), 0.75);
    let sun = sun_on_dust();
    let open = air + sun;
    return fx.clock.w * min((air + sun * sunlit) / max(dot(open, LUMA), 1e-4), vec3<f32>(1.5));
}

// A puff (`iPlace`: its middle, scene axes, and its side, feet; `iLayer` its frame): a square facing the camera.
@vertex
fn vs_puff(@builtin(vertex_index) vi: u32, @location(0) place: vec4<f32>, @location(1) layer: vec4<u32>) -> PuffOut {
    let p = corner_of(vi);
    let world = place.xyz + (fx.right.xyz * p.x + fx.up.xyz * p.y) * place.w;
    var o: PuffOut;
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    // three.js's sprite puts the picture's first row at the bottom.
    o.uv = vec2<f32>(p.x + 0.5, p.y + 0.5);
    o.layer = layer.x;
    o.depth = view_depth(place.xyz);
    o.light = puff_light(place.xyz, place.xyz + (fx.right.xyz * p.x + fx.up.xyz * p.y) * place.w * 0.5, o.depth);
    return o;
}

@fragment
fn fs_puff(i: PuffOut) -> @location(0) vec4<f32> {
    let t = textureSample(frames, art_sampler, i.uv, i.layer);
    // The sprite's colour times its light, at 0.7 of the frame's own opacity.
    let c = vec4<f32>(t.rgb * i.light, 0.7 * t.a);
    return vec4<f32>(encode(fog_mix(c.rgb, i.depth)), c.a);
}

struct TrackOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) shown: f32,
    @location(2) depth: f32,
};

// A tread ribbon's point: where it is (scene axes), along and across the tread, when its quad was laid.
@vertex
fn vs_track(@location(0) pos: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) born: f32) -> TrackOut {
    var o: TrackOut;
    o.clip = view.view_proj * vec4<f32>(pos, 1.0);
    o.uv = uv;
    // Full, then fading to nothing at its end (game/tire-effects.js `trackOpacity`).
    o.shown = clamp((fx.clock.y - (fx.clock.x - born)) / fx.clock.z, 0.0, 1.0);
    o.depth = view_depth(pos);
    return o;
}

@fragment
fn fs_track(i: TrackOut) -> @location(0) vec4<f32> {
    let t = textureSample(tread, art_sampler, i.uv);
    return vec4<f32>(encode(fog_mix(t.rgb, i.depth)), t.a * i.shown);
}

struct PointOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) depth: f32,
};

// A spark or a drop (`PointsMaterial` with `sizeAttenuation`): a square of `size` feet seen at its distance, its colour
// and opacity; w of `place` its size.
@vertex
fn vs_point(@builtin(vertex_index) vi: u32, @location(0) place: vec4<f32>, @location(1) color: vec4<f32>) -> PointOut {
    let p = corner_of(vi);
    var o: PointOut;
    let centre = view.view_proj * vec4<f32>(place.xyz, 1.0);
    // gl_PointSize = size * (height / 2) / -mvPosition.z points: in clip space `size` tall whatever the distance, and
    // as many points wide (the picture's height over its width).
    o.clip = centre + vec4<f32>(p.x * place.w * fx.up.w, p.y * place.w, 0.0, 0.0);
    o.color = color;
    o.depth = view_depth(place.xyz);
    return o;
}

@fragment
fn fs_drop(i: PointOut) -> @location(0) vec4<f32> {
    return vec4<f32>(encode(fog_mix(i.color.rgb, i.depth)), i.color.a);
}

// A spark is added to the picture, its own light, the fog not dimming it (as the game's light always showed).
@fragment
fn fs_spark(i: PointOut) -> @location(0) vec4<f32> {
    return vec4<f32>(encode(i.color.rgb), 1.0);
}
