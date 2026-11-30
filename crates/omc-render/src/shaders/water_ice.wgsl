// The ice of "Reflective water" in Snow (OpenMTM2 src/render/water-surface.js `ICE_FRAGMENT`, game/ice.js `ICE`;
// docs/VISUALS.md, "Ice"): level and hard at the game's 0.94 opacity, dark where water lies under it and pale where it
// is frozen to the bed, milky patches and bubbles in it, three fields of cracks (floes, plates, hairlines) each a line
// over its face seen down through the ice, a blurred sky in it, and snow gathering in drifts on the game's clock. A
// program of its own: in one with the open water its many lines made the water cost nearly twice as much. The marks
// the trucks leave (`iceMarks`: the stars a blow leaves, the bands a body dragged over it scores; game/ice.js
// `createIceMarks`, kept by water_surface.rs) are read from the two lists in bindings 14 and 15.
#import omc::view::{view, view_depth, sun_shadow}
#import omc::light::tone
#import omc::water_common::{surface, WaterOut, plane_vertex, lake_vertex, cloud, noise_sampler, cloud_at, sky_along, depth_at, shore_fade, water_kept, water_fog, hash1, hash2}

@vertex
fn vs_plane(@builtin(vertex_index) i: u32) -> WaterOut {
    return plane_vertex(i);
}

@vertex
fn vs_lake(@location(0) position: vec3<f32>, @location(1) info: vec2<f32>, @builtin(instance_index) ii: u32) -> WaterOut {
    return lake_vertex(position, info, ii);
}

// game/ice.js `ICE`, and the game's opacity for the frozen water (game/weather.js `waterOpacity(5)`).
const PLATE_FT: f32 = 13.0;
const HAIRLINE_FT: f32 = 4.2;
const FLOE_FT: f32 = 70.0;
const CRACK_DEPTH_FT: f32 = 0.9;
const HAIRLINE_DEPTH_FT: f32 = 0.25;
const FLOE_DEPTH_FT: f32 = 1.6;
const BEND: f32 = 0.75;
const FLATTEST: f32 = 0.3;
const FLOES_KEPT: f32 = 0.7;
const PLATES_KEPT: vec2<f32> = vec2<f32>(0.3, 0.9);
const HAIRLINES_KEPT: f32 = 0.55;
const PATCH_FT: f32 = 240.0;
const WARP: f32 = 0.45;
const VARY: f32 = 0.5;
const ICE_OPACITY: f32 = 0.9375;

// The marks the trucks have left in the ice, and each cell's list of those that reach into it (`uIceMarks`,
// `uIceGrid`; game/ice.js `ICE_MARKS`).
@group(1) @binding(14) var ice_marks: texture_2d<f32>;
@group(1) @binding(15) var ice_grid: texture_2d<f32>;
const MARKS_CELL_FT: f32 = 32.0;
const MARKS_CELLS: i32 = 64;
const MARKS_PER_CELL: i32 = 16;
const MARKS_PER_ROW: i32 = 64;
// game/ice.js `ICE_STARS` and `ICE_SCRAPES`.
const STAR_SPOKES: f32 = 7.0;
const STAR_SPOKES_MORE: f32 = 5.0;
const STAR_CRUSHED: f32 = 0.14;
const STAR_SPREAD: f32 = 0.42;
const STAR_SHORTEST: f32 = 0.3;
const STAR_LOPSIDED: f32 = 0.4;
const STAR_KINK: f32 = 0.24;
const STAR_RAGGED_FT: f32 = 0.07;
const STAR_FORKS: f32 = 0.6;
const STAR_RINGS: vec2<f32> = vec2<f32>(0.3, 0.6);
const STAR_RINGS_VARY: f32 = 0.45;
const STAR_JOINS: f32 = 0.55;
const STAR_DEEP_FT: f32 = 1.2;
const STAR_TILT_RAD: f32 = 0.045;
const STAR_WET: f32 = 2.4;
const SPUR_EVERY_FT: f32 = 3.5;
const SPURS: f32 = 0.45;
const SPUR_ANGLE: vec2<f32> = vec2<f32>(0.7, 1.25);
const SPUR_FT: vec2<f32> = vec2<f32>(0.7, 2.6);
const SPUR_DEEP_FT: f32 = 0.8;

