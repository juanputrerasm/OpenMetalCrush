//! A network race's glue between the network sessions and the race, ported from OpenMTM2 `src/net/net-race.js`
//! (docs/MULTIPLAYER.md, MONSTER_EXE_ANALYSIS.md 14.4). It speaks neutral events ([`NetEvent`]), so the classic
//! session (MTM2's packets) and the room session (the room protocol) share it.
//!
//! In a CP4 room (`policy: "cp4"`, docs/CP4_EXE_ANALYSIS.md 18) a state also carries the sender's `tick`, its older
//! `poses` and `sender`, and is stamped here with its arrival time `at` (the race's clock, ms).
//!
//! Vehicle numbers are the network's (the game's 1-based slots); local indexes are the race's trucks, the local player
//! always 0. [`NetRace::receive`] turns events into commands for the session (drained by [`NetRace::commands`], sent
//! with the next tick) and into things the screen shows ([`NetRace::effects`]); [`NetRace::collect`] turns a tick's
//! reply into the events this machine sends.

use omc_sim::cp4_sync::OldPose;
use omc_sim::truck_parts::PartsState;
use omc_sim::session::{Command, NetHit, NetProgress, NetState, RaceView, ReceivedHit, RemoteUpdate};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

/// How often the room owner sends an extension's state when nothing happened (an event goes at once) (`MODE_HZ`).
pub const MODE_HZ: f64 = 5.0;
/// How often a truck's wheel wear is sent when only the wear changed (a lost wheel or a repair goes at once)
/// (`WHEEL_WEAR_HZ`).
pub const WHEEL_WEAR_HZ: f64 = 1.0;

/// `{ kind: "state", vehicle, pos, bvel, euler, steer, throttle, brakeRear, brakeFront?, gear, autoShift, score, seq? }`,
/// and in a CP4 room `tick`, `poses`, `sender` and the arrival time `at`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TruckState {
    pub vehicle: u32,
    pub pos: [f64; 3],
    pub bvel: [f64; 3],
    pub euler: [f64; 3],
    pub steer: f64,
    pub throttle: f64,
    pub brake_rear: f64,
    pub brake_front: Option<f64>,
    pub gear: i32,
    pub auto_shift: bool,
    pub score: f64,
    pub seq: Option<u32>,
    /// A room state frame's sender clock (ms, wraps).
    pub time: Option<u32>,
    /// The sender's tick (0: none).
    pub tick: i64,
    pub poses: Vec<OldPose>,
    pub sender: Option<i64>,
    /// When it arrived, ms on the race's clock.
    pub at: Option<f64>,
}

/// `{ kind: "wheels", vehicle, lost, axles, wear, repairs, pits }`: a truck's Wheels damage (rooms only), and the
/// session's `wheelsOwn` entries (by local `truck`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wheels {
    /// A vehicle number on the wire; a local index in [`NetCommand::WheelsOwn`] and [`TickReply::wheels_own`].
    pub truck: u32,
    /// Bit mask of the wheels lost (0 to 3).
    pub lost: u32,
    /// Bit mask of the axles lost (0 front, 1 rear).
    pub axles: u32,
    pub wear: Option<Vec<f64>>,
    pub repairs: Option<u32>,
    pub pits: Option<u32>,
}

/// The neutral events of a network race (net-race.js's header).
#[derive(Clone, Debug, PartialEq)]
pub enum NetEvent {
    State(TruckState),
    /// A truck's checkpoint pass: the room protocol's `next` (the checkpoint it heads for now), the classic 0x0b's
    /// `crossed` (the one just crossed). An outgoing one carries both, a received one either.
    Split { vehicle: u32, next: Option<i64>, crossed: Option<i64>, split: f64 },
    /// Start positions by vehicle number (index 0 unused).
    Positions(Vec<Option<[f64; 3]>>),
    /// The race starts now.
    Go,
    /// That player left the race.
    Gone { vehicle: u32 },
    /// Its dents, and a destructible truck's parts off and hanging (rooms only: the classic packet has only the code;
    /// none from a sender that knows no parts, or for a truck without any).
    Damage { vehicle: u32, code: u32, parts: Option<PartsState> },
    Lights { vehicle: u32, lamps: u32 },
    Horn { vehicle: u32 },
    Yeehaw { vehicle: u32 },
    /// An extension's state from the room owner (rooms only).
    Mode { data: Value },
    /// An extension's state for the trucks one machine drives (rooms only).
    ModeTruck { vehicle: u32, data: Value },
    /// A truck's Wheels damage (rooms only); `truck` is the vehicle.
    Wheels(Wheels),
    /// A truck's progress from its owner (CP4's 0x26).
    Progress { vehicle: u32, segments: u32, total: f64 },
    /// A hit `vehicle` dealt `target` (CP4's 0x27).
    Collision { vehicle: u32, target: u32, linear: [f64; 3], angular: [f64; 3], rtt: Option<f64> },
}

