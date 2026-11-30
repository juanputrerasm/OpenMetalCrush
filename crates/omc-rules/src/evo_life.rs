//! 4x4 Evolution's "AI life" (OpenMTM2 `src/game/evo-life.js`; docs/EVO2_EXE_ANALYSIS.md 6.5; `CAILife`, 4x42.exe
//! 0x407770 to 0x40a270): 4 flocks of 8 birds (LIFE.POD's BIRD.SMF) on every level while the game's `ailife` setting
//! is on. Pure: the rules; the drawing is omc-render `evo_life` (render/evo-life.js). Game feet, y up.
//!
//! A flock starts at a random point of the computer drivers' line (else a random checkpoint), 20 ft up; every uniform
//! [60, 120] s it picks one of 5 modes: 0 and 1 fly along the line, forward or back, its target moving a point at a
//! time at a random 20 to 39 ft/s; 2 and 3 stay; 4 brings the target down to the ground under it. A bird is pulled to
//! the target, aligned to its flock and kept apart from vehicles or its mates, held within 24 ft/s on each axis, steered
//! back into a box round the target and between 10 and 48 ft over the ground; under the ground it sits for up to 12 s
//! and takes off when that runs out or a vehicle comes near; its wings run back and forth through the model's frames.
//! The port's choices (evo-life.js's): a vehicle's size is a truck's (`VEHICLE_SIZE_FT`); the flock steps every frame.

pub const FLOCKS: usize = 4;
pub const BIRDS: usize = 8;
const TARGET_K: f64 = 0.3;
const ALIGN_K: f64 = 0.1;
const SEPARATE_K: f64 = 0.3;
const MAX_SPEED: f64 = 24.0;
const TARGET_BOX_FT: f64 = 64.0;
const STEER: f64 = 20.0;
const LOW_FT: f64 = 10.0;
const HIGH_FT: f64 = 48.0;
const GLIDE_FT: f64 = 7.0;
const FLAP_K: f64 = 10.0;
const FLAP_BASE: f64 = 2.0;
/// A vehicle's size for the birds (the game's per-vehicle figure is not traced): about a truck's length.
pub const VEHICLE_SIZE_FT: f64 = 8.0;
const WORLD_FT: f64 = 8192.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Bird {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub separation: f64,
    /// The wing frame, fractional.
    pub frame: f64,
    pub opening: bool,
    pub sitting: bool,
    pub sit_time: f64,
    /// Nose up is negative, as the game's pitch.
    pub pitch: f64,
    pub height: f64,
    pub heading: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Flock {
    pub mode: u32,
    pub mode_time: f64,
    pub segment_time: f64,
    pub index: usize,
    pub target: [f64; 3],
    pub mean_vel: [f64; 3],
    pub birds: Vec<Bird>,
}

/// A level's life (`createEvoLife`).
pub struct EvoLife {
    pub flocks: Vec<Flock>,
    path: Vec<[f64; 3]>,
    lengths: Vec<f64>,
    frames: f64,
}

fn uniform(a: f64, b: f64, random: &mut dyn FnMut() -> f64) -> f64 {
    a + (b - a) * random()
}

fn pick_mode(flock: &mut Flock, random: &mut dyn FnMut() -> f64) {
    flock.mode = (random() * 5.0).floor() as u32;
    flock.mode_time = uniform(60.0, 120.0, random);
}

impl EvoLife {
    /// The life of a level, or None where it has none (fewer than 3 checkpoints, as the game). `path` the computer
    /// drivers' line, `frames` the bird model's frame count.
    pub fn new(path: &[[f64; 3]], checkpoints: &[[f64; 3]], frames: usize, random: &mut dyn FnMut() -> f64) -> Option<EvoLife> {
        if checkpoints.len() < 3 {
            return None;
        }
        let lengths = (0..path.len())
            .map(|i| {
                let (p, q) = (path[i], path[(i + 1) % path.len()]);
                ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2) + (q[2] - p[2]).powi(2)).sqrt()
            })
            .collect();
        let flocks = (0..FLOCKS)
            .map(|_| {
                let mut flock = Flock { mode: 0, mode_time: 0.0, segment_time: 0.0, index: 0, target: [0.0; 3], mean_vel: [0.0; 3], birds: Vec::new() };
                pick_mode(&mut flock, random);
                if !path.is_empty() {
                    flock.index = ((random() * path.len() as f64).floor() as usize).min(path.len() - 1);
                    flock.target = path[flock.index];
                } else {
                    flock.target = checkpoints[((random() * checkpoints.len() as f64).floor() as usize).min(checkpoints.len() - 1)];
                }
                flock.target[1] += 20.0;
                for _ in 0..BIRDS {
                    let pos = flock.target.map(|v| v + uniform(-40.0, 40.0, random));
                    let vel = [uniform(0.0, 20.0, random), uniform(0.0, 20.0, random), uniform(0.0, 20.0, random)];
                    let separation = uniform(3.0, 23.0, random);
                    let frame = (random() * 8.0).floor();
                    let heading = random() * std::f64::consts::PI * 2.0;
                    flock.birds.push(Bird { pos, vel, separation, frame, opening: false, sitting: false, sit_time: 0.0, pitch: 0.0, height: 0.0, heading });
                }
                flock
            })
            .collect();
        Some(EvoLife { flocks, path: path.to_vec(), lengths, frames: frames.max(1) as f64 })
    }

    /// Once a frame (`step`): `ground(x, z)` the height a bird stands on (the ground, or the water over it), `vehicles`
    /// the trucks' positions.
    pub fn step(&mut self, dt: f64, ground: &dyn Fn(f64, f64) -> f64, vehicles: &[[f64; 3]], random: &mut dyn FnMut() -> f64) {
        if dt.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            return;
        }
        let (path, lengths, frames) = (&self.path, &self.lengths, self.frames);
        for flock in &mut self.flocks {
            step_flock(flock, dt, ground, path, lengths, random);
            for b in 0..flock.birds.len() {
                step_bird(flock, b, dt, ground, vehicles, frames, random);
            }
        }
    }

    /// Every bird, flock by flock.
    pub fn birds(&self) -> impl Iterator<Item = &Bird> {
        self.flocks.iter().flat_map(|f| f.birds.iter())
    }
}

