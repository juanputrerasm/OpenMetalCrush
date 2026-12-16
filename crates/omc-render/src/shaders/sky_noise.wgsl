// The clouds' noises for the realistic sky (docs/SKY.md; real_sky.rs `CloudNoise`), made once on the graphics card:
// noise that repeats seamlessly, so the layer goes on across the sky. The shapes (`cs_shape`, 128 texels a side): r the
// heaps, a Perlin-Worley mix rounded off by Worley's cells (Schneider's, "The real-time volumetric cloudscapes of Horizon
// Zero Dawn"); g where the heaps gather, a broad Perlin noise; b and a free. Both are evened out to about as much of
// every value from 0 to 1, so that a cut at 1 - c leaves a share c of the sky covered. The fine noise (`cs_detail`, 32 a
// side): Worley's at three sizes, which eats the heaps' edges into wisps and billows.

@group(0) @binding(0) var shape_out: texture_storage_3d<rgba8unorm, write>;
@group(0) @binding(1) var detail_out: texture_storage_3d<rgba8unorm, write>;

// A hash of three whole numbers (Jarzynski and Olano's pcg3d), each 0 to 1.
fn hash3(v_in: vec3<u32>) -> vec3<f32> {
    var v = v_in * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3<u32>(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3<f32>(v) / 4294967295.0;
}

fn wrap(c: vec3<i32>, period: i32) -> vec3<u32> {
    return vec3<u32>(((c % period) + period) % period);
}

// Gradient noise on a lattice that repeats every `period` cells, about -1 to 1.
fn perlin(p: vec3<f32>, period: i32, seed: u32) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = p - floor(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    var corners: array<f32, 8>;
    for (var k = 0; k < 8; k++) {
        let o = vec3<i32>(k & 1, (k >> 1) & 1, (k >> 2) & 1);
        let g = normalize(hash3(wrap(i + o, period) + vec3<u32>(seed)) * 2.0 - 1.0 + vec3<f32>(1e-4));
        corners[k] = dot(g, f - vec3<f32>(o));
    }
    let x0 = mix(corners[0], corners[1], u.x);
    let x1 = mix(corners[2], corners[3], u.x);
    let x2 = mix(corners[4], corners[5], u.x);
    let x3 = mix(corners[6], corners[7], u.x);
    return mix(mix(x0, x1, u.y), mix(x2, x3, u.y), u.z);
}

fn perlin_fbm(p: vec3<f32>, period: i32, octaves: i32, seed: u32) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var freq = 1;
    var norm = 0.0;
    for (var o = 0; o < octaves; o++) {
        sum += amp * perlin(p * f32(freq), period * freq, seed + u32(o) * 7919u);
        norm += amp;
        amp *= 0.5;
        freq *= 2;
    }
    return sum / norm;
}

// Worley's cells repeating every `period`: 1 at a cell's point, falling to 0 a cell's width away.
fn worley(p: vec3<f32>, period: i32, seed: u32) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = p - floor(p);
    var nearest = 1.0;
    for (var z = -1; z <= 1; z++) {
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let o = vec3<i32>(x, y, z);
                let at = vec3<f32>(o) + hash3(wrap(i + o, period) + vec3<u32>(seed));
                nearest = min(nearest, length(at - f));
            }
        }
    }
    return 1.0 - clamp(nearest, 0.0, 1.0);
}

// Three sizes of Worley's cells, each half the last.
fn worley_fbm(p: vec3<f32>, period: i32, seed: u32) -> f32 {
    return worley(p, period, seed) * 0.625 + worley(p * 2.0, period * 2, seed + 1u) * 0.25 + worley(p * 4.0, period * 4, seed + 2u) * 0.125;
}

fn remap(v: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    return c + (v - a) / max(b - a, 1e-5) * (d - c);
}

// `v`, of a noise spread about `mean` by `deviation` much as a bell curve is, evened out to about as much of every
// value from 0 to 1: the bell's own share under it, by the logistic's close fit to it.
fn even(v: f32, mean: f32, deviation: f32) -> f32 {
    return 1.0 / (1.0 + exp(-1.702 * (v - mean) / deviation));
}

const SHAPE_SIDE: u32 = 128u;
const DETAIL_SIDE: u32 = 32u;
// The spreads of the noises as made here, measured over a period: the heaps' (mean, deviation), the broad Perlin's.
const HEAPS_MEAN: f32 = 0.828;
const HEAPS_DEVIATION: f32 = 0.044;
const BROAD_DEVIATION: f32 = 0.116;

@compute @workgroup_size(4, 4, 4)
fn cs_shape(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id >= vec3<u32>(SHAPE_SIDE)) {
        return;
    }
    let p = (vec3<f32>(id) + 0.5) / f32(SHAPE_SIDE);
    let body = clamp(perlin_fbm(p * 4.0, 4, 5, 0u) * 0.5 + 0.5, 0.0, 1.0);
    let cells = worley_fbm(p * 4.0, 4, 11u);
    // Perlin's billows cut by Worley's cells, then rounded off by the broad cells (Schneider's base shape).
    let perlin_worley = clamp(remap(body, 0.0, 1.0, cells, 1.0), 0.0, 1.0);
    let broad = worley_fbm(p * 4.0, 4, 23u) * 0.625 + worley_fbm(p * 8.0, 8, 37u) * 0.25 + worley_fbm(p * 16.0, 16, 53u) * 0.125;
    let heaps = remap(perlin_worley, broad - 1.0, 1.0, 0.0, 1.0);
    // Where the heaps gather: a Perlin noise of its own, read flat by the march.
    let gather = perlin_fbm(p * 4.0, 4, 5, 104729u);
    textureStore(shape_out, id, vec4<f32>(even(heaps, HEAPS_MEAN, HEAPS_DEVIATION), even(gather, 0.0, BROAD_DEVIATION), 0.0, 0.0));
}

@compute @workgroup_size(4, 4, 4)
fn cs_detail(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id >= vec3<u32>(DETAIL_SIDE)) {
        return;
    }
    let p = (vec3<f32>(id) + 0.5) / f32(DETAIL_SIDE);
    textureStore(detail_out, id, vec4<f32>(worley_fbm(p * 2.0, 2, 71u), worley_fbm(p * 4.0, 4, 83u), worley_fbm(p * 8.0, 8, 97u), 1.0));
}
