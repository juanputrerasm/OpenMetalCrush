//! The light by weather for "Natural light" (docs/VISUALS.md, "Light"), the paint's and the lens's numbers. Ports
//! OpenMTM2 `src/game/lighting.js`.
//!
//! The game lit its models with one white sun and a white ambient term, and its ground not at all. What is here is the
//! port's: a sun with the colour of its hour, the sky's light from above and the ground's from below, each in the
//! colours of the level's own sky and ground, and a curve that rolls bright light off instead of clipping it. The
//! game's own facts are kept: the level's sun direction, each weather's sky art, and how dark each weather is drawn
//! (`weather`). Colours are linear RGB, 0 to 1.

use crate::weather::weather_look;

/// One weather's lights (`RIGS`): the sun's colour and strength (three.js counts a directional light so that a face
/// square to it shows `strength / pi` of its colour), the sky's strength and how much of the sky art's colour it takes,
/// how much of the light on level ground comes back up off it, how dark a shadow is, and where the port puts the sun
/// instead of the level's own height (Dusk).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rig {
    sun: [f64; 3],
    sun_strength: f64,
    sky_strength: f64,
    tint: f64,
    bounce: f64,
    shadow: f64,
    elevation_deg: Option<f64>,
}

const fn rig(sun: [f64; 3], sun_strength: f64, sky_strength: f64, tint: f64, bounce: f64, shadow: f64) -> Rig {
    Rig { sun, sun_strength, sky_strength, tint, bounce, shadow, elevation_deg: None }
}

const RIGS: [Rig; 9] = [
    rig([1.0, 0.94, 0.82], 3.7, 0.95, 0.7, 0.34, 1.0),
    rig([1.0, 0.97, 0.92], 1.7, 1.45, 0.35, 0.3, 0.62),
    rig([1.0, 0.97, 0.9], 1.15, 1.6, 0.2, 0.28, 0.4),
    rig([1.0, 0.97, 0.92], 0.6, 1.7, 0.15, 0.26, 0.22),
    rig([0.82, 0.88, 1.0], 0.5, 1.05, 0.45, 0.2, 0.3),
    rig([1.0, 0.98, 0.95], 0.95, 1.7, 0.25, 0.5, 0.4),
    Rig { elevation_deg: Some(11.0), ..rig([1.0, 0.5, 0.2], 2.9, 0.62, 0.85, 0.3, 1.0) },
    rig([0.5, 0.64, 1.0], 0.85, 0.2, 0.8, 0.25, 0.9),
    rig([0.5, 0.64, 1.0], 0.0, 0.055, 0.5, 0.2, 0.0),
];

/// A stadium has a roof and no sky: its floodlights light it whatever the weather (`FLOODLIT`).
const FLOODLIT: Rig = rig([1.0, 0.98, 0.94], 1.9, 1.75, 0.0, 0.3, 0.55);

fn rig_for(weather: i32, indoor: bool) -> Rig {
    if indoor {
        FLOODLIT
    } else {
        let mut rig = *RIGS.get(crate::weather::lighting_preset(weather).max(0) as usize).unwrap_or(&RIGS[0]);
        if crate::weather::combined(weather) {
            let cloud = RIGS[crate::weather::condition(weather) as usize];
            rig.sun_strength *= cloud.sun_strength / RIGS[0].sun_strength;
            rig.sky_strength *= weather_look(crate::weather::condition(weather)).light;
            rig.shadow *= cloud.shadow;
            if crate::weather::sunrise(weather) {
                rig.sun = [1.0, 0.69, 0.47];
                rig.elevation_deg = Some(7.0);
            }
        }
        rig
    }
}

/// The sky art's colours overhead and at the horizon (`skyTones`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyTones {
    pub zenith: [f64; 3],
    pub horizon: [f64; 3],
}

