//! The surface models of a race as a mesh, ported from OpenMTM2 `src/game/surface-models.js` `surfaceModelsFromBuild`
//! (Community Patch 4 beta 0.54 hotfix 4, docs/CP4_EXE_ANALYSIS.md 21 in OpenMTM2; its author published no source
//! code): the static models with a .SRF that the session registered as surface boxes. The chase cameras and the racing
//! line meet them through the mesh's `segment_hit` (omc-rules `surface_models`, CP4's segment query: the nearest face
//! either side as a share of the way).

use crate::sim_data::{CollisionBox, Soup};
use omc_sim::mesh_ground::{create_mesh_ground, MeshGround};
use openphotex_sim::cp4::coll_shape::{build_coll_shape, CollShape};
use openphotex_sim::mtm2::{create_level_box, LevelBoxSource, ModelBounds, SimBox};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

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
        let src = LevelBoxSource {
            position_ft: Some(b.position_ft),
            theta: b.theta,
            phi: b.phi,
            psi: b.psi,
            size_ft: b.size_ft,
            mass: b.mass,
            box_type: b.box_type as i32,
            priority: Some(b.priority),
        };
        let bounds = b.bounds.as_ref().map(|bd| ModelBounds { min: bd.min, max: bd.max });
        let Some(mut sb) = create_level_box(&src, bounds.as_ref()) else { continue };
        let shape = shapes.entry(b.model_name.as_str()).or_insert_with(|| Arc::new(build_coll_shape(&soup.positions, None)));
        sb.shape = Some(shape.clone());
        list.push(sb);
    }
    create_mesh_ground(list.iter().enumerate(), world_ft)
}
