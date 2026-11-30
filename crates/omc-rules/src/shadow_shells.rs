//! Community Patch 4 beta 0.53's "outside light" for roofed arenas: the shadow shells (OpenMTM2
//! `src/game/shadow-shells.js`, `src/worker/cp4-world.js` `buildShadowShells`; docs/CP4_EXE_ANALYSIS.md 13).
//!
//! A shell is a placed object with a model at least `SHELL_MIN_FT` wide and long whose roof covers at least
//! `SHELL_ROOF_PCT` percent of it. Each frame the shells whose box holds the camera are listed (at most
//! `SHELLS_LISTED`), and each listed shell's model is left out of the sun's shadow-map pass while it stays drawn: under
//! the roof the trucks, the ground and the props are lit by the open sun. Nothing else about the light changes.
//!
//! Pure: game feet (x right, y up, z forward).

use crate::hud::course_map::map_wrap;

/// `[Graphics] shadowShellMinFt`'s default: the least width and length of a shell, feet.
pub const SHELL_MIN_FT: f64 = 500.0;
/// `[Graphics] shadowShellRoofPct`'s default: the least roof cover of a shell, percent.
pub const SHELL_ROOF_PCT: f64 = 70.0;
/// The roof cover's rays: a grid of this many by this many over the model.
pub const ROOF_GRID: usize = 12;
/// A ray counts when it meets a triangle in this top share of the model's height.
pub const ROOF_TOP_SHARE: f64 = 0.4;
/// A model less tall than this, feet, has no roof: its cover is 0.
pub const ROOF_MIN_HEIGHT_FT: f64 = 30.0;
/// How far below the model a shell's box reaches, feet.
pub const SHELL_FLOOR_FT: f64 = 10.0;
/// The most shells listed in a frame.
pub const SHELLS_LISTED: usize = 8;

/// A model's extents, game feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// The extents of triangles `positions` (`boundsOf`), or None for none.
pub fn bounds_of(positions: &[f32]) -> Option<Bounds> {
    if positions.len() < 3 {
        return None;
    }
    let mut b = Bounds { min: [f64::INFINITY; 3], max: [f64::NEG_INFINITY; 3] };
    for p in positions.as_chunks::<3>().0 {
        for k in 0..3 {
            b.min[k] = b.min[k].min(p[k] as f64);
            b.max[k] = b.max[k].max(p[k] as f64);
        }
    }
    Some(b)
}

/// Where the vertical line through (x, z) meets triangle `t`, its height, or None where it misses it.
fn height_on_triangle(t: &[f32; 9], x: f64, z: f64) -> Option<f64> {
    let p = |i: usize| t[i] as f64;
    let (ax, ay, az, bx, by, bz, cx, cy, cz) = (p(0), p(1), p(2), p(3), p(4), p(5), p(6), p(7), p(8));
    let d = (bz - cz) * (ax - cx) + (cx - bx) * (az - cz);
    // A triangle on edge to the ray (a wall) is never met by it.
    if d.abs() < 1e-9 {
        return None;
    }
    let u = ((bz - cz) * (x - cx) + (cx - bx) * (z - cz)) / d;
    let v = ((cz - az) * (x - cx) + (ax - cx) * (z - cz)) / d;
    let w = 1.0 - u - v;
    let e = -1e-9;
    if u < e || v < e || w < e {
        return None;
    }
    Some(u * ay + v * by + w * cy)
}

