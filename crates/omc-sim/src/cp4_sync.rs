//! Port of OpenMTM2's `src/net/cp4-sync.js`, its session-facing parts: Community Patch 4's remote-truck playback
//! (docs/CP4_EXE_ANALYSIS.md 18.2, read from beta 0.54; the CP4 developer published no source code) and the hit
//! check and budget for a received collision (18.3).
//!
//! A buffer of each remote truck's poses by its sender's tick, a clock offset and a playback clock per sender, the
//! 97th-percentile delay, the collision lead, the sampler, and the fading correction. Times: `now` is this machine's
//! clock; a sample's time is the sender's, its tick x T; the playback clock and the pin time are in sender time.

use openphotex_sim::mtm2::{hypot3, max, min};
use std::collections::HashMap;

/// One tick: 0xa3d / 65536 s, 25 a second.
pub const T: f64 = 2621.0 / 65536.0;
pub const BUFFER: usize = 32;
const LATE_RING: usize = 128;
const RESYNC_S: f64 = 1.0;
const GAP_FLUSH_S: f64 = 2.0;
const SAME_S: f64 = 0.001;
const INSERT_EPS_S: f64 = 0.0005;
const REBASE_S: f64 = 1.0;
const REBASE_MIN: usize = 8;
const WINDOW_S: f64 = 2.5;
const P97: f64 = 0.97;
const ONE_TICK_S: f64 = 0.04;
const MARGIN_S: f64 = 0.010;
const DELAY_MIN_S: f64 = 0.0499933;
const DELAY_MAX_S: f64 = 0.3;
const DELAY_FEW_S: f64 = 0.1;
const SNAP_CLOCK_S: f64 = 0.5;
const SLEW: f64 = 0.1;
const LEAD_MAX_S: f64 = 0.25;
const EXTRAP_MAX_S: f64 = 0.2;
const ANGLE_EXTRAP_GAP_S: f64 = 0.02;
const CORR_MOVE_FT: f64 = 0.01;
const CORR_TURN: f64 = 0.001;
const CORR_MAX_FT: f64 = 20.0;
const CORR_FADE_S: f64 = 0.15;
/// A computer truck with no packet for this long is left to this machine's own driving.
pub const STALE_S: f64 = 0.5;
const PIN_RATE: f64 = 25.0042;
const PIN_MOVE_FT: f64 = 20.0;
const PIN_SPEED: f64 = 300.0;

fn wrap_pi(a: f64) -> f64 {
    a.sin().atan2(a.cos())
}
fn lerp_angle(a: f64, b: f64, f: f64) -> f64 {
    a + wrap_pi(b - a) * f
}

type V3 = [f64; 3];

#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    time: f64,
    tick: i64,
    pos: V3,
    euler: V3,
}

/// A pose from a buffer: position, angles, world velocity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub pos: V3,
    pub euler: V3,
    pub vel: V3,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Correction {
    pos: V3,
    euler: V3,
    at: f64,
}

#[derive(Debug, Clone, Copy)]
struct Late {
    err: f64,
    at: f64,
}

#[derive(Debug, Clone, Default)]
struct Sender {
    offset: Option<f64>,
    late: Vec<Late>,
    delay: f64,
    clock: Option<f64>,
    lead: f64,
    trucks: Vec<usize>,
}

#[derive(Debug, Clone, Default)]
struct TruckBuf {
    buffer: Vec<Sample>,
    sender: Option<i64>,
    last_at: f64,
    drawn: Option<Correction>,
    led: Option<Correction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Drawn,
    Led,
}

/// An older pose a packet carries: its age in ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OldPose {
    pub age: i64,
    pub pos: V3,
    pub euler: V3,
}

/// A truck state packet.
#[derive(Debug, Clone)]
pub struct Packet {
    pub truck: usize,
    pub sender: i64,
    pub tick: i64,
    pub pos: V3,
    pub euler: V3,
    pub poses: Vec<OldPose>,
}

/// How a packet was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Received {
    Ok,
    Reordered,
    Stale,
}

/// The pin before a step: the pose at playback + lead with its correction, and the move over the next tick as a
/// world velocity (None when over 20 ft or 300 ft/s).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pin {
    pub pose: Pose,
    pub pin_vel: Option<V3>,
    pub time: f64,
}

#[derive(Debug, Clone)]
pub struct Cp4Sync {
    half: f64,
    interp_delay_ms: f64,
    collide_lead_ms: f64,
    senders: Vec<(i64, Sender)>,
    trucks: HashMap<usize, TruckBuf>,
}

pub fn create_cp4_sync(world_ft: f64, interp_delay_ms: f64, collide_lead_ms: f64) -> Cp4Sync {
    Cp4Sync { half: world_ft / 2.0, interp_delay_ms, collide_lead_ms, senders: Vec::new(), trucks: HashMap::new() }
}

fn velocity(a: &Sample, b: &Sample) -> V3 {
    let dt = b.time - a.time;
    if dt > 0.0 { [(b.pos[0] - a.pos[0]) / dt, (b.pos[1] - a.pos[1]) / dt, (b.pos[2] - a.pos[2]) / dt] } else { [0.0; 3] }
}

