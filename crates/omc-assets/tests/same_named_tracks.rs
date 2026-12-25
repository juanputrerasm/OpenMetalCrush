//! Tracks of two games with one file name (`CatalogTrack::key`): with every game mounted, each builds as itself, the
//! Evolution 2 `CASTLE.SIT` (Castle Rock) not as Monster Truck Madness 1's (Highlands Rally). Skips without the games.

mod common;

use omc_assets::catalog::build_catalog;
use omc_assets::pod_set::PodSet;
use omc_assets::track::{build_track, scoped_view, BuildOptions};

#[test]
fn each_builds_from_its_own_game() {
    let mut mounts = common::retail().unwrap_or_default();
    for (game, dir) in [("MTM1", "mtm1"), ("EVO1", "evo1"), ("EVO2", "evo2"), ("CPR", "cpr")] {
        mounts.extend(omc_assets::install::mount_game_folder(&common::games().join(dir), game).unwrap_or_default());
    }
    let vfs = PodSet::new(mounts);
    let catalog = build_catalog(&vfs);
    let mut keys: Vec<&str> = catalog.tracks.iter().map(|t| t.key()).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), catalog.tracks.len(), "every track has a key of its own");
    let doubles: Vec<_> = catalog.tracks.iter().filter(|t| t.own_key.is_some()).collect();
    eprintln!("{:?}", doubles.iter().map(|t| (t.key(), &t.name)).collect::<Vec<_>>());
    for second in doubles {
        for t in [catalog.track(&second.file).unwrap(), catalog.track(second.key()).unwrap()] {
            let build = build_track(&scoped_view(&vfs, t.scope.as_deref()), &t.path, &BuildOptions::default()).unwrap();
            assert_eq!(build.render.track_name.as_deref(), Some(t.name.as_str()), "{}", t.key());
            assert_eq!(build.render.game, t.game, "{}", t.key());
        }
    }
}
