// The port's own particles, with "Rich particles" (OpenMTM2 src/render/particles.js `PUFF_VERTEX`, `PUFF_FRAGMENT`,
// `STREAK_VERTEX`, `STREAK_FRAGMENT`; src/render/over-scene.js `DEPTH`, `UPSIZE`): puffs are soft lumpy balls worked
// out exactly along each line of sight, streaks small hard things drawn out along their way. Group 0 is the world's view
// (the fog, the light, the curve); group 1 the particles' own.
//
// Defines: SOFT, a puff reads the scene's depth and stops where the scene stands in it (through the lens), else its
// square is hidden by what stands in front of it; LINEAR_OUT, the picture is light in half floats (the lens), else it is
// encoded and blended as such (three.js's canvas); DEPTH_MS, the scene's depth has several samples a point.
#import omc::view::{view, view_depth, air_shadow}
#import omc::light::{sun_on_dust, ambient_light, tone}

struct Over {
    // x, y: the picture drawn into, in points; z: how many of the scene's points one of it is across; w: the puffs' clock.
    size: vec4<f32>,
    // xyz: how fast the eye moves (scene feet a second); w: the picture's height in points, for a streak's pixel.
    eye_velocity: vec4<f32>,
    // The camera's right, up and back (scene axes).
    right: vec4<f32>,
    up: vec4<f32>,
    back: vec4<f32>,
    // The projection: x its [0][0], y its [1][1], z its [2][2], w its [3][2] (depth 0 at the near plane, 1 at the far).
    lens: vec4<f32>,
};

@group(1) @binding(0) var<uniform> over: Over;
@group(1) @binding(1) var puff_noise: texture_3d<f32>;
@group(1) @binding(2) var noise_sampler: sampler;
#ifdef DEPTH_MS
@group(1) @binding(3) var scene_depth: texture_depth_multisampled_2d;
#else
@group(1) @binding(3) var scene_depth: texture_depth_2d;
#endif
@group(1) @binding(4) var small: texture_2d<f32>;
@group(1) @binding(5) var small_sampler: sampler;

// The noise inside a puff repeats every this many feet.
const NOISE_FT: f32 = 26.0;

fn near_plane() -> f32 {
    return over.lens.w / over.lens.z;
}

// How far ahead the scene is at a depth, feet; the sky far beyond anything.
fn ahead(depth: f32) -> f32 {
    if depth >= 1.0 {
        return 1.0e6;
    }
    return over.lens.w / (depth + over.lens.z);
}

// The scene's depth at a point of the scene's picture.
fn scene_depth_at(p: vec2<i32>) -> f32 {
    let size = vec2<i32>(textureDimensions(scene_depth));
    let at = clamp(p, vec2<i32>(0), size - 1);
    return textureLoad(scene_depth, at, 0);
}

// The fog between the eye and a point `depth` ahead (view.wgsl `fog_mix`'s): its colour and how much it hides.
fn veil(depth: f32) -> vec4<f32> {
    let f = clamp((depth - view.fog.x) / max(view.fog.y - view.fog.x, 1e-3), 0.0, 1.0) * view.fog.z;
    return vec4<f32>(view.fog_color.rgb, f);
}

// Linear light to the picture's own: encoded for the screen, as three.js's `colorspace_fragment` writes a canvas.
fn encode(c: vec3<f32>) -> vec3<f32> {
#ifdef LINEAR_OUT
    return c;
#else
    let x = max(c, vec3<f32>(0.0));
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
#endif
}

fn corner_of(i: u32) -> vec2<f32> {
    // Two triangles of a square from -0.5 to 0.5.
    var c = array<vec2<f32>, 6>(vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, -0.5), vec2<f32>(0.5, 0.5), vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, 0.5), vec2<f32>(-0.5, 0.5));
    return c[i];
}

struct PuffIn {
    // Its middle (scene axes) and radius, feet.
    @location(0) place: vec4<f32>,
    // Its height over its width, how much it hides, how far through its life, how far its middle is over the ground.
    @location(1) look: vec4<f32>,
    @location(2) hue: vec4<f32>,
    // The way up off the ground under it.
    @location(3) ground: vec4<f32>,
    // How far it has been carried since it was thrown.
    @location(4) drift: vec4<f32>,
};

struct PuffOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ray: vec3<f32>,
    @location(1) place: vec4<f32>,
    @location(2) look: vec4<f32>,
    @location(3) hue: vec3<f32>,
    @location(4) ground: vec3<f32>,
    @location(5) drift: vec3<f32>,
    @location(6) veil: vec4<f32>,
    // How much of the sun reaches it past the scene (the cascades), the same over the whole puff.
    @location(7) sunlit: f32,
};