/// The pose at sender time `time` from a buffer: interpolated, held before the oldest, extrapolated after the newest.
fn sample(buffer: &[Sample], time: f64) -> Option<Pose> {
    let n = buffer.len();
    if n == 0 {
        return None;
    }
    let (first, last) = (&buffer[0], &buffer[n - 1]);
    if time <= first.time {
        return Some(Pose { pos: first.pos, euler: first.euler, vel: if n > 1 { velocity(first, &buffer[1]) } else { [0.0; 3] } });
    }
    if time >= last.time {
        let prev = if n >= 2 { Some(&buffer[n - 2]) } else { None };
        let gap = prev.map_or(0.0, |p| last.time - p.time);
        let v = match prev {
            Some(p) if gap > SAME_S => velocity(p, last),
            _ => [0.0; 3],
        };
        let e = min(time - last.time, EXTRAP_MAX_S);
        let mut euler = last.euler;
        if let Some(p) = prev {
            if gap >= ANGLE_EXTRAP_GAP_S {
                for k in 0..3 {
                    euler[k] = last.euler[k] + wrap_pi(last.euler[k] - p.euler[k]) / gap * e;
                }
            }
        }
        euler[0] = wrap_pi(euler[0]);
        euler[1] = wrap_pi(euler[1]);
        return Some(Pose { pos: [last.pos[0] + v[0] * e, last.pos[1] + v[1] * e, last.pos[2] + v[2] * e], euler, vel: v });
    }
    let mut k = 1;
    while buffer[k].time < time {
        k += 1;
    }
    let (a, b) = (&buffer[k - 1], &buffer[k]);
    let span = b.time - a.time;
    let f = if span <= 0.0001 { 1.0 } else { (time - a.time) / span };
    let mut pos = [0.0; 3];
    let mut euler = [0.0; 3];
    for j in 0..3 {
        pos[j] = a.pos[j] + (b.pos[j] - a.pos[j]) * f;
        euler[j] = lerp_angle(a.euler[j], b.euler[j], f);
    }
    Some(Pose { pos, euler, vel: velocity(a, b) })
}

impl Cp4Sync {
    fn sender_mut(&mut self, id: i64) -> &mut Sender {
        if let Some(i) = self.senders.iter().position(|(k, _)| *k == id) {
            return &mut self.senders[i].1;
        }
        self.senders.push((id, Sender { delay: DELAY_FEW_S, ..Sender::default() }));
        &mut self.senders.last_mut().expect("just pushed").1
    }
    fn sender(&self, id: i64) -> Option<&Sender> {
        self.senders.iter().find(|(k, _)| *k == id).map(|(_, s)| s)
    }
    fn far(&self, a: &Sample, b: &Sample) -> bool {
        (a.pos[0] - b.pos[0]).abs() > self.half || (a.pos[2] - b.pos[2]).abs() > self.half
    }

    /// A slot's pose (drawn or led) with its fading correction at `now`.
    fn corrected(&self, t: &TruckBuf, slot: Slot, time: f64, now: f64) -> Option<Pose> {
        let raw = sample(&t.buffer, time)?;
        let c = match slot {
            Slot::Drawn => t.drawn,
            Slot::Led => t.led,
        };
        let Some(c) = c else { return Some(raw) };
        let w = max(0.0, min(1.0, 1.0 - (now - c.at) / CORR_FADE_S));
        if w <= 0.0 {
            return Some(raw);
        }
        let mut out = raw;
        for k in 0..3 {
            out.pos[k] += c.pos[k] * w;
            out.euler[k] += c.euler[k] * w;
        }
        Some(out)
    }

    fn insert(&self, t: &mut TruckBuf, s: Sample) -> bool {
        let b = &t.buffer;
        if b.is_empty() || b.iter().any(|x| x.tick == s.tick) {
            return false;
        }
        if s.time <= b[0].time + INSERT_EPS_S || s.time > b[b.len() - 1].time + GAP_FLUSH_S {
            return false;
        }
        let k = b.iter().position(|x| x.time > s.time).unwrap_or(b.len());
        let before = if k > 0 { b.get(k - 1) } else { None };
        let after = b.get(k);
        if before.is_some_and(|x| (s.time - x.time).abs() < INSERT_EPS_S) || after.is_some_and(|x| (x.time - s.time).abs() < INSERT_EPS_S) {
            return false;
        }
        if before.is_some_and(|x| self.far(x, &s)) || after.is_some_and(|x| self.far(x, &s)) {
            return false;
        }
        t.buffer.insert(k, s);
        if t.buffer.len() > BUFFER {
            t.buffer.remove(0);
        }
        true
    }

    fn append(&self, t: &mut TruckBuf, s: Sample) -> bool {
        if let Some(newest) = t.buffer.last() {
            if self.far(newest, &s) || s.time - newest.time > GAP_FLUSH_S {
                t.buffer.clear();
            }
        }
        match t.buffer.last().copied() {
            Some(last) if s.time >= last.time => {
                if s.time - last.time < SAME_S {
                    let n = t.buffer.len();
                    t.buffer[n - 1] = s;
                } else {
                    t.buffer.push(s);
                }
            }
            None => t.buffer.push(s),
            Some(_) => return self.insert(t, s),
        }
        if t.buffer.len() > BUFFER {
            t.buffer.remove(0);
        }
        true
    }

