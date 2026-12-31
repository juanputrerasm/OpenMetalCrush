//! What the trucks throw up and leave behind with "Rich particles" off, as OpenMTM2 throws it: the classic half of
//! `src/render/tire-effects.js` (`puff`, `mark`, `spark`, `splash`, `drop`, and `update`, `hit`, `touch`,
//! `_contactSmoke` with `rich` null). The game's puffs of dust (its own rule, 0x4deab0) and of a hit's smoke, at the Dust
//! slider's size (`CLASSIC_DUST`); flat tread ribbons on ground that keeps a tread, gone after 70 s; sparks from hull
//! contacts; drops where a wheel runs through water. Drawn by `omc_render::classic_effects`.

use crate::race_effects::{EffectsWorld, Flags, Random, TruckIn};
use omc_render::classic_effects::{ClassicFrame, ClassicPuff, PointInstance, TrackVertex, DROP_POOL, PUFF_FRAMES, PUFF_KINDS, PUFF_POOL, SPARK_POOL, TRACK_POOL};
use omc_rules::particles::{grip_demand, SimTire, SUBMERGED_FT};
use omc_rules::tire_effects::{
    track_contact,
    dust_puffs, dust_share, grey_dust_on, keeps_tread, many_sparks_for_hit, pack_dust, raises_dust, scrape_sparks, sliding_dust, spark_rules, sparks_for_hit_random, CONTACT_GAP_S, DUST_COUNT, DUST_TICK_S, PACK_FT, SMOKE_AFTER_S,
    SMOKE_EVERY_S, SPARK_BURST_GAP_S, TIRE_SPARK_SHARE, TRACK_BREAK_FT, TRACK_STEP_FT,
};
use openphotex_sim::mtm2::{terrain_height_at, Mtm2Terrain};

const GRAVITY: f64 = 32.2;
/// A classic track is this wide (game/tire-effects.js `TRACK_WIDTH_FT`).
const TRACK_WIDTH_FT: f64 = 2.2;
/// With "Rich particles" off a scrape throws sparks from this slide, ft/s (`CLASSIC_SPARK_MIN_SPEED`).
const CLASSIC_SPARK_MIN_SPEED: f64 = 6.0;

/// The game's puffs at a Dust level (`CLASSIC_DUST`): a wheel's dust's and a hit's smoke's size, growth and life against
/// the game's, and the most alive.
struct Level {
    dust: (f64, f64, f64),
    smoke: (f64, f64, f64),
    pool: usize,
}
fn classic_dust(level: u32) -> Level {
    match level {
        1 => Level { dust: (1.0, 1.0, 1.0), smoke: (1.0, 1.0, 1.0), pool: 96 },
        3 => Level { dust: (3.8, 22.0, 3.4), smoke: (4.0, 15.0, 2.4), pool: usize::MAX },
        _ => Level { dust: (2.8, 14.0, 2.2), smoke: (3.0, 10.0, 1.6), pool: usize::MAX },
    }
}

/// A puff's life (`puffLife`), half size at birth (`puffSize`), and the frame it shows (`puffFrame`).
fn puff_frame(age: f64, life: f64) -> Option<usize> {
    if age >= life || age < 0.0 {
        return None;
    }
    let p = (age / life).clamp(0.0, 1.0);
    Some(((PUFF_FRAMES as f64 * (1.0 - (1.0 - p) * (1.0 - p))).floor() as usize).min(PUFF_FRAMES - 1))
}

#[derive(Clone, Copy, Default)]
struct Puff {
    at: [f64; 3],
    age: f64,
    life: f64,
    size: f64,
    growth: f64,
    kind: usize,
}

#[derive(Clone, Copy, Default)]
struct Mote {
    at: [f64; 3],
    vel: [f64; 3],
    life: f64,
}

