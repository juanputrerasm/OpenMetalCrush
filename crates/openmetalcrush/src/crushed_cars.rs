//! Realistic car crushing on the screen, ported from OpenMTM2 `src/render/crushed-cars.js` (Options; omc-rules
//! `car_crush` the shapes, `crush_effects` what flies off): `split_crush_cars` gives each top-crush car of a track a
//! finely split copy of its two models as it loads; `CrushedScene` hands the renderer their vertices as they are crushed
//! (omc-render `Keyframes::live`), the bits, the dust and the steam.

use omc_assets::render_data::RenderData;
use omc_render::extensions::gpu::{ExtensionFrame, LitInstance, Mesh, SpriteInstance};
use omc_render::extensions::srgb;
use omc_render::keyframed::Keyframes;
use omc_render::renderer::Renderer;
use omc_render::scene::{MeshPart, PlacedModel, SceneMesh, TrackScene};
use omc_rules::car_crush::{refine_car, refine_car_to, CarCrush, CrushMesh};
use omc_rules::crush_effects::{paint_colour, CarIn, CrushFrame, CrushOut, CrushedCars, Shape, Truck};
use omc_rules::model_crush::{crushed_places, ModelCrush};
use std::collections::{BTreeMap, HashMap};

/// A scene mesh's parts as meshes of their own, each vertex once.
fn meshes_of(m: &SceneMesh) -> Vec<CrushMesh> {
    m.parts
        .iter()
        .map(|p| {
            let (mut pos, mut nor, mut uv) = (Vec::new(), Vec::new(), Vec::new());
            for &i in &m.indices[p.first_index as usize..(p.first_index + p.index_count) as usize] {
                let i = i as usize;
                pos.extend_from_slice(&m.positions[i * 3..i * 3 + 3]);
                nor.extend_from_slice(&m.normals[i * 3..i * 3 + 3]);
                uv.extend_from_slice(&m.uvs[i * 2..i * 2 + 2]);
            }
            CrushMesh::from_loose(&pos, &nor, &uv)
        })
        .collect()
}

/// Every vertex of a car's part, in its scene mesh's order.
fn vertices(meshes: &[CrushMesh]) -> (Vec<f32>, Vec<f32>) {
    (meshes.iter().flat_map(|m| m.positions.iter().copied()).collect(), meshes.iter().flat_map(|m| m.normals.iter().copied()).collect())
}

/// The placed model of a car's part, live: number `id`.
fn live_model(source: &SceneMesh, meshes: &[CrushMesh], placement: omc_render::scene::Placement, id: u32) -> PlacedModel {
    let (positions, normals) = vertices(meshes);
    let mut mesh = SceneMesh { positions: positions.clone(), normals: normals.clone(), ..Default::default() };
    for (m, p) in meshes.iter().zip(&source.parts) {
        let (base, first) = (mesh.uvs.len() as u32 / 2, mesh.indices.len() as u32);
        mesh.uvs.extend_from_slice(&m.uvs);
        mesh.indices.extend(m.indices.iter().map(|i| base + i));
        mesh.parts.push(MeshPart { first_index: first, index_count: m.indices.len() as u32, material: p.material });
    }
    let frame = (positions, normals);
    let keyframes = Keyframes { frames: vec![frame.clone(), frame], live: Some(id), ..Default::default() };
    PlacedModel { mesh, placements: vec![placement], facing: false, keyframes: Some(keyframes) }
}