/// A model's roof cover, percent (`roofCover`): `positions` its triangles (nine numbers each, model space, feet, y up).
/// A grid of ROOF_GRID x ROOF_GRID vertical rays, one through the middle of each cell over the model's width and
/// length; a ray counts when it meets a triangle at a height in the top ROOF_TOP_SHARE of the model's. A model under
/// ROOF_MIN_HEIGHT_FT tall scores 0.
pub fn roof_cover(positions: &[f32], bounds: Option<Bounds>) -> f64 {
    let Some(b) = bounds.or_else(|| bounds_of(positions)) else { return 0.0 };
    if positions.is_empty() {
        return 0.0;
    }
    let ([x0, y0, z0], [x1, y1, z1]) = (b.min, b.max);
    let height = y1 - y0;
    // (A height that is not a number is no roof either.)
    if height.partial_cmp(&ROOF_MIN_HEIGHT_FT).is_none_or(|o| o.is_lt()) {
        return 0.0;
    }
    let floor = y1 - ROOF_TOP_SHARE * height;
    // Only the triangles that reach the top share can count.
    let top: Vec<&[f32; 9]> = positions.as_chunks::<9>().0.iter().filter(|t| (t[1].max(t[4]).max(t[7]) as f64) >= floor).collect();
    let mut hits = 0;
    for i in 0..ROOF_GRID {
        let x = x0 + ((i as f64 + 0.5) * (x1 - x0)) / ROOF_GRID as f64;
        for j in 0..ROOF_GRID {
            let z = z0 + ((j as f64 + 0.5) * (z1 - z0)) / ROOF_GRID as f64;
            if top.iter().any(|t| height_on_triangle(t, x, z).is_some_and(|y| y >= floor)) {
                hits += 1;
            }
        }
    }
    (hits * 100) as f64 / (ROOF_GRID * ROOF_GRID) as f64
}

/// Whether a model of extents `bounds` and roof cover `roof_pct` makes a shell (`isShadowShell`): at least `min_ft`
/// wide (x) and long (z), its roof at least `min_roof_pct` percent.
pub fn is_shadow_shell(bounds: &Bounds, roof_pct: f64, min_ft: f64, min_roof_pct: f64) -> bool {
    bounds.max[0] - bounds.min[0] >= min_ft && bounds.max[2] - bounds.min[2] >= min_ft && roof_pct >= min_roof_pct
}

/// A model's shell, measured once a level (`shellModelOf`): its extents and roof cover, or None when it is not one.
/// The size is tested first, so a model too small is never measured.
pub fn shell_model_of(bounds: &Bounds, positions: &[f32]) -> Option<(Bounds, f64)> {
    if !is_shadow_shell(bounds, f64::INFINITY, SHELL_MIN_FT, SHELL_ROOF_PCT) {
        return None;
    }
    let roof = roof_cover(positions, Some(*bounds));
    is_shadow_shell(bounds, roof, SHELL_MIN_FT, SHELL_ROOF_PCT).then_some((*bounds, roof))
}

/// A shell: the placed object (its model, SIT box, where it stands, its turn row-major body to world) and its model's
/// extents and roof cover.
#[derive(Debug, Clone, PartialEq)]
pub struct Shell {
    pub model: String,
    pub sit_index: usize,
    pub pos: [f64; 3],
    pub rot: [f64; 9],
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub roof_pct: f64,
}

/// A placed object as `level_shells` takes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub model: String,
    pub sit_index: usize,
    pub pos: [f64; 3],
    pub rot: [f64; 9],
}

/// A model's extents and its triangles, model space, game feet.
pub type ModelShape = (Bounds, Vec<f32>);

/// The shells of a level's placed objects (`levelShells`): `model_of(name)` the model's extents and its triangles in
/// model space (game feet), or None. Each model is measured once; the objects that are shells, in their order.
pub fn level_shells(objects: &[Placed], model_of: &mut dyn FnMut(&str) -> Option<ModelShape>) -> Vec<Shell> {
    let mut measured: std::collections::HashMap<String, Option<(Bounds, f64)>> = std::collections::HashMap::new();
    let mut shells = Vec::new();
    for o in objects {
        let shell = *measured.entry(o.model.clone()).or_insert_with(|| model_of(&o.model).and_then(|(b, p)| shell_model_of(&b, &p)));
        if let Some((b, roof_pct)) = shell {
            shells.push(Shell { model: o.model.clone(), sit_index: o.sit_index, pos: o.pos, rot: o.rot, min: b.min, max: b.max, roof_pct });
        }
    }
    shells
}

