//! Port of `src/sim/mtm2/constants.ts`: every number the Monster Truck Madness 2 simulation uses, with where it comes
//! from.
//!
//! Source: OpenMTM2's docs/MTM2_PHYSICS.md ("§n") and docs/MONSTER_EXE_ANALYSIS.md ("A§n"), both derived from
//! MONSTER.EXE 2.00.42. Nothing here is fitted or tuned.
//!
//! Units: feet, seconds, radians, pounds (weights), slugs (masses), pounds-force.

use serde::Deserialize;

/// Gravity, ft/s² (§8.7).
pub const G: f64 = 32.174;
/// 1 / G: pounds to slugs (§8.7).
pub const INV_G: f64 = 0.031081;

/// Air and water densities used for drag, slug/ft³ (§2.3).
pub const AIR_DENSITY: f64 = 0.002377;
pub const WATER_DRAG_DENSITY: f64 = 0.15;

/// Which game's build of the simulation a rule set is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RulesId {
    Mtm2,
    Mtm1,
    Evo1,
    Evo2,
    Cpr,
    Cp4,
}

/// A tire against a tire, the velocity the force is made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WheelImpact {
    /// Half the relative velocity (MTM2).
    Half,
    /// Axis by axis the relative velocity unless the faster point's own is smaller (MTM1).
    Smaller,
}

