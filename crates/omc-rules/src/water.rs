//! The water as a body of water, for "Reflective water" (docs/VISUALS.md, "Water", "Ripples and wakes", "The land in
//! it", "Under water"), and the game's own water surface. Ports OpenMTM2 `src/game/water.js`, the water parts of
//! `src/game/weather.js` (the bob, the frames, the opacity, `isUnderwater`), `src/game/lakes.js` and the ice's measures
//! of `src/game/ice.js` and `src/game/atmosphere.js`.
//!
//! The game draws its water as a picture on a plane, more or less see-through by the weather (MONSTER_EXE_ANALYSIS.md
//! section 13). The port's has depth: water takes the red out of light first and the blue last, and what it sends back
//! is the daylight that fell into it, scattered, in the water's own colour.

use std::f64::consts::PI;

// ---- The game's water (game/weather.js) ----------------------------------------------------------------------------

/// The water level's bob: up to a quarter foot, sinusoidally, every 8 s; frozen in Snow (`waterOffsetFt`).
pub const WATER_BOB_FT: f64 = 0.25;
pub const WATER_BOB_SECONDS: f64 = 8.0;
pub fn water_offset_ft(time: f64, weather: i32) -> f64 {
    if crate::weather::plain_weather(weather) == SNOW {
        0.0
    } else {
        WATER_BOB_FT * (2.0 * PI * time / WATER_BOB_SECONDS).sin()
    }
}

/// The fog under water (0x4fb5a0): linear from the camera to 320 ft, in the weather's fog colour (`UNDERWATER_FOG_FT`).
pub const UNDERWATER_FOG_FT: f64 = 320.0;
/// The eye under the water: below its level, never in Snow, where the water is ice (`isUnderwater`).
pub fn is_underwater(camera_y_ft: f64, water_level_ft: Option<f64>, weather: i32) -> bool {
    crate::weather::plain_weather(weather) != SNOW && water_level_ft.is_some_and(|w| camera_y_ft < w)
}

/// The water surface (0x5043e0): eight `RIPPL` frames played 1 2 3 4 5 6 7 8 7 6 5 4 3 2, one step every quarter
/// second, held still in Snow (`WATER_FRAME_SEQUENCE`, `WATER_FRAME_SECONDS`).
pub const WATER_FRAME_SEQUENCE: [usize; 14] = [0, 1, 2, 3, 4, 5, 6, 7, 6, 5, 4, 3, 2, 1];
pub const WATER_FRAME_SECONDS: f64 = 16384.0 / 65536.0;
/// Its translucency by weather: 0xc000 / 65536 in the clear, 0x8000 in Rain, 0x4000 at Dusk and Night, 0x1000 in Pitch
/// Black and 0xf000 in Snow (`waterOpacity`).
pub fn water_opacity(weather: i32) -> f64 {
    (match if crate::weather::plain_weather(weather) >= 4 { crate::weather::plain_weather(weather) } else { crate::weather::dark_of(weather) } {
        4 => 0x8000,
        5 => 0xf000,
        6 | 7 => 0x4000,
        8 => 0x1000,
        _ => 0xc000,
    }) as f64
        / 65536.0
}
/// The frame step after `seconds` of play (`waterFrameStep`).
pub fn water_frame_step(seconds: f64) -> usize {
    ((seconds / WATER_FRAME_SECONDS).floor().max(0.0) as usize) % WATER_FRAME_SEQUENCE.len()
}

pub const RAIN: i32 = 4;
pub const SNOW: i32 = 5;

/// The game's ice overlay in Snow (render/water-effects.js `iceOpacity`): from a quarter to a half over 100 s.
pub const ICE_FULL_SECONDS: f64 = 100.0;
pub const ICE_START: f64 = 0.25;
pub const ICE_MAX: f64 = 0.5;
pub fn ice_opacity(seconds: f64) -> f64 {
    ICE_MAX.min(ICE_START + (seconds / ICE_FULL_SECONDS).max(0.0) * ICE_MAX)
}

// ---- Snow on the ice (game/atmosphere.js) -------------------------------------------------------------------------

/// The game's snow clock, 100 s; the ice ends a seventh covered; a race that begins in Snow has 0.3 of it down.
pub const SNOW_SETTLE_SECONDS: f64 = 100.0;
pub const ICE_SNOW_SHARE: f64 = 0.14;
pub const SNOW_START: f64 = 0.3;
pub fn snow_settled(seconds: f64) -> f64 {
    (seconds / SNOW_SETTLE_SECONDS).clamp(0.0, 1.0)
}
/// How much of the snow is down after `seconds`, with `start` of it down to begin with (`snowDown`).
pub fn snow_down(seconds: f64, start: f64) -> f64 {
    start + (1.0 - start) * snow_settled(seconds)
}

/// The ice's own cracks (game/ice.js `ICE`): three fields one over another, none of them even.
pub struct IceMeasures {
    pub plate_ft: f64,
    pub hairline_ft: f64,
    pub floe_ft: f64,
    pub crack_depth_ft: f64,
    pub hairline_depth_ft: f64,
    pub floe_depth_ft: f64,
    pub bend: f64,
    pub flattest: f64,
    pub floes_kept: f64,
    pub plates_kept: [f64; 2],
    pub hairlines_kept: f64,
    pub patch_ft: f64,
    pub warp: f64,
    pub vary: f64,
}
pub const ICE: IceMeasures = IceMeasures {
    plate_ft: 13.0,
    hairline_ft: 4.2,
    floe_ft: 70.0,
    crack_depth_ft: 0.9,
    hairline_depth_ft: 0.25,
    floe_depth_ft: 1.6,
    bend: 0.75,
    flattest: 0.3,
    floes_kept: 0.7,
    plates_kept: [0.3, 0.9],
    hairlines_kept: 0.55,
    patch_ft: 240.0,
    warp: 0.45,
    vary: 0.5,
};

