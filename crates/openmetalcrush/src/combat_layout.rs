//! The race screen's part of the party modes' ground and of Deathmatch's race data, ported from OpenMTM2
//! `src/ui/screens/race.js`: the spawn ground made from the track build (`createSpawnGround(build, terrainOfBuild(build))`,
//! game/spawn-ground.js), which the filled start grid (`fillGrid`) and Deathmatch's spawn spots stand on, and
//! Deathmatch's `prepareExtensionRace` call with the build, the filled grid and each entrant's slot, its starts put on
//! the session's trucks (`start(index, fallback)`).

use omc_assets::track::TrackBuild;
use omc_rules::extensions::combat_race::{prepare_deathmatch, DeathmatchTrack};
use omc_rules::extensions::deathmatch::{LevelObject, Spot};
use omc_rules::extensions::race_loader::{ExtensionRace, PrepareCtx};
use omc_rules::extensions::Manifest;
use omc_sim::init::StartInit;
use omc_sim::spawn_ground::{SpawnGround, SpawnInput};
use omc_sim::SessionInit;
use openphotex_sim::mtm2::{create_level_box, GroundBoxScale, LevelBoxSource, ModelBounds, RoadTriangles};

/// The simulation's terrain of a build (shared/build-terrain.js `terrainOfBuild`).
fn terrain_of_build(build: &TrackBuild) -> Option<openphotex_sim::mtm2::Mtm2Terrain> {
    let sim = &build.sim;
    let cells = if sim.world_cells == 512 { 512 } else { 256 };
    match (&sim.heights_ft, &sim.heights) {
        (Some(h), _) => openphotex_sim::mtm2::create_terrain_ft(h.clone(), sim.water_level_ft, sim.fine_ft.clone(), cells).ok(),
        (None, Some(h)) => openphotex_sim::mtm2::create_terrain(h.clone(), sim.water_level_ft, 256).ok(),
        _ => None,
    }
}

/// The spawn ground of a track build (`createSpawnGround`): its terrain, ground boxes, road and mesh layers, and a
/// track made for CP4's meshes. None without a terrain.
pub fn spawn_ground(build: &TrackBuild) -> Option<SpawnGround> {
    let sim = &build.sim;
    let terrain = terrain_of_build(build)?;
    let world_ft = sim.world_cells.max(256) as f64 * 32.0;
    // ground-boxes.js `groundBoxGrids`: a version 6 world's layers and scale; other levels' steps are MTM's 2 ft here.
    let ground_boxes = match (&sim.ra0, &sim.ra1) {
        (Some(a), Some(b)) => {
            let (sixteen, scale) = match sim.ground_box_v6 {
                Some((depth, step, base)) => (depth == 16, GroundBoxScale { step_ft: if step > 0.0 { step } else { 2.0 }, base_ft: if base.is_finite() { base } else { 0.0 } }),
                None => (false, GroundBoxScale::default()),
            };
            let layer = |bytes: &[u8]| -> Vec<u16> {
                if sixteen {
                    bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect()
                } else {
                    bytes.iter().map(|&v| u16::from(v)).collect()
                }
            };
            Some((layer(a), layer(b), scale))
        }
        _ => None,
    };
    let layers: Vec<RoadTriangles<'_>> =
        [&sim.road, &sim.mesh_ground].into_iter().flatten().map(|r| RoadTriangles { positions: &r.positions, surface_values: &r.surface_values }).collect();
    // mesh-ground.js `meshGroundFromBuild`: a track made for CP4's meshes, its static models with their triangles.
    let mut meshes = Vec::new();
    if sim.cp4_track {
        for b in &sim.boxes {
            let Some(soup) = sim.collision_soups.get(&b.model_name).filter(|_| !b.model_name.is_empty()) else { continue };
            if b.mass > 0.0 || b.box_type.partial_cmp(&5.0).is_none_or(|o| o.is_gt()) || b.bvel.is_some() {
                continue;
            }
            let src = LevelBoxSource { position_ft: Some(b.position_ft), theta: b.theta, phi: b.phi, psi: b.psi, size_ft: b.size_ft, mass: b.mass, box_type: b.box_type as i32, priority: Some(b.priority), physics: None };
            let bounds = b.bounds.as_ref().map(|bd| ModelBounds { min: bd.min, max: bd.max });
            let Some(mut sb) = create_level_box(&src, bounds.as_ref()) else { continue };
            sb.shape = Some(std::sync::Arc::new(openphotex_sim::cp4::coll_shape::build_coll_shape(&soup.positions, None)));
            meshes.push(sb);
        }
    }
    Some(SpawnGround::new(SpawnInput { terrain, world_ft, ground_boxes, layers, meshes }))
}

/// Deathmatch's race data (`prepareExtensionRace` with `build`, `spawnHeightAt`, `raceType`, `grid`): the spawn spots,
/// and each truck's start on one of them by its grid slot, put on the session's trucks. `sit_slots` the SIT's own start
/// slots among the build's (the rest are the filled grid's).
#[allow(clippy::too_many_arguments)]
pub fn prepare_deathmatch_race(
    e: &'static Manifest, ctx: &PrepareCtx<'_>, build: &TrackBuild, init: &mut SessionInit, ground: Option<&SpawnGround>, slots: &[usize], race_type: &str,
    sit_slots: usize,
) -> ExtensionRace {
    let sim = &build.sim;
    let straights = |c: &[omc_assets::sim_data::Straight]| c.iter().map(|s| (s.start_ft, s.end_ft)).collect::<Vec<_>>();
    let course = straights(&sim.course);
    let pro = sim.pro_course.as_deref().map(straights).unwrap_or_default();
    let grid: Vec<Spot> = sim.grid.iter().map(|g| Spot { pos: g.pos, heading: g.heading }).collect();
    let boxes: Vec<LevelObject> = sim.boxes.iter().map(|b| LevelObject { pos: Some(b.position_ft), size_ft: b.size_ft, bounds: b.bounds.as_ref().map(|bd| (bd.min, bd.max)) }).collect();
    let terrain = crate::debug_scene::terrain_of(init);
    let height = |x: f64, z: f64, r: Option<f64>| match ground {
        Some(g) => g.height_at(x, z, r),
        None => terrain.as_ref().map_or(0.0, |t| openphotex_sim::mtm2::terrain_height_at(t, x, z)),
    };
    let world_ft = sim.world_cells.max(256) as f64 * 32.0;
    // The grid as the party modes fill it is the build's (the slots past the SIT's are the filled ones).
    let sit_grid = &grid[..sit_slots.min(grid.len())];
    let t = DeathmatchTrack { race_type, course: &course, pro_course: &pro, sim_grid: sit_grid, grid: &grid, boxes: &boxes, height_at: &height, water_ft: sim.water_level_ft, world_ft, slots };
    let (race, starts) = prepare_deathmatch(e, ctx, &t);
    for (truck, start) in init.trucks.iter_mut().zip(starts) {
        if let Some(s) = start {
            truck.start = StartInit { pos: s.pos, heading: Some(s.heading), trail: None };
        }
    }
    race
}