    /// After a packet: each slot's jump between the pose it showed and the new raw one, kept to fade out.
    fn correct(t: &mut TruckBuf, slot: Slot, time: f64, before: Option<Pose>, now: f64) {
        let (Some(before), Some(after)) = (before, sample(&t.buffer, time)) else { return };
        let mut dp = [0.0; 3];
        let mut de = [0.0; 3];
        for k in 0..3 {
            dp[k] = before.pos[k] - after.pos[k];
            de[k] = wrap_pi(before.euler[k] - after.euler[k]);
        }
        let mv = hypot3(dp[0], dp[1], dp[2]);
        let turn = de[0].abs() + de[1].abs() + de[2].abs();
        if mv < CORR_MOVE_FT && turn < CORR_TURN {
            return;
        }
        let c = if mv <= CORR_MAX_FT { Some(Correction { pos: dp, euler: de, at: now }) } else { None };
        match slot {
            Slot::Drawn => t.drawn = c,
            Slot::Led => t.led = c,
        }
    }

    /// The sender's delay target from its lateness ring (the rebase first).
    fn retarget(&mut self, id: i64, now: f64) {
        let interp = self.interp_delay_ms;
        let s = self.sender_mut(id);
        let recent: Vec<f64> = s.late.iter().filter(|x| now - x.at <= REBASE_S).map(|x| x.err).collect();
        if recent.len() >= REBASE_MIN {
            let least = recent.iter().copied().fold(f64::INFINITY, min);
            if least > T {
                s.offset = s.offset.map(|o| o + least);
                for x in s.late.iter_mut() {
                    x.err -= least;
                }
            }
        }
        if interp > 0.0 {
            s.delay = interp / 1000.0;
            return;
        }
        let mut window: Vec<f64> = s.late.iter().filter(|x| now - x.at <= WINDOW_S).map(|x| x.err).collect();
        window.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        if window.len() < REBASE_MIN {
            s.delay = DELAY_FEW_S;
            return;
        }
        let p97 = window[((P97 * window.len() as f64).ceil() as usize).max(1) - 1];
        s.delay = max(DELAY_MIN_S, min(DELAY_MAX_S, p97 + ONE_TICK_S + MARGIN_S));
    }

    /// A resync: the sender's offset taken again, its trucks' buffers and its lateness cleared.
    fn resync(&mut self, id: i64, offset: f64) {
        let s = self.sender_mut(id);
        s.offset = Some(offset);
        s.late.clear();
        s.clock = None;
        let list = s.trucks.clone();
        for i in list {
            if let Some(t) = self.trucks.get_mut(&i) {
                t.buffer.clear();
                t.drawn = None;
                t.led = None;
            }
        }
    }

    /// One truck state packet arriving at `at`.
    pub fn receive(&mut self, p: &Packet, at: f64) -> Received {
        {
            let s = self.sender_mut(p.sender);
            if !s.trucks.contains(&p.truck) {
                s.trucks.push(p.truck);
            }
        }
        let t = self.trucks.entry(p.truck).or_insert_with(|| TruckBuf { last_at: f64::NEG_INFINITY, ..TruckBuf::default() });
        t.sender = Some(p.sender);
        t.last_at = at;
        let drawn_time = self.playback(p.truck, at);
        let led_time = drawn_time + self.sender(p.sender).map_or(0.0, |s| s.lead);
        let tb = self.trucks.get(&p.truck).expect("made above").clone();
        let drawn_before = self.corrected(&tb, Slot::Drawn, drawn_time, at);
        let led_before = self.corrected(&tb, Slot::Led, led_time, at);
        let time = if p.tick != 0 {
            let ts = p.tick as f64 * T;
            let offset = self.sender(p.sender).and_then(|s| s.offset);
            let err = match offset {
                None => f64::INFINITY,
                Some(o) => (at - ts) - o,
            };
            if offset.is_none() || err.abs() > RESYNC_S {
                self.resync(p.sender, at - ts);
            } else {
                let s = self.sender_mut(p.sender);
                let o = s.offset.expect("an offset") + if err >= 0.0 { 0.02 * err } else { 0.3 * err };
                s.offset = Some(o);
                s.late.push(Late { err: (at - ts) - o, at });
                if s.late.len() > LATE_RING {
                    s.late.remove(0);
                }
                self.retarget(p.sender, at);
            }
            ts
        } else {
            at - self.sender(p.sender).and_then(|s| s.offset).unwrap_or(at)
        };
        let mut t = self.trucks.remove(&p.truck).expect("made above");
        let last = t.buffer.last().copied();
        if p.tick != 0 && last.is_some_and(|l| l.tick == p.tick) {
            self.trucks.insert(p.truck, t);
            return Received::Stale;
        }
        // The older poses fill a lost tick: theta and phi wrapped, psi as it is.
        if p.tick != 0 && self.sender(p.sender).is_some_and(|s| s.offset.is_some()) && !t.buffer.is_empty() && p.poses.len() <= 2 {
            for old in p.poses.iter().rev() {
                if old.age == 0 || old.age >= p.tick {
                    continue;
                }
                let s = Sample {
                    time: (p.tick - old.age) as f64 * T,
                    tick: p.tick - old.age,
                    pos: old.pos,
                    euler: [wrap_pi(old.euler[0]), wrap_pi(old.euler[1]), old.euler[2]],
                };
                self.insert(&mut t, s);
            }
        }
        let kept = self.append(&mut t, Sample { time, tick: p.tick, pos: p.pos, euler: p.euler });
        if !kept {
            self.trucks.insert(p.truck, t);
            return Received::Stale;
        }
        Self::correct(&mut t, Slot::Drawn, drawn_time, drawn_before, at);
        Self::correct(&mut t, Slot::Led, led_time, led_before, at);
        self.trucks.insert(p.truck, t);
        if last.is_some_and(|l| time < l.time) { Received::Reordered } else { Received::Ok }
    }