/// The sky's colours when the level has no sky art to take them from (a stadium): a clear day's (`DEFAULT_TONES`).
pub const DEFAULT_TONES: SkyTones = SkyTones { zenith: [0.22, 0.4, 0.62], horizon: [0.55, 0.7, 0.84] };
/// The ground's colour when there is no ground art to take it from (`DEFAULT_GROUND`).
pub const DEFAULT_GROUND: [f64; 3] = [0.2, 0.16, 0.12];

fn to_linear(byte: u8) -> f64 {
    let c = byte as f64 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luma(c: [f64; 3]) -> f64 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// The mean colour of rows `from` to `to` (shares of the height) of an RGBA image, linear (`meanOfRows`).
fn mean_of_rows(rgba: &[u8], width: u32, height: u32, from: f64, to: f64) -> [f64; 3] {
    let h = height as i64;
    let y0 = ((from * height as f64).floor() as i64).clamp(0, h - 1);
    let y1 = ((to * height as f64).ceil() as i64).min(h).max(y0 + 1);
    let mut sum = [0.0; 3];
    for y in y0..y1 {
        for x in 0..width as i64 {
            let o = ((y * width as i64 + x) * 4) as usize;
            for (k, s) in sum.iter_mut().enumerate() {
                *s += to_linear(rgba[o + k]);
            }
        }
    }
    let n = ((y1 - y0) * width as i64) as f64;
    sum.map(|s| s / n)
}

/// The sky art's colours overhead and at the horizon (`skyTones`): the dome reads the picture's top rows at 67.5
/// degrees and its bottom rows at the horizon, so the top quarter is the zenith and the bottom fifth the horizon.
/// `None` (or an empty picture) gives the default tones.
pub fn sky_tones(image: Option<(&[u8], u32, u32)>) -> SkyTones {
    match image {
        Some((rgba, w, h)) if w > 0 && h > 0 && rgba.len() >= (w * h * 4) as usize => {
            SkyTones { zenith: mean_of_rows(rgba, w, h, 0.0, 0.25), horizon: mean_of_rows(rgba, w, h, 0.8, 1.0) }
        }
        _ => DEFAULT_TONES,
    }
}

/// The mean colour of an RGBA image, linear: the ground art's, for the light the ground throws back (`meanTone`). A
/// large atlas is read every few texels.
pub fn mean_tone(rgba: Option<&[u8]>) -> [f64; 3] {
    let Some(rgba) = rgba.filter(|p| p.len() >= 4) else { return DEFAULT_GROUND };
    let step = (rgba.len() / 4 / 65536).max(1) * 4;
    let (mut sum, mut n) = ([0.0; 3], 0usize);
    let mut o = 0;
    while o + 2 < rgba.len() {
        for (k, s) in sum.iter_mut().enumerate() {
            *s += to_linear(rgba[o + k]);
        }
        n += 1;
        o += step;
    }
    sum.map(|s| s / n as f64)
}

/// The mean colour of each tile of the terrain's atlas (`tileTones`): `slots` tiles of `tile_side` texels, `padding`
/// round each, in rows; linear.
pub fn tile_tones(rgba: &[u8], width: u32, tile_side: u32, padding: u32, slots: usize) -> Vec<[f64; 3]> {
    let pitch = tile_side + padding * 2;
    let columns = ((width as f64 / pitch as f64).round() as u32).max(1);
    let step = (tile_side >> 4).max(1);
    (0..slots as u32)
        .map(|slot| {
            let (x0, y0) = ((slot % columns) * pitch + padding, (slot / columns) * pitch + padding);
            let (mut sum, mut n) = ([0.0; 3], 0usize);
            for y in (0..tile_side).step_by(step as usize) {
                for x in (0..tile_side).step_by(step as usize) {
                    let o = (((y0 + y) * width + x0 + x) * 4) as usize;
                    if o + 2 >= rgba.len() {
                        continue;
                    }
                    for (k, s) in sum.iter_mut().enumerate() {
                        *s += to_linear(rgba[o + k]);
                    }
                    n += 1;
                }
            }
            if n > 0 {
                sum.map(|s| s / n as f64)
            } else {
                DEFAULT_GROUND
            }
        })
        .collect()
}

/// A colour's hue at a luminance of 1, mixed with white (`hueOf`): `amount` 0 is white, 1 the hue itself. A colour
/// next to black has no hue to speak of and gives white.
fn hue_of(color: [f64; 3], amount: f64) -> [f64; 3] {
    let l = luma(color);
    let has = (l / 0.02).min(1.0);
    color.map(|c| 1.0 + (c / l.max(1e-4) - 1.0) * amount * has)
}

/// The way to the sun for a weather (`sunDirection`): the level's own (`to_sun`, y up), or that bearing at the
/// weather's own height above the horizon (Dusk). A sun straight overhead has no bearing and comes down toward +x.
pub fn sun_direction(weather: i32, to_sun: [f64; 3], indoor: bool) -> [f64; 3] {
    let r = rig_for(weather, indoor);
    let length = {
        let l = (to_sun[0] * to_sun[0] + to_sun[1] * to_sun[1] + to_sun[2] * to_sun[2]).sqrt();
        if l > 0.0 {
            l
        } else {
            1.0
        }
    };
    let unit = to_sun.map(|v| v / length);
    let Some(deg) = r.elevation_deg else { return unit };
    let flat = unit[0].hypot(unit[2]);
    let (bx, bz) = if flat > 1e-4 { (unit[0] / flat, unit[2] / flat) } else { (1.0, 0.0) };
    let e = deg.to_radians();
    [bx * e.cos(), e.sin(), bz * e.cos()]
}

/// Whether the sun is below the horizon (`sunBelowHorizon`): then it gives no direct light.
pub fn sun_below_horizon(to_sun: [f64; 3]) -> bool {
    to_sun[1].is_nan() || to_sun[1] <= 0.0
}

/// The scene a rig is made for (`lightRig`'s second argument).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigScene {
    pub zenith: [f64; 3],
    pub ground: [f64; 3],
    pub to_sun: [f64; 3],
    /// Lightning's extra light (0 when there is none).
    pub flash: f64,
    /// A stadium, lit by its floodlights.
    pub indoor: bool,
}