/// Where the eye's line meets a crack's face, feet down into the ice, or `None` where it does not (game/ice.js
/// `crackPlane`).
pub fn crack_plane(away_ft: f64, closing_ft: f64, depth_ft: f64) -> Option<f64> {
    if closing_ft.is_nan() || closing_ft <= 1e-3 {
        return (away_ft <= 0.0).then_some(0.0);
    }
    let down = away_ft.max(0.0) / closing_ft;
    (down <= depth_ft).then_some(down)
}

/// What something over ground at `floor_ft` stands on: the ice in Snow over ground under the level (`standOnFt`).
pub fn stand_on_ft(floor_ft: f64, weather: i32, level_ft: Option<f64>) -> f64 {
    match level_ft {
        Some(l) if crate::weather::plain_weather(weather) == SNOW && floor_ft < l => l,
        _ => floor_ft,
    }
}

// ---- A body of water (game/water.js) --------------------------------------------------------------------------------

/// How much of red, green and blue light a foot of water takes (`WATER_TAKES`).
pub const WATER_TAKES: [f64; 3] = [0.42, 0.115, 0.08];
/// The colour of the daylight water sends back out of its depth (`WATER_SCATTER`).
pub const WATER_SCATTER: [f64; 3] = [0.004, 0.035, 0.041];
/// The sun's glint: no brighter than `most` times the sun's light, the eye's slant no flatter than `grazing`.
pub struct Glint {
    pub most: f64,
    pub grazing: f64,
}
pub const WATER_GLINT: Glint = Glint { most: 1.2, grazing: 0.15 };
/// In Rain the water's own colour goes this far toward a dull grey green.
pub const WATER_SILT: f64 = 0.45;
pub const WATER_SILT_TONE: [f64; 3] = [0.09, 0.105, 0.085];
/// Water's index against air's.
pub const WATER_INDEX: f64 = 1.333;

/// How far a line of sight runs through water `depth_ft` deep for an eye looking down along a line `sine` steep
/// (`waterPathFt`).
pub fn water_path_ft(depth_ft: f64, sine: f64) -> f64 {
    let s = sine.clamp(0.0, 1.0);
    depth_ft.max(0.0) / (1.0 - (1.0 - s * s) / (WATER_INDEX * WATER_INDEX)).sqrt()
}

/// How much of red, green and blue gets through `path_ft` of water (`waterPasses`).
pub fn water_passes(path_ft: f64) -> [f64; 3] {
    WATER_TAKES.map(|take| (-take * path_ft.max(0.0)).exp())
}

/// How much of what lies under `path_ft` of water the water hides (`waterHides`).
pub fn water_hides(path_ft: f64) -> f64 {
    let [r, g, b] = water_passes(path_ft);
    1.0 - (0.2126 * r + 0.7152 * g + 0.0722 * b)
}

/// Under water (`UNDERWATER`): the eye sees 170 ft at the most; the lens's tint and corners.
pub struct Underwater {
    pub sight_ft: f64,
    pub tint: [f64; 3],
    pub corners: f64,
}
pub const UNDERWATER: Underwater = Underwater { sight_ft: 170.0, tint: [0.5, 0.86, 0.95], corners: 0.45 };

/// What fills the water about the eye (`UNDERWATER_LOOK`, render/underwater.js).
pub struct UnderwaterLook {
    pub motes: usize,
    pub mote_box_ft: f64,
    pub mote_ft: [f64; 2],
    pub drift_ft_s: f64,
    pub mote_bright: f64,
    pub mote_gone_ft: f64,
    pub shafts: usize,
    pub shaft_ft: [f64; 2],
    pub shaft_box_ft: f64,
    pub shaft_reach_ft: f64,
    pub shaft_share: f64,
    pub shaft_fade_ft: f64,
    pub depth_share: f64,
}
pub const UNDERWATER_LOOK: UnderwaterLook = UnderwaterLook {
    motes: 4000,
    mote_box_ft: 56.0,
    mote_ft: [0.035, 0.1],
    drift_ft_s: 0.3,
    mote_bright: 1.8,
    mote_gone_ft: 26.0,
    shafts: 90,
    shaft_ft: [0.6, 3.5],
    shaft_box_ft: 110.0,
    shaft_reach_ft: 48.0,
    shaft_share: 0.04,
    shaft_fade_ft: 14.0,
    depth_share: 0.6,
};

/// The share of the daylight at the surface by which an eye `depth_ft` under the water sees the water lit
/// (`lightAtDepth`).
pub fn light_at_depth(depth_ft: f64) -> [f64; 3] {
    water_passes(depth_ft.max(0.0) * UNDERWATER_LOOK.depth_share)
}

/// The way the sun's light runs down through the water for `to_sun` the way to the sun, bent toward straight down
/// (`sunUnderWater`).
pub fn sun_under_water(to_sun: [f64; 3]) -> [f64; 3] {
    let mut length = (to_sun[0] * to_sun[0] + to_sun[1] * to_sun[1] + to_sun[2] * to_sun[2]).sqrt();
    if length == 0.0 {
        length = 1.0;
    }
    let x = -to_sun[0] / length / WATER_INDEX;
    let z = -to_sun[2] / length / WATER_INDEX;
    [x, -(1.0 - x * x - z * z).max(0.0).sqrt(), z]
}

/// Snell's window: the cosine of 48.6 degrees (`SNELL_WINDOW`).
pub fn snell_window() -> f64 {
    (1.0 - 1.0 / (WATER_INDEX * WATER_INDEX)).sqrt()
}

/// The bed under water (`WATER_BED`).
pub struct Bed {
    pub caustics: f64,
    pub caustics_to_ft: f64,
    pub wet_shore_ft: f64,
    pub wet_shore: f64,
}
pub const WATER_BED: Bed = Bed { caustics: 0.5, caustics_to_ft: 9.0, wet_shore_ft: 0.7, wet_shore: 0.28 };

// ---- Ripples and wakes ----------------------------------------------------------------------------------------------

