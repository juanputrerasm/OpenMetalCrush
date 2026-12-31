//! Community Patch 4 beta 0.54 hotfix 4 on the surface models (docs/CP4_EXE_ANALYSIS.md 21 in OpenMTM2; its author
//! published no source code): the static models with a .SRF that the session registers as surface boxes (omc-sim
//! `Session::surface_box_sources`). The chase cameras keep their line of sight out of them (21.3) and follow a truck
//! round a loop built of them (21.4), and the racing line lies on them (21.5). Ports the pure part of OpenMTM2
//! `src/game/surface-models.js`; its `surfaceModelsFromBuild`, the mesh of those models, is omc-assets
//! `surface_models`, whose `segment_hit` is the `blocked` these take.

use crate::line_ground::{LineGround, SURFACE_FT};
use crate::race_line::LineSample;
use crate::cameras::BlockedFn;
use std::cmp::Ordering;

/// 21.3: the line of sight starts this far over the watched truck, and a camera stops this far short of a face, feet
/// (`SURFACE_SIGHT`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceSight {
    pub lift_ft: f64,
    pub margin_ft: f64,
}

pub const SURFACE_SIGHT: SurfaceSight = SurfaceSight { lift_ft: 1.0, margin_ft: 1.5 };

/// 21.3: `camera` (game feet) moved toward the target, `pos` lifted 1 ft, to 1.5 ft short of the first surface face
/// between them; `camera` itself when nothing is in the way (`clearSight`). `blocked(from, to)` is a mesh's
/// `segment_hit`.
pub fn clear_sight(blocked: Option<BlockedFn>, pos: [f64; 3], camera: [f64; 3]) -> [f64; 3] {
    clear_sight_with(blocked, pos, camera, &SURFACE_SIGHT)
}

pub fn clear_sight_with(blocked: Option<BlockedFn>, pos: [f64; 3], camera: [f64; 3], t: &SurfaceSight) -> [f64; 3] {
    let Some(blocked) = blocked else { return camera };
    let from = [pos[0], pos[1] + t.lift_ft, pos[2]];
    let Some(f) = blocked(from, camera) else { return camera };
    let d = [camera[0] - from[0], camera[1] - from[1], camera[2] - from[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len.partial_cmp(&0.01) != Some(Ordering::Greater) {
        return camera;
    }
    let keep = (f * len - t.margin_ft).max(0.0) / len;
    [from[0] + d[0] * keep, from[1] + d[1] * keep, from[2] + d[2] * keep]
}

/// 21.4's thresholds on the world y of the truck's up axis, the probe's length, the ramps and the ease (`LOOP_VIEW`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopViewRules {
    pub leave: f64,
    pub stay: f64,
    pub flip: f64,
    pub probe_ft: f64,
    pub ramp1: f64,
    pub ramp2: f64,
    pub ease_per_s: f64,
    pub ease_max_s: f64,
    pub least: f64,
}

pub const LOOP_VIEW: LoopViewRules =
    LoopViewRules { leave: 0.5, stay: 0.95, flip: 0.1, probe_ft: 10.0, ramp1: 0.4, ramp2: 0.3, ease_per_s: 4.0, ease_max_s: 0.25, least: 0.001 };

/// What `LoopView::update` takes: the truck's position and matrix (row-major, body to world), the view's distance
/// (ft), pitch after the ground's tilt and heading offset (radians), the frame time and the surface models'
/// `segment_hit`.
pub struct LoopViewInput<'a> {
    pub pos: [f64; 3],
    pub matrix: &'a [f64; 9],
    pub dist: f64,
    pub pitch: f64,
    pub offset: f64,
    pub dt: f64,
    pub blocked: Option<BlockedFn<'a>>,
}

/// 21.4: the chase camera on a loop, one per camera (`createLoopView`). `update` returns how much of the camera in
/// the truck's own frame to take (0 to 1; 0 leaves the camera as placed) and that camera.
#[derive(Debug, Clone, Default)]
pub struct LoopView {
    state: u8,
    share: f64,
}