impl NetEvent {
    /// The event's `kind`.
    pub fn kind(&self) -> &'static str {
        match self {
            NetEvent::State(_) => "state",
            NetEvent::Split { .. } => "split",
            NetEvent::Positions(_) => "positions",
            NetEvent::Go => "go",
            NetEvent::Gone { .. } => "gone",
            NetEvent::Damage { .. } => "damage",
            NetEvent::Lights { .. } => "lights",
            NetEvent::Horn { .. } => "horn",
            NetEvent::Yeehaw { .. } => "yeehaw",
            NetEvent::Mode { .. } => "mode",
            NetEvent::ModeTruck { .. } => "modeTruck",
            NetEvent::Wheels(_) => "wheels",
            NetEvent::Progress { .. } => "progress",
            NetEvent::Collision { .. } => "collision",
        }
    }
    /// The vehicle it is about, when it has one (`e.vehicle`).
    pub fn vehicle(&self) -> Option<u32> {
        match self {
            NetEvent::State(s) => Some(s.vehicle),
            NetEvent::Wheels(w) => Some(w.truck),
            NetEvent::Split { vehicle, .. }
            | NetEvent::Gone { vehicle }
            | NetEvent::Damage { vehicle, .. }
            | NetEvent::Lights { vehicle, .. }
            | NetEvent::Horn { vehicle }
            | NetEvent::Yeehaw { vehicle }
            | NetEvent::ModeTruck { vehicle, .. }
            | NetEvent::Progress { vehicle, .. }
            | NetEvent::Collision { vehicle, .. } => Some(*vehicle),
            NetEvent::Positions(_) | NetEvent::Go | NetEvent::Mode { .. } => None,
        }
    }

    /// A room `race` message's `e` (as the server checked it), or `None` for a kind this port does not know.
    pub fn from_room(e: &Value) -> Option<NetEvent> {
        let u = |k: &str| e.get(k).and_then(Value::as_u64).map(|v| v as u32);
        let f = |k: &str| e.get(k).and_then(Value::as_f64);
        let v3 = |x: &Value| -> Option<[f64; 3]> {
            let a = x.as_array()?;
            Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
        };
        let vehicle = u("vehicle");
        Some(match e.get("kind")?.as_str()? {
            "positions" => NetEvent::Positions(e.get("positions")?.as_array()?.iter().map(v3).collect()),
            "go" => NetEvent::Go,
            "split" => NetEvent::Split { vehicle: vehicle?, next: Some(e.get("next")?.as_i64()?), crossed: None, split: f("split")? },
            "damage" => NetEvent::Damage {
                vehicle: vehicle?,
                code: u("code")?,
                parts: (e.get("parts").is_some() || e.get("hanging").is_some()).then(|| PartsState { off: u("parts").unwrap_or(0), hanging: u("hanging").unwrap_or(0) }),
            },
            "lights" => NetEvent::Lights { vehicle: vehicle?, lamps: u("lamps")? },
            "horn" => NetEvent::Horn { vehicle: vehicle? },
            "yeehaw" => NetEvent::Yeehaw { vehicle: vehicle? },
            "gone" => NetEvent::Gone { vehicle: vehicle? },
            "mode" => NetEvent::Mode { data: e.get("data")?.clone() },
            "modeTruck" => NetEvent::ModeTruck { vehicle: vehicle?, data: e.get("data")?.clone() },
            "wheels" => NetEvent::Wheels(Wheels {
                truck: vehicle?,
                lost: u("lost")?,
                axles: u("axles")?,
                wear: e.get("wear").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_f64).collect()),
                repairs: u("repairs"),
                pits: u("pits"),
            }),
            "progress" => NetEvent::Progress { vehicle: vehicle?, segments: u("segments")?, total: f("total")? },
            "collision" => NetEvent::Collision {
                vehicle: vehicle?,
                target: u("target")?,
                linear: v3(e.get("linear")?)?,
                angular: v3(e.get("angular")?)?,
                rtt: f("rtt"),
            },
            _ => return None,
        })
    }

    /// The `e` of a room `race` message (room-session.js `outgoing`): `kind` and whichever of `vehicle, next, split,
    /// code, lamps, data, lost, axles, wear, repairs, pits, parts, hanging` it has. Not for `state` (a binary frame) or `positions`
    /// ([`NetEvent::positions_to_room`]).
    pub fn to_room(&self) -> Value {
        let mut m = Map::new();
        m.insert("kind".into(), json!(self.kind()));
        if let Some(v) = self.vehicle() {
            m.insert("vehicle".into(), json!(v));
        }
        match self {
            NetEvent::Split { next, split, .. } => {
                m.insert("next".into(), json!(next.unwrap_or(0)));
                m.insert("split".into(), json!(split));
            }
            NetEvent::Damage { code, parts, .. } => {
                m.insert("code".into(), json!(code));
                if let Some(p) = parts {
                    m.insert("parts".into(), json!(p.off));
                    m.insert("hanging".into(), json!(p.hanging));
                }
            }
            NetEvent::Progress { segments, total, .. } => {
                m.insert("segments".into(), json!(segments));
                m.insert("total".into(), json!(total));
            }
            NetEvent::Lights { lamps, .. } => {
                m.insert("lamps".into(), json!(lamps));
            }
            NetEvent::Mode { data } | NetEvent::ModeTruck { data, .. } => {
                m.insert("data".into(), data.clone());
            }
            NetEvent::Wheels(w) => {
                m.insert("lost".into(), json!(w.lost));
                m.insert("axles".into(), json!(w.axles));
                for (k, v) in [("wear", w.wear.as_ref().map(|x| json!(x))), ("repairs", w.repairs.map(|x| json!(x))), ("pits", w.pits.map(|x| json!(x)))] {
                    if let Some(v) = v {
                        m.insert(k.into(), v);
                    }
                }
            }
            _ => {}
        }
        Value::Object(m)
    }

    /// `{ kind: "positions", positions }` (`sendPositions`).
    pub fn positions_to_room(positions: &[Option<[f64; 3]>]) -> Value {
        json!({ "kind": "positions", "positions": positions })
    }
}

/// What the screen must show (`effects()`): remote horn, YeeHaw, damage, lights and leavers, by local index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Gone { truck: usize },
    Horn { truck: usize },
    Yeehaw { truck: usize },
    Damage { truck: usize, code: u32 },
    Lights { truck: usize, lamps: u32 },
}

/// A command for the race session (`commands()`): the session's own [`Command`]s, and the extension and Wheels
/// commands it takes beside them (`mode`, `modeOwn`, `modeAuthority`, `wheelsOwn`).
#[derive(Clone, Debug)]
pub enum NetCommand {
    Sim(Command),
    /// An extension's state from the room owner (`mode.fromWire`'s).
    Mode(Value),
    /// An extension's state for another machine's trucks (`mode.ownFromWire`'s), from local truck `from`.
    ModeOwn { state: Value, from: usize },
    /// This machine now decides the extension's state, or no longer does.
    ModeAuthority(bool),
    /// Another machine's truck's Wheels damage, `truck` the local index.
    WheelsOwn(Vec<Wheels>),
}

/// An extension race in a room (game/extensions/race-loader.js's `mode` for net-race.js): its state to and from the
/// wire. Extensions are Phase 7; their states pass through here as JSON. The names are the JS's.
#[allow(clippy::wrong_self_convention)]
pub trait ModeWire: Send {
    /// `toWire(state, vehicleOf)`.
    fn to_wire(&self, state: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Value;
    /// `fromWire(data, localOf, count)`: `None` when the data is not the mode's.
    fn from_wire(&self, data: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Option<Value>;
    /// `ownToWire(state, vehicleOf)`, `None` for a mode without it.
    fn own_to_wire(&self, _state: &Value, _vehicle_of: &dyn Fn(usize) -> u32) -> Option<Value> {
        None
    }
    /// `ownFromWire(data, localOf, count)`, `None` for a mode without it or data not the mode's.
    fn own_from_wire(&self, _data: &Value, _local_of: &dyn Fn(u32) -> Option<usize>, _count: usize) -> Option<Value> {
        None
    }
}

/// One truck's place in the race for `collect` (`reply.race.trucks[i]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TruckProgress {
    pub laps: u32,
    pub checkpoint: usize,
}

/// `reply.race`: whether it started, its clock (s), each truck's laps and next checkpoint.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RaceProgress {
    pub started: bool,
    pub clock: f64,
    pub trucks: Vec<TruckProgress>,
}

