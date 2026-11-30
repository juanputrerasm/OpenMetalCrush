//! The ground's fine detail, for "Ground detail" (docs/VISUALS.md, "Ground"). Ports OpenMTM2 `src/game/ground-detail.js`.
//!
//! The game's ground textures are 64 texels across a 32 ft cell: half a foot a texel. The port lays a grain over them,
//! of its own making, at the scales the textures cannot hold. How much grain a piece of ground takes follows what it is
//! made of, which the game says: the `.TTY` type of the cell's texture (MTM2_PHYSICS.md 2.3).

/// The share of the grain a ground type takes (`SHARES`, by `.TTY` type: a texture's value is `type * 100 + depth`).
fn share_of(kind: i64) -> Option<f64> {
    Some(match kind {
        12 => 1.0,        // Rocks
        2 | 7 => 0.85,    // Dirt, Gravel
        6 => 0.7,         // Grass
        4 => 0.6,         // Mud
        5 => 0.5,         // Sand
        9 | 8 | 1 => 0.3, // Snow, Ice, Cement
        10 => 0.2,        // Metal
        11 => 0.25,       // Wood
        3 | 13 => 0.0,    // Water, Deep water
        _ => return None,
    })
}

/// What has no type of its own is Default, which the stock tracks use for bare ground (`DEFAULT_GRAIN_SHARE`).
pub const DEFAULT_GRAIN_SHARE: f64 = 0.85;

/// The share of the grain a texture takes, from its `.TTY` value (`grainShare`).
pub fn grain_share(texture_value: f64) -> f64 {
    let v = if texture_value.is_finite() { texture_value } else { 0.0 };
    share_of((v / 100.0).floor() as i64).unwrap_or(DEFAULT_GRAIN_SHARE)
}

/// One scale of the grain: how wide one repeat of the noise lies on the ground, feet, and the distances between which
/// it fades out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrainScale {
    pub repeat_ft: f64,
    pub fade_from_ft: f64,
    pub fade_to_ft: f64,
}

/// The grain's two scales (`GRAIN`): clods and grit a hand across, and lumps a few feet across.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grain {
    pub fine: GrainScale,
    pub coarse: GrainScale,
}
pub const GRAIN: Grain = Grain {
    fine: GrainScale { repeat_ft: 8192.0 / 1170.0, fade_from_ft: 40.0, fade_to_ft: 170.0 },
    coarse: GrainScale { repeat_ft: 8192.0 / 190.0, fade_from_ft: 300.0, fade_to_ft: 1100.0 },
};

/// How steep a face must be to count as a cliff, as the height of its unit normal: all ground above `level`, all cliff
/// below `cliff` (`CLIFF_NORMAL`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CliffNormal {
    pub level: f64,
    pub cliff: f64,
}
pub const CLIFF_NORMAL: CliffNormal = CliffNormal { level: 0.82, cliff: 0.5 };

/// Broad patches that break up a texture repeated to the horizon (`PATCHES`): how wide they lie, feet (they repeat
/// with the world), and how far they move the ground's brightness either way. Between `far_from_ft` and `far_to_ft` a
/// tile gives up `far_flat` of its own picture for its mean colour, and the patches grow to twice as strong.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Patches {
    pub broad_ft: f64,
    pub medium_ft: f64,
    pub small_ft: f64,
    pub amount: f64,
    pub far_from_ft: f64,
    pub far_to_ft: f64,
    pub far_flat: f64,
}
pub const PATCHES: Patches = Patches {
    broad_ft: 8192.0 / 4.0,
    medium_ft: 8192.0 / 13.0,
    small_ft: 8192.0 / 47.0,
    amount: 0.15,
    far_from_ft: 500.0,
    far_to_ft: 2600.0,
    far_flat: 0.75,
};

#[cfg(test)]
mod tests {
    //! tests/ground-detail.test.mjs.
    use super::*;

    #[test]
    fn rough_ground_takes_the_grain_in_full_made_ground_a_little_water_none() {
        assert_eq!(grain_share(1200.0), 1.0);
        assert_eq!(grain_share(1206.0), 1.0);
        for (value, share) in [(200.0, 0.85), (700.0, 0.85), (600.0, 0.7), (400.0, 0.6), (500.0, 0.5), (900.0, 0.3), (800.0, 0.3), (100.0, 0.3), (1100.0, 0.25), (1000.0, 0.2)] {
            assert_eq!(grain_share(value), share, "value {value}");
        }
        assert_eq!(grain_share(300.0), 0.0);
        assert_eq!(grain_share(1300.0), 0.0);
        assert_eq!(grain_share(0.0), DEFAULT_GRAIN_SHARE);
        assert_eq!(grain_share(f64::NAN), DEFAULT_GRAIN_SHARE);
        assert_eq!(grain_share(9900.0), DEFAULT_GRAIN_SHARE);
    }

    #[test]
    fn the_grain_lies_at_two_scales_that_repeat_with_the_world() {
        const { assert!(GRAIN.fine.repeat_ft > 5.0 && GRAIN.fine.repeat_ft < 10.0 && GRAIN.coarse.repeat_ft > GRAIN.fine.repeat_ft * 4.0) };
        for scale in [GRAIN.fine, GRAIN.coarse] {
            let repeats = 8192.0 / scale.repeat_ft;
            assert!((repeats - repeats.round()).abs() < 1e-9);
            assert!(scale.fade_to_ft > scale.fade_from_ft * 3.0);
        }
        const { assert!(GRAIN.coarse.fade_from_ft > GRAIN.fine.fade_to_ft) };
        for wide in [PATCHES.broad_ft, PATCHES.medium_ft, PATCHES.small_ft] {
            assert!((8192.0 / wide - (8192.0 / wide).round()).abs() < 1e-9);
        }
        const { assert!(PATCHES.amount > 0.05 && PATCHES.amount < 0.25) };
        const { assert!(PATCHES.far_from_ft < PATCHES.far_to_ft && PATCHES.far_flat > 0.5 && PATCHES.far_flat <= 1.0) };
        const { assert!(CLIFF_NORMAL.cliff < 0.707 && CLIFF_NORMAL.level > 0.707 && CLIFF_NORMAL.level < 1.0) };
    }
}
