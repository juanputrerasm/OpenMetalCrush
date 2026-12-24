// Rain and snow falling through the air around the eye (OpenMTM2 src/render/precipitation.js; docs/VISUALS.md "Rain and
// snow"; the numbers are omc-rules `atmosphere::PRECIPITATION`), with "Volumetric weather" on. Every drop and flake is
// a place in a box of air that follows the eye: where it began (its seed, a random place in the box) plus how far it
// has fallen and blown by now, wrapped back into the box. Nothing is moved by hand each frame. Nothing falls below the
// ground (the ground map), the water or what stands over the ground (the cover map), and each particle is dimmed by the
// fog between it and the eye. CLASSIC: without the volume, the game's own sprites in a 90 ft box the CPU moves
// (weather-scene.js `fall`, billboards.js), added to the picture, or without that art plain streaks and points.
// ENCODED: the fields drawn after the lamps on the window's picture without the sRGB encoding write their colour
// encoded (three.js's `colorspace_fragment`), so they blend in the screen's encoding as on three.js's canvas.
#import omc::view::view
#import omc::atmosphere as atm

struct Field {
    // The box, feet (xyz); w the clock, seconds.
    box_size: vec4<f32>,
    // The fall and the wind (scene axes, feet a second); w the picture's height in pixels.
    fall: vec4<f32>,
    // The eye's own velocity, eased (feet a second); w the lens's focal length (projection [1][1]).
    eye_velocity: vec4<f32>,
    // x: a drop's width or a flake's size; y: a streak's length; z: opacity; w: light.
    look: vec4<f32>,
    // xy: how near the eye a particle begins to show and where it shows in full; z: the water's level (or far below);
    // w: a splash's lives a second.
    near: vec4<f32>,
    // x: the ground map's reference height; y: 1 / the world's side; z: 1 with a ground map; w: 1 with a cover map.
    ground_at: vec4<f32>,
    // rgb: the colour (linear); w: 1 where the picture is light (the lens's half floats), 0 where it is encoded.
    color: vec4<f32>,
};

@group(1) @binding(0) var<uniform> field: Field;
@group(1) @binding(1) var ground: texture_2d<f32>;
@group(1) @binding(2) var ground_sampler: sampler;
// The game's sprite sheet (CLASSIC): its cells across and down in `field.look.zw` there.
@group(1) @binding(3) var sheet: texture_2d<f32>;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
    @location(2) age: f32,
};

// The fields' colour as the picture takes it.
fn shade(c: vec3<f32>) -> vec3<f32> {
#ifdef ENCODED
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
#else
    return c;
#endif
}

// GLSL's `mod`: what WGSL's `%` is not for negatives.
fn modulo(x: vec3<f32>, y: vec3<f32>) -> vec3<f32> {
    return x - y * floor(x / y);
}

// A quad's corner for vertex `i` of six: x across (-0.5 to 0.5), y along (0 to 1 for a streak, -0.5 to 0.5 centred).
fn corner(i: u32, centred: bool) -> vec2<f32> {
    let k = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u)[i % 6u];
    let c = array<vec2<f32>, 4>(vec2<f32>(-0.5, 0.0), vec2<f32>(0.5, 0.0), vec2<f32>(0.5, 1.0), vec2<f32>(-0.5, 1.0))[k];
    if centred {
        return c - vec2<f32>(0.0, 0.5);
    }
    return c;
}

// The eye's right and up, for what faces it (three.js's view-space offsets), from the way it looks.
fn facing(dx: f32, dy: f32) -> vec3<f32> {
    let f = view.forward.xyz;
    let right = normalize(cross(f, vec3<f32>(0.0, 1.0, 0.0)) + vec3<f32>(1e-6, 0.0, 0.0));
    let up = cross(right, f);
    return right * dx + up * dy;
}