/// The field of waves the trucks stir (`WATER_RIPPLES`).
pub struct Ripples {
    pub window_texels: u32,
    pub texel_ft: f64,
    pub step_s: f64,
    pub most_steps: u32,
    pub fastest_ft_per_s: f64,
    pub calm_s: f64,
    pub foam_collapse_s: f64,
    pub foam_linger_s: f64,
    pub foam_thick: [f64; 2],
    pub silt_half_life_s: f64,
    pub stirs: usize,
    pub breaks: [f64; 2],
    pub break_s: f64,
    pub bare_below: f64,
}
pub const WATER_RIPPLES: Ripples = Ripples {
    window_texels: 512,
    texel_ft: 0.6,
    step_s: 1.0 / 60.0,
    most_steps: 4,
    fastest_ft_per_s: 12.0,
    calm_s: 1.8,
    foam_collapse_s: 1.2,
    foam_linger_s: 8.0,
    foam_thick: [0.12, 0.45],
    silt_half_life_s: 14.0,
    stirs: 32,
    breaks: [0.35, 0.7],
    break_s: 0.12,
    bare_below: 1.2,
};

fn smooth(a: f64, b: f64, v: f64) -> f64 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of a wave `height_ft` above the rest is left after `seconds` in water `depth_ft` deep (`waveAfter`).
pub fn wave_after(height_ft: f64, depth_ft: f64, seconds: f64, r: &Ripples) -> f64 {
    let mut h = height_ft;
    let mut t = 0.0;
    while t < seconds - 1e-9 {
        h *= (-r.step_s / r.calm_s).exp();
        h *= 1.0 - (1.0 - (-r.step_s / r.break_s).exp()) * smooth(r.breaks[0], r.breaks[1], h / depth_ft);
        h = h.max(-r.bare_below * depth_ft);
        t += r.step_s;
    }
    h
}

/// How long after a wheel last stirred it the field has run down to nothing that shows, seconds (`rippleQuietS`).
pub fn ripple_quiet_s(r: &Ripples) -> f64 {
    let shade = 256f64.log2();
    (r.calm_s * (3.0f64 / 0.001).ln()).max(r.foam_linger_s * shade).max(r.silt_half_life_s * shade)
}

/// How much foam there is after `seconds`, from `amount` (`foamAfter`).
pub fn foam_after(amount: f64, seconds: f64, r: &Ripples) -> f64 {
    let mut foam = amount;
    let mut t = 0.0;
    while t < seconds {
        let half_life = r.foam_linger_s + (r.foam_collapse_s - r.foam_linger_s) * smooth(r.foam_thick[0], r.foam_thick[1], foam);
        foam *= 0.5f64.powf(r.step_s / half_life);
        t += r.step_s;
    }
    foam
}

/// How fast a wave runs over water `depth_ft` deep, ft/s (`waveSpeed`).
pub fn wave_speed(depth_ft: f64) -> f64 {
    WATER_RIPPLES.fastest_ft_per_s.min((32.17 * depth_ft.max(0.0)).sqrt())
}

/// How a turning tire churns the water (`WHEEL_CHURN`).
pub struct Churn {
    pub from_ft_s: f64,
    pub full_ft_s: f64,
    pub reach: f64,
    pub silt_from_ft_s: f64,
    pub silt_full_ft_s: f64,
}
pub const WHEEL_CHURN: Churn = Churn { from_ft_s: 3.0, full_ft_s: 25.0, reach: 1.2, silt_from_ft_s: 1.0, silt_full_ft_s: 15.0 };

/// What one wheel, body corner or blow does to the field: the surface held down by `depth_ft` over `radius_ft`, beaten
/// white at `foam` over `foam_ft`, silt stirred at `silt`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stir {
    pub depth_ft: f64,
    pub radius_ft: f64,
    pub foam: f64,
    pub foam_ft: f64,
    pub silt: f64,
}

/// How a wheel stirs the water (`wheelStir`).
pub fn wheel_stir(hub_ft: f64, radius_ft: f64, level_ft: f64, speed_ft_s: f64, tread_ft_s: f64) -> Stir {
    let wet_ft = level_ft - (hub_ft - radius_ft);
    let top_ft = hub_ft + radius_ft - level_ft;
    let meets = smooth(0.0, 0.3, wet_ft) * smooth(-2.0, 0.0, top_ft);
    let speed = speed_ft_s.abs();
    let tread = speed.max(tread_ft_s.abs());
    let c = &WHEEL_CHURN;
    Stir {
        depth_ft: meets * 0.9f64.min(0.12 + 0.025 * speed),
        radius_ft: 1.8,
        foam: meets * smooth(c.from_ft_s, c.full_ft_s, tread),
        foam_ft: radius_ft * c.reach,
        silt: smooth(0.0, 0.3, wet_ft) * smooth(c.silt_from_ft_s, c.silt_full_ft_s, tread),
    }
}

/// How a truck's body stirs the water it is through (`HULL_CHURN`).
pub struct HullChurn {
    pub radius_ft: f64,
    pub foam_ft: f64,
    pub from_ft_s: f64,
    pub full_ft_s: f64,
}
pub const HULL_CHURN: HullChurn = HullChurn { radius_ft: 2.4, foam_ft: 3.5, from_ft_s: 4.0, full_ft_s: 30.0 };

/// How a truck's body stirs the water (`hullStir`, an OpenMTM2 addition).
pub fn hull_stir(bottom_ft: f64, top_ft: f64, level_ft: f64, speed_ft_s: f64) -> Stir {
    let meets = smooth(0.0, 0.5, level_ft - bottom_ft) * smooth(0.0, 0.5, top_ft - level_ft);
    let speed = speed_ft_s.abs();
    let moving = smooth(HULL_CHURN.from_ft_s, HULL_CHURN.full_ft_s, speed);
    Stir {
        depth_ft: meets * moving * 0.9f64.min(0.1 + 0.02 * speed),
        radius_ft: HULL_CHURN.radius_ft,
        foam: meets * moving,
        foam_ft: HULL_CHURN.foam_ft,
        silt: 0.0,
    }
}

