//! A truck placed from a simulation snapshot, ported from OpenMTM2 `src/render/truck-object.js` (`interpolatePose`, the
//! pose part of `update`): the body at the truck's pose, each wheel at its hub moved by the axle's travel and
//! articulation, turned by the steering and rolled by the tire's angle. The lamps are `glow`, the bars, shocks and
//! dented bodies `truck_parts`; the far stand-in comes with the enhanced phases.

use crate::frame::{game_mat3, nearest_copy, row_major, to_scene_matrix};
use glam::{DQuat, Mat4};

/// A truck's pose for drawing (the session's snapshot, game frame).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruckPose {
    pub pos: [f64; 3],
    /// Row-major body to world.
    pub matrix: [f64; 9],
    /// Per axle (front, rear): articulation (radians) and travel (feet).
    pub axles: [(f64, f64); 2],
    pub steer: f64,
    pub rear_steer: f64,
    /// Each tire's roll, radians.
    pub tire_angles: [f64; 4],
    /// The size the truck is drawn at against its own (Tiny trucks; truck-object.js `scale`), its travel that size's.
    /// Its model, hubs, hull and lamps stay the full size's, in the body's own frame.
    pub scale: f64,
}

impl Default for TruckPose {
    fn default() -> Self {
        TruckPose { pos: [0.0; 3], matrix: [0.0; 9], axles: [(0.0, 0.0); 2], steer: 0.0, rear_steer: 0.0, tire_angles: [0.0; 4], scale: 1.0 }
    }
}

impl TruckPose {
    /// The body's scene matrix at the size it is drawn.
    pub fn root(&self) -> Mat4 {
        let root = to_scene_matrix(&self.matrix, self.pos);
        if self.scale == 1.0 { root } else { root * Mat4::from_scale(glam::Vec3::splat(self.scale as f32)) }
    }

    /// Axle `k`'s articulation and its travel in the body's own frame, feet of the full size.
    pub fn axle(&self, k: usize) -> (f64, f64) {
        (self.axles[k].0, self.axles[k].1 / self.scale)
    }

    /// A place in the body's own frame (full-size feet, game axes) in the world.
    pub fn place(&self, p: [f64; 3]) -> [f64; 3] {
        let m = &self.matrix;
        std::array::from_fn(|r| self.pos[r] + (m[r * 3] * p[0] + m[r * 3 + 1] * p[1] + m[r * 3 + 2] * p[2]) * self.scale)
    }
}

/// Blends two snapshots for drawing: positions linearly (from the copy of the first beside the second), orientations by
/// quaternion (`interpolatePose`).
pub fn interpolate_pose(a: &TruckPose, b: &TruckPose, alpha: f64, world_ft: f64) -> TruckPose {
    // Past 1, `b` carried on along the way from `a` (a tick that came late, game/draw-time.js), to 2 at most
    // (truck-object.js `interpolatePose`).
    let t = alpha.clamp(0.0, 2.0);
    let qa = DQuat::from_mat3(&game_mat3(&a.matrix)).normalize();
    let qb = DQuat::from_mat3(&game_mat3(&b.matrix)).normalize();
    let m = glam::DMat3::from_quat(qa.slerp(qb, t));
    let lerp = |x: f64, y: f64| x + (y - x) * t;
    let from = nearest_copy(a.pos, b.pos, world_ft);
    TruckPose {
        pos: [lerp(from[0], b.pos[0]), lerp(from[1], b.pos[1]), lerp(from[2], b.pos[2])],
        matrix: row_major(&m),
        axles: [0, 1].map(|i| (lerp(a.axles[i].0, b.axles[i].0), lerp(a.axles[i].1, b.axles[i].1))),
        steer: lerp(a.steer, b.steer),
        rear_steer: lerp(a.rear_steer, b.rear_steer),
        tire_angles: b.tire_angles,
        scale: b.scale,
    }
}

