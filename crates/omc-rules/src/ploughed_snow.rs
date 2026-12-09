//! The pure parts of OpenMTM2 `src/render/tire-tracks.js` that draw deep snow ploughed by the ruts and the hollows a
//! truck's body leaves in it (docs/VISUALS.md, "Ploughed snow", "Ruts that meet make one snow", "Crashes in the
//! snow"): where a rut's points lie across it in the snow (`CREST_FT`, `LID_FT`, `FOOT_FT`, `SNOW_ACROSS_FT`), which snow
//! a tire ploughs (`PLOUGHS_FT`), how a hollow's patch is laid (`PATCH_SIDE`, `PATCH_REACH_FT`, `writePatch`), and when
//! the ploughed snow's map is drawn again (`createPloughMap`: `draw`, `covers`). The rules of the ruts and the hollows
//! themselves are `particles` (`PLOUGH`, `PLOUGH_MAP`, `snow_trench`) and `snow_scour`; the drawing is omc-render
//! `tire_tracks` and its shader.
//!
//! The map's schedule is kept apart from what draws it so that another ground a tire leaves its shape in could be drawn
//! into a map of the same kind by the same rules. OpenMTM2 has only the snow's.

use crate::particles::{PLOUGH, PLOUGH_MAP, TRACK_WIDTH_FT};
use crate::snow_scour::{scour_lid_ft, Scour, SCOUR, SCOUR_POOL};
use crate::tire_effects::TRACK_FADE_SHARE;

/// Across a rut in the snow, feet from its middle: where its ridges' crests stand, where the lid over its trench ends
/// (the ridge's inner face comes down to the snow there), and where the ridges' feet are (`CREST_FT`, `LID_FT`,
/// `FOOT_FT`).
pub const CREST_FT: f64 = TRACK_WIDTH_FT / 2.0 - PLOUGH_MAP.rim_ft;
pub const LID_FT: f64 = CREST_FT - PLOUGH.lip_ft;
pub const FOOT_FT: f64 = TRACK_WIDTH_FT / 2.0 + PLOUGH.berm_ft;
/// A tire packs down snow that settles deeper than this, and ploughs it (`PLOUGHS_FT`): thinner, it leaves the snow as
/// it lay. The map is drawn only while some rut in the ring was laid in snow this deep.
pub const PLOUGHS_FT: f64 = PLOUGH.packed_ft / (1.0 - PLOUGH.packed);
/// How hard a tire pressed and how deep the snow settles are kept on the card as whole numbers of this many to the unit
/// (`MARK_SCALE`).
pub const MARK_SCALE: f64 = 10000.0;
/// Where the six points across a rut in the snow lie, feet to the left of its middle (`SNOW_ACROSS_FT`): a ridge's
/// foot, its crest, the lid's left edge, its right edge, the other ridge's crest and foot.
pub const SNOW_ACROSS_FT: [f64; 6] = [FOOT_FT, CREST_FT, LID_FT, -LID_FT, -CREST_FT, -FOOT_FT];
/// Which of a rut's parts each of the six points is of (`PART`): a ridge's foot (1, the left's -1), its crest (a half),
/// the rut (0).
pub const PART: [f64; 6] = [-1.0, -0.5, 0.0, 0.0, 0.5, 1.0];
/// Each of the six points' place across the track's texture, off snow (`ACROSS_U`: the rut's edges, no ridges).
pub const ACROSS_U: [f64; 6] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];

/// A point `out_ft` to the left of a rut's middle, across its texture (`SNOW_ACROSS_U`): 0 at its left edge, 1 at its
/// right; the ridges lie outside.
pub fn across_u(out_ft: f64) -> f64 {
    0.5 - out_ft / TRACK_WIDTH_FT
}

/// Whether a piece laid in snow settling `snow_ft` deep at some point of it ploughs it.
pub fn ploughs(snow_ft: f64) -> bool {
    snow_ft > PLOUGHS_FT
}

