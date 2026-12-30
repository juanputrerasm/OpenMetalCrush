//! The realistic sky and its clouds (docs/SKY.md): OpenMetalCrush's own, not in OpenMTM2. With "Realistic sky" on, the
//! game's painted dome gives way to a sky worked out from the sun and the air, and the weather puts clouds in it that
//! the renderer marches through (omc-render `real_sky`): a few fair-weather heaps on a clear day and at Dusk, broken
//! cloud when Cloudy, a low grey deck in the fogs, Rain and Snow, thin cloud in the moonlight at Night.
//!
//! What is here is the renderer's input and nothing of the game's: each weather's air and cloud layer, the quality
//! levels, and the same sky the shader works out (sky_model.wgsl `air`), summed on the CPU for the light the clouds take
//! from the sky and the colours the Natural light rig and Glossy paint read in place of the painted sky's.
//!
//! Units: feet, seconds, radians, as everywhere. The air itself (`air_radiance`) is summed in kilometres, as its
//! scattering is tabulated, and gives a colour.

use crate::settings::Settings;
use crate::weather::WEATHER_COUNT;

/// The "Cloud quality" steps (Options, Display): none, then three qualities.
pub const CLOUD_QUALITY_NAMES: [&str; 4] = ["Off", "Low", "Medium", "High"];
/// The step Options starts at, and an unknown stored step is read as.
pub const DEFAULT_CLOUD_QUALITY: u32 = 2;

/// How the clouds are marched at a quality: the picture's shrink (each way, against the scene's), the steps along a
/// line of sight and toward the sun, whether the fine noise erodes their edges, and the steps of the sky's round picture
/// that the water, the puddles and the paint mirror.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudQuality {
    pub shrink: u32,
    pub steps: u32,
    pub light_steps: u32,
    pub detail: bool,
    pub mirror_steps: u32,
}

/// Low, Medium and High.
pub const CLOUD_QUALITIES: [CloudQuality; 3] = [
    CloudQuality { shrink: 4, steps: 40, light_steps: 4, detail: false, mirror_steps: 16 },
    CloudQuality { shrink: 2, steps: 56, light_steps: 5, detail: true, mirror_steps: 24 },
    CloudQuality { shrink: 2, steps: 96, light_steps: 7, detail: true, mirror_steps: 32 },
];

/// The clouds' step the settings ask for: 0 (none) without Realistic sky.
pub fn cloud_level(settings: &Settings) -> u32 {
    if !settings.realistic_sky {
        return 0;
    }
    if (settings.cloud_quality as usize) < CLOUD_QUALITY_NAMES.len() {
        settings.cloud_quality
    } else {
        DEFAULT_CLOUD_QUALITY
    }
}

/// The quality the clouds are marched at for a step, None for none.
pub fn cloud_quality(level: u32) -> Option<CloudQuality> {
    CLOUD_QUALITIES.get((level as usize).checked_sub(1)?).copied()
}

/// "Cloud cover" and "Cloud size" where Options starts them (percent), and their ranges.
pub const DEFAULT_CLOUD_COVER: u32 = 40;
pub const DEFAULT_CLOUD_SIZE: u32 = 200;
pub const CLOUD_SIZE_RANGE: (u32, u32) = (50, 400);

/// How the clouds of a race are shaped against the weather's own layer: the share of the sky its heaps cover (None,
/// the weather's own), and how big they are against the weather's (1 its own).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudShape {
    pub cover: Option<f64>,
    pub size: f64,
}

impl Default for CloudShape {
    fn default() -> CloudShape {
        CloudShape { cover: None, size: 1.0 }
    }
}

/// The clouds' options as the renderer takes them: "Random clouds", "Cloud cover" and "Cloud size" (percent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloudOptions {
    pub random: bool,
    pub cover: u32,
    pub size: u32,
}

impl Default for CloudOptions {
    fn default() -> CloudOptions {
        CloudOptions { random: true, cover: DEFAULT_CLOUD_COVER, size: DEFAULT_CLOUD_SIZE }
    }
}

