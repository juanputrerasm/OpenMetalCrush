//! What Combat draws as the race runs, ported from OpenMTM2 `src/render/extensions/combat-scene.js` (docs/EXTENSIONS.md),
//! from the runtime's view (game/extensions/combat-session.js, its JSON here):
//!
//! - each truck's lost wheels hidden, and a hurt wheel wobbling on its hub (`TruckLook`, drawn by the renderer);
//! - the loose wheels where the simulation has them (`LooseTire`: the truck's own tire drawn on its own);
//! - a shock and a piece of axle bar flying off when a wheel comes off, with a flash at the hub;
//! - a wreck's torn-off axle (omc-rules `combat::axles_lost`): gone from the truck and thrown;
//! - debris torn off by every hit, more and bigger the harder it was (omc-rules `combat_debris`);
//! - sparks with every hit and from a bare axle end dragging on the ground (`SparkTouch`: the race's own sparks, which
//!   the app throws with its tire effects);
//! - smoke from a hurt engine, grey then black, with flames near the end, and a column of smoke over a wreck.
//!
//! None of it is in a replay. The state machine is here; the drawing is `gpu`.

use super::gpu::{LitInstance, Mesh, SpriteInstance};
use super::srgb;
use glam::{EulerRot, Mat4, Quat, Vec3};
use omc_rules::extensions::combat::axles_lost;
use omc_rules::extensions::combat_debris::{debris_shards, step_shard, Seeded, Shard};
use serde_json::Value;
use std::collections::HashMap;

/// Most debris shards, smoke puffs and flying parts drawn at once.
pub const MOST_SHARDS: usize = 700;
pub const MOST_PUFFS: usize = 160;
pub const MOST_PARTS: usize = 24;
/// A hurt wheel wobbles under this share of its hit points; the engine smokes under these.
const WOBBLE_UNDER: f64 = 0.4;
const SMOKE_GREY: f64 = 0.5;
const SMOKE_BLACK: f64 = 0.2;
const FLAMES: f64 = 0.06;
/// Seconds a wreck smokes, and a flying part lies before it goes.
const WRECK_SMOKE_S: f64 = 25.0;
const PART_LIFE_S: f64 = 30.0;

/// A truck as drawn (`poses[i]`): game feet and its row-major body matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnPose {
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
    /// The size it is drawn at against its own (Tiny trucks).
    pub scale: f64,
}

/// A mode's say over a truck's wheels and axles (truck-object.js `setTire`, `setAxle`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TruckLook {
    pub hidden_tires: [bool; 4],
    /// 0 to 1: how much each wheel wobbles on its hub as it turns.
    pub wobble: [f32; 4],
    pub hidden_axles: [bool; 2],
}

/// A loose wheel: the truck whose tire it is, which one, and its matrix in the scene (`tireModel`, `toSceneMatrix`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LooseTire {
    pub truck: usize,
    pub wheel: usize,
    pub model: Mat4,
}

/// A part that came off a destructible truck (OpenMTM2 `src/render/loose-parts.js`): its number in the simulation, the
/// truck model and the part of it, and its matrix in the scene with the model's own frame (the pivot at the box).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoosePart {
    pub id: u64,
    pub model: usize,
    pub part: usize,
    pub matrix: Mat4,
}

/// A burst of the race's sparks (`effects.touch(truck, pos, steps, force, speed, flags, true)`), game feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SparkTouch {
    pub truck: usize,
    pub pos: [f64; 3],
    pub steps: u32,
    pub force: f64,
    pub speed: f64,
}

/// One frame's input (`update`'s argument): the mode's view, the trucks as drawn, the step, the drawn copy of a world
/// point nearest the camera (`near`) and the ground under a point (`floorAt(x, z, y)`).
pub struct CombatInput<'a> {
    pub state: Option<&'a Value>,
    pub poses: &'a [Option<DrawnPose>],
    pub dt: f64,
    pub near: &'a dyn Fn([f64; 3]) -> [f64; 3],
    pub floor_at: &'a dyn Fn(f64, f64, f64) -> f64,
}

/// What the frame draws.
#[derive(Debug, Clone, Default)]
pub struct CombatDraw {
    pub lit: Vec<(Mesh, LitInstance)>,
    pub sprites: Vec<SpriteInstance>,
    pub glows: Vec<SpriteInstance>,
    pub looks: Vec<TruckLook>,
    pub loose: Vec<LooseTire>,
    pub sparks: Vec<SparkTouch>,
}

