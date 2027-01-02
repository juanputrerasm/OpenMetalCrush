//! The race session on its own thread, ported from OpenMTM2 `src/worker/sim-worker.js` (its `tick`, `resume` and
//! `finish` handlers) and the race screen's side of it (`src/ui/screens/race.js`, `sim.call("tick")`): the session
//! steps at a fixed 1/60 s against the wall clock, catching up at most 0.25 s a tick (`catchUpOrigin`). The main
//! thread's controls come in through a channel; each tick's poses go out through a triple buffer, and the main thread
//! draws between the last two, as the race screen does with the worker's `previous` and `current`.

use crate::triple::{triple, Reader, Writer};
use crossbeam_channel::{Receiver, Sender};
use omc_render::{interpolate_object, MovedObject, TruckPose};
use omc_sim::session::{Command, Keys, RaceView, Snapshot, Sound};
use omc_sim::{Session, StepInput, STEP};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeliPathMode {
    Off,
    Direct,
    Path,
}

#[derive(Debug, Clone)]
pub enum HeliPreview {
    Direct([f64; 3]),
    Path(omc_sim::heli_flight::RescuePath),
}

/// What the main thread sends.
pub enum SimCommand {
    /// This frame's controls. Held keys replace the last; one-shot presses add up until a step takes them.
    Input(StepInput),
    /// A session command (the autopilot, GOLD's).
    Command(Command),
    /// A session command whose answer is sent back (`sim.call("command", ...)`: Save race's `savedRace`, the console's
    /// `laps`, GOLD's reverse, autopilot and slew).
    Ask(Command, Sender<omc_sim::session::CommandResult>),
    Pause(bool),
    HeliPathMode(HeliPathMode),
    /// The race is over: run the trucks still racing on fast for their times (`finish`).
    Finish,
    /// Record the race for its instant replay from now on, every reply (`crate::replay`).
    Record(Box<omc_rules::replay::ReplayRecorder>),
    /// The recording so far, `last_seconds` of it or all, sent back (the pause menu's instant replay, the results').
    TakeReplay(Option<f64>, Sender<openphotex::mtm::replay::MtmReplay>),
    /// Crash damage's switch and codes (`crate::truck_damage`).
    CrashDamage(crate::truck_damage::CrashCommand),
    /// A network race: every tick's reply as net-race.js's `collect` reads it, with each truck's crash damage code,
    /// sent here (race.js `netTick(r, now)` after each `sim.call("tick")`).
    NetReplies(Sender<NetReply>),
    Quit,
}

/// One truck in a published tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct TruckFrame {
    pub previous: TruckPose,
    pub current: TruckPose,
    pub yaw: f64,
    /// The simulation's Euler angles (Time Attack's ghost keeps them).
    pub euler: [f64; 3],
    pub speed: f64,
    pub course: usize,
    pub gear: i32,
    /// The gearbox's forward gears (`snapshot` `gears`: an Evo vehicle's own, a CPR car's, MTM2's three), for the
    /// gear strip.
    pub gears: i32,
    /// Evo physics: the transfer case, 0 2WD, 1 4WD High, 2 4WD Low (`snapshot` `transfer`; None under the others).
    pub transfer: Option<i32>,
    pub rpm: f64,
    pub throttle: f64,
    /// Rear brake pressure (a brake lamp lights above `truck_lights::BRAKE_ON`).
    pub brake_rear: f64,
    /// The recovery helicopter, while one flies for this truck (omc-sim `heli_flight`).
    pub previous_heli: Option<omc_sim::heli_flight::HeliVisual>,
    pub heli: Option<omc_sim::heli_flight::HeliVisual>,
}

/// One tick's reply for a network race: what `NetRace::collect` reads, and each truck's damage code (`crash.code(i)`).
pub struct NetReply {
    pub reply: omc_net::net_race::TickReply,
    pub codes: Vec<u32>,
}

/// A level object the simulation moved, before and after the tick's last step (game frame, its model's origin).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MovedFrame {
    pub sit_index: i64,
    pub previous_pos: [f64; 3],
    pub previous_matrix: [f64; 9],
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
}

impl MovedFrame {
    /// The object as drawn between the two (the trucks' `alpha`).
    pub fn drawn(&self, alpha: f64, world_ft: f64) -> MovedObject {
        let (pos, matrix) = interpolate_object((self.previous_pos, &self.previous_matrix), (self.pos, &self.matrix), alpha, world_ft);
        MovedObject { sit_index: self.sit_index, pos, matrix }
    }
}