impl CloudOptions {
    pub fn of(settings: &Settings) -> CloudOptions {
        CloudOptions { random: settings.random_clouds, cover: settings.cloud_cover, size: settings.cloud_size }
    }
}

/// A race's cloud shape in `weather` (user, 2026-12-17): with "Random clouds", from `roll` (two numbers from 0 to 1,
/// new each race), a cover anywhere from a few heaps to most of the sky about the weather's own, and heaps from the
/// weather's size to three times it, more often big than small; else "Cloud cover" and "Cloud size".
pub fn cloud_shape(options: CloudOptions, weather: i32, roll: [f64; 2]) -> CloudShape {
    if options.random {
        let own = sky_look(weather).clouds.coverage;
        let (low, high) = ((own * 0.3).max(0.04), (own * 2.5 + 0.1).min(0.92));
        let r = roll.map(|v| v.clamp(0.0, 1.0));
        CloudShape { cover: Some(low + (high - low) * r[0]), size: 1.0 + 2.0 * r[1].powf(0.7) }
    } else {
        let (lo, hi) = CLOUD_SIZE_RANGE;
        CloudShape { cover: Some(options.cover.min(100) as f64 / 100.0), size: options.size.clamp(lo, hi) as f64 / 100.0 }
    }
}

impl CloudLayer {
    /// The layer shaped by a race's `shape`: the heaps' cover and size; a deck (the fogs', Rain's, Snow's, Pitch
    /// Black's, `sheet` over a half) keeps its whole cover, as those weathers are a grey sky.
    pub fn shaped(&self, shape: CloudShape) -> CloudLayer {
        let coverage = match shape.cover {
            Some(c) if self.sheet < 0.5 => c.clamp(0.0, 1.0),
            _ => self.coverage,
        };
        CloudLayer { coverage, size_ft: self.size_ft * shape.size.max(0.1), ..*self }
    }
}

/// One weather's cloud layer: where it lies over the ground (feet), how much of the sky it covers, how much a deck it is
/// rather than heaps, how thick it is (light lost a foot at full density), how big its heaps are across, how much the
/// fine noise eats its edges, the wind that carries it, how much of the sky's light reaches into it, and how dark its
/// underside is (a storm's).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudLayer {
    pub base_ft: f64,
    pub top_ft: f64,
    pub coverage: f64,
    pub sheet: f64,
    pub density_per_ft: f64,
    pub size_ft: f64,
    pub erosion: f64,
    pub wind_ft_per_s: f64,
    pub ambient: f64,
    pub dark: f64,
}

#[allow(clippy::too_many_arguments)]
const fn layer(base_ft: f64, top_ft: f64, coverage: f64, sheet: f64, density_per_ft: f64, size_ft: f64, erosion: f64, wind_ft_per_s: f64, ambient: f64, dark: f64) -> CloudLayer {
    CloudLayer { base_ft, top_ft, coverage, sheet, density_per_ft, size_ft, erosion, wind_ft_per_s, ambient, dark }
}

/// Each weather's air: how hazy (the aerosols' share against a clear day's), how bright the sky is drawn (an exposure,
/// as an eye or a camera takes the light it is given), how much of the stars shows, and the light from the moon in
/// place of the sun (Night).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Air {
    pub haze: f64,
    pub exposure: f64,
    pub stars: f64,
    pub moon: bool,
    /// How far off the land and the clouds are faded into the sky's colour by half, feet.
    pub distance_half_ft: f64,
    /// The sky's own sun height over the horizon, degrees, where it is not the lights' (`sky_sun`).
    pub sun_height_deg: Option<f64>,
}

const fn air(haze: f64, exposure: f64, stars: f64, moon: bool, distance_half_ft: f64) -> Air {
    Air { haze, exposure, stars, moon, distance_half_ft, sun_height_deg: None }
}

/// Dusk's sky has the sun on the horizon, so that, as the game's painted Dusk is, the sky is the sunset's orange and
/// pink, mauve overhead, with the clouds lit orange from low down. The lights keep OpenMTM2's 11 degrees (lighting
/// `sun_direction`): a sun that low would leave the land in the dark.
const DUSK_SUN_DEG: f64 = 0.5;

