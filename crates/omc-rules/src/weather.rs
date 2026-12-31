//! What each weather does to the picture, ported from OpenMTM2 `src/game/weather.js` (`WEATHER_NAMES`, `WEATHER_LOOK`,
//! `weatherName`, `nextWeather`): the fog colours and distances from the code (0x5753b0, 0x5745e0, 0x503210); the
//! brightness, precipitation and light levels are the port's approximation of what the software renderer's fog tables
//! did.

pub const WEATHER_NAMES: [&str; 9] = ["Clear", "Cloudy", "Foggy", "Dense Fog", "Rain", "Snow", "Dusk", "Night", "Pitch Black"];
pub const WEATHER_COUNT: usize = WEATHER_NAMES.len();

// Weather and time of day apart (Community Patch 4 beta 0.56, OpenMTM2 docs/CP4_056_FEATURES.md 4.1). The game has one
// number for both: 0 to 5 the weathers by day, 6 to 8 Dusk, Night and Pitch Black with a clear sky. The port keeps one
// number too, so that settings, saved races, replays and rooms stay as they are, and gives the pairs the game does not
// have the numbers 9 to 23: a weather 1 to 5 at a time 1 to 3.
//
// What each half decides, as in CP4: the weather the rain and the snow, what lies on the ground, the grip and the sounds;
// the time the light, the lamps and the backdrop. The fog is the weather's, as dark as the time.

/// The times of day, by number.
pub const TIME_NAMES: [&str; 4] = ["Day", "Dusk", "Night", "Pitch Black"];
/// How many weathers there are apart from the time.
pub const SKY_COUNT: i32 = 6;
/// The first number of a pair.
pub const FIRST_PAIR: i32 = 9;
/// How many numbers there are: the game's nine and the fifteen pairs.
pub const WEATHER_CODES: i32 = FIRST_PAIR + (SKY_COUNT - 1) * 3;

/// The number of weather `sky` (0 to 5) at `time` (0 to 3).
pub const fn weather_code(sky: i32, time: i32) -> i32 {
    match (sky, time) {
        (_, 0) => sky,
        (0, _) => 5 + time,
        _ => FIRST_PAIR + (sky - 1) * 3 + time - 1,
    }
}

/// A number's weather apart from its time, 0 to 5: Dusk, Night and Pitch Black are clear.
pub const fn plain_weather(weather: i32) -> i32 {
    match weather {
        0..=5 => weather,
        9..=23 => (weather - FIRST_PAIR) / 3 + 1,
        _ => 0,
    }
}

/// A number's time of day, 0 to 3.
pub const fn time_of(weather: i32) -> i32 {
    match weather {
        6..=8 => weather - 5,
        9..=23 => (weather - FIRST_PAIR) % 3 + 1,
        _ => 0,
    }
}

/// A number's time as the game's own weather: 6 Dusk, 7 Night, 8 Pitch Black, or 0 by day.
pub const fn dark_of(weather: i32) -> i32 {
    match time_of(weather) {
        0 => 0,
        time => 5 + time,
    }
}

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

const LOOKS: [WeatherLook; WEATHER_COUNT] = [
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

/// The looks of every number: the game's nine, then the pairs, a weather's fog, rain and snow in its time's light.
pub const WEATHER_LOOK: [WeatherLook; WEATHER_CODES as usize] = {
    let mut out = [LOOKS[0]; WEATHER_CODES as usize];
    let mut i = 0;
    while i < WEATHER_CODES {
        out[i as usize] = if i < FIRST_PAIR { LOOKS[i as usize] } else { look_at(LOOKS[plain_weather(i) as usize], LOOKS[dark_of(i) as usize]) };
        i += 1;
    }
    out
};

const fn look_at(sky: WeatherLook, dark: WeatherLook) -> WeatherLook {
    // The nearer end of the two, and the start that goes with it.
    let near_sky = match (sky.fog_end_ft, dark.fog_end_ft) {
        (Some(a), Some(b)) => a <= b,
        _ => false,
    };
    let near = if near_sky { sky } else { dark };
    const fn dim(c: u8, k: f64) -> u8 {
        (c as f64 * k + 0.5) as u8
    }
    let c = sky.fog_color;
    WeatherLook {
        fog_color: if near_sky { [dim(c[0], dark.light), dim(c[1], dark.light), dim(c[2], dark.light)] } else { dark.fog_color },
        fog_start_ft: near.fog_start_ft,
        fog_end_ft: near.fog_end_ft,
        light: sky.light * dark.light,
        sun: sky.sun * dark.sun,
        headlights: true,
        no_sky: sky.no_sky || dark.no_sky,
        ..sky
    }
}

/// A weather's look, clear for an unknown one.
pub fn weather_look(weather: i32) -> &'static WeatherLook {
    WEATHER_LOOK.get(weather.max(0) as usize).unwrap_or(&WEATHER_LOOK[0])
}

/// The weather's name by the words `tr` has for it: a pair is "Rain, Night".
pub fn weather_name_in(weather: i32, tr: &dyn Fn(&str) -> String) -> String {
    if (FIRST_PAIR..WEATHER_CODES).contains(&weather) {
        format!("{}, {}", tr(WEATHER_NAMES[plain_weather(weather) as usize]), tr(TIME_NAMES[time_of(weather) as usize]))
    } else {
        tr(WEATHER_NAMES.get(weather.max(0) as usize).copied().unwrap_or(WEATHER_NAMES[0]))
    }
}

