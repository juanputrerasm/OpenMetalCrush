// The fog as a volume (OpenMTM2 src/render/atmosphere.js, COMMON; docs/VISUALS.md "Fog"; the numbers are omc-rules
// `atmosphere`). A layer on the land: it lies on a floor that is a map of the world (fog_floor), is full up to a deck
// over that floor and thins above it, and a fragment is fogged by how much of it lies along the line from the eye. That
// line is cut in slices, short near the eye and long far off; each is as thick as the layer is over its length where
// its middle lies (summed in closed form) and as the fog's banks make it there, and each hides what is behind it.
// Foggy's top is followed step by step where a line passes through its billows. The state is one uniform every
// material reads (`Atmos`, set once a frame by atmosphere.rs); its fields are atmosphere.js's STATE, group for group.
// Functions take the eye where three.js's chunks read `cameraPosition`, so the frame's pass (fog_state.wgsl) and the
// world's materials share them.
#define_import_path omc::atmosphere

struct Atmos {
    // atmosphere.js STATE, nine groups of four:
    //   0 on (1) or off (0), thickness in the deck per foot, 1 / scale height, the height of the layer's top where the eye is
    //   1 where the far fade starts, where it ends (feet), drift 0 to 1, seconds
    //   2 the way to the sun (scene axes), glow 0 to 1
    //   3 the glow's colour, the sky's depth overhead
    //   4 the fog's colour (linear), how many slices the line of sight is cut in
    //   5 the wind (x, z feet per second), the banks' noise's scale per foot, the deck's height over the floor (feet)
    //   6 how far from the eye the banks are told apart (feet), steps through the billows, how lit the top is, how far
    //     its light reaches in (feet)
    //   7 the billows' height (feet), their noise's scale per foot, how steeply the sun's light climbs, whether the far
    //     fade dissolves the world into the track's backdrop
    //   8 the top's shape: cap, cap feet, crisp feet, wisps
    s: array<vec4<f32>, 9>,
    // The picture of the fog along every way (fog-state.js `mtmFogStateView`, `mtmFogStateEye`): what turns a way in the
    // world into its place on that picture (the eye's turn and lens, unshifted), and where the eye was, w 1 while the
    // picture may be read.
    state_view: mat4x4<f32>,
    state_eye: vec4<f32>,
    // The frame's pass: from a point of the picture to the world (`uFromView`).
    from_view: mat4x4<f32>,
    // xy: a band of the picture, texels (`uBand`); zw: the picture's texture, texels (it may be larger than three bands).
    band: vec4<f32>,
    // With the volume off (the dark weathers), the darkness over a track's backdrop: its colour and share
    // (track-scene.js `backdropVeil`, weather-scene.js `veilBackdrop`).
    backdrop_veil: vec4<f32>,
    // x: how much of the weather's haze lies between the eye and a backdrop (`backdropHaze`); y: 1 when the light the
    // port drew from the start is dimmed by the fog (`setLightsInFog`); z: 1 where the picture is the screen's
    // encoding, whose colours (and the fog's above) are mixed encoded, as three.js mixes its fog; w unused.
    misc: vec4<f32>,
};

@group(0) @binding(8) var<uniform> atmos: Atmos;
// The cloud noise the fog's banks are (noise-textures.js `cloudNoise`), the billows of Foggy's top (`billowNoise`), the
// fog's floor (feet, half floats, repeating with the world) and the fog along every way, worked out once a frame.
@group(0) @binding(9) var fog_noise: texture_2d<f32>;
@group(0) @binding(10) var fog_billow: texture_2d<f32>;
@group(0) @binding(11) var fog_floor: texture_2d<f32>;
@group(0) @binding(13) var fog_sampler: sampler;

const MOST_SLICES: i32 = 6;
const MOST_STEPS: i32 = 8;
const WORLD_FT: f32 = 8192.0;
// game/fog-floor.js FOG_FLOOR.side.
const FLOOR_SIDE: f32 = 64.0;
// game/atmosphere.js FOG_BANKS: broadFt / midFt, midBlur, reach, shade, topSwell * 2.
const BANKS_MID: f32 = 2.36364;
const BANKS_MID_BLUR: f32 = 2.0;
const BANKS_REACH: f32 = 1.0;
const BANKS_SHADE: f32 = 0.12;
const BANKS_SWELL: f32 = 0.8;
const BACKDROP_DISTANCE_FT: f32 = 9000.0;
const BACKDROP_FOOT: f32 = 0.03;