/// What a tick publishes.
#[derive(Debug, Clone, Default)]
pub struct SimFrame {
    pub seq: u64,
    /// When the tick's target time was taken, and its `alpha` then (`advance`).
    pub at: Option<Instant>,
    pub alpha: f64,
    pub time: f64,
    pub steps: u32,
    pub trucks: Vec<TruckFrame>,
    pub heli_preview: Option<HeliPreview>,
    /// Every object moved so far, at its latest pose (a tick's moves are not lost when a frame skips it).
    /// The level objects moved so far, each before and after the tick's last step (`MovedFrame`).
    pub moved: Vec<MovedFrame>,
    /// The session's race clock for the keyframed models, under the CommPatch4 physics with keyframed collision
    /// (`keyframeClock`, seconds); `None` without it.
    pub keyframe_clock: Option<f64>,
    /// Each top-crush car's share of the most it can be crushed (`crush`), empty on a track without one.
    pub crush: Vec<f64>,
    pub race: Option<RaceView>,
    /// Wheels damage's view (`latest.wheels`: loose-wheels-session.js `view`), with the mutator on.
    pub wheels: Option<serde_json::Value>,
    /// What became of the imported mutators so far (one that could not start, or was turned off), oldest first.
    pub extension_messages: Vec<omc_rules::strings::Notice>,
    /// The player's truck as the sound (and the rumble) hears it.
    pub player_sound: Option<Sound>,
    /// Every truck as the sound hears it this tick (`race_audio`); its knocks are in `knocks`.
    pub sounds: Vec<Sound>,
    /// Each truck's last knocks with the tick they came in, so a frame that skips a tick still hears them.
    pub knocks: Vec<crate::race_audio::Knocks>,
    /// Simulation CPU time, ms: this tick's, and the sum since the thread started.
    pub tick_ms: f64,
    pub busy_ms_total: f64,
    pub ticks: u64,
    /// The race's results, once `Finish` has run.
    pub results: Option<RaceView>,
    /// Each truck's crash damage: its code and the dents since its last repair.
    pub damage: Vec<crate::truck_damage::DamageView>,
    /// The destructible trucks' parts and the loose ones; none when no truck has any.
    pub parts: Option<omc_sim::truck_parts::PartsView>,
    /// The hull contacts of the last few ticks, each with the tick it came in, so a frame that skips a tick still
    /// throws its sparks ("Rich particles": `race_effects`).
    pub hits: Vec<TickHits>,
    /// The 4x4 Evolution trees touched in the last few ticks, each with its tick (`evo_scenery`).
    pub tree_hits: Vec<(u64, omc_sim::session::TreeHit)>,
    /// What the imported mutators show and sound of each truck in the last few ticks, each with its tick.
    pub effects: Vec<(u64, Vec<Option<omc_sim::imported_mutators::TruckEffects>>)>,
    /// What they draw on the player's screen, as last drawn.
    pub hud: Vec<omc_sim::imported_mutators::HudMark>,
}

/// One truck's hull contacts in one tick: against the ground and things (`damage`), and against another truck.
#[derive(Debug, Clone)]
pub struct TickHits {
    pub seq: u64,
    pub truck: usize,
    pub damage: Vec<omc_sim::session::Damage>,
    pub touch: Option<omc_sim::session::Touch>,
}

/// The ticks of hits a frame keeps.
const HITS_KEPT: u64 = 16;

/// A truck's pose for drawing, at `scale` of its size (`World::truck_scale`).
pub fn pose_of(s: &Snapshot, scale: f64) -> TruckPose {
    TruckPose {
        pos: s.pos,
        matrix: s.matrix,
        axles: s.axles,
        steer: s.steer,
        rear_steer: s.rear_steer,
        tire_angles: [s.tires[0].angle, s.tires[1].angle, s.tires[2].angle, s.tires[3].angle],
        scale,
    }
}

pub struct SimHandle {
    pub tx: Sender<SimCommand>,
    pub frames: Reader<SimFrame>,
    pub thread: Option<std::thread::JoinHandle<()>>,
    /// "Determining times for remaining trucks": the steps the finish has counted (race.js `finish-progress`).
    pub finish_progress: std::sync::Arc<std::sync::atomic::AtomicU32>,
}

