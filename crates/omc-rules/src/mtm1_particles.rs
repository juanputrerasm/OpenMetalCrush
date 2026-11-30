//! Monster Truck Madness 1's particles and tire tracks, "MTM1 particles" in Options (OpenMTM2
//! `src/game/mtm1-particles.js`; MTM1_MONSTER_EXE_ANALYSIS.md 6.6): single points of the ground's own colour thrown
//! from the tires, which mark the ground where they land, and tracks darkened into the ground's texels. Both draw on
//! the ground's texture, one texel a foot (a cell is 32 by 32), and only 32 cells keep their marks: the 33rd cell drawn
//! on takes the oldest one's marks away. Pure: the rules and the state; the app throws them (`openmetalcrush`
//! `tire_debris`) and omc-render's `tire_debris` draws them.

use std::collections::{HashMap, VecDeque};

/// The surface flags by `.TTY` type (0x4300c0): bit 1 throws particles, bit 4 takes tracks.
fn surface_flags(ty: i32) -> u32 {
    match ty {
        1 => 10,
        2 => 13,
        3 => 1,
        4 | 6 | 7 | 9 => 5,
        5 => 9,
        _ => 0,
    }
}
pub fn throws_particles(ty: i32) -> bool {
    surface_flags(ty) & 1 != 0
}
pub fn takes_tracks(ty: i32) -> bool {
    surface_flags(ty) & 4 != 0
}

pub const PARTICLE_POOL: usize = 256;
pub const PARTICLE_LIFE_S: f64 = 3.0;
pub const GRAVITY_FT: f64 = 32.0;
/// The particles a tire throws a frame: three from each of its three points.
pub const PER_POINT: usize = 3;
pub const POINTS: usize = 3;
/// How often a tire throws: at the 30 frames a second the game ran at.
pub const THROW_TICK_S: f64 = 1.0 / 30.0;
pub const CELL_FT: usize = 32;
pub const MARKED_CELLS: usize = 32;
/// A track's step is at most this many texels (feet) long; longer, it is a jump and draws nothing.
pub const MAX_TRACK_STEP: i64 = 32;
/// How much of a texel's light one pass of the shade table takes (the port's reading).
pub const TRACK_SHADE: f64 = 0.3;

/// A particle's velocity from the tire's (`particleVelocity`): 0.9 to 1.1 of it across, 0.5 to 1.5 of it up.
pub fn particle_velocity(tire: [f64; 3], random: &mut dyn FnMut() -> f64) -> [f64; 3] {
    let a = tire[0] * (1.0 + (random() - 0.5) * 0.2);
    let b = tire[1] * (1.0 + (random() - 0.5));
    let c = tire[2] * (1.0 + (random() - 0.5) * 0.2);
    [a, b, c]
}

/// The tire's own throwing velocity (`tireThrow`, 0x448a20): back from the truck times half the rim speed, tilted up
/// by half, with a push of up to 3 ft/s across and up to half the forward speed along.
pub fn tire_throw(forward: [f64; 3], right: [f64; 3], rim_speed: f64, forward_speed: f64, random: &mut dyn FnMut() -> f64) -> [f64; 3] {
    let half = rim_speed.abs() / 2.0;
    let f = (random() - 0.5) * 2.0;
    let (across, along) = (3.0 * f, f * forward_speed * 0.5);
    [-forward[0] * half + right[0] * across + forward[0] * along, half * 0.5, -forward[2] * half + right[2] * across + forward[2] * along]
}

/// A particle: game feet, its colour sRGB bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Particle {
    pub life: f64,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub colour: [u8; 3],
}

/// The pool: a ring of `PARTICLE_POOL`, the newest taking the oldest's place (`createParticlePool`).
#[derive(Debug, Clone)]
pub struct ParticlePool {
    pub particles: Vec<Particle>,
    next: usize,
}

impl Default for ParticlePool {
    fn default() -> ParticlePool {
        ParticlePool { particles: vec![Particle::default(); PARTICLE_POOL], next: 0 }
    }
}

impl ParticlePool {
    pub fn throw(&mut self, pos: [f64; 3], vel: [f64; 3], colour: [u8; 3]) {
        let n = self.particles.len();
        self.particles[self.next] = Particle { life: PARTICLE_LIFE_S, pos, vel, colour };
        self.next = (self.next + 1) % n;
    }

