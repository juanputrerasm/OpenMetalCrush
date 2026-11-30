//! The game frame to the scene frame (OpenMTM2 `src/shared/scene-frame.js`): the one conversion between the
//! simulation's feet (x right, y up, z forward, left-handed) and the picture (z mirrored, right-handed).

use glam::{DMat3, DVec3, Mat4};

/// A game-frame point to the scene.
pub fn to_scene(p: [f64; 3]) -> DVec3 {
    DVec3::new(p[0], p[1], -p[2])
}

/// A row-major game-frame rotation (body to world) and a position (game feet) to a scene matrix: R_scene = S R S.
pub fn to_scene_matrix(m: &[f64; 9], pos: [f64; 3]) -> Mat4 {
    let cols = [
        [m[0], m[3], -m[6], 0.0],
        [m[1], m[4], -m[7], 0.0],
        [-m[2], -m[5], m[8], 0.0],
        [pos[0], pos[1], -pos[2], 1.0],
    ];
    Mat4::from_cols_array_2d(&cols.map(|c| c.map(|v| v as f32)))
}

/// A row-major game rotation as a glam matrix (columns are the body axes in the world).
pub fn game_mat3(m: &[f64; 9]) -> DMat3 {
    DMat3::from_cols(DVec3::new(m[0], m[3], m[6]), DVec3::new(m[1], m[4], m[7]), DVec3::new(m[2], m[5], m[8]))
}

/// Back to row-major.
pub fn row_major(m: &DMat3) -> [f64; 9] {
    [m.x_axis.x, m.y_axis.x, m.z_axis.x, m.x_axis.y, m.y_axis.y, m.z_axis.y, m.x_axis.z, m.y_axis.z, m.z_axis.z]
}

/// `pos` moved by whole worlds to the copy nearest `to` (the world is a torus; scene-frame.js `nearestCopy`).
pub fn nearest_copy(pos: [f64; 3], to: [f64; 3], world_ft: f64) -> [f64; 3] {
    let shift = |v: f64, r: f64| {
        let d = ((v - r + world_ft / 2.0) % world_ft + world_ft) % world_ft - world_ft / 2.0;
        d - (v - r)
    };
    [pos[0] + shift(pos[0], to[0]), pos[1], pos[2] + shift(pos[2], to[2])]
}
