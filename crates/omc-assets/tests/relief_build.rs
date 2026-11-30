//! The drawn ground on stock tracks (OpenMTM2 tests/relief-mesh.test.mjs "stock tracks: the drawn ground is built within
//! its budget, and is the game's wherever something stands on it"), and the mesh as OpenMTM2 builds it (counts and sums
//! node gives for its `buildTrackRender` with `visuals.smoothing`). Skips without the MTM2 install.

mod common;

use omc_assets::relief_mesh::DEFAULT_VERTEX_BUDGET;
use omc_assets::track::{build_track, BuildOptions};
use omc_rules::terrain_relief::{create_relief, ReliefHeights};
use omc_rules::visuals::TrackVisuals;

/// Name, fine vertices, fine indices, coarse vertices, coarse indices, the sums of the two levels' positions, the
/// keepouts and the course's calm points, as node gives them.
type Expected = (&'static str, usize, usize, usize, usize, f64, f64, usize, usize);
const JS: [Expected; 3] = [
    ("TPARK", 467115, 1309788, 265158, 404166, -252905758.01439667, 44918062.17883301, 309, 1180),
    ("ROCKQRY", 435135, 1191378, 263624, 398406, 242718.32068824768, 26756996.79645157, 111, 1265),
    ("SUMMIT1", 6133, 26556, 784, 1176, 4586704.7319869995, 582052.5651855469, 0, 1286),
];

#[test]
fn stock_tracks_build_the_drawn_ground_as_openmtm2_does() {
    for (name, fv, fi, cv, ci, fsum, csum, keepouts, calm) in JS {
        // A retail track: the retail archives alone.
        let t = common::RefTrack { name, sit: Some("WORLD\\TPARK.SIT"), pod: None, game: None, vehicles: None };
        let Some((vfs, _)) = common::mount_track(&t) else {
            eprintln!("no MTM2 install");
            return;
        };
        let sit = format!("WORLD\\{name}.SIT");
        let plain = build_track(&vfs, &sit, &BuildOptions::default()).unwrap();
        assert!(plain.render.terrain.relief.is_none() && plain.render.relief.is_none(), "{name}: nothing extra unless asked");
        let t0 = std::time::Instant::now();
        let build = build_track(&vfs, &sit, &BuildOptions { visuals: TrackVisuals { smoothing: true, ..Default::default() }, ..Default::default() }).unwrap();
        let relief_ms = build.timings.iter().find(|(s, _)| *s == "relief").map_or(0.0, |s| s.1);
        eprintln!("{name}: built in {:.0} ms, the relief {relief_ms:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);
        let terrain = &build.render.terrain;
        let levels = terrain.relief.as_ref().unwrap();
        let fine = &levels.fine.mesh;
        assert!(fine.positions.len() / 3 <= DEFAULT_VERTEX_BUDGET);
        assert_eq!(terrain.has_lte, plain.render.terrain.has_lte);
        assert_eq!((fine.positions.len() / 3, fine.indices.len()), (fv, fi), "{name}: fine");
        assert_eq!((terrain.mesh.positions.len() / 3, terrain.mesh.indices.len()), (cv, ci), "{name}: coarse");
        assert_eq!(fine.positions.iter().map(|&v| v as f64).sum::<f64>(), fsum, "{name}");
        assert_eq!(terrain.mesh.positions.iter().map(|&v| v as f64).sum::<f64>(), csum, "{name}");
        let data = build.render.relief.as_ref().unwrap();
        assert_eq!((data.keepouts.len() / 4, data.calm.len() / 4), (keepouts, calm), "{name}");
        let relief = create_relief(ReliefHeights::Steps(build.sim.heights.as_deref().unwrap()), Some(data));
        for k in (0..data.keepouts.len()).step_by(4) {
            assert_eq!(relief.offset_at(data.keepouts[k] as f64, data.keepouts[k + 1] as f64), 0.0, "{name}: object {}", k / 4);
        }
        if let Some(boxes) = &build.render.ground_boxes {
            for i in (0..boxes.positions.len()).step_by(300) {
                let (x, z) = (boxes.positions[i] as f64, -boxes.positions[i + 2] as f64);
                assert!(relief.offset_at(x, z).abs() < 1e-9, "{name}: ground box corner at {x}, {z}");
            }
        }
        let mut offsets = Vec::new();
        for s in &build.sim.course {
            for k in 0..=50 {
                let f = k as f64 * 0.02;
                offsets.push(relief.offset_at(s.start_ft[0] + (s.end_ft[0] - s.start_ft[0]) * f, s.start_ft[2] + (s.end_ft[2] - s.start_ft[2]) * f).abs());
            }
        }
        offsets.sort_by(|a, b| a.total_cmp(b));
        assert!(offsets[offsets.len() / 2] < 0.25, "{name}: median {}", offsets[offsets.len() / 2]);
    }
}

/// Track, Smooth terrain, fine vertices, fine indices, coarse vertices, coarse indices, the fine level's position sum,
/// the two levels' snow byte sums, the course's calm points, as node gives them in Snow (weather 5, `visuals.snow`).
type SnowExpected = (&'static str, bool, usize, usize, usize, usize, f64, u64, u64, usize);
const JS_SNOW: [SnowExpected; 3] = [
    ("ALASKA", true, 793235, 2781366, 270896, 424650, -251441985.01531982, 26405603, 13872474, 2354),
    ("ALASKA", false, 345909, 778302, 262480, 394356, -41828777.0, 15975553, 13250782, 2354),
    ("TPARK", true, 484877, 1393698, 265378, 405012, -279995529.45183563, 27932011, 19806332, 1180),
];

/// OpenMTM2 tests/relief-mesh.test.mjs "stock: a race in Snow is built with the snow's depth, with or without the
/// smoothed ground, within the budget".
#[test]
fn stock_a_race_in_snow_is_built_with_the_snows_depth() {
    use omc_rules::snow_cover::{SNOW_DEPTH_SCALE_FT, SNOW_MAX_FT};
    let byte = |s: f32| (s as f64 / SNOW_DEPTH_SCALE_FT * 255.0).round() as u64;
    for (name, smoothing, fv, fi, cv, ci, fsum, fsnow, csnow, calm) in JS_SNOW {
        let t = common::RefTrack { name, sit: Some("WORLD\\TPARK.SIT"), pod: None, game: None, vehicles: None };
        let Some((vfs, _)) = common::mount_track(&t) else {
            eprintln!("no MTM2 install");
            return;
        };
        let sit = format!("WORLD\\{name}.SIT");
        let visuals = TrackVisuals { smoothing, snow: true, ..Default::default() };
        let build = build_track(&vfs, &sit, &BuildOptions { weather: 5, visuals, ..Default::default() }).unwrap();
        let terrain = &build.render.terrain;
        let levels = terrain.relief.as_ref().unwrap();
        let fine = &levels.fine;
        assert_eq!(fine.snow.len(), fine.mesh.positions.len() / 3);
        assert_eq!(levels.coarse_snow.len(), terrain.mesh.positions.len() / 3);
        assert!(fine.mesh.positions.len() / 3 <= DEFAULT_VERTEX_BUDGET);
        assert_eq!((fine.mesh.positions.len() / 3, fine.mesh.indices.len()), (fv, fi), "{name} {smoothing}: fine");
        assert_eq!((terrain.mesh.positions.len() / 3, terrain.mesh.indices.len()), (cv, ci), "{name} {smoothing}: coarse");
        assert_eq!(fine.mesh.positions.iter().map(|&v| v as f64).sum::<f64>(), fsum, "{name} {smoothing}");
        assert_eq!(fine.snow.iter().map(|&s| byte(s)).sum::<u64>(), fsnow, "{name} {smoothing}: fine snow");
        assert_eq!(levels.coarse_snow.iter().map(|&s| byte(s)).sum::<u64>(), csnow, "{name} {smoothing}: coarse snow");
        let snow = build.render.ground_maps.snow.as_ref().unwrap();
        assert_eq!((snow.calm.len() / 4, snow.held.len()), (calm, 65536));
        // Without the smoothed ground the mesh is the game's ground, cut only for the snow.
        assert_eq!(build.render.relief.is_none(), !smoothing);
        let deepest = fine.snow.iter().map(|&s| byte(s)).max().unwrap_or(0);
        assert!((deepest as f64 / 255.0) * SNOW_DEPTH_SCALE_FT > SNOW_MAX_FT * 0.9, "deepest {deepest}");
    }
    // Not in Snow: no depth, no data.
    let t = common::RefTrack { name: "ALASKA", sit: Some("WORLD\\ALASKA.SIT"), pod: None, game: None, vehicles: None };
    let (vfs, _) = common::mount_track(&t).unwrap();
    let clear = build_track(&vfs, "WORLD\\ALASKA.SIT", &BuildOptions { weather: 0, visuals: TrackVisuals { smoothing: true, ..Default::default() }, ..Default::default() }).unwrap();
    assert!(clear.render.terrain.relief.as_ref().unwrap().fine.snow.is_empty());
    assert!(clear.render.ground_maps.snow.is_none());
}