/// Gives each of the track's top-crush cars models of its own in the scene (`splitCrushCars`); `None` without any. The
/// vehicles that crush by their model's record (`CrushPart::record`, omc-rules `model_crush`) always get them; the SIT's
/// top-crush cars, and what flies off either, with `realistic` (Options, "Realistic car crushing").
pub fn split_crush_cars(r: &RenderData, scene: &mut TrackScene, world_ft: f64, realistic: bool) -> Option<CrushedScene> {
    // The vehicles with a record: their object in the build, and where the scene has each.
    let mut records: Vec<(usize, usize, usize, usize)> = Vec::new();
    // Each car's parts: its body's and its cab's object in the build, and where the scene has each.
    let mut groups: BTreeMap<usize, [Option<(usize, usize, usize)>; 2]> = BTreeMap::new();
    for (at, o) in r.objects.iter().enumerate() {
        let (Some(c), Some(sit)) = (o.crush.filter(|c| !o.billboard && (realistic || c.record)), o.sit_index) else { continue };
        let found = scene.objects.iter().enumerate().find_map(|(k, m)| {
            let p = m.placements.iter().position(|p| p.sit_index == Some(sit as i64))?;
            (!m.facing && !m.mesh.parts.is_empty()).then_some((k, p))
        });
        if let (true, Some((k, p))) = (c.record, found) {
            records.push((c.car, at, k, p));
        } else if let Some((k, p)) = found {
            groups.entry(c.car).or_default()[usize::from(c.cab)] = Some((at, k, p));
        }
    }
    let mut cars = Vec::new();
    let mut made = Vec::new();
    for (car, parts) in &groups {
        let sources: Vec<Vec<CrushMesh>> = parts.iter().map(|p| p.map_or(Vec::new(), |(_, k, _)| meshes_of(&scene.objects[k].mesh))).collect();
        let mut split = refine_car(&sources, groups.len() + records.len());
        let (cab, body) = (split.pop().unwrap_or_default(), split.pop().unwrap_or_default());
        for (which, meshes) in [&body, &cab].into_iter().enumerate() {
            if let Some((_, k, p)) = parts[which] {
                let source = &scene.objects[k];
                made.push(live_model(&source.mesh, meshes, source.placements[p].clone(), (cars.len() * 2 + which) as u32));
            }
        }
        let matrix = |which: usize| parts[which].map(|(at, _, _)| r.objects[at].matrix);
        let Some(base) = matrix(0).or(matrix(1)) else { continue };
        let m = matrix(1).unwrap_or(base);
        let d = [12, 13, 14].map(|k| m[k] as f64 - base[k] as f64);
        let cab_offset = [0, 4, 8].map(|c| base[c] as f64 * d[0] + base[c + 1] as f64 * d[1] + base[c + 2] as f64 * d[2]);
        let painted = parts[1].or(parts[0]).and_then(|(at, _, _)| r.models.get(r.objects[at].model)).and_then(|m| m.meshes.iter().find_map(|m| r.textures.get(m.texture?)));
        let Some(shape) = CarCrush::new(body, cab, cab_offset) else { continue };
        cars.push(CarIn { crush_car: *car, shape: Shape::Car(Box::new(shape)), bare: false, cab_offset, matrix: base, colour: paint_colour(painted.map_or(&[], |t| &t.rgba)) });
    }
    // Vehicles of one model are split once; each has vertices of its own to move.
    let mut splits: HashMap<usize, Option<ModelCrush>> = HashMap::new();
    let mut taken = Vec::new();
    for &(car, at, k, p) in &records {
        let (o, source) = (&r.objects[at], &scene.objects[k]);
        let Some(model) = r.models.get(o.model) else { continue };
        let shape = splits.entry(o.model).or_insert_with(|| {
            let mut meshes = meshes_of(&source.mesh);
            crushed_places(&mut meshes, &model.crush.as_ref()?.places);
            ModelCrush::new(refine_car_to(&[meshes], groups.len() + records.len(), omc_rules::model_crush::EDGE).pop()?)
        });
        let Some(shape) = shape.clone() else { continue };
        made.push(live_model(&source.mesh, &shape.meshes, source.placements[p].clone(), (cars.len() * 2) as u32));
        let painted = model.meshes.iter().find_map(|m| r.textures.get(m.texture?));
        cars.push(CarIn { crush_car: car, shape: Shape::Model(Box::new(shape)), bare: !realistic, cab_offset: [0.0; 3], matrix: o.matrix, colour: paint_colour(painted.map_or(&[], |t| &t.rgba)) });
        taken.push((k, p));
    }
    if cars.is_empty() {
        return None;
    }
    // Their places in the models they came from are given up, the last first; an emptied model is not drawn.
    let mut gone: Vec<(usize, usize)> = groups.values().flatten().flatten().map(|&(_, k, p)| (k, p)).chain(taken).collect();
    gone.sort_unstable();
    for (k, p) in gone.into_iter().rev() {
        scene.objects[k].placements.remove(p);
    }
    scene.objects.extend(made);
    Some(CrushedScene { cars: CrushedCars::new(cars, world_ft), extra: ExtensionFrame::default() })
}

