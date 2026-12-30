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

/// The race clock is local to a single-player race. The track and simulation
/// always receive their original weather numbers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TimeOfDay {
    #[default]
    Day,
    Sunrise,
    Dusk,
    Night,
    PitchBlack,
}

impl TimeOfDay {
    pub const ALL: [Self; 5] = [Self::Day, Self::Sunrise, Self::Dusk, Self::Night, Self::PitchBlack];

    /// Renderer-only keys. Preserve the old presets exactly for clear skies.
    pub fn scene(self, weather: i32) -> i32 {
        if self == Self::Day || !(0..6).contains(&weather) { return weather; }
        match (self, weather) {
            (Self::Dusk, 0) => 6,
            (Self::Night, 0) => 7,
            (Self::PitchBlack, 0) => 8,
            _ => FIRST + 6 * (self as i32 - 1) + weather,
        }
    }
}

const FIRST: i32 = 16;
pub fn combined(w: i32) -> bool { (FIRST..FIRST + 24).contains(&w) }
pub fn condition(w: i32) -> i32 { if combined(w) { (w - FIRST) % 6 } else { w } }
pub fn sunrise(w: i32) -> bool { combined(w) && w < FIRST + 6 }
pub fn lighting_preset(w: i32) -> i32 {
    if combined(w) { [6, 6, 7, 8][((w - FIRST) / 6) as usize] } else { w }
}

/// Keep precipitating conditions available to the volume renderer.
pub fn atmosphere_preset(w: i32) -> i32 {
    if combined(w) && condition(w) >= 2 { condition(w) } else { lighting_preset(w) }
}

pub fn race_conditions(mask: Option<u32>) -> Vec<i32> {
    let mut list = allowed_weathers(mask);
    let fallback = list[0];
    list.retain(|&w| w < 6);
    if list.is_empty() { list.push(fallback); }
    list
}

fn mixed_look(key: i32) -> WeatherLook {
    let hour = lighting_preset(key);
    let base = WEATHER_LOOK[condition(key) as usize];
    let time = WEATHER_LOOK[hour as usize];
    let mut look = if base.fog_end_ft.is_some() { base } else { time };
    look.headlights = true;
    look.no_sky |= time.no_sky;
    look.light = time.light * base.light;
    look.sun = time.sun * base.sun;
    look.fog_end_ft = look.fog_end_ft.zip(time.fog_end_ft).map(|(a,b)| a.min(b));
    let tint = match hour {
        8 => [0.012, 0.012, 0.015],
        7 => [0.13, 0.18, 0.25],
        _ if sunrise(key) => [0.76, 0.61, 0.57],
        _ => [0.68, 0.46, 0.36],
    };
    look.fog_color = std::array::from_fn(|i| (look.fog_color[i] as f64 * tint[i]) as u8);
    look
}

/// A weather's look, clear for an unknown one.
pub fn weather_look(weather: i32) -> &'static WeatherLook {
    if combined(weather) {
        static MIX: std::sync::OnceLock<[WeatherLook; 24]> = std::sync::OnceLock::new();
        return &MIX.get_or_init(|| std::array::from_fn(|i| mixed_look(FIRST + i as i32)))[(weather - FIRST) as usize];
    }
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

#[cfg(test)]
mod time_tests {
    use super::*;
    use crate::{atmosphere, lighting, materials, settings::{Settings, WeatherChoice}, sky};

    #[test]
    fn every_weather_and_hour_keeps_precipitation_and_lighting() {
        for hour in TimeOfDay::ALL {
            for w in 0..6 {
                let key = hour.scene(w);
                let look = weather_look(key);
                assert_eq!((look.rain, look.snow, look.lightning), (w == 4, w == 5, w == 4));
                assert_eq!(atmosphere::precipitation_of(key).is_some(), w == 4 || w == 5);
                assert_eq!(look.headlights, hour != TimeOfDay::Day);
                if hour == TimeOfDay::Day { assert_eq!(key, w); }
                if w > 0 { assert_eq!(condition(key), w); }
                let pbr = materials::weather_pbr_params(key, false, 100);
                assert_eq!(pbr[0], materials::weather_pbr_params(w, false, 100)[0]);
                let rig = lighting::light_rig(key, &Default::default());
                assert!(rig.sun_strength.is_finite() && rig.sky.iter().all(|v| v.is_finite()));
                if hour == TimeOfDay::PitchBlack { assert_eq!(rig.sun_strength, 0.0); }
                if w >= 2 {
                    assert!(atmosphere::fog_volume(key, Default::default(), Default::default()).is_some());
                    if hour != TimeOfDay::PitchBlack { assert_eq!(sky::sky_look(key).clouds, sky::sky_look(w).clouds); }
                }
            }
        }
        assert_eq!(race_conditions(None), vec![0,1,2,3,4,5]);
        assert_eq!(race_conditions(Some(144)), vec![4]);
        assert_eq!(race_conditions(Some(128)), vec![7]);
        assert_eq!(materials::weather_pbr_params(TimeOfDay::Night.scene(4), false, 100)[..2], [1.0,0.92]);
    }

    #[test]
    fn previous_night_settings_and_new_combinations_survive() {
        for (w, hour) in [(6, TimeOfDay::Dusk), (7, TimeOfDay::Night), (8, TimeOfDay::PitchBlack)] {
            let mut s = Settings::migrate(serde_json::json!({"weather": w, "version": 16}));
            assert_eq!((s.weather, s.time_of_day), (WeatherChoice::Fixed(0), hour));
            assert_eq!(s.time_of_day.scene(0), w);
            s.weather = WeatherChoice::Fixed(4);
            let back = Settings::migrate(serde_json::to_value(&s).unwrap());
            assert_eq!((back.weather, back.time_of_day), (WeatherChoice::Fixed(4), hour));
        }
    }
}
