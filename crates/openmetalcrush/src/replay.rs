//! Instant replay: the recording during a race and the playback screen, ported from OpenMTM2 `src/ui/screens/replay.js`
//! (and the recorder's side of `src/ui/screens/race.js`: `createReplayRecorder`, `showInstantReplay`). The rules are in
//! `omc_rules::replay` (recorder, playback), `replay_gates`, `replay_sound` and `replay_effects`; the `.rpl` format is
//! OpenPhotex's (`openphotex::mtm::replay`).
//!
//! Recording runs on the simulation thread (`sim_thread`, `SimCommand::Record`): every reply of the session goes into the
//! recorder there, so no tick is lost when a frame skips one of the triple buffer, where race.js records each reply as
//! it reaches the page. `SimCommand::TakeReplay` sends the recording back.
//!
//! The playback is drawn in the race's own scene with the race's cameras (the ten views, on any truck), with the
//! VCR's controls' bar along the bottom (`crate::replay_bar`: To the start, Rewind, Frame back, Play or pause, Frame
//! forward, Fast forward, To the end, Slower, Faster, the position slider, the time and the speed, the Truck and Camera
//! lists, Free camera, Free mouse look, Save, Save to classic MTM2, Close) and its keys as replay.js has them: Space
//! play or pause, `[` and `]` slower and faster (`RATES`), R rewind, F forward, `,` and `.` a frame back and on, Home
//! and End, Tab (Shift+Tab) the next (last) truck, the Camera key (Shift: back) and the number keys for the ten views,
//! B the free camera (ui/fly-controller.js, which takes its own keys first), the Names key, the FPS counter key, the
//! arrows to turn the chase views round the truck and zoom them, Backspace held to look back, Escape back. The mouse:
//! the wheel zooms the outside views, and moving it looks round them (not the RaceCam) with Free mouse look ticked.
//! Save writes the file to the Downloads folder as a browser saves a download (`<level>.rpl`, a number added when the
//! name is taken).
//!
//! Departures, for now: the sound's reading of the picture (which wheels touch the ground and on what, the hull's hard
//! landings, the water) waits for those parts of the race screen; the engines, gears and the checkpoint and lap sounds
//! play.

use crate::sim_thread::SimCommand;
use omc_render::fog::track_fog;
use omc_render::{CameraInput, FrameInput, Hud, Light, MovedObject, Renderer, TruckDraw, TruckPose};
use omc_rules::camera_rig::{CameraRig, CameraWorld, ViewKeys, WatchedTruck};
use omc_rules::cameras::{course_centroid, Straight};
use omc_rules::race_conditions::{append_conditions, parse_conditions, RaceConditions};
use omc_rules::replay::{classic_trucks, ring_replay, MovedBox, Playback, PlayedFrame, RecorderConfig, ReplayRecorder, TruckSnap, FRAME_SECONDS, RATES};

use omc_rules::replay_gates::{Gate, Passed, ReplayGates};
use omc_rules::replay_sound::{ReplayExtras, ReplaySound};
use omc_rules::sound_model::TruckSound;
use omc_sim::session::Advance;
use openphotex::mtm::replay::{parse_mtm_replay_text, write_mtm_replay, MtmReplay, MtmReplayVehicle};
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
    /// The race conditions the recording was made under (`OpenMTM2 conditions` block).
    pub conditions: Option<RaceConditions>,
}

/// A replay loaded from a file.
#[derive(Debug, Clone)]
pub struct ReplayFile {
    pub replay: MtmReplay,
    /// The track of the race it was made in (`CatalogTrack::key`); a .rpl file names the track's file alone.
    pub track: Option<String>,
    pub slot_models: Vec<usize>,
    pub names: Vec<String>,
    /// What the race's extension mode drew (race.js `Object.assign(replay, { extension: extensionDress })`), drawn again
    /// by the replay (replay.js `createExtensionScene(scene, world, replay.extension)`).
    pub extension: Option<serde_json::Value>,
    /// The race's surface models, as indices in its build's boxes (race.js `Object.assign(replay, { surfaceBoxes })`):
    /// a replay made here keeps them, a .rpl file does not carry them.
    pub surface_boxes: Option<Vec<usize>>,
    /// The size a mode raced its trucks at (Tiny trucks; race.js `Object.assign(replay, { truckScale })`); 1 from a file.
    pub truck_scale: f64,
    /// The race conditions saved in the replay's trailing `OpenMTM2 conditions` block, when it has one.
    pub conditions: Option<RaceConditions>,
}

/// The recorder's set-up for a race (race.js `createReplayRecorder`): the SIT's file name in lower case, the weather,
/// each entrant's truck and driver, and the track's box table. `detail_level` is the race's scenery detail level
/// (Options' Detail, or an extension's locked level), as the game's recorder keeps it
/// (`extension?.detailLevel ?? settings.detailLevel ?? 2`): the replay is drawn and built with it.
pub fn race_replay_with_detail(
    sit: &str, weather: i32, detail_level: f64, vehicles: Vec<(String, String)>, table: &omc_assets::track::ReplayTable, checkpoints: &[openphotex_sim::mtm2::Mtm2Checkpoint],
) -> RaceReplay {
    let level = sit.rsplit(['\\', '/']).next().unwrap_or(sit).to_lowercase();
    RaceReplay {
        config: RecorderConfig {
            level,
            weather: weather as f64,
            detail_level,
            vehicles: vehicles.into_iter().map(|(truck, driver)| MtmReplayVehicle { truck, driver }).collect(),
            originals: table.originals.clone(),
            boxes: (!table.boxes.is_empty()).then(|| table.boxes.clone()),
            ..Default::default()
        },
        boxes: table.boxes.clone(),
        gates: checkpoints.iter().map(|c| Gate { position: c.gate.position, size: c.gate.size, matrix: c.gate.matrix }).collect(),
        file: None,
        conditions: None,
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
    if let Some(p) = &adv.parts {
        r.note_parts(adv.time, &p.trucks);
    }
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

/// The text of a replay file, with its `OpenMTM2 conditions` block appended when it has one (classic MTM2
/// reads only the records before it and ignores the trailing block).
pub fn replay_text(replay: &MtmReplay, conditions: Option<&RaceConditions>) -> String {
    let mut text = write_mtm_replay(replay);
    if let Some(c) = conditions {
        append_conditions(&mut text, c);
    }
    text
}

/// A replay file's bytes as the games read them: Windows-1252. Anything outside that encoding is written as `?` so a
/// non-Latin name cannot make the whole replay unsavable.
pub fn replay_bytes(replay: &MtmReplay, conditions: Option<&RaceConditions>) -> Vec<u8> {
    let text = replay_text(replay, conditions);
    if let Ok(bytes) = openphotex::text::encode_windows1252(&text) {
        return bytes;
    }
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        let mut buf = [0u8; 4];
        match openphotex::text::encode_windows1252(ch.encode_utf8(&mut buf)) {
            Ok(bytes) => out.extend(bytes),
            Err(_) => out.push(b'?'),
        }
    }
    out
}

/// A replay's bytes and its conditions block (`None` for a replay saved before the block existed).
pub fn read_replay(bytes: &[u8]) -> Result<(MtmReplay, Option<RaceConditions>), String> {
    let text = openphotex::text::decode_latin1(bytes);
    let replay = parse_mtm_replay_text(&text).ok_or_else(|| "not a replay".to_string())?;
    let conditions = parse_conditions(&text);
    Ok((replay, conditions))
}

/// A `.rpl` file read with its conditions block (replay.js `openReplay`).
pub fn load_rpl_file(path: &Path) -> Result<(MtmReplay, Option<RaceConditions>), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    read_replay(&bytes).map_err(|e| format!("{}: {e}", path.display()))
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
/// `save`), with its conditions block when it has one. Returns the file written.
pub fn save_rpl_with_conditions(replay: &MtmReplay, ring: bool, conditions: Option<&RaceConditions>) -> Result<PathBuf, String> {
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
    std::fs::write(&path, replay_bytes(&out, conditions)).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// What a key or a control did in the replay, for the app to finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyResult {
    Handled,
    /// Escape, Close: back (to the paused race, or out).
    Close,
    /// The FPS counter key: Options' FPS counter on or off, kept.
    Fps,
    /// Free mouse look ticked or not: Options' `replayFreeLook`, kept.
    FreeLook(bool),
    /// The free camera's C key: its scheme, kept as Options' `flyControls`.
    FlyScheme(omc_rules::settings::FlyControls),
}

/// A key as the replay takes it (replay.js `onKey`): its code, Shift, whether it repeats, whether Ctrl, Alt or Cmd is
/// held, and which of the race's bindings it is.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReplayKey<'a> {
    pub code: &'a str,
    pub shift: bool,
    pub repeat: bool,
    pub combination: bool,
    /// The Camera, Names and FPS counter keys (`keyMap.camera`, `keyMap.names`, `keyMap.fps`).
    pub camera: bool,
    pub names: bool,
    pub fps: bool,
}

