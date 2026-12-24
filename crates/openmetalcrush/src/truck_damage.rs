//! Crash damage in a race (race.js with `src/game/crash-damage.js` and truck-object.js `dent`, `dents`, `repair`).
//!
//! Departure: OpenMTM2 counts the codes where it draws, on the page's thread. Here the replay recorder runs on the
//! simulation's thread, which reads every reply, so the codes are kept there (`SimDamage`, in `crate::sim_thread`) and
//! a tick publishes, for each truck, its code and the dents made since its last repair (counted, so a frame that
//! skips a tick loses none). The app pushes the body's vertices (`BodyDents`): the same dents in the same order, each
//! dent knocking the lamps near its zone's point askew (truck-object.js `dent`: `lamps.knock`), a repair putting them
//! back (`unknock`).
//!
//! A destructible truck's parts (truck-object.js `setParts`; omc-sim `truck_parts`) are pieces of the body's mesh here:
//! the body is uploaded with the vertices of a part that is off drawn to one point, and those of one that hangs turned
//! on its hinge, the lamps on it gone or turned with it (`Knock::gone`, `hung`). A dent bends them more than the frame
//! (`crush_vertices`).

use omc_rules::crash_damage::{adopt_dents, Contact, CrashDamage};
use omc_rules::truck_lights::{knock_lamp, Hung, Knock, Lamp};
use omc_rules::truck_parts::{crush_vertices, hinge_matrix, PartsState};
use openphotex_sim::mtm2::{dent_units, dent_vertices, zone_dent, DAMAGE_ZONES, MODEL_UNITS_PER_FT};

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
    /// Its parts off and hanging.
    parts: PartsState,
    /// Each flag's corner and pole, body axes, moved with its part (`BodyDents::flag`); none gone with it.
    flags: Vec<Option<([f64; 3], [f64; 3])>>,
}

impl Body {
    /// The lamps on the parts that are off or hang (truck-object.js `lamps.pose`), and how
    /// far each has gone with its bent panel (`lamps.fit`).
    fn pose_lamps(&mut self, truck: &omc_render::TruckModel, lamps: &[Lamp]) {
        let bent = self.dented && truck.destructible.iter().any(|p| !p.lights.is_empty());
        if self.parts != PartsState::default() || bent {
            self.knocks.resize(lamps.len(), Knock::default());
        }
        for k in &mut self.knocks {
            (k.gone, k.hung, k.shift) = (false, None, [0.0; 3]);
        }
        for (p, part) in truck.destructible.iter().enumerate() {
            let off = self.parts.off & (1 << p) != 0;
            let hung = part.hinge.filter(|_| !off && self.parts.hanging & (1 << p) != 0).map(|h| Hung { pivot: part.pivot, turn: hinge_matrix(&h) });
            for &l in &part.lights {
                let shift = if bent && !off { lamps.get(l).map_or([0.0; 3], |lamp| shift_at(&truck.body.positions, &self.positions, lamp.pos)) } else { [0.0; 3] };
                if let Some(k) = self.knocks.get_mut(l) {
                    (k.gone, k.hung, k.shift) = (off, hung, shift);
                }
            }
        }
    }

    /// Where the flags are with the parts and the dents (truck-flags.js `fit`, `setParts`).
    fn pose_flags(&mut self, truck: &omc_render::TruckModel) {
        let place = |f: &omc_render::TruckFlag| {
            let shift = if self.dented { shift_at(&truck.body.positions, &self.positions, f.spec.pos) } else { [0.0; 3] };
            flag_of(truck, &f.spec, self.parts, shift)
        };
        self.flags = truck.flags.iter().map(place).collect();
    }