/// The farthest a level object is drawn moving within a step (ft): one put somewhere else (a script's, a restart's) is
/// drawn there at once.
pub const OBJECT_JUMP_FT: f64 = 30.0;

/// A moved level object between its last two steps, on the trucks' draw time, so it keeps with the truck beside it
/// (object-pose.js `interpolateObject`).
pub fn interpolate_object(from: ([f64; 3], &[f64; 9]), to: ([f64; 3], &[f64; 9]), alpha: f64, world_ft: f64) -> ([f64; 3], [f64; 9]) {
    let t = alpha.clamp(0.0, 2.0);
    let was = nearest_copy(from.0, to.0, world_ft);
    let d = [to.0[0] - was[0], to.0[1] - was[1], to.0[2] - was[2]];
    if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > OBJECT_JUMP_FT * OBJECT_JUMP_FT {
        return (to.0, *to.1);
    }
    let pos = [was[0] + d[0] * t, was[1] + d[1] * t, was[2] + d[2] * t];
    if from.1 == to.1 {
        return (pos, *to.1);
    }
    let qa = DQuat::from_mat3(&game_mat3(from.1)).normalize();
    let qb = DQuat::from_mat3(&game_mat3(to.1)).normalize();
    (pos, row_major(&glam::DMat3::from_quat(qa.slerp(qb, t))))
}

/// The body's scene matrix, each wheel's (front right, front left, rear right, rear left) and each axle's (front,
/// rear: at the axle's middle, moved by its travel and turned by its articulation).
pub fn truck_matrices(pose: &TruckPose, hubs: &[[f64; 3]; 4], tire_lift: &[f64; 4]) -> (Mat4, [Mat4; 4], [Mat4; 2]) {
    let root = pose.root();
    let wheels = std::array::from_fn(|i| {
        let (a, travel) = pose.axle(if i < 2 { 0 } else { 1 });
        let [ax, _, az] = hubs[i];
        // The pivot at the hub: travel, articulation, steering; then the wheel's roll. Euler "ZYX" (0, -steer, a).
        let pivot = glam::Vec3::new((ax * a.cos()) as f32, (ax * a.sin() + travel + tire_lift[i]) as f32, -az as f32);
        let steer = if i < 2 { pose.steer } else { pose.rear_steer };
        root * Mat4::from_translation(pivot)
            * Mat4::from_rotation_z(a as f32)
            * Mat4::from_rotation_y(-steer as f32)
            * Mat4::from_rotation_x(-pose.tire_angles[i] as f32)
    });
    let axles = std::array::from_fn(|k| {
        let (a, travel) = pose.axle(k);
        root * Mat4::from_translation(glam::Vec3::new(0.0, travel as f32, -hubs[k * 2][2] as f32)) * Mat4::from_rotation_z(a as f32)
    });
    (root, wheels, axles)
}

