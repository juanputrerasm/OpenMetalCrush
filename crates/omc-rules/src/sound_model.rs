//! What the trucks and the world sound like, ported from OpenMTM2 `src/game/sound-model.js`.
//!
//! The engine follows the game's per-frame routine at 0x41e030: three looping samples play at once, `startidl` (idle),
//! `m1-2-m2` (the mid revs) and `accel3b` (under throttle), and each frame the engine speed and throttle set how loud and
//! how fast each plays (MONSTER_EXE_ANALYSIS.md 12). The skids follow 0x41bbd0, 0x47c480, 0x477520, 0x41d2b0 and
//! 0x41db00, the water and the bridges 0x41bbd0 and 0x41ec90. Pure: no IO, so it builds for wasm32.
//!
//! `random` arguments are `[0, 1)` draws, as JavaScript's `Math.random`.

/// A source of `[0, 1)` draws.
pub type Random<'a> = &'a mut dyn FnMut() -> f64;

/// A tire as the sound hears it (worker/sim-worker.js `soundOf`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TireSound {
    pub on_ground: bool,
    pub grip: f64,
    pub force: [f64; 3],
    pub spin: f64,
    /// The surface value (type * 100 + ...), -1 for none.
    pub surface: i32,
    pub lateral: f64,
}

/// A level object a truck touched: its SIT index, how hard, and where from the truck, feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectHit {
    pub sit_index: i64,
    pub force: f64,
    pub offset: [f64; 3],
}

/// What a truck's sound reads each frame (worker/sim-worker.js `soundOf`; in a replay game/replay-sound.js makes it):
/// the engine, the controls, the tires, the water, and this frame's knocks.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TruckSound {
    pub weather: i32,
    pub in_water: bool,
    /// Vertical speed, ft/s (down is negative).
    pub vy: f64,
    pub rpm: f64,
    pub throttle: f64,
    pub brake: f64,
    pub gear: i32,
    /// Wheels off the ground, 0..4.
    pub airborne: usize,
    /// Body-forward speed, ft/s.
    pub forward: f64,
    pub speed: f64,
    /// The hull's hardest impact since the last frame (0 for none).
    pub impact: f64,
    /// Two trucks met since the last frame: the closing speed (0 for none).
    pub crash: f64,
    pub hit: Option<ObjectHit>,
    /// The body's height over the ground, feet.
    pub clearance: f64,
    pub tires: [TireSound; 4],
    pub heli: bool,
    pub heli_teryl: bool,
    pub heli_pos: Option<[f64; 3]>,
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

/// One loop's level and pitch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopVoice {
    pub gain: f64,
    pub rate: f64,
}

/// The engine's three loops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineVoices {
    pub idle: LoopVoice,
    pub mid: LoopVoice,
    pub accel: LoopVoice,
}

/// What `engine_voices` reads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineInput {
    pub rpm: f64,
    pub throttle: f64,
    /// Wheels off the ground, 0..4.
    pub airborne: f64,
    /// The race clock, seconds, or None outside a race.
    pub race_clock: Option<f64>,
    pub countdown: f64,
    pub player: bool,
    pub scale: f64,
    /// A `[0, 1)` draw for the pitch's wobble.
    pub random: f64,
}

impl Default for EngineInput {
    fn default() -> Self {
        EngineInput { rpm: 0.0, throttle: 0.0, airborne: 0.0, race_clock: None, countdown: 3.0, player: true, scale: 1.0, random: 0.5 }
    }
}

/// The engine's three loops (`engineVoices`).
pub fn engine_voices(e: &EngineInput) -> EngineVoices {
    // The playback rate follows the revs, halved in its excursion, within 0.625 to 1.6; airborne wheels free-rev up to
    // 8% more; a little random wobble rides on it.
    let f = (((e.airborne * 0.02 + 1.0) * e.rpm) / 3700.0).max(1e-3);
    let rate = if f >= 1.0 { 1.0 + 0.5 * (f - 1.0) } else { 1.0 / (1.0 + 0.5 * (1.0 / f - 1.0)) };
    let pitch = (clamp(rate, 0.625, 1.6) + (2.0 * e.random - 1.0) * 0.07) * e.scale;

    // Idle fades out between 1000 and 3000 revs; through the last 1.5 s of the countdown the engine rises from idle.
    let rpm = e.rpm;
    let idle_shape = if rpm < 1000.0 {
        1.0
    } else if rpm < 3000.0 {
        (rpm - 1000.0) * -0.0005 + 1.0
    } else {
        0.0
    };
    let mut running = 1.0 - idle_shape;
    if let Some(clock) = e.race_clock {
        if clock < e.countdown {
            let ramp = if clock > e.countdown - 1.5 { (clock - 1.5) / 1.5 } else { 0.0 };
            running *= clamp(ramp, 0.0, 1.0);
        }
    }
    let idle = clamp(1.0 - running, 0.0, 1.0);
    let k = if e.player { 0.97 } else { 0.85 };

    let body = (1.0 - idle) * k * (rpm * 5e-5 + e.throttle * 0.3 + 0.55);
    let taper = if rpm < 2000.0 {
        1.0
    } else if rpm < 7000.0 {
        (rpm - 2000.0) * -0.00016 + 1.0
    } else {
        0.2
    };
    let accel_weight = clamp(taper * e.throttle * 0.8 + (rpm - 5500.0) * 0.000363636, 0.0, 1.0);
    EngineVoices {
        idle: LoopVoice { gain: idle * k, rate: e.scale },
        mid: LoopVoice { gain: (accel_weight * -0.95 + 1.0) * body, rate: pitch },
        accel: LoopVoice { gain: (accel_weight * 0.8 + 0.2) * body, rate: pitch * 0.65 },
    }
}

/// The sound families by ground type (`surfaceFamily`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceFamily {
    Cement,
    Dirt,
    Ice,
    Gravel,
    Rock,
}

