//! Instant replay: the recording during a race and the playback screen, ported from OpenMTM2 `src/ui/screens/replay.js`
//! (and the recorder's side of `src/ui/screens/race.js`: `createReplayRecorder`, `showInstantReplay`). The rules are in
//! `omc_rules::replay` (recorder, playback), `replay_gates`, `replay_sound` and `replay_effects`; the `.rpl` format is
//! OpenPhotex's (`openphotex::mtm::replay`).
//!
//! Recording runs on the simulation thread (`sim_thread`, `SimCommand::Record`): every reply of the session goes into the
//! recorder there, so no tick is lost when a frame skips one of the triple buffer, where race.js records each reply as
//! it reaches the page. `SimCommand::TakeReplay` sends the recording back.
//!
//! The playback is drawn in the race's own scene with the race's cameras (the ten views, on any truck), and the VCR's
//! keys as replay.js has them: Space play or pause, `[` and `]` slower and faster (`RATES`), R rewind, F forward, `,`
//! and `.` a frame back and on, Home and End, Tab (Shift+Tab) the next (last) truck, the Camera key and the view
//! shortcuts, Escape back. replay.js's Save and "Save to classic MTM2" buttons are S and Shift+S here until the game
//! shell draws the controls' bar: the file is written to the Downloads folder as a browser saves a download
//! (`<level>.rpl`, a number added when the name is taken).
//!
//! Departures, for now: the free camera (B), the names over the trucks (N), the dust, tracks and sparks read off the
//! picture, and the sound's reading of the picture (which wheels touch the ground and on what, the hull's hard landings,
//! the water) wait for those parts of the race screen; the engines, gears and the checkpoint and lap sounds play.

use crate::race_hud::format_race_time;
use crate::sim_thread::SimCommand;
use omc_render::fog::weather_fog;
use omc_render::{Anchor, CameraInput, FrameInput, Hud, HudText, Light, MovedObject, Renderer, TruckDraw, TruckPose};
use omc_rules::camera_rig::{CameraRig, CameraWorld, ViewKeys, WatchedTruck};
use omc_rules::cameras::{course_centroid, Straight};
use omc_rules::replay::{ring_replay, MovedBox, Playback, PlayedFrame, RecorderConfig, ReplayRecorder, TruckSnap, FRAME_SECONDS, RATES};
use omc_rules::replay_gates::{Gate, Passed, ReplayGates};
use omc_rules::replay_sound::{ReplayExtras, ReplaySound};
use omc_rules::sound_model::TruckSound;
use omc_sim::session::Advance;
use openphotex::mtm::replay::{parse_mtm_replay, write_mtm_replay, MtmReplay, MtmReplayVehicle};
use openphotex_sim::mtm2::{terrain_height_at, Mtm2Terrain};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How much of the race the pause menu's instant replay shows: as much as the recorder keeps, an hour.
pub const INSTANT_REPLAY_S: f64 = 3600.0;
/// The Draw distance option's default, 128 cells of 32 ft.
const DRAW_DISTANCE_FT: f32 = 128.0 * 32.0;
/// The axles' travel a replay draws them at (`createPlayback`'s `restTravel`).
const REST_TRAVEL: f64 = -4.0;

/// What a race keeps for its replays: the recorder's set-up, the box table, the checkpoint gates, and a replay file to
/// play at once (`--replay`) with the model each of its vehicles is drawn with and their names.
#[derive(Debug, Clone, Default)]
pub struct RaceReplay {
    pub config: RecorderConfig,
    pub boxes: Vec<usize>,
    pub gates: Vec<Gate>,
    pub file: Option<ReplayFile>,
}

/// A replay loaded from a file.
#[derive(Debug, Clone)]
pub struct ReplayFile {
    pub replay: MtmReplay,
    pub slot_models: Vec<usize>,
    pub names: Vec<String>,
    /// What the race's extension mode drew (race.js `Object.assign(replay, { extension: extensionDress })`), drawn again
    /// by the replay (replay.js `createExtensionScene(scene, world, replay.extension)`).
    pub extension: Option<serde_json::Value>,
}

/// The recorder's set-up for a race (race.js `createReplayRecorder`): the SIT's file name in lower case, the weather,
/// each entrant's truck and driver, and the track's box table.
pub fn race_replay(sit: &str, weather: i32, vehicles: Vec<(String, String)>, table: &omc_assets::track::ReplayTable, checkpoints: &[openphotex_sim::mtm2::Mtm2Checkpoint]) -> RaceReplay {
    let level = sit.rsplit(['\\', '/']).next().unwrap_or(sit).to_lowercase();
    RaceReplay {
        config: RecorderConfig {
            level,
            weather: weather as f64,
            detail_level: 2.0,
            vehicles: vehicles.into_iter().map(|(truck, driver)| MtmReplayVehicle { truck, driver }).collect(),
            originals: table.originals.clone(),
            boxes: (!table.boxes.is_empty()).then(|| table.boxes.clone()),
            ..Default::default()
        },
        boxes: table.boxes.clone(),
        gates: checkpoints.iter().map(|c| Gate { position: c.gate.position, size: c.gate.size, matrix: c.gate.matrix }).collect(),
        file: None,
    }
}

