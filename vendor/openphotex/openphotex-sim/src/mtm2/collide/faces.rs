//! Port of `src/sim/mtm2/collide/faces.ts`: a box's faces as rays meet them (MTM2_PHYSICS.md §14.14): which face a
//! ray from a point last step crosses first, and how deep a point is inside it. Shared by the truck and box pair
//! tests.

type V3 = [f64; 3];

/// A face: the axis it is across and the sign of its outward normal.
#[derive(Debug, Clone, Copy)]
pub struct Face {
    pub axis: usize,
    pub sign: f64,
}

/// The six faces: left (-x), right (+x), bottom, top, front (+z), back (-z).
pub const FACES: [Face; 6] = [
    Face { axis: 0, sign: -1.0 },
    Face { axis: 0, sign: 1.0 },
    Face { axis: 1, sign: -1.0 },
    Face { axis: 1, sign: 1.0 },
    Face { axis: 2, sign: 1.0 },
    Face { axis: 2, sign: -1.0 },
];
/// The order the game tries them in: hull points start with y, wheels with x.
pub const HULL_ORDER: [usize; 6] = [2, 3, 4, 5, 0, 1];
pub const WHEEL_ORDER: [usize; 6] = [0, 1, 2, 3, 4, 5];

/// The nearest face a ray crosses inside the face (at most two crossings are counted, as in the game), trying the
/// faces in `order`; later faces win ties. `directional`: only faces ahead of the origin (t > 0) whose outward normal
/// faces the ray count. None for no face (the TS's -1).
pub fn nearest_face(half: &V3, origin: &V3, dir: &V3, directional: bool, order: &[usize]) -> Option<usize> {
    let mut best = 999999.0;
    let mut face = None;
    let mut crossings = 0;
    for &f in order {
        let Face { axis, sign } = FACES[f];
        if dir[axis] == 0.0 {
            continue;
        }
        if crossings >= 2 {
            continue;
        }
        let t = (sign * half[axis] - origin[axis]) / dir[axis];
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let (pu, pv) = (origin[u] + dir[u] * t, origin[v] + dir[v] * t);
        if !(pu < half[u] && pu > -half[u] && pv < half[v] && pv > -half[v]) {
            continue;
        }
        crossings += 1;
        let at = t.abs();
        if directional {
            let facing = dir[axis] * sign < 0.0;
            if !(at <= best && t > 0.0 && facing) {
                continue;
            }
        } else if !(at <= best) {
            continue;
        }
        best = at;
        face = Some(f);
    }
    face
}

/// A point's depth inside a face (positive inside), box frame.
pub fn depth_inside(half: &V3, p: &V3, face: usize) -> f64 {
    let Face { axis, sign } = FACES[face];
    if sign > 0.0 { half[axis] - p[axis] } else { p[axis] + half[axis] }
}

/// The face's outward normal in the box frame.
pub fn face_normal(face: usize) -> V3 {
    let mut n = [0.0; 3];
    n[FACES[face].axis] = FACES[face].sign;
    n
}
