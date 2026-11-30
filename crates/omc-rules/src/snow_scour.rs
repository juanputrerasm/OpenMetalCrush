//! A truck's body in the snow (docs/VISUALS.md, "Crashes in the snow"), ported from OpenMTM2 `src/game/snow-scour.js`
//! (`SCOUR`, `SCOUR_POOL`, `bodyInSnow`, `convexHull`, `scourShape`, `alignScour`, `scourLidFt`, `scourLid`,
//! `scourSteps`): the part of the hull under the snow's surface, the hollow round it in plan, and a drag laid as one
//! hollow a step. Pure. OpenMTM2 draws the hollows with the ruts' ploughed snow (render/tire-tracks.js), which OMC does
//! not draw yet; these are the rules it will draw by.

/// The hollows' measures (`SCOUR`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScourRule {
    pub under_ft: f64,
    pub thin_ft: f64,
    pub margin_ft: f64,
    pub round_ft: f64,
    pub floor_ft: f64,
    pub rim: f64,
    pub rim_ft: f64,
    pub pile: f64,
    pub step_ft: f64,
    pub turn_rad: f64,
    pub deeper_ft: f64,
    pub most_steps: usize,
    pub jump_ft: f64,
    pub lid_every: f64,
    pub lid_least_ft: f64,
}
pub const SCOUR: ScourRule = ScourRule {
    under_ft: 0.1,
    thin_ft: 0.2,
    margin_ft: 0.5,
    round_ft: 1.5,
    floor_ft: 0.04,
    rim: 0.45,
    rim_ft: 1.8,
    pile: 1.4,
    step_ft: 0.75,
    turn_rad: 0.12,
    deeper_ft: 0.08,
    most_steps: 40,
    jump_ft: 30.0,
    lid_every: 0.8,
    lid_least_ft: 2.0,
};
/// The hollows are kept in a ring of this many (`SCOUR_POOL`).
pub const SCOUR_POOL: usize = 8192;

/// The snow at a place under something at a height (`snowAt`'s answer): its surface's height and how thick it lies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnowHere {
    pub surface_ft: f64,
    pub thick_ft: f64,
}

/// What of a body is in the snow (`bodyInSnow`).
#[derive(Debug, Clone, PartialEq)]
pub struct BodyInSnow {
    pub outline: Vec<[f64; 2]>,
    pub depth_ft: f64,
    pub y: f64,
}

/// What of a body's hull `points` (game feet) is in the snow `snow_at(x, z, y)` says of, or none (`bodyInSnow`).
pub fn body_in_snow(points: &[[f64; 3]], snow_at: impl Fn(f64, f64, f64) -> SnowHere) -> Option<BodyInSnow> {
    let all: Vec<([f64; 3], f64, f64)> = points.iter().map(|p| {
        let s = snow_at(p[0], p[2], p[1]);
        (*p, s.surface_ft - p[1], s.thick_ft)
    }).collect();
    let inside: Vec<_> = all.iter().filter(|u| u.1 >= SCOUR.under_ft && u.2 >= SCOUR.thin_ft).collect();
    if inside.is_empty() {
        return None;
    }
    let mut outline: Vec<[f64; 2]> = inside.iter().map(|u| [u.0[0], u.0[2]]).collect();
    // Where the line from a point in the snow to one over its surface crosses the surface.
    for a in &inside {
        for b in &all {
            if b.1 > 0.0 {
                continue;
            }
            let t = a.1 / (a.1 - b.1);
            outline.push([a.0[0] + (b.0[0] - a.0[0]) * t, a.0[2] + (b.0[2] - a.0[2]) * t]);
        }
    }
    let (mut depth_ft, mut y) = (0.0f64, 0.0);
    for a in &inside {
        depth_ft = depth_ft.max(a.1.min(a.2 - SCOUR.floor_ft));
        y += a.0[1] / inside.len() as f64;
    }
    (depth_ft > 0.0).then_some(BodyInSnow { outline, depth_ft, y })
}

