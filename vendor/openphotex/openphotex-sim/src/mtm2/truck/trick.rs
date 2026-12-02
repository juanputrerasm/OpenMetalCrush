//! Port of `src/sim/mtm2/truck/trick.ts`: the optional trick handling (constants.rs `Mtm2Rules` air_pitch_control,
//! air_rotation_damping, ground_yaw_damping; SIM_MTM2.md, "Optional handling"), shared by every vehicle model that
//! steps a body by MTM2's integration. Leaving the rules out is each game's handling.

/// The trick strengths a host may set (any model's rules may carry them; `Mtm2Rules::trick`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TrickRules {
    pub air_pitch_control: Option<f64>,
    pub air_rotation_damping: Option<f64>,
    pub ground_yaw_damping: Option<f64>,
}

/// The aero damping's scale: `[rot, yaw]`, rot for the roll and pitch rates, yaw for the yaw rate.
pub fn trick_damping(rules: Option<&TrickRules>, aloft: bool) -> [f64; 2] {
    let rot = if aloft { rules.and_then(|r| r.air_rotation_damping).unwrap_or(1.0) } else { 1.0 };
    [rot, if aloft { rot } else { rules.and_then(|r| r.ground_yaw_damping).unwrap_or(1.0) }]
}

/// The pitch moment the pedals give with all four wheels off, for moment[0] (body x): throttle nose up, brakes nose
/// down, `air_pitch_control` rad/s² a full pedal on the pitch inertia `pitch_inertia`. 0 on the ground or without the
/// rule.
pub fn trick_pitch_moment(
    rules: Option<&TrickRules>, aloft: bool, throttle: f64, brake_front: f64, brake_rear: f64, pitch_inertia: f64,
) -> f64 {
    let k = if aloft { rules.and_then(|r| r.air_pitch_control).unwrap_or(0.0) } else { 0.0 };
    if k == 0.0 { 0.0 } else { -(throttle - 0.5 * (brake_front + brake_rear)) * k * pitch_inertia }
}
