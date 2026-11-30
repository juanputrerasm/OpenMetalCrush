//! The fly-by camera (not the game's), ported from OpenMTM2 `src/game/fly-camera.js`: a look around a track with no
//! truck and no race. Game frame and units: feet, x right, y up, z forward; angles in radians, `yaw` 0 looking along +z
//! and growing toward +x, `pitch` positive upward.
//!
//! Three ways of flying it, by scheme (`settings::FlyControls`):
//!
//! - Traxx: JSTrackViewer's camera (its src/nav.js; its keys, at the port's own slower rates): move along the ground
//!   heading, turn, climb and sink, tilt; the mouse looks around and the wheel zooms.
//! - Tv: a craft, as in Terminal Velocity: it always moves the way it points, at a speed the throttle sets; the stick
//!   pitches and turns it, and it banks into its turns.
//! - Hb: Hellbender: flown as Tv with its own keys, and a turbo thrust while its key is held.
//!
//! Every speed and rate here is the port's own.

use crate::cameras::Straight;
use crate::replay::nearest_copy;
use crate::settings::FlyControls;
use std::f64::consts::PI;

pub const FLY_SCHEMES: &[FlyControls] = FlyControls::ALL;

const DEG: f64 = PI / 180.0;
/// JSTrackViewer's own rates (3000 and 2000 world units a second, 80 and 60 degrees) cross a track in five seconds,
/// which suits a map viewer and is far too fast inside the world: these are the port's, about a fast truck's pace.
pub const TRAXX_MOVE_FT_S: f64 = 300.0;
pub const TRAXX_CLIMB_FT_S: f64 = 150.0;
pub const TURN_RAD_S: f64 = 55.0 * DEG;
pub const PITCH_RAD_S: f64 = 40.0 * DEG;
pub const PITCH_LIMIT: f64 = 85.0 * DEG;
/// JSTrackViewer: radians a pixel of mouse drag turns and tilts the view.
pub const MOUSE_YAW_RAD: f64 = 0.3 * DEG;
pub const MOUSE_PITCH_RAD: f64 = 0.25 * DEG;
pub const ZOOM_MIN: f64 = 0.5;
pub const ZOOM_MAX: f64 = 8.0;
pub const ZOOM_STEP: f64 = 1.1;
/// The craft: its speed at full throttle, how fast the throttle moves.
pub const CRAFT_MAX_FT_S: f64 = 600.0;
pub const THROTTLE_PER_S: f64 = 0.5;
/// How much faster the craft goes while the turbo thrust is held.
pub const TURBO_FACTOR: f64 = 2.5;
/// Its bank in a full turn.
pub const BANK_RAD: f64 = 25.0 * DEG;
/// How fast it leans into a turn and levels out of one: slowly, so the horizon does not snap.
pub const ROLL_RAD_S: f64 = 25.0 * DEG;
/// How far above the ground the camera is kept, ft.
pub const GROUND_CLEARANCE_FT: f64 = 6.0;

fn wrap_angle(a: f64) -> f64 {
    a.rem_euclid(2.0 * PI)
}

/// The fly camera's state (`createFlyCamera`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlyCamera {
    pub pos: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    /// The craft's throttle, 0..1.
    pub throttle: f64,
    /// The lens's zoom, 1 the base field of view.
    pub zoom: f64,
}

impl FlyCamera {
    /// A camera at `pos`, looking along `yaw`. A craft starts at a third of its throttle.
    pub fn new(pos: [f64; 3], yaw: f64, pitch: f64) -> FlyCamera {
        FlyCamera { pos, yaw: wrap_angle(yaw), pitch, roll: 0.0, throttle: 1.0 / 3.0, zoom: 1.0 }
    }
}

impl Default for FlyCamera {
    fn default() -> Self {
        FlyCamera::new([0.0; 3], 0.0, 0.0)
    }
}

