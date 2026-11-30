//! Community Patch 4 beta 0.53's shadow shells as the sun's shadows take them (OpenMTM2 `src/render/sun-shadows.js`
//! `setShadowShells`, `_updateShells`, `shellSphere`; omc-rules `shadow_shells`; docs/CP4_EXE_ANALYSIS.md 13).
//!
//! Each frame the shells whose box holds the camera are listed, at most eight; when the models listed change, every
//! placement of a listed shell's model stops casting (its instances' `info.y` bit 1, which shadow.wgsl leaves out of
//! the cascades) and the others cast again, and each cascade their shadows reach draws its kept copy afresh. The
//! buildings are still drawn. Nothing is made on a frame they stay the same.

use omc_rules::shadow_shells::{shells_holding, Shell, SHELLS_LISTED, SHELL_FLOOR_FT};

/// The instance bit that leaves a placement out of the cascades (shadow.wgsl).
const SHELL_OUT: u32 = 2;

pub struct Shells {
    shells: Vec<Shell>,
    /// Each shell's model, an index into `slots`.
    model_of: Vec<usize>,
    /// Each model's placements: their instance slots and `info.x` (camera-facing).
    slots: Vec<Vec<(u32, u32)>>,
    /// Each model's shells' spheres, scene feet in the world's first copy (`shellSphere`).
    spheres: Vec<Vec<[f32; 4]>>,
    was: Vec<bool>,
    held: Vec<usize>,
    wraps: bool,
    world_ft: f64,
}

/// The sphere round a shell's box, its bottom 10 ft lower (`shellSphere`): `[x, y, z, radius]`, scene feet.
fn sphere(s: &Shell) -> [f32; 4] {
    let (m, min, max) = (&s.rot, s.min, s.max);
    let (cx, cy, cz) = ((min[0] + max[0]) / 2.0, (min[1] - SHELL_FLOOR_FT + max[1]) / 2.0, (min[2] + max[2]) / 2.0);
    let x = s.pos[0] + m[0] * cx + m[1] * cy + m[2] * cz;
    let y = s.pos[1] + m[3] * cx + m[4] * cy + m[5] * cz;
    let z = s.pos[2] + m[6] * cx + m[7] * cy + m[8] * cz;
    let r = (max[0] - min[0]).hypot(max[1] - min[1] + SHELL_FLOOR_FT).hypot(max[2] - min[2]) / 2.0;
    [x as f32, y as f32, -z as f32, r as f32]
}

impl Shells {
    /// `shells` each with its model's placed object; `slots_of(object)` that object's instance slots and `info.x`.
    pub fn new(shells: &[(usize, Shell)], slots_of: &dyn Fn(usize) -> Vec<(u32, u32)>, wraps: bool, world_ft: f64) -> Option<Shells> {
        if shells.is_empty() {
            return None;
        }
        let mut objects: Vec<usize> = Vec::new();
        let model_of = shells
            .iter()
            .map(|(o, _)| match objects.iter().position(|x| x == o) {
                Some(k) => k,
                None => {
                    objects.push(*o);
                    objects.len() - 1
                }
            })
            .collect::<Vec<_>>();
        let mut spheres = vec![Vec::new(); objects.len()];
        for ((_, s), &k) in shells.iter().zip(&model_of) {
            spheres[k].push(sphere(s));
        }
        Some(Shells {
            shells: shells.iter().map(|(_, s)| s.clone()).collect(),
            model_of,
            slots: objects.iter().map(|&o| slots_of(o)).collect(),
            spheres,
            was: vec![false; objects.len()],
            held: Vec::with_capacity(SHELLS_LISTED),
            wraps,
            world_ft: if world_ft > 0.0 { world_ft } else { 8192.0 },
        })
    }

    /// Once a frame, the camera at `eye` (game feet): the spheres whose cascades draw their kept copies again when the
    /// shells' models listed changed, else None. `moved(slot)` says whether the simulation has moved a placement
    /// (its `info.y` bit 0, kept).
    pub fn frame(&mut self, q: &wgpu::Queue, instances: &wgpu::Buffer, eye: [f64; 3], moved: &dyn Fn(u32) -> bool) -> Option<Vec<[f32; 4]>> {
        shells_holding(&self.shells, eye[0], eye[1], eye[2], &mut self.held, SHELLS_LISTED, self.wraps, self.world_ft);
        let mut now = vec![false; self.was.len()];
        for &i in &self.held {
            now[self.model_of[i]] = true;
        }
        if now == self.was {
            return None;
        }
        let stride = std::mem::size_of::<[f32; 20]>() as u64;
        let mut spheres = Vec::new();
        for (k, (&n, &w)) in now.iter().zip(&self.was).enumerate() {
            if n == w {
                continue;
            }
            for &(slot, facing) in &self.slots[k] {
                let info = [facing, moved(slot) as u32 | if n { SHELL_OUT } else { 0 }];
                q.write_buffer(instances, slot as u64 * stride + 64, bytemuck::cast_slice(&info));
            }
            spheres.extend_from_slice(&self.spheres[k]);
        }
        self.was = now;
        Some(spheres)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shells_sphere_holds_its_box() {
        let s = Shell { model: "A".into(), sit_index: 0, pos: [1000.0, 0.0, 2000.0], rot: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], min: [-300.0, 0.0, -300.0], max: [300.0, 60.0, 300.0], roof_pct: 100.0 };
        let [x, y, z, r] = sphere(&s);
        assert_eq!([x, y, z], [1000.0, 25.0, -2000.0]);
        assert!((r as f64 - (600f64.hypot(70.0).hypot(600.0) / 2.0)).abs() < 1e-3);
    }
}
