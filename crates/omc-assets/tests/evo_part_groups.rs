//! A 4x4 Evolution truck's body is drawn with its own groups and those of the parts its TRK fits, as PARTS\PARTS.TXT
//! names them (4x42.exe 0x5d43f0 and 0x5ea8e0; OpenMTM2 docs/EVO2_EXE_ANALYSIS.md 6.8). Reads both games' TRUCK.POD
//! and Evo 2's PARTS.POD, and skips without them.

mod common;

use omc_assets::foreign_truck::build_foreign_truck_render;
use omc_assets::install::{find_case_insensitive, mount_file_as};
use omc_assets::pod_set::PodSet;

fn groups(vfs: &PodSet, file: &str) -> Vec<String> {
    let built = build_foreign_truck_render(vfs, file).expect("built");
    let body = built.render.parts.iter().find(|p| p.role == "body").expect("body");
    body.model.meshes.iter().map(|m| m.group_name.to_uppercase()).collect()
}

fn is_part(g: &String) -> bool {
    ["BUSHBAR", "SKID", "FOGB", "FOGR", "WINCH", "SNORKEL", "ROLLBR"].iter().any(|p| g.starts_with(p))
}

#[test]
fn part_groups_follow_the_fitted_parts() {
    let Some(parts) = find_case_insensitive(&common::games().join("evo2"), "PARTS.POD") else {
        eprintln!("skipped: no 4x4 Evolution 2 install");
        return;
    };
    for (dir, game) in [("evo1", "EVO1"), ("evo2", "EVO2")] {
        let Some(trucks) = find_case_insensitive(&common::games().join(dir), "TRUCK.POD") else {
            eprintln!("skipped: no {dir} install");
            continue;
        };
        let stock = || mount_file_as(&trucks, "TRUCK.POD", game).unwrap();
        let full = PodSet::new(vec![stock(), mount_file_as(&parts, "PARTS.POD", "EVO2").unwrap()]);
        // CBLS242 is sold with a bush guard, skid plates and fog lights; CBLS24 is the same truck with nothing fitted.
        let fitted = groups(&full, &format!("{game}:CBLS242.TRK"));
        for g in ["BODY", "BUSHBAR", "SKID", "FOGB2", "FOGB3"] {
            assert!(fitted.iter().any(|x| x == g), "{game}: {g} in {fitted:?}");
        }
        assert!(!fitted.iter().any(|g| g == "WINCH" || g == "SNORKEL"), "{game}: {fitted:?}");
        let plain = groups(&full, &format!("{game}:CBLS24.TRK"));
        assert!(plain.iter().any(|g| g == "BODY") && !plain.iter().any(is_part), "{game}: {plain:?}");
        // Without the parts list the fitted truck is drawn bare, and still whole.
        let bare = groups(&PodSet::new(vec![stock()]), &format!("{game}:CBLS242.TRK"));
        assert!(bare.iter().any(|g| g == "BODY") && !bare.iter().any(is_part), "{game}: {bare:?}");
    }
}