/// The sound family of a ground type (the TTY value over 100: 1 cement ... 12 rocks), after the game's switch.
pub fn surface_family(kind: i32) -> SurfaceFamily {
    match kind {
        2 | 4 | 5 | 6 => SurfaceFamily::Dirt,
        3 | 8 | 9 | 13 => SurfaceFamily::Ice,
        7 | 12 => SurfaceFamily::Gravel,
        10 | 11 | 14 => SurfaceFamily::Rock,
        _ => SurfaceFamily::Cement,
    }
}

/// The skids' surface code of a tire: its value's `type * 100`, -1 in the air; in Snow all but 1400 are snow, deep water
/// ice (`skidSurface`).
pub fn skid_surface(value: i32, on_ground: bool, weather: i32) -> i32 {
    if !on_ground || value < 0 {
        return -1;
    }
    let code = value.div_euclid(100) * 100;
    if crate::weather::plain_weather(weather) != 5 || code == 1400 {
        return code;
    }
    if code == 1300 {
        800
    } else {
        900
    }
}

const DIRT: [i32; 4] = [200, 400, 500, 600];
const GRAVEL: [i32; 2] = [700, 1200];
const ICE: [i32; 4] = [300, 800, 900, 1300];
const ROCK: [i32; 3] = [1000, 1100, 1400];

/// A variant picker that never gives the one it gave last (the game tries ten times): `pick(family, n)` is 1..n. One
/// per routine, as the game keeps one last variant per sample family and routine (`variantPicker`).
#[derive(Debug, Clone, Default)]
pub struct VariantPicker {
    last: Vec<(&'static str, u32)>,
}

impl VariantPicker {
    pub fn new() -> Self {
        VariantPicker::default()
    }

    pub fn pick(&mut self, family: &'static str, n: u32, random: Random) -> u32 {
        let draw = |random: &mut dyn FnMut() -> f64| 1 + (random() * n as f64).floor() as u32;
        let last = self.last.iter().find(|(f, _)| *f == family).map(|(_, v)| *v);
        let mut v = draw(random);
        let mut tries = 0;
        while tries < 10 && Some(v) == last && n > 1 {
            v = draw(random);
            tries += 1;
        }
        match self.last.iter_mut().find(|(f, _)| *f == family) {
            Some(slot) => slot.1 = v,
            None => self.last.push((family, v)),
        }
        v
    }
}

/// A sample and its level.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub name: String,
    pub gain: f64,
}

fn sample(name: impl Into<String>, gain: f64) -> Option<Sample> {
    Some(Sample { name: name.into(), gain })
}

/// The corner skid's sample and gain for a surface code (0x41db00), or None in the air (`cornerSample`). `pick(family,
/// n)` draws a variant 1..n.
pub fn corner_sample(code: i32, pick: &mut dyn FnMut(&'static str, u32) -> u32) -> Option<Sample> {
    if code < 0 {
        return None;
    }
    if DIRT.contains(&code) {
        return sample(format!("SKID-D{}", pick("d", 2)), 1.1);
    }
    if GRAVEL.contains(&code) {
        return sample(format!("SKID-G{}", pick("g", 3)), 1.3);
    }
    if ICE.contains(&code) {
        return sample(format!("SNWSKID{}", 4 + pick("snw", 3)), 0.35);
    }
    if ROCK.contains(&code) {
        return sample("CORNROC1", 1.0);
    }
    sample("SKID-C2", 0.7)
}

/// The wheelspin's sample and gain for a surface code (0x41d2b0), or None in the air (`spinSample`).
pub fn spin_sample(code: i32, pick: &mut dyn FnMut(&'static str, u32) -> u32) -> Option<Sample> {
    if code < 0 {
        return None;
    }
    if DIRT.contains(&code) {
        return sample(format!("SKID-D{}", pick("d", 2)), 1.1);
    }
    if GRAVEL.contains(&code) {
        return sample(format!("SKID-G{}", pick("g", 3)), 1.3);
    }
    if ICE.contains(&code) {
        return sample("SPINICE", 1.0);
    }
    if ROCK.contains(&code) {
        return sample(format!("SPINROC{}", pick("roc", 3)), 1.0);
    }
    sample("SKID-C2", 0.7)
}

/*
  MTM1's skid sounds ("MTM1 sounds" in Options; MTM1_MONSTER_EXE_ANALYSIS.md 6.7): the same triggers, MTM1's samples,
  and the brake skid MTM2 left unused. None where MTM1 plays nothing.
*/
fn mtm1_family(code: i32) -> Option<&'static str> {
    match code {
        0 | 100 => Some("CEM"),
        200 | 400 | 500 | 600 => Some("DIR"),
        300 | 800 | 900 => Some("ICE"),
        700 | 1000 | 1100 | 1200 => Some("ROC"),
        _ => None,
    }
}

/// MTM1's corner skid (0x43cac0): `corncem1`, `corndir1` (rocks too) or `cornice1`.
pub fn mtm1_corner_sample(code: i32) -> Option<Sample> {
    let family = mtm1_family(code)?;
    sample(format!("CORN{}1", if family == "ROC" { "DIR" } else { family }), 1.0)
}

/// A variant as MTM1 draws it: `(rand << 2) / 0x7fff`, 0 to 3.
pub fn mtm1_variant(random: Random) -> u32 {
    ((random() * 4.0).floor() as u32).min(3)
}

/// MTM1's wheelspin (0x43cd60): `spin<family><variant>`, none for variant 0 (MTM1 has no such file).
pub fn mtm1_spin_sample(code: i32, variant: u32) -> Option<Sample> {
    let family = mtm1_family(code)?;
    if variant == 0 {
        return None;
    }
    sample(format!("SPIN{family}{variant}"), 1.0)
}

/// MTM1's brake skid (0x43d050), once a rear tire: `skidcem` and `skiddir` 0 to 3; MTM1 has no ice or rock ones.
pub fn mtm1_skid_sample(code: i32, variant: u32) -> Option<Sample> {
    match mtm1_family(code) {
        Some(f @ ("CEM" | "DIR")) => sample(format!("SKID{f}{variant}"), 1.0),
        _ => None,
    }
}

/// The brake skid starts when the brake goes on from fully off faster than this, ft/s (0x43d580).
pub const MTM1_SKID_SPEED: f64 = 29.34;

/// A skid loop's pitch: the truck's own, plus or minus a tenth at random.
pub fn skid_rate(random: Random, scale: f64) -> f64 {
    scale + (2.0 * random() - 1.0) * 0.1
}

/// Corner skids need the truck faster than this, ft/s (0x47c480).
pub const CORNER_MIN_SPEED: f64 = 29.34;

/// Whether a tire slides (0x47c480): its lateral coefficient past 0.975 in size starts it, below 0.95 ends it, and
/// between it keeps what it was. A tire in the air, or a truck slower than `CORNER_MIN_SPEED`, does not slide.
pub fn tire_sliding(was: bool, on_ground: bool, lateral: f64, speed: f64) -> bool {
    if speed <= CORNER_MIN_SPEED || !on_ground {
        return false;
    }
    let c = lateral.abs();
    if c > 0.975 {
        return true;
    }
    if c < 0.95 {
        return false;
    }
    was
}

/// The surface types whose value carries the dust flag (8 in 0x4de180): Cement, Dirt, Sand. Only these spin audibly.
pub const DUST_TYPES: [i32; 3] = [1, 2, 5];

/// What the wheelspin does this step (0x477520).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpinAction {
    /// Both rear spin loops, if not playing.
    Start,
    /// All the skid loops.
    Stop,
}

