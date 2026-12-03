//! The game's replay box table on a stock track (OpenMTM2 tests/replay.test.mjs "stock Mud Pie: the game's box table
//! leaves out the six ramps that open the SIT"). Skips without the MTM2 install.

mod common;

use omc_assets::track::replay_box_order;
use openphotex::mtm::sit::parse_mtm_sit;

#[test]
fn stock_mud_pie_s_box_table_leaves_out_the_six_ramps_that_open_the_sit() {
    let t = common::RefTrack { name: "CIRC5", sit: Some("WORLD\\CIRC5.SIT"), pod: None, game: None, vehicles: None };
    let Some((vfs, sit)) = common::mount_track(&t) else {
        eprintln!("no MTM2 install");
        return;
    };
    let bytes = vfs.read(&sit).unwrap().expect("CIRC5.SIT in GAME.POD");
    let sit = parse_mtm_sit(&bytes, "CIRC5.SIT", 8192.0);
    let order = replay_box_order(&sit.boxes);
    assert!(sit.boxes[..6].iter().all(|b| b.box_type == 99.0), "the six ramps open the SIT");
    assert_eq!(order.len(), sit.boxes.len() - 6);
    assert_eq!(order[0], 6, "object 0 is SIT box 6, as Community Patch 3's replays of Mud Pie say");
}