    /// Each frame: every sender's playback clock and collision lead, `dt` the frame's seconds.
    pub fn frame(&mut self, now: f64, dt: f64) {
        let lead_ms = self.collide_lead_ms;
        for (_, s) in self.senders.iter_mut() {
            let Some(offset) = s.offset else { continue };
            let want = (now - offset) - s.delay;
            match s.clock {
                Some(c) if (want - c).abs() <= SNAP_CLOCK_S => {
                    s.clock = Some(c + dt + max(-SLEW * dt, min(SLEW * dt, want - (c + dt))));
                }
                _ => s.clock = Some(want),
            }
            let applied = (now - offset) - s.clock.expect("set above");
            let target = max(0.0, min(LEAD_MAX_S, if lead_ms > 0.0 { min(lead_ms / 1000.0, applied) } else { applied }));
            s.lead += max(-SLEW * dt, min(SLEW * dt, target - s.lead));
        }
    }

    fn sender_of(&self, truck: usize) -> Option<&Sender> {
        self.trucks.get(&truck).and_then(|t| t.sender).and_then(|id| self.sender(id))
    }

    /// The sender time a truck is drawn at.
    pub fn playback(&self, truck: usize, now: f64) -> f64 {
        match self.sender_of(truck) {
            Some(s) if s.offset.is_some() => s.clock.unwrap_or((now - s.offset.expect("checked")) - DELAY_FEW_S),
            _ => now,
        }
    }
    /// The sender's current collision lead, seconds.
    pub fn lead(&self, truck: usize) -> f64 {
        self.sender_of(truck).map_or(0.0, |s| s.lead)
    }
    /// The delay the sender's trucks are played back with, seconds.
    pub fn applied_delay(&self, truck: usize, now: f64) -> f64 {
        match self.sender_of(truck) {
            Some(Sender { offset: Some(o), clock: Some(c), .. }) => (now - o) - c,
            _ => 0.0,
        }
    }
    /// Whether a truck has samples to play.
    pub fn has(&self, truck: usize) -> bool {
        self.trucks.get(&truck).is_some_and(|t| !t.buffer.is_empty())
    }
    /// Seconds since the truck's last packet.
    pub fn age(&self, truck: usize, now: f64) -> f64 {
        now - self.trucks.get(&truck).map_or(f64::NEG_INFINITY, |t| t.last_at)
    }
    /// The pose the picture shows: the playback time, with its correction.
    pub fn drawn(&self, truck: usize, now: f64) -> Option<Pose> {
        let t = self.trucks.get(&truck)?;
        self.corrected(t, Slot::Drawn, self.playback(truck, now), now)
    }
    /// The pin before a step.
    pub fn pin(&self, truck: usize, now: f64) -> Option<Pin> {
        let t = self.trucks.get(&truck)?;
        if t.buffer.is_empty() {
            return None;
        }
        let time = self.playback(truck, now) + self.lead(truck);
        // The tick ahead is corrected too, its weight taken a tick later (as read in the binary).
        let p = self.corrected(t, Slot::Led, time, now)?;
        let q = self.corrected(t, Slot::Led, time + T, now + T)?;
        let mv = [q.pos[0] - p.pos[0], q.pos[1] - p.pos[1], q.pos[2] - p.pos[2]];
        let dist = hypot3(mv[0], mv[1], mv[2]);
        let v = [mv[0] * PIN_RATE, mv[1] * PIN_RATE, mv[2] * PIN_RATE];
        let ok = dist <= PIN_MOVE_FT && hypot3(v[0], v[1], v[2]) <= PIN_SPEED;
        Some(Pin { pose: p, pin_vel: if ok { Some(v) } else { None }, time })
    }
    /// The raw pose at a sender time (the hit check's), or None.
    pub fn at(&self, truck: usize, time: f64) -> Option<Pose> {
        sample(&self.trucks.get(&truck)?.buffer, time)
    }
    /// The oldest and newest sample times, or None.
    pub fn span(&self, truck: usize) -> Option<[f64; 2]> {
        let b = &self.trucks.get(&truck)?.buffer;
        if b.is_empty() { None } else { Some([b[0].time, b[b.len() - 1].time]) }
    }
    /// A sender's clock offset, delay, playback clock and lead (`senderState`, for tests and the console).
    pub fn sender_state(&self, id: i64) -> Option<SenderState> {
        self.sender(id).map(|s| SenderState { offset: s.offset, delay: s.delay, clock: s.clock, lead: s.lead })
    }
}

