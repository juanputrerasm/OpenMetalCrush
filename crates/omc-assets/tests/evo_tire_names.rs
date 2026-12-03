//! An Evolution truck's tires as 4x42.exe names them (`0x5ef9ac`; docs/OPENMTM2_BUGS.md): `<base>16l.smf` and its 12
//! and 08 levels, and without them one model per side, `<base>l.smf`. fordWRC.pod's Ford names "XLS12" and carries
//! MODELS\XLS12L.SMF and XLS12R.SMF; read by the base-plus-detail names only, it was drawn without wheels. Builds an
//! add-on of that shape from Evo 2's stock tires; skips when TRUCK.POD is absent. With `OMC_FORDWRC=<fordWRC.pod>`
//! it builds the add-on itself too, and checks where its hubs rest under MTM2's physics (docs/OPENMTM2_BUGS.md).

mod common;

use omc_assets::foreign_truck::build_foreign_truck_render;
use omc_assets::install::mount_file_as;
use omc_assets::pod_set::{BytesSource, Mount, PodSet};
use openphotex::pod::{parse_pod, write_pod1, Pod1Entry};

fn addon(name: &str, files: &[(&str, Vec<u8>)]) -> Mount {
    let list: Vec<_> = files.iter().map(|(n, d)| Pod1Entry { name: n, data: d, palette_name: None }).collect();
    let bytes = write_pod1(name, &list).unwrap();
    Mount { name: name.into(), archive: parse_pod(&bytes).unwrap(), family: Some("EVO2".into()), game: Some("EVO2".into()), source: Box::new(BytesSource(bytes)) }
}

#[test]
fn an_evo_tire_named_without_a_detail_level_is_found() {
    let Some(path) = omc_assets::install::find_case_insensitive(&common::games().join("evo2"), "TRUCK.POD") else {
        eprintln!("skipped: no 4x4 Evolution 2 install");
        return;
    };
    let stock = PodSet::new(vec![mount_file_as(&path, "TRUCK.POD", "EVO2").unwrap()]);
    let read = |n: &str| stock.read(n).unwrap().unwrap_or_else(|| panic!("{n}"));
    let trk = String::from_utf8_lossy(&read("TRUCK\\JGCRSUV.TRK")).replace("chltdtire", "XLS12").into_bytes();
    let (left, right) = (read("MODELS\\33X12_16L.SMF"), read("MODELS\\33X12_16R.SMF"));
    let vfs = |files: &[(&str, Vec<u8>)]| {
        PodSet::new(vec![addon("ADDON.POD", files), mount_file_as(&path, "TRUCK.POD", "EVO2").unwrap()])
    };

    // XLS12L.SMF and XLS12R.SMF, as fordWRC.pod names them (lower case in the archive).
    let built = build_foreign_truck_render(
        &vfs(&[("TRUCK\\JGCRSUV.TRK", trk.clone()), ("MODELS\\XLS12l.smf", left.clone()), ("MODELS\\XLS12r.smf", right.clone())]),
        "EVO2:JGCRSUV.TRK",
    )
    .expect("built");
    assert!(built.render.missing.is_empty(), "{:?}", built.render.missing);
    for role in ["tireLeft", "tireRight"] {
        assert!(built.render.parts.iter().any(|p| p.role == role && !p.model.meshes.is_empty()), "{role}");
    }
    // The tire the simulation rolls on is the model's: 33 inches tall.
    let tire = built.sim.tire.expect("tire");
    assert!((tire.radius_ft - 1.375).abs() < 0.01, "{tire:?}");

    // `<base>16l.smf` wins over `<base>l.smf`, as the game's test does.
    let built = build_foreign_truck_render(
        &vfs(&[("TRUCK\\JGCRSUV.TRK", trk.clone()), ("MODELS\\XLS1216L.SMF", left.clone()), ("MODELS\\XLS12L.SMF", read("MODELS\\31X10_16L.SMF"))]),
        "EVO2:JGCRSUV.TRK",
    )
    .expect("built");
    assert!((built.sim.tire.unwrap().radius_ft - 1.375).abs() < 0.01);
}

#[test]
fn fordwrc_has_its_wheels() {
    let Some(path) = std::env::var_os("OMC_FORDWRC").map(std::path::PathBuf::from).filter(|p| p.is_file()) else {
        eprintln!("skipped: OMC_FORDWRC is not set");
        return;
    };
    let vfs = PodSet::new(vec![mount_file_as(&path, "FORDWRC.POD", "EVO2").unwrap()]);
    let built = build_foreign_truck_render(&vfs, "EVO2:FORD.TRK").expect("built");
    assert!(built.render.missing.is_empty(), "{:?}", built.render.missing);
    assert!(built.render.parts.iter().any(|p| p.role == "tireLeft") && built.render.parts.iter().any(|p| p.role == "tireRight"));
    let tire = built.sim.tire.expect("tire");
    assert!((tire.radius_ft - 1.167).abs() < 0.01, "{tire:?}");
    // Under MTM2's physics its hubs rest half its 1 ft travel up from `static_bpos` (y 0.1), as 4x42.exe's springs
    // settle it (omc-sim `evo_rest_hubs`).
    let anchors: Vec<[f64; 3]> = built.sim.anchors.iter().flatten().copied().collect();
    let rest = omc_sim::cpr_anchors::evo_rest_hubs(built.sim.evo_spec.as_ref().unwrap(), &anchors).expect("rest hubs");
    assert!(rest.iter().all(|h| (h[1] - 0.6).abs() < 1e-9), "{rest:?}");
}