/// A hollow a truck's body leaves in the snow is drawn as a patch of `PATCH_SIDE` by `PATCH_SIDE` points, out to its
/// rim's foot, `PATCH_REACH_FT` past its edge (`PATCH_SIDE`, `PATCH_REACH_FT`).
pub const PATCH_SIDE: usize = 4;
pub const PATCH_EACH: usize = PATCH_SIDE * PATCH_SIDE;
pub const PATCH_REACH_FT: f64 = SCOUR.rim_ft * 1.6 + 1.2;
/// The highest a hollow's rim's clumps stand, against its height: its own clumps, and the pile ahead of a body that
/// slides (`RIM_MOST`). Its lid stands `LID_RAISE` times that over the snow, over the highest clump.
pub const RIM_MOST: f64 = 1.6 * (1.0 + SCOUR.pile);
pub const LID_RAISE: f64 = 1.4;
/// The hollows fill in over the oldest eighth of their ring, as the tracks fade (`PATCH_FADE`).
pub const PATCH_FADE: usize = 1024;
const _: () = assert!(PATCH_FADE == (SCOUR_POOL / 8) && TRACK_FADE_SHARE == 0.125);

/// The way the body that left hollow `shape` went (`writePatch`'s `drag`): in the scene's axes (x, and game z
/// mirrored), then along the hollow and across it; nothing where it went straight in.
pub fn patch_drag(shape: &Scour) -> [f64; 4] {
    let (ax, az) = (shape.angle.sin(), shape.angle.cos());
    match shape.drag {
        Some(d) => [d[0], -d[1], d[0] * ax + d[1] * az, d[0] * az - d[1] * ax],
        None => [0.0; 4],
    }
}

/// The points of hollow `shape`'s patch (`writePatch`), rows along its width: each its place from the hollow's middle
/// along it and across it (feet), and game (x, z). Out to the rim's foot, and with a lid (`lid`) as far ahead along the
/// way the body went as the next lid will be laid (`scourLidFt`), over the hollows between.
pub fn patch_points(shape: &Scour, lid: bool) -> [[f64; 4]; PATCH_EACH] {
    let (ax, az) = (shape.angle.sin(), shape.angle.cos());
    let drag = patch_drag(shape);
    let ahead = if lid && shape.drag.is_some() { scour_lid_ft(shape.half_length_ft) + 1.0 } else { 0.0 };
    let u0 = -shape.half_length_ft - PATCH_REACH_FT + (drag[2] * ahead).min(0.0);
    let u1 = shape.half_length_ft + PATCH_REACH_FT + (drag[2] * ahead).max(0.0);
    let v0 = -shape.half_width_ft - PATCH_REACH_FT + (drag[3] * ahead).min(0.0);
    let v1 = shape.half_width_ft + PATCH_REACH_FT + (drag[3] * ahead).max(0.0);
    let mut out = [[0.0; 4]; PATCH_EACH];
    for j in 0..PATCH_SIDE {
        for i in 0..PATCH_SIDE {
            let u = u0 + (u1 - u0) * i as f64 / (PATCH_SIDE - 1) as f64;
            let v = v0 + (v1 - v0) * j as f64 / (PATCH_SIDE - 1) as f64;
            out[j * PATCH_SIDE + i] = [u, v, shape.x + ax * u + az * v, shape.z + az * u - ax * v];
        }
    }
    out
}

/// How far from a hollow's middle its patch reaches at the most, feet: for whether a hollow laid is on the map
/// (`writePatch`'s `covers` margin).
pub fn patch_reach_ft(shape: &Scour, lid: bool) -> f64 {
    let ahead = if lid && shape.drag.is_some() { scour_lid_ft(shape.half_length_ft) + 1.0 } else { 0.0 };
    shape.half_length_ft + PATCH_REACH_FT + ahead
}

/// When the ploughed snow's map is drawn, and about where (`createPloughMap`: `draw`, `covers`): only while some rut in
/// the ring ploughs the snow or some hollow is in it, and then again when such a piece is laid on it, when the eye has
/// gone `PLOUGH_MAP.redraw_ft` from where it was drawn about, or `PLOUGH_MAP.redraw_s` have passed, the snow deepening
/// and the oldest ruts filling in meanwhile; in a headset (`lite`) no more than every other frame.
#[derive(Debug, Clone, PartialEq)]
pub struct PloughMapClock {
    /// Where it was last drawn about (game x, z), how long ago, how many frames since, and whether a piece laid since is
    /// still to be drawn into it.
    drawn_at: Option<[f64; 2]>,
    since: f64,
    frames: u32,
    owed: bool,
}

