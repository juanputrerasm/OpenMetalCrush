//! Imported mutators in the race session (OpenMTM2 `src/worker/imported-mutators.js`): their scripts (`omc-script`)
//! started for a race, the hooks that put them in a truck's step (OpenPhotex `WheelHook`, `DrivelineHook`), what they do
//! when two trucks meet (`TruckContactPoint`) and what they show and sound. They run in the order given, each on what the one before it left; a truck has one driveline, the first's. One that fails is off
//! for the rest of the race, and the race goes on.

use omc_rules::extensions::format::Affects;
use omc_rules::extensions::mutators::RaceMutator;
use omc_rules::extensions::start_places::{course_trail, slot_at, trail_spot, Place, TrailSpot};
use omc_rules::race_setup::GridSlot;
use omc_rules::strings::Notice;
use omc_script::{slot, Script, Stage};
use openphotex_sim::mtm2::{DrivelineHook, Mtm2Rules, Mtm2TruckParams, Mtm2TruckState, TruckContactPoint, TruckDriveline, WheelDrive, WheelForce, WheelHook};
use openphotex_sim::evo::{EvoTruckParams, EvoVehicleSpec};
use std::cell::{Cell, RefCell};
use std::sync::Arc;

/// The most forward gears a truck may be given, and the weights it may have, lb.
const GEARS_MOST: f64 = 10.0;
const WEIGHT_LB: [f64; 2] = [1000.0, 60000.0];
pub const G_FT_S2: f64 = 32.174;
/// How far a sound's volume and rate may go.
const VOLUME_MOST: f64 = 2.0;
const RATE: [f64; 2] = [0.05, 8.0];

fn flag(on: bool) -> f64 {
    f64::from(u8::from(on))
}

/// `v` in the range, `low` where it is not a number.
fn between(v: f64, low: f64, high: f64) -> f64 {
    v.max(low).min(high)
}

/// What the race's audio is asked for to play one of an extension's sounds.
pub fn sound_name(id: &str, sound: &str) -> String {
    format!("EXT:{id}:{sound}")
}

/// A sound a script plays: its name (`sound_name`), volume and rate.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptSound {
    pub name: Arc<str>,
    pub volume: f64,
    pub rate: f64,
}

/// A puff a script makes, in the truck's axes: feet, seconds, and colour as light.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Puff {
    pub pos: [f64; 3],
    pub velocity: [f64; 3],
    pub color: [f64; 3],
    pub size: f64,
    pub grow: f64,
    pub life: f64,
    pub opacity: f64,
    pub rise: f64,
    pub drag: f64,
}

/// What the scripts show and sound of a truck since the last reply: the volume of the game's own engine, the sounds to
/// keep up, those to play once, and the puffs.
#[derive(Debug, Clone, PartialEq)]
pub struct TruckEffects {
    pub engine: f64,
    pub loops: Vec<ScriptSound>,
    pub shots: Vec<ScriptSound>,
    pub puffs: Vec<Puff>,
}

/// One of two trucks that may meet: what a script is told of it, its speed and its weight against the other.
#[derive(Debug, Clone, Copy)]
pub struct ContactTruck {
    pub truck: HookTruck,
    pub speed: f64,
    pub weight_lb: f64,
}