#[derive(Clone, Default)]
struct PerTruck {
    contact: f64,
    since_contact: f64,
    smoke_timer: f64,
    timer: f64,
    water_timer: f64,
    wet: [bool; 4],
    last: [Option<[f64; 2]>; 4],
    strip: [f64; 4],
    scrape: std::collections::HashMap<u32, f64>,
    last_burst: Option<f64>,
    last_hit_smoke: Option<f64>,
    stamp: Option<f64>,
    before: Option<[f64; 3]>,
    vel: [f64; 3],
    pos: [f64; 3],
    /// Its `wheels` last frame (tire-effects.js `lastTrucks[i].wheels`), 0 before its first.
    wheels: f64,
}

impl PerTruck {
    /// Its `wheels`, a stock truck's before its first frame (`lastTrucks[i]?.wheels ?? 1`).
    fn wheels_or_stock(&self) -> f64 {
        if self.wheels > 0.0 {
            self.wheels
        } else {
            1.0
        }
    }
}

/// The race's (or a replay's) classic effects.
pub struct ClassicEffects {
    pub world: EffectsWorld,
    pub layers: [[Option<u32>; PUFF_FRAMES]; PUFF_KINDS],
    puffs: Vec<Puff>,
    sparks: Vec<Mote>,
    drops: Vec<Mote>,
    per: Vec<PerTruck>,
    rng: Random,
    clock: f64,
    frame_dt: f64,
    weather: i32,
    head: usize,
    wrapped: bool,
    /// What goes to the GPU.
    pub out: ClassicFrame,
}

impl ClassicEffects {
    pub fn new(world: EffectsWorld, layers: [[Option<u32>; PUFF_FRAMES]; PUFF_KINDS], trucks: usize, weather: i32, seed: u64) -> ClassicEffects {
        ClassicEffects {
            world,
            layers,
            puffs: Vec::with_capacity(PUFF_POOL),
            sparks: Vec::new(),
            drops: Vec::new(),
            per: vec![PerTruck::default(); trucks],
            rng: Random::seeded(seed),
            clock: 0.0,
            frame_dt: 1.0 / 60.0,
            weather,
            head: 0,
            wrapped: false,
            out: ClassicFrame { light: 1.0, ..Default::default() },
        }
    }

    pub fn set_weather(&mut self, w: i32) {
        self.weather = w;
    }

