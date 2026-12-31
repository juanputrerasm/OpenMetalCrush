//! The air by weather for "Volumetric weather" (docs/VISUALS.md, "Weather"), ported from OpenMTM2
//! `src/game/atmosphere.js`: how thick the fog is and how it lies, and how the rain and the snow fall. The game's own
//! numbers are in `weather` (MONSTER_EXE_ANALYSIS.md section 13: each weather's fog colour, and where its fog ends or
//! its view is cut); what is made of them here is the port's.
//!
//! The game's fog is a straight ramp over distance, the same at any height. This fog is a layer on the land: it lies on
//! a floor that follows the land broadly (`fog_floor`), is as thick as the weather says up to a deck over that floor,
//! thins above the deck with a scale height, and the eye looks through it along a ray. Its thickness is set so that it
//! hides half of what the game's fog hides at the same half-way distance.
//!
//! The wet ground, the puddles and the snow on the ground (`WET`, `POOL_LOOK`, `snowDown`) are the ground's part and
//! are not here.

use crate::weather::{weather_look, WEATHER_LOOK};

/// A fog closes fully at `FOG_REACH` times the distance the game's fog ends at, and is faded in to that from
/// `FOG_FADE_FROM` times it.
pub const FOG_REACH: f64 = 2.5;
pub const FOG_FADE_FROM: f64 = 1.9;
/// A weather without fog has the haze of a clear day: it hides half at `CLEAR_HALF` of the distance where the picture
/// ends, and from `CLEAR_FADE` of it the ground is faded out.
pub const CLEAR_HALF: f64 = 0.6;
pub const CLEAR_FADE: f64 = 0.5;
/// With a track's backdrop drawn, a clear day's haze is this many times as thin, and the ground's fade begins at
/// `CLEAR_BACKDROP_FADE` of the distance where the picture ends.
pub const CLEAR_BACKDROP_THIN: f64 = 2.0;
pub const CLEAR_BACKDROP_FADE: f64 = 0.75;
/// Under a stadium's roof the haze of a weather without fog is this many times as thin.
pub const INDOOR_CLEARER: f64 = 10.0;
/// How far off a track's backdrop stands, feet: beyond the next copy of the wrapped world.
pub const BACKDROP_DISTANCE_FT: f64 = 9000.0;
/// How high above the horizon a backdrop is still wholly in the haze, as the sine of the angle.
pub const BACKDROP_FOOT: f64 = 0.03;

/// In the dark weathers, which have darkness and no fog, how much of a backdrop the darkness takes (`BACKDROP_DARK`).
pub fn backdrop_dark(weather: i32) -> Option<f64> {
    match crate::weather::dark_of(weather) {
        6 => Some(0.62),
        7 => Some(0.84),
        8 => Some(1.0),
        _ => None,
    }
}

/// The fog's banks (`FOG_BANKS`): the line of sight is cut in `slices` (`lite_slices` in a headset) that lengthen with
/// distance, each as thick as the fog is where its middle lies: a broad field of banks, one repeat of its noise
/// `broad_ft` across, and a second, `mid_ft` across, read blurred.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogBanks {
    pub slices: u32,
    pub lite_slices: u32,
    pub broad_ft: f64,
    pub mid_ft: f64,
    pub mid_blur: f64,
    pub reach: f64,
    pub shade: f64,
    pub top_swell: f64,
}
pub const FOG_BANKS: FogBanks = FogBanks { slices: 5, lite_slices: 2, broad_ft: 2600.0, mid_ft: 1100.0, mid_blur: 2.0, reach: 1.0, shade: 0.12, top_swell: 0.4 };

/// Where slice `index` of `slices` ends, feet, for a fog that ends at `far_ft` (`fogSliceEnd`).
pub fn fog_slice_end(index: u32, slices: u32, far_ft: f64) -> f64 {
    far_ft * ((index + 1) as f64 / slices as f64).powi(2)
}

/// How many slices a line `dist_ft` long passes whole (`fogSlicesWhole`).
pub fn fog_slices_whole(dist_ft: f64, slices: u32, far_ft: f64) -> u32 {
    if far_ft > 0.0 {
        (slices as f64 * (dist_ft.max(0.0) / far_ft).sqrt()).floor().min(slices as f64) as u32
    } else {
        0
    }
}

/// The fog's thickness where its noise reads `noise` (0 to 1, about a half), against an even fog's (`fogBank`).
pub fn fog_bank(noise: f64, drift: f64) -> f64 {
    let t = ((noise - 0.36) / 0.28).clamp(0.0, 1.0);
    (1.0 + drift * FOG_BANKS.reach * (t * t * (3.0 - 2.0 * t) * 2.0 - 1.0)).max(0.0)
}