/// A shape a script draws on the screen (`Stage::Hud`), measured from the side and level of the screen `from`, each 0 to 2,
/// on a screen 480 high.
#[derive(Debug, Clone, PartialEq)]
pub struct HudMark {
    pub from: [u8; 2],
    pub color: [f64; 3],
    pub opacity: f64,
    pub shape: HudShape,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HudShape {
    Rect { at: [f64; 2], size: [f64; 2] },
    Line { from: [f64; 2], to: [f64; 2], width: f64 },
    /// A disc, or a ring where `width` is above 0.
    Circle { at: [f64; 2], radius: f64, width: f64 },
    /// Its middle at `at`, `align` 0 from there on, 1 about it, 2 up to it.
    Text { at: [f64; 2], size: f64, align: u8, text: String },
}

/// What a script is told of a 4x4 Evolution vehicle under its own physics (`truck.evo`; imported-mutators.js `evoFigures`):
/// `file` its .TRK's figures, `p` those it drives on, the Garage's settings in them, and `own_springs` whether the Garage
/// leaves the springs alone.
pub fn evo_figures(file: &EvoVehicleSpec, p: &EvoTruckParams, own_springs: bool) -> serde_json::Value {
    let s = &p.evo.spec;
    let forward = s.gear_ratios.iter().skip(3).take((s.max_gear - 3.0).max(1.0) as usize);
    serde_json::json!({
        "game": s.game,
        "power": s.rated_hp,
        "torque": s.torque_table.iter().map(|t| t * p.evo.torque_modifier).collect::<Vec<_>>(),
        "redline": s.redline,
        "upshiftRpm": s.upshift_rpm,
        "downshiftRpm": s.dnshift_rpm,
        "gears": forward.collect::<Vec<_>>(),
        "reverse": s.gear_ratios.get(1).copied().unwrap_or(0.0),
        "finalDrive": s.final_drive * s.axle_ratio,
        "lowRange": s.xfr_low_ratio,
        "driveType": s.drive_type,
        "torqueShare": s.torque_pct,
        "diffType": s.slip_diff_type,
        "diffBias": s.axle_bias,
        "brakeForce": s.max_brake_pct,
        "brakeFront": 1.0 - p.evo.brake_balance,
        "axleWeight": p.base.axle_weight_lb,
        "frontWeight": front_weight(&p.base),
        "springs": own_springs.then_some(file.spring_rate),
    })
}

/// The front axle's share of a truck's weight.
fn front_weight(p: &Mtm2TruckParams) -> f64 {
    let (front, rear) = (p.hubs[0][2], p.hubs[2][2]);
    if front == rear { 0.5 } else { (p.cg_offset[2] - rear) / (front - rear) }
}

struct Running {
    name: String,
    attitude_enabled: bool,
    action_key: String,
    /// Its LANG.JSON's words.
    words: Vec<(String, String)>,
    /// Its sounds by their places in the block.
    sounds: Vec<Arc<str>>,
    affects: Affects,
    /// Off once it failed.
    on: Cell<bool>,
    script: RefCell<Script>,
}

/// The race's imported mutators.
pub struct ImportedMutators {
    /// The MTM physics numbers they change, a later one's over an earlier one's.
    rules: Vec<(&'static str, f64)>,
    running: Vec<Running>,
    messages: RefCell<Vec<Notice>>,
}

impl ImportedMutators {
    /// Start `list` (`startMutators`). One that cannot start is left out, and said. None for an empty list.
    pub fn start(list: &[RaceMutator], seed: u32) -> Option<ImportedMutators> {
        if list.is_empty() {
            return None;
        }
        let mut all = ImportedMutators { rules: Vec::new(), running: Vec::new(), messages: RefCell::default() };
        for m in list {
            let started = m.source.as_deref().map(|source| {
                let mut script = Script::new(source, seed)?;
                script.set_settings(&m.script_settings())?;
                Ok::<_, String>(script)
            });
            match started.transpose() {
                Ok(script) => {
                    all.running.extend(script.map(|s| Running { name: m.name.clone(), attitude_enabled: m.api >= 2 && s.has(Stage::Attitude), action_key: m.settings.get("actionKey").and_then(serde_json::Value::as_str).unwrap_or("").into(), words: m.words.clone(), sounds: m.sounds.iter().map(|s| sound_name(&m.id, s).into()).collect(), affects: m.affects, on: Cell::new(true), script: RefCell::new(s) }));
                    all.rules.extend(&m.rules);
                }
                Err(reason) => all.messages.get_mut().push(Notice::with("<<1>> could not start: <<2>>", &[m.name.clone(), reason])),
            }
        }
        Some(all)
    }

    /// The race's rules with the numbers they change.
    pub fn over(&self, mut rules: Mtm2Rules) -> Mtm2Rules {
        for &(key, v) in &self.rules {
            match key {
                "airPitchControl" => rules.air_pitch_control = Some(v),
                "airRotationDamping" => rules.air_rotation_damping = Some(v),
                "groundYawDamping" => rules.ground_yaw_damping = Some(v),
                _ => {}
            }
        }
        rules
    }

    /// Something else to tell the player with theirs: what kept one from making room on the grid.
    pub fn tell(&self, notice: Notice) {
        self.messages.borrow_mut().push(notice);
    }

    /// What to tell the player since the last call.
    pub fn take_messages(&self) -> Vec<Notice> {
        self.messages.take()
    }