    fn floor(&self, terrain: Option<&Mtm2Terrain>, x: f64, z: f64, y: f64) -> f64 {
        // Without "Rich particles" everything follows the ground, as it first did (no decks).
        let _ = y;
        terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0)
    }

    /// A puff of the game's at game (x, y, z) (`puff`): dust (grey off Cement) or a hit's smoke.
    fn puff(&mut self, at: [f64; 3], smoke: bool, grey: bool, flags: Flags) {
        if flags.dust == 0 {
            return;
        }
        let level = classic_dust(flags.dust);
        if self.puffs.len() >= level.pool.min(PUFF_POOL) || self.layers[0][0].is_none() {
            return;
        }
        let (scale, growth, life) = if smoke { level.smoke } else { level.dust };
        let r = &mut self.rng;
        let kind = if smoke { 2 } else if grey { 4 } else { 0 } + if r.next() < 0.5 { 0 } else { 1 };
        let life = (1.5 + 2.0 * r.next()) * life;
        let size = (1.5 + r.next()) * scale;
        self.puffs.push(Puff { at: [at[0], at[1] + 0.5, at[2]], age: 0.0, life, size, growth, kind });
    }

    /// A spark from game (x, y, z) (`spark` without "Rich particles"): thrown at `speed` every way and up, none under
    /// water.
    fn spark(&mut self, at: [f64; 3], speed: f64, up: f64) {
        if self.world.water_ft.is_some_and(|w| at[1] < w) || self.sparks.len() >= SPARK_POOL {
            return;
        }
        let r = &mut self.rng;
        let a = r.next() * std::f64::consts::TAU;
        let v = speed * (0.4 + r.next() * 0.8);
        let vel = [a.cos() * v, up * (0.3 + r.next()), a.sin() * v];
        self.sparks.push(Mote { at, vel, life: 0.35 + r.next() * 0.5 });
    }

    /// `count` drops from a wheel at (x, z), out and up, `forward` the way the truck runs at `speed` (`splash`).
    fn splash(&mut self, x: f64, z: f64, forward: [f64; 2], speed: f64, count: u32, big: f64) {
        let level = self.world.water_ft.unwrap_or(0.0);
        for _ in 0..count {
            if self.drops.len() >= DROP_POOL {
                return;
            }
            let r = &mut self.rng;
            let a = r.next() * std::f64::consts::TAU;
            let side = (1.5 + r.next() * (2.0 + speed * 0.12)) * big;
            let vel = [forward[0] * speed * 0.35 + a.cos() * side, (4.0 + r.next() * (4.0 + speed * 0.28)) * big, forward[1] * speed * 0.35 + a.sin() * side];
            self.drops.push(Mote { at: [x, level, z], vel, life: 0.6 + r.next() * 1.4 });
        }
    }

    /// A quad of track between two contact points under a tire (`mark`), `tread` as wide as the tire against a stock
    /// truck's.
    #[allow(clippy::too_many_arguments)]
    fn mark(&mut self, i: usize, k: usize, x: f64, z: f64, tread: f64, terrain: Option<&Mtm2Terrain>) {
        let state = &mut self.per[i];
        let last = state.last[k];
        state.last[k] = Some([x, z]);
        let Some(last) = last else { return };
        let (dx, dz) = (x - last[0], z - last[1]);
        let length = dx.hypot(dz);
        if !(TRACK_STEP_FT..=TRACK_BREAK_FT).contains(&length) {
            state.last[k] = if length > TRACK_BREAK_FT { Some([x, z]) } else { Some(last) };
            return;
        }
        let half = TRACK_WIDTH_FT * tread / 2.0;
        let (nx, nz) = (-dz / length * half, dx / length * half);
        let v0 = state.strip[k];
        let v1 = v0 + length / 4.0;
        state.strip[k] = v1;
        let corners = [[last[0] - nx, last[1] - nz], [last[0] + nx, last[1] + nz], [x + nx, z + nz], [x - nx, z - nz]];
        let uvs = [[0.0, v0], [1.0, v0], [1.0, v1], [0.0, v1]];
        let born = self.clock as f32;
        let verts: [TrackVertex; 4] = std::array::from_fn(|c| {
            let [cx, cz] = corners[c];
            let y = terrain.map(|t| terrain_height_at(t, cx, cz)).unwrap_or(0.0) + 0.07;
            TrackVertex { pos: [cx as f32, y as f32, -cz as f32], uv: [uvs[c][0] as f32, uvs[c][1] as f32], born }
        });
        let q = self.head;
        self.head = (self.head + 1) % TRACK_POOL;
        if self.head == 0 {
            self.wrapped = true;
        }
        self.out.new_tracks.push((q, verts));
    }

    /// One frame (`update` without "Rich particles"): `eye` where the picture is taken from (game feet), `light` how
    /// bright dust and smoke are (1 as drawn by day).
    pub fn frame(&mut self, dt: f64, trucks: &[Option<TruckIn>], flags: Flags, terrain: Option<&Mtm2Terrain>, eye: [f64; 3], light: f64) {
        self.out.light = light as f32;
        self.clock += dt;
        if dt > 0.0 {
            self.frame_dt = dt.min(0.1);
        }
        let no_dust = omc_rules::weather::plain_weather(self.weather) == 4 || omc_rules::weather::plain_weather(self.weather) == 5;
        let packs: Vec<f64> = trucks
            .iter()
            .map(|t| t.as_ref().map_or(1.0, |t| pack_dust(trucks.iter().flatten().filter(|o| !o.heli && (o.pos[0] - t.pos[0]).hypot(o.pos[2] - t.pos[2]) < PACK_FT).count())))
            .collect();
        for (i, t) in trucks.iter().enumerate() {
            let (Some(t), true) = (t, i < self.per.len()) else { continue };
            {
                let s = &mut self.per[i];
                s.since_contact += dt;
                if s.since_contact > CONTACT_GAP_S {
                    s.contact = 0.0;
                }
                s.pos = t.pos;
                s.wheels = t.wheels;
            }
            let on_ground = t.on_ground.map(|on| on && !t.heli);
            let kind = t.kind;
            if flags.tracks && keeps_tread(kind) {
                for k in 0..4 {
                    // Only a tire on the floor under its hub: not one on a loop's wall or roof (`trackContact`).
                    let h = t.hubs[k];
                    if on_ground[k] && track_contact(h[1], t.radius, terrain.map(|g| terrain_height_at(g, h[0], h[2])).unwrap_or(0.0)) {
                        self.mark(i, k, h[0], h[2], t.tread, terrain);
                    } else {
                        self.per[i].last[k] = None;
                    }
                }
            } else {
                self.per[i].last = [None; 4];
            }
            // Drops: a wheel in water throws them, every tick and more with speed; meeting the water at speed, a burst.
            let speed = t.forward.abs();
            let forward = [t.yaw.sin(), t.yaw.cos()];
            let level = self.world.water_ft;
            let wet_now: [bool; 4] = std::array::from_fn(|k| {
                let h = t.hubs[k];
                level.is_some_and(|l| self.floor(terrain, h[0], h[2], h[1]) < l && h[1] - l < 5.0 && h[1] + t.radius >= l - SUBMERGED_FT)
            });
            self.per[i].water_timer += dt;
            let water_tick = self.per[i].water_timer >= DUST_TICK_S;
            if water_tick {
                self.per[i].water_timer %= DUST_TICK_S;
            }
            for (k, hub) in t.hubs.iter().enumerate() {
                if flags.splash && wet_now[k] && speed > 4.0 {
                    if !self.per[i].wet[k] && speed > 12.0 {
                        self.splash(hub[0], hub[2], forward, speed, (8 + (speed * 0.5).round() as u32).min(40), 1.3);
                    } else if water_tick {
                        self.splash(hub[0], hub[2], forward, speed, (1 + (speed / 10.0).floor() as u32).min(8), 1.0);
                    }
                }
                self.per[i].wet[k] = wet_now[k];
            }
            // The truck's velocity over the ground, from where it was a frame ago.
            {
                let s = &mut self.per[i];
                if let (Some(b), true) = (s.before, dt > 0.0) {
                    let v: [f64; 3] = std::array::from_fn(|k| (t.pos[k] - b[k]) / dt);
                    s.vel = if (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() < 400.0 { v } else { [0.0; 3] };
                }
                if dt > 0.0 {
                    s.before = Some(t.pos);
                }
                s.timer += dt;
            }
            if self.per[i].timer >= DUST_TICK_S {
                self.per[i].timer %= DUST_TICK_S;
                if flags.dust > 0 && !no_dust {
                    let vel = self.per[i].vel;
                    let forward_ft_s = vel[0] * forward[0] + vel[2] * forward[1];
                    let sideways_ft_s = vel[0] * forward[1] - vel[2] * forward[0];
                    // A vehicle on smaller wheels than a stock truck's raises that much less (`wheelShare`).
                    let share = t.wheels * dust_share(kind) * DUST_COUNT * packs[i];
                    let raised = dust_puffs(t.forward, &on_ground, raises_dust(kind), share, &mut || self.rng.next());
                    for k in raised {
                        // Off Cement, only as much as the tire asks more of the road than it holds.
                        let tire: Option<&SimTire> = t.tires.as_ref().map(|x| &x[k]);
                        let kept = sliding_dust(kind, if grey_dust_on(kind) { grip_demand(tire, t.radius, forward_ft_s, sideways_ft_s) } else { 1.0 });
                        if kept < 1.0 && self.rng.next() >= kept {
                            continue;
                        }
                        let h = t.hubs[k];
                        let (jx, jz) = (self.rng.next() - 0.5, self.rng.next() - 0.5);
                        let floor = self.floor(terrain, h[0], h[2], h[1]);
                        self.puff([h[0] + jx, floor, h[2] + jz], false, grey_dust_on(kind), flags);
                    }
                }
            }
        }
        // Puffs age, change frame and grow; the farthest first.
        let mut shown: Vec<(f64, ClassicPuff)> = Vec::with_capacity(self.puffs.len());
        let layers = self.layers;
        self.puffs.retain_mut(|p| {
            p.age += dt;
            let Some(frame) = puff_frame(p.age, p.life) else { return false };
            let Some(layer) = layers[p.kind][frame].or(layers[p.kind][PUFF_FRAMES - 1]) else { return false };
            let side = (p.size + (p.age / p.life).min(1.0) * p.growth) * 2.0;
            let away = (p.at[0] - eye[0]).powi(2) + (p.at[1] - eye[1]).powi(2) + (p.at[2] - eye[2]).powi(2);
            shown.push((away, ClassicPuff { place: [p.at[0] as f32, p.at[1] as f32, -p.at[2] as f32, side as f32], layer: [layer, 0, 0, 0] }));
            true
        });
        shown.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.out.puffs.clear();
        self.out.puffs.extend(shown.into_iter().map(|(_, p)| p));
        // Drops fly and fall back into the water.
        let water = self.world.water_ft;
        let drops = std::mem::take(&mut self.drops);
        let kept: Vec<Mote> = drops
            .into_iter()
            .filter_map(|mut d| {
                d.life -= dt;
                d.vel[1] -= GRAVITY * dt;
                for k in 0..3 {
                    d.at[k] += d.vel[k] * dt;
                }
                let gone = d.life <= 0.0 || water.is_some_and(|w| d.at[1] < w) || d.at[1] < self.floor(terrain, d.at[0], d.at[2], d.at[1]);
                (!gone).then_some(d)
            })
            .collect();
        self.drops = kept;
        // Sparks fly, bounce off the ground and fade.
        let sparks = std::mem::take(&mut self.sparks);
        let kept: Vec<Mote> = sparks
            .into_iter()
            .filter_map(|mut s| {
                s.life -= dt;
                s.vel[1] -= GRAVITY * dt;
                for k in 0..3 {
                    s.at[k] += s.vel[k] * dt;
                }
                if water.is_some_and(|w| s.at[1] < w) {
                    s.life = 0.0;
                }
                let floor = self.floor(terrain, s.at[0], s.at[2], s.at[1]);
                if s.at[1] < floor {
                    s.at[1] = floor;
                    s.vel[1] = s.vel[1].abs() * 0.3;
                    s.vel[0] *= 0.6;
                    s.vel[2] *= 0.6;
                }
                (s.life > 0.0).then_some(s)
            })
            .collect();
        self.sparks = kept;
        // A drop's colour 0xd6ebff, linear, at 0.85; a spark's orange, fading in its last 0.3 s.
        const DROP: [f32; 4] = [0.672, 0.831, 1.0, 0.85];
        self.out.drops.clear();
        self.out.drops.extend(self.drops.iter().map(|d| PointInstance { place: [d.at[0] as f32, d.at[1] as f32, -d.at[2] as f32, 0.3], color: DROP }));
        self.out.sparks.clear();
        self.out.sparks.extend(self.sparks.iter().map(|s| {
            let fade = (s.life / 0.3).min(1.0) as f32;
            PointInstance { place: [s.at[0] as f32, s.at[1] as f32, -s.at[2] as f32, 0.22], color: [fade, 0.72 * fade, 0.3 * fade, 1.0] }
        }));
        self.out.tracks = if self.wrapped { TRACK_POOL } else { self.head };
        self.out.clock = self.clock;
    }

    /// A hit's burst of sparks, once for a contact that lasts (`burst`).
    fn burst(&mut self, i: usize, force: f64, share: f64, many: bool) -> u32 {
        if self.per[i].last_burst.is_some_and(|b| self.clock - b < SPARK_BURST_GAP_S) {
            return 0;
        }
        let thrown = if many { many_sparks_for_hit(force) } else { sparks_for_hit_random(force, share, &mut || self.rng.next()) };
        if thrown > 0 {
            self.per[i].last_burst = Some(self.clock);
        }
        thrown
    }

    /// Smoke from a hull contact (`_contactSmoke` without "Rich particles").
    fn contact_smoke(&mut self, i: usize, at: [f64; 3], force: f64, flags: Flags) {
        let (clock, dt) = (self.clock, self.frame_dt);
        let s = &mut self.per[i];
        s.since_contact = 0.0;
        if s.stamp != Some(clock) {
            s.stamp = Some(clock);
            s.contact += dt;
            s.smoke_timer += dt;
        }
        if flags.dust == 0 {
            return;
        }
        if force >= 900.0 && s.last_hit_smoke.is_none_or(|t| clock - t > 0.5) {
            s.last_hit_smoke = Some(clock);
            self.puff([at[0], at[1] - 0.5, at[2]], true, false, flags);
            self.puff([at[0], at[1] - 0.2, at[2]], true, false, flags);
        }
        let s = &mut self.per[i];
        if s.contact < SMOKE_AFTER_S {
            return;
        }
        if s.smoke_timer >= SMOKE_EVERY_S {
            s.smoke_timer %= SMOKE_EVERY_S;
            self.puff([at[0], at[1] - 0.5, at[2]], true, false, flags);
        }
    }

    /// A hull contact of truck `i` (`hit`): hull point `zone` at `at`, `steps` simulation steps, its force and speed.
    #[allow(clippy::too_many_arguments)]
    pub fn hit(&mut self, i: usize, zone: u32, at: [f64; 3], steps: u32, force: f64, speed_ft_s: f64, flags: Flags) {
        if i >= self.per.len() {
            return;
        }
        let (share, many) = spark_rules(flags.sparks);
        let share = share * self.per[i].wheels_or_stock();
        if share > 0.0 {
            let (t, sparks) = scrape_sparks(self.per[i].scrape.get(&zone).copied().unwrap_or(0.0), steps as f64 / 60.0, speed_ft_s, share, CLASSIC_SPARK_MIN_SPEED, many, &mut || self.rng.next());
            self.per[i].scrape.insert(zone, t);
            let n = sparks + self.burst(i, force, share, many);
            for _ in 0..n {
                self.spark(at, 14.0, 8.0);
            }
        }
        self.contact_smoke(i, at, force, flags);
    }

    /// Truck `i` met another truck at `at` (`touch`): `hull` bodywork met, not tires alone.
    #[allow(clippy::too_many_arguments)]
    pub fn touch(&mut self, i: usize, at: [f64; 3], steps: u32, force: f64, speed_ft_s: f64, flags: Flags, hull: bool) {
        if i >= self.per.len() {
            return;
        }
        let (rule, many) = spark_rules(flags.sparks);
        let rule = rule * self.per[i].wheels_or_stock();
        if rule > 0.0 {
            let share = if hull { 1.0 } else { TIRE_SPARK_SHARE } * rule;
            let (t, sparks) = scrape_sparks(self.per[i].scrape.get(&0).copied().unwrap_or(0.0), steps as f64 / 60.0, speed_ft_s, share, CLASSIC_SPARK_MIN_SPEED, many, &mut || self.rng.next());
            self.per[i].scrape.insert(0, t);
            let n = sparks + self.burst(i, force, share, many);
            for _ in 0..n {
                self.spark(at, 14.0, 8.0);
            }
        }
        self.contact_smoke(i, at, force, flags);
    }
}