/// A tire as the wheelspin reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpinTire {
    pub on_ground: bool,
    pub surface: i32,
}

/// What the wheelspin does this step (`spinAction`). Full throttle is 1.0 exactly; `forward` the body's forward speed,
/// ft/s.
pub fn spin_action(throttle: f64, was_throttle: f64, forward: f64, tires: &[SpinTire]) -> Option<SpinAction> {
    let full = throttle >= 1.0;
    let was_full = was_throttle >= 1.0;
    let v = forward.abs();
    let stop_if_was = if was_full { Some(SpinAction::Stop) } else { None };
    if !full || v <= 1.0 {
        return stop_if_was;
    }
    if v < 58.68 {
        let dusty = tires.iter().any(|t| t.on_ground && DUST_TYPES.contains(&t.surface.div_euclid(100)));
        return if dusty { Some(SpinAction::Start) } else { None };
    }
    if v > 102.69 {
        Some(SpinAction::Stop)
    } else {
        None
    }
}

/// The splash on going into water (0x41bbd0): `splash1` at `0.1 - v_y / 9`, at most 1.7; None when that is not above 0.
pub fn splash_gain(vy: f64) -> Option<f64> {
    let gain = 0.1 - vy / 9.0;
    if gain > 0.0 {
        Some(gain.min(1.7))
    } else {
        None
    }
}

/// The loop of a truck in water (`Wtr-abv1`): `0.1 + speed / 10`, at most 1.2.
pub fn wade_gain(speed: f64) -> f64 {
    (0.1 + speed / 10.0).min(1.2)
}

/// The bridge loop (0x41ec90): its gain (`speed / 60`, at most 1.4) and pitch (`speed / 90`, 0.3..1); None at 2 ft/s or
/// slower.
pub fn bridge_voice(speed: f64) -> Option<LoopVoice> {
    if speed.is_nan() || speed <= 2.0 {
        return None;
    }
    Some(LoopVoice { gain: (speed / 60.0).min(1.4), rate: (speed / 90.0).clamp(0.3, 1.0) })
}

/// The surfaces that sound as a bridge (0x41bbd0 calls 0x41ec90 for these two).
pub const BRIDGE_SURFACES: [i32; 2] = [1100, 1400];

/// How hard a tire is skidding, 0 (gripping) to 1: the share of its friction limit in use, past 85%.
pub fn skid_amount(on_ground: bool, grip: f64, force: [f64; 3]) -> f64 {
    if !on_ground || grip < 20.0 {
        return 0.0;
    }
    let used = force[0].hypot(force[2]) / grip;
    clamp((used - 0.85) / 0.35, 0.0, 1.0)
}

/// A suspension knock (0x429080): one of two samples at random, `suspen5` or `suspen6` while the truck is undamaged,
/// `suspen1` or `suspen3` once it is not, at x1.8; None when too soft to hear (`impactSound`). `pick(n)` is 1..n.
pub fn impact_sound(force: f64, damaged: bool, pick: &mut dyn FnMut(u32) -> u32) -> Option<Sample> {
    if force.is_nan() || force < 600.0 {
        return None;
    }
    let names = if damaged { ["SUSPEN1", "SUSPEN3"] } else { ["SUSPEN5", "SUSPEN6"] };
    sample(names[((pick(2).max(1) - 1) % 2) as usize], IMPACT_GAIN)
}
pub const IMPACT_GAIN: f64 = 1.8;

/// A one-shot with its pitch.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub name: &'static str,
    pub gain: f64,
    pub rate: f64,
}

/// Two trucks meeting (0x429cb0): `crash1` at x1.3, its pitch at random 0.9 to 1.1 (`truckCrashSound`).
pub fn truck_crash_sound(random: Random) -> Shot {
    Shot { name: "CRASH1", gain: TRUCK_CRASH_GAIN, rate: 0.9 + 0.2 * random() }
}
pub const TRUCK_CRASH_GAIN: f64 = 1.3;
/// A meeting counts after the two have been apart this long (seconds), and only at this closing speed (ft/s).
pub const CRASH_APART_S: f64 = 0.25;
pub const CRASH_MIN_FT_S: f64 = 6.0;

/// The sample for a gear change (first to second, second to third), or None.
pub fn gear_sound(from: i32, to: i32) -> Option<&'static str> {
    match (from, to) {
        (4, 5) => Some("2NDGEAR"),
        (5, 6) => Some("3RDGEAR"),
        _ => None,
    }
}