impl RaceProgress {
    pub fn from_view(v: &RaceView) -> RaceProgress {
        RaceProgress {
            started: v.started,
            clock: v.clock,
            trucks: v.trucks.iter().map(|t| TruckProgress { laps: t.laps, checkpoint: t.checkpoint }).collect(),
        }
    }
}

/// A tick's reply as `collect` reads it: the session's `net`, `race`, `netProgress` and `netHits`, and the
/// extension's and Wheels' parts (`modeNet`, `modeOwn`, `wheelsOwn`) as JSON and [`Wheels`] by local index.
#[derive(Clone, Debug, Default)]
pub struct TickReply {
    pub net: Option<Vec<NetState>>,
    pub race: Option<RaceProgress>,
    /// The room owner's extension state; its `events`, `resets`, `phase`, `it` and `over` say whether something
    /// happened.
    pub mode_net: Option<Value>,
    /// The state of the trucks this machine judges; its `mark` says whether it must be heard.
    pub mode_own: Option<Value>,
    pub wheels_own: Vec<Wheels>,
    pub net_progress: Vec<NetProgress>,
    pub net_hits: Vec<NetHit>,
    /// `reply.parts.trucks`: each truck's parts off and hanging, none for one without any.
    pub parts: Vec<Option<PartsState>>,
}

impl TickReply {
    /// The parts of the session's `advance` reply it has.
    pub fn from_advance(a: &omc_sim::session::Advance) -> TickReply {
        TickReply {
            net: a.net.clone(),
            race: a.race.as_ref().map(RaceProgress::from_view),
            net_progress: a.net_progress.clone().unwrap_or_default(),
            net_hits: a.net_hits.clone().unwrap_or_default(),
            mode_net: a.mode_net.clone(),
            mode_own: a.mode_own.clone(),
            parts: a.parts.as_ref().map(|p| p.trucks.clone()).unwrap_or_default(),
            wheels_own: a.wheels_own.as_ref().and_then(Value::as_array).map_or_else(Vec::new, |l| l.iter().map(Wheels::of_session).collect()),
        }
    }
}

impl Wheels {
    /// An entry of the session's `wheelsOwn` (loose-wheels-session.js `netOwn`: `{ truck, lost, axles, wear, repairs,
    /// pits }`, by local index).
    pub fn of_session(v: &Value) -> Wheels {
        let u = |k: &str| v.get(k).and_then(Value::as_f64).map(|x| x.max(0.0) as u32);
        Wheels {
            truck: u("truck").unwrap_or(0),
            lost: u("lost").unwrap_or(0),
            axles: u("axles").unwrap_or(0),
            wear: v.get("wear").and_then(Value::as_array).map(|w| w.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()),
            repairs: u("repairs"),
            pits: u("pits"),
        }
    }

    /// As the session's `wheelsOwn` entry takes it (`applyNetOwn`), by local index.
    pub fn to_session(&self) -> Value {
        json!({ "truck": self.truck, "lost": self.lost, "axles": self.axles, "wear": self.wear, "repairs": self.repairs, "pits": self.pits })
    }
}

/// One entrant for [`NetRace::new`], in local order (index 0 the local player).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetEntrant {
    pub vehicle: u32,
    /// Simulated here and sent: the player's, and the computer trucks' on the host.
    pub owned: bool,
}

/// What `local(kind, extra)` makes for our own truck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalEvent {
    Horn,
    Yeehaw,
    Lights { lamps: u32 },
}

/// What was last sent of a truck's wheels (`sentWheels`).
#[derive(Clone, Debug, PartialEq)]
struct WheelsMark {
    mark: (u32, u32, Option<u32>, Option<u32>),
    wear: Vec<f64>,
}

/// `createNetRace({ entrants, rateHz, mode, clock })`.
pub struct NetRace {
    local_of: HashMap<u32, usize>,
    vehicle_of: Vec<u32>,
    owned: Vec<bool>,
    mode: Option<Box<dyn ModeWire>>,
    clock: Box<dyn Fn() -> f64 + Send>,
    interval: f64,
    next_send: f64,
    seq: u32,
    pending: Vec<NetCommand>,
    shown: Vec<Effect>,
    started: bool,
    /// A drag weekend's pass (`pass`).
    pass: bool,
    sent_damage: Vec<u32>,
    sent_parts: Vec<PartsState>,
    sent_next: Vec<Option<(u32, usize)>>,
    /// Each owned truck's checkpoint index as last seen: the one a pass has just crossed (`heading`).
    heading: Vec<usize>,
    last_pass: Vec<f64>,
    gone: HashSet<usize>,
    next_mode: f64,
    mode_mark: Option<Vec<Value>>,
    next_own: f64,
    own_mark: Option<Value>,
    sent_wheels: Vec<Option<WheelsMark>>,
    next_wear: Vec<f64>,
    /// `departed: "host"` (a CP4 room): only the host drives a departed truck (`hostDrives`).
    host_drives: bool,
    /// `isHost()`: whether this machine is the host now.
    is_host: Box<dyn Fn() -> bool + Send>,
    /// The departed trucks this machine drives and sends (CP4 rooms: the host's) (`driven`).
    driven: HashSet<usize>,
    /// `gone` in the order the trucks left (a JS Set's order, for `becameHost`).
    gone_order: Vec<usize>,
}

impl NetRace {
    /// `createNetRace`: `entrants` in local order; `rate_hz` the send rate (infinite: every reply's states, CP4's
    /// one a tick); `mode` an extension race in a room; `clock` the race's clock in ms (`performance.now()`), which
    /// stamps arriving states.
    pub fn new(entrants: &[NetEntrant], rate_hz: f64, mode: Option<Box<dyn ModeWire>>, clock: Box<dyn Fn() -> f64 + Send>) -> NetRace {
        let n = entrants.len();
        NetRace {
            local_of: entrants.iter().enumerate().map(|(i, e)| (e.vehicle, i)).collect(),
            vehicle_of: entrants.iter().map(|e| e.vehicle).collect(),
            owned: entrants.iter().map(|e| e.owned).collect(),
            mode,
            clock,
            interval: if rate_hz.is_finite() && rate_hz > 0.0 { 1000.0 / rate_hz } else { 0.0 },
            next_send: f64::NEG_INFINITY,
            seq: 0,
            pending: Vec::new(),
            shown: Vec::new(),
            started: false,
            pass: false,
            sent_damage: vec![0; n],
            sent_parts: vec![PartsState::default(); n],
            sent_next: vec![None; n],
            heading: vec![0; n],
            last_pass: vec![0.0; n],
            gone: HashSet::new(),
            next_mode: f64::NEG_INFINITY,
            mode_mark: None,
            next_own: f64::NEG_INFINITY,
            own_mark: None,
            sent_wheels: vec![None; n],
            next_wear: vec![f64::NEG_INFINITY; n],
            host_drives: false,
            is_host: Box::new(|| false),
            driven: HashSet::new(),
            gone_order: Vec::new(),
        }
    }