/// Foggy's top (`FOG_TOP`, docs/VISUALS.md "The top").
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogTop {
    pub cap: f64,
    pub cap_ft: f64,
    pub crisp_ft: f64,
    pub wisps: f64,
    pub billow_ft: f64,
    pub billow_size_ft: f64,
    pub lit: f64,
    pub light_ft: f64,
    pub steps: u32,
    pub lite_steps: u32,
}
pub const FOG_TOP: FogTop = FogTop { cap: 2.5, cap_ft: 13.0, crisp_ft: 7.0, wisps: 0.15, billow_ft: 34.0, billow_size_ft: 260.0, lit: 0.85, light_ft: 40.0, steps: 8, lite_steps: 4 };

/// The layer's shape (`fogProfile`'s `shape`): cap, cap feet, crisp feet, wisps, and the scale height its wisps thin by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogShape {
    pub cap: f64,
    pub cap_ft: f64,
    pub crisp_ft: f64,
    pub wisps: f64,
    pub scale_height_ft: f64,
}

impl FogShape {
    /// A fog without a top: full below its deck, thinning above it by the scale height alone (`NO_TOP`).
    pub fn no_top(scale_height_ft: f64) -> FogShape {
        FogShape { cap: 0.0, cap_ft: 1.0, crisp_ft: 1.0, wisps: 1.0, scale_height_ft }
    }
}

/// How thick the fog is `over_ft` over its top (under it when negative), against its deck's thickness (`fogProfile`).
pub fn fog_profile(over_ft: f64, shape: &FogShape) -> f64 {
    let FogShape { cap, cap_ft, crisp_ft, wisps, scale_height_ft } = *shape;
    if over_ft <= 0.0 {
        return 1.0 + cap * (over_ft / cap_ft).exp();
    }
    (1.0 + cap) * ((1.0 - wisps) * (-over_ft / crisp_ft).exp() + wisps * (-over_ft / scale_height_ft).exp())
}

/// How much fog a line of sight passes, as feet of fog at its deck's thickness (`fogColumn`): the line starts `over_ft`
/// over the layer's top, runs `distance_ft` and climbs `climb` feet a foot. The same sum the shaders do
/// (atmosphere.wgsl `fog_column`).
pub fn fog_column(over_ft: f64, climb: f64, distance_ft: f64, shape: &FogShape) -> f64 {
    if climb.abs() < 1e-5 {
        return distance_ft * fog_profile(over_ft, shape);
    }
    let end = over_ft + climb * distance_ft;
    let (low, high) = (over_ft.min(end), over_ft.max(end));
    let FogShape { cap, cap_ft, crisp_ft, wisps, scale_height_ft } = *shape;
    let mut sum = 0.0;
    if low < 0.0 {
        let top = high.min(0.0);
        sum += top - low + cap * cap_ft * ((top / cap_ft).exp() - (low / cap_ft).exp());
    }
    if high > 0.0 {
        let from = low.max(0.0);
        let fade = |scale: f64| scale * ((-from / scale).exp() - (-high / scale).exp());
        sum += (1.0 + cap) * ((1.0 - wisps) * fade(crisp_ft) + wisps * fade(scale_height_ft));
    }
    sum / climb.abs()
}

/// How bright the fog is `over_ft` over its top, against the fog's own colour, for a top lit `lit` (`fogLight`).
pub fn fog_light(over_ft: f64, lit: f64, light_ft: f64) -> f64 {
    1.0 + lit * (over_ft.min(0.0) / light_ft).exp()
}

/// How much brighter a fog's top is lit than its inside, for a weather that lets `sun` of the sunlight through
/// (`fogTopLit`).
pub fn fog_top_lit(volume_lit: f64, sun: f64) -> f64 {
    volume_lit * (0.4 + 0.6 * sun.clamp(0.0, 1.0))
}

/// A weather's layer (`VOLUMES`): the deck, the scale height, the banks' drift and wind, the sky's depth overhead, the
/// glow toward the sun; `open` a fog with a top an eye can climb out of; `top` a cloud's top (`FOG_TOP`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Layer {
    deck_ft: f64,
    scale_height_ft: f64,
    drift: f64,
    wind_ft_per_s: f64,
    sky_depth: f64,
    glow: f64,
    open: bool,
    top: bool,
}

#[allow(clippy::too_many_arguments)]
const fn layer(deck_ft: f64, scale_height_ft: f64, drift: f64, wind_ft_per_s: f64, sky_depth: f64, glow: f64, open: bool, top: bool) -> Layer {
    Layer { deck_ft, scale_height_ft, drift, wind_ft_per_s, sky_depth, glow, open, top }
}

const VOLUMES: [Layer; 6] = [
    layer(0.0, 1400.0, 0.18, 4.0, 0.1, 0.3, false, false),
    layer(0.0, 1200.0, 0.22, 5.0, 0.16, 0.12, false, false),
    layer(45.0, 40.0, 0.55, 4.0, 0.9, 0.4, true, true),
    layer(60.0, 450.0, 0.4, 3.0, 2.4, 0.22, false, false),
    layer(0.0, 600.0, 0.4, 9.0, 0.5, 0.04, false, false),
    layer(0.0, 400.0, 0.34, 5.0, 1.2, 0.2, false, false),
];