// A field of the ice's own cracks (`iceCracks`): plates round points of their own, of the cracks between them only
// `kept`. x: how far `p` is from its plate's crack, in cells, if kept (8 if not); y: the crack's number; zw: across it.
fn ice_cracks(p: vec2<f32>, kept: f32) -> vec4<f32> {
    let cell = floor(p);
    let f = fract(p);
    var nearest = vec2<f32>(8.0);
    var next = vec2<f32>(8.0);
    var nearest_cell = vec2<f32>(0.0);
    var next_cell = vec2<f32>(0.0);
    var d_nearest = 64.0;
    var d_next = 64.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let g = vec2<f32>(f32(x), f32(y));
            let r = g + 0.1 + 0.8 * hash2(cell + g) - f;
            let d = dot(r, r);
            if d < d_nearest {
                d_next = d_nearest;
                next = nearest;
                next_cell = nearest_cell;
                d_nearest = d;
                nearest = r;
                nearest_cell = g;
            } else if d < d_next {
                d_next = d;
                next = r;
                next_cell = g;
            }
        }
    }
    let a = cell + nearest_cell;
    let b = cell + next_cell;
    let number = hash1((a + b) * 0.5 + abs(a - b) * vec2<f32>(13.1, 7.7) + 0.31);
    if number >= kept {
        return vec4<f32>(8.0, 0.0, 0.0, 0.0);
    }
    let across = normalize(nearest - next);
    return vec4<f32>(dot(0.5 * (nearest + next), -across), number / max(kept, 1e-3), across);
}

// How a crack numbered `number` differs from its field's measure (`iceVary`).
fn ice_vary(number: f32, k: f32) -> f32 {
    return 1.0 + VARY * (2.0 * fract(number * k) - 1.0);
}

// A crack `width` wide seen `away` from its middle, no thinner than `pixel`: fainter instead (`iceCrack`).
fn ice_crack(away: f32, width: f32, pixel: f32) -> f32 {
    return (1.0 - smoothstep(width, width + pixel * 1.5 + width * 0.6, away)) * min(1.0, width / max(pixel, 1e-5) + 0.35);
}

// A crack seen in the ice (game/ice.js `crackPlane`): x the line on the surface, y its face running `deep_ft` down.
fn crack_seen(away: f32, closing: f32, deep_ft: f32, width: f32, pixel: f32) -> vec2<f32> {
    let line = ice_crack(away, width, pixel);
    if closing <= 1e-3 {
        return vec2<f32>(line, 0.0);
    }
    let down = away / closing;
    var face = (1.0 - smoothstep(deep_ft * 0.7, deep_ft, down)) * (0.6 + 0.4 * (1.0 - down / deep_ft));
    face *= smoothstep(width * 0.5, width + pixel, away) * min(1.0, closing * deep_ft / max(pixel, 1e-5));
    return vec2<f32>(line, face);
}

// GLSL's `mod`: the remainder toward minus infinity.
fn fmod(x: f32, y: f32) -> f32 {
    return x - y * floor(x / y);
}

// A value from 0 to 1 that wanders smoothly along `u`, its own for each `seed` (`iceWander`).
fn ice_wander(u: f32, seed: f32) -> f32 {
    let i = floor(u);
    let f = fract(u);
    return mix(hash1(vec2<f32>(i, seed)), hash1(vec2<f32>(i + 1.0, seed)), f * f * (3.0 - 2.0 * f));
}

// A field of plates, one to a cell of `p` (`icePlates`): the crushed middle of a star is shards of them. x: how far `p`
// is from the crack between its plate and the next, in cells; y: the plate's number; zw: across that crack.
fn ice_plates(p: vec2<f32>) -> vec4<f32> {
    let cell = floor(p);
    let f = fract(p);
    var nearest = vec2<f32>(8.0);
    var next = vec2<f32>(8.0);
    var d_nearest = 64.0;
    var d_next = 64.0;
    var plate = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let g = vec2<f32>(f32(x), f32(y));
            let r = g + 0.1 + 0.8 * hash2(cell + g) - f;
            let d = dot(r, r);
            if d < d_nearest {
                d_next = d_nearest;
                next = nearest;
                d_nearest = d;
                nearest = r;
                plate = hash1(cell + g + 3.1);
            } else if d < d_next {
                d_next = d;
                next = r;
            }
        }
    }
    let across = normalize(nearest - next);
    return vec4<f32>(dot(0.5 * (nearest + next), -across), plate, across);
}