/// The rules that differ between the two games' builds of this simulation. Monster Truck Madness (1996, version 1.00)
/// runs the same vehicle model with these differences, each read from its executable (OpenMTM2
/// docs/MTM1_MONSTER_EXE_ANALYSIS.md 4.3); nothing else is known to differ.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mtm2Rules {
    pub id: RulesId,
    /// Drag density of water, slug/ft³: a submerged part drags 6.7 times harder in MTM1.
    pub water_drag_density: f64,
    /// Ground below the water level reads deep water (type 13), or ice in Snow. MTM1 has neither.
    pub deep_water: bool,
    /// Rain and Snow lower the grip. MTM1 has no weather.
    pub weather_grip: bool,
    /// Hull impacts are reported for crash damage (the host's to honour).
    pub crash_damage: bool,
    pub wheel_impact: WheelImpact,
    /// A tire against a tire, the factor on the spinning tires' climb.
    pub wheel_spin_climb: f64,
    /// Whether a tire's spin counts in that climb only while it is on the ground.
    pub wheel_spin_needs_ground: bool,
    // Handling changes a host may ask for; neither game has them, and leaving them out is the game's handling
    // (SIM_MTM2.md, "Optional handling"). The aero damping of §14.7 is scaled, not replaced.
    /// Pitch from the pedals with all four wheels off: rad/s² for a full throttle (nose up) or full brakes (nose
    /// down). Default 0.
    #[serde(default)]
    pub air_pitch_control: Option<f64>,
    /// The aero damping of the roll, pitch and yaw rates with all four wheels off, as a share of the game's. Default 1.
    #[serde(default)]
    pub air_rotation_damping: Option<f64>,
    /// The aero damping of the yaw rate with a wheel down, as a share of the game's. Default 1.
    #[serde(default)]
    pub ground_yaw_damping: Option<f64>,
    // Community Patch 4's rules (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 10 and 11; its author published no source code).
    // Absent means the retail game's behaviour; `cp4::rules` sets them all.
    /// The fixed tick, s, and the substep used online or when asked (10.2). The host steps with them.
    #[serde(default)]
    pub tick_s: Option<f64>,
    #[serde(default)]
    pub substep_s: Option<f64>,
    /// The suspension extension rate is clamped to +-this, ft/s (10.3).
    #[serde(default)]
    pub susp_vel_max_ft_per_sec: Option<f64>,
    /// The terrain wheel probe's penetration is capped at this, ft (10.3).
    #[serde(default)]
    pub terrain_compr_max_ft: Option<f64>,
    /// Velocities are zeroed at rest only with at least this many ground contacts, wheels plus hull (10.3).
    #[serde(default)]
    pub rest_needs_contacts: Option<f64>,
    /// The tire's surface is read at its bottom, so a lake is deep water only when the tire is in it (10.3).
    #[serde(default)]
    pub surface_at_point: Option<bool>,
    /// A computer truck's grip factor times this, offline and outside drag races (10.4).
    #[serde(default)]
    pub ai_grip: Option<f64>,
    /// A computer truck's grip limit and its autopilot steering slew times these in drag races, under CP4's classic drag
    /// AI only: online or on a version 6 world (StepContext `v6_world`); 10.4.
    #[serde(default)]
    pub drag_cpu_grip: Option<f64>,
    #[serde(default)]
    pub drag_cpu_steer_slew: Option<f64>,
    /// With a computer truck on Professional on a Sonic track: tire_cf, straight_brake and curve_speed (10.4).
    #[serde(default)]
    pub sonic_tire_cf: Option<f64>,
    #[serde(default)]
    pub sonic_straight_brake: Option<f64>,
    #[serde(default)]
    pub sonic_curve_speed: Option<f64>,
    /// The hull solver's recovery is capped at the force that stops the closing speed (11.7).
    #[serde(default)]
    pub impulse_cap: Option<bool>,
    /// Bottoming cancels this share of what it would on a small prop (11.7).
    #[serde(default)]
    pub bottom_prop_share: Option<f64>,
    /// A small prop is shorter than this times the tire radius (11.1).
    #[serde(default)]
    pub small_prop_ratio: Option<f64>,
    /// What the automatic gearbox leaves of a human driver's torque. None: 0.9, the retail game's; Community Patch 4
    /// beta 0.56 hotfix 1 dropped it (1).
    #[serde(default)]
    pub auto_shift_torque: Option<f64>,
    /// In Reverse, while a wheel still rolls forward, the engine gives at least its torque at this rpm (Community
    /// Patch 4 beta 0.56 hotfix 1: 800), so the truck stops and backs up. None: the retail game's.
    #[serde(default)]
    pub reverse_torque_rpm: Option<f64>,
    /// A pushed prop that stands sunk in the ground comes out of it as it travels, not at once (Community Patch 4
    /// beta 0.56).
    #[serde(default)]
    pub sunk_props: Option<bool>,
    /// Accurate Hit Spin (Community Patch 4 beta 0.56's `[Game] hitSpin`, off unless asked): a pushed prop turns as
    /// where it was hit says, about its model's own centre of gravity when it gives one (`SimBox::mass_point`).
    /// cp4/hit_spin.rs.
    pub hit_spin: Option<bool>,
    /// Loops built of flat boxes with no model hold a truck (Community Patch 4 beta 0.56's `[Collision] boxLoops`). The
    /// host marks them when it builds the level's boxes (`cp4::box_loops::mark_box_loops`); the wheels read the marks.
    #[serde(default)]
    pub box_loops: Option<bool>,
    /// The most an obstacle's edge moves a wheel out of its way in one step, either way, in tire radii (Community Patch 4
    /// beta 0.56: 2); the host gives it to the edge tests (`EdgeContext::max_depth_radii`).
    #[serde(default)]
    pub edge_depth_radii: Option<f64>,
    /// Project the skin onto stored obstacle normals only when the host opts in.
    #[serde(default)]
    pub projected_obstacle_skin: bool,
    /// Sweep the body and tires against narrow upright static posts.
    #[serde(default)]
    pub swept_posts: bool,
    /// Box models off their vertical centre shift the collision box (10.6); the host builds the boxes.
    #[serde(default)]
    pub off_centre_collision: Option<bool>,
    /// 1: boxes with a triangle shape collide by their triangles (11); 0 or absent: box faces.
    #[serde(default)]
    pub collision_mode: Option<u8>,
    #[serde(default)]
    pub triangles: Option<TriangleCollisionRules>,
}

