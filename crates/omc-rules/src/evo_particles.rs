//! 4x4 Evolution's tire particles, "Evo particles" in Options (OpenMTM2 `src/game/evo-particles.js`; the game's facts
//! are docs/EVO2_EXE_ANALYSIS.md 5): debris of the ground's own colour thrown back from spinning and sliding tires, its
//! kind and amount by the surface, and on AUTUMN leaves. Pure: the rules and the pools; the app throws them
//! (`openmetalcrush` `tire_debris`) and omc-render's `tire_debris` draws them.

pub const EMIT_TICK_S: f64 = 1.0 / 15.0;
pub const POOL_SIZE: usize = 300;
/// The leaves the port keeps, and throws each tick from a tire (the game's 100 and 4, fewer as its videos show).
pub const LEAF_POOL_SIZE: usize = 40;
pub const LEAVES_PER_TICK: usize = 1;
pub const BASE_COUNT: f64 = 3.0;
pub const BACK_SPEED: f64 = 20.0;
pub const UP_SPEED: f64 = 15.0;
pub const LIFE_S: f64 = 1.5;
pub const GRAVITY: f64 = 32.174;

/// Kinds: 0 dirt, 1 gravel, 2 grass, 3 sand, 4 mud, 5 snow, 7 leaf (`KIND`).
pub mod kind {
    pub const DIRT: u8 = 0;
    pub const GRAVEL: u8 = 1;
    pub const GRASS: u8 = 2;
    pub const SAND: u8 = 3;
    pub const MUD: u8 = 4;
    pub const SNOW: u8 = 5;
    pub const LEAF: u8 = 7;
}

/// A square of the footprint of ptcle1.smf and ptcle2.smf at scale 1, feet a side (`CHUNK_FT`).
pub const CHUNK_FT: [f64; 2] = [0.25, 0.39];

fn sizes(k: u8) -> (f64, f64) {
    match k {
        3 => (0.25, 0.8),
        4 => (0.15, 0.5),
        5 => (0.2, 0.4),
        _ => (0.3, 0.9),
    }
}

/// The kind a surface type throws, or none (`particleKind`, 0x4fc500).
pub fn particle_kind(ty: i32, random: &mut dyn FnMut() -> f64) -> Option<u8> {
    match ty {
        1 => None,
        7 => Some(kind::GRAVEL),
        6 => Some(if (random() * 7.0).floor() == 0.0 { kind::GRASS } else { kind::DIRT }),
        5 => Some(kind::SAND),
        4 => Some(kind::MUD),
        9 => Some(kind::SNOW),
        _ => Some(kind::DIRT),
    }
}

/// How many a burst throws: half as many again on mud, sand and snow (`burstCount`).
pub fn burst_count(k: u8) -> usize {
    let more = matches!(k, kind::MUD | kind::SAND | kind::SNOW);
    (BASE_COUNT * if more { 1.5 } else { 1.0 }).round() as usize
}

/// The strength of a tire's burst: min(1, wheelspin * 3 / 100), or from the sideways speed without a wheelspin value
/// (`burstStrength`).
pub fn burst_strength(slip: f64, v_lat: f64) -> f64 {
    if slip > 0.0 {
        return (slip * 3.0 / 100.0).min(1.0);
    }
    (v_lat.abs() * 3.0 / 100.0).min(1.0)
}

/// The game's scale on a chunk model (`particleScale`, 0x4fbce0).
pub fn particle_scale(k: u8, random: &mut dyn FnMut() -> f64) -> f64 {
    let (lo, hi) = sizes(k);
    lo + (hi - lo) * random()
}

/// A particle's side in feet: its scale on one of the two chunks, at random (`particleSize`).
pub fn particle_size(k: u8, random: &mut dyn FnMut() -> f64) -> f64 {
    let s = particle_scale(k, random);
    s * CHUNK_FT[if random() < 0.5 { 0 } else { 1 }]
}

/// One gate's timer (`createTireGates`): it fires once past `next`, then re-arms to a random 0 to 0.2 s.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gate {
    pub t: f64,
    pub next: f64,
}

/// The two gates of one tire (0x4fc3b0, 0x4fc470).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TireGates {
    pub spin: Gate,
    pub slide: Gate,
}

pub fn tire_gates(random: &mut dyn FnMut() -> f64) -> TireGates {
    TireGates { spin: Gate { t: 0.0, next: random() * 0.2 }, slide: Gate { t: 0.0, next: random() * 0.2 } }
}

/// What a tire tells the gates: its spin (rad/s), wheelspin and sideways speed.
#[derive(Debug, Clone, Copy, Default)]
pub struct TireState {
    pub spin: f64,
    pub slip: f64,
    pub v_lat: f64,
}

