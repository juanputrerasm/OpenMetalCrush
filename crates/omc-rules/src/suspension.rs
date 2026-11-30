//! The truck's visible suspension parts, ported from OpenMTM2 `src/game/suspension.js` (MONSTER_EXE_ANALYSIS.md 3.2,
//! truck draw 0x54cdb0, bars and shocks 0x54bc00, driveshaft 0x54bf00, ribbons 0x54b650): per axle two axle bars from
//! the axle's ends to a point on the chassis, four shocks standing on the axle, and a driveshaft from the transfer
//! case to the axle. Positions are in body axes (x right, y up, z forward), feet. Pure.

/// The axle bar's end on the axle (x +-512, y -79, z 79 toward the chassis), in the axle's frame.
pub const BAR_AXLE_END: [f64; 3] = [512.0 / 256.0, -79.0 / 256.0, 79.0 / 256.0];
/// The shock feet (x +-542, y 84, z +-71), in the axle's frame.
pub const SHOCK_FOOT: [f64; 3] = [542.0 / 256.0, 84.0 / 256.0, 71.0 / 256.0];
/// The shocks' tops on the body: x +-542, y 0, z = the axle's +-71.68.
pub const SHOCK_TOP: [f64; 3] = [542.0 / 256.0, 0.0, 71.68 / 256.0];
/// Half the ribbon widths: bars 40.96, shocks 38.4 units.
pub const BAR_HALF_WIDTH_FT: f64 = 40.96 / 256.0;
pub const SHOCK_HALF_WIDTH_FT: f64 = 38.4 / 256.0;

/// An axle at a moment: its place along the body, its height (travel) and its articulation.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AxleNow {
    pub z: f64,
    pub travel: f64,
    pub articulation: f64,
}

/// A driveshaft: from the transfer point to the axle's centre, and its length in the y-z plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shaft {
    pub from: [f64; 3],
    pub to: [f64; 3],
    pub length: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Parts {
    pub bars: Vec<[[f64; 3]; 2]>,
    pub shocks: Vec<[[f64; 3]; 2]>,
    pub shafts: Vec<Shaft>,
}

/// The bar's chassis point from the TRK's `axlebarOffset`: x pulled in by 0.1 ft toward the centre, y at most -2 ft
/// (-512) and then 39.68 units higher, z as given.
pub fn bar_chassis_point(offset: [f64; 3]) -> [f64; 3] {
    let x = if offset[0] > 0.0 { offset[0] - 0.1 } else { offset[0] + 0.1 };
    [x, offset[1].min(-512.0 / 256.0) + 39.68 / 256.0, offset[2]]
}

fn to_body(axle: &AxleNow, p: [f64; 3]) -> [f64; 3] {
    let (s, c) = axle.articulation.sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c + axle.travel, p[2] + axle.z]
}

