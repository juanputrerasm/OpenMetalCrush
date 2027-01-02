//! The trucks' sound in a race, ported from OpenMTM2 `src/audio/truck-audio.js`: per truck the engine's three loops, a
//! corner and a wheelspin loop on each rear tire that follow its surface, the water and bridge loops, and one-shots for
//! gear changes, hull impacts and splashes. The sim sends each truck's sound state with its pose; the rules are in
//! `omc_rules::sound_model`. The player's truck is heard unpositioned, the others where they are.
//!
//! The JavaScript's voice promises are voice ids here (the mixer answers at once); "still playing" is asked of the
//! mixer each frame.

use crate::mixer::{Bus, Mixer, PlayOptions, Tag, VoiceId};
use omc_rules::air_calls::{air_call, AirCall, AirCallSwitches};
use omc_rules::sound_model::{
    bridge_voice, corner_sample, engine_voices, gear_sound, horn_sample, impact_sound, mtm1_corner_sample, mtm1_skid_sample, mtm1_spin_sample, mtm1_variant,
    skid_rate, skid_surface, spin_action, spin_sample, splash_gain, tire_sliding, wade_gain, EchoTap, EngineInput, SpinAction, SpinTire, TruckSound,
    VariantPicker, EngineSounds, BRIDGE_SURFACES, NO_SOUND, MTM1_SKID_SPEED, UNDERWATER_PITCH, YEEHAW_GAIN,
};

const ENGINE_LOOPS: [&str; 3] = ["STARTIDL", "M1-2-M2", "ACCEL3B"];
/// The rear tires (RR, RL): the only ones with skid voices.
const REAR: [usize; 2] = [2, 3];
/// Trucks farther than this from the listener get no skid voice, and their one-shots are skipped, feet.
pub const AUDIBLE_FT: f64 = 900.0;
/// How long a hull impact's level lingers as the bar the next knock must clear.
const IMPACT_FADE_S: f64 = 2.0;
const PRELOAD: [&str; 25] = [
    "SUSPEN1", "SUSPEN3", "SUSPEN5", "SUSPEN6", "2NDGEAR", "3RDGEAR", "SPLASH1", "WTR-ABV1", "YEEHAW", "HUEY", "TERADCY1", "TERADCY2", "SKID-C2",
    "SKID-D1", "SKID-D2", "SKID-G1", "SKID-G2", "SKID-G3", "SNWSKID5", "SNWSKID6", "SNWSKID7", "SPINICE", "SPINROC1", "SPINROC2", "SPINROC3",
];

/// The switches the trucks' sound reads.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TruckAudioOptions {
    pub kooky_horn: bool,
    pub mtm1_sounds: bool,
    pub air_calls: AirCallSwitches,
    /// The voices' tag (`TAG_RACE`, `TAG_REPLAY`).
    pub tag: Tag,
}

/// One truck this frame: where it is (game feet), its sound (None: not heard), whether it is damaged, and the echo
/// under cover where it is (game/sound-model.js `echoTaps`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TruckFrame {
    pub pos: [f64; 3],
    pub sound: Option<TruckSound>,
    pub damaged: bool,
    pub echo: Vec<EchoTap>,
}

/// What the trucks' sound hands on to the world's (truck-audio.js `onHit`, `onCrash`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TruckEvent {
    /// A truck touched an object: its sound comes from the object, `pos`.
    Hit { sit_index: i64, force: f64, pos: [f64; 3], truck: usize },
    /// Two trucks met: their crash, from this truck (`own`: the player's, heard in the cab).
    Crash { pos: [f64; 3], own: bool, speed: f64, evo: bool },
}

#[derive(Debug, Clone, Default)]
struct Skid {
    voice: Option<VoiceId>,
    rate: f64,
}

#[derive(Debug, Clone)]
struct Rear {
    tire: usize,
    code: i32,
    corner: Skid,
    spin: Skid,
}

// ft-lbf of closing work. A light touch must not duck the engine.
fn wall_level(work: f64) -> f64 {
    ((work - 2.).max(0.) / 16000.).sqrt().min(1.)
}
// Live races. Preserve the quiet end and give high closing energies
// headroom above the former 16,000 ft-lbf ceiling.
fn crash_gain(work: f64, closing: f64) -> f64 {
    let x = ((work - 2.).max(0.) / 16000.).sqrt().max(closing / 28.);
    1.55 * x.min(1.) + 1.15 * ((x - 0.4) / 2.6).clamp(0., 1.)
}
fn travel_gain(a: usize, level: f64) -> f64 {
    let scale = if a == 0 { 2.15 } else { 1.55 };
    let range = if a == 0 { 1. } else { 0.38 };
    scale * (level / range).clamp(0., 1.).sqrt()
}
#[test]
fn progressive_wall_levels() {
    assert_eq!(wall_level(0.), 0.);
    assert!(wall_level(100.) < 0.1 && wall_level(2000.) > 0.3);
    assert_eq!(wall_level(20000.), 1.);
}
#[test]
fn evo_fades() {
    for name in ["EV2_2000RPM", "EV2_I4_5000", "EV2_V6_5000"] {
        for load in [0., 0.5, 1.] {
            let mut prev = evo_levels(name, 500., load).1;
            for r in 501..=6500 {
                let next = evo_levels(name, r as f64, load).1;
                assert!((0..3).all(|k| (prev[k] - next[k]).abs() < 0.005));
                assert!(next.iter().any(|g| *g > 0.));
                prev = next;
            }
        }
    }
}
// The optional enhanced EVO2 bank has steady low/high recordings for the small engines; retail has generic RPM loops.
// Use equal-power fades. The mixer measures each source loop independently.
fn evo_levels(mid_sample: &str, rpm: f64, throttle: f64) -> ([f64; 3], [f64; 3]) {
    let r = rpm.clamp(450., 9500.);
    let load = throttle.clamp(0., 1.);
    // Extend the V8 overlap on both sides of the original transition.
    // Keep the pitch anchors independent of recording loudness.
    let (bases, low, mid, hi) = match mid_sample {
        "EV2_I4_5000" | "EV2_V6_5000" => ([1000., 5000., 5000.], 900., 5000., 5000.),
        _ => ([1000., 2000., 4000.], 800., 2300., 4000.),
    };
    let j = usize::from(r > mid && hi > mid);
    let (a, b) = if j == 0 { (low, mid) } else { (mid, hi) };
    let t = ((r - a) / (b - a)).clamp(0., 1.);
    let t = t + (load - 0.45) * 0.55 * t * (1. - t);
    let angle = t * t * (3. - 2. * t) * std::f64::consts::FRAC_PI_2;
    let mut g = [0.; 3];
    g[j] = angle.cos() * (if j == 0 { 0.72 + 0.14 * load } else { 0.72 + 0.28 * load });
    g[j + 1] = angle.sin() * (0.72 + 0.28 * load);
    (bases.map(|b| (r / b).clamp(0.35, 3.0)), g)
}