struct DrawnShard {
    shard: Shard,
    colour: [f32; 4],
    angle: [f64; 3],
}

struct Part {
    mesh: Mesh,
    shard: Shard,
    angle: [f64; 3],
}

struct Puff {
    pos: [f64; 3],
    colour: [f32; 4],
    size: f64,
    grow: f64,
    rise: f64,
    life: f64,
    age: f64,
    opacity: f64,
    drift: [f64; 2],
    flame: bool,
}

struct Flash {
    pos: [f64; 3],
    age: f64,
    big: bool,
}

#[derive(Clone, Copy)]
struct PuffSpec {
    colour: u32,
    size: f64,
    grow: f64,
    rise: f64,
    life: f64,
    opacity: f64,
    flame: bool,
}

const PUFF: PuffSpec = PuffSpec { colour: 0xffffff, size: 3.0, grow: 4.0, rise: 6.0, life: 2.5, opacity: 0.7, flame: false };

fn rgb(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

/// A truck's paint for its debris, by its number: muted, as paint chips are (`bodyColour`, HSL in sRGB).
fn body_colour(i: usize) -> [f32; 4] {
    let h = ((i as f64 * 0.137) + 0.02).rem_euclid(1.0);
    let (s, l) = (0.4, 0.38);
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue = |t: f64| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * 6.0 * (2.0 / 3.0 - t)
        } else {
            p
        }
    };
    let c = [hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0)].map(|x| (x * 255.0).round().clamp(0.0, 255.0) as u8);
    srgb(c, 1.0)
}

fn f3(v: Option<&Value>) -> Option<[f64; 3]> {
    let a = v?.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
}

fn f9(v: Option<&Value>) -> Option<[f64; 9]> {
    let a = v?.as_array()?;
    let mut m = [0.0; 9];
    for (k, x) in m.iter_mut().enumerate() {
        *x = a.get(k)?.as_f64()?;
    }
    Some(m)
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64)
}

/// A flat shard's matrix in the scene: where it is (game feet), how it is turned and its width and height.
pub fn shard_matrix(pos: [f64; 3], angle: [f64; 3], size: [f64; 2]) -> [f32; 16] {
    scene_matrix(pos, angle, Vec3::new(size[0] as f32, size[1] as f32, 1.0)).to_cols_array()
}

fn scene_matrix(pos: [f64; 3], angle: [f64; 3], scale: Vec3) -> Mat4 {
    // three.js `Object3D`: position (z mirrored), rotation Euler XYZ, scale.
    let q = Quat::from_euler(EulerRot::XYZ, angle[0] as f32, angle[1] as f32, angle[2] as f32);
    Mat4::from_scale_rotation_translation(scale, q, Vec3::new(pos[0] as f32, pos[1] as f32, -pos[2] as f32))
}

/// Combat's scene for one race (`createCombatScene`).
pub struct CombatScene {
    shards: Vec<DrawnShard>,
    parts: Vec<Part>,
    puffs: Vec<Puff>,
    flashes: Vec<Flash>,
    seen_hits: f64,
    seen_events: f64,
    clock: f64,
    wrecks: HashMap<usize, f64>,
    engine_timers: Vec<f64>,
    axles_shown: HashMap<usize, [bool; 2]>,
    /// The puffs' drift (`Math.random`).
    random: u64,
}

impl Default for CombatScene {
    fn default() -> Self {
        CombatScene::new()
    }
}

impl CombatScene {
    pub fn new() -> CombatScene {
        CombatScene {
            shards: Vec::new(),
            parts: Vec::new(),
            puffs: Vec::new(),
            flashes: Vec::new(),
            seen_hits: 0.0,
            seen_events: 0.0,
            clock: 0.0,
            wrecks: HashMap::new(),
            engine_timers: Vec::new(),
            axles_shown: HashMap::new(),
            random: 0x2545_f491_4f6c_dd1d,
        }
    }