/// The camera's input for a step (input/fly_controls.rs `fly_input`, plus the mouse): the axes in -1..1, `turbo` 0 or
/// 1, `look_x` and `look_y` in pixels of mouse drag, `zoom` in wheel notches.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FlyInput {
    pub pitch: f64,
    pub yaw: f64,
    pub roll: f64,
    pub throttle: f64,
    pub turbo: f64,
    /// `move`: forward and back along the heading (Traxx).
    pub travel: f64,
    pub climb: f64,
    pub look_x: f64,
    pub look_y: f64,
    pub zoom: f64,
}

/// The unit vector the camera looks along, in the game frame.
pub fn fly_forward(camera: &FlyCamera) -> [f64; 3] {
    let c = camera.pitch.cos();
    [camera.yaw.sin() * c, camera.pitch.sin(), camera.yaw.cos() * c]
}

/// Move the camera by `dt` seconds of `input`. `ground_at(x, z)` gives the ground's height where the camera is; it is
/// kept `GROUND_CLEARANCE_FT` above it.
pub fn step_fly_camera(camera: &mut FlyCamera, i: &FlyInput, dt: f64, scheme: FlyControls, ground_at: Option<&dyn Fn(f64, f64) -> f64>) {
    camera.yaw = wrap_angle(camera.yaw + i.yaw * TURN_RAD_S * dt + i.look_x * MOUSE_YAW_RAD);
    camera.pitch = (camera.pitch + i.pitch * PITCH_RAD_S * dt - i.look_y * MOUSE_PITCH_RAD).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    if i.zoom != 0.0 {
        camera.zoom = (camera.zoom * ZOOM_STEP.powf(i.zoom)).clamp(ZOOM_MIN, ZOOM_MAX);
    }
    if scheme == FlyControls::Traxx {
        camera.roll = 0.0;
        let step = i.travel * TRAXX_MOVE_FT_S * dt;
        camera.pos[0] += camera.yaw.sin() * step;
        camera.pos[2] += camera.yaw.cos() * step;
        camera.pos[1] += i.climb * TRAXX_CLIMB_FT_S * dt;
    } else {
        camera.throttle = (camera.throttle + i.throttle * THROTTLE_PER_S * dt).clamp(0.0, 1.0);
        // It banks into a turn, and the roll keys lean it further; with neither it levels out.
        let wanted = (i.yaw * BANK_RAD + i.roll * 2.0 * BANK_RAD).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        let most = ROLL_RAD_S * dt;
        camera.roll += (wanted - camera.roll).clamp(-most, most);
        let f = fly_forward(camera);
        let step = camera.throttle * CRAFT_MAX_FT_S * if i.turbo > 0.0 { TURBO_FACTOR } else { 1.0 } * dt;
        for (p, d) in camera.pos.iter_mut().zip(f) {
            *p += d * step;
        }
    }
    if let Some(g) = ground_at {
        camera.pos[1] = camera.pos[1].max(g(camera.pos[0], camera.pos[2]) + GROUND_CLEARANCE_FT);
    }
}

/// The scheme after `scheme`, going round.
pub fn next_fly_scheme(scheme: FlyControls) -> FlyControls {
    let k = FLY_SCHEMES.iter().position(|&s| s == scheme).map_or(0, |k| k + 1);
    FLY_SCHEMES[k % FLY_SCHEMES.len()]
}

// Following the course: the camera is carried along the track's course, a set height over the ground, looking ahead.
// The course's straights are joined end to start (the turns between them are cut straight across), and the last back
// to the first unless the course is open (a rally from A to B), where the tour starts over at its beginning. Every
// figure here is the port's.

pub const TOUR_FT_S: f64 = 90.0;
pub const TOUR_MIN_FT_S: f64 = 20.0;
pub const TOUR_MAX_FT_S: f64 = 400.0;
/// How fast the Up and Down keys change the tour's speed, ft/s each second.
pub const TOUR_SPEED_PER_S: f64 = 80.0;
pub const TOUR_HEIGHT_FT: f64 = 28.0;
pub const TOUR_LOOK_AHEAD_FT: f64 = 160.0;
pub const TOUR_PITCH: f64 = -0.14;

