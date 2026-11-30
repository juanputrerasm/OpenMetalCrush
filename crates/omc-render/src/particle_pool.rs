//! The port's own particles in flight, for "Rich particles": the half of OpenMTM2 `src/render/particles.js` that moves
//! them (its `puff`, `streak` and `update`), the drawing half being `particles`. Puffs drift, swell and thin; streaks fly,
//! fall, skip and cool; each frame the live ones are written as the instances the GPU draws, the puffs furthest first,
//! with how much of the picture their squares cover between them (`omc_rules::particles::puff_cover`). Game axes in
//! (feet, seconds); the instances are in the scene's (z mirrored).

use bytemuck::{Pod, Zeroable};
use omc_rules::particles::{bubble_rise_ft_s, bubble_spiral, bubble_velocity, bubble_width, puff_cover, spark_flight, spark_glow, PuffKind, Streak, StreakKind, PUFF_POOL, STREAK_POOL};

const GRAVITY: f64 = 32.2;

/// A puff as the GPU draws it (particles.wgsl `PuffIn`), scene axes: its middle and radius; its height over its width,
/// how much it hides now, how far through its life it is and how far its middle is over the ground under it; its
/// colour; the way up off the ground under it; how far it has drifted since it was thrown.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct PuffInstance {
    pub place: [f32; 4],
    pub look: [f32; 4],
    pub tone: [f32; 4],
    pub ground: [f32; 4],
    pub drift: [f32; 4],
}

/// A streak as the GPU draws it (particles.wgsl `StreakIn`), scene axes: its head and width; its velocity and how long
/// a time of its flight it is drawn out over; its colour and how much it hides; 1 where it is its own light, -1 for a
/// bubble.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default, PartialEq)]
pub struct StreakInstance {
    pub place: [f32; 4],
    pub way: [f32; 4],
    pub tone: [f32; 4],
    pub glow: [f32; 4],
}

/// What a puff is thrown with besides its kind: its colour where it is not the kind's, its size, thickness and life
/// against the kind's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PuffLook {
    pub tone: Option<[f64; 3]>,
    pub scale: f64,
    pub thick: f64,
    pub life: f64,
}

impl Default for PuffLook {
    fn default() -> Self {
        PuffLook { tone: None, scale: 1.0, thick: 1.0, life: 1.0 }
    }
}

/// What a streak is thrown with besides its kind: its colour, width and opacity where they are not the kind's.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StreakLook {
    pub tone: Option<[f64; 3]>,
    pub width: Option<f64>,
    pub opacity: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
struct LivePuff {
    pos: [f64; 3],
    vel: [f64; 3],
    from: [f64; 3],
    size: f64,
    grow: f64,
    life: f64,
    age: f64,
    squash: f64,
    opacity: f64,
    rise: f64,
    drag: f64,
    tone: [f64; 3],
    /// The ground under it as a plane: a point of it (x, floor, z) and the way up off it, game axes.
    under: Option<([f64; 3], [f64; 3])>,
}

#[derive(Debug, Clone, Copy)]
struct LiveStreak {
    pos: [f64; 3],
    vel: [f64; 3],
    life: f64,
    age: f64,
    kind: &'static StreakKind,
    bounces: u32,
    tone: [f64; 3],
    width: f64,
    terminal: f64,
    heat: f64,
    opacity: f64,
    rise: f64,
    turn: f64,
    spiral: f64,
    phase: f64,
}

/// Where a streak came down this frame: where, and whether into water (not ice).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landed {
    pub at: [f64; 3],
    pub wet: bool,
}

/// What the world is for the particles this frame: `floor(x, z, y)` what a point at game (x, y, z) stands over, feet
/// (a bridge's deck it is over, else the ground); `water(x, z)` the water's level there, if any; whether the water is
/// ice.
pub struct World<'a> {
    pub floor: &'a dyn Fn(f64, f64, f64) -> f64,
    pub water: &'a dyn Fn(f64, f64) -> Option<f64>,
    pub frozen: bool,
}

/// The eye for a frame, game axes: where it is, the way it looks, its right and up; its focal length against half the
/// picture's height, the picture's width over its height, the near plane.
#[derive(Debug, Clone, Copy)]
pub struct Eye {
    pub pos: [f64; 3],
    pub forward: [f64; 3],
    pub right: [f64; 3],
    pub up: [f64; 3],
    pub focal: f64,
    pub aspect: f64,
    pub near: f64,
}