impl Default for RigScene {
    fn default() -> Self {
        RigScene { zenith: DEFAULT_TONES.zenith, ground: DEFAULT_GROUND, to_sun: [0.0, 1.0, 0.0], flash: 0.0, indoor: false }
    }
}

/// The lights for a weather (`lightRig`): the sun's colour and strength, the hemisphere light's sky and ground colours
/// at strength 1, and how dark the sun's shadows are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightRig {
    pub sun_color: [f64; 3],
    pub sun_strength: f64,
    pub sky: [f64; 3],
    pub ground: [f64; 3],
    pub shadow: f64,
}

pub fn light_rig(weather: i32, scene: &RigScene) -> LightRig {
    let look = weather_look(weather);
    let r = rig_for(weather, scene.indoor);
    // Lightning lifts everything for an instant, by the flash over the weather's own light.
    let lift = (look.light + scene.flash).min(3.0) / look.light;
    let way = sun_direction(weather, scene.to_sun, scene.indoor);
    let sun_strength = if sun_below_horizon(way) { 0.0 } else { r.sun_strength * lift };
    let sky = hue_of(scene.zenith, r.tint).map(|c| c * r.sky_strength * lift);
    // What level ground receives, which it throws back in its own colour.
    let height = way[1].max(0.0);
    let falling = [0, 1, 2].map(|i| r.sun[i] * sun_strength * height + sky[i]);
    LightRig {
        sun_color: r.sun,
        sun_strength,
        sky,
        ground: [0, 1, 2].map(|i| scene.ground[i] * falling[i] * r.bounce),
        // A flash is the sky's own light: for its instant the sun's shadows fade.
        shadow: r.shadow / lift,
    }
}

