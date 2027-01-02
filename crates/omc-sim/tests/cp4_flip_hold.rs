//! Community Patch 4 beta 0.56 hotfix 5's flip count-down in the session (OpenMTM2 tests/cp4-flip-hold.test.mjs,
//! docs/CP4_056_HOTFIX5.md; OpenPhotex recovery `flip_hold`): a choice for the OpenMTM2 and CommPatch4 physics.

use omc_sim::session::Session;
use omc_sim::SessionInit;
use serde_json::json;

fn held(rules: &str, flip_hold: bool) -> bool {
    let init: SessionInit = serde_json::from_value(json!({
        "heights": vec![50u8; 65536], "clr": vec![0u16; 65536], "textureValues": vec![0i32; 64],
        "waterLevelFt": 0, "weather": 0, "difficulty": 1, "rules": rules, "cp4Rules055": { "flipHold": flip_hold },
        "trucks": [{ "truck": {}, "start": { "pos": [1000, 106, 1000], "heading": 0 }, "autopilot": false }],
    }))
    .expect("the init");
    Session::new(init).expect("the session").trucks[0].recovery.flip_hold
}

#[test]
fn a_choice_for_the_openmtm2_and_commpatch4_physics() {
    assert!(held("omtm2", true));
    assert!(held("cp4", true));
    assert!(!held("mtm2", true));
    assert!(!held("mtm1", true));
    assert!(!held("omtm2", false));
}