// What a falling thing meets under a point (`groundUnder`): the ground, the water, or what stands over the ground.
fn ground_under(p: vec3<f32>) -> f32 {
    var map = vec2<f32>(-1e6);
    if field.ground_at.z > 0.5 {
        map = textureSampleLevel(ground, ground_sampler, vec2<f32>(p.x, -p.z) * field.ground_at.y, 0.0).rg + field.ground_at.x;
    } else if field.ground_at.w > 0.5 {
        // No ground map: the texture holds only the coarse cover in red.
        map = vec2<f32>(-1e6, textureSampleLevel(ground, ground_sampler, vec2<f32>(p.x, -p.z) * field.ground_at.y, 0.0).r + field.ground_at.x);
    }
    var cover = -1e6;
    if field.ground_at.w > 0.5 {
        cover = map.g;
    }
    return max(max(map.r, cover), field.near.z);
}

// A particle's place: where it began, moved by `travel`, wrapped into the box around the eye (`placed`).
fn placed(seed: vec4<f32>, travel: vec3<f32>) -> vec3<f32> {
    let b = field.box_size.xyz;
    let eye = view.eye.xyz;
    let p = seed.xyz * b + travel;
    return modulo(p - eye + 0.5 * b, b) - 0.5 * b + eye;
}

// How much of a particle shows: all of it in the middle of the box, none at its edge, close to the eye or behind the
// fog (`shown`).
fn shown(p: vec3<f32>) -> f32 {
    let off = p - view.eye.xyz;
    let dist = length(off);
    let edge = 1.0 - smoothstep(0.38, 0.5, max(abs(off.x) / field.box_size.x, abs(off.z) / field.box_size.z));
    var fog = 1.0;
    if atm::on() {
        fog = exp(-atm::depth(view.eye.xyz, off / max(dist, 1e-4), dist));
    }
    return edge * smoothstep(field.near.x, field.near.y, dist) * fog;
}

// A width no thinner than a pixel at this distance, and how much fainter the particle is for having been widened.
fn widened(width: f32, dist: f32) -> vec2<f32> {
    let pixel = dist * 2.0 / (field.eye_velocity.w * field.fall.w);
    return vec2<f32>(max(width, pixel), min(1.0, width / max(pixel, 1e-5)));
}

@vertex
fn vs_rain(@builtin(vertex_index) vi: u32, @location(0) seed: vec4<f32>) -> Out {
    let q = corner(vi, false);
    let speed = 0.8 + 0.4 * seed.w;
    let fall = field.fall.xyz;
    let p = placed(seed, fall * (field.box_size.w * speed));
    // The streak: the way the drop moves past the eye, for as long as the eye blurs it.
    let past = fall * speed - field.eye_velocity.xyz;
    let pace = length(past);
    let along = past / max(pace, 1e-3);
    let len = clamp(field.look.y * pace / max(length(fall), 1e-3), field.look.y * 0.6, field.look.y * 2.4);
    let to_eye = view.eye.xyz - p;
    let dist = length(to_eye);
    let w = widened(field.look.x, dist);
    let across = normalize(cross(along, to_eye) + vec3<f32>(1e-6, 0.0, 0.0));
    // The quad runs back up the way the drop came.
    let world = p - along * (len * q.y) + across * (w.x * q.x);
    var out: Out;
    out.uv = vec2<f32>(q.x + 0.5, q.y);
    // No two drops catch the light alike: some are barely there.
    out.alpha = field.look.z * w.y * shown(p) * step(ground_under(p), p.y) * (0.35 + 0.65 * fract(seed.w * 13.7));
    out.age = 0.0;
    out.clip = view.view_proj * vec4<f32>(world, 1.0);
    return out;
}

@fragment
fn fs_rain(in: Out) -> @location(0) vec4<f32> {
    // Bright at the head, thinning to a tail; soft across.
    let across = 1.0 - abs(in.uv.x * 2.0 - 1.0);
    let along = (1.0 - in.uv.y) * (1.0 - in.uv.y) * smoothstep(0.0, 0.06, in.uv.y);
    let alpha = in.alpha * across * (0.35 + 0.65 * along);
    if alpha < 0.004 {
        discard;
    }
    return vec4<f32>(shade(field.color.rgb * field.look.w), alpha);
}