// How much of the sun reaches a puff past the scene, an OpenMetalCrush addition: read at its middle and at four points
// half its radius out across the picture, so a puff on a shadow's edge is part lit. `up` is the way off the ground
// under it and `height` how far its middle is over it: a point is kept over the ground, whose own shadow is under it.
fn puff_sunlit(middle: vec3<f32>, radius: f32, up: vec3<f32>, height: f32) -> f32 {
    let depth = view_depth(middle);
    let r = over.right.xyz * radius * 0.5;
    let u = over.up.xyz * radius * 0.5;
    var out = array<vec3<f32>, 5>(vec3<f32>(0.0), r, -r, u, -u);
    var lit = 0.0;
    for (var k = 0; k < 5; k++) {
        let over_ground = height + dot(up, out[k]);
        let at = middle + out[k] + up * max(PUFF_CLEAR_FT - over_ground, 0.0);
        lit += air_shadow(at, depth) * select(1.0, 2.0, k == 0);
    }
    return lit / 6.0;
}

// How far over the ground a puff's sun is read, at the least, feet.
const PUFF_CLEAR_FT: f32 = 1.0;

@vertex
fn vs_puff(@builtin(vertex_index) vi: u32, p: PuffIn) -> PuffOut {
    let pos = corner_of(vi);
    let middle = p.place.xyz;
    let radius = p.place.w;
    let eye = view.eye.xyz;
    let to_eye = eye - middle;
    let dist = length(to_eye);
    let near = near_plane();
    var corner: vec3<f32>;
    if dist - radius > near * 3.0 {
        // Across the way to the eye at its near side, as wide as it looks from there.
        let way = to_eye / dist;
        var side = cross(vec3<f32>(0.0, 1.0, 0.0), way);
        side = select(over.right.xyz, normalize(side), dot(side, side) > 1e-6);
        let up = cross(way, side);
        let reach = (dist - radius) * radius / sqrt(dist * dist - radius * radius) * 1.02;
        corner = middle + way * radius + (side * pos.x + up * pos.y) * 2.0 * reach;
    } else {
        // The eye is in it, or nearly: over the whole picture, just past the near plane.
        let d = near * 1.5;
        corner = eye - over.back.xyz * d + over.right.xyz * (pos.x * 2.2 * d / over.lens.x) + over.up.xyz * (pos.y * 2.2 * d / over.lens.y);
    }
    var o: PuffOut;
    o.ray = corner - eye;
    o.place = p.place;
    o.look = p.look;
    o.hue = p.hue.rgb;
    o.ground = p.ground.xyz;
    o.drift = p.drift.xyz;
    o.veil = veil(dot(middle - eye, view.forward.xyz));
    o.sunlit = puff_sunlit(middle, radius, p.ground.xyz, p.look.w);
    o.clip = view.view_proj * vec4<f32>(corner, 1.0);
    return o;
}