// A crack from `a` to `b` on the surface, seen from `p` as `crack_seen`, ragged along its length (`crackPiece`).
fn crack_piece(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, width: f32, deep_ft: f32, lean: vec2<f32>, pixel: f32, ragged: f32) -> vec2<f32> {
    let ab = b - a;
    let long_ = max(length(ab), 1e-3);
    let way = ab / long_;
    let side = vec2<f32>(-way.y, way.x);
    let t = dot(p - a, way);
    var across = dot(p - a, side);
    let near_ = ragged + width * 1.6 + pixel * 1.5 + deep_ft * length(lean);
    if abs(across) > near_ || t < -near_ || t > long_ + near_ {
        return vec2<f32>(0.0);
    }
    across -= ragged * (2.0 * ice_wander(t / 0.45, fract(a.x * 0.0137 + b.y * 0.0071) * 97.0) - 1.0) * clamp(min(t, long_ - t) / 0.4, 0.0, 1.0);
    let away = length(vec2<f32>(across, t - clamp(t, 0.0, long_)));
    let closing = -dot(lean, side) * select(1.0, -1.0, across < 0.0);
    var seen = crack_seen(away, closing, deep_ft, width, pixel);
    let along = (t + dot(lean, way) * (away / max(closing, 1e-3))) / long_;
    seen.y *= step(0.0, along) * step(along, 1.0);
    return seen;
}

fn ice_way(angle: f32) -> vec2<f32> {
    return vec2<f32>(cos(angle), sin(angle));
}

struct Spoke {
    p0: vec2<f32>,
    p1: vec2<f32>,
    p2: vec2<f32>,
    p3: vec2<f32>,
    catches: f32,
};

// Spoke `j` of a star of `spokes` struck at `star` (`starSpoke`): its four points from the crushed middle out, in three
// straight pieces that turn a little where they meet, and how bright its face is.
fn star_spoke(star: vec4<f32>, spokes: f32, j_in: f32) -> Spoke {
    let j = fmod(j_in, spokes);
    let h = hash1(vec2<f32>(j, star.w * 91.7));
    let h2 = hash1(vec2<f32>(j + 7.1, star.w * 23.3));
    let h3 = hash1(vec2<f32>(j + 1.9, star.w * 61.1));
    let angle = (j + 0.5 + 2.0 * STAR_SPREAD * (h - 0.5)) * 6.2831853 / spokes;
    let weak = 0.5 - 0.5 * cos(angle - star.w * 40.0);
    let reach = star.z * (STAR_SHORTEST + (1.0 - STAR_SHORTEST) * sqrt(hash1(vec2<f32>(j + 3.7, star.w * 17.3)))) * (1.0 - STAR_LOPSIDED * weak);
    let k1 = (h2 - 0.5) * 2.0 * STAR_KINK;
    let k2 = k1 + (h3 - 0.5) * 2.0 * STAR_KINK;
    let crushed = star.z * STAR_CRUSHED;
    var s: Spoke;
    s.p0 = star.xy + ice_way(angle) * crushed * 0.6;
    s.p1 = star.xy + ice_way(angle) * max(reach * (0.18 + 0.3 * h2), crushed * 0.8);
    s.p2 = s.p1 + ice_way(angle + k1) * reach * (0.18 + 0.32 * h3);
    s.p3 = s.p2 + ice_way(angle + k2) * max(0.0, reach - length(s.p2 - star.xy));
    s.catches = 0.45 + 0.55 * h3;
    return s;
}