    /// `departed: "host"` and `isHost` (a CP4 room, reply_to_kmaster_online_rooms_5.md Q11): a player who left keeps the
    /// slot and the race goes on; only the host drives the truck (the autopilot) and sends its state, never its passes,
    /// progress or penalties, so its laps stay where they were; every other machine plays the host's states back. A
    /// machine that becomes host mid-race (`became_host`) takes over every departed truck, the old host's included.
    /// `is_host()` says whether this machine is the host now. Without it every machine hands a departed truck to its own
    /// autopilot (net-race.js `createNetRace`).
    pub fn departed_to_host(mut self, is_host: Box<dyn Fn() -> bool + Send>) -> NetRace {
        self.host_drives = true;
        self.is_host = is_host;
        self
    }

    /// `pass`: a drag weekend's pass, one of several run at once in the room: each machine has its own tree, so no GO is
    /// sent or taken.
    pub fn a_pass(mut self) -> NetRace {
        self.pass = true;
        self
    }

    fn command(&mut self, c: Command) {
        self.pending.push(NetCommand::Sim(c));
    }

    /// `takeOver(i)`: this machine drives departed truck `i` from now on.
    fn take_over(&mut self, i: usize) {
        if self.driven.insert(i) {
            self.command(Command::HandOver(i));
        }
    }

    /// `becameHost()`: CP4 rooms: this machine became the host mid-race and drives every departed truck from now on.
    pub fn became_host(&mut self) {
        if self.host_drives {
            for i in self.gone_order.clone() {
                self.take_over(i);
            }
        }
    }

    /// One event from another machine (`receive`). Returns whether it was used.
    pub fn receive(&mut self, e: &NetEvent) -> bool {
        let local = match e.vehicle() {
            None => None,
            Some(v) => match self.local_of.get(&v) {
                Some(&l) if !self.owned[l] => Some(l),
                _ => return false,
            },
        };
        let count = self.vehicle_of.len();
        match e {
            NetEvent::State(s) => {
                let truck = local.expect("a state has a vehicle");
                // CP4 rooms: a departed truck's states now come from the host, until this machine drives it.
                if self.gone.contains(&truck) && (!self.host_drives || self.driven.contains(&truck)) {
                    return false;
                }
                let u = RemoteUpdate {
                    truck,
                    pos: Some(s.pos),
                    bvel: Some(s.bvel),
                    euler: Some(s.euler),
                    steer: Some(s.steer),
                    throttle: Some(s.throttle),
                    brake_rear: Some(s.brake_rear),
                    brake_front: s.brake_front,
                    gear: Some(s.gear),
                    auto_shift: Some(s.auto_shift),
                    score: Some(s.score),
                    seq: s.seq.map(|q| (q & 0xffff) as u16),
                    sender: s.sender,
                    tick: (s.tick != 0).then_some(s.tick),
                    poses: s.poses.clone(),
                    at_ms: Some(s.at.unwrap_or_else(|| (self.clock)())),
                };
                self.command(Command::Remote(vec![u]));
                true
            }
            NetEvent::Progress { segments, total, .. } => {
                if self.host_drives && local.is_some_and(|l| self.gone.contains(&l)) {
                    return false;
                }
                self.command(Command::Progress { truck: local.expect("a vehicle"), segments: f64::from(*segments), total: *total });
                true
            }
            NetEvent::Collision { target, linear, angular, rtt, .. } => {
                let Some(&t) = self.local_of.get(target) else { return false };
                if !self.owned[t] {
                    return false;
                }
                let hit = ReceivedHit { target: t, source: local.expect("a vehicle"), linear: *linear, angular: *angular, rtt: rtt.unwrap_or(0.0) };
                self.command(Command::Collision(hit));
                true
            }
            NetEvent::Split { next, crossed, split, .. } => {
                if self.host_drives && local.is_some_and(|l| self.gone.contains(&l)) {
                    return false;
                }
                self.command(Command::Split { truck: local.expect("a vehicle"), next: *next, crossed: *crossed, split: *split });
                true
            }
            NetEvent::Positions(positions) => {
                let by_local = self.vehicle_of.iter().map(|&v| positions.get(v as usize).copied().flatten()).collect();
                self.command(Command::StartPositions(by_local));
                true
            }
            NetEvent::Go => {
                if self.started || self.pass {
                    return false;
                }
                self.started = true;
                self.command(Command::RaceStart);
                true
            }
            NetEvent::Gone { .. } => {
                let truck = local.expect("a vehicle");
                if !self.gone.insert(truck) {
                    return false;
                }
                self.gone_order.push(truck);
                if !self.host_drives {
                    self.command(Command::HandOver(truck));
                } else if (self.is_host)() {
                    self.take_over(truck);
                }
                self.shown.push(Effect::Gone { truck });
                true
            }
            NetEvent::Mode { data } => {
                let local_of = &self.local_of;
                let Some(state) = self.mode.as_ref().and_then(|m| m.from_wire(data, &|v| local_of.get(&v).copied(), count)) else { return false };
                self.pending.push(NetCommand::Mode(state));
                true
            }
            NetEvent::Wheels(w) => {
                self.pending.push(NetCommand::WheelsOwn(vec![Wheels { truck: local.expect("a vehicle") as u32, ..w.clone() }]));
                true
            }
            NetEvent::ModeTruck { data, .. } => {
                let local_of = &self.local_of;
                let Some(state) = self.mode.as_ref().and_then(|m| m.own_from_wire(data, &|v| local_of.get(&v).copied(), count)) else { return false };
                self.pending.push(NetCommand::ModeOwn { state, from: local.expect("a vehicle") });
                true
            }
            NetEvent::Damage { code, parts, .. } => {
                // A sender that knows no parts says nothing of them: they stay as they are here.
                if let Some(p) = parts {
                    self.pending.push(NetCommand::Sim(Command::PartsOwn { truck: local.expect("a vehicle"), off: p.off, hanging: p.hanging }));
                }
                self.shown.push(Effect::Damage { truck: local.expect("a vehicle"), code: *code });
                true
            }
            NetEvent::Lights { lamps, .. } => {
                self.shown.push(Effect::Lights { truck: local.expect("a vehicle"), lamps: *lamps });
                true
            }
            NetEvent::Horn { .. } => {
                self.shown.push(Effect::Horn { truck: local.expect("a vehicle") });
                true
            }
            NetEvent::Yeehaw { .. } => {
                self.shown.push(Effect::Yeehaw { truck: local.expect("a vehicle") });
                true
            }
        }
    }