    /// The hook for one truck's step, or None when no script is for it. A truck another machine drives has none: the
    /// caller does not ask.
    pub fn hook(&self, truck: HookTruck) -> Option<MutatorHook<'_>> {
        let has = |m: &Running| [Stage::BeforeDrive, Stage::AfterDrive].iter().any(|&s| m.script.borrow().has(s));
        self.running.iter().any(|m| truck.is_for(m) && has(m)).then_some(MutatorHook { mutators: self, truck })
    }

    /// What the scripts change of a truck before the race (`setupTruck`): its weight, with the springs and dampers in
    /// proportion, factors on both, and how many forward gears it has. `evo` is `evo_figures`', for a 4x4 Evolution
    /// vehicle under its own physics: it keeps its gears, and its weight stays as high over the wheels as its springs hold it.
    pub fn setup_truck(&self, truck: &HookTruck, p: &mut Mtm2TruckParams, gears: &mut i32, evo: Option<&serde_json::Value>) {
        for m in self.running.iter().filter(|m| truck.is_for(m)) {
            let mut script = m.script.borrow_mut();
            let known = serde_json::json!({ "springs": p.spring, "dampers": p.damper, "evo": evo });
            if let Err(reason) = script.set_vehicle(truck.index, &known.to_string()) {
                self.drop(m, reason);
                continue;
            }
            if !script.has(Stage::SetupTruck) {
                continue;
            }
            let b = script.block();
            truck.known(b);
            b[slot::WEIGHT_LB] = p.weight_lb;
            b[slot::SPRING_SCALE] = 1.0;
            b[slot::DAMPER_SCALE] = 1.0;
            b[slot::SPRING_SCALE_REAR] = 1.0;
            b[slot::DAMPER_SCALE_REAR] = 1.0;
            b[slot::GEARS] = f64::from(*gears);
            if let Err(reason) = script.call(Stage::SetupTruck) {
                self.drop(m, reason);
                continue;
            }
            let b = script.block();
            let share = between(b[slot::WEIGHT_LB], WEIGHT_LB[0], WEIGHT_LB[1]) / p.weight_lb;
            let springs = [slot::SPRING_SCALE, slot::SPRING_SCALE_REAR].map(|k| share * between(b[k], 0.1, 10.0));
            let dampers = [slot::DAMPER_SCALE, slot::DAMPER_SCALE_REAR].map(|k| share * between(b[k], 0.1, 10.0));
            for v in [&mut p.body_weight_lb, &mut p.axle_weight_lb, &mut p.weight_lb, &mut p.mass_slug] {
                *v *= share;
            }
            p.inertia = p.inertia.map(|v| v * share);
            let before = p.spring;
            p.spring = std::array::from_fn(|i| p.spring[i] * springs[i]);
            p.damper = std::array::from_fn(|i| p.damper[i] * dampers[i]);
            if evo.is_some() {
                // 4x4 Evolution puts the centre of gravity over the wheels by how far the front springs give (OpenPhotex
                // `create_evo_params`).
                let give = |k: f64| (p.weight_lb * front_weight(p) * 0.5 / k).min(p.bump_travel_ft.map_or(f64::INFINITY, |t| t[0]));
                if springs[0] != share {
                    p.cg_offset[1] += give(p.spring[0]) - give(before[0] * share);
                }
                continue;
            }
            *gears = between((b[slot::GEARS] + 0.5).floor(), 1.0, GEARS_MOST) as i32;
        }
    }

    /// A truck's driveline for this step, or None for the game's own. `gears`: its forward gears.
    pub fn driveline(&self, truck: HookTruck, gears: i32) -> Option<MutatorDriveline<'_>> {
        let of = self.running.iter().find(|m| truck.is_for(m) && m.script.borrow().has(Stage::Driveline))?;
        Some(MutatorDriveline { mutators: self, of, truck, gears })
    }

    /// Attitude assists can never run alongside a replacement driveline, even one that failed.
    pub fn has_replacement_driveline(&self) -> bool {
        self.running.iter().any(|m| m.script.borrow().has(Stage::Driveline))
    }

