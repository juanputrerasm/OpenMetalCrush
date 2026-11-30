//! What each weather does to the picture, ported from OpenMTM2 `src/game/weather.js` (`WEATHER_NAMES`, `WEATHER_LOOK`,
//! `weatherName`, `nextWeather`): the fog colours and distances from the code (0x5753b0, 0x5745e0, 0x503210); the
//! brightness, precipitation and light levels are the port's approximation of what the software renderer's fog tables
//! did.

pub const WEATHER_NAMES: [&str; 9] = ["Clear", "Cloudy", "Foggy", "Dense Fog", "Rain", "Snow", "Dusk", "Night", "Pitch Black"];
pub const WEATHER_COUNT: usize = WEATHER_NAMES.len();

/// A weather's look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherLook {
    /// RGB 0..255.
    pub fog_color: [u8; 3],
    /// Drawn darker than the code's colour by this factor (Rain).
    pub fog_shade: f64,
    pub fog_start_ft: f64,
    /// The fog's end distance in feet, or None for none (the clear haze).
    pub fog_end_ft: Option<f64>,
    /// The world's brightness, 1 the daylight picture.
    pub light: f64,
    /// The share of the sun's light that gets through.
    pub sun: f64,
    pub rain: bool,
    pub snow: bool,
    pub lightning: bool,
    /// The sky is not drawn, only the fog colour.
    pub no_sky: bool,
    /// The trucks' lamps are lit.
    pub headlights: bool,
}

const fn look(fog_color: [u8; 3], fog_start_ft: f64, fog_end_ft: Option<f64>, light: f64, sun: f64) -> WeatherLook {
    WeatherLook { fog_color, fog_shade: 1.0, fog_start_ft, fog_end_ft, light, sun, rain: false, snow: false, lightning: false, no_sky: false, headlights: false }
}

pub const WEATHER_LOOK: [WeatherLook; 9] = [
    look([140, 140, 140], 0.0, None, 1.0, 1.0),
    look([140, 140, 140], 0.0, None, 0.85, 0.55),
    WeatherLook { no_sky: true, ..look([140, 140, 140], 0.0, Some(320.0), 0.9, 0.6) },
    WeatherLook { no_sky: true, ..look([139, 139, 139], 0.0, Some(128.0), 0.85, 0.5) },
    WeatherLook { fog_shade: 0.6, rain: true, lightning: true, ..look([72, 74, 72], 300.0, Some(1024.0), 0.5, 0.3) },
    WeatherLook { snow: true, no_sky: true, ..look([192, 192, 192], 0.0, Some(512.0), 0.95, 0.6) },
    WeatherLook { headlights: true, ..look([0, 0, 0], 400.0, Some(1024.0), 0.5, 0.5) },
    WeatherLook { headlights: true, ..look([0, 0, 0], 250.0, Some(1024.0), 0.25, 0.15) },
    WeatherLook { headlights: true, no_sky: true, ..look([0, 0, 0], 120.0, Some(800.0), 0.015, 0.0) },
];

/// A weather's look, clear for an unknown one.
pub fn weather_look(weather: i32) -> &'static WeatherLook {
    WEATHER_LOOK.get(weather.max(0) as usize).unwrap_or(&WEATHER_LOOK[0])
}

/// The weather's name.
pub fn weather_name(weather: i32) -> &'static str {
    WEATHER_NAMES.get(weather.max(0) as usize).copied().unwrap_or(WEATHER_NAMES[0])
}

/// The weathers a track's mask allows, in order; clear when the mask allows none.
pub fn allowed_weathers(mask: Option<u32>) -> Vec<i32> {
    let m = mask.unwrap_or(0xffff);
    let out: Vec<i32> = (0..WEATHER_COUNT as i32).filter(|i| (m >> i) & 1 == 1).collect();
    if out.is_empty() { vec![0] } else { out }
}

/// The weather to use: the chosen one if the track allows it, else the first it allows.
pub fn resolve_weather(choice: i32, mask: Option<u32>) -> i32 {
    let list = allowed_weathers(mask);
    if list.contains(&choice) { choice } else { list[0] }
}

/// The weather after `current` among those the track's mask allows, going round (`nextWeather`); the first after an
/// unknown one.
pub fn next_weather(current: i32, mask: Option<u32>) -> i32 {
    let list = allowed_weathers(mask);
    let k = list.iter().position(|&w| w == current).unwrap_or(0);
    list[(k + 1) % list.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_weather_goes_round_what_the_mask_allows() {
        assert_eq!(next_weather(4, Some(144)), 7);
        assert_eq!(next_weather(7, Some(144)), 4);
        assert_eq!(next_weather(0, Some(65535)), 1);
        assert_eq!(next_weather(8, Some(65535)), 0);
    }

    #[test]
    fn a_weathers_name() {
        assert_eq!(weather_name(4), "Rain");
        assert_eq!(weather_name(99), "Clear");
    }
}