    /// The vertices to draw it with: none as built, else its dents with its parts as they are.
    fn upload(&self, i: usize, truck: &omc_render::TruckModel, upload: &mut impl FnMut(usize, usize, Option<(&[f32], &[f32])>)) {
        if self.parts == PartsState::default() {
            return upload(i, self.model, self.dented.then_some((self.positions.as_slice(), self.normals.as_slice())));
        }
        let (mut positions, mut normals) = (self.positions.clone(), self.normals.clone());
        for (p, part) in truck.destructible.iter().enumerate() {
            let at = part.vertices.start as usize * 3..part.vertices.end as usize * 3;
            // The scene's z is the body's mirrored.
            let pivot = [part.pivot[0], part.pivot[1], -part.pivot[2]].map(|v| v as f32);
            if self.parts.off & (1 << p) != 0 {
                positions[at].as_chunks_mut::<3>().0.fill(pivot);
            } else if let Some(h) = part.hinge.filter(|_| self.parts.hanging & (1 << p) != 0) {
                let hung = Hung { pivot: part.pivot, turn: hinge_matrix(&h) };
                let turn = |list: &mut [f32], f: &dyn Fn([f64; 3]) -> [f64; 3]| {
                    for v in list.as_chunks_mut::<3>().0 {
                        let o = f([v[0] as f64, v[1] as f64, -v[2] as f64]);
                        *v = [o[0] as f32, o[1] as f32, -o[2] as f32];
                    }
                };
                turn(&mut positions[at.clone()], &|v| hung.place(v));
                if let Some(n) = normals.get_mut(at) {
                    turn(n, &|v| hung.aim(v));
                }
            }
        }
        upload(i, self.model, Some((&positions, &normals)));
    }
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
    /// points are in `trucks`, `parts[i]` its parts (none: it has none). Calls `upload(i, model, Some((positions, normals)))` for a body that changed and
    /// `upload(i, model, None)` for one repaired or first seen (a film's trucks are the race's, dented or not).
    #[allow(clippy::too_many_arguments)]
    pub fn update(&mut self, views: &[DamageView], parts: &[Option<PartsState>], models: &[usize], trucks: &[omc_render::TruckModel], lamps: &[Vec<Lamp>], mut upload: impl FnMut(usize, usize, Option<(&[f32], &[f32])>)) {
        if self.seed == 0 {
            self.seed = 0x9e37_79b9_7f4a_7c15;
        }
        if self.bodies.len() < views.len() {
            self.bodies.resize_with(views.len(), || None);
        }
        for (i, view) in views.iter().enumerate() {
            let model = models.get(i).copied().unwrap_or(0);
            let Some(truck) = trucks.get(model) else { continue };
            let list = lamps.get(model).map_or(&[][..], |l| l);
            let mut changed = false;
            if self.bodies[i].as_ref().is_none_or(|b| b.model != model) {
                self.bodies[i] = Some(Body {
                    model,
                    positions: truck.body.positions.clone(),
                    normals: truck.body.normals.clone(),
                    repairs: 0,
                    applied: [0; DAMAGE_ZONES],
                    dented: false,
                    knocks: Vec::new(),
                    parts: PartsState::default(),
                    flags: Vec::new(),
                });
                changed = true;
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
                    changed = true;
                }
            }
            // The parts before the dents: one that is off takes none (race.js).
            let now = parts.get(i).copied().flatten().unwrap_or_default();
            changed |= now != body.parts;
            body.parts = now;
            let mut moved = false;
            for z in 0..DAMAGE_ZONES {
                let (count, level) = view.dents[z];
                while body.applied[z] < count {
                    body.applied[z] += 1;
                    moved |= self.dent(&mut body.positions, truck, body.parts.off, z as u32 + 1, level);
                    self.knock(&mut body.knocks, lamps.get(model).map(|l| l.as_slice()).unwrap_or(&[]), truck, z as u32 + 1);
                }
            }
            if moved {
                body.dented = true;
                smooth(&body.positions, &mut body.normals, truck);
                changed = true;
            }
            if changed || moved {
                body.pose_lamps(truck, list);
                body.pose_flags(truck);
                body.upload(i, truck, &mut upload);
            }
            self.bodies[i] = Some(body);
        }
    }

    /// Every body uploaded again (the race's, after a film showed its own on the same trucks).
    pub fn reupload(&self, trucks: &[omc_render::TruckModel], mut upload: impl FnMut(usize, usize, Option<(&[f32], &[f32])>)) {
        for (i, b) in self.bodies.iter().enumerate() {
            if let Some((b, truck)) = b.as_ref().and_then(|b| Some((b, trucks.get(b.model)?))) {
                b.upload(i, truck, &mut upload);
            }
        }
    }

    /// Truck `i`'s parts off or hanging, by bit: they are not where `positions` has them.
    pub fn away(&self, i: usize) -> u32 {
        self.bodies.get(i).and_then(|b| b.as_ref()).map_or(0, |b| b.parts.off | b.parts.hanging)
    }

    /// Part `part` of truck `i` as it is dented (truck-object.js `partModel`), its places and normals; none as built.
    pub fn part_as_dented(&self, i: usize, part: &omc_render::TruckPart) -> Option<(&[f32], &[f32])> {
        let b = self.bodies.get(i)?.as_ref().filter(|b| b.dented)?;
        let at = part.vertices.start as usize * 3..part.vertices.end as usize * 3;
        Some((b.positions.get(at.clone())?, b.normals.get(at)?))
    }

    /// Truck `i`'s body's vertices where it is dented (none: as built), the scene's axes in its own frame, every part
    /// where it was built (`away`).
    pub fn positions(&self, i: usize) -> Option<&[f32]> {
        self.bodies.get(i).and_then(|b| b.as_ref()).filter(|b| b.dented).map(|b| b.positions.as_slice())
    }

    /// Flag `k` of truck `i`, drawn as `truck`: its corner and its pole in body axes, none when it is gone with its part.
    pub fn flag(&self, i: usize, truck: &omc_render::TruckModel, k: usize) -> Option<([f64; 3], [f64; 3])> {
        match self.bodies.get(i).and_then(|b| b.as_ref()).and_then(|b| b.flags.get(k)) {
            Some(place) => *place,
            None => flag_of(truck, &truck.flags.get(k)?.spec, PartsState::default(), [0.0; 3]),
        }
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

    /// `dent`: the body's vertices near the zone's hull point pushed in along the zone's direction, not those of the
    /// parts that are off (`off`, by bit).
    fn dent(&mut self, positions: &mut [f32], truck: &omc_render::TruckModel, off: u32, zone: u32, level: u32) -> bool {
        let Some(point) = truck.hull.get(zone as usize - 1) else { return false };
        let (radius, direction) = zone_dent(zone as usize);
        // Body axes to the model's scene frame: z is mirrored.
        let center = [point[0], point[1], -point[2]];
        let push = [direction[0], direction[1], -direction[2]];
        let mut rng = || self.random();
        // A destructible truck's parts bend more than its frame.
        let (deep, seed) = (dent_units(level, 0.5) / MODEL_UNITS_PER_FT, (rng() * 2_147_483_647.0) as u32);
        let mut moved = 0;
        for (p, at) in pieces(truck, positions.len()).into_iter().enumerate() {
            if p == 0 {
                moved += dent_vertices(&mut positions[at], &center, &push, radius, level, &mut rng);
            } else if off & (1 << (p - 1)) == 0 {
                moved += crush_vertices(&mut positions[at.clone()], &truck.body.positions[at], center, push, radius, deep, level, seed);
            }
        }
        moved > 0
    }
}

