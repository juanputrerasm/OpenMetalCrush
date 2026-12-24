//! The recovery helicopter (HELI.BIN) and the pterodactyl (TERYL.BIN, an animated BIN of four wing frames, TERYL1 to
//! TERYL4, blended as every animated model is). Ports OpenMTM2 `src/render/heli-object.js` `createHelicopters`: one of
//! each per truck, hidden until a truck needs it, placed from the trucks' `heli` poses (omc-sim `heli_flight`) at the
//! heading plus half a turn.
//!
//! MTM2's HELI.BIN has its own two rotors, a front and a rear one: a see-through square each whose picture runs through
//! ROTOR1 to ROTOR8 (MRGL_TEXTURECYCLE), drawn as the model has them. Only a helicopter with no such part (the free
//! pack's) gets rotors from the port: a main one over the cabin and a tail rotor, turning fast, each with a faint disc
//! for the blur. The airframe and the rotors are drawn with the trucks (their instances
//! after the trucks'); the pterodactyl's wings by the morph drawer the AI life's birds use (evo_life.rs), its frames
//! weighted by the game's spline (omc-rules `keyframe_spline`).

use crate::scene::{Lighting, Material, MeshPart, SceneMesh};
use glam::{Mat4, Vec3};

/// A wing frame's time when the control file gives none: the stock TERYL.BIN's, four frames to the second-long flap
/// (`DEFAULT_FLAP_FRAME_SECONDS`).
pub const DEFAULT_FLAP_FRAME_SECONDS: f64 = 0.25;

/// A rotor: where its hub is on the airframe (game feet), its radius and blade chord (feet), how fast it turns
/// (radians a second), and whether it turns about the airframe's x axis (the tail's) rather than its y.
#[derive(Debug, Clone, Copy)]
pub struct Rotor {
    pub pos: [f32; 3],
    pub radius: f32,
    pub chord: f32,
    pub rate: f64,
    pub across: bool,
}

/// `MAIN_ROTOR`, `TAIL_ROTOR`.
pub const ROTORS: [Rotor; 2] = [
    Rotor { pos: [0.0, 4.9, 0.4], radius: 11.0, chord: 0.7, rate: 36.0, across: false },
    Rotor { pos: [0.55, 2.9, -9.7], radius: 2.2, chord: 0.35, rate: 60.0, across: true },
];

/// The blades' thickness, feet (`BoxGeometry(radius * 2, 0.06, chord)`).
const BLADE_FT: f32 = 0.06;
/// The disc's segments (`CircleGeometry(radius, 24)`).
const DISC_SEGMENTS: u32 = 24;

/// What the scene hands the renderer: the airframe as the look draws a model, and the pterodactyl with its frames.
#[derive(Debug, Clone, Default)]
pub struct HeliScene {
    pub airframe: Option<SceneMesh>,
    /// The airframe's model has its rotors (`hasOwnRotors`): the port adds none.
    pub own_rotors: bool,
    pub teryl: Option<crate::evo_life::EvoLifeScene>,
    /// TERYL.BIN's own frame time, seconds (`frameSeconds`).
    pub teryl_frame_seconds: f64,
}

/// A truck's recovery flight this frame (omc-sim `HeliVisual`): game feet, the heading, whether it is the pterodactyl.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeliDraw {
    pub pos: [f64; 3],
    pub heading: f64,
    pub teryl: bool,
}

/// The rotors' blades, a box of side 1 (each rotor's matrix sizes it): `MeshBasicMaterial({ color: 0x1c1c1c })`.
pub fn blade_mesh() -> SceneMesh {
    let mut m = SceneMesh::default();
    // Each face's outward normal and two edges whose cross product is it, so each face winds counter-clockwise outside.
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
    ];
    for (n, u, v) in faces {
        let base = m.vertex_count() as u32;
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            m.positions.extend((0..3).map(|k| 0.5 * (n[k] + a * u[k] + b * v[k])));
            m.normals.extend_from_slice(&n);
            m.uvs.extend_from_slice(&[0.0, 0.0]);
        }
        m.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let material = Material { color: [0x1c, 0x1c, 0x1c, 255], lighting: Lighting::Unlit, ..Default::default() };
    m.parts.push(MeshPart { first_index: 0, index_count: m.indices.len() as u32, material });
    m
}

