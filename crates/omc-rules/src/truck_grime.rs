//! Wet and dirty trucks (OMC only, user 2026-12-08; not in OpenMTM2 nor in the game): what a truck picks up off the
//! ground it runs on and what the weather does to it, drawn by omc-render world.wgsl over its paint and its tires.
//!
//! Each tire on the ground adds the muck of the ground under it (its `.TTY` type, `TireSound::surface / 100`) as fast as
//! the truck runs: mud and wet dirt thickly, dry dirt, sand, grass and gravel as a dust film, snow packed white. The
//! wheels take it first and fullest; the body takes less, low down, below the top of the tires and splashed above it.
//! Rain wets the whole truck and slowly rinses off what the tires no longer add; deep water washes the wheels clean at once and
//! the body more slowly; out of the rain a truck dries fully in 15 seconds. A race starts with a clean truck, wet when it
//! starts in the rain.

use crate::sound_model::{surface_family, SurfaceFamily};

const RAIN: i32 = 4;
const SNOW: i32 = 5;
const TYPE_CEMENT: i32 = 1;
const TYPE_MUD: i32 = 4;
const TYPE_SAND: i32 = 5;
const TYPE_GRASS: i32 = 6;
const TYPE_ICE: i32 = 8;
const TYPE_SNOW: i32 = 9;

/// The speed at which a tire throws its ground's muck at the full rate, ft/s (about 30 mph); twice as much at most.
pub const FULL_RATE_FT_S: f64 = 44.0;
/// How long rain takes to wet a dry truck through, seconds.
pub const WET_IN_S: f64 = 6.0;
/// How long a fully wet truck takes to dry outside rain and water, seconds.
pub const DRY_OUT_S: f64 = 15.0;
/// How long rain takes to rinse off most of the cover a truck no longer adds to, seconds (`e` times less).
pub const RAIN_RINSE_S: f64 = 45.0;
/// How long deep water takes to wash most of the muck off the wheels and off the body, seconds.
pub const WASH_WHEELS_S: f64 = 1.5;
pub const WASH_BODY_S: f64 = 6.0;
/// How wet a truck stays in Snow (melting snow on it).
pub const SNOW_WET: f64 = 0.25;

/// One truck's grime: how much of its wheels and its body is covered (0 clean to 1 caked), the colour of what covers
/// them (sRGB, 0 to 1), and how wet it is (0 dry to 1 streaming).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grime {
    pub wheels: f32,
    pub body: f32,
    pub tone: [f32; 3],
    pub wet: f32,
}

impl Default for Grime {
    fn default() -> Self {
        Grime { wheels: 0.0, body: 0.0, tone: MUD_TONE, wet: 0.0 }
    }
}

/// What a truck tells its grime this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrimeIn {
    pub weather: i32,
    /// The truck stands in deep water (`Sound::in_water`).
    pub in_water: bool,
    /// Its speed, ft/s.
    pub speed_ft_s: f64,
    /// Each tire: on the ground, and the `.TTY` type of what it stands on.
    pub tires: [(bool, i32); 4],
}

/// What a ground type and the weather put on a truck: how fast the wheels and the body take it at full rate (share a
/// second), how much of each it covers at most (a dust film never hides a whole truck, mud nearly does), and its
/// colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Muck {
    pub wheels: f64,
    pub body: f64,
    pub most: [f64; 2],
    pub tone: [f32; 3],
}

/// Mud's colour, the default.
pub const MUD_TONE: [f32; 3] = [0.24, 0.19, 0.14];
const WET_DIRT_TONE: [f32; 3] = [0.27, 0.22, 0.16];
// Dry films greyed and darker than the ground's colour (user 2026-12-08: a tire turned yellow-orange in TPARK).
const DUST_TONE: [f32; 3] = [0.44, 0.4, 0.35];
const SAND_TONE: [f32; 3] = [0.55, 0.5, 0.42];
const GRASS_TONE: [f32; 3] = [0.3, 0.29, 0.21];
const GRAVEL_TONE: [f32; 3] = [0.42, 0.41, 0.39];
const SNOW_TONE: [f32; 3] = [0.82, 0.84, 0.87];
const ROAD_GRIME_TONE: [f32; 3] = [0.26, 0.25, 0.24];

