//! The ground a party mode sets a truck down on (Deathmatch's spawn spots, the filled start grid, a respawn), ported
//! from OpenMTM2 `src/game/spawn-ground.js`: the highest drivable surface at a point, not only the terrain. The same
//! surfaces the simulation stands a truck on: the terrain, the level's ground boxes (MTM2_PHYSICS.md 2.5 and 14.18),
//! CPR's road, 4x4 Evolution's rocks and decks (`meshGround`), and a track made for CP4's meshes (its streets, freeway
//! decks and tunnel floors, mesh_ground.rs). An OpenMTM2 addition: the game has no deathmatch.
//!
//! `height_at(x, z, ref_y)` takes the highest surface at or under `ref_y + REF_ABOVE_FT` (a course point's height, so a
//! spot on a street under an overpass stays on the street), else the highest surface there is. Without `ref_y`, the
//! highest. The race screen makes it from the track build (omc-assets `session::spawn_ground`).

use crate::mesh_ground::{create_mesh_ground, MeshGround};
use openphotex_sim::mtm2::{
    create_road_ground, ground_box_height_at, terrain_height_at, GroundBoxScale, Mtm2Ground, Mtm2Rules, Mtm2Terrain, RoadGround, RoadTriangles, SimBox, SimRamp,
};

/// How far over the reference height a surface may be and still be the one meant, feet.
pub const REF_ABOVE_FT: f64 = 15.0;

/// The bare terrain as a ground (the JS's `base` for the layers: the terrain's height, no surfaces or ramps).
#[derive(Debug, Clone)]
pub struct TerrainOnly {
    terrain: Mtm2Terrain,
    world_ft: f64,
}

impl Mtm2Ground for TerrainOnly {
    fn height(&self, x: f64, z: f64) -> f64 {
        terrain_height_at(&self.terrain, x, z)
    }
    fn normal(&self, _x: f64, _z: f64, _out: &mut [f64; 3]) {}
    fn surface(&self, _x: f64, _y: f64, _z: f64) -> i32 {
        0
    }
    fn water_level_ft(&self) -> Option<f64> {
        None
    }
    fn weather(&self) -> i32 {
        0
    }
    fn ramps(&self) -> &[SimRamp] {
        &[]
    }
    fn rules(&self) -> Option<&Mtm2Rules> {
        None
    }
    fn world_ft(&self) -> Option<f64> {
        Some(self.world_ft)
    }
}

/// What the spawn ground is made of: the simulation's terrain, its ground boxes (each layer's values and their scale),
/// its road and mesh layers, and the level boxes with a CP4 track's mesh shapes.
pub struct SpawnInput<'a> {
    pub terrain: Mtm2Terrain,
    pub world_ft: f64,
    pub ground_boxes: Option<(Vec<u16>, Vec<u16>, GroundBoxScale)>,
    pub layers: Vec<RoadTriangles<'a>>,
    pub meshes: Vec<SimBox>,
}

/// The spawn ground of a track (`createSpawnGround`).
pub struct SpawnGround {
    terrain: Mtm2Terrain,
    boxes: Option<(Vec<u16>, Vec<u16>, GroundBoxScale)>,
    layers: Vec<RoadGround<TerrainOnly>>,
    mesh: Option<MeshGround>,
    mesh_top: f64,
}

impl SpawnGround {
    pub fn new(i: SpawnInput<'_>) -> SpawnGround {
        let base = TerrainOnly { terrain: i.terrain.clone(), world_ft: i.world_ft };
        let boxes = i.ground_boxes.filter(|(a, b, _)| a.iter().zip(b.iter()).any(|(lo, hi)| lo != hi));
        let layers = i.layers.into_iter().filter(|r| r.positions.len() >= 9).map(|r| create_road_ground(base.clone(), r)).collect();
        let mesh = create_mesh_ground(i.meshes.iter().enumerate(), i.world_ft);
        let mesh_top = mesh.as_ref().map_or(f64::NEG_INFINITY, |m| m.boxes.iter().map(|b| b.pos[1] + b.radius).fold(f64::NEG_INFINITY, f64::max) + 1.0);
        SpawnGround { terrain: i.terrain, boxes, layers, mesh, mesh_top }
    }