@vertex
fn vs_snow(@builtin(vertex_index) vi: u32, @location(0) seed: vec4<f32>) -> Out {
    let q = corner(vi, true);
    let t = field.box_size.w;
    let speed = 0.7 + 0.6 * seed.w;
    // A flake wanders as it falls: two slow turns of its own.
    let turn = t * (0.5 + seed.w) + seed.x * 37.0;
    let wander = vec3<f32>(sin(turn) + 0.6 * sin(turn * 2.3 + seed.z * 11.0), 0.0, cos(turn * 0.8) + 0.6 * cos(turn * 1.9 + seed.y * 13.0)) * 0.9;
    let p = placed(seed, field.fall.xyz * (t * speed) + wander);
    let dist = length(p - view.eye.xyz);
    let w = widened(field.look.x * (0.6 + 0.8 * fract(seed.w * 7.31)), dist);
    var out: Out;
    out.uv = q + 0.5;
    out.alpha = field.look.z * w.y * w.y * shown(p) * step(ground_under(p), p.y);
    out.age = 0.0;
    out.clip = view.view_proj * vec4<f32>(p + facing(q.x * w.x, q.y * w.x), 1.0);
    return out;
}

@fragment
fn fs_snow(in: Out) -> @location(0) vec4<f32> {
    let r = length(in.uv - 0.5) * 2.0;
    let alpha = in.alpha * (1.0 - smoothstep(0.35, 1.0, r));
    if alpha < 0.004 {
        discard;
    }
    return vec4<f32>(shade(field.color.rgb * field.look.w), alpha);
}

// A fresh place for each life of a splash (`scatter`).
fn scatter(seed: vec2<f32>, life: f32) -> vec2<f32> {
    return fract(sin(vec2<f32>(dot(seed + life * 0.137, vec2<f32>(127.1, 311.7)), dot(seed + life * 0.291, vec2<f32>(269.5, 183.3)))) * 43758.5453);
}

@vertex
fn vs_splash(@builtin(vertex_index) vi: u32, @location(0) seed: vec4<f32>) -> Out {
    let q = corner(vi, true);
    let clock = field.box_size.w * field.near.w * (0.7 + 0.6 * seed.w) + seed.z * 9.0;
    let life = floor(clock);
    let age = clock - life;
    let b = field.box_size.xz;
    let eye = view.eye.xyz;
    let spot = scatter(seed.xy, life) * b;
    var p = vec3<f32>(spot.x, 0.0, spot.y);
    let xz = p.xz - eye.xz + 0.5 * b;
    p = vec3<f32>(xz.x - b.x * floor(xz.x / b.x), 0.0, xz.y - b.y * floor(xz.y / b.y));
    p = vec3<f32>(p.x - 0.5 * b.x + eye.x, 0.0, p.z - 0.5 * b.y + eye.z);
    p.y = ground_under(p) + 0.08;
    let off = p - eye;
    let dist = length(off);
    let edge = 1.0 - smoothstep(0.36, 0.5, max(abs(off.x) / b.x, abs(off.z) / b.y));
    // A crown that opens as it fades, facing the eye.
    let size = field.look.x * (0.6 + 0.8 * age);
    var fog = 1.0;
    if atm::on() {
        fog = exp(-atm::depth(eye, off / max(dist, 1e-4), dist));
    }
    var out: Out;
    out.uv = q + 0.5;
    out.alpha = field.look.z * edge * smoothstep(2.0, 6.0, dist) * fog;
    out.age = age;
    out.clip = view.view_proj * vec4<f32>(p + facing(q.x * size, (q.y + 0.3) * size), 1.0);
    return out;
}