/// Up to the knee a colour is shown as it is; above it the brightest channel is eased toward 1 (`TONE_KNEE`).
pub const TONE_KNEE: f64 = 0.7;
/// How fast a colour pales as it nears white (`TONE_PALE`).
pub const TONE_PALE: f64 = 0.18;

/// The curve bright light is rolled off by (`toneCurve`), the same arithmetic as the shaders' (light.wgsl `tone`).
pub fn tone_curve(color: [f64; 3]) -> [f64; 3] {
    let peak = color[0].max(color[1]).max(color[2]);
    if peak <= TONE_KNEE {
        return color;
    }
    let room = 1.0 - TONE_KNEE;
    let eased = 1.0 - room * room / (peak + room - TONE_KNEE);
    let pale = 1.0 - 1.0 / (TONE_PALE * (peak - eased) + 1.0);
    color.map(|c| {
        let scaled = c * eased / peak;
        scaled + (eased - scaled) * pale
    })
}

/// Where the sun's shadow cascades end with Natural light, feet from the eye; the last runs on to `SHADOW_FAR_FT`.
pub const SHADOW_CASCADE_ENDS_FT: [f64; 3] = [150.0, 560.0, 1900.0];
pub const SHADOW_FAR_FT: f64 = 6400.0;

/// The shade under a truck (render/contact-shade.js): darkest `SHADE_DARKEST` where the sun casts no shadow of its own,
/// gone from `SHADE_GONE_FT` (`contactShade`).
pub const SHADE_DARKEST: f64 = 0.5;
pub const SHADE_GONE_FT: f64 = 9.0;

pub fn contact_shade(clear_ft: f64, sun_shadow: f64) -> f64 {
    let near = (1.0 - clear_ft.max(0.0) / SHADE_GONE_FT).max(0.0);
    SHADE_DARKEST * (1.0 - 0.45 * sun_shadow.clamp(0.0, 1.0)) * near * near
}

/// Paint that shines (render/gloss.js, `PAINT`): the share of its surroundings paint mirrors seen square on and at a
/// glancing angle, how much more it shines wet, how far a face is taken toward a body's bulge, the bulge (half width,
/// height and length, feet), the broad glint's strength, and each part's shine against the body's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paint {
    pub face_on: f64,
    pub glancing: f64,
    pub wet: f64,
    pub round: f64,
    pub bulge: [f64; 3],
    pub broad_glint: f64,
    pub body: f64,
    pub tire: f64,
    pub gear: f64,
}

pub const PAINT: Paint = Paint { face_on: 0.04, glancing: 0.26, wet: 1.5, round: 0.5, bulge: [3.4, 3.0, 9.2], broad_glint: 0.03, body: 1.0, tire: 0.0, gear: 0.3 };

/// The lens (render/lens.js, `LENS`): light glows from `glow_from` (1 is the screen's white), in full from `glow_full`;
/// the corners are `corners` darker; nothing is kept brighter than `brightest`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lens {
    pub glow_from: f64,
    pub glow_full: f64,
    pub corners: f64,
    pub brightest: f64,
}

