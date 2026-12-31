//! What the trucks throw up and leave behind, for "Rich particles" (docs/VISUALS.md, "Particles"). Ports OpenMTM2
//! `src/game/particles.js`. The game draws dust as twelve frames of a sprite and nothing else (MONSTER_EXE_ANALYSIS.md
//! 14); with the switch on, what a wheel throws follows what it stands on, and everything thrown is lit by the scene's
//! light and veiled by its fog.
//!
//! Two sorts of particle. A puff is a soft cloud that swells, drifts and thins: dust, smoke, the powder of snow, the
//! mist of water. A streak is a small hard thing in flight, drawn out along its way: a spark, a drop, a chip of ice or
//! packed snow, a clod, a bubble under water.
//!
//! When a tire raises dust is still the game's rule (`tire_effects::dust_puffs`). All else here is the port's.

use crate::sound_model::{skid_amount, SurfaceFamily};
use crate::tire_effects::MPH_PER_FTS;

const RAIN: i32 = 4;
const SNOW: i32 = 5;
/// The `.TTY` ground types that are what they are in any weather (MTM2_PHYSICS.md 2.3).
const TYPE_CEMENT: i32 = 1;
const TYPE_MUD: i32 = 4;
const TYPE_SAND: i32 = 5;
const TYPE_GRASS: i32 = 6;
const TYPE_ICE: i32 = 8;
const TYPE_SNOW: i32 = 9;

/// How many of each the scene holds at once (`PUFF_POOL`, `STREAK_POOL`); a headset throws `LITE_SHARE` of the puffs.
pub const PUFF_POOL: usize = 1536;
pub const STREAK_POOL: usize = 4096;
pub const LITE_SHARE: f64 = 0.5;

/// A puff's kind (`PUFF_KINDS`): `tone` the colour of what it is made of (linear, as lit by white light), `ground` how
/// much of the ground's own colour dust takes instead, `size_ft` its radius at birth (from, to), `grow_ft` what its radius
/// gains over its life, `squash` its height over its width, `life_s` how long it lasts, `opacity` how much it hides at
/// its thickest, `rise_ft_per_s` how it climbs (or sinks), `drag` how fast it loses the speed it was thrown with, per
/// second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PuffKind {
    pub tone: [f64; 3],
    pub ground: f64,
    pub size_ft: [f64; 2],
    pub grow_ft: f64,
    pub squash: f64,
    pub life_s: [f64; 2],
    pub opacity: f64,
    pub rise_ft_per_s: f64,
    pub drag: f64,
}

/// The puffs by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Puff {
    Dust,
    Smoke,
    Powder,
    Mist,
    Rubber,
}

pub const PUFF_DUST: PuffKind = PuffKind { tone: [0.4, 0.31, 0.22], ground: 0.5, size_ft: [1.8, 2.6], grow_ft: 6.5, squash: 0.75, life_s: [1.7, 3.1], opacity: 0.42, rise_ft_per_s: 1.2, drag: 2.2 };
pub const PUFF_SMOKE: PuffKind = PuffKind { tone: [0.11, 0.11, 0.12], ground: 0.0, size_ft: [1.5, 2.2], grow_ft: 5.0, squash: 1.0, life_s: [1.3, 2.4], opacity: 0.46, rise_ft_per_s: 3.6, drag: 1.6 };
pub const PUFF_POWDER: PuffKind = PuffKind { tone: [1.2, 1.24, 1.3], ground: 0.0, size_ft: [1.3, 2.0], grow_ft: 4.6, squash: 0.8, life_s: [0.8, 1.5], opacity: 0.5, rise_ft_per_s: -1.2, drag: 2.6 };
/// Fine spray off a wet tread: low and flat, and so fine that the air takes what it was thrown with at once (`MIST`).
pub const PUFF_MIST: PuffKind = PuffKind { tone: [0.95, 1.0, 1.06], ground: 0.0, size_ft: [0.7, 1.2], grow_ft: 3.0, squash: 0.5, life_s: [0.7, 1.3], opacity: 0.11, rise_ft_per_s: 0.4, drag: 6.0 };
/// The smoke of a tire that slides on hard ground: pale, and thinner than a crash's.
pub const PUFF_RUBBER: PuffKind = PuffKind { tone: [0.5, 0.5, 0.52], ground: 0.0, size_ft: [1.6, 2.4], grow_ft: 6.0, squash: 0.85, life_s: [1.4, 2.8], opacity: 0.2, rise_ft_per_s: 2.4, drag: 2.0 };

impl Puff {
    pub const ALL: [Puff; 5] = [Puff::Dust, Puff::Smoke, Puff::Powder, Puff::Mist, Puff::Rubber];
    pub fn kind(self) -> &'static PuffKind {
        match self {
            Puff::Dust => &PUFF_DUST,
            Puff::Smoke => &PUFF_SMOKE,
            Puff::Powder => &PUFF_POWDER,
            Puff::Mist => &PUFF_MIST,
            Puff::Rubber => &PUFF_RUBBER,
        }
    }
}

/// Thick dust (docs/VISUALS.md, "How a puff is drawn"): the puffs are `heavy` from `heavy_from` pictures' worth of
/// squares, and until they are back under `heavy_until`, drawn into a picture `shrink` times smaller each way (`OVER`).
pub struct Over {
    pub heavy_from: f64,
    pub heavy_until: f64,
    pub shrink: u32,
}
pub const OVER: Over = Over { heavy_from: 3.0, heavy_until: 2.0, shrink: 4 };

/// Whether puffs whose squares cover `load` pictures' worth are heavy, given whether they `were` a frame ago
/// (`overIsHeavy`).
pub fn over_is_heavy(were: bool, load: f64) -> bool {
    load >= if were { OVER.heavy_until } else { OVER.heavy_from }
}

/// How much of the picture a puff's square covers, 0 to 1 (`puffCover`): its middle `x` to the right of the eye, `y`
/// above it and `depth` ahead of it, feet, and `radius` across; `focal` the view's focal length against half its height,
/// `aspect` its width over its height, `near` its near plane. All of it when the eye is in the puff or nearly.
pub fn puff_cover(x: f64, y: f64, depth: f64, radius: f64, focal: f64, aspect: f64, near: f64) -> f64 {
    let dist = (x * x + y * y + depth * depth).sqrt();
    if dist - radius <= near * 3.0 {
        return 1.0;
    }
    if depth <= near {
        return 0.0;
    }
    let half = radius / (dist * dist - radius * radius).sqrt() * 1.02 * (dist / depth);
    let half_y = half * focal;
    let half_x = half_y / aspect;
    let at_x = (x / depth) * focal / aspect;
    let at_y = (y / depth) * focal;
    let wide = (at_x + half_x).min(1.0) - (at_x - half_x).max(-1.0);
    let tall = (at_y + half_y).min(1.0) - (at_y - half_y).max(-1.0);
    if wide > 0.0 && tall > 0.0 {
        wide * tall / 4.0
    } else {
        0.0
    }
}

/// Dust (`DUST`): a puff every `spacing_ft` a tire rolls for each of the game's puffs; a truck further than `far_ft`
/// from the eye lays them `far_spacing` times as far apart, each `far_scale` times the size. Ground that gives less than
/// `least` gives none; dust is `paler` than its ground.
pub struct DustRule {
    pub spacing_ft: f64,
    pub far_ft: f64,
    pub far_spacing: f64,
    pub far_scale: f64,
    pub least: f64,
    pub paler: f64,
}
pub const DUST: DustRule = DustRule { spacing_ft: 6.0, far_ft: 400.0, far_spacing: 2.0, far_scale: 1.3, least: 0.1, paler: 1.3 };

/// Mist (`MIST`): laid along the way a tire rolls from `from_mph` (`from_water_mph` wading), a puff every
/// `spacing_ft[0]`, closing to `spacing_ft[1]` from `full_mph`, carried with `carried` of the truck's velocity and up at
/// `up_ft_s`.
pub struct MistRule {
    pub from_mph: f64,
    pub from_water_mph: f64,
    pub full_mph: f64,
    pub spacing_ft: [f64; 2],
    pub carried: f64,
    pub up_ft_s: [f64; 2],
}
pub const MIST: MistRule = MistRule { from_mph: 14.0, from_water_mph: 12.0, full_mph: 50.0, spacing_ft: [6.0, 1.8], carried: 0.3, up_ft_s: [0.5, 2.5] };

/// What a wheel stands on (`footing`), for what it throws up and the track it leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stood {
    Water,
    Ice,
    Under,
    Puddle,
    Snow,
    Mud,
    Wet,
    Dust,
    Hard,
}

/// How far apart a tire running at `speed_ft_s` lays its mist on what it stands on, feet (`mistSpacingFt`); infinite
/// where it lays none (only on wet ground and wading).
pub fn mist_spacing_ft(speed_ft_s: f64, stood: Stood) -> f64 {
    let mph = speed_ft_s.abs() * MPH_PER_FTS;
    let from = if stood == Stood::Water { MIST.from_water_mph } else { MIST.from_mph };
    if mph.is_nan() || mph <= from || (stood != Stood::Wet && stood != Stood::Water) {
        return f64::INFINITY;
    }
    let fast = ((mph - from) / (MIST.full_mph - from)).min(1.0);
    MIST.spacing_ft[0] + (MIST.spacing_ft[1] - MIST.spacing_ft[0]) * fast
}

/// How much dust each ground type gives where its colour says it is dry and bare (`DUST_BY_TYPE`).
pub fn dust_by_type(kind: i32) -> f64 {
    match kind {
        1 => 0.3,
        2 => 1.0,
        4 => 0.3,
        5 => 1.0,
        6 => 0.35,
        7 => 0.6,
        12 => 0.45,
        _ => 0.0,
    }
}
/// The grey of the dust off Cement (concrete, asphalt), which takes nothing of the ground's colour.
pub const CEMENT_DUST_TONE: [f64; 3] = [0.4, 0.4, 0.41];

