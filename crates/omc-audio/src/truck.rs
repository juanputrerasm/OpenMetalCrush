//! The trucks' sound in a race, ported from OpenMTM2 `src/audio/truck-audio.js`: per truck the engine's three loops, a
//! corner and a wheelspin loop on each rear tire that follow its surface, the water and bridge loops, and one-shots for
//! gear changes, hull impacts and splashes. The sim sends each truck's sound state with its pose; the rules are in
//! `omc_rules::sound_model`. The player's truck is heard unpositioned, the others where they are.
//!
//! The JavaScript's voice promises are voice ids here (the mixer answers at once); "still playing" is asked of the
//! mixer each frame.

use crate::mixer::{Mixer, PlayOptions, Tag, VoiceId};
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
const AUDIBLE_FT: f64 = 900.0;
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
    Crash { pos: [f64; 3], own: bool, speed: f64 },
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

// Map truck revs onto the sampled engine range without changing drivetrain RPM.
// Adjacent recordings play at the same firing frequency throughout each fade.
fn anchored_mix(anchors: [u32; 3], rpm: f64, throttle: f64) -> ([f64; 3], [f64; 3]) {
    let a = anchors.map(f64::from);
    let rev = ((rpm - 850.) / (8500. - 850.)).clamp(0., 1.);
    let target = a[0] + rev * (a[2] - a[0]);
    let i = usize::from(target > a[1]);
    let t = (target - a[i]) / (a[i+1] - a[i]);
    let load = throttle.clamp(0., 1.);
    let level = 0.88 + (0.42 * load - 0.22) * (rev * 6.).min(1.);
    let angle = t * std::f64::consts::FRAC_PI_2;
    let mut gains = [0.; 3];
    gains[i] = angle.cos() * level;
    gains[i+1] = angle.sin() * level;
    (a.map(|base| target / base), gains)
}

#[test]
fn calibrated_motor_tracks_revs() {
    let anchors = [750, 1500, 2550];
    for rpm in (850..=8500).step_by(15) {
        let (rates, gains) = anchored_mix(anchors, rpm as f64, 1.);
        let target = 750. + (rpm - 850) as f64 / 4.25;
        for i in 0..3 {
            assert!((rates[i] * anchors[i] as f64 - target).abs() < 1e-8);
        }
        assert!(gains.iter().filter(|g| **g > 1e-8).count() <= 2);
    }
    assert!(anchored_mix(anchors, 8500., 1.).1[2] > anchored_mix(anchors, 8500., 0.).1[2]);
}

#[derive(Debug, Clone)]
struct Truck {
    impact_hold: f64,
    motor_mix: f64,
    motor_state: Option<(f64, f64)>,
    engine: Option<[Option<VoiceId>; 3]>,
    heli: Option<VoiceId>,
    gear: Option<i32>,
    gear_voice: Option<VoiceId>,
    gear_cooldown: f64,
    impact_voice: Option<VoiceId>,
    impact_gap: f64,
    impact_ref: f64,
    rear: [Rear; 2],
    sliding: [bool; 4],
    throttle: f64,
    brake: f64,
    in_water: bool,
    dry_for: f64,
    wade: Option<VoiceId>,
    bridges: [Option<VoiceId>; 2],
    pitch: f64,
    echo: Vec<EchoTap>,
    screech: f64,
}

impl Truck {
    fn new() -> Truck {
        Truck {
            impact_hold: 0.,
            motor_mix: 1.,
            motor_state: None,
            engine: None,
            heli: None,
            gear: None,
            gear_voice: None,
            gear_cooldown: 0.0,
            impact_voice: None,
            impact_gap: 0.0,
            impact_ref: 0.0,
            rear: REAR.map(|tire| Rear { tire, code: -1, corner: Skid::default(), spin: Skid::default() }),
            sliding: [false; 4],
            throttle: 0.0,
            brake: 0.0,
            in_water: false,
            dry_for: f64::INFINITY,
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
    rpm_anchors: Option<[u32; 3]>,
    player_motor_gain: f64,
    motor: Option<[(std::sync::Arc<crate::mixer::Pcm>, f64); 3]>,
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
            trucks: (0..count).map(|_| Truck::new()).collect(),
            player,
            opts,
            corner_pick: VariantPicker::new(),
            spin_pick: VariantPicker::new(),
            last_horn: -1,
            own: Vec::new(),
            own_on: true,
            rpm_anchors: None,
            player_motor_gain: 1.,
            motor: None,
            muted: false,
            preloaded: false,
            rng: Xorshift(seed | 1),
        }
    }