/// A one-shot's delay until it plays next: uniform between its two timers, seconds.
pub fn next_delay(timer_min: f64, timer_max: f64, random: Random) -> f64 {
    timer_min + (timer_max - timer_min) * random()
}

/// A loop as a `.KLP` names it, in the file's own samples: `end` None for the sample's end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KlpLoop {
    pub start: f64,
    pub end: Option<f64>,
}

/// A loop region, in samples or seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub start: f64,
    pub end: f64,
}

/// Which loop to run in a buffer of `length` samples (`loopRegion`): None for the whole sample.
pub fn loop_region(first: Option<KlpLoop>, length: f64) -> Option<Region> {
    let l = first?;
    let end = l.end.unwrap_or(length);
    if l.start < 0.0 || l.start >= end || end > length {
        return None;
    }
    Some(Region { start: l.start, end })
}

/// The sound an object makes when a truck hits it (0x428bc0): the SIT's own name for it, or by its type (1 post, 2
/// barricade, 4 pylon, 10 train) when it names none, louder or softer by what it is (`objectHitSound`).
pub fn object_hit_sound(hit_sound: Option<&str>, kind: i32) -> Option<Sample> {
    let mut name = match hit_sound.filter(|s| !s.is_empty()) {
        Some(s) => {
            let lower = s.to_ascii_lowercase();
            if lower.ends_with(".wav") {
                s[..s.len() - 4].to_string()
            } else {
                s.to_string()
            }
        }
        None => match kind {
            1 => "hitPost1",
            2 => "barricad",
            4 => "pylon",
            10 => "crash1",
            _ => return None,
        }
        .to_string(),
    };
    let mut gain = 1.0;
    if name.to_ascii_lowercase().starts_with("strike") {
        name = "strike1".into();
        gain = 3.0;
    }
    let scale = [("hickz", 2.0), ("flush", 1.5), ("hay", 0.6), ("dino", 2.2), ("rock", 1.3), ("barn1", 2.0), ("cowpain", 4.0), ("doctor", 2.5), ("coffin", 2.8)];
    let lower = name.to_ascii_lowercase();
    if let Some((_, k)) = scale.iter().find(|(prefix, _)| lower.starts_with(prefix)) {
        gain *= k;
    }
    Some(Sample { name, gain })
}

/// A horn sample and which of the three it was.
#[derive(Debug, Clone, PartialEq)]
pub struct Horn {
    pub name: &'static str,
    pub gain: f64,
    pub index: i32,
}

/// The horn's sample: `horn1` alone, or with the kooky horn on, one of three that does not repeat (0x429490).
pub fn horn_sample(kooky: bool, last: i32, random: Random) -> Horn {
    if !kooky {
        return Horn { name: "HORN1", gain: 1.0, index: 0 };
    }
    let mut index = (random() * 3.0).floor() as i32;
    let mut tries = 0;
    while tries < 10 && index == last {
        index = (random() * 3.0).floor() as i32;
        tries += 1;
    }
    let index = index.clamp(0, 2);
    Horn { name: ["HORN1", "HORN-A", "HORN-F"][index as usize], gain: if index == 0 { 1.0 } else { 1.5 }, index }
}

/// YeeHaw's volume (0x429350).
pub const YEEHAW_GAIN: f64 = 1.8;

/*
  The mixer (MONSTER_EXE_ANALYSIS.md 12, "The mixer": 0x563800 each frame, 0x462d60 per sound). At most 16 sounds are
  mixed at once; a positioned sound's gain falls with the square root of its distance over the audible range, which the
  weather sets; a sound below 1/128 is inaudible and not mixed; when more than 16 are audible the loudest 16 are kept.
*/
pub const MAX_VOICES: usize = 16;
pub const INAUDIBLE_GAIN: f64 = 1.0 / 128.0;

/// The audible range in feet (0x41f980): 1000, 500 in Fog, 300 in Dense Fog, 800 in Rain, 700 in Snow.
pub fn sound_range(weather: i32) -> f64 {
    match crate::weather::plain_weather(weather) {
        2 => 500.0,
        3 => 300.0,
        4 => 800.0,
        5 => 700.0,
        _ => 1000.0,
    }
}

/// The gain a positioned sound keeps at `distance` feet: 1 close, 0 at the range, falling like 1 - sqrt(d / range).
pub fn attenuation(distance: f64, range: f64) -> f64 {
    if distance >= range {
        return 0.0;
    }
    clamp(1.0 - (distance.max(0.0) / range).sqrt(), 0.0, 1.0)
}

/// Which of the sounds (by loudness) are mixed: `true` for the loudest `max` that are audible. `held[i]` marks a sound
/// that was mixed the last time; it keeps its place unless another is a quarter louder (`cullVoices`).
pub fn cull_voices(levels: &[f64], max: usize, held: &[bool]) -> Vec<bool> {
    let mut order: Vec<(f64, usize)> = levels
        .iter()
        .enumerate()
        .filter(|(_, l)| **l >= INAUDIBLE_GAIN)
        .map(|(i, l)| (l * if held.get(i).copied().unwrap_or(false) { 1.25 } else { 1.0 }, i))
        .collect();
    order.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
    let mut keep = vec![false; levels.len()];
    for (_, i) in order.into_iter().take(max) {
        keep[i] = true;
    }
    keep
}

/// A `.KLP` the strict reader refuses but that still names its loop (`lenientKlp`): `ACCEL3B.KLP` says five loops and
/// lists four. The first `end start` pair is taken (an end of 0 is the sample's end).
pub fn lenient_klp(bytes: &[u8]) -> Option<KlpLoop> {
    let text: String = bytes.iter().map(|&b| b as char).collect();
    let tokens: Vec<Option<i64>> = text.split_whitespace().map(js_parse_int).collect();
    if tokens.len() < 4 || tokens.iter().any(|t| t.is_none()) {
        return None;
    }
    let t: Vec<i64> = tokens.into_iter().flatten().collect();
    if t[0] < 3 || t[0] > 6 {
        return None;
    }
    let (end, start) = (t[2], t[3]);
    if start >= 0 {
        Some(KlpLoop { start: start as f64, end: if end <= 0 { None } else { Some(end as f64) } })
    } else {
        None
    }
}