    /// What this machine sends after a tick (`collect`): the state of every owned truck at the send rate, and each
    /// checkpoint pass and damage change at once. `now` in ms; `damage_code(i)` a truck's current code.
    pub fn collect(&mut self, reply: &TickReply, now: f64, damage_code: impl Fn(usize) -> u32) -> Vec<NetEvent> {
        let mut out = Vec::new();
        let race = reply.race.as_ref();
        // The first machine whose countdown ends starts everyone's race (0x19); one that was told first stays quiet.
        if let Some(r) = race {
            if !self.started && r.started {
                self.started = true;
                if !self.pass {
                    out.push(NetEvent::Go);
                }
            }
        }
        if let Some(net) = &reply.net {
            if now >= self.next_send {
                self.next_send = now.max(self.next_send + self.interval);
                self.seq = self.seq.wrapping_add(1);
                for s in net {
                    if !self.driven.contains(&s.truck) && (!self.owned.get(s.truck).copied().unwrap_or(false) || self.gone.contains(&s.truck)) {
                        continue;
                    }
                    out.push(NetEvent::State(TruckState {
                        vehicle: self.vehicle_of[s.truck],
                        pos: s.pos,
                        bvel: s.bvel,
                        euler: s.euler,
                        steer: s.steer,
                        throttle: s.throttle,
                        brake_rear: s.brake_rear,
                        brake_front: Some(s.brake_front),
                        gear: s.gear,
                        auto_shift: s.auto_shift,
                        score: s.score,
                        seq: Some(self.seq),
                        tick: s.tick,
                        ..TruckState::default()
                    }));
                }
            }
        }
        let vehicle_of = self.vehicle_of.clone();
        let vof = |i: usize| vehicle_of.get(i).copied().unwrap_or(0);
        // The room owner's extension state: at MODE_HZ, and at once when something happened.
        if let (Some(s), Some(mode)) = (&reply.mode_net, &self.mode) {
            let or = |k: &str, d: Value| s.get(k).filter(|v| !v.is_null()).cloned().unwrap_or(d);
            let mark = vec![or("events", Value::Null), or("resets", json!(0)), or("phase", json!("")), or("it", json!("")), or("over", Value::Null)];
            if now >= self.next_mode || self.mode_mark.as_ref() != Some(&mark) {
                self.next_mode = now + 1000.0 / MODE_HZ;
                self.mode_mark = Some(mark);
                out.push(NetEvent::Mode { data: mode.to_wire(s, &vof) });
            }
        }
        // The state of the trucks this machine judges (a mode that judges each where it is driven): at MODE_HZ, at once
        // on a change that must be heard (`mark`), as this player's vehicle.
        if let (Some(s), Some(mode)) = (&reply.mode_own, &self.mode) {
            let mark = s.get("mark").cloned().unwrap_or(Value::Null);
            if now >= self.next_own || self.own_mark.as_ref() != Some(&mark) {
                if let Some(data) = mode.own_to_wire(s, &vof) {
                    self.next_own = now + 1000.0 / MODE_HZ;
                    self.own_mark = Some(mark);
                    out.push(NetEvent::ModeTruck { vehicle: vof(0), data });
                }
            }
        }
        // Wheels damage: each owned truck's wheels, at once on a lost wheel or a repair, the wear alone at WHEEL_WEAR_HZ.
        for w in &reply.wheels_own {
            let i = w.truck as usize;
            if !self.owned.get(i).copied().unwrap_or(false) || self.gone.contains(&i) {
                continue;
            }
            let mark = WheelsMark { mark: (w.lost, w.axles, w.repairs, w.pits), wear: w.wear.clone().unwrap_or_default() };
            if let Some(last) = &self.sent_wheels[i] {
                if last.mark == mark.mark && (last.wear == mark.wear || now < self.next_wear[i]) {
                    continue;
                }
            } else if w.lost == 0 && w.axles == 0 && w.repairs.unwrap_or(0) == 0 && mark.wear.iter().all(|&v| v >= 1.0) {
                self.sent_wheels[i] = Some(mark);
                continue;
            }
            self.sent_wheels[i] = Some(mark);
            self.next_wear[i] = now + 1000.0 / WHEEL_WEAR_HZ;
            out.push(NetEvent::Wheels(Wheels { truck: vof(i), ..w.clone() }));
        }
        for i in 0..self.vehicle_of.len() {
            if !self.owned[i] {
                continue;
            }
            if let Some(r) = race {
                if let (Some(rt), true) = (r.trucks.get(i), r.started) {
                    // The pass the truck has just made: its next checkpoint changed, or it finished a lap (0x0b).
                    let mark = (rt.laps, rt.checkpoint);
                    match self.sent_next[i] {
                        None => self.sent_next[i] = Some(mark),
                        Some(m) if m != mark => {
                            self.sent_next[i] = Some(mark);
                            // The split: race time since the truck's last pass (to the frame).
                            let split = (r.clock - self.last_pass[i]).max(0.0);
                            self.last_pass[i] = r.clock;
                            out.push(NetEvent::Split {
                                vehicle: self.vehicle_of[i],
                                next: Some(rt.checkpoint as i64),
                                crossed: Some(self.heading[i] as i64),
                                split,
                            });
                        }
                        Some(_) => {}
                    }
                    self.heading[i] = rt.checkpoint;
                }
            }
            let code = damage_code(i);
            let parts = reply.parts.get(i).copied().flatten();
            if code != self.sent_damage[i] || parts.is_some_and(|p| p != self.sent_parts[i]) {
                self.sent_damage[i] = code;
                self.sent_parts[i] = parts.unwrap_or(self.sent_parts[i]);
                out.push(NetEvent::Damage { vehicle: self.vehicle_of[i], code, parts });
            }
        }
        // A CP4 room, or a drag weekend's pass: each owned truck's progress, after its split (0x0b then 0x26, as CP4 sends them), and the hits
        // this machine's trucks dealt the others' copies.
        for p in &reply.net_progress {
            if self.owned.get(p.truck).copied().unwrap_or(false) && !self.gone.contains(&p.truck) {
                out.push(NetEvent::Progress { vehicle: self.vehicle_of[p.truck], segments: p.segments, total: p.total });
            }
        }
        for h in &reply.net_hits {
            let (src, tgt) = (self.owned.get(h.source).copied(), self.owned.get(h.target).copied());
            // A departed truck is nobody's: no hit is sent on it (CP4 drops one naming it).
            if src == Some(true) && tgt == Some(false) && !self.gone.contains(&h.target) {
                out.push(NetEvent::Collision { vehicle: self.vehicle_of[h.source], target: self.vehicle_of[h.target], linear: h.linear, angular: h.angular, rtt: None });
            }
        }
        out
    }

