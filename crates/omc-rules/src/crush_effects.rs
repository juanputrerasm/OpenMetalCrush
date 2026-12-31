//! Realistic car crushing's cars of a track and what flies off them, ported from OpenMTM2 `src/game/crush-effects.js`
//! (Options, "Realistic car crushing"; the shapes are `car_crush`'s). Each frame the tires as drawn press the cars they
//! are over; from how much metal goes down, and how fast, come bits of glass, metal and paint, dust from the sides, a few
//! sparks and a crunch, and a flattened car steams from its hood for a while. A sight only: nothing hits the bits, and the
//! simulation knows nothing of it. The figures are the ports' own.

use crate::car_crush::{CarCrush, CrushMesh, Lost, Tire};
use crate::extensions::combat_debris::{step_shard, Seeded, Shard};
use crate::model_crush::ModelCrush;

/// The figures (`CRUSH_EFFECTS`): feet, seconds, cubic feet of car lost.
pub const MOST_SHARDS: usize = 500;
pub const MOST_PUFFS: usize = 120;
/// Metal going down this fast (cubic feet a second) is a crush at its hardest.
const HARD_RATE: f64 = 150.0;
/// Bits and dust puffs a cubic foot, and the most of each in one frame.
const SHARDS_PER_FT3: f64 = 3.0;
const PUFFS_PER_FT3: f64 = 0.5;
const MOST_AT_ONCE: usize = 40;
const PUFFS_AT_ONCE: usize = 6;
/// The windows burst once this much of the cab's height is gone, into this many bits, and as many more when hard.
const GLASS_AT: f64 = 0.06;
pub const GLASS: f64 = 45.0;
/// How fast bits fly: the slowest, how much more by chance, how much more at the hardest.
const SHARD_SPEED: [f64; 3] = [4.0, 7.0, 22.0];
const SPARK_SPEED: f64 = 12.0;
const SPARK_EVERY: f64 = 0.1;
const CRUNCH_EVERY: f64 = 0.35;
const CRUNCH_FROM: f64 = 0.08;
/// A car with this much of its cab gone steams this long.
const STEAM_AT: f64 = 0.45;
pub const STEAM_S: f64 = 22.0;
const STEAM_EVERY: f64 = 0.22;
/// A truck farther than this from a car does not touch it.
const REACH: f64 = 40.0;
/// The sound a crush makes, one of the game's.
pub const CRUNCH_SOUND: &str = "CRUNCHX";

/// The middle colour of a picture's RGBA8, a little dulled (`paintColour`); grey without one.
pub fn paint_colour(rgba: &[u8]) -> [u8; 3] {
    let (mut sum, mut n) = ([0u64; 3], 0u64);
    for p in rgba.as_chunks::<4>().0.iter().filter(|p| p[3] >= 128) {
        for k in 0..3 {
            sum[k] += u64::from(p[k]);
        }
        n += 1;
    }
    if n == 0 { [110; 3] } else { sum.map(|v| (v as f64 / n as f64 * 0.9 + 0.5).floor() as u8) }
}

/// How a car crushes: the port's own shape of a top-crush car, or as its model's record says.
#[derive(Clone)]
pub enum Shape {
    Car(Box<CarCrush>),
    Model(Box<ModelCrush>),
}

impl Shape {
    /// Its two parts' meshes as they now are; a car with a record is all body.
    pub fn parts(&self) -> [&[CrushMesh]; 2] {
        match self {
            Shape::Car(c) => [&c.body, &c.cab],
            Shape::Model(m) => [&m.meshes, &[]],
        }
    }
    fn press(&mut self, t: &Tire) {
        match self {
            Shape::Car(c) => c.press(t),
            Shape::Model(m) => m.press(t),
        }
    }
    fn update(&mut self, share: f64) -> Option<Lost> {
        match self {
            Shape::Car(c) => c.update(share),
            Shape::Model(m) => m.update(share),
        }
    }
    fn reset(&mut self) {
        match self {
            Shape::Car(c) => c.reset(),
            Shape::Model(m) => m.reset(),
        }
    }
    fn cab_lost(&self) -> f64 {
        match self {
            Shape::Car(c) => c.cab_lost(),
            Shape::Model(m) => m.cab_lost(),
        }
    }
    fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        match self {
            Shape::Car(c) => c.bounds(),
            Shape::Model(m) => m.bounds(),
        }
    }
}