    fn terrain_at(&self, x: f64, z: f64) -> f64 {
        terrain_height_at(&self.terrain, x, z)
    }

    /// The highest drivable surface at or under `y` (infinity: the highest of all), or none (`surfaceUnder`).
    fn surface_under(&self, x: f64, z: f64, y: f64) -> Option<f64> {
        let t = self.terrain_at(x, z);
        let mut best = if t <= y { t } else { f64::NEG_INFINITY };
        if let Some((ra0, ra1, scale)) = &self.boxes {
            // A box whose underside is under `y` is stood on: its top (moving-object.ts `groundBoxHeightAt`).
            let h = ground_box_height_at(&self.terrain, Some((ra0.as_slice(), ra1.as_slice())), x, z, if y.is_finite() { y } else { 1e6 }, false, *scale);
            if h != t {
                best = best.max(h);
            }
        }
        for layer in &self.layers {
            let limit = || y;
            let h = layer.below(&limit).height(x, z);
            if h <= y {
                best = best.max(h);
            }
        }
        if let Some(mesh) = &self.mesh {
            let from = y.min(self.mesh_top);
            if from > f64::NEG_INFINITY {
                let depth = (from - t.min(from) + 50.0).max(1.0);
                if let Some(h) = mesh.surface_below(x, from, z, depth, None, |x, z| self.terrain_at(x, z)) {
                    best = best.max(h);
                }
            }
        }
        (best > f64::NEG_INFINITY).then_some(best)
    }

    /// The ground a truck is set down on at (x, z), feet: the highest surface at or under `ref_y + REF_ABOVE_FT` when
    /// there is one, else the highest there is.
    pub fn height_at(&self, x: f64, z: f64, ref_y: Option<f64>) -> f64 {
        if let Some(r) = ref_y.filter(|r| r.is_finite()) {
            if let Some(h) = self.surface_under(x, z, r + REF_ABOVE_FT) {
                return h;
            }
        }
        self.surface_under(x, z, f64::INFINITY).unwrap_or_else(|| self.terrain_at(x, z))
    }
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/spawn-ground.test.mjs.
    use super::*;
    use openphotex_sim::cp4::coll_shape::build_coll_shape;
    use openphotex_sim::mtm2::{create_box, create_terrain_ft};
    use std::sync::Arc;

    fn flat(h: f32) -> Mtm2Terrain {
        create_terrain_ft(vec![h; 256 * 256], None, None, 256).expect("a terrain")
    }
    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    /// A closed box's triangles, half sizes `h`, centred on the origin.
    fn box_soup(h: [f64; 3]) -> Vec<f32> {
        let c = |x: f64, y: f64, z: f64| [x * h[0], y * h[1], z * h[2]];
        let quads = [
            [c(-1.0, 1.0, -1.0), c(-1.0, 1.0, 1.0), c(1.0, 1.0, 1.0), c(1.0, 1.0, -1.0)],
            [c(-1.0, -1.0, -1.0), c(1.0, -1.0, -1.0), c(1.0, -1.0, 1.0), c(-1.0, -1.0, 1.0)],
            [c(-1.0, -1.0, -1.0), c(-1.0, 1.0, -1.0), c(1.0, 1.0, -1.0), c(1.0, -1.0, -1.0)],
            [c(-1.0, -1.0, 1.0), c(1.0, -1.0, 1.0), c(1.0, 1.0, 1.0), c(-1.0, 1.0, 1.0)],
            [c(-1.0, -1.0, -1.0), c(-1.0, -1.0, 1.0), c(-1.0, 1.0, 1.0), c(-1.0, 1.0, -1.0)],
            [c(1.0, -1.0, -1.0), c(1.0, 1.0, -1.0), c(1.0, 1.0, 1.0), c(1.0, -1.0, 1.0)],
        ];
        quads.iter().flat_map(|[a, b, d, e]| [a, b, d, a, d, e].into_iter().flatten().map(|v| *v as f32)).collect()
    }

