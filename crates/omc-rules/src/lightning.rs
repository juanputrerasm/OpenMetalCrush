//! Lightning and the weather's light, ported from OpenMTM2 `src/render/weather-scene.js` (`applyLight`, `set`,
//! `update`): in a weather with lightning (Rain) a bolt comes every 6 to 24 s, a double flash over 0.28 s, and lifts
//! every light while it lasts; the weather's light level is the scene's white sun and ambient light without Natural
//! light (with it, the rig takes the same extra light: `light_rig`).

use crate::weather::weather_look;

/// race.js's white sun and ambient light, scaled by the weather (`SUN_BASE`, `AMBIENT_BASE`).
pub const SUN_BASE: f64 = 2.2;
pub const AMBIENT_BASE: f64 = 0.9;

/// The white lights for `weather` with lightning's `extra` light (`applyLight`): the ambient light's strength, the
/// sun's, and how bright the classic look's unlit ground is (its material's colour, `min(1, k)`).
pub fn weather_light(weather: i32, extra: f64) -> (f64, f64, f64) {
    let w = weather_look(weather);
    let k = (w.light + extra).min(3.0);
    (AMBIENT_BASE * k, SUN_BASE * k * w.sun, k.min(1.0))
}

/// The weather's lightning clock (`flash`, `nextBolt`, `time`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lightning {
    time: f64,
    next_bolt: f64,
    flash: f64,
    /// The extra light this frame (`flashLevel`): 1.6 at a flash's height, 0.2 between, 0 without one.
    pub level: f64,
}

impl Lightning {
    /// The clock as a weather begins (`set`): the first bolt 6 to 20 s away. `random` is 0 to 1.
    pub fn new(random: f64) -> Lightning {
        let mut l = Lightning { time: 0.0, next_bolt: 0.0, flash: 0.0, level: 0.0 };
        l.set(random);
        l
    }

    /// The weather changed (`set`): no flash now, the next bolt 6 to 20 s from now.
    pub fn set(&mut self, random: f64) {
        self.next_bolt = self.time + 6.0 + random * 14.0;
        self.flash = 0.0;
        self.level = 0.0;
    }

    /// Once a frame (`update`), in `weather`: the extra light for this frame, and whether a bolt struck (the thunder,
    /// `onLightning`). `random` is 0 to 1, read only when a bolt strikes.
    pub fn update(&mut self, dt: f64, weather: i32, random: &mut dyn FnMut() -> f64) -> (f64, bool) {
        self.time += dt;
        let mut struck = false;
        if weather_look(weather).lightning {
            if self.time >= self.next_bolt {
                self.flash = 0.28;
                self.next_bolt = self.time + 6.0 + random() * 18.0;
                struck = true;
            }
            if self.flash > 0.0 {
                self.flash = (self.flash - dt).max(0.0);
                // A double flash.
                self.level = if self.flash > 0.14 || (self.flash > 0.06 && self.flash < 0.1) { 1.6 } else { 0.2 };
            } else {
                self.level = 0.0;
            }
        }
        (self.level, struck)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lights_are_the_weathers_and_a_flash_lifts_them() {
        assert_eq!(weather_light(0, 0.0), (0.9, 2.2, 1.0));
        let (a, s, g) = weather_light(4, 0.0);
        assert!((a - 0.45).abs() < 1e-12 && (s - 2.2 * 0.5 * 0.3).abs() < 1e-12 && (g - 0.5).abs() < 1e-12);
        let (a, s, g) = weather_light(4, 1.6);
        assert!((a - 0.9 * 2.1).abs() < 1e-12 && (s - 2.2 * 2.1 * 0.3).abs() < 1e-12 && g == 1.0);
        assert!((weather_light(0, 5.0).0 - 0.9 * 3.0).abs() < 1e-12, "at most three times");
    }

    #[test]
    fn a_bolt_comes_six_to_twenty_seconds_in_and_flashes_twice() {
        let mut l = Lightning::new(0.0);
        let mut r = || 0.5;
        // Nothing before 6 s, and nothing in a weather without lightning.
        let mut t = 0.0;
        while t < 5.9 {
            assert_eq!(l.update(0.1, 4, &mut r), (0.0, false));
            t += 0.1;
        }
        assert_eq!(Lightning::new(0.0).update(30.0, 0, &mut r), (0.0, false));
        let mut seen = Vec::new();
        let mut struck = 0;
        for _ in 0..30 {
            let (level, s) = l.update(0.02, 4, &mut r);
            struck += s as u32;
            if struck > 0 {
                seen.push(level);
            }
        }
        assert_eq!(struck, 1);
        // Bright, dim, bright again, then dim to its end.
        assert_eq!(seen[0], 1.6);
        assert!(seen.contains(&0.2));
        let first_dim = seen.iter().position(|&v| v == 0.2).unwrap();
        assert!(seen[first_dim..].contains(&1.6), "{seen:?}");
        // After the flash, nothing until the next bolt, 6 + 0.5 * 18 s on.
        let (mut level, mut s) = (1.0, false);
        for _ in 0..20 {
            (level, s) = l.update(0.05, 4, &mut r);
        }
        assert_eq!((level, s), (0.0, false));
        l.set(0.0);
        assert_eq!(l.level, 0.0);
    }
}
