//! 4x4 Evolution 2's visible suspension, ported from OpenMTM2 `src/game/evo-suspension.js` (EVO2_EXE_ANALYSIS.md 6.4):
//! what 4x42.exe draws between a truck's axles and its body. Pure. Positions are in body axes (x right, y up, z
//! forward), feet.
//!
//! - A truck with an axle-bar texture (AMT.TRK alone among the stock ones) has two bars an axle and two shocks a tire
//!   (`0x5ff4d0`, `0x600eb0`).
//! - Every other has the game's own shafts, control arms, shocks, leaf springs, driveshaft and housings (`0x5fdad0`,
//!   `0x6006d0`, `0x601220`), made from its TRK's suspension types and drawn with its shock texture. No model or part
//!   file holds them.

use crate::suspension::{ribbon_normal, AxleNow};

/// The axle model's span against the track, with an axle-bar texture (`EVO_BAR_AXLE_SPAN`, 0x65b1b0).
pub const EVO_BAR_AXLE_SPAN: f64 = 0.93;
const BAR_HALF_FT: f64 = 0.15;
const SHOCK_HALF_FT: f64 = 0.13;
/// AMT.TRK's own figures (0x5ed4b0, `AMT_SUSPENSION`): the shock's texture, the bar's and the `axlebarOffset`.
pub const AMT_SUSPENSION: (&str, &str, [f64; 3]) = ("SHOCK2.TIF", "AXLEBAR2.TIF", [1.3, 0.1, 0.55]);

/// An axle of a truck with the game's own suspension: independent, solid or neither, on leaf springs, the wheel's inner
/// face from the middle, the shafts' height at the housing, and its place along the body.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OwnAxle {
    pub independent: bool,
    pub solid: bool,
    pub leaf: bool,
    pub outer: f64,
    pub inner: f64,
    pub z: f64,
}

/// What a 4x4 Evolution truck's suspension is made from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EvoSuspension {
    /// The bars and shocks of a truck with an axle-bar texture (`evoSuspensionParts`): the bar's end on the axle, the
    /// `axlebarOffset`, and whether the body stands over 7.5 ft.
    Bars { inner: f64, axlebar: [f64; 3], tall: bool },
    /// The game's own (`evoOwnSuspension`): front and rear, and a "Race" class truck's floor (half its width and length).
    Own { axles: [OwnAxle; 2], floor: Option<[f64; 2]> },
}

/// One flat piece: its corners, their place in the texture, the axle it hangs on (`None`: the body carries it), and its
/// normal, or `None` for a strip, which is lit toward the viewer, with the line it runs `along`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    pub corners: [[f64; 3]; 4],
    pub uv: [[f32; 2]; 4],
    pub axle: Option<usize>,
    pub along: [[f64; 3]; 2],
    pub normal: Option<[f64; 3]>,
    /// Drawn with the bar's texture, not the shock's.
    pub bar: bool,
}

// Where each kind of part lies in susp.raw's four quarters (0x5fd690).
const LO: f32 = 0.015625;
const MID0: f32 = 0.484375;
const MID1: f32 = 0.515625;
const HI: f32 = 0.984375;
const UV_WHOLE: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
const UV_SHAFT_R: [[f32; 2]; 4] = [[LO, LO], [MID0, LO], [MID0, MID0], [LO, MID0]];
const UV_SHAFT_L: [[f32; 2]; 4] = [[MID0, MID0], [LO, MID0], [LO, LO], [MID0, LO]];
const UV_ARM_R: [[f32; 2]; 4] = [[MID1, LO], [HI, LO], [HI, MID0], [MID1, MID0]];
const UV_ARM_L: [[f32; 2]; 4] = [[HI, MID0], [MID1, MID0], [MID1, LO], [HI, LO]];
const UV_SHOCK: [[f32; 2]; 4] = [[MID1, MID1], [HI, MID1], [HI, HI], [MID1, HI]];
/// Springs and housings are one colour: one texel of it.
const UV_PLAIN: [[f32; 2]; 4] = [[LO, HI]; 4];
const SHAFT_HALF: f64 = 0.11;
const ARM_HALF: f64 = 0.13;
const OWN_SHOCK_HALF: f64 = 0.12;
const DRIVESHAFT_HALF: f64 = 0.14;

/// The TRK's suspension types as `own_suspension` takes them; what it leaves out is the game's own default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SuspensionTypes {
    /// 0 independent, 1 a solid axle: front, rear.
    pub axle: [f64; 2],
    /// 2 leaf springs: front, rear.
    pub spring: [f64; 2],
}

impl Default for SuspensionTypes {
    fn default() -> Self {
        SuspensionTypes { axle: [0.0, 1.0], spring: [0.0, 2.0] }
    }
}

