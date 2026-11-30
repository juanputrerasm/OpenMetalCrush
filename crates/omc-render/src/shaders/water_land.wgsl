// The land in the water (OpenMTM2 src/render/water-reflection.js; game/water.js `WATER_REFLECTION`): what a level
// mirror shows, worked out as a map of directions from the eye as far under the water as the real one is over it, 512
// columns round the horizon and 128 rows to straight up by the square root of the sine of the elevation. Each line is
// followed over the highest ground in the cells it crosses (`highestGround`, 32 ft to 512 ft) and against the ground
// itself in a cell it does not clear; the ground it meets is lit by the sky and the sun on its slope and hazed by how
// far the light has come. water_half.wgsl makes the map's smaller pictures for the water's blur.

struct Land {
    // The eye under the water: the map's x and z (feet), its height; the water's level.
    eye: vec4<f32>,
    // The ground map's reference height (feet), 1 / the world's width, the highest ground anywhere (feet); x of `half`
    // which half of the columns (0 or 1), or all (-1); y: the world is drawn once (no ground past its edges).
    map: vec4<f32>,
    // The way to the sun (scene axes); the light a face square to the sun takes, and what the sky gives every face.
    sun: vec4<f32>,
    sun_light: vec4<f32>,
    sky_light: vec4<f32>,
    // The haze's colour.
    horizon: vec4<f32>,
    // Where the far fade starts and ends (feet), how thick the haze is a foot, how far a line is followed (feet).
    fade: vec4<f32>,
    half: vec4<f32>,
};

@group(0) @binding(0) var<uniform> land: Land;
@group(0) @binding(1) var ground: texture_2d<f32>;
@group(0) @binding(2) var highest: texture_2d<f32>;
@group(0) @binding(3) var tones: texture_2d<f32>;
@group(0) @binding(4) var map_sampler: sampler;

const WORLD_FT: f32 = 8192.0;
const LEVELS: i32 = 5;
const CELL_FT: f32 = 32.0;
const STEP_FT: f32 = 8.0;
const STEP_SHARE: f32 = 0.012;
const READS: i32 = 64;

struct Quad {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Quad {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var q: Quad;
    q.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    // The water reads the map's rows from the top of the picture (v 0, the horizon) down (v 1, straight up).
    q.uv = vec2<f32>(p.x, 1.0 - p.y);
    return q;
}

fn outside(p: vec2<f32>) -> bool {
    return land.map.w > 0.5 && (any(p < vec2<f32>(0.0)) || any(p > vec2<f32>(WORLD_FT)));
}

// The drawn ground's height at map point `p`, feet.
fn ground_at(p: vec2<f32>) -> f32 {
    if outside(p) {
        return -1e5;
    }
    return textureSampleLevel(ground, map_sampler, p * land.map.y, 0.0).r + land.map.x;
}

// The highest ground in cell `cell` of `level`, in which `p` lies.
fn highest_in(cell: vec2<f32>, p: vec2<f32>, level: i32) -> f32 {
    if outside(p) {
        return -1e5;
    }
    let side = i32(textureDimensions(highest, 0).x) >> u32(level);
    let c = vec2<i32>(cell) & vec2<i32>(side - 1);
    return textureLoad(highest, c, level).r;
}

@fragment
fn fs_main(q: Quad) -> @location(0) vec4<f32> {
    if land.half.x >= 0.0 && (floor(q.pos.x / 16.0) % 2.0) != land.half.x {
        discard;
    }
    // This point's line: a way round, as the water reads it (atan(x, -z) in the scene), and a height by the square root
    // of its sine (`reflectionRow`).
    let around = q.uv.x * 6.2831853;
    let sine = q.uv.y * q.uv.y;
    let cosine = sqrt(max(1.0 - sine * sine, 1e-8));
    let rise = sine / cosine;
    let way = vec2<f32>(sin(around), cos(around));
    var s = (land.eye.w - land.eye.z) / max(rise, 1e-6);
    let far = min(land.fade.w, (land.map.z - land.eye.z) / max(rise, 1e-6));
    if s >= far {
        return vec4<f32>(0.0);
    }
    let per = 1.0 / max(abs(way), vec2<f32>(1e-6));
    let leaves = step(vec2<f32>(0.0), way);
    var level = LEVELS - 1;
    var size = CELL_FT * 16.0;
    var met = -1.0;
    var last_s = -1.0;
    var last_gap = 0.0;
    var cell_end = 0.0;
    for (var i = 0; i < READS; i++) {
        if s > far {
            break;
        }
        let p = land.eye.xy + way * s;
        let y = land.eye.z + s * rise;
        if level >= 0 {
            let cell = floor(p * (1.0 / size));
            let out = abs((cell + leaves) * size - p) * per;
            let left = min(out.x, out.y) + 0.02;
            if y > highest_in(cell, p, level) {
                s += left;
                if level < LEVELS - 1 {
                    level++;
                    size *= 2.0;
                }
            } else if level > 0 {
                level--;
                size *= 0.5;
            } else {
                level = -1;
                cell_end = s + left;
                last_s = -1.0;
            }
        } else {
            let gap = y - ground_at(p);
            if gap <= 0.0 {
                met = select(s, mix(last_s, s, last_gap / max(last_gap - gap, 1e-4)), last_s >= 0.0);
                break;
            }
            last_s = s;
            last_gap = gap;
            s += max(STEP_FT, s * STEP_SHARE);
            if s > cell_end {
                level = 0;
            }
        }
    }
    if met < 0.0 {
        return vec4<f32>(0.0);
    }
    let at = land.eye.xy + way * met;
    let h0 = ground_at(at);
    let hx = ground_at(at + vec2<f32>(6.0, 0.0));
    let hz = ground_at(at + vec2<f32>(0.0, 6.0));
    let normal = normalize(vec3<f32>(h0 - hx, 6.0, hz - h0));
    let tone = textureSampleLevel(tones, map_sampler, at * land.map.y, 0.0).rgb;
    let lit = tone * (land.sky_light.rgb * (0.75 + 0.25 * normal.y) + land.sun_light.rgb * max(dot(normal, land.sun.xyz), 0.0));
    let away = met / cosine;
    let haze = max(smoothstep(land.fade.x, land.fade.y, away), 1.0 - exp(-land.fade.z * away));
    return vec4<f32>(mix(lit, land.horizon.rgb, haze), 1.0);
}