/// What the replay draws over its picture this frame, handed to the app before the picture is drawn: the controls'
/// bar, the names over the trucks, the caption and the free camera's list of keys.
pub struct ReplayOverlay<'a> {
    pub bar: crate::replay_bar::BarState,
    pub camera: CameraInput,
    pub trucks: Vec<crate::race_hud::HudTruck>,
    pub watched: usize,
    pub view: u32,
    pub flying: bool,
    pub names_mode: u32,
    pub caption: &'a mut omc_rules::hud::caption::Caption,
    pub said: Option<(String, f64)>,
    pub keys: Vec<String>,
    pub bar_height: f64,
}

/// The view a replay starts on (replay.js `viewMode`): the stored view when it is one of the ten, else Chase Far; never
/// the cockpit, Chase Near in its place.
pub fn start_view(stored: u32) -> u32 {
    match omc_rules::cameras::CAMERA_MODES.get(stored as usize).map(|m| m.id).unwrap_or(2) {
        0 => 1,
        v => v,
    }
}

/// The Camera key's views in a replay (replay.js `replayViews`): the game's ten, with the Hood after the cockpit as
/// Community Patch 4 has it.
pub fn replay_views() -> Vec<u32> {
    use omc_rules::cameras::{CAMERA_MODES, HOOD_MODE};
    let mut views: Vec<u32> = CAMERA_MODES.iter().map(|m| m.id).collect();
    views.insert(1, HOOD_MODE.id);
    views
}

/// The world a replay is drawn in, lent each frame by the app.
pub struct ReplayScene<'a> {
    pub renderer: &'a mut Renderer,
    pub terrain: Option<&'a Mtm2Terrain>,
    /// The drawn ground with Smooth terrain (`race_ground`) and each truck model's wheels to seat on it.
    pub ground: Option<&'a crate::race_ground::RaceGround>,
    pub camera_decks: &'a crate::race_ground::CameraDecks,
    pub seats: &'a [crate::race_ground::Seat],
    pub straights: &'a [Straight],
    /// The race's surface models, when the replay was made here and kept them (replay.js `surfaceSight`; a .rpl file
    /// does not carry them): CP4 beta 0.54 hotfix 4's chase cameras.
    pub surfaces: Option<&'a omc_sim::mesh_ground::MeshGround>,
    /// And the flat boxes that make loops (CP4 beta 0.56).
    pub loop_plates: &'a [openphotex_sim::mtm2::SimBox],
    pub weather: i32,
    pub sky_average: [f32; 3],
    /// The track's own haze in Clear weather (`omc_render::fog::track_fog`).
    pub ambience: Option<&'a omc_rules::ambience::Ambience>,
    pub backdrops: bool,
    pub time_s: f64,
    /// The race's truck models, whose bodies the film's damage dents, and their lamps (by model).
    pub trucks: &'a [omc_render::TruckModel],
    pub lamps: &'a [Vec<omc_rules::truck_lights::Lamp>],
    /// Each model's 4x4 Evolution lens groups' glows (`RaceLooks::truck_glows`).
    pub glows: &'a [Vec<(usize, f64)>],
    pub beacons: &'a [Vec<crate::race_looks::BeaconLamp>],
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
    /// Options' Free mouse look (`replayFreeLook`), for the bar's box.
    pub free_look: bool,
    /// The film's top-crush cars (`crushed_cars`), and the mode's dressing their bits are drawn with.
    pub crushed: Option<&'a mut crate::crushed_cars::CrushedScene>,
    pub still: omc_render::extensions::gpu::ExtensionFrame,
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
    /// The top-crush cars' crunches.
    pub crunches: Vec<omc_rules::crush_effects::Crunch>,
}