fn step_flock(flock: &mut Flock, dt: f64, ground: &dyn Fn(f64, f64) -> f64, path: &[[f64; 3]], lengths: &[f64], random: &mut dyn FnMut() -> f64) {
    flock.mode_time -= dt;
    flock.segment_time -= dt;
    if flock.mode_time < 0.0 {
        pick_mode(flock, random);
    }
    if flock.mode == 0 || flock.mode == 1 {
        if path.is_empty() {
            pick_mode(flock, random);
        } else if flock.segment_time < 0.0 {
            let n = path.len() as i64;
            let wrap = |i: i64| (((i % n) + n) % n) as usize;
            let speed = 20.0 + (random() * 20.0).floor();
            flock.segment_time = lengths[wrap(flock.index as i64)] / speed;
            flock.index = wrap(flock.index as i64 + if flock.mode == 0 { 1 } else { -1 });
            flock.target = path[flock.index];
        }
    } else if flock.mode == 4 {
        flock.target[0] = flock.target[0].rem_euclid(WORLD_FT);
        flock.target[2] = flock.target[2].rem_euclid(WORLD_FT);
        flock.target[1] = ground(flock.target[0], flock.target[2]);
    }
    let n = flock.birds.len() as f64;
    flock.mean_vel = [0, 1, 2].map(|a| flock.birds.iter().map(|b| b.vel[a]).sum::<f64>() / n);
}

