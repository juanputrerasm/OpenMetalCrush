//! A gamepad's rumble from the game's force feedback, ported from OpenMTM2 `src/game/input/rumble.js`
//! (MONSTER_EXE_ANALYSIS.md section 7, "Force feedback").
//!
//! A pad has two motors, the strong (low, heavy) and the weak (high, light). Hits (the game's jolt, plus a wheel's load
//! jumping and an object's hit) run the strong motor and die away over 0.5 s; the ground's shake (the game's surface
//! table, a fresh size every 0.2 s) runs both, at the square root of the game's size; the engine (the port's own) is a
//! soft steady rumble on the strong motor. The Rumble effects setting: 1 hits only, 2 hits and ground, 3 all three.

const HIT_FADE_S: f64 = 0.5;
const SHAKE_EVERY_S: f64 = 0.2;
const GAME_FRAME_S: f64 = 1.0 / 30.0;
/// Smaller hits are not felt and only cost battery.
const HIT_FLOOR: f64 = 0.02;
const IDLE_RPM: f64 = 800.0;
const MAX_RPM: f64 = 8500.0;

/// The Rumble effects levels.
pub const LEVEL_HITS: u8 = 1;
pub const LEVEL_GROUND: u8 = 2;
pub const LEVEL_ENGINE: u8 = 3;

/// A tire's surface code, `type * 100`.
pub fn surface_code(value: f64) -> i32 {
    ((value / 100.0).floor() * 100.0) as i32
}

/// A tire as the rumble reads it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RumbleTire {
    pub on_ground: bool,
    pub surface: f64,
    /// Body force, lbf (the load is its y).
    pub force: [f64; 3],
}

/// The surface that sets the shake: the most weighted among the tires, 30 for 1100 and 40 for 1400, a tire in the
/// air 1300 (`shakeSurface`).
pub fn shake_surface(tires: &[RumbleTire]) -> Option<i32> {
    let mut weights: Vec<(i32, i32)> = Vec::new();
    for t in tires {
        let code = if t.on_ground { surface_code(t.surface) } else { 1300 };
        let w = match code {
            1100 => 30,
            1400 => 40,
            _ => 1,
        };
        match weights.iter_mut().find(|(c, _)| *c == code) {
            Some(e) => e.1 += w,
            None => weights.push((code, w)),
        }
    }
    let (mut best, mut most) = (None, 0);
    for (code, w) in weights {
        if w > most {
            best = Some(code);
            most = w;
        }
    }
    best
}

/// A shake: its size (both axes) and frequency, Hz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shake {
    pub size: f64,
    pub hz: f64,
}

/// The game's shake on a surface at a speed (ft/s), times the strength (0..1), or None (`shakeOn`).
pub fn shake_on(code: i32, speed: f64, strength: f64, rand: &mut dyn FnMut() -> f64) -> Option<Shake> {
    // Water, sand, ice and deep water do not shake.
    if matches!(code, 300 | 500 | 800 | 1300) {
        return None;
    }
    // (amplitude for a fresh r, fixed size, base Hz, cap Hz); any other code shakes as 100 does.
    let amp = |r: f64| -> f64 {
        match code {
            0 => 0.405 * r + 0.135,
            200 => r * r + 0.15,
            400 => 0.36 * r + 0.12,
            600 => 0.315 * r + 0.105,
            700 => 1.2 * r * r + 0.15,
            900 => 0.27 * r + 0.09,
            1200 => 18.0 * r * r,
            _ => 0.09 * r + 0.03,
        }
    };
    let (fixed, base, cap): (Option<f64>, f64, f64) = match code {
        0 | 400 | 600 | 900 => (None, 0.85, 9.0),
        200 => (None, 0.6, 7.0),
        700 => (None, 1.1, 12.0),
        1100 => (Some(0.3), 1.6, 15.0),
        1200 => (None, 0.9, 10.0),
        1400 => (Some(0.7), 1.0, 20.0),
        _ => (None, 0.85, 9.0),
    };
    let x = if fixed.is_some() { 0.0 } else { amp(rand()) };
    let y = match fixed {
        Some(f) => f,
        None => amp(rand()),
    };
    let scale = strength * if speed < 4.0 { speed / 4.0 } else { 1.0 };
    Some(Shake { size: x.hypot(y) * scale, hz: cap.min(base * speed / 8.0) })
}

/// The game's jolt size from contact and collision forces (lbf) and the bottoming (ft/s), at 30 frames a second.
pub fn jolt_size(force: f64, bottoming: f64) -> f64 {
    force * 6.25e-5 + (bottoming / GAME_FRAME_S) * 0.02
}

