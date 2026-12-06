//! Where the player's head goes in VR, ported from OpenMTM2 `src/game/vr/pose.js` (docs/VR.md, "The rig").
//!
//! Pure. Everything here is in the scene frame (right-handed, y up, looking down -z).
//! Quaternions are `[x, y, z, w]`; matrices are 4x4 column-major.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

pub fn quat_conjugate(q: [f64; 4]) -> [f64; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

/// `a * b`: rotation `b`, then `a`.
pub fn quat_multiply(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

/// Vector `v` rotated by unit quaternion `q`.
pub fn quat_rotate(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let [x, y, z, w] = q;
    let tx = 2.0 * (y * v[2] - z * v[1]);
    let ty = 2.0 * (z * v[0] - x * v[2]);
    let tz = 2.0 * (x * v[1] - y * v[0]);
    [v[0] + w * tx + y * tz - z * ty, v[1] + w * ty + z * tx - x * tz, v[2] + w * tz + x * ty - y * tx]
}

pub fn quat_from_yaw(yaw: f64) -> [f64; 4] {
    [0.0, (yaw * 0.5).sin(), 0.0, (yaw * 0.5).cos()]
}

/// Rotation of a rigid column-major 4x4 as a quaternion `[x, y, z, w]`.
pub fn quat_from_matrix(m: &[f64; 16]) -> [f64; 4] {
    let (m00, m10, m20) = (m[0], m[1], m[2]);
    let (m01, m11, m21) = (m[4], m[5], m[6]);
    let (m02, m12, m22) = (m[8], m[9], m[10]);
    let trace = m00 + m11 + m22;
    if trace > 0.0 {
        let s = 0.5 / (trace + 1.0).sqrt();
        [(m21 - m12) * s, (m02 - m20) * s, (m10 - m01) * s, 0.25 / s]
    } else if m00 > m11 && m00 > m22 {
        let s = 2.0 * (1.0 + m00 - m11 - m22).sqrt();
        [0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s]
    } else if m11 > m22 {
        let s = 2.0 * (1.0 + m11 - m00 - m22).sqrt();
        [(m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s]
    } else {
        let s = 2.0 * (1.0 + m22 - m00 - m11).sqrt();
        [(m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s]
    }
}

/// A column-major 4x4 from position, rotation quaternion and uniform scale.
pub fn compose_matrix(position: [f64; 3], q: [f64; 4], scale: f64) -> [f64; 16] {
    let [x, y, z, w] = q;
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    [
        (1.0 - 2.0 * (yy + zz)) * scale,
        2.0 * (xy + wz) * scale,
        2.0 * (xz - wy) * scale,
        0.0,
        2.0 * (xy - wz) * scale,
        (1.0 - 2.0 * (xx + zz)) * scale,
        2.0 * (yz + wx) * scale,
        0.0,
        2.0 * (xz + wy) * scale,
        2.0 * (yz - wx) * scale,
        (1.0 - 2.0 * (xx + yy)) * scale,
        0.0,
        position[0],
        position[1],
        position[2],
        1.0,
    ]
}

/// Transforms a point by a column-major 4x4 matrix.
pub fn transform_point(m: &[f64; 16], p: [f64; 3]) -> [f64; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

/// Brings an angle into `(-pi, pi]`.
pub fn wrap_angle(a: f64) -> f64 {
    let t = (a + PI) % TAU;
    (if t <= 0.0 { t + TAU } else { t }) - PI
}

fn smoothstep(lo: f64, hi: f64, x: f64) -> f64 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Heading a body with attitude `q` points its nose (-z) at.
pub fn heading_of_nose(q: [f64; 4]) -> f64 {
    let f = quat_rotate(q, [0.0, 0.0, -1.0]);
    (-f[0]).atan2(-f[2])
}

/// Heading of a head, taken from its right-hand axis so looking up or down does not skew calibration.
pub fn heading_of_head(q: [f64; 4]) -> f64 {
    let r = quat_rotate(q, [1.0, 0.0, 0.0]);
    (-r[2]).atan2(r[0])
}

/// Twist of quaternion `q` about +y, in `(-pi, pi]`.
pub fn twist_about_y(q: [f64; 4]) -> f64 {
    let sign = if q[3] < 0.0 { -1.0 } else { 1.0 };
    wrap_angle(2.0 * (q[1] * sign).atan2(q[3] * sign))
}

/// The player's driving position in tracking space metres (`calibrate`, `NO_CALIBRATION`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Calibration {
    pub position: [f64; 3],
    pub yaw: f64,
}

pub const NO_CALIBRATION: Calibration = Calibration { position: [0.0; 3], yaw: 0.0 };

pub fn calibrate(head_position: [f64; 3], head_quaternion: [f64; 4]) -> Calibration {
    Calibration { position: head_position, yaw: heading_of_head(head_quaternion) }
}

/// Places tracking space in the scene (`rigMatrix`): `rig = seat * S(scale) * Ry(-yaw0) * T(-head0)`.
pub fn rig_matrix(seat_position: [f64; 3], seat_quaternion: [f64; 4], cal: Calibration, scale: f64) -> [f64; 16] {
    let turn = quat_multiply(seat_quaternion, quat_from_yaw(-cal.yaw));
    let h = cal.position;
    let offset = quat_rotate(turn, [-h[0] * scale, -h[1] * scale, -h[2] * scale]);
    compose_matrix([seat_position[0] + offset[0], seat_position[1] + offset[1], seat_position[2] + offset[2]], turn, scale)
}

/// Rigid (unscaled) pose of a tracking-space pose `(pos_m, quat)` in the scene in feet, given a
/// `seat_position` (feet), `seat_quaternion`, `cal` (metres) and `scale` (`FEET_PER_METRE`).
/// Because scale is stripped from the rotation, view space stays in feet (docs/VR.md, "View space stays in feet").
pub fn tracking_pose_to_scene_feet(
    seat_position: [f64; 3],
    seat_quaternion: [f64; 4],
    cal: Calibration,
    scale: f64,
    pos_m: [f64; 3],
    quat: [f64; 4],
) -> ([f64; 3], [f64; 4]) {
    let rig_turn = quat_multiply(seat_quaternion, quat_from_yaw(-cal.yaw));
    let rel_ft = [(pos_m[0] - cal.position[0]) * scale, (pos_m[1] - cal.position[1]) * scale, (pos_m[2] - cal.position[2]) * scale];
    let rotated = quat_rotate(rig_turn, rel_ft);
    let world_pos = [seat_position[0] + rotated[0], seat_position[1] + rotated[1], seat_position[2] + rotated[2]];
    let world_quat = quat_multiply(rig_turn, quat);
    (world_pos, world_quat)
}

/// Converts a tracking-space position (metres) into seat-space metres (origin at calibrated head,
/// calibrated yaw removed), used by `wheel_steer` and menu raycasting.
pub fn tracking_to_seat_metres(cal: Calibration, pos_m: [f64; 3]) -> [f64; 3] {
    let rel = [pos_m[0] - cal.position[0], pos_m[1] - cal.position[1], pos_m[2] - cal.position[2]];
    quat_rotate(quat_from_yaw(-cal.yaw), rel)
}

/// Converts a tracking-space direction into seat-space direction.
pub fn tracking_dir_to_seat(cal: Calibration, dir: [f64; 3]) -> [f64; 3] {
    quat_rotate(quat_from_yaw(-cal.yaw), dir)
}

/// How fast the level heading closes on the nose's heading, 1/s.
const HEADING_RATE: f64 = 12.0;
/// A truck that moved this far in one frame was teleported (reset, helicopter).
pub const TELEPORT_FT: f64 = 20.0;

/// The heading a level camera follows (`createHorizonTracker`, docs/VR.md "Horizon lock").
#[derive(Debug, Clone, Default)]
pub struct HorizonTracker {
    yaw: Option<f64>,
    last: Option<[f64; 4]>,
}

impl HorizonTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.yaw = None;
        self.last = None;
    }

    pub fn yaw(&self) -> f64 {
        self.yaw.unwrap_or(0.0)
    }

    pub fn update(&mut self, q: [f64; 4], dt: f64) -> f64 {
        let forward = quat_rotate(q, [0.0, 0.0, -1.0]);
        let flat = forward[0].hypot(forward[2]);
        let nose = (-forward[0]).atan2(-forward[2]);
        let Some(prev_yaw) = self.yaw else {
            let y = if flat > 1e-3 { nose } else { 0.0 };
            self.yaw = Some(y);
            self.last = Some(q);
            return y;
        };
        let last = self.last.unwrap_or(q);
        let mut yaw = prev_yaw + twist_about_y(quat_multiply(q, quat_conjugate(last)));
        self.last = Some(q);
        let mut error = wrap_angle(nose - yaw);
        let inverted = quat_rotate(q, [0.0, 1.0, 0.0])[1] < 0.0;
        if inverted && error.abs() > FRAC_PI_2 {
            error = wrap_angle(error + PI);
        }
        yaw = wrap_angle(yaw + error * smoothstep(0.25, 0.6, flat) * (1.0 - (-dt * HEADING_RATE).exp()));
        self.yaw = Some(yaw);
        yaw
    }
}

const CHASE_FOLLOW_RATE: f64 = 4.0;
const CHASE_TURN_RATE: f64 = 8.0;

/// A level seat trailing the truck (`createChaseSeat`).
#[derive(Debug, Clone, Default)]
pub struct ChaseSeat {
    position: Option<[f64; 3]>,
    yaw: f64,
}

impl ChaseSeat {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.position = None;
    }

    /// `truck` in scene feet, `heading` in scene radians, `back` and `up` in feet.
    pub fn update(&mut self, truck: [f64; 3], heading: f64, back: f64, up: f64, dt: f64) -> ([f64; 3], f64) {
        let want = [truck[0] + heading.sin() * back, truck[1] + up, truck[2] + heading.cos() * back];
        let jumped = self.position.is_some_and(|p| {
            let dx = want[0] - p[0];
            let dy = want[1] - p[1];
            let dz = want[2] - p[2];
            (dx * dx + dy * dy + dz * dz).sqrt() > back + 10.0 * TELEPORT_FT
        });
        let Some(pos) = self.position.filter(|_| !jumped) else {
            self.position = Some(want);
            self.yaw = heading;
            return (want, heading);
        };
        let k = 1.0 - (-dt * CHASE_FOLLOW_RATE).exp();
        let next = [pos[0] + (want[0] - pos[0]) * k, pos[1] + (want[1] - pos[1]) * k, pos[2] + (want[2] - pos[2]) * k];
        self.position = Some(next);
        let (dx, dz) = (truck[0] - next[0], truck[2] - next[2]);
        let facing = if dx.hypot(dz) > 1.0 { (-dx).atan2(-dz) } else { heading };
        self.yaw = wrap_angle(self.yaw + wrap_angle(facing - self.yaw) * (1.0 - (-dt * CHASE_TURN_RATE).exp()));
        (next, self.yaw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibrated_head_lands_on_seat() {
        let head_pos = [0.2, 1.3, -0.4];
        let head_q = quat_from_yaw(0.7);
        let cal = calibrate(head_pos, head_q);
        let seat_pos = [10.0, 5.0, -20.0];
        let seat_q = quat_from_yaw(-0.3);
        let scale = crate::vr::FEET_PER_METRE;
        let m = rig_matrix(seat_pos, seat_q, cal, scale);
        let landed = transform_point(&m, head_pos);
        for i in 0..3 {
            assert!((landed[i] - seat_pos[i]).abs() < 1e-9, "{landed:?} vs {seat_pos:?}");
        }
        let (pos_ft, q_world) = tracking_pose_to_scene_feet(seat_pos, seat_q, cal, scale, head_pos, head_q);
        for i in 0..3 {
            assert!((pos_ft[i] - seat_pos[i]).abs() < 1e-9);
        }
        assert!((heading_of_head(q_world) - (-0.3)).abs() < 1e-9);
    }

    #[test]
    fn horizon_tracker_survives_pitch_through_vertical() {
        let mut h = HorizonTracker::new();
        let q0 = [0.0, 0.0, 0.0, 1.0];
        assert!((h.update(q0, 0.016)).abs() < 1e-9);
        // Pitch 90 deg nose up, then 180 deg inverted: yaw must stay near 0, not flip by PI.
        let pitch = |rad: f64| [(rad * 0.5).sin(), 0.0, 0.0, (rad * 0.5).cos()];
        for step in 1..=20 {
            let y = h.update(pitch(step as f64 * PI / 20.0), 0.016);
            assert!(y.abs() < 0.05, "step {step} yaw {y}");
        }
    }

    #[test]
    fn chase_seat_trails_behind_truck() {
        let mut c = ChaseSeat::new();
        let (p, yaw) = c.update([0.0, 0.0, 0.0], 0.0, 28.0, 8.0, 0.016);
        assert_eq!(p, [0.0, 8.0, 28.0]);
        assert!((yaw).abs() < 1e-9);
    }
}