/// Which shells hold the point (x, y, z), game feet (`shellsHolding`): their indexes in `shells`, in order, at most
/// `max`. A shell's box is its model's extents turned with it, the bottom SHELL_FLOOR_FT lower. With `wraps` the world
/// repeats every `world_ft` and the copy of the point nearest the shell is tested.
#[allow(clippy::too_many_arguments)]
pub fn shells_holding(shells: &[Shell], x: f64, y: f64, z: f64, out: &mut Vec<usize>, max: usize, wraps: bool, world_ft: f64) {
    out.clear();
    for (i, s) in shells.iter().enumerate() {
        if out.len() >= max {
            break;
        }
        let m = &s.rot;
        let dx = if wraps { map_wrap(x - s.pos[0], world_ft) } else { x - s.pos[0] };
        let dy = y - s.pos[1];
        let dz = if wraps { map_wrap(z - s.pos[2], world_ft) } else { z - s.pos[2] };
        // Into the shell's own frame: the turn's transpose.
        let bx = m[0] * dx + m[3] * dy + m[6] * dz;
        let by = m[1] * dx + m[4] * dy + m[7] * dz;
        let bz = m[2] * dx + m[5] * dy + m[8] * dz;
        if bx >= s.min[0] && bx <= s.max[0] && by >= s.min[1] - SHELL_FLOOR_FT && by <= s.max[1] && bz >= s.min[2] && bz <= s.max[2] {
            out.push(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(x0: f32, x1: f32, z0: f32, z1: f32, y: f32) -> Vec<f32> {
        vec![x0, y, z0, x1, y, z0, x1, y, z1, x0, y, z0, x1, y, z1, x0, y, z1]
    }
    fn wall(at: f32, a: f32, b: f32, y0: f32, y1: f32, along_x: bool) -> Vec<f32> {
        let p = |u: f32, y: f32| if along_x { [u, y, at] } else { [at, y, u] };
        [p(a, y0), p(b, y0), p(b, y1), p(a, y0), p(b, y1), p(a, y1)].concat()
    }
    fn walls(x0: f32, x1: f32, z0: f32, z1: f32, y0: f32, y1: f32) -> Vec<f32> {
        [wall(x0, z0, z1, y0, y1, false), wall(x1, z0, z1, y0, y1, false), wall(z0, x0, x1, y0, y1, true), wall(z1, x0, x1, y0, y1, true)].concat()
    }
    fn cover(t: &[f32]) -> f64 {
        roof_cover(t, None)
    }
    const IDENTITY: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    fn shell_at(pos: [f64; 3], rot: [f64; 9], min: [f64; 3], max: [f64; 3]) -> Shell {
        Shell { model: "ARENA.BIN".into(), sit_index: 0, pos, rot, min, max, roof_pct: 100.0 }
    }

    /// tests/shadow-shells.test.mjs.
    #[test]
    fn roof_cover_counts_rays_in_the_top_share() {
        let boxed = [flat(0.0, 600.0, 0.0, 600.0, 0.0), walls(0.0, 600.0, 0.0, 600.0, 0.0, 60.0), flat(0.0, 600.0, 0.0, 600.0, 60.0)].concat();
        assert_eq!(cover(&boxed), 100.0);
        let bowl = [flat(0.0, 600.0, 0.0, 600.0, 0.0), walls(0.0, 600.0, 0.0, 600.0, 0.0, 60.0)].concat();
        assert_eq!(cover(&bowl), 0.0);
        let half = [flat(0.0, 600.0, 0.0, 600.0, 0.0), flat(0.0, 300.0, 0.0, 600.0, 100.0)].concat();
        assert_eq!(cover(&half), 50.0);
        let strip = [flat(0.0, 600.0, 0.0, 600.0, 0.0), flat(0.0, 600.0, 0.0, 50.0, 100.0)].concat();
        assert_eq!(cover(&strip), (12.0 * 100.0) / 144.0);
        let low = [flat(0.0, 600.0, 0.0, 600.0, 0.0), flat(0.0, 600.0, 0.0, 600.0, 59.0), flat(0.0, 1.0, 0.0, 1.0, 100.0)].concat();
        let high = [flat(0.0, 600.0, 0.0, 600.0, 0.0), flat(0.0, 600.0, 0.0, 600.0, 61.0), flat(0.0, 1.0, 0.0, 1.0, 100.0)].concat();
        assert_eq!(cover(&low), 0.0);
        assert_eq!(cover(&high), 100.0);
        let shed = [flat(0.0, 600.0, 0.0, 600.0, 0.0), walls(0.0, 600.0, 0.0, 600.0, 0.0, 29.0), flat(0.0, 600.0, 0.0, 600.0, 29.0)].concat();
        assert_eq!(cover(&shed), 0.0);
        let hall = [flat(0.0, 600.0, 0.0, 600.0, 0.0), walls(0.0, 600.0, 0.0, 600.0, 0.0, 30.0), flat(0.0, 600.0, 0.0, 600.0, 30.0)].concat();
        assert_eq!(cover(&hall), 100.0);
    }

    #[test]
    fn the_shell_test() {
        let sized = |w: f64, l: f64| Bounds { min: [0.0; 3], max: [w, 100.0, l] };
        assert!(is_shadow_shell(&sized(500.0, 500.0), 70.0, SHELL_MIN_FT, SHELL_ROOF_PCT));
        assert!(!is_shadow_shell(&sized(499.0, 800.0), 100.0, SHELL_MIN_FT, SHELL_ROOF_PCT));
        assert!(!is_shadow_shell(&sized(800.0, 499.0), 100.0, SHELL_MIN_FT, SHELL_ROOF_PCT));
        assert!(!is_shadow_shell(&sized(800.0, 800.0), 69.9, SHELL_MIN_FT, SHELL_ROOF_PCT));
        assert!(is_shadow_shell(&sized(400.0, 400.0), 100.0, 300.0, SHELL_ROOF_PCT));
        let tower = [flat(0.0, 50.0, 0.0, 50.0, 0.0), walls(0.0, 50.0, 0.0, 50.0, 0.0, 400.0), flat(0.0, 50.0, 0.0, 50.0, 400.0)].concat();
        assert_eq!(cover(&tower), 100.0);
        assert_eq!(shell_model_of(&bounds_of(&tower).unwrap(), &tower), None);
        let arena = [flat(0.0, 600.0, 0.0, 700.0, 0.0), walls(0.0, 600.0, 0.0, 700.0, 0.0, 80.0), flat(0.0, 600.0, 0.0, 700.0, 80.0)].concat();
        assert_eq!(shell_model_of(&bounds_of(&arena).unwrap(), &arena), Some((Bounds { min: [0.0; 3], max: [600.0, 80.0, 700.0] }, 100.0)));
        let open = [flat(0.0, 600.0, 0.0, 700.0, 0.0), walls(0.0, 600.0, 0.0, 700.0, 0.0, 80.0)].concat();
        assert_eq!(shell_model_of(&bounds_of(&open).unwrap(), &open), None);
    }

    #[test]
    fn which_shells_hold_the_camera() {
        let (lo, hi) = ([-300.0, 0.0, -300.0], [300.0, 60.0, 300.0]);
        let shells = [shell_at([1000.0, 0.0, 1000.0], IDENTITY, lo, hi)];
        let mut out = Vec::new();
        let n = |out: &mut Vec<usize>, x: f64, y: f64, z: f64| {
            shells_holding(&shells, x, y, z, out, SHELLS_LISTED, true, 8192.0);
            out.len()
        };
        assert_eq!(n(&mut out, 1000.0, 30.0, 1000.0), 1);
        assert_eq!(out[0], 0);
        assert_eq!(n(&mut out, 1000.0, -10.0, 1000.0), 1);
        assert_eq!(n(&mut out, 1000.0, -10.5, 1000.0), 0);
        assert_eq!(n(&mut out, 1000.0, 60.5, 1000.0), 0);
        assert_eq!(n(&mut out, 1300.0, 30.0, 700.0), 1);
        assert_eq!(n(&mut out, 1301.0, 30.0, 1000.0), 0);
        assert_eq!(n(&mut out, 1000.0, 30.0, 699.0), 0);
        // Turned a quarter: body x along the world's z.
        let turned = [shell_at([1000.0, 0.0, 1000.0], [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0], [-300.0, 0.0, -50.0], [300.0, 60.0, 50.0])];
        shells_holding(&turned, 1000.0, 30.0, 1200.0, &mut out, SHELLS_LISTED, true, 8192.0);
        assert_eq!(out.len(), 1);
        shells_holding(&turned, 1200.0, 30.0, 1000.0, &mut out, SHELLS_LISTED, true, 8192.0);
        assert_eq!(out.len(), 0);
        // The world wraps at 8192 ft.
        let edge = [shell_at([8100.0, 0.0, 4000.0], IDENTITY, lo, hi)];
        shells_holding(&edge, 100.0, 30.0, 4000.0, &mut out, SHELLS_LISTED, true, 8192.0);
        assert_eq!(out.len(), 1);
        shells_holding(&edge, 8192.0 + 8100.0, 30.0, 4000.0 - 8192.0, &mut out, SHELLS_LISTED, true, 8192.0);
        assert_eq!(out.len(), 1);
        shells_holding(&edge, 100.0, 30.0, 4000.0, &mut out, SHELLS_LISTED, false, 8192.0);
        assert_eq!(out.len(), 0);
        // At most 8, in their order; those not holding it passed over.
        let many: Vec<Shell> = std::iter::once(shell_at([5000.0, 0.0, 5000.0], IDENTITY, lo, hi)).chain((0..10).map(|_| shell_at([1000.0, 0.0, 1000.0], IDENTITY, lo, hi))).collect();
        shells_holding(&many, 1000.0, 30.0, 1000.0, &mut out, SHELLS_LISTED, true, 8192.0);
        assert_eq!(out, (1..9).collect::<Vec<_>>());
    }

    #[test]
    fn a_levels_shells_measure_each_model_once() {
        let arena = [flat(0.0, 600.0, 0.0, 600.0, 0.0), walls(0.0, 600.0, 0.0, 600.0, 0.0, 80.0), flat(0.0, 600.0, 0.0, 600.0, 80.0)].concat();
        let mut asked = Vec::new();
        let placed = |model: &str, pos: [f64; 3], sit_index: usize| Placed { model: model.into(), sit_index, pos, rot: IDENTITY };
        let shells = level_shells(&[placed("ARENA.BIN", [100.0, 0.0, 100.0], 3), placed("CONE.BIN", [0.0; 3], 4), placed("ARENA.BIN", [4000.0, 0.0, 100.0], 9)], &mut |name| {
            asked.push(name.to_string());
            if name == "ARENA.BIN" {
                Some((bounds_of(&arena).unwrap(), arena.clone()))
            } else {
                Some((Bounds { min: [0.0; 3], max: [10.0; 3] }, flat(0.0, 10.0, 0.0, 10.0, 10.0)))
            }
        });
        assert_eq!(asked, ["ARENA.BIN", "CONE.BIN"]);
        assert_eq!(shells.iter().map(|s| s.sit_index).collect::<Vec<_>>(), [3, 9]);
        assert_eq!(shells[1].max, [600.0, 80.0, 600.0]);
        assert_eq!(shells[1].roof_pct, 100.0);
    }
}