/// The tires' load rising less than this (lbf) in a frame is the suspension at work, not a knock.
const WHEEL_DEADBAND: f64 = 2000.0;
/// A wheel's knock: the rise in the tires' load (lbf) past the dead band, at the jolt's scale.
pub fn wheel_knock(rise: f64) -> f64 {
    (rise - WHEEL_DEADBAND).max(0.0) * 6.25e-5
}

/// An object's hit (a SIT box met at a speed, ft/s).
pub fn object_knock(speed: f64) -> f64 {
    speed.max(0.0) * 0.03
}

/// The engine's rumble on the strong motor, at full strength, for an engine speed.
pub fn engine_rumble(rpm: f64) -> f64 {
    0.09 + 0.2 * ((rpm - IDLE_RPM) / (MAX_RPM - IDLE_RPM)).clamp(0.0, 1.0)
}

/// What the player's truck did since the last frame, as the simulation saw it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RumbleSample {
    pub impact: f64,
    pub collide: f64,
    pub bottoming: f64,
    pub hit_speed: f64,
    pub tires: Vec<RumbleTire>,
    pub vx: f64,
    pub vz: f64,
    pub rpm: f64,
}

/// The hit's sources, for the readout.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HitSources {
    pub size: f64,
    pub impact: f64,
    pub collide: f64,
    pub bottoming: f64,
    pub wheels: f64,
    pub object: f64,
}

/// The motors, 0..1, with what made them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Motors {
    pub strong: f64,
    pub weak: f64,
    pub hit: f64,
    pub hit_left: f64,
    pub last_hit: Option<HitSources>,
    pub engine: f64,
    pub surface: Option<i32>,
    pub hz: f64,
    pub size: f64,
    pub speed: f64,
}

/// `createRumble`.
pub struct Rumble {
    rand: Box<dyn FnMut() -> f64 + Send>,
    hit: f64,
    left: f64,
    shake: Option<Shake>,
    shake_in: f64,
    surface: Option<i32>,
    last: Option<HitSources>,
    loads: Option<Vec<f64>>,
}

impl Rumble {
    pub fn new(rand: Box<dyn FnMut() -> f64 + Send>) -> Rumble {
        Rumble { rand, hit: 0.0, left: 0.0, shake: None, shake_in: 0.0, surface: None, last: None, loads: None }
    }

    /// One frame: `dt` the seconds since the last, `strength` 0..1, `level` the Rumble effects.
    pub fn update(&mut self, sample: &RumbleSample, dt: f64, strength: f64, level: u8) -> Motors {
        let now: Vec<f64> = sample.tires.iter().map(|t| if t.on_ground { t.force[1].abs() } else { 0.0 }).collect();
        let rise = match &self.loads {
            Some(loads) => now.iter().enumerate().map(|(i, l)| (l - loads.get(i).copied().unwrap_or(0.0)).max(0.0)).sum(),
            None => 0.0,
        };
        self.loads = Some(now);
        let mut sources = HitSources {
            size: 0.0,
            impact: sample.impact,
            collide: sample.collide,
            bottoming: sample.bottoming,
            wheels: rise,
            object: sample.hit_speed,
        };
        let size = jolt_size(sources.impact + sources.collide, sources.bottoming) + wheel_knock(rise) + object_knock(sources.object);
        // A hit replaces the one dying away only when it is larger than what is left of it.
        let fading = if self.left > 0.0 { self.hit * (self.left / HIT_FADE_S) } else { 0.0 };
        if size >= HIT_FLOOR && size > fading {
            self.hit = size;
            self.left = HIT_FADE_S;
            sources.size = size;
            self.last = Some(sources);
        }
        self.left = (self.left - dt).max(0.0);
        let hit_now = if self.left > 0.0 { (self.hit * strength * (self.left / HIT_FADE_S)).min(1.0) } else { 0.0 };

        let speed = (5.0 * sample.vx * sample.vx + sample.vz * sample.vz).sqrt();
        let touching = sample.tires.iter().any(|t| t.on_ground);
        let (mut ground_strong, mut ground_weak) = (0.0, 0.0);
        if level >= LEVEL_GROUND && touching && speed > 0.1 {
            self.shake_in -= dt;
            if self.shake.is_none() || self.shake_in <= 0.0 {
                self.surface = shake_surface(&sample.tires);
                self.shake = self.surface.and_then(|s| shake_on(s, speed, strength, &mut *self.rand));
                self.shake_in = SHAKE_EVERY_S;
            }
            if let Some(s) = self.shake {
                ground_weak = s.size.sqrt().min(1.0);
                ground_strong = ground_weak * 0.5;
            }
        } else {
            self.shake = None;
            self.shake_in = 0.0;
            self.surface = None;
        }
        let engine = if level >= LEVEL_ENGINE { engine_rumble(sample.rpm) * strength } else { 0.0 };
        Motors {
            strong: hit_now.max(ground_strong).max(engine),
            weak: ground_weak,
            hit: hit_now,
            hit_left: self.left,
            last_hit: self.last,
            engine,
            surface: if self.shake.is_some() { self.surface } else { None },
            hz: self.shake.map(|s| s.hz).unwrap_or(0.0),
            size: self.shake.map(|s| s.size).unwrap_or(0.0),
            speed,
        }
    }