/// The blur's disc, of radius 1 in the rotor's plane: `MeshBasicMaterial({ color: 0x909090, transparent: true,
/// opacity: 0.16, depthWrite: false, side: DoubleSide })`.
pub fn disc_mesh() -> SceneMesh {
    let mut m = SceneMesh::default();
    m.positions.extend_from_slice(&[0.0, 0.0, 0.0]);
    for k in 0..=DISC_SEGMENTS {
        let a = k as f32 / DISC_SEGMENTS as f32 * std::f32::consts::TAU;
        // `CircleGeometry` in x, y, then `rotateX(-PI / 2)`: y goes to -z.
        m.positions.extend_from_slice(&[a.cos(), 0.0, -a.sin()]);
    }
    let n = m.vertex_count();
    m.normals = [0.0, 1.0, 0.0].repeat(n);
    m.uvs = vec![0.0; n * 2];
    for k in 1..=DISC_SEGMENTS {
        m.indices.extend([0, k, k + 1]);
    }
    let material = Material { color: [0x90, 0x90, 0x90, (0.16f32 * 255.0).round() as u8], lighting: Lighting::Unlit, blended: true, double_sided: true, ..Default::default() };
    m.parts.push(MeshPart { first_index: 0, index_count: m.indices.len() as u32, material });
    m
}

/// The flight's root in the scene: at its place (z mirrored), turned to the heading plus half a turn (`update`).
pub fn root_matrix(h: &HeliDraw) -> Mat4 {
    Mat4::from_translation(Vec3::new(h.pos[0] as f32, h.pos[1] as f32, -h.pos[2] as f32)) * Mat4::from_rotation_y(-(h.heading + std::f64::consts::PI) as f32)
}

/// A rotor's blades and disc under `root`, turned `clock * rate` (`r.spin.rotation.y`), each sized from side 1 and
/// radius 1.
pub fn rotor_matrices(root: Mat4, r: &Rotor, clock: f64) -> (Mat4, Mat4) {
    let hub = Mat4::from_translation(Vec3::new(r.pos[0], r.pos[1], -r.pos[2]));
    // The tail's wrap: `rotation.z = PI / 2`.
    let wrap = if r.across { Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2) } else { Mat4::IDENTITY };
    let spin = Mat4::from_rotation_y((clock * r.rate).rem_euclid(std::f64::consts::TAU) as f32);
    let at = root * hub * wrap * spin;
    (at * Mat4::from_scale(Vec3::new(r.radius * 2.0, BLADE_FT, r.chord)), at * Mat4::from_scale(Vec3::new(r.radius, 1.0, r.radius)))
}

/// The pterodactyl's frames and their weights at `clock` (`keyframeWeights` with TERYL.BIN's frame time): the four a
/// spline reaches, the rest weighing nothing.
pub fn wing_weights(clock: f64, frames: usize, frame_seconds: f64) -> ([usize; 4], [f32; 4]) {
    if frames < 2 {
        return ([0; 4], [1.0, 0.0, 0.0, 0.0]);
    }
    let seconds = if frame_seconds > 0.0 { frame_seconds } else { DEFAULT_FLAP_FRAME_SECONDS };
    let w = omc_rules::keyframe_spline::keyframe_weights(clock, frames, seconds);
    let mut picked: Vec<(usize, f64)> = w.into_iter().enumerate().filter(|(_, x)| *x != 0.0).collect();
    picked.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    let (mut f, mut ws) = ([0usize; 4], [0f32; 4]);
    for (k, (i, x)) in picked.into_iter().take(4).enumerate() {
        f[k] = i;
        ws[k] = x as f32;
    }
    (f, ws)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blades_are_a_closed_box_wound_outward() {
        let m = blade_mesh();
        assert_eq!(m.triangle_count(), 12);
        for t in m.indices.chunks(3) {
            let p = |i: u32| Vec3::from_slice(&m.positions[i as usize * 3..i as usize * 3 + 3]);
            let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
            let centre = (a + b + c) / 3.0;
            assert!((b - a).cross(c - a).dot(centre) > 0.0, "a face winds inward");
        }
    }

    #[test]
    fn the_tail_rotor_turns_about_the_airframes_x_axis() {
        let h = HeliDraw { pos: [0.0; 3], heading: -std::f64::consts::PI, teryl: false };
        let root = root_matrix(&h);
        assert!(root.abs_diff_eq(Mat4::IDENTITY, 1e-6));
        let (_, disc) = rotor_matrices(root, &ROTORS[1], 0.0);
        // The disc's face (its y) lies along x.
        let face = disc.transform_vector3(Vec3::Y).normalize();
        assert!(face.x.abs() > 0.999);
        let (_, main) = rotor_matrices(root, &ROTORS[0], 1.0);
        assert!(main.transform_vector3(Vec3::Y).normalize().y > 0.999);
        assert!((main.w_axis.truncate() - Vec3::new(0.0, 4.9, -0.4)).length() < 1e-5);
    }

    #[test]
    fn the_wings_take_the_splines_four_frames() {
        let (f, w) = wing_weights(0.875, 4, 0.25);
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert!(f.contains(&3) && f.contains(&0));
        assert_eq!(wing_weights(0.0, 1, 0.25).1, [1.0, 0.0, 0.0, 0.0]);
    }
}