/// The track's crushed cars in a race or a film.
#[derive(Clone)]
pub struct CrushedScene {
    cars: CrushedCars,
    /// This frame's bits and puffs, drawn with the extension scene's (`ExtensionFrame`).
    pub extra: ExtensionFrame,
}

impl CrushedScene {
    /// One frame: the vertices of the cars it changed sent to the renderer, and what flies kept in `extra`, `light` how
    /// bright the day is (0 to 1).
    pub fn frame(&mut self, renderer: &mut Renderer, f: &CrushFrame, light: f64) -> CrushOut {
        let out = self.cars.frame(f);
        for &i in &out.changed {
            self.send(renderer, i);
        }
        self.extra.lit.clear();
        self.extra.sprites.clear();
        for b in &self.cars.shards {
            let s = &b.shard;
            let colour = match s.kind {
                "glass" => srgb([0xbf, 0xd8, 0xe8], 1.0),
                "metal" => [s.shade as f32, s.shade as f32, (s.shade * 1.05) as f32, 1.0],
                _ => srgb(b.colour, 1.0),
            };
            let fade = s.life.clamp(0.0, 1.0);
            let model = omc_render::extensions::combat_scene::shard_matrix(s.pos, b.angle, s.size.map(|v| v * fade));
            self.extra.lit.push((Mesh::Plane, LitInstance { model, colour }));
        }
        let light = light.clamp(0.08, 1.0) as f32;
        for p in &self.cars.puffs {
            let (size, opacity) = p.look();
            let c = srgb(p.colour, 1.0);
            self.extra.sprites.push(SpriteInstance {
                place: [p.pos[0] as f32, p.pos[1] as f32, -p.pos[2] as f32, size as f32],
                colour: [c[0] * light, c[1] * light, c[2] * light, opacity as f32],
            });
        }
        out
    }

    fn send(&self, renderer: &mut Renderer, i: usize) {
        let shape = self.cars.shape(i);
        for (which, meshes) in shape.parts().into_iter().enumerate() {
            if !meshes.is_empty() {
                let (positions, normals) = vertices(meshes);
                renderer.set_live_model((i * 2 + which) as u32, &positions, &normals);
            }
        }
    }

    /// Every car as it is here, after another scene (a replay over the race) drew them.
    pub fn send_all(&self, renderer: &mut Renderer) {
        for i in 0..self.cars.len() {
            self.send(renderer, i);
        }
    }

    /// The cars whole again, but for the crush the next frame gives.
    pub fn reset(&mut self) {
        self.cars.reset();
    }
}

/// The trucks as the crush takes them: their hubs as drawn, and their tires' size (an MTM truck's is 3 by 4 ft).
pub fn trucks_of<'a>(shown: impl Iterator<Item = Option<&'a omc_render::TruckPose>>, slot_models: &[usize], models: &[omc_render::TruckModel], seats: &[crate::race_ground::Seat]) -> Vec<Option<Truck>> {
    shown
        .enumerate()
        .map(|(i, pose)| {
            let slot = *slot_models.get(i)?;
            let (model, seat) = (models.get(slot)?, seats.get(slot)?);
            let pose = pose?;
            let mut points = [[0.0; 3]; 12];
            let whole = points.iter_mut().zip(1..).all(|(p, zone)| crate::race_effects::hull_point(pose, model, zone).map(|at| *p = at).is_some());
            Some(Truck { hubs: crate::race_effects::tire_hubs(pose, model), radius: seat.radius, width: 4.0 * seat.tread(), points: whole.then_some(points) })
        })
        .collect()
}