pub fn smoothstep(a: f64, b: f64, v: f64) -> f64 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How readily ground gives dust, 0 to 1, from its `.TTY` type and the mean colour of its texture (`tone`, linear;
/// without one, the type alone says) (`groundDust`): dark ground gives less, what grows holds the ground down, warm
/// colours are bare dry earth and grey is stone.
pub fn ground_dust(tone: Option<[f64; 3]>, kind: i32) -> f64 {
    let by_type = dust_by_type(kind);
    let Some([r, g, b]) = tone.filter(|_| kind != TYPE_CEMENT) else { return by_type };
    let light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if light.is_nan() || light <= 0.0 {
        return 0.0;
    }
    let most = r.max(g).max(b);
    let chroma = most - r.min(g).min(b);
    let hue = if chroma <= 0.0 {
        0.0
    } else if most == r {
        60.0 * (((g - b) / chroma) + 6.0).rem_euclid(6.0)
    } else if most == g {
        60.0 * ((b - r) / chroma + 2.0)
    } else {
        60.0 * ((r - g) / chroma + 4.0)
    };
    let dry = smoothstep(0.01, 0.075, light);
    let plants = smoothstep(45.0, 75.0, hue) * (1.0 - smoothstep(150.0, 180.0, hue)) * smoothstep(0.15, 0.4, chroma / most);
    let warm = smoothstep(0.0, 0.6, (r - b) / light);
    by_type * dry * (1.0 - 0.9 * plants) * (0.55 + 0.45 * warm)
}

/// How much of its dust ground gives in each weather (game/weather.js order) (`DUST_WEATHER`).
pub const DUST_WEATHER: [f64; 10] = [1.0, 1.0, 0.5, 0.35, 0.0, 0.0, 1.0, 0.8, 0.8, 1.0];

/// The weather's share of the dust, 1 for a weather out of the list.
pub fn dust_weather(weather: i32) -> f64 {
    DUST_WEATHER[crate::weather::plain_weather(weather) as usize] * DUST_WEATHER[crate::weather::dark_of(weather) as usize]
}

/// The colour of dust off ground of `family` and `type` whose texture's mean colour is `ground` (linear)
/// (`dustColour`): the type's own mixed half and half with the ground's colour made paler.
pub fn dust_colour(ground: Option<[f64; 3]>, family: SurfaceFamily, kind: i32) -> [f64; 3] {
    let own = dust_tone(family, kind);
    let share = PUFF_DUST.ground;
    match ground {
        Some(g) if kind != TYPE_CEMENT => std::array::from_fn(|k| own[k] + ((g[k] * DUST.paler + 0.02).min(1.0) - own[k]) * share),
        _ => own,
    }
}

/// The colour of the dust a ground type gives (`dustTone`): sand pale, mud dark, gravel and rock grey.
pub fn dust_tone(family: SurfaceFamily, kind: i32) -> [f64; 3] {
    match kind {
        TYPE_CEMENT => CEMENT_DUST_TONE,
        TYPE_SAND => [0.52, 0.44, 0.31],
        TYPE_MUD => [0.24, 0.18, 0.12],
        TYPE_GRASS => [0.34, 0.29, 0.19],
        _ if family == SurfaceFamily::Gravel => [0.38, 0.36, 0.33],
        _ => PUFF_DUST.tone,
    }
}

/// A spark's light as it leaves and as it goes out (`SPARKS`).
const SPARKS_HOT: [f64; 3] = [14.0, 9.0, 4.2];
const SPARKS_COLD: [f64; 3] = [1.3, 0.1, 0.01];

/// A streak's kind (`STREAK_KINDS`): `tone` its colour (a spark's its own light, `glow`, cooling to `cool`), `width_ft`,
/// `trail_s` how long a time of its flight it is drawn out over, `life_s`, `bounce` how much of its speed it keeps off
/// the ground (0: it ends there), `terminal_ft_s` toward which the air brakes it (none: it only falls), `rises` a bubble.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreakKind {
    pub tone: [f64; 3],
    pub cool: [f64; 3],
    pub ground: f64,
    pub glow: f64,
    pub width_ft: f64,
    pub trail_s: f64,
    pub life_s: [f64; 2],
    pub bounce: f64,
    pub opacity: f64,
    pub terminal_ft_s: Option<[f64; 2]>,
    pub rises: bool,
}

/// The streaks by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Streak {
    Spark,
    Drop,
    Chip,
    Clod,
    Bubble,
}

pub const STREAK_SPARK: StreakKind = StreakKind { tone: SPARKS_HOT, cool: SPARKS_COLD, ground: 0.0, glow: 1.0, width_ft: 0.11, trail_s: 0.0, life_s: [0.3, 1.0], bounce: 0.3, opacity: 1.0, terminal_ft_s: Some([30.0, 50.0]), rises: false };
pub const STREAK_DROP: StreakKind = StreakKind { tone: [0.72, 0.8, 0.88], cool: [0.0; 3], ground: 0.0, glow: 0.0, width_ft: 0.09, trail_s: 0.018, life_s: [0.7, 2.0], bounce: 0.0, opacity: 0.4, terminal_ft_s: Some([18.0, 30.0]), rises: false };
pub const STREAK_CHIP: StreakKind = StreakKind { tone: [0.92, 0.95, 1.0], cool: [0.0; 3], ground: 0.0, glow: 0.0, width_ft: 0.1, trail_s: 0.014, life_s: [0.5, 1.2], bounce: 0.2, opacity: 0.95, terminal_ft_s: None, rises: false };
pub const STREAK_CLOD: StreakKind = StreakKind { tone: [0.1, 0.075, 0.05], cool: [0.0; 3], ground: 0.35, glow: 0.0, width_ft: 0.13, trail_s: 0.012, life_s: [0.5, 1.3], bounce: 0.12, opacity: 1.0, terminal_ft_s: None, rises: false };
pub const STREAK_BUBBLE: StreakKind = StreakKind { tone: [0.8, 0.9, 0.96], cool: [0.0; 3], ground: 0.0, glow: 0.0, width_ft: 0.06, trail_s: 0.0, life_s: [14.0, 20.0], bounce: 0.0, opacity: 0.7, terminal_ft_s: None, rises: true };

impl Streak {
    pub const ALL: [Streak; 5] = [Streak::Spark, Streak::Drop, Streak::Chip, Streak::Clod, Streak::Bubble];
    pub fn kind(self) -> &'static StreakKind {
        match self {
            Streak::Spark => &STREAK_SPARK,
            Streak::Drop => &STREAK_DROP,
            Streak::Chip => &STREAK_CHIP,
            Streak::Clod => &STREAK_CLOD,
            Streak::Bubble => &STREAK_BUBBLE,
        }
    }
}

/// Bubbles (`BUBBLES`): `width_ft` across, rising at `rise_ft_s` from the smallest to the largest once the water has
/// taken what they were thrown with (by 1/e in `settle_s`), spiralling `turns_per_s` about a circle `spiral` of their own
/// width; a tire lets `clouds` go a tick from `from_mph` to `full_mph`, each of one to `cloud`, carried with `carried` of
/// the truck's velocity give or take `jitter_ft_s`.
pub struct BubbleRule {
    pub width_ft: [f64; 2],
    pub rise_ft_s: [f64; 2],
    pub settle_s: f64,
    pub turns_per_s: [f64; 2],
    pub spiral: f64,
    pub clouds: [f64; 2],
    pub from_mph: f64,
    pub full_mph: f64,
    pub cloud: f64,
    pub carried: f64,
    pub jitter_ft_s: f64,
}
pub const BUBBLES: BubbleRule = BubbleRule {
    width_ft: [0.025, 0.15],
    rise_ft_s: [0.75, 1.5],
    settle_s: 0.15,
    turns_per_s: [4.0, 1.5],
    spiral: 1.2,
    clouds: [0.15, 0.55],
    from_mph: 3.0,
    full_mph: 30.0,
    cloud: 4.0,
    carried: 0.2,
    jitter_ft_s: 1.0,
};

/// How wide a new bubble is, feet, from `random` in [0, 1): most of them small (`bubbleWidth`).
pub fn bubble_width(random: f64) -> f64 {
    BUBBLES.width_ft[0] + (BUBBLES.width_ft[1] - BUBBLES.width_ft[0]) * random * random
}

fn bubble_share(width_ft: f64) -> f64 {
    let [small, large] = BUBBLES.width_ft;
    ((width_ft - small) / (large - small)).clamp(0.0, 1.0)
}

/// How fast a bubble `width_ft` across rises, ft/s (`bubbleRiseFtS`).
pub fn bubble_rise_ft_s(width_ft: f64) -> f64 {
    BUBBLES.rise_ft_s[0] + (BUBBLES.rise_ft_s[1] - BUBBLES.rise_ft_s[0]) * bubble_share(width_ft)
}

/// How a bubble `width_ft` across climbs: its spiral's turns a second and radius, feet, none for the smallest
/// (`bubbleSpiral`).
pub fn bubble_spiral(width_ft: f64) -> (f64, f64) {
    let share = bubble_share(width_ft);
    (BUBBLES.turns_per_s[0] + (BUBBLES.turns_per_s[1] - BUBBLES.turns_per_s[0]) * share, BUBBLES.spiral * width_ft * smoothstep(0.1, 0.4, share))
}

/// A bubble's velocity after `dt` seconds rising at `rise_ft_s`: the water takes what it was thrown with
/// (`bubbleVelocity`).
pub fn bubble_velocity(vel: [f64; 3], dt: f64, rise_ft_s: f64) -> [f64; 3] {
    let keep = (-dt / BUBBLES.settle_s).exp();
    [vel[0] * keep, rise_ft_s + (vel[1] - rise_ft_s) * keep, vel[2] * keep]
}

