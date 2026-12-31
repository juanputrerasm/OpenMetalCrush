//! When the announcer speaks, ported from OpenMTM2 `src/game/commentary-events.js` (MONSTER_EXE_ANALYSIS.md 12,
//! "Commentary (Trucksfx.c)"). Each frame the race screen hands over what the simulation reports; this turns changes
//! in it into the game's triggers (`commentary::Trigger`), which go to the queue. As in the game, a trigger is made
//! only for the player's truck and the truck the camera follows (`watched`); `ctx.camera` says the watched truck is
//! in it.
//!
//! Drivers are numbered from 1 in the entrants' order, the player first. The game's own tests read some figures the
//! simulation does not report; the port reads them from what it has:
//! - a hard hull contact on the roof (roll): the truck going over, its up axis below level, at speed;
//! - one on the two tail points alone (wheelie): the nose pitched up past `WHEELIE_PITCH` with the front wheels off;
//! - the far side of the line (edge) and two trucks ahead at once (lead) are not told apart from a pass.
//!
//! With `cp3`, Community Patch 3's calls are made too (docs/CP3_EXE_ANALYSIS.md 4). Pure: builds for wasm32.

use crate::commentary::{PhraseCtx, Rand, Trigger};
use std::collections::HashMap;

/// All four wheels this far over the ground: in the air (0x4262e0).
pub const AIR_FT: f64 = 30.0;
/// The passing lines that need the camera's truck in them also need the two trucks this close, feet.
pub const CLOSE_FT: f64 = 60.0;
/// A collision between trucks this hard (the pair's force) is a clash.
pub const CLASH_FORCE: f64 = 2500.0;
/// Going over at this speed or more (ft/s) is a roll; the nose this far up (its forward axis's y) is a wheelie.
pub const ROLL_SPEED: f64 = 20.0;
pub const WHEELIE_PITCH: f64 = 0.6;
const FROZEN: i32 = 8;
const SNOW: i32 = 9;
/// The dark weathers, where a truck without its lamps is in stealth mode (0x41bbd0).
pub const DARK_WEATHERS: [i32; 2] = [7, 8];
/// CP3: the weathers with an intro of their own.
pub const CP3_INTRO_WEATHERS: [i32; 5] = [2, 3, 5, 7, 8];
const SNOW_WEATHER: i32 = 5;
/// CP3: a holding call every this many points scored on top of the Summit.
pub const CP3_SUMMIT_HOLD_POINTS: u32 = 10;
/// CP3's drag countdowns: said this far into the 30 s prestage and stage phases.
pub const CP3_DRAG_CALLS_S: [f64; 2] = [10.0, 20.0];
const DRAG_PHASE_S: f64 = 30.0;
const LAMP_PRESTAGE: i32 = 1;
const LAMP_STAGE: i32 = 2;

/// CP3: the box types its hit calls name (a post: road signs; a barricade; a train), each one's least gap, s.
pub fn cp3_hit_call(box_type: i32) -> Option<(&'static str, f64)> {
    match box_type {
        1 => Some(("sign", 40.0)),
        2 => Some(("barricade", 60.0)),
        10 => Some(("train", 0.0)),
        _ => None,
    }
}

/// CP3's race intro (docs/CP3_EXE_ANALYSIS.md 4.3).
pub fn cp3_intro_group(summit: bool, sit: &str, weather: i32, random: &mut dyn FnMut() -> f64) -> &'static str {
    if summit {
        return "introSummit";
    }
    let mut coin = || (random() * 2.0).floor() == 1.0;
    let file = sit.rsplit(['\\', '/']).next().unwrap_or("");
    if file.eq_ignore_ascii_case("snake.sit") && coin() {
        return "introSnake";
    }
    if (CP3_INTRO_WEATHERS.contains(&crate::weather::plain_weather(weather)) || CP3_INTRO_WEATHERS.contains(&crate::weather::dark_of(weather))) && coin() {
        if DARK_WEATHERS.contains(&crate::weather::dark_of(weather)) && coin() {
            return "introNight";
        }
        if crate::weather::plain_weather(weather) == SNOW_WEATHER && coin() {
            return "introSnow";
        }
        return "introFog";
    }
    "introRace"
}

/// A tire as the watcher reads it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WatchTire {
    pub on_ground: bool,
    /// The surface value (type * 100 + ...).
    pub surface: i32,
}

/// A truck's sound frame as the watcher reads it (the sim's `Sound`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WatchSound {
    /// Wheels off the ground, 0..4.
    pub airborne: usize,
    /// The body's height over the ground, feet.
    pub clearance: f64,
    /// The pair force with another truck since the last frame.
    pub collide: f64,
    /// The SIT index of the object hit since the last frame.
    pub hit: Option<i64>,
    pub heli: bool,
    pub speed: f64,
    pub tires: Vec<WatchTire>,
}

