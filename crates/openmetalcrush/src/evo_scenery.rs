//! 4x4 Evolution's grass and AI life as a race runs them (OpenMTM2 `src/ui/screens/race.js`: `createEvoLifeScene`,
//! `evoLife.update`, `world.userData.grassPressers`; render/track-scene.js `updateTrackWorld` calling
//! render/evo-grass.js `updateEvoGrass`). The rules are omc-rules `evo_grass` and `evo_life`, the drawing omc-render's.

use omc_assets::render_data::{EvoGrassData, EvoLifeData};
use omc_render::renderer::CameraInput;
use omc_render::{Renderer, TrackScene};
use omc_rules::evo_grass::{GrassField, Tuft, GRASS_RADII};
use omc_rules::evo_life::EvoLife;
use openphotex_sim::mtm2::{terrain_height_at, Mtm2Terrain};

struct Grass {
    field: GrassField,
    radius: u32,
    cell: Option<(i64, i64)>,
    tufts: Vec<Tuft>,
}

struct Life {
    life: EvoLife,
    frames: usize,
    random: Box<dyn FnMut() -> f64 + Send>,
    /// The water a bird stands on where it is over the ground (race.js `lifeWater`).
    water_ft: Option<f64>,
}

/// A race's 4x4 Evolution grass and birds.
pub struct EvoScenery {
    grass: Option<Grass>,
    life: Option<Life>,
}

fn xorshift(mut s: u64) -> impl FnMut() -> f64 + Send {
    move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The build's grass, life and water level (`RenderData::evo_grass`, `evo_life`, `water_level_ft`), taken by `prepare`.
pub type Taken<'a> = (&'a mut Option<EvoGrassData>, &'a mut Option<EvoLifeData>, Option<f64>);

/// What the race keeps of the build's grass and life, the grass's texture moved into the scene: the grass while the
/// Evo grass slider is not None (`createTrackWorld`'s `grass: grassRadius`), the birds while Options' "Evo AI life" is
/// on, in the enhanced look lit (`look !== "classic"`).
pub fn prepare(render: Taken, scene: &mut TrackScene, grass_level: u32, evo_life: bool, lit: bool) -> Option<EvoScenery> {
    let radius = GRASS_RADII.get(grass_level as usize).copied().unwrap_or(0);
    let grass = render.0.take().filter(|_| radius > 0).map(|g| {
        scene.evo_grass = Some(omc_render::evo_grass::EvoGrassScene { width: g.texture.width, height: g.texture.height, rgba: g.texture.rgba, radius, lit });
        Grass { field: g.field, radius, cell: None, tufts: Vec::new() }
    });
    let frames = scene.evo_life.as_ref().map_or(0, |l| l.frames.len());
    let mut random: Box<dyn FnMut() -> f64 + Send> = Box::new(xorshift(0x9e37_79b9_7f4a_7c15));
    let life = render.1.take().filter(|_| evo_life && frames > 0).and_then(|l| EvoLife::new(&l.path, &l.checkpoints, frames, &mut random)).map(|life| Life { life, frames, random, water_ft: render.2 });
    if life.is_none() {
        scene.evo_life = None;
    }
    (grass.is_some() || life.is_some()).then_some(EvoScenery { grass, life })
}

impl EvoScenery {
    /// Once a frame, before the renderer draws: the grass around `camera` (game frame) pressed under `trucks` (game x,
    /// z and how far round each the grass lies down), and the birds stepped by `dt` over `ground` (the drawn ground)
    /// away from the trucks' positions.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&mut self, renderer: &mut Renderer, camera: &CameraInput, dt: f64, terrain: Option<&Mtm2Terrain>, ground: &dyn Fn(f64, f64) -> f64, trucks: &[[f64; 3]], presses: &[f64]) {
        if let Some(g) = self.grass.as_mut() {
            let cell = omc_rules::evo_grass::camera_cell(camera.position[0], camera.position[2]);
            let moved = g.cell != Some(cell);
            if moved {
                let height = |x: f64, z: f64| terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0);
                omc_rules::evo_grass::refill(&g.field, cell.0, cell.1, g.radius, &height, &mut g.tufts);
                g.cell = Some(cell);
            }
            let pressers: Vec<[f64; 3]> = trucks.iter().zip(presses).map(|(p, &r)| [p[0], p[2], r]).collect();
            renderer.update_evo_grass(moved.then_some(g.tufts.as_slice()), camera, &pressers);
        }
        if let Some(l) = self.life.as_mut() {
            let water = l.water_ft.unwrap_or(f64::NEG_INFINITY);
            let stand = |x: f64, z: f64| ground(x, z).max(water);
            l.life.step(dt, &stand, trucks, &mut l.random);
            let (ex, ez) = (camera.position[0], camera.position[2]);
            let birds: Vec<omc_render::evo_life::BirdDraw> = l
                .life
                .birds()
                .map(|b| {
                    let (m, pos) = omc_rules::evo_life::bird_pose(b, ex, ez);
                    let (from, to, t) = omc_rules::evo_life::wing_frames(b, l.frames);
                    omc_render::evo_life::BirdDraw::between(omc_assets::render_data::to_scene_matrix(&m, &pos), from, to, t as f32)
                })
                .collect();
            renderer.update_evo_life(&birds);
        }
    }
}

/// How far round a truck the grass lies down, feet (race.js `presses`): its farthest hub across, times 0.7, then its
/// tire.
pub fn presses(seat: &crate::race_ground::Seat) -> f64 {
    let far = seat.hubs.iter().flatten().map(|h| h[0].hypot(h[2])).fold(0.0, f64::max);
    far * 0.7 + seat.radius
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grass_lies_down_round_a_truck_past_its_farthest_hub() {
        let seat = crate::race_ground::Seat { hubs: [Some([3.0, 0.0, 4.0]), None, None, None], radius: 2.0, tire: None, scale: 1.0 };
        assert!((presses(&seat) - 5.5).abs() < 1e-12);
    }
}
