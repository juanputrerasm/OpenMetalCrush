//! A truck that names files no mounted archive has says which (`TruckRender::missing`, OMC only; docs/OPENMTM2_BUGS.md):
//! a 4x4 Evolution 2 add-on that uses the stock tires of TRUCK.POD (HumEVsRE.POD's Hummer), raced without Evo 2's
//! archives mounted, has no tires and rolls on MTM2's. Reads Evo 2's TRUCK.POD; skips when it is absent.

mod common;

use omc_assets::foreign_truck::build_foreign_truck_render;
use omc_assets::install::mount_file_as;
use omc_assets::pod_set::{BytesSource, Mount, PodSet};
use omc_assets::truck::missing_notice;
use openphotex::pod::{parse_pod, write_pod1, Pod1Entry};

/// An in-memory add-on of the game, holding `files`.
fn addon(name: &str, files: &[(&str, Vec<u8>)]) -> Mount {
    let list: Vec<_> = files.iter().map(|(n, d)| Pod1Entry { name: n, data: d, palette_name: None }).collect();
    let bytes = write_pod1(name, &list).unwrap();
    Mount { name: name.into(), archive: parse_pod(&bytes).unwrap(), family: Some("EVO2".into()), game: Some("EVO2".into()), source: Box::new(BytesSource(bytes)) }
}

#[test]
fn an_evo_truck_without_its_tires_says_so() {
    let Some(path) = omc_assets::install::find_case_insensitive(&common::games().join("evo2"), "TRUCK.POD") else {
        eprintln!("skipped: no 4x4 Evolution 2 install");
        return;
    };
    let stock = || mount_file_as(&path, "TRUCK.POD", "EVO2").unwrap();
    let trk = PodSet::new(vec![stock()]).read("TRUCK\\JGCRSUV.TRK").unwrap().expect("JGCRSUV.TRK");

    // The stock truck has every file it names.
    let built = build_foreign_truck_render(&PodSet::new(vec![stock()]), "EVO2:JGCRSUV.TRK").expect("built");
    assert!(built.render.missing.is_empty(), "{:?}", built.render.missing);
    assert!(missing_notice(&built.render).is_none());
    assert!(built.render.parts.iter().any(|p| p.role == "tireLeft") && built.sim.tire.is_some());

    // An add-on naming tires no archive has: drawn without them, rolled on no tire of its own, and named.
    let text = String::from_utf8_lossy(&trk).replace("chltdtire", "NoSuchTire").into_bytes();
    let vfs = PodSet::new(vec![addon("ADDON.POD", &[("TRUCK\\JGCRSUV.TRK", text)]), stock()]);
    let built = build_foreign_truck_render(&vfs, "EVO2:JGCRSUV.TRK").expect("built");
    assert!(!built.render.parts.iter().any(|p| p.role.starts_with("tire")));
    assert!(built.sim.tire.is_none());
    assert_eq!(built.render.missing, vec!["MODELS\\NOSUCHTIRE16L.SMF".to_string()]);
    let notice = missing_notice(&built.render).unwrap();
    assert!(notice.contains("EVO2:JGCRSUV.TRK") && notice.ends_with("is missing MODELS\\NOSUCHTIRE16L.SMF"), "{notice}");
}