/// A car of the track: its number in the simulation's crush, its shape, its body's matrix in the scene (column-major
/// 4x4), its cab's place in the body's frame and its paint. `bare`: it only dents and crunches; the bits, dust and steam
/// are the option's.
#[derive(Clone)]
pub struct CarIn {
    pub crush_car: usize,
    pub shape: Shape,
    pub bare: bool,
    pub cab_offset: [f64; 3],
    pub matrix: [f32; 16],
    pub colour: [u8; 3],
}

#[derive(Clone)]
struct Car {
    car: CarIn,
    glass_out: bool,
    shards_due: f64,
    puffs_due: f64,
    since_crunch: f64,
    since_sparks: f64,
    steam: f64,
    since_steam: f64,
}

/// A truck as drawn, game feet: its hubs (front left and right, rear left and right), its tires' radius and width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Truck {
    pub hubs: [[f64; 3]; 4],
    pub radius: f64,
    pub width: f64,
    /// Its hull points, for the cars with a record.
    pub points: Option<[[f64; 3]; 12]>,
}

/// A bit in the air or on the ground: glass, metal or its car's paint (`shard.kind`), and how it is turned.
#[derive(Clone)]
pub struct Bit {
    pub shard: Shard,
    pub colour: [u8; 3],
    pub angle: [f64; 3],
}

/// A puff of dust or steam, game feet as drawn.
#[derive(Clone)]
pub struct Puff {
    pub pos: [f64; 3],
    pub colour: [u8; 3],
    size: f64,
    grow: f64,
    rise: f64,
    life: f64,
    age: f64,
    opacity: f64,
    drift: [f64; 2],
}

impl Puff {
    /// Its width and how much of it shows now: in quickly, out slowly (`puffLook`).
    pub fn look(&self) -> (f64, f64) {
        let t = self.age / self.life;
        (self.size + self.grow * t, self.opacity * if t < 0.15 { t / 0.15 } else { 1.0 - (t - 0.15) / 0.85 })
    }
}

/// Sparks to throw with the race's own: whose, where (drawn space), and how many, hard and fast.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrushSparks {
    pub truck: usize,
    pub pos: [f64; 3],
    pub steps: u32,
    pub force: f64,
    pub speed: f64,
}

/// A crunch to play (`CRUNCH_SOUND`), in the simulation's world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crunch {
    pub gain: f64,
    pub rate: f64,
    pub pos: [f64; 3],
}

/// What a frame gives: the cars whose shapes changed (by their place in `CrushedCars::shape`), sparks and sounds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CrushOut {
    pub changed: Vec<usize>,
    pub sparks: Vec<CrushSparks>,
    pub sounds: Vec<Crunch>,
}

/// One frame's input: the step (0 while nothing moves), the simulation's crush by car, the trucks as drawn, the drawn
/// copy of a world place, and the ground at (x, z, y).
pub struct CrushFrame<'a> {
    pub dt: f64,
    pub shares: &'a [f64],
    pub trucks: &'a [Option<Truck>],
    pub near: &'a dyn Fn([f64; 3]) -> [f64; 3],
    pub floor_at: &'a dyn Fn(f64, f64, f64) -> f64,
}

/// The track's top-crush cars (`createCrushedCars`).
#[derive(Clone)]
pub struct CrushedCars {
    cars: Vec<Car>,
    pub shards: Vec<Bit>,
    pub puffs: Vec<Puff>,
    rand: Seeded,
    last_hubs: Vec<Option<[[f64; 3]; 4]>>,
    last_points: Vec<Option<[[f64; 3]; 12]>>,
    world_ft: f64,
}

/// A game-frame difference (world feet) in the car's frame: the scene mirrors z, and the matrix is a rotation.
fn into_car(m: &[f32; 16], d: [f64; 3]) -> [f64; 3] {
    [0, 4, 8].map(|c| m[c] as f64 * d[0] + m[c + 1] as f64 * d[1] - m[c + 2] as f64 * d[2])
}

/// A direction in the car's frame in the world, game feet.
fn turned(m: &[f32; 16], p: [f64; 3]) -> [f64; 3] {
    let at = |r: usize| m[r] as f64 * p[0] + m[r + 4] as f64 * p[1] + m[r + 8] as f64 * p[2];
    [at(0), at(1), -at(2)]
}

