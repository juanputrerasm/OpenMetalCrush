//! The surface models of a race as a mesh, ported from OpenMTM2 `src/game/surface-models.js` `surfaceModelsFromBuild`
//! (Community Patch 4 beta 0.54 hotfix 4, docs/CP4_EXE_ANALYSIS.md 21 in OpenMTM2; its author published no source
//! code): the static models with a .SRF that the session registered as surface boxes. The chase cameras and the racing
//! line meet them through the mesh's `segment_hit` (omc-rules `surface_models`, CP4's segment query: the nearest face
//! either side as a share of the way).

use crate::sim_data::{CollisionBox, Soup};
use omc_sim::mesh_ground::{create_mesh_ground, MeshGround};
use openphotex_sim::cp4::box_loops::loop_plates_hit;
use openphotex_sim::cp4::coll_shape::{build_coll_shape, CollShape};
use openphotex_sim::mtm2::{create_level_box, LevelBoxSource, ModelBounds, SimBox};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// A box of the track build as the simulation places it.
fn sim_box(b: &CollisionBox) -> Option<SimBox> {
    let src = LevelBoxSource {
        position_ft: Some(b.position_ft),
        theta: b.theta,
        phi: b.phi,
        psi: b.psi,
        size_ft: b.size_ft,
        mass: b.mass,
        box_type: b.box_type as i32,
        priority: Some(b.priority),
        physics: None,
    };
    let bounds = b.bounds.as_ref().map(|bd| ModelBounds { min: bd.min, max: bd.max });
    create_level_box(&src, bounds.as_ref())
}

/// The flat boxes of a race that make loops (surface-models.js `loopPlatesFromBuild`; Community Patch 4 beta 0.56,
/// OpenMTM2 docs/CP4_056_FEATURES.md 5.3): those of `indices` with no model. The chase cameras meet them as they do the
/// surface models; the racing line does not, which has the ground boxes of its own (omc-rules `line_ground`).
pub fn loop_plates_from_build(boxes: &[CollisionBox], indices: &[usize]) -> Vec<SimBox> {
    indices.iter().filter_map(|&i| boxes.get(i)).filter(|b| b.model_name.is_empty()).filter_map(sim_box).collect()
}

/// What stops a chase camera's line of sight from `from` to `to`, as a share of the way: the surface models and the
/// loops' boxes (surface-models.js `cameraSight`).
pub fn camera_hit(mesh: Option<&MeshGround>, loops: &[SimBox], world_ft: f64, from: [f64; 3], to: [f64; 3]) -> Option<f64> {
    let (a, b) = (mesh.and_then(|m| m.segment_hit(&from, &to)), loop_plates_hit(loops, &from, &to, world_ft));
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        _ => a.or(b),
    }
}

/// The track build's boxes at `indices` (the session's `surface_box_sources`, indices in the build's `boxes`), each
/// with its model's triangles, as a mesh on a world of `world_ft` (0: no wrap). None when there are none.
pub fn surface_models_from_build(boxes: &[CollisionBox], soups: &BTreeMap<String, Soup>, indices: &[usize], world_ft: f64) -> Option<MeshGround> {
    if soups.is_empty() || indices.is_empty() {
        return None;
    }
    let mut shapes: HashMap<&str, Arc<CollShape>> = HashMap::new();
    let mut list: Vec<SimBox> = Vec::new();
    for &i in indices {
        let Some(b) = boxes.get(i) else { continue };
        let Some(soup) = (!b.model_name.is_empty()).then(|| soups.get(&b.model_name)).flatten() else { continue };
        let Some(mut sb) = sim_box(b) else { continue };
        let shape = shapes.entry(b.model_name.as_str()).or_insert_with(|| Arc::new(build_coll_shape(&soup.positions, None)));
        sb.shape = Some(shape.clone());
        list.push(sb);
    }
    create_mesh_ground(list.iter().enumerate(), world_ft)
}