/// What ground of `.TTY` type `kind` gives in `weather` (none: the tires take nothing off it).
pub fn muck(kind: i32, weather: i32) -> Option<Muck> {
    let m = |wheels: f64, body: f64, most: [f64; 2], tone: [f32; 3]| Some(Muck { wheels, body, most, tone });
    if kind == TYPE_SNOW || (crate::weather::plain_weather(weather) == SNOW && kind != TYPE_CEMENT && kind != TYPE_ICE) {
        return m(0.13, 0.0325, [0.84, 0.42], SNOW_TONE);
    }
    if kind == TYPE_MUD {
        return if crate::weather::plain_weather(weather) == RAIN { m(0.286, 0.091, [1.0, 0.78], MUD_TONE) } else { m(0.208, 0.065, [1.0, 0.66], MUD_TONE) };
    }
    let soft = matches!(surface_family(kind), SurfaceFamily::Dirt | SurfaceFamily::Gravel);
    if crate::weather::plain_weather(weather) == RAIN {
        // Soft ground turns to mud in the rain; a road throws up a thin grey film.
        return if soft {
            m(0.156, 0.039, [0.96, 0.54], if surface_family(kind) == SurfaceFamily::Gravel { GRAVEL_TONE } else { WET_DIRT_TONE })
        } else {
            m(0.013, 0.0052, [0.144, 0.072], ROAD_GRIME_TONE)
        };
    }
    if !soft || crate::weather::plain_weather(weather) == SNOW {
        return None;
    }
    match kind {
        TYPE_SAND => m(0.026, 0.0078, [0.6, 0.36], SAND_TONE),
        TYPE_GRASS => m(0.013, 0.0033, [0.36, 0.144], GRASS_TONE),
        _ if surface_family(kind) == SurfaceFamily::Gravel => m(0.0182, 0.0052, [0.48, 0.24], GRAVEL_TONE),
        _ => m(0.026, 0.0078, [0.54, 0.3], DUST_TONE),
    }
}

/// A clean truck at the start of a race in `weather`: wet in the rain, damp in the snow.
pub fn start(weather: i32) -> Grime {
    Grime { wet: start_wet(weather) as f32, ..Grime::default() }
}

fn start_wet(weather: i32) -> f64 {
    match crate::weather::plain_weather(weather) {
        RAIN => 1.0,
        SNOW => SNOW_WET,
        _ => 0.0,
    }
}

/// Mixes `add` of `tone` into a cover of `had` of `from`: the colour by how much of the cover is new.
fn blend(from: [f32; 3], had: f64, tone: [f32; 3], add: f64) -> [f32; 3] {
    let total = had + add;
    if total <= 1e-9 {
        return from;
    }
    let k = (add / total) as f32;
    std::array::from_fn(|i| from[i] + (tone[i] - from[i]) * k)
}

/// The grime `dt` seconds on.
pub fn step(g: &Grime, i: &GrimeIn, dt: f64) -> Grime {
    if dt <= 0.0 {
        return *g;
    }
    let (mut wheels, mut body, mut wet, mut tone) = (g.wheels as f64, g.body as f64, g.wet as f64, g.tone);
    let pace = (i.speed_ft_s.abs() / FULL_RATE_FT_S).min(2.0);
    for &(on_ground, kind) in &i.tires {
        let Some(mk) = muck(kind, i.weather).filter(|_| on_ground && pace > 0.0 && !i.in_water) else { continue };
        // A quarter of the truck's take per tire, less as the cover nears the most this ground gives.
        let add_w = mk.wheels * pace * 0.25 * dt * (1.0 - wheels / mk.most[0]).max(0.0);
        let add_b = mk.body * pace * 0.25 * dt * (1.0 - body / mk.most[1]).max(0.0);
        tone = blend(tone, wheels + body, mk.tone, add_w + add_b);
        wheels += add_w;
        body += add_b;
    }
    if i.in_water {
        wheels *= (-dt / WASH_WHEELS_S).exp();
        body *= (-dt / WASH_BODY_S).exp();
        wet = 1.0;
    }
    match crate::weather::plain_weather(i.weather) {
        RAIN => {
            wet += (1.0 - wet) * (1.0 - (-dt / WET_IN_S * 3.0).exp());
            // The rain rinses the cover off, slowly: what the tires throw up keeps it on.
            let k = (-dt / RAIN_RINSE_S).exp();
            wheels *= k;
            body *= k;
        }
        _ if i.in_water => {}
        _ => {
            let floor = if crate::weather::plain_weather(i.weather) == SNOW { SNOW_WET } else { 0.0 };
            if wet > floor {
                // A finite linear fade: a fully wet truck reaches its weather floor after DRY_OUT_S.
                // Snap within a tiny tolerance to absorb repeated f32 storage rounding.
                wet = (wet - dt / DRY_OUT_S).max(floor);
                if wet - floor <= 1e-4 {
                    wet = floor;
                }
            } else if crate::weather::plain_weather(i.weather) == SNOW {
                wet += (floor - wet) * (1.0 - (-dt / WET_IN_S).exp());
            }
        }
    }
    Grime { wheels: wheels.clamp(0.0, 1.0) as f32, body: body.clamp(0.0, 1.0) as f32, tone, wet: wet.clamp(0.0, 1.0) as f32 }
}