/// A wheel that comes down into the water at `fall_ft_s` throws a ring out from where it struck (`landingStir`).
pub fn landing_stir(fall_ft_s: f64) -> Option<Stir> {
    if fall_ft_s.is_nan() || fall_ft_s < 5.0 {
        return None;
    }
    Some(Stir { depth_ft: 2.5f64.min(0.06 * fall_ft_s), radius_ft: 3.0, foam: 1f64.min(fall_ft_s / 30.0), foam_ft: 4.0, silt: 1f64.min(fall_ft_s / 20.0) })
}

/// A tire in a puddle (`PUDDLE_PARTING`).
pub const PUDDLE_PARTING_RADIUS_FT: f64 = 2.0;
pub const PUDDLE_PARTING_BED_SHARE: f64 = 2.2;
/// A puddle's surface lies this far under its full level while the rain is still filling it (`PUDDLE_FILL_DROP_FT`).
pub const PUDDLE_FILL_DROP_FT: f64 = 0.1;

/// How a wheel on the ground stirs a puddle it runs through (`puddleStir`).
pub fn puddle_stir(depth_ft: f64, speed_ft_s: f64) -> Stir {
    let holds = smooth(0.01, 0.1, depth_ft);
    let speed = speed_ft_s.abs();
    Stir {
        depth_ft: holds * (PUDDLE_PARTING_BED_SHARE * depth_ft).max(0.3f64.min(0.04 + 0.008 * speed)),
        radius_ft: PUDDLE_PARTING_RADIUS_FT,
        foam: holds * ((speed - 4.0) / 25.0).clamp(0.0, 1.0),
        foam_ft: 1.5,
        silt: 0.0,
    }
}

// ---- The land in the water ------------------------------------------------------------------------------------------

/// The map of what a level mirror shows (`WATER_REFLECTION`).
pub struct Reflection {
    pub columns: u32,
    pub rows: u32,
    pub cell_ft: f64,
    pub levels: usize,
    pub step_ft: f64,
    pub step_share: f64,
    pub reads: u32,
}
pub const WATER_REFLECTION: Reflection = Reflection { columns: 512, rows: 128, cell_ft: 32.0, levels: 5, step_ft: 8.0, step_share: 0.012, reads: 64 };

/// The place in the map's rows of a direction `sine` steep (`reflectionRow`).
pub fn reflection_row(sine: f64) -> f64 {
    sine.clamp(0.0, 1.0).sqrt()
}
/// The sine of the elevation of the direction at `row` (`reflectionSine`).
pub fn reflection_sine(row: f64) -> f64 {
    row.clamp(0.0, 1.0).powi(2)
}

/// The highest ground in each cell, at each size (`highestGround`): each level's cells row by row along the map's z,
/// their sides, and the highest ground anywhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Highest {
    pub levels: Vec<Vec<f32>>,
    pub sides: Vec<usize>,
    pub top_ft: f32,
}

pub fn highest_ground(heights: &[f32], side: usize, world_ft: f64, cell_ft: f64, levels: usize, wraps: bool) -> Highest {
    let per = ((cell_ft * side as f64) / world_ft).round().max(1.0) as i64;
    let mut n = ((side as i64 / per).max(1)) as usize;
    let s = side as i64;
    let mut raw = vec![f32::NEG_INFINITY; n * n];
    let mut top_ft = f32::NEG_INFINITY;
    for j in 0..n as i64 {
        for i in 0..n as i64 {
            let mut most = f32::NEG_INFINITY;
            for jj in j * per - 1..=(j + 1) * per {
                for ii in i * per - 1..=(i + 1) * per {
                    if !wraps && (jj < 0 || ii < 0 || jj >= s || ii >= s) {
                        continue;
                    }
                    let h = heights[(((jj + s) % s) * s + ((ii + s) % s)) as usize];
                    if h > most {
                        most = h;
                    }
                }
            }
            raw[(j * n as i64 + i) as usize] = most;
            if most > top_ft {
                top_ft = most;
            }
        }
    }
    let (mut out, mut sides) = (Vec::new(), Vec::new());
    for _ in 0..levels {
        if n < 1 {
            break;
        }
        out.push(raw.clone());
        sides.push(n);
        if n == 1 {
            break;
        }
        let half = n >> 1;
        let mut next = vec![0f32; half * half];
        for j in 0..half {
            for i in 0..half {
                next[j * half + i] = raw[2 * j * n + 2 * i].max(raw[2 * j * n + 2 * i + 1]).max(raw[(2 * j + 1) * n + 2 * i]).max(raw[(2 * j + 1) * n + 2 * i + 1]);
            }
        }
        raw = next;
        n = half;
    }
    Highest { levels: out, sides, top_ft }
}

fn srgb_byte(linear: f64) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    ((if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
}

/// The ground's colour in each of the terrain's cells as the land in the water shows it, RGBA sRGB bytes
/// (`landTones`): the mean of the texture the cell wears by the low twelve bits of its `.CLR` word.
pub fn land_tones(clr: Option<&[u16]>, tones: Option<&[[f64; 3]]>, fallback: [f64; 3], grid: usize) -> Vec<u8> {
    let mut out = vec![0u8; grid * grid * 4];
    for cell in 0..grid * grid {
        let tone = clr.and_then(|c| c.get(cell)).and_then(|&w| tones.and_then(|t| t.get((w & 0x0fff) as usize))).copied().unwrap_or(fallback);
        out[cell * 4] = srgb_byte(tone[0]);
        out[cell * 4 + 1] = srgb_byte(tone[1]);
        out[cell * 4 + 2] = srgb_byte(tone[2]);
        out[cell * 4 + 3] = 255;
    }
    out
}

// ---- Community Patch 4's lakes (game/lakes.js) ----------------------------------------------------------------------

/// A level's lakes as the drawing and the eye need them: each 32 ft tile's lake id (0 none), `cells` a side, and each
/// id's surface, feet.
#[derive(Debug, Clone, Copy)]
pub struct LakeMap<'a> {
    pub tile_map: &'a [u8],
    pub cells: usize,
    pub level_ft: &'a [f32],
}