fn between([from, to]: [f64; 2], t: f64) -> f64 {
    from + (to - from) * t
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The live puffs and streaks (`createParticles`).
pub struct ParticlePool {
    puffs: Vec<LivePuff>,
    streaks: Vec<LiveStreak>,
    /// The frame's instances, furthest puff first.
    pub puff_instances: Vec<PuffInstance>,
    pub streak_instances: Vec<StreakInstance>,
    /// How much of the picture the puffs' squares cover between them (`over.load`).
    pub cover: f64,
    /// How fast the eye moved this frame (scene axes, ft/s), for the streaks' blur.
    pub eye_velocity: [f64; 3],
    last_eye: Option<[f64; 3]>,
    /// The puffs' clock, seconds, for their boiling.
    pub clock: f64,
}

impl Default for ParticlePool {
    fn default() -> Self {
        ParticlePool {
            puffs: Vec::with_capacity(PUFF_POOL),
            streaks: Vec::with_capacity(STREAK_POOL),
            puff_instances: Vec::with_capacity(PUFF_POOL),
            streak_instances: Vec::with_capacity(STREAK_POOL),
            cover: 0.0,
            eye_velocity: [0.0; 3],
            last_eye: None,
            clock: 0.0,
        }
    }
}

impl ParticlePool {
    /// How many of each are in the air.
    pub fn counts(&self) -> (usize, usize) {
        (self.puffs.len(), self.streaks.len())
    }

    /// Lets everything thrown go (a new race, a replay jumped).
    pub fn clear(&mut self) {
        self.puffs.clear();
        self.streaks.clear();
        self.puff_instances.clear();
        self.streak_instances.clear();
        self.cover = 0.0;
        self.last_eye = None;
    }

    /// A puff of `kind` at game `at`, thrown at `vel` ft/s (`puff`).
    pub fn puff(&mut self, kind: &PuffKind, at: [f64; 3], vel: [f64; 3], look: PuffLook, random: &mut dyn FnMut() -> f64) {
        if self.puffs.len() >= PUFF_POOL {
            return;
        }
        let size = between(kind.size_ft, random()) * look.scale;
        let grow = kind.grow_ft * look.scale * (0.75 + 0.5 * random());
        let life = between(kind.life_s, random()) * look.life;
        self.puffs.push(LivePuff {
            pos: at,
            vel,
            from: at,
            size,
            grow,
            life,
            age: 0.0,
            squash: kind.squash,
            opacity: kind.opacity * look.thick,
            rise: kind.rise_ft_per_s,
            drag: kind.drag,
            tone: look.tone.unwrap_or(kind.tone),
            under: None,
        });
    }

    /// A streak of `kind` from game `at` at `vel` ft/s (`streak`); false when the pool is full.
    pub fn streak(&mut self, kind: Streak, at: [f64; 3], vel: [f64; 3], look: StreakLook, random: &mut dyn FnMut() -> f64) -> bool {
        if self.streaks.len() >= STREAK_POOL {
            return false;
        }
        let k = kind.kind();
        let life = between(k.life_s, random());
        let mut s = LiveStreak {
            pos: at,
            vel,
            life,
            age: 0.0,
            kind: k,
            bounces: 0,
            tone: look.tone.unwrap_or(k.tone),
            width: k.width_ft,
            terminal: 0.0,
            heat: 0.0,
            opacity: look.opacity.unwrap_or(k.opacity),
            rise: 0.0,
            turn: 0.0,
            spiral: 0.0,
            phase: 0.0,
        };
        // A spark or a drop: its own size, and how hard the air brakes it (the smaller, the harder); a spark, how hot it
        // leaves.
        if let Some(t) = k.terminal_ft_s {
            let size = random();
            s.width = k.width_ft * (0.7 + 0.6 * size);
            s.terminal = between(t, size);
            if k.glow > 0.0 {
                s.heat = 0.85 + 0.3 * random();
            }
        }
        if let Some(w) = look.width {
            s.width = w;
        }
        // A bubble: its own size, and from it how fast it rises and how it spirals.
        if k.rises {
            s.width = look.width.unwrap_or_else(|| bubble_width(random()));
            let (turns, radius) = bubble_spiral(s.width);
            s.rise = bubble_rise_ft_s(s.width);
            s.turn = turns * std::f64::consts::TAU;
            s.spiral = radius;
            s.phase = random() * std::f64::consts::TAU;
        }
        self.streaks.push(s);
        true
    }

    /// Once a frame (`update`): everything moves `dt` seconds on, and the instances are written for `eye`. Returns where
    /// streaks came down (the caller's `onLand`).
    pub fn update(&mut self, dt: f64, world: &World, eye: &Eye, landed: &mut Vec<Landed>) {
        // How fast the eye moves, from where it was a frame ago; none across a jump.
        let scene_eye = [eye.pos[0], eye.pos[1], -eye.pos[2]];
        if let (Some(last), true) = (self.last_eye, dt > 0.0) {
            let v: [f64; 3] = std::array::from_fn(|k| (scene_eye[k] - last[k]) / dt);
            self.eye_velocity = if dot(v, v).sqrt() > 300.0 { [0.0; 3] } else { v };
        }
        self.last_eye = Some(scene_eye);

        // Puffs drift, swell and thin.
        self.clock += dt;
        let mut i = 0;
        while i < self.puffs.len() {
            let p = &mut self.puffs[i];
            p.age += dt;
            if p.age >= p.life {
                self.puffs.swap_remove(i);
                continue;
            }
            let slow = (-p.drag * dt).exp();
            p.vel = p.vel.map(|v| v * slow);
            p.pos[0] += p.vel[0] * dt;
            p.pos[1] += (p.vel[1] + p.rise) * dt;
            p.pos[2] += p.vel[2] * dt;
            // The ground under it, as a plane, looked at again when it has drifted a foot; the water's level over water.
            let moved = p.under.is_none_or(|(g, _)| (p.pos[0] - g[0]).abs() + (p.pos[2] - g[2]).abs() > 1.0);
            if moved {
                p.under = Some(under_puff(p.pos, world));
            }
            i += 1;
        }
        // Furthest first, so each lies over those behind it.
        let depth = |p: &LivePuff| dot([p.pos[0] - eye.pos[0], p.pos[1] - eye.pos[1], p.pos[2] - eye.pos[2]], eye.forward);
        self.puffs.sort_by(|a, b| depth(b).total_cmp(&depth(a)));
        self.puff_instances.clear();
        let mut cover = 0.0;
        for p in &self.puffs {
            let t = p.age / p.life;
            // It swells fast at first; it comes up out of nothing in its first moments and thins to nothing at its end.
            let radius = p.size + p.grow * (1.0 - (1.0 - t) * (1.0 - t));
            let (g, n) = p.under.unwrap_or(([p.pos[0], p.pos[1] - 1e3, p.pos[2]], [0.0, 1.0, 0.0]));
            let over = n[0] * (p.pos[0] - g[0]) + n[1] * (p.pos[1] - g[1]) + n[2] * (p.pos[2] - g[2]);
            self.puff_instances.push(PuffInstance {
                place: [p.pos[0] as f32, p.pos[1] as f32, -p.pos[2] as f32, radius as f32],
                look: [p.squash as f32, (p.opacity * (t / 0.07).min(1.0) * (1.0 - t).powf(1.3)) as f32, t as f32, over as f32],
                tone: [p.tone[0] as f32, p.tone[1] as f32, p.tone[2] as f32, 0.0],
                ground: [n[0] as f32, n[1] as f32, -n[2] as f32, 0.0],
                drift: [(p.pos[0] - p.from[0]) as f32, (p.pos[1] - p.from[1]) as f32, (p.from[2] - p.pos[2]) as f32, 0.0],
            });
            let d = [p.pos[0] - eye.pos[0], p.pos[1] - eye.pos[1], p.pos[2] - eye.pos[2]];
            cover += puff_cover(dot(d, eye.right), dot(d, eye.up), dot(d, eye.forward), radius, eye.focal, eye.aspect, eye.near);
        }
        self.cover = cover;

        // Streaks fly and fall.
        let mut i = 0;
        while i < self.streaks.len() {
            let s = &mut self.streaks[i];
            s.age += dt;
            let rises = s.kind.rises;
            if rises {
                // A bubble: the water takes what it was thrown with at once, and it rises as fast as its size lets it.
                s.vel = bubble_velocity(s.vel, dt, s.rise);
            } else if s.terminal > 0.0 {
                // A spark or a drop is braked by the air toward its terminal speed; a spark cools as it flies.
                s.vel = spark_flight(s.vel, dt, s.terminal, GRAVITY);
                if s.kind.glow > 0.0 {
                    s.heat *= (-dt / (s.life * 0.5)).exp();
                }
            } else {
                s.vel[1] -= GRAVITY * dt;
            }
            for k in 0..3 {
                s.pos[k] += s.vel[k] * dt;
            }
            // A bubble is gone at the surface, or in the open air.
            let water = (world.water)(s.pos[0], s.pos[2]);
            let mut over = s.age >= s.life || (rises && water.is_none_or(|w| s.pos[1] >= w)) || (s.kind.glow > 0.0 && s.heat < 0.03);
            if !over && s.vel[1] < 0.0 {
                let floor = (world.floor)(s.pos[0], s.pos[2], s.pos[1]);
                let wet = water.is_some_and(|w| floor < w);
                let top = if wet { water.unwrap_or(floor) } else { floor };
                if s.pos[1] < top {
                    landed.push(Landed { at: [s.pos[0], top, s.pos[2]], wet: wet && !world.frozen });
                    // Off hard ground and ice it skips on, a few times; into water or soft ground it is gone.
                    if s.kind.bounce > 0.0 && (!wet || world.frozen) && s.bounces < 3 && -s.vel[1] > 3.0 {
                        let along = if s.kind.glow > 0.0 { 0.7 } else { 0.6 };
                        s.pos[1] = top;
                        s.vel[1] = -s.vel[1] * s.kind.bounce;
                        s.vel[0] *= along;
                        s.vel[2] *= along;
                        s.bounces += 1;
                        if s.kind.glow > 0.0 {
                            s.heat *= 0.7;
                        }
                    } else {
                        over = true;
                    }
                }
            }
            if over {
                self.streaks.swap_remove(i);
                continue;
            }
            i += 1;
        }
        self.streak_instances.clear();
        for s in &self.streaks {
            let kind = s.kind;
            let t = s.age / s.life;
            let mut head = [s.pos[0], s.pos[1], -s.pos[2]];
            // A bubble is drawn where its spiral has it about the line it rises on.
            if kind.rises && s.spiral > 0.0 {
                let turned = s.phase + s.turn * s.age;
                head[0] += turned.cos() * s.spiral;
                head[2] -= turned.sin() * s.spiral;
            }
            // A spark cools as it flies and dims as it goes out; anything else thins over the last part of its time.
            let fade = ((1.0 - t) / 0.25).min(1.0);
            let tone = if kind.glow > 0.0 {
                let lit = spark_glow(s.heat);
                [lit[0] * fade, lit[1] * fade, lit[2] * fade, kind.opacity]
            } else {
                [s.tone[0], s.tone[1], s.tone[2], s.opacity * fade]
            };
            self.streak_instances.push(StreakInstance {
                place: [head[0] as f32, head[1] as f32, head[2] as f32, s.width as f32],
                way: [s.vel[0] as f32, s.vel[1] as f32, -s.vel[2] as f32, kind.trail_s as f32],
                tone: tone.map(|c| c as f32),
                glow: [if kind.rises { -1.0 } else { kind.glow as f32 }, 0.0, 0.0, 0.0],
            });
        }
    }
}

/// The ground under a puff at `pos` as a plane (`underPuff`): the point under it and the way up off it; over water the
/// water's level, flat.
fn under_puff(pos: [f64; 3], world: &World) -> ([f64; 3], [f64; 3]) {
    let e = 1.5;
    let (x, y, z) = (pos[0], pos[1], pos[2]);
    let floor = (world.floor)(x, z, y);
    let mut nx = -((world.floor)(x + e, z, y) - (world.floor)(x - e, z, y)) / (2.0 * e);
    let mut nz = -((world.floor)(x, z + e, y) - (world.floor)(x, z - e, y)) / (2.0 * e);
    let mut top = floor;
    if let Some(w) = (world.water)(x, z).filter(|w| *w > floor) {
        top = w;
        nx = 0.0;
        nz = 0.0;
    }
    let length = (nx * nx + 1.0 + nz * nz).sqrt();
    ([x, top, z], [nx / length, 1.0 / length, nz / length])
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::particles::{PUFF_DUST, STREAK_SPARK};

    fn eye() -> Eye {
        Eye { pos: [0.0, 5.0, -30.0], forward: [0.0, 0.0, 1.0], right: [-1.0, 0.0, 0.0], up: [0.0, 1.0, 0.0], focal: 1.73, aspect: 1.6, near: 0.5 }
    }

    #[test]
    fn puffs_swell_and_thin_and_are_gone_at_their_end() {
        let mut pool = ParticlePool::default();
        let mut r = || 0.5;
        pool.puff(&PUFF_DUST, [0.0, 1.0, 0.0], [0.0; 3], PuffLook::default(), &mut r);
        pool.puff(&PUFF_DUST, [0.0, 1.0, 40.0], [0.0; 3], PuffLook::default(), &mut r);
        let flat = |_: f64, _: f64, _: f64| 0.0;
        let dry = |_: f64, _: f64| None;
        let world = World { floor: &flat, water: &dry, frozen: false };
        let mut landed = Vec::new();
        pool.update(0.1, &world, &eye(), &mut landed);
        assert_eq!(pool.puff_instances.len(), 2);
        // Furthest first.
        assert!(pool.puff_instances[0].place[2] < pool.puff_instances[1].place[2]);
        let r0 = pool.puff_instances[1].place[3];
        assert!(pool.cover > 0.0);
        pool.update(1.0, &world, &eye(), &mut landed);
        assert!(pool.puff_instances[1].place[3] > r0, "it swells");
        // Sits over the flat ground, the way up straight up.
        assert_eq!(pool.puff_instances[0].ground[1], 1.0);
        pool.update(5.0, &world, &eye(), &mut landed);
        assert_eq!(pool.counts().0, 0);
    }

    #[test]
    fn a_spark_skids_off_hard_ground_and_is_gone_in_water() {
        let mut pool = ParticlePool::default();
        let mut r = || 0.5;
        assert!(pool.streak(Streak::Spark, [0.0, 0.5, 0.0], [10.0, -10.0, 0.0], StreakLook::default(), &mut r));
        let flat = |_: f64, _: f64, _: f64| 0.0;
        let dry = |_: f64, _: f64| None;
        let world = World { floor: &flat, water: &dry, frozen: false };
        let mut landed = Vec::new();
        pool.update(0.1, &world, &eye(), &mut landed);
        assert_eq!(landed.len(), 1);
        assert_eq!(pool.counts().1, 1, "it skids on");
        assert!(pool.streak_instances[0].tone[0] > 1.0, "far brighter than white");
        assert_eq!(pool.streak_instances[0].glow[0], STREAK_SPARK.glow as f32);
        let wet = |_: f64, _: f64| Some(2.0);
        let world = World { floor: &flat, water: &wet, frozen: false };
        pool.streak(Streak::Drop, [5.0, 2.5, 0.0], [0.0, -20.0, 0.0], StreakLook::default(), &mut r);
        landed.clear();
        pool.update(0.1, &world, &eye(), &mut landed);
        assert!(landed.iter().any(|l| l.wet));
        // The drop is gone into the water.
        assert!(pool.streak_instances.iter().all(|s| s.glow[0] == 1.0));
    }

    #[test]
    fn a_bubble_rises_to_the_surface_and_is_gone_there() {
        let mut pool = ParticlePool::default();
        let mut r = || 0.5;
        pool.streak(Streak::Bubble, [0.0, 1.0, 0.0], [5.0, 0.0, 0.0], StreakLook::default(), &mut r);
        let flat = |_: f64, _: f64, _: f64| 0.0;
        let deep = |_: f64, _: f64| Some(3.0);
        let world = World { floor: &flat, water: &deep, frozen: false };
        let mut landed = Vec::new();
        pool.update(0.5, &world, &eye(), &mut landed);
        assert_eq!(pool.streak_instances[0].glow[0], -1.0);
        for _ in 0..60 {
            pool.update(0.1, &world, &eye(), &mut landed);
        }
        assert_eq!(pool.counts().1, 0);
    }
}