/// The weather's name.
pub fn weather_name(weather: i32) -> String {
    weather_name_in(weather, &|s| s.to_string())
}

/// The number a name stands for ("rain", "densefog", "rain night" or its number); a name may be cut short.
pub fn weather_by_name(text: &str) -> Option<i32> {
    let text = text.to_lowercase();
    let words: Vec<&str> = text.split(|c: char| c.is_whitespace() || c == ',' || c == '+').filter(|w| !w.is_empty()).collect();
    let find = |names: &[&str], words: &[&str]| {
        let word = words.concat();
        names.iter().position(|n| n.to_lowercase().replace(' ', "").starts_with(&word)).map(|i| i as i32)
    };
    match words.as_slice() {
        [] => return None,
        [n] if n.bytes().all(|b| b.is_ascii_digit()) => return n.parse().ok().filter(|n| (0..WEATHER_CODES).contains(n)),
        _ => {}
    }
    find(&WEATHER_NAMES, &words).or_else(|| {
        (1..words.len()).find_map(|i| Some(weather_code(find(&WEATHER_NAMES[..SKY_COUNT as usize], &words[..i])?, find(&TIME_NAMES, &words[i..])?)))
    })
}

/// The weathers a track's mask allows, in order; clear when the mask allows none.
pub fn allowed_weathers(mask: Option<u32>) -> Vec<i32> {
    let m = mask.unwrap_or(0xffff);
    let out: Vec<i32> = (0..WEATHER_COUNT as i32).filter(|i| (m >> i) & 1 == 1).collect();
    if out.is_empty() { vec![0] } else { out }
}

/// The weathers and the times of day a track allows apart: Day with any weather of the day's.
pub fn allowed_pairs(mask: Option<u32>) -> (Vec<i32>, Vec<i32>) {
    let list = allowed_weathers(mask);
    let skies: Vec<i32> = list.iter().copied().filter(|&w| w < SKY_COUNT).collect();
    let mut times: Vec<i32> = list.iter().copied().filter(|&w| w >= SKY_COUNT).map(time_of).collect();
    if skies.is_empty() {
        // A track of the dark alone has its sky clear.
        return (vec![0], times);
    }
    times.insert(0, 0);
    (skies, times)
}

/// Whether a track allows a number: a pair where it allows both its halves.
pub fn weather_allowed(weather: i32, mask: Option<u32>) -> bool {
    if weather < FIRST_PAIR {
        return allowed_weathers(mask).contains(&weather);
    }
    let (skies, times) = allowed_pairs(mask);
    weather < WEATHER_CODES && skies.contains(&plain_weather(weather)) && times.contains(&time_of(weather))
}

/// The weather to use: the chosen one if the track allows it, of a pair it does not allow the half it does, else the
/// first it allows.
pub fn resolve_weather(choice: i32, mask: Option<u32>) -> i32 {
    let list = allowed_weathers(mask);
    if weather_allowed(choice, mask) {
        return choice;
    }
    let half = [plain_weather(choice), dark_of(choice)].into_iter().find(|w| choice >= FIRST_PAIR && list.contains(w));
    half.unwrap_or(list[0])
}

/// The weather after `current` among those the track's mask allows, going round (`nextWeather`); the first after an
/// unknown one.
pub fn next_weather(current: i32, mask: Option<u32>) -> i32 {
    let list = allowed_weathers(mask);
    let current = if current >= FIRST_PAIR { plain_weather(current) } else { current };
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

    #[test]
    fn a_weather_and_a_time_of_day_apart() {
        let mut seen = Vec::new();
        for sky in 0..SKY_COUNT {
            for time in 0..4 {
                let code = weather_code(sky, time);
                seen.push(code);
                assert_eq!((plain_weather(code), time_of(code), dark_of(code)), (sky, time, if time > 0 { 5 + time } else { 0 }));
            }
        }
        seen.sort_unstable();
        assert_eq!(seen, (0..WEATHER_CODES).collect::<Vec<_>>());
    }

    #[test]
    fn rain_in_the_dark_by_name_and_only_where_the_track_has_both() {
        let code = weather_code(4, 2);
        let look = weather_look(code);
        assert!(look.rain && look.headlights && look.light < weather_look(7).light);
        assert_eq!(weather_name(code), "Rain, Night");
        assert_eq!(weather_by_name("rain night"), Some(code));
        assert_eq!(weather_by_name("dense fog pitch black"), Some(weather_code(3, 3)));
        assert_eq!(weather_by_name("pitch black"), Some(8));
        assert_eq!(weather_by_name("hail"), None);
        let both = Some(1 | 1 << 4 | 1 << 7);
        assert_eq!(allowed_pairs(both), (vec![0, 4], vec![0, 2]));
        assert_eq!(resolve_weather(code, both), code);
        assert_eq!(resolve_weather(code, Some(1 | 1 << 4)), 4);
        assert_eq!(resolve_weather(code, Some(1 | 1 << 7)), 7);
    }
}