/// One reply of the session into the recorder (race.js `recorder.update`), with each truck's damage code.
pub fn record_reply(r: &mut ReplayRecorder, adv: &Advance, codes: &[u32]) {
    let poses: Vec<TruckSnap> = adv
        .poses
        .iter()
        .map(|p| {
            let c = &p.current;
            TruckSnap {
                pos: c.pos,
                euler: c.euler,
                bvel: c.bvel,
                rates: c.rates,
                steer: c.steer,
                rear_steer: c.rear_steer,
                tires: std::array::from_fn(|k| c.tires[k].angle),
                throttle: c.throttle,
                brake_front: c.brake_front,
                brake_rear: c.brake_rear,
                gear: c.gear,
                course: c.course,
            }
        })
        .collect();
    let boxes: Vec<MovedBox> = adv.boxes.iter().filter_map(|b| b.sit_index.map(|s| MovedBox { sit_index: s, pos: b.pos, euler: b.euler })).collect();
    let penalties = adv.race.as_ref().and_then(|r| r.penalties.as_ref()).map(|p| p.0.as_slice());
    let crush = (!adv.crush.is_empty()).then_some(adv.crush.as_slice());
    r.update(adv.time, &poses, &boxes, &|i| codes.get(i).copied().unwrap_or(0), crush, penalties);
}

/// Start recording a race on its simulation thread.
pub fn start_recording(sim: &crate::sim_thread::SimHandle, race: &RaceReplay) {
    sim.send(SimCommand::Record(Box::new(ReplayRecorder::new(race.config.clone()))));
}

/// The recording so far from the simulation thread, `last_seconds` of it.
pub fn take_replay(sim: &crate::sim_thread::SimHandle, last_seconds: Option<f64>) -> Option<MtmReplay> {
    let (tx, rx) = crossbeam_channel::bounded(1);
    sim.send(SimCommand::TakeReplay(last_seconds, tx));
    rx.recv_timeout(Duration::from_secs(2)).ok()
}

/// A `.rpl` file read (replay.js `openReplay`).
pub fn load_rpl(path: &Path) -> Result<MtmReplay, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_mtm_replay(&bytes).ok_or_else(|| format!("{}: not a replay", path.display()))
}

/// Where a saved replay goes: the Downloads folder, as a browser's download, else the working folder.
fn save_folder() -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    match home.map(|h| h.join("Downloads")) {
        Some(d) if d.is_dir() => d,
        _ => PathBuf::from("."),
    }
}

/// Save the whole replay, or (`ring`) only its last 2240 records, as many as the game's own replay holds (replay.js
/// `save`). Returns the file written.
pub fn save_rpl(replay: &MtmReplay, ring: bool) -> Result<PathBuf, String> {
    let out = if ring { ring_replay(replay) } else { replay.clone() };
    let lower = replay.level.to_lowercase();
    let stem = lower.strip_suffix(".sit").map(|_| &replay.level[..replay.level.len() - 4]).unwrap_or(&replay.level);
    let stem = if stem.is_empty() { "replay" } else { stem };
    let folder = save_folder();
    let mut path = folder.join(format!("{stem}.rpl"));
    let mut n = 1;
    while path.exists() {
        path = folder.join(format!("{stem} ({n}).rpl"));
        n += 1;
    }
    std::fs::write(&path, write_mtm_replay(&out)).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// What a key did in the replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyResult {
    Handled,
    /// Escape: back (to the paused race, or out).
    Close,
}

/// The world a replay is drawn in, lent each frame by the app.
pub struct ReplayScene<'a> {
    pub renderer: &'a mut Renderer,
    pub keys: ViewKeys,
    pub terrain: Option<&'a Mtm2Terrain>,
    /// The drawn ground with Smooth terrain (`race_ground`) and each truck model's wheels to seat on it.
    pub ground: Option<&'a crate::race_ground::RaceGround>,
    pub seats: &'a [crate::race_ground::Seat],
    pub straights: &'a [Straight],
    pub weather: i32,
    pub sky_average: [f32; 3],
    pub backdrops: bool,
    pub time_s: f64,
    /// The race's truck models, whose bodies the film's damage dents, and their lamps (by model).
    pub trucks: &'a [omc_render::TruckModel],
    pub lamps: &'a [Vec<omc_rules::truck_lights::Lamp>],
    /// Options, Effects, for what the trucks throw up ("Replay effects" with "Rich particles": `effects`).
    pub flags: crate::race_effects::Flags,
    /// "Truck lamps", with the weather's daylight (`race_looks::truck_lamps`).
    pub rich_lamps: Option<crate::race_looks::RichLamps>,
    /// How much of the settled snow is down (the ground's clock, `GroundClock::down`): the views and the shade follow
    /// the snow lying on the drawn ground (replay.js `ground = scenery.surfaceAt`).
    pub ground_down: f64,
    /// The snow and the puddles a wheel stands in this frame (the ground's clock, as the race's effects take it;
    /// replay.js `tireFx.update`'s `snowDown`, scenery.js `puddleAt`).
    pub fx_ground: crate::race_effects::GroundState,
}

