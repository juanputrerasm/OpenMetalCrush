//! The parts that came off destructible trucks, drawn where the simulation has them (omc-sim `truck_parts`): ports
//! OpenMTM2 `src/render/loose-parts.js`. Each is its truck's part as it was dented when it went, its lamps glowing for a
//! few seconds more. In every race with such a truck, whatever takes the parts off; none of it is in a replay.

use crate::truck_damage::BodyDents;
use omc_render::extensions::combat_scene::LoosePart;
use omc_render::{Mat4, TruckModel, Vec3};
use omc_sim::truck_parts::{PartsView, LAMPS_S};

/// The truck, body-to-scene transform and lamp indices for a loose part whose lamps still glow.
#[derive(Debug, Clone)]
pub struct Glowing {
    pub truck: usize,
    pub on: Mat4,
    pub lights: Vec<usize>,
}

/// The race's loose parts as drawn.
#[derive(Default)]
pub struct LooseParts {
    /// The numbers seen before: a part's dents are taken as it comes off.
    seen: Vec<u64>,
    pub drawn: Vec<LoosePart>,
    pub glowing: Vec<Glowing>,
}

impl LooseParts {
    /// One frame: `view` the simulation's, `bodies` the trucks' dents (brought up to it), `near` the copy of a place
    /// nearest the camera's truck, `scale` the trucks' size against their own.
    pub fn update(&mut self, view: Option<&PartsView>, bodies: &BodyDents, slot_models: &[usize], trucks: &[TruckModel], scale: f64, near: impl Fn([f64; 3]) -> [f64; 3], renderer: &mut omc_render::renderer::Renderer) {
        self.drawn.clear();
        self.glowing.clear();
        let loose = view.map_or(&[][..], |v| &v.loose);
        if loose.is_empty() && self.seen.is_empty() {
            return;
        }
        for l in loose {
            let Some(&model) = slot_models.get(l.truck) else { continue };
            let Some(part) = trucks.get(model).and_then(|t| t.destructible.get(l.part)) else { continue };
            if !self.seen.contains(&l.id) {
                self.seen.push(l.id);
                if let Some(body) = bodies.part_as_dented(l.truck, part) {
                    renderer.set_loose_part(l.id, model, l.part, body);
                }
            }
            let on = placed(l.matrix, near(l.pos), part.pivot, scale);
            self.drawn.push(LoosePart { id: l.id, model, part: l.part, matrix: on });
            if l.age < LAMPS_S && !part.lights.is_empty() {
                self.glowing.push(Glowing { truck: l.truck, on, lights: part.lights.clone() });
            }
        }
        let before = self.seen.len();
        self.seen.retain(|id| loose.iter().any(|l| l.id == *id));
        if self.seen.len() != before {
            let seen = &self.seen;
            renderer.keep_loose_parts(|id| seen.contains(&id));
        }
    }
}

/// The body's scene transform about the loose part's pivot, matching its mesh and its lamps.
fn placed(matrix: [f64; 9], pos: [f64; 3], pivot: [f64; 3], scale: f64) -> Mat4 {
    omc_render::frame::to_scene_matrix(&matrix, pos) * Mat4::from_scale(Vec3::splat(scale as f32)) * Mat4::from_translation(-Vec3::new(pivot[0] as f32, pivot[1] as f32, -pivot[2] as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loose_part_turns_about_its_pivot() {
        // A quarter turn about the vertical: the body's +z along the world's +x.
        let m = [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0];
        let pivot = [1.0, 4.0, 6.0];
        let on = placed(m, [100.0, 10.0, 200.0], pivot, 1.0);
        // The pivot is where the box is, in the scene's axes.
        assert!((on.transform_point3(Vec3::new(1.0, 4.0, -6.0)) - Vec3::new(100.0, 10.0, -200.0)).length() < 1e-3);
        assert!((on.transform_point3(Vec3::ZERO) - Vec3::new(94.0, 6.0, -201.0)).length() < 1e-3);
        // A tiny truck's part: the pivot stays, the body's frame a quarter of the way from it.
        let on = placed(m, [100.0, 10.0, 200.0], pivot, 0.25);
        assert!((on.transform_point3(Vec3::ZERO) - Vec3::new(98.5, 9.0, -200.25)).length() < 1e-3);
        assert!((on.transform_point3(Vec3::new(1.0, 4.0, -6.0)) - Vec3::new(100.0, 10.0, -200.0)).length() < 1e-3);
    }
}