/// The playback screen (replay.js `mount`).
pub struct ReplayView {
    replay: MtmReplay,
    conditions: Option<RaceConditions>,
    playback: Playback,
    /// The catalogue's .TR2 trucks (`save`).
    tr2_trucks: Vec<omc_rules::catalog::CatalogTruck>,
    slot_models: Vec<usize>,
    names: Vec<String>,
    rig: CameraRig,
    world_ft: f64,
    clock: f64,
    rate: f64,
    playing: bool,
    film_clock: Option<f64>,
    /// The film's clock when its top-crush cars were last drawn.
    crush_clock: f64,
    draw_anchor: Option<[f64; 3]>,
    sound: ReplaySound,
    gates: ReplayGates,
    last_height: Vec<Option<f64>>,
    /// A message for the caption bar said since the last frame (text, seconds), and the replay's own caption
    /// (`createCaption`).
    said: Option<(String, f64)>,
    caption: omc_rules::hud::caption::Caption,
    /// The message table, for the captions.
    strings: std::sync::Arc<omc_rules::strings::Strings>,
    /// Each vehicle's truck as the list names it (`truckTitle`).
    truck_titles: Vec<String>,
    /// The Names key's mode (`namesMode`, the race's at the start).
    names_mode: u32,
    /// The free camera (B; ui/fly-controller.js), and where the camera last was, which it starts from.
    flyer: omc_rules::fly_controller::FlyController,
    last_camera: CameraInput,
    /// The cursor's last place, window pixels, for the free look's movement.
    cursor: Option<(f64, f64)>,
    /// The keys held (replay.js `held`): the arrows and Backspace.
    held: std::collections::HashSet<String>,
    /// The controls' bar's height, points (its `ResizeObserver`).
    pub bar_height: f64,
    /// The bar is hidden (Hide, H).
    bar_hidden: bool,
    /// The film's damage (replay.js `syncDamage`): the codes followed, and the bodies dented.
    damage: crate::truck_damage::SimDamage,
    bodies: crate::truck_damage::BodyDents,
    /// The flags its trucks fly, waving as the film plays on.
    flags: crate::truck_flags::TruckFlags,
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
    /// A new message table (the language changed while it plays): its captions and its free camera's.
    pub fn set_strings(&mut self, strings: std::sync::Arc<omc_rules::strings::Strings>) {
        self.flyer.set_strings((*strings).clone());
        self.strings = strings;
    }

    /// The race conditions the loaded replay carried (so saving it again keeps them).
    pub fn set_conditions(&mut self, conditions: Option<RaceConditions>) {
        self.conditions = conditions;
    }