/// Whether each gate fires this tick (`stepGates`): (spin, slide).
pub fn step_gates(g: &mut TireGates, dt: f64, t: TireState, random: &mut dyn FnMut() -> f64) -> (bool, bool) {
    let mut fire = |gate: &mut Gate, open: bool| {
        gate.t += dt;
        if !open || gate.t <= gate.next {
            return false;
        }
        gate.t = 0.0;
        gate.next = random() * 0.2;
        true
    };
    let spin = fire(&mut g.spin, t.spin.abs() > 3.0 && t.slip > 0.0);
    let slide = fire(&mut g.slide, t.v_lat.abs() > 0.0);
    (spin, slide)
}

/// A particle's velocity, game ft/s (`burstVelocity`): back from the tire (`back`, a level unit vector) turned within
/// 10 degrees either way, up to `BACK_SPEED` along and `UP_SPEED` up, times the strength.
pub fn burst_velocity(back: [f64; 3], strength: f64, random: &mut dyn FnMut() -> f64) -> [f64; 3] {
    let turn = (random() - 0.5) * 20f64.to_radians();
    let (s, c) = turn.sin_cos();
    let (bx, bz) = (back[0] * c - back[2] * s, back[0] * s + back[2] * c);
    let along = random() * BACK_SPEED * strength;
    [bx * along, random() * UP_SPEED * strength, bz * along]
}

/// A particle (game feet; `colour` 0 to 1, sRGB).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Particle {
    pub life: f64,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub colour: [f64; 3],
    pub size: f64,
    pub kind: u8,
    pub angle: f64,
    pub spin: f64,
    pub top: f64,
}

/// A ring of particles, the newest taking the oldest's place (`createPool`).
#[derive(Debug, Clone)]
pub struct Pool {
    pub particles: Vec<Particle>,
    next: usize,
}

impl Pool {
    pub fn new(size: usize) -> Pool {
        Pool { particles: vec![Particle::default(); size.max(1)], next: 0 }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add(&mut self, pos: [f64; 3], vel: [f64; 3], colour: [f64; 3], side: f64, k: u8, life: f64, random: &mut dyn FnMut() -> f64) {
        let n = self.particles.len();
        let p = &mut self.particles[self.next];
        self.next = (self.next + 1) % n;
        *p = Particle { life, pos, vel, colour, size: side, kind: k, angle: random() * std::f64::consts::TAU, spin: (random() - 0.5) * 4.0 * std::f64::consts::PI, top: 0.0 };
    }

    /// Fall at g; gone on landing or at the end of their life.
    pub fn step(&mut self, dt: f64, ground: &dyn Fn(f64, f64) -> f64) {
        for p in self.particles.iter_mut().filter(|p| p.life > 0.0) {
            p.vel[1] -= GRAVITY * dt;
            for k in 0..3 {
                p.pos[k] += p.vel[k] * dt;
            }
            p.angle += p.spin * dt;
            p.life -= dt;
            if p.vel[1] < 0.0 && p.pos[1] < ground(p.pos[0], p.pos[2]) {
                p.life = 0.0;
            }
        }
    }
}

fn uniform(a: f64, b: f64, random: &mut dyn FnMut() -> f64) -> f64 {
    a + (b - a) * random()
}

/// AUTUMN's leaves (`createLeafPool`, 0x4fe530, 0x4fe830): a pool of `LEAF_POOL_SIZE` that takes no more while full.
#[derive(Debug, Clone)]
pub struct LeafPool {
    pub particles: Vec<Particle>,
}

impl Default for LeafPool {
    fn default() -> LeafPool {
        LeafPool { particles: vec![Particle::default(); LEAF_POOL_SIZE] }
    }
}

impl LeafPool {
    /// A leaf from `pos` under a truck at `speed` ft/s; false when the pool is full.
    pub fn add(&mut self, pos: [f64; 3], colour: [f64; 3], speed: f64, random: &mut dyn FnMut() -> f64) -> bool {
        let Some(p) = self.particles.iter_mut().find(|q| q.life <= 0.0) else { return false };
        let vel = [uniform(-0.5, 0.5, random), uniform(3.0, 8.0, random), uniform(-0.5, 0.5, random)];
        let top = pos[1] + uniform(0.03 * speed, 0.2 * speed, random).min(10.0);
        let size = uniform(0.2, 0.5, random);
        let angle = random() * std::f64::consts::TAU;
        let spin = uniform(-60.0, 60.0, random).to_radians();
        *p = Particle { life: f64::INFINITY, pos, vel, colour, size, kind: kind::LEAF, angle, spin, top };
        true
    }

