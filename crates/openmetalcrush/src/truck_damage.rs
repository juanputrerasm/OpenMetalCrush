//! Crash damage in a race (race.js with `src/game/crash-damage.js` and truck-object.js `dent`, `dents`, `repair`).
//!
//! Departure: OpenMTM2 counts the codes where it draws, on the page's thread. Here the replay recorder runs on the
//! simulation's thread, which reads every reply, so the codes are kept there (`SimDamage`, in `crate::sim_thread`) and
//! a tick publishes, for each truck, its code and the dents made since its last repair (counted, so a frame that
//! skips a tick loses none). The app pushes the body's vertices (`BodyDents`): the same dents in the same order, each
//! dent knocking the lamps near its zone's point askew (truck-object.js `dent`: `lamps.knock`), a repair putting them
//! back (`unknock`).

use omc_rules::crash_damage::{adopt_dents, Contact, CrashDamage};
use omc_rules::truck_lights::{knock_lamp, Knock, Lamp};
use openphotex_sim::mtm2::{dent_vertices, zone_dent, DAMAGE_ZONES};

/// What a tick publishes of one truck's damage.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DamageView {
    pub code: u32,
    /// Repairs so far: a new one puts the body back before the dents below.
    pub repairs: u32,
    /// Each zone's dents since the last repair, and the level of the last.
    pub dents: [(u32, u32); DAMAGE_ZONES],
}

/// A change to the switch or the codes (`SimCommand::CrashDamage`).
#[derive(Debug, Clone, PartialEq)]
pub enum CrashCommand {
    /// The switch: at the race's start Options' Crash damage (never under MTM1's physics), then the Crash Damage key;
    /// switched off, every truck is repaired.
    Enable(bool),
    /// A saved race's codes (race.js `params.resume.damage`): each pushed in as `adopt` does.
    Adopt(Vec<u32>),
    /// A network race: another machine's truck's code (packet 0x20, race.js `crash.adopt(fx.truck, fx.code)`).
    AdoptOne { truck: usize, code: u32 },
    /// A network race's trucks driven by other machines: their damage is their owners', so their contacts here only
    /// make sparks (race.js `if (!entrants[i].remote) ... crash.contacts`).
    Remote(Vec<bool>),
    /// One truck repaired (race.js `crash.repairOne`): Combat's repair, a Deathmatch truck back whole, Wheels damage's
    /// pit crew.
    RepairOne(usize),
}

/// The simulation thread's side: the codes and the published views.
pub struct SimDamage {
    pub crash: CrashDamage,
    pub views: Vec<DamageView>,
    /// The trucks whose damage another machine sends.
    remote: Vec<bool>,
}

impl SimDamage {
    pub fn new(count: usize, enabled: bool) -> SimDamage {
        SimDamage { crash: CrashDamage::new(count, enabled), views: vec![DamageView::default(); count], remote: Vec::new() }
    }

    fn fit(&mut self, count: usize) {
        if self.views.len() < count {
            let on = self.crash.enabled();
            let remote = std::mem::take(&mut self.remote);
            *self = SimDamage { crash: CrashDamage::new(count, on), views: vec![DamageView::default(); count], remote };
        }
    }

    fn repaired(view: &mut DamageView) {
        view.repairs += 1;
        view.dents = [(0, 0); DAMAGE_ZONES];
        view.code = 0;
    }

    /// A reply's contacts for each truck.
    pub fn contacts(&mut self, damage: &[&[omc_sim::session::Damage]]) {
        self.fit(damage.len());
        for (i, entries) in damage.iter().enumerate() {
            if entries.is_empty() || self.remote.get(i).copied().unwrap_or(false) {
                continue;
            }
            let contacts: Vec<Contact> = entries.iter().map(|d| Contact { zone: d.zone, steps: d.steps, force: d.force }).collect();
            let view = &mut self.views[i];
            self.crash.contacts(i, &contacts, |zone, level| {
                let d = &mut view.dents[zone as usize - 1];
                d.0 += 1;
                d.1 = level;
            });
            view.code = self.crash.code(i);
        }
    }

    pub fn command(&mut self, c: CrashCommand) {
        match c {
            CrashCommand::Enable(on) => {
                if self.crash.enabled() != on {
                    self.toggle();
                }
            }
            CrashCommand::Adopt(codes) => {
                // A truck without damage keeps what it has.
                let codes: Vec<u32> = codes.iter().enumerate().map(|(i, &c)| if c == 0 { self.crash.code(i) } else { c }).collect();
                self.follow(&codes);
            }
            CrashCommand::AdoptOne { truck, code } => {
                self.fit(truck + 1);
                let mut codes = self.crash.codes().to_vec();
                if let Some(c) = codes.get_mut(truck) {
                    *c = code;
                    self.follow(&codes);
                }
            }
            CrashCommand::Remote(remote) => self.remote = remote,
            CrashCommand::RepairOne(i) => {
                self.fit(i + 1);
                let view = &mut self.views[i];
                self.crash.repair_one(i, || Self::repaired(view));
            }
        }
    }