@fragment
fn fs_splash(in: Out) -> @location(0) vec4<f32> {
    // A drop bursting: a soft fleck that leaps and thins.
    let p = (in.uv - 0.5) * 2.0;
    let y = p.y - 0.25 * in.age;
    let fleck = exp(-(p.x * p.x * 14.0 + y * y * 5.0)) * (1.0 - in.age);
    let alpha = in.alpha * (1.0 - in.age) * fleck;
    if alpha < 0.004 {
        discard;
    }
    return vec4<f32>(shade(field.color.rgb * field.look.w), alpha);
}

// The game's sprites (weather-scene.js with the effect art, billboards.js): `pos` in the scene, `size` in feet, the
// sheet's `cell`, the brightness `light`; facing the eye, added to the picture.
struct Sprite {
    @location(0) pos: vec4<f32>,
    @location(1) size_cell: vec4<f32>,
};

@vertex
fn vs_classic(@builtin(vertex_index) vi: u32, s: Sprite) -> Out {
    let q = corner(vi, true);
    let grid = field.look.zw;
    let cell = s.size_cell.z;
    let c = vec2<f32>(cell - grid.x * floor(cell / grid.x), floor(cell / grid.x));
    var out: Out;
    // three.js's PlaneGeometry: uv y up, flipped to the sheet's rows from the top.
    out.uv = (c + vec2<f32>(q.x + 0.5, 0.5 - q.y)) / grid;
    out.alpha = s.size_cell.w * step(ground_under(s.pos.xyz), s.pos.y);
    out.age = 0.0;
    out.clip = view.view_proj * vec4<f32>(s.pos.xyz + facing(q.x * s.size_cell.x, q.y * s.size_cell.y), 1.0);
    return out;
}

@fragment
fn fs_classic(in: Out) -> @location(0) vec4<f32> {
    var c = textureSample(sheet, ground_sampler, in.uv).rgb * field.color.rgb * in.alpha;
    // The sprites are added in the screen's encoding (a ShaderMaterial writes its colour as it is): on an encoded
    // picture their light, as the encoding reads it, is added.
    if field.color.w < 0.5 {
        c = select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
    }
    return vec4<f32>(c, 1.0);
}

// Without the game's art, rain as streaks (weather-scene.js `LineSegments`): from the drop up 3.2 ft and back against the
// wind, a blue grey at 0.45.
@vertex
fn vs_line(@builtin(vertex_index) vi: u32, s: Sprite) -> Out {
    var out: Out;
    var p = s.pos.xyz;
    let visible = step(ground_under(p), p.y);
    if vi % 2u == 1u {
        p += vec3<f32>(-12.0 * 0.05, 3.2, 0.0);
    }
    out.uv = vec2<f32>(0.0);
    out.alpha = visible;
    out.age = 0.0;
    out.clip = view.view_proj * vec4<f32>(p, 1.0);
    return out;
}

@fragment
fn fs_plain(in: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(field.color.rgb, field.near.w * in.alpha);
}

// And snow as points (`PointsMaterial` with a soft round sprite): a square facing the eye, as three.js sizes a point.
@vertex
fn vs_point(@builtin(vertex_index) vi: u32, s: Sprite) -> Out {
    let q = corner(vi, true);
    var out: Out;
    out.uv = q + 0.5;
    out.alpha = step(ground_under(s.pos.xyz), s.pos.y);
    out.age = 0.0;
    out.clip = view.view_proj * vec4<f32>(s.pos.xyz + facing(q.x * s.size_cell.x, q.y * s.size_cell.y), 1.0);
    return out;
}

@fragment
fn fs_point(in: Out) -> @location(0) vec4<f32> {
    // The sprite's radial gradient: opaque at the middle, nothing at the edge.
    let a = max(0.0, 1.0 - length(in.uv - 0.5) * 2.0);
    if a < 0.004 || in.alpha < 0.004 {
        discard;
    }
    return vec4<f32>(field.color.rgb, a * in.alpha);
}