    pub fn reset(&mut self) {
        self.hit = 0.0;
        self.left = 0.0;
        self.shake = None;
        self.shake_in = 0.0;
        self.surface = None;
        self.loads = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ground(surface: f64, load: f64) -> RumbleTire {
        RumbleTire { on_ground: true, surface, force: [0.0, load, 0.0] }
    }
    fn air() -> RumbleTire {
        RumbleTire::default()
    }
    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }
    fn half() -> f64 {
        0.5
    }

    // tests/rumble.test.mjs
    #[test]
    fn the_jolt() {
        assert_eq!(jolt_size(16000.0, 0.0), 1.0);
        assert!(close(jolt_size(0.0, 1.0), 0.6));
    }

    #[test]
    fn wheel_knock_and_object_hit() {
        assert_eq!(wheel_knock(1500.0), 0.0);
        assert!(close(wheel_knock(10000.0), 0.5));
        assert!(close(object_knock(10.0), 0.3));
    }

    #[test]
    fn the_surface_with_the_most_weight_shakes() {
        assert_eq!(surface_code(734.0), 700);
        assert_eq!(shake_surface(&[ground(200.0, 2500.0), ground(200.0, 2500.0), ground(1100.0, 2500.0), air()]), Some(1100));
        assert_eq!(shake_surface(&[ground(1100.0, 2500.0), ground(1400.0, 2500.0)]), Some(1400));
        assert_eq!(shake_surface(&[ground(200.0, 2500.0), air(), air(), air()]), Some(1300));
    }

    #[test]
    fn shake_sizes_frequencies_and_still_surfaces() {
        let mut h = half;
        let dirt = shake_on(200, 40.0, 1.0, &mut h).unwrap();
        assert!(close(dirt.size, 0.4f64.hypot(0.4)));
        assert_eq!(dirt.hz, 3.0);
        assert_eq!(shake_on(200, 400.0, 1.0, &mut h).unwrap().hz, 7.0);
        assert!(close(shake_on(1100, 2.0, 1.0, &mut h).unwrap().size, 0.15));
        for code in [300, 500, 800, 1300] {
            assert!(shake_on(code, 40.0, 1.0, &mut h).is_none());
        }
        assert!(close(shake_on(1000, 40.0, 1.0, &mut h).unwrap().size, 0.075f64.hypot(0.075)));
    }

    #[test]
    fn the_engine_idles_softly_and_rises() {
        assert!(close(engine_rumble(800.0), 0.09));
        assert!(close(engine_rumble(8500.0), 0.29));
    }

    #[test]
    fn a_hit_fades_and_each_level_adds_its_effects() {
        let mut rumble = Rumble::new(Box::new(half));
        let still = RumbleSample { tires: vec![ground(100.0, 2500.0)], rpm: 800.0, ..Default::default() };
        assert_eq!(rumble.update(&still, 0.05, 1.0, LEVEL_HITS).strong, 0.0);
        let hit = rumble.update(&RumbleSample { impact: 8000.0, ..still.clone() }, 0.1, 1.0, LEVEL_HITS);
        assert!(close(hit.hit, 0.5 * 0.4 / 0.5));
        assert_eq!(hit.last_hit.unwrap().impact, 8000.0);
        assert_eq!(rumble.update(&still, 0.5, 1.0, LEVEL_HITS).strong, 0.0);
        let driving = RumbleSample { tires: vec![ground(200.0, 2500.0)], vz: 40.0, ..still.clone() };
        let on_dirt = rumble.update(&driving, 0.05, 1.0, LEVEL_GROUND);
        assert!(on_dirt.weak > 0.0 && on_dirt.surface == Some(200));
        let all = rumble.update(&RumbleSample { tires: vec![air()], ..driving }, 0.05, 1.0, LEVEL_ENGINE);
        assert!(close(all.strong, 0.09) && all.weak == 0.0);
    }

    #[test]
    fn a_wheels_load_jumping_is_a_hit() {
        let mut rumble = Rumble::new(Box::new(half));
        let at = |load: f64| RumbleSample { tires: vec![ground(100.0, load)], ..Default::default() };
        rumble.update(&at(2500.0), 0.05, 1.0, LEVEL_HITS);
        let knock = rumble.update(&at(12500.0), 0.05, 1.0, LEVEL_HITS);
        assert_eq!(knock.last_hit.unwrap().wheels, 10000.0);
        assert!(knock.hit > 0.0);
    }
}