/// The way to the sun the sky is drawn for: the lights' (`to_sun`, y up), or that bearing at the weather's own sky's
/// sun height (Dusk's).
pub fn sky_sun(weather: i32, to_sun: [f64; 3]) -> [f64; 3] {
    let unit = normalize(to_sun);
    let Some(deg) = sky_look(weather).air.sun_height_deg else { return unit };
    let flat = unit[0].hypot(unit[2]);
    let (bx, bz) = if flat > 1e-4 { (unit[0] / flat, unit[2] / flat) } else { (1.0, 0.0) };
    let e = deg.to_radians();
    [bx * e.cos(), e.sin(), bz * e.cos()]
}

/// A weather's sky (`SKIES`): its air and its clouds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyLook {
    pub air: Air,
    pub clouds: CloudLayer,
}

/// Clear, Cloudy, Foggy, Dense Fog, Rain, Snow, Dusk, Night, Pitch Black. Clear has a few fair-weather cumulus high
/// up; Cloudy broken cumulus and stratocumulus; the fogs a low stratus deck over the fog; Rain a thick dark
/// nimbostratus; Snow a pale grey deck; Dusk broken altocumulus that the setting sun lights from below; Night a few thin
/// clouds in the moonlight; Pitch Black a deck that hides the stars and the moon.
pub const SKIES: [SkyLook; WEATHER_COUNT] = [
    SkyLook { air: air(1.6, 16.0, 0.0, false, 90_000.0), clouds: layer(4200.0, 7800.0, 0.16, 0.0, 0.016, 9000.0, 0.32, 22.0, 1.0, 0.0) },
    SkyLook { air: air(2.6, 16.0, 0.0, false, 60_000.0), clouds: layer(3200.0, 8000.0, 0.68, 0.3, 0.02, 11000.0, 0.28, 32.0, 0.9, 0.15) },
    SkyLook { air: air(7.0, 16.0, 0.0, false, 20_000.0), clouds: layer(1400.0, 3600.0, 0.9, 0.85, 0.02, 14000.0, 0.2, 10.0, 0.95, 0.2) },
    SkyLook { air: air(9.0, 16.0, 0.0, false, 14_000.0), clouds: layer(1000.0, 3200.0, 0.98, 1.0, 0.022, 16000.0, 0.15, 8.0, 0.95, 0.25) },
    SkyLook { air: air(6.0, 13.0, 0.0, false, 24_000.0), clouds: layer(1800.0, 9000.0, 0.97, 0.75, 0.03, 14000.0, 0.25, 45.0, 0.55, 0.6) },
    SkyLook { air: air(6.5, 17.0, 0.0, false, 22_000.0), clouds: layer(1800.0, 5600.0, 0.95, 0.9, 0.022, 15000.0, 0.2, 18.0, 1.0, 0.2) },
    SkyLook { air: Air { sun_height_deg: Some(DUSK_SUN_DEG), ..air(3.2, 40.0, 0.15, false, 70_000.0) }, clouds: layer(6500.0, 10000.0, 0.42, 0.4, 0.012, 10000.0, 0.4, 18.0, 0.85, 0.0) },
    SkyLook { air: air(1.0, 600_000.0, 1.0, true, 90_000.0), clouds: layer(4500.0, 7000.0, 0.18, 0.2, 0.012, 10000.0, 0.34, 16.0, 0.7, 0.0) },
    SkyLook { air: air(1.0, 60_000.0, 0.0, true, 90_000.0), clouds: layer(2400.0, 7000.0, 1.0, 1.0, 0.03, 16000.0, 0.2, 12.0, 0.4, 0.6) },
];

/// A weather's sky, a clear day's for an unknown weather.
pub fn sky_look(weather: i32) -> &'static SkyLook {
    if crate::weather::combined(weather) {
        static MIX: std::sync::OnceLock<[SkyLook; 24]> = std::sync::OnceLock::new();
        let mixes = MIX.get_or_init(|| std::array::from_fn(|i| {
            let mut sky = SKIES[[6, 6, 7, 8][i / 6]];
            if i < 6 { sky.air.sun_height_deg = Some(7.0); }
            if i % 6 != 0 && i / 6 != 3 { sky.clouds = SKIES[i % 6].clouds; }
            sky
        }));
        return &mixes[(weather - crate::weather::TimeOfDay::Sunrise.scene(0)) as usize];
    }
    SKIES.get(weather.max(0) as usize).unwrap_or(&SKIES[0])
}

