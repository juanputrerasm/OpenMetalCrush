//! An object of any mass over 0 is dynamic (MONSTER.EXE 0x5498d5 tests the mass's sign, MTM2_PHYSICS.md 14.15): Crazy
//! 98's cones weigh 0.09 slugs, and one that a truck clips is knocked off, not carried on its nose all race. Skips when
//! the game's files are absent.

mod common;

use omc_assets::session::{session_init, InitOptions};
use omc_assets::track::{build_track, BuildOptions};
use omc_sim::session::{Keys, Session};
use omc_sim::StepInput;
use openphotex_sim::mtm2::world::ground::Mtm2Ground;

#[test]
fn a_clipped_cone_does_not_ride_the_truck() {
    let Some(mounts) = common::retail() else {
        eprintln!("no Monster Truck Madness 2 install");
        return;
    };
    let vfs = omc_assets::pod_set::PodSet::new(mounts);
    let build = build_track(&vfs, "WORLD\\CRAZY98.SIT", &BuildOptions { truck_files: vec!["BIGFOOT.TRK".into()], ..Default::default() }).unwrap();
    for off in [-4.5, 4.0] {
        let mut init = session_init(&build, "omtm2", 1, &InitOptions { autopilot: false, ..Default::default() }).unwrap();
        init.trucks.truncate(1);
        let mut s = Session::new(init).unwrap();
        let mut input = StepInput::default();
        for _ in 0..(5.0 / s.world.step) as usize {
            s.step(&mut input);
        }
        let k = (0..s.level_boxes.len()).find(|&k| (s.level_boxes[k].mass - 0.093243).abs() < 1e-4).expect("a cone");
        assert!(s.level_boxes[k].dynamic);
        let c = s.level_boxes[k].pos;
        let h = s.world.ground.height(c[0], c[2] - 40.0);
        let t = &mut s.trucks[0].state;
        let level = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        (t.pos, t.euler, t.matrix) = ([c[0] + off, h + 6.0, c[2] - 40.0], [0.0; 3], level);
        (t.prev_pos, t.prev_matrix, t.bvel, t.rates) = (t.pos, level, [0.0, 0.0, 60.0], [0.0; 3]);
        input.keys = Some(Keys { accelerate: true, ..Default::default() });
        for _ in 0..(12.0 / s.world.step) as usize {
            s.step(&mut input);
        }
        let (b, t) = (&s.level_boxes[k], &s.trucks[0].state);
        let apart = (b.pos[0] - t.pos[0]).hypot(b.pos[2] - t.pos[2]);
        assert!((b.pos[0] - c[0]).hypot(b.pos[2] - c[2]) > 1.0, "{off} ft across: clipped");
        assert!(apart > 20.0, "{off} ft across: left behind, {apart:.0} ft");
        let up = b.pos[1] - s.world.ground.height(b.pos[0], b.pos[2]);
        assert!(up < 6.0, "{off} ft across: on the ground, {up:.1} ft over it");
    }
}