    /// `slot_models[i]`: the model vehicle i is drawn with; `rig`: the race's cameras as they are; `o` the rest.
    #[allow(clippy::too_many_arguments)]
    pub fn new(replay: MtmReplay, slot_models: Vec<usize>, names: Vec<String>, boxes: &[usize], gates: &[Gate], rig: CameraRig, world_ft: f64, in_race: bool, o: ReplayOptions) -> ReplayView {
        let playback = Playback::new(&replay, (!boxes.is_empty()).then_some(boxes), world_ft);
        let n = playback.vehicle_count;
        let mut rig = rig;
        // The camera starts on the first truck, in the stored view (one of the ten, never the cockpit).
        rig.target = 0;
        rig.view = start_view(o.stored_view);
        rig.replay_turn = 0.0;
        rig.replay_zoom = 1.0;
        // The list names each driver with its truck: the catalogue's name, else the file's without its extension.
        let truck_titles = (0..replay.vehicles.len())
            .map(|i| {
                o.truck_names.get(i).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| {
                    omc_rules::truck_files::truck_stem(&replay.vehicles[i].truck).to_string()
                })
            })
            .collect();
        // replay.js `createFlyController`: the course to follow, the stored scheme, Chase Near's lens; O shows its keys.
        let flyer = omc_rules::fly_controller::FlyController::new(omc_rules::fly_controller::FlyControllerOptions {
            course: o.course,
            course_open: o.course_open,
            scheme: o.fly_controls,
            base_fov: omc_rules::cameras::fov_for(1, omc_rules::cameras::fov_base(o.chase_fov)),
            world_ft,
            own_list_key: false,
            strings: (*o.strings).clone(),
        });
        // A Summit Rumble has no checkpoints: its gates are empty.
        ReplayView {
            replay,
            conditions: None,
            playback,
            tr2_trucks: o.tr2_trucks,
            slot_models,
            names,
            rig,
            world_ft,
            clock: 0.0,
            rate: 1.0,
            playing: true,
            film_clock: None,
            crush_clock: 0.0,
            draw_anchor: None,
            sound: ReplaySound::new(vec![2.75; n]),
            gates: ReplayGates::new(gates.to_vec()),
            last_height: vec![None; n],
            said: None,
            caption: omc_rules::hud::caption::Caption::new(0x5eed_ca97),
            strings: o.strings,
            truck_titles,
            names_mode: o.names_mode,
            flyer,
            last_camera: CameraInput { position: [4096.0, 200.0, 4096.0], forward: [0.0, -0.3, 1.0], up: [0.0, 1.0, 0.0], fov_deg: 60.0 },
            cursor: None,
            held: Default::default(),
            bar_height: 0.0,
            bar_hidden: false,
            damage: crate::truck_damage::SimDamage::new(n, true),
            flags: Default::default(),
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

    /// Rewind (R): the film runs backward at its rate.
    fn rewind(&mut self) {
        self.rate = -self.rate.abs();
        self.playing = true;
    }

    /// Fast forward (F): the film runs forward at its rate.
    fn forward(&mut self) {
        self.rate = self.rate.abs();
        self.playing = true;
    }

    /// The position slider moved to `value` of 1000: the film goes there and stops (`scrub`'s `input`).
    fn seek(&mut self, value: f64) {
        self.clock = value / 1000.0 * self.playback.duration;
        self.playing = false;
    }

    /// A message for the caption bar (`say`), two seconds unless said otherwise.
    fn say(&mut self, text: String, seconds: f64) {
        self.said = Some((text, seconds));
    }

    /// "Chase Far of Mark" (`announceView`).
    fn announce_view(&mut self) {
        let t = &self.strings;
        let view = self.rig.display_name(t);
        let name = self.names.get(self.rig.target).cloned().unwrap_or_default();
        let text = t.t("<<1>> of <<2>>", &[&view, &name]);
        self.say(text, 2.0);
    }

    /// The camera on truck `i` (Tab, the Truck list).
    fn watch(&mut self, i: usize) {
        self.rig.target = i.min(self.playback.vehicle_count.saturating_sub(1));
        self.rig.reset_chase();
        self.announce_view();
    }

    /// The Hood eye of each of the film's trucks (`TruckRender::hood_eye`).
    pub fn set_hood_eyes(&mut self, eyes: Vec<Option<[f64; 3]>>) {
        self.rig.set_hood_eyes(eyes, None);
    }

    /// The camera in view `v` (the Camera key, a number key, the Camera list).
    fn set_view(&mut self, v: u32) {
        self.rig.view = v;
        self.announce_view();
    }

    /// The free camera on or off (`setFlying`): on, it starts where the camera is, looking the same way.
    fn set_flying(&mut self, on: bool) {
        if self.flyer.enabled() == on {
            return;
        }
        if on {
            let (p, f) = (self.last_camera.position, self.last_camera.forward);
            self.flyer.place(p, Some(f[0].atan2(f[2])), Some(f[1].clamp(-1.0, 1.0).asin()));
            self.flyer.set_enabled(true);
            let c = self.flyer.announce();
            self.say(c.text, c.seconds);
        } else {
            self.flyer.set_enabled(false);
            self.rig.reset_view();
            self.announce_view();
        }
    }

    /// Save the whole replay, or (`ring`) only its last 2240 records (`save`).
    fn save(&mut self, ring: bool) {
        // The game knows no .TR2: its replay names each such truck's .TRK (replay.js `classicTrucks`).
        let named = if ring { classic_trucks(self.replay.clone(), &self.tr2_trucks) } else { Some(self.replay.clone()) };
        let Some(replay) = named else {
            let text = self.strings.tr("Not saved: Monster Truck Madness 2 cannot load a .TR2 truck that has no .TRK.");
            self.say(text, 4.0);
            return;
        };
        match save_rpl_with_conditions(&replay, ring, self.conditions.as_ref()) {

            Ok(_) => {
                let text = self.strings.tr("Replay saved");
                self.say(text, 2.0);
            }
            Err(e) => self.say(e, 2.0),
        }
    }

    /// A control of the bar used (`controls`).
    pub fn act(&mut self, a: crate::replay_bar::ReplayAction) -> KeyResult {
        use crate::replay_bar::ReplayAction as A;
        match a {
            A::ToStart => self.clock = 0.0,
            A::Rewind => self.rewind(),
            A::FrameBack => self.step_frame(-1.0),
            A::PlayPause => self.toggle(),
            A::FrameForward => self.step_frame(1.0),
            A::FastForward => self.forward(),
            A::ToEnd => self.clock = self.playback.duration,
            A::Slower => self.set_rate(-1),
            A::Faster => self.set_rate(1),
            A::Seek(v) => self.seek(v),
            A::Truck(i) => self.watch(i),
            A::Camera(v) => self.set_view(v),
            A::FreeCamera => self.set_flying(!self.flyer.enabled()),
            A::FreeLook(on) => {
                if !on {
                    self.rig.look.reset();
                }
                return KeyResult::FreeLook(on);
            }
            A::Save => self.save(false),
            A::SaveClassic => self.save(true),
            A::Hide => self.show_bar(false),
            A::Close => return KeyResult::Close,
        }
        KeyResult::Handled
    }

    /// A key pressed (replay.js `onKey`, after the free camera's own, which it takes first while it flies).
    pub fn on_key(&mut self, k: ReplayKey) -> KeyResult {
        use omc_rules::fly_controller::FlyKeyOutcome as F;
        match self.flyer.key_down(k.code, k.repeat, k.combination) {
            F::Scheme(scheme, c) => {
                self.say(c.text, c.seconds);
                return KeyResult::FlyScheme(scheme);
            }
            F::Following(c) => {
                self.say(c.text, c.seconds);
                return KeyResult::Handled;
            }
            F::Held | F::ListToggled | F::ListKey => return KeyResult::Handled,
            F::Ignored => {}
        }
        self.held.insert(k.code.to_string());
        if k.combination {
            return KeyResult::Handled;
        }
        let shortcut = omc_rules::cameras::mode_for_shortcut(k.code, false).map(|m| m as u32);
        match k.code {
            "KeyB" if !k.repeat => self.set_flying(!self.flyer.enabled()),
            "KeyB" => {}
            "KeyH" if !k.repeat => self.show_bar(self.bar_hidden),
            "KeyH" => {}
            "Escape" => return KeyResult::Close,
            "Space" => self.toggle(),
            "Comma" => self.step_frame(-1.0),
            "Period" => self.step_frame(1.0),
            "BracketLeft" => self.set_rate(-1),
            "BracketRight" => self.set_rate(1),
            "KeyR" => self.rewind(),
            "KeyF" => self.forward(),
            "Home" => self.clock = 0.0,
            "End" => self.clock = self.playback.duration,
            "Tab" => {
                let n = self.playback.vehicle_count.max(1);
                self.watch((self.rig.target + if k.shift { n - 1 } else { 1 }) % n);
            }
            _ if (k.camera || shortcut.is_some()) && !k.repeat => {
                let v = shortcut.unwrap_or_else(|| omc_rules::cameras::next_in_list(self.rig.view, &replay_views(), k.shift));
                self.set_view(v);
            }
            _ if k.names && !k.repeat => self.names_mode = omc_rules::names::next_names_mode(self.names_mode.min(3) as u8) as u32,
            _ if k.fps && !k.repeat => return KeyResult::Fps,
            _ => {}
        }
        KeyResult::Handled
    }

    /// A key let go: the free camera's too.
    pub fn key_up(&mut self, code: &str) {
        self.held.remove(code);
        self.flyer.key_up(code);
    }

    /// The window lost the focus: nothing is held (the free camera's `onBlur`).
    pub fn blur(&mut self) {
        self.held.clear();
        self.flyer.blur();
    }

    /// The mouse moved to `(x, y)` window pixels (replay.js `onLookMove`, the free camera's `onMouseMove`): flying,
    /// the free camera's drag; otherwise, with Free mouse look ticked, it looks round the outside views but the
    /// RaceCam, as Options' Free look and Click to look allow.
    pub fn mouse_move(&mut self, x: f64, y: f64, buttons_held: bool, free_look: bool) {
        if self.flyer.enabled() {
            self.flyer.mouse_move(x, y);
        } else if let Some((lx, ly)) = self.cursor {
            let v = self.rig.view;
            if free_look && v != 0 && v != 4 && omc_rules::camera_look::looks_with(self.rig.look.options, buttons_held) {
                self.rig.look.move_by(x - lx, y - ly);
            }
        }
        self.cursor = Some((x, y));
    }

    /// Apply the global mouse camera option immediately, including a replay already open.
    pub fn set_mouse_camera_enabled(&mut self, enabled: bool) {
        self.rig.look.options.enabled = enabled;
        self.rig.settings.look.enabled = enabled;
        self.cursor = None;
        self.flyer.mouse_up();
        if !enabled {
            self.rig.look.reset();
        }
    }

    /// The cursor left the window.
    pub fn mouse_left(&mut self) {
        self.cursor = None;
    }

    /// A mouse button (0 left) pressed or let go over the picture: the free camera's drag.
    pub fn mouse_button(&mut self, button: u32, pressed: bool) {
        if pressed {
            let (x, y) = self.cursor.unwrap_or_default();
            self.flyer.mouse_down(button, x, y);
        } else {
            self.flyer.mouse_up();
        }
    }

    /// The wheel (`onWheel`): the free camera's zoom while it flies, else the view's zoom (not the cockpit's).
    pub fn wheel(&mut self, delta_y: f64) {
        if self.flyer.wheel(delta_y) {
            return;
        }
        if !self.flyer.enabled() && self.rig.view != 0 && self.rig.view != omc_rules::cameras::HOOD_MODE.id {
            self.rig.look.wheel(self.rig.view, delta_y);
        }
    }

    /// The bar's state this frame.
    fn bar_state(&self, free_look: bool) -> crate::replay_bar::BarState {
        crate::replay_bar::BarState {
            playing: self.playing,
            rate: self.rate,
            clock: self.clock,
            duration: self.playback.duration,
            focus: self.rig.target,
            trucks: self.names.iter().enumerate().map(|(i, n)| format!("{}. {n}, {}", i + 1, self.truck_titles.get(i).map_or("", String::as_str))).collect(),
            view: self.rig.view,
            free_look,
            hidden: self.bar_hidden,
        }
    }

    /// The controls' bar shown, or hidden for a clean picture (replay.js `showControls`; CP4 beta 0.56's Hide, whose
    /// key there, Tab, changes the truck here).
    fn show_bar(&mut self, on: bool) {
        self.bar_hidden = !on;
        if !on {
            let text = self.strings.tr("Press H to show the controls");
            self.say(text, 2.0);
        }
    }

    /// One frame: the film's clock on, the trucks placed, the camera, the picture. `overlay` draws what goes over the
    /// picture (the controls' bar, the names, the caption) before it is drawn. Returns what the sound needs.
    pub fn frame(&mut self, dt: f64, s: ReplayScene, overlay: impl FnOnce(&mut Renderer, &mut Hud, ReplayOverlay<'_>)) -> FilmFrame {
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
        // Arrow keys turn the camera round the truck and zoom it.
        if self.held.contains("ArrowLeft") {
            self.rig.replay_turn -= dt * 1.2;
        }
        if self.held.contains("ArrowRight") {
            self.rig.replay_turn += dt * 1.2;
        }
        if self.held.contains("ArrowUp") {
            self.rig.replay_zoom = (self.rig.replay_zoom / (1.0 + dt * 1.5)).max(0.4);
        }
        if self.held.contains("ArrowDown") {
            self.rig.replay_zoom = (self.rig.replay_zoom * (1.0 + dt * 1.5)).min(6.0);
        }
        let state: PlayedFrame = self.playback.at(self.clock);
        // Damage is replayed from the codes: a zone that appears or worsens is pushed in; going back repairs first.
        self.damage.follow(&state.damage);
        let renderer = &mut *s.renderer;
        let parts: Vec<_> = state.parts.iter().map(|p| Some(*p)).collect();
        self.bodies.update(&self.damage.views, &parts, &self.slot_models, s.trucks, s.lamps, |i, model, body| renderer.set_truck_body(i, model, body));
        let w = self.world_ft;
        let n = state.trucks.len();
        let target = self.rig.target.min(n.saturating_sub(1));
        self.rig.truck_scale = s.seats.first().map_or(1.0, |s| s.scale);
        let mut poses: Vec<Option<TruckPose>> = state
            .trucks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let scale = self.slot_models.get(i).and_then(|&m| s.seats.get(m)).map_or(1.0, |s| s.scale);
                t.map(|t| TruckPose { pos: t.pos, matrix: t.matrix, axles: [(0.0, REST_TRAVEL * scale); 2], steer: t.steer, rear_steer: t.rear_steer, tire_angles: t.tires, scale })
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
            let sight = (s.surfaces.is_some() || !s.loop_plates.is_empty())
                .then_some(|a: [f64; 3], b: [f64; 3]| omc_assets::surface_models::camera_hit(s.surfaces, s.loop_plates, w, a, b));
            let deck = |x, z, ceiling| s.camera_decks.below(x, z, ceiling, s.surfaces);
            let world = CameraWorld {
                deck: Some(&deck),
                height: &drawn_height,
                straights: s.straights,
                centroid: course_centroid(s.straights),
                surfaces: sight.as_ref().map(|f| f as omc_rules::cameras::BlockedFn),
            };
            // The free camera flies instead (`placeCamera`: `flyer.step`, `flyer.apply`), over the bare ground.
            let v = if self.flyer.enabled() {
                let bare = |x: f64, z: f64| s.ground.map_or_else(|| height(x, z), |g| g.ground_at(x, z));
                self.flyer.step(dt, &bare);
                self.flyer.view()
            } else {
                // Backspace held looks back (`mouseLook.setBack`); the View keys are the race's, not the replay's.
                let keys = ViewKeys { look_back: self.held.contains(omc_rules::camera_look::LOOK_BACK_KEY), ..Default::default() };
                self.rig.frame(&wt, keys, 0.0, dt, &world)
            };
            camera = CameraInput { position: v.position, forward: v.forward, up: v.up, fov_deg: v.fov_deg };
            self.last_camera = camera;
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

        // The top-crush cars under the film's trucks (replay.js `crushedCars`): back in the film they are whole again, but
        // for what it says of them, and nothing flies unless it plays forward.
        let mut crunches = Vec::new();
        let mut crush_sparks = Vec::new();
        if let Some(cars) = s.crushed {
            if self.clock < self.crush_clock - 1e-3 {
                cars.reset();
            }
            self.crush_clock = self.clock;
            let trucks = crate::crushed_cars::trucks_of(poses.iter().map(Option::as_ref), &self.slot_models, s.trucks, s.seats);
            let from = poses.get(target).copied().flatten().map(|p| p.pos);
            let floor = |x: f64, z: f64, _y: f64| s.ground.map_or_else(|| s.terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0), |g| g.ground_at(x, z));
            let out = cars.frame(
                &mut *s.renderer,
                &omc_rules::crush_effects::CrushFrame {
                    dt: if jumped { 0.0 } else { film_dt },
                    shares: state.crush.as_deref().unwrap_or(&[]),
                    trucks: &trucks,
                    near: &|p| omc_render::frame::nearest_copy(p, from.unwrap_or(p), w),
                    floor_at: &floor,
                },
                omc_rules::weather::weather_look(s.weather).light,
            );
            (crunches, crush_sparks) = (out.sounds, out.sparks);
            let mut frame = s.still;
            frame.lit.extend_from_slice(&cars.extra.lit);
            frame.sprites.extend_from_slice(&cars.extra.sprites);
            s.renderer.upload_extension_scene(&frame);
        }

        let trucks: Vec<TruckDraw> =
            poses.iter().enumerate().filter_map(|(i, p)| p.map(|pose| TruckDraw { model: self.slot_models.get(i).copied().unwrap_or(0), pose })).collect();
        self.flags.update(poses.iter().enumerate().filter_map(|(i, p)| Some((i, p.as_ref()?))).enumerate().map(|(at, (i, p))| (i, at, p)), &self.slot_models, s.trucks, &self.bodies, camera.position, None, film_dt);
        // The shade under the trucks with Natural light (replay.js `contactShade`), on the drawn ground or the ice.
        let weather = self.replay.weather as i32;
        let ice = s.terrain.and_then(|t| t.water_level_ft).filter(|_| omc_rules::weather::plain_weather(weather) == 5);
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
        let lit = omc_rules::truck_lights::weather_lamps(s.weather);
        let lamp_state = omc_rules::truck_lights::LampState { lamps: omc_rules::truck_lights::lamps_at_start(lit), night: headlights, ..Default::default() };
        // Preserve the replay's original pool geometry, but use the truck's authored headlight colour.
        let pool_trucks: Vec<omc_rules::truck_lights::PoolTruck> = poses
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let p = p.as_ref()?;
                let pool = self.slot_models.get(i).and_then(|m| s.lamps.get(*m)).and_then(|list| omc_rules::truck_lights::headlight_pool(&omc_rules::truck_lights::lamps_left(list, self.bodies.knocks(i))))
                    .map(|h| omc_rules::truck_lights::HeadlightPool { pos: h.pos.map(|v| v * p.scale), ..h });
                Some(omc_rules::truck_lights::PoolTruck { pos: p.pos, heading: p.matrix[2].atan2(p.matrix[8]), lit, own_pool: false, cabin_owner: false, pool, matrix: None })
            })
            .collect();
        let mut pools = crate::race_looks::ground_pools(&pool_trucks, s.rich_lamps.is_some(), s.weather, camera.position);
        let roof_trucks: Vec<_> = poses.iter().enumerate().filter_map(|(i, p)| {
            let pose = p.as_ref()?;
            let list = self.slot_models.get(i).and_then(|m| s.lamps.get(*m))?;
            crate::race_looks::roof_pool_truck(pose, lamp_state.lamps, &omc_rules::truck_lights::lamps_left(list, self.bodies.knocks(i)))
        }).collect();
        pools.extend(crate::race_looks::roof_ground_pools(&roof_trucks, s.rich_lamps.is_some(), s.weather, camera.position));
        // The sparks' light in the dark (tire-effects.js `sparkLight`).
        let spark_pool = self.effects.as_ref().and_then(|fx| fx.spark_light());
        let mut lamps = Vec::new();
        let mut glows = Vec::new();
        let mut beacons = Vec::new();
        for (k, (i, pose)) in poses.iter().enumerate().filter_map(|(i, p)| p.as_ref().map(|p| (i, p))).enumerate() {
            let Some(list) = self.slot_models.get(i).and_then(|m| s.lamps.get(*m)) else { continue };
            lamps.extend(crate::race_looks::truck_lamps(k, list, &lamp_state, self.bodies.knocks(i), self.clock * 1000.0, s.rich_lamps));
            if let Some((rich, b)) = s.rich_lamps.zip(self.slot_models.get(i).and_then(|m| s.beacons.get(*m))).filter(|(_, b)| !b.is_empty()) {
                beacons.extend(crate::race_looks::beacon_pools(pose, list, b, &lamp_state, self.bodies.knocks(i), rich.daylight, self.clock * 1000.0));
            }
            if let Some(g) = self.slot_models.get(i).and_then(|m| s.glows.get(*m)).filter(|g| !g.is_empty()) {
                glows.extend(crate::race_looks::evo_glows(k, pose, list, g, &lamp_state, camera.position, self.clock * 1000.0));
            }
        }
        let beacon_pools = crate::race_looks::nearest_beacon_pools(beacons, camera.position);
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
                        Some(w) if omc_rules::weather::plain_weather(weather) == 5 && w > floor => w,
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
                // A replay's trucks leave hollows in the snow and mark the ice as the race's did (tire-effects.js
                // `pressBody`, `hullOnIce`).
                let drawn = || poses.iter().enumerate().map(|(i, p)| p.as_ref().and_then(|p| s.trucks.get(self.slot_models.get(i).copied().unwrap_or(0)).map(|m| (p, m))));
                fx.press_bodies(drawn(), fx_dt, s.flags.tracks, s.terrain);
                fx.hulls_on_ice(drawn(), fx_dt, s.terrain);
            }
            if let Some(fx) = self.classic.as_mut() {
                fx.frame(fx_dt, &trucks, s.flags, s.terrain, camera.position, 1.0);
            }
            for c in &crush_sparks {
                if let Some(fx) = self.effects.as_mut() {
                    fx.touch(c.truck, c.pos, c.steps, c.force, c.speed, s.flags, true, s.terrain, &|_, _| None);
                }
                if let Some(fx) = self.classic.as_mut() {
                    fx.touch(c.truck, c.pos, c.steps, c.force, c.speed, s.flags, true);
                }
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
                s.renderer.update_film_ruts(&mut fx.ring, omc_rules::weather::plain_weather(weather) == 5, camera.position, fx_dt);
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
        // What is drawn over the picture: the app's (the bar in its egui pass, the names, the caption, the mark).
        let mut hud = Hud::default();
        let hud_trucks: Vec<crate::race_hud::HudTruck> = poses
            .iter()
            .enumerate()
            .map(|(i, p)| crate::race_hud::HudTruck {
                pos: p.map_or([0.0; 3], |p| p.pos),
                heading: p.map_or(0.0, |p| p.matrix[2].atan2(p.matrix[8])),
                truck_name: self.truck_titles.get(i).cloned().unwrap_or_default(),
                driver: self.names.get(i).cloned().unwrap_or_default(),
                hidden: p.is_none(),
            })
            .collect();
        let flying = self.flyer.enabled();
        let keys = if flying && self.flyer.list_shown() { std::iter::once(self.flyer.list_title()).chain(self.flyer.key_lines()).collect() } else { Vec::new() };
        let bar = self.bar_state(s.free_look);
        let said = self.said.take();
        overlay(
            &mut *s.renderer,
            &mut hud,
            ReplayOverlay { bar, camera, trucks: hud_trucks, watched: target, view: self.rig.view, flying, names_mode: self.names_mode, caption: &mut self.caption, said, keys, bar_height: self.bar_height },
        );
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
            fog: track_fog(s.weather, s.sky_average, DRAW_DISTANCE_FT, s.ambience),
            draw_distance_ft: DRAW_DISTANCE_FT,
            time_s: s.time_s,
            light: Light { ambient: ambient as f32, sun: sun as f32, weather: s.weather, flash: flash as f32 },
            backdrops: s.backdrops,
            hud: &hud,
            layer: None,
            race: omc_render::renderer::RaceDraw { lamps: &lamps, lamp_glows: &glows, contact: &contact, pools: &pools, beacon_pools: &beacon_pools, spark_pool, ground_lit: headlights, flags: &self.flags.sheets, ..Default::default() },
        };
        s.renderer.render(&input);
        let positions = poses.iter().map(|p| p.map(|p| p.pos).unwrap_or([0.0; 3])).collect();
        FilmFrame { sounds, passed, camera, dt: film_dt, forward, positions, thunder, crunches }
    }

    /// The view announced as the replay opens (replay.js's last step, `announceView()`).
    pub fn opened(&mut self) {
        self.announce_view();
    }
}