#[derive(Debug, Clone)]
struct Truck {
    crash_hold: f64,
    motor_state: Option<(f64, f64)>,
    engine: Option<[Option<VoiceId>; 3]>,
    heli: Option<VoiceId>,
    gear: Option<i32>,
    gear_voice: Option<VoiceId>,
    gear_cooldown: f64,
    compression_quiet: f64,
    suspension_gap: [f64; 2],
    suspension_voice: [Option<VoiceId>; 2],
    suspension_peak: [f64; 2],
    sim_crash: Option<VoiceId>,
    travel_hold: f64,
    impact_voice: Option<VoiceId>,
    impact_gap: f64,
    impact_ref: f64,
    rear: [Rear; 2],
    sliding: [bool; 4],
    throttle: f64,
    brake: f64,
    in_water: bool,
    dry_for: f64,
    wind: Option<VoiceId>,
    rolling: Option<VoiceId>,
    wade: Option<VoiceId>,
    bridges: [Option<VoiceId>; 2],
    pitch: f64,
    echo: Vec<EchoTap>,
    screech: f64,
}

impl Truck {
    fn new() -> Truck {
        Truck {
            crash_hold: 0.,
            motor_state: None,
            engine: None,
            heli: None,
            gear: None,
            gear_voice: None,
            gear_cooldown: 0.0,
            compression_quiet: 1.,
            suspension_gap: [0.; 2],
            suspension_voice: [None; 2],
            suspension_peak: [0.; 2],
            sim_crash: None,
            travel_hold: 0.,
            impact_voice: None,
            impact_gap: 0.0,
            impact_ref: 0.0,
            rear: REAR.map(|tire| Rear { tire, code: -1, corner: Skid::default(), spin: Skid::default() }),
            sliding: [false; 4],
            throttle: 0.0,
            brake: 0.0,
            in_water: false,
            dry_for: f64::INFINITY,
            wind: None,
            rolling: None,
            wade: None,
            bridges: [None, None],
            pitch: 1.0,
            echo: Vec::new(),
            screech: 0.0,
        }
    }
}

fn playing(m: &dyn Mixer, v: Option<VoiceId>) -> bool {
    v.is_some_and(|v| m.playing(v))
}

fn stop(m: &mut dyn Mixer, v: &mut Option<VoiceId>) {
    if let Some(id) = v.take() {
        m.stop(id);
    }
}

/// The trucks' sound (`createTruckAudio`).
pub struct TruckAudio {
    /// How loud each truck's engine is against its own (an imported mutator's `engineVolume`); 1 for one past the end.
    pub engines: Vec<f64>,
    trucks: Vec<Truck>,
    player: usize,
    opts: TruckAudioOptions,
    corner_pick: VariantPicker,
    spin_pick: VariantPicker,
    last_horn: i32,
    /// The trucks' own engine sounds (`.TR2`), those the install cannot play given up as the race starts, and whether
    /// they are heard (Options, Advanced: "Trucks' own engine sounds").
    own: Vec<Option<EngineSounds>>,
    own_on: bool,
    muted: bool,
    preloaded: bool,
    rng: Xorshift,
}

/// The `[0, 1)` draws (`Math.random`).
#[derive(Debug, Clone)]
pub struct Xorshift(pub u64);

impl Xorshift {
    pub fn draw(&mut self) -> f64 {
        let s = &mut self.0;
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        (*s >> 11) as f64 / (1u64 << 53) as f64
    }
}

impl TruckAudio {
    /// `count` trucks, `player` the one heard in the cab (`usize::MAX` for none, as a replay hears every truck where it
    /// is).
    pub fn new(count: usize, player: usize, opts: TruckAudioOptions, seed: u64) -> TruckAudio {
        TruckAudio {
            engines: Vec::new(),
            trucks: (0..count).map(|_| Truck::new()).collect(),
            player,
            opts,
            corner_pick: VariantPicker::new(),
            spin_pick: VariantPicker::new(),
            last_horn: -1,
            own: Vec::new(),
            own_on: true,
            muted: false,
            preloaded: false,
            rng: Xorshift(seed | 1),
        }
    }

    /// The trucks' own engine sounds, by truck: each takes the place of the game's, played just as it is.
    pub fn with_engine_sounds(mut self, own: Vec<Option<EngineSounds>>) -> TruckAudio {
        self.own = own;
        self
    }

    /// The switch in Options, at once (`setOwn`): the trucks with sounds of their own start their engines afresh.
    pub fn set_own_sounds(&mut self, m: &mut dyn Mixer, on: bool) {
        if std::mem::replace(&mut self.own_on, on) == on {
            return;
        }
        for (t, _) in self.trucks.iter_mut().zip(&self.own).filter(|(_, own)| own.is_some()) {
            for v in t.engine.iter_mut().flatten() {
                stop(m, v);
            }
            t.engine = None;
        }
    }

    /// What truck `i` plays for the game's engine sound `stock`: its own, the game's, or none for a gear change it
    /// silences.
    fn engine_sample(&self, i: usize, stock: &'static str) -> Option<&str> {
        match self.own.get(i).and_then(|o| o.as_ref()).filter(|_| self.own_on) {
            Some(own) => own.of(stock),
            None => Some(stock),
        }
    }

    // The engine preference controls the motor, not tire effects.
    fn evo(&self, i: usize) -> bool {
        self.own.get(i).and_then(Option::as_ref).and_then(|b| b.idle.as_deref()).is_some_and(|n| n.starts_with("EV2_"))
    }

    fn random(&mut self) -> f64 {
        self.rng.draw()
    }

    fn at(&self, i: usize, pos: [f64; 3]) -> Option<[f64; 3]> {
        if i == self.player {
            None
        } else {
            Some(pos)
        }
    }

    fn opt(&self, gain: f64, i: usize, pos: [f64; 3]) -> PlayOptions {
        PlayOptions::gain(gain).at(self.at(i, pos)).tag(self.opts.tag)
    }

    /// The horn (0x429490) of a truck, from where it is.
    pub fn horn(&mut self, m: &mut dyn Mixer, i: usize, pos: [f64; 3]) {
        let rng = &mut self.rng;
        let h = horn_sample(self.opts.kooky_horn, self.last_horn, &mut || rng.draw());
        self.last_horn = h.index;
        let o = self.opt(h.gain, i, pos);
        let name = if self.evo(i) && !self.opts.kooky_horn && m.has_sample("EV2_TRUCK-HORN") { "EV2_TRUCK-HORN" } else { h.name };
        m.play(name, &o);
    }

    /// YeeHaw (0x429350) of a truck, from where it is.
    pub fn yeehaw(&mut self, m: &mut dyn Mixer, i: usize, pos: [f64; 3]) {
        let o = self.opt(YEEHAW_GAIN, i, pos);
        m.play("YEEHAW", &o);
    }

    /// Silenced (a race's instant replay plays over it): the engines hushed and the loops stopped, until let go.
    pub fn set_muted(&mut self, m: &mut dyn Mixer, on: bool) {
        self.muted = on;
        if !on {
            return;
        }
        for t in &mut self.trucks {
            for v in t.engine.iter().flatten().flatten() {
                m.set_gain(*v, 0.0);
            }
            for r in &mut t.rear {
                stop(m, &mut r.corner.voice);
                stop(m, &mut r.spin.voice);
            }
            stop(m, &mut t.wind);
            stop(m, &mut t.rolling);
            stop(m, &mut t.wade);
            for b in &mut t.bridges {
                stop(m, b);
            }
            stop(m, &mut t.heli);
        }
    }