fn on() -> bool {
    return atmos.s[0].x > 0.5;
}

// How thick the fog is `h` feet over its top (under it when negative), against its deck (`mtmFogShape`).
fn shape(h: f32) -> f32 {
    let top = atmos.s[8];
    if h <= 0.0 {
        if top.x > 0.0 {
            return 1.0 + top.x * exp(max(h / top.y, -40.0));
        }
        return 1.0;
    }
    var crisp = 0.0;
    if top.w < 1.0 {
        crisp = (1.0 - top.w) * exp(-min(h / top.z, 40.0));
    }
    return (1.0 + top.x) * (crisp + top.w * exp(-min(h * atmos.s[0].z, 40.0)));
}

// The same, summed from `a` to `b` feet over the top, a <= b (`mtmFogShapeSum`).
fn shape_sum(a: f32, b: f32) -> f32 {
    let top = atmos.s[8];
    var sum = 0.0;
    if a < 0.0 {
        let upper = min(b, 0.0);
        sum += upper - a;
        if top.x > 0.0 {
            sum += top.x * top.y * (exp(max(upper / top.y, -40.0)) - exp(max(a / top.y, -40.0)));
        }
    }
    if b > 0.0 {
        let lower = max(a, 0.0);
        let tall = 1.0 / atmos.s[0].z;
        var crisp = 0.0;
        if top.w < 1.0 {
            crisp = (1.0 - top.w) * top.z * (exp(-min(lower / top.z, 40.0)) - exp(-min(b / top.z, 40.0)));
        }
        sum += (1.0 + top.x) * (crisp + top.w * tall * (exp(-min(lower / tall, 40.0)) - exp(-min(b / tall, 40.0))));
    }
    return sum;
}

// How much fog a line passes, as feet of fog at its deck's thickness (`mtmFogColumn`, game/atmosphere.js `fogColumn`):
// it starts `over` feet over the layer's top, runs `dist` feet and climbs `dy` a foot.
fn column(over: f32, dy: f32, dist: f32) -> f32 {
    if abs(dy) < 1e-5 {
        return dist * shape(over);
    }
    let end = over + dy * dist;
    return shape_sum(min(over, end), max(over, end)) / abs(dy);
}

// How much even fog lies along a ray from `eye`, taking the layer's top as it is where the eye stands (`mtmFogDepth`).
fn depth(eye: vec3<f32>, dir: vec3<f32>, dist: f32) -> f32 {
    return atmos.s[0].y * column(eye.y - atmos.s[0].w, dir.y, dist);
}

// The fog's banks at a place in the world: its noise there, 0 to 1 and about a half (`mtmFogNoiseAt`).
fn noise_at(p: vec3<f32>) -> f32 {
    let blown = p.xz + atmos.s[5].xy * atmos.s[1].w;
    return textureSampleLevel(fog_noise, fog_sampler, blown * atmos.s[5].z, 0.0).r * 0.62
        + textureSampleLevel(fog_noise, fog_sampler, (blown + atmos.s[5].yx * atmos.s[1].w * 0.5) * atmos.s[5].z * BANKS_MID + 0.37, BANKS_MID_BLUR).g * 0.38;
}

// The fog's thickness against an even fog's where its noise reads `noise` (`mtmFogBank`, game/atmosphere.js `fogBank`).
fn bank(noise: f32) -> f32 {
    return max(0.0, 1.0 + atmos.s[1].z * BANKS_REACH * (smoothstep(0.36, 0.64, noise) * 2.0 - 1.0));
}

// The fog's floor at a place in the world, feet (`mtmFogFloorAt`, game/fog-floor.js).
fn floor_at(p: vec3<f32>) -> f32 {
    return textureSampleLevel(fog_floor, fog_sampler, vec2<f32>(p.x, -p.z) / WORLD_FT + 0.5 / FLOOR_SIDE, 0.0).r;
}

// The deck over the floor where the banks read `noise`: higher over a bank and lower over a thin place (`mtmFogDeck`).
fn deck(noise: f32) -> f32 {
    return atmos.s[5].w * (1.0 + BANKS_SWELL * (noise - 0.5) * step(1e-4, atmos.s[1].z));
}

fn top_at(p: vec3<f32>, noise: f32) -> f32 {
    return floor_at(p) + deck(noise);
}