/// The lake id under game (x, z), the world wrapping (`lakeAt`).
pub fn lake_at(lakes: Option<LakeMap>, x: f64, z: f64) -> u8 {
    let Some(l) = lakes else { return 0 };
    if !x.is_finite() || !z.is_finite() || l.cells == 0 {
        return 0;
    }
    let t = l.cells as i64;
    let col = ((x / 32.0).floor() as i64 % t + t) % t;
    let row = ((z / 32.0).floor() as i64 % t + t) % t;
    l.tile_map.get((row * t + col) as usize).copied().unwrap_or(0)
}

/// The water level at game (x, z): a lake's surface on its tiles, else the track's (`waterLevelAt`).
pub fn water_level_at(lakes: Option<LakeMap>, x: f64, z: f64, track_level_ft: Option<f64>) -> Option<f64> {
    match lake_at(lakes, x, z) {
        0 => track_level_ft,
        id => lakes.and_then(|l| l.level_ft.get(id as usize)).map(|&v| v as f64),
    }
}

/// A lake further than this above the base plane has its own reflection pass (`LAKE_OWN_PASS_FT`).
pub const LAKE_OWN_PASS_FT: f64 = 10.0;
/// The planes besides the base one that may have their own pass in a frame (`MIRROR_EXTRA`).
pub const MIRROR_EXTRA: usize = 2;

/// Which lakes the base plane's reflection serves (`lakeReflectionPlan`).
#[derive(Debug, Clone, PartialEq)]
pub struct LakePlan {
    pub base: Option<f64>,
    pub shared: Vec<f64>,
    pub own_pass: Vec<f64>,
    pub unserved: Vec<f64>,
}

pub fn lake_reflection_plan(levels_ft: &[f64], track_level_ft: Option<f64>) -> LakePlan {
    let mut heights: Vec<f64> = Vec::new();
    for &h in levels_ft {
        if !heights.contains(&h) {
            heights.push(h);
        }
    }
    heights.sort_by(|a, b| a.total_cmp(b));
    let base = track_level_ft.or(heights.first().copied());
    let (mut shared, mut own) = (Vec::new(), Vec::new());
    for h in heights {
        if base.is_some_and(|b| h - b <= LAKE_OWN_PASS_FT) {
            shared.push(h);
        } else {
            own.push(h);
        }
    }
    let unserved = own.split_off(own.len().min(MIRROR_EXTRA));
    LakePlan { base, shared, own_pass: own, unserved }
}

/// How a lake's shore fades with "Reflective water" (render/water-surface.js `LAKE_SHORE_FADE`): fully water up to the
/// first share of its reach, gone by the second, the edge moved by up to half the third with the cloud noise.
pub const LAKE_SHORE_FADE: [f64; 3] = [0.3, 0.9, 0.5];

#[cfg(test)]
#[allow(clippy::assertions_on_constants)]
mod tests {
    //! tests/water.test.mjs, tests/cp4-world.test.mjs (the lakes), and the weather's water cases.
    use super::*;

    fn near(a: f64, b: f64, e: f64) {
        assert!((a - b).abs() < e, "{a} is not {b}");
    }

    #[test]
    fn water_takes_the_red_out_of_light_first_and_the_blue_last() {
        assert!(WATER_TAKES[0] > WATER_TAKES[1] && WATER_TAKES[1] > WATER_TAKES[2]);
        let [r, g, b] = water_passes(4.0);
        assert!(r < g && g < b);
        assert_eq!(water_passes(0.0), [1.0; 3]);
        assert_eq!(water_passes(-3.0), [1.0; 3]);
        near(water_passes(1.0)[0], (-WATER_TAKES[0]).exp(), 1e-12);
    }

    #[test]
    fn a_little_water_shows_what_is_under_it_and_deep_water_hides_it_all() {
        assert_eq!(water_hides(0.0), 0.0);
        assert!(water_hides(1.0) < 0.2);
        assert!(water_hides(6.0) > 0.5);
        assert!(water_hides(30.0) > 0.95);
        let mut d = 0.0;
        while d < 40.0 {
            assert!(water_hides(d + 0.5) > water_hides(d), "at {d}");
            d += 0.5;
        }
    }

    #[test]
    fn a_glancing_look_runs_through_about_one_and_a_half_times_the_depth() {
        near(water_path_ft(5.0, 1.0), 5.0, 1e-12);
        let glancing = water_path_ft(5.0, 0.0);
        assert!(glancing > 7.4 && glancing < 7.6, "{glancing}");
        assert!(water_path_ft(5.0, 0.5) > 5.0 && water_path_ft(5.0, 0.5) < glancing);
        assert_eq!(water_path_ft(-2.0, 1.0), 0.0);
    }

    #[test]
    fn what_water_sends_back_is_dark_and_blue_green() {
        let [r, g, b] = WATER_SCATTER;
        assert!(r < g / 5.0 && g > 0.0 && b > 0.0 && r.max(g).max(b) < 0.2);
        assert!(g > 0.02 && g < 0.06 && b > 0.02 && b < 0.06);
        assert!(WATER_SILT > 0.0 && WATER_SILT < 1.0);
        assert!(WATER_GLINT.most > 1.0 && WATER_GLINT.most < 4.0);
        assert!(WATER_GLINT.grazing > 0.0 && WATER_GLINT.grazing < 0.3);
    }

    #[test]
    fn the_land_in_the_water_is_finest_at_the_horizon() {
        for sine in [0.0, 0.001, 0.02, 0.3, 1.0] {
            near(reflection_sine(reflection_row(sine)), sine, 1e-12);
        }
        assert_eq!(reflection_row(-1.0), 0.0);
        assert_eq!(reflection_row(2.0), 1.0);
        assert!(reflection_row((5.0 * PI / 180.0).sin()) > 0.25);
        let r = &WATER_REFLECTION;
        assert!(r.columns >= 512 && r.rows >= 64 && r.columns * r.rows <= 256 * 1024);
        assert_eq!(r.cell_ft, 32.0);
        assert!(r.levels >= 3 && r.reads >= 32);
    }