    /// Start a rear tire's corner or spin loop for its surface, unless one plays (0x4297a0, 0x429840).
    fn start_skid(&mut self, m: &mut dyn Mixer, i: usize, j: usize, corner: bool, pos: [f64; 3]) {
        let r = &self.trucks[i].rear[j];
        let skid = if corner { &r.corner } else { &r.spin };
        if playing(m, skid.voice) {
            return;
        }
        // With "MTM1 sounds" MTM1's samples, and only from the RL tire: MTM1 has one of each a truck.
        let evo = self.evo(i);
        if !evo && self.opts.mtm1_sounds && r.tire != 3 {
            return;
        }
        let code = r.code;
        let sample = if !evo && self.opts.mtm1_sounds {
            if corner {
                mtm1_corner_sample(code)
            } else {
                let v = mtm1_variant(&mut || self.random());
                mtm1_spin_sample(code, v)
            }
        } else {
            let rng = &mut self.rng;
            let picker = if corner { &mut self.corner_pick } else { &mut self.spin_pick };
            let mut pick = |family: &'static str, n: u32| picker.pick(family, n, &mut || rng.draw());
            if corner {
                corner_sample(code, &mut pick)
            } else {
                spin_sample(code, &mut pick)
            }
        };
        let rate = skid_rate(&mut || self.random(), 1.0);
        let pitch = self.trucks[i].pitch;
        let voice = sample.and_then(|s| {
            let gain = s.gain * if i == self.player { 1.0 } else { 0.9 };
            let o = PlayOptions::looped(gain).bus(Bus::Tires).rate(rate * pitch).at(self.at(i, pos)).echo(&self.trucks[i].echo).tag(self.opts.tag);
            let name = match s.name.as_str() {
                "SKID-C2" if corner => "EV2_SKID-C1",
                "SKID-C2" => "EV2_SKID_01",
                "SPINICE" => "EV2_GROUND_SNOW2",
                n if n.starts_with("SNWSKID") => "EV2_GROUND_SNOW2",
                _ => "EV2_SPINDIR2",
            };
            let clip = if evo && m.has_sample(name) { name } else { &s.name };
            m.play(clip, &o)
        });
        let r = &mut self.trucks[i].rear[j];
        let skid = if corner { &mut r.corner } else { &mut r.spin };
        *skid = Skid { voice, rate };
    }

    fn loop_voice(&self, m: &mut dyn Mixer, name: &str, gain: f64, rate: f64, i: usize, pos: [f64; 3]) -> Option<VoiceId> {
        let o = PlayOptions::looped(gain).rate(rate).at(self.at(i, pos)).echo(&self.trucks[i].echo).tag(self.opts.tag);
        m.play(name, &o)
    }

    /// One frame (`update`): `listener` the camera's position, game feet; `clock` the race clock, or None;
    /// `listener_under` the camera under the water level.
    pub fn update(&mut self, m: &mut dyn Mixer, dt: f64, frames: &[TruckFrame], listener: [f64; 3], clock: Option<f64>, listener_under: bool) -> Vec<TruckEvent> {
        let mut events = Vec::new();
        if !self.preloaded {
            self.preloaded = true;
            m.preload(&PRELOAD);
            if (0..self.own.len()).any(|i| self.evo(i)) {
                m.preload(&[
                    "EV2_SKID-C1",
                    "EV2_SKID_01",
                    "EV2_SPINDIR2",
                    "EV2_GROUND_SNOW2",
                    "EV2_GROUND_LOW",
                    "EV2_WIND",
                    "EV2_SUSPENSION_03",
                    "EV2_SUSPENSION_03_1",
                    "EV2_HIT-METAL1",
                    "EV2_HIT-METAL2",
                    "EV2_WATER_SPLASH_01",
                    "EV2_WATER-WADING_01",
                    "EV2_DRIVE-BRIDGE",
                ]);
            }
            // Each custom clip is optional. Keep contextual EVO requests
            // even when the file is absent; the source tries equivalents,
            // and an unavailable individual loop is simply silent.
            for (_, name) in self.own.iter_mut().flatten().flat_map(|o| o.all()) {
                if name.as_deref().is_some_and(|n| n != NO_SOUND && !n.starts_with("EV2_") && !m.has_sample(n)) {
                    *name = None;
                }
            }
        }
        if self.muted {
            return events;
        }
        while self.trucks.len() < frames.len() {
            self.trucks.push(Truck::new());
        }
        for (i, f) in frames.iter().enumerate() {
            let Some(s) = f.sound else { continue };
            self.truck_frame(m, dt, i, f, &s, listener, clock, listener_under, &mut events);
        }
        events
    }