/// Sparks (`SPARKS`): each of the game's sparks is `shower` flecks, the more the faster the two meet (to
/// `shower_full_ft_s`); a fleck is scattered by `jitter_ft_s` and up to `spread` of how fast they meet, kicked off the
/// surface by up to `kick_ft_s`; its light runs `hot`, `warm`, `cold` as it cools.
pub struct SparkRule {
    pub shower: [f64; 2],
    pub shower_full_ft_s: f64,
    pub jitter_ft_s: f64,
    pub spread: f64,
    pub kick_ft_s: f64,
    pub hot: [f64; 3],
    pub warm: [f64; 3],
    pub cold: [f64; 3],
}
pub const SPARKS: SparkRule = SparkRule { shower: [2.0, 5.0], shower_full_ft_s: 60.0, jitter_ft_s: 4.0, spread: 0.2, kick_ft_s: 4.0, hot: SPARKS_HOT, warm: [7.0, 2.4, 0.4], cold: SPARKS_COLD };

/// In the dark a shower of sparks lights what is about it (`SPARK_LIGHT`).
pub struct SparkLight {
    pub strength: f64,
    pub per_fleck: f64,
    pub most: f64,
    pub fade_s: f64,
    pub reach_ft: f64,
    pub within_ft: f64,
}
pub const SPARK_LIGHT: SparkLight = SparkLight { strength: 30.0, per_fleck: 0.08, most: 2.5, fade_s: 0.07, reach_ft: 35.0, within_ft: 250.0 };

/// How many flecks one of the game's sparks is, for a scrape at `speed_ft_s` (`sparkShower`).
pub fn spark_shower(speed_ft_s: f64, random: f64) -> u32 {
    let [few, many] = SPARKS.shower;
    let t = (speed_ft_s / SPARKS.shower_full_ft_s).clamp(0.0, 1.0);
    (few + (many - few) * t * (0.6 + 0.8 * random)).round() as u32
}

/// A fleck's velocity as it leaves, ft/s, game axes (`sparkVelocity`): the average of the truck's `vel` and what it
/// struck (`other`), scattered every way off the surface (`normal`); a blow (`hit`) scatters them twice as far.
pub fn spark_velocity(vel: [f64; 3], other: [f64; 3], normal: [f64; 3], hit: bool, random: &mut dyn FnMut() -> f64) -> [f64; 3] {
    let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    let n = if length > 1e-6 { normal.map(|c| c / length) } else { [0.0, 1.0, 0.0] };
    let meet = ((vel[0] - other[0]).powi(2) + (vel[1] - other[1]).powi(2) + (vel[2] - other[2]).powi(2)).sqrt();
    let up = random() * 2.0 - 1.0;
    let around = random() * std::f64::consts::TAU;
    let flat = (1.0 - up * up).sqrt();
    let mut way = [flat * around.cos(), up, flat * around.sin()];
    let into = way[0] * n[0] + way[1] * n[1] + way[2] * n[2];
    if into < 0.0 {
        way = std::array::from_fn(|k| way[k] - 2.0 * into * n[k]);
    }
    let scatter = SPARKS.jitter_ft_s + meet * SPARKS.spread * if hit { 2.0 } else { 1.0 } * random();
    let kick = SPARKS.kick_ft_s * random();
    std::array::from_fn(|k| (vel[k] + other[k]) / 2.0 + way[k] * scatter + n[k] * kick)
}

/// A fleck's velocity `dt` seconds on through the air under `gravity`, braked toward `terminal_ft_s`; the drag goes
/// with the square of its speed, taken implicitly (`sparkFlight`).
pub fn spark_flight(v: [f64; 3], dt: f64, terminal_ft_s: f64, gravity: f64) -> [f64; 3] {
    let (x, y, z) = (v[0], v[1] - gravity * dt, v[2]);
    let speed = (x * x + y * y + z * z).sqrt();
    let brake = 1.0 / (1.0 + (gravity * speed * dt) / (terminal_ft_s * terminal_ft_s));
    [x * brake, y * brake, z * brake]
}

/// A fleck's light at `heat` (1 as it leaves, to nothing as it goes out), linear (`sparkGlow`).
pub fn spark_glow(heat: f64) -> [f64; 3] {
    let h = heat.max(0.0);
    let SparkRule { hot, warm, cold, .. } = SPARKS;
    if h >= 0.6 {
        let t = ((h - 0.6) / 0.4).min(1.0);
        return std::array::from_fn(|k| warm[k] + (hot[k] - warm[k]) * t);
    }
    if h >= 0.25 {
        let t = (h - 0.25) / 0.35;
        return std::array::from_fn(|k| cold[k] + (warm[k] - cold[k]) * t);
    }
    let t = h / 0.25;
    cold.map(|c| c * t)
}

/// Snow that will settle this deep, feet, is what a wheel stands on (`SNOW_FOOTING_FT`).
pub const SNOW_FOOTING_FT: f64 = 0.2;
/// A tire whose top is this far under the water's surface, feet, or further, is under water (`SUBMERGED_FT`).
pub const SUBMERGED_FT: f64 = 0.3;
/// In Rain a wheel stands in a puddle where it is this deep or more, feet (`PUDDLE_FOOTING_FT`).
pub const PUDDLE_FOOTING_FT: f64 = 0.03;

/// Where a wheel stands, for `footing`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Ground {
    pub family: Option<SurfaceFamily>,
    pub kind: i32,
    pub weather: i32,
    pub snow_ft: f64,
    pub in_water: bool,
    pub submerged: bool,
    pub puddle_ft: f64,
}

/// What a wheel stands on (`footing`): the level's water (ice in Snow, under it when the tire is wholly under), a
/// puddle in Rain, snow, ice, mud and wet in Rain, dust and hard when dry (in Snow, uncovered ground is frozen hard).
pub fn footing(g: &Ground) -> Stood {
    if g.in_water {
        return if crate::weather::plain_weather(g.weather) == SNOW {
            Stood::Ice
        } else if g.submerged {
            Stood::Under
        } else {
            Stood::Water
        };
    }
    if crate::weather::plain_weather(g.weather) == RAIN && g.puddle_ft >= PUDDLE_FOOTING_FT {
        return Stood::Puddle;
    }
    if g.kind == TYPE_SNOW || (crate::weather::plain_weather(g.weather) == SNOW && g.snow_ft >= SNOW_FOOTING_FT) {
        return Stood::Snow;
    }
    if g.kind == TYPE_ICE {
        return Stood::Ice;
    }
    let soft = matches!(g.family, Some(SurfaceFamily::Dirt) | Some(SurfaceFamily::Gravel));
    if crate::weather::plain_weather(g.weather) == RAIN {
        return if soft { Stood::Mud } else { Stood::Wet };
    }
    if soft && crate::weather::plain_weather(g.weather) != SNOW {
        Stood::Dust
    } else {
        Stood::Hard
    }
}

/// What a wheel throws in one tick: a puff's kind or none, and how many streaks of which kind.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Throw {
    pub puff: Option<Puff>,
    pub streak: Option<Streak>,
    pub streaks: u32,
}
const NOTHING: Throw = Throw { puff: None, streak: None, streaks: 0 };

/// What one wheel on the ground throws in one tick (`DUST_TICK_S`) at `speed_ft_s` from what it stands on
/// (`tireThrows`). Dust is not decided here: `tire_effects::dust_puffs` says when a tire raises it.
pub fn tire_throws(stood: Stood, speed_ft_s: f64, random: &mut dyn FnMut() -> f64) -> Throw {
    let mph = speed_ft_s.abs() * MPH_PER_FTS;
    fn chance(random: &mut dyn FnMut() -> f64, p: f64) -> u32 {
        (random() < p) as u32
    }
    let mut odds = |p: f64| chance(random, p);
    match stood {
        Stood::Dust if mph > 22.0 => Throw { puff: None, streak: Some(Streak::Clod), streaks: odds(((mph - 22.0) / 50.0).min(0.7)) },
        Stood::Mud if mph > 8.0 => Throw { puff: None, streak: Some(Streak::Clod), streaks: 1 + odds((mph / 60.0).min(0.9)) },
        Stood::Wet if mph > 14.0 => Throw { puff: None, streak: Some(Streak::Drop), streaks: if mph > 22.0 { 1 + odds(0.5) } else { 0 } },
        Stood::Snow if mph > 5.0 => {
            let puff = (odds((0.3 + mph / 80.0).min(0.75)) == 1).then_some(Puff::Powder);
            Throw { puff, streak: Some(Streak::Chip), streaks: (mph / 24.0).floor() as u32 + odds(0.45) }
        }
        Stood::Ice if mph > 10.0 => {
            let puff = (mph > 30.0 && odds(0.2) == 1).then_some(Puff::Powder);
            Throw { puff, streak: Some(Streak::Chip), streaks: odds((mph / 70.0).min(0.6)) }
        }
        Stood::Under if mph > BUBBLES.from_mph => {
            let fast = ((mph - BUBBLES.from_mph) / (BUBBLES.full_mph - BUBBLES.from_mph)).min(1.0);
            let clouds = odds(BUBBLES.clouds[0] + (BUBBLES.clouds[1] - BUBBLES.clouds[0]) * fast);
            let n = if clouds == 1 { 1 + (random() * BUBBLES.cloud).floor() as u32 } else { 0 };
            Throw { puff: None, streak: Some(Streak::Bubble), streaks: n }
        }
        _ => NOTHING,
    }
}

