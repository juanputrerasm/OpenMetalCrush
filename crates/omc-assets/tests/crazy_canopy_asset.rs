//! Real asset regression: provide the original CZ2000.POD and generated patch
//! POD through OMC_CZ2000 and OMC_CZROOF. No proprietary fixture is checked in.
use omc_assets::{install::mount_file_as, pod_set::PodSet, track::{build_track, BuildOptions}};

#[test]
fn patched_crazy_2001_build_uses_corrected_two_sided_roof() {
    let (Some(source), Some(patch)) = (std::env::var_os("OMC_CZ2000"), std::env::var_os("OMC_CZROOF")) else { return };
    let track = || mount_file_as(std::path::Path::new(&source), "CZ2000.POD", "EVO2").unwrap();
    let fix = || mount_file_as(std::path::Path::new(&patch), "FIXMORE4.POD", "MTM2").unwrap();
    let original = PodSet::new(vec![track()]).scoped("EVO2");
    let patched = PodSet::new(vec![fix(), track()]).scoped("EVO2");
    let sit = r"WORLD\CZ2000.SIT";
    let opts = BuildOptions::default();
    let a = build_track(&original, sit, &opts).unwrap();
    let b = build_track(&patched, sit, &opts).unwrap();
    let find = |r: &omc_assets::track::TrackBuild| r.render.models.iter().position(|m| m.name.eq_ignore_ascii_case("CZ3STAND.SMF")).unwrap();
    let (x,y) = (&a.render.models[find(&a)], &b.render.models[find(&b)]);
    let (xm,ym) = (&x.meshes[0], &y.meshes[0]);
    assert_eq!(xm.positions.len(), 220 * 9);
    assert_eq!(ym.positions.len(), 214 * 9);
    assert_eq!(ym.normals.len(), 214 * 9);
    assert_eq!(ym.uvs.len(), 214 * 6);
    assert!(xm.cutout && ym.cutout && xm.double_sided && ym.double_sided);
    assert_eq!(xm.texture_name, ym.texture_name);
    assert_eq!(x.bounds, y.bounds);
    assert_eq!(a.render.models.len(), b.render.models.len());
    for (x,y) in a.render.models.iter().zip(&b.render.models) {
        assert_eq!(x.name,y.name);
        if !x.name.eq_ignore_ascii_case("CZ3STAND.SMF") {
            assert_eq!(x.meshes.len(), y.meshes.len());
            for (xm,ym) in x.meshes.iter().zip(&y.meshes) {
                assert_eq!(xm.positions,ym.positions);
                assert_eq!(xm.normals,ym.normals);
                assert_eq!(xm.uvs,ym.uvs);
            }
        }
    }
}