/// `evoOwnSuspension`: from the TRK's types, the wheels' `anchors` (right front, left front, right rear, left rear), the
/// tires' width, and for a "Race" class truck its width and length.
pub fn own_suspension(types: SuspensionTypes, anchors: &[[f64; 3]; 4], tire_width_ft: f64, race: Option<[f64; 2]>) -> EvoSuspension {
    let axle = |k: usize| {
        let a = anchors[k * 2];
        OwnAxle { independent: types.axle[k] == 0.0, solid: types.axle[k] == 1.0, leaf: types.spring[k] == 2.0, outer: a[0] - tire_width_ft * 0.5, inner: a[1] + 0.8, z: a[2] }
    };
    EvoSuspension::Own { axles: [axle(0), axle(1)], floor: race.map(|[w, l]| [w * 0.5 - 1.4, l * 0.5 - 1.2]) }
}

/// Which way a strip is wide (0x5ffc00's mode).
#[derive(Clone, Copy, PartialEq)]
enum Across {
    /// 0: within the y-z plane.
    Yz,
    /// 1: within the x-y plane.
    Xy,
    /// 2: within the x-z plane.
    Xz,
    /// 3: in x, and in y and z alike.
    Shock,
}

/// A strip between `a` and `b`, across it as `across` says: nothing when it has no length there.
fn strip(a: [f64; 3], b: [f64; 3], half: f64, across: Across, uv: [[f32; 2]; 4], axle: usize) -> Quad {
    let on = |used: bool, i: usize| if used { a[i] - b[i] } else { 0.0 };
    let (dx, dy, dz) = (on(across != Across::Yz, 0), on(matches!(across, Across::Yz | Across::Xy), 1), on(across != Across::Xy, 2));
    let length = (dx * dx + dy * dy + dz * dz).sqrt();
    let k = if length > 0.0 { half / length } else { 0.0 };
    let side = match across {
        Across::Yz => [0.0, dz * k, -dy * k],
        Across::Xy => [-dy * k, dx * k, 0.0],
        Across::Xz => [dz * k, 0.0, -dx * k],
        Across::Shock => [dz * k, dx * k * 0.707, -dx * k * 0.707],
    };
    let at = |p: [f64; 3], s: f64| [p[0] + side[0] * s, p[1] + side[1] * s, p[2] + side[2] * s];
    let corners = if k > 0.0 { [at(a, 1.0), at(a, -1.0), at(b, -1.0), at(b, 1.0)] } else { [a; 4] };
    Quad { corners, uv, axle: Some(axle), along: [a, b], normal: None, bar: false }
}

/// A box's six faces from its eight corners (whether +x, +y, +z; the index table at 0x67db08).
fn box_faces(corner: impl Fn(bool, bool, bool) -> [f64; 3], out: &mut Vec<Quad>) {
    const FACES: [([usize; 4], [f64; 3]); 6] = [
        ([0, 4, 6, 2], [-1.0, 0.0, 0.0]),
        ([1, 3, 7, 5], [1.0, 0.0, 0.0]),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
        ([2, 6, 7, 3], [0.0, 1.0, 0.0]),
        ([0, 2, 3, 1], [0.0, 0.0, -1.0]),
        ([4, 5, 7, 6], [0.0, 0.0, 1.0]),
    ];
    for (at, normal) in FACES {
        out.push(Quad { corners: at.map(|i| corner(i & 1 != 0, i & 2 != 0, i & 4 != 0)), uv: UV_PLAIN, axle: None, along: [[0.0; 3]; 2], normal: Some(normal), bar: false });
    }
}