#[allow(dead_code)] // read by `ReplayAudio::hear`, which race_audio's mixer drives
/// What a frame of film gives the sound: the trucks' sound frames, the gate the watched truck passed, the ear, the
/// film's seconds since the last frame, whether it plays forward, and where each truck is drawn.
#[derive(Debug, Clone)]
pub struct FilmFrame {
    pub sounds: Vec<Option<TruckSound>>,
    pub passed: Option<Passed>,
    pub camera: CameraInput,
    pub dt: f64,
    pub forward: bool,
    pub positions: Vec<[f64; 3]>,
    /// Lightning struck this frame while the film plays forward (replay.js `onLightning`): the thunder.
    pub thunder: bool,
}

/// The playback screen (replay.js `mount`).
pub struct ReplayView {
    replay: MtmReplay,
    playback: Playback,
    slot_models: Vec<usize>,
    names: Vec<String>,
    rig: CameraRig,
    world_ft: f64,
    clock: f64,
    rate: f64,
    playing: bool,
    film_clock: Option<f64>,
    draw_anchor: Option<[f64; 3]>,
    sound: ReplaySound,
    gates: ReplayGates,
    last_height: Vec<Option<f64>>,
    said: Option<(String, f64)>,
    /// The film's damage (replay.js `syncDamage`): the codes followed, and the bodies dented.
    damage: crate::truck_damage::SimDamage,
    bodies: crate::truck_damage::BodyDents,
    /// Whether it plays over a paused race (the pause menu's), or on its own (a file).
    pub in_race: bool,
    /// What the trucks throw up and leave behind, read off the film ("Replay effects" with "Rich particles":
    /// replay.js `tireFx`, game/replay-effects.js), and each truck's hull points' heights a frame ago.
    pub effects: Option<crate::race_effects::RaceEffects>,
    /// Without "Rich particles", the game's own (`classic_effects`).
    pub classic: Option<crate::classic_effects::ClassicEffects>,
    hull_last: Vec<std::collections::HashMap<u32, f64>>,
    /// The weather's lightning (replay.js's weather scene, render/weather-scene.js) and its random numbers.
    lightning: omc_rules::lightning::Lightning,
    rng: u64,
}

impl ReplayView {
    /// `slot_models[i]`: the model vehicle i is drawn with; `rig`: the race's cameras as they are.
    #[allow(clippy::too_many_arguments)]
    pub fn new(replay: MtmReplay, slot_models: Vec<usize>, names: Vec<String>, boxes: &[usize], gates: &[Gate], rig: CameraRig, world_ft: f64, in_race: bool) -> ReplayView {
        let playback = Playback::new(&replay, (!boxes.is_empty()).then_some(boxes), world_ft);
        let n = playback.vehicle_count;
        let mut rig = rig;
        rig.target = rig.target.min(n.saturating_sub(1));
        // A Summit Rumble has no checkpoints: its gates are empty.
        ReplayView {
            replay,
            playback,
            slot_models,
            names,
            rig,
            world_ft,
            clock: 0.0,
            rate: 1.0,
            playing: true,
            film_clock: None,
            draw_anchor: None,
            sound: ReplaySound::new(vec![2.75; n]),
            gates: ReplayGates::new(gates.to_vec()),
            last_height: vec![None; n],
            said: None,
            damage: crate::truck_damage::SimDamage::new(n, true),
            bodies: Default::default(),
            in_race,
            effects: None,
            classic: None,
            hull_last: vec![Default::default(); n],
            lightning: omc_rules::lightning::Lightning::new(0.5),
            rng: 0x9e37_79b9_7f4a_7c15,
        }
    }

    fn toggle(&mut self) {
        self.playing = !self.playing;
        if self.playing && self.clock >= self.playback.duration {
            self.clock = 0.0;
        }
    }