/// The course as a path to follow (`createCourseTour`): its points `[x, z]`, the lengths between them, where the tour
/// is along it and how fast it goes.
#[derive(Debug, Clone, PartialEq)]
pub struct CourseTour {
    pub points: Vec<[f64; 2]>,
    pub lengths: Vec<f64>,
    pub total: f64,
    pub open: bool,
    /// Feet along the path.
    pub at: f64,
    /// ft/s.
    pub speed: f64,
}

impl CourseTour {
    /// The course as a path to follow, or None when there is none.
    pub fn new(course: &[Straight], open: bool) -> Option<CourseTour> {
        let mut points: Vec<[f64; 2]> = Vec::new();
        for seg in course {
            for p in [seg.start_ft, seg.end_ft] {
                let far = points.last().is_none_or(|last| (last[0] - p[0]).hypot(last[1] - p[2]) > 1.0);
                if far {
                    points.push([p[0], p[2]]);
                }
            }
        }
        if points.len() < 2 {
            return None;
        }
        if !open {
            points.push(points[0]);
        }
        let lengths: Vec<f64> = points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).collect();
        let total: f64 = lengths.iter().sum();
        (total > 0.0).then_some(CourseTour { points, lengths, total, open, at: 0.0, speed: TOUR_FT_S })
    }

    /// The point `distance` feet along the tour, `[x, z]`, going round (or starting over, on an open course).
    pub fn point(&self, distance: f64) -> [f64; 2] {
        let mut d = distance.rem_euclid(self.total);
        let n = self.lengths.len();
        for (i, &len) in self.lengths.iter().enumerate() {
            if d <= len || i == n - 1 {
                let t = if len > 0.0 { (d / len).min(1.0) } else { 0.0 };
                let (a, b) = (self.points[i], self.points[i + 1]);
                return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            }
            d -= len;
        }
        self.points[0]
    }

    /// Put the tour at the point of the course nearest (x, z), so following begins where the camera is.
    pub fn start_near(&mut self, x: f64, z: f64) {
        let (mut best, mut best_distance) = (0.0, f64::INFINITY);
        let mut d = 0.0;
        while d < self.total {
            let p = self.point(d);
            let gap = (p[0] - x).hypot(p[1] - z);
            if gap < best_distance {
                best_distance = gap;
                best = d;
            }
            d += 16.0;
        }
        self.at = best;
    }

    /// Carry the camera `dt` seconds along the tour. `input.travel` or `input.throttle` (or the pitch keys, Up faster)
    /// changes the speed. The camera eases to its place and its heading, so joining the course and its corners are not
    /// jumps. `world_ft` is the size of the world, which wraps.
    pub fn step(&mut self, camera: &mut FlyCamera, dt: f64, input: &FlyInput, ground_at: Option<&dyn Fn(f64, f64) -> f64>, world_ft: f64) {
        let change = [input.travel, input.throttle, -input.pitch].into_iter().find(|&v| v != 0.0).unwrap_or(0.0);
        self.speed = (self.speed + change * TOUR_SPEED_PER_S * dt).clamp(TOUR_MIN_FT_S, TOUR_MAX_FT_S);
        self.at = (self.at + self.speed * dt) % self.total;
        let here = self.point(self.at);
        let ahead = self.point(self.at + TOUR_LOOK_AHEAD_FT);
        // The ground under the camera and a little ahead, so a rise is climbed before it is met.
        let ground = match ground_at {
            Some(g) => {
                let (a, b) = (self.point(self.at + 40.0), self.point(self.at + 80.0));
                g(here[0], here[1]).max(g(a[0], a[1])).max(g(b[0], b[1]))
            }
            None => 0.0,
        };
        let ease = (dt * 3.0).min(1.0);
        // The world is a torus: the camera goes to the copy of its place on the course that is nearest it, so a course
        // (or a camera) that crosses the world's edge is followed across it and not back round the world.
        let near = nearest_copy([here[0], 0.0, here[1]], camera.pos, world_ft);
        let look_at = nearest_copy([ahead[0], 0.0, ahead[1]], camera.pos, world_ft);
        camera.pos[0] += (near[0] - camera.pos[0]) * ease;
        camera.pos[2] += (near[2] - camera.pos[2]) * ease;
        camera.pos[1] += (ground + TOUR_HEIGHT_FT - camera.pos[1]) * (dt * 2.0).min(1.0);
        if let Some(g) = ground_at {
            camera.pos[1] = camera.pos[1].max(g(camera.pos[0], camera.pos[2]) + GROUND_CLEARANCE_FT);
        }
        let wanted = (look_at[0] - camera.pos[0]).atan2(look_at[2] - camera.pos[2]);
        let turn = (wanted - camera.yaw).sin().atan2((wanted - camera.yaw).cos());
        camera.yaw = wrap_angle(camera.yaw + turn * (dt * 2.5).min(1.0));
        camera.pitch += (TOUR_PITCH - camera.pitch) * (dt * 2.0).min(1.0);
        camera.roll += (0.0 - camera.roll) * (dt * 2.0).min(1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::fly_controls::fly_input;
    use std::collections::HashSet;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} is not {b}");
    }
    fn keys(codes: &[&str]) -> HashSet<String> {
        codes.iter().map(|c| c.to_string()).collect()
    }
    fn step(cam: &mut FlyCamera, i: FlyInput, dt: f64, scheme: FlyControls) {
        step_fly_camera(cam, &i, dt, scheme, None);
    }
    use FlyControls::{Hb, Traxx, Tv};

    #[test]
    fn traxx_the_arrows_move_along_the_heading_and_turn_a_and_z_climb_and_sink() {
        let mut cam = FlyCamera::new([100.0, 50.0, 100.0], 0.0, 0.0);
        step(&mut cam, fly_input(Traxx, &keys(&["ArrowUp", "KeyA"])), 0.5, Traxx);
        near(cam.pos[0], 100.0);
        near(cam.pos[2], 100.0 + TRAXX_MOVE_FT_S * 0.5);
        near(cam.pos[1], 50.0 + TRAXX_CLIMB_FT_S * 0.5);
        step(&mut cam, fly_input(Traxx, &keys(&["ArrowRight"])), 1.0, Traxx);
        near(cam.yaw, TURN_RAD_S);
        // Tilting the view does not change where the arrows take it: the move stays level.
        step(&mut cam, fly_input(Traxx, &keys(&["PageUp"])), 0.5, Traxx);
        let y = cam.pos[1];
        step(&mut cam, fly_input(Traxx, &keys(&["ArrowUp"])), 0.1, Traxx);
        near(cam.pos[1], y);
        assert_eq!(cam.roll, 0.0);
    }

    #[test]
    fn traxx_the_mouse_looks_within_85_degrees_and_the_wheel_zooms_within_its_range() {
        let mut cam = FlyCamera::default();
        step(&mut cam, FlyInput { look_y: -100000.0, ..Default::default() }, 0.0, Traxx);
        near(cam.pitch, PITCH_LIMIT);
        step(&mut cam, FlyInput { zoom: 1000.0, ..Default::default() }, 0.0, Traxx);
        assert_eq!(cam.zoom, ZOOM_MAX);
    }

    #[test]
    fn terminal_velocity_flies_where_it_points_up_is_nose_down_and_it_banks() {
        let mut cam = FlyCamera::new([0.0, 500.0, 0.0], 0.0, 0.0);
        cam.throttle = 1.0;
        step(&mut cam, FlyInput::default(), 1.0, Tv);
        near(cam.pos[2], CRAFT_MAX_FT_S);
        near(cam.pos[1], 500.0);
        step(&mut cam, fly_input(Tv, &keys(&["ArrowUp"])), 0.5, Tv);
        assert!(cam.pitch < 0.0 && cam.pos[1] < 500.0);
        step(&mut cam, fly_input(Tv, &keys(&["ArrowRight"])), 0.2, Tv);
        assert!(cam.roll > 0.0 && cam.yaw > 0.0);
        for _ in 0..100 {
            step(&mut cam, FlyInput::default(), 0.05, Tv);
        }
        near(cam.roll, 0.0);
        step(&mut cam, fly_input(Tv, &keys(&["KeyZ"])), 10.0, Tv);
        assert_eq!(cam.throttle, 0.0);
    }

    #[test]
    fn the_camera_stays_above_the_ground() {
        let mut cam = FlyCamera::default();
        let ground = |_: f64, _: f64| 120.0;
        step_fly_camera(&mut cam, &fly_input(Traxx, &keys(&["KeyZ"])), 5.0, Traxx, Some(&ground));
        near(cam.pos[1], 120.0 + GROUND_CLEARANCE_FT);
    }

    #[test]
    fn the_look_vector_and_the_scheme_cycle() {
        let f = fly_forward(&FlyCamera::new([0.0; 3], PI / 2.0, 0.0));
        near(f[0], 1.0);
        near(f[2], 0.0);
        assert_eq!(FLY_SCHEMES.iter().map(|&s| next_fly_scheme(s)).collect::<Vec<_>>(), vec![Tv, Hb, Traxx]);
    }

    #[test]
    fn hellbender_turbo_thrust() {
        let mut plain = FlyCamera::new([0.0, 100.0, 0.0], 0.0, 0.0);
        let mut fast = plain;
        plain.throttle = 1.0;
        fast.throttle = 1.0;
        step(&mut plain, FlyInput::default(), 1.0, Hb);
        step(&mut fast, FlyInput { turbo: 1.0, ..Default::default() }, 1.0, Hb);
        assert!((plain.pos[2] - CRAFT_MAX_FT_S).abs() < 1e-9);
        assert!((fast.pos[2] - CRAFT_MAX_FT_S * TURBO_FACTOR).abs() < 1e-9);
    }

    #[test]
    fn following_the_course_a_loop_of_straights_the_camera_carried_along_it() {
        // A square of four straights, 1000 ft a side.
        let seg = |a: [f64; 2], b: [f64; 2]| Straight { start_ft: [a[0], 0.0, a[1]], end_ft: [b[0], 0.0, b[1]] };
        let course = [
            seg([0.0, 0.0], [0.0, 1000.0]),
            seg([0.0, 1000.0], [1000.0, 1000.0]),
            seg([1000.0, 1000.0], [1000.0, 0.0]),
            seg([1000.0, 0.0], [0.0, 0.0]),
        ];
        let mut tour = CourseTour::new(&course, false).unwrap();
        assert_eq!(tour.total, 4000.0);
        assert_eq!(tour.point(500.0), [0.0, 500.0]);
        assert_eq!(tour.point(1500.0), [500.0, 1000.0]);
        assert_eq!(tour.point(4500.0), [0.0, 500.0], "round again");
        assert_eq!(CourseTour::new(&[], false), None);
        // An open course is not closed back to its start.
        assert_eq!(CourseTour::new(&course[..2], true).unwrap().total, 2000.0);
        assert_eq!(CourseTour::new(&course[..2], false).unwrap().total, 2000.0 + 1000f64.hypot(1000.0));
        // It starts where the camera is, and is carried on at the tour's speed.
        tour.start_near(990.0, 400.0);
        assert!((tour.at - 2600.0).abs() <= 16.0, "at {}", tour.at);
        let mut camera = FlyCamera::new([1000.0, 50.0, 400.0], 0.0, 0.0);
        let ground = |_: f64, _: f64| 20.0;
        for _ in 0..120 {
            tour.step(&mut camera, 1.0 / 60.0, &FlyInput::default(), Some(&ground), 8192.0);
        }
        assert!((tour.at - (2600.0 + 2.0 * TOUR_FT_S)).abs() < 20.0);
        assert!((camera.pos[0] - 1000.0).abs() < 5.0 && camera.pos[2] < 400.0 && camera.pos[2] > 150.0, "camera at {:?}", camera.pos);
        assert!((camera.pos[1] - (20.0 + TOUR_HEIGHT_FT)).abs() < 6.0, "height {}", camera.pos[1]);
        // Looking down the course, toward -z.
        assert!((camera.yaw.abs() - PI).abs() < 0.2, "yaw {}", camera.yaw);
        // Up goes faster.
        let before = tour.speed;
        tour.step(&mut camera, 0.5, &FlyInput { travel: 1.0, ..Default::default() }, Some(&ground), 8192.0);
        assert!(tour.speed > before);
    }
}