    #[test]
    fn the_highest_ground_in_a_cell_is_over_every_point_of_the_ground_in_it() {
        let side = 64usize;
        let mut heights = vec![0f32; side * side];
        for j in 0..side {
            for i in 0..side {
                heights[j * side + i] = (40.0 * (i as f64 * 0.31).sin() * (j as f64 * 0.17).cos() + if i == 9 && j == 50 { 300.0 } else { 0.0 }) as f32;
            }
        }
        let h = highest_ground(&heights, side, 8192.0, 512.0, 8, true);
        assert_eq!(h.sides, [16, 8, 4, 2, 1]);
        assert_eq!(h.top_ft, heights.iter().copied().fold(f32::NEG_INFINITY, f32::max));
        for (level, cells) in h.levels.iter().enumerate() {
            let n = h.sides[level];
            let per = side / n;
            for j in 0..side {
                for i in 0..side {
                    for (di, dj) in [(0i64, 0i64), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let ci = (((i as i64 + di + side as i64) as usize) % side) / per;
                        let cj = (((j as i64 + dj + side as i64) as usize) % side) / per;
                        assert!(cells[cj * n + ci] >= heights[j * side + i], "level {level} cell {ci},{cj} under {i},{j}");
                    }
                }
            }
        }
        for level in 1..h.levels.len() {
            let (n, m) = (h.sides[level], h.sides[level - 1]);
            let under = &h.levels[level - 1];
            for j in 0..n {
                for i in 0..n {
                    let most = under[2 * j * m + 2 * i].max(under[2 * j * m + 2 * i + 1]).max(under[(2 * j + 1) * m + 2 * i]).max(under[(2 * j + 1) * m + 2 * i + 1]);
                    assert_eq!(h.levels[level][j * n + i], most);
                }
            }
        }
        let once = highest_ground(&heights, side, 8192.0, 512.0, 1, false);
        let mut most = f32::NEG_INFINITY;
        for j in 0..=4 {
            for i in 0..=4 {
                most = most.max(heights[j * side + i]);
            }
        }
        assert_eq!(once.levels[0][0], most);
    }

    #[test]
    fn the_land_in_the_water_takes_each_cells_colour_by_the_low_twelve_bits() {
        let clr = [0x1001u16, 0, 7, 1];
        let tones = [[0.0, 0.0, 0.0], [1.0, 0.5, 0.2]];
        let out = land_tones(Some(&clr), Some(&tones), [0.2, 0.2, 0.2], 2);
        assert_eq!(out[0..4], [255, 188, 124, 255]);
        assert_eq!(out[4..8], [0, 0, 0, 255]);
        assert_eq!(out[8..11], [124, 124, 124]);
        assert_eq!(land_tones(None, None, [1.0; 3], 2)[0..3], [255, 255, 255]);
    }

    #[test]
    fn from_under_water_the_sky_is_seen_through_a_window_of_48_6_degrees() {
        near(snell_window().acos(), (1.0 / WATER_INDEX).asin(), 1e-12);
        assert!(((1.0 / WATER_INDEX).asin() * 180.0 / PI - 48.6).abs() < 0.05);
        assert!(UNDERWATER.sight_ft > 100.0 && UNDERWATER.sight_ft < UNDERWATER_FOG_FT);
        let [r, g, b] = UNDERWATER.tint;
        assert!(r < g && r < b && r.max(g).max(b) <= 1.0);
        assert!(UNDERWATER.corners > 0.0 && UNDERWATER.corners < 1.0);
        assert!(WATER_BED.caustics > 0.0 && WATER_BED.caustics <= 0.5 && WATER_BED.caustics_to_ft > 3.0);
        assert!(WATER_BED.wet_shore_ft > 0.0 && WATER_BED.wet_shore_ft < 2.0 && WATER_BED.wet_shore > 0.0 && WATER_BED.wet_shore < 0.5);
    }

    #[test]
    fn waves_run_as_on_shallow_water_and_the_field_keeps_them_steady() {
        near(wave_speed(1.0), 32.17f64.sqrt(), 1e-12);
        assert_eq!(wave_speed(0.0), 0.0);
        assert_eq!(wave_speed(-3.0), 0.0);
        assert_eq!(wave_speed(100.0), WATER_RIPPLES.fastest_ft_per_s);
        assert!(WATER_RIPPLES.fastest_ft_per_s * WATER_RIPPLES.step_s / WATER_RIPPLES.texel_ft < std::f64::consts::FRAC_1_SQRT_2);
        assert!(WATER_RIPPLES.fastest_ft_per_s < 30.0);
        assert!(WATER_RIPPLES.window_texels as f64 * WATER_RIPPLES.texel_ft > 250.0 && WATER_RIPPLES.texel_ft <= 1.0);
    }

    /// game/particles.js `SUBMERGED_FT`.
    const SUBMERGED_FT: f64 = 0.3;

    #[test]
    fn a_wheel_at_the_surface_pushes_the_water_down_more_the_faster_it_goes() {
        let (level, r) = (100.0, 2.75);
        let rolling = |hub: f64, speed: f64| wheel_stir(hub, r, level, speed, speed);
        assert!(rolling(level, 0.0).depth_ft > 0.1);
        assert!(rolling(level, 40.0).depth_ft > rolling(level, 10.0).depth_ft);
        assert!(rolling(level, 200.0).depth_ft <= 0.9);
        assert_eq!(rolling(level + r + 0.5, 40.0).depth_ft, 0.0);
        assert_eq!(rolling(level - r - 2.5, 40.0).depth_ft, 0.0);
        assert!(rolling(level - r - SUBMERGED_FT, 40.0).depth_ft > 0.0);
        assert!(rolling(level - r - SUBMERGED_FT, 40.0).depth_ft < rolling(level, 40.0).depth_ft);
    }