impl Mtm2Rules {
    /// The rule set's optional trick handling (truck/trick.rs).
    pub fn trick(&self) -> super::truck::trick::TrickRules {
        super::truck::trick::TrickRules {
            air_pitch_control: self.air_pitch_control,
            air_rotation_damping: self.air_rotation_damping,
            ground_yaw_damping: self.ground_yaw_damping,
        }
    }
}

/// Community Patch 4's [Collision] keys as the triangle solver reads them (CP4_EXE_ANALYSIS.md 11.1).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriangleCollisionRules {
    /// Support spokes 1..9, the circle profile, and the pick when the profile is off (0 deepest, 1 nearest, 2 least).
    pub support_spokes: f64,
    pub support_profile: bool,
    pub support_pick: u8,
    /// The support cylinder, its hold in ticks, and its extra reach, ft.
    pub support_cylinder: bool,
    pub support_cyl_hold_ticks: f64,
    pub support_slack_ft: f64,
    /// The support cap, ft, and whether it applies only on small props.
    pub support_compr_max_ft: f64,
    pub support_clamp_small: bool,
    /// The tire cylinder is cut at the sidewalls (a capsule when false).
    pub cylinder_tread_clip: bool,
    /// Walls: drivable hits become springs; short props below this share of the radius too (0 off).
    pub wall_skip_drivable: bool,
    pub wall_short_prop_pct: f64,
    /// The climb blend and its smoothstep ramp; the lift guard; the reference point is the hit (else P).
    pub climb_blend: bool,
    pub climb_blend_lo: f64,
    pub climb_blend_hi: f64,
    pub climb_lift_guard: bool,
    pub drop_from_hit: bool,
    /// Wall depth: cap, ft; damping reference, ft/s (0 off); the share kept each tick.
    pub wall_compr_max_ft: f64,
    pub wall_damp_ref_ft_per_sec: f64,
    pub wall_correct: f64,
    /// The cylinder supplies walls the rays missed, pushable props only.
    pub wall_cylinder: bool,
    /// Box corners further than this from every triangle are not tested against the tires, ft.
    pub phantom_corner_ft: f64,
    /// A box's corners are raycast against another box's triangles.
    pub box_on_tri: bool,
    /// Small props: recovery scaled by height (off in CP4) and capped at this share of the truck weight.
    pub small_prop_impulse: bool,
    pub small_prop_max_g: f64,
    /// Beta 0.54 hotfix 2's keyframed shapes (CP4_EXE_ANALYSIS.md 20): a contact on one carries the moving surface's
    /// velocity (kfSurfaceVel), and a probe that went into a closed part is pushed back out of the face it came in by
    /// (kfEntrySide). Only boxes whose shape is keyframed (cp4/kf_shape.rs) are concerned. Absent is off.
    #[serde(default)]
    pub kf_surface_vel: bool,
    #[serde(default)]
    pub kf_entry_side: bool,
    /// Beta 0.54 hotfix 4's loops (CP4_EXE_ANALYSIS.md 21, `meshFullSupport`): a tire held up by a surface model (a
    /// static model with a .SRF, `SimBox::surface_box`) presses with its whole load along the face's normal, whatever
    /// way the face looks, instead of the load times the normal's world up component. Absent is off.
    #[serde(default)]
    pub mesh_full_support: bool,
}

