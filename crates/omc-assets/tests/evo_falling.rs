//! 4x4 Evolution tracks whose course cannot be chained (the last and first straights parallel, so their join's arc has
//! no centre): the course is bridged there rather than dropped, and the trucks race instead of being lifted and dropped
//! at the start for ever (`course_repair::bridge_broken_joins`). Skips when the game's files are absent.

mod common;

use omc_assets::session::{session_init, InitOptions};
use omc_assets::track::{build_track, BuildOptions};
use omc_sim::session::Session;
use omc_sim::StepInput;

#[test]
fn egypts_trucks_race_and_are_not_dropped_at_the_start() {
    let Some(t) = common::ref_track("EGYPT") else { return };
    let Some((vfs, sit)) = common::mount_track(&t) else {
        eprintln!("no 4x4 Evolution 2 install");
        return;
    };
    let build = build_track(&vfs, &sit, &BuildOptions { truck_files: t.vehicles.clone().unwrap_or_default(), ..Default::default() }).unwrap();
    for rules in ["evo1", "omtm2"] {
        let init = session_init(&build, rules, 2, &InitOptions { vehicles: t.vehicles.clone(), ..Default::default() }).unwrap();
        let mut s = Session::new(init).unwrap();
        assert!(!s.world.course.is_empty(), "{rules}: the course is kept");
        let start: Vec<_> = s.trucks.iter().map(|t| t.state.pos).collect();
        let (mut hops, mut far) = (vec![0u32; start.len()], vec![0f64; start.len()]);
        let mut input = StepInput::default();
        for _ in 0..(30.0 / s.world.step) as usize {
            let y: Vec<f64> = s.trucks.iter().map(|t| t.state.pos[1]).collect();
            s.step(&mut input);
            for (i, t) in s.trucks.iter().enumerate() {
                hops[i] += (t.state.pos[1] - y[i] > 8.0) as u32;
                far[i] = far[i].max((t.state.pos[0] - start[i][0]).hypot(t.state.pos[2] - start[i][2]));
            }
        }
        assert!(hops.iter().all(|h| *h <= 2), "{rules}: put up in the air again and again {hops:?}");
        // The computer trucks: one that rolls beside the start may stay, the field does not.
        let away = far.iter().skip(1).filter(|f| **f > 400.0).count();
        assert!(away * 2 >= far.len() - 1, "{rules}: the field left the start {far:?}");
    }
}

/// A tree's trunk stops a truck, and the touch is told for the drawing (docs/EVO2_EXE_ANALYSIS.md 2.5).
#[test]
fn a_tree_stops_a_truck_and_is_touched() {
    let Some(t) = common::ref_track("EGYPT") else { return };
    let Some((vfs, sit)) = common::mount_track(&t) else {
        eprintln!("no 4x4 Evolution 2 install");
        return;
    };
    let build = build_track(&vfs, &sit, &BuildOptions { truck_files: t.vehicles.clone().unwrap_or_default(), ..Default::default() }).unwrap();
    let trees: Vec<_> = build.sim.walls.iter().flatten().filter(|w| w.tree.is_some()).collect();
    assert!(!trees.is_empty(), "the track has trees");
    for w in &trees {
        assert!(w.size.iter().all(|v| (0.1..40.0).contains(v)), "a trunk's size: {:?}", w.size);
    }
    eprintln!("{} trees, trunks {:?}", trees.len(), trees.iter().take(4).map(|w| w.size).collect::<Vec<_>>());
    let init = session_init(&build, "omtm2", 1, &InitOptions { vehicles: t.vehicles.clone(), ..Default::default() }).unwrap();
    let mut s = Session::new(init).unwrap();
    let mut input = StepInput::default();
    // The truck set down square before a tree on level ground, driven at it at 40 ft/s.
    let level = |x: f64, z: f64| s.world.ap_height(x, z);
    let tree = trees.iter().find(|w| {
        let h = level(w.pos[0], w.pos[2]);
        (-40..=40).step_by(10).all(|d| (level(w.pos[0], w.pos[2] + d as f64) - h).abs() < 1.5)
    });
    let Some(tree) = tree else { return };
    let st = &mut s.trucks[0].state;
    let ground = tree.foot.unwrap()[1];
    st.pos = [tree.pos[0], ground + 6.0, tree.pos[2] - 30.0];
    st.matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    st.bvel = [0.0, 0.0, 40.0];
    let mut touched = false;
    for _ in 0..120 {
        s.step(&mut input);
        touched |= s.take_fallen().iter().any(|h| h.half > 0.0);
    }
    assert!(touched, "the tree is touched");
    assert!(s.trucks[0].state.pos[2] < tree.pos[2], "the trunk stops the truck: {:?} tree {:?}", s.trucks[0].state.pos, tree.pos);
}