    #[test]
    fn a_turning_tire_beats_the_water_white() {
        let (level, r) = (100.0, 2.75);
        let rolling = |hub: f64, speed: f64, tread: f64| wheel_stir(hub, r, level, speed, tread);
        assert_eq!(rolling(level, WHEEL_CHURN.from_ft_s, WHEEL_CHURN.from_ft_s).foam, 0.0);
        let f5 = rolling(level, 5.0, 5.0).foam;
        assert!(f5 > 0.0 && f5 < 0.2, "{f5}");
        near(rolling(level, WHEEL_CHURN.full_ft_s, WHEEL_CHURN.full_ft_s).foam, 1.0, 1e-9);
        assert!(WHEEL_CHURN.full_ft_s * 3600.0 / 5280.0 < 20.0);
        let mut v = 4.0;
        while v < 30.0 {
            assert!(rolling(level, v + 2.0, v + 2.0).foam >= rolling(level, v, v).foam);
            v += 2.0;
        }
        assert!(rolling(level, 4.0, 30.0).foam > 0.9 && rolling(level, 4.0, 30.0).foam > rolling(level, 4.0, 4.0).foam);
        assert!(rolling(level, 30.0, 0.0).foam > 0.9);
        assert!(rolling(level, 30.0, 30.0).foam_ft > rolling(level, 30.0, 30.0).radius_ft && rolling(level, 30.0, 30.0).foam_ft >= r);
        assert_eq!(rolling(level + r + 0.5, 40.0, 40.0).foam, 0.0);
        assert_eq!(rolling(level - r - 2.5, 40.0, 40.0).foam, 0.0);
    }

    #[test]
    fn a_wheel_in_the_water_stirs_the_beds_silt() {
        let (level, r) = (100.0, 2.75);
        let rolling = |hub: f64, speed: f64| wheel_stir(hub, r, level, speed, speed);
        assert_eq!(rolling(level + r + 0.5, 30.0).silt, 0.0);
        assert!(rolling(level - r - 6.0, 30.0).silt > 0.9);
        assert!(rolling(level, 30.0).silt > 0.9);
        assert!(rolling(level, 5.0).silt < rolling(level, 12.0).silt);
        assert_eq!(rolling(level, 0.0).silt, 0.0);
    }

    #[test]
    fn thick_foam_collapses_thin_lace_lingers_and_silt_settles_slower() {
        let r = &WATER_RIPPLES;
        assert!(r.foam_collapse_s < 2.0 && r.foam_linger_s > 4.0 * r.foam_collapse_s && r.silt_half_life_s > r.foam_linger_s);
        assert!(r.foam_thick[0] < r.foam_thick[1] && r.foam_thick[1] < 1.0);
        assert!((foam_after(1.0, r.foam_collapse_s, r) - 0.5).abs() < 0.05);
        assert!((foam_after(0.08, r.foam_linger_s, r) - 0.04).abs() < 0.002);
        assert!(foam_after(1.0, 3.0, r) < r.foam_thick[1]);
        assert!(foam_after(1.0, 10.0, r) > 0.05);
    }

    #[test]
    fn the_wave_field_rests_once_it_has_run_down_to_nothing() {
        let r = &WATER_RIPPLES;
        let quiet = ripple_quiet_s(r);
        assert_eq!(quiet, r.silt_half_life_s * 8.0);
        assert!(quiet >= r.foam_linger_s * 8.0 && quiet >= r.calm_s * (3.0f64 / 0.001).ln());
        assert!(0.5f64.powf(quiet / r.silt_half_life_s) <= 1.0 / 256.0);
        assert!(foam_after(1.0, quiet, r) < 1.0 / 256.0);
        assert!(3.0 * (-quiet / r.calm_s).exp() < 0.001);
        assert_eq!(ripple_quiet_s(&Ripples { silt_half_life_s: 20.0, ..WATER_RIPPLES }), 160.0);
    }

    #[test]
    fn a_wheel_that_comes_down_throws_a_ring_the_harder_the_bigger() {
        assert_eq!(landing_stir(3.0), None);
        let (hard, soft) = (landing_stir(30.0).unwrap(), landing_stir(8.0).unwrap());
        assert!(hard.depth_ft > soft.depth_ft);
        assert!(landing_stir(1000.0).unwrap().depth_ft <= 2.5);
        assert!(hard.foam >= 1.0 && soft.foam < 1.0);
        assert!(hard.foam_ft > wheel_stir(100.0, 2.75, 100.0, 30.0, 30.0).foam_ft);
        assert!(hard.silt > 0.9 && soft.silt < hard.silt);
    }

    #[test]
    fn a_tire_stands_on_a_puddles_bed() {
        assert_eq!(puddle_stir(0.005, 30.0).depth_ft, 0.0);
        for depth in [0.1, 0.2, 0.25] {
            for speed in [0.0, 10.0, 30.0, 90.0] {
                assert!(0.6 * puddle_stir(depth, speed).depth_ft > depth, "{depth} {speed}");
            }
        }
        assert!(PUDDLE_PARTING_BED_SHARE * 0.6 > 1.0);
        let deep = puddle_stir(0.1, 30.0);
        assert!(puddle_stir(0.1, 60.0).depth_ft >= deep.depth_ft);
        assert!(puddle_stir(0.1, 0.0).depth_ft < deep.depth_ft);
        assert!(deep.depth_ft < wheel_stir(100.0, 2.75, 100.0, 30.0, 30.0).depth_ft);
        assert_eq!(puddle_stir(0.2, 3.0).foam, 0.0);
        assert!(deep.foam > 0.9);
        assert_eq!(deep.silt, 0.0);
        assert!(wave_speed(0.1) < 2.0);
        assert_eq!(PUDDLE_FILL_DROP_FT, 0.1);
    }

    #[test]
    fn shallow_water_cannot_hold_a_crest_higher_than_it_is_deep() {
        let r = &WATER_RIPPLES;
        let broke = wave_after(0.15, 0.15, 0.2, r);
        assert!(broke < 0.15 * 0.45 && broke > 0.15 * 0.3, "{broke}");
        near(wave_after(0.02, 0.15, 1.0, r), 0.02 * (-1.0 / r.calm_s).exp(), 1e-4);
        near(wave_after(0.9, 8.0, 1.0, r), 0.9 * (-1.0 / r.calm_s).exp(), 1e-4);
        assert_eq!(wave_after(-1.0, 0.15, 1.0 / 60.0, r), -r.bare_below * 0.15);
        assert!(r.bare_below > 1.0 && r.bare_below < 1.5);
        assert!(wave_after(-0.15, 0.15, 0.2, r) < -0.13);
    }