/// A rule set with every optional field absent.
const fn base_rules(
    id: RulesId, water_drag_density: f64, deep_water: bool, weather_grip: bool, crash_damage: bool,
    wheel_impact: WheelImpact, wheel_spin_climb: f64, wheel_spin_needs_ground: bool,
) -> Mtm2Rules {
    Mtm2Rules {
        id, water_drag_density, deep_water, weather_grip, crash_damage, wheel_impact, wheel_spin_climb,
        wheel_spin_needs_ground,
        air_pitch_control: None, air_rotation_damping: None, ground_yaw_damping: None,
        tick_s: None, substep_s: None, susp_vel_max_ft_per_sec: None, terrain_compr_max_ft: None,
        rest_needs_contacts: None, surface_at_point: None, ai_grip: None, drag_cpu_grip: None,
        drag_cpu_steer_slew: None, sonic_tire_cf: None, sonic_straight_brake: None, sonic_curve_speed: None,
        impulse_cap: None, bottom_prop_share: None, small_prop_ratio: None, off_centre_collision: None, auto_shift_torque: None, reverse_torque_rpm: None, sunk_props: None, hit_spin: None, box_loops: None, edge_depth_radii: None,
        projected_obstacle_skin: false,
        swept_posts: false,
        collision_mode: None, triangles: None,
    }
}

pub static MTM2_RULES: Mtm2Rules = base_rules(RulesId::Mtm2, 0.15, true, true, true, WheelImpact::Half, 0.05, true);
pub static MTM1_RULES: Mtm2Rules =
    base_rules(RulesId::Mtm1, 1.0, false, false, false, WheelImpact::Smaller, 0.1, false);

/// The rules by name; an unknown name is MTM2's.
pub fn sim_rules(id: Option<&str>) -> &'static Mtm2Rules {
    if id == Some("mtm1") { &MTM1_RULES } else { &MTM2_RULES }
}

/// Terrain grid (§2.1): 256 × 256 cells of 32 ft, heights in 2 ft steps.
pub const TERRAIN_CELLS: usize = 256;
pub const CELL_FT: f64 = 32.0;
pub const WORLD_FT: f64 = TERRAIN_CELLS as f64 * CELL_FT; // 8192
pub const HEIGHT_STEP_FT: f64 = 2.0;
/// Track format version 6 worlds (worldCells): 256 cells as retail, or 512, 16,384 ft a side.
pub const WORLD_CELLS_V6: [usize; 2] = [256, 512];
/// The side in feet of a world of `cells` cells: W = 32 N.
pub fn world_ft_of(cells: usize) -> f64 {
    cells as f64 * CELL_FT
}

/// Weather states (A§13).
pub mod weather {
    pub const CLEAR: i32 = 0;
    pub const CLOUDY: i32 = 1;
    pub const FOGGY: i32 = 2;
    pub const DENSE_FOG: i32 = 3;
    pub const RAIN: i32 = 4;
    pub const SNOW: i32 = 5;
    pub const DUSK: i32 = 6;
    pub const NIGHT: i32 = 7;
    pub const PITCH_BLACK: i32 = 8;
}

/// Weather grip factors (§2.3).
pub fn weather_grip(weather: i32) -> f64 {
    if weather == self::weather::RAIN {
        return 0.8;
    }
    if weather == self::weather::SNOW {
        return 0.6;
    }
    1.0
}

/// Difficulty (A§6.5).
pub mod difficulty {
    pub const ROOKIE: i32 = 0;
    pub const INTERMEDIATE: i32 = 1;
    pub const PROFESSIONAL: i32 = 2;
}

/// Race modes, the SIT's track type code (A§6).
pub mod race_mode {
    pub const DRAG: i32 = 1;
    pub const CIRCUIT: i32 = 2;
    pub const RALLY: i32 = 3;
    pub const SUMMIT: i32 = 4;
}

/// Gear numbers (A§8.3): 1 Park, 2 Reverse, 3 Neutral, 4..6 first to third.
pub mod gear {
    pub const PARK: i32 = 1;
    pub const REVERSE: i32 = 2;
    pub const NEUTRAL: i32 = 3;
    pub const FIRST: i32 = 4;
    pub const SECOND: i32 = 5;
    pub const THIRD: i32 = 6;
}