    #[allow(clippy::too_many_arguments)]
    fn truck_frame(&mut self, m: &mut dyn Mixer, dt: f64, i: usize, f: &TruckFrame, s: &TruckSound, listener: [f64; 3], clock: Option<f64>, listener_under: bool, events: &mut Vec<TruckEvent>) {
        let player = i == self.player;
        let evo = self.evo(i);
        let evo_motor = evo && self.own_on;
        let pos = f.pos;
        // A truck in water heard from under water: its loops and gear sounds lower (0x41bbd0).
        let pitch = if listener_under && s.in_water { UNDERWATER_PITCH } else { 1.0 };
        if pitch != self.trucks[i].pitch {
            self.trucks[i].pitch = pitch;
            for r in &self.trucks[i].rear {
                for k in [&r.corner, &r.spin] {
                    if let Some(v) = k.voice {
                        m.set_rate(v, k.rate * pitch);
                    }
                }
            }
        }
        let near = player || (pos[0] - listener[0]).hypot(pos[2] - listener[2]) < AUDIBLE_FT;
        // The echo under cover: every sound of the truck follows it.
        if f.echo != self.trucks[i].echo {
            let t = &mut self.trucks[i];
            t.echo.clone_from(&f.echo);
            let voices: Vec<VoiceId> = t
                .engine
                .iter()
                .flatten()
                .flatten()
                .copied()
                .chain(t.rear.iter().flat_map(|r| [r.corner.voice, r.spin.voice]).flatten())
                .chain(t.wade)
                .chain(t.bridges.iter().flatten().copied())
                .chain(t.gear_voice)
                .collect();
            for v in voices {
                m.set_echo(v, &f.echo);
            }
        }

        // The engine.
        if self.trucks[i].engine.is_none() && near {
            let mut voices = [None; 3];
            for (k, stock) in ENGINE_LOOPS.into_iter().enumerate() {
                if k == 2 && evo_motor && self.engine_sample(i, "M1-2-M2") == self.engine_sample(i, "ACCEL3B") {
                    continue;
                }
                let o = PlayOptions { random_start: true, ..PlayOptions::looped(0.0) }
                    .bus(Bus::Motor)
                    .at(self.at(i, pos))
                    .echo(&self.trucks[i].echo)
                    .tag(self.opts.tag);
                voices[k] = self.engine_sample(i, stock).and_then(|name| m.play(name, &o));
            }
            self.trucks[i].engine = Some(voices);
        }
        let engine_draw = self.trucks[i].engine.map(|_| self.random());

        // Skids (0x41bbd0, 0x47c480, 0x477520): no braking skid, a corner loop and a spin loop per rear tire.
        if !near {
            for r in &mut self.trucks[i].rear {
                stop(m, &mut r.corner.voice);
                stop(m, &mut r.spin.voice);
            }
        } else {
            // A rear tire on a new surface: the loops that play start over with the new surface's sample.
            for (j, &k) in REAR.iter().enumerate() {
                let tire = s.tires[k];
                let code = skid_surface(tire.surface, tire.on_ground, s.weather);
                if code == self.trucks[i].rear[j].code {
                    continue;
                }
                self.trucks[i].rear[j].code = code;
                for corner in [true, false] {
                    let r = &mut self.trucks[i].rear[j];
                    let skid = if corner { &mut r.corner } else { &mut r.spin };
                    if playing(m, skid.voice) {
                        stop(m, &mut skid.voice);
                        self.start_skid(m, i, j, corner, pos);
                    }
                }
            }
            let was = self.trucks[i].sliding;
            self.trucks[i].sliding = std::array::from_fn(|k| tire_sliding(was[k], s.tires[k].on_ground, s.tires[k].lateral, s.speed));
            let slides = self.trucks[i].sliding.iter().any(|b| *b);
            if slides {
                for j in 0..2 {
                    self.start_skid(m, i, j, true, pos);
                }
            }
            if !slides {
                for r in &mut self.trucks[i].rear {
                    stop(m, &mut r.corner.voice);
                }
            }
            let tires: Vec<SpinTire> = s.tires.iter().map(|t| SpinTire { on_ground: t.on_ground, surface: t.surface }).collect();
            match spin_action(s.throttle, self.trucks[i].throttle, s.forward, &tires) {
                Some(SpinAction::Start) => {
                    for j in 0..2 {
                        self.start_skid(m, i, j, false, pos);
                    }
                }
                Some(SpinAction::Stop) => {
                    for r in &mut self.trucks[i].rear {
                        stop(m, &mut r.spin.voice);
                    }
                }
                None => {}
            }
            if !player {
                for r in &self.trucks[i].rear {
                    for v in [r.corner.voice, r.spin.voice].into_iter().flatten() {
                        m.set_position(v, pos);
                    }
                }
            }
        }
        self.trucks[i].throttle = s.throttle;
        // MTM1's brake skid (0x43d050): the brake going on from fully off, fast enough: each rear tire's, once.
        if !evo && self.opts.mtm1_sounds && near && s.brake > 0.0 && self.trucks[i].brake <= 0.0 && s.speed > MTM1_SKID_SPEED {
            for j in 0..2 {
                let code = self.trucks[i].rear[j].code;
                let v = mtm1_variant(&mut || self.random());
                if let Some(sample) = mtm1_skid_sample(code, v) {
                    let o = self.opt(sample.gain * if player { 1.0 } else { 0.9 }, i, pos).bus(Bus::Tires).echo(&self.trucks[i].echo);
                    m.play(&sample.name, &o);
                }
            }
        }
        self.trucks[i].brake = s.brake;

        // Water (0x41bbd0): a splash on going in, by how fast the truck came down, and the wading loop while in. A
        // splash needs half a second out of the water before it.
        if near && s.in_water && !self.trucks[i].in_water && self.trucks[i].dry_for > 0.5 {
            if let Some(gain) = splash_gain(s.vy) {
                let o = self.opt(gain, i, pos).echo(&self.trucks[i].echo);
                let clip = if evo && m.has_sample("EV2_WATER_SPLASH_01") { "EV2_WATER_SPLASH_01" } else { "SPLASH1" };
                m.play(clip, &o);
            }
        }
        self.trucks[i].dry_for = if s.in_water { 0.0 } else { self.trucks[i].dry_for + dt };
        self.trucks[i].in_water = s.in_water;
        if near && s.in_water {
            // Heard from under water the wading loop is not started (0x41bbd0).
            if !playing(m, self.trucks[i].wade) && !listener_under {
                let clip = if evo && m.has_sample("EV2_WATER-WADING_01") { "EV2_WATER-WADING_01" } else { "WTR-ABV1" };
                self.trucks[i].wade = self.loop_voice(m, clip, wade_gain(s.speed), 1.0, i, pos);
            }
            if let Some(v) = self.trucks[i].wade {
                m.set_gain(v, wade_gain(s.speed));
                if !player {
                    m.set_position(v, pos);
                }
            }
        } else {
            stop(m, &mut self.trucks[i].wade);
        }

        // Player-local speed noise. No extra persistent voices per opponent.
        if player && evo {
            let speed = s.speed.abs();
            let grounded = !s.in_water && s.tires.iter().any(|t| t.on_ground);
            for (air, name, gain, rate) in [
                (true, "EV2_WIND", ((speed - 32.) / 115.).clamp(0., 1.).powi(2) * 0.21, 0.85 + speed.min(170.) / 440.),
                (false, "EV2_GROUND_LOW", if grounded { ((speed - 5.) / 74.).clamp(0., 1.) * 0.12 } else { 0. }, 0.72 + speed.min(140.) / 160.),
            ] {
                let t = &mut self.trucks[i];
                let voice = if air { &mut t.wind } else { &mut t.rolling };
                if gain <= 0.001 || listener_under {
                    stop(m, voice);
                } else {
                    if !playing(m, *voice) {
                        *voice = m.play(name, &PlayOptions::looped(gain).rate(rate).tag(self.opts.tag));
                    }
                    if let Some(v) = *voice {
                        m.set_gain(v, gain);
                        m.set_rate(v, rate);
                    }
                }
            }
        }

        // Bridges (0x41ec90): BRIDGE1 while a tire on the ground stands on wood (1100) or 1400 and the truck moves.
        for (b, code) in BRIDGE_SURFACES.iter().enumerate() {
            let on = near && s.tires.iter().any(|t| t.on_ground && t.surface.div_euclid(100) * 100 == *code);
            let Some(v) = on.then(|| bridge_voice(s.speed)).flatten() else {
                stop(m, &mut self.trucks[i].bridges[b]);
                continue;
            };
            let gain = v.gain * if player { 1.0 } else { 0.9 };
            if !playing(m, self.trucks[i].bridges[b]) {
                let clip = if evo && m.has_sample("EV2_DRIVE-BRIDGE") { "EV2_DRIVE-BRIDGE" } else { "BRIDGE1" };
                self.trucks[i].bridges[b] = self.loop_voice(m, clip, gain, v.rate, i, pos);
            }
            if let Some(id) = self.trucks[i].bridges[b] {
                m.set_gain(id, gain);
                m.set_rate(id, v.rate);
                if !player {
                    m.set_position(id, pos);
                }
            }
        }

        // Well up in the air with all four wheels off the ground, a computer truck may honk or whoop.
        if !player && near && s.airborne == 4 && !s.heli {
            let switches = self.opts.air_calls;
            match air_call(s.clearance, i, dt, switches, &mut || self.random()) {
                Some(AirCall::Horn) => self.horn(m, i, pos),
                Some(AirCall::YeeHaw) => self.yeehaw(m, i, pos),
                None => {}
            }
        }

        // The helicopter (`huey.wav`, gain 1.4) hums from where it hangs; the pterodactyl has no hum and screeches
        // (`Teradcy1/2.wav`, gain 1.5) at random 1 to 5 second intervals (0x41bbd0).
        let flyer = s.heli_pos.unwrap_or(pos);
        if s.heli && s.heli_teryl && near {
            self.trucks[i].screech -= dt;
            if self.trucks[i].screech <= 0.0 {
                let name = if self.random() < 0.5 { "TERADCY1" } else { "TERADCY2" };
                m.play(name, &PlayOptions::gain(1.5).at(Some(flyer)).tag(self.opts.tag));
                self.trucks[i].screech = 1.0 + self.random() * 4.0;
            }
        } else {
            self.trucks[i].screech = 0.0;
        }
        if s.heli && !s.heli_teryl && self.trucks[i].heli.is_none() && near {
            self.trucks[i].heli = m.play("HUEY", &PlayOptions::looped(1.4).at(Some(flyer)).tag(self.opts.tag));
        }
        if self.trucks[i].heli.is_some() && (!s.heli || s.heli_teryl || !near) {
            stop(m, &mut self.trucks[i].heli);
        }
        if let Some(v) = self.trucks[i].heli {
            m.set_position(v, flyer);
        }

        // Gear changes and hull impacts.
        let mut new_impact = false;
        let mut new_travel = false;
        if near {
            let gear = self.trucks[i].gear.and_then(|from| gear_sound(from, s.gear));
            // One gear sound at a time per truck, and not within a second of the last.
            self.trucks[i].gear_cooldown = (self.trucks[i].gear_cooldown - dt).max(0.0);
            let gear = gear.and_then(|stock| self.engine_sample(i, stock)).map(str::to_string);
            if let Some(name) = gear {
                if self.trucks[i].gear_cooldown == 0.0 {
                    stop(m, &mut self.trucks[i].gear_voice);
                    let o = self.opt(0.8, i, pos).rate(pitch).echo(&self.trucks[i].echo);
                    self.trucks[i].gear_voice = m.play(&name, &o);
                    self.trucks[i].gear_cooldown = 1.0;
                }
            }
            // The object's sound comes from the object, `offset` feet from the truck.
            if let Some(h) = s.hit {
                let at = [pos[0] + h.offset[0], pos[1] + h.offset[1], pos[2] + h.offset[2]];
                events.push(TruckEvent::Hit { sit_index: h.sit_index, force: h.force, pos: at, truck: i });
            }
            // Two trucks met: their crash, from that truck.
            if s.wall_work.is_none() && s.crash > 0.0 {
                events.push(TruckEvent::Crash { pos, own: player, speed: s.crash, evo });
            }
            if let Some(work) = s.wall_work {
                let t = &mut self.trucks[i];
                t.impact_gap = (t.impact_gap - dt).max(0.);
                let strength = wall_level(work).max((s.crash / 28.).clamp(0., 1.));
                let gain = crash_gain(work, s.crash);
                // A later, stronger impulse can raise the same sound during
                // the mixer repeat guard, without layering a second crash.
                if strength > 0.01 && t.impact_gap > 0. && playing(m, t.sim_crash) {
                    if gain > t.impact_ref {
                        let id = t.sim_crash.unwrap();
                        m.set_gain(id, gain);
                        m.set_rate(id, (0.76 + 0.24 * strength) * pitch);
                        new_impact = strength > 0.35 && t.impact_ref < 0.55;
                        t.impact_ref = gain;
                    }
                } else if strength > 0.01 && (t.impact_gap == 0. || gain > t.impact_ref * 1.6) {
                    let clip = if self.random() < 0.5 { "EV2_HIT-METAL1" } else { "EV2_HIT-METAL2" };
                    let name = if evo && m.has_sample(clip) { clip } else { "CRASH1" };
                    let o = self.opt(gain, i, pos).bus(Bus::Crash).rate((0.76 + 0.24 * strength) * pitch).echo(&self.trucks[i].echo);
                    if let Some(id) = m.play(name, &o) {
                        let t = &mut self.trucks[i];
                        t.sim_crash = Some(id);
                        t.impact_gap = 0.18 + strength * 0.16;
                        t.impact_ref = gain;
                        new_impact = strength > 0.35;
                    }
                }
                for a in 0..2 {
                    let t = &mut self.trucks[i];
                    t.suspension_gap[a] = (t.suspension_gap[a] - dt).max(0.);
                    let level = s.suspension_cue[a];
                    let compression = a == 0;
                    // One compression stroke can span many audio frames. A
                    // sustained signal cannot retrigger just because time passed.
                    let mut held = false;
                    if compression {
                        if level < 0.012 {
                            t.compression_quiet = (t.compression_quiet + dt).min(1.);
                        }
                        held = t.compression_quiet < 0.10;
                    }
                    if level < 0.025 {
                        continue;
                    }
                    if compression {
                        t.compression_quiet = 0.;
                    }
                    let mut gain = travel_gain(a, level);
                    if compression {
                        // Avoid amplifying small suspension motions with the
                        // square-root loudness curve. Full gain for landings.
                        let fraction = (level / 0.20).min(1.);
                        gain *= fraction * fraction;
                    }
                    let stronger = compression && level >= 0.20 && gain > t.suspension_peak[a] && !playing(m, t.suspension_voice[a]);
                    if (held || t.suspension_gap[a] > 0.) && !stronger {
                        if gain > t.suspension_peak[a] && playing(m, t.suspension_voice[a]) {
                            m.set_gain(t.suspension_voice[a].unwrap(), gain);
                            new_travel |= gain >= 0.85 && t.suspension_peak[a] < 0.85;
                            t.suspension_peak[a] = gain;
                        }
                        continue;
                    }
                    let clip = ["EV2_SUSPENSION_03", "EV2_SUSPENSION_03_1"][a];
                    let name = if evo && m.has_sample(clip) { clip } else { ["SUSPEN5", "SUSPEN6"][a] };
                    let o = self.opt(gain, i, pos).bus(Bus::Suspension).rate([1., 1.14][a] * pitch).echo(&self.trucks[i].echo);
                    if let Some(id) = m.play(name, &o) {
                        let t = &mut self.trucks[i];
                        t.suspension_gap[a] = 0.28;
                        t.suspension_voice[a] = Some(id);
                        t.suspension_peak[a] = gain;
                        new_travel |= gain >= 0.85;
                    }
                }
            } else {
                // A new knock, not a truck lying on its hull: an impact must stand well above the level the truck has been
                // in contact at lately, and be 1.2 s after the truck's last.
                let t = &mut self.trucks[i];
                t.impact_gap = (t.impact_gap - dt).max(0.0);

                let knock = s.impact >= 900. && s.impact > t.impact_ref * 1.6 + 500.;
                t.impact_ref = s.impact.max(t.impact_ref * (-dt / IMPACT_FADE_S).exp());
                if knock && !playing(m, self.trucks[i].impact_voice) && self.trucks[i].impact_gap == 0.0 {
                    let draw = self.random();
                    let impact = impact_sound(s.impact, f.damaged, &mut |n| 1 + (draw * n as f64).floor() as u32);
                    if let Some(imp) = impact {
                        self.trucks[i].impact_gap = 1.2;
                        let o = self.opt(imp.gain, i, pos).bus(Bus::Suspension);
                        let clip = if draw < 0.5 { "EV2_SUSPENSION_03" } else { "EV2_SUSPENSION_03_1" };
                        let name = if evo && m.has_sample(clip) { clip } else { &imp.name };
                        self.trucks[i].impact_voice = m.play(name, &o);
                        new_impact = self.trucks[i].impact_voice.is_some();
                    }
                }
            }
        }
        // One envelope per event family for every player motor. A new
        // suspension sound cannot release a simultaneous crash early.
        let mut motor_mix = 1.0;
        if player {
            let t = &mut self.trucks[i];
            t.crash_hold = if new_impact { 0.20 } else { (t.crash_hold - dt).max(0.) };
            t.travel_hold = if new_travel { 0.20 } else { (t.travel_hold - dt).max(0.) };
            let crash = 0.44 * (t.crash_hold / 0.14).min(1.);
            let travel = 0.30 * (t.travel_hold / 0.14).min(1.);
            motor_mix = 1. - crash.max(travel);
        }
        if let Some(voices) = self.trucks[i].engine {
            let draw = engine_draw.unwrap();
            let v = engine_voices(&EngineInput {
                rpm: s.rpm,
                throttle: s.throttle,
                airborne: s.airborne as f64,
                race_clock: clock,
                player,
                random: draw,
                ..Default::default()
            });
            let gain = self.engines.get(i).copied().unwrap_or(1.);
            let mut levels = [v.idle, v.mid, v.accel];
            if evo_motor {
                let state = self.trucks[i].motor_state.get_or_insert((s.rpm, s.throttle));
                state.0 += (s.rpm - state.0) * (1. - (-dt / 0.045).exp());
                state.1 += (s.throttle - state.1) * (1. - (-dt / 0.08).exp());
                let state = *state;
                let (rates, gains) = evo_levels(self.engine_sample(i, "M1-2-M2").unwrap_or_default(), state.0, state.1);
                for k in 0..3 {
                    levels[k].rate = rates[k];
                    levels[k].gain = gains[k] * if player { 1.0 } else { 0.85 };
                }
            }
            for (k, lv) in levels.into_iter().enumerate() {
                let Some(id) = voices[k] else { continue };
                // Shape idle, running and acceleration after source calibration.
                let role = if evo_motor { 1. } else { [0.725, 1., 1.075][k] };
                m.set_gain(id, if near { lv.gain * gain * motor_mix * role } else { 0.0 });
                m.set_rate(id, lv.rate * pitch);
                if !player {
                    m.set_position(id, pos);
                }
            }
        }

        self.trucks[i].gear = Some(s.gear);
    }