// The point of a spoke `radius` from where the star was struck, walking its pieces out (`spokeAt`).
fn spoke_at(middle: vec2<f32>, s: Spoke, radius: f32) -> vec2<f32> {
    let r0 = length(s.p0 - middle);
    let r1 = length(s.p1 - middle);
    let r2 = length(s.p2 - middle);
    let r3 = length(s.p3 - middle);
    if radius < r1 {
        return mix(s.p0, s.p1, clamp((radius - r0) / max(r1 - r0, 1e-3), 0.0, 1.0));
    }
    if radius < r2 {
        return mix(s.p1, s.p2, clamp((radius - r1) / max(r2 - r1, 1e-3), 0.0, 1.0));
    }
    return mix(s.p2, s.p3, clamp((radius - r2) / max(r3 - r2, 1e-3), 0.0, 1.0));
}

struct Struck {
    // x the lines, y their faces, z how crushed the ice is, w how wet.
    found: vec4<f32>,
    // Which piece of a star the point lies in (a number of its own), or -1.
    piece: f32,
    // How much of a scored band is here, and how scored.
    scraped: vec2<f32>,
};

// A star where the ice was struck (`iceStar`): `star` its middle, how far its cracks have run and its own number.
fn ice_star(at: vec2<f32>, star: vec4<f32>, lean: vec2<f32>, pixel: f32, st: ptr<function, Struck>) {
    let off = at - star.xy;
    let r = length(off);
    if star.z <= 0.0 || r > star.z + STAR_DEEP_FT * length(lean) + 0.2 {
        return;
    }
    let spokes = STAR_SPOKES + floor(fract(star.w * 7.31) * STAR_SPOKES_MORE);
    let sector = floor((atan2(off.y, off.x) / 6.2831853 + 1.0) * spokes);
    let width = mix(0.05, 0.012, clamp(r / star.z, 0.0, 1.0));
    var a = star_spoke(star, spokes, sector - 1.0);
    for (var k = 0; k <= 2; k++) {
        let j = sector + f32(k) - 1.0;
        let jj = fmod(j, spokes);
        let b = star_spoke(star, spokes, j + 1.0);
        {
            let own = width * (0.6 + 0.8 * hash1(vec2<f32>(jj + 2.3, star.w * 71.3)));
            var seen = max(max(crack_piece(at, a.p0, a.p1, own, STAR_DEEP_FT, lean, pixel, STAR_RAGGED_FT), crack_piece(at, a.p1, a.p2, own, STAR_DEEP_FT, lean, pixel, STAR_RAGGED_FT)),
                crack_piece(at, a.p2, a.p3, own * 0.8, STAR_DEEP_FT, lean, pixel, STAR_RAGGED_FT));
            let fork_at = hash1(vec2<f32>(jj + 5.3, star.w * 43.9));
            if fork_at < STAR_FORKS {
                let from_ = select(a.p2, a.p1, fork_at < STAR_FORKS / 2.0);
                let turn = select(1.0, -1.0, hash1(vec2<f32>(jj + 9.7, star.w * 13.1)) < 0.5) * (0.3 + 0.45 * fork_at / STAR_FORKS);
                var way = normalize(a.p3 - from_ + 1e-4);
                way = vec2<f32>(way.x * cos(turn) - way.y * sin(turn), way.x * sin(turn) + way.y * cos(turn));
                let fork_long = length(a.p3 - from_) * (0.3 + 0.45 * hash1(vec2<f32>(jj + 4.1, star.w * 29.3)));
                seen = max(seen, crack_piece(at, from_, from_ + way * fork_long, own * 0.7, STAR_DEEP_FT, lean, pixel, STAR_RAGGED_FT) * 0.85);
            }
            (*st).found = vec4<f32>(max((*st).found.xy, seen * a.catches), (*st).found.zw);
        }
        if k < 2 {
            for (var ring = 0; ring < 2; ring++) {
                let which = f32(ring);
                if hash1(vec2<f32>(jj * 1.7 + which * 9.1, star.w * 29.9)) > STAR_JOINS {
                    continue;
                }
                let radius = star.z * select(STAR_RINGS.y, STAR_RINGS.x, which < 0.5) * (1.0 - STAR_RINGS_VARY + 2.0 * STAR_RINGS_VARY * hash1(vec2<f32>(jj + which * 5.3, star.w * 53.1)));
                if length(a.p3 - star.xy) < radius || length(b.p3 - star.xy) < radius {
                    continue;
                }
                let from_ = spoke_at(star.xy, a, radius);
                let to = spoke_at(star.xy, b, radius * (0.8 + 0.4 * hash1(vec2<f32>(jj + 2.9, star.w * 7.7 + which))));
                (*st).found = vec4<f32>(max((*st).found.xy, crack_piece(at, from_, to, width * 0.85, STAR_DEEP_FT, lean, pixel, STAR_RAGGED_FT) * 0.8 * a.catches), (*st).found.zw);
            }
        }
        a = b;
    }
    // The crushed middle is ragged, not round.
    let bearing = atan2(off.y, off.x);
    let crushed_r = star.z * STAR_CRUSHED * (1.0 + 0.16 * sin(bearing * 3.0 + star.w * 20.0) + 0.09 * sin(bearing * 7.0 + star.w * 50.0));
    (*st).found.z = max((*st).found.z, 1.0 - smoothstep(crushed_r * 0.55, crushed_r, r));
    (*st).found.w = max((*st).found.w, (1.0 - smoothstep(crushed_r, crushed_r * STAR_WET, r)) * smoothstep(crushed_r * 0.5, crushed_r, r));
    if r < star.z && (*st).piece < 0.0 {
        (*st).piece = hash1(vec2<f32>(sector + 17.0 * floor(r / (star.z * (STAR_RINGS.x + STAR_RINGS.y) / 3.0)), star.w * 31.7));
    }
}