/// Where a weather without fog of its own fades into the distance, feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClearRange {
    pub start_ft: f64,
    pub end_ft: f64,
}

impl Default for ClearRange {
    fn default() -> Self {
        ClearRange { start_ft: 2500.0, end_ft: 7000.0 }
    }
}

/// What `fog_volume` is asked for besides the weather (its options): a stadium, the slider's share, a backdrop drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeOptions {
    pub indoor: bool,
    pub amount: f64,
    pub backdrop: bool,
}

impl Default for VolumeOptions {
    fn default() -> Self {
        VolumeOptions { indoor: false, amount: 1.0, backdrop: false }
    }
}

/// The fog as a volume (`fogVolume`'s result).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogVolume {
    pub density_per_ft: f64,
    pub deck_ft: f64,
    pub scale_height_ft: f64,
    pub fade_start_ft: f64,
    pub far_ft: f64,
    pub reach_ft: f64,
    pub drift: f64,
    pub wind_ft_per_s: f64,
    pub sky_depth: f64,
    pub glow: f64,
    pub open: bool,
    pub dissolve: bool,
    pub shape: FogShape,
    pub billow_ft: f64,
    pub billow_size_ft: f64,
    pub lit: f64,
    pub light_ft: f64,
}

/// The weather whose air a number has: at a time of day of its own, the fog's, the rain's or the snow's; a merely cloudy
/// one has the dark's.
fn haze_of(weather: i32) -> i32 {
    use crate::weather::{dark_of, plain_weather, FIRST_PAIR};
    match plain_weather(weather) {
        _ if weather < FIRST_PAIR => weather,
        1 => dark_of(weather),
        sky => sky,
    }
}

/// The fog as a volume for a weather, or None where the weather has none of its own: Dusk, Night and Pitch Black cut the
/// view with darkness, not with fog (`fogVolume`).
pub fn fog_volume(weather: i32, clear_range: ClearRange, options: VolumeOptions) -> Option<FogVolume> {
    if !(0..WEATHER_LOOK.len() as i32).contains(&weather) {
        return None;
    }
    let look = weather_look(weather);
    let volume = *VOLUMES.get(haze_of(weather) as usize)?;
    let VolumeOptions { indoor, amount, backdrop } = options;
    let (half_ft, fade_start_ft, far_ft, reach_ft) = match look.fog_end_ft {
        None => {
            // No fog of its own: the haze of a clear day, which ends where the picture does.
            let half = clear_range.end_ft * CLEAR_HALF * if indoor { INDOOR_CLEARER } else { 1.0 } * if backdrop { CLEAR_BACKDROP_THIN } else { 1.0 };
            let start = clear_range.end_ft * if backdrop { CLEAR_BACKDROP_FADE } else { CLEAR_FADE };
            (half, start, clear_range.end_ft, None)
        }
        Some(end) if look.fog_start_ft > 0.0 => ((look.fog_start_ft + end) / 2.0, end * 0.8, end, None),
        Some(end) => {
            let reach = end * FOG_REACH;
            if volume.open {
                (end / 2.0, reach.max(clear_range.end_ft * CLEAR_FADE), reach.max(clear_range.end_ft), Some(reach))
            } else {
                (end / 2.0, end * FOG_FADE_FROM, reach, Some(reach))
            }
        }
    };
    let form = if volume.top { FogShape { cap: FOG_TOP.cap, cap_ft: FOG_TOP.cap_ft, crisp_ft: FOG_TOP.crisp_ft, wisps: FOG_TOP.wisps, scale_height_ft: volume.scale_height_ft } } else { FogShape::no_top(volume.scale_height_ft) };
    Some(FogVolume {
        density_per_ft: std::f64::consts::LN_2 / half_ft * amount,
        deck_ft: volume.deck_ft,
        scale_height_ft: volume.scale_height_ft,
        fade_start_ft,
        far_ft,
        reach_ft: reach_ft.unwrap_or(far_ft),
        drift: volume.drift,
        wind_ft_per_s: volume.wind_ft_per_s,
        sky_depth: volume.sky_depth * amount,
        glow: volume.glow,
        open: volume.open,
        dissolve: backdrop,
        shape: form,
        billow_ft: if volume.top { FOG_TOP.billow_ft } else { 0.0 },
        billow_size_ft: FOG_TOP.billow_size_ft,
        lit: if volume.top { FOG_TOP.lit } else { 0.0 },
        light_ft: FOG_TOP.light_ft,
    })
}