    fn set_rate(&mut self, step: i64) {
        let index = RATES.iter().position(|r| *r == self.rate.abs()).unwrap_or(2) as i64 + step;
        let sign = if self.rate < 0.0 { -1.0 } else { 1.0 };
        self.rate = sign * RATES[index.clamp(0, RATES.len() as i64 - 1) as usize];
    }

    fn step_frame(&mut self, n: f64) {
        self.playing = false;
        self.clock = (((self.clock / FRAME_SECONDS).round() + n) * FRAME_SECONDS).clamp(0.0, self.playback.duration);
    }

    fn say(&mut self, text: String) {
        self.said = Some((text, 0.0));
    }

    /// A key pressed (replay.js `onKey`); `camera_key` whether it is the Camera binding, `shortcut` the view a shortcut
    /// key picks.
    pub fn on_key(&mut self, code: &str, shift: bool, camera_key: bool, shortcut: Option<u32>) -> KeyResult {
        match code {
            "Escape" => return KeyResult::Close,
            "Space" => self.toggle(),
            "Comma" => self.step_frame(-1.0),
            "Period" => self.step_frame(1.0),
            "BracketLeft" => self.set_rate(-1),
            "BracketRight" => self.set_rate(1),
            "KeyR" => {
                self.rate = -self.rate.abs();
                self.playing = true;
            }
            "KeyF" => {
                self.rate = self.rate.abs();
                self.playing = true;
            }
            "Home" => self.clock = 0.0,
            "End" => self.clock = self.playback.duration,
            "Tab" => {
                let n = self.playback.vehicle_count.max(1);
                self.rig.target = (self.rig.target + if shift { n - 1 } else { 1 }) % n;
                let name = self.names.get(self.rig.target).cloned().unwrap_or_default();
                self.say(format!("{} of {name}", self.rig.view_name()));
            }
            "KeyS" => {
                let said = match save_rpl(&self.replay, shift) {
                    Ok(p) => format!("Replay saved: {}", p.display()),
                    Err(e) => e,
                };
                self.say(said);
            }
            _ if camera_key || shortcut.is_some() => {
                let v = self.rig.next_view(shortcut, shift);
                let name = self.names.get(self.rig.target).cloned().unwrap_or_default();
                self.say(format!("{v} of {name}"));
            }
            _ => {}
        }
        KeyResult::Handled
    }

    /// One frame: the film's clock on, the trucks placed, the camera, the picture. Returns what the sound needs.
    pub fn frame(&mut self, dt: f64, s: ReplayScene) -> FilmFrame {
        if self.playing {
            self.clock += self.rate * dt;
            if self.clock >= self.playback.duration {
                self.clock = self.playback.duration;
                if self.rate > 0.0 {
                    self.playing = false;
                }
            }
            if self.clock <= 0.0 {
                self.clock = 0.0;
                if self.rate < 0.0 {
                    self.playing = false;
                    self.rate = self.rate.abs();
                }
            }
        }
        let state: PlayedFrame = self.playback.at(self.clock);
        // Damage is replayed from the codes: a zone that appears or worsens is pushed in; going back repairs first.
        self.damage.follow(&state.damage);
        let renderer = &mut *s.renderer;
        self.bodies.update(&self.damage.views, &self.slot_models, s.trucks, s.lamps, |i, model, body| renderer.set_truck_body(i, model, body));
        let w = self.world_ft;
        let n = state.trucks.len();
        let target = self.rig.target.min(n.saturating_sub(1));
        let mut poses: Vec<Option<TruckPose>> = state
            .trucks
            .iter()
            .map(|t| {
                t.map(|t| TruckPose { pos: t.pos, matrix: t.matrix, axles: [(0.0, REST_TRAVEL); 2], steer: t.steer, rear_steer: t.rear_steer, tire_angles: t.tires })
            })
            .collect();
        // Seated on the ground as its mesh is drawn, against the game's own ground under the wheel (replay.js `seat`).
        if let Some(g) = s.ground {
            let ice = g.ice_level_ft(self.replay.weather as i32);
            for (i, p) in poses.iter_mut().enumerate() {
                if let (Some(p), Some(seat)) = (p.as_mut(), self.slot_models.get(i).and_then(|&m| s.seats.get(m))) {
                    *p = crate::race_ground::seated(p, g, seat, ice);
                }
            }
        }
        // The world is a torus: every truck is drawn at the copy nearest the one the camera is on.
        let watched_at = poses.get(target).copied().flatten().or_else(|| poses.iter().flatten().next().copied());
        let mut camera = CameraInput { position: [4096.0, 200.0, 4096.0], forward: [0.0, -0.3, 1.0], up: [0.0, 1.0, 0.0], fov_deg: 60.0 };
        if let Some(mut watched) = watched_at {
            watched.pos = omc_rules::replay::nearest_copy(watched.pos, self.draw_anchor.unwrap_or(watched.pos), w);
            self.draw_anchor = Some(watched.pos);
            for p in poses.iter_mut().flatten() {
                p.pos = omc_rules::replay::nearest_copy(p.pos, watched.pos, w);
            }
            let t = state.trucks.get(target).copied().flatten().or_else(|| state.trucks.iter().flatten().next().copied()).expect("a truck");
            let wt = WatchedTruck { pos: watched.pos, matrix: watched.matrix, yaw: t.euler[2], course: t.course, speed: t.speed };
            let height = |x: f64, z: f64| s.terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0);
            // The views follow the drawn ground and the snow lying on it (replay.js `ground = scenery.surfaceAt`).
            let drawn_height = |x: f64, z: f64| s.ground.map_or_else(|| height(x, z), |g| g.surface_at(x, z, s.ground_down));
            let world = CameraWorld { height: &drawn_height, straights: s.straights, centroid: course_centroid(s.straights) };
            let v = self.rig.frame(&wt, s.keys, 0.0, dt, &world);
            camera = CameraInput { position: v.position, forward: v.forward, up: v.up, fov_deg: v.fov_deg };
        }