// How bright the fog is `over` feet over its top, against its own colour (`mtmFogLight`, `fogLight`).
fn light(over: f32) -> f32 {
    return 1.0 + atmos.s[6].z * exp(max(min(over, 0.0) / atmos.s[6].w, -40.0));
}

// The billows of the top at a place: x how far the top stands over its mean (feet), y how thick the wisps over it lie
// (`mtmFogBillowAt`). `lod`: how blurred, for what is far off.
fn billow_at(p: vec3<f32>, lod: f32) -> vec2<f32> {
    let blown = p.xz + atmos.s[5].xy * atmos.s[1].w;
    let a = textureSampleLevel(fog_billow, fog_sampler, blown * atmos.s[7].y, lod).rg;
    let turned = vec2<f32>(blown.x * 0.8 - blown.y * 0.6, blown.x * 0.6 + blown.y * 0.8) + atmos.s[5].yx * atmos.s[1].w * 0.7;
    let b = textureSampleLevel(fog_billow, fog_sampler, turned * atmos.s[7].y * 2.3 + 0.31, lod).rg;
    return vec2<f32>(atmos.s[7].x * (a.x * 0.7 + b.x * 0.3 - 0.5), a.y * 0.6 + b.y * 0.4);
}

// Fog is lighter where it is thick (`mtmFogShade`).
fn shade(b: f32) -> f32 {
    return 1.0 + BANKS_SHADE * (b - 1.0);
}

// One piece of fog added to the line (`MTM_FOG_ADD`): `cs` is how much light still comes through and the fog's light
// seen so far.
fn add(cs: vec2<f32>, d: f32, l: f32) -> vec2<f32> {
    let hides = 1.0 - exp(-d);
    return vec2<f32>(cs.x * (1.0 - hides), cs.y + cs.x * hides * l);
}

// What a line works out once (`mtmFogAlong`'s locals): the billows' height and band, the sun's way along the ground.
struct Line {
    billow_ft: f32,
    band_low: f32,
    band_high: f32,
    sun_flat: vec2<f32>,
    steps: i32,
    slices: i32,
    far: f32,
};

fn line() -> Line {
    var l: Line;
    l.far = atmos.s[6].x;
    l.billow_ft = atmos.s[7].x;
    l.slices = i32(atmos.s[4].w + 0.5);
    l.steps = i32(atmos.s[6].y + 0.5);
    l.band_low = -0.6 * l.billow_ft - atmos.s[8].y;
    l.band_high = 0.6 * l.billow_ft + 3.0 * atmos.s[8].z;
    l.sun_flat = atmos.s[2].xz / max(length(atmos.s[2].xz), 1e-4);
    return l;
}