/// Spray (`SPRAY`): `sheet` drops a side and `tread` drops off the tread a tick, from `from_mph` to all at `full_mph`,
/// in water `deep_ft` deep (shallower to `shallowest` of them, deeper up to `most`); a sheet's drops lie along a fan
/// (`ahead`, `outward`, `rise` from root to edge), a tread's leave with `tread_ahead` and `tread_rise`; each scattered by
/// `jitter_ft_s`; `veil` of a sheet's drawn large and faint, the rest small and plain; a puddle's take `muddy` of the
/// ground's colour.
pub struct SprayRule {
    pub from_mph: f64,
    pub full_mph: f64,
    pub sheet: [f64; 2],
    pub tread: [f64; 2],
    pub deep_ft: f64,
    pub shallowest: f64,
    pub most: f64,
    pub ahead: [f64; 2],
    pub outward: [f64; 2],
    pub rise: [f64; 2],
    pub tread_ahead: [f64; 2],
    pub tread_rise: [f64; 2],
    pub jitter_ft_s: f64,
    pub muddy: f64,
    pub veil: f64,
    pub veil_width_ft: [f64; 2],
    pub veil_opacity: f64,
    pub width_ft: [f64; 2],
    pub opacity: f64,
}
pub const SPRAY: SprayRule = SprayRule {
    from_mph: 4.0,
    full_mph: 45.0,
    sheet: [3.0, 18.0],
    tread: [1.0, 4.0],
    deep_ft: 0.15,
    shallowest: 0.35,
    most: 1.4,
    ahead: [0.75, 0.5],
    outward: [0.1, 0.3],
    rise: [0.1, 0.3],
    tread_ahead: [0.2, 0.5],
    tread_rise: [0.2, 0.4],
    jitter_ft_s: 0.7,
    muddy: 0.35,
    veil: 0.6,
    veil_width_ft: [0.2, 0.36],
    veil_opacity: 0.12,
    width_ft: [0.04, 0.08],
    opacity: 0.45,
};

/// How many drops a tire at `speed_ft_s` through water `depth_ft` deep throws in a tick: `(sheet, tread)`, `sheet` to
/// either side (`sprayDrops`).
pub fn spray_drops(speed_ft_s: f64, depth_ft: f64, random: &mut dyn FnMut() -> f64) -> (u32, u32) {
    let mph = speed_ft_s.abs() * MPH_PER_FTS;
    if mph.is_nan() || mph <= SPRAY.from_mph {
        return (0, 0);
    }
    let fast = ((mph - SPRAY.from_mph) / (SPRAY.full_mph - SPRAY.from_mph)).min(1.0);
    let deep = (depth_ft / SPRAY.deep_ft).clamp(SPRAY.shallowest, SPRAY.most);
    let mut some = |[few, many]: [f64; 2]| ((few + (many - few) * fast) * deep + random()).floor() as u32;
    let sheet = some(SPRAY.sheet);
    (sheet, some(SPRAY.tread))
}

/// A drop of spray's velocity as it leaves, ft/s, game axes (`sprayVelocity`): `vel` the truck's, `forward` its heading
/// (x, z), `side` 1 for the sheet to the tire's right, -1 the left, 0 off the tread.
pub fn spray_velocity(vel: [f64; 3], forward: [f64; 2], side: i32, random: &mut dyn FnMut() -> f64) -> [f64; 3] {
    let speed = vel[0].hypot(vel[2]);
    let at = random();
    let across = |[from, to]: [f64; 2]| from + (to - from) * at;
    let ahead = across(if side != 0 { SPRAY.ahead } else { SPRAY.tread_ahead });
    let rise = if side != 0 { across(SPRAY.rise) * (0.8 + 0.4 * random()) } else { SPRAY.tread_rise[0] + (SPRAY.tread_rise[1] - SPRAY.tread_rise[0]) * random() };
    let out = if side != 0 { across(SPRAY.outward) * side as f64 * speed } else { 0.0 };
    let mut jitter = || (random() - 0.5) * 2.0 * SPRAY.jitter_ft_s;
    let right = [forward[1], -forward[0]];
    let x = vel[0] * ahead + right[0] * out + jitter();
    let y = speed * rise + jitter();
    let z = vel[2] * ahead + right[1] * out + jitter();
    [x, y, z]
}

/// Rooster tails (`ROOSTER`): `drops` a tick from `from_ft_s` of tread to all at `full_ft_s`, times how much the tire
/// wades; up at `rise` of the tread's speed and along at `ahead` of the truck's, scattered by `spread_ft_s`; `veil` of
/// them large and faint.
pub struct RoosterRule {
    pub from_ft_s: f64,
    pub full_ft_s: f64,
    pub drops: [f64; 2],
    pub rise: [f64; 2],
    pub ahead: [f64; 2],
    pub spread_ft_s: f64,
    pub veil: f64,
    pub veil_width_ft: [f64; 2],
    pub veil_opacity: f64,
}
pub const ROOSTER: RoosterRule = RoosterRule { from_ft_s: 6.0, full_ft_s: 45.0, drops: [2.0, 10.0], rise: [0.3, 0.8], ahead: [0.5, 0.1], spread_ft_s: 2.5, veil: 0.6, veil_width_ft: [0.25, 0.5], veil_opacity: 0.13 };

/// How much a tire of radius `radius_ft` wades with its foot `wet_ft` under the water, 0 to 1 (`roosterWading`).
pub fn rooster_wading(wet_ft: f64, radius_ft: f64) -> f64 {
    smoothstep(0.15 * radius_ft, 0.7 * radius_ft, wet_ft) * (1.0 - smoothstep(1.5 * radius_ft, 2.1 * radius_ft, wet_ft))
}

/// How many drops of its rooster tail a tire whose tread runs at `tread_ft_s`, wading `wading`, throws in a tick
/// (`roosterDrops`).
pub fn rooster_drops(tread_ft_s: f64, wading: f64, random: f64) -> u32 {
    let fast = ((tread_ft_s.abs() - ROOSTER.from_ft_s) / (ROOSTER.full_ft_s - ROOSTER.from_ft_s)).clamp(0.0, 1.0);
    if fast.is_nan() || fast <= 0.0 || wading.is_nan() || wading <= 0.0 {
        return 0;
    }
    ((ROOSTER.drops[0] + (ROOSTER.drops[1] - ROOSTER.drops[0]) * fast) * wading + random).floor() as u32
}

/// A rooster tail's drop's velocity as it leaves (`roosterVelocity`).
pub fn rooster_velocity(vel: [f64; 3], tread_ft_s: f64, random: &mut dyn FnMut() -> f64) -> [f64; 3] {
    let at = random();
    let across = |[from, to]: [f64; 2]| from + (to - from) * at;
    let up = across(ROOSTER.rise) * tread_ft_s.abs();
    let ahead = across(ROOSTER.ahead);
    let mut jitter = || (random() - 0.5) * 2.0 * ROOSTER.spread_ft_s;
    let x = vel[0] * ahead + jitter();
    let y = up + jitter();
    let z = vel[2] * ahead + jitter();
    [x, y, z]
}

/// The colour of spray off a puddle over ground of colour `ground` (`muddyWater`).
pub fn muddy_water(ground: Option<[f64; 3]>) -> [f64; 3] {
    let water = STREAK_DROP.tone;
    match ground {
        Some(g) => std::array::from_fn(|k| water[k] + ((g[k] * 1.6 + 0.04).min(1.0) - water[k]) * SPRAY.muddy),
        None => water,
    }
}

/// A wheel off the ground this long, seconds, that comes down this fast, ft/s, has landed.
pub const LANDING_AIR_S: f64 = 0.18;
pub const LANDING_MIN_FT_PER_S: f64 = 6.0;

/// What a landing throws: `puffs` of `puff`, `streaks` of `streak`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    pub puff: Option<Puff>,
    pub puffs: u32,
    pub streak: Streak,
    pub streaks: u32,
}

/// What a wheel throws as it lands at `fall_ft_per_s` on what it stands on, or none for a touch too light
/// (`landingThrows`).
pub fn landing_throws(stood: Stood, fall_ft_per_s: f64) -> Option<Landing> {
    if fall_ft_per_s.is_nan() || fall_ft_per_s < LANDING_MIN_FT_PER_S {
        return None;
    }
    let hard = ((fall_ft_per_s - LANDING_MIN_FT_PER_S) / 34.0).min(1.0);
    let some = |few: f64, many: f64| (few + (many - few) * hard).round() as u32;
    let l = |puff, puffs, streak, streaks| Some(Landing { puff, puffs, streak, streaks });
    match stood {
        Stood::Dust => l(Some(Puff::Dust), some(3.0, 9.0), Streak::Clod, some(5.0, 18.0)),
        Stood::Mud => l(None, 0, Streak::Clod, some(7.0, 22.0)),
        Stood::Wet => l(Some(Puff::Mist), some(2.0, 6.0), Streak::Drop, some(6.0, 18.0)),
        Stood::Snow => l(Some(Puff::Powder), some(4.0, 10.0), Streak::Chip, some(6.0, 20.0)),
        Stood::Ice => l(Some(Puff::Powder), some(1.0, 4.0), Streak::Chip, some(8.0, 24.0)),
        Stood::Water => l(Some(Puff::Mist), some(4.0, 9.0), Streak::Drop, some(12.0, 34.0)),
        Stood::Under => l(None, 0, Streak::Bubble, some(4.0, 14.0)),
        Stood::Puddle => l(None, 0, Streak::Drop, some(12.0, 32.0)),
        Stood::Hard => None,
    }
}

/// What the drawing tells tracks apart by (`TRACK_KINDS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TrackKind {
    Dust = 0,
    Snow = 1,
    Mud = 2,
    Ice = 3,
    Rubber = 4,
}

