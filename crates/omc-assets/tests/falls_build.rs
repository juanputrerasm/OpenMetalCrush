//! Community Patch 4 beta 0.53's waterfalls built from a real .WFL (omc-assets `falls`, OpenMTM2
//! tests/cp4-falls.test.mjs's game case): the CP4 sandbox's fog test track (`cp4sandbox053/fog_test.pod`, the same
//! archive OpenPhotex's fall fixtures come from) over the MTM2 install. Skips when either is absent.
mod common;

use omc_assets::install::mount_file;
use omc_assets::pod_set::PodSet;
use omc_assets::track::{build_track, BuildOptions};

#[test]
fn the_sandboxs_waterfalls_are_read_and_built_on_its_terrain() {
    let pod = common::games().join("cp4sandbox053").join("fog_test.pod");
    let Some(retail) = common::retail() else { return };
    if !pod.exists() {
        return;
    }
    let mut mounts = vec![mount_file(&pod, "fog_test.pod").unwrap()];
    mounts.extend(retail);
    let vfs = PodSet::new(mounts);
    let build = build_track(&vfs, "WORLD\\FOGTEST.SI2", &BuildOptions::default()).expect("the track builds");
    let falls = build.render.falls.as_ref().expect("the falls are built");
    assert!(!falls.falls.is_empty(), "{:?}", build.notices);
    assert_eq!(falls.vertices.len() % 16, 0);
    for f in &falls.falls {
        assert!(f.first_index + f.index_count <= falls.indices.len());
        assert!(f.index_count > 0 && f.index_count % 3 == 0);
    }
    assert!(falls.indices.iter().all(|&i| (i as usize) < falls.vertices.len() / 16));
    assert_eq!(build.render.fall_texture_of.len(), falls.falls.len());
    // The sandbox's fog volumes (its two type 14 boxes) and each landing stream's mist after them, each with the ground
    // under it (game/fog-volumes.js `fogVolumesOf`, `withFallMists`, `withFogGround`).
    let fog = &build.render.fog_volumes;
    assert!(fog.len() >= 2 && fog.len() <= omc_rules::fog_volumes::FOG_VOLUMES_KEPT);
    assert!(fog[..2].iter().all(|v| v.fall.is_none()) && fog[2..].iter().all(|v| v.fall.is_some()));
    assert!(fog.iter().all(|v| v.ground.as_ref().is_some_and(|g| g.len() == 32 * 32)));
    // Its vegetation by species (worker/cp4-world.js `buildVegetation`): trees with their cards, and the grass.
    let veg = &build.render.vegetation;
    assert!(veg.iter().any(|s| !s.grass && s.card.is_some()) && veg.iter().any(|s| s.grass));
    assert!(veg.iter().all(|s| s.place.len() % omc_rules::vegetation::VEG_PLACE_STRIDE == 0 && !s.place.is_empty()));
    assert!(veg.iter().all(|s| build.render.model_index.contains_key(&s.model)));
    eprintln!("{} falls, {} vertices, first at {:?}", falls.falls.len(), falls.vertices.len() / 16, falls.falls[0].anchor_ft);
}