/// A truck in the frame.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WatchTruck {
    /// Where it is drawn, game feet.
    pub pos: [f64; 3],
    /// Its up axis's y (`matrix[4]`).
    pub up: f64,
    /// Its forward axis's y (`matrix[5]`).
    pub forward_y: f64,
    pub sound: WatchSound,
}

/// A truck's place in the race.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WatchRaceTruck {
    pub place: Option<i32>,
    pub finished: bool,
    pub missed: bool,
    pub checkpoint: i32,
    pub laps: i32,
    /// Summit Rumble points.
    pub score: f64,
    /// Drag: "red light", "reversing", "timeout", "out of lane", ... and the line crossed ("edge" or "centre").
    pub dq: Option<String>,
    pub dq_line: Option<String>,
    /// Drag: the reaction time once off the line.
    pub reaction: Option<f64>,
}

/// A drag pass as the watcher reads it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WatchDrag {
    /// "prestage", "stage", "go", ...
    pub phase: String,
    pub phase_time: f64,
    pub lamps: Vec<i32>,
}

/// The race as the watcher reads it (`race`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WatchRace {
    pub started: bool,
    /// The race's laps.
    pub laps: i32,
    pub trucks: Vec<Option<WatchRaceTruck>>,
    /// The Summit Rumble's states (0 off, 1 on the summit, 2 on top), one a truck.
    pub summit_states: Option<Vec<i32>>,
    pub drag: Option<WatchDrag>,
}

/// One frame for the watcher.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WatchFrame {
    /// Seconds, any clock.
    pub now: f64,
    /// The truck the camera follows.
    pub watched: Option<usize>,
    /// The BlimpCam is on.
    pub blimp: bool,
    pub weather: i32,
    /// Each truck's lamps (0 off, 2 lit).
    pub lamps: Vec<i32>,
    /// The level's checkpoint count.
    pub checkpoints: usize,
    pub race: Option<WatchRace>,
    pub trucks: Vec<Option<WatchTruck>>,
}

#[derive(Debug, Clone, Default)]
struct Memory {
    place: Option<i32>,
    ahead: Option<usize>,
    ground: Option<&'static str>,
    air: bool,
    over: bool,
    wheelie: bool,
    heli: bool,
    missed: bool,
    finished: bool,
    stealth: bool,
    clash_at: f64,
    laps: Option<i32>,
    hit: Option<i64>,
    summit_state: Option<i32>,
    summit_score: f64,
    held: u32,
    lamps: i32,
    dq: Option<String>,
    countdowns: usize,
}

/// The watcher's options (`createCommentaryWatcher`).
#[derive(Debug, Clone, Default)]
pub struct WatcherOptions {
    pub player: usize,
    pub summit: bool,
    pub drag: bool,
    pub cp3: bool,
    /// The track's SIT file (CP3's Snake Canyon intro).
    pub sit: String,
    /// A drag weekend (its heat winner's line).
    pub weekend: bool,
    /// Each collision box's model name (a cow) and box type, by SIT index.
    pub hit_models: HashMap<i64, String>,
    pub hit_types: HashMap<i64, i32>,
}

/// The watcher (`createCommentaryWatcher`).
pub struct CommentaryWatcher {
    o: WatcherOptions,
    random: Rand,
    intro: bool,
    go: bool,
    blimp_before: bool,
    was: Vec<Memory>,
    hit_at: HashMap<&'static str, f64>,
    summit_leader: Option<usize>,
    drag_phase: Option<String>,
    jump_told: bool,
    winner_told: bool,
}

fn type_of(surface: i32) -> i32 {
    surface / 100
}