/// How a rut is drawn (`RUT`): earth and mud are darkened (`earth`, `mud`: between the lugs and under them), the foot of
/// each wall by `wall` besides; snow under `thin_snow_ft[0]` is cut through, from `[1]` packed; rubber takes `rubber` of
/// the ground's light at a full slide; a sliding tire digs `slide_deeper` darker again; under standing water `under_water`
/// of it is hidden, the second share from `under_water_ft` deep.
pub struct RutRule {
    pub earth: [f64; 2],
    pub mud: [f64; 2],
    pub wall: f64,
    pub thin_snow_ft: [f64; 2],
    pub rubber: f64,
    pub slide_deeper: f64,
    pub under_water: [f64; 2],
    pub under_water_ft: f64,
}
pub const RUT: RutRule = RutRule { earth: [0.2, 0.42], mud: [0.3, 0.5], wall: 0.1, thin_snow_ft: [0.12, 0.34], rubber: 0.5, slide_deeper: 0.5, under_water: [0.6, 0.97], under_water_ft: 0.08 };

/// How a tire ploughs deep snow (`PLOUGH`).
pub struct PloughRule {
    pub packed_ft: f64,
    pub packed: f64,
    pub berm: f64,
    pub berm_ft: f64,
    pub wall_lean: f64,
    pub lip_ft: f64,
}
pub const PLOUGH: PloughRule = PloughRule { packed_ft: 0.06, packed: 0.12, berm: 0.7, berm_ft: 0.9, wall_lean: 0.35, lip_ft: 0.2 };

/// The ploughed snow is drawn from one map of it (`PLOUGH_MAP`, render/tire-tracks.js `createPloughMap`), so that ruts
/// that cross or run side by side make one surface: `side` points a side, `texel_ft` feet apart, about the eye. In it a
/// ridge is heaped in clumps from `clumps[0]` to `clumps[1]` of its height, and a rut's rim stands in from its edge by
/// `rim_ft` and up to `ragged_ft` more, ragged along the way. A rut's wall is the tire's rounded shoulder: never narrower
/// than `shoulder_ft`, however shallow. The eye's line into a rut is followed down through the map in `steps` and found
/// to within `refine` halvings more, for at most `reach_ft`; where the map ends, `edge` of the way in from either side,
/// each rut is drawn by itself again, its walls lit as leaning `wall_lit` up for each foot across: what the map's slope
/// makes of a wall, taken as it is across more than the wall's width. The map is drawn again when a piece of rut is
/// laid, when the eye has gone `redraw_ft` from where it was drawn about, and every `redraw_s` besides (the snow
/// deepens).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PloughMapRule {
    pub side: u32,
    pub texel_ft: f64,
    pub clumps: [f64; 2],
    pub rim_ft: f64,
    pub ragged_ft: f64,
    pub shoulder_ft: f64,
    pub steps: u32,
    pub refine: u32,
    pub reach_ft: f64,
    pub edge: f64,
    pub redraw_ft: f64,
    pub redraw_s: f64,
    pub wall_lit: f64,
}
pub const PLOUGH_MAP: PloughMapRule = PloughMapRule {
    side: 2048,
    texel_ft: 0.25,
    clumps: [0.65, 1.35],
    rim_ft: 0.1,
    ragged_ft: 0.3,
    shoulder_ft: 0.4,
    steps: 14,
    refine: 5,
    reach_ft: 10.0,
    edge: 0.06,
    redraw_ft: 16.0,
    redraw_s: 0.25,
    wall_lit: 0.7,
};

/// What a tire pressing `press` hard leaves in snow `snow_ft` deep (`snowTrench`): the packed floor over the bare
/// ground, the ridges over the snow, the trench's depth under the ridges' tops.
pub fn snow_trench(snow_ft: f64, press: f64) -> (f64, f64, f64) {
    let snow = snow_ft.max(0.0);
    let floor_ft = snow.min(PLOUGH.packed_ft + PLOUGH.packed * snow);
    let berm_ft = PLOUGH.berm * (snow - floor_ft) * press.clamp(0.0, 1.0);
    (floor_ft, berm_ft, snow + berm_ft - floor_ft)
}

/// How hard a tire presses its rut where standing water `puddle_ft` deep lies under it (`puddleRut`).
pub fn puddle_rut(puddle_ft: f64) -> f64 {
    (1.0 - puddle_ft.max(0.0) / PUDDLE_FOOTING_FT).max(0.0)
}

/// The kind of track a tire leaves on what it stands on, or none (`trackKind`): rubber where it slides on hard ground.
pub fn track_kind(stood: Option<Stood>, sliding: f64) -> Option<TrackKind> {
    match stood? {
        Stood::Hard => (sliding > 0.0).then_some(TrackKind::Rubber),
        Stood::Dust => Some(TrackKind::Dust),
        Stood::Snow => Some(TrackKind::Snow),
        Stood::Mud => Some(TrackKind::Mud),
        Stood::Ice => Some(TrackKind::Ice),
        _ => None,
    }
}
/// A track is this wide, feet, and its tread repeats every this many feet along it.
pub const TRACK_WIDTH_FT: f64 = 2.7;
pub const TREAD_REPEAT_FT: f64 = 4.0;
/// Tracks fade out between these distances from the eye, feet (`TRACK_FADE_FT`).
pub const TRACK_FADE_FT: [f64; 2] = [900.0, 1500.0];

/// A tire is seen to slide from this much of the game's measure of a skid (`SLIDE_SHOWS`).
pub const SLIDE_SHOWS: f64 = 0.25;
/// A tire is seen to spin when its tread outruns the ground by this, ft/s, in full at `SPIN_FULL_FT_S` more.
pub const SPIN_SHOWS_FT_S: f64 = 7.0;
pub const SPIN_FULL_FT_S: f64 = 28.0;

/// The simulation's tire, for `slide_amount`: on the ground, its grip, the force through it, its spin (rad/s) and the
/// radius it rolls on.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SimTire {
    pub on_ground: bool,
    pub grip: f64,
    pub force: [f64; 3],
    pub spin: f64,
    pub rolls: Option<f64>,
}

/// How hard a tire slides or spins, 0 to 1 (`slideAmount`); without the simulation's tire (a replay) by how fast the
/// truck slips sideways.
pub fn slide_amount(tire: Option<&SimTire>, radius_ft: f64, forward_ft_s: f64, sideways_ft_s: f64) -> f64 {
    let Some(t) = tire else { return ((sideways_ft_s.abs() - 7.0) / 20.0).clamp(0.0, 1.0) };
    if !t.on_ground {
        return 0.0;
    }
    let slide = ((skid_amount(true, t.grip, [t.force[0], 0.0, 0.0]) - SLIDE_SHOWS) / (1.0 - SLIDE_SHOWS)).max(0.0);
    let spin = ((t.spin.abs() * t.rolls.unwrap_or(radius_ft) - forward_ft_s.abs() - SPIN_SHOWS_FT_S) / SPIN_FULL_FT_S).max(0.0);
    slide.max(spin).clamp(0.0, 1.0)
}

/// On hard ground a tire is seen to slide only from this much (`HARD_SLIDE_FROM`); a full slide there smokes with these
/// odds a tick (`HARD_SMOKE`).
pub const HARD_SLIDE_FROM: f64 = 0.4;
pub const HARD_SMOKE: f64 = 0.255;
/// How hard a tire that slides `sliding` is seen to on hard ground (`hardSlide`).
pub fn hard_slide(sliding: f64) -> f64 {
    ((sliding - HARD_SLIDE_FROM) / (1.0 - HARD_SLIDE_FROM)).clamp(0.0, 1.0)
}
/// A tire pulling away asks all the road has to `LAUNCH_FULL_MPH`, and none from `LAUNCH_NONE_MPH` (`LAUNCH`).
pub const LAUNCH_FULL_MPH: f64 = 15.0;
pub const LAUNCH_NONE_MPH: f64 = 35.0;

/// How much more a tire asks of the road than it holds, 0 to 1, for the dust pavement gives only then (`gripDemand`).
pub fn grip_demand(tire: Option<&SimTire>, radius_ft: f64, forward_ft_s: f64, sideways_ft_s: f64) -> f64 {
    let sliding = slide_amount(tire, radius_ft, forward_ft_s, sideways_ft_s);
    let Some(t) = tire.filter(|t| t.on_ground) else { return hard_slide(sliding) };
    let mph = forward_ft_s.abs() * MPH_PER_FTS;
    let starting = ((LAUNCH_NONE_MPH - mph) / (LAUNCH_NONE_MPH - LAUNCH_FULL_MPH)).clamp(0.0, 1.0);
    hard_slide(sliding.max(starting * skid_amount(true, t.grip, t.force)))
}

/// What a sliding or spinning tire throws in one tick besides what a rolling one does (`slideThrows`).
pub fn slide_throws(stood: Stood, sliding: f64, random: &mut dyn FnMut() -> f64) -> Throw {
    if sliding.is_nan() || sliding <= 0.0 {
        return NOTHING;
    }
    let mut odds = |p: f64| random() < p;
    let round = |v: f64| v.round() as u32;
    match stood {
        Stood::Hard => Throw { puff: odds(HARD_SMOKE * hard_slide(sliding)).then_some(Puff::Rubber), streak: None, streaks: 0 },
        Stood::Wet => {
            let puff = odds(0.5 * sliding).then_some(Puff::Mist);
            Throw { puff, streak: Some(Streak::Drop), streaks: odds(sliding) as u32 }
        }
        Stood::Dust => Throw { puff: odds(0.35 + 0.6 * sliding).then_some(Puff::Dust), streak: Some(Streak::Clod), streaks: 1 + round(2.0 * sliding) },
        Stood::Mud => Throw { puff: None, streak: Some(Streak::Clod), streaks: 2 + round(3.0 * sliding) },
        Stood::Snow => Throw { puff: odds(0.4 + 0.5 * sliding).then_some(Puff::Powder), streak: Some(Streak::Chip), streaks: 1 + round(2.0 * sliding) },
        Stood::Ice => {
            let puff = odds(0.3 * sliding).then_some(Puff::Powder);
            Throw { puff, streak: Some(Streak::Chip), streaks: 1 + odds(sliding) as u32 }
        }
        Stood::Water => Throw { puff: odds(0.6).then_some(Puff::Mist), streak: Some(Streak::Drop), streaks: 2 + round(3.0 * sliding) },
        Stood::Under => Throw { puff: None, streak: Some(Streak::Bubble), streaks: 1 + round(3.0 * sliding) },
        Stood::Puddle => Throw { puff: None, streak: Some(Streak::Drop), streaks: 2 + round(2.0 * sliding) },
    }
}