    fn rand(&mut self) -> f64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        (self.random >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Throw debris for one hit (world feet in drawn space).
    fn throw_debris(&mut self, id: f64, truck: usize, force: f64, vel: [f64; 3], pos: [f64; 3], normal: [f64; 3]) {
        let seed = ((id as i64 as u64).wrapping_mul(2_654_435_761) & 0xffff_ffff) as u32;
        let body = body_colour(truck);
        for shard in debris_shards(pos, normal, vel, force, seed) {
            if self.shards.len() >= MOST_SHARDS {
                self.shards.remove(0);
            }
            let colour = match shard.kind {
                "glass" => srgb([0xbf, 0xd8, 0xe8], 1.0),
                // `new THREE.Color(shade, shade, shade * 1.05)`: linear already.
                "metal" => [shard.shade as f32, shard.shade as f32, (shard.shade * 1.05) as f32, 1.0],
                _ => body,
            };
            self.shards.push(DrawnShard { shard, colour, angle: [0.0; 3] });
        }
    }

    fn puff(&mut self, pos: [f64; 3], p: PuffSpec) {
        if self.puffs.len() >= MOST_PUFFS {
            self.puffs.remove(0);
        }
        let drift = [(self.rand() - 0.5) * 2.0, (self.rand() - 0.5) * 2.0];
        self.puffs.push(Puff { pos, colour: srgb(rgb(p.colour), 1.0), size: p.size, grow: p.grow, rise: p.rise, life: p.life, age: 0.0, opacity: p.opacity, drift, flame: p.flame });
    }

    /// A part thrown from `pos` (drawn space), tumbling (`throwPart`).
    fn throw_part(&mut self, mesh: Mesh, pos: [f64; 3], rand: &mut Seeded, up: f64) {
        if self.parts.len() >= MOST_PARTS {
            self.parts.remove(0);
        }
        let vel = [(rand.next() - 0.5) * 30.0, up + rand.next() * 14.0, (rand.next() - 0.5) * 30.0];
        let spin = [(rand.next() - 0.5) * 14.0, (rand.next() - 0.5) * 14.0, (rand.next() - 0.5) * 14.0];
        let shard = Shard { pos: [pos[0], pos[1] + 0.5, pos[2]], vel, spin, size: [1.0, 1.0], kind: "part", shade: 0.0, life: PART_LIFE_S, still: false };
        self.parts.push(Part { mesh, shard, angle: [0.0; 3] });
    }

    /// A wheel came off: a flash, a shock and a piece of axle bar, and a burst of debris (`wheelOff`).
    fn wheel_off(&mut self, pos: [f64; 3], seed: u32, truck: usize, out: &mut CombatDraw) {
        let mut rand = Seeded::new(seed);
        self.flashes.push(Flash { pos, age: 0.0, big: false });
        for mesh in [Mesh::Shock, Mesh::Bar] {
            self.throw_part(mesh, pos, &mut rand, 14.0);
        }
        self.throw_debris(seed as f64, truck, 160.0, [0.0; 3], pos, [0.0, 1.0, 0.0]);
        out.sparks.push(SparkTouch { truck, pos, steps: 40, force: 6000.0, speed: 60.0 });
    }

    /// A wreck tore an axle off: the beam, its differential, its bars and shocks thrown, a flash and debris (`axleOff`).
    fn axle_off(&mut self, pos: [f64; 3], seed: u32, truck: usize, out: &mut CombatDraw) {
        let mut rand = Seeded::new(seed);
        self.flashes.push(Flash { pos, age: 0.0, big: true });
        for mesh in [Mesh::Axle, Mesh::Diff, Mesh::Bar, Mesh::Bar, Mesh::Shock, Mesh::Shock] {
            self.throw_part(mesh, pos, &mut rand, 18.0);
        }
        self.throw_debris(seed as f64, truck, 220.0, [0.0; 3], pos, [0.0, 1.0, 0.0]);
        out.sparks.push(SparkTouch { truck, pos, steps: 60, force: 8000.0, speed: 70.0 });
    }

    /// One frame (`update`).
    pub fn update(&mut self, input: &CombatInput) -> CombatDraw {
        let mut out = CombatDraw::default();
        let Some(state) = input.state else { return out };
        let mode = state.get("mode").and_then(Value::as_str).unwrap_or("");
        // A mode with Combat's damage (Combat, Deathmatch), or Loose Wheels' state in Combat's shape.
        if !(omc_rules::extensions::uses_combat_damage(mode) || mode == "loose-wheels") {
            return out;
        }
        let dt = input.dt;
        self.clock += dt;
        let near = input.near;
        let trucks: Vec<&Value> = state.get("trucks").and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_default();
        // Lost wheels hidden, hurt ones wobbling; a wreck's torn-off axle gone, and thrown the moment it goes.
        for (i, truck) in trucks.iter().enumerate() {
            let mut look = TruckLook::default();
            for w in 0..4 {
                let share = truck.get("wheels").and_then(|a| a.get(w)).and_then(Value::as_f64).unwrap_or(1.0);
                look.hidden_tires[w] = share < 0.0;
                look.wobble[w] = if (0.0..WOBBLE_UNDER).contains(&share) { (1.0 - share / WOBBLE_UNDER) as f32 } else { 0.0 };
            }
            let lost = match truck.get("axles").and_then(Value::as_array) {
                Some(a) => [0, 1].map(|k| a.get(k).and_then(Value::as_bool).unwrap_or(false)),
                None => axles_lost(Some(truck)),
            };
            let shown = self.axles_shown.get(&i).copied().unwrap_or([false; 2]);
            for k in 0..2 {
                look.hidden_axles[k] = lost[k];
                if let (true, false, Some(pose)) = (lost[k], shown[k], input.poses.get(i).copied().flatten()) {
                    // The axle's middle: along the body's z to its hubs (about 6 ft each way), a little under the origin.
                    let m = pose.matrix;
                    let (y, z) = (-2.0 * pose.scale, if k == 0 { 6.0 } else { -6.0 } * pose.scale);
                    let at = near([pose.pos[0] + m[1] * y + m[2] * z, pose.pos[1] + m[4] * y + m[5] * z, pose.pos[2] + m[7] * y + m[8] * z]);
                    self.axle_off(at, (i * 977 + k * 31 + 5) as u32, i, &mut out);
                }
            }
            self.axles_shown.insert(i, lost);
            out.looks.push(look);
        }
        // New hits: their debris, and a burst of sparks, the harder the more.
        for hit in state.get("hits").and_then(Value::as_array).into_iter().flatten() {
            let id = num(hit, "id").unwrap_or(0.0);
            if id <= self.seen_hits {
                continue;
            }
            self.seen_hits = id;
            let truck = num(hit, "truck").unwrap_or(0.0) as usize;
            let at = near(f3(hit.get("pos")).unwrap_or([0.0; 3]));
            let vel = f3(hit.get("vel")).unwrap_or([0.0; 3]);
            let force = num(hit, "force").unwrap_or(0.0);
            self.throw_debris(id, truck, force, vel, at, f3(hit.get("normal")).unwrap_or([0.0, 1.0, 0.0]));
            let speed = (vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]).sqrt();
            out.sparks.push(SparkTouch { truck, pos: at, steps: 40u32.min((4.0 + (force / 6.0).round()) as u32), force: 900.0 + force * 30.0, speed: speed.max(40.0) });
        }
        // New events: a wheel off (from the loose wheel's place), a wreck's smoke.
        let loose: Vec<&Value> = state.get("loose").and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_default();
        for e in state.get("log").and_then(Value::as_array).into_iter().flatten() {
            let id = num(e, "id").unwrap_or(0.0);
            if id <= self.seen_events {
                continue;
            }
            self.seen_events = id;
            let truck = num(e, "truck").unwrap_or(0.0) as usize;
            let pose = input.poses.get(truck).copied().flatten();
            match e.get("kind").and_then(Value::as_str).unwrap_or("") {
                "wheel" => {
                    let wheel = num(e, "wheel");
                    let l = loose.iter().rev().find(|x| num(x, "truck") == Some(truck as f64) && num(x, "wheel") == wheel);
                    let at = match l.and_then(|l| f3(l.get("pos"))) {
                        Some(p) => near(p),
                        None => pose.map_or([0.0; 3], |p| p.pos),
                    };
                    self.wheel_off(at, (id as i64 as u64).wrapping_mul(97).wrapping_add(13) as u32, truck, &mut out);
                }
                // Back whole (Deathmatch's respawn): the wreck smokes no more.
                "revive" => {
                    self.wrecks.remove(&truck);
                }
                "wreck" => {
                    if let Some(p) = pose {
                        self.wrecks.insert(truck, self.clock);
                        self.throw_debris(id * 131.0 + 7.0, truck, 260.0, [0.0; 3], p.pos, [0.0, 1.0, 0.0]);
                        for _ in 0..6 {
                            self.puff(p.pos, PuffSpec { colour: 0x8a7a66, size: 6.0, grow: 10.0, rise: 3.0, life: 3.0, opacity: 0.6, ..PUFF });
                        }
                    }
                }
                _ => {}
            }
        }
        // Loose wheels, where the simulation has them: the truck's own tire drawn on its own.
        for l in &loose {
            let (Some(pos), Some(m)) = (f3(l.get("pos")), f9(l.get("matrix"))) else { continue };
            out.loose.push(LooseTire { truck: num(l, "truck").unwrap_or(0.0) as usize, wheel: num(l, "wheel").unwrap_or(0.0) as usize, model: crate::frame::to_scene_matrix(&m, near(pos)) });
        }
        // A bare axle end dragging: sparks, six times what a scraping hull throws.
        for stub in state.get("stubs").and_then(Value::as_array).into_iter().flatten() {
            let speed = num(stub, "speed").unwrap_or(0.0);
            if speed < 3.0 || dt == 0.0 {
                continue;
            }
            let steps = 1u32.max((dt * 60.0 * 6.0).round() as u32);
            out.sparks.push(SparkTouch { truck: num(stub, "truck").unwrap_or(0.0) as usize, pos: near(f3(stub.get("pos")).unwrap_or([0.0; 3])), steps, force: 400.0 + speed * 20.0, speed });
        }
        // A hurt engine smokes from the bed, over the rear axle (a monster truck's engine sits behind the cab); a wreck
        // smokes on.
        if self.engine_timers.len() < trucks.len() {
            self.engine_timers.resize(trucks.len(), 0.0);
        }
        for (i, truck) in trucks.iter().enumerate() {
            let Some(pose) = input.poses.get(i).copied().flatten() else { continue };
            if dt == 0.0 {
                continue;
            }
            let m = pose.matrix;
            let bed = [pose.pos[0] + m[1] * 2.5 - m[2] * 6.0, pose.pos[1] + m[4] * 2.5 - m[5] * 6.0, pose.pos[2] + m[7] * 2.5 - m[8] * 6.0];
            let since = self.wrecks.get(&i).copied();
            let wrecked = truck.get("wrecked").and_then(Value::as_bool).unwrap_or(false);
            let engine = num(truck, "engine").unwrap_or(1.0);
            if !(wrecked || engine < SMOKE_GREY) {
                continue;
            }
            self.engine_timers[i] += dt;
            let every = if wrecked { 0.12 } else if engine < SMOKE_BLACK { 0.15 } else { 0.3 };
            if self.engine_timers[i] < every {
                continue;
            }
            self.engine_timers[i] = 0.0;
            let black = wrecked || engine < SMOKE_BLACK;
            if !wrecked || since.is_some_and(|s| self.clock - s < WRECK_SMOKE_S) {
                self.puff(bed, PuffSpec {
                    colour: if black { 0x1c1a19 } else { 0x9a9a9a },
                    size: if black { 3.0 } else { 2.2 },
                    grow: if wrecked { 9.0 } else { 5.0 },
                    rise: if wrecked { 12.0 } else { 7.0 },
                    life: if wrecked { 4.0 } else { 2.2 },
                    opacity: if black { 0.75 } else { 0.5 },
                    flame: false,
                });
            }
            let flames = if wrecked { since.is_some_and(|s| self.clock - s < 8.0) } else { engine < FLAMES };
            if flames {
                self.puff(bed, PuffSpec { colour: 0xff7a1a, size: 1.6, grow: 1.5, rise: 5.0, life: 0.45, opacity: 0.9, flame: true });
            }
        }
        // Debris flies, settles and fades.
        let floor_at = input.floor_at;
        self.shards.retain_mut(|s| {
            // A shard lying still needs no ground under it any more (`stepShard` only counts its life down).
            let floor = if s.shard.still { 0.0 } else { floor_at(s.shard.pos[0], s.shard.pos[2], s.shard.pos[1]) };
            step_shard(&mut s.shard, dt, floor);
            s.shard.life > 0.0
        });
        for s in &mut self.shards {
            for a in 0..3 {
                s.angle[a] += s.shard.spin[a] * dt;
            }
            let fade = s.shard.life.min(1.0) as f32;
            let m = scene_matrix(s.shard.pos, s.angle, Vec3::new(s.shard.size[0] as f32 * fade, s.shard.size[1] as f32 * fade, 1.0));
            out.lit.push((Mesh::Plane, LitInstance { model: m.to_cols_array(), colour: s.colour }));
        }
        // Flying parts tumble and lie.
        let part_colour = srgb([0x3a, 0x3a, 0x3e], 1.0);
        self.parts.retain_mut(|p| {
            let floor = if p.shard.still { 0.0 } else { floor_at(p.shard.pos[0], p.shard.pos[2], p.shard.pos[1]) + 0.2 };
            step_shard(&mut p.shard, dt, floor);
            p.shard.life > 0.0
        });
        for p in &mut self.parts {
            for a in 0..3 {
                p.angle[a] += p.shard.spin[a] * dt;
            }
            out.lit.push((p.mesh, LitInstance { model: scene_matrix(p.shard.pos, p.angle, Vec3::ONE).to_cols_array(), colour: part_colour }));
        }
        // Flashes and puffs.
        let flash_colour = srgb([0xff, 0xf1, 0xc0], 1.0);
        self.flashes.retain_mut(|f| {
            f.age += dt;
            f.age <= 0.3
        });
        for f in &self.flashes {
            let s = (3.0 + f.age * 40.0) * if f.big { 2.0 } else { 1.0 };
            let opacity = (1.0 - f.age / 0.3).max(0.0) as f32;
            out.glows.push(SpriteInstance { place: [f.pos[0] as f32, f.pos[1] as f32, -f.pos[2] as f32, s as f32], colour: [flash_colour[0], flash_colour[1], flash_colour[2], opacity] });
        }
        self.puffs.retain_mut(|p| {
            p.age += dt;
            p.age < p.life
        });
        for p in &mut self.puffs {
            let t = p.age / p.life;
            p.pos[0] += p.drift[0] * dt;
            p.pos[1] += p.rise * dt * (1.0 - t * 0.5);
            p.pos[2] += p.drift[1] * dt;
            let s = p.size + p.grow * t;
            let opacity = p.opacity * if t < 0.15 { t / 0.15 } else { 1.0 - (t - 0.15) / 0.85 };
            let sprite = SpriteInstance { place: [p.pos[0] as f32, p.pos[1] as f32, -p.pos[2] as f32, s as f32], colour: [p.colour[0], p.colour[1], p.colour[2], opacity as f32] };
            if p.flame {
                out.glows.push(sprite);
            } else {
                out.sprites.push(sprite);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn input<'a>(state: &'a Value, poses: &'a [Option<DrawnPose>], near: &'a dyn Fn([f64; 3]) -> [f64; 3], floor: &'a dyn Fn(f64, f64, f64) -> f64) -> CombatInput<'a> {
        CombatInput { state: Some(state), poses, dt: 1.0 / 60.0, near, floor_at: floor }
    }

    #[test]
    fn a_hit_throws_debris_and_sparks_and_a_lost_wheel_is_hidden() {
        let mut scene = CombatScene::new();
        let id9 = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let poses = [Some(DrawnPose { pos: [0.0, 5.0, 0.0], matrix: id9, scale: 1.0 })];
        let near = |p: [f64; 3]| p;
        let floor = |_: f64, _: f64, _: f64| 0.0;
        let state = json!({ "mode": "combat", "trucks": [{ "wheels": [1, -1, 0.2, 1], "engine": 1, "wrecked": false }],
            "hits": [{ "id": 1, "truck": 0, "pos": [0, 5, 0], "normal": [1, 0, 0], "vel": [10, 0, 0], "force": 80 }], "log": [] });
        let d = scene.update(&input(&state, &poses, &near, &floor));
        assert!(!d.lit.is_empty(), "debris thrown");
        assert_eq!(d.sparks.len(), 1);
        assert_eq!(d.looks[0].hidden_tires, [false, true, false, false]);
        assert!(d.looks[0].wobble[2] > 0.0 && d.looks[0].wobble[0] == 0.0);
        // The same hit is not thrown again.
        let again = scene.update(&input(&state, &poses, &near, &floor));
        assert!(again.sparks.is_empty());
        // A mode without Combat's damage draws nothing.
        assert!(scene.update(&input(&json!({ "mode": "tag" }), &poses, &near, &floor)).lit.is_empty());
    }

    #[test]
    fn a_wreck_smokes_and_tears_its_axles_off() {
        let mut scene = CombatScene::new();
        let id9 = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let poses = [Some(DrawnPose { pos: [0.0, 5.0, 0.0], matrix: id9, scale: 1.0 })];
        let near = |p: [f64; 3]| p;
        let floor = |_: f64, _: f64, _: f64| 0.0;
        let state = json!({ "mode": "deathmatch", "trucks": [{ "wheels": [-1, -1, 1, 1], "engine": 0, "wrecked": true }], "log": [{ "id": 1, "kind": "wreck", "truck": 0 }] });
        let d = scene.update(&input(&state, &poses, &near, &floor));
        assert_eq!(d.looks[0].hidden_axles, [true, false]);
        assert!(d.lit.iter().any(|(m, _)| *m == Mesh::Axle));
        assert!(!d.sprites.is_empty() && !d.glows.is_empty());
    }
}