// One slice of the line along `dir` from `eye`, from `from` to `to` feet (`mtmFogSlice`), added to `cs`. `jitter` is
// where the steps through the billows fall within each of theirs (`MTM_FOG_JITTER`).
fn slice(eye: vec3<f32>, dir: vec3<f32>, start: f32, to: f32, l: Line, jitter: f32, cs_in: vec2<f32>) -> vec2<f32> {
    var cs = cs_in;
    let density = atmos.s[0].y;
    // The layer and its banks as they are at the slice's middle, a place in the world.
    let middle = eye + dir * (0.5 * (start + to));
    let noise = noise_at(middle);
    let b = bank(noise);
    let sh = shade(b);
    let dk = deck(noise);
    let top = floor_at(middle) + dk;
    let over0 = eye.y + dir.y * start - top;
    // Where in the slice the line is among the billows.
    var ta = start;
    var tb = start;
    if l.billow_ft > 0.0 {
        if abs(dir.y) < 1e-4 {
            if over0 > l.band_low && over0 < l.band_high {
                tb = to;
            }
        } else {
            let t1 = start + (l.band_low - over0) / dir.y;
            let t2 = start + (l.band_high - over0) / dir.y;
            ta = clamp(min(t1, t2), start, to);
            tb = clamp(max(t1, t2), start, to);
        }
    }
    if ta > start {
        let run = ta - start;
        cs = add(cs, density * b * column(over0, dir.y, run), sh * light(over0 + dir.y * run * 0.5));
    }
    if tb > ta {
        let stride = (tb - ta) / f32(l.steps);
        for (var k = 0; k < MOST_STEPS; k++) {
            if k >= l.steps {
                break;
            }
            let t = ta + (f32(k) + jitter) * stride;
            let p = eye + dir * t;
            let lod = clamp(log2(t / 250.0), 0.0, 5.0);
            let billow = billow_at(p, lod);
            // The top here: its floor, the deck as the slice's banks have it, and the billow.
            let base = floor_at(p) + dk;
            let over = p.y - base - billow.x;
            // Over the top only the wisps, and they lie in patches.
            let thick = shape(over) * mix(1.0, 2.0 * billow.y, smoothstep(0.0, 3.0 * atmos.s[8].z, over));
            // A billow's face toward the sun takes more of the day's light and one turned away less.
            let slope = (billow_at(p + vec3<f32>(l.sun_flat.x, 0.0, l.sun_flat.y) * 12.0, lod).x - billow.x) / 12.0;
            let facing = clamp((1.0 - slope / atmos.s[7].z) * inverseSqrt(1.0 + slope * slope), 0.0, 2.0);
            // A crown stands in the open sky and a hollow between crowns sees less of it.
            let crown = clamp(billow.x / max(l.billow_ft, 1.0) + 0.5, 0.0, 1.0);
            let lit = 1.0 + atmos.s[6].z * exp(max(min(over, 0.0) / atmos.s[6].w, -40.0)) * (0.3 + 0.7 * facing) * (0.6 + 0.6 * crown);
            cs = add(cs, density * b * thick * stride, sh * lit);
        }
    }
    if to > tb {
        let run = to - tb;
        let over_b = over0 + dir.y * (tb - start);
        cs = add(cs, density * b * column(over_b, dir.y, run), sh * light(over_b + dir.y * run * 0.5));
    }
    return cs;
}

// The fog along a ray from the eye, given what the line has met up to `from` feet (`cs`, from slice `first` on), to
// `dist` feet: x how much of what lies at its end it hides, y how bright the fog that is seen is against its own colour
// (`mtmFogAlong` after its reads of the picture).
fn along_from(eye: vec3<f32>, dir: vec3<f32>, dist: f32, jitter: f32, l: Line, first: i32, start_in: f32, cs_in: vec2<f32>) -> vec2<f32> {
    var cs = cs_in;
    var start = start_in;
    for (var i = first; i < MOST_SLICES; i++) {
        if i >= l.slices || start >= dist {
            break;
        }
        // Slices end by the square of their number: the nearest is the shortest.
        let part = f32(i + 1) / f32(l.slices);
        let to = min(l.far * part * part, dist);
        cs = slice(eye, dir, start, to, l, jitter, cs);
        start = to;
    }
    let density = atmos.s[0].y;
    // Beyond where the banks are told apart the fog is even, in two pieces each lying as the floor lies at its middle.
    for (var k = 0; k < 2; k++) {
        if dist <= start {
            break;
        }
        var to = dist;
        if k == 0 {
            to = start + (dist - start) * 0.35;
        }
        let middle = eye + dir * (0.5 * (start + to));
        let over0 = eye.y + dir.y * start - top_at(middle, 0.5);
        cs = add(cs, density * column(over0, dir.y, to - start), light(over0 + dir.y * (to - start) * 0.5));
        start = to;
    }
    let hidden = 1.0 - cs.x;
    var seen = light(eye.y - atmos.s[0].w);
    if hidden > 1e-4 {
        seen = cs.y / hidden;
    }
    return vec2<f32>(hidden, seen);
}

// The whole of `mtmFogAlong` worked out slice by slice: for an eye the frame's picture was not worked out from (the
// mirror's), and for a fog with billows.
fn along(eye: vec3<f32>, dir: vec3<f32>, dist: f32, jitter: f32) -> vec2<f32> {
    return along_from(eye, dir, dist, jitter, line(), 0, 0.0, vec2<f32>(1.0, 0.0));
}

// The fog's colour looking along `dir`: brighter toward the sun (`mtmFogTint`).
fn tint(fog_color: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let toward = max(dot(dir, atmos.s[2].xyz), 0.0);
    let halo = toward * toward;
    return fog_color + atmos.s[3].rgb * (atmos.s[2].w * (0.35 * halo + 0.65 * halo * halo * halo * halo));
}

// How bright the fog is that the eye sees where it stands (`mtmFogHere`).
fn here(eye: vec3<f32>) -> f32 {
    return light(eye.y - atmos.s[0].w);
}