fn flat(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

fn new_memory() -> Memory {
    Memory { clash_at: -1e9, ..Default::default() }
}

struct Out {
    watched: usize,
    list: Vec<Trigger>,
}

impl Out {
    fn say(&mut self, group: &'static str, args: &[usize], mut ctx: PhraseCtx, camera: Option<bool>) {
        ctx.camera = camera.unwrap_or_else(|| args.contains(&self.watched));
        self.list.push(Trigger { group, args: args.iter().map(|i| i + 1).collect(), ctx });
    }
    fn plain(&mut self, group: &'static str, args: &[usize]) {
        self.say(group, args, PhraseCtx::default(), None);
    }
}

impl CommentaryWatcher {
    pub fn new(o: WatcherOptions, random: Rand) -> CommentaryWatcher {
        CommentaryWatcher { o, random, intro: false, go: false, blimp_before: false, was: Vec::new(), hit_at: HashMap::new(), summit_leader: None, drag_phase: None, jump_told: false, winner_told: false }
    }

    fn memory(&mut self, i: usize) -> &mut Memory {
        while self.was.len() <= i {
            self.was.push(new_memory());
        }
        &mut self.was[i]
    }

    /// CP3's drag calls: staging, the countdowns, the red light, the jump, the disqualifications and the winner.
    fn drag_calls(&mut self, frame: &WatchFrame, race: &WatchRace, out: &mut Out) {
        let Some(d) = &race.drag else { return };
        if self.drag_phase.as_deref() != Some(d.phase.as_str()) {
            self.drag_phase = Some(d.phase.clone());
            for m in &mut self.was {
                m.countdowns = 0;
            }
        }
        for (i, rt) in race.trucks.iter().enumerate() {
            let Some(rt) = rt else { continue };
            if frame.trucks.get(i).is_none_or(|t| t.is_none()) {
                continue;
            }
            let lamps = d.lamps.get(i).copied().unwrap_or(0);
            let m = self.memory(i);
            let mut said: Vec<(&'static str, Vec<(usize, i64)>)> = Vec::new();
            if lamps & LAMP_PRESTAGE != 0 && m.lamps & LAMP_PRESTAGE == 0 && lamps & LAMP_STAGE == 0 {
                said.push(("dragPrestaged", vec![]));
            }
            if lamps & LAMP_STAGE != 0 && m.lamps & LAMP_STAGE == 0 {
                said.push(("dragStaged", vec![]));
            }
            m.lamps = lamps;
            let waiting = match d.phase.as_str() {
                "prestage" => lamps & LAMP_PRESTAGE == 0,
                "stage" => lamps & LAMP_STAGE == 0,
                _ => false,
            };
            if let Some(&due) = CP3_DRAG_CALLS_S.get(m.countdowns) {
                if waiting && rt.dq.is_none() && d.phase_time >= due {
                    m.countdowns += 1;
                    said.push((if d.phase == "prestage" { "dragPrestageTime" } else { "dragStageTime" }, vec![(2, (DRAG_PHASE_S - due) as i64)]));
                }
            }
            if rt.dq.is_some() && rt.dq != m.dq {
                let group = match rt.dq.as_deref() {
                    Some("red light") => Some("dragRedLight"),
                    Some("reversing") => Some("dragReversing"),
                    Some("timeout") => Some("dragTimeLimit"),
                    Some("out of lane") => Some(if rt.dq_line.as_deref() == Some("edge") { "dragOutsideEdge" } else { "dragCentreLine" }),
                    _ => None,
                };
                if let Some(g) = group {
                    said.push((g, vec![]));
                }
            }
            m.dq = rt.dq.clone();
            for (g, numbers) in said {
                out.say(g, &[i], PhraseCtx { numbers, ..Default::default() }, None);
            }
        }
        // The jump: once both trucks are off the line, the quicker one has it on the other.
        let off: Vec<(usize, f64)> = race
            .trucks
            .iter()
            .enumerate()
            .filter_map(|(i, rt)| rt.as_ref().and_then(|rt| rt.reaction.filter(|r| r.is_finite() && rt.dq.is_none()).map(|r| (i, r))))
            .collect();
        if !self.jump_told && off.len() == 2 {
            self.jump_told = true;
            let (a, b) = if off[0].1 <= off[1].1 { (off[0].0, off[1].0) } else { (off[1].0, off[0].0) };
            out.plain("dragJump", &[a, b]);
        }
        let won = race.trucks.iter().position(|rt| rt.as_ref().is_some_and(|rt| rt.finished && rt.place == Some(1) && rt.dq.is_none()));
        if let (false, Some(w)) = (self.winner_told, won) {
            self.winner_told = true;
            out.plain(if self.o.weekend { "dragHeatWinner" } else { "finishWinner" }, &[w]);
        }
    }

    /// CP3's Summit Rumble calls (docs/CP3_EXE_ANALYSIS.md 4.4), for every truck.
    fn summit_calls(&mut self, race: &WatchRace, out: &mut Out) {
        let Some(states) = &race.summit_states else { return };
        for (i, rt) in race.trucks.iter().enumerate() {
            let Some(rt) = rt else { continue };
            let state = states.get(i).copied().unwrap_or(0);
            let score = rt.score;
            let m = self.memory(i);
            let mut said = None;
            if let Some(was) = m.summit_state {
                if state == 2 && score > m.summit_score {
                    m.held += 1;
                    if m.held.is_multiple_of(CP3_SUMMIT_HOLD_POINTS) {
                        said = Some("summitHold");
                    }
                }
                if state == 0 && was != 0 && score < m.summit_score {
                    said = Some("summitKnocked");
                } else if state == 1 && was == 2 {
                    said = Some("summitOut");
                }
            }
            m.summit_state = Some(state);
            m.summit_score = score;
            if let Some(g) = said {
                out.plain(g, &[i]);
            }
        }
        let mut best = None;
        let mut top = 0.0;
        for (i, rt) in race.trucks.iter().enumerate() {
            if let Some(rt) = rt {
                if rt.score > top {
                    top = rt.score;
                    best = Some(i);
                }
            }
        }
        match best {
            None => self.summit_leader = None,
            Some(b) if Some(b) != self.summit_leader => {
                self.summit_leader = Some(b);
                out.plain("summitLeader", &[b]);
            }
            _ => {}
        }
    }

    /// This frame's triggers.
    pub fn update(&mut self, frame: &WatchFrame) -> Vec<Trigger> {
        let player = self.o.player;
        let (Some(race), Some(Some(_))) = (&frame.race, frame.trucks.get(player)) else { return Vec::new() };
        if self.o.drag && !self.o.cp3 {
            return Vec::new();
        }
        let trucks = &frame.trucks;
        let watched = frame.watched.unwrap_or(player);
        let mut out = Out { watched, list: Vec::new() };
        let mut told = vec![player];
        if watched != player {
            told.push(watched);
        }
        told.retain(|&i| trucks.get(i).is_some_and(|t| t.is_some()));

        if self.o.drag {
            if race.started && !self.go {
                self.go = true;
                out.plain("go", &[]);
            }
            self.drag_calls(frame, race, &mut out);
            return out.list;
        }

        // The start (0x4277ff) and GO (0x427640): at once.
        if !self.intro {
            self.intro = true;
            let g = if self.o.cp3 {
                cp3_intro_group(self.o.summit, &self.o.sit, frame.weather, &mut *self.random)
            } else if self.o.summit {
                "introSummit"
            } else {
                "introRace"
            };
            out.plain(g, &[]);
        }
        if race.started && !self.go {
            self.go = true;
            out.plain("go", &[]);
        }
        // The BlimpCam (0x428500).
        if frame.blimp && !self.blimp_before {
            out.plain("blimp", &[]);
        }
        self.blimp_before = frame.blimp;
        if !race.started {
            return out.list;
        }
        let summit = self.o.summit;
        let cp3 = self.o.cp3;
        if cp3 && summit {
            self.summit_calls(race, &mut out);
        }

        for &i in &told {
            let (Some(Some(rt)), Some(Some(t))) = (race.trucks.get(i), trucks.get(i)) else { continue };
            let s = &t.sound;
            let now = frame.now;

            // Places (0x483600, 0x487300), never in a Summit Rumble.
            if !summit && !rt.finished {
                if let Some(place) = rt.place {
                    let place_of = |k: usize| race.trucks.get(k).and_then(|o| o.as_ref()).and_then(|o| o.place);
                    let find = |want: i32| (0..race.trucks.len()).find(|&k| k != i && place_of(k) == Some(want));
                    let ahead_now = find(place - 1);
                    let settled = rt.laps > 0 || rt.checkpoint >= 1;
                    let pos_of = |k: usize| trucks.get(k).and_then(|o| o.as_ref()).map(|o| o.pos);
                    let m = self.memory(i);
                    let (was_place, was_ahead) = (m.place, m.ahead);
                    m.place = Some(place);
                    m.ahead = ahead_now;
                    if was_place.is_some_and(|w| place < w) {
                        let passed = find(place + 1);
                        out.plain("goingYourWay", &[i]);
                        if let (true, Some(p), true) = (i == player, passed, settled) {
                            let close = pos_of(p).is_some_and(|q| flat(t.pos, q) < CLOSE_FT);
                            let ctx = PhraseCtx { passed_leader: place == 1, ..Default::default() };
                            out.say("pass", &[i, p], ctx, Some((i == watched || p == watched) && close));
                        }
                    } else if let (true, true, Some(a)) = (i == player, settled, ahead_now) {
                        if Some(a) != was_ahead {
                            let close = pos_of(a).is_some_and(|q| flat(t.pos, q) < CLOSE_FT);
                            let g = if place_of(a) == Some(1) { "lead" } else { "move" };
                            out.say(g, &[i, a], PhraseCtx::default(), Some((i == watched || a == watched) && close));
                        }
                    }
                }
            }

            // A clash with another truck (0x4894a0): the pair's force, the nearest truck the other one.
            if s.collide > CLASH_FORCE && now - self.memory(i).clash_at > 1.0 {
                let mut other = None;
                let mut best = f64::INFINITY;
                for (k, o) in trucks.iter().enumerate() {
                    if let (true, Some(o)) = (k != i, o) {
                        let d = flat(o.pos, t.pos);
                        if d < best {
                            best = d;
                            other = Some(k);
                        }
                    }
                }
                if let Some(o) = other {
                    out.say("clash", &[i, o], PhraseCtx::default(), Some(i == watched || o == watched));
                    self.memory(i).clash_at = now;
                }
            }
            // A cow (0x424890).
            let cow = s.hit.is_some_and(|h| self.o.hit_models.get(&h).is_some_and(|m| m.eq_ignore_ascii_case("cow.bin")));
            if cow {
                out.plain("cow", &[i]);
            }
            // CP3: a road sign, a barricade or a train, each new hit once, signs and barricades with a least gap.
            if let (true, Some(h), false) = (cp3, s.hit, cow) {
                if Some(h) != self.memory(i).hit {
                    if let Some((group, gap)) = self.o.hit_types.get(&h).and_then(|&ty| cp3_hit_call(ty)) {
                        if now - self.hit_at.get(group).copied().unwrap_or(-1e9) >= gap {
                            self.hit_at.insert(group, now);
                            out.plain(group, &[i]);
                        }
                    }
                }
            }
            let m = self.memory(i);
            m.hit = s.hit;
            // CP3: the player starting the last lap of a race of more than one.
            let total = race.laps;
            let final_lap = cp3 && i == player && !summit && total > 1 && m.laps.is_some_and(|l| l < total - 1) && rt.laps == total - 1;
            m.laps = Some(rt.laps);
            if final_lap {
                out.plain("finalLap", &[i]);
            }

            // The ground under the wheels turning to water, frozen water or snow (0x46a2c0).
            let types: Vec<i32> = s.tires.iter().filter(|x| x.on_ground).map(|x| type_of(x.surface)).collect();
            let ground = if types.iter().any(|&x| x == 3 || x == 13) {
                "water"
            } else if types.contains(&FROZEN) {
                "spin"
            } else if types.contains(&SNOW) {
                "ice"
            } else {
                "dry"
            };
            let m = self.memory(i);
            let changed = m.ground.is_some_and(|g| g != ground) && ground != "dry";
            m.ground = Some(ground);
            if changed {
                out.plain(ground, &[i]);
            }

            // All four wheels high off the ground (0x476b80).
            let air = s.airborne == 4 && s.clearance > AIR_FT;
            if air && !self.memory(i).air {
                let lap = if frame.checkpoints > 0 { rt.checkpoint as f64 / frame.checkpoints as f64 } else { 0.0 };
                out.say("air", &[i], PhraseCtx { near_finish: !summit && lap > 0.75, ..Default::default() }, None);
            }
            self.memory(i).air = air;

            // Going over at speed (roll) and up on the tail (wheelie), 0x475960.
            let over = t.up < 0.0 && s.speed > ROLL_SPEED;
            if over && !self.memory(i).over {
                out.plain("roll", &[i]);
            }
            self.memory(i).over = t.up < 0.0;
            let tt = &s.tires;
            let wheelie = t.forward_y > WHEELIE_PITCH && tt.len() == 4 && !tt[0].on_ground && !tt[1].on_ground && (tt[2].on_ground || tt[3].on_ground);
            if wheelie && !self.memory(i).wheelie {
                out.plain("wheelie", &[i]);
            }
            self.memory(i).wheelie = wheelie;

            // The helicopter's flight starting (0x46ed90).
            if s.heli && !self.memory(i).heli {
                out.plain("flipped", &[i]);
            }
            self.memory(i).heli = s.heli;

            // The player's missed checkpoint (0x46c0e0).
            if i == player && !summit && rt.missed && !self.memory(i).missed {
                out.plain("missedCheckpoint", &[i]);
            }
            self.memory(i).missed = rt.missed;

            // Finishing (0x52ee50): the winner's lines, else "has finished".
            if !summit && rt.finished && !self.memory(i).finished {
                out.plain(if rt.place == Some(1) { "finishWinner" } else { "hasFinished" }, &[i]);
            }
            self.memory(i).finished = rt.finished;

            // Driving with no lamps in the dark (0x41bbd0).
            let dark = DARK_WEATHERS.contains(&crate::weather::dark_of(frame.weather)) && frame.lamps.get(i) == Some(&0);
            if dark && !self.memory(i).stealth {
                out.plain("stealth", &[i]);
            }
            self.memory(i).stealth = dark;
        }
        out.list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rnd(v: f64) -> Rand {
        Box::new(move || v)
    }
    fn tire(on_ground: bool, surface: i32) -> WatchTire {
        WatchTire { on_ground, surface }
    }
    fn sound() -> WatchSound {
        WatchSound { airborne: 0, clearance: 6.0, collide: 0.0, hit: None, heli: false, speed: 40.0, tires: vec![tire(true, 200); 4] }
    }
    fn truck(pos: [f64; 3]) -> WatchTruck {
        WatchTruck { pos, up: 1.0, forward_y: 0.0, sound: sound() }
    }
    fn rt(place: i32) -> WatchRaceTruck {
        WatchRaceTruck { place: Some(place), laps: 1, checkpoint: 2, ..Default::default() }
    }
    fn frame(now: f64, places: &[i32]) -> WatchFrame {
        WatchFrame {
            now,
            watched: Some(0),
            checkpoints: 8,
            weather: 0,
            lamps: places.iter().map(|_| 2).collect(),
            race: Some(WatchRace { started: now >= 3.0, laps: 3, trucks: places.iter().map(|&p| Some(rt(p))).collect(), ..Default::default() }),
            trucks: (0..places.len()).map(|i| Some(truck([200.0 * i as f64, 0.0, 0.0]))).collect(),
            ..Default::default()
        }
    }
    fn groups(out: &[Trigger]) -> Vec<&'static str> {
        out.iter().map(|t| t.group).collect()
    }
    fn watcher(o: WatcherOptions) -> CommentaryWatcher {
        CommentaryWatcher::new(o, rnd(0.1))
    }
    fn with<F: FnOnce(&mut WatchFrame)>(mut f: WatchFrame, edit: F) -> WatchFrame {
        edit(&mut f);
        f
    }
    fn me(f: &mut WatchFrame) -> &mut WatchTruck {
        f.trucks[0].as_mut().unwrap()
    }
    fn my_rt(f: &mut WatchFrame) -> &mut WatchRaceTruck {
        f.race.as_mut().unwrap().trucks[0].as_mut().unwrap()
    }

    #[test]
    fn start_and_go_once() {
        let mut w = watcher(WatcherOptions::default());
        assert_eq!(groups(&w.update(&frame(0.5, &[1, 2, 3]))), ["introRace"]);
        assert_eq!(groups(&w.update(&frame(3.1, &[1, 2, 3]))), ["go"]);
        assert!(w.update(&frame(3.2, &[1, 2, 3])).is_empty());
        assert_eq!(groups(&watcher(WatcherOptions { summit: true, ..Default::default() }).update(&frame(0.5, &[1, 2, 3]))), ["introSummit"]);
        assert!(watcher(WatcherOptions { drag: true, ..Default::default() }).update(&frame(0.5, &[1, 2])).is_empty());
    }

    #[test]
    fn places() {
        let mut w = watcher(WatcherOptions::default());
        w.update(&frame(0.5, &[3, 1, 2]));
        w.update(&frame(3.1, &[3, 1, 2]));
        let passed = w.update(&frame(12.0, &[2, 1, 3]));
        let got: Vec<(&str, Vec<usize>)> = passed.iter().map(|t| (t.group, t.args.clone())).collect();
        assert_eq!(got, [("goingYourWay", vec![1]), ("pass", vec![1, 3])]);
        assert!(w.update(&frame(13.0, &[2, 1, 3])).is_empty());
        let lead = w.update(&frame(20.0, &[1, 2, 3]));
        assert!(lead.iter().find(|t| t.group == "pass").unwrap().ctx.passed_leader);
    }

    #[test]
    fn only_the_watched_truck() {
        let heli = |k: usize| {
            with(frame(10.0, &[1, 2, 3]), |f| {
                f.watched = Some(k);
                f.trucks[1].as_mut().unwrap().sound.heli = true;
            })
        };
        let mut w = watcher(WatcherOptions::default());
        w.update(&frame(0.5, &[1, 2, 3]));
        w.update(&frame(3.1, &[1, 2, 3]));
        assert!(w.update(&heli(0)).is_empty());
        let mut v = watcher(WatcherOptions::default());
        v.update(&with(frame(0.5, &[1, 2, 3]), |f| f.watched = Some(1)));
        v.update(&with(frame(3.1, &[1, 2, 3]), |f| f.watched = Some(1)));
        let got: Vec<(&str, Vec<usize>, bool)> = v.update(&heli(1)).iter().map(|t| (t.group, t.args.clone(), t.ctx.camera)).collect();
        assert_eq!(got, [("flipped", vec![2], true)]);
    }

    #[test]
    fn the_players_truck() {
        let mut w = watcher(WatcherOptions::default());
        w.update(&frame(0.5, &[1, 2]));
        w.update(&frame(3.1, &[1, 2]));
        let air = with(frame(5.0, &[1, 2]), |f| {
            let s = &mut me(f).sound;
            s.airborne = 4;
            s.clearance = AIR_FT + 5.0;
            s.tires = vec![tire(false, 200); 4];
        });
        assert_eq!(groups(&w.update(&air)), ["air"]);
        for (t, surface, g) in [(6.0, 300, "water"), (7.0, 800, "spin"), (8.0, 900, "ice")] {
            let f = with(frame(t, &[1, 2]), |f| me(f).sound.tires[0] = tire(true, surface));
            assert_eq!(groups(&w.update(&f)), [g]);
        }
        let clash = w.update(&with(frame(9.0, &[1, 2]), |f| me(f).sound.collide = 5000.0));
        assert_eq!(clash.iter().map(|t| (t.group, t.args.clone())).collect::<Vec<_>>(), [("clash", vec![1, 2])]);
        assert_eq!(groups(&w.update(&with(frame(10.0, &[1, 2]), |f| me(f).up = -0.5))), ["roll"]);
        assert_eq!(groups(&w.update(&with(frame(11.0, &[1, 2]), |f| me(f).sound.heli = true))), ["flipped"]);
        assert_eq!(groups(&w.update(&with(frame(12.0, &[1, 2]), |f| my_rt(f).missed = true))), ["missedCheckpoint"]);
        assert_eq!(groups(&w.update(&with(frame(13.0, &[1, 2]), |f| my_rt(f).finished = true))), ["finishWinner"]);
    }

    #[test]
    fn stealth() {
        let mut w = watcher(WatcherOptions::default());
        let dark = |t| {
            with(frame(t, &[1, 2]), |f| {
                f.weather = 7;
                f.lamps = vec![0, 2];
            })
        };
        w.update(&dark(0.5));
        assert_eq!(groups(&w.update(&dark(3.1))), ["go", "stealth"]);
    }

    #[test]
    fn cp3_intro() {
        let mut always = || 0.9;
        let mut never = || 0.1;
        assert_eq!(cp3_intro_group(true, "", 0, &mut always), "introSummit");
        assert_eq!(cp3_intro_group(false, "SNAKE.SIT", 0, &mut always), "introSnake");
        assert_eq!(cp3_intro_group(false, "SNAKE.SIT", 0, &mut never), "introRace");
        assert_eq!(cp3_intro_group(false, "", 7, &mut always), "introNight");
        assert_eq!(cp3_intro_group(false, "", 5, &mut always), "introSnow");
        assert_eq!(cp3_intro_group(false, "", 2, &mut always), "introFog");
        assert_eq!(cp3_intro_group(false, "", 0, &mut always), "introRace");
        let mut n = 0;
        let mut first = move || {
            n += 1;
            if n == 1 {
                0.9
            } else {
                0.1
            }
        };
        assert_eq!(cp3_intro_group(false, "", 8, &mut first), "introFog");
    }

    fn cp3_frame(now: f64, laps: &[i32]) -> WatchFrame {
        with(frame(now, &(1..=laps.len() as i32).collect::<Vec<_>>()), |f| {
            for (k, l) in laps.iter().enumerate() {
                let r = f.race.as_mut().unwrap().trucks[k].as_mut().unwrap();
                r.laps = *l;
            }
        })
    }

    #[test]
    fn cp3_final_lap() {
        let mut w = watcher(WatcherOptions { cp3: true, ..Default::default() });
        w.update(&cp3_frame(0.5, &[0, 0]));
        w.update(&cp3_frame(3.1, &[1, 0]));
        assert_eq!(groups(&w.update(&cp3_frame(60.0, &[2, 0]))), ["finalLap"]);
        assert!(w.update(&cp3_frame(61.0, &[2, 0])).is_empty());
        let mut r = watcher(WatcherOptions::default());
        r.update(&cp3_frame(0.5, &[0, 0]));
        r.update(&cp3_frame(3.1, &[1, 0]));
        assert!(r.update(&cp3_frame(60.0, &[2, 0])).is_empty());
    }

    #[test]
    fn cp3_hits() {
        let types: HashMap<i64, i32> = [(5, 1), (6, 2), (7, 10)].into_iter().collect();
        let mut w = watcher(WatcherOptions { cp3: true, hit_types: types, ..Default::default() });
        let mut hit = |now: f64, h: Option<i64>| groups(&w.update(&with(cp3_frame(now, &[0]), |f| me(f).sound.hit = h)));
        hit(0.5, None);
        hit(3.1, None);
        assert_eq!(hit(10.0, Some(5)), ["sign"]);
        hit(11.0, None);
        assert!(hit(30.0, Some(5)).is_empty());
        hit(31.0, None);
        assert_eq!(hit(51.0, Some(5)), ["sign"]);
        assert_eq!(hit(52.0, Some(6)), ["barricade"]);
        assert_eq!(hit(53.0, Some(7)), ["train"]);
        hit(54.0, None);
        assert_eq!(hit(55.0, Some(7)), ["train"]);
    }

    #[test]
    fn cp3_summit() {
        let mut w = watcher(WatcherOptions { summit: true, cp3: true, ..Default::default() });
        let mut at = |now: f64, states: [i32; 2], scores: [f64; 2]| {
            let f = with(frame(now, &[1, 2]), |f| {
                let r = f.race.as_mut().unwrap();
                r.summit_states = Some(states.to_vec());
                for k in 0..2 {
                    r.trucks[k].as_mut().unwrap().score = scores[k];
                }
            });
            groups(&w.update(&f))
        };
        at(0.5, [0, 0], [0.0, 0.0]);
        at(3.1, [0, 0], [0.0, 0.0]);
        let mut said = Vec::new();
        for k in 1..=10 {
            said.extend(at(3.1 + k as f64, [2, 0], [k as f64 * 5.0, 0.0]));
        }
        assert_eq!(said, ["summitLeader", "summitHold"]);
        assert_eq!(at(20.0, [1, 0], [50.0, 0.0]), ["summitOut"]);
        assert_eq!(at(21.0, [0, 2], [40.0, 5.0]), ["summitKnocked"]);
        assert_eq!(at(30.0, [0, 2], [40.0, 45.0]), ["summitLeader"]);
    }

    fn drag_frame(now: f64, phase: &str, phase_time: f64, lamps: [i32; 2], rts: [WatchRaceTruck; 2], started: bool) -> WatchFrame {
        with(frame(now, &[1, 2]), |f| {
            let rts: Vec<Option<WatchRaceTruck>> = rts.into_iter().enumerate().map(|(i, mut r)| {
                if r.place.is_none() {
                    r.place = Some(i as i32 + 1);
                }
                Some(r)
            }).collect();
            f.race = Some(WatchRace { started, laps: 1, trucks: rts, summit_states: None, drag: Some(WatchDrag { phase: phase.into(), phase_time, lamps: lamps.to_vec() }) });
        })
    }
    fn r() -> WatchRaceTruck {
        WatchRaceTruck::default()
    }
    fn dq(what: &str, line: Option<&str>) -> WatchRaceTruck {
        WatchRaceTruck { dq: Some(what.into()), dq_line: line.map(String::from), ..Default::default() }
    }

    #[test]
    fn cp3_drag() {
        assert!(watcher(WatcherOptions { drag: true, ..Default::default() }).update(&drag_frame(1.0, "prestage", 1.0, [0, 0], [r(), r()], false)).is_empty());
        let mut w = watcher(WatcherOptions { drag: true, cp3: true, weekend: true, ..Default::default() });
        assert_eq!(groups(&w.update(&drag_frame(1.0, "prestage", 1.0, [0, 1], [r(), r()], false))), ["dragPrestaged"]);
        let count = w.update(&drag_frame(11.0, "prestage", 10.0, [0, 1], [r(), r()], false));
        assert_eq!(count.iter().map(|t| (t.group, t.args.clone(), t.ctx.numbers.clone())).collect::<Vec<_>>(), [("dragPrestageTime", vec![1], vec![(2, 20)])]);
        assert!(w.update(&drag_frame(12.0, "prestage", 11.0, [0, 1], [r(), r()], false)).is_empty());
        assert_eq!(groups(&w.update(&drag_frame(21.0, "prestage", 20.0, [0, 1], [r(), r()], false))), ["dragPrestageTime"]);
        assert_eq!(groups(&w.update(&drag_frame(22.0, "stage", 0.0, [1, 1], [r(), r()], false))), ["dragPrestaged"]);
        assert_eq!(groups(&w.update(&drag_frame(32.0, "stage", 10.0, [3, 1], [r(), r()], false))), ["dragStaged", "dragStageTime"]);
        assert_eq!(groups(&w.update(&drag_frame(33.0, "go", 0.0, [3, 3], [r(), dq("red light", None)], true))), ["go", "dragStaged", "dragRedLight"]);
    }

    #[test]
    fn cp3_drag_lines_jump_winner() {
        let react = |x: f64| WatchRaceTruck { reaction: Some(x), ..Default::default() };
        let mut w = watcher(WatcherOptions { drag: true, cp3: true, weekend: true, ..Default::default() });
        let at = |w: &mut CommentaryWatcher, now: f64, rts: [WatchRaceTruck; 2]| w.update(&drag_frame(now, "go", 1.0, [0, 0], rts, true));
        assert_eq!(groups(&at(&mut w, 1.0, [r(), r()])), ["go"]);
        let jump = at(&mut w, 2.0, [react(0.4), react(0.2)]);
        assert_eq!(jump.iter().map(|t| (t.group, t.args.clone())).collect::<Vec<_>>(), [("dragJump", vec![2, 1])]);
        let edge = WatchRaceTruck { reaction: Some(0.2), ..dq("out of lane", Some("edge")) };
        assert_eq!(groups(&at(&mut w, 3.0, [react(0.4), edge.clone()])), ["dragOutsideEdge"]);
        let won = WatchRaceTruck { finished: true, ..react(0.4) };
        assert_eq!(groups(&at(&mut w, 9.0, [won, WatchRaceTruck { place: Some(2), ..edge }])), ["dragHeatWinner"]);
        let mut v = watcher(WatcherOptions { drag: true, cp3: true, ..Default::default() });
        at(&mut v, 1.0, [r(), r()]);
        assert_eq!(groups(&at(&mut v, 2.0, [dq("out of lane", Some("centre")), dq("reversing", None)])), ["dragCentreLine", "dragReversing"]);
        let a = WatchRaceTruck { place: Some(2), ..dq("out of lane", Some("centre")) };
        let b = WatchRaceTruck { finished: true, place: Some(1), ..dq("reversing", None) };
        assert!(at(&mut v, 3.0, [a, b]).is_empty());
    }
}