fn step_bird(flock: &mut Flock, b: usize, dt: f64, ground: &dyn Fn(f64, f64) -> f64, vehicles: &[[f64; 3]], frames: f64, random: &mut dyn FnMut() -> f64) {
    let reach = 25f64.max((VEHICLE_SIZE_FT * 2.0).powi(2));
    let pos = flock.birds[b].pos;
    let near_vehicle = |v: &[f64; 3]| (pos[0] - v[0]).powi(2) + (pos[1] - v[1]).powi(2) + (pos[2] - v[2]).powi(2) <= reach;
    if flock.birds[b].sitting {
        let bird = &mut flock.birds[b];
        if bird.sit_time <= 0.0 || vehicles.iter().any(near_vehicle) {
            bird.sitting = false;
            bird.sit_time = 0.0;
            bird.vel = [0.0, 2.0, 0.0];
        } else {
            bird.sit_time -= dt;
        }
        return;
    }
    // Apart from the vehicles near it, or with none near, from its mates.
    let mut apart = [0.0; 3];
    let mut near = false;
    for v in vehicles.iter().filter(|v| near_vehicle(v)) {
        near = true;
        for a in 0..3 {
            apart[a] += pos[a] - v[a];
        }
    }
    if !near {
        let sep = flock.birds[b].separation;
        for (k, mate) in flock.birds.iter().enumerate() {
            if k == b {
                continue;
            }
            let d2 = (mate.pos[0] - pos[0]).powi(2) + (mate.pos[1] - pos[1]).powi(2) + (mate.pos[2] - pos[2]).powi(2);
            if d2 <= sep * sep {
                for a in 0..3 {
                    apart[a] += pos[a] - mate.pos[a];
                }
            }
        }
    }
    let (target, mean_vel) = (flock.target, flock.mean_vel);
    let bird = &mut flock.birds[b];
    for a in 0..3 {
        bird.vel[a] += ((target[a] - bird.pos[a]) * TARGET_K + (mean_vel[a] - bird.vel[a]) * ALIGN_K + apart[a] * SEPARATE_K) * dt;
        bird.vel[a] = bird.vel[a].clamp(-MAX_SPEED, MAX_SPEED);
        bird.pos[a] += bird.vel[a] * dt;
    }
    let floor = ground(bird.pos[0], bird.pos[2]);
    bird.height = bird.pos[1] - floor;
    let pull = STEER * dt;
    if bird.pos[0] > target[0] + TARGET_BOX_FT {
        bird.vel[0] -= pull;
    }
    if bird.pos[0] < target[0] - TARGET_BOX_FT {
        bird.vel[0] += pull;
    }
    if bird.pos[2] > target[2] + TARGET_BOX_FT {
        bird.vel[2] -= pull;
    }
    if bird.pos[2] < target[2] - TARGET_BOX_FT {
        bird.vel[2] += pull;
    }
    if bird.height > HIGH_FT {
        bird.vel[1] -= pull;
    }
    if bird.height < LOW_FT {
        bird.vel[1] += pull;
    }
    let across = bird.vel[0].hypot(bird.vel[2]);
    if across > 0.01 {
        bird.heading = bird.vel[0].atan2(bird.vel[2]);
    }
    bird.pitch = -bird.vel[1].atan2(across);
    if bird.height < 0.0 {
        bird.sitting = true;
        bird.sit_time = uniform(0.0, 12.0, random);
        bird.vel = [0.0; 3];
        bird.pos[1] = floor + 0.1;
        bird.pitch = 0.0;
        return;
    }
    // The wings.
    let climbing = bird.pitch > -1.57 && bird.pitch < 0.25;
    let mut k = if climbing { (bird.pitch / (std::f64::consts::PI / 2.0)).abs() } else { 0.0 };
    if bird.height < GLIDE_FT {
        k += 1.0 - bird.height / GLIDE_FT;
    }
    if bird.height >= GLIDE_FT && !climbing {
        return;
    }
    let rate = (k * FLAP_K * frames + frames * FLAP_BASE) * dt;
    if !bird.opening {
        if bird.frame >= 0.5 {
            bird.frame -= rate;
        } else {
            bird.opening = true;
        }
    } else if bird.frame <= frames - 0.5 {
        bird.frame += rate;
    } else {
        bird.opening = false;
    }
}