        // The sound follows the film forward; a jump starts each engine afresh where its truck then is.
        let film_dt = match self.film_clock {
            Some(c) if self.playing && self.rate > 0.0 => (self.clock - c).clamp(0.0, 0.25),
            _ => 0.0,
        };
        let forward = self.playing && self.rate > 0.0;
        let jumped = self.film_clock.is_none_or(|c| (self.clock - c).abs() > 0.5);
        if jumped {
            self.sound.reset(&state.trucks);
            self.gates.reset(self.clock < 0.5);
        }
        let wrap = |v: f64| v.rem_euclid(w);
        let sim_positions: Vec<Option<[f64; 3]>> = state.trucks.iter().map(|t| t.map(|t| [wrap(t.pos[0]), t.pos[1], wrap(t.pos[2])])).collect();
        if !forward || jumped {
            self.gates.follow(&sim_positions);
            self.last_height.iter_mut().for_each(|h| *h = None);
        }
        self.film_clock = Some(self.clock);
        let mut sounds = vec![None; n];
        let mut passed = None;
        if forward {
            let height = |x: f64, z: f64| s.terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0);
            self.last_height.resize(n, None);
            let extras: Vec<ReplayExtras> = state
                .trucks
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let Some(t) = t else { return ReplayExtras::default() };
                    let vy = match self.last_height[i] {
                        Some(h) if film_dt > 0.0 => (t.pos[1] - h) / film_dt,
                        _ => 0.0,
                    };
                    self.last_height[i] = Some(t.pos[1]);
                    ReplayExtras { tires: None, vy, in_water: false, clearance: t.pos[1] - height(t.pos[0], t.pos[2]), impact: 0.0 }
                })
                .collect();
            sounds = self.sound.frame(&state.trucks, film_dt, self.replay.weather as i32, &extras);
            passed = self.gates.pass(&sim_positions).get(target).copied().flatten();
        }

        let trucks: Vec<TruckDraw> =
            poses.iter().enumerate().filter_map(|(i, p)| p.map(|pose| TruckDraw { model: self.slot_models.get(i).copied().unwrap_or(0), pose })).collect();
        // The shade under the trucks with Natural light (replay.js `contactShade`), on the drawn ground or the ice.
        let weather = self.replay.weather as i32;
        let ice = s.terrain.and_then(|t| t.water_level_ft).filter(|_| weather == 5);
        let laid = |x: f64, z: f64| {
            let h = s.ground.map_or_else(|| s.terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0), |g| g.surface_at(x, z, s.ground_down));
            omc_rules::water::stand_on_ft(h, weather, ice)
        };
        let contact: Vec<omc_render::ground::ContactPatch> = poses
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.as_ref().zip(self.slot_models.get(i).and_then(|&m| s.seats.get(m))).and_then(|(p, seat)| omc_render::ground::contact_patch(&seat.hubs, seat.radius, p, &laid)))
            .collect();
        // The lamps (replay.js): the game records neither the brakes nor the lamp switch, so the lamps are what the
        // weather gave them; the dents knock them as in the race.
        let headlights = omc_rules::weather::weather_look(s.weather).headlights;
        let lamp_state = omc_rules::truck_lights::LampState { lamps: omc_rules::truck_lights::lamps_at_start(headlights), night: headlights, ..Default::default() };
        // The pools on the ground (replay.js `weatherScene.update`): the weather's lamps on every truck, the game's pool.
        let pool_trucks: Vec<omc_rules::truck_lights::PoolTruck> = poses
            .iter()
            .flatten()
            .map(|p| omc_rules::truck_lights::PoolTruck { pos: p.pos, heading: p.matrix[2].atan2(p.matrix[8]), lit: headlights, own_pool: false, pool: None, matrix: None })
            .collect();
        let mut pools = crate::race_looks::ground_pools(&pool_trucks, s.rich_lamps.is_some(), s.weather, camera.position);
        // The sparks' light in the dark (tire-effects.js `sparkLight`).
        pools.extend(self.effects.as_ref().and_then(|fx| fx.spark_light()));
        let mut lamps = Vec::new();
        for (k, (i, pose)) in poses.iter().enumerate().filter_map(|(i, p)| p.as_ref().map(|p| (i, p))).enumerate() {
            let Some(list) = self.slot_models.get(i).and_then(|m| s.lamps.get(*m)) else { continue };
            lamps.extend(crate::race_looks::truck_lamps(k, pose, list, &lamp_state, self.bodies.knocks(i), camera.position, self.clock * 1000.0, s.rich_lamps));
        }
        // Dust, tracks, spray and sparks, as in the race, read off the film (replay.js `tireFx.update`, `hit`): only as
        // the film plays forward; played backward, or jumped about in, nothing new is thrown. The port's own with "Rich
        // particles", the game's without (`classic`).
        let world = self.effects.as_ref().map(|fx| &fx.world).or(self.classic.as_ref().map(|fx| &fx.world)).cloned();
        if let Some(world) = world {
            if jumped {
                if let Some(fx) = self.effects.as_mut() {
                    fx.forget();
                }
                self.hull_last.iter_mut().for_each(|m| m.clear());
            }
            let fx_dt = if forward && !jumped { film_dt } else { 0.0 };
            let weather = self.replay.weather as i32;
            let mut trucks = Vec::with_capacity(n);
            for (i, (pose, t)) in poses.iter().zip(&state.trucks).enumerate() {
                let slot = self.slot_models.get(i).copied().unwrap_or(0);
                let (Some(pose), Some(t), Some(model)) = (pose, t, s.trucks.get(slot)) else {
                    trucks.push(None);
                    continue;
                };
                let radius = s.seats.get(slot).map(|x| x.radius).filter(|r| *r > 0.0).unwrap_or(2.75);
                let hubs = crate::race_effects::tire_hubs(pose, model);
                // A wheel is on the ground when its tread is within ON_GROUND_FT of what it stands over, or of the ice.
                let under = |h: [f64; 3]| {
                    let floor = world.floor(s.terrain, s.ground, h[0], h[2], h[1]);
                    match world.water_ft {
                        Some(w) if weather == 5 && w > floor => w,
                        _ => floor,
                    }
                };
                let on_ground = hubs.map(|h| h[1] - radius - under(h) <= omc_rules::replay_effects::ON_GROUND_FT);
                // What the wheels down stand on, as the race's effects take it; else the ground under the body.
                let kinds: Vec<i32> = hubs.iter().zip(on_ground).filter(|(_, on)| *on).filter_map(|(h, _)| world.ground_at(h[0], h[2]).map(|g| g.kind)).collect();
                let kind = kinds.iter().copied().max_by_key(|k| kinds.iter().filter(|x| *x == k).count()).or_else(|| world.ground_at(pose.pos[0], pose.pos[2]).map(|g| g.kind)).unwrap_or(0);
                trucks.push(Some(crate::race_effects::TruckIn { pos: pose.pos, hubs, on_ground, tires: None, kind, forward: t.speed, heli: false, radius, yaw: t.euler[2], wheels: s.seats.get(slot).map_or(1.0, |x| x.wheels()), tread: s.seats.get(slot).map_or(1.0, |x| x.tread()) }));
            }
            let size = s.renderer.size();
            if let Some(fx) = self.effects.as_mut() {
                fx.ground = s.fx_ground;
                fx.frame(fx_dt, &trucks, s.flags, s.terrain, &crate::race_effects::eye_of(&camera, size.0 as f64 / size.1.max(1) as f64));
                // A replay's trucks mark the ice as the race's did (tire-effects.js `hullOnIce`).
                fx.hulls_on_ice(poses.iter().enumerate().map(|(i, p)| p.as_ref().and_then(|p| s.trucks.get(self.slot_models.get(i).copied().unwrap_or(0)).map(|m| (p, m)))), fx_dt, s.terrain);
            }
            if let Some(fx) = self.classic.as_mut() {
                fx.frame(fx_dt, &trucks, s.flags, s.terrain, camera.position, 1.0);
            }
            // Where a hull point is down on the ground while the truck moves, it scrapes (game/replay-effects.js).
            if fx_dt > 0.0 {
                self.hull_last.resize(n, Default::default());
                for (i, (pose, t)) in poses.iter().zip(&state.trucks).enumerate() {
                    let slot = self.slot_models.get(i).copied().unwrap_or(0);
                    let (Some(pose), Some(t), Some(model)) = (pose, t, s.trucks.get(slot)) else { continue };
                    let hull = |zone: u32| crate::race_effects::hull_point(pose, model, zone);
                    let ground = |x: f64, z: f64, y: f64| world.floor(s.terrain, s.ground, x, z, y);
                    let contacts = omc_rules::replay_effects::replay_contacts(&hull, &ground, &mut self.hull_last[i], fx_dt);
                    for c in contacts {
                        let Some(at) = hull(c.zone) else { continue };
                        if let Some(fx) = self.effects.as_mut() {
                            fx.hit(i, c.zone, at, c.steps, c.force, t.speed, s.flags, s.terrain);
                        }
                        if let Some(fx) = self.classic.as_mut() {
                            fx.hit(i, c.zone, at, c.steps, c.force, t.speed, s.flags);
                        }
                    }
                }
            }
            if let Some(fx) = self.effects.as_mut() {
                s.renderer.upload_particles(&fx.pool);
                s.renderer.update_film_ruts(&mut fx.ring, weather == 5);
                s.renderer.mark_ice(&fx.ice_strikes, &fx.ice_drags);
            }
            if let Some(fx) = self.classic.as_mut() {
                s.renderer.upload_film_classic(&mut fx.out, &camera);
            }
        }
        let moved: Vec<MovedObject> = state.objects.iter().map(|o| MovedObject { sit_index: o.sit_index, pos: o.pos, matrix: o.matrix }).collect();
        // The keyframed placed models on the world's clock, the top-crush cabs at the film's crush (replay.js
        // `updateTrackWorld`, `world.userData.crush`): no race clock in a replay.
        s.renderer.advance_keyframes(dt, None, state.crush.as_deref());
        let hud = self.hud(dt);
        // Lightning, as in the race (weather-scene.js `update`, `applyLight`); the thunder only while the film plays forward.
        let rng = &mut self.rng;
        let mut random = || {
            *rng ^= *rng << 13;
            *rng ^= *rng >> 7;
            *rng ^= *rng << 17;
            (*rng >> 11) as f64 / (1u64 << 53) as f64
        };
        let (flash, struck) = self.lightning.update(dt, s.weather, &mut random);
        let thunder = struck && self.playing && self.rate > 0.0;
        let (ambient, sun, _) = omc_rules::lightning::weather_light(s.weather, flash);
        let input = FrameInput {
            camera,
            trucks: &trucks,
            moved: &moved,
            start_lights_on: false,
            fog: weather_fog(s.weather, s.sky_average, DRAW_DISTANCE_FT),
            draw_distance_ft: DRAW_DISTANCE_FT,
            time_s: s.time_s,
            light: Light { ambient: ambient as f32, sun: sun as f32, weather: s.weather, flash: flash as f32 },
            backdrops: s.backdrops,
            hud: &hud,
            layer: None,
            race: omc_render::renderer::RaceDraw { lamps: &lamps, contact: &contact, pools: &pools, ground_lit: headlights, ..Default::default() },
        };
        s.renderer.render(&input);
        let positions = poses.iter().map(|p| p.map(|p| p.pos).unwrap_or([0.0; 3])).collect();
        FilmFrame { sounds, passed, camera, dt: film_dt, forward, positions, thunder }
    }

    /// The controls' bar as text: the speed, the time, and a word said a moment ago.
    fn hud(&mut self, dt: f64) -> Hud {
        let mut hud = Hud::default();
        let speed = if self.playing { format!("{} {}x", if self.rate < 0.0 { "<" } else { ">" }, self.rate.abs()) } else { "paused".into() };
        let line = format!("Replay  {speed}  {} / {}", format_race_time(self.clock), format_race_time(self.playback.duration));
        let white = [255, 255, 255, 255];
        hud.texts.push(HudText { text: line, at: [16.0, 14.0], size: 22.0, color: white, anchor: Anchor::BottomLeft });
        if let Some((text, age)) = self.said.as_mut() {
            *age += dt;
            if *age < 2.5 {
                hud.texts.push(HudText { text: text.clone(), at: [0.0, 60.0], size: 22.0, color: [255, 220, 60, 255], anchor: Anchor::TopCentre });
            }
        }
        if self.said.as_ref().is_some_and(|(_, a)| *a >= 2.5) {
            self.said = None;
        }
        // The version mark (ui/watermark.js), as the plain text it is without the HUD's font.
        hud.texts.push(HudText { text: crate::product::watermark(), at: [8.0, 6.0], size: 18.0, color: [255, 255, 255, 178], anchor: Anchor::BottomRight });
        hud
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_a_replay_file() {
        let mut r = ReplayRecorder::new(RecorderConfig { level: "tpark.sit".into(), vehicles: vec![MtmReplayVehicle { truck: "A.TRK".into(), driver: "A".into() }], ..Default::default() });
        for k in 0..120 {
            r.update(k as f64 / 60.0, &[TruckSnap { pos: [k as f64, 0.0, 0.0], ..Default::default() }], &[], &|_| 0, None, None);
        }
        let replay = r.build(None);
        let dir = std::env::temp_dir().join(format!("omc-replay-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tpark.rpl");
        std::fs::write(&path, write_mtm_replay(&replay)).unwrap();
        let back = load_rpl(&path).unwrap();
        assert_eq!(back.records.len(), replay.records.len());
        assert!(load_rpl(&dir.join("missing.rpl")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The replay's sound (replay.js: the trucks' engines and gears rebuilt from the film, the checkpoint and lap cues
/// from the gates), on the voices of `TAG_REPLAY`; the effects are heard only while the film plays forward.
pub struct ReplayAudio {
    trucks: trucks::Trucks,
    effects_on: Option<bool>,
    checkpoint: String,
    lap: String,
}

impl ReplayAudio {
    /// `count` trucks, no player (every truck heard from where it is: the camera is the ear); `cues` the level's
    /// checkpoint and lap sounds (its SOUNDnnn.TXT's), the stock ones in place of any it does not name.
    pub fn new(count: usize, settings: &omc_audio::settings::SoundSettings, cues: (Option<&str>, Option<&str>)) -> ReplayAudio {
        let (checkpoint, lap) = omc_rules::world_sounds::checkpoint_sounds(cues.0, cues.1);
        ReplayAudio { trucks: trucks::Trucks::new(count, settings), effects_on: None, checkpoint, lap }
    }

    /// One frame of film heard: `sounds` and `positions` per truck, the gate the watched truck passed, the ear.
    pub fn hear(&mut self, audio: &mut omc_audio::engine::Audio, f: &FilmFrame) {
        use omc_audio::mixer::{Mixer, PlayOptions, TAG_REPLAY};
        let (sounds, passed, camera, dt, forward, positions) = (&f.sounds, &f.passed, &f.camera, &f.dt, &f.forward, &f.positions);
        if self.effects_on != Some(*forward) {
            self.effects_on = Some(*forward);
            audio.set_effects_paused(!forward);
        }
        if *forward {
            self.trucks.update(audio, *dt, sounds, positions, camera.position);
            let cue = match passed {
                Some(Passed::Lap) => Some(self.lap.clone()),
                Some(Passed::Checkpoint) => Some(self.checkpoint.clone()),
                None => None,
            };
            if let Some(name) = cue {
                audio.play(&name, &PlayOptions::gain(omc_rules::world_sounds::cue_gain(&name)).tag(TAG_REPLAY));
            }
        }
        // The ear is the camera, every frame.
        audio.set_listener(omc_audio::engine::Listener { position: camera.position, forward: camera.forward, up: camera.up });
    }

    /// The replay closed: its voices stop; a paused race's mixer goes back to paused.
    pub fn close(&mut self, audio: &mut omc_audio::engine::Audio, in_race: bool) {
        use omc_audio::mixer::Mixer;
        self.trucks.dispose(audio);
        audio.stop_tag(omc_audio::mixer::TAG_REPLAY);
        audio.set_effects_paused(in_race);
    }
}

/// The trucks' audio of a replay (replay.js `createTruckAudio` with no player): every truck heard from where it is, on
/// `TAG_REPLAY`.
mod trucks {
    use omc_audio::truck::{TruckAudio, TruckAudioOptions, TruckFrame};
    use omc_rules::sound_model::TruckSound;

    pub struct Trucks {
        audio: TruckAudio,
    }

    impl Trucks {
        pub fn new(count: usize, settings: &omc_audio::settings::SoundSettings) -> Trucks {
            let opts = TruckAudioOptions { kooky_horn: settings.kooky_horn, mtm1_sounds: settings.mtm1_sounds, air_calls: settings.air_calls(), tag: omc_audio::mixer::TAG_REPLAY };
            Trucks { audio: TruckAudio::new(count, usize::MAX, opts, 0x5eed_0ff1e) }
        }

        pub fn update(&mut self, audio: &mut omc_audio::engine::Audio, dt: f64, sounds: &[Option<TruckSound>], positions: &[[f64; 3]], listener: [f64; 3]) {
            let frames: Vec<TruckFrame> = sounds.iter().zip(positions).map(|(s, p)| TruckFrame { pos: *p, sound: *s, ..Default::default() }).collect();
            self.audio.update(audio, dt, &frames, listener, None, false);
        }

        pub fn dispose(&mut self, audio: &mut omc_audio::engine::Audio) {
            self.audio.dispose(audio);
        }
    }
}