/// A place in the car's frame in the world, game feet.
fn into_world(m: &[f32; 16], p: [f64; 3]) -> [f64; 3] {
    let t = turned(m, p);
    [t[0] + m[12] as f64, t[1] + m[13] as f64, t[2] - m[14] as f64]
}

fn length(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

impl CrushedCars {
    pub fn new(cars: Vec<CarIn>, world_ft: f64) -> CrushedCars {
        let cars = cars
            .into_iter()
            .map(|car| Car { car, glass_out: false, shards_due: 0.0, puffs_due: 0.0, since_crunch: f64::INFINITY, since_sparks: f64::INFINITY, steam: 0.0, since_steam: 0.0 })
            .collect();
        CrushedCars { cars, shards: Vec::new(), puffs: Vec::new(), rand: Seeded::new(1), last_hubs: Vec::new(), last_points: Vec::new(), world_ft }
    }

    /// How many cars there are.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.cars.len()
    }

    /// Car `i`'s shape, its meshes as they now are.
    pub fn shape(&self, i: usize) -> &Shape {
        &self.cars[i].car.shape
    }

    /// The cars whole again, but for the crush the next frame gives, and nothing in the air (`reset`).
    pub fn reset(&mut self) {
        for c in &mut self.cars {
            c.car.shape.reset();
            c.glass_out = false;
            c.steam = 0.0;
        }
        self.shards.clear();
        self.puffs.clear();
        self.last_hubs.clear();
        self.last_points.clear();
    }

    fn puff(&mut self, p: Puff) {
        if self.puffs.len() >= MOST_PUFFS {
            self.puffs.remove(0);
        }
        self.puffs.push(p);
    }

    fn shard(&mut self, colour: [u8; 3], pos: [f64; 3], kind: &'static str, hard: f64) {
        if self.shards.len() >= MOST_SHARDS {
            self.shards.remove(0);
        }
        // Out from the car's middle any way round, and up.
        let r = &mut self.rand;
        let (turn, up) = (r.next() * std::f64::consts::TAU, 0.35 + r.next() * 0.75);
        let speed = SHARD_SPEED[0] + r.next() * SHARD_SPEED[1] + r.next() * SHARD_SPEED[2] * hard;
        let size = if kind == "glass" { 0.06 + r.next() * 0.12 } else { 0.08 + r.next() * 0.24 * if r.next() < 0.15 { 2.0 } else { 1.0 } };
        let spin = [(r.next() - 0.5) * 24.0, (r.next() - 0.5) * 24.0, (r.next() - 0.5) * 24.0];
        let h = size * (0.3 + r.next() * 0.7);
        let (shade, life) = (0.18 + r.next() * 0.42, 5.0 + r.next() * 4.0);
        let shard = Shard { pos, vel: [turn.cos() * speed, up * speed, turn.sin() * speed], spin, size: [size, h], kind, shade, life, still: false };
        self.shards.push(Bit { shard, colour, angle: [0.0; 3] });
    }

    /// One frame (`frame`).
    pub fn frame(&mut self, f: &CrushFrame) -> CrushOut {
        let mut out = CrushOut::default();
        let (dt, w) = (f.dt, self.world_ft);
        let wrap = |d: f64| d - (d / w).round() * w;
        for i in 0..self.cars.len() {
            let c = &mut self.cars[i];
            let m = c.car.matrix;
            // A vehicle the simulation keeps a solid box is not dented.
            if matches!(c.car.shape, Shape::Model(_)) && f.shares.get(c.car.crush_car).is_none() {
                continue;
            }
            let from = |h: [f64; 3]| [wrap(h[0] - m[12] as f64), h[1] - m[13] as f64, wrap(h[2] + m[14] as f64)];
            let mut on: Option<(usize, f64)> = None;
            for (t, truck) in f.trucks.iter().enumerate() {
                let Some(truck) = truck.filter(|t| length(from(t.hubs[0])) <= REACH) else { continue };
                let last = self.last_hubs.get(t).copied().flatten();
                let went = |k: usize| last.map(|l| [wrap(truck.hubs[k][0] - l[k][0]), truck.hubs[k][1] - l[k][1], wrap(truck.hubs[k][2] - l[k][2])]);
                for k in 0..4 {
                    let d = from(truck.hubs[k]);
                    // Along the axle: from the pair's left wheel to its right.
                    let (l, r) = (truck.hubs[k & 2], truck.hubs[(k & 2) + 1]);
                    let a = [r[0] - l[0], r[1] - l[1], r[2] - l[2]];
                    let len = length(a);
                    if len.is_nan() || len <= 0.0 {
                        continue;
                    }
                    c.car.shape.press(&Tire {
                        hub: into_car(&m, d),
                        axle: into_car(&m, a.map(|v| v / len)),
                        radius: truck.radius,
                        width: truck.width,
                        from: went(k).map(|g| into_car(&m, [d[0] - g[0], d[1] - g[1], d[2] - g[2]])),
                    });
                }
                if let (Shape::Model(shape), Some(points)) = (&mut c.car.shape, &truck.points) {
                    let last = self.last_points.get(t).copied().flatten();
                    for (k, p) in points.iter().enumerate() {
                        let d = from(*p);
                        let was = last.map(|l| into_car(&m, [d[0] - wrap(p[0] - l[k][0]), d[1] - (p[1] - l[k][1]), d[2] - wrap(p[2] - l[k][2])]));
                        shape.press_point(into_car(&m, d), was);
                    }
                }
                let speed = went(0).filter(|_| dt > 0.0).map_or(0.0, |g| length(g) / dt);
                if on.is_none_or(|(_, s)| speed > s) {
                    on = Some((t, speed));
                }
            }
            let lost = c.car.shape.update(f.shares.get(c.car.crush_car).copied().unwrap_or(0.0));
            if lost.is_some() {
                out.changed.push(i);
            }
            let cab_lost = c.car.shape.cab_lost();
            if cab_lost < GLASS_AT {
                c.glass_out = false;
                c.steam = 0.0;
            }
            if dt.is_nan() || dt <= 0.0 {
                continue;
            }
            c.since_crunch += dt;
            c.since_sparks += dt;
            let (min, max) = c.car.shape.bounds();
            let (colour, middle, bare) = (c.car.colour, c.car.cab_offset, c.car.bare);
            if let Some(lost) = lost.filter(|l| l.volume > 1e-3) {
                let (hard, glassy) = ((lost.volume / dt / HARD_RATE).min(1.0), lost.cab_volume / lost.volume);
                let place = (f.near)(into_world(&m, lost.pos));
                let thrown = if bare { 0.0 } else { lost.volume };
                c.shards_due += thrown * SHARDS_PER_FT3 * (0.4 + 0.6 * hard);
                let bits = c.shards_due.floor();
                c.shards_due -= bits;
                c.puffs_due += thrown * PUFFS_PER_FT3;
                let dust = c.puffs_due.floor();
                c.puffs_due -= dust;
                let burst = !bare && !c.glass_out && cab_lost >= GLASS_AT;
                c.glass_out |= burst;
                if let Some((truck, speed)) = on.filter(|(_, s)| !bare && *s > SPARK_SPEED && c.since_sparks >= SPARK_EVERY) {
                    c.since_sparks = 0.0;
                    out.sparks.push(CrushSparks { truck, pos: place, steps: 1 + (4.0 * hard).round() as u32, force: 400.0 + 2000.0 * hard, speed });
                }
                let crunch = hard > CRUNCH_FROM && c.since_crunch >= CRUNCH_EVERY;
                if crunch {
                    c.since_crunch = 0.0;
                }
                if !bare && c.steam == 0.0 && cab_lost >= STEAM_AT {
                    c.steam = STEAM_S;
                }
                for _ in 0..(bits as usize).min(MOST_AT_ONCE) {
                    let pick = self.rand.next();
                    let at = [
                        (lost.pos[0] + (self.rand.next() - 0.5) * 3.0).clamp(min[0], max[0]),
                        lost.pos[1] + 0.2 + self.rand.next() * 0.3,
                        (lost.pos[2] + (self.rand.next() - 0.5) * 3.0).clamp(min[2], max[2]),
                    ];
                    let kind = if pick < 0.35 * glassy { "glass" } else if pick < 0.65 { "body" } else { "metal" };
                    self.shard(colour, (f.near)(into_world(&m, at)), kind, hard);
                }
                if burst {
                    for _ in 0..(GLASS * (1.0 + hard)).round() as usize {
                        let at = [middle[0] + (self.rand.next() - 0.5) * 5.0, max[1] - 0.6, middle[2] + (self.rand.next() - 0.5) * 6.0];
                        self.shard(colour, (f.near)(into_world(&m, at)), "glass", 0.3 + 0.7 * hard);
                    }
                }
                // Dust, out from under both sides.
                for _ in 0..(dust as usize).min(PUFFS_AT_ONCE) {
                    let r = &mut self.rand;
                    let side = if r.next() < 0.5 { -1.0 } else { 1.0 };
                    let away = turned(&m, [side * (2.0 + r.next() * 4.0 + 4.0 * hard), 0.0, (r.next() - 0.5) * 3.0]);
                    let at = [if side > 0.0 { max[0] + 0.3 } else { min[0] - 0.3 }, min[1] + 0.4, (lost.pos[2] + (r.next() - 0.5) * 5.0).clamp(min[2], max[2])];
                    let life = 1.3 + r.next() * 0.6;
                    self.puff(Puff { pos: (f.near)(into_world(&m, at)), colour: [0xa7, 0x9a, 0x86], size: 1.4, grow: 4.0 + 3.0 * hard, rise: 1.5, life, age: 0.0, opacity: 0.22 + 0.2 * hard, drift: [away[0], away[2]] });
                }
                if crunch {
                    out.sounds.push(Crunch { gain: 0.35 + 0.65 * hard, rate: 0.85 + self.rand.next() * 0.3, pos: into_world(&m, lost.pos) });
                }
            }
            // Steam from under the hood (the scene's -z is the front), thinner as it runs out; then never again.
            let c = &mut self.cars[i];
            if c.steam > 0.0 {
                c.steam -= dt;
                if c.steam <= 0.0 {
                    c.steam = -1.0;
                }
                c.since_steam += dt;
                if c.since_steam >= STEAM_EVERY {
                    c.since_steam = 0.0;
                    let left = (c.steam / STEAM_S).max(0.0);
                    let r = &mut self.rand;
                    let at = [(r.next() - 0.5) * 2.5, (min[1] + max[1]) / 2.0, min[2] + 1.0 + r.next() * 1.5];
                    let drift = [(r.next() - 0.5) * 2.0, (r.next() - 0.5) * 2.0];
                    self.puff(Puff { pos: (f.near)(into_world(&m, at)), colour: [0xdf, 0xe4, 0xe8], size: 0.8, grow: 3.5, rise: 4.5, life: 2.2, age: 0.0, opacity: 0.1 + 0.25 * left, drift });
                }
            }
        }
        self.last_hubs = f.trucks.iter().map(|t| t.map(|t| t.hubs)).collect();
        self.last_points = f.trucks.iter().map(|t| t.and_then(|t| t.points)).collect();
        self.shards.retain_mut(|b| {
            let s = &mut b.shard;
            let floor = if s.still { 0.0 } else { (f.floor_at)(s.pos[0], s.pos[2], s.pos[1]) };
            step_shard(s, dt, floor);
            for a in 0..3 {
                b.angle[a] += s.spin[a] * dt;
            }
            s.life > 0.0
        });
        self.puffs.retain_mut(|p| {
            p.age += dt;
            // Its drift dies down as it spreads.
            let slow = (-1.5 * p.age).exp();
            p.pos[0] += p.drift[0] * slow * dt;
            p.pos[1] += p.rise * (1.0 - p.age / p.life * 0.5) * dt;
            p.pos[2] += p.drift[1] * slow * dt;
            p.age < p.life
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car_crush::{refine_car, tests::cuboid};

    /// A car lying along the world's x, as Arizona's do (psi 90 degrees).
    fn fleet() -> CrushedCars {
        let mut parts = refine_car(&[vec![cuboid([-3.0, -1.0, -7.5], [3.0, 1.0, 7.5])], vec![cuboid([-2.5, 0.0, -3.0], [2.5, 1.6, 3.0])]], 1);
        let cab = parts.pop().unwrap();
        let shape = Shape::Car(Box::new(CarCrush::new(parts.pop().unwrap(), cab, [0.0, 1.0, 0.0]).unwrap()));
        let matrix = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 500.0, 1.0, -500.0, 1.0];
        CrushedCars::new(vec![CarIn { crush_car: 0, shape, bare: false, cab_offset: [0.0, 1.0, 0.0], matrix, colour: [90, 20, 20] }], 8192.0)
    }

    fn run(cars: &mut CrushedCars, dt: f64, share: f64, trucks: &[Option<Truck>]) -> CrushOut {
        cars.frame(&CrushFrame { dt, shares: &[share], trucks, near: &|p| p, floor_at: &|_, _, _| 0.0 })
    }

    fn truck(x: f64, y: f64, z: f64) -> Option<Truck> {
        Some(Truck { hubs: [[x, y + 3.0, z + 4.0], [x, y + 3.0, z - 4.0], [x + 12.0, y + 3.0, z + 4.0], [x + 12.0, y + 3.0, z - 4.0]], radius: 3.0, width: 4.0, points: None })
    }

    #[test]
    fn a_hard_crush_throws_more_and_is_louder_than_a_slow_one() {
        let drive = |seconds: f64| {
            let mut cars = fleet();
            let (mut most, mut gain) = (0, 0.0f64);
            for k in 0..(seconds * 60.0) as usize {
                let out = run(&mut cars, 1.0 / 60.0, (k as f64 / 60.0 / seconds).min(1.0), &[]);
                gain = out.sounds.iter().fold(gain, |g, s| g.max(s.gain));
                most = most.max(cars.shards.len());
            }
            (most, gain)
        };
        let (hard, slow) = (drive(0.2), drive(4.0));
        assert!(hard.0 > slow.0 && hard.1 > slow.1, "{hard:?} against {slow:?}");
        assert!(hard.0 >= GLASS as usize && hard.0 <= MOST_SHARDS);
        let mut still = fleet();
        assert_eq!(run(&mut still, 1.0 / 60.0, 0.0, &[truck(400.0, 0.0, 500.0)]), CrushOut::default());
    }

    #[test]
    fn the_tires_are_where_they_are_drawn_in_whichever_copy_of_the_world() {
        for x in [500.0, 500.0 + 8192.0] {
            let mut cars = fleet();
            run(&mut cars, 1.0 / 60.0, 0.0, &[truck(x + 5.0, 6.0, 496.0)]);
            let out = run(&mut cars, 1.0 / 60.0, 0.0, &[truck(x + 5.5, 1.6, 496.0)]);
            assert_eq!(out.changed, [0]);
            assert_eq!(out.sparks.len(), 1);
            // The model's front (the scene's -z) lies toward the world's +x.
            let top = |z: std::ops::Range<f32>| cars.shape(0).parts()[0][0].positions.as_chunks::<3>().0.iter().filter(|p| z.contains(&p[2]) && p[0].abs() < 1.0).map(|p| p[1]).fold(f32::MIN, f32::max);
            assert!(top(-6.0..-5.0) < 0.95, "dented to {}", top(-6.0..-5.0));
            assert_eq!(top(5.0..6.0), 1.0);
        }
    }

    #[test]
    fn a_flattened_car_steams_then_stops_for_good() {
        let mut cars = fleet();
        run(&mut cars, 1.0 / 60.0, 1.0, &[]);
        for _ in 0..40 {
            run(&mut cars, 0.1, 1.0, &[]);
        }
        let steam = cars.puffs.last().expect("steam");
        assert!(steam.pos[0] > 503.0 && steam.look().1 > 0.0);
        for _ in 0..270 {
            run(&mut cars, 0.1, 1.0, &[]);
        }
        assert!(cars.puffs.is_empty() && cars.shards.is_empty());
    }

    #[test]
    fn paused_nothing_is_thrown_and_back_in_time_the_car_is_whole() {
        let mut cars = fleet();
        let was = cars.shape(0).parts()[1].to_vec();
        run(&mut cars, 0.0, 1.0, &[]);
        assert!(cars.shards.is_empty() && cars.shape(0).parts()[1] != was);
        run(&mut cars, 1.0 / 60.0, 0.0, &[]);
        assert_eq!(cars.shape(0).parts()[1], was);
        run(&mut cars, 1.0 / 60.0, 0.5, &[]);
        cars.reset();
        run(&mut cars, 0.0, 0.0, &[]);
        assert_eq!(cars.shape(0).parts()[1], was);
    }

    #[test]
    fn the_paint_is_the_pictures_middle_colour() {
        assert_eq!(paint_colour(&[200, 100, 0, 255, 0, 100, 200, 255, 9, 9, 9, 0]), [90, 90, 90]);
        assert_eq!(paint_colour(&[]), [110, 110, 110]);
    }
}