    /// Optional, bounded body-axis acceleration. No change to stock steering, tires, drivetrain, or pose.
    pub fn attitude(&self, truck: HookTruck, s: &mut Mtm2TruckState, p: &Mtm2TruckParams,
                    input: &crate::session::AttitudeInput, dt: f64) {
        if !truck.player || truck.remote || self.has_replacement_driveline() { return; }
        for m in self.running.iter().filter(|m| truck.is_for(m)) {
            if !m.attitude_enabled { continue; }
            let mut script = m.script.borrow_mut();
            let b = script.block();
            seen(b, &truck, s, p, 0.0, false, dt);
            let at = slot::ATTITUDE;
            let axis = |v: f64| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
            b[at..at + 12].copy_from_slice(&[
                s.matrix[5].clamp(-1.0, 1.0).asin(), s.euler[1], s.matrix[4],
                s.rates[0], s.rates[1], s.rates[2],
                flag(s.depths[..12].iter().any(|d| *d >= -0.25)),
                flag(!m.action_key.is_empty() && input.held_keys.contains(&m.action_key)),
                axis(input.stick[0]), axis(input.stick[1]), axis(input.keyboard[0]), axis(input.keyboard[1]),
            ]);
            let geometry = slot::ATTITUDE_GEOMETRY;
            b[geometry..geometry+3].copy_from_slice(&p.cg_offset);
            for i in 0..4 {b[geometry+3+i] = s.tires[i].hub[1];}
            b[slot::ATTITUDE_ROLL_ACCEL..=slot::ATTITUDE_YAW_ACCEL].fill(0.0);
            match script.call(Stage::Attitude) {
                Ok(()) => {
                    let b = script.block();
                    // Body axes moment: pitch, yaw, roll. The integrator consumes these once.
                    let q = b[slot::ATTITUDE_PITCH_ACCEL].clamp(-13., 13.) * p.inertia[1];
                    let r = b[slot::ATTITUDE_YAW_ACCEL].clamp(-8., 8.) * p.inertia[2];
                    let roll = b[slot::ATTITUDE_ROLL_ACCEL].clamp(-8., 8.) * p.inertia[0];
                    if q != 0.0 { s.ext_moment[0] += q; }
                    if r != 0.0 { s.ext_moment[1] += r; }
                    if roll != 0.0 { s.ext_moment[2] += roll; }
                }
                Err(reason) => self.drop(m, reason),
            }
        }
    }

    /// Whether any of them has something to show or to sound, or had before it failed (what it kept up is then let go).
    pub fn has_effects(&self) -> bool {
        self.running.iter().any(|m| m.script.borrow().has(Stage::Effects))
    }

    /// What the scripts show and sound of a truck since the last call, `dt` seconds ago; None when none is for it. `hit`
    /// is the hardest hit since, lb, and `carried` whether the helicopter has it.
    pub fn effects(&self, truck: HookTruck, s: &Mtm2TruckState, p: &Mtm2TruckParams, hit: f64, carried: bool, dt: f64) -> Option<TruckEffects> {
        let mut out: Option<TruckEffects> = None;
        for m in self.running.iter().filter(|m| truck.is_for(m)) {
            let mut script = m.script.borrow_mut();
            if !script.has(Stage::Effects) {
                continue;
            }
            seen(script.block(), &truck, s, p, hit, carried, dt);
            if let Err(reason) = script.call(Stage::Effects) {
                self.drop(m, reason);
                continue;
            }
            let b = script.block();
            let out = out.get_or_insert(TruckEffects { engine: 1.0, loops: Vec::new(), shots: Vec::new(), puffs: Vec::new() });
            out.engine *= between(b[slot::ENGINE_VOLUME], 0.0, VOLUME_MOST);
            for (name, b) in m.sounds.iter().zip(b[slot::SOUNDS..].chunks_exact(slot::SOUND_SIZE)) {
                for (list, b) in [(&mut out.loops, &b[..2]), (&mut out.shots, &b[2..])] {
                    if b[0] > 0.0 {
                        list.push(ScriptSound { name: name.clone(), volume: b[0].min(VOLUME_MOST), rate: between(b[1], RATE[0], RATE[1]) });
                    }
                }
            }
            let count = b[slot::PUFF_COUNT].clamp(0.0, slot::PUFFS_MOST as f64) as usize;
            out.puffs.extend(b[slot::PUFFS..].chunks_exact(slot::PUFF_SIZE).take(count).map(|b| Puff {
                pos: [b[0], b[1], b[2]],
                velocity: [b[3], b[4], b[5]],
                color: [b[6], b[7], b[8]],
                size: b[9],
                grow: b[10],
                life: b[11],
                opacity: b[12],
                rise: b[13],
                drag: b[14],
            }));
        }
        out
    }