    /// The commands for the session since the last call (`commands()`; send them with the next tick).
    pub fn commands(&mut self) -> Vec<NetCommand> {
        std::mem::take(&mut self.pending)
    }
    /// What the screen must show since the last call (`effects()`).
    pub fn effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.shown)
    }
    /// `localOf(vehicle)`.
    pub fn local_of(&self, vehicle: u32) -> Option<usize> {
        self.local_of.get(&vehicle).copied()
    }
    /// `vehicleOf(local)`.
    pub fn vehicle_of(&self, local: usize) -> Option<u32> {
        self.vehicle_of.get(local).copied()
    }
    /// `owned(local)`.
    pub fn owned(&self, local: usize) -> bool {
        self.owned.get(local).copied().unwrap_or(false)
    }
    /// `isGone(local)`.
    pub fn is_gone(&self, local: usize) -> bool {
        self.gone.contains(&local)
    }
    /// `authority(on)`: this machine now decides the extension's state (the room's owner left), or no longer does.
    pub fn authority(&mut self, on: bool) {
        self.pending.push(NetCommand::ModeAuthority(on));
    }
    /// `local(kind, extra)`: our own truck's horn, YeeHaw or headlights, to send at once.
    pub fn local(&self, e: LocalEvent) -> NetEvent {
        let vehicle = self.vehicle_of.first().copied().unwrap_or(0);
        match e {
            LocalEvent::Horn => NetEvent::Horn { vehicle },
            LocalEvent::Yeehaw => NetEvent::Yeehaw { vehicle },
            LocalEvent::Lights { lamps } => NetEvent::Lights { vehicle, lamps },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRANTS: [NetEntrant; 3] = [NetEntrant { vehicle: 2, owned: true }, NetEntrant { vehicle: 1, owned: false }, NetEntrant { vehicle: 3, owned: false }];

    fn race(rate: f64) -> NetRace {
        NetRace::new(&ENTRANTS, rate, None, Box::new(|| 0.0))
    }
    fn net_state(truck: usize) -> NetState {
        NetState {
            truck,
            pos: [1.0, 2.0, 3.0],
            bvel: [0.0, 0.0, 10.0],
            euler: [0.0, 0.0, 1.0],
            steer: 0.0,
            throttle: 1.0,
            brake_rear: 0.0,
            brake_front: 0.0,
            gear: 4,
            auto_shift: true,
            score: 0.0,
            tick: 0,
        }
    }
    fn reply() -> TickReply {
        TickReply {
            net: Some(vec![net_state(0)]),
            race: Some(RaceProgress { started: true, clock: 10.0, trucks: vec![TruckProgress::default(); 3] }),
            ..TickReply::default()
        }
    }
    fn state(vehicle: u32) -> NetEvent {
        NetEvent::State(TruckState { vehicle, ..TruckState::default() })
    }
    fn kinds(v: &[NetEvent]) -> Vec<&'static str> {
        v.iter().map(NetEvent::kind).collect()
    }

    #[test]
    fn our_trucks_state_goes_out_at_the_send_rate_by_vehicle_number() {
        let mut net = race(4.0);
        let mut sent = Vec::new();
        let mut ms = 0.0;
        while ms <= 1000.0 {
            sent.extend(net.collect(&reply(), ms, |_| 0).into_iter().filter(|e| e.kind() == "state"));
            ms += 1000.0 / 60.0;
        }
        assert_eq!(sent.len(), 5, "4 a second, the first at once");
        let NetEvent::State(a) = &sent[0] else { unreachable!() };
        let NetEvent::State(b) = &sent[1] else { unreachable!() };
        assert_eq!(a.vehicle, 2);
        assert!(b.seq > a.seq);
    }

    #[test]
    fn a_remote_state_becomes_a_command_for_its_local_truck_our_own_and_unknown_vehicles_are_ignored() {
        let mut net = race(4.0);
        assert!(net.receive(&state(3)));
        assert!(!net.receive(&state(2)));
        assert!(!net.receive(&state(7)));
        let cmds = net.commands();
        assert_eq!(cmds.len(), 1);
        assert!(matches!(&cmds[0], NetCommand::Sim(Command::Remote(u)) if u[0].truck == 2));
        assert!(net.commands().is_empty());
    }

    #[test]
    fn start_positions_are_put_in_local_order_the_race_starts_once() {
        let mut net = race(4.0);
        let positions = (0..9).map(|i| Some([f64::from(i), 0.0, 0.0])).collect();
        net.receive(&NetEvent::Positions(positions));
        assert!(net.receive(&NetEvent::Go));
        assert!(!net.receive(&NetEvent::Go));
        let cmds = net.commands();
        let NetCommand::Sim(Command::StartPositions(p)) = &cmds[0] else { panic!("{cmds:?}") };
        assert_eq!(p.iter().map(|x| x.unwrap()[0]).collect::<Vec<_>>(), vec![2.0, 1.0, 3.0]);
        assert!(matches!(cmds[1], NetCommand::Sim(Command::RaceStart)));
    }

    #[test]
    fn a_leavers_truck_is_handed_to_the_autopilot_and_its_updates_stop_counting() {
        let mut net = race(4.0);
        net.receive(&NetEvent::Gone { vehicle: 1 });
        assert!(!net.receive(&state(1)));
        let cmds = net.commands();
        assert_eq!(cmds.len(), 1);
        assert!(matches!(cmds[0], NetCommand::Sim(Command::HandOver(1))));
        assert_eq!(net.effects(), vec![Effect::Gone { truck: 1 }]);
    }

    #[test]
    fn a_checkpoint_pass_and_a_damage_change_are_sent_once() {
        let mut net = race(4.0);
        net.collect(&reply(), 0.0, |_| 0);
        let mut r = reply();
        r.race.as_mut().unwrap().clock = 25.0;
        r.race.as_mut().unwrap().trucks[0] = TruckProgress { laps: 0, checkpoint: 1 };
        let out: Vec<NetEvent> = net.collect(&r, 10.0, |_| 0b1001).into_iter().filter(|e| e.kind() != "state").collect();
        assert_eq!(out, vec![NetEvent::Split { vehicle: 2, next: Some(1), crossed: Some(0), split: 25.0 }, NetEvent::Damage { vehicle: 2, code: 9, parts: None }]);
        assert!(net.collect(&r, 20.0, |_| 0b1001).into_iter().all(|e| e.kind() == "state"));
    }

    #[test]
    fn a_destructible_trucks_parts_go_with_its_damage() {
        let mut net = race(4.0);
        let with = |off, hanging| TickReply { parts: vec![Some(PartsState { off, hanging }), None], ..reply() };
        let damage = |out: Vec<NetEvent>| out.into_iter().filter(|e| e.kind() == "damage").collect::<Vec<_>>();
        assert!(damage(net.collect(&with(0, 0), 0.0, |_| 0)).is_empty(), "whole at the start: nothing to say");
        let sent = damage(net.collect(&with(1, 4), 10.0, |_| 0));
        assert_eq!(sent, vec![NetEvent::Damage { vehicle: 2, code: 0, parts: Some(PartsState { off: 1, hanging: 4 }) }]);
        assert!(damage(net.collect(&with(1, 4), 20.0, |_| 0)).is_empty(), "once");
        // Across the room and into the other machine's session, and nothing of them where the truck has none.
        let e = sent[0].to_room();
        assert_eq!(e, json!({ "kind": "damage", "vehicle": 2, "code": 0, "parts": 1, "hanging": 4 }));
        assert_eq!(NetEvent::from_room(&e).as_ref(), Some(&sent[0]));
        assert_eq!(NetEvent::from_room(&json!({ "kind": "damage", "vehicle": 1, "code": 3 })), Some(NetEvent::Damage { vehicle: 1, code: 3, parts: None }));
        net.receive(&NetEvent::Damage { vehicle: 1, code: 3, parts: Some(PartsState { off: 2, hanging: 0 }) });
        assert!(matches!(net.commands()[..], [NetCommand::Sim(Command::PartsOwn { truck: 1, off: 2, hanging: 0 })]));
        assert_eq!(net.effects(), vec![Effect::Damage { truck: 1, code: 3 }]);
    }

    #[test]
    fn remote_horn_yeehaw_damage_and_lights_are_effects_by_local_index() {
        let mut net = race(4.0);
        net.receive(&NetEvent::Horn { vehicle: 3 });
        net.receive(&NetEvent::Damage { vehicle: 1, code: 5, parts: None });
        assert!(net.commands().is_empty(), "a sender that knows no parts leaves them");
        assert_eq!(net.effects(), vec![Effect::Horn { truck: 2 }, Effect::Damage { truck: 1, code: 5 }]);
    }

    #[test]
    fn wheels_damage_an_owned_trucks_wheels_go_out_at_once_on_a_lost_wheel_the_wear_alone_at_most_once_a_second() {
        let mut net = race(4.0);
        let wheels = |lost: u32, wear: [f64; 4], repairs: u32| TickReply {
            wheels_own: vec![Wheels { truck: 0, lost, axles: 0, wear: Some(wear.to_vec()), repairs: Some(repairs), pits: Some(0) }],
            ..reply()
        };
        let count = |v: Vec<NetEvent>| v.iter().filter(|e| e.kind() == "wheels").count();
        assert_eq!(count(net.collect(&wheels(0, [1.0; 4], 0), 0.0, |_| 0)), 0, "whole wheels at the start: nothing to say");
        let lost: Vec<NetEvent> = net.collect(&wheels(2, [1.0, 0.0, 1.0, 1.0], 0), 10.0, |_| 0).into_iter().filter(|e| e.kind() == "wheels").collect();
        assert_eq!(lost, vec![NetEvent::Wheels(Wheels { truck: 2, lost: 2, axles: 0, wear: Some(vec![1.0, 0.0, 1.0, 1.0]), repairs: Some(0), pits: Some(0) })]);
        assert_eq!(count(net.collect(&wheels(2, [0.9, 0.0, 1.0, 1.0], 0), 500.0, |_| 0)), 0, "wear only, too soon");
        assert_eq!(count(net.collect(&wheels(2, [0.9, 0.0, 1.0, 1.0], 0), 1100.0, |_| 0)), 1);
        assert_eq!(count(net.collect(&wheels(0, [1.0; 4], 1), 1200.0, |_| 0)), 1, "a repair at once");
    }

    #[test]
    fn wheels_damage_another_machines_trucks_wheels_become_a_command_for_its_local_truck() {
        let mut net = race(4.0);
        let w = Wheels { truck: 3, lost: 1, axles: 0, wear: Some(vec![0.0, 1.0, 1.0, 1.0]), repairs: Some(0), pits: Some(0) };
        assert!(net.receive(&NetEvent::Wheels(w.clone())));
        assert!(!net.receive(&NetEvent::Wheels(Wheels { truck: 2, wear: None, repairs: None, pits: None, ..w.clone() })), "our own truck");
        let cmds = net.commands();
        let NetCommand::WheelsOwn(list) = &cmds[0] else { panic!("{cmds:?}") };
        assert_eq!(list, &vec![Wheels { truck: 2, ..w }]);
    }

    #[test]
    fn a_cp4_room_states_stamped_on_arrival_progress_and_hits_to_the_session_ours_out_after_the_splits() {
        let mut net = NetRace::new(&ENTRANTS, f64::INFINITY, None, Box::new(|| 1234.0));
        net.receive(&NetEvent::State(TruckState { vehicle: 3, tick: 9, sender: Some(77), ..TruckState::default() }));
        net.receive(&NetEvent::Progress { vehicle: 3, segments: 5, total: 12.5 });
        assert!(net.receive(&NetEvent::Collision { vehicle: 3, target: 2, linear: [1.0, 2.0, 3.0], angular: [0.0; 3], rtt: Some(0.08) }));
        assert!(!net.receive(&NetEvent::Collision { vehicle: 3, target: 3, linear: [1.0, 2.0, 3.0], angular: [0.0; 3], rtt: None }), "a hit on a truck we do not drive");
        let cmds = net.commands();
        let NetCommand::Sim(Command::Remote(u)) = &cmds[0] else { panic!() };
        assert_eq!((u[0].at_ms, u[0].tick, u[0].sender), (Some(1234.0), Some(9), Some(77)));
        assert!(matches!(cmds[1], NetCommand::Sim(Command::Progress { truck: 2, segments, total }) if segments == 5.0 && total == 12.5));
        let NetCommand::Sim(Command::Collision(h)) = &cmds[2] else { panic!() };
        assert_eq!((h.target, h.source, h.linear, h.rtt), (0, 2, [1.0, 2.0, 3.0], 0.08));
        let r = TickReply {
            net: Some(vec![net_state(0)]),
            net_progress: vec![NetProgress { truck: 0, segments: 3, total: 0.0 }],
            net_hits: vec![NetHit { target: 2, source: 0, linear: [4.0, 0.0, 0.0], angular: [0.0; 3] }],
            ..TickReply::default()
        };
        let out = net.collect(&r, 0.0, |_| 0);
        assert_eq!(kinds(&out), vec!["state", "progress", "collision"]);
        assert_eq!((out[1].vehicle(), out[2].vehicle()), (Some(2), Some(2)));
        assert!(matches!(out[2], NetEvent::Collision { target: 3, .. }));
        // Every reply's states go (the session sends one a tick).
        assert_eq!(net.collect(&TickReply { net: Some(vec![net_state(0)]), ..TickReply::default() }, 1.0, |_| 0).len(), 1);
    }

    #[test]
    fn room_events_read_and_write_as_the_room_protocol_has_them() {
        let e = json!({ "kind": "wheels", "vehicle": 3, "lost": 1, "axles": 0, "wear": [0, 1, 1, 1] });
        let w = NetEvent::from_room(&e).unwrap();
        assert_eq!(w.to_room(), json!({ "kind": "wheels", "vehicle": 3, "lost": 1, "axles": 0, "wear": [0.0, 1.0, 1.0, 1.0] }));
        assert_eq!(NetEvent::from_room(&json!({ "kind": "split", "vehicle": 3, "next": 1, "split": 12.5 })), Some(NetEvent::Split { vehicle: 3, next: Some(1), crossed: None, split: 12.5 }));
        assert_eq!(NetEvent::Split { vehicle: 3, next: Some(1), crossed: None, split: 12.5 }.to_room(), json!({ "kind": "split", "vehicle": 3, "next": 1, "split": 12.5 }));
        assert_eq!(NetEvent::Go.to_room(), json!({ "kind": "go" }));
        assert_eq!(NetEvent::from_room(&json!({ "kind": "positions", "positions": [null, [1, 2, 3]] })), Some(NetEvent::Positions(vec![None, Some([1.0, 2.0, 3.0])])));
        assert_eq!(NetEvent::from_room(&json!({ "kind": "whatever" })), None);
    }

    // tests/net-race.test.mjs
    #[test]
    fn a_cp4_room_a_departed_truck_keeps_playing_the_hosts_states_on_a_joiner_nothing_of_its_progress_is_taken() {
        let mut net = NetRace::new(&ENTRANTS, f64::INFINITY, None, Box::new(|| 0.0)).departed_to_host(Box::new(|| false));
        net.receive(&NetEvent::Gone { vehicle: 1 });
        assert_eq!(net.effects(), vec![Effect::Gone { truck: 1 }]);
        assert!(net.receive(&NetEvent::State(TruckState { vehicle: 1, sender: Some(5), ..TruckState::default() })), "the host's 0x02 for it");
        assert!(!net.receive(&NetEvent::Progress { vehicle: 1, segments: 4, total: 9.0 }));
        assert!(!net.receive(&NetEvent::Split { vehicle: 1, next: Some(2), crossed: None, split: 9.0 }));
        let cmds = net.commands();
        assert_eq!(cmds.len(), 1, "no hand-over: the host drives it");
        assert!(matches!(cmds[0], NetCommand::Sim(Command::Remote(_))));
        // No hit is sent on a truck nobody owns.
        let r = TickReply { net: Some(vec![]), net_hits: vec![NetHit { target: 1, source: 0, linear: [4.0, 0.0, 0.0], angular: [0.0; 3] }], ..TickReply::default() };
        assert_eq!(net.collect(&r, 0.0, |_| 0).iter().filter(|e| e.kind() == "collision").count(), 0);
    }

    #[test]
    fn a_cp4_room_the_host_drives_a_departed_truck_and_sends_its_state_only_a_new_host_takes_over_every_departed_one() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let hand_overs = |cmds: Vec<NetCommand>| -> Vec<usize> {
            cmds.iter().map(|c| if let NetCommand::Sim(Command::HandOver(i)) = c { *i } else { panic!("{c:?}") }).collect()
        };
        let mut net = NetRace::new(&ENTRANTS, f64::INFINITY, None, Box::new(|| 0.0)).departed_to_host(Box::new(|| true));
        net.receive(&NetEvent::Gone { vehicle: 1 });
        assert_eq!(hand_overs(net.commands()), vec![1]);
        assert!(!net.receive(&NetEvent::State(TruckState { vehicle: 1, ..TruckState::default() })), "ours to drive now");
        let r = TickReply {
            net: Some(vec![net_state(0), NetState { pos: [5.0, 0.0, 0.0], ..net_state(1) }]),
            net_progress: vec![NetProgress { truck: 1, segments: 3, total: 0.0 }],
            race: Some(RaceProgress {
                started: true,
                clock: 10.0,
                trucks: vec![TruckProgress { laps: 0, checkpoint: 0 }, TruckProgress { laps: 0, checkpoint: 1 }, TruckProgress::default()],
            }),
            ..TickReply::default()
        };
        let out = net.collect(&r, 0.0, |_| 0);
        let states: Vec<Option<u32>> = out.iter().filter(|e| e.kind() == "state").map(|e| e.vehicle()).collect();
        assert_eq!(states, vec![Some(2), Some(1)], "its 0x02 goes with ours");
        assert!(!out.iter().filter(|e| e.kind() != "state").any(|e| e.vehicle() == Some(1)), "never its 0x0b or 0x26");
        // Another machine: the host (vehicle 3) leaves, then this machine becomes host.
        let host = Arc::new(AtomicBool::new(false));
        let h = host.clone();
        let mut joiner = NetRace::new(&ENTRANTS, f64::INFINITY, None, Box::new(|| 0.0)).departed_to_host(Box::new(move || h.load(Ordering::Relaxed)));
        joiner.receive(&NetEvent::Gone { vehicle: 1 });
        joiner.receive(&NetEvent::Gone { vehicle: 3 });
        assert!(joiner.commands().is_empty());
        host.store(true, Ordering::Relaxed);
        joiner.became_host();
        assert_eq!(hand_overs(joiner.commands()), vec![1, 2]);
    }
}