// A piece of a band scored by a body dragged over the ice (`iceScrape`): `a` its ends, `b` 1, its half width, the
// band's number and where along the band it begins. Returns how much of the band is here, and how scored.
fn ice_scrape(at: vec2<f32>, a: vec4<f32>, b: vec4<f32>, lean: vec2<f32>, pixel: f32, st: ptr<function, Struck>) -> vec2<f32> {
    var way = a.zw - a.xy;
    let long_ = max(length(way), 1e-3);
    way /= long_;
    let side = vec2<f32>(-way.y, way.x);
    let off = at - a.xy;
    let along = dot(off, way);
    let across = dot(off, side);
    let half_ft = b.y;
    let band = b.z;
    let reach = half_ft + SPUR_FT.y + SPUR_DEEP_FT * length(lean) + 0.2;
    if along < -reach || along > long_ + reach || abs(across) > reach {
        return vec2<f32>(0.0);
    }
    let total = b.w + along;
    let out_ = length(vec2<f32>(along - clamp(along, 0.0, long_), across));
    let edge_side = select(5.0, 0.0, across < 0.0);
    let edge = half_ft * (0.78 + 0.14 * ice_wander(total / 2.1, band * 31.0 + edge_side) + 0.08 * ice_wander(total / 0.37, band * 17.0 + edge_side));
    var scraped = vec2<f32>(1.0 - smoothstep(edge - 0.25 - pixel, edge + pixel, out_), 0.0);
    if scraped.x > 0.0 {
        var scratches = 0.0;
        for (var s = 0; s < 2; s++) {
            let coarse = f32(s);
            let spacing = mix(0.045, 0.19, coarse);
            let width = mix(0.012, 0.04, coarse);
            let u = across / spacing + band * 57.0 * (coarse + 1.0);
            let line = floor(u);
            let strength = pow(hash1(vec2<f32>(line, band * 13.7 + coarse)), 2.5)
                * step(0.3, ice_wander(total / (1.5 + 4.0 * hash1(vec2<f32>(line, 3.1 + coarse))) + line * 0.37, band * 7.9 + coarse));
            let sharp = 1.0 - smoothstep(width * 0.5, width * 0.5 + pixel, abs(fract(u) - 0.5) * spacing);
            scratches = max(scratches, mix(sharp * strength, 0.5, smoothstep(0.4, 1.2, pixel / spacing)));
        }
        let bore = 0.35 + 0.65 * ice_wander(total / 7.0, band * 3.3) * ice_wander(across / 0.9 + total / 31.0, band * 5.1);
        let rim = smoothstep(0.55, 0.95, abs(across) / max(edge, 1e-3));
        scraped.y = scraped.x * clamp((0.2 + 0.7 * scratches) * bore + 0.35 * rim * scratches, 0.0, 1.0);
    }
    // The cracks off its edges, from the places along the band near the point.
    let slot = floor(total / SPUR_EVERY_FT);
    for (var k = -1; k <= 1; k++) {
        let n = slot + f32(k);
        if hash1(vec2<f32>(n, band * 41.3)) > SPURS {
            continue;
        }
        let root_at = (n + 0.15 + 0.7 * hash1(vec2<f32>(n + 3.3, band * 9.1))) * SPUR_EVERY_FT - b.w;
        if root_at < 0.0 || root_at >= long_ {
            continue;
        }
        let h = hash1(vec2<f32>(n + 7.7, band * 5.3));
        let outward = select(1.0, -1.0, h < 0.5);
        let angle = mix(SPUR_ANGLE.x, SPUR_ANGLE.y, hash1(vec2<f32>(n + 1.3, band * 3.7)));
        let spur_long = mix(SPUR_FT.x, SPUR_FT.y, hash1(vec2<f32>(n + 5.9, band * 2.3)));
        let root = a.xy + way * root_at + side * outward * half_ft * 0.85;
        let first = -way * cos(angle) + side * outward * sin(angle);
        let turn = (fract(h * 7.0) - 0.5) * 0.7;
        let then_ = vec2<f32>(first.x * cos(turn) - first.y * sin(turn), first.x * sin(turn) + first.y * cos(turn));
        let bend = root + first * spur_long * 0.55;
        let seen = max(crack_piece(at, root, bend, 0.022, SPUR_DEEP_FT, lean, pixel, 0.04), crack_piece(at, bend, bend + then_ * spur_long * 0.45, 0.015, SPUR_DEEP_FT, lean, pixel, 0.04));
        (*st).found = vec4<f32>(max((*st).found.xy, seen * 0.85), (*st).found.zw);
    }
    return scraped;
}