/// What [`Cp4Sync::sender_state`] shows of a sender.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SenderState {
    pub offset: Option<f64>,
    pub delay: f64,
    pub clock: Option<f64>,
    pub lead: f64,
}

// ---- The hit check and the budget for a received collision (CP4_EXE_ANALYSIS.md 18.3) ----

pub const MIRROR_S: f64 = 0.30;
pub const SEND_GAP_S: f64 = 0.4;
pub const SEND_MIN_DV: f64 = 0.3;
const ACCEPT_FT: f64 = 3.0;
const REJECT_FT: f64 = 8.0;
const CAP_MIN: f64 = 15.0;
const CAP_MAX: f64 = 60.0;
const CAP_CLOSING: f64 = 1.25;
const CLAMP_DV: f64 = 22.0;
const BUDGET: f64 = 30.0;
const BUDGET_DRAIN: f64 = 25.0;
const BUDGET_TILT: f64 = 4.0;
const TILT_MAX: f64 = 1.0;
const YAW_MAX: f64 = 2.0;
const ANGLE_MAX_OFF: f64 = 3.5;
const SPAN_MAX_S: f64 = 0.5;
const WINDOW_EXTRA_S: f64 = 0.2;
/// A received hit is fed into the truck over this long.
pub const APPLY_S: f64 = 0.12;
const RESIDUE_LIN: f64 = 0.05;
const RESIDUE_ANG: f64 = 0.02;

/// One of the victim's end-of-tick poses.
#[derive(Debug, Clone, Copy)]
pub struct OwnPose {
    pub at: f64,
    pub pos: V3,
    pub vel: V3,
}

/// What a hit is judged by: the least gap between the two trucks and the hardest closing speed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitHistory {
    pub min_gap: f64,
    pub closing: f64,
}

/// The victim's judgement of a received hit (see the JS for the figures). None when there is nothing to judge by.
pub fn hit_history(
    ours: &[OwnPose], attacker: impl Fn(f64) -> Option<Pose>, attacker_span: Option<[f64; 2]>, now: f64, drawn_time: f64,
    pin_time: f64, delay: f64, lead: f64, rtt: f64, radii: [f64; 2], world_ft: f64,
) -> Option<HitHistory> {
    let window = max(0.0, delay) + WINDOW_EXTRA_S;
    let span = min(SPAN_MAX_S, max(max(0.0, rtt), 2.0 * lead));
    let n = ((span + T) / T).ceil() as i64;
    let wrap = |d: f64| d - openphotex_sim::mtm2::js_round(d / world_ft) * world_ft;
    let (mut min_gap, mut closing, mut judged) = (999.0, f64::NEG_INFINITY, false);
    for mine in ours {
        let a = now - mine.at;
        if a > window {
            continue;
        }
        for j in 0..=n {
            let b = max(0.0, a - j as f64 * T);
            for base in [drawn_time, pin_time] {
                let mut time = base - b;
                if let Some(s) = attacker_span {
                    time = max(s[0], min(s[1] + EXTRAP_MAX_S, time));
                }
                let Some(theirs) = attacker(time) else { continue };
                judged = true;
                let d = [wrap(theirs.pos[0] - mine.pos[0]), theirs.pos[1] - mine.pos[1], wrap(theirs.pos[2] - mine.pos[2])];
                let dist = hypot3(d[0], d[1], d[2]);
                min_gap = min(min_gap, dist - radii[0] - radii[1]);
                if dist > 0.01 {
                    let rel = [theirs.vel[0] - mine.vel[0], theirs.vel[1] - mine.vel[1], theirs.vel[2] - mine.vel[2]];
                    closing = max(closing, -(rel[0] * d[0] + rel[1] * d[1] + rel[2] * d[2]) / dist);
                }
            }
        }
    }
    if judged { Some(HitHistory { min_gap, closing: if closing.is_finite() { closing } else { 0.0 } }) } else { None }
}

/// A target's hit budget, changed in place.
#[derive(Debug, Clone, Copy, Default)]
pub struct Budget {
    pub used: f64,
    pub at: Option<f64>,
}

/// A hit as it is fed into the truck: body ft/s and body rad/s (x y z).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hit {
    pub dv: V3,
    pub w: V3,
}