fn smooth01(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of what lies `distance_ft` away along a level line the fog hides, 0 to 1, for an eye in the fog's deck
/// (`fogHides`).
pub fn fog_hides(volume: Option<&FogVolume>, distance_ft: f64) -> f64 {
    let Some(v) = volume else { return 0.0 };
    let thick = 1.0 - (-v.density_per_ft * distance_ft).exp();
    let fade = smooth01((distance_ft - v.fade_start_ft) / (v.far_ft - v.fade_start_ft));
    thick.max(fade)
}

/// The weathers whose fog or haze stands between the eye and a backdrop (`BACKDROP_HAZED`).
pub fn backdrop_hazed(weather: i32) -> bool {
    (0..=5).contains(&haze_of(weather))
}

/// How much of a track's backdrop the fog hides, 0 to 1, for an eye on the fog's floor looking `sine` above the horizon
/// (`backdropHides`).
pub fn backdrop_hides(volume: Option<&FogVolume>, sine: f64, weather: i32) -> f64 {
    let Some(v) = volume else { return 0.0 };
    let through = if backdrop_hazed(weather) { 1.0 - (-v.density_per_ft * fog_column(-v.deck_ft, sine.max(0.0), BACKDROP_DISTANCE_FT, &v.shape)).exp() } else { 0.0 };
    if v.dissolve {
        return through;
    }
    let foot = (sine / BACKDROP_FOOT).clamp(0.0, 1.0);
    through.max(1.0 - foot * foot * (3.0 - 2.0 * foot))
}

/// How thick the fog is `over_floor_ft` over its floor, against its deck's thickness (`fogAtHeight`).
pub fn fog_at_height(volume: Option<&FogVolume>, over_floor_ft: f64) -> f64 {
    volume.map(|v| fog_profile(over_floor_ft - v.deck_ft, &v.shape)).unwrap_or(0.0)
}

/// One field of rain or snow (`PRECIPITATION[kind].near`, `.far`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Field {
    pub count: u32,
    pub box_ft: f64,
    pub height_ft: f64,
    pub size_ft: f64,
    pub length_ft: f64,
    pub opacity: f64,
}

/// The rain or the snow as it falls around the eye (`PRECIPITATION`): rain at 70 ft/s on a 12 ft/s wind, snow at 9
/// ft/s drifting, each a near field and a far one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Precipitation {
    pub rain: bool,
    pub fall_ft_per_s: f64,
    pub wind_ft_per_s: [f64; 2],
    pub near: Field,
    pub far: Field,
    pub splashes: u32,
    pub splash_box_ft: f64,
}

pub const RAIN: Precipitation = Precipitation {
    rain: true,
    fall_ft_per_s: 70.0,
    wind_ft_per_s: [12.0, 0.0],
    near: Field { count: 12000, box_ft: 110.0, height_ft: 70.0, size_ft: 0.035, length_ft: 2.2, opacity: 0.3 },
    far: Field { count: 6000, box_ft: 340.0, height_ft: 150.0, size_ft: 0.1, length_ft: 5.0, opacity: 0.14 },
    splashes: 520,
    splash_box_ft: 90.0,
};
pub const SNOW: Precipitation = Precipitation {
    rain: false,
    fall_ft_per_s: 9.0,
    wind_ft_per_s: [2.5, 1.0],
    near: Field { count: 9000, box_ft: 130.0, height_ft: 80.0, size_ft: 0.11, length_ft: 0.0, opacity: 0.9 },
    far: Field { count: 6000, box_ft: 420.0, height_ft: 170.0, size_ft: 0.45, length_ft: 0.0, opacity: 0.4 },
    splashes: 0,
    splash_box_ft: 0.0,
};

/// The precipitation a weather has, or None (`precipitationOf`).
pub fn precipitation_of(weather: i32) -> Option<&'static Precipitation> {
    if !(0..WEATHER_LOOK.len() as i32).contains(&weather) {
        return None;
    }
    let look = weather_look(weather);
    if look.rain {
        Some(&RAIN)
    } else if look.snow {
        Some(&SNOW)
    } else {
        None
    }
}