    /// Steps every particle (0x4a0e20): `landed(x, z, colour)` for each that falls below the ground, and is gone.
    pub fn step(&mut self, dt: f64, ground: &dyn Fn(f64, f64) -> f64, landed: &mut dyn FnMut(f64, f64, [u8; 3])) {
        for p in self.particles.iter_mut().filter(|p| p.life > 0.0) {
            p.vel[1] -= GRAVITY_FT * dt;
            for k in 0..3 {
                p.pos[k] += p.vel[k] * dt;
            }
            if p.vel[1] < 0.0 && p.pos[1] < ground(p.pos[0], p.pos[2]) {
                p.life = 0.0;
                landed(p.pos[0], p.pos[2], p.colour);
                continue;
            }
            p.life = (p.life - dt).max(0.0);
        }
    }
}

/// A track's width in texels: the tire's radius cut to a whole number (`trackWidth`, 0x433d0f).
pub fn track_width(radius: f64) -> i64 {
    (radius.trunc() as i64).max(1)
}

/// The texels of a track step (`trackTexels`, 0x4a16c0): a Bresenham line in whole feet, `width` texels across it;
/// none for a step longer than `MAX_TRACK_STEP`.
pub fn track_texels(x0: f64, z0: f64, x1: f64, z1: f64, width: i64) -> Vec<[i64; 2]> {
    let (x0, z0, x1, z1) = (x0.floor() as i64, z0.floor() as i64, x1.floor() as i64, z1.floor() as i64);
    let (dx, dz) = ((x1 - x0).abs(), (z1 - z0).abs());
    if dx > MAX_TRACK_STEP || dz > MAX_TRACK_STEP {
        return Vec::new();
    }
    let (sx, sz) = (if x1 >= x0 { 1 } else { -1 }, if z1 >= z0 { 1 } else { -1 });
    let w = width.max(1);
    let half = w.div_euclid(2);
    let mut out = Vec::new();
    let (mut x, mut z) = (x0, z0);
    if dx >= dz {
        let mut err = dz * 2 - dx;
        for _ in 0..=dx {
            out.extend((0..w).map(|k| [x, z + k - half]));
            if err > 0 {
                z += sz;
                err -= dx * 2;
            }
            x += sx;
            err += dz * 2;
        }
    } else {
        let mut err = dx * 2 - dz;
        for _ in 0..=dz {
            out.extend((0..w).map(|k| [x + k - half, z]));
            if err > 0 {
                x += sx;
                err -= dz * 2;
            }
            z += sz;
            err += dx * 2;
        }
    }
    out
}

/// A marked cell: 32 by 32 RGBA texels, clear where nothing is drawn.
#[derive(Debug, Clone)]
pub struct Cell {
    pub key: usize,
    pub col: usize,
    pub row: usize,
    pub rgba: Vec<u8>,
    pub dirty: bool,
}

/// The marks on the ground (`createGroundMarks`, 0x4a1440, 0x4a1130): at most `MARKED_CELLS` cells, taken in turn.
#[derive(Debug, Clone)]
pub struct GroundMarks {
    pub cells: HashMap<usize, Cell>,
    order: VecDeque<usize>,
    world_ft: f64,
    /// The cells given back since the last `take_dropped`.
    dropped: Vec<usize>,
}

impl GroundMarks {
    pub fn new(world_ft: f64) -> GroundMarks {
        GroundMarks { cells: HashMap::new(), order: VecDeque::new(), world_ft, dropped: Vec::new() }
    }

    fn wrap(&self, v: f64) -> f64 {
        v.rem_euclid(self.world_ft)
    }

    fn cell_at(&mut self, x: f64, z: f64) -> usize {
        let across = (self.world_ft as usize / CELL_FT).max(1);
        let col = (self.wrap(x) / CELL_FT as f64).floor() as usize;
        let row = (self.wrap(z) / CELL_FT as f64).floor() as usize;
        let key = row * across + col;
        if !self.cells.contains_key(&key) {
            if self.order.len() >= MARKED_CELLS {
                if let Some(old) = self.order.pop_front() {
                    self.cells.remove(&old);
                    self.dropped.push(old);
                }
            }
            self.cells.insert(key, Cell { key, col, row, rgba: vec![0; CELL_FT * CELL_FT * 4], dirty: true });
            self.order.push_back(key);
        }
        key
    }