/// The wheels with a mode's wobble (truck-object.js `update`: a damaged wheel, Combat's `setTire`, wobbles on its hub as
/// it turns, its pivot turned by `wob * 0.07 * sin(spin)` about y and `wob * 0.09 * sin(spin + 1.3)` about z); a wheel
/// without wobble keeps `wheels`' matrix.
pub fn wobbled_wheels(pose: &TruckPose, hubs: &[[f64; 3]; 4], tire_lift: &[f64; 4], wobble: [f32; 4], wheels: [Mat4; 4]) -> [Mat4; 4] {
    if wobble.iter().all(|w| *w == 0.0) {
        return wheels;
    }
    let root = pose.root();
    std::array::from_fn(|i| {
        let wob = wobble[i] as f64;
        if wob == 0.0 {
            return wheels[i];
        }
        let (a, travel) = pose.axle(if i < 2 { 0 } else { 1 });
        let [ax, _, az] = hubs[i];
        let pivot = glam::Vec3::new((ax * a.cos()) as f32, (ax * a.sin() + travel + tire_lift[i]) as f32, -az as f32);
        let steer = if i < 2 { pose.steer } else { pose.rear_steer };
        let spin = pose.tire_angles[i];
        root * Mat4::from_translation(pivot)
            * Mat4::from_rotation_z((a + wob * 0.09 * (spin + 1.3).sin()) as f32)
            * Mat4::from_rotation_y((-steer + wob * 0.07 * spin.sin()) as f32)
            * Mat4::from_rotation_x(-spin as f32)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    #[test]
    fn halfway_between_two_poses_and_across_the_seam() {
        let a = TruckPose { pos: [8190.0, 0.0, 10.0], matrix: ID, ..Default::default() };
        let b = TruckPose { pos: [2.0, 0.0, 10.0], matrix: ID, ..Default::default() };
        let p = interpolate_pose(&a, &b, 0.5, 8192.0);
        assert!(p.pos[0].abs() < 1e-9, "from 8190 (-2 beside 2) to 2: {:?}", p.pos);
        assert!((p.matrix[0] - 1.0).abs() < 1e-12);
    }

    #[test]
    fn the_wheels_stand_at_their_hubs_in_the_scene() {
        let pose = TruckPose { pos: [100.0, 5.0, 200.0], matrix: ID, axles: [(0.0, -1.0), (0.0, -1.0)], ..Default::default() };
        let hubs = [[3.0, 0.0, 5.0], [-3.0, 0.0, 5.0], [3.0, 0.0, -5.0], [-3.0, 0.0, -5.0]];
        let (_, w, _) = truck_matrices(&pose, &hubs, &[0.0; 4]);
        let fr = w[0].w_axis;
        assert_eq!((fr.x, fr.y, fr.z), (103.0, 4.0, -205.0));
    }

    #[test]
    fn a_tiny_truck_is_drawn_a_quarter_the_size_about_its_origin() {
        // tests/tiny.test.mjs: its travel is the small truck's own feet, its hubs the model's.
        let pose = TruckPose { pos: [100.0, 5.0, 200.0], matrix: ID, axles: [(0.0, -0.25), (0.0, -0.25)], scale: 0.25, ..Default::default() };
        let hubs = [[4.0, 0.0, 8.0], [-4.0, 0.0, 8.0], [4.0, 0.0, -8.0], [-4.0, 0.0, -8.0]];
        let (body, w, _) = truck_matrices(&pose, &hubs, &[0.0; 4]);
        let fr = w[0].w_axis;
        assert_eq!((fr.x, fr.y, fr.z), (101.0, 4.75, -202.0));
        assert_eq!(body.x_axis.truncate().length(), 0.25);
        assert_eq!(pose.place([4.0, -1.0, 8.0]), [101.0, 4.75, 202.0]);
        assert_eq!(interpolate_pose(&pose, &pose, 0.5, 8192.0).scale, 0.25);
    }
}

#[cfg(test)]
mod object_tests {
    use super::*;

    const STILL: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    #[test]
    fn a_moved_object_is_drawn_between_its_steps_across_the_seam_and_never_sweeps_a_teleport() {
        let quarter = [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0];
        let (pos, m) = interpolate_object(([8190.0, 10.0, 5.0], &STILL), ([0.0, 12.0, 5.0], &quarter), 0.5, 8192.0);
        assert_eq!(pos, [-1.0, 11.0, 5.0]);
        assert!((m[0] - 0.5f64.sqrt()).abs() < 1e-9 && (m[2] - 0.5f64.sqrt()).abs() < 1e-9, "{m:?}");
        // At rest its matrix is kept as it is, to the bit.
        assert_eq!(interpolate_object(([1.0; 3], &quarter), ([1.0; 3], &quarter), 1.7, 8192.0), ([1.0; 3], quarter));
        assert_eq!(interpolate_object(([0.0; 3], &STILL), ([500.0, 0.0, 0.0], &quarter), 0.5, 8192.0), ([500.0, 0.0, 0.0], quarter));
    }
}