    #[test]
    fn on_a_track_made_for_cp4_the_street_mesh() {
        let half = [20.0, 2.0, 200.0];
        let mut deck = create_box(&[1000.0, 120.0, 1000.0], &[40.0, 4.0, 400.0], 0.0, &[0.0; 3]);
        deck.shape = Some(Arc::new(build_coll_shape(&box_soup(half), None)));
        let g = SpawnGround::new(SpawnInput { terrain: flat(100.0), world_ft: 8192.0, ground_boxes: None, layers: Vec::new(), meshes: vec![deck] });
        assert!(near(g.height_at(1000.0, 1000.0, None), 122.0), "{}", g.height_at(1000.0, 1000.0, None));
        assert_eq!(g.height_at(1100.0, 1000.0, None), 100.0, "off the street: the terrain");
        assert_eq!(g.height_at(1000.0, 1000.0, Some(100.0)), 100.0, "a course point under the deck");
        assert!(near(g.height_at(1000.0, 1000.0, Some(121.0)), 122.0), "a course point on the deck");
    }

    #[test]
    fn a_levels_ground_boxes_the_decks_top() {
        let (mut ra0, mut ra1) = (vec![0u16; 256 * 256], vec![0u16; 256 * 256]);
        // Cell (col 31, row 31), x and z 992 to 1024: underside 30 ft, top 40 ft.
        ra0[31 * 256 + 31] = 15;
        ra1[31 * 256 + 31] = 20;
        let g = SpawnGround::new(SpawnInput { terrain: flat(10.0), world_ft: 8192.0, ground_boxes: Some((ra0, ra1, GroundBoxScale::default())), layers: Vec::new(), meshes: Vec::new() });
        assert_eq!(g.height_at(1000.0, 1000.0, None), 40.0);
        assert_eq!(g.height_at(900.0, 900.0, None), 10.0);
        assert_eq!(g.height_at(1000.0, 1000.0, Some(10.0)), 10.0, "under the deck, from a course point under it");
        // The filled start grid round a slot on the deck is set on the deck.
        use omc_rules::race_setup::{fill_grid, GridSlot};
        let ground = |x: f64, z: f64, r: f64| g.height_at(x, z, Some(r));
        let grid = fill_grid(&[GridSlot { pos: [1000.0, 44.0, 1000.0], heading: 0.0, filled: false }], 2, Some(&ground), None);
        assert_eq!(grid.len(), 2);
    }

    #[test]
    fn a_road_or_mesh_layer() {
        let positions = [0.0f32, 50.0, 0.0, 400.0, 50.0, 0.0, 0.0, 50.0, 400.0];
        let values = [100];
        let g = SpawnGround::new(SpawnInput {
            terrain: flat(10.0),
            world_ft: 8192.0,
            ground_boxes: None,
            layers: vec![RoadTriangles { positions: &positions, surface_values: &values }],
            meshes: Vec::new(),
        });
        assert_eq!(g.height_at(50.0, 50.0, None), 50.0);
        assert_eq!(g.height_at(390.0, 390.0, None), 10.0);
    }

    #[test]
    fn a_plain_terrain_is_the_terrain() {
        let g = SpawnGround::new(SpawnInput { terrain: flat(33.0), world_ft: 8192.0, ground_boxes: None, layers: Vec::new(), meshes: Vec::new() });
        assert_eq!(g.height_at(4000.0, 4000.0, None), 33.0);
        assert_eq!(g.height_at(4000.0, 4000.0, Some(500.0)), 33.0);
    }
}