// How much of what lies `dist` feet off the far fade takes to the fog's colour (`mtmFogFarFade`).
fn far_fade(dist: f32) -> f32 {
    if atmos.s[7].w > 0.5 {
        return 0.0;
    }
    return smoothstep(atmos.s[1].x, atmos.s[1].y, dist);
}

// The fog between the eye and a point given the fog along the line to it (`through`, `along`'s) and its distance: its
// colour as it is added to the picture, and how much it hides (`mtmFogOver`).
fn over_from(eye: vec3<f32>, dir: vec3<f32>, dist: f32, through: vec2<f32>) -> vec4<f32> {
    let hidden = max(through.x, far_fade(dist));
    // What the far fade takes beyond what the fog along the line hides is seen as the fog is from where the eye stands.
    let l = mix(here(eye), through.y, through.x / max(hidden, 1e-4));
    return vec4<f32>(tint(atmos.s[4].rgb, dir) * l * hidden, hidden);
}

// How much of the fog's whole depth lies over the eye, 0 to 1 (`mtmFogOverhead`).
fn overhead(eye: vec3<f32>) -> f32 {
    return column(eye.y - atmos.s[0].w, 1.0, 1e5) / max(column(-atmos.s[5].w, 1.0, 1e5), 1e-3);
}

// The sky in direction `dir` veiled by the fog: by the banks the line meets, and lit as the fog over the eye is
// (`mtmFogSky`, `veilSky`).
fn sky(color: vec3<f32>, eye: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    if !on() || atmos.s[3].w <= 0.0 {
        return color;
    }
    let b = bank(noise_at(eye + dir * 400.0));
    let hidden = 1.0 - exp(-min(atmos.s[3].w * overhead(eye) * b / max(dir.y, 1e-3), 60.0));
    // At the horizon it is the fog the far ground fades into; overhead, the top of the fog, which the day lights.
    let up = smoothstep(0.1, 0.8, dir.y);
    let l = mix(here(eye), 1.0 + atmos.s[6].z, up) * mix(1.0, shade(b), up);
    return from_screen(mix(to_screen(color), tint(atmos.s[4].rgb, dir) * l, hidden));
}

// How much of a track's backdrop in direction `dir` the fog hides (`mtmFogBackdropHidden`), with `haze` the share of the
// weather's haze seen between the eye and it.
fn backdrop_hidden(eye: vec3<f32>, dir: vec3<f32>, haze: f32) -> f32 {
    let level = normalize(vec3<f32>(dir.x, max(dir.y, 0.0), dir.z));
    let through = haze * (1.0 - exp(-depth(eye, level, BACKDROP_DISTANCE_FT)));
    if atmos.s[7].w > 0.5 {
        return through;
    }
    return max(through, 1.0 - smoothstep(0.0, BACKDROP_FOOT, dir.y));
}

// The fog's colour over a backdrop in direction `dir` (`mtmFogBackdropTint`).
fn backdrop_tint(eye: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    return tint(atmos.s[4].rgb, dir) * here(eye);
}

// A backdrop's fragment veiled (atmosphere.js `veilBackdropShader`): with the volume on by the fog between the eye and
// it, without by the dark weathers' darkness.
fn backdrop(color: vec3<f32>, eye: vec3<f32>, way: vec3<f32>) -> vec3<f32> {
    let dir = normalize(way);
    let c = to_screen(color);
    if on() {
        return from_screen(mix(c, backdrop_tint(eye, dir), backdrop_hidden(eye, dir, atmos.misc.x)));
    }
    return from_screen(mix(c, atmos.backdrop_veil.rgb, atmos.backdrop_veil.a));
}

// A colour of light into the screen's encoding where the fog is mixed in it, and back (three.js mixes the fog after
// `colorspace_fragment`, the picture then written as it is).
fn to_screen(c: vec3<f32>) -> vec3<f32> {
    if atmos.misc.z < 0.5 {
        return c;
    }
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}
fn from_screen(c: vec3<f32>) -> vec3<f32> {
    if atmos.misc.z < 0.5 {
        return c;
    }
    return select(pow((max(c, vec3<f32>(0.0)) + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

// A fragment shader's own place in the steps through the billows (atmosphere.js `JITTER`): interleaved gradient noise
// over the picture.
fn jitter(frag: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(frag, vec2<f32>(0.06711056, 0.00583715))));
}