    /// Whether any of them draws on the player's screen.
    pub fn has_hud(&self) -> bool {
        self.running.iter().any(|m| m.script.borrow().has(Stage::Hud))
    }

    /// What the scripts draw on the screen for the player's truck, their texts in the player's language; the numbers are
    /// `effects`'.
    pub fn hud(&self, truck: HookTruck, s: &Mtm2TruckState, p: &Mtm2TruckParams, hit: f64, carried: bool, dt: f64) -> Vec<HudMark> {
        let mut out = Vec::new();
        for m in self.running.iter().filter(|m| truck.is_for(m)) {
            let mut script = m.script.borrow_mut();
            if !script.has(Stage::Hud) {
                continue;
            }
            seen(script.block(), &truck, s, p, hit, carried, dt);
            if let Err(reason) = script.call(Stage::Hud) {
                self.drop(m, reason);
                continue;
            }
            let b = script.block();
            let count = b[slot::SHAPE_COUNT].clamp(0.0, slot::SHAPES_MOST as f64) as usize;
            for q in b[slot::SHAPES..].chunks_exact(slot::SHAPE_SIZE).take(count) {
                let (at, to) = ([q[3], q[4]], [q[5], q[6]]);
                let shape = match q[0] as u8 {
                    0 => HudShape::Rect { at, size: to },
                    1 => HudShape::Line { from: at, to, width: q[7] },
                    2 => HudShape::Circle { at, radius: q[5], width: q[7] },
                    _ => {
                        let from = (q[13] as usize).min(slot::LETTERS_MOST);
                        let letters: Vec<u16> = b[slot::LETTERS..][from..(from + q[14] as usize).min(slot::LETTERS_MOST)].iter().map(|&c| c as u16).collect();
                        let text = String::from_utf16_lossy(&letters);
                        let text = m.words.iter().find(|(t, _)| *t == text).map_or(text, |(_, own)| own.clone());
                        HudShape::Text { at, size: q[7], align: q[12] as u8, text }
                    }
                };
                out.push(HudMark { from: [q[1] as u8, q[2] as u8], color: [q[8], q[9], q[10]].map(|v| between(v, 0.0, 1.0)), opacity: between(q[11], 0.0, 1.0), shape });
            }
        }
        out
    }

    /// What two trucks do when they meet, for OpenPhotex `contact_trucks`: their masses and its hook, or None for the
    /// game's own crash.
    pub fn contact(&self, pair: [ContactTruck; 2], dt: f64) -> Option<([f64; 2], impl FnMut(&mut TruckContactPoint) + '_)> {
        let takes = move |m: &Running| pair.iter().any(|t| t.truck.is_for(m)) && m.script.borrow().has(Stage::Contact);
        if !self.running.iter().any(takes) {
            return None;
        }
        let hook = move |c: &mut TruckContactPoint| {
            for m in self.running.iter().filter(|m| takes(m)) {
                let mut script = m.script.borrow_mut();
                let (b, [one, two]) = (script.block(), &pair);
                one.truck.known(b);
                b[slot::DT] = dt;
                b[slot::SPEED] = one.speed;
                b[slot::OTHER] = two.truck.index as f64;
                b[slot::OTHER_VEHICLE] = f64::from(two.truck.vehicle);
                b[slot::OTHER_SPEED] = two.speed;
                b[slot::OTHER_ACTION] = flag(two.truck.action);
                b[slot::KIND] = f64::from(c.kind);
                b[slot::CLOSING] = c.closing;
                b[slot::DEPTH] = c.depth;
                b[slot::BOUNCE] = c.bounce;
                b[slot::STRENGTH] = c.strength;
                b[slot::PUSH] = c.push;
                b[slot::WEIGHT_A] = c.masses[0] * G_FT_S2;
                b[slot::WEIGHT_B] = c.masses[1] * G_FT_S2;
                if let Err(reason) = script.call(Stage::Contact) {
                    self.drop(m, reason);
                    continue;
                }
                let b = script.block();
                c.bounce = between(b[slot::BOUNCE], 0.0, 1.0);
                c.strength = between(b[slot::STRENGTH], 0.0, 1.0);
                c.push = between(b[slot::PUSH], 0.0, 1.0);
                c.masses = [slot::WEIGHT_A, slot::WEIGHT_B].map(|k| between(b[k], WEIGHT_LB[0], WEIGHT_LB[1]) / G_FT_S2);
            }
        };
        Some((pair.map(|t| t.weight_lb / G_FT_S2), hook))
    }