impl Default for PloughMapClock {
    fn default() -> Self {
        PloughMapClock { drawn_at: None, since: f64::INFINITY, frames: 0, owed: false }
    }
}

impl PloughMapClock {
    /// The map's side, feet.
    pub const WIDTH_FT: f64 = PLOUGH_MAP.side as f64 * PLOUGH_MAP.texel_ft;

    /// A frame `dt` seconds on, the eye at game `eye`: `on` false leaves the map undrawn (the ruts each drawn by
    /// themselves), `laid` says a piece that ploughs the snow was laid on it since. Returns the map's corner (scene x,
    /// z: game z mirrored) when it must be drawn now: on whole points, so the snow does not swim as the eye moves.
    pub fn draw(&mut self, eye: [f64; 3], on: bool, dt: f64, laid: bool, lite: bool) -> Option<[f64; 2]> {
        self.since += dt;
        self.frames = self.frames.saturating_add(1);
        self.owed |= laid;
        if !on {
            self.drawn_at = None;
            self.owed = false;
            return None;
        }
        let moved = self.drawn_at.map_or(f64::INFINITY, |d| (eye[0] - d[0]).hypot(eye[2] - d[1]));
        if !(self.owed || moved > PLOUGH_MAP.redraw_ft || self.since > PLOUGH_MAP.redraw_s) || (lite && self.frames < 2) {
            return None;
        }
        self.drawn_at = Some([eye[0], eye[2]]);
        self.since = 0.0;
        self.frames = 0;
        self.owed = false;
        let step = PLOUGH_MAP.texel_ft;
        Some([((eye[0] - Self::WIDTH_FT / 2.0) / step).floor() * step, ((-eye[2] - Self::WIDTH_FT / 2.0) / step).floor() * step])
    }

    /// Whether game (x, z) lies on the map as it was last drawn, or within `margin_ft` of it; anywhere while it is not
    /// drawn (`covers`).
    pub fn covers(&self, x: f64, z: f64, margin_ft: f64) -> bool {
        let Some(d) = self.drawn_at else { return true };
        let half = Self::WIDTH_FT / 2.0 + margin_ft;
        (x - d[0]).abs() < half && (z - d[1]).abs() < half
    }

    /// Whether it is drawn now.
    pub fn drawn(&self) -> bool {
        self.drawn_at.is_some()
    }