    /// Wheels damage's news on the simulation's side (race.js `looseWheelsFrame`): the dents of its counted hits through
    /// the crash damage (not on another machine's truck), and the pit crew's repair taking a truck's dents out. `seen`
    /// is what was taken before: the last dent's id, and each truck's pit count.
    pub fn wheels(&mut self, state: &serde_json::Value, seen: &mut (u64, Vec<Option<u64>>)) {
        use serde_json::Value;
        for d in state.get("dents").and_then(Value::as_array).map_or(&[][..], |a| a.as_slice()) {
            let id = d.get("id").and_then(Value::as_u64).unwrap_or(0);
            if id <= seen.0 {
                continue;
            }
            seen.0 = id;
            let truck = d.get("truck").and_then(Value::as_u64).unwrap_or(0) as usize;
            let entry = omc_sim::session::Damage {
                zone: d.get("zone").and_then(Value::as_u64).unwrap_or(0) as u32,
                steps: d.get("steps").and_then(Value::as_u64).unwrap_or(1) as u32,
                force: d.get("force").and_then(Value::as_f64).unwrap_or(0.0),
            };
            let mut all: Vec<&[omc_sim::session::Damage]> = vec![&[]; truck + 1];
            let one = [entry];
            all[truck] = &one;
            self.contacts(&all);
        }
        for (i, t) in state.get("trucks").and_then(Value::as_array).map_or(&[][..], |a| a.as_slice()).iter().enumerate() {
            let pits = t.get("pits").and_then(Value::as_u64).unwrap_or(0);
            if seen.1.len() <= i {
                seen.1.resize(i + 1, None);
            }
            if seen.1[i].is_some_and(|p| pits > p) {
                self.command(CrashCommand::RepairOne(i));
            }
            seen.1[i] = Some(pits);
        }
    }

    /// A film's codes (replay.js `syncDamage`): each truck's body follows its code, repaired when it gets lighter.
    pub fn follow(&mut self, codes: &[u32]) {
        self.fit(codes.len());
        for (i, &code) in codes.iter().enumerate() {
            let now = self.crash.code(i);
            if code == now {
                continue;
            }
            let view = &mut self.views[i];
            let mut repair = false;
            let mut dents: Vec<(u32, u32)> = Vec::new();
            adopt_dents(now, code, &mut |z, l| dents.push((z, l)), &mut || repair = true);
            if repair {
                Self::repaired(view);
            }
            for (zone, level) in dents {
                let d = &mut view.dents[zone as usize - 1];
                d.0 += 1;
                d.1 = level;
            }
            self.crash.adopt(i, code, |_, _| {}, || {});
            view.code = code;
        }
    }

    fn toggle(&mut self) {
        let views = &mut self.views;
        self.crash.toggle(|i| {
            if let Some(v) = views.get_mut(i) {
                Self::repaired(v);
            }
        });
    }

    pub fn codes(&self) -> &[u32] {
        self.crash.codes()
    }
}

/// One truck's body as the app has dented it.
struct Body {
    model: usize,
    positions: Vec<f32>,
    normals: Vec<f32>,
    repairs: u32,
    applied: [u32; DAMAGE_ZONES],
    dented: bool,
    /// Each lamp's knock (game/truck-lights.js `knockLamp`), in the TRK's order.
    knocks: Vec<Knock>,
}

/// The app's side: each truck's body, pushed as the published dents say (truck-object.js `dent`, `repair`).
#[derive(Default)]
pub struct BodyDents {
    bodies: Vec<Option<Body>>,
    seed: u64,
}