    /// Off for the rest of the race.
    fn drop(&self, m: &Running, reason: String) {
        m.on.set(false);
        self.messages.borrow_mut().push(Notice::with("<<1>> was turned off for this race: <<2>>", &[m.name.clone(), reason]));
    }
}

/// What the scripts are told of the truck beside its wheels.
#[derive(Debug, Clone, Copy)]
pub struct HookTruck {
    /// Its place among the race's trucks.
    pub index: usize,
    /// The player's own truck, driven by the player.
    pub player: bool,
    /// Another machine drives it: no script is for it.
    pub remote: bool,
    /// What it is (`slot::VEHICLE`).
    pub vehicle: u8,
    pub tire_radius_ft: f64,
    pub transfer_ratio: f64,
    pub auto_shift: bool,
    /// Its driver holds the handbrake key.
    pub handbrake: bool,
    /// And the Extension Action key.
    pub action: bool,
}

impl HookTruck {
    fn is_for(&self, m: &Running) -> bool {
        m.on.get()
            && !self.remote
            && match m.affects {
                Affects::All => true,
                Affects::Player => self.player,
                Affects::Computers => !self.player,
            }
    }

    /// What every function is told of the truck.
    fn known(&self, b: &mut [f64; slot::COUNT]) {
        b[slot::TRUCK] = self.index as f64;
        b[slot::VEHICLE] = f64::from(self.vehicle);
        b[slot::ACTION] = flag(self.action);
        b[slot::TIRE_RADIUS] = self.tire_radius_ft;
        b[slot::TRANSFER_RATIO] = self.transfer_ratio;
        b[slot::MANUAL_GEARS] = flag(!self.auto_shift);
        b[slot::HANDBRAKE] = flag(self.handbrake);
    }
}

/// The truck as it stands after the steps of a picture, for `effects` and `hud`.
fn seen(b: &mut [f64; slot::COUNT], truck: &HookTruck, s: &Mtm2TruckState, p: &Mtm2TruckParams, hit: f64, carried: bool, dt: f64) {
    let c = &s.controls;
    truck.known(b);
    b[slot::DT] = dt;
    b[slot::SPEED] = s.bvel[0].hypot(s.bvel[1]).hypot(s.bvel[2]);
    b[slot::FORWARD_SPEED] = s.bvel[2];
    b[slot::THROTTLE] = c.throttle;
    b[slot::BRAKE_FRONT] = c.brake_front;
    b[slot::BRAKE_REAR] = c.brake_rear;
    b[slot::GEAR] = f64::from(c.gear);
    b[slot::ENGINE_RPM] = s.rpm;
    b[slot::HIT] = hit;
    b[slot::CARRIED] = flag(carried);
    let reach = |k: usize| p.scrape_points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), q| (low.min(q[k]), high.max(q[k])));
    let (side, up, along) = (reach(0), reach(1), reach(2));
    b[slot::HULL_BACK] = along.0;
    b[slot::HULL_FRONT] = along.1;
    b[slot::HULL_SIDE] = side.1.max(-side.0);
    b[slot::HULL_TOP] = up.1;
    b[slot::HULL_BOTTOM] = up.0;
    for (w, b) in s.tires.iter().zip(b[slot::WHEELS..].chunks_exact_mut(slot::WHEEL_SIZE)) {
        b[..=slot::WHEEL_SPIN].copy_from_slice(&[flag(w.on_ground), w.grip, 0.0, if w.on_ground { w.lateral.abs() } else { 0.0 }, 1.0, 0.0, w.hub[0], w.hub[2], w.spin]);
    }
}

/// A script's `driveline` in one truck's step.
pub struct MutatorDriveline<'a> {
    mutators: &'a ImportedMutators,
    of: &'a Running,
    truck: HookTruck,
    gears: i32,
}