impl LoopView {
    pub fn new() -> LoopView {
        LoopView::default()
    }

    pub fn reset(&mut self) {
        self.state = 0;
        self.share = 0.0;
    }

    pub fn update(&mut self, i: &LoopViewInput) -> (f64, Option<[f64; 3]>) {
        self.update_with(i, &LOOP_VIEW)
    }

    pub fn update_with(&mut self, i: &LoopViewInput, t: &LoopViewRules) -> (f64, Option<[f64; 3]>) {
        let (m, pos) = (i.matrix, i.pos);
        let u = m[4];
        match i.blocked {
            None => self.state = 0,
            Some(_) if u >= t.leave && (self.state == 0 || u >= t.stay) => self.state = 0,
            Some(blocked) if blocked(pos, [pos[0] - m[1] * t.probe_ft, pos[1] - m[4] * t.probe_ft, pos[2] - m[7] * t.probe_ft]).is_none() => {
                self.state = 0
            }
            Some(_) if u < t.flip => self.state = 2,
            Some(_) if u < t.leave && self.state == 0 => self.state = 1,
            Some(_) => {}
        }
        let mut want = 0.0;
        if self.state == 1 {
            want = ((t.leave - u) / t.ramp1).clamp(0.0, 1.0);
            if u >= t.leave {
                self.state = 0;
            }
        } else if self.state == 2 {
            want = ((t.stay - u) / t.ramp2).min(1.0);
            if want.partial_cmp(&0.0) != Some(Ordering::Greater) {
                self.state = 0;
                want = 0.0;
            }
        }
        let k = (t.ease_per_s * i.dt.min(t.ease_max_s)).min(1.0);
        self.share += k * (want - self.share);
        if !matches!(self.share.partial_cmp(&t.least), Some(Ordering::Greater | Ordering::Equal)) {
            self.share = 0.0;
            return (0.0, None);
        }
        let (up, back) = (i.pitch.sin() * i.dist, i.pitch.cos() * i.dist);
        let (c, s) = (i.offset.cos(), i.offset.sin());
        // Up (m1, m4, m7), forward (m2, m5, m8) and right (m0, m3, m6): the truck's axes in the world.
        let position = std::array::from_fn(|k| pos[k] + up * m[k * 3 + 1] - back * (c * m[k * 3 + 2] + s * m[k * 3]));
        (self.share, Some(position))
    }
}

/// 21.5: the windows the racing line looks for a surface in, under its own height and under the last, and the holds,
/// ft (`RACE_LINE_SURFACE`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RaceLineSurface {
    pub line_up_ft: f64,
    pub line_down_ft: f64,
    pub last_up_ft: f64,
    pub last_down_ft: f64,
    pub jump_ft: f64,
    pub drop_ft: f64,
}

pub const RACE_LINE_SURFACE: RaceLineSurface =
    RaceLineSurface { line_up_ft: 6.0, line_down_ft: 24.0, last_up_ft: 12.0, last_down_ft: 30.0, jump_ft: 40.0, drop_ft: 30.0 };

/// 21.5: a sampler of the racing line's heights with the running state the game keeps along the line
/// (`createLineHeights`). `ground(x, z)` is the ground; `blocked` the surface models' `segment_hit`, or None (then every
/// sample is the ground and the state is not touched).
pub struct LineHeights<'a> {
    ground: &'a dyn Fn(f64, f64) -> f64,
    blocked: Option<BlockedFn<'a>>,
    rules: RaceLineSurface,
    prev: f64,
    has: bool,
    boxes: Option<LineGround>,
}