    /// Every voice stopped.
    pub fn dispose(&mut self, m: &mut dyn Mixer) {
        for t in &mut self.trucks {
            for v in t.engine.take().into_iter().flatten().flatten() {
                m.stop(v);
            }
            for r in &mut t.rear {
                stop(m, &mut r.corner.voice);
                stop(m, &mut r.spin.voice);
            }
            stop(m, &mut t.wind);
            stop(m, &mut t.rolling);
            stop(m, &mut t.wade);
            for b in &mut t.bridges {
                stop(m, b);
            }
            stop(m, &mut t.heli);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::testing::RecordingMixer;
    use omc_rules::sound_model::TireSound;

    fn tire() -> TireSound {
        TireSound { on_ground: true, grip: 1000.0, force: [0.0; 3], spin: 0.0, surface: 200, lateral: 0.0 }
    }
    fn sound() -> TruckSound {
        TruckSound { rpm: 2000.0, gear: 4, forward: 30.0, speed: 30.0, tires: [tire(); 4], ..Default::default() }
    }
    fn frame(s: TruckSound) -> Vec<TruckFrame> {
        vec![TruckFrame { pos: [0.0; 3], sound: Some(s), ..Default::default() }]
    }
    fn trucks() -> TruckAudio {
        TruckAudio::new(1, 0, TruckAudioOptions::default(), 7)
    }
    const DT: f64 = 1.0 / 60.0;

    #[test]
    fn road_compression_is_soft_but_hard_landings_keep_their_peak() {
        for (level, expected) in [(0.08, 0.16), (0.20, 1.), (1., 1.)] {
            let mut t = trucks();
            let mut m = RecordingMixer::new();
            let s = TruckSound { wall_work: Some(0.), suspension_cue: [level, 0.], ..sound() };
            t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
            assert!((t.trucks[0].suspension_peak[0] - travel_gain(0, level) * expected).abs() < 1e-8);
        }
    }
    #[test]
    fn compression_needs_release_before_replay() {
        let mut t = trucks();
        let mut m = RecordingMixer::new();
        for (level, frames, count) in [(0.04, 60, 1), (0., 10, 1), (0.8, 20, 2)] {
            for _ in 0..frames {
                let s = TruckSound { wall_work: Some(0.), suspension_cue: [level, 0.], ..sound() };
                t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
            }
            assert_eq!(m.plays.iter().filter(|p| p.name == "SUSPEN5").count(), count);
            if level == 0.04 {
                assert!(t.trucks[0].suspension_peak[0] < 0.1);
            }
        }
    }
    #[test]
    fn suspension_and_crash_use_different_player_envelopes() {
        let measure = |work: f64, level: f64| {
            let mut t = trucks();
            let mut m = RecordingMixer::new();
            let s = TruckSound { rpm: 4500., throttle: 1., wall_work: Some(work), suspension_cue: [level, 0.], ..sound() };
            t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
            m.gains[&t.trucks[0].engine.unwrap()[1].unwrap()]
        };
        let reference = measure(0., 0.);
        assert!(reference > 0.);
        assert_eq!(measure(0., 0.03), reference);
        assert!((measure(0., 0.8) / reference - 0.70).abs() < 1e-6);
        assert!((measure(150000., 0.8) / reference - 0.56).abs() < 1e-6);
    }
    #[test]
    fn rising_landing_and_wall_raise_live_voices_once() {
        for evo in [false, true] {
            let mut m = RecordingMixer::new();
            let mut t = trucks();
            if evo {
                t = t.with_engine_sounds(vec![Some(EngineSounds {
                    idle: Some("EV2_V6_1000".into()),
                    run: Some("EV2_V6_5000".into()),
                    throttle: Some("EV2_V6_5000".into()),
                    second_gear: None,
                    third_gear: None,
                })]);
            }
            for (work, level) in [(100., 0.03), (150000., 0.75), (50., 0.04)] {
                let s = TruckSound { wall_work: Some(work), suspension_cue: [level, 0.], ..sound() };
                t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
            }
            let tr = &t.trucks[0];
            assert_eq!(m.gains[&tr.suspension_voice[0].unwrap()], travel_gain(0, 0.75));
            assert_eq!(m.gains[&tr.sim_crash.unwrap()], crash_gain(150000., 0.));
            assert!(tr.travel_hold > 0. && tr.crash_hold > 0.);
            for p in &m.plays {
                if p.id == tr.suspension_voice[0].unwrap() {
                    assert_eq!(p.options.bus, Bus::Suspension);
                }
                if p.id == tr.sim_crash.unwrap() {
                    assert_eq!(p.options.bus, Bus::Crash);
                }
                if tr.engine.unwrap().contains(&Some(p.id)) {
                    assert_eq!(p.options.bus, Bus::Motor);
                }
            }
            assert_eq!(m.plays.iter().filter(|p| p.name.contains("SUSPEN")).count(), 1);
        }
    }
    #[test]
    fn simulation_sound_sources_are_independent() {
        for (work, travel, crash, expected) in [
            (0., [0., 0.], 0., None),
            (100., [0., 0.], 0., Some("CRASH1")),
            (0., [0.5, 0.], 0., Some("SUSPEN5")),
            (0., [0., 0.2], 0., Some("SUSPEN6")),
            (0., [0., 0.], 25., Some("CRASH1")),
        ] {
            let mut m = RecordingMixer::new();
            let mut t = trucks();
            let s = TruckSound { wall_work: Some(work), impact: 20000., suspension_cue: travel, crash, ..sound() };
            t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
            let names = m.names();
            let fx: Vec<_> = names.iter().map(String::as_str).filter(|n| n.starts_with("SUSPEN") || *n == "CRASH1").collect();
            assert_eq!(fx, expected.into_iter().collect::<Vec<_>>());
        }
    }
    #[test]
    fn going_into_water_splashes_with_splash1() {
        let mut m = RecordingMixer::new();
        let mut t = trucks();
        t.update(&mut m, DT, &frame(sound()), [0.0; 3], Some(10.0), false);
        t.update(&mut m, DT, &frame(TruckSound { in_water: true, vy: -20.0, ..sound() }), [0.0; 3], Some(10.0), false);
        let names = m.names();
        assert!(names.contains(&"SPLASH1".to_string()));
        assert!(names.contains(&"WTR-ABV1".to_string()));
        assert!(!names.contains(&"SPLASH".to_string()));
    }

    #[test]
    fn no_wading_loop_heard_from_under_water() {
        let mut m = RecordingMixer::new();
        let mut t = trucks();
        t.update(&mut m, DT, &frame(sound()), [0.0; 3], Some(10.0), true);
        t.update(&mut m, DT, &frame(TruckSound { in_water: true, vy: -20.0, ..sound() }), [0.0; 3], Some(10.0), true);
        t.update(&mut m, DT, &frame(TruckSound { in_water: true, ..sound() }), [0.0; 3], Some(10.0), true);
        assert!(!m.names().contains(&"WTR-ABV1".to_string()));
        t.update(&mut m, DT, &frame(TruckSound { in_water: true, ..sound() }), [0.0; 3], Some(10.0), false);
        assert!(m.names().contains(&"WTR-ABV1".to_string()));
    }

    #[test]
    fn braking_makes_no_skid_a_sliding_tire_starts_the_rear_corner_loops() {
        let mut m = RecordingMixer::new();
        let mut t = trucks();
        let mut braking = TruckSound { brake: 1.0, speed: 40.0, forward: 40.0, ..sound() };
        braking.tires[0].force = [0.0, 0.0, -2000.0];
        for _ in 0..10 {
            t.update(&mut m, DT, &frame(braking), [0.0; 3], Some(10.0), false);
        }
        let skids = |m: &RecordingMixer| m.plays.iter().filter(|p| p.options.looped && (p.name.contains("SKID") || p.name.contains("SPIN"))).count();
        assert_eq!(skids(&m), 0);
        let mut slide = TruckSound { speed: 40.0, forward: 40.0, ..sound() };
        slide.tires[0].lateral = 0.99;
        t.update(&mut m, DT, &frame(slide), [0.0; 3], Some(10.0), false);
        assert_eq!(m.plays.iter().filter(|p| p.options.looped && p.name.starts_with("SKID-D")).count(), 2);
    }

    #[test]
    fn mtm1_sounds_brake_skid_once_a_tire_and_corner_from_rl() {
        let mut m = RecordingMixer::new();
        let mut t = TruckAudio::new(1, 0, TruckAudioOptions { mtm1_sounds: true, ..Default::default() }, 7);
        let fast = TruckSound { speed: 40.0, forward: 40.0, ..sound() };
        t.update(&mut m, DT, &frame(fast), [0.0; 3], Some(10.0), false);
        t.update(&mut m, DT, &frame(TruckSound { brake: 1.0, ..fast }), [0.0; 3], Some(10.0), false);
        t.update(&mut m, DT, &frame(TruckSound { brake: 1.0, ..fast }), [0.0; 3], Some(10.0), false);
        assert_eq!(m.plays.iter().filter(|p| p.name.starts_with("SKIDDIR")).count(), 2);
        let mut slide = fast;
        slide.tires[0].lateral = 0.99;
        t.update(&mut m, DT, &frame(slide), [0.0; 3], Some(10.0), false);
        let corners: Vec<String> = m.plays.iter().filter(|p| p.options.looped && p.name.starts_with("CORN")).map(|p| p.name.clone()).collect();
        assert_eq!(corners, ["CORNDIR1"]);
    }

    #[test]
    fn a_crash_is_passed_on_from_its_truck() {
        let mut m = RecordingMixer::new();
        let mut t = TruckAudio::new(2, 0, TruckAudioOptions::default(), 7);
        let s = TruckSound { forward: 0.0, speed: 0.0, ..sound() };
        let frames = vec![
            TruckFrame { pos: [0.0; 3], sound: Some(TruckSound { crash: 25.0, ..s }), ..Default::default() },
            TruckFrame { pos: [5.0, 0.0, 0.0], sound: Some(s), ..Default::default() },
        ];
        let events = t.update(&mut m, DT, &frames, [0.0; 3], Some(10.0), false);
        assert_eq!(events, vec![TruckEvent::Crash { pos: [0.0; 3], own: true, speed: 25.0, evo: false }]);
    }

    #[test]
    fn lift_preserves_corner_squeal_and_impact_envelope_recovers() {
        let mut m = RecordingMixer::new();
        let mut t = trucks();
        let mut s = TruckSound { throttle: 1., speed: 40., forward: 40., ..sound() };
        s.tires[0].lateral = 0.99;
        t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
        let corner = t.trucks[0].rear[0].corner.voice.unwrap();
        s.throttle = 0.;
        t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
        assert!(m.playing(corner));
        assert_eq!(t.trucks[0].crash_hold, 0.);
        s.tires[0].lateral = 0.;
        s.impact = 5000.;
        t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
        assert!(!m.playing(corner));
        assert!(playing(&m, t.trucks[0].impact_voice));
        assert!(t.trucks[0].crash_hold > 0.);
        s.impact = 0.;
        for _ in 0..90 {
            t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
        }
        assert_eq!(t.trucks[0].crash_hold, 0.);
    }

    #[test]
    fn engine_loops_and_one_knock_for_a_resting_hull() {
        let mut m = RecordingMixer::new();
        let mut t = trucks();
        let names: Vec<String> = {
            t.update(&mut m, DT, &frame(sound()), [0.0; 3], Some(10.0), false);
            m.names()
        };
        for n in ENGINE_LOOPS {
            assert!(names.contains(&n.to_string()));
        }
        // A rolled truck resting on its roof: one knock, not one each time the last ends.
        for _ in 0..300 {
            t.update(&mut m, DT, &frame(TruckSound { impact: 5000.0, ..sound() }), [0.0; 3], Some(10.0), false);
            for p in m.plays.clone() {
                if p.name.starts_with("SUSPEN") {
                    m.end(p.id);
                }
            }
        }
        assert_eq!(m.plays.iter().filter(|p| p.name.starts_with("SUSPEN")).count(), 1);
    }

    #[test]
    fn a_trucks_own_engine_sounds_take_the_games_place_and_the_switch_gives_them_back() {
        let mut m = RecordingMixer::new();
        m.missing.insert("LOST".into());
        let name = |s: &str| Some(s.to_string());
        let own = EngineSounds { idle: name("TDIDLE"), run: name("LOST"), throttle: None, second_gear: name("TDSHIFT"), third_gear: name(NO_SOUND) };
        let mut t = TruckAudio::new(2, 0, TruckAudioOptions::default(), 7).with_engine_sounds(vec![Some(own), None]);
        let both = |gear| vec![frame(TruckSound { gear, ..sound() })[0].clone(), frame(TruckSound { gear, ..sound() })[0].clone()];
        t.update(&mut m, DT, &both(4), [0.0; 3], Some(10.0), false);
        assert_eq!(m.names(), ["TDIDLE", "M1-2-M2", "ACCEL3B", "STARTIDL", "M1-2-M2", "ACCEL3B"]);
        // Into second and, over a second later, third: its own, then nothing; the other truck has the game's.
        t.update(&mut m, DT, &both(5), [0.0; 3], Some(10.0), false);
        t.update(&mut m, 2.0, &both(6), [0.0; 3], Some(10.0), false);
        assert_eq!(m.names()[6..], ["TDSHIFT", "2NDGEAR", "3RDGEAR"]);
        // Switched off: its engine starts afresh with the game's, the other's runs on.
        let (idle, others) = (m.plays[0].id, m.plays[3].id);
        t.set_own_sounds(&mut m, false);
        assert!(!m.playing(idle) && m.playing(others));
        t.update(&mut m, DT, &both(6), [0.0; 3], Some(10.0), false);
        assert_eq!(m.names()[9..], ENGINE_LOOPS);
    }

    #[test]
    fn missing_evo_engine_slots_do_not_disable_the_other_slots_or_effects() {
        let mut m = RecordingMixer::new();
        m.missing.insert("EV2_1000RPM".into());
        m.missing.insert("EV2_4000RPM".into());
        let own = EngineSounds {
            idle: Some("EV2_1000RPM".into()), run: Some("EV2_2000RPM".into()),
            throttle: Some("EV2_4000RPM".into()), second_gear: Some("EV2_2NDGEAR".into()), third_gear: None,
        };
        let mut t = trucks().with_engine_sounds(vec![Some(own)]);
        t.update(&mut m, DT, &frame(TruckSound { rpm: 2100., speed: 70., ..sound() }), [0.; 3], Some(10.), false);
        assert!(t.evo(0));
        assert!(m.names().iter().any(|n| n == "EV2_2000RPM"));
        assert!(!m.names().iter().any(|n| n == "STARTIDL"));
        assert!(m.names().iter().any(|n| n == "EV2_WIND"));
    }

    #[test]
    fn muted_stops_the_loops() {
        let mut m = RecordingMixer::new();
        let mut t = trucks();
        t.update(&mut m, DT, &frame(TruckSound { in_water: true, ..sound() }), [0.0; 3], Some(10.0), false);
        let wade = m.plays.iter().find(|p| p.name == "WTR-ABV1").unwrap().id;
        t.set_muted(&mut m, true);
        assert!(!m.playing(wade));
        let before = m.plays.len();
        t.update(&mut m, DT, &frame(sound()), [0.0; 3], Some(10.0), false);
        assert_eq!(m.plays.len(), before);
    }

    #[test]
    fn extension_can_mute_engine_without_muting_impacts() {
        let mut m = RecordingMixer::new();
        let mut t = trucks();
        t.engines = vec![0.];
        let s = TruckSound { wall_work: Some(150000.), ..sound() };
        t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
        for id in t.trucks[0].engine.unwrap().into_iter().flatten() {
            assert_eq!(m.gains[&id], 0.);
        }
        assert!(t.trucks[0].sim_crash.is_some());
    }

    #[test]
    fn mixed_vehicles_keep_separate_banks() {
        let mut m = RecordingMixer::new();
        let own = EngineSounds {
            idle: Some("EV2_V6_1000".into()),
            run: Some("EV2_V6_5000".into()),
            throttle: Some("EV2_V6_5000".into()),
            second_gear: Some("EV2_2NDGEAR".into()),
            third_gear: Some("EV2_3RDGEAR".into()),
        };
        let mut t = TruckAudio::new(2, 0, TruckAudioOptions::default(), 7).with_engine_sounds(vec![Some(own), None]);
        let mut s = TruckSound { speed: 88., forward: 88., ..sound() };
        s.tires[0].lateral = 0.99;
        let pair = |s| vec![frame(s)[0].clone(), frame(s)[0].clone()];
        t.update(&mut m, DT, &pair(s), [0.; 3], Some(10.), false);
        s.gear = 5;
        s.crash = 20.;
        let events = t.update(&mut m, DT, &pair(s), [0.; 3], Some(10.), false);
        assert!(matches!(events[0], TruckEvent::Crash { evo: true, .. }));
        assert!(matches!(events[1], TruckEvent::Crash { evo: false, .. }));
        let names = m.names();
        for key in ["EV2_V6_1000", "EV2_V6_5000", "STARTIDL", "EV2_SPINDIR2", "EV2_2NDGEAR", "2NDGEAR", "EV2_WIND", "EV2_GROUND_LOW"] {
            assert!(names.iter().any(|n| n == key), "{key}: {names:?}");
        }
        assert_eq!(names.iter().filter(|n| n.as_str() == "EV2_V6_5000").count(), 1);
        assert!(names.iter().any(|n| n.starts_with("SKID-D")));
        t.set_muted(&mut m, true);
        for v in m.plays.iter().filter(|p| p.name == "EV2_WIND" || p.name == "EV2_GROUND_LOW") {
            assert!(!m.playing(v.id));
        }
    }
}