impl DrivelineHook for MutatorDriveline<'_> {
    fn drive(&self, t: &mut TruckDriveline) {
        let mut script = self.of.script.borrow_mut();
        let b = script.block();
        self.truck.known(b);
        b[slot::DT] = t.dt;
        b[slot::SPEED] = t.speed;
        b[slot::FORWARD_SPEED] = t.forward_speed;
        b[slot::THROTTLE] = t.throttle;
        b[slot::BRAKE_FRONT] = t.brake_front;
        b[slot::BRAKE_REAR] = t.brake_rear;
        b[slot::SHIFT_REQUEST] = f64::from(t.shift_request);
        b[slot::AUTO_OVERRIDE] = flag(t.auto_override);
        b[slot::WEIGHT_LB] = t.weight_lb;
        b[slot::MASS_SLUG] = t.mass_slug;
        b[slot::YAW_INERTIA] = t.yaw_inertia;
        b[slot::GEAR] = f64::from(t.gear);
        b[slot::ENGINE_RPM] = t.rpm;
        b[slot::TRANSFER] = f64::from(t.transfer);
        for (w, b) in t.wheels.iter().zip(b[slot::WHEELS..].chunks_exact_mut(slot::WHEEL_SIZE)) {
            b[slot::WHEEL_ON_GROUND] = flag(w.on_ground);
            b[slot::WHEEL_GRIP] = w.grip;
            b[slot::WHEEL_ROAD_SPEED] = w.road_speed;
            b[slot::WHEEL_SIDE_SPEED] = w.side_speed;
            b[slot::WHEEL_STEER_COS] = w.steer_cos;
            b[slot::WHEEL_STEER_SIN] = w.steer_sin;
            b[slot::WHEEL_HUB_X] = w.hub_x;
            b[slot::WHEEL_HUB_Z] = w.hub_z;
            b[slot::WHEEL_SPIN] = w.spin;
        }
        // The step in hand is then one of coasting; the game's own driveline takes the next.
        if let Err(reason) = script.call(Stage::Driveline) {
            self.mutators.drop(self.of, reason);
            return;
        }
        let b = script.block();
        t.gear = between((b[slot::GEAR] + 0.5).floor(), 1.0, f64::from(3 + self.gears)) as i32;
        t.rpm = b[slot::ENGINE_RPM].max(0.0);
        t.pitch_moment = b[slot::PITCH_MOMENT];
        t.driving = b[slot::DRIVING] != 0.0;
        t.transfer = b[slot::TRANSFER] as i32;
        for (w, b) in t.wheels.iter_mut().zip(b[slot::WHEELS..].chunks_exact(slot::WHEEL_SIZE)) {
            w.spin = b[slot::WHEEL_SPIN];
            if w.on_ground {
                w.force = b[slot::WHEEL_FORCE];
                w.side_force = b[slot::WHEEL_SIDE_FORCE];
            }
        }
    }
}

/// `grid` with as many places as `count`, those past its own where `mutator`'s `startPlace` puts them
/// (app/extensions.js `moreStartPlaces`). `course`, `closed` and `world_ft` are `course_trail`'s, `height_at`
/// `slot_at`'s. The places come with where on the course each stands, None for the grid's own. When the script cannot,
/// what to tell the player, and the grid is as long as it got.
pub fn more_start_places(
    mutator: &RaceMutator, seed: u32, grid: &[GridSlot], count: usize, course: &[([f64; 3], [f64; 3])], closed: bool, world_ft: f64, height_at: &dyn Fn(f64, f64, f64) -> f64,
) -> (Vec<(GridSlot, Option<TrailSpot>)>, Option<Notice>) {
    let mut slots = grid.to_vec();
    let Some(first) = grid.first().filter(|_| grid.len() < count) else { return (slots.into_iter().map(|s| (s, None)).collect(), None) };
    let own = &grid[..grid.len().min(slot::GRID_MOST)];
    let trail = course_trail(course, closed, first, world_ft);
    let mut place = || {
        let mut script = Script::new(mutator.source.as_deref().unwrap_or_default(), seed)?;
        script.set_settings(&mutator.script_settings())?;
        if !script.has(Stage::StartPlace) {
            return Err("it has no startPlace".to_string());
        }
        while slots.len() < count {
            let (b, last) = (script.block(), slots[slots.len() - 1]);
            b[slot::PLACE] = slots.len() as f64;
            b[slot::PLACE_X] = last.pos[0];
            b[slot::PLACE_Z] = last.pos[2];
            b[slot::PLACE_HEADING] = last.heading;
            b[slot::GRID_COUNT] = own.len() as f64;
            b[slot::TRAIL_COUNT] = trail.len() as f64;
            for (i, s) in own.iter().enumerate() {
                b[slot::GRID + i * 3..][..3].copy_from_slice(&[s.pos[0], s.pos[2], s.heading]);
            }
            for (i, p) in trail.iter().enumerate() {
                b[slot::TRAIL + i * 3..][..3].copy_from_slice(&[p.x, p.z, p.heading]);
            }
            script.call(Stage::StartPlace)?;
            let b = script.block();
            let at = Place { x: b[slot::PLACE_X], z: b[slot::PLACE_Z], heading: b[slot::PLACE_HEADING] };
            let near = slots[slots.len() - own.len()];
            slots.push(slot_at(at, first, &near, height_at));
        }
        Ok(())
    };
    let problem = place().err().map(|reason| Notice::with("<<1>> could not place more trucks: <<2>>", &[mutator.name.clone(), reason]));
    let spot = |(i, s): (usize, GridSlot)| (s, if i < grid.len() { None } else { trail_spot(&trail, &s, first, world_ft) });
    (slots.into_iter().enumerate().map(spot).collect(), problem)
}