/// The billows of a fog's top (noise-textures.js `billowNoise`), 256 x 256 RGBA8 rows first: red their height, 0 to 1
/// about a half, heaped as a cloud's top is, in rounded crowns with creases between (the noise's distance from nothing,
/// at three sizes); green where its wisps lie thick or thin.
pub fn billow_noise() -> Vec<u8> {
    use crate::noise_textures::NOISE_SIDE as SIDE;
    use crate::terrain_relief::{world_noise, WORLD_FT};
    let tile = |x: usize, y: usize, periods: i32, seed: i32| world_noise((x as f64 / SIDE as f64) * WORLD_FT, (y as f64 / SIDE as f64) * WORLD_FT, periods, seed);
    let mut height = vec![0f64; SIDE * SIDE];
    let (mut sum, mut low, mut high) = (0.0, f64::INFINITY, f64::NEG_INFINITY);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let v = tile(x, y, 5, 401).abs() * 0.55 + tile(x, y, 11, 402).abs() * 0.3 + tile(x, y, 23, 403).abs() * 0.15;
            height[y * SIDE + x] = v;
            sum += v;
            low = low.min(v);
            high = high.max(v);
        }
    }
    // Laid so that its mean is a half.
    let mean = (sum / height.len() as f64 - low) / (high - low);
    let byte = |v: f64| (v * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
    let mut data = vec![0u8; SIDE * SIDE * 4];
    for y in 0..SIDE {
        for x in 0..SIDE {
            let o = (y * SIDE + x) * 4;
            let v = (height[y * SIDE + x] - low) / (high - low);
            data[o] = byte(0.5 + (v - mean) * 0.9);
            data[o + 1] = byte(0.5 + 0.5 * (tile(x, y, 7, 411) * 0.6 + tile(x, y, 15, 412) * 0.4));
            data[o + 2] = 255;
            data[o + 3] = 255;
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visuals::FOG_AMOUNTS;

    fn near(a: f64, b: f64, e: f64) {
        assert!((a - b).abs() < e, "{a} is not {b}");
    }
    fn vol(w: i32) -> FogVolume {
        fog_volume(w, ClearRange::default(), VolumeOptions::default()).unwrap()
    }

    #[test]
    fn the_games_fogs_hide_half_at_half_the_games_distance_and_nothing_comes_out_of_an_edge() {
        for (weather, end) in [(2, 320.0), (3, 128.0), (5, 512.0)] {
            let v = vol(weather);
            assert_eq!(weather_look(weather).fog_end_ft, Some(end));
            near(fog_hides(Some(&v), end / 2.0), 0.5, 1e-9);
            assert_eq!(fog_hides(Some(&v), 0.0), 0.0);
            let at_end = fog_hides(Some(&v), end);
            assert!(at_end > 0.74 && at_end < 0.76);
            assert_eq!(v.reach_ft, end * FOG_REACH);
            assert!(1.0 - (-v.density_per_ft * v.reach_ft).exp() > 0.95);
        }
        for (weather, end) in [(3, 128.0), (5, 512.0)] {
            let v = vol(weather);
            assert!(!v.open);
            near(v.fade_start_ft, end * FOG_FADE_FROM, 1e-9);
            assert_eq!(v.far_ft, v.reach_ft);
            assert_eq!(fog_hides(Some(&v), v.far_ft), 1.0);
            assert!(1.0 - (-v.density_per_ft * v.fade_start_ft).exp() > 0.9);
        }
        let foggy = vol(2);
        assert!(foggy.open);
        assert_eq!(foggy.far_ft, 7000.0);
        assert_eq!(foggy.fade_start_ft, 7000.0 * CLEAR_FADE);
        for w in [0, 1, 3, 4, 5] {
            assert!(!vol(w).open, "weather {w}");
        }
    }

    #[test]
    fn rains_haze_ends_where_the_game_cuts_the_view_and_the_dark_weathers_keep_their_darkness() {
        let rain = vol(4);
        assert_eq!(rain.far_ft, 1024.0);
        near(fog_hides(Some(&rain), (weather_look(4).fog_start_ft + 1024.0) / 2.0), 0.5, 1e-9);
        assert_eq!(fog_hides(Some(&rain), 1024.0), 1.0);
        for w in [6, 7, 8, 99] {
            assert!(fog_volume(w, ClearRange::default(), VolumeOptions::default()).is_none(), "weather {w}");
        }
        assert_eq!(fog_hides(None, 500.0), 0.0);
    }

    #[test]
    fn a_clear_day_has_a_haze_that_gives_the_distance_depth_and_ends_where_the_picture_does() {
        let clear = vol(0);
        assert_eq!(clear.far_ft, 7000.0);
        near(fog_hides(Some(&clear), 7000.0 * CLEAR_HALF), 0.5, 1e-9);
        assert_eq!(clear.fade_start_ft, 3500.0);
        assert_eq!(fog_hides(Some(&clear), 7000.0), 1.0);
        assert!(fog_hides(Some(&clear), 300.0) < 0.05);
        let k = fog_hides(Some(&clear), 1000.0);
        assert!(k > 0.1 && k < 0.2);
        assert!(fog_hides(Some(&clear), 2500.0) > 0.3);
        assert_eq!(fog_volume(0, ClearRange { start_ft: 350.0, end_ft: 900.0 }, VolumeOptions::default()).unwrap().far_ft, 900.0);
        assert!(vol(1).sky_depth > clear.sky_depth);
        let hall = fog_volume(0, ClearRange::default(), VolumeOptions { indoor: true, ..Default::default() }).unwrap();
        assert!(fog_hides(Some(&hall), 1000.0) < 0.02 && fog_hides(Some(&clear), 1000.0) > fog_hides(Some(&hall), 1000.0) * 5.0);
        assert_eq!(hall.far_ft, clear.far_ft);
        let backed = fog_volume(0, ClearRange::default(), VolumeOptions { backdrop: true, ..Default::default() }).unwrap();
        near(std::f64::consts::LN_2 / backed.density_per_ft, 7000.0 * CLEAR_HALF * CLEAR_BACKDROP_THIN, 1e-6);
        assert_eq!(backed.fade_start_ft, 7000.0 * CLEAR_BACKDROP_FADE);
        assert_eq!(fog_hides(Some(&backed), 7000.0), 1.0);
        assert!(fog_hides(Some(&backed), 2500.0) < fog_hides(Some(&clear), 2500.0));
        let fb = fog_volume(2, ClearRange::default(), VolumeOptions { backdrop: true, ..Default::default() }).unwrap();
        assert_eq!(fb.density_per_ft, vol(2).density_per_ft);
        assert!(clear.scale_height_ft >= 1000.0 && vol(1).scale_height_ft >= 1000.0);
    }

    #[test]
    fn a_tracks_backdrop_its_foot_in_the_haze_the_rest_behind_the_weathers_fog_or_haze() {
        let clear = vol(0);
        const { assert!(BACKDROP_DISTANCE_FT > 8192.0) };
        assert_eq!(backdrop_hides(Some(&clear), 0.0, 0), 1.0);
        assert_eq!(backdrop_hides(Some(&clear), -0.1, 0), 1.0);
        for w in [6, 7, 8] {
            let v = fog_volume(w, ClearRange::default(), VolumeOptions::default());
            assert_eq!(backdrop_hides(v.as_ref(), BACKDROP_FOOT * 1.01, w), 0.0);
        }
        for w in [2, 3, 4, 5] {
            assert!(backdrop_hides(Some(&vol(w)), 0.05, w) > 0.99, "weather {w}");
        }
        assert!(backdrop_hides(Some(&vol(2)), 0.5, 2) < 0.7 && backdrop_hides(Some(&vol(5)), 0.5, 5) > 0.85);
        assert_eq!(backdrop_hides(None, 0.1, 0), 0.0);
        for w in [0, 1] {
            let thin = fog_volume(w, ClearRange::default(), VolumeOptions { backdrop: true, ..Default::default() }).unwrap();
            let seen = backdrop_hides(Some(&thin), 0.06, w);
            assert!(seen > 0.3 && seen < 0.55, "weather {w}: {seen}");
            assert!(1.0 - (-thin.density_per_ft * 6500.0).exp() < backdrop_hides(Some(&thin), 0.03, w));
            assert!(backdrop_hides(Some(&thin), 0.3, w) < seen);
        }
        let backed = fog_volume(0, ClearRange::default(), VolumeOptions { backdrop: true, ..Default::default() }).unwrap();
        assert!(backed.dissolve && !clear.dissolve);
        assert_eq!(backdrop_hides(Some(&backed), -0.05, 0), backdrop_hides(Some(&backed), 0.0, 0));
        assert!(backdrop_hides(Some(&backed), 0.0, 0) < 0.6);
        let d = |w| backdrop_dark(w).unwrap();
        assert!(d(6) > 0.4 && d(6) < d(7) && d(7) < 1.0);
        assert_eq!(d(8), 1.0);
        for w in 0..=5 {
            assert_eq!(backdrop_dark(w), None);
        }
    }

    #[test]
    fn fog_hides_more_the_further_off_never_less_it_lies_low_and_the_haze_is_deep() {
        for w in 0..=5 {
            let v = vol(w);
            let mut last = 0.0;
            let mut d = 0.0;
            while d <= v.far_ft * 1.2 {
                let h = fog_hides(Some(&v), d);
                assert!(h >= last - 1e-12 && h <= 1.0, "weather {w} at {d}");
                last = h;
                d += v.far_ft / 60.0;
            }
            assert!(v.drift >= 0.0 && v.drift <= 1.0 && v.sky_depth > 0.0 && v.glow >= 0.0);
        }
        let (foggy, dense) = (vol(2), vol(3));
        let at = |v: &FogVolume, h: f64| fog_at_height(Some(v), h);
        assert!(at(&foggy, 0.0) >= 1.0 && at(&foggy, 0.0) < 1.1);
        near(at(&foggy, foggy.deck_ft), 1.0 + FOG_TOP.cap, 1e-9);
        assert!(at(&foggy, 100.0) > 0.05 && at(&foggy, 100.0) < 0.2);
        assert!(at(&foggy, 200.0) < 0.025);
        assert!(at(&dense, 300.0) > 0.5);
        assert!(dense.sky_depth > foggy.sky_depth);
        assert!(vol(5).scale_height_ft >= 400.0 && vol(4).scale_height_ft > vol(5).scale_height_ft);
        assert_eq!(fog_at_height(None, 0.0), 0.0);
    }

    #[test]
    fn a_line_of_sight_passes_all_of_the_fog_under_the_top_and_less_above() {
        let s = FogShape::no_top(40.0);
        assert_eq!(fog_column(-10.0, 0.0, 100.0, &s), 100.0);
        near(fog_column(20.0, 0.0, 100.0, &s), 100.0 * (-0.5f64).exp(), 1e-9);
        for (over, climb) in [(-30.0f64, 0.4f64), (10.0, 0.2), (60.0, -0.5), (-5.0, -0.1)] {
            let mut sum = 0.0;
            let mut d = 0.005;
            while d < 200.0 {
                sum += 0.01 * (-(over + climb * d).max(0.0) / 40.0f64).exp();
                d += 0.01;
            }
            near(fog_column(over, climb, 200.0, &s), sum, 1e-3);
            near(fog_column(over, climb, 200.0, &s), fog_column(over + climb * 200.0, -climb, 200.0, &s), 1e-9);
        }
    }

    #[test]
    fn foggy_has_a_top_as_a_cloud_has() {
        let foggy = vol(2);
        assert_eq!(foggy.shape.cap, FOG_TOP.cap);
        let s40 = FogShape { scale_height_ft: 40.0, ..foggy.shape };
        assert!(fog_profile(-1.0, &s40) > 2.0 && fog_profile(-45.0, &s40) < 1.1);
        assert!(fog_profile(20.0, &s40) < 0.4 * fog_profile(0.0, &s40));
        near(fog_profile(400.0, &s40) / fog_profile(440.0, &s40), std::f64::consts::E, 1e-6);
        assert!(foggy.billow_ft >= 20.0 && foggy.billow_ft <= 50.0 && foggy.billow_size_ft > 100.0 && foggy.billow_size_ft < 600.0);
        for w in [0, 1, 3, 4, 5] {
            let v = vol(w);
            assert_eq!(v.billow_ft, 0.0);
            near(fog_profile(100.0, &v.shape), (-100.0 / v.scale_height_ft).exp(), 1e-12);
            assert_eq!(fog_profile(-10.0, &v.shape), 1.0);
            assert_eq!(v.lit, 0.0);
        }
        for (over, climb) in [(-30.0, 0.4), (10.0, 0.2), (60.0, -0.5), (-5.0, -0.1), (-60.0, 0.05)] {
            let mut sum = 0.0;
            let mut d = 0.005;
            while d < 200.0 {
                sum += 0.01 * fog_profile(over + climb * d, &s40);
                d += 0.01;
            }
            near(fog_column(over, climb, 200.0, &s40), sum, 2e-3);
            near(fog_column(over, climb, 200.0, &s40), fog_column(over + climb * 200.0, -climb, 200.0, &s40), 1e-9);
        }
    }

    #[test]
    fn foggys_top_is_lit_by_the_day() {
        let foggy = vol(2);
        let lit = fog_top_lit(foggy.lit, 0.6);
        assert!(lit > 0.5 && lit < FOG_TOP.lit);
        assert!(fog_top_lit(foggy.lit, 1.0) > lit && fog_top_lit(foggy.lit, 0.0) > 0.0);
        assert_eq!(fog_top_lit(vol(3).lit, 0.6), 0.0);
        let l = FOG_TOP.light_ft;
        near(fog_light(10.0, lit, l), 1.0 + lit, 1e-12);
        near(fog_light(0.0, lit, l), 1.0 + lit, 1e-12);
        assert!(fog_light(-20.0, lit, l) < 1.0 + lit && fog_light(-20.0, lit, l) > 1.0);
        assert!(fog_light(-200.0, lit, l) < 1.01);
    }

    #[test]
    fn the_banks_slices_are_shortest_near_the_eye() {
        assert_eq!(FOG_BANKS.slices, 5);
        assert_eq!(FOG_BANKS.lite_slices, 2);
        let reach = vol(2).reach_ft;
        assert_eq!(reach, 800.0);
        let ends: Vec<f64> = (0..5).map(|i| fog_slice_end(i, 5, reach)).collect();
        near(ends[0], reach / 25.0, 1e-9);
        near(ends[1], reach * 4.0 / 25.0, 1e-9);
        assert_eq!(ends[4], reach);
        for i in 1..5 {
            let before = if i >= 2 { ends[i - 2] } else { 0.0 };
            assert!(ends[i] - ends[i - 1] > ends[i - 1] - before);
        }
        assert!(ends[0] > 25.0 && ends[0] < 100.0 && ends[1] > 100.0);
        assert_eq!(fog_slice_end(1, 2, reach), reach);
        const { assert!(FOG_BANKS.broad_ft > FOG_BANKS.mid_ft * 2.0 && FOG_BANKS.mid_ft >= 1000.0 && FOG_BANKS.mid_blur >= 1.0) };
        for w in 0..=5 {
            assert!(vol(w).wind_ft_per_s > 0.0 && vol(w).wind_ft_per_s <= 10.0);
        }
        const { assert!(FOG_BANKS.top_swell > 0.0 && FOG_BANKS.top_swell < 1.0) };
    }

    #[test]
    fn a_line_passes_whole_the_slices_that_end_before_it_does() {
        for slices in [5, 2] {
            for reach in [800.0, 1024.0, 2600.0] {
                for k in 0..=400 {
                    let dist = k as f64 / 400.0 * reach * 1.3;
                    let mut whole = 0;
                    for i in 0..slices {
                        if fog_slice_end(i, slices, reach) <= dist * (1.0 + 1e-12) {
                            whole = i + 1;
                        }
                    }
                    assert_eq!(fog_slices_whole(dist, slices, reach), whole, "{slices} slices to {reach} ft, a line {dist} ft");
                }
            }
        }
        assert_eq!(fog_slices_whole(0.0, 5, 800.0), 0);
        assert_eq!(fog_slices_whole(100.0, 5, 0.0), 0);
    }

    #[test]
    fn a_bank_thins_the_fog_or_thickens_it_and_is_even_on_the_whole() {
        let (foggy, clear) = (vol(2).drift, vol(0).drift);
        near(fog_bank(0.5, foggy), 1.0, 1e-12);
        assert_eq!(fog_bank(0.2, foggy), (1.0 - foggy * FOG_BANKS.reach).max(0.0));
        near(fog_bank(0.8, foggy), 1.0 + foggy * FOG_BANKS.reach, 1e-12);
        assert_eq!(fog_bank(0.2, 1.0), 0.0);
        assert_eq!(fog_bank(0.8, 1.0), 2.0);
        assert!(fog_bank(0.2, foggy) < 0.5 && fog_bank(0.8, foggy) > 1.5);
        assert!(fog_bank(0.2, clear) > 0.7 && fog_bank(0.8, clear) < 1.3);
        for n in [0.38, 0.42, 0.47] {
            near(fog_bank(n, foggy) + fog_bank(1.0 - n, foggy), 2.0, 1e-12);
        }
        for k in 0..=20 {
            let n = k as f64 * 0.05;
            assert!(fog_bank(n, 1.0) >= 0.0);
            assert_eq!(fog_bank(n, 0.0), 1.0);
        }
        for w in [0, 1, 3, 4, 5] {
            assert!(vol(w).drift > 0.0 && vol(w).drift < foggy);
        }
        assert_eq!(FOG_BANKS.shade, 0.12);
    }

    #[test]
    fn rain_and_snow_fall_as_fields() {
        assert_eq!(precipitation_of(4), Some(&RAIN));
        assert_eq!(precipitation_of(5), Some(&SNOW));
        for w in [0, 1, 2, 3, 6, 7, 8, 99] {
            assert_eq!(precipitation_of(w), None);
        }
        assert_eq!(RAIN.fall_ft_per_s, 70.0);
        assert_eq!(RAIN.wind_ft_per_s[0], 12.0);
        assert_eq!(SNOW.fall_ft_per_s, 9.0);
        for k in [RAIN, SNOW] {
            assert!(k.far.box_ft > k.near.box_ft * 2.0 && k.far.size_ft > k.near.size_ft && k.far.opacity < k.near.opacity);
            assert!(k.near.count >= 5000 && k.near.count + k.far.count <= 20000);
        }
        const { assert!(RAIN.near.length_ft > 1.0 && RAIN.splashes > 0) };
        let b = billow_noise();
        assert_eq!(b.len(), 256 * 256 * 4);
        let mean = b.chunks(4).map(|p| p[0] as f64).sum::<f64>() / (256.0 * 256.0) / 255.0;
        assert!((mean - 0.5).abs() < 0.02, "the billows' mean is a half: {mean}");
        assert_eq!(SNOW.near.length_ft, 0.0);
        assert_eq!(SNOW.splashes, 0);
    }

    #[test]
    fn the_slider_thins_the_fog_by_its_share_and_keeps_where_the_picture_fades_out() {
        assert_eq!(FOG_AMOUNTS[0], 0.0);
        assert!(FOG_AMOUNTS.windows(2).all(|w| w[1] > w[0]));
        assert_eq!(FOG_AMOUNTS[3], 1.0);
        for w in [0, 2, 3, 4, 5] {
            let max = vol(w);
            let some = fog_volume(w, ClearRange::default(), VolumeOptions { amount: FOG_AMOUNTS[2], ..Default::default() }).unwrap();
            assert!((some.density_per_ft - max.density_per_ft * FOG_AMOUNTS[2]).abs() < 1e-12);
            assert!(some.sky_depth < max.sky_depth);
            assert_eq!(some.far_ft, max.far_ft);
        }
    }
}