    /// Drawn again the next time it is asked for, wherever the eye is: what was drawn into it is another ring's.
    pub fn forget(&mut self) {
        *self = PloughMapClock { frames: self.frames, ..Default::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rut_in_the_snow_is_its_trench_between_two_ridges_across() {
        assert!((CREST_FT - 1.25).abs() < 1e-12 && (LID_FT - 1.05).abs() < 1e-12 && (FOOT_FT - 2.25).abs() < 1e-12);
        // The lid lies inside the rut's own width, the ridges' feet outside it, and the six points run left to right.
        assert!(across_u(LID_FT) > 0.0 && across_u(-LID_FT) < 1.0);
        assert!(across_u(FOOT_FT) < 0.0 && across_u(-FOOT_FT) > 1.0);
        assert!(SNOW_ACROSS_FT.windows(2).all(|w| w[0] > w[1]));
        assert!((across_u(0.0) - 0.5).abs() < 1e-12);
        // A tire ploughs snow deeper than 0.07 ft (the course's own snow is thinner, game/snow-cover.js).
        const { assert!(PLOUGHS_FT > 0.06 && PLOUGHS_FT < 0.07) };
        assert!(!ploughs(PLOUGHS_FT) && ploughs(0.07));
        const { assert!(crate::snow_cover::SNOW_MAX_FT * crate::snow_cover::SNOW_TRACK_SHARE < PLOUGHS_FT) };
    }

    #[test]
    fn a_hollows_patch_reaches_its_rims_foot_and_its_lid_the_next_lid() {
        let shape = Scour { x: 10.0, z: 20.0, angle: 0.0, half_length_ft: 4.0, half_width_ft: 2.0, depth_ft: 0.5, drag: None };
        let p = patch_points(&shape, true);
        // Along game +z (angle 0), out to the rim's foot either way.
        assert!((p[0][0] + 4.0 + PATCH_REACH_FT).abs() < 1e-9 && (p[PATCH_EACH - 1][0] - 4.0 - PATCH_REACH_FT).abs() < 1e-9);
        assert!((p[0][3] - (20.0 - 4.0 - PATCH_REACH_FT)).abs() < 1e-9);
        assert!((p[0][2] - (10.0 - 2.0 - PATCH_REACH_FT)).abs() < 1e-9);
        assert_eq!(patch_drag(&shape), [0.0; 4]);
        // Dragged along +z, a lid reaches ahead as far as the next lid; one without does not.
        let dragged = Scour { drag: Some([0.0, 1.0]), ..shape };
        assert_eq!(patch_drag(&dragged), [0.0, -1.0, 1.0, 0.0]);
        let lid = patch_points(&dragged, true);
        let bare = patch_points(&dragged, false);
        assert!((lid[PATCH_EACH - 1][0] - bare[PATCH_EACH - 1][0] - scour_lid_ft(4.0) - 1.0).abs() < 1e-9);
        assert_eq!(lid[0][0], bare[0][0]);
        assert!(patch_reach_ft(&dragged, true) > patch_reach_ft(&dragged, false));
        // The highest clumps of a rim that piles ahead.
        assert!((RIM_MOST - 3.84).abs() < 1e-12);
    }

    #[test]
    fn the_map_is_drawn_when_a_rut_is_laid_the_eye_goes_16_ft_or_a_quarter_second_passes() {
        let mut m = PloughMapClock::default();
        // Not while nothing ploughs, and then it is drawn at once, about the eye, its corner on whole points.
        assert_eq!(m.draw([100.0, 5.0, 200.0], false, 0.016, true, false), None);
        assert!(m.covers(1e6, 1e6, 0.0), "anywhere while it is not drawn");
        let corner = m.draw([100.1, 5.0, 200.0], true, 0.016, false, false).expect("drawn");
        assert_eq!(corner, [100.0 - 256.0, -200.0 - 256.0]);
        assert!(m.drawn());
        assert!(m.covers(100.0 + 255.0, 200.0, 0.0) && !m.covers(100.0 + 257.0, 200.0, 0.0) && m.covers(100.0 + 257.0, 200.0, 2.0));
        // Not again next frame, unless a rut is laid on it.
        assert_eq!(m.draw([101.0, 5.0, 200.0], true, 0.016, false, false), None);
        assert!(m.draw([101.0, 5.0, 200.0], true, 0.016, true, false).is_some());
        // When the eye has gone 16 ft.
        assert_eq!(m.draw([110.0, 5.0, 200.0], true, 0.016, false, false), None);
        assert!(m.draw([118.0, 5.0, 200.0], true, 0.016, false, false).is_some());
        // Every quarter second besides.
        for _ in 0..15 {
            assert_eq!(m.draw([118.0, 5.0, 200.0], true, 0.016, false, false), None);
        }
        assert!(m.draw([118.0, 5.0, 200.0], true, 0.016, false, false).is_some());
        // In a headset no more than every other frame, the owed piece kept for the next.
        assert_eq!(m.draw([118.0, 5.0, 200.0], true, 0.016, true, true), None);
        assert!(m.draw([118.0, 5.0, 200.0], true, 0.016, false, true).is_some());
        // Undrawn, it forgets what it owed; forgotten, it is drawn again at once.
        m.draw([118.0, 5.0, 200.0], false, 0.016, true, false);
        assert!(!m.drawn());
        assert!(m.draw([118.0, 5.0, 200.0], true, 0.0, false, false).is_some());
        m.forget();
        assert!(m.draw([118.0, 5.0, 200.0], true, 0.0, false, false).is_some());
    }
}