/// `parseInt(t, 10)`: leading digits with an optional sign.
fn js_parse_int(t: &str) -> Option<i64> {
    let (sign, rest) = match t.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, t.strip_prefix('+').unwrap_or(t)),
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i64>().ok().map(|v| sign * v)
}

/// A `.KLP` loop in seconds, or None for the whole sample (`loopSeconds`). The points count the file's own samples, made
/// at `source_rate`; without a known source rate the decoded one stands in.
pub fn loop_seconds(first: Option<KlpLoop>, duration: f64, source_rate: Option<f64>, decoded_rate: f64) -> Option<Region> {
    let rate = source_rate.filter(|r| r.is_finite() && *r > 0.0).unwrap_or(decoded_rate);
    let region = loop_region(first, (duration * rate).ceil())?;
    Some(Region { start: region.start / rate, end: region.end / rate })
}

/*
  Sound under water (MONSTER_EXE_ANALYSIS.md 12, "Under water"): the camera below the water level (never in Snow) is
  the listener under water.
*/
/// A truck in water heard from under water: its loops and gear sounds at this share of their pitch (`0x6078dc`).
pub const UNDERWATER_PITCH: f64 = 0.65;
/// The mixer's master level while the listener is under water (`0x6078e0`).
pub const UNDERWATER_MASTER: f64 = 0.75;
/// A one-shot whose source is under water, heard from above: this share of its pitch.
pub const SUNK_SOURCE_PITCH: f64 = 0.9;

/// A world one-shot's gain and pitch factors by where it starts and where it is heard (`underwaterMix`).
pub fn underwater_mix(source_under: bool, listener_under: bool) -> LoopVoice {
    let gain = if listener_under {
        if source_under {
            1.2
        } else {
            0.2
        }
    } else {
        1.0
    };
    let rate = if listener_under {
        UNDERWATER_PITCH
    } else if source_under {
        SUNK_SOURCE_PITCH
    } else {
        1.0
    };
    LoopVoice { gain, rate }
}

/// One echo tap: the same sound again `delay_s` later at `gain` of its level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EchoTap {
    pub delay_s: f64,
    pub gain: f64,
}

/// The echo's points about the source, feet (`0x6079ac`), and its two taps' delays, seconds.
pub const ECHO_POINT_FT: f64 = 10.0;
pub const ECHO_DELAYS_S: [f64; 2] = [0.1, 0.225];
/// The echo under water.
pub const ECHO_UNDER_WATER: [EchoTap; 1] = [EchoTap { delay_s: 0.4, gain: 0.4 }];
/// The longest delay the mixer takes from a tap (`0x60d884`), seconds.
pub const ECHO_MAX_DELAY_S: f64 = 3.0;

/// The echo a sound gets from where it comes from (MONSTER_EXE_ANALYSIS.md 12, "Echo under cover"; `0x41cd50`;
/// `echoTaps`). `covered(x, y, z)` says whether a point is under cover, None for no cover test.
pub fn echo_taps(pos: Option<[f64; 3]>, covered: Option<&dyn Fn(f64, f64, f64) -> bool>, source_under: bool, listener_under: bool) -> Vec<EchoTap> {
    if source_under {
        return if listener_under { ECHO_UNDER_WATER.to_vec() } else { Vec::new() };
    }
    let (Some(pos), Some(covered)) = (pos, covered) else { return Vec::new() };
    if listener_under {
        return Vec::new();
    }
    let mut n = 0.0;
    for dz in [-ECHO_POINT_FT, 0.0, ECHO_POINT_FT] {
        for dx in [-ECHO_POINT_FT, 0.0, ECHO_POINT_FT] {
            if covered(pos[0] + dx, pos[1], pos[2] + dz) {
                n += if dx == 0.0 && dz == 0.0 { 2.0 } else { 1.0 };
            }
        }
    }
    if n == 0.0 {
        return Vec::new();
    }
    vec![EchoTap { delay_s: ECHO_DELAYS_S[0], gain: n * 0.1 * 1.1 }, EchoTap { delay_s: ECHO_DELAYS_S[1], gain: n * 0.1 * 0.7 }]
}

/// What counts as cover for a sound at `pos` (`coverFor`): the game's ground boxes, and OpenMTM2's addition for tracks
/// built of models, a model's face over the point, which counts only where the source itself is under one. None for no
/// cover.
pub fn cover_for<'a>(
    pos: [f64; 3],
    boxes: Option<&'a dyn Fn(f64, f64, f64) -> bool>,
    mesh_above: Option<&'a dyn Fn(f64, f64, f64) -> bool>,
) -> Option<impl Fn(f64, f64, f64) -> bool + 'a> {
    let under_mesh = mesh_above.is_some_and(|m| m(pos[0], pos[1], pos[2]));
    if boxes.is_none() && !under_mesh {
        return None;
    }
    Some(move |x, y, z| boxes.is_some_and(|b| b(x, y, z)) || (under_mesh && mesh_above.is_some_and(|m| m(x, y, z))))
}

/// Rain's pitch jitter each frame (`0x57581b`): up to 1.5% either way.
pub fn rain_jitter(random: Random) -> f64 {
    1.0 + (random() * 2.0 - 1.0) * 0.015
}
/// Rain heard from under water: 0.6 of its pitch.
pub const RAIN_UNDERWATER_PITCH: f64 = 0.6;
/// The game's two rain loop volumes: the rain itself (`rain4.wav`) and the rain on the roof in the cockpit
/// (`rainrf8.wav`).
pub const RAIN_GAIN: f64 = 0.25;
pub const RAIN_ROOF_GAIN: f64 = 0.7;
/// The roof's loop beside the port's rain loop at `rain_gain`, in the game's proportion.
pub fn roof_gain(rain_gain: f64) -> f64 {
    rain_gain * (RAIN_ROOF_GAIN / RAIN_GAIN)
}
/// Whether the rain drums on the roof: Rain (weather 4), the cockpit view, the camera not under water and open sky
/// over it.
pub fn rain_on_roof(weather: i32, cockpit: bool, underwater: bool, covered: bool) -> bool {
    crate::weather::plain_weather(weather) == 4 && cockpit && !underwater && !covered
}

