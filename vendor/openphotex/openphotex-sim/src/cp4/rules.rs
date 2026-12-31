//! Port of `src/sim/cp4/rules.ts`: Community Patch 4's physics (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 10 and 11): MTM2's
//! vehicle model with a fixed 40 ms tick, a few clamps, computer-truck grip and a triangle collision solver. Its
//! author published no source code; every value here is read from the CP4 beta 0.52 executable (monster.exe
//! 2.0.52.2) and is the default of the INI key named beside it.

use crate::mtm2::constants::{Mtm2Rules, RulesId, TriangleCollisionRules, MTM2_RULES};
use crate::mtm2::math::{js_round, max, min};

/// The [Collision] defaults (11.1).
pub const CP4_TRIANGLES: TriangleCollisionRules = TriangleCollisionRules {
    support_spokes: 9.0,           // supportSpokes
    support_profile: true,         // supportProfile 1
    support_pick: 1,               // supportPick (used only with the profile off)
    support_cylinder: true,        // supportCylinder 1
    support_cyl_hold_ticks: 3.0,   // supportCylHoldTicks
    support_slack_ft: 0.5,         // supportSlackIn 6 / 12
    support_compr_max_ft: 2.0,     // supportComprMaxTenthFt 20 / 10
    support_clamp_small: true,     // supportClampSmall 1
    cylinder_tread_clip: true,     // cylinderTreadClip 1
    wall_skip_drivable: true,      // wallSkipDrivable 1
    wall_short_prop_pct: 0.0,      // wallShortPropPct 0
    climb_blend: true,             // climbBlend 1
    climb_blend_lo: 0.35,          // climbBlendLoPct 35
    climb_blend_hi: 1.0,           // climbBlendHiPct 100
    climb_lift_guard: false,       // climbLiftGuard 0
    drop_from_hit: true,           // dropFromHit 1
    wall_compr_max_ft: 1.0,        // wallComprMaxTenthFt 10 / 10
    wall_damp_ref_ft_per_sec: 0.0, // wallDampRefFtPerSec 0
    wall_correct: 0.3,             // wallCorrectPct 30
    wall_cylinder: true,           // wallCylinder 1
    phantom_corner_ft: 3.0,        // phantomCornerTenthFt 30 / 10
    box_on_tri: true,              // boxOnTri 1
    small_prop_impulse: false,     // smallPropImpulse 0
    small_prop_max_g: 1.0,         // smallPropMaxGPct 100
    kf_surface_vel: true,          // kfSurfaceVel 1 (beta 0.54 hotfix 2, section 20)
    kf_entry_side: true,           // kfEntrySide 1
    mesh_full_support: true,       // meshFullSupport 1 (beta 0.54 hotfix 4, section 21)
};

/// CP4's rules with triangle collision (`collision_mode` 1, the default).
pub fn cp4_triangle_rules() -> Mtm2Rules {
    Mtm2Rules {
        id: RulesId::Cp4,
        tick_s: Some(2621.0 / 65536.0),     // deltaT, 40 ms (10.2)
        substep_s: Some(0.01),               // simSubstepMs 10
        susp_vel_max_ft_per_sec: Some(20.0), // suspVelMaxFtPerSec
        terrain_compr_max_ft: Some(6.0),     // terrainComprMaxFt
        rest_needs_contacts: Some(3.0),      // gRestClampGroundedOnly 1
        surface_at_point: Some(true),
        ai_grip: Some(1.3),             // aiGrip 130
        drag_cpu_grip: Some(1.5),       // gDragGripMul
        drag_cpu_steer_slew: Some(1.5), // gDragSteerGainMul
        sonic_tire_cf: Some(3.0),       // tire_cf
        sonic_straight_brake: Some(0.45), // straight_brake_scaler
        sonic_curve_speed: Some(1.25),  // curve_speed_scaler
        impulse_cap: Some(true),        // impulseCap 1
        bottom_prop_share: Some(0.4),   // bottomPropPct 40
        small_prop_ratio: Some(2.0),    // smallPropRatioPct 200
        off_centre_collision: Some(true), // offCentreCollision 1
        collision_mode: Some(1),        // [Game] collisionMode 1
        auto_shift_torque: Some(1.0),   // beta 0.56 hotfix 1: no automatic gearbox penalty
        reverse_torque_rpm: Some(800.0), // beta 0.56 hotfix 1: the reverse fix
        sunk_props: Some(true),         // [Collision] sunkProps 1 (beta 0.56)
        box_loops: Some(true),          // [Collision] boxLoops 1 (beta 0.56)
        edge_depth_radii: Some(2.0),    // beta 0.56
        triangles: Some(CP4_TRIANGLES),
        ..MTM2_RULES.clone()
    }
}

/// CP4's rules with classic box collision: 2.0.52.4's Original Physics (`[Game] originalPhysics` 1,
/// CP4_ENGINE_UPDATES.md 7.2), which at level load turns off the triangle collision against props and the impulse and
/// bottoming dampers (the impulse cap and the small-prop bottoming share), for 1998-style collision; nor does beta 0.56
/// look for loops of boxes with it. The other clamps still apply.
pub fn cp4_classic_rules() -> Mtm2Rules {
    Mtm2Rules { collision_mode: Some(0), impulse_cap: Some(false), bottom_prop_share: None, box_loops: Some(false), ..cp4_triangle_rules() }
}

pub fn is_cp4_rules(id: Option<&str>) -> bool {
    id == Some("cp4")
}

/// CP4's rules for a collision mode: classic (`classic` true: "classic" or 0) for box faces, else triangles.
pub fn cp4_rules(classic: bool) -> Mtm2Rules {
    if classic { cp4_classic_rules() } else { cp4_triangle_rules() }
}

/// The substeps of one tick (10.2): `n` steps of `dt` each. CP4 splits a tick only online or when asked
/// (`simSubstepOffline`), into round(tick / substep) clamped 2..8, and only when the tick is more than 1.25 substeps
/// long.
pub fn cp4_substeps(rules: &Mtm2Rules, split: bool) -> (u32, f64) {
    let tick = rules.tick_s.unwrap_or(0.04);
    let sub = rules.substep_s.unwrap_or(0.0);
    if !split || !(sub > 0.0) || !(tick > 1.25 * sub) {
        return (1, tick);
    }
    let n = max(2.0, min(8.0, js_round(tick / sub)));
    (n as u32, tick / n)
}