// The marks the trucks have left (`iceMarks`): the point looks only at those its own cell lists, oldest first.
fn ice_marks_at(at: vec2<f32>, lean: vec2<f32>, pixel: f32) -> Struck {
    var st: Struck;
    st.found = vec4<f32>(0.0);
    st.piece = -1.0;
    st.scraped = vec2<f32>(0.0);
    let cell = vec2<i32>(floor(at / MARKS_CELL_FT)) & vec2<i32>(MARKS_CELLS - 1);
    for (var t = 0; t < MARKS_PER_CELL / 4; t++) {
        let listed = textureLoad(ice_grid, vec2<i32>(cell.x * (MARKS_PER_CELL / 4) + t, cell.y), 0);
        for (var c = 0; c < 4; c++) {
            let slot = listed[c];
            if slot < 0.0 {
                return st;
            }
            let i = i32(slot + 0.5);
            let where_ = vec2<i32>((i % MARKS_PER_ROW) * 2, i / MARKS_PER_ROW);
            let a = textureLoad(ice_marks, where_, 0);
            let b = textureLoad(ice_marks, where_ + vec2<i32>(1, 0), 0);
            if b.x < 0.5 {
                ice_star(at, a, lean, pixel, &st);
            } else {
                st.scraped = max(st.scraped, ice_scrape(at, a, b, lean, pixel, &st));
            }
        }
    }
    return st;
}