/// What a hull that scrapes along the ground raises in place of the game's dark smoke (`scrapePuff`).
pub fn scrape_puff(stood: Stood) -> Option<Puff> {
    match stood {
        Stood::Dust => Some(Puff::Dust),
        Stood::Snow | Stood::Ice => Some(Puff::Powder),
        Stood::Hard => Some(Puff::Smoke),
        _ => None,
    }
}

/// What a hull throws where it scrapes or strikes (`scrapeThrows`): sparks from what is hard, clods from earth, chips
/// from snow and ice, bubbles under water.
pub fn scrape_throws(on_ground: bool, under_water: bool, on_ice: bool, family: SurfaceFamily, kind: i32, weather: i32, snow_ft: f64) -> Streak {
    if under_water {
        return Streak::Bubble;
    }
    if !on_ground {
        return Streak::Spark;
    }
    let stood = footing(&Ground { family: Some(family), kind, weather, snow_ft, in_water: on_ice && crate::weather::plain_weather(weather) == SNOW, ..Default::default() });
    if stood == Stood::Snow || stood == Stood::Ice {
        return Streak::Chip;
    }
    if stood == Stood::Hard || stood == Stood::Wet || family == SurfaceFamily::Gravel {
        return Streak::Spark;
    }
    Streak::Clod
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound_model::surface_family;

    const CEMENT: i32 = 1;
    const DIRT: i32 = 2;
    const MUD: i32 = 4;
    const SAND: i32 = 5;
    const GRASS: i32 = 6;
    const GRAVEL: i32 = 7;
    const ICE: i32 = 8;
    const SNOWT: i32 = 9;
    const METAL: i32 = 10;
    const ROCKS: i32 = 12;
    const CLEAR: i32 = 0;
    const SNOWING: i32 = 5;

    fn mph(v: f64) -> f64 {
        v / MPH_PER_FTS
    }
    fn on(kind: i32, g: Ground) -> Stood {
        footing(&Ground { family: Some(surface_family(kind)), kind, ..g })
    }
    fn g() -> Ground {
        Ground::default()
    }
    fn lcg(seed: u64) -> impl FnMut() -> f64 {
        let mut s = seed;
        move || {
            s = (s * 16807) % 2147483647;
            s as f64 / 2147483647.0
        }
    }

    #[test]
    fn what_a_wheel_stands_on_follows_the_ground_the_weather_the_snow_and_the_water() {
        for kind in [DIRT, MUD, SAND, GRASS, GRAVEL, ROCKS] {
            assert_eq!(on(kind, g()), Stood::Dust, "type {kind}");
        }
        for kind in [CEMENT, METAL] {
            assert_eq!(on(kind, g()), Stood::Hard);
        }
        assert_eq!(on(DIRT, Ground { weather: RAIN, ..g() }), Stood::Mud);
        assert_eq!(on(CEMENT, Ground { weather: RAIN, ..g() }), Stood::Wet);
        assert_eq!(on(SNOWT, g()), Stood::Snow);
        assert_eq!(on(ICE, Ground { weather: RAIN, ..g() }), Stood::Ice);
        assert_eq!(on(CEMENT, Ground { weather: SNOWING, snow_ft: 0.25, ..g() }), Stood::Snow);
        assert_eq!(on(DIRT, Ground { weather: SNOWING, snow_ft: 0.15, ..g() }), Stood::Hard);
        assert_eq!(on(DIRT, Ground { weather: CLEAR, snow_ft: 0.5, ..g() }), Stood::Dust);
        assert_eq!(on(DIRT, Ground { in_water: true, ..g() }), Stood::Water);
        assert_eq!(on(DIRT, Ground { weather: SNOWING, snow_ft: 1.0, in_water: true, ..g() }), Stood::Ice);
        assert_eq!(on(DIRT, Ground { in_water: true, submerged: true, ..g() }), Stood::Under);
        assert_eq!(on(DIRT, Ground { weather: SNOWING, in_water: true, submerged: true, ..g() }), Stood::Ice);
        assert_eq!(on(CEMENT, Ground { weather: RAIN, puddle_ft: 0.1, ..g() }), Stood::Puddle);
        assert_eq!(on(DIRT, Ground { weather: RAIN, puddle_ft: 0.01, ..g() }), Stood::Mud);
        assert_eq!(on(DIRT, Ground { weather: CLEAR, puddle_ft: 0.1, ..g() }), Stood::Dust);
    }

    #[test]
    fn a_puff_is_a_cloud_and_a_streak_a_small_hard_thing() {
        for p in Puff::ALL {
            let k = p.kind();
            assert!(k.size_ft[0] < k.size_ft[1] && k.grow_ft > k.size_ft[1], "{p:?}");
            assert!(k.life_s[0] < k.life_s[1] && k.opacity > 0.0 && k.opacity <= 0.6 && k.drag > 0.0);
            assert!(k.squash > 0.0 && k.squash <= 1.0);
        }
        assert_eq!(PUFF_DUST.squash, 0.75);
        assert_eq!(PUFF_SMOKE.squash, 1.0);
        assert!(PUFF_POWDER.tone.iter().all(|c| *c > 1.0));
        const { assert!(PUFF_DUST.rise_ft_per_s > 0.0 && PUFF_SMOKE.rise_ft_per_s > PUFF_DUST.rise_ft_per_s && PUFF_POWDER.rise_ft_per_s < 0.0) };
        assert_eq!(STREAK_SPARK.glow, 1.0);
        assert_eq!(STREAK_SPARK.tone, SPARKS.hot);
        const { assert!(STREAK_DROP.trail_s > STREAK_CHIP.trail_s && STREAK_CHIP.trail_s > STREAK_CLOD.trail_s) };
        const { assert!(STREAK_BUBBLE.rises && STREAK_BUBBLE.bounce == 0.0) };
        const { assert!(PUFF_POOL >= 1000 && STREAK_POOL >= 2000) };
    }

    #[test]
    fn dust_is_the_colour_of_its_ground() {
        let b = |c: [f64; 3]| c[0] + c[1] + c[2];
        use SurfaceFamily::*;
        assert!(b(dust_tone(Dirt, SAND)) > b(dust_tone(Dirt, DIRT)));
        assert!(b(dust_tone(Dirt, MUD)) < b(dust_tone(Dirt, DIRT)));
        let gravel = dust_tone(Gravel, GRAVEL);
        assert!(gravel[0] - gravel[2] < 0.06);
        assert_eq!(dust_colour(Some([0.5, 0.2, 0.1]), Cement, 1), dust_tone(Cement, 1));
        assert_eq!(ground_dust(Some([0.02, 0.02, 0.02]), 1), ground_dust(None, 1));
        let tan = [0.3, 0.19, 0.09];
        let dark = [0.02, 0.015, 0.01];
        let green = [0.08, 0.155, 0.03];
        let straw = [0.22, 0.205, 0.06];
        let grey = [0.2, 0.2, 0.2];
        assert!(ground_dust(Some(tan), DIRT) > 0.99);
        assert!(ground_dust(Some(dark), DIRT) < 0.05);
        let dark_dirt = [0.05, 0.037, 0.031];
        let d = ground_dust(Some(dark_dirt), DIRT);
        assert!(d > 0.3 && d < 0.6, "{d}");
        assert!(ground_dust(Some(green), GRASS) < DUST.least);
        assert!(ground_dust(Some(green), DIRT) < 0.15);
        assert!(ground_dust(Some(straw), GRASS) > 0.2);
        assert!((ground_dust(Some(grey), DIRT) - 0.55).abs() < 0.01);
        assert_eq!(ground_dust(Some([0.0; 3]), DIRT), 0.0);
        for kind in [ICE, SNOWT, METAL, 0] {
            assert_eq!(ground_dust(None, kind), 0.0);
        }
        assert_eq!(DUST_WEATHER, [1.0, 1.0, 0.5, 0.35, 0.0, 0.0, 1.0, 0.8, 0.8, 1.0]);
        let red = dust_colour(Some([0.35, 0.12, 0.06]), Dirt, DIRT);
        let plain = dust_tone(Dirt, DIRT);
        assert!(red[0] - red[2] > plain[0] - plain[2]);
        assert!((dust_colour(Some(tan), Dirt, DIRT)[0] - (plain[0] + (tan[0] * DUST.paler + 0.02 - plain[0]) * 0.5)).abs() < 1e-9);
    }

    #[test]
    fn what_a_wheel_throws_each_tick() {
        let mut always = || 0.0;
        let mut never = || 0.999;
        assert_eq!(tire_throws(Stood::Hard, mph(80.0), &mut always), NOTHING);
        for s in [Stood::Dust, Stood::Mud, Stood::Wet, Stood::Snow, Stood::Ice, Stood::Water] {
            assert_eq!(tire_throws(s, mph(2.0), &mut always).streaks, 0);
        }
        assert_eq!(tire_throws(Stood::Dust, mph(40.0), &mut always), Throw { puff: None, streak: Some(Streak::Clod), streaks: 1 });
        assert_eq!(tire_throws(Stood::Dust, mph(40.0), &mut never).streaks, 0);
        assert_eq!(tire_throws(Stood::Mud, mph(10.0), &mut always), Throw { puff: None, streak: Some(Streak::Clod), streaks: 2 });
        assert_eq!(tire_throws(Stood::Wet, mph(30.0), &mut never).streaks, 1);
        assert_eq!(tire_throws(Stood::Snow, mph(50.0), &mut always), Throw { puff: Some(Puff::Powder), streak: Some(Streak::Chip), streaks: 3 });
        assert_eq!(tire_throws(Stood::Snow, mph(50.0), &mut never).streaks, 2);
        assert_eq!(tire_throws(Stood::Ice, mph(40.0), &mut always).puff, Some(Puff::Powder));
        assert_eq!(tire_throws(Stood::Water, mph(90.0), &mut always).streaks, 0);
        for v in [3.0, 8.0, 30.0, 60.0] {
            assert_eq!(tire_throws(Stood::Puddle, mph(v), &mut always), NOTHING);
        }
    }

    #[test]
    fn mist_is_laid_closer_the_faster() {
        assert_eq!(mist_spacing_ft(mph(13.0), Stood::Wet), f64::INFINITY);
        assert!(mist_spacing_ft(mph(13.0), Stood::Water).is_finite());
        assert!((mist_spacing_ft(mph(50.0), Stood::Wet) - MIST.spacing_ft[1]).abs() < 1e-9);
        for s in [Stood::Mud, Stood::Puddle, Stood::Dust, Stood::Hard, Stood::Snow, Stood::Under] {
            assert_eq!(mist_spacing_ft(mph(40.0), s), f64::INFINITY);
        }
        const { assert!(PUFF_MIST.size_ft[1] + PUFF_MIST.grow_ft <= 4.5) };
    }

    #[test]
    fn landings_throw_more_the_harder() {
        assert_eq!(landing_throws(Stood::Dust, 5.9), None);
        assert_eq!(landing_throws(Stood::Hard, 30.0), None);
        assert_eq!(landing_throws(Stood::Dust, 6.0), Some(Landing { puff: Some(Puff::Dust), puffs: 3, streak: Streak::Clod, streaks: 5 }));
        assert_eq!(landing_throws(Stood::Dust, 40.0), Some(Landing { puff: Some(Puff::Dust), puffs: 9, streak: Streak::Clod, streaks: 18 }));
        assert_eq!(landing_throws(Stood::Dust, 400.0), landing_throws(Stood::Dust, 40.0));
        assert_eq!(landing_throws(Stood::Water, 40.0).unwrap().streaks, 34);
        assert_eq!(landing_throws(Stood::Ice, 6.0), Some(Landing { puff: Some(Puff::Powder), puffs: 1, streak: Streak::Chip, streaks: 8 }));
        assert_eq!(landing_throws(Stood::Under, 30.0).unwrap().puffs, 0);
    }

    #[test]
    fn tracks_and_ruts() {
        assert_eq!(track_kind(Some(Stood::Dust), 0.0), Some(TrackKind::Dust));
        for s in [Some(Stood::Hard), Some(Stood::Wet), Some(Stood::Water), None, Some(Stood::Puddle), Some(Stood::Under)] {
            assert_eq!(track_kind(s, 0.0), None);
        }
        assert_eq!(track_kind(Some(Stood::Hard), 0.3), Some(TrackKind::Rubber));
        assert_eq!(track_kind(Some(Stood::Wet), 1.0), None);
        assert_eq!(puddle_rut(0.0), 1.0);
        assert_eq!(puddle_rut(PUDDLE_FOOTING_FT / 2.0), 0.5);
        assert_eq!(puddle_rut(1.0), 0.0);
        assert!((1.0 - RUT.earth[0]).powi(8) > 0.1);
        assert_eq!(snow_trench(0.0, 1.0), (0.0, 0.0, 0.0));
        assert!(snow_trench(0.6, 0.5).1 < snow_trench(0.6, 1.0).1);
        // Deep snow is drawn from one map of it about the eye, 512 ft square, a point every quarter foot; a rut's wall is
        // never narrower than the tire's shoulder; the map is drawn again when a rut is laid, the eye has gone 16 ft, or
        // 0.25 s on.
        assert_eq!(PLOUGH_MAP.side as f64 * PLOUGH_MAP.texel_ft, 512.0);
        assert_eq!(PLOUGH_MAP.texel_ft, 0.25);
        assert_eq!(PLOUGH_MAP.shoulder_ft, 0.4);
        const { assert!(PLOUGH_MAP.shoulder_ft > PLOUGH_MAP.texel_ft, "a wall spans more than one of the map's points") };
        assert_eq!([PLOUGH_MAP.redraw_ft, PLOUGH_MAP.redraw_s], [16.0, 0.25]);
        assert_eq!([PLOUGH_MAP.steps, PLOUGH_MAP.refine], [14, 5]);
        // In the map a ridge is heaped in clumps about its height, the highest no more than two fifths over it.
        const { assert!(PLOUGH_MAP.clumps[1] < 1.4) };
        // Beyond the map a rut's wall is lit as the map's slope would have it: leaning 0.7 up for each foot across.
        assert_eq!(PLOUGH_MAP.wall_lit, 0.7);
    }

    /// tests/particles.test.mjs, "a tire ploughs deep snow: it packs a floor, pushes ridges up either side, and leaves a
    /// trench between them".
    #[test]
    fn a_tire_ploughs_deep_snow_into_a_trench_between_two_ridges() {
        use crate::snow_cover::SNOW_MAX_FT;
        // In the deepest snow: the floor packed to a few inches, ridges near half a foot, a trench most of a foot deep.
        let (floor, berm, deep) = snow_trench(SNOW_MAX_FT, 1.0);
        assert!(floor > 0.05 && floor < 0.25, "floor {floor}");
        assert!(berm > 0.3 && berm < SNOW_MAX_FT, "ridges {berm}");
        assert!((deep - (SNOW_MAX_FT + berm - floor)).abs() < 1e-9);
        // The ridges are what the tire moved, less what it packed and what flew.
        assert!(berm < SNOW_MAX_FT - floor);
        // Thin snow is pressed flat: no ridges to speak of. None at all, none of it.
        assert!(snow_trench(0.05, 1.0).1 < 0.01);
        assert_eq!(snow_trench(0.0, 1.0), (0.0, 0.0, 0.0));
        // A tire that presses less heaps less.
        assert!(snow_trench(0.6, 0.5).1 < snow_trench(0.6, 1.0).1);
        // The ridges are under a foot wide either side of a track 2.7 ft wide, and its walls lean out a third of a foot for
        // each foot up.
        const { assert!(PLOUGH.berm_ft > 0.5 && PLOUGH.berm_ft < 1.2) };
        const { assert!(PLOUGH.wall_lean > 0.0 && PLOUGH.wall_lean < 1.0) };
        // A ridge's crest stands at the trench's rim, and its inner face comes down to the snow 0.2 ft in from there. The
        // lid over the trench lies on the snow between the two inner faces: narrower than the rut, and wider than the
        // trench's floor however ragged its rim.
        assert_eq!(PLOUGH.lip_ft, 0.2);
        let lid_ft = TRACK_WIDTH_FT / 2.0 - PLOUGH_MAP.rim_ft - PLOUGH.lip_ft;
        assert!((lid_ft - 1.05).abs() < 1e-9);
        assert!(lid_ft < TRACK_WIDTH_FT / 2.0 && lid_ft - PLOUGH_MAP.ragged_ft - PLOUGH_MAP.shoulder_ft > 0.0);
    }

    #[test]
    fn slides_and_spins() {
        let tire = |force: [f64; 3], spin: f64| SimTire { on_ground: true, grip: 3000.0, force, spin, rolls: None };
        assert_eq!(slide_amount(Some(&tire([0.0, 2500.0, 3600.0], 12.7)), 2.75, 35.0, 0.0), 0.0);
        assert_eq!(slide_amount(Some(&tire([3000.0 * 0.85, 2500.0, 0.0], 0.0)), 2.75, 0.0, 0.0), 0.0);
        assert_eq!(slide_amount(Some(&tire([3000.0 * 1.2, 2500.0, 0.0], 0.0)), 2.75, 0.0, 0.0), 1.0);
        let some = slide_amount(Some(&tire([-3000.0 * 1.05, 2500.0, 0.0], 0.0)), 2.75, 0.0, 0.0);
        assert!(some > 0.3 && some < 0.6);
        assert_eq!(slide_amount(Some(&tire([0.0, 2500.0, 0.0], 10.0 / 2.75)), 2.75, 3.0, 0.0), 0.0);
        assert!((slide_amount(Some(&tire([0.0, 2500.0, 0.0], 24.0 / 2.75)), 2.75, 3.0, 0.0) - 0.5).abs() < 1e-9);
        assert_eq!(slide_amount(Some(&SimTire { on_ground: false, ..tire([5000.0, 0.0, 0.0], 30.0) }), 2.75, 0.0, 0.0), 0.0);
        assert_eq!(slide_amount(None, 2.75, 0.0, 5.0), 0.0);
        assert_eq!(slide_amount(None, 2.75, 0.0, -27.0), 1.0);
        let mut always = || 0.0;
        let mut never = || 0.999;
        assert_eq!(slide_throws(Stood::Dust, 0.0, &mut always), NOTHING);
        assert_eq!(slide_throws(Stood::Hard, 1.0, &mut always), Throw { puff: Some(Puff::Rubber), streak: None, streaks: 0 });
        assert_eq!(slide_throws(Stood::Hard, 1.0, &mut never).puff, None);
        assert_eq!(slide_throws(Stood::Dust, 1.0, &mut always), Throw { puff: Some(Puff::Dust), streak: Some(Streak::Clod), streaks: 3 });
        assert_eq!(slide_throws(Stood::Mud, 1.0, &mut always).streaks, 5);
        assert_eq!(slide_throws(Stood::Under, 1.0, &mut always), Throw { puff: None, streak: Some(Streak::Bubble), streaks: 4 });
        for s in [Stood::Dust, Stood::Mud, Stood::Snow, Stood::Water] {
            assert!(slide_throws(s, 1.0, &mut never).streaks > slide_throws(s, 0.1, &mut never).streaks);
        }
    }

    #[test]
    fn hulls_strike_sparks_dig_clods_and_chips_and_bubble_under_water() {
        use SurfaceFamily::*;
        assert_eq!(scrape_throws(false, false, false, Cement, 0, 0, 0.0), Streak::Spark);
        assert_eq!(scrape_throws(true, false, false, Cement, CEMENT, 0, 0.0), Streak::Spark);
        assert_eq!(scrape_throws(true, false, false, Gravel, GRAVEL, 0, 0.0), Streak::Spark);
        assert_eq!(scrape_throws(true, false, false, Dirt, DIRT, 0, 0.0), Streak::Clod);
        assert_eq!(scrape_throws(true, false, false, Dirt, DIRT, RAIN, 0.0), Streak::Clod);
        assert_eq!(scrape_throws(true, false, false, Cement, CEMENT, RAIN, 0.0), Streak::Spark);
        assert_eq!(scrape_throws(true, false, false, Dirt, DIRT, SNOWING, 0.5), Streak::Chip);
        assert_eq!(scrape_throws(true, false, true, Cement, CEMENT, SNOWING, 0.0), Streak::Chip);
        assert_eq!(scrape_throws(false, true, false, Cement, 0, 0, 0.0), Streak::Bubble);
        assert_eq!(scrape_puff(Stood::Dust), Some(Puff::Dust));
        assert_eq!(scrape_puff(Stood::Ice), Some(Puff::Powder));
        assert_eq!(scrape_puff(Stood::Hard), Some(Puff::Smoke));
        for s in [Stood::Mud, Stood::Wet, Stood::Puddle, Stood::Water, Stood::Under] {
            assert_eq!(scrape_puff(s), None);
        }
    }

    #[test]
    fn bubbles_rise_at_their_own_pace() {
        let [small, large] = BUBBLES.width_ft;
        let mut r = lcg(7);
        let mut widths: Vec<f64> = (0..2000).map(|_| bubble_width(r())).collect();
        widths.sort_by(f64::total_cmp);
        assert!(widths[0] >= small && widths[1999] <= large && widths[1000] < (small + large) / 2.0);
        assert!((bubble_rise_ft_s(small) - 0.75).abs() < 1e-9 && (bubble_rise_ft_s(large) - 1.5).abs() < 1e-9);
        assert_eq!(bubble_spiral(small).1, 0.0);
        assert!(bubble_spiral(0.08).1 > 0.0 && bubble_spiral(large).1 > bubble_spiral(0.08).1);
        assert!(bubble_spiral(0.08).0 > bubble_spiral(large).0);
        let mut v = [30.0, -10.0, 0.0];
        let mut t = 0.0;
        while t < 0.5 {
            v = bubble_velocity(v, 1.0 / 60.0, 1.2);
            t += 1.0 / 60.0;
        }
        assert!(v[0].hypot(v[2]) < 1.0 && (v[1] - 1.2).abs() < 0.4);
        let per_tick = |speed: f64, r: &mut dyn FnMut() -> f64| (0..4000).map(|_| tire_throws(Stood::Under, mph(speed), r).streaks as f64).sum::<f64>() / 4000.0;
        let fast = per_tick(40.0, &mut r);
        let slow = per_tick(5.0, &mut r);
        assert!(fast > 1.0 && fast < 1.8, "{fast}");
        assert!(slow > 0.1 && slow < fast / 2.0, "{slow}");
    }

    #[test]
    fn spray_is_thrown_in_two_sheets_and_puddle_water_is_muddy() {
        let mut half = || 0.5;
        let mut none = || 0.0;
        assert_eq!(spray_drops(mph(4.0), 0.15, &mut half), (0, 0));
        assert_eq!(spray_drops(mph(45.0), 0.15, &mut none), (18, 4));
        assert_eq!(spray_drops(mph(90.0), 0.15, &mut none), spray_drops(mph(45.0), 0.15, &mut none));
        assert!(spray_drops(mph(45.0), 0.03, &mut none).0 < spray_drops(mph(45.0), 0.15, &mut none).0);
        assert_eq!(spray_drops(mph(45.0), 5.0, &mut none).0, (18.0 * SPRAY.most).floor() as u32);
        let vel = [0.0, 0.0, 60.0];
        let mean = |side: i32| {
            let mut r = lcg(7);
            let mut sum = [0.0; 3];
            for _ in 0..4000 {
                let v = spray_velocity(vel, [0.0, 1.0], side, &mut r);
                for k in 0..3 {
                    sum[k] += v[k] / 4000.0;
                }
            }
            sum
        };
        let (right, left, tread) = (mean(1), mean(-1), mean(0));
        let mid = |[a, b]: [f64; 2]| (a + b) / 2.0;
        assert!((right[2] - 60.0 * mid(SPRAY.ahead)).abs() < 0.5);
        assert!((right[0] - 60.0 * mid(SPRAY.outward)).abs() < 0.5 && (left[0] + 60.0 * mid(SPRAY.outward)).abs() < 0.5);
        assert!(tread[0].abs() < 0.2 && tread[1] > right[1] && tread[2] < right[2]);
        assert_eq!(muddy_water(None), STREAK_DROP.tone);
        let brown = muddy_water(Some([0.2, 0.12, 0.06]));
        assert!((brown[0] - (0.72 + (0.2 * 1.6 + 0.04 - 0.72) * SPRAY.muddy)).abs() < 1e-9);
    }

    #[test]
    fn sparks_leave_at_the_mean_velocity_and_cool() {
        let mean = |vel: [f64; 3], other: [f64; 3], normal: [f64; 3]| {
            let mut r = lcg(1);
            let mut sum = [0.0; 3];
            for _ in 0..4000 {
                let v = spark_velocity(vel, other, normal, false, &mut r);
                for k in 0..3 {
                    sum[k] += v[k] / 4000.0;
                }
            }
            sum
        };
        let ground = mean([0.0, 0.0, 50.0], [0.0; 3], [0.0, 1.0, 0.0]);
        assert!((ground[2] - 25.0).abs() < 1.0 && ground[0].abs() < 1.0 && ground[1] > 2.0);
        let trucks = mean([0.0, 0.0, 40.0], [0.0, 0.0, 20.0], [1.0, 0.0, 0.0]);
        assert!((trucks[2] - 30.0).abs() < 1.0 && trucks[0] > 2.0);
        let mut v = [0.0, 0.0, 60.0];
        for _ in 0..30 {
            v = spark_flight(v, 1.0 / 60.0, 40.0, 32.2);
        }
        assert!(v[2] < 50.0 && v[1] < -5.0);
        let mut v = [0.0; 3];
        for _ in 0..600 {
            v = spark_flight(v, 1.0 / 60.0, 24.0, 32.2);
        }
        assert!(((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() - 24.0).abs() < 0.5);
        let (hot, warm, dull) = (spark_glow(1.0), spark_glow(0.5), spark_glow(0.15));
        assert!(hot[0] > 5.0 && hot[2] / hot[0] > 0.2);
        assert!(warm[2] / warm[0] < hot[2] / hot[0]);
        assert!(dull[1] / dull[0] < 0.1 && dull[0] < warm[0]);
        assert_eq!(spark_glow(0.0), [0.0; 3]);
        assert!(spark_shower(60.0, 0.5) > spark_shower(15.0, 0.5));
        assert_eq!(spark_shower(0.0, 0.5), 2);
    }

    #[test]
    fn thick_dust_is_heavy_and_a_square_covers_what_the_puff_looks() {
        assert!(!over_is_heavy(false, 2.9));
        assert!(over_is_heavy(false, 3.0));
        assert!(over_is_heavy(true, 2.5));
        assert!(!over_is_heavy(false, 2.5));
        assert!(over_is_heavy(true, 2.0));
        assert!(!over_is_heavy(true, 1.9));
        // The eye in the puff: all of it. Behind the eye: none.
        assert_eq!(puff_cover(0.0, 0.0, 1.0, 3.0, 1.7, 1.6, 0.5), 1.0);
        assert_eq!(puff_cover(0.0, 0.0, -50.0, 3.0, 1.7, 1.6, 0.5), 0.0);
        let near = puff_cover(0.0, 0.0, 20.0, 3.0, 1.7, 1.6, 0.5);
        let far = puff_cover(0.0, 0.0, 200.0, 3.0, 1.7, 1.6, 0.5);
        assert!(near > far && far > 0.0 && near < 1.0);
        assert_eq!(puff_cover(500.0, 0.0, 20.0, 3.0, 1.7, 1.6, 0.5), 0.0);
    }

    #[test]
    fn rooster_tails() {
        assert_eq!(rooster_wading(0.0, 2.75), 0.0);
        assert!(rooster_wading(2.75, 2.75) > 0.9);
        assert_eq!(rooster_wading(6.0, 2.75), 0.0);
        assert_eq!(rooster_drops(5.0, 1.0, 0.0), 0);
        assert_eq!(rooster_drops(45.0, 1.0, 0.0), 10);
        assert!(rooster_drops(45.0, 0.5, 0.0) < rooster_drops(45.0, 1.0, 0.0));
    }
}