/// The moon's light against the sun's (the night sky is the moon's, as bright as `Air::exposure` draws it).
pub const MOON_LIGHT: f64 = 2.5e-6;
/// The sun's and the moon's disc's half width, radians (the sun's 0.27 degrees drawn a little bigger so it reads on the
/// screen, the moon's as big again, as it looks near the horizon).
pub const SUN_RADIUS: f64 = 0.0075;
pub const MOON_RADIUS: f64 = 0.012;

// The air (sky_model.wgsl keeps the same numbers): a planet of 6360 km and air to 100 km over it; Rayleigh's scattering
// by the gas, a scale height of 8 km; Mie's by the aerosols (a clear day's), 1.2 km; ozone's absorption in a layer about
// 25 km up. Per kilometre.
pub const PLANET_KM: f64 = 6360.0;
pub const AIR_TOP_KM: f64 = 6460.0;
pub const RAYLEIGH_PER_KM: [f64; 3] = [5.802e-3, 13.558e-3, 33.1e-3];
pub const RAYLEIGH_HEIGHT_KM: f64 = 8.0;
pub const MIE_SCATTER_PER_KM: f64 = 3.996e-3;
pub const MIE_EXTINCTION_PER_KM: f64 = 4.44e-3;
pub const MIE_HEIGHT_KM: f64 = 1.2;
pub const MIE_G: f64 = 0.8;
pub const OZONE_PER_KM: [f64; 3] = [0.650e-3, 1.881e-3, 0.085e-3];
/// The eye's height over the sea the air is summed from, km: about 650 ft, wherever the track lies.
pub const EYE_KM: f64 = 0.2;
/// Light scattered more than once, as a share of the once-scattered (a clear sky is a little brighter and bluer
/// toward the horizon than single scattering gives).
pub const MULTIPLE: f64 = 0.35;

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f64; 3], k: f64) -> [f64; 3] {
    a.map(|v| v * k)
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalize(a: [f64; 3]) -> [f64; 3] {
    let l = dot(a, a).sqrt();
    if l > 0.0 {
        scale(a, 1.0 / l)
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// Where a line from `o` along `d` meets a sphere of radius `r` about the planet's centre (the origin): the near and
/// the far distance, None when it misses.
fn sphere(o: [f64; 3], d: [f64; 3], r: f64) -> Option<(f64, f64)> {
    let b = dot(o, d);
    let c = dot(o, o) - r * r;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let s = disc.sqrt();
    Some((-b - s, -b + s))
}

/// The gas, the aerosols and the ozone at `h` km up, each against its own density at the sea.
fn densities(h: f64) -> [f64; 3] {
    [(-h / RAYLEIGH_HEIGHT_KM).exp(), (-h / MIE_HEIGHT_KM).exp(), (1.0 - (h - 25.0).abs() / 15.0).max(0.0)]
}

fn extinction(d: [f64; 3], haze: f64) -> [f64; 3] {
    [0, 1, 2].map(|i| RAYLEIGH_PER_KM[i] * d[0] + MIE_EXTINCTION_PER_KM * haze * d[1] + OZONE_PER_KM[i] * d[2])
}

/// How much of the sunlight is left at `p` (km about the planet's centre) on its way from `to_sun`: none in the
/// planet's shadow.
pub fn transmittance(p: [f64; 3], to_sun: [f64; 3], haze: f64) -> [f64; 3] {
    if let Some((near, _)) = sphere(p, to_sun, PLANET_KM) {
        if near > 0.0 {
            return [0.0; 3];
        }
    }
    let Some((_, far)) = sphere(p, to_sun, AIR_TOP_KM) else { return [1.0; 3] };
    const STEPS: usize = 12;
    let dt = far / STEPS as f64;
    let mut depth = [0.0; 3];
    for i in 0..STEPS {
        let q = add(p, scale(to_sun, (i as f64 + 0.5) * dt));
        let h = dot(q, q).sqrt() - PLANET_KM;
        depth = add(depth, scale(extinction(densities(h), haze), dt));
    }
    depth.map(|v| (-v).exp())
}

fn rayleigh_phase(mu: f64) -> f64 {
    3.0 / (16.0 * std::f64::consts::PI) * (1.0 + mu * mu)
}

/// Cornette and Shanks' phase function for the aerosols.
fn mie_phase(mu: f64, g: f64) -> f64 {
    let g2 = g * g;
    3.0 / (8.0 * std::f64::consts::PI) * ((1.0 - g2) * (1.0 + mu * mu)) / ((2.0 + g2) * (1.0 + g2 - 2.0 * g * mu).powf(1.5))
}

/// The sky's light along `dir` (y up) with the sun along `to_sun`, for sunlight of 1 at the top of the air, linear
/// RGB: single scattering by the gas and the aerosols, summed along the line of sight, and the light scattered more
/// than once as a share of it (`MULTIPLE`). The shader's `air` (sky_model.wgsl) is the same sum.
pub fn air_radiance(dir: [f64; 3], to_sun: [f64; 3], haze: f64) -> [f64; 3] {
    let dir = normalize(dir);
    let to_sun = normalize(to_sun);
    let o = [0.0, PLANET_KM + EYE_KM, 0.0];
    let Some((_, top)) = sphere(o, dir, AIR_TOP_KM) else { return [0.0; 3] };
    let end = match sphere(o, dir, PLANET_KM) {
        Some((near, _)) if near > 0.0 => near,
        _ => top,
    };
    const STEPS: usize = 32;
    let mu = dot(dir, to_sun);
    let (pr, pm) = (rayleigh_phase(mu), mie_phase(mu, MIE_G));
    let mut seen = [1.0; 3];
    let mut sum = [0.0; 3];
    let mut t0 = 0.0;
    for i in 0..STEPS {
        // Steps lengthen with distance: the air near the eye is the thickest.
        let f = (i as f64 + 1.0) / STEPS as f64;
        let t1 = end * f * f;
        let dt = t1 - t0;
        let t = 0.5 * (t0 + t1);
        t0 = t1;
        let p = add(o, scale(dir, t));
        let h = dot(p, p).sqrt() - PLANET_KM;
        let d = densities(h);
        let sun = transmittance(p, to_sun, haze);
        let ext = extinction(d, haze);
        for k in 0..3 {
            let scatter = RAYLEIGH_PER_KM[k] * d[0] * pr + MIE_SCATTER_PER_KM * haze * d[1] * pm;
            let iso = (RAYLEIGH_PER_KM[k] * d[0] + MIE_SCATTER_PER_KM * haze * d[1]) / (4.0 * std::f64::consts::PI);
            let lit = sun[k] * (scatter + MULTIPLE * iso);
            let step = (-ext[k] * dt).exp();
            // The light the step adds, integrated over the step as it dims (Hillaire's energy-conserving step).
            sum[k] += seen[k] * lit * (1.0 - step) / ext[k].max(1e-9);
            seen[k] *= step;
        }
    }
    sum
}

/// How much of the sun's light reaches a point `height_ft` over the ground along `to_sun`: the colour of the light on the
/// clouds (white at noon, orange low down) and on the sun's own disc.
pub fn sunlight_at(height_ft: f64, to_sun: [f64; 3], haze: f64) -> [f64; 3] {
    let p = [0.0, PLANET_KM + EYE_KM + height_ft * 0.0003048, 0.0];
    transmittance(p, normalize(to_sun), haze)
}

/// The sky's colours for the lights and the paint (lighting `SkyTones`): overhead and at the horizon, as the sky is
/// drawn (exposed), each the mean of four bearings.
pub fn sky_tones(weather: i32, to_sun: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let look = sky_look(weather);
    let light = scale(sun_or_moon(look), look.air.exposure);
    let zenith = air_radiance([0.0, 1.0, 0.0], to_sun, look.air.haze);
    let mut horizon = [0.0; 3];
    for k in 0..4 {
        let a = k as f64 * std::f64::consts::FRAC_PI_2;
        horizon = add(horizon, scale(air_radiance([a.sin(), 0.05, -a.cos()], to_sun, look.air.haze), 0.25));
    }
    let tint = |c: [f64; 3]| [0, 1, 2].map(|i| c[i] * light[i]);
    (tint(zenith), tint(horizon))
}

/// The light from the sun or, at Night, the moon, at the top of the air.
pub fn sun_or_moon(look: &SkyLook) -> [f64; 3] {
    if look.air.moon {
        // Moonlight is sunlight off grey rock: a little redder than the sun's.
        [MOON_LIGHT * 1.05, MOON_LIGHT, MOON_LIGHT * 0.92]
    } else {
        [1.0; 3]
    }
}

/// The light the clouds take from the sky (`CloudLight`): from above (the sky's mean over the upper half), from below
/// (the ground's bounce of the sun and the sky), both as the sky is drawn; the sun's light where the clouds are, by the
/// air it came through (its `CLOUD_SUN` share); and the sky's colour at the horizon, where far clouds fade into it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudLight {
    pub above: [f64; 3],
    pub below: [f64; 3],
    pub sun: [f64; 3],
    pub horizon: [f64; 3],
}

/// The ground's share of the light it takes that it throws back up (a dry field's).
pub const GROUND_ALBEDO: f64 = 0.18;
/// The share of the sun's light (as the sky is drawn) a cloud is lit by. A sunlit cloud is some thirty times as bright
/// as the blue sky beside it; an eye and a camera take in both at once, so the clouds' light is brought down to stand
/// a little over the sky's instead of far past white.
pub const CLOUD_SUN: f64 = 0.09;

/// What the clouds of `weather` are lit by with the sun along `to_sun` (y up).
pub fn cloud_light(weather: i32, to_sun: [f64; 3]) -> CloudLight {
    let look = sky_look(weather);
    let to_sun = normalize(to_sun);
    let light = scale(sun_or_moon(look), look.air.exposure);
    let tint = |c: [f64; 3]| [0, 1, 2].map(|i| c[i] * light[i]);
    // The upper half's mean, from a few ways (cosine weighted: what a level face takes).
    let mut above = [0.0; 3];
    let mut weight = 0.0;
    for (elevation, n) in [(0.15f64, 6usize), (0.6, 6), (1.2, 3), (std::f64::consts::FRAC_PI_2, 1)] {
        for k in 0..n {
            let a = k as f64 / n as f64 * std::f64::consts::TAU;
            let w = elevation.sin().max(0.05);
            above = add(above, scale(air_radiance([a.sin() * elevation.cos(), elevation.sin(), -a.cos() * elevation.cos()], to_sun, look.air.haze), w));
            weight += w;
        }
    }
    above = scale(tint(above), 1.0 / weight);
    let base = look.clouds.base_ft;
    let sun = scale(tint(sunlight_at(base, to_sun, look.air.haze)), CLOUD_SUN);
    let height = to_sun[1].max(0.0);
    // The ground under the clouds, lit by the sun through them as much as they let it through on the whole, and the sky.
    let through = 1.0 - look.clouds.coverage * 0.85;
    let below = [0, 1, 2].map(|i| GROUND_ALBEDO * (sun[i] * height * through + above[i]) * (1.0 - look.clouds.dark * 0.6));
    let (_, horizon) = sky_tones(weather, to_sun);
    CloudLight { above, below, sun, horizon }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luma(c: [f64; 3]) -> f64 {
        0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    }

    #[test]
    fn the_steps_and_the_switch() {
        assert_eq!(cloud_level(&Settings::default()), 0);
        let on = Settings { realistic_sky: true, ..Default::default() };
        assert_eq!(cloud_level(&on), DEFAULT_CLOUD_QUALITY);
        assert_eq!(cloud_level(&Settings { cloud_quality: 0, ..on.clone() }), 0);
        assert_eq!(cloud_level(&Settings { cloud_quality: 3, ..on.clone() }), 3);
        assert_eq!(cloud_level(&Settings { cloud_quality: 9, ..on }), DEFAULT_CLOUD_QUALITY);
        assert_eq!(cloud_quality(0), None);
        assert_eq!(cloud_quality(1).map(|q| q.shrink), Some(4));
        assert!(cloud_quality(3).unwrap().steps > cloud_quality(2).unwrap().steps);
        assert_eq!(cloud_quality(4), None);
    }

    #[test]
    fn the_clouds_shape_by_the_options() {
        let fixed = Settings { random_clouds: false, cloud_cover: 75, cloud_size: 300, ..Default::default() };
        let s = cloud_shape(CloudOptions::of(&fixed), 0, [0.0, 0.0]);
        assert_eq!(s, CloudShape { cover: Some(0.75), size: 3.0 });
        let clear = SKIES[0].clouds.shaped(s);
        assert_eq!((clear.coverage, clear.size_ft), (0.75, SKIES[0].clouds.size_ft * 3.0));
        // Rain's deck keeps its cover, its heaps take the size.
        let rain = SKIES[4].clouds.shaped(s);
        assert_eq!(rain.coverage, SKIES[4].clouds.coverage);
        assert_eq!(rain.size_ft, SKIES[4].clouds.size_ft * 3.0);
        assert_eq!(SKIES[1].clouds.shaped(CloudShape::default()), SKIES[1].clouds);
        // Random: each roll inside its range, a clear day from a few heaps to more than half the sky.
        let random = CloudOptions::of(&Settings::default());
        assert!(random.random && random == CloudOptions::default());
        let few = cloud_shape(random, 0, [0.0, 0.0]);
        let most = cloud_shape(random, 0, [1.0, 1.0]);
        assert!(few.cover.unwrap() < 0.06 && most.cover.unwrap() > 0.45);
        assert_eq!((few.size, most.size), (1.0, 3.0));
        assert!(cloud_shape(random, 1, [1.0, 0.5]).cover.unwrap() <= 0.92);
    }

    #[test]
    fn each_weather_has_a_sky_and_an_unknown_one_is_clear() {
        assert_eq!(sky_look(99), &SKIES[0]);
        assert_eq!(sky_look(-1), &SKIES[0]);
        for s in SKIES {
            let c = s.clouds;
            assert!(c.top_ft > c.base_ft && c.base_ft > 500.0, "{c:?}");
            assert!((0.0..=1.0).contains(&c.coverage) && (0.0..=1.0).contains(&c.sheet));
        }
        // A few heaps on a clear day, broken cloud at Dusk, more when Cloudy, a whole deck in Rain.
        assert!(SKIES[0].clouds.coverage < 0.5 && SKIES[6].clouds.coverage < 0.5);
        assert!(SKIES[1].clouds.coverage > SKIES[0].clouds.coverage);
        assert!(SKIES[4].clouds.coverage > 0.9 && SKIES[4].clouds.dark > SKIES[0].clouds.dark);
        assert!(SKIES[7].air.moon && SKIES[7].air.stars > 0.5 && !SKIES[0].air.moon);
    }

    /// A clear day's sky is blue overhead and paler toward the horizon, and as bright as the game's own painted skies
    /// (lighting `DEFAULT_TONES`: 0.22, 0.4, 0.62 overhead).
    #[test]
    fn a_clear_day_is_blue_overhead_and_paler_at_the_horizon() {
        let sun = normalize([0.5, 0.8, 0.3]);
        let (zenith, horizon) = sky_tones(0, sun);
        assert!(zenith[2] > zenith[1] && zenith[1] > zenith[0], "{zenith:?}");
        assert!(horizon[0] / horizon[2] > zenith[0] / zenith[2], "{horizon:?} {zenith:?}");
        assert!(luma(horizon) > luma(zenith));
        assert!((0.15..0.7).contains(&luma(zenith)), "{zenith:?}");
        assert!((0.3..1.0).contains(&luma(horizon)), "{horizon:?}");
    }

    /// Low down the sun's light is orange: the air takes the blue out of it.
    #[test]
    fn the_low_sun_is_orange_and_the_noon_sun_white() {
        let noon = sunlight_at(0.0, [0.0, 1.0, 0.0], 1.0);
        let low = sunlight_at(0.0, normalize([1.0, 0.03, 0.0]), 3.0);
        assert!(noon[2] / noon[0] > 0.8, "{noon:?}");
        assert!(low[2] / low[0] < 0.3, "{low:?}");
        assert_eq!(sunlight_at(0.0, [0.0, -1.0, 0.0], 1.0), [0.0; 3]);
    }

    #[test]
    fn the_sky_toward_the_sun_at_dusk_is_warmer_than_away_from_it() {
        let sun = normalize([1.0, (11.0f64).to_radians().tan(), 0.0]);
        let toward = air_radiance([1.0, 0.05, 0.0], sun, sky_look(6).air.haze);
        let away = air_radiance([-1.0, 0.05, 0.0], sun, sky_look(6).air.haze);
        assert!(toward[0] / toward[2] > away[0] / away[2], "{toward:?} {away:?}");
        assert!(luma(toward) > luma(away));
    }

    /// Prints each weather's tones and the clouds' light (`cargo test -p omc-rules sky -- --nocapture`), to set the
    /// exposures by.
    #[test]
    fn print_the_skies() {
        let sun = normalize([0.5, 0.8, 0.3]);
        for w in 0..WEATHER_COUNT as i32 {
            let to = sky_sun(w, if w == 6 { normalize([1.0, (11.0f64).to_radians().tan(), 0.0]) } else { sun });
            let (z, h) = sky_tones(w, to);
            let l = cloud_light(w, to);
            println!("{w}: zenith {:.3?} horizon {:.3?} above {:.3?} below {:.3?} sun {:.3?}", z, h, l.above, l.below, l.sun);
        }
    }

    /// The night sky (the moon's) is dark, but the clouds in it are not black, and the sky's light from above outweighs
    /// the ground's from below.
    #[test]
    fn the_clouds_light_by_weather() {
        let up = normalize([0.3, 0.7, 0.2]);
        for w in 0..WEATHER_COUNT as i32 {
            let l = cloud_light(w, up);
            assert!(luma(l.above) > luma(l.below), "{w}: {l:?}");
            assert!(l.above.iter().all(|v| v.is_finite() && *v >= 0.0));
        }
        let night = sky_tones(7, up);
        assert!(luma(night.0) < 0.1, "{night:?}");
        assert!(luma(cloud_light(7, up).above) > 0.0);
    }

    /// Dusk's sky has its sun on the horizon at the lights' bearing, whatever their height, and is the sunset's: orange
    /// round the horizon, mauve overhead, the clouds' sunlight orange. The other weathers' skies have the lights' sun.
    #[test]
    fn dusk_is_the_sunsets_orange_and_pink() {
        let lights = normalize([1.0, (11.0f64).to_radians().tan(), 0.3]);
        let sun = sky_sun(6, lights);
        assert!((sun[1].asin().to_degrees() - DUSK_SUN_DEG).abs() < 1e-9, "{sun:?}");
        assert!((sun[2] / sun[0] - 0.3).abs() < 1e-9, "the bearing kept: {sun:?}");
        assert!(sky_sun(0, lights).iter().zip(lights).all(|(a, b)| (a - b).abs() < 1e-12));
        let (zenith, horizon) = sky_tones(6, sun);
        assert!(horizon[0] > 2.0 * horizon[1] && horizon[1] > horizon[2], "{horizon:?}");
        assert!(zenith[2] > zenith[1] && zenith[0] > 0.7 * zenith[2], "mauve: {zenith:?}");
        let side = air_radiance([-0.3, 0.05, 1.0], sun, sky_look(6).air.haze);
        assert!(side[0] > 2.0 * side[2], "orange away from the sun too: {side:?}");
        let light = cloud_light(6, sun);
        assert!(light.sun[0] > 3.0 * light.sun[1] && light.sun[1] > light.sun[2], "{light:?}");
    }
}
