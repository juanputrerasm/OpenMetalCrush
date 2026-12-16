//! The driver's seat in VR, ported from OpenMTM2 `src/game/vr/seat.js` (docs/VR.md, "The seat").
//! Pure, in body feet (x right, y up, z forward).

/// The stretch of the body, forward of its origin, whose top is the cab roof; and its half width.
pub const CAB_Z: [f64; 2] = [-0.5, 2.5];
pub const CAB_HALF_WIDTH: f64 = 1.25;
/// The eyes under the roof's outside, and ahead of the body's origin, feet.
pub const HEADROOM_FT: f64 = 1.0;
pub const EYE_FORWARD_FT: f64 = 1.0;
/// Used when the model has nothing over the cab stretch.
pub const FALLBACK_ROOF_FT: f64 = 4.9;
/// How far the player may move the seat from where the body puts it, feet, per axis `[right, up, forward]`.
pub const SEAT_LIMIT_FT: [f64; 3] = [3.0, 4.0, 6.0];
/// One press of a seat button, feet.
pub const SEAT_STEP_FT: f64 = 0.25;

/// The part of a convex polygon (points `[x, y, z]`) where `axis * sign <= limit`.
fn clip(polygon: &[[f64; 3]], axis: usize, sign: f64, limit: f64) -> Vec<[f64; 3]> {
    let mut out = Vec::with_capacity(polygon.len() + 1);
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[(i + 1) % polygon.len()];
        let da = a[axis] * sign - limit;
        let db = b[axis] * sign - limit;
        if da <= 0.0 {
            out.push(a);
        }
        if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
            let t = da / (da - db);
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]);
        }
    }
    out
}

/// Highest point of a body over the stretch from `z0` to `z1` (forward) within `half_width` of the
/// centre line, body feet, or `None` when the body has nothing there (`bodyTop`).
/// `triangles` are body-frame triangles `[[x, y, z]; 3]` (game axes: x right, y up, z forward).
pub fn body_top(triangles: &[[[f64; 3]; 3]], z0: f64, z1: f64, half_width: f64) -> Option<f64> {
    let mut top = f64::NEG_INFINITY;
    for tri in triangles {
        let mut poly = tri.to_vec();
        poly = clip(&poly, 0, 1.0, half_width);
        if poly.is_empty() {
            continue;
        }
        poly = clip(&poly, 0, -1.0, half_width);
        if poly.is_empty() {
            continue;
        }
        poly = clip(&poly, 2, 1.0, z1);
        if poly.is_empty() {
            continue;
        }
        poly = clip(&poly, 2, -1.0, -z0);
        for corner in poly {
            if corner[1] > top {
                top = corner[1];
            }
        }
    }
    top.is_finite().then_some(top)
}

/// Same as `body_top`, reading flat scene-frame positions (`x, y, -z`) and triangle indices.
pub fn body_top_scene(positions: &[[f32; 3]], indices: &[u32], z0: f64, z1: f64, half_width: f64) -> Option<f64> {
    let mut top = f64::NEG_INFINITY;
    for tri in indices.chunks_exact(3) {
        let (Some(&a), Some(&b), Some(&c)) = (positions.get(tri[0] as usize), positions.get(tri[1] as usize), positions.get(tri[2] as usize)) else {
            continue;
        };
        let to_body = |p: [f32; 3]| [p[0] as f64, p[1] as f64, -(p[2] as f64)];
        let mut poly = vec![to_body(a), to_body(b), to_body(c)];
        poly = clip(&poly, 0, 1.0, half_width);
        if poly.is_empty() {
            continue;
        }
        poly = clip(&poly, 0, -1.0, half_width);
        if poly.is_empty() {
            continue;
        }
        poly = clip(&poly, 2, 1.0, z1);
        if poly.is_empty() {
            continue;
        }
        poly = clip(&poly, 2, -1.0, -z0);
        for corner in poly {
            if corner[1] > top {
                top = corner[1];
            }
        }
    }
    top.is_finite().then_some(top)
}

/// The roof height over the cab: the body's top within the cab stretch (`cabRoofHeight`).
pub fn cab_roof_height(triangles: &[[[f64; 3]; 3]]) -> Option<f64> {
    body_top(triangles, CAB_Z[0], CAB_Z[1], CAB_HALF_WIDTH)
}

/// The driver's eye point for a body model, body feet `[right, up, forward]` (`seatFromBody`).
pub fn seat_from_body(triangles: &[[[f64; 3]; 3]]) -> [f64; 3] {
    let roof = cab_roof_height(triangles).unwrap_or(FALLBACK_ROOF_FT);
    [0.0, roof - HEADROOM_FT, EYE_FORWARD_FT]
}

/// Same as `seat_from_body`, directly from scene-frame vertex positions and indices.
pub fn seat_from_scene_mesh(positions: &[[f32; 3]], indices: &[u32]) -> [f64; 3] {
    let roof = body_top_scene(positions, indices, CAB_Z[0], CAB_Z[1], CAB_HALF_WIDTH).unwrap_or(FALLBACK_ROOF_FT);
    [0.0, roof - HEADROOM_FT, EYE_FORWARD_FT]
}

/// A stored seat offset brought into shape: three finite numbers within `SEAT_LIMIT_FT` (`cleanSeatOffset`).
pub fn clean_seat_offset(offset: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| if offset[i].is_finite() { offset[i].clamp(-SEAT_LIMIT_FT[i], SEAT_LIMIT_FT[i]) } else { 0.0 })
}

/// The offset after a move of `delta` feet `[right, up, forward]`, kept within limits (`moveSeat`).
pub fn move_seat(offset: [f64; 3], delta: [f64; 3]) -> [f64; 3] {
    let clean = clean_seat_offset(offset);
    clean_seat_offset(std::array::from_fn(|i| ((clean[i] + delta[i]) * 1000.0).round() / 1000.0))
}

/// The eye point with the player's offset applied, body feet (`seatEye`).
pub fn seat_eye(base: [f64; 3], offset: [f64; 3]) -> [f64; 3] {
    let o = clean_seat_offset(offset);
    [base[0] + o[0], base[1] + o[1], base[2] + o[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_big_roof_triangles_and_ignores_tail_wing() {
        let roof = [[-3.0, 5.2, -3.0], [3.0, 5.2, -3.0], [0.0, 5.2, 6.0]];
        let wing = [[-2.0, 8.0, -4.0], [2.0, 8.0, -4.0], [0.0, 8.0, -2.0]];
        assert_eq!(cab_roof_height(&[roof, wing]), Some(5.2));
        assert_eq!(seat_from_body(&[roof, wing]), [0.0, 4.2, 1.0]);
        assert_eq!(seat_from_body(&[]), [0.0, FALLBACK_ROOF_FT - HEADROOM_FT, EYE_FORWARD_FT]);
    }

    #[test]
    fn seat_offset_clamping_and_stepping() {
        assert_eq!(clean_seat_offset([f64::NAN, 99.0, -99.0]), [0.0, 4.0, -6.0]);
        assert_eq!(move_seat([0.0, 0.0, 0.0], [0.25, -0.25, 0.5]), [0.25, -0.25, 0.5]);
        assert_eq!(seat_eye([0.0, 3.9, 1.0], [0.5, 0.1, -0.5]), [0.5, 4.0, 0.5]);
    }
}