/// `suspensionParts`: the parts at one moment, the axles front then rear, `axlebar` and `driveshaft` the TRK's offsets.
pub fn suspension_parts(axles: &[AxleNow], axlebar: [f64; 3], driveshaft: [f64; 3]) -> Parts {
    let top = bar_chassis_point(axlebar);
    let mut out = Parts::default();
    for axle in axles {
        // The bar's axle end sits toward the chassis: behind the front axle, ahead of the rear.
        let toward = if axle.z > 0.0 { -1.0 } else { 1.0 };
        for side in [1.0, -1.0] {
            out.bars.push([to_body(axle, [side * BAR_AXLE_END[0], BAR_AXLE_END[1], toward * BAR_AXLE_END[2]]), [side * top[0], top[1], top[2]]]);
            for end in [1.0, -1.0] {
                out.shocks.push([
                    to_body(axle, [side * SHOCK_FOOT[0], SHOCK_FOOT[1], end * SHOCK_FOOT[2]]),
                    [side * SHOCK_TOP[0], SHOCK_TOP[1], axle.z + end * SHOCK_TOP[2]],
                ]);
            }
        }
        // The driveshaft runs from the transfer point to the axle's centre, in the y-z plane.
        let to = [driveshaft[0], axle.travel, axle.z];
        let from = driveshaft;
        out.shafts.push(Shaft { from, to, length: (to[1] - from[1]).hypot(to[2] - from[2]) });
    }
    out
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn len(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The four corners of a camera-facing ribbon between `a` and `b` of half width `half`, seen from `eye`:
/// `[a + side, a - side, b - side, b + side]`.
pub fn ribbon_corners(a: [f64; 3], b: [f64; 3], half: f64, eye: [f64; 3]) -> [[f64; 3]; 4] {
    let d = sub(b, a);
    let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0];
    let mut side = cross(d, sub(eye, mid));
    // Looking along the ribbon there is no width to find: use any perpendicular.
    if len(side) < 1e-9 {
        side = if d[1].abs() < 0.9 * len(d) { [-d[2], 0.0, d[0]] } else { [1.0, 0.0, 0.0] };
    }
    let l = len(side);
    let k = half / if l == 0.0 { 1.0 } else { l };
    let s = side.map(|v| v * k);
    let plus = |p: [f64; 3]| [p[0] + s[0], p[1] + s[1], p[2] + s[2]];
    let minus = |p: [f64; 3]| [p[0] - s[0], p[1] - s[1], p[2] - s[2]];
    [plus(a), minus(a), minus(b), plus(b)]
}

/// The way such a ribbon faces, for its light: toward the eye, square to the ribbon's length; up when the eye looks
/// along it.
pub fn ribbon_normal(a: [f64; 3], b: [f64; 3], eye: [f64; 3]) -> [f64; 3] {
    let d = sub(b, a);
    let view = sub(eye, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0]);
    let dd = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    let along = (d[0] * view[0] + d[1] * view[1] + d[2] * view[2]) / if dd == 0.0 { 1.0 } else { dd };
    let n = [view[0] - d[0] * along, view[1] - d[1] * along, view[2] - d[2] * along];
    let l = len(n);
    if l < 1e-9 {
        [0.0, 1.0, 0.0]
    } else {
        n.map(|v| v / l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} vs {b}");
    }
    // Bigfoot's TRK.
    const AXLES: [AxleNow; 2] = [AxleNow { z: 6.1, travel: -3.8, articulation: 0.0 }, AxleNow { z: -5.5, travel: -3.8, articulation: 0.0 }];
    const BAR: [f64; 3] = [1.28125, -3.15625, -0.113281];
    const SHAFT: [f64; 3] = [0.0, -2.45625, -0.113281];

    #[test]
    fn chassis_point() {
        let p = bar_chassis_point(BAR);
        near(p[0], 1.18125);
        near(p[1], -3.15625 + 39.68 / 256.0);
        near(p[2], -0.113281);
        assert_eq!(bar_chassis_point([1.0, -1.0, 0.0])[1], -2.0 + 39.68 / 256.0);
    }

    #[test]
    fn bars_shocks_and_shafts() {
        let p = suspension_parts(&AXLES, BAR, SHAFT);
        assert_eq!((p.bars.len(), p.shocks.len(), p.shafts.len()), (4, 8, 2));
        let [from, to] = p.bars[0];
        near(from[0], 2.0);
        near(from[1], -3.8 - 79.0 / 256.0);
        near(from[2], 6.1 - 79.0 / 256.0);
        near(to[0], 1.18125);
        assert!(p.bars[2][0][2] > -5.5);
        let [foot, top] = p.shocks[0];
        near(foot[0], 542.0 / 256.0);
        near(foot[1], -3.8 + 84.0 / 256.0);
        near(top[1], 0.0);
        assert!(((top[2] - 6.1).abs() - 71.68 / 256.0).abs() < 1e-9);
        near((foot[2] - 6.1).abs(), 71.0 / 256.0);
        near(p.shafts[0].length, (-3.8f64 + 2.45625).hypot(6.1 + 0.113281));
    }

    #[test]
    fn articulation_tilts_and_the_shaft_follows() {
        let flat = suspension_parts(&AXLES, BAR, SHAFT);
        let tilted = suspension_parts(&[AxleNow { articulation: 0.2, ..AXLES[0] }, AXLES[1]], BAR, SHAFT);
        assert!(tilted.bars[0][0][1] > flat.bars[0][0][1]);
        assert!(tilted.bars[1][0][1] < flat.bars[1][0][1]);
        let lifted = suspension_parts(&[AxleNow { travel: -3.0, ..AXLES[0] }, AXLES[1]], BAR, SHAFT);
        assert!(lifted.shafts[0].to[1] > flat.shafts[0].to[1]);
    }

    #[test]
    fn ribbons_face_the_viewer() {
        let c = ribbon_corners([0.0; 3], [0.0, 1.0, 0.0], BAR_HALF_WIDTH_FT, [5.0, 0.5, 0.0]);
        near(c[0][2].abs(), BAR_HALF_WIDTH_FT);
        near(c[0][2], -c[1][2]);
        near(c[0][1], 0.0);
        near(c[3][1], 1.0);
        let end = ribbon_corners([0.0; 3], [0.0, 1.0, 0.0], 0.16, [0.0, 9.0, 0.0]);
        assert!(end.iter().flatten().all(|v| v.is_finite()));
        let n = ribbon_normal([0.0; 3], [0.0, 1.0, 0.0], [5.0, 2.0, 0.0]);
        near(n[0], 1.0);
        near(n[1], 0.0);
        let (a, b, eye) = ([1.0, -0.3, 2.0], [2.2, -1.0, 0.4], [-6.0, 4.0, -11.0]);
        let m = ribbon_normal(a, b, eye);
        near(len(m), 1.0);
        near(m[0] * (b[0] - a[0]) + m[1] * (b[1] - a[1]) + m[2] * (b[2] - a[2]), 0.0);
        assert_eq!(ribbon_normal([0.0; 3], [0.0, 1.0, 0.0], [0.0, 9.0, 0.0]), [0.0, 1.0, 0.0]);
    }
}
