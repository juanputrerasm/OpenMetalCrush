//! Port of `src/sim/mtm2/world/ground.ts`: what a truck stands on, as the step queries it (MTM2_PHYSICS.md §2,
//! §14.10).
//!
//! The game asks three things of the world at a point: the ground height under it (terrain, plus ramp and ground-box
//! tops), the ground normal there, and the surface value (TTY type and depth, water below the water level). This
//! trait is those three, so the truck step does not care what the ground is made of. `TerrainGround` is the
//! terrain-only world; ground boxes are separate collision objects (§14.14); the frame's listed ramps (`ramps`,
//! §14.19) raise the height query where they stand, but not the normal.
//!
//! The TS `Mtm2Ground` is an object of closures whose optional members (`tireSurface`, `waterLevelAt`, `rules`,
//! `worldFt`) may be absent; here they are trait methods whose defaults are the TS's "absent" behaviour.

use crate::mtm2::collide::ramp::{ramp_height_at, SimRamp};
use crate::mtm2::constants::{weather_grip, Mtm2Rules, MTM2_RULES};
use crate::mtm2::math::Vec3;
use crate::mtm2::world::surface::{terrain_surface_value, Mtm2SurfaceMap};
use crate::mtm2::world::terrain::{
    ground_height_at, ground_normal_at, terrain_water_level_at, terrain_world_ft, Mtm2Terrain,
};

pub trait Mtm2Ground {
    /// Ground height in feet under (x, z).
    fn height(&self, x: f64, z: f64) -> f64;
    /// Upward unit ground normal at (x, z), into `out`.
    fn normal(&self, x: f64, z: f64, out: &mut Vec3);
    /// TTY value (`type * 100 + depth`) of the surface at a point.
    fn surface(&self, x: f64, y: f64, z: f64) -> i32;
    /// The surface a tire grips at a point, where it differs from `surface`: Community Patch 4's typed model faces
    /// (.SRF). The tire step uses it when it is Some. Default: absent.
    fn tire_surface(&self, _x: f64, _y: f64, _z: f64) -> Option<i32> {
        None
    }
    /// The water level in feet, or None.
    fn water_level_ft(&self) -> Option<f64>;
    /// The water level at (x, z) where it varies (Community Patch 4 lakes); `water_level_ft` where absent.
    fn water_level_at(&self, _x: f64, _z: f64) -> Option<f64> {
        self.water_level_ft()
    }
    /// Weather state 0..8.
    fn weather(&self) -> i32;
    /// This frame's listed ramps, in list order; the caller keeps it up to date.
    fn ramps(&self) -> &[SimRamp];
    /// Which game's rules apply; MTM2's when None.
    fn rules(&self) -> Option<&Mtm2Rules>;
    /// W, the world's side in feet (8192, or 32 N in a track format version 6 world); None means 8192.
    fn world_ft(&self) -> Option<f64> {
        None
    }
    /// The pose of the truck a ground probe is made for, told before the probe's queries (`probe_ground`). A TS
    /// ground that follows its truck reads the truck's live state through a closure (a host's per-truck ground, such
    /// as OpenMTM2's combat-ground.js); Rust cannot share the state the step is changing, so the probe passes it.
    /// No ground of this crate uses it: the default does nothing.
    fn at_pose(&self, _pos: &Vec3, _matrix: &[f64; 9]) {}
}

/// The rules of a ground, MTM2's when it has none.
pub fn ground_rules(ground: &(impl Mtm2Ground + ?Sized)) -> &Mtm2Rules {
    ground.rules().unwrap_or(&MTM2_RULES)
}

/// The grip factor of the ground's weather under its rules.
pub fn ground_weather_grip(ground: &(impl Mtm2Ground + ?Sized)) -> f64 {
    if ground_rules(ground).weather_grip { weather_grip(ground.weather()) } else { 1.0 }
}

/// The terrain-only ground (`createTerrainGround`).
#[derive(Debug, Clone)]
pub struct TerrainGround {
    pub terrain: Mtm2Terrain,
    pub surface: Option<Mtm2SurfaceMap>,
    /// Weather state 0..8. Snow is fixed when the ground is made (`snow`).
    pub weather: i32,
    /// May be set each tick (the tide, water.rs `create_tide`); the queries read the current value.
    pub water_level_ft: Option<f64>,
    /// This frame's listed ramps, in list order; the caller keeps it up to date.
    pub ramps: Vec<SimRamp>,
    pub rules: Mtm2Rules,
    snow: bool,
}

impl TerrainGround {
    /// Whether the ground was made in Snow.
    pub fn snow(&self) -> bool {
        self.snow
    }
}

/// The terrain-only ground. `water_level_ft` is the track's water (`terrain.water_level_ft` in the TS default).
pub fn create_terrain_ground(
    terrain: Mtm2Terrain, surface: Option<Mtm2SurfaceMap>, weather: i32, water_level_ft: Option<f64>, rules: &Mtm2Rules,
) -> TerrainGround {
    TerrainGround { terrain, surface, weather, water_level_ft, ramps: Vec::new(), rules: rules.clone(), snow: weather == 5 }
}

impl Mtm2Ground for TerrainGround {
    fn height(&self, x: f64, z: f64) -> f64 {
        for r in &self.ramps {
            if let Some(h) = ramp_height_at(r, x, z) {
                return h;
            }
        }
        ground_height_at(&self.terrain, x, z, self.snow)
    }
    fn normal(&self, x: f64, z: f64, out: &mut Vec3) {
        ground_normal_at(&self.terrain, x, z, out, self.snow);
    }
    fn surface(&self, x: f64, y: f64, z: f64) -> i32 {
        match &self.surface {
            Some(map) => terrain_surface_value(
                &self.terrain,
                map,
                x,
                z,
                self.water_level_ft,
                self.snow,
                self.rules.deep_water,
                if self.rules.surface_at_point == Some(true) { Some(y) } else { None },
            ),
            None => 200,
        }
    }
    fn water_level_ft(&self) -> Option<f64> {
        self.water_level_ft
    }
    fn water_level_at(&self, x: f64, z: f64) -> Option<f64> {
        if self.terrain.lakes.is_some() {
            terrain_water_level_at(&self.terrain, x, z, self.water_level_ft)
        } else {
            self.water_level_ft
        }
    }
    fn weather(&self) -> i32 {
        self.weather
    }
    fn ramps(&self) -> &[SimRamp] {
        &self.ramps
    }
    fn rules(&self) -> Option<&Mtm2Rules> {
        Some(&self.rules)
    }
    fn world_ft(&self) -> Option<f64> {
        Some(terrain_world_ft(&self.terrain))
    }
}