impl SimHandle {
    pub fn send(&self, c: SimCommand) {
        let _ = self.tx.send(c);
    }
    /// A command and its answer (waits for the thread; None when it has stopped).
    pub fn ask(&self, c: Command) -> Option<omc_sim::session::CommandResult> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.send(SimCommand::Ask(c, tx));
        rx.recv_timeout(Duration::from_secs(2)).ok()
    }

    pub fn stop(&mut self) {
        let _ = self.tx.send(SimCommand::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Starts the session's thread.
pub fn spawn(session: Session) -> SimHandle {
    let (tx, rx) = crossbeam_channel::unbounded();
    let (writer, frames) = triple(SimFrame::default());
    let progress = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let counted = progress.clone();
    let thread = std::thread::Builder::new().name("sim".into()).spawn(move || run(session, rx, writer, counted)).expect("the simulation thread");
    SimHandle { tx, frames, thread: Some(thread), finish_progress: progress }
}

fn merge(into: &mut StepInput, from: StepInput) {
    let carried = into.keys.map(|k| (k.shift_up, k.shift_down, k.drive_mode, k.auto_stage)).unwrap_or_default();
    if let Some(mut k) = from.keys {
        k.shift_up |= carried.0;
        k.shift_down |= carried.1;
        k.drive_mode |= carried.2;
        k.auto_stage |= carried.3;
        into.keys = Some(k);
    }
    into.joystick = from.joystick;
    into.joystick_handbrake = from.joystick_handbrake;
    into.attitude = from.attitude;
    into.helicopter |= from.helicopter;
    if from.slew.is_some() {
        into.slew = from.slew;
    }
    if from.mode_action.is_some() {
        into.mode_action = from.mode_action;
    }
}

fn run(mut session: Session, rx: Receiver<SimCommand>, mut out: Writer<SimFrame>, progress: std::sync::Arc<std::sync::atomic::AtomicU32>) {
    let clock = Instant::now();
    let mut origin_ms: Option<f64> = None;
    let mut input = StepInput { keys: Some(Keys::default()), ..Default::default() };
    let mut paused = false;
    let mut moved: BTreeMap<i64, MovedFrame> = BTreeMap::new();
    let (mut seq, mut busy_total, mut ticks) = (0u64, 0.0, 0u64);
    let mut results: Option<RaceView> = None;
    let mut knocks: Vec<crate::race_audio::Knocks> = Vec::new();
    let mut extension_messages = Vec::new();
    let mut hits: Vec<TickHits> = Vec::new();
    let mut tree_hits: Vec<(u64, omc_sim::session::TreeHit)> = Vec::new();
    let mut effects = Vec::new();
    let mut hud = Vec::new();
    let mut recorder: Option<Box<omc_rules::replay::ReplayRecorder>> = None;
    // Off until the app sets the race's switch.
    let mut damage = crate::truck_damage::SimDamage::new(0, false);
    let mut heli_path = HeliPathMode::Off;
    let mut first: Option<SimCommand> = None;
    let mut net: Option<Sender<NetReply>> = None;
    // What Wheels damage's dents and pit crews were taken so far (`dentsSeen`, `pitsSeen`).
    let mut wheels_seen: (u64, Vec<Option<u64>>) = (0, Vec::new());
    loop {
        for c in first.take().into_iter().chain(rx.try_iter()) {
            match c {
                SimCommand::Input(i) => merge(&mut input, i),
                SimCommand::Command(c) => {
                    session.command(c);
                }
                SimCommand::Ask(c, reply) => {
                    let _ = reply.send(session.command(c));
                }
                SimCommand::HeliPathMode(mode) => heli_path = mode,
                SimCommand::Pause(p) => {
                    // Paused, the wall clock runs on: the catch-up starts again from the next tick (`resume`).
                    if paused && !p {
                        origin_ms = None;
                    }
                    paused = p;
                }
                SimCommand::Finish => {
                    if results.is_none() {
                        results = session.finish_race(|n| progress.store(n, std::sync::atomic::Ordering::Relaxed));
                    }
                }
                SimCommand::Record(r) => recorder = Some(r),
                SimCommand::TakeReplay(last, reply) => {
                    if let Some(r) = &recorder {
                        let _ = reply.send(r.build(last));
                    }
                }
                SimCommand::CrashDamage(c) => {
                    // The destructible trucks' parts go by the switch too, and by a saved race's codes (race.js
                    // `crashParts`, `seedParts`).
                    use crate::truck_damage::CrashCommand;
                    match &c {
                        CrashCommand::Enable(on) => {
                            session.command(Command::CrashParts(*on));
                        }
                        CrashCommand::Adopt(codes) => {
                            session.command(Command::SeedParts(codes.clone()));
                        }
                        _ => {}
                    }
                    damage.command(c);
                }
                SimCommand::NetReplies(tx) => net = Some(tx),
                SimCommand::Quit => return,
            }
        }
        let started = Instant::now();
        if !paused {
            let t_ms = clock.elapsed().as_secs_f64() * 1e3;
            // The simulated time carries on from where it stopped.
            let o = origin_ms.unwrap_or(t_ms - session.now() * 1000.0);
            let o = omc_sim::session::catch_up_origin(o, t_ms, session.now());
            origin_ms = Some(o);
            let adv = session.advance((t_ms - o) / 1000.0, &mut input, Some(t_ms / 1000.0));
            // The presses went in; the session keeps any no step took.
            if let Some(k) = input.keys.as_mut() {
                k.shift_up = false;
                k.shift_down = false;
                k.drive_mode = false;
                k.auto_stage = false;
            }
            input.helicopter = false;
            input.mode_action = None;
            let contacts: Vec<&[omc_sim::session::Damage]> = adv.poses.iter().map(|p| p.damage.as_slice()).collect();
            damage.contacts(&contacts);
            if let Some(w) = &adv.wheels {
                damage.wheels(w, &mut wheels_seen);
            }
            if let Some(r) = recorder.as_mut() {
                crate::replay::record_reply(r, &adv, damage.codes());
            }
            if let Some(tx) = &net {
                let _ = tx.send(NetReply { reply: omc_net::net_race::TickReply::from_advance(&adv), codes: damage.codes().to_vec() });
            }
            // One that did not move in this tick's steps stands where it is.
            if adv.steps > 0 {
                for m in moved.values_mut() {
                    (m.previous_pos, m.previous_matrix) = (m.pos, m.matrix);
                }
            }
            for b in &adv.boxes {
                if let Some(s) = b.sit_index {
                    moved.insert(s, MovedFrame { sit_index: s, previous_pos: b.previous_pos, previous_matrix: b.previous_matrix, pos: b.pos, matrix: b.matrix });
                }
            }
            let tick_ms = started.elapsed().as_secs_f64() * 1e3;
            busy_total += tick_ms;
            ticks += 1;
            seq += 1;
            let f = out.back();
            f.seq = seq;
            f.heli_preview = match heli_path {
                HeliPathMode::Off => None,
                HeliPathMode::Direct => session.helicopter_drop().map(HeliPreview::Direct),
                HeliPathMode::Path => session.helicopter_path().map(HeliPreview::Path),
            };
            f.at = Some(started);
            f.alpha = adv.alpha;
            f.time = adv.time;
            f.steps = adv.steps;
            f.trucks.clear();
            f.trucks.extend(adv.poses.iter().map(|p| TruckFrame {
                previous: pose_of(&p.previous, session.world.truck_scale),
                current: pose_of(&p.current, session.world.truck_scale),
                yaw: p.current.euler[2],
                euler: p.current.euler,
                speed: p.current.speed,
                course: p.current.course,
                gear: p.current.gear,
                gears: p.current.gears,
                transfer: p.current.transfer,
                rpm: p.current.rpm,
                throttle: p.current.throttle,
                brake_rear: p.current.brake_rear,
                previous_heli: p.previous.heli,
                heli: p.current.heli,
            }));
            f.moved.clear();
            f.moved.extend(moved.values().copied());
            f.keyframe_clock = adv.keyframe_clock;
            f.crush.clone_from(&adv.crush);
            f.race = adv.race;
            f.wheels = adv.wheels;
            extension_messages.extend(session.take_extension_messages());
            f.extension_messages.clone_from(&extension_messages);
            crate::race_audio::mark_knocks(&mut knocks, seq, adv.poses.iter().map(|p| &p.sound));
            hits.retain(|h| h.seq + HITS_KEPT > seq);
            for (truck, p) in adv.poses.iter().enumerate() {
                if !p.damage.is_empty() || p.touch.is_some() {
                    hits.push(TickHits { seq, truck, damage: p.damage.clone(), touch: p.touch });
                }
            }
            f.hits.clone_from(&hits);
            tree_hits.retain(|h| h.0 + HITS_KEPT > seq);
            tree_hits.extend(session.take_fallen().into_iter().map(|h| (seq, h)));
            f.tree_hits.clone_from(&tree_hits);
            effects.retain(|e: &(u64, _)| e.0 + HITS_KEPT > seq);
            if !adv.effects.is_empty() {
                effects.push((seq, adv.effects));
            }
            f.effects.clone_from(&effects);
            hud = adv.hud.unwrap_or(hud);
            f.hud.clone_from(&hud);
            f.sounds.clear();
            f.sounds.extend(adv.poses.iter().map(|p| p.sound.clone()));
            f.knocks.clone_from(&knocks);
            f.player_sound = adv.poses.into_iter().next().map(|p| p.sound);
            f.tick_ms = tick_ms;
            f.busy_ms_total = busy_total;
            f.ticks = ticks;
            f.results = results.clone();
            f.damage.clone_from(&damage.views);
            f.parts = adv.parts;
            out.publish();
        } else if results.is_some() {
            let f = out.back();
            f.results = results.clone();
            out.publish();
        }
        // Wake for the next step boundary (or soon, paused), or for a command.
        let wait = match (paused, origin_ms) {
            (false, Some(o)) => {
                let next_ms = o + (session.now() + STEP) * 1000.0;
                (next_ms - clock.elapsed().as_secs_f64() * 1e3).clamp(0.0, 1000.0 * STEP)
            }
            _ => 1000.0 * STEP,
        };
        if let Ok(c) = rx.recv_timeout(Duration::from_secs_f64(wait / 1000.0)) {
            first = Some(c);
        }
    }
}