/// A flag with the part it is on, as `flag_place` puts it.
fn flag_of(truck: &omc_render::TruckModel, flag: &omc_rules::flag_cloth::FlagSpec, state: PartsState, shift: [f64; 3]) -> Option<([f64; 3], [f64; 3])> {
    omc_rules::flag_cloth::flag_place(flag, flag.part.and_then(|p| truck.destructible.get(p)).map(|p| (p.pivot, p.hinge)), state, shift)
}

/// A dent carries a lamp with it when the lamp sits within this of the body, feet (`LAMP_REACH_FT`).
const LAMP_REACH_FT: f64 = 2.0;

/// How far the dents have moved the body where a place on it was as `built` (`shiftAt`), body axes; nothing for a place
/// off the body.
fn shift_at(built: &[f32], now: &[f32], at: [f64; 3]) -> [f64; 3] {
    let away = |v: &[f32; 3]| (f64::from(v[0]) - at[0]).powi(2) + (f64::from(v[1]) - at[1]).powi(2) + (f64::from(-v[2]) - at[2]).powi(2);
    let nearest = built.as_chunks::<3>().0.iter().zip(now.as_chunks::<3>().0).map(|(b, n)| (away(b), b, n)).min_by(|a, b| a.0.total_cmp(&b.0));
    match nearest {
        Some((d, b, n)) if d <= LAMP_REACH_FT * LAMP_REACH_FT => [f64::from(n[0] - b[0]), f64::from(n[1] - b[1]), f64::from(b[2] - n[2])],
        _ => [0.0; 3],
    }
}

/// Where the body's own coordinates are in its mesh's `len`, then each part's.
fn pieces(truck: &omc_render::TruckModel, len: usize) -> Vec<std::ops::Range<usize>> {
    let own = truck.destructible.first().map_or(len, |p| p.vertices.start as usize * 3);
    std::iter::once(0..own).chain(truck.destructible.iter().map(|p| p.vertices.start as usize * 3..p.vertices.end as usize * 3)).collect()
}