    /// A texel at game (x, z): `colour` laid opaque, or none to darken it by `TRACK_SHADE`. Returns the cell's key.
    pub fn mark(&mut self, x: f64, z: f64, colour: Option<[u8; 3]>) -> usize {
        let key = self.cell_at(x, z);
        let u = self.wrap(x).floor() as usize % CELL_FT;
        let v = self.wrap(z).floor() as usize % CELL_FT;
        let at = (v * CELL_FT + u) * 4;
        let cell = self.cells.get_mut(&key).expect("made above");
        let px = &mut cell.rgba[at..at + 4];
        match colour {
            Some(c) => px.copy_from_slice(&[c[0], c[1], c[2], 255]),
            None if px[3] < 255 => px[3] = (255.0 - (255.0 - px[3] as f64) * (1.0 - TRACK_SHADE)).round() as u8,
            None => {
                for c in &mut px[..3] {
                    *c = (*c as f64 * (1.0 - TRACK_SHADE)).round() as u8;
                }
            }
        }
        cell.dirty = true;
        key
    }

    /// The cells given back since the last ask.
    pub fn take_dropped(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.dropped)
    }

    pub fn clean(&mut self) {
        for c in self.cells.values_mut() {
            c.dirty = false;
        }
    }
}

/// How the ground's tiles lie in its atlas (the asset build's), for `ground_texel`.
#[derive(Debug, Clone, Copy)]
pub struct AtlasLayout {
    pub width: u32,
    pub tile_side: u32,
    pub padding: u32,
    pub slots: u32,
}