/// Each tire's `(on the ground, .TTY type)` from the simulation's tire surfaces (a type times 100 plus its variant).
pub fn tire_kinds(tires: &[(bool, i32); 4]) -> [(bool, i32); 4] {
    tires.map(|(on, value)| (on && value >= 0, value.div_euclid(100)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(g: Grime, input: GrimeIn, secs: f64) -> Grime {
        let mut g = g;
        for _ in 0..(secs * 60.0) as usize {
            g = step(&g, &input, 1.0 / 60.0);
        }
        g
    }

    fn on(kind: i32, weather: i32, speed: f64) -> GrimeIn {
        GrimeIn { weather, in_water: false, speed_ft_s: speed, tires: [(true, kind); 4] }
    }

    #[test]
    fn mud_cakes_the_wheels_before_the_body() {
        let g = run(start(0), on(TYPE_MUD, 0, 44.0), 4.0);
        assert!(g.wheels > 0.4, "{g:?}");
        assert!(g.body > 0.12 && g.body < g.wheels, "{g:?}");
        assert_eq!(g.tone, MUD_TONE);
    }

    #[test]
    fn a_standing_truck_and_a_road_in_the_dry_take_nothing() {
        assert_eq!(run(start(0), on(TYPE_MUD, 0, 0.0), 5.0), start(0));
        assert_eq!(run(start(0), on(TYPE_CEMENT, 0, 60.0), 5.0), start(0));
        assert!(muck(TYPE_CEMENT, 0).is_none() && muck(TYPE_ICE, SNOW).is_none());
    }

    #[test]
    fn dry_dirt_lays_a_pale_film_that_the_rain_rinses_off() {
        let g = run(start(0), on(2, 0, 44.0), 20.0);
        assert!(g.wheels > 0.18 && g.body > 0.06, "{g:?}");
        let long = run(g, on(2, 0, 88.0), 300.0);
        assert!(long.wheels <= 0.55 && long.body <= 0.31, "a dust film never hides the truck: {long:?}");
        assert!(g.tone[0] > 0.4, "{g:?}");
        let rinsed = run(g, on(TYPE_CEMENT, RAIN, 44.0), 120.0);
        assert!(rinsed.wheels < g.wheels * 0.5 && rinsed.wheels < 0.12, "{rinsed:?}");
        assert!(rinsed.wet > 0.99);
    }

    #[test]
    fn dirt_in_the_rain_is_mud_and_snow_packs_white() {
        assert!(muck(2, RAIN).unwrap().wheels > muck(2, 0).unwrap().wheels * 3.0);
        assert_eq!(muck(2, SNOW).unwrap().tone, SNOW_TONE);
        assert_eq!(muck(TYPE_SNOW, 0).unwrap().tone, SNOW_TONE);
    }

    #[test]
    fn deep_water_washes_the_wheels_at_once_and_wets_the_truck() {
        let muddy = run(start(0), on(TYPE_MUD, 0, 44.0), 5.0);
        let washed = run(muddy, GrimeIn { in_water: true, ..on(TYPE_MUD, 0, 20.0) }, 3.0);
        assert!(washed.wheels < muddy.wheels * 0.2, "{washed:?}");
        assert!(washed.body > washed.wheels && washed.body < muddy.body);
        assert_eq!(washed.wet, 1.0);
    }

    #[test]
    fn a_wet_truck_dries_out_of_the_rain_and_stays_damp_in_the_snow() {
        assert_eq!(start(RAIN).wet, 1.0);
        let dry = run(start(RAIN), on(TYPE_CEMENT, 0, 30.0), DRY_OUT_S);
        assert_eq!(dry.wet, 0.0, "{dry:?}");
        let snow = run(start(0), on(TYPE_CEMENT, SNOW, 30.0), 30.0);
        assert!((snow.wet as f64 - SNOW_WET).abs() < 0.01, "{snow:?}");
    }

    #[test]
    fn after_water_the_truck_dries_fully_in_fifteen_seconds() {
        let clear = on(TYPE_CEMENT, 0, 30.0);
        let water = GrimeIn { in_water: true, ..clear };
        let wet = step(&start(0), &water, 1.0 / 60.0);
        assert_eq!(wet.wet, 1.0);
        for hz in [30, 60, 120, 144, 240] {
            let mut g = wet;
            let dt = 1.0 / hz as f64;
            for _ in 0..(hz * 10) {
                g = step(&g, &clear, dt);
            }
            assert!((g.wet - 1.0 / 3.0).abs() < 1e-4, "gradual drying: {g:?}");
            for _ in 0..(hz * 5 - 1) {
                g = step(&g, &clear, dt);
            }
            assert!(g.wet > 0.0, "not fully dry before 15 s: {g:?}");
            g = step(&g, &clear, dt);
            assert_eq!(g.wet, 0.0, "fully dry at 15 s, {hz} Hz");
        }
        let partly_dry = run(wet, clear, 5.0);
        assert_eq!(step(&partly_dry, &water, 1.0 / 60.0).wet, 1.0);
        assert_eq!(run(wet, GrimeIn { weather: RAIN, ..clear }, 15.0).wet, 1.0);
        assert_eq!(run(wet, GrimeIn { weather: SNOW, ..clear }, 15.0).wet, SNOW_WET as f32);
    }

    #[test]
    fn the_cover_takes_the_colour_of_what_is_added() {
        let dusty = run(start(0), on(TYPE_SAND, 0, 44.0), 10.0);
        let muddy = run(dusty, on(TYPE_MUD, 0, 44.0), 10.0);
        assert!(muddy.tone[0] < dusty.tone[0] - 0.2, "{dusty:?} {muddy:?}");
        assert_eq!(tire_kinds(&[(true, 412), (false, 200), (true, -1), (true, 905)]), [(true, 4), (false, 2), (false, -1), (true, 9)]);
    }
}