/// The body's normals smoothed again after a dent (`smoothNormals`, as the worker did): the frame as a whole and each
/// part by itself, whose edge is an edge, on or off.
fn smooth(positions: &[f32], normals: &mut [f32], truck: &omc_render::TruckModel) {
    if normals.len() != positions.len() {
        return;
    }
    for at in pieces(truck, positions.len()).into_iter().filter(|at| !at.is_empty()) {
        let mut n: Vec<f64> = normals[at.clone()].iter().map(|&v| v as f64).collect();
        omc_assets::model::smooth_normals(&mut [(&positions[at.clone()], &mut n)], omc_assets::model::SMOOTHING_CREASE_DEGREES);
        for (to, v) in normals[at].iter_mut().zip(n) {
            *to = v as f32;
        }
    }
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

    /// A frame of one triangle and a hood of 0.5 ft squares' corners with a lamp on it, hinged at its back.
    fn destructible() -> (omc_render::TruckModel, Vec<Lamp>) {
        let mut positions = vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        for i in 0..9 * 7 {
            positions.extend([(i % 9) as f32 * 0.5 - 2.0, 2.0, -((i / 9) as f32 * 0.5 + 3.0)]);
        }
        let n = positions.len() as u32 / 3;
        let normals = (0..n).flat_map(|_| [0.0, 1.0, 0.0]).collect();
        let body = omc_render::SceneMesh { positions, normals, ..Default::default() };
        let part = omc_render::TruckPart {
            vertices: 3..n,
            indices: 0..0,
            pivot: [0.0, 2.0, 3.0],
            hinge: Some(omc_rules::truck_parts::Hinge { axis: [1.0, 0.0, 0.0], angle: -std::f64::consts::FRAC_PI_2 }),
            lights: vec![1],
        };
        let mut hull = vec![[90.0; 3]; 12];
        hull[2] = [0.0, 2.0, 6.0];
        let lamp = |pos| Lamp { pos, ..Default::default() };
        (omc_render::TruckModel { body, hull, destructible: vec![part], ..Default::default() }, vec![lamp([0.0, 0.0, -9.0]), lamp([0.0, 2.0, 6.0])])
    }

    #[test]
    fn a_part_hangs_goes_and_comes_back_with_its_lamp() {
        let (truck, lamps) = destructible();
        let (trucks, lamps) = ([truck], [lamps]);
        let mut b = BodyDents::default();
        let mut run = |parts: Option<PartsState>, view: DamageView| {
            let mut sent = Vec::new();
            b.update(&[view], &[parts], &[0], &trucks, &lamps, |_, _, body| sent.push(body.map(|(p, _)| p.to_vec())));
            (sent, b.knocks(0).to_vec(), b.away(0))
        };
        let whole = DamageView::default();
        let state = |off, hanging| Some(PartsState { off, hanging });
        assert_eq!(run(state(0, 0), whole).0, [None], "first seen: as built");
        assert!(run(state(0, 0), whole).0.is_empty(), "nothing new");
        // Hanging: a point 3 ft ahead of the hinge is 3 ft over it, the frame where it was.
        let (sent, knocks, away) = run(state(0, 1), whole);
        let p = sent[0].as_ref().unwrap();
        assert_eq!(p[..9], trucks[0].body.positions[..9]);
        let tip = &p[(3 + 6 * 9) * 3..][..3];
        assert!((tip[1] - 5.0).abs() < 1e-5 && (tip[2] + 3.0).abs() < 1e-5, "{tip:?}");
        let at = knocks[1].place(&lamps[0][1]);
        assert!((at[1] - 5.0).abs() < 1e-9 && (at[2] - 3.0).abs() < 1e-9 && knocks[0].hung.is_none());
        assert_eq!(away, 1);
        // Off: every vertex of it at one point, its lamp gone and the other left.
        let (sent, knocks, _) = run(state(1, 0), whole);
        assert!(sent[0].as_ref().unwrap()[9..].as_chunks::<3>().0.iter().all(|v| *v == [0.0, 2.0, -3.0]));
        assert!(knocks[1].gone && !knocks[0].gone);
        assert_eq!(omc_rules::truck_lights::lamps_left(&lamps[0], &knocks).len(), 1);
        assert_eq!(run(state(0, 0), whole).0, [None], "repaired: as built");
        assert!(!b.knocks(0)[1].gone);
    }

    #[test]
    fn a_dent_bends_the_part_that_is_on_and_carries_its_lamp() {
        let (truck, lamps) = destructible();
        let (trucks, lamps) = ([truck], [lamps]);
        let mut view = DamageView::default();
        view.dents[2] = (6, 3);
        let mut b = BodyDents::default();
        b.update(&[view], &[Some(PartsState::default())], &[0], &trucks, &lamps, |_, _, _| {});
        let part = trucks[0].destructible[0].clone();
        let (now, _) = b.part_as_dented(0, &part).expect("dented");
        let far = now.as_chunks::<3>().0.iter().zip(trucks[0].body.positions[9..].as_chunks::<3>().0).map(|(a, b)| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()).fold(0.0, f32::max);
        assert!(far > 1.5 && far < 2.51, "{far}");
        assert!(b.knocks(0)[1].shift[1] < -0.5, "{:?}", b.knocks(0)[1].shift);
        // One already off is left as it was.
        let mut b = BodyDents::default();
        b.update(&[view], &[Some(PartsState { off: 1, hanging: 0 })], &[0], &trucks, &lamps, |_, _, _| {});
        assert!(b.part_as_dented(0, &part).is_none());
    }
}