    /// Install the optional idle, running and acceleration replacements before the first frame.
    pub fn set_motor_loops(&mut self, loops: [(std::sync::Arc<crate::mixer::Pcm>, f64); 3]) {
        self.motor = Some(loops);
    }

    pub fn set_rpm_anchors(&mut self, anchors: Option<[u32; 3]>) {
        self.rpm_anchors = anchors.filter(|a| a[0] > 0 && a[0] < a[1] && a[1] < a[2]);
    }

    pub fn set_player_motor_volume(&mut self, percent: f64) {
        self.player_motor_gain = if percent.is_finite() { percent.clamp(50., 300.) / 100. } else { 1. };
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
        m.play(h.name, &o);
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
        if self.opts.mtm1_sounds && r.tire != 3 {
            return;
        }
        let code = r.code;
        let sample = if self.opts.mtm1_sounds {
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
            let o = PlayOptions::looped(gain).rate(rate * pitch).at(self.at(i, pos)).echo(&self.trucks[i].echo).tag(self.opts.tag);
            m.play(&s.name, &o)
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
            // One the install cannot play leaves the game's.
            for (_, name) in self.own.iter_mut().flatten().flat_map(|o| o.all()) {
                if name.as_deref().is_some_and(|n| n != NO_SOUND && !m.has_sample(n)) {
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
                let o = PlayOptions { random_start: !player || self.rpm_anchors.is_none(), ..PlayOptions::looped(0.0) }.at(self.at(i, pos)).echo(&self.trucks[i].echo).tag(self.opts.tag);
                voices[k] = if let Some(bank) = self.motor.as_ref().filter(|_| player) {
                    m.play_pcm(bank[k].0.clone(), &o)
                } else {
                    self.engine_sample(i, stock).and_then(|name| m.play(name, &o))
                };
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
        if self.opts.mtm1_sounds && near && s.brake > 0.0 && self.trucks[i].brake <= 0.0 && s.speed > MTM1_SKID_SPEED {
            for j in 0..2 {
                let code = self.trucks[i].rear[j].code;
                let v = mtm1_variant(&mut || self.random());
                if let Some(sample) = mtm1_skid_sample(code, v) {
                    let o = self.opt(sample.gain * if player { 1.0 } else { 0.9 }, i, pos).echo(&self.trucks[i].echo);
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
                m.play("SPLASH1", &o);
            }
        }
        self.trucks[i].dry_for = if s.in_water { 0.0 } else { self.trucks[i].dry_for + dt };
        self.trucks[i].in_water = s.in_water;
        if near && s.in_water {
            // Heard from under water the wading loop is not started (0x41bbd0).
            if !playing(m, self.trucks[i].wade) && !listener_under {
                self.trucks[i].wade = self.loop_voice(m, "WTR-ABV1", wade_gain(s.speed), 1.0, i, pos);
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

        // Bridges (0x41ec90): BRIDGE1 while a tire on the ground stands on wood (1100) or 1400 and the truck moves.
        for (b, code) in BRIDGE_SURFACES.iter().enumerate() {
            let on = near && s.tires.iter().any(|t| t.on_ground && t.surface.div_euclid(100) * 100 == *code);
            let Some(v) = on.then(|| bridge_voice(s.speed)).flatten() else {
                stop(m, &mut self.trucks[i].bridges[b]);
                continue;
            };
            let gain = v.gain * if player { 1.0 } else { 0.9 };
            if !playing(m, self.trucks[i].bridges[b]) {
                self.trucks[i].bridges[b] = self.loop_voice(m, "BRIDGE1", gain, v.rate, i, pos);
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
            if s.crash > 0.0 {
                events.push(TruckEvent::Crash { pos, own: player, speed: s.crash });
            }
            // A new knock, not a truck lying on its hull: an impact must stand well above the level the truck has been
            // in contact at lately, and be 1.2 s after the truck's last.
            let t = &mut self.trucks[i];
            t.impact_gap = (t.impact_gap - dt).max(0.0);
            let knock = s.impact >= 900.0 && s.impact > t.impact_ref * 1.6 + 500.0;
            t.impact_ref = s.impact.max(t.impact_ref * (-dt / IMPACT_FADE_S).exp());
            if knock && !playing(m, self.trucks[i].impact_voice) && self.trucks[i].impact_gap == 0.0 {
                let draw = self.random();
                let impact = impact_sound(s.impact, f.damaged, &mut |n| 1 + (draw * n as f64).floor() as u32);
                if let Some(imp) = impact {
                    self.trucks[i].impact_gap = 1.2;
                    let o = self.opt(imp.gain, i, pos);
                    self.trucks[i].impact_voice = m.play(&imp.name, &o);
                    new_impact = self.trucks[i].impact_voice.is_some();
                }
            }
        }
        // Give short impacts and sustained tire cues room on the shared effects bus.
        // Apply this only to replacement motors, leaving stock audio and the blower alone.
        let mut motor_mix = 1.0;
        if player && self.motor.is_some() {
            let t = &mut self.trucks[i];
            let skid = t.rear.iter().any(|r| playing(m, r.corner.voice) || playing(m, r.spin.voice));
            t.impact_hold = (t.impact_hold - dt).max(0.);
            if s.crash > 0. || s.hit.is_some_and(|h| h.force > 0.) || new_impact {
                t.impact_hold = 0.30;
            }
            let target = if t.impact_hold > 0. { 0.28 } else if skid { 0.48 } else { 1.0 };
            let tau = if target < t.motor_mix { 0.008 } else { 0.20 };
            t.motor_mix += (target - t.motor_mix) * (1. - (-dt / tau).exp());
            motor_mix = t.motor_mix;
        }
        if let Some(voices) = self.trucks[i].engine {
            let draw = engine_draw.unwrap();
            let v = engine_voices(&EngineInput { rpm: s.rpm, throttle: s.throttle, airborne: s.airborne as f64, race_clock: clock, player, random: draw, ..Default::default() });
            let gain = if player && self.motor.is_some() { self.player_motor_gain } else { 1. };
            let mut levels = [v.idle, v.mid, v.accel];
            if let Some(anchors) = self.rpm_anchors.filter(|_| player) {
                let state = self.trucks[i].motor_state.get_or_insert((s.rpm, s.throttle));
                state.0 += (s.rpm - state.0) * (1. - (-dt / 0.038).exp());
                state.1 += (s.throttle - state.1) * (1. - (-dt / 0.065).exp());
                let (rates, gains) = anchored_mix(anchors, state.0, state.1);
                for k in 0..3 {
                    levels[k].rate = rates[k];
                    levels[k].gain = gains[k] * if player { 0.97 } else { 0.85 };
                }
            }
            for (k, lv) in levels.into_iter().enumerate() {
                let Some(id) = voices[k] else { continue };
                m.set_gain(id, if near { lv.gain * gain * motor_mix } else { 0.0 });
                m.set_rate(id, lv.rate * pitch * self.motor.as_ref().filter(|_| player).map_or(1., |bank| bank[k].1));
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
        assert_eq!(events, vec![TruckEvent::Crash { pos: [0.0; 3], own: true, speed: 25.0 }]);
    }

    #[test]
    fn lift_preserves_corner_squeal_and_impacts_lower_only_the_motor() {
        let mut m = RecordingMixer::new();
        let mut t = trucks();
        t.set_motor_loops(std::array::from_fn(|_| (std::sync::Arc::new(crate::mixer::Pcm {
            rate: 24000, channels: 1, loop_from_frame: Some(0), samples: vec![0.; 4096]
        }), 1.)));
        t.set_rpm_anchors(Some([750,1500,2550]));
        let mut s = TruckSound { throttle: 1., speed: 40., forward: 40., ..sound() };
        s.tires[0].lateral = 0.99;
        t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
        let corner = t.trucks[0].rear[0].corner.voice.unwrap();
        s.throttle = 0.;
        t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
        assert!(m.playing(corner));
        assert!(t.trucks[0].motor_mix < 0.51);
        s.tires[0].lateral = 0.;
        s.impact = 5000.;
        t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false);
        assert!(!m.playing(corner));
        assert!(playing(&m, t.trucks[0].impact_voice));
        assert!(t.trucks[0].motor_mix < 0.32);
        s.impact = 0.;
        for _ in 0..90 { t.update(&mut m, DT, &frame(s), [0.; 3], Some(10.), false); }
        assert!(t.trucks[0].motor_mix > 0.99);
    }

    #[test]
    fn volume_scales_only_the_players_replacement_motor() {
        fn gains(volume: f64, custom: bool, rpm: f64) -> Vec<f64> {
            let mut m = RecordingMixer::new();
            let mut t = TruckAudio::new(2, 0, TruckAudioOptions::default(), 7);
            if custom {
                t.set_motor_loops(std::array::from_fn(|_| (std::sync::Arc::new(crate::mixer::Pcm {
                    rate: 24000, channels: 1, loop_from_frame: Some(0), samples: vec![0.; 4096]
                }), 1.)));
            }
            t.set_player_motor_volume(volume);
            // Cruise above the wheelspin trigger so this isolates the volume slider.
            let mut frames = frame(TruckSound { rpm, throttle: 1., forward: 80., speed: 80., ..sound() });
            frames.extend(frame(TruckSound { rpm, throttle: 1., forward: 80., speed: 80., ..sound() }));
            t.update(&mut m, DT, &frames, [0.0; 3], Some(10.0), false);
            t.trucks.iter().flat_map(|t| t.engine.unwrap()).map(|id| m.gains[&id.unwrap()]).collect()
        }
        for rpm in [850., 2200., 6500.] {
            let gas = gains(100., false, rpm);
            assert_eq!(gas, gains(175., false, rpm));
            assert_eq!(gas, gains(100., true, rpm));
            let boosted = gains(175., true, rpm);
            assert_eq!(&boosted[3..], &gas[3..]);
            for i in 0..3 { assert_eq!(boosted[i], gas[i] * 1.75); }
        }
    }

    #[test]
    fn motor_bank_replaces_all_three_engine_voices() {
        let mut m = RecordingMixer::new();
        let mut t = trucks();
        t.set_motor_loops(std::array::from_fn(|_| (std::sync::Arc::new(crate::mixer::Pcm {
            rate: 24000, channels: 1, loop_from_frame: Some(0), samples: vec![0.; 4096]
        }), 1.)));
        t.update(&mut m, DT, &frame(sound()), [0.0; 3], Some(10.0), false);
        assert_eq!(m.plays.iter().filter(|p| p.name == "<pcm>" && p.options.looped).count(), 3);
        assert!(!m.plays.iter().any(|p| ENGINE_LOOPS.contains(&p.name.as_str())));
        let rates = m.rates.clone();
        t.update(&mut m, DT, &frame(TruckSound { rpm: 6300., throttle: 1., ..sound() }), [0.0; 3], Some(10.1), false);
        assert!(m.plays.iter().filter(|p| p.name == "<pcm>").any(|p| rates[&p.id] != m.rates[&p.id]));
        assert_eq!(m.plays.iter().filter(|p| p.name == "<pcm>").count(), 3);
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
}