@fragment
fn fs_main(in: WaterOut) -> @location(0) vec4<f32> {
    let to_eye = view.eye.xyz - in.world;
    let dist = length(to_eye);
    let eye = to_eye / dist;
    let under = eye.y < 0.0;
    let at = vec2<f32>(in.world.x, -in.world.z);
    let dx = dpdx(at);
    let dy = dpdy(at);
    let depth = depth_at(in.world);
    let through = 1.0 - exp(-max(depth, 0.0) * 0.26);
    let c = cloud_at(at / 61.0, dx, dy, 61.0);
    let sun_lit = sun_shadow(in.world, vec3<f32>(0.0, 1.0, 0.0), view_depth(in.world));
    let shade = 1.0 - surface.sky.z * (1.0 - sun_lit);
    // How wide a pixel is on the ice here, and how far aside the eye's line runs a foot down in it.
    let pixel = length(fwidth(at));
    let lean = -vec2<f32>(eye.x, -eye.z) / max(abs(eye.y), FLATTEST) * BEND;
    let fineness = 1.0 / (1.0 + dist / 260.0);
    // The marks the trucks have left: where it was struck and which broken piece this is, and where a body was dragged.
    let marked = ice_marks_at(at, lean, pixel);
    let struck = marked.found;
    let scraped = marked.scraped;
    // Ice: level and hard, what it shows of the sky blurred. A broken piece is tipped its own way; crushed ice is all facets.
    let vein = cloud_at(at / 23.0, dx, dy, 23.0);
    var face = normalize(vec3<f32>((vein.a - 0.5) * 0.04, 1.0, (vein.b - 0.5) * 0.04));
    if marked.piece >= 0.0 {
        let tip = (hash2(vec2<f32>(marked.piece, 1.3)) - 0.5) * (2.0 * STAR_TILT_RAD);
        face = normalize(face + vec3<f32>(tip.x, 0.0, tip.y));
    }
    // Crushed ice is shards a few inches across, each tipped its own way.
    var shards = vec4<f32>(1.0, 0.5, 0.0, 0.0);
    if struck.z > 0.0 {
        shards = ice_plates(at / 0.42 + 5.0 + (vein.rg - 0.5) * 1.4);
        let tip = hash2(vec2<f32>(shards.y, 7.7)) - 0.5;
        face = normalize(face + vec3<f32>(tip.x, 0.0, tip.y) * 0.6 * struck.z);
    }
    if under {
        face = -face;
    }
    // Scored ice is rough: it throws back less of the sky, and that blurred.
    let glance = pow(clamp(1.0 - dot(eye, face), 0.0, 1.0), 5.0) * (1.0 - 0.6 * scraped.y);
    var back = reflect(-eye, face);
    back.y = abs(back.y);
    // Dark where water lies under it, pale where it is frozen to the bed, broad patches; milky in places; bubbles.
    var body = mix(vec3<f32>(0.5, 0.64, 0.71), vec3<f32>(0.045, 0.14, 0.21), through) * (0.9 + 0.2 * c.g);
    let milk = smoothstep(0.42, 0.66, cloud_at((at + lean * 0.5) / 140.0, dx, dy, 140.0).g * 0.7 + vein.r * 0.3);
    body = mix(body, vec3<f32>(0.52, 0.66, 0.73), milk * 0.55);
    let bubbles = smoothstep(0.6, 0.68, cloud_at((at + lean * 0.3) / 2.3, dx, dy, 2.3).a) * smoothstep(0.5, 0.6, cloud_at(at / 37.0, dx, dy, 37.0).b);
    body = mix(body, vec3<f32>(0.7, 0.8, 0.85), bubbles * 0.5);
    // The ice's own cracks: floes, plates (more where the ice is broken up) and hairlines in patches.
    let broken = smoothstep(0.35, 0.65, cloud_at(at / PATCH_FT + 0.43, dx, dy, PATCH_FT).g);
    let floes = ice_cracks(at / FLOE_FT + 5.3 + (cloud_at(at / 433.0, dx, dy, 433.0).ba - 0.5) * (2.0 * WARP) + (c.ba - 0.5) * 0.03, FLOES_KEPT);
    let floe = crack_seen(floes.x * FLOE_FT, -dot(lean, floes.zw), FLOE_DEPTH_FT * ice_vary(floes.y, 7.31), 0.045 * ice_vary(floes.y, 13.7), pixel)
        * (0.55 + 0.45 * fract(floes.y * 3.17));
    let plates = ice_cracks(at / PLATE_FT + (cloud_at(at / 157.0, dx, dy, 157.0).rg - 0.5) * (2.0 * WARP) + (c.rg - 0.5) * 0.22 + (vein.ba - 0.5) * 0.03,
        mix(PLATES_KEPT.x, PLATES_KEPT.y, broken));
    let crack = crack_seen(plates.x * PLATE_FT, -dot(lean, plates.zw), CRACK_DEPTH_FT * ice_vary(plates.y, 7.31), 0.03 * ice_vary(plates.y, 13.7), pixel)
        * (0.55 + 0.45 * fract(plates.y * 3.17));
    let hairy = smoothstep(0.42, 0.62, cloud_at(at / 89.0 + 0.37, dx, dy, 89.0).b) * fineness;
    var hair = vec2<f32>(0.0);
    if hairy > 0.02 {
        let fine = ice_cracks(at / HAIRLINE_FT + 17.0 + (vein.gb - 0.5) * 0.7, HAIRLINES_KEPT);
        hair = crack_seen(fine.x * HAIRLINE_FT, -dot(lean, fine.zw), HAIRLINE_DEPTH_FT * ice_vary(fine.y, 7.31), 0.01 * ice_vary(fine.y, 13.7), pixel) * 0.5 * hairy;
    }
    // Faces: silvery, as a plane of ice against air throws back what reaches it.
    body += vec3<f32>(0.42, 0.55, 0.6) * (crack.y * 0.5 + floe.y * 0.55 + hair.y + struck.y * (0.45 + 0.4 * vein.r)) * (0.4 + 0.6 * through) * fineness;
    let lines = clamp(crack.x * 0.85 + floe.x + hair.x + struck.x, 0.0, 1.0);
    body = mix(body, vec3<f32>(0.8, 0.9, 0.94), lines * (0.35 + 0.65 * through));
    // Water welled up round the crushed middle of a blow: dark, and wet on top.
    body *= 1.0 - 0.45 * struck.w;
    // The crushed middle: white, broken small, darker in the cracks between the shards.
    let crushed_ice = vec3<f32>(0.86, 0.92, 0.95) * (0.8 + 0.2 * shards.y) * (1.0 - 0.18 * ice_crack(shards.x * 0.42, 0.015, pixel));
    body = mix(body, crushed_ice, struck.z * (0.6 + 0.4 * vein.a));
    // Scored white where a body was dragged over it.
    body = mix(body, vec3<f32>(0.8, 0.87, 0.91) * (0.9 + 0.1 * vein.a), scraped.y * 0.8);
    body *= surface.time.y * shade;
    var color = mix(body, sky_along(back, 3.5 + 2.0 * scraped.y), (0.05 + 0.55 * glance + 0.25 * struck.w) * (1.0 - 0.6 * struck.z));
    color += surface.sun_color.rgb * (pow(max(dot(back, surface.sun.xyz), 0.0), 90.0) * 0.6 * (1.0 - 0.7 * scraped.y)) * sun_lit;
    // Snow on the ice, in drifts the wind has drawn out, gathering first along the shore, covering `surface.time.z`.
    let blown = vec2<f32>(at.x * 0.82 + at.y * 0.57, at.y * 0.82 - at.x * 0.57);
    let bdx = vec2<f32>(dx.x * 0.82 + dx.y * 0.57, dx.y * 0.82 - dx.x * 0.57);
    let bdy = vec2<f32>(dy.x * 0.82 + dy.y * 0.57, dy.y * 0.82 - dy.x * 0.57);
    let drift = textureSampleGrad(cloud, noise_sampler, blown / vec2<f32>(310.0, 120.0), bdx / vec2<f32>(310.0, 120.0), bdy / vec2<f32>(310.0, 120.0)).r * 0.55
        + textureSampleGrad(cloud, noise_sampler, blown / vec2<f32>(90.0, 31.0), bdx / vec2<f32>(90.0, 31.0), bdy / vec2<f32>(90.0, 31.0)).b * 0.3
        + c.b * 0.15;
    let edge = 0.85 - 0.7 * surface.time.z;
    var lying = smoothstep(edge - 0.015, edge + 0.045, drift + (1.0 - smoothstep(0.0, 2.5, depth)) * 0.3 + (vein.a - 0.5) * 0.05) * step(0.001, surface.time.z);
    // The drift's edge is thin and lets the ice show; a blow, or a body dragged through it, sweeps it clear.
    lying *= 1.0 - 0.85 * max(max(struck.z, struck.w), scraped.x);
    color = mix(color, vec3<f32>(0.87, 0.91, 0.97) * surface.time.y * shade * (0.92 + 0.08 * vein.a), lying);
    var alpha = ICE_OPACITY * smoothstep(-0.05, 0.12, depth);
    alpha *= shore_fade(in.dry, c.g);
    return vec4<f32>(water_fog(tone(color), in.world, in.clip.xy), alpha * water_kept(in.world));
}