/// What a replay takes from the race and the options beside the film (replay.js's `context`, `params`).
#[derive(Clone)]
pub struct ReplayOptions {
    /// Options' stored view (`settings.view`), the view it starts on (`start_view`).
    pub stored_view: u32,
    /// The Names key's mode to start with (the race's `namesMode`; 0 from the menus).
    pub names_mode: u32,
    /// Each vehicle's truck name from the catalogue, by vehicle.
    pub truck_names: Vec<String>,
    /// The catalogue's .TR2 trucks, for the replay saved for the game.
    pub tr2_trucks: Vec<omc_rules::catalog::CatalogTruck>,
    /// The free camera's course, its scheme and the lens (`fovBase`'s option).
    pub course: Vec<Straight>,
    pub course_open: bool,
    pub fly_controls: omc_rules::settings::FlyControls,
    pub chase_fov: Option<f64>,
    pub strings: std::sync::Arc<omc_rules::strings::Strings>,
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
        let (back, _) = load_rpl_file(&path).unwrap();
        assert_eq!(back.records.len(), replay.records.len());
        assert!(load_rpl_file(&dir.join("missing.rpl")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_replay_file_keeps_non_ascii_names_in_windows_1252() {
        let mut r = ReplayRecorder::new(RecorderConfig { level: "tpark.sit".into(), vehicles: vec![MtmReplayVehicle { truck: "BIGFOOT.TRK".into(), driver: "José 😀".into() }], ..Default::default() });
        r.update(0.0, &[TruckSnap::default()], &[], &|_| 0, None, None);
        let replay = r.build(None);
        let bytes = replay_bytes(&replay, None);
        assert!(bytes.windows(4).any(|w| w == b"Jos\xe9"), "the name is encoded as Windows-1252");
        assert!(!bytes.windows(2).any(|w| w == [0xc3, 0xa9]), "not UTF-8");
        let dir = std::env::temp_dir().join(format!("omc-replay-latin1-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tpark.rpl");
        std::fs::write(&path, &bytes).unwrap();
        let (back, _) = load_rpl_file(&path).unwrap();
        assert_eq!(back.vehicles[0].driver, "José ?");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A ten-second film of two trucks, in its view.
    fn view() -> ReplayView {
        let vehicles = vec![MtmReplayVehicle { truck: "BIGFOOT.TRK".into(), driver: "Mark".into() }, MtmReplayVehicle { truck: "GRAVE.TRK".into(), driver: "Ann".into() }];
        let mut r = ReplayRecorder::new(RecorderConfig { level: "tpark.sit".into(), vehicles, ..Default::default() });
        for k in 0..=600 {
            let snap = |x: f64| TruckSnap { pos: [x + k as f64 * 0.1, 0.0, 0.0], ..Default::default() };
            r.update(k as f64 / 60.0, &[snap(100.0), snap(200.0)], &[], &|_| 0, None, None);
        }
        let replay = r.build(None);
        let o = ReplayOptions {
            stored_view: 2,
            names_mode: 0,
            truck_names: vec!["Bigfoot".into(), String::new()],
            tr2_trucks: Vec::new(),
            course: Vec::new(),
            course_open: false,
            fly_controls: omc_rules::settings::FlyControls::Traxx,
            chase_fov: None,
            strings: Default::default(),
        };
        let rig = CameraRig::new(Default::default(), Some(14));
        ReplayView::new(replay, vec![0, 1], vec!["Mark".into(), "Ann".into()], &[], &[], rig, 8192.0, true, o)
    }

    fn key(code: &str) -> ReplayKey<'_> {
        ReplayKey { code, ..Default::default() }
    }

    #[test]
    fn it_starts_on_one_of_the_ten_views_never_the_cockpit() {
        assert_eq!(start_view(0), 1);
        assert_eq!(start_view(5), 5);
        assert_eq!(start_view(14), 2, "a view past the ten starts on Chase Far");
        let v = view();
        assert_eq!(v.rig.view, 2);
        assert_eq!(v.bar_state(false).trucks, ["1. Mark, Bigfoot", "2. Ann, GRAVE"]);
    }

    #[test]
    fn hide_and_h_put_the_bar_away_and_h_brings_it_back() {
        let mut v = view();
        assert!(!v.bar_state(false).hidden);
        v.act(crate::replay_bar::ReplayAction::Hide);
        assert!(v.bar_state(false).hidden && v.said.is_some());
        v.on_key(key("KeyH"));
        assert!(!v.bar_state(false).hidden);
        v.on_key(key("KeyH"));
        assert!(v.bar_state(false).hidden);
    }

    #[test]
    fn the_vcr_plays_pauses_steps_and_changes_speed_as_replay_js_does() {
        use crate::replay_bar::ReplayAction as A;
        let mut v = view();
        let d = v.playback.duration;
        assert!(d > 9.0);
        assert!(v.playing && v.rate == 1.0);
        v.act(A::PlayPause);
        assert!(!v.playing);
        // At the end, Play starts it again from the start.
        v.act(A::ToEnd);
        assert_eq!(v.clock, d);
        v.act(A::PlayPause);
        assert!(v.playing && v.clock == 0.0);
        // Faster and Slower step through the rates and stop at either end; the way is kept.
        v.act(A::Faster);
        assert_eq!(v.rate, RATES[RATES.iter().position(|r| *r == 1.0).unwrap() + 1]);
        for _ in 0..20 {
            v.act(A::Faster);
        }
        assert_eq!(v.rate, *RATES.last().unwrap());
        v.act(A::Rewind);
        assert!(v.playing && v.rate == -RATES.last().unwrap());
        for _ in 0..20 {
            v.act(A::Slower);
        }
        assert_eq!(v.rate, -RATES[0]);
        v.act(A::FastForward);
        assert_eq!(v.rate, RATES[0]);
        // A frame step pauses on the game's frames.
        v.clock = 1.3;
        v.act(A::FrameForward);
        assert!(!v.playing);
        assert!(((v.clock / FRAME_SECONDS).round() * FRAME_SECONDS - v.clock).abs() < 1e-9);
        let at = v.clock;
        v.act(A::FrameBack);
        assert!((at - v.clock - FRAME_SECONDS).abs() < 1e-9);
        v.act(A::ToStart);
        v.act(A::FrameBack);
        assert_eq!(v.clock, 0.0, "not before the start");
        // The slider takes the film to its share and stops it.
        v.playing = true;
        v.act(A::Seek(500.0));
        assert!(!v.playing && (v.clock - d / 2.0).abs() < 1e-9);
        assert_eq!(v.act(A::Close), KeyResult::Close);
    }

    #[test]
    fn the_keys_are_replay_js_keys() {
        let mut v = view();
        assert_eq!(v.on_key(key("Space")), KeyResult::Handled);
        assert!(!v.playing);
        v.on_key(key("KeyR"));
        assert!(v.playing && v.rate < 0.0);
        v.on_key(key("KeyF"));
        assert!(v.rate > 0.0);
        v.on_key(key("BracketRight"));
        assert!(v.rate > 1.0);
        v.on_key(key("BracketLeft"));
        assert_eq!(v.rate, 1.0);
        v.on_key(key("End"));
        assert_eq!(v.clock, v.playback.duration);
        v.on_key(key("Home"));
        assert_eq!(v.clock, 0.0);
        v.on_key(key("Period"));
        assert_eq!(v.clock, FRAME_SECONDS);
        v.on_key(key("Comma"));
        assert_eq!(v.clock, 0.0);
        // Tab watches the next truck, Shift+Tab the one before, and the caption names the view and the driver.
        v.on_key(key("Tab"));
        assert_eq!(v.rig.target, 1);
        assert_eq!(v.said.take().unwrap().0, "Chase Far (MTM2) of Ann");
        v.on_key(ReplayKey { shift: true, ..key("Tab") });
        assert_eq!(v.rig.target, 0);
        // The Camera key steps round the ten, Shift back; a number key picks one (0 the tenth).
        v.on_key(ReplayKey { camera: true, ..key("KeyC") });
        assert_eq!(v.rig.view, 3);
        v.on_key(ReplayKey { camera: true, shift: true, ..key("KeyC") });
        assert_eq!(v.rig.view, 2);
        v.on_key(key("Digit0"));
        assert_eq!(v.rig.view, 9);
        v.on_key(ReplayKey { camera: true, ..key("KeyC") });
        assert_eq!(v.rig.view, 0);
        v.on_key(ReplayKey { camera: true, repeat: true, ..key("KeyC") });
        assert_eq!(v.rig.view, 0, "a held key steps once");
        v.on_key(ReplayKey { camera: true, ..key("KeyC") });
        assert_eq!(v.rig.view, omc_rules::cameras::HOOD_MODE.id, "the Hood after the cockpit");
        v.on_key(ReplayKey { camera: true, ..key("KeyC") });
        assert_eq!(v.rig.view, 1);
        v.on_key(key("Digit1"));
        assert_eq!(v.rig.view, 0);
        // Names, the FPS counter, and nothing with Ctrl, Alt or Cmd; S is no key of the replay's.
        v.on_key(ReplayKey { names: true, ..key("KeyN") });
        assert_eq!(v.names_mode, 1);
        assert_eq!(v.on_key(ReplayKey { fps: true, ..key("F9") }), KeyResult::Fps);
        let clock = v.clock;
        v.on_key(ReplayKey { combination: true, ..key("End") });
        assert_eq!(v.clock, clock);
        v.said = None;
        v.on_key(key("KeyS"));
        assert!(v.said.is_none());
        assert_eq!(v.on_key(key("Escape")), KeyResult::Close);
    }

    #[test]
    fn b_flies_the_camera_free_from_where_it_was_and_back() {
        let mut v = view();
        v.last_camera.position = [10.0, 20.0, 30.0];
        v.on_key(key("KeyB"));
        assert!(v.flyer.enabled());
        assert_eq!(v.flyer.view().position, [10.0, 20.0, 30.0]);
        v.on_key(ReplayKey { repeat: true, ..key("KeyB") });
        assert!(v.flyer.enabled(), "a held B does not put it away");
        v.act(crate::replay_bar::ReplayAction::FreeCamera);
        assert!(!v.flyer.enabled());
        assert_eq!(v.said.take().unwrap().0, "Chase Far (MTM2) of Mark");
    }

    #[test]
    fn the_mouse_looks_only_with_free_mouse_look_and_the_wheel_zooms() {
        let mut v = view();
        v.mouse_move(100.0, 100.0, false, false);
        v.mouse_move(200.0, 100.0, false, false);
        assert_eq!(v.rig.look.yaw(), 0.0, "off unless ticked");
        v.mouse_move(300.0, 100.0, false, true);
        assert!(v.rig.look.yaw() != 0.0);
        assert_eq!(v.act(crate::replay_bar::ReplayAction::FreeLook(false)), KeyResult::FreeLook(false));
        assert_eq!(v.rig.look.yaw(), 0.0, "unticked, the look goes back");
        // Not the RaceCam.
        v.rig.view = 4;
        v.mouse_move(400.0, 100.0, false, true);
        assert_eq!(v.rig.look.yaw(), 0.0);
        v.rig.view = 2;
        let before = v.rig.look.zoom(2);
        v.wheel(100.0);
        assert!(v.rig.look.zoom(2) != before);
        v.rig.view = 0;
        let cockpit = v.rig.look.zoom(0);
        v.wheel(100.0);
        assert_eq!(v.rig.look.zoom(0), cockpit, "the cockpit does not zoom");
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
    /// checkpoint and lap sounds (its SOUNDnnn.TXT's), the stock ones in place of any it does not name; `engines` the
    /// trucks' own engine sounds.
    pub fn new(count: usize, settings: &omc_audio::settings::SoundSettings, cues: (Option<&str>, Option<&str>), engines: Vec<Option<omc_rules::sound_model::EngineSounds>>) -> ReplayAudio {
        let (checkpoint, lap) = omc_rules::world_sounds::checkpoint_sounds(cues.0, cues.1);
        ReplayAudio { trucks: trucks::Trucks::new(count, settings, engines), effects_on: None, checkpoint, lap }
    }

    /// One frame of film heard: `sounds` and `positions` per truck, the gate the watched truck passed, the ear.
    /// `own_sounds`: Options' "Trucks' own engine sounds".
    pub fn hear(&mut self, audio: &mut omc_audio::engine::Audio, f: &FilmFrame, own_sounds: bool) {
        use omc_audio::mixer::{Mixer, PlayOptions, TAG_REPLAY};
        let (sounds, passed, camera, dt, forward, positions) = (&f.sounds, &f.passed, &f.camera, &f.dt, &f.forward, &f.positions);
        if self.effects_on != Some(*forward) {
            self.effects_on = Some(*forward);
            audio.set_effects_paused(!forward);
        }
        if *forward {
            self.trucks.update(audio, *dt, sounds, positions, camera.position, own_sounds);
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
    use omc_rules::sound_model::{EngineSounds, TruckSound};

    pub struct Trucks {
        audio: TruckAudio,
    }

    impl Trucks {
        pub fn new(count: usize, settings: &omc_audio::settings::SoundSettings, engines: Vec<Option<EngineSounds>>) -> Trucks {
            let opts = TruckAudioOptions { kooky_horn: settings.kooky_horn, mtm1_sounds: settings.mtm1_sounds, air_calls: settings.air_calls(), tag: omc_audio::mixer::TAG_REPLAY };
            Trucks { audio: TruckAudio::new(count, usize::MAX, opts, 0x5eed_0ff1e).with_engine_sounds(engines) }
        }

        pub fn update(&mut self, audio: &mut omc_audio::engine::Audio, dt: f64, sounds: &[Option<TruckSound>], positions: &[[f64; 3]], listener: [f64; 3], own_sounds: bool) {
            self.audio.set_own_sounds(audio, own_sounds);
            let frames: Vec<TruckFrame> = sounds.iter().zip(positions).map(|(s, p)| TruckFrame { pos: *p, sound: *s, ..Default::default() }).collect();
            self.audio.update(audio, dt, &frames, listener, None, false);
        }

        pub fn dispose(&mut self, audio: &mut omc_audio::engine::Audio) {
            self.audio.dispose(audio);
        }
    }
}