pub struct MutatorHook<'a> {
    mutators: &'a ImportedMutators,
    truck: HookTruck,
}

impl MutatorHook<'_> {
    fn fill(&self, b: &mut [f64; slot::COUNT], w: &WheelDrive) {
        self.truck.known(b);
        b[slot::WHEEL] = w.wheel as f64;
        b[slot::ON_GROUND] = flag(w.on_ground);
        b[slot::DT] = w.dt;
        b[slot::SPEED] = w.speed;
        b[slot::FORWARD_SPEED] = w.forward_speed;
        b[slot::ROAD_SPEED] = w.road_speed;
        b[slot::GEAR_RATIO] = w.gear_ratio;
        b[slot::THROTTLE] = w.throttle;
        b[slot::RPM] = w.rpm;
        b[slot::PREVIOUS_SPIN] = w.previous_spin;
        b[slot::BRAKE] = w.brake;
        b[slot::TORQUE_RPM] = w.torque_rpm;
        b[slot::TORQUE_SCALE] = w.torque_scale;
    }

    /// Call every script of this truck that has `stage` on `v`, each on what the one before it left: `fill` writes the
    /// block from it and `take` reads it back.
    fn each<V>(&self, stage: Stage, v: &mut V, fill: impl Fn(&mut [f64; slot::COUNT], &V), take: impl Fn(&[f64; slot::COUNT], &mut V)) {
        for m in self.mutators.running.iter().filter(|m| self.truck.is_for(m)) {
            let mut script = m.script.borrow_mut();
            if !script.has(stage) {
                continue;
            }
            fill(script.block(), v);
            match script.call(stage) {
                Ok(()) => take(script.block(), v),
                Err(reason) => self.mutators.drop(m, reason),
            }
        }
    }
}

impl WheelHook for MutatorHook<'_> {
    fn before_drive(&self, w: &mut WheelDrive) {
        self.each(Stage::BeforeDrive, w, |b, w| self.fill(b, w), |b, w| {
            w.brake = b[slot::BRAKE];
            w.torque_rpm = b[slot::TORQUE_RPM];
            w.torque_scale = b[slot::TORQUE_SCALE];
        });
    }

    fn after_drive(&self, w: &WheelDrive, f: &mut WheelForce) {
        let fill = |b: &mut [f64; slot::COUNT], f: &WheelForce| {
            self.fill(b, w);
            b[slot::DRIVE] = f.drive;
            b[slot::DRAG] = f.drag;
            b[slot::LIMIT] = f.limit;
            b[slot::FORCE] = f.force;
            b[slot::SPIN] = f.spin;
            b[slot::GRIP_SCALE] = f.grip_scale;
        };
        self.each(Stage::AfterDrive, f, fill, |b, f| {
            f.force = b[slot::FORCE];
            f.spin = b[slot::SPIN];
            f.grip_scale = b[slot::GRIP_SCALE];
        });
    }
}