/// Truck defaults (§3.1, A§8.4): every truck gets these; the TRK supplies only geometry.
pub struct TruckDefaults {
    pub body_weight_lb: f64,
    pub axle_weight_lb: f64,
    /// Roll (p, about body z), pitch (q, about x), yaw (r, about y) inertias, slug ft².
    pub inertia: [f64; 3],
    /// Centre of gravity relative to the body origin, ft.
    pub cg_offset: [f64; 3],
    pub tire_radius_ft: f64,
    pub tire_width_ft: f64,
    /// Default hub anchors (x, y, z) when a TRK gives none: right x = +4, left x = -4.
    pub front_axle_z: f64,
    pub rear_axle_z: f64,
    pub hub_y: f64,
    pub hub_half_track_x: f64,
    pub max_wheelbase_ft: f64,
    pub articulation_limit: f64,
    pub bump_travel_ft: f64,
    pub torque_split_front: f64,
    pub torque_split_rear: f64,
    /// Aero areas facing x, y, z (ft²) and their coefficients (§5.4).
    pub aero_area: [f64; 3],
    pub aero_cd: [f64; 3],
}

pub const TRUCK: TruckDefaults = TruckDefaults {
    body_weight_lb: 6000.0,
    axle_weight_lb: 2000.0,
    inertia: [5000.0, 5000.0, 7500.0],
    cg_offset: [0.0, -3.0, 0.0],
    tire_radius_ft: 3.0,
    tire_width_ft: 4.0,
    front_axle_z: 5.67,
    rear_axle_z: -4.0,
    hub_y: -4.0,
    hub_half_track_x: 4.0,
    max_wheelbase_ft: 11.6,
    articulation_limit: 0.5,
    bump_travel_ft: 2.0,
    torque_split_front: 0.2,
    torque_split_rear: 0.8,
    aero_area: [125.0, 150.0, 75.0],
    aero_cd: [5.0, 1.5, 1.5],
};

/// Engine (A§8.4): T(rpm) = scale · (a·rpm² + b·rpm + c), lb ft.
pub struct EngineDefaults {
    pub torque_scale: f64,
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub idle_rpm: f64,
    pub max_rpm: f64,
    pub upshift_rpm: f64,
    pub downshift_rpm: f64,
}

pub const ENGINE: EngineDefaults = EngineDefaults {
    torque_scale: 1700.0,
    a: -2.367e-8,
    b: 9.467e-5,
    c: 0.905,
    idle_rpm: 800.0,
    max_rpm: 8500.0,
    upshift_rpm: 7000.0,
    downshift_rpm: 3500.0,
};

/// Overall gear ratios by gear number (A§8.4); 0 for Park and Neutral.
pub const GEAR_RATIOS: [f64; 7] = [0.0, 0.0, -60.0, 0.0, 40.467, 24.017, 16.45];

/// Transfer gear by Garage setting / 100 (A§8.5): settings 600..2000.
pub const TRANSFER_TABLE: [f64; 21] = [
    0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.682, 1.609, 1.565, 1.5, 1.4, 1.36, 1.306, 1.269, 1.222, 1.185, 1.143, 1.107,
    1.069, 1.034, 1.0,
];
pub const DEFAULT_TRANSFER_SETTING: f64 = 1500.0;
/// Transfer ratio multiplier by difficulty (A§8.5).
pub const TRANSFER_DIFFICULTY: [f64; 3] = [1.25, 1.0, 0.75];

/// Static sag by suspension setting (§3.2): soft, medium, hard.
pub const SUSPENSION_SAG_FT: [f64; 3] = [1.0, 0.75, 0.5];
pub const SPRING_SHARE: f64 = 0.5;
pub const DAMPER_FACTOR: f64 = 3.5;

/// Base friction coefficient by ground type, index = TTY value / 100 (§2.3).
pub const SURFACE_MU: [f64; 14] = [1.0, 1.0, 0.9, 0.4, 0.4, 0.7, 0.7, 0.6, 0.2, 0.3, 0.8, 0.8, 0.6, 0.4];
/// Ground types whose drag density is water's (§2.3).
pub const WATER_TYPES: [i32; 2] = [3, 13];
/// Whether a ground type is one of `WATER_TYPES`.
pub fn is_water_type(t: i32) -> bool {
    WATER_TYPES.contains(&t)
}
/// The type reported below the water level, and in Snow (§2.3).
pub const DEEP_WATER_TYPE: i32 = 13;
pub const FROZEN_WATER_TYPE: i32 = 8;