/// The game's art the classic effects draw with (`omc_render::classic_effects::ClassicArt`), from what the track's
/// load read.
pub fn art_of(world: &EffectsWorld, grey: bool) -> omc_render::classic_effects::ClassicArt<'_> {
    omc_render::classic_effects::ClassicArt {
        side: 64,
        puff2: world.puff2.iter().map(|f| f.as_deref()).collect(),
        puff3: world.puff3.iter().map(|f| f.as_deref()).collect(),
        tread: world.tread.as_ref().map(|(t, s)| (t.as_slice(), *s)),
        grey,
    }
}

impl ClassicEffects {
    /// One frame of a race (race.js `tireFx.update`, then each new reply's `hit` and `touch`).
    pub fn race_frame(&mut self, f: &crate::race_effects::RaceFrame, dt: f64, flags: Flags, terrain: Option<&Mtm2Terrain>, light: f64, hits_seen: &mut u64) {
        let trucks = crate::race_effects::trucks_in(f);
        self.frame(dt, &trucks, flags, terrain, f.camera.position, light);
        let mut newest = *hits_seen;
        for h in f.sim.hits.iter().filter(|h| h.seq > *hits_seen) {
            newest = newest.max(h.seq);
            let (Some(pose), Some(model)) = (f.shown.get(h.truck), f.slot_models.get(h.truck).and_then(|&m| f.models.get(m))) else { continue };
            let speed = f.sim.trucks.get(h.truck).map(|t| t.speed).unwrap_or(0.0);
            if let Some(t) = &h.touch {
                let at = omc_render::frame::nearest_copy(t.pos, pose.pos, f.world_ft);
                self.touch(h.truck, at, t.steps, t.force, speed, flags, t.hull);
            }
            for d in &h.damage {
                if let Some(at) = crate::race_effects::hull_point(pose, model, d.zone) {
                    self.hit(h.truck, d.zone, at, d.steps, d.force, speed, flags);
                }
            }
        }
        *hits_seen = newest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layers() -> [[Option<u32>; PUFF_FRAMES]; PUFF_KINDS] {
        let mut l = [[None; PUFF_FRAMES]; PUFF_KINDS];
        for (k, kind) in l.iter_mut().enumerate() {
            for (f, frame) in kind.iter_mut().enumerate() {
                *frame = Some((k * PUFF_FRAMES + f) as u32);
            }
        }
        l
    }

    #[test]
    fn a_puff_runs_through_twelve_frames_quick_at_first() {
        assert_eq!(puff_frame(0.0, 2.0), Some(0));
        assert_eq!(puff_frame(1.0, 2.0), Some(9));
        assert_eq!(puff_frame(1.999, 2.0), Some(11));
        assert_eq!(puff_frame(2.0, 2.0), None);
    }

    #[test]
    fn a_truck_on_dirt_raises_the_games_puffs_and_lays_a_tread() {
        let mut fx = ClassicEffects::new(EffectsWorld::default(), layers(), 1, 0, 3);
        let flags = Flags { dust: 1, splash: true, sparks: 2, tracks: true, grey: false };
        for k in 0..120 {
            let z = k as f64 * 50.0 / 60.0;
            let t = TruckIn { pos: [0.0, 3.0, z], hubs: [[3.0, 2.75, z + 5.0], [-3.0, 2.75, z + 5.0], [3.0, 2.75, z - 5.0], [-3.0, 2.75, z - 5.0]], on_ground: [true; 4], tires: None, kind: 2, forward: 50.0, heli: false, radius: 2.75, yaw: 0.0, wheels: 1.0, tread: 1.0 };
            fx.frame(1.0 / 60.0, &[Some(t)], flags, None, [0.0, 10.0, -40.0], 1.0);
        }
        assert!(!fx.out.puffs.is_empty() && fx.out.puffs.len() <= 96);
        assert!(fx.out.tracks > 20);
        // A scrape at speed sparks; the sparks fall and bounce.
        for _ in 0..240 {
            fx.hit(0, 3, [0.0, 4.0, 0.0], 1, 100.0, 30.0, flags);
        }
        assert!(!fx.sparks.is_empty());
    }
}