@fragment
fn fs_puff(i: PuffOut) -> @location(0) vec4<f32> {
    let way = normalize(i.ray);
    let cam = view.eye.xyz;
    let eye = cam - i.place.xyz;
    let radius = i.place.w;
    // In its own measure, where it is a ball of radius 1.
    let stretch = vec3<f32>(1.0, 1.0 / i.look.x, 1.0) / radius;
    let e = eye * stretch;
    let w = way * stretch;
    let a = dot(w, w);
    let b = dot(e, w) / a;
    // How near the way passes its middle, and how far either side of there it is in it.
    let closest = e - w * b;
    let q = dot(closest, closest);
    if q >= 1.0 {
        discard;
    }
    let h = sqrt((1.0 - q) / a);
    var t0 = max(-b - h, 0.0);
    var t1 = -b + h;
    // Not under the ground under it.
    let above = dot(i.ground, eye) + i.look.w;
    let climb = dot(i.ground, way);
    if climb < 0.0 {
        t1 = min(t1, -above / climb);
    } else if above < 0.0 {
        t0 = max(t0, -above / climb);
    }
#ifdef SOFT
    // Not past what the scene has there.
    let depth = scene_depth_at(vec2<i32>(i.clip.xy * over.size.z));
    if depth < 1.0 {
        let forward = -over.back.xyz;
        t1 = min(t1, ahead(depth) / max(dot(way, forward), 1e-3));
    }
#endif
    if t1 <= t0 {
        discard;
    }
    // How much of it the way passes: 1 - r squared summed along the way, as a share of the most.
    let s0 = t0 + b;
    let s1 = t1 + b;
    let through = ((1.0 - q) * (s1 - s0) - a * (s1 * s1 * s1 - s0 * s0 * s0) / 3.0) / (1.3333 * radius);
    // Lumpy inside, the lumps carried with it and boiling slowly; eaten away from its thin rim as it ages.
    let boil = vec3<f32>(0.0, over.size.w * 0.3, 0.0);
    let n1 = textureSampleLevel(puff_noise, noise_sampler, (cam + way * mix(t0, t1, 0.3) - i.drift - boil) / NOISE_FT, 0.0).rg;
    let n2 = textureSampleLevel(puff_noise, noise_sampler, (cam + way * mix(t0, t1, 0.7) - i.drift + boil) / NOISE_FT, 0.0).rg;
    let lumps = clamp(0.5 + 2.4 * ((n1.r - 0.5) * 0.4 + (n1.g - 0.5) * 0.2 + (n2.r - 0.5) * 0.25 + (n2.g - 0.5) * 0.15), 0.0, 1.0);
    let gone = 0.06 + 0.4 * i.look.z * i.look.z;
    let thick = max(through * (0.2 + 1.6 * lumps) - gone * (1.0 - through) * (1.5 - lumps), 0.0);
    let alpha = i.look.y * (1.0 - exp(-3.0 * thick)) * 1.05;
    if alpha < 0.003 {
        discard;
    }
    // Lit from the sky above and the ground below by how high it is over the ground, alike for every puff.
    let inside = eye + way * mix(t0, t1, 0.35);
    let high = dot(i.ground, inside) + i.look.w;
    let sky = ambient_light(vec3<f32>(0.0, 1.0, 0.0)) / 3.14159265;
    let below = ambient_light(vec3<f32>(0.0, -1.0, 0.0)) / 3.14159265;
    var light = mix(below, sky, clamp(0.5 + high / 10.0, 0.0, 1.0));
    // The sun: what of it the scene and the puff let through to there, and how much of that the dust throws toward the
    // eye (Henyey and Greenstein's, g = 0.35).
    let sun_way = view.sun.xyz;
    let si = inside * stretch;
    let s = sun_way * stretch;
    let sa = dot(s, s);
    let sb = dot(si, s) / sa;
    let sunward = -sb + sqrt(max(sb * sb - (dot(si, si) - 1.0) / sa, 0.0));
    let shade = exp(-2.5 * i.look.y * sunward / radius);
    let phase = 0.8775 / pow(1.1225 - 0.7 * dot(way, sun_way), 1.5);
    light += sun_on_dust() / 3.14159265 * i.sunlit * (0.3 + 0.7 * shade) * (0.4 + 0.6 * phase);
    let lit = encode(tone(i.hue * light));
    let fogged = mix(lit, encode(i.veil.rgb), i.veil.a);
    return vec4<f32>(fogged, min(alpha, 1.0));
}

struct StreakIn {
    // Its head (scene axes) and width, feet.
    @location(0) place: vec4<f32>,
    // Its velocity (scene axes, ft/s) and how long a time of its flight it is drawn out over.
    @location(1) way: vec4<f32>,
    @location(2) hue: vec4<f32>,
    // x: 1 where it is its own light, -1 for a bubble.
    @location(3) glow: vec4<f32>,
};

struct StreakOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) hue: vec4<f32>,
    @location(2) glow: f32,
    @location(3) long: f32,
    @location(4) veil: vec4<f32>,
};

@vertex
fn vs_streak(@builtin(vertex_index) vi: u32, s: StreakIn) -> StreakOut {
    let c = corner_of(vi);
    // The streak's quad runs from 0 at its head to 1 at its tail.
    let pos = vec2<f32>(c.x, c.y + 0.5);
    let trail = (s.way.xyz - over.eye_velocity.xyz) * s.way.w;
    let len = length(trail);
    let to_eye = view.eye.xyz - s.place.xyz;
    let dist = length(to_eye);
    // No thinner than a pixel: fainter instead.
    let pixel = dist * 2.0 / (over.lens.y * over.eye_velocity.w);
    let width = max(s.place.w, pixel);
    let along = select(vec3<f32>(0.0, 1.0, 0.0), trail / len, len > 1e-4);
    var across = cross(along, to_eye);
    let wide = length(across);
    across = select(vec3<f32>(1.0, 0.0, 0.0), across / wide, wide > 1e-5);
    // From half a width ahead of its head back along the way it came.
    let world = s.place.xyz + along * (width * 0.5 - pos.y * (len + width)) + across * (pos.x * width);
    var o: StreakOut;
    o.at = vec2<f32>(pos.x * 2.0, pos.y);
    o.long = len / (len + width);
    o.hue = vec4<f32>(s.hue.rgb, s.hue.a * min(1.0, s.place.w / max(pixel, 1e-5)));
    o.glow = s.glow.x;
    o.veil = veil(dot(world - view.eye.xyz, view.forward.xyz));
    o.clip = view.view_proj * vec4<f32>(world, 1.0);
    return o;
}