/// What a received hit becomes after the hit check's scaling and caps and the target's budget. `inertia` the truck's
/// [roll, pitch, yaw]. None when the hit is rejected or the budget is spent.
pub fn judge_hit(linear: V3, angular: V3, mass: f64, inertia: V3, history: Option<HitHistory>, check: bool, budget: &mut Budget, now: f64) -> Option<Hit> {
    let length = |v: &V3| hypot3(v[0], v[1], v[2]);
    let limit = |v: V3, most: f64| -> V3 {
        let l = length(&v);
        if l > most { [v[0] * most / l, v[1] * most / l, v[2] * most / l] } else { v }
    };
    let mut dv = [linear[0] / mass, linear[1] / mass, linear[2] / mass];
    let mut scale = 1.0;
    if let (true, Some(h)) = (check, history) {
        if h.min_gap > REJECT_FT {
            return None;
        }
        if h.min_gap > ACCEPT_FT {
            scale = (REJECT_FT - h.min_gap) / (REJECT_FT - ACCEPT_FT);
        }
        dv = limit([dv[0] * scale, dv[1] * scale, dv[2] * scale], min(CAP_MAX, max(CAP_MIN, CAP_CLOSING * h.closing)));
    }
    dv = limit(dv, CLAMP_DV);
    // The packet's x, y, z moments are pitch, yaw and roll; `inertia` is [roll, pitch, yaw] (the truck's own step's
    // pairing). Beta 0.54 divided x, y, z by inertia[0], [1], [2], giving yaw 1.5 times and roll two thirds of the step's;
    // CP4 fixed it (b80d71f1, reply_to_kmaster_online_rooms_5.md Q7) and asks for the corrected pairing (cp4-sync.js).
    let per = [inertia[1], inertia[2], inertia[0]];
    let mut w;
    if check {
        w = [(scale * angular[0]) / per[0], (scale * angular[1]) / per[1], (scale * angular[2]) / per[2]];
        let tilt = openphotex_sim::mtm2::hypot2(w[0], w[2]);
        if tilt > TILT_MAX {
            w[0] *= TILT_MAX / tilt;
            w[2] *= TILT_MAX / tilt;
        }
        w[1] = max(-YAW_MAX, min(YAW_MAX, w[1]));
    } else {
        w = [0.0; 3];
        for k in 0..3 {
            w[k] = max(-ANGLE_MAX_OFF, min(ANGLE_MAX_OFF, angular[k] / per[k]));
        }
    }
    budget.used = max(0.0, budget.used - BUDGET_DRAIN * max(0.0, now - budget.at.unwrap_or(now)));
    budget.at = Some(now);
    let avail = BUDGET - budget.used;
    if avail <= 0.0 {
        return None;
    }
    let cost = if check { BUDGET_TILT * openphotex_sim::mtm2::hypot2(w[0], w[2]) + length(&dv) } else { length(&dv) };
    if cost > avail {
        let k = avail / cost;
        dv = [dv[0] * k, dv[1] * k, dv[2] * k];
        if check {
            w = [w[0] * k, w[1] * k, w[2] * k];
        }
    }
    budget.used += min(cost, avail);
    Some(Hit { dv, w })
}

/// The share of a pending hit fed in this frame, and whether what is left is small enough to drop.
pub fn feed_hit(pending: &mut Hit, dt: f64) -> (Hit, bool) {
    let k = min(1.0, dt / APPLY_S);
    let fed = Hit { dv: pending.dv.map(|x| x * k), w: pending.w.map(|x| x * k) };
    for j in 0..3 {
        pending.dv[j] -= fed.dv[j];
        pending.w[j] -= fed.w[j];
    }
    let done = pending.dv.iter().map(|x| x.abs()).sum::<f64>() < RESIDUE_LIN && pending.w.iter().map(|x| x.abs()).sum::<f64>() < RESIDUE_ANG;
    (fed, done)
}

/// OpenMTM2's tests/cp4-netsync.test.mjs.
#[cfg(test)]
mod tests {
    use super::*;

    fn packet(tick: i64, x: f64) -> Packet {
        Packet { truck: 1, sender: 7, tick, pos: [x, 0.0, 0.0], euler: [0.0; 3], poses: Vec::new() }
    }
    /// Packets of a truck moving at 50 ft/s along x, tick k at k x T, arriving `late(k)` after the sender's time.
    fn feed(sync: &mut Cp4Sync, ticks: impl IntoIterator<Item = i64>, late: impl Fn(i64) -> f64) {
        for k in ticks {
            sync.receive(&packet(k, 50.0 * k as f64 * T), 100.0 + k as f64 * T + late(k));
        }
    }
    fn steady(_: i64) -> f64 {
        0.03
    }
    fn new() -> Cp4Sync {
        create_cp4_sync(8192.0, 0.0, 0.0)
    }
    fn close(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() < eps
    }

    #[test]
    fn the_clock_offset_taken_on_the_first_packet_followed_slowly_upward_and_quickly_downward_retaken_past_1_s() {
        let mut sync = new();
        sync.receive(&packet(10, 0.0), 100.0);
        let first = sync.sender_state(7).unwrap().offset.unwrap();
        assert!(close(first, 100.0 - 10.0 * T, 1e-9));
        // 0.1 s later than expected: the offset moves by 2% of it.
        sync.receive(&packet(11, 1.0), 100.0 + T + 0.1);
        assert!(close(sync.sender_state(7).unwrap().offset.unwrap(), first + 0.002, 1e-9));
        // Earlier than expected: 30% of it.
        let o = sync.sender_state(7).unwrap().offset.unwrap();
        sync.receive(&packet(12, 2.0), o + 12.0 * T - 0.05);
        assert!(close(sync.sender_state(7).unwrap().offset.unwrap(), o - 0.015, 1e-9));
        // More than a second off: a resync, the buffer cleared.
        sync.receive(&packet(13, 3.0), o + 13.0 * T + 5.0);
        assert_eq!(sync.span(1), Some([13.0 * T, 13.0 * T]));
    }