/// Grip by tire cut (shallow, medium, deep) per ground type (A§8.6).
pub const CUT_FACTORS: [[f64; 3]; 13] = [
    [1.0, 1.0, 1.0], // 0 default
    [1.0, 0.9, 0.8], // 1 cement
    [0.9, 1.0, 0.9], // 2 dirt
    [0.8, 0.9, 1.0], // 3 water
    [0.8, 0.9, 1.0], // 4 mud
    [0.8, 0.9, 1.0], // 5 sand
    [0.9, 1.0, 0.9], // 6 grass
    [0.8, 0.9, 1.0], // 7 gravel
    [0.6, 0.8, 1.0], // 8 ice
    [0.6, 0.8, 1.0], // 9 snow
    [0.9, 1.0, 0.9], // 10 metal
    [0.9, 1.0, 0.9], // 11 wood
    [0.8, 0.9, 1.0], // 12 rocks
];

/// Tire grip factor K (§5.1); 2.0 for CPU trucks on Professional on a Sonic track.
pub const TIRE_GRIP_K: f64 = 1.75;
pub const TIRE_GRIP_K_SONIC_PRO: f64 = 2.0;
/// Hull contact friction factor (§6).
pub const HULL_FRICTION_K: f64 = 0.5;

/// Lateral force coefficient against slip angle in radians (§5.3), as stored (0x647568): linear between points,
/// signed to oppose the slip. Note the stored ±π/2 points differ (−1.5707, +1.5708).
pub const LATERAL_TABLE: [[f64; 2]; 25] = [
    [-3.1416, 0.0], [-3.0543, 0.5], [-2.9671, 0.8], [-2.9248, 0.9], [-2.7925, 1.0], [-2.7053, 1.0],
    [-1.5707, 0.95], [-0.4363, 1.0], [-0.3491, 1.0], [-0.2618, 0.9], [-0.1745, 0.8], [-0.0873, 0.5],
    [0.0, 0.0], [0.0873, -0.5], [0.1745, -0.8], [0.2618, -0.9], [0.3491, -1.0], [0.4363, -1.0],
    [1.5708, -0.95], [2.7053, -1.0], [2.7925, -1.0], [2.9248, -0.9], [2.9671, -0.8], [3.0543, -0.5],
    [3.1416, 0.0],
];

/// Speeds where behaviour changes, ft/s (§8.7): 10, 20, 40, 70 mph.
pub const MPH_10: f64 = 14.67;
pub const MPH_20: f64 = 29.34;
pub const MPH_40: f64 = 58.68;
pub const MPH_70: f64 = 102.69;

/// Controls (A§7).
pub struct ControlDefaults {
    pub ramp_up_per_sec: f64,
    pub ramp_down_per_sec: f64,
    pub steer_lock: f64,
    pub steer_return_factor: f64,
    pub rear_steer_factor: f64,
    pub rear_steer_drag_factor: f64,
}

pub const CONTROLS: ControlDefaults = ControlDefaults {
    ramp_up_per_sec: 3.5,
    ramp_down_per_sec: 8.0,
    steer_lock: 0.45,
    steer_return_factor: 4.0,
    rear_steer_factor: -0.33,
    rear_steer_drag_factor: 1.25,
};

/// The step the original's per-step laws were tuned at (hypothesis: about 1/30 s, see OpenMTM2's docs/PLAN.md
/// "Step-length policy"). Fractions applied "per step" in the original are converted with it.
pub const REFERENCE_DT: f64 = 1.0 / 30.0;
/// Longest physics substep (§4, A§8.1).
pub const MAX_SUBSTEP: f64 = 0.1;
