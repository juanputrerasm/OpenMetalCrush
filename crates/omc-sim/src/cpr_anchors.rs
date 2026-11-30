//! Port of OpenMTM2's `src/shared/cpr-anchors.js`: a CPR car's wheel anchors for a vehicle model's springs.

/// A CPR car's anchors for a model whose springs sag `sag_ft` (feet, the same for both axles) under its weight, from
/// where its hubs rest (`restHubs`): MTM2's model sags a car far more than CPR's does, and the car is to rest at its
/// ride height under either.
pub fn cpr_anchors_for_sag(rest_hubs: &[[f64; 3]], sag_ft: f64) -> Vec<[f64; 3]> {
    rest_hubs.iter().map(|h| [h[0], h[1] - sag_ft, h[2]]).collect()
}