/// The convex hull of points in plan, in order round it (the monotone chain, `convexHull`).
pub fn convex_hull(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    if sorted.len() < 3 {
        return sorted;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let (mut lower, mut upper): (Vec<[f64; 2]>, Vec<[f64; 2]>) = (Vec::new(), Vec::new());
    for &p in &sorted {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 1e-12 {
            lower.pop();
        }
        lower.push(p);
    }
    for &p in sorted.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 1e-12 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// A hollow: its middle, the way of its length (radians from game +z toward +x), its half length and half width, its
/// depth, and the way the body went (`drag`, none for a dent).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scour {
    pub x: f64,
    pub z: f64,
    pub angle: f64,
    pub half_length_ft: f64,
    pub half_width_ft: f64,
    pub depth_ft: f64,
    pub drag: Option<[f64; 2]>,
}

/// The hollow round an outline, `depth_ft` deep: the least rectangle round it, `margin_ft` larger (`scourShape`).
pub fn scour_shape(outline: &[[f64; 2]], depth_ft: f64) -> Scour {
    let hull = convex_hull(outline);
    let mut best: Option<(f64, f64, f64, f64, f64, f64, f64)> = None;
    for i in 0..hull.len() {
        let (a, b) = (hull[i], hull[(i + 1) % hull.len()]);
        let long = (b[0] - a[0]).hypot(b[1] - a[1]);
        if long.is_nan() || long <= 1e-6 {
            continue;
        }
        let (ux, uz) = ((b[0] - a[0]) / long, (b[1] - a[1]) / long);
        let (mut u0, mut u1, mut v0, mut v1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for p in &hull {
            let (u, v) = (p[0] * ux + p[1] * uz, -p[0] * uz + p[1] * ux);
            u0 = u0.min(u);
            u1 = u1.max(u);
            v0 = v0.min(v);
            v1 = v1.max(v);
        }
        let area = (u1 - u0) * (v1 - v0);
        if best.is_none_or(|b| area < b.0 - 1e-9) {
            best = Some((area, ux, uz, u0, u1, v0, v1));
        }
    }
    let Some((_, ux, uz, u0, u1, v0, v1)) = best else {
        let [x, z] = hull.first().copied().unwrap_or([0.0, 0.0]);
        return Scour { x, z, angle: 0.0, half_length_ft: SCOUR.margin_ft, half_width_ft: SCOUR.margin_ft, depth_ft, drag: None };
    };
    let (um, vm) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
    let shape = Scour {
        x: um * ux - vm * uz,
        z: um * uz + vm * ux,
        angle: ux.atan2(uz),
        half_length_ft: (u1 - u0) / 2.0 + SCOUR.margin_ft,
        half_width_ft: (v1 - v0) / 2.0 + SCOUR.margin_ft,
        depth_ft,
        drag: None,
    };
    if shape.half_width_ft > shape.half_length_ft {
        turned(shape, 1)
    } else {
        shape
    }
}

/// The same hollow turned by `quarters` quarter turns (`turned`).
fn turned(s: Scour, quarters: i64) -> Scour {
    let odd = quarters.abs() % 2 == 1;
    Scour {
        angle: s.angle + quarters as f64 * std::f64::consts::FRAC_PI_2,
        half_length_ft: if odd { s.half_width_ft } else { s.half_length_ft },
        half_width_ft: if odd { s.half_length_ft } else { s.half_width_ft },
        ..s
    }
}

/// `shape` turned the way nearest `last`'s (`alignScour`).
pub fn align_scour(shape: Scour, last: &Scour) -> Scour {
    turned(shape, ((last.angle - shape.angle) / std::f64::consts::FRAC_PI_2).round() as i64)
}

/// How far apart the lids over a drag are, for hollows `half_length_ft` long in half (`scourLidFt`).
pub fn scour_lid_ft(half_length_ft: f64) -> f64 {
    SCOUR.lid_least_ft.max(SCOUR.lid_every * half_length_ft)
}

/// Whether hollow `shape` is given a lid, the drag's last lid over `last_lid` (`scourLid`).
pub fn scour_lid(shape: &Scour, last_lid: Option<[f64; 2]>) -> bool {
    match (shape.drag, last_lid) {
        (Some(_), Some(l)) => (shape.x - l[0]).hypot(shape.z - l[1]) >= scour_lid_ft(shape.half_length_ft),
        _ => true,
    }
}

/// The hollows to lay as the body goes from `last` (none: it has just gone in) to `next` (`scourSteps`).
pub fn scour_steps(last: Option<&Scour>, next: Scour) -> Vec<Scour> {
    let Some(last) = last else { return vec![Scour { drag: None, ..next }] };
    let to = align_scour(next, last);
    let (dx, dz) = (to.x - last.x, to.z - last.z);
    let moved = dx.hypot(dz);
    let turn = (to.angle - last.angle).abs();
    if moved > SCOUR.jump_ft {
        return vec![Scour { drag: None, ..next }];
    }
    if moved < SCOUR.step_ft && turn < SCOUR.turn_rad && to.depth_ft < last.depth_ft + SCOUR.deeper_ft {
        return Vec::new();
    }
    let steps = ((moved / SCOUR.step_ft).max(turn / SCOUR.turn_rad).ceil() as usize).clamp(1, SCOUR.most_steps);
    let drag = (moved > 0.05).then(|| [dx / moved, dz / moved]);
    let mix = |a: f64, b: f64, t: f64| a + (b - a) * t;
    (0..steps)
        .map(|k| {
            let t = (k + 1) as f64 / steps as f64;
            Scour {
                x: mix(last.x, to.x, t),
                z: mix(last.z, to.z, t),
                angle: mix(last.angle, to.angle, t),
                half_length_ft: mix(last.half_length_ft, to.half_length_ft, t),
                half_width_ft: mix(last.half_width_ft, to.half_width_ft, t),
                depth_ft: mix(last.depth_ft, to.depth_ft, t),
                drag,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    //! tests/snow-scour.test.mjs.
    use super::*;

    fn near(a: f64, b: f64, e: f64) {
        assert!((a - b).abs() < e, "{a} is not {b}");
    }

    /// A stock truck's hull points (BIGFOOT.TRK), in its own axes.
    const HULL: [[f64; 3]; 12] = [
        [-3.7, 0.0, 9.2], [3.7, 0.0, 9.2], [-3.7, 2.6, 9.2], [3.7, 2.6, 9.2], [-2.6, 5.2, 1.9], [2.6, 5.2, 1.9],
        [-2.1, 5.2, -0.8], [2.1, 5.2, -0.8], [-3.7, 2.8, -9.2], [3.7, 2.8, -9.2], [-3.7, 0.0, -9.2], [3.7, 0.0, -9.2],
    ];

    fn on_roof(x: f64, z: f64, sunk: f64) -> Vec<[f64; 3]> {
        HULL.iter().map(|p| [x + p[0], 1.0 - sunk + (5.2 - p[1]), z + p[2]]).collect()
    }

    fn snow(thick: f64) -> impl Fn(f64, f64, f64) -> SnowHere {
        move |_, _, _| SnowHere { surface_ft: thick, thick_ft: thick }
    }

    fn area(outline: &[[f64; 2]]) -> f64 {
        let hull = convex_hull(outline);
        let mut twice = 0.0;
        for i in 0..hull.len() {
            let (a, b) = (hull[i], hull[(i + 1) % hull.len()]);
            twice += a[0] * b[1] - b[0] * a[1];
        }
        twice.abs() / 2.0
    }

    #[test]
    fn a_truck_on_its_roof_in_deep_snow_leaves_a_hollow_the_roofs_size() {
        let body = body_in_snow(&on_roof(100.0, 200.0, 0.6), snow(1.0)).expect("in the snow");
        near(body.depth_ft, 0.6, 1e-6);
        let a = area(&body.outline);
        assert!(a > 5.2 * 2.7 && a < 12.0 * 6.0, "area {a}");
        let shape = scour_shape(&body.outline, body.depth_ft);
        near(shape.x, 100.0, 0.5);
        near(shape.z, 200.55, 0.6);
        assert!(shape.half_width_ft >= 2.6 + SCOUR.margin_ft - 1e-6 && shape.half_length_ft >= shape.half_width_ft);
        assert_eq!(body_in_snow(&on_roof(100.0, 200.0, 3.0), snow(1.0)).unwrap().depth_ft, 1.0 - SCOUR.floor_ft);
    }

    #[test]
    fn the_hollow_is_as_large_as_what_went_in() {
        assert!(body_in_snow(&on_roof(0.0, 0.0, -0.5), snow(1.0)).is_none());
        assert!(body_in_snow(&on_roof(0.0, 0.0, 0.05), snow(1.0)).is_none());
        assert!(body_in_snow(&on_roof(0.0, 0.0, 0.6), snow(SCOUR.thin_ft / 2.0)).is_none());
        let leaning = |roll: f64, sunk: f64| {
            let turned: Vec<[f64; 3]> = HULL.iter().map(|p| [p[0] * roll.cos() - p[1] * roll.sin(), p[0] * roll.sin() + p[1] * roll.cos(), p[2]]).collect();
            let low = turned.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
            turned.iter().map(|p| [p[0], p[1] - low + 1.0 - sunk, p[2]]).collect::<Vec<_>>()
        };
        let shallow = body_in_snow(&leaning(1.2, 0.3), snow(1.0)).unwrap();
        let deeper = body_in_snow(&leaning(1.2, 0.9), snow(1.0)).unwrap();
        assert!(area(&deeper.outline) > area(&shallow.outline) * 1.3);
    }

    #[test]
    fn the_hollow_round_an_outline_is_the_least_rectangle() {
        let shape = scour_shape(&[[2.0, 16.0], [18.0, 16.0], [18.0, 24.0], [2.0, 24.0], [10.0, 20.0]], 0.5);
        near(shape.x, 10.0, 1e-6);
        near(shape.z, 20.0, 1e-6);
        near(shape.half_length_ft, 8.0 + SCOUR.margin_ft, 1e-6);
        near(shape.half_width_ft, 4.0 + SCOUR.margin_ft, 1e-6);
        near(shape.angle.sin().abs(), 1.0, 1e-9);
        assert_eq!(shape.depth_ft, 0.5);
        let other = Scour { angle: shape.angle + std::f64::consts::FRAC_PI_2, half_length_ft: shape.half_width_ft, half_width_ft: shape.half_length_ft, ..shape };
        let aligned = align_scour(other, &shape);
        near(aligned.angle, shape.angle, 1e-6);
        near(aligned.half_length_ft, shape.half_length_ft, 1e-6);
    }

    #[test]
    fn a_body_that_slides_scours_one_long_hollow() {
        let first = Scour { x: 0.0, z: 0.0, angle: 0.0, half_length_ft: 3.0, half_width_ft: 2.0, depth_ft: 0.5, drag: None };
        let only = scour_steps(None, first);
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].drag, None);
        assert!(scour_steps(Some(&first), Scour { x: SCOUR.step_ft / 2.0, ..first }).is_empty());
        let steps = scour_steps(Some(&first), Scour { x: 3.0, depth_ft: 0.7, ..first });
        assert_eq!(steps.len(), (3.0 / SCOUR.step_ft).ceil() as usize);
        near(steps[0].x, 3.0 / steps.len() as f64, 1e-9);
        near(steps.last().unwrap().x, 3.0, 1e-9);
        near(steps.last().unwrap().depth_ft, 0.7, 1e-9);
        assert_eq!(steps[0].drag, Some([1.0, 0.0]));
        assert_eq!(scour_steps(Some(&first), Scour { depth_ft: first.depth_ft + SCOUR.deeper_ft * 2.0, ..first }).len(), 1);
        let far = scour_steps(Some(&first), Scour { x: SCOUR.jump_ft + 1.0, ..first });
        assert_eq!(far.len(), 1);
        assert_eq!(far[0].drag, None);
        assert!(scour_steps(Some(&first), Scour { x: SCOUR.jump_ft - 1.0, ..first }).len() <= SCOUR.most_steps);
    }

    #[test]
    fn over_a_drag_only_some_hollows_have_lids() {
        assert_eq!(SCOUR.lid_every, 0.8);
        assert_eq!(scour_lid_ft(5.0), 4.0);
        assert_eq!(scour_lid_ft(1.0), SCOUR.lid_least_ft);
        let at = |x: f64| Scour { x, z: 0.0, angle: 0.0, half_length_ft: 5.0, half_width_ft: 1.0, depth_ft: 0.5, drag: Some([1.0, 0.0]) };
        assert!(scour_lid(&Scour { drag: None, ..at(0.0) }, Some([0.0, 0.0])));
        assert!(scour_lid(&at(0.0), None));
        let (mut last, mut lids) = ([0.0, 0.0], 0);
        let mut x = SCOUR.step_ft;
        while x <= 40.0 {
            if scour_lid(&at(x), Some(last)) {
                lids += 1;
                last = [x, 0.0];
            }
            x += SCOUR.step_ft;
        }
        assert_eq!(lids, 8);
        assert!(SCOUR.step_ft * 5.0 <= scour_lid_ft(5.0));
    }
}
