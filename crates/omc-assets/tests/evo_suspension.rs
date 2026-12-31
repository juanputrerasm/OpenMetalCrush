//! An Evolution truck's visible suspension (foreign-truck-build.js `evoSuspension`, 4x42.exe `0x5fdad0`): every stock
//! truck has one in its shock texture, though no file of the game holds a model of it, and AMT.TRK its own bars and
//! shocks. Skips when 4x4 Evolution 2's TRUCK.POD is absent.

mod common;

use omc_assets::foreign_truck::build_foreign_truck_render;
use omc_assets::install::mount_file_as;
use omc_assets::pod_set::PodSet;
use omc_rules::evo_suspension::EvoSuspension;

#[test]
fn an_evolution_truck_has_its_suspension() {
    let Some(path) = omc_assets::install::find_case_insensitive(&common::games().join("evo2"), "TRUCK.POD") else {
        eprintln!("skipped: no 4x4 Evolution 2 install");
        return;
    };
    let vfs = PodSet::new(vec![mount_file_as(&path, "TRUCK.POD", "EVO2").unwrap()]);
    let of = |file: &str| {
        let built = build_foreign_truck_render(&vfs, &format!("EVO2:{file}")).expect(file);
        let s = built.render.suspension.expect(file);
        for name in [&s.shock_texture_name, &s.bar_texture_name].into_iter().filter(|n| !n.is_empty()) {
            assert!(built.textures.iter().any(|t| &t.name == name), "{file}: {name}");
        }
        (s.shock_texture_name, s.evo.expect(file))
    };
    // DRTT.TRK, a race truck: independent all round, a floor under it.
    let (art, evo) = of("DRTT.TRK");
    assert_eq!(art, "SUSP.RAW");
    let EvoSuspension::Own { axles, floor } = evo else { panic!("{evo:?}") };
    assert!(axles.iter().all(|a| a.independent && !a.leaf) && floor.is_some());
    // CBLS24.TRK, a Class 1 truck: a solid rear axle on leaf springs, no floor.
    let EvoSuspension::Own { axles, floor } = of("CBLS24.TRK").1 else { panic!() };
    assert!(axles[0].independent && axles[1].solid && axles[1].leaf && floor.is_none(), "{axles:?}");
    let (art, evo) = of("AMT.TRK");
    assert_eq!(art, "SHOCK2.TIF");
    assert!(matches!(evo, EvoSuspension::Bars { .. }));
}