impl<'a> LineHeights<'a> {
    pub fn new(ground: &'a dyn Fn(f64, f64) -> f64, blocked: Option<BlockedFn<'a>>) -> LineHeights<'a> {
        LineHeights { ground, blocked, rules: RACE_LINE_SURFACE, prev: 0.0, has: false, boxes: None }
    }

    /// With the level's ground boxes and ramps as ground too (CP4 beta 0.56), or None.
    pub fn on_boxes(mut self, boxes: Option<LineGround>) -> LineHeights<'a> {
        self.boxes = boxes;
        self
    }

    /// The sample at (x, z), `dist` feet from the one before: its height, and what it stands on where a gap between two
    /// decks may be bridged (None with surface models, or without boxes).
    pub fn sample(&mut self, x: f64, z: f64, c: f64, dist: f64) -> LineSample {
        let height = self.find(x, z, c, dist);
        LineSample { height, footing: if self.blocked.is_none() { self.boxes.as_ref().map(LineGround::footing) } else { None } }
    }

    /// The height at (x, z), `c` the line's own height there.
    pub fn height(&mut self, x: f64, z: f64, c: f64) -> f64 {
        self.find(x, z, c, 0.0)
    }

    fn find(&mut self, x: f64, z: f64, c: f64, dist: f64) -> f64 {
        let t = self.rules;
        let terrain = (self.ground)(x, z);
        let g = self.boxes.as_mut().map_or(terrain, |b| b.step(x, z, terrain, dist));
        let Some(blocked) = self.blocked else { return g };
        let surface = |top: f64, bottom: f64| blocked([x, top, z], [x, bottom, z]).map(|f| top + (bottom - top) * f);
        let (prev, has) = (self.prev, self.has);
        let a = surface(c + t.line_up_ft, c - t.line_down_ft);
        let b = if has { surface(prev + t.last_up_ft, prev - t.last_down_ft) } else { None };
        let r = match (has, b, a) {
            (true, Some(b), Some(a)) if (b - prev).abs() > (a - prev).abs() => a,
            (true, Some(b), _) => b,
            (_, _, Some(a)) if has && (a - prev).abs() > t.jump_ft && (a - prev).abs() > (g - prev).abs() => g,
            (_, _, Some(a)) => a,
            _ if has && prev - g > t.drop_ft => prev,
            _ => g,
        };
        self.prev = r;
        self.has = true;
        if let Some(b) = self.boxes.as_mut().filter(|_| r > g + SURFACE_FT) {
            b.lift(r);
        }
        r
    }
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/cp4-054-hotfix4.test.mjs: the cases on the loop view and the line heights' holds. Those on the
    // session and a mesh of surface models are omc-assets tests/cp4_054_hotfix4.rs.
    use super::*;
    use std::cell::Cell;
    use std::f64::consts::PI;

    /// A truck matrix (row-major, body to world) rolled `a` about the forward (z) axis: up = (-sin a, cos a, 0).
    fn rolled(a: f64) -> [f64; 9] {
        [a.cos(), -a.sin(), 0.0, a.sin(), a.cos(), 0.0, 0.0, 0.0, 1.0]
    }

    #[test]
    fn the_chase_view_on_a_loop_the_states_the_share_and_the_trucks_own_frame() {
        assert_eq!([LOOP_VIEW.leave, LOOP_VIEW.stay, LOOP_VIEW.flip, LOOP_VIEW.probe_ft], [0.5, 0.95, 0.1, 10.0]);
        let always = |_: [f64; 3], _: [f64; 3]| Some(0.5);
        let never = |_: [f64; 3], _: [f64; 3]| None;
        let mut view = LoopView::new();
        let mut at = |u: f64, blocked: BlockedFn, dt: f64| {
            let m = rolled(u.acos());
            view.update(&LoopViewInput { pos: [0.0; 3], matrix: &m, dist: 20.0, pitch: 0.0, offset: 0.0, dt, blocked: Some(blocked) })
        };
        // Upright: nothing.
        assert_eq!(at(1.0, &always, 0.1).0, 0.0);
        // Tipped to u = 0.3 over a surface model: state 1, wanted (0.5 - 0.3) / 0.4 = 0.5, eased by 4 x 0.1.
        let r = at(0.3, &always, 0.1);
        assert!((r.0 - 0.4 * 0.5).abs() < 1e-9);
        // Upside down: state 2, wanted min((0.95 + 1) / 0.3, 1) = 1.
        let before = r.0;
        let r = at(-1.0, &always, 0.1);
        assert!((r.0 - (before + 0.4 * (1.0 - before))).abs() < 1e-9);
        // Upside down, the camera 20 ft behind in the truck's frame: forward is +z, so it stands at -20 z.
        let p = r.1.unwrap();
        assert!((p[2] + 20.0).abs() < 1e-9 && p[0].abs() < 1e-9);
        // Coming back up past 0.95 lets go (the share eases out); no surface model under the truck lets go too.
        let r = at(0.97, &always, 0.1);
        assert!(r.0 < before + 0.4 * (1.0 - before));
        let m = rolled(PI);
        let mut other = LoopView::new();
        assert_eq!(other.update(&LoopViewInput { pos: [0.0; 3], matrix: &m, dist: 20.0, pitch: 0.0, offset: 0.0, dt: 0.1, blocked: Some(&never) }).0, 0.0);
        // The ease takes at most a quarter second of a frame.
        let mut slow = LoopView::new();
        let r = slow.update(&LoopViewInput { pos: [0.0; 3], matrix: &m, dist: 20.0, pitch: 0.0, offset: 0.0, dt: 5.0, blocked: Some(&always) });
        assert!((r.0 - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_chase_view_on_a_loop_pitch_up_the_trucks_up_axis_heading_offset_round_it() {
        let mut view = LoopView::new();
        let m = rolled(PI);
        let blocked = |_: [f64; 3], _: [f64; 3]| Some(0.5);
        // Upside down (up = (0, -1, 0) rolled 180 degrees), pitch 30 degrees: 10 ft along the truck's up, i.e. down.
        let r = view.update(&LoopViewInput { pos: [0.0, 100.0, 0.0], matrix: &m, dist: 20.0, pitch: PI / 6.0, offset: 0.0, dt: 1.0, blocked: Some(&blocked) });
        let p = r.1.unwrap();
        assert!((p[1] - 90.0).abs() < 1e-9, "{p:?}");
        assert!((p[2] + 20.0 * (PI / 6.0).cos()).abs() < 1e-9);
    }

    #[test]
    fn the_racing_lines_holds_the_last_height_over_a_drop_of_more_than_30_ft_the_ground_over_a_jump_of_more_than_40() {
        let surface: Cell<Option<f64>> = Cell::new(None);
        let ground = Cell::new(100.0);
        let blocked = |a: [f64; 3], b: [f64; 3]| match surface.get() {
            Some(s) if !(s > a[1] || s < b[1]) => Some((a[1] - s) / (a[1] - b[1])),
            _ => None,
        };
        let ground_at = |_: f64, _: f64| ground.get();
        let mut h = LineHeights::new(&ground_at, Some(&blocked));
        surface.set(Some(150.0));
        assert_eq!(h.height(0.0, 0.0, 150.0), 150.0);
        surface.set(None);
        // The ground 50 ft under the last height, no surface: the last is held.
        assert_eq!(h.height(0.0, 0.0, 150.0), 150.0);
        ground.set(140.0);
        assert_eq!(h.height(0.0, 0.0, 150.0), 140.0, "within 30 ft: the ground");
        // A surface 60 ft over the last (found under the line's own height) with the ground nearer the last: the ground.
        surface.set(Some(200.0));
        assert_eq!(h.height(0.0, 0.0, 200.0), 140.0);
    }

    #[test]
    fn without_surface_models_the_line_is_the_ground() {
        let ground = |_: f64, _: f64| 100.0;
        assert_eq!(LineHeights::new(&ground, None).height(1000.0, 1000.0, 121.0), 100.0);
        assert_eq!(RACE_LINE_SURFACE, RaceLineSurface { line_up_ft: 6.0, line_down_ft: 24.0, last_up_ft: 12.0, last_down_ft: 30.0, jump_ft: 40.0, drop_ft: 30.0 });
    }
}