/// A `.TR2` truck's own engine sounds (truck-build.js `engineSounds`), by the stems they are played by: none leaves the
/// game's, and a gear change may be `NO_SOUND`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EngineSounds {
    pub idle: Option<String>,
    pub run: Option<String>,
    pub throttle: Option<String>,
    pub second_gear: Option<String>,
    pub third_gear: Option<String>,
}

/// The name that makes a gear change silent (openphotex `MTM_NO_SOUND`).
pub const NO_SOUND: &str = openphotex::truck::tr2::MTM_NO_SOUND;

impl EngineSounds {
    /// Each with the game's sound it takes the place of (truck-audio.js `OWN_KEYS`).
    pub fn all(&mut self) -> [(&'static str, &mut Option<String>); 5] {
        [("STARTIDL", &mut self.idle), ("M1-2-M2", &mut self.run), ("ACCEL3B", &mut self.throttle), ("2NDGEAR", &mut self.second_gear), ("3RDGEAR", &mut self.third_gear)]
    }

    /// What is played for the game's engine sound `stock`: the truck's own, the game's, or none for a gear change it
    /// silences.
    pub fn of<'a>(&'a self, stock: &'a str) -> Option<&'a str> {
        let own = match stock {
            "STARTIDL" => &self.idle,
            "M1-2-M2" => &self.run,
            "ACCEL3B" => &self.throttle,
            "2NDGEAR" => &self.second_gear,
            "3RDGEAR" => &self.third_gear,
            _ => &None,
        };
        match own.as_deref() {
            Some(NO_SOUND) => None,
            own => Some(own.unwrap_or(stock)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() <= 1e-6, "{a} != {b}");
    }
    fn ev(rpm: f64, throttle: f64) -> EngineInput {
        EngineInput { rpm, throttle, ..Default::default() }
    }
    fn fixed(v: u32) -> impl FnMut(&'static str, u32) -> u32 {
        move |_, _| v
    }

    #[test]
    fn engine_idle_alone_below_1000_fading_by_3000() {
        let idle = engine_voices(&ev(800.0, 0.0));
        near(idle.idle.gain, 0.97);
        near(idle.mid.gain, 0.0);
        near(idle.accel.gain, 0.0);
        near(engine_voices(&ev(2000.0, 0.0)).idle.gain, 0.97 * 0.5);
        let running = engine_voices(&ev(3500.0, 0.0));
        near(running.idle.gain, 0.0);
        assert!(running.mid.gain > 0.5 && running.accel.gain > 0.1);
    }

    #[test]
    fn engine_pitch_halves_the_excursion() {
        near(engine_voices(&ev(3700.0, 0.0)).mid.rate, 1.0);
        near(engine_voices(&ev(5550.0, 0.0)).mid.rate, 1.25);
        near(engine_voices(&ev(40000.0, 0.0)).mid.rate, 1.6);
        near(engine_voices(&ev(1850.0, 0.0)).mid.rate, 1.0 / 1.5);
        near(engine_voices(&ev(100.0, 0.0)).mid.rate, 0.625);
        near(engine_voices(&EngineInput { airborne: 4.0, ..ev(3700.0, 0.0) }).mid.rate, 1.0 + 0.5 * 0.08);
        near(engine_voices(&ev(5550.0, 0.0)).accel.rate, 1.25 * 0.65);
        near(engine_voices(&EngineInput { random: 1.0, ..ev(3700.0, 0.0) }).mid.rate, 1.07);
        near(engine_voices(&EngineInput { random: 0.0, ..ev(3700.0, 0.0) }).mid.rate, 0.93);
    }

    #[test]
    fn engine_throttle_crossfade_and_countdown() {
        let coast = engine_voices(&ev(6500.0, 0.0));
        let floor = engine_voices(&ev(6500.0, 1.0));
        assert!(floor.accel.gain > coast.accel.gain);
        assert!(floor.mid.gain < coast.mid.gain);
        let held = engine_voices(&EngineInput { race_clock: Some(1.0), ..ev(4000.0, 1.0) });
        near(held.idle.gain, 0.97);
        near(held.mid.gain, 0.0);
        near(engine_voices(&EngineInput { race_clock: Some(3.0), ..ev(4000.0, 1.0) }).idle.gain, 0.0);
        near(engine_voices(&EngineInput { player: false, ..ev(800.0, 0.0) }).idle.gain, 0.85);
    }

    #[test]
    fn families_and_slip() {
        use SurfaceFamily::*;
        assert_eq!([1, 2, 3, 7, 10, 12].map(surface_family), [Cement, Dirt, Ice, Gravel, Rock, Gravel]);
        assert_eq!(skid_amount(true, 1000.0, [300.0, 0.0, 300.0]), 0.0);
        assert!(skid_amount(true, 1000.0, [900.0, 0.0, 700.0]) > 0.3);
        assert_eq!(skid_amount(false, 1000.0, [9999.0, 0.0, 0.0]), 0.0);
    }

    #[test]
    fn skid_samples_are_mtm2s() {
        let s = |n: &str, g: f64| Some(Sample { name: n.into(), gain: g });
        assert_eq!(corner_sample(100, &mut fixed(1)), s("SKID-C2", 0.7));
        assert_eq!(corner_sample(0, &mut fixed(1)), s("SKID-C2", 0.7));
        assert_eq!(corner_sample(500, &mut fixed(2)), s("SKID-D2", 1.1));
        assert_eq!(corner_sample(1200, &mut fixed(3)), s("SKID-G3", 1.3));
        assert_eq!(corner_sample(1300, &mut fixed(1)), s("SNWSKID5", 0.35));
        assert_eq!(corner_sample(1100, &mut fixed(1)).unwrap().name, "CORNROC1");
        assert_eq!(corner_sample(-1, &mut fixed(1)), None);
        assert_eq!(spin_sample(900, &mut fixed(1)), s("SPINICE", 1.0));
        assert_eq!(spin_sample(1400, &mut fixed(2)), s("SPINROC2", 1.0));
        assert_eq!(spin_sample(600, &mut fixed(1)), s("SKID-D1", 1.1));
        assert_eq!(spin_sample(100, &mut fixed(1)), s("SKID-C2", 0.7));
        let mtm1 = ["CORNCEM", "CORNDIR", "CORNICE", "SPINCEM", "SPINDIR", "SKIDCEM", "SKIDDIR", "SKIDICE", "SKIDROC"];
        for code in (0..=1400).step_by(100) {
            for v in 1..=3 {
                for name in [corner_sample(code, &mut fixed(v)).unwrap().name, spin_sample(code, &mut fixed(v)).unwrap().name] {
                    assert!(!mtm1.iter().any(|p| name.starts_with(p)), "{name}");
                }
            }
        }
    }

    #[test]
    fn skid_surface_codes() {
        assert_eq!(skid_surface(214, true, 0), 200);
        assert_eq!(skid_surface(214, false, 0), -1);
        assert_eq!(skid_surface(100, true, 5), 900);
        assert_eq!(skid_surface(1300, true, 5), 800);
        assert_eq!(skid_surface(1400, true, 5), 1400);
    }

    #[test]
    fn a_variant_is_never_the_last() {
        let mut values = vec![0.1, 0.1, 0.1, 0.9].into_iter();
        let mut r = move || values.next().unwrap_or(0.5);
        let mut p = VariantPicker::new();
        assert_eq!(p.pick("d", 2, &mut r), 1);
        assert_eq!(p.pick("d", 2, &mut r), 2);
    }

    #[test]
    fn sliding_and_spin() {
        assert!(tire_sliding(false, true, 0.98, 40.0));
        assert!(!tire_sliding(false, true, -0.96, 40.0));
        assert!(tire_sliding(true, true, -0.96, 40.0));
        assert!(!tire_sliding(true, true, 0.9, 40.0));
        assert!(!tire_sliding(true, true, 1.0, 20.0));
        assert!(!tire_sliding(true, false, 1.0, 40.0));
        let dirt = [SpinTire { on_ground: true, surface: 200 }];
        let grass = [SpinTire { on_ground: true, surface: 600 }];
        assert_eq!(spin_action(1.0, 1.0, 20.0, &dirt), Some(SpinAction::Start));
        assert_eq!(spin_action(1.0, 1.0, 20.0, &grass), None);
        assert_eq!(spin_action(0.9, 0.9, 20.0, &dirt), None);
        assert_eq!(spin_action(0.0, 1.0, 20.0, &dirt), Some(SpinAction::Stop));
        assert_eq!(spin_action(1.0, 1.0, 0.5, &dirt), Some(SpinAction::Stop));
        assert_eq!(spin_action(1.0, 1.0, 80.0, &dirt), None);
        assert_eq!(spin_action(1.0, 1.0, 110.0, &dirt), Some(SpinAction::Stop));
    }

    #[test]
    fn water_and_bridges() {
        near(splash_gain(-9.0).unwrap(), 1.1);
        assert_eq!(splash_gain(-30.0), Some(1.7));
        assert_eq!(splash_gain(2.0), None);
        near(wade_gain(5.0), 0.6);
        assert_eq!(wade_gain(50.0), 1.2);
        assert_eq!(bridge_voice(1.0), None);
        near(bridge_voice(30.0).unwrap().gain, 0.5);
        near(bridge_voice(18.0).unwrap().rate, 0.3);
        assert_eq!(bridge_voice(200.0).unwrap().gain, 1.4);
    }

    #[test]
    fn crashes_gears_timers_loops() {
        let mut one = |_| 1;
        let mut two = |_| 2;
        assert_eq!(impact_sound(300.0, false, &mut one), None);
        assert_eq!(impact_sound(5000.0, false, &mut one).unwrap().name, "SUSPEN5");
        assert_eq!(impact_sound(5000.0, false, &mut two).unwrap().name, "SUSPEN6");
        assert_eq!(impact_sound(5000.0, true, &mut one).unwrap().name, "SUSPEN1");
        assert_eq!(impact_sound(5000.0, true, &mut two).unwrap().name, "SUSPEN3");
        assert_eq!(impact_sound(60000.0, false, &mut one).unwrap().gain, 1.8);
        assert_eq!(gear_sound(4, 5), Some("2NDGEAR"));
        assert_eq!(gear_sound(5, 6), Some("3RDGEAR"));
        assert_eq!(gear_sound(6, 5), None);
        near(next_delay(1.0, 80.0, &mut || 0.5), 40.5);
        assert_eq!(loop_region(Some(KlpLoop { start: 86339.0, end: None }), 100000.0), Some(Region { start: 86339.0, end: 100000.0 }));
        assert_eq!(loop_region(Some(KlpLoop { start: 500.0, end: Some(100.0) }), 1000.0), None);
        assert_eq!(loop_region(None, 1000.0), None);
    }

    #[test]
    fn object_hits() {
        let s = |n: &str, g: f64| Some(Sample { name: n.into(), gain: g });
        assert_eq!(object_hit_sound(Some("fenceht7.wav"), 2), s("fenceht7", 1.0));
        assert_eq!(object_hit_sound(None, 4), s("pylon", 1.0));
        assert_eq!(object_hit_sound(None, 1), s("hitPost1", 1.0));
        assert_eq!(object_hit_sound(Some("cowpain.wav"), 2), s("cowpain", 4.0));
        assert_eq!(object_hit_sound(Some("strike1.wav"), 2), s("strike1", 3.0));
        assert_eq!(object_hit_sound(Some("hay.wav"), 3), s("hay", 0.6));
        assert_eq!(object_hit_sound(None, 7), None);
    }

    #[test]
    fn horns() {
        assert_eq!(horn_sample(false, -1, &mut || 0.5).name, "HORN1");
        assert_eq!(horn_sample(true, -1, &mut || 0.5).name, "HORN-A");
        let mut seq = vec![0.5, 0.1].into_iter();
        assert_eq!(horn_sample(true, 1, &mut || seq.next().unwrap()).name, "HORN1");
        assert_eq!(horn_sample(true, -1, &mut || 0.9).gain, 1.5);
    }

    #[test]
    fn mixer_fade_range_and_cull() {
        assert_eq!(attenuation(0.0, 1000.0), 1.0);
        near(attenuation(250.0, 1000.0), 0.5);
        assert_eq!(attenuation(1000.0, 1000.0), 0.0);
        assert_eq!(attenuation(4000.0, 1000.0), 0.0);
        assert_eq!([0, 2, 3, 4, 5, 7].map(sound_range), [1000.0, 500.0, 300.0, 800.0, 700.0, 1000.0]);
        let levels: Vec<f64> = (0..20).map(|i| (i + 1) as f64 / 40.0).collect();
        let keep = cull_voices(&levels, MAX_VOICES, &[]);
        assert_eq!(keep.iter().filter(|k| **k).count(), MAX_VOICES);
        assert!(keep[19]);
        assert!(!keep[0]);
        assert_eq!(cull_voices(&[INAUDIBLE_GAIN / 2.0, 0.5], MAX_VOICES, &[]), [false, true]);
        let mut levels = vec![0.5; 17];
        levels[16] = 0.55;
        let held: Vec<bool> = (0..17).map(|i| i < 16).collect();
        assert!(!cull_voices(&levels, 16, &held)[16]);
        levels[16] = 0.9;
        assert!(cull_voices(&levels, 16, &held)[16]);
    }

    #[test]
    fn accel3b_klp_loops_its_tail() {
        let klp = lenient_klp(b"3\r\n5\r\n0 11828\r\n0 11828\r\n13631 11828\r\n0 11828\r\n");
        assert_eq!(klp, Some(KlpLoop { start: 11828.0, end: None }));
        assert_eq!(loop_region(klp, 18686.0), Some(Region { start: 11828.0, end: 18686.0 }));
        assert_eq!(lenient_klp(b"1 5"), None);
    }

    #[test]
    fn echo_under_cover() {
        let all = echo_taps(Some([100.0, 5.0, 100.0]), Some(&|_, _, _| true), false, false);
        assert_eq!(all.len(), 2);
        near(all[0].delay_s, 0.1);
        near(all[0].gain, 1.1);
        near(all[1].delay_s, 0.225);
        near(all[1].gain, 0.7);
        near(echo_taps(Some([100.0, 5.0, 100.0]), Some(&|x, _, z| x == 100.0 && z == 100.0), false, false)[0].gain, 0.22);
        near(echo_taps(Some([100.0, 5.0, 100.0]), Some(&|x, _, z| x == 110.0 && z == 110.0), false, false)[1].gain, 0.07);
        echo_taps(Some([0.0, 7.5, 0.0]), Some(&|_, y, _| { assert_eq!(y, 7.5); false }), false, false);
        assert!(echo_taps(Some([0.0; 3]), Some(&|_, _, _| false), false, false).is_empty());
        assert_eq!(echo_taps(Some([0.0; 3]), Some(&|_, _, _| true), true, true), vec![EchoTap { delay_s: 0.4, gain: 0.4 }]);
        assert!(echo_taps(Some([0.0; 3]), Some(&|_, _, _| true), true, false).is_empty());
        assert!(echo_taps(Some([0.0; 3]), Some(&|_, _, _| true), false, true).is_empty());
        let not_over: &dyn Fn(f64, f64, f64) -> bool = &|x, _, _| x != 0.0;
        assert!(cover_for([0.0; 3], None, Some(not_over)).is_none());
        let over: &dyn Fn(f64, f64, f64) -> bool = &|_, _, _| true;
        assert!(cover_for([0.0; 3], None, Some(over)).unwrap()(10.0, 0.0, 10.0));
    }

    #[test]
    fn under_water_and_rain() {
        assert_eq!(underwater_mix(false, false), LoopVoice { gain: 1.0, rate: 1.0 });
        assert_eq!(underwater_mix(true, false), LoopVoice { gain: 1.0, rate: 0.9 });
        assert_eq!(underwater_mix(false, true), LoopVoice { gain: 0.2, rate: UNDERWATER_PITCH });
        assert_eq!(underwater_mix(true, true), LoopVoice { gain: 1.2, rate: UNDERWATER_PITCH });
        assert!(rain_on_roof(4, true, false, false));
        assert!(!rain_on_roof(4, false, false, false));
        assert!(!rain_on_roof(4, true, true, false));
        assert!(!rain_on_roof(4, true, false, true));
        assert!(!rain_on_roof(5, true, false, false));
        assert_eq!(roof_gain(RAIN_GAIN), RAIN_ROOF_GAIN);
        assert_eq!(rain_jitter(&mut || 0.0), 0.985);
        assert_eq!(rain_jitter(&mut || 0.5), 1.0);
    }

    #[test]
    fn mtm1_samples() {
        assert_eq!(mtm1_corner_sample(1000).unwrap().name, "CORNDIR1");
        assert_eq!(mtm1_spin_sample(200, 0), None);
        assert_eq!(mtm1_spin_sample(200, 2).unwrap().name, "SPINDIR2");
        assert_eq!(mtm1_skid_sample(300, 1), None);
        assert_eq!(mtm1_skid_sample(200, 2).unwrap().name, "SKIDDIR2");
        assert_eq!(mtm1_variant(&mut || 0.5), 2);
    }
}