/// The glow starts above white (OpenMTM2: 0.95 to 1.5): white surfaces lit near full white, Zo0N Kitchen 2's floor and
/// counters, hazed the whole picture over (user, 2026-11-30; docs/OPENMTM2_BUGS.md, for OpenMTM2 to follow).
pub const LENS: Lens = Lens { glow_from: 1.2, glow_full: 2.0, corners: 0.16, brightest: 24.0 };

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather::WEATHER_LOOK;

    const R: f64 = std::f64::consts::FRAC_1_SQRT_2;
    /// The stock levels' sun: 45 degrees up, from -x.
    const TO_SUN: [f64; 3] = [-R, R, 0.0];

    fn at(weather: i32) -> LightRig {
        light_rig(weather, &RigScene { to_sun: TO_SUN, ..Default::default() })
    }

    fn near(a: f64, b: f64, e: f64) {
        assert!((a - b).abs() < e, "{a} is not {b}");
    }

    #[test]
    fn a_clear_day_is_strong_and_warm_and_level_ground_is_lit_as_painted() {
        let r = at(0);
        assert!(r.sun_color[0] > r.sun_color[1] && r.sun_color[1] > r.sun_color[2]);
        assert!(r.sky[2] > r.sky[1] && r.sky[1] > r.sky[0]);
        let level = (r.sun_strength * luma(r.sun_color) * TO_SUN[1] + luma(r.sky)) / std::f64::consts::PI;
        assert!(level > 0.95 && level < 1.2, "{level}");
        let shade = luma(r.sky) / std::f64::consts::PI / level;
        assert!(shade > 0.2 && shade < 0.34, "{shade}");
        assert_eq!(r.shadow, 1.0);
    }

    #[test]
    fn under_cloud_fog_rain_and_snow_the_sun_gives_way_to_the_sky() {
        let clear = at(0);
        for w in 1..=5 {
            let r = at(w);
            assert!(r.sun_strength < clear.sun_strength * 0.5);
            assert!(r.shadow < 0.7 && r.shadow > 0.1);
            assert!(luma(r.sky) > r.sun_strength * luma(r.sun_color) * TO_SUN[1]);
        }
        assert!(at(3).shadow < at(2).shadow);
        let total = |w: i32| {
            let r = at(w);
            r.sun_strength * luma(r.sun_color) * TO_SUN[1] + luma(r.sky)
        };
        for w in [0, 1, 2, 3, 5] {
            assert!(total(4) < total(w), "{w}");
        }
        let darkest = (0..=5).map(|w| WEATHER_LOOK[w].light).fold(f64::INFINITY, f64::min);
        assert_eq!(darkest, WEATHER_LOOK[4].light);
    }

    #[test]
    fn dusk_night_and_pitch_black() {
        let dusk = sun_direction(6, TO_SUN, false);
        near(dusk[1].asin().to_degrees(), 11.0, 1e-9);
        assert!(dusk[0] < 0.0 && dusk[2].abs() < 1e-12);
        near((dusk[0] * dusk[0] + dusk[1] * dusk[1] + dusk[2] * dusk[2]).sqrt(), 1.0, 1e-9);
        let r = at(6);
        assert!(r.sun_color[0] > r.sun_color[1] * 1.6 && r.sun_color[1] > r.sun_color[2] * 1.6);
        assert_eq!(r.shadow, 1.0);
        for w in [0, 1, 2, 3, 4, 5, 7, 8] {
            let d = sun_direction(w, TO_SUN, false);
            for k in 0..3 {
                near(d[k], TO_SUN[k], 1e-12);
            }
        }
        near(sun_direction(6, [0.0, 1.0, 0.0], false)[1], 11f64.to_radians().sin(), 1e-12);
        let night = at(7);
        assert!(night.sun_color[2] > night.sun_color[0] * 1.5);
        assert!(night.sun_strength < at(0).sun_strength * 0.3 && night.sun_strength > 0.0);
        let black = at(8);
        assert_eq!(black.sun_strength, 0.0);
        assert_eq!(black.shadow, 0.0);
        assert!(luma(black.sky) < luma(night.sky) && luma(black.sky) > 0.0);
    }

    #[test]
    fn the_sky_and_the_ground_give_their_colours() {
        let mut rgba = vec![0u8; 4 * 4 * 4];
        for y in 0..4 {
            for x in 0..4 {
                let c = match y {
                    0 => [255, 0, 0, 255],
                    3 => [255, 255, 255, 255],
                    _ => [0, 255, 0, 255],
                };
                rgba[(y * 4 + x) * 4..(y * 4 + x) * 4 + 4].copy_from_slice(&c);
            }
        }
        let tones = sky_tones(Some((&rgba, 4, 4)));
        assert_eq!(tones.zenith, [1.0, 0.0, 0.0]);
        assert_eq!(tones.horizon, [1.0, 1.0, 1.0]);
        assert_eq!(sky_tones(None), DEFAULT_TONES);
        let red = light_rig(0, &RigScene { zenith: tones.zenith, to_sun: TO_SUN, ..Default::default() });
        let plain = at(0);
        assert!(red.sky[0] > red.sky[2] * 1.5);
        near(luma(red.sky), luma(plain.sky), 1e-9);
        let dark = light_rig(7, &RigScene { zenith: [0.0; 3], to_sun: TO_SUN, ..Default::default() });
        near(dark.sky[0], dark.sky[2], 1e-12);
        near(luma(dark.sky), luma(at(7).sky), 1e-9);
        assert!(luma(dark.sky) > 0.15);
        near(mean_tone(Some(&[188, 188, 188, 255]))[0], 0.5, 0.01);
        assert_eq!(mean_tone(None), DEFAULT_GROUND);
        // Two tiles of 4 texels with a texel of padding round each, in a row; the padding is not read.
        let mut atlas = vec![0u8; 12 * 6 * 4];
        for y in 0..6 {
            for x in 0..12 {
                let c = if x < 6 { [188, 0, 0, 255] } else { [0, 0, 188, 255] };
                atlas[(y * 12 + x) * 4..(y * 12 + x) * 4 + 4].copy_from_slice(&c);
            }
        }
        atlas[0..4].copy_from_slice(&[0, 255, 0, 255]);
        let t = tile_tones(&atlas, 12, 4, 1, 2);
        near(t[0][0], 0.5, 0.01);
        assert_eq!(t[0][1] + t[0][2], 0.0);
        near(t[1][2], 0.5, 0.01);
        assert_eq!(t[1][0] + t[1][1], 0.0);
        let green = light_rig(0, &RigScene { ground: [0.0, 0.5, 0.0], to_sun: TO_SUN, ..Default::default() });
        assert!(green.ground[1] > 0.3 && green.ground[0] == 0.0 && green.ground[2] == 0.0);
        let g = [0.3; 3];
        let high = light_rig(0, &RigScene { ground: g, to_sun: [0.0, 1.0, 0.0], ..Default::default() });
        let low = light_rig(0, &RigScene { ground: g, to_sun: [1.0, 0.2, 0.0], ..Default::default() });
        assert!(high.ground[0] > low.ground[0]);
        assert_eq!(light_rig(0, &RigScene { ground: [0.0; 3], to_sun: TO_SUN, ..Default::default() }).ground, [0.0; 3]);
    }

    #[test]
    fn a_stadium_is_floodlit_whatever_the_weather() {
        let hall = light_rig(0, &RigScene { to_sun: TO_SUN, indoor: true, ..Default::default() });
        let open = at(0);
        near(hall.sky[0], hall.sky[2], 1e-9);
        assert!((hall.sun_color[0] - hall.sun_color[2]).abs() < 0.1);
        assert!(luma(hall.sky) > luma(open.sky) * 1.5 && hall.sun_strength < open.sun_strength * 0.6);
        assert!(hall.shadow > 0.3 && hall.shadow < 0.7);
        let level = (hall.sun_strength * luma(hall.sun_color) * TO_SUN[1] + luma(hall.sky)) / std::f64::consts::PI;
        assert!(level > 0.9 && level < 1.15, "{level}");
        for w in [6, 7, 8] {
            let d = sun_direction(w, TO_SUN, true);
            for k in 0..3 {
                near(d[k], TO_SUN[k], 1e-12);
            }
            assert_eq!(light_rig(w, &RigScene { to_sun: TO_SUN, indoor: true, ..Default::default() }), hall);
        }
    }

    #[test]
    fn lightning_lifts_every_light_and_fades_the_shadows() {
        let calm = at(4);
        let flash = light_rig(4, &RigScene { to_sun: TO_SUN, flash: 1.6, ..Default::default() });
        let lift = (WEATHER_LOOK[4].light + 1.6) / WEATHER_LOOK[4].light;
        near(flash.sun_strength, calm.sun_strength * lift, 1e-9);
        near(flash.sky[1], calm.sky[1] * lift, 1e-9);
        near(flash.shadow, calm.shadow / lift, 1e-9);
        let capped = light_rig(4, &RigScene { to_sun: TO_SUN, flash: 100.0, ..Default::default() });
        near(capped.sun_strength, calm.sun_strength * 3.0 / WEATHER_LOOK[4].light, 1e-9);
    }

    #[test]
    fn the_tone_curve_eases_toward_white_without_reaching_it() {
        for c in [[0.0, 0.0, 0.0], [0.2, 0.4, 0.1], [TONE_KNEE, 0.3, 0.3]] {
            assert_eq!(tone_curve(c), c);
        }
        let mut last = TONE_KNEE;
        let mut v = TONE_KNEE + 0.05;
        while v < 40.0 {
            let out = tone_curve([v; 3])[0];
            assert!(out > last && out < 1.0, "{v} -> {out}");
            last = out;
            v *= 1.3;
        }
        let white = tone_curve([1.0; 3])[0];
        assert!(white > 0.82 && white < 0.9);
        near(tone_curve([TONE_KNEE + 1e-6, 0.0, 0.0])[0], TONE_KNEE, 1e-5);
        let warm = tone_curve([1.2, 0.6, 0.3]);
        let blown = tone_curve([30.0, 15.0, 7.5]);
        assert!(warm[0] > warm[1] && warm[1] > warm[2]);
        assert!(blown[1] / blown[0] > warm[1] / warm[0] + 0.2);
        assert!(blown.iter().cloned().fold(0.0, f64::max) < 1.0);
    }

    #[test]
    fn the_shadow_cascades_are_drawn_in_close() {
        assert_eq!(SHADOW_CASCADE_ENDS_FT, [150.0, 560.0, 1900.0]);
        assert!(SHADOW_CASCADE_ENDS_FT.windows(2).all(|w| w[1] > w[0] * 3.0));
        const { assert!(SHADOW_FAR_FT > SHADOW_CASCADE_ENDS_FT[2] * 3.0 && SHADOW_FAR_FT < 8192.0) };
    }

    #[test]
    fn a_truck_keeps_the_sky_off_the_ground_under_it() {
        assert_eq!(SHADE_DARKEST, 0.5);
        assert_eq!(SHADE_GONE_FT, 9.0);
        near(contact_shade(0.0, 0.0), 0.5, 1e-12);
        let clear = contact_shade(0.0, at(0).shadow);
        let fog = contact_shade(0.0, at(3).shadow);
        near(clear, 0.5 * 0.55, 1e-12);
        assert!(fog > clear * 1.5 && fog < 0.5);
        assert!(contact_shade(3.0, 0.0) < contact_shade(1.0, 0.0) && contact_shade(1.0, 0.0) < contact_shade(0.0, 0.0));
        assert_eq!(contact_shade(9.0, 0.0), 0.0);
        assert_eq!(contact_shade(40.0, 0.0), 0.0);
        near(contact_shade(-2.0, 0.0), contact_shade(0.0, 0.0), 1e-12);
    }

    #[test]
    fn paint_and_the_lens() {
        assert_eq!(PAINT, Paint { face_on: 0.04, glancing: 0.26, wet: 1.5, round: 0.5, bulge: [3.4, 3.0, 9.2], broad_glint: 0.03, body: 1.0, tire: 0.0, gear: 0.3 });
        const { assert!(PAINT.round > 0.3 && PAINT.round < 0.7 && PAINT.glancing < 0.35) };
        assert_eq!(LENS, Lens { glow_from: 1.2, glow_full: 2.0, corners: 0.16, brightest: 24.0 });
        let r = at(0);
        let sunlit = 0.5 * (r.sun_strength * luma(r.sun_color) * TO_SUN[1] + luma(r.sky)) / std::f64::consts::PI;
        assert!(sunlit < LENS.glow_from, "{sunlit}");
    }
}