    #[test]
    fn the_delay_the_97th_percentile_of_the_lateness_plus_50_ms_held_to_0_05_to_0_3_s_0_1_s_with_fewer_than_8() {
        let mut sync = new();
        feed(&mut sync, 1..=5, steady);
        assert_eq!(sync.sender_state(7).unwrap().delay, 0.1);
        // Steady arrivals: the lateness is 0 once the offset follows them, so one tick and the margin, 0.05 s.
        feed(&mut sync, 6..=45, steady);
        assert!(close(sync.sender_state(7).unwrap().delay, 0.05, 1e-6));
        // One packet in ten 150 ms late: the 97th percentile is a late one.
        let mut jittery = new();
        feed(&mut jittery, 1..=60, |k| if k % 10 == 0 { 0.18 } else { 0.03 });
        let d = jittery.sender_state(7).unwrap().delay;
        assert!(d > 0.15 && d <= 0.3, "{d}");
        // InterpDelayMs fixes it.
        let mut fixed = create_cp4_sync(8192.0, 200.0, 0.0);
        feed(&mut fixed, 1..=20, steady);
        assert_eq!(fixed.sender_state(7).unwrap().delay, 0.2);
    }

    #[test]
    fn the_playback_clock_is_slewed_by_at_most_10_percent_of_the_frame_the_collision_lead_follows_the_applied_delay() {
        let mut sync = new();
        feed(&mut sync, 1..=30, steady);
        let mut now = 100.0 + 30.0 * T + 0.03;
        sync.frame(now, 0.016);
        let p0 = sync.playback(1, now);
        now += 0.016;
        sync.frame(now, 0.016);
        let step = sync.playback(1, now) - p0;
        assert!(step >= 0.016 * 0.9 - 1e-9 && step <= 0.016 * 1.1 + 1e-9);
        for _ in 0..400 {
            now += 0.016;
            sync.frame(now, 0.016);
        }
        assert!(close(sync.lead(1), sync.applied_delay(1, now), 0.01), "the lead reaches the delay");
        assert!(sync.lead(1) <= 0.25);
    }

    #[test]
    fn older_poses_fill_a_lost_tick_a_repeated_tick_is_dropped_an_older_one_is_put_in_order() {
        let mut sync = new();
        feed(&mut sync, [1, 2], steady);
        // Tick 3 lost: tick 4 carries it as an older pose of age 1.
        let mut p = packet(4, 4.0);
        p.poses = vec![OldPose { age: 1, pos: [3.0, 0.0, 0.0], euler: [0.0; 3] }];
        sync.receive(&p, 100.0 + 4.0 * T + 0.03);
        assert_eq!(sync.at(1, 3.0 * T).unwrap().pos, [3.0, 0.0, 0.0]);
        assert_eq!(sync.receive(&packet(4, 9.0), 100.0 + 4.0 * T + 0.05), Received::Stale);
        assert_eq!(sync.receive(&packet(3, 3.0), 100.0 + 4.0 * T + 0.06), Received::Stale, "already held");
    }

    #[test]
    fn the_sampler_linear_inside_the_oldest_held_before_at_most_0_2_s_of_extrapolation_after() {
        let mut sync = new();
        feed(&mut sync, [1, 2], steady);
        let v = 50.0;
        assert!(close(sync.at(1, 1.5 * T).unwrap().pos[0], v * 1.5 * T, 1e-9));
        assert_eq!(sync.at(1, 0.0).unwrap().pos[0], v * T);
        assert!(close(sync.at(1, 2.0 * T + 0.1).unwrap().pos[0], v * 2.0 * T + v * 0.1, 1e-6));
        assert!(close(sync.at(1, 2.0 * T + 5.0).unwrap().pos[0], v * 2.0 * T + v * 0.2, 1e-6), "capped at 0.2 s");
    }

    #[test]
    fn a_jump_past_half_the_world_clears_the_buffer_the_fading_correction_is_gone_after_0_15_s() {
        let mut sync = new();
        feed(&mut sync, [1, 2, 3], steady);
        sync.receive(&packet(4, 5000.0), 100.0 + 4.0 * T + 0.03);
        assert_eq!(sync.span(1), Some([4.0 * T, 4.0 * T]));
        // A correction: while the drawn pose is extrapolated, a packet 1 ft off the line does not jump it; 0.15 s
        // later the pose is the buffer's own.
        let mut c = new();
        feed(&mut c, 1..=20, steady);
        let mut now = 100.0 + 20.0 * T + 0.03;
        for _ in 0..12 {
            now += 0.01;
            c.frame(now, 0.01);
        }
        let before = c.drawn(1, now).unwrap().pos[0];
        c.receive(&packet(21, 50.0 * 21.0 * T + 1.0), now);
        assert!(close(c.drawn(1, now).unwrap().pos[0], before, 1e-6), "no jump at once");
        c.frame(now + 0.2, 0.2);
        let raw = c.at(1, c.playback(1, now + 0.2)).unwrap().pos[0];
        assert!(close(c.drawn(1, now + 0.2).unwrap().pos[0], raw, 1e-6), "faded out");
    }