    /// Rising, then (past `top`) falling at the same speed; gone at the ground.
    pub fn step(&mut self, dt: f64, ground: &dyn Fn(f64, f64) -> f64) {
        for p in self.particles.iter_mut().filter(|p| p.life > 0.0) {
            for k in 0..3 {
                p.pos[k] += p.vel[k] * dt;
            }
            if p.vel[1] > 0.0 && p.pos[1] >= p.top {
                p.vel[1] = -p.vel[1];
            }
            p.angle += p.spin * dt;
            if p.pos[1] <= ground(p.pos[0], p.pos[2]) {
                p.life = 0.0;
            }
        }
    }
}

/// The leaves' tones (render/evo-particles.js `LEAF_COLOURS`), sRGB bytes.
pub const LEAF_COLOURS: [[u8; 3]; 4] = [[176, 92, 32], [196, 140, 40], [140, 60, 28], [120, 110, 40]];

#[cfg(test)]
mod tests {
    use super::*;

    fn at(v: f64) -> impl FnMut() -> f64 {
        move || v
    }

    // tests/evo-effects.test.mjs
    #[test]
    fn the_kind_a_surface_throws() {
        let mut r = at(0.3);
        assert_eq!(particle_kind(1, &mut r), None);
        assert_eq!(particle_kind(7, &mut r), Some(kind::GRAVEL));
        assert_eq!(particle_kind(5, &mut r), Some(kind::SAND));
        assert_eq!(particle_kind(4, &mut r), Some(kind::MUD));
        assert_eq!(particle_kind(9, &mut r), Some(kind::SNOW));
        assert_eq!(particle_kind(2, &mut r), Some(kind::DIRT));
        assert_eq!(particle_kind(6, &mut at(0.0)), Some(kind::GRASS));
        assert_eq!(particle_kind(6, &mut at(0.5)), Some(kind::DIRT));
    }

    #[test]
    fn half_as_many_again_on_mud_sand_and_snow_and_the_strength() {
        assert_eq!(burst_count(kind::MUD), (burst_count(kind::DIRT) as f64 * 1.5).round() as usize);
        assert_eq!(burst_count(kind::SNOW), burst_count(kind::SAND));
        assert!((burst_strength(10.0, 0.0) - 0.3).abs() < 1e-12);
        assert_eq!(burst_strength(50.0, 0.0), 1.0);
        assert!((burst_strength(0.0, 10.0) - 0.3).abs() < 1e-12);
    }

    #[test]
    fn sizes_by_kind() {
        assert_eq!(particle_scale(kind::MUD, &mut at(0.0)), 0.15);
        assert_eq!(particle_scale(kind::SNOW, &mut at(1.0)), 0.4);
        assert_eq!(particle_scale(kind::SAND, &mut at(0.0)), 0.25);
    }

    #[test]
    fn the_gates_fire_and_re_arm() {
        let mut g = tire_gates(&mut at(0.5));
        let mut r = at(0.5);
        assert_eq!(step_gates(&mut g, 0.05, TireState { spin: 10.0, slip: 5.0, v_lat: 0.0 }, &mut r), (false, false));
        assert_eq!(step_gates(&mut g, 0.06, TireState { spin: 10.0, slip: 5.0, v_lat: 0.0 }, &mut r), (true, false));
        assert_eq!(step_gates(&mut g, 0.2, TireState { spin: 2.0, slip: 5.0, v_lat: 1.0 }, &mut r), (false, true));
        assert_eq!(step_gates(&mut g, 0.2, TireState { spin: 10.0, slip: 0.0, v_lat: 0.0 }, &mut r), (false, false));
    }

    #[test]
    fn particles_fall_and_leaves_rise_then_fall() {
        let mut pool = Pool::new(2);
        pool.add([0.0, 1.0, 0.0], [0.0, 5.0, 0.0], [1.0; 3], 0.2, kind::DIRT, LIFE_S, &mut at(0.5));
        for _ in 0..60 {
            pool.step(1.0 / 60.0, &|_, _| 0.0);
        }
        assert_eq!(pool.particles[0].life, 0.0, "landed");
        let mut leaves = LeafPool::default();
        for _ in 0..LEAF_POOL_SIZE {
            assert!(leaves.add([0.0, 0.0, 0.0], [1.0; 3], 30.0, &mut at(0.5)));
        }
        assert!(!leaves.add([0.0, 0.0, 0.0], [1.0; 3], 30.0, &mut at(0.5)), "full");
        let top = leaves.particles[0].top;
        let mut highest: f64 = 0.0;
        for _ in 0..600 {
            leaves.step(1.0 / 60.0, &|_, _| -0.01);
            highest = highest.max(leaves.particles[0].pos[1]);
        }
        assert!(highest >= top && leaves.particles[0].life == 0.0);
    }
}