/// The colour of the ground's texture at game (x, z) (`groundTexel`): the cell's tile in the atlas, turned and mirrored
/// as the cell's `.CLR` word says (worker/terrain-mesh.js `cellTileUvs`). None without a layout.
pub fn ground_texel(rgba: &[u8], a: AtlasLayout, clr: &[u16], x: f64, z: f64, world_ft: f64) -> Option<[u8; 3]> {
    if rgba.is_empty() || a.tile_side == 0 || clr.is_empty() {
        return None;
    }
    let side = a.tile_side as usize;
    let pitch = side + a.padding as usize * 2;
    let cols = ((a.width as f64 / pitch as f64).round() as usize).max(1);
    let n = (world_ft as usize / CELL_FT).max(1);
    let fx = x.rem_euclid(world_ft) / CELL_FT as f64;
    let fz = z.rem_euclid(world_ft) / CELL_FT as f64;
    let (col, row) = (fx.floor() as usize & (n - 1), fz.floor() as usize & (n - 1));
    let word = *clr.get(row * n + col)?;
    let slot = ((word & 0x0fff) as usize).min((a.slots.max(1) - 1) as usize);
    let (mirror, rot) = ((word >> 12) & 3, (word >> 14) & 3);
    let corner = |k: u16| -> (f64, f64) {
        let mut c = k;
        if mirror & 1 != 0 {
            c = (3 - c) & 3;
        }
        if mirror & 2 != 0 {
            c = (1u16.wrapping_sub(c)) & 3;
        }
        c = (rot + c) & 3;
        (if c == 0 || c == 3 { 0.0 } else { 1.0 }, if c < 2 { 1.0 } else { 0.0 })
    };
    let (a0, b0) = (fx - fx.floor(), fz - fz.floor());
    let ((u0, v0), (u1, v1), (u2, v2), (u3, v3)) = (corner(0), corner(1), corner(2), corner(3));
    let u = (u0 * (1.0 - a0) + u1 * a0) * (1.0 - b0) + (u3 * (1.0 - a0) + u2 * a0) * b0;
    let v = (v0 * (1.0 - a0) + v1 * a0) * (1.0 - b0) + (v3 * (1.0 - a0) + v2 * a0) * b0;
    let tx = (slot % cols) * pitch + a.padding as usize + (side - 1).min((u * side as f64).floor() as usize);
    let ty = (slot / cols) * pitch + a.padding as usize + (side - 1).min((v * side as f64).floor() as usize);
    let at = (ty * a.width as usize + tx) * 4;
    rgba.get(at..at + 3).map(|p| [p[0], p[1], p[2]])
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/mtm1-particles.test.mjs
    #[test]
    fn mtm1s_surface_flags() {
        let types = [1, 2, 3, 4, 5, 6, 7, 9];
        assert_eq!(types.map(throws_particles), [false, true, true, true, true, true, true, true]);
        assert_eq!(types.map(takes_tracks), [false, true, false, true, false, true, true, true]);
    }

    #[test]
    fn a_particle_leaves_falls_and_marks_where_it_lands() {
        let low = particle_velocity([10.0; 3], &mut || 0.0);
        assert_eq!(low.map(|v| (v * 1000.0).round() / 1000.0), [9.0, 5.0, 9.0]);
        let high = particle_velocity([10.0; 3], &mut || 0.999999);
        assert!(high[1] > 14.99 && high[0] > 10.99);
        let mut pool = ParticlePool::default();
        pool.throw([0.0, 1.0, 0.0], [0.0, 4.0, 0.0], [10, 20, 30]);
        let mut landed = Vec::new();
        let mut t = 0.0;
        while t < 2.0 {
            pool.step(1.0 / 30.0, &|_, _| 0.0, &mut |_, _, c| landed.push(c));
            t += 1.0 / 30.0;
        }
        assert_eq!(landed, vec![[10, 20, 30]]);
        let mut ring = ParticlePool::default();
        for i in 0..=PARTICLE_POOL {
            ring.throw([0.0, 9.0, i as f64], [0.0; 3], [0, 0, 0]);
        }
        assert_eq!(ring.particles[0].pos[2], PARTICLE_POOL as f64, "the 257th takes the first's place");
    }

    #[test]
    fn a_track_step_is_a_bresenham_line_and_a_jump_draws_nothing() {
        let texels = track_texels(0.0, 0.0, 4.0, 0.0, 3);
        assert_eq!(texels.len(), 15);
        assert_eq!(&texels[..3], &[[0, -1], [0, 0], [0, 1]]);
        assert!(track_texels(0.0, 0.0, 40.0, 0.0, 2).is_empty());
    }

    #[test]
    fn only_32_cells_keep_their_marks() {
        let mut marks = GroundMarks::new(8192.0);
        for i in 0..=MARKED_CELLS {
            marks.mark(i as f64 * 32.0 + 1.0, 1.0, Some([255, 0, 0]));
        }
        assert_eq!(marks.cells.len(), MARKED_CELLS);
        assert_eq!(marks.take_dropped(), vec![0]);
        let key = marks.mark(5.0, 40.0, None);
        assert!(marks.cells[&key].rgba[(8 * 32 + 5) * 4 + 3] > 0, "a darkened texel");
    }

    #[test]
    fn the_grounds_texel_follows_the_cells_tile() {
        let mut rgba = vec![0u8; 4 * 2 * 4];
        for y in 0..2 {
            for x in 0..4 {
                let c = if x < 2 { [255, 0, 0, 255] } else { [0, 255, 0, 255] };
                rgba[(y * 4 + x) * 4..(y * 4 + x) * 4 + 4].copy_from_slice(&c);
            }
        }
        let a = AtlasLayout { width: 4, tile_side: 2, padding: 0, slots: 2 };
        let mut clr = vec![0u16; 256 * 256];
        clr[1] = 1;
        assert_eq!(ground_texel(&rgba, a, &clr, 5.0, 5.0, 8192.0), Some([255, 0, 0]));
        assert_eq!(ground_texel(&rgba, a, &clr, 40.0, 5.0, 8192.0), Some([0, 255, 0]));
    }

    #[test]
    fn a_track_is_as_wide_as_the_tires_radius_cut_to_a_whole_number() {
        assert_eq!(track_width(3.0), 3);
        assert_eq!(track_width(2.75), 2);
        assert_eq!(track_width(0.4), 1);
        assert_eq!(track_texels(0.0, 0.0, 1.0, 0.0, track_width(2.6)), vec![[0, -1], [0, 0], [1, -1], [1, 0]]);
    }
}
