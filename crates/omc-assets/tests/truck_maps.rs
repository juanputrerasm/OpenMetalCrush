//! A truck's Community Patch 3 normal map and occlusion ride along with its art (truck-build.js `loadNormalMap`,
//! `loadAoMap`): GMC1500TT.POD's body art `GMC1500TPY` has `GMC1500TPY_N`, whose alpha is the shine mask that keeps
//! its window net's record from mirroring the sky. Reads the local install's GMC1500TT.POD; skips when it is absent.

mod common;

use omc_assets::install::mount_file_as;
use omc_assets::palette::PaletteResolver;
use omc_assets::pod_set::PodSet;
use omc_assets::truck::build_truck_render;

#[test]
fn a_trucks_normal_map_is_loaded_with_its_art() {
    let mtm2 = common::games().join("mtm2");
    let Some(path) = omc_assets::install::find_case_insensitive(&mtm2, "GMC1500TT.POD") else {
        eprintln!("skipped: no GMC1500TT.POD in the install");
        return;
    };
    let vfs = PodSet::new(vec![mount_file_as(&path, "GMC1500TT.POD", "MTM2").unwrap()]);
    let palettes = PaletteResolver::new(&vfs, "MTM2", None);
    let built = build_truck_render(&vfs, "GMC1500TT.TRK", &palettes).expect("built");
    let names: Vec<&str> = built.textures.iter().map(|t| t.name.as_str()).collect();
    assert!(names.iter().any(|n| n.eq_ignore_ascii_case("GMC1500TPY_N")), "{names:?}");
}