@fragment
fn fs_streak(i: StreakOut) -> @location(0) vec4<f32> {
    let glow = max(i.glow, 0.0);
    let bubble = step(i.glow, -0.5);
    // Where in its fleck this point is, the top up.
    let disc = vec2<f32>(i.at.x, i.at.y * 2.0 - 1.0);
    let out_ = length(disc);
    // A short one is a round fleck; a long one a streak, bright at its head and thinning to its tail.
    var fleck = 1.0 - smoothstep(0.45, 1.0, out_);
    // A bubble: a bright rim about a clearer middle, and a spark where its skin faces the light.
    let spark = 1.0 - smoothstep(0.0, 0.3, length(disc - vec2<f32>(-0.3, -0.35)));
    let skin = smoothstep(0.4, 0.78, out_) * (1.0 - smoothstep(0.8, 1.0, out_)) + 0.18 * (1.0 - smoothstep(0.8, 1.0, out_));
    fleck = mix(fleck, min(1.0, skin + spark), bubble);
    let tail = max(1.0 - i.at.x * i.at.x, 0.0) * pow(clamp(1.0 - i.at.y, 0.0, 1.0), 1.5) * smoothstep(0.0, 0.07, i.at.y);
    let alpha = i.hue.a * mix(fleck, tail, i.long);
    if alpha < 0.004 {
        discard;
    }
    // Lit from above, as something small in the open air is; a bubble's spark brighter.
    let above = (ambient_light(vec3<f32>(0.0, 1.0, 0.0)) + sun_on_dust()) / 3.14159265;
    let color = i.hue.rgb * mix(above, vec3<f32>(1.0), glow) * (1.0 + bubble * spark);
    var c = encode(tone(color));
    // Fog veils what is lit and dims what is its own light.
    c = mix(mix(c, encode(i.veil.rgb), i.veil.a), c * (1.0 - i.veil.a), glow);
    // Its own light is added to the picture; the rest lies over it.
    return vec4<f32>(c * alpha, alpha * (1.0 - glow));
}

struct Quad {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_quad(@builtin(vertex_index) i: u32) -> Quad {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var q: Quad;
    q.clip = vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    q.uv = p;
    return q;
}

// The scene's depth into the small picture's own (over-scene.js `DEPTH`): each point takes the scene's at its middle.
@fragment
fn fs_depth(q: Quad) -> @builtin(frag_depth) f32 {
    return scene_depth_at(vec2<i32>(q.clip.xy * over.size.z));
}

// The small picture of heavy puffs back to the picture's size, by the scene's depth (over-scene.js `UPSIZE`): a point
// whose four nearest small points saw about what it sees blends them; one on an outline takes the small point whose
// depth is nearest its own. Drawn in the scene's pass, whose uniform slot holds the scene's picture size (`over.size.xy`,
// z 1): both pictures are read by where a point is across the picture (0 to 1), as over-scene.js reads `vUv`, so the
// small picture covers the whole picture whatever its rounding.
@fragment
fn fs_upsize(q: Quad) -> @location(0) vec4<f32> {
    let small_size = vec2<f32>(textureDimensions(small));
    let full_size = over.size.xy;
    let full = q.clip.xy;
    let here = ahead(scene_depth_at(vec2<i32>(full)));
    let uv = full / full_size;
    let corner = floor(uv * small_size - 0.5) + 0.5;
    var best = corner / small_size;
    var nearest = 1.0e9;
    var worst = 0.0;
    for (var k = 0; k < 4; k++) {
        let at = (corner + vec2<f32>(f32(k % 2), f32(k / 2))) / small_size;
        let off = abs(ahead(scene_depth_at(vec2<i32>(at * full_size))) - here) / here;
        worst = max(worst, off);
        if off < nearest {
            nearest = off;
            best = at;
        }
    }
    return textureSampleLevel(small, small_sampler, select(best, uv, worst < 0.1), 0.0);
}
