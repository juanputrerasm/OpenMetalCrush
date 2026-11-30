//! The ground in the weather (docs/VISUALS.md, "Rain on the ground", "Snow on the ground"): how wet it is, how full the
//! puddles are, how much snow is down, and how wet ground and standing water look. Ports the ground's part of OpenMTM2
//! `src/game/atmosphere.js` (`SNOW_SETTLE_SECONDS`, `ICE_SNOW_SHARE`, `SNOW_START`, `snowSettled`, `snowDown`, `WET`,
//! `POOL_LOOK`, `poolMurk`, `groundWetness`, `puddlesFilled`) and `PUDDLE_FILL_DROP_FT` of `src/game/water.js`, which
//! render/ground-surface.js reads. The fog and the precipitation of atmosphere.js are `crate::atmosphere`'s.

/// The game spreads its ice over the water over 100 seconds (section 13); the port's snow keeps that clock. A race
/// that begins in Snow has `SNOW_START` of it down already; on the ice it ends covering `ICE_SNOW_SHARE`.
pub const SNOW_SETTLE_SECONDS: f64 = 100.0;
pub const ICE_SNOW_SHARE: f64 = 0.14;
pub const SNOW_START: f64 = 0.3;

/// How far the game's clock has run after `seconds` of Snow, 0 to 1 (`snowSettled`).
pub fn snow_settled(seconds: f64) -> f64 {
    (seconds / SNOW_SETTLE_SECONDS).clamp(0.0, 1.0)
}

/// How much of the snow is down after `seconds`, 0 to 1, with `start` of it down to begin with (`snowDown`;
/// `SNOW_START` the default).
pub fn snow_down(seconds: f64, start: f64) -> f64 {
    start + (1.0 - start) * snow_settled(seconds)
}

/// Wet ground (`WET`): `darker` of its dry brightness and its colours `deeper`; it mirrors `sheen` of the sky from
/// straight above and `sheen_low` along the ground, never more than `sheen_most`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wet {
    pub darker: f64,
    pub deeper: f64,
    pub sheen: f64,
    pub sheen_low: f64,
    pub sheen_most: f64,
}
pub const WET: Wet = Wet { darker: 0.74, deeper: 0.3, sheen: 0.015, sheen_low: 0.17, sheen_most: 0.24 };

/// Standing water (`POOL_LOOK`): up a puddle's bank the ground is `soaked` darker; a puddle hides the ground under it
/// in the colour of its silt (the ground's own at `mud` of its brightness) by 1 - e^(-depth / `murk_ft`), never more
/// than `murk_most`; stirred up the silt is `stirred_paler` paler, its froth covers up to `froth`; the soaked bank keeps
/// a `film` of the silt's colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PoolLook {
    pub soaked: f64,
    pub murk_ft: f64,
    pub murk_most: f64,
    pub mud: f64,
    pub stirred_paler: f64,
    pub froth: f64,
    pub film: f64,
}
pub const POOL_LOOK: PoolLook = PoolLook { soaked: 0.3, murk_ft: 0.06, murk_most: 0.85, mud: 0.6, stirred_paler: 0.25, froth: 0.55, film: 0.4 };

/// How much of a puddle's bed its muddy water hides where it stands `depth_ft` deep, 0 to `murk_most` (`poolMurk`).
pub fn pool_murk(depth_ft: f64) -> f64 {
    POOL_LOOK.murk_most * (1.0 - (-depth_ft.max(0.0) / POOL_LOOK.murk_ft).exp())
}

/// How wet the ground is after `seconds` of Rain, 0 to 1: it darkens within seconds (`groundWetness`).
pub fn ground_wetness(seconds: f64) -> f64 {
    (seconds / 8.0).clamp(0.0, 1.0)
}

/// How full the puddles are after `seconds` of Rain, 0 to 1: they fill over a minute (`puddlesFilled`).
pub fn puddles_filled(seconds: f64) -> f64 {
    (0.35 + seconds / 60.0).clamp(0.0, 1.0)
}

/// A puddle's surface lies this far under its full level while the rain is still filling it, feet (water.js
/// `PUDDLE_FILL_DROP_FT`).
pub const PUDDLE_FILL_DROP_FT: f64 = 0.1;

#[cfg(test)]
mod tests {
    //! The ground's cases of tests/atmosphere.test.mjs.
    use super::*;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} is not {b}");
    }

    #[test]
    fn snow_settles_on_the_games_clock() {
        assert_eq!(SNOW_SETTLE_SECONDS, 100.0);
        assert_eq!(ICE_SNOW_SHARE, 0.14);
        assert_eq!(snow_settled(0.0), 0.0);
        near(snow_settled(50.0), 0.5);
        assert_eq!(snow_settled(100.0), 1.0);
        assert_eq!(snow_settled(1000.0), 1.0);
        assert_eq!(snow_settled(-5.0), 0.0);
        assert_eq!(SNOW_START, 0.3);
        assert_eq!(snow_down(0.0, SNOW_START), SNOW_START);
        near(snow_down(50.0, SNOW_START), 0.65);
        assert_eq!(snow_down(100.0, SNOW_START), 1.0);
        assert_eq!(snow_down(500.0, SNOW_START), 1.0);
        assert_eq!(snow_down(0.0, 0.0), 0.0);
        near(snow_down(25.0, 0.0), 0.25);
        assert_eq!(snow_down(100.0, 0.0), 1.0);
    }

    #[test]
    fn wet_ground_and_standing_water() {
        const { assert!(WET.darker > 0.6 && WET.darker < 0.9 && WET.deeper > 0.0) };
        const { assert!(WET.sheen < 0.05 && WET.sheen_low > WET.sheen && WET.sheen_most >= WET.sheen_low && WET.sheen_most <= 0.25) };
        assert_eq!(pool_murk(0.0), 0.0);
        assert!(pool_murk(0.01) < 0.25);
        assert!(pool_murk(0.08) > 0.55);
        let mut d = 0.0;
        while d < 0.3 {
            assert!(pool_murk(d + 0.01) > pool_murk(d));
            d += 0.01;
        }
        assert!(pool_murk(10.0) <= POOL_LOOK.murk_most && POOL_LOOK.murk_most < 0.95);
        const { assert!(POOL_LOOK.mud > 0.3 && POOL_LOOK.mud < 1.0 && POOL_LOOK.mud + POOL_LOOK.stirred_paler <= 1.0) };
        const { assert!(POOL_LOOK.froth > 0.0 && POOL_LOOK.froth < 1.0) };
        const { assert!(POOL_LOOK.soaked > 0.0 && POOL_LOOK.soaked < 0.5 && POOL_LOOK.film > 0.0 && POOL_LOOK.film < 1.0) };
        assert_eq!(ground_wetness(0.0), 0.0);
        assert_eq!(ground_wetness(8.0), 1.0);
        assert!(puddles_filled(0.0) > 0.3 && puddles_filled(0.0) < 0.4);
        assert!(puddles_filled(20.0) < 1.0);
        assert_eq!(puddles_filled(60.0), 1.0);
        assert_eq!(PUDDLE_FILL_DROP_FT, 0.1);
    }
}