    #[test]
    fn under_the_water_the_light_dims_and_the_sun_comes_down_in_bent_shafts() {
        assert_eq!(light_at_depth(0.0), [1.0; 3]);
        assert_eq!(light_at_depth(-4.0), [1.0; 3]);
        let r3 = light_at_depth(3.0)[0];
        let [r10, g10, b10] = light_at_depth(10.0);
        assert!(r3 > 0.3 && r3 < 0.6);
        assert!(r10 < 0.15 && g10 > 0.35 && g10 < 0.65 && b10 > g10);
        near(sun_under_water([0.0, 1.0, 0.0])[1], -1.0, 1e-12);
        let low = sun_under_water([1.0, 0.0, 0.0]);
        near(low[0].hypot(low[2]), 1.0 / 1.333, 1e-9);
        near((low[0] * low[0] + low[1] * low[1] + low[2] * low[2]).sqrt(), 1.0, 1e-9);
        assert!(low[0] < 0.0);
        let u = &UNDERWATER_LOOK;
        assert!(u.motes >= 1000 && u.mote_ft[1] < 0.15);
        assert!(u.mote_gone_ft <= u.mote_box_ft / 2.0);
        assert!(u.shaft_share > 0.0 && u.shaft_share < 0.1 && u.shaft_fade_ft > 8.0 && u.shaft_fade_ft < 25.0);
    }

    #[test]
    fn a_trucks_body_through_the_surface_stirs_it() {
        let level = 63.5;
        let fast = hull_stir(61.0, 66.0, level, 30.0);
        assert_eq!(fast.foam, 1.0);
        near(fast.depth_ft, 0.7, 1e-9);
        assert_eq!(hull_stir(61.0, 66.0, level, 60.0).depth_ft, 0.9);
        for s in [hull_stir(64.0, 70.0, level, 30.0), hull_stir(55.0, 63.0, level, 30.0), hull_stir(61.0, 66.0, level, 0.0)] {
            assert_eq!(s.foam, 0.0);
            assert_eq!(s.depth_ft, 0.0);
        }
        near(hull_stir(63.25, 66.0, level, 30.0).foam, 0.5, 1e-9);
    }

    #[test]
    fn the_games_water_bobs_cycles_its_frames_and_freezes_in_snow() {
        assert_eq!(water_offset_ft(2.0, SNOW), 0.0);
        near(water_offset_ft(2.0, 0), 0.25, 1e-12);
        assert_eq!(water_frame_step(0.0), 0);
        assert_eq!(water_frame_step(0.25), 1);
        assert_eq!(water_frame_step(14.0 * 0.25), 0);
        assert_eq!(WATER_FRAME_SEQUENCE[water_frame_step(8.0 * 0.25)], 6);
        assert_eq!(water_opacity(0), 0.75);
        assert_eq!(water_opacity(4), 0.5);
        assert_eq!(water_opacity(5), 0xf000 as f64 / 65536.0);
        assert_eq!(water_opacity(8), 0x1000 as f64 / 65536.0);
        assert!(is_underwater(1.0, Some(2.0), 0) && !is_underwater(1.0, Some(2.0), SNOW) && !is_underwater(3.0, Some(2.0), 0) && !is_underwater(1.0, None, 0));
        assert_eq!(ice_opacity(0.0), 0.25);
        assert_eq!(ice_opacity(50.0), 0.5);
        assert_eq!(ice_opacity(1000.0), 0.5);
        near(snow_down(50.0, SNOW_START), 0.65, 1e-12);
        assert_eq!(crack_plane(0.0, 0.0, 1.0), Some(0.0));
        assert_eq!(crack_plane(0.5, 0.0, 1.0), None);
        assert_eq!(crack_plane(0.5, 1.0, 1.0), Some(0.5));
        assert_eq!(crack_plane(2.0, 1.0, 1.0), None);
        assert_eq!(stand_on_ft(1.0, SNOW, Some(3.0)), 3.0);
        assert_eq!(stand_on_ft(1.0, 0, Some(3.0)), 1.0);
    }

    #[test]
    fn the_eyes_water_is_a_lakes_on_its_tiles_the_tracks_elsewhere() {
        let mut tile_map = vec![0u8; 65536];
        for x in [10, 11, 12] {
            tile_map[5 * 256 + x] = 1;
        }
        tile_map[6 * 256 + 10] = 1;
        tile_map[255 * 256 + 255] = 2;
        let mut level_ft = vec![0f32; 256];
        level_ft[1] = 40.5;
        level_ft[2] = 12.0;
        let lakes = Some(LakeMap { tile_map: &tile_map, cells: 256, level_ft: &level_ft });
        assert_eq!(lake_at(lakes, 330.0, 170.0), 1);
        assert_eq!(water_level_at(lakes, 330.0, 170.0, Some(5.0)), Some(40.5));
        assert_eq!(water_level_at(lakes, 330.0, 230.0, Some(5.0)), Some(5.0));
        assert_eq!(water_level_at(lakes, -10.0, -10.0, None), Some(12.0));
        assert_eq!(water_level_at(None, 0.0, 0.0, Some(7.0)), Some(7.0));
    }

    #[test]
    fn lakes_share_the_base_planes_reflection_within_10_ft_of_it() {
        let plan = lake_reflection_plan(&[5.0, 8.0, 15.0, 15.0, 30.0, 60.0], Some(4.0));
        assert_eq!(LAKE_OWN_PASS_FT, 10.0);
        assert_eq!(plan.base, Some(4.0));
        assert_eq!(plan.shared, [5.0, 8.0]);
        assert_eq!(plan.own_pass, [15.0, 30.0]);
        assert_eq!(plan.unserved, [60.0]);
        assert_eq!(lake_reflection_plan(&[5.0, 8.0, 15.0, 15.0, 30.0, 60.0], None).base, Some(5.0));
    }
}