    #[test]
    fn the_pins_velocity_the_move_over_one_tick_times_25_0042_none_past_300_ft_per_s() {
        let mut sync = new();
        feed(&mut sync, 1..=10, steady);
        let now = 100.0 + 10.0 * T + 0.03;
        sync.frame(now, 0.016);
        let p = sync.pin(1, now).unwrap();
        assert!(close(p.pin_vel.unwrap()[0], 50.0 * T * 25.0042, 1e-6));
        let mut fast = new();
        for k in 1..=12 {
            fast.receive(&packet(k, 400.0 * k as f64 * T), 100.0 + k as f64 * T);
        }
        fast.frame(100.0 + 12.0 * T, 0.016);
        assert_eq!(fast.pin(1, 100.0 + 12.0 * T).unwrap().pin_vel, None, "400 ft/s");
    }

    const INERTIA: V3 = [5000.0, 5000.0, 7500.0];

    #[test]
    fn the_hit_check_gaps_over_8_ft_rejected_3_to_8_ft_scaled_the_closing_speed_cap_always_22_ft_per_s_at_most() {
        let judge = |linear_z: f64, history: Option<HitHistory>| judge_hit([0.0, 0.0, linear_z * 100.0], [0.0; 3], 100.0, INERTIA, history, true, &mut Budget::default(), 10.0);
        assert_eq!(judge(40.0, Some(HitHistory { min_gap: 9.0, closing: 30.0 })), None);
        let scaled = judge(10.0, Some(HitHistory { min_gap: 5.5, closing: 30.0 })).unwrap();
        assert!(close(scaled.dv[2], 5.0, 1e-9), "half at 5.5 ft");
        let capped = judge(20.0, Some(HitHistory { min_gap: 0.0, closing: 4.0 })).unwrap();
        assert!(close(capped.dv[2], 15.0, 1e-9), "max(15, 1.25 x 4)");
        let clamped = judge(40.0, None).unwrap();
        assert!(close(clamped.dv[2], 22.0, 1e-9), "no history: accepted, the 22 ft/s clamp still");
    }

    #[test]
    fn the_budget_30_ft_per_s_drained_25_a_second_pitch_and_roll_cost_4_times_spent_a_hit_is_dropped() {
        let mut b = Budget::default();
        let hit = |b: &mut Budget, now: f64| judge_hit([0.0, 0.0, 2200.0], [5000.0, 0.0, 0.0], 100.0, INERTIA, None, true, b, now);
        let len = |v: V3| hypot3(v[0], v[1], v[2]);
        let first = hit(&mut b, 0.0).unwrap();
        assert!(close(len(first.dv), 22.0, 1e-9));
        assert!(close(b.used, 26.0, 1e-9), "22 + 4 x 1 rad/s");
        let second = hit(&mut b, 0.0).unwrap();
        assert!(len(second.dv) < 22.0 && b.used <= 30.0 + 1e-9, "scaled to what is left");
        assert_eq!(hit(&mut b, 0.0), None);
        assert!(hit(&mut b, 1.0).is_some(), "drained after a second");
        // Yaw is held to 2 rad/s, pitch and roll together to 1.
        // The moments are pitch, yaw, roll; the inertias [roll, pitch, yaw]: x / pitch, y / yaw, z / roll (CP4 b80d71f1).
        let paired = judge_hit([0.0; 3], [300.0, 450.0, 200.0], 100.0, [4000.0, 6000.0, 9000.0], None, true, &mut Budget::default(), 0.0).unwrap();
        assert_eq!(paired.w, [300.0 / 6000.0, 450.0 / 9000.0, 200.0 / 4000.0]);
        let spin = judge_hit([0.0; 3], [0.0, 7500.0 * 9.0, 0.0], 100.0, INERTIA, None, true, &mut Budget::default(), 0.0).unwrap();
        assert_eq!(spin.w[1], 2.0);
    }

    #[test]
    fn a_received_hit_is_fed_in_over_0_12_s_the_hit_history_keeps_the_closest_gap_and_the_hardest_closing() {
        let mut pending = Hit { dv: [12.0, 0.0, 0.0], w: [0.0, 0.6, 0.0] };
        let (a, _) = feed_hit(&mut pending, 0.06);
        assert!(close(a.dv[0], 6.0, 1e-9));
        let (_, done) = feed_hit(&mut pending, 0.2);
        assert!(done);
        let ours = [OwnPose { at: 9.9, pos: [0.0; 3], vel: [0.0; 3] }, OwnPose { at: 10.0, pos: [0.0; 3], vel: [0.0; 3] }];
        let attacker = |_: f64| Some(Pose { pos: [12.0, 0.0, 0.0], euler: [0.0; 3], vel: [-20.0, 0.0, 0.0] });
        let h = hit_history(&ours, attacker, Some([9.0, 10.0]), 10.0, 10.0, 10.05, 0.1, 0.05, 0.0, [4.0, 4.0], 8192.0).unwrap();
        assert!(close(h.min_gap, 4.0, 1e-9));
        assert!(close(h.closing, 20.0, 1e-9));
        assert_eq!(hit_history(&[], attacker, None, 10.0, 10.0, 10.0, 0.0, 0.0, 0.0, [4.0, 4.0], 8192.0), None);
    }
}