impl BodyDents {
    fn random(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Brings each truck's body up to its published damage; `models[i]` is truck i's model, whose body mesh and hull
    /// points are in `trucks`. Calls `upload(i, model, Some((positions, normals)))` for a body that changed and
    /// `upload(i, model, None)` for one repaired.
    pub fn update(&mut self, views: &[DamageView], models: &[usize], trucks: &[omc_render::TruckModel], lamps: &[Vec<Lamp>], mut upload: impl FnMut(usize, usize, Option<(&[f32], &[f32])>)) {
        if self.seed == 0 {
            self.seed = 0x9e37_79b9_7f4a_7c15;
        }
        if self.bodies.len() < views.len() {
            self.bodies.resize_with(views.len(), || None);
        }
        for (i, view) in views.iter().enumerate() {
            let model = models.get(i).copied().unwrap_or(0);
            let Some(truck) = trucks.get(model) else { continue };
            if self.bodies[i].as_ref().is_none_or(|b| b.model != model) {
                self.bodies[i] = Some(Body {
                    model,
                    positions: truck.body.positions.clone(),
                    normals: truck.body.normals.clone(),
                    repairs: 0,
                    applied: [0; DAMAGE_ZONES],
                    dented: false,
                    knocks: Vec::new(),
                });
            }
            let mut body = self.bodies[i].take().expect("the body");
            if body.repairs != view.repairs {
                body.repairs = view.repairs;
                body.applied = [0; DAMAGE_ZONES];
                body.knocks.clear();
                if body.dented {
                    body.positions.clone_from(&truck.body.positions);
                    body.normals.clone_from(&truck.body.normals);
                    body.dented = false;
                    upload(i, model, None);
                }
            }
            let mut moved = false;
            for z in 0..DAMAGE_ZONES {
                let (count, level) = view.dents[z];
                while body.applied[z] < count {
                    body.applied[z] += 1;
                    moved |= self.dent(&mut body.positions, truck, z as u32 + 1, level);
                    self.knock(&mut body.knocks, lamps.get(model).map(|l| l.as_slice()).unwrap_or(&[]), truck, z as u32 + 1);
                }
            }
            if moved {
                body.dented = true;
                smooth(&body.positions, &mut body.normals);
                upload(i, model, Some((&body.positions, &body.normals)));
            }
            self.bodies[i] = Some(body);
        }
    }

    /// `dent`: the body's vertices near the zone's hull point pushed in along the zone's direction.
    /// Every dented body uploaded again (the race's, after a film showed its own on the same trucks).
    pub fn reupload(&self, mut upload: impl FnMut(usize, usize, Option<(&[f32], &[f32])>)) {
        for (i, b) in self.bodies.iter().enumerate() {
            if let Some(b) = b {
                upload(i, b.model, b.dented.then_some((b.positions.as_slice(), b.normals.as_slice())));
            }
        }
    }

    /// Truck `i`'s body's vertices where it is dented (none: as built), the scene's axes in its own frame.
    pub fn positions(&self, i: usize) -> Option<&[f32]> {
        self.bodies.get(i).and_then(|b| b.as_ref()).filter(|b| b.dented).map(|b| b.positions.as_slice())
    }

    /// Truck `i`'s lamps' knocks so far, in the TRK's order (empty: as the TRK has them).
    pub fn knocks(&self, i: usize) -> &[Knock] {
        self.bodies.get(i).and_then(|b| b.as_ref()).map(|b| b.knocks.as_slice()).unwrap_or(&[])
    }

    /// The same damage call knocks the lamps near the zone's point askew, whatever was dented (11b).
    fn knock(&mut self, knocks: &mut Vec<Knock>, lamps: &[Lamp], truck: &omc_render::TruckModel, zone: u32) {
        let Some(point) = truck.hull.get(zone as usize - 1).copied() else { return };
        let (_, direction) = zone_dent(zone as usize);
        knocks.resize(lamps.len(), Knock::default());
        let mut rng = || self.random();
        for (k, lamp) in knocks.iter_mut().zip(lamps) {
            knock_lamp(k, lamp, point, direction, &mut rng);
        }
    }

    fn dent(&mut self, positions: &mut [f32], truck: &omc_render::TruckModel, zone: u32, level: u32) -> bool {
        let Some(point) = truck.hull.get(zone as usize - 1) else { return false };
        let (radius, direction) = zone_dent(zone as usize);
        // Body axes to the model's scene frame: z is mirrored.
        let center = [point[0], point[1], -point[2]];
        let push = [direction[0], direction[1], -direction[2]];
        let mut rng = || self.random();
        dent_vertices(positions, &center, &push, radius, level, &mut rng) > 0
    }
}

/// The body's normals smoothed again as a whole after a dent (`smoothNormals`, as the worker did).
fn smooth(positions: &[f32], normals: &mut Vec<f32>) {
    let mut n: Vec<f64> = normals.iter().map(|&v| v as f64).collect();
    omc_assets::model::smooth_normals(&mut [(positions, &mut n)], omc_assets::model::SMOOTHING_CREASE_DEGREES);
    *normals = n.into_iter().map(|v| v as f32).collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thread_counts_dents_and_repairs() {
        let mut d = SimDamage::new(2, true);
        let hit = omc_sim::session::Damage { zone: 3, steps: 2, force: 40000.0 };
        d.contacts(&[&[hit], &[]]);
        assert_eq!(d.views[0].dents[2], (2, 3));
        assert!(d.views[0].code != 0);
        d.command(CrashCommand::Enable(false));
        assert_eq!((d.views[0].repairs, d.views[0].dents[2], d.views[0].code), (1, (0, 0), 0));
        d.contacts(&[&[hit], &[]]);
        assert_eq!(d.views[0].dents[2], (0, 0), "no dents while off");
        d.command(CrashCommand::Enable(true));
        d.command(CrashCommand::Adopt(vec![0, 3 << 2]));
        assert_eq!(d.views[1].dents[0].0, omc_rules::replay::DENT_STEPS);
        assert_eq!(d.codes()[1], 3 << 2);
    }
}
