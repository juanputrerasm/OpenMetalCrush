//! Port of `src/sim/evo/rules.ts`: 4x4 Evolution 1 and 2 rules and tables (OpenMTM2 docs/EVO2_PHYSICS.md; the
//! analysed builds are 4x4LE.exe of 16 August 2001 and 4x42.exe of 25 September 2001).
//!
//! Both games run one vehicle model with the same constants. The four differences found (§10) are the named switches
//! below. The world rules that the shared MTM2 code reads (water drag, deep water, weather grip) are the same in both
//! games and equal MTM2's; truck against truck is not traced in Evo, so MTM2's applies.
//!
//! The TS `EvoRules` extends `Mtm2Rules`; here it holds them as `base` (with the id `evo1` or `evo2`), which is what a
//! ground's `rules()` returns, and derefs to them.

use crate::mtm2::constants::{Mtm2Rules, RulesId, G, MTM2_RULES};
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq)]
pub struct EvoRules {
    /// MTM2's rules with the id `evo1` or `evo2`: what the shared code (and a ground's `rules()`) reads.
    pub base: Mtm2Rules,
    /// Weight over mass with all four tires off the ground: g (Evo 1), 56.3045 (Evo 2, 0x554600).
    pub airborne_g: f64,
    /// The default CG's forward offset, ft: 0 (Evo 1), 2 (Evo 2, 0x5e9c80).
    pub default_cg_z: f64,
    /// Rear grip falls when steering hard above 20 mph (Evo 2 only, 0x553920).
    pub steer_rear_grip_cut: bool,
    /// Hull friction limit's factor on the support: 0.5 (Evo 1, as MTM2), 1.5 (Evo 2, 0x667090).
    pub hull_friction_factor: f64,
    /// A checkpoint counts either way through (Evo 2, 0x53a150) or forwards only (Evo 1, 0x5150f0); the race's
    /// `two_way`.
    pub two_way_checkpoints: bool,
    /// Roll and pitch damping coefficients forced over the .TRK's clp and cmq (Evo 2 -0.05, 0x5ed4b0); None keeps the
    /// .TRK's (Evo 1).
    pub roll_pitch_damping: Option<f64>,
}

impl std::ops::Deref for EvoRules {
    type Target = Mtm2Rules;
    fn deref(&self) -> &Mtm2Rules {
        &self.base
    }
}

pub static EVO1_RULES: LazyLock<EvoRules> = LazyLock::new(|| EvoRules {
    base: Mtm2Rules { id: RulesId::Evo1, ..MTM2_RULES.clone() },
    airborne_g: G,
    default_cg_z: 0.0,
    steer_rear_grip_cut: false,
    hull_friction_factor: 0.5,
    two_way_checkpoints: false,
    roll_pitch_damping: None,
});

pub static EVO2_RULES: LazyLock<EvoRules> = LazyLock::new(|| EvoRules {
    base: Mtm2Rules { id: RulesId::Evo2, ..MTM2_RULES.clone() },
    airborne_g: 56.3045,
    default_cg_z: 2.0,
    steer_rear_grip_cut: true,
    hull_friction_factor: 1.5,
    // A checkpoint counts driven through either way (EVO2_PHYSICS.md 12); Evo 1's only forwards.
    two_way_checkpoints: true,
    roll_pitch_damping: Some(-0.05),
});

/// The rules by name: "evo1" or "evo2" (anything else is Evo 2's).
pub fn evo_rules(id: Option<&str>) -> &'static EvoRules {
    if id == Some("evo1") { &EVO1_RULES } else { &EVO2_RULES }
}

pub fn is_evo_rules(id: Option<&str>) -> bool {
    id == Some("evo1") || id == Some("evo2")
}

/// Friction coefficient by ground type (index = surface value / 100), the same in both games (Evo 2 0x545ac0, Evo 1
/// 0x504850). It differs from MTM2's on water, mud, ice, snow and deep water, and adds type 14, train track. Unknown
/// types read 1.0.
pub const EVO_SURFACE_MU: [f64; 15] = [1.0, 1.0, 0.9, 0.5, 0.5, 0.7, 0.7, 0.6, 0.3, 0.5, 0.8, 0.8, 0.6, 0.5, 1.0];

pub fn evo_surface_mu(t: i32) -> f64 {
    usize::try_from(t).ok().and_then(|i| EVO_SURFACE_MU.get(i)).copied().unwrap_or(1.0)
}

/// Tire tread: 0 shallow, 1 medium, 2 deep, 3 studded (the garage's tire cut).
pub mod evo_tread {
    pub const SHALLOW: f64 = 0.0;
    pub const MEDIUM: f64 = 1.0;
    pub const DEEP: f64 = 2.0;
    pub const STUDDED: f64 = 3.0;
}

/// Grip by tread per ground type (Evo 2 0x559500); unknown types read 1.0.
pub const EVO_TREAD_FACTORS: [[f64; 4]; 13] = [
    [1.0, 1.0, 1.0, 1.0], // 0 default
    [1.0, 0.9, 0.8, 0.7], // 1 cement
    [0.9, 1.0, 0.9, 0.8], // 2 dirt
    [0.7, 0.9, 1.0, 0.8], // 3 water
    [0.8, 0.9, 1.0, 0.9], // 4 mud
    [0.8, 0.9, 1.0, 0.9], // 5 sand
    [0.9, 1.0, 0.9, 0.9], // 6 grass
    [0.8, 0.9, 1.0, 0.9], // 7 gravel
    [0.6, 0.8, 0.8, 1.0], // 8 ice
    [0.6, 0.8, 0.9, 1.0], // 9 snow
    [0.9, 1.0, 0.9, 0.6], // 10 metal
    [0.9, 1.0, 0.9, 0.8], // 11 wood
    [0.8, 0.9, 1.0, 0.7], // 12 rock
];

/// The tread factor; a tread that is not an index 0..3 (a fraction, NaN) reads 1.0, as the TS's lookup does.
pub fn evo_tread_factor(t: i32, tread: f64) -> f64 {
    let row = usize::try_from(t).ok().and_then(|i| EVO_TREAD_FACTORS.get(i));
    match row {
        Some(r) if tread >= 0.0 && tread < 4.0 && tread.fract() == 0.0 => r[tread as usize],
        _ => 1.0,
    }
}
