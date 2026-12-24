//! The trucks' flags (MTM2.2's `.TR2`), drawn where the trucks are: ports OpenMTM2 `src/render/truck-flags.js`. omc-rules
//! `flag_cloth` moves them; this holds each to the frame or to the part it is fixed to (`BodyDents::flag`) and hands the
//! renderer their sheets.

use crate::truck_damage::BodyDents;
use omc_render::renderer::FlagSheet;
use omc_render::{TruckModel, TruckPose};
use omc_rules::flag_cloth::FlagCloth;

/// A truck farther than this from the camera flies no flag, feet, and one that was too far does again this near
/// (`FAR_TRUCK_FT`, `NEAR_TRUCK_FT`).
const FAR_FT: f64 = 600.0;
const NEAR_FT: f64 = 540.0;
/// Nearer than this a flag is real cloth, and until it is `CLOTH_TO_FT` away; past it, its line's (`flag_cloth`).
const CLOTH_FT: f64 = 150.0;
const CLOTH_TO_FT: f64 = 170.0;

struct Flying {
    model: usize,
    scale: f64,
    cloths: Vec<FlagCloth>,
    seen: bool,
    cloth: bool,
}

/// The flags of a race's or a film's trucks, by their slots, and this frame's sheets.
#[derive(Default)]
pub struct TruckFlags {
    trucks: Vec<Option<Flying>>,
    pub sheets: Vec<FlagSheet>,
}

/// Flag `k` of slot `i`'s place in its ripple: no two alike.
fn phase(i: usize, k: usize) -> f64 {
    ((i * 4 + k) as f64 * 0.618_033_988_75).fract() * 10.0
}

impl TruckFlags {
    /// One frame, `dt` seconds after the last (0 while the race is held): each truck's slot, its place in the frame's
    /// list and its pose; `models[slot]` is its model in `trucks`. The truck at `inside` in the list, whose cockpit the
    /// view sits in, is not drawn, nor are its flags.
    #[allow(clippy::too_many_arguments)]
    pub fn update<'a>(&mut self, shown: impl Iterator<Item = (usize, usize, &'a TruckPose)>, models: &[usize], trucks: &[TruckModel], bodies: &BodyDents, camera: [f64; 3], inside: Option<usize>, dt: f64) {
        self.sheets.clear();
        if trucks.iter().all(|t| t.flags.is_empty()) {
            return;
        }
        for (slot, at, pose) in shown {
            let model = models.get(slot).copied().unwrap_or(0);
            let Some(truck) = trucks.get(model).filter(|t| !t.flags.is_empty()) else { continue };
            if self.trucks.len() <= slot {
                self.trucks.resize_with(slot + 1, || None);
            }
            let flying = self.trucks[slot].take().filter(|f| f.model == model && f.scale == pose.scale);
            let mut flying = flying.unwrap_or_else(|| Flying {
                model,
                scale: pose.scale,
                cloths: truck.flags.iter().enumerate().map(|(k, f)| FlagCloth::new(f.spec.length, f.spec.height, pose.scale, phase(slot, k))).collect(),
                seen: true,
                cloth: false,
            });
            let away = (0..3).map(|a| (pose.pos[a] - camera[a]).powi(2)).sum::<f64>().sqrt() / pose.scale;
            flying.seen = away < if flying.seen { FAR_FT } else { NEAR_FT };
            flying.cloth = away < if flying.cloth { CLOTH_TO_FT } else { CLOTH_FT };
            let turned = |v: [f64; 3]| -> [f64; 3] { std::array::from_fn(|r| (0..3).map(|c| pose.matrix[r * 3 + c] * v[c]).sum()) };
            let near = flying.cloth;
            for (k, cloth) in flying.cloths.iter_mut().enumerate() {
                let Some((corner, pole)) = bodies.flag(slot, truck, k).filter(|_| flying.seen && inside != Some(at)) else {
                    cloth.rest();
                    continue;
                };
                cloth.follow(pose.place(corner), dt, near.then(|| turned(pole)));
                let (positions, normals) = cloth.drape(&pose.matrix, corner, pole);
                self.sheets.push(FlagSheet { truck: at, flag: k, positions, normals });
            }
            self.trucks[slot] = Some(flying);
        }
    }
}

/// The flags of a still truck (a preview's), hanging: `at` is its place in the frame's list.
pub fn hanging(at: usize, flags: &[omc_render::TruckFlag], pose: &TruckPose) -> Vec<FlagSheet> {
    let sheet = |(k, f): (usize, &omc_render::TruckFlag)| {
        let mut cloth = FlagCloth::new(f.spec.length, f.spec.height, pose.scale, phase(0, k));
        cloth.follow(pose.place(f.spec.pos), 0.0, None);
        let (positions, normals) = cloth.drape(&pose.matrix, f.spec.pos, f.spec.pole);
        FlagSheet { truck: at, flag: k, positions, normals }
    };
    flags.iter().enumerate().map(sheet).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::truck_damage::DamageView;
    use omc_rules::flag_cloth::FlagSpec;
    use omc_rules::truck_parts::PartsState;

    #[test]
    fn a_trucks_flags_follow_its_part_the_camera_and_the_cockpit() {
        let spec = FlagSpec { pos: [0.0, 6.0, -10.0], pole: [0.0, 1.0, 0.0], length: 4.0, height: 2.5, part: None };
        let flag = |part| omc_render::TruckFlag { spec: FlagSpec { part, ..spec }, material: Default::default(), inset: [0.0; 2] };
        let trucks = [TruckModel::default(), TruckModel { flags: vec![flag(None), flag(Some(0))], destructible: vec![Default::default()], ..Default::default() }];
        let pose = TruckPose { matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], ..Default::default() };
        let (mut flags, mut bodies) = (TruckFlags::default(), BodyDents::default());
        // Slot 0 has no flags, slot 1's truck is the first of the list.
        let mut run = |bodies: &BodyDents, away: f64, inside| {
            flags.update([(0, 1, &pose), (1, 0, &pose)].into_iter(), &[0, 1], &trucks, bodies, [away, 0.0, 0.0], inside, 1.0 / 60.0);
            flags.sheets.iter().map(|s| (s.truck, s.flag)).collect::<Vec<_>>()
        };
        assert_eq!(run(&bodies, 0.0, None), [(0, 0), (0, 1)]);
        assert_eq!(run(&bodies, 0.0, Some(1)).len(), 2, "another truck's cockpit");
        assert!(run(&bodies, 0.0, Some(0)).is_empty());
        assert!(run(&bodies, 700.0, None).is_empty());
        assert!(run(&bodies, 570.0, None).is_empty(), "a little play at the line");
        assert_eq!(run(&bodies, 500.0, None).len(), 2);
        // The part goes, its flag with it.
        let off = Some(PartsState { off: 1, hanging: 0 });
        bodies.update(&[DamageView::default(); 2], &[None, off], &[0, 1], &trucks, &[vec![], vec![]], |_, _, _| {});
        assert_eq!(run(&bodies, 0.0, None), [(0, 0)]);
        assert_eq!(hanging(3, &trucks[1].flags, &pose).iter().map(|s| (s.truck, s.positions[0])).collect::<Vec<_>>(), [(3, [0.0, 6.0, 10.0]); 2]);
    }
}
