//! Port of OpenMTM2's `src/shared/cpr-anchors.js`: a CPR car's wheel anchors for a vehicle model's springs. Also where
//! a 4x4 Evolution vehicle's hubs rest (`evo_rest_hubs`, OMC only: docs/OPENMTM2_BUGS.md).

use openphotex_sim::evo::spec::{evo_springs, EvoVehicleSpec};

/// A CPR car's anchors for a model whose springs sag `sag_ft` (feet, the same for both axles) under its weight, from
/// where its hubs rest (`restHubs`): MTM2's model sags a car far more than CPR's does, and the car is to rest at its
/// ride height under either.
pub fn cpr_anchors_for_sag(rest_hubs: &[[f64; 3]], sag_ft: f64) -> Vec<[f64; 3]> {
    rest_hubs.iter().map(|h| [h[0], h[1] - sag_ft, h[2]]).collect()
}

/// Where a 4x4 Evolution vehicle's hubs rest in 4x42.exe: `anchors` (its `static_bpos`, lift kit fitted), which the
/// game treats as full droop (EVO2_PHYSICS.md 5.4), raised by the sag its default springs give (`setSprings`,
/// 0x5ecba0: half the shorter travel, EVO2_PHYSICS.md 2). Under MTM2's physics the vehicle rests there, its anchors set
/// for MTM2's sag as a CPR car's are: hung 1 ft down from full droop on MTM2's springs, a low car such as fordWRC.pod's
/// Ford sat on its sills with its origin at the ground's height, and the chase camera, stepping out from the origin,
/// stood under the ground. `None` without four anchors or a travel.
pub fn evo_rest_hubs(spec: &EvoVehicleSpec, anchors: &[[f64; 3]]) -> Option<Vec<[f64; 3]>> {
    let sag = evo_springs(spec, 0.5, 0.0).sag_ft;
    (sag > 0.0 && anchors.len() == 4).then(|| anchors.iter().map(|a| [a[0], a[1] + sag, a[2]]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openphotex_sim::evo::spec::{evo_spec_from_mtm2, Mtm2SpecInput};

    #[test]
    fn an_evo_vehicle_rests_half_its_shorter_travel_over_full_droop() {
        let mut spec = evo_spec_from_mtm2(&Mtm2SpecInput::default());
        spec.max_compr = [1.0, 1.5];
        let anchors = [[2.56, 0.1, 4.51], [-2.56, 0.1, 4.51], [2.56, 0.1, -4.35], [-2.56, 0.1, -4.35]];
        let rest = evo_rest_hubs(&spec, &anchors).unwrap();
        assert!(rest.iter().zip(&anchors).all(|(r, a)| r[0] == a[0] && r[2] == a[2] && (r[1] - 0.6).abs() < 1e-12), "{rest:?}");
        // On MTM2's springs (1 ft of sag) the anchors hang 0.4 ft under full droop.
        assert!(cpr_anchors_for_sag(&rest, 1.0).iter().all(|h| (h[1] + 0.4).abs() < 1e-12));
        assert!(evo_rest_hubs(&spec, &anchors[..3]).is_none());
        spec.max_compr = [0.0, 1.0];
        assert!(evo_rest_hubs(&spec, &anchors).is_none());
    }
}