/// The parts at one moment, `now` the axles front then rear (`evoSuspensionParts`, `evoOwnParts`).
pub fn evo_suspension_quads(s: &EvoSuspension, now: &[AxleNow; 2]) -> Vec<Quad> {
    let mut out = Vec::new();
    match *s {
        EvoSuspension::Bars { inner, axlebar, tall } => {
            let bar_x = if axlebar[0] > 0.0 { axlebar[0] - 0.1 } else { axlebar[0] + 0.1 };
            for (k, axle) in now.iter().enumerate() {
                let (sin, cos) = axle.articulation.sin_cos();
                let rolled = |x: f64, y: f64| (x * cos - y * sin, axle.travel + x * sin + y * cos);
                let front = k == 0;
                let top = if front { 1.2 } else { 1.7 } + if !tall { 0.0 } else if front { 1.16 } else { 0.66 };
                for side in [1.0, -1.0] {
                    let (x, y) = rolled(side * inner, -0.1);
                    let from = [x, y, axle.z + if front { -0.31 } else { 0.31 }];
                    out.push(Quad { bar: true, ..strip(from, [side * bar_x, axlebar[1] + 0.05, axlebar[2]], BAR_HALF_FT, Across::Xy, UV_WHOLE, k) });
                    let (x, y) = rolled(side * (inner + 0.22), 0.2);
                    for end in [0.2, -0.2] {
                        out.push(strip([x, y, axle.z + end], [side * (inner - 0.03), top, axle.z + end], SHOCK_HALF_FT, Across::Xz, UV_WHOLE, k));
                    }
                }
            }
        }
        EvoSuspension::Own { axles, floor } => {
            for (k, (o, axle)) in axles.iter().zip(now).enumerate() {
                let (z, y) = (axle.z, axle.travel);
                let (s, c) = axle.articulation.sin_cos();
                if o.independent {
                    let outer = [[o.outer * c, y + o.outer * s, z], [-o.outer * c, y - o.outer * s, z]];
                    let inner = [[1.0, o.inner, z], [-1.0, o.inner, z]];
                    out.push(strip(inner[0], outer[0], SHAFT_HALF, Across::Yz, UV_SHAFT_R, k));
                    out.push(strip(outer[1], inner[1], SHAFT_HALF, Across::Yz, UV_SHAFT_L, k));
                    // Four edges of a control arm a side, from a tall frame at the middle to a small one at the wheel.
                    for side in 0..2 {
                        for (ey, ez) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, 1.0), (1.0, -1.0)] {
                            let at = [inner[side][0], inner[side][1] + if ey < 0.0 { -0.32 * 0.1 } else { 0.32 * 1.5 }, z + ez * 0.32];
                            let end = [outer[side][0], outer[side][1] + ey * 0.15, z + ez * 0.15];
                            out.push(if side == 0 { strip(at, end, ARM_HALF, Across::Yz, UV_ARM_R, k) } else { strip(end, at, ARM_HALF, Across::Yz, UV_ARM_L, k) });
                        }
                    }
                }
                // One shock a wheel, whatever the axle.
                let (foot_z, top_z) = if k == 0 { (z - 0.15, z) } else { (z + 0.15, z + 0.6) };
                let foot_x = 1.7 * c + 0.07 * s;
                for side in [1.0, -1.0] {
                    out.push(strip([side * 1.4, 1.0, top_z], [side * foot_x, y + side * 1.7 * s + 0.07 * c, foot_z], OWN_SHOCK_HALF, Across::Shock, UV_SHOCK, k));
                }
                if o.leaf {
                    for side in [1.0, -1.0] {
                        let h = y + side * 1.4 * s - 0.12 * c;
                        let heights = [0.4, h * 0.6, h, h * 0.6, 0.4];
                        let p = |i: usize, across: f64| [side * (1.4 + across), heights[i], z + (i as f64 - 2.0) * 0.85];
                        for i in 0..4 {
                            out.push(Quad { corners: [p(i, 0.18), p(i, -0.18), p(i + 1, -0.18), p(i + 1, 0.18)], uv: UV_PLAIN, axle: Some(k), along: [[0.0; 3]; 2], normal: Some([0.0, -1.0, 0.0]), bar: false });
                        }
                    }
                }
                if k == 1 && o.solid {
                    out.push(strip([0.0, 0.2, 1.0], [0.0, y, z + 0.2], DRIVESHAFT_HALF, Across::Xy, UV_SHOCK, k));
                }
                // The housing between an independent axle's shafts, on the body.
                if o.independent {
                    let sign = |plus: bool| if plus { 1.0 } else { -1.0 };
                    box_faces(|x, up, ahead| [sign(x) * if up { 1.4 } else { 1.0 }, if up { 0.5 } else { o.inner - 0.2 }, z + sign(ahead) * if up { 0.65 } else { 0.5 }], &mut out);
                }
            }
            if let Some([half_x, half_z]) = floor {
                box_faces(
                    |x, up, ahead| {
                        let w = half_x + if up { 0.4 } else { 0.0 };
                        let l = if up { 0.3 } else { 0.0 };
                        [if x { w } else { -w }, if up { 1.4 } else { 0.3 }, if ahead { half_z - 0.2 + l } else { -half_z - l }]
                    },
                    &mut out,
                );
            }
        }
    }
    out
}

/// 1 where the `viewer` sees the front of a quad as it is drawn (the scene's z mirrored, counter-clockwise), else -1
/// (`quadSide`): the renderer turns a normal with the face it draws.
pub fn quad_side(corners: &[[f64; 3]; 4], viewer: [f64; 3]) -> f64 {
    let [a, b, c, _] = *corners;
    let p = [b[0] - a[0], b[1] - a[1], a[2] - b[2]];
    let q = [c[0] - a[0], c[1] - a[1], a[2] - c[2]];
    let facing = (p[1] * q[2] - p[2] * q[1]) * (viewer[0] - a[0]) + (p[2] * q[0] - p[0] * q[2]) * (viewer[1] - a[1]) + (p[0] * q[1] - p[1] * q[0]) * (a[2] - viewer[2]);
    if facing < 0.0 {
        -1.0
    } else {
        1.0
    }
}

