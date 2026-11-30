//! The simulation's terrain from a loaded level, for the build's own ground queries. Ports OpenMTM2
//! `src/shared/build-terrain.js` `terrainOfBuild` (for a level rather than a finished build).

use crate::level::Level;
use openphotex_sim::mtm2::world::terrain::{create_terrain, create_terrain_ft, ground_height_at, terrain_height_at, Mtm2Terrain};

/// A level's terrain: MTM's byte heights, or corner heights in feet with the fine grid where there is one.
pub struct LevelGround(pub Option<Mtm2Terrain>);

impl LevelGround {
    /// The ground's height (`groundHeightAt`), 0 where the level has no heights.
    pub fn ground_height(&self, x: f64, z: f64) -> f64 {
        self.0.as_ref().map_or(0.0, |t| ground_height_at(t, x, z, false))
    }
    /// The bare terrain's height (`terrainHeightAt`).
    pub fn terrain_height(&self, x: f64, z: f64) -> f64 {
        self.0.as_ref().map_or(0.0, |t| terrain_height_at(t, x, z))
    }
}

/// `terrainOfBuild` for a level: `createTerrain(heights, water)` or `createTerrainFt(heightsFt, water, fineFt, cells)`.
pub fn terrain_of_level(level: &Level) -> LevelGround {
    LevelGround(match (&level.heights, &level.heights_ft) {
        (Some(h), _) => create_terrain(h.clone(), level.water_level_ft, level.cells).ok(),
        (None, Some(ft)) => create_terrain_ft(ft.clone(), level.water_level_ft, level.fine_ft.clone(), level.cells).ok(),
        _ => None,
    })
}