/// A bird's matrix in the game's frame (render/evo-life.js `update`): its axes, forward along the flight with its nose
/// up or down by the pitch, row-major as `toSceneMatrix` takes it, and its place at the copy of the world nearest the
/// eye (game x, z).
pub fn bird_pose(bird: &Bird, eye_x: f64, eye_z: f64) -> ([f64; 9], [f64; 3]) {
    let (ch, sh, cp, sp) = (bird.heading.cos(), bird.heading.sin(), bird.pitch.cos(), bird.pitch.sin());
    let forward = [sh * cp, -sp, ch * cp];
    let right = [ch, 0.0, -sh];
    let up = [forward[1] * right[2] - forward[2] * right[1], forward[2] * right[0] - forward[0] * right[2], forward[0] * right[1] - forward[1] * right[0]];
    let matrix = [right[0], up[0], forward[0], right[1], up[1], forward[1], right[2], up[2], forward[2]];
    let nearest = |v: f64, to: f64| v + ((to - v) / WORLD_FT).round() * WORLD_FT;
    (matrix, [nearest(bird.pos[0], eye_x), bird.pos[1], nearest(bird.pos[2], eye_z)])
}

/// The two wing frames a bird is between and how far (render/evo-life.js: frame 0 is the mesh, the targets the rest).
pub fn wing_frames(bird: &Bird, frames: usize) -> (usize, usize, f64) {
    let last = frames.max(1) - 1;
    let at = bird.frame.clamp(0.0, last as f64);
    let from = at.floor() as usize;
    (from, (from + 1).min(last), at - from as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng(mut s: u64) -> impl FnMut() -> f64 {
        move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    #[test]
    fn a_level_of_fewer_than_three_checkpoints_has_no_life() {
        let mut r = rng(7);
        assert!(EvoLife::new(&[], &[[0.0; 3]; 2], 4, &mut r).is_none());
        let life = EvoLife::new(&[], &[[0.0; 3]; 3], 4, &mut r).expect("life");
        assert_eq!(life.flocks.len(), FLOCKS);
        assert_eq!(life.birds().count(), FLOCKS * BIRDS);
        // Over a checkpoint, 20 ft up, within 40 ft of the target each way.
        for f in &life.flocks {
            assert_eq!(f.target[1], 20.0);
            assert!(f.birds.iter().all(|b| (0..3).all(|a| (b.pos[a] - f.target[a]).abs() <= 40.0)));
        }
    }

    #[test]
    fn birds_keep_between_the_ground_and_their_ceiling_and_within_speed() {
        let mut r = rng(11);
        let path: Vec<[f64; 3]> = (0..40).map(|i| [i as f64 * 30.0, 0.0, 0.0]).collect();
        let mut life = EvoLife::new(&path, &[[0.0; 3]; 3], 4, &mut r).expect("life");
        for _ in 0..3000 {
            life.step(1.0 / 30.0, &|_, _| 0.0, &[], &mut r);
        }
        for b in life.birds() {
            assert!(b.vel.iter().all(|v| v.abs() <= MAX_SPEED + STEER / 30.0 + 1e-9));
            assert!(b.pos[1] >= 0.0 && b.pos[1] < 200.0);
            assert!(b.frame >= -1.0 && b.frame <= 5.0);
        }
    }

    #[test]
    fn a_sitting_bird_takes_off_when_a_vehicle_comes_near() {
        let mut r = rng(3);
        let mut life = EvoLife::new(&[], &[[0.0; 3]; 3], 4, &mut r).expect("life");
        let b = &mut life.flocks[0].birds[0];
        b.sitting = true;
        b.sit_time = 100.0;
        let at = b.pos;
        life.step(0.1, &|_, _| -1000.0, &[at], &mut r);
        let b = &life.flocks[0].birds[0];
        assert!(!b.sitting && b.vel == [0.0, 2.0, 0.0]);
    }

    #[test]
    fn a_bird_is_drawn_along_its_flight_at_the_nearest_copy() {
        let b = Bird { pos: [100.0, 30.0, 8000.0], vel: [0.0; 3], separation: 3.0, frame: 1.25, opening: false, sitting: false, sit_time: 0.0, pitch: 0.0, height: 0.0, heading: 0.0 };
        let (m, p) = bird_pose(&b, 0.0, 0.0);
        assert_eq!(p, [100.0, 30.0, 8000.0 - 8192.0]);
        // Heading 0: forward is +z, right +x, up +y.
        assert_eq!(m, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
        assert_eq!(wing_frames(&b, 4), (1, 2, 0.25));
        assert_eq!(wing_frames(&Bird { frame: 9.0, ..b }, 4), (3, 3, 0.0));
    }
}