/// The normal a quad is drawn with, seen from `viewer`.
pub fn quad_normal(q: &Quad, viewer: [f64; 3]) -> [f64; 3] {
    let side = quad_side(&q.corners, viewer);
    q.normal.unwrap_or_else(|| ribbon_normal(q.along[0], q.along[1], viewer)).map(|v| v * side)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANCHORS: [[f64; 3]; 4] = [[3.2, -0.7, 6.0], [-3.2, -0.7, 6.0], [3.2, -0.7, -5.0], [-3.2, -0.7, -5.0]];
    const NOW: [AxleNow; 2] = [AxleNow { z: 6.0, travel: -0.5, articulation: 0.0 }, AxleNow { z: -5.0, travel: -0.5, articulation: 0.0 }];

    fn quads(axle: [f64; 2], spring: [f64; 2], race: Option<[f64; 2]>) -> Vec<Quad> {
        evo_suspension_quads(&own_suspension(SuspensionTypes { axle, spring }, &ANCHORS, 1.0, race), &NOW)
    }
    fn near(a: [f64; 3], b: [f64; 3]) {
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9), "{a:?} vs {b:?}");
    }

    #[test]
    fn independent_axles_have_shafts_arms_shocks_and_a_housing() {
        let q = quads([0.0; 2], [0.0; 2], None);
        assert_eq!(q.len(), 2 * (2 + 8 + 2 + 6));
        assert_eq!(q.iter().filter(|q| q.axle.is_none()).count(), 12);
        near(q[0].along[0], [1.0, 0.1, 6.0]);
        near(q[0].along[1], [2.7, -0.5, 6.0]);
        near(q[0].corners[0], [1.0, 0.1, 5.89]);
        // Its faces are wound alike: clockwise from outside, the back in the mirrored scene.
        for f in q.iter().filter(|q| q.axle.is_none()) {
            let n = f.normal.unwrap();
            assert_eq!(quad_side(&f.corners, std::array::from_fn(|i| f.corners[0][i] + n[i] * 5.0)), -1.0);
        }
    }

    #[test]
    fn solid_axles_have_the_driveshaft_and_leaf_springs_as_the_trk_says() {
        let q = quads([1.0; 2], [0.0, 2.0], None);
        assert_eq!(q.len(), 2 + 2 + 8 + 1);
        near(q.last().unwrap().along[1], [0.0, -0.5, -4.8]);
        near(q[4].corners[0], [1.58, 0.4, -6.7]);
        near(q[5].corners[2], [1.22, -0.62, -5.0]);
        // What a TRK leaves out: independent in front, a solid axle on leaf springs behind.
        let d = SuspensionTypes::default();
        assert_eq!(quads(d.axle, d.spring, None).len(), 18 + 2 + 8 + 1);
    }

    #[test]
    fn a_race_truck_has_a_floor() {
        let q = quads([0.0; 2], [0.0; 2], Some([7.5, 19.0]));
        assert_eq!(q.len(), 36 + 6);
        let x = q[36..].iter().flat_map(|q| q.corners).map(|c| c[0]).fold(f64::MIN, f64::max);
        assert!((x - (7.5 / 2.0 - 1.4 + 0.4)).abs() < 1e-9);
    }

    #[test]
    fn a_strip_is_lit_toward_the_viewer_from_either_side() {
        let q = quads([1.0; 2], [0.0; 2], None)[0];
        for eye in [[20.0, 0.0, 6.0], [-20.0, 0.0, 6.0]] {
            // As the renderer has it: the normal turned back on a face seen from behind.
            let lit = quad_normal(&q, eye).map(|v| v * quad_side(&q.corners, eye));
            assert!(lit[0] * eye[0] > 0.0);
        }
        assert_eq!(quad_side(&q.corners, [20.0, 0.0, 6.0]), -quad_side(&q.corners, [-20.0, 0.0, 6.0]));
    }

    #[test]
    fn amts_bars_and_shocks() {
        let s = EvoSuspension::Bars { inner: 2.2, axlebar: AMT_SUSPENSION.2, tall: false };
        let q = evo_suspension_quads(&s, &NOW);
        assert_eq!((q.iter().filter(|q| q.bar).count(), q.iter().filter(|q| !q.bar).count()), (4, 8));
        near(q[0].along[0], [2.2, -0.6, 5.69]);
        near(q[0].along[1], [1.2, 0.15, 0.55]);
        near(q[1].along[1], [2.17, 1.2, 6.2]);
    }
}
