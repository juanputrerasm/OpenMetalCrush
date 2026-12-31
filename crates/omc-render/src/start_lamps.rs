//! The start gantry's lamps as the port draws them with "Truck lamps", ported from OpenMTM2 `src/render/start-lamps.js`
//! (the numbers and when each bar is lit are `omc_rules::truck_lights` `START_LAMPS`). The game fills each bar's
//! texture with one colour (MONSTER_EXE_ANALYSIS.md 6.1); here the bar's face is a row of round lamps behind glass in a
//! dark housing (world.wgsl `START_LAMPS`), each lit far past white at its middle so the lens flares it, a soft glow
//! about each lit lamp seen from in front (drawn with the lamps, glow.wgsl), and in the weathers that light the trucks'
//! lamps a light of the lit bar's colour thrown forward and down over the grid. Only the placement nearest the eye, in
//! whichever copy of the world, has glows and the light: the others are a world away.

use crate::renderer::{GantryGlow, PoolLight};
use crate::forest::{ForestLod, ForestScene};
use crate::scene::{PlacedModel, SceneMesh, StartLamp};
use glam::{Mat3, Mat4, Vec3};
use omc_rules::truck_lights::{start_lamp_count, start_lamp_glow, start_lamps_lit, START_LAMPS, START_LIGHT_AIM, START_LIGHT_ANGLE};

/// The bars whose own shape world.wgsl reads (start-lamps.js gives each bar its own `uLampBar`): the first this many in
/// the track's order; any past them take their colour's first bar's.
pub const GANTRY_BARS: usize = 8;

/// A lamp bar: its kind, its box in the model's frame (scene feet), how many lamps it holds and where the model stands.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GantryBar {
    pub red: bool,
    pub min: Vec3,
    pub max: Vec3,
    pub count: u32,
    pub placements: Vec<Mat4>,
}

impl GantryBar {
    /// The face's shape as world.wgsl reads it (`uLampBar`): from x, to x, its middle's height, how many lamps.
    pub fn face(&self) -> [f32; 4] {
        [self.min.x, self.max.x, (self.min.y + self.max.y) / 2.0, self.count as f32]
    }

    fn tone(&self) -> Vec3 {
        let c = if self.red { START_LAMPS.red } else { START_LAMPS.green };
        Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32)
    }
}

/// Every placed model's lamp bars (start-lamps.js `BARS`: the parts drawn with STRTRED.RAW or STRTGRN.RAW), each part's
/// box from its own vertices (three.js `computeBoundingBox` of the bar's mesh). OMC: a box that nothing runs into at the
/// scenery detail is drawn in the forest's chunks (track.rs `forest`), TPARK's TP4STRT.BIN among them from Low up, so the
/// forest's models are read too, their placements the chunks' that draw them as models (user 2026-12-18: the gantry
/// stayed dark with "Truck lamps").
pub(crate) fn bars_of(objects: &[PlacedModel], forest: Option<&ForestScene>) -> Vec<GantryBar> {
    let mut out = Vec::new();
    for obj in objects.iter().filter(|o| !o.placements.is_empty()) {
        bars_in(&obj.mesh, obj.placements.iter().map(|p| Mat4::from_cols_array(&p.matrix)).collect(), &mut out);
    }
    for (k, model) in forest.into_iter().flat_map(|f| f.models.iter().enumerate()).filter(|(_, m)| !m.card) {
        let chunks = forest.into_iter().flat_map(|f| f.chunks.iter()).filter(|c| c.model == k && c.lod != ForestLod::Card);
        let placements: Vec<Mat4> = chunks.flat_map(|c| c.matrices.iter().map(Mat4::from_cols_array)).collect();
        if !placements.is_empty() {
            bars_in(&model.mesh, placements, &mut out);
        }
    }
    out
}

/// A mesh's lamp bars, placed at `placements`.
fn bars_in(mesh: &SceneMesh, placements: Vec<Mat4>, out: &mut Vec<GantryBar>) {
    for part in &mesh.parts {
        let Some(kind) = part.material.lamp else { continue };
        let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for &i in &mesh.indices[part.first_index as usize..(part.first_index + part.index_count) as usize] {
            let k = i as usize * 3;
            if let Some(p) = mesh.positions.get(k..k + 3) {
                let p = Vec3::new(p[0], p[1], p[2]);
                (min, max) = (min.min(p), max.max(p));
            }
        }
        if min.x > max.x {
            continue;
        }
        let count = start_lamp_count((max.x - min.x) as f64);
        out.push(GantryBar { red: kind == StartLamp::Red, min, max, count, placements: placements.clone() });
    }
}

/// The gantry this frame (start-lamps.js `set`, `update`).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct GantryFrame {
    /// The red and the green bar's face (`uLampBar`) and lit colour (`uLampLit`), for world.wgsl: the first bar of each
    /// colour's face is the one used where a point is on no bar of `bars`.
    pub faces: [[f32; 4]; 2],
    /// Each bar's own box in its model's frame (start-lamps.js: a `uLampBar` a bar): `[min.xyz, lamps]`,
    /// `[max.xyz, 1 red or 2 green]`, the first `GANTRY_BARS`; how many in `bar_count`.
    pub bars: [[f32; 4]; GANTRY_BARS * 2],
    pub bar_count: u32,
    pub lit: [[f32; 4]; 2],
    pub glows: Vec<GantryGlow>,
    /// The lit bar's light in the dark (put out, not hidden, where none is lit).
    pub light: Option<PoolLight>,
}

fn smoothstep(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The bars as lit while the countdown runs (`counting`) or after it, seen from `eye` (scene feet) in a weather as light
/// as `daylight`; `dark` a weather that lights the trucks' lamps, where the lit bar lights the grid. `copies` are the
/// world's copies' offsets (x, z, scene feet) the placements repeat at.
pub(crate) fn frame(bars: &[GantryBar], eye: Vec3, counting: bool, daylight: f64, dark: bool, copies: &[[f32; 2]]) -> GantryFrame {
    let (red, green) = start_lamps_lit(counting);
    let mut out = GantryFrame::default();
    // The first bar of each colour gives the face its shape.
    for (k, want_red) in [true, false].into_iter().enumerate() {
        if let Some(b) = bars.iter().find(|b| b.red == want_red) {
            let lit = if want_red { red } else { green } as f32;
            out.faces[k] = b.face();
            out.lit[k] = (b.tone() * lit).extend(0.0).to_array();
        }
    }
    for (k, b) in bars.iter().take(GANTRY_BARS).enumerate() {
        out.bars[k * 2] = [b.min.x, b.min.y, b.min.z, b.count as f32];
        out.bars[k * 2 + 1] = [b.max.x, b.max.y, b.max.z, if b.red { 1.0 } else { 2.0 }];
        out.bar_count = k as u32 + 1;
    }
    let mut best = f32::MAX;
    let mut light = None;
    for bar in bars {
        let lit = if bar.red { red } else { green };
        let middle = Vec3::new((bar.min.x + bar.max.x) / 2.0, (bar.min.y + bar.max.y) / 2.0, bar.max.z);
        // The placement nearest the eye, in whichever copy of the world.
        let Some((placed, least)) = bar
            .placements
            .iter()
            .flat_map(|m| copies.iter().map(move |c| Mat4::from_translation(Vec3::new(c[0], 0.0, c[1])) * *m))
            .map(|m| (m, m.transform_point3(middle).distance_squared(eye)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
        else {
            continue;
        };
        let facing = (Mat3::from_mat4(placed).inverse().transpose() * Vec3::Z).normalize_or(Vec3::Z);
        let glow = start_lamp_glow(lit, daylight) as f32;
        let tone = bar.tone();
        let length = bar.max.x - bar.min.x;
        let y = (bar.min.y + bar.max.y) / 2.0;
        for i in 0..bar.count {
            let at = placed.transform_point3(Vec3::new(bar.min.x + (i as f32 + 0.5) * length / bar.count as f32, y, bar.max.z + 0.12));
            let to_eye = eye - at;
            let distance = to_eye.length().max(1e-6);
            let toward = to_eye / distance;
            // Full from in front of the gantry, gone from behind it.
            let seen = glow * smoothstep(-0.1, 0.35, facing.dot(toward));
            if seen > 0.01 {
                let centre = at + toward * 0.4f32.min(distance * 0.5);
                out.glows.push(GantryGlow { centre: centre.to_array(), half: START_LAMPS.radius_ft as f32 * 2.5, glow: seen, tone: tone.to_array() });
            }
        }
        if lit > 0.0 && least < best {
            best = least;
            let aim = Vec3::new(START_LIGHT_AIM[0] as f32, START_LIGHT_AIM[1] as f32, START_LIGHT_AIM[2] as f32);
            light = Some((placed.transform_point3(middle), placed.transform_point3(middle + aim), tone));
        }
    }
    if dark {
        let base = PoolLight { angle: START_LIGHT_ANGLE as f32, penumbra: 1.0, distance: START_LAMPS.reach_ft as f32, decay: 1.0, colour: [1.0; 3], ..Default::default() };
        out.light = Some(match light {
            Some((at, aim, tone)) => PoolLight { position: at.to_array(), target: aim.to_array(), intensity: START_LAMPS.light as f32, colour: tone.to_array(), ..base },
            None => base,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(red: bool) -> GantryBar {
        GantryBar { red, min: Vec3::new(-6.53, 10.0, -0.5), max: Vec3::new(6.53, 12.0, 0.5), count: 6, placements: vec![Mat4::IDENTITY] }
    }

    #[test]
    fn the_red_bar_glows_through_the_countdown_seen_from_in_front() {
        let bars = [bar(true), bar(false)];
        let f = frame(&bars, Vec3::new(0.0, 11.0, 40.0), true, 0.0, false, &[[0.0, 0.0]]);
        assert_eq!(f.glows.len(), 6, "the red bar's six lamps glow, the green is dark");
        assert!(f.glows.iter().all(|g| g.tone[0] == 1.0 && g.glow > 1.0));
        assert_eq!(f.lit[1], [0.0; 4]);
        assert!(f.light.is_none(), "a light only in the dark");
        // From behind the gantry no glow shows.
        assert!(frame(&bars, Vec3::new(0.0, 11.0, -40.0), true, 0.0, false, &[[0.0, 0.0]]).glows.is_empty());
        // After the countdown the green, and in the dark its light thrown forward and down.
        let g = frame(&bars, Vec3::new(0.0, 11.0, 40.0), false, 0.0, true, &[[0.0, 0.0]]);
        let l = g.light.unwrap();
        assert!(g.glows.iter().all(|g| g.tone[1] == 1.0));
        assert_eq!((l.intensity, l.distance, l.decay), (2.2, 70.0, 1.0));
        assert!(l.target[1] < l.position[1] && l.target[2] > l.position[2]);
    }

    #[test]
    fn each_bar_keeps_its_own_shape() {
        let long = GantryBar { min: Vec3::new(-9.0, 4.0, -0.5), max: Vec3::new(9.0, 5.0, 0.5), count: 9, ..bar(true) };
        let f = frame(&[bar(true), long, bar(false)], Vec3::new(0.0, 11.0, 40.0), true, 0.0, false, &[[0.0, 0.0]]);
        assert_eq!(f.bar_count, 3);
        assert_eq!(f.bars[2], [-9.0, 4.0, -0.5, 9.0]);
        assert_eq!(f.bars[3], [9.0, 5.0, 0.5, 1.0]);
        assert_eq!(f.bars[5][3], 2.0);
        assert_eq!(f.faces[0], bar(true).face(), "the first red bar is the fallback");
    }

    #[test]
    fn a_gantry_drawn_in_the_forest_has_its_bars() {
        use crate::scene::{Material, MeshPart};
        // A red bar from x -6.5 to -3.9 and a plain part, as TPARK's TP4STRT.BIN is drawn from Low up.
        let mesh = SceneMesh {
            positions: vec![-6.5, 9.1, 0.0, -3.9, 11.3, 0.0, -5.0, 10.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            indices: (0..6).collect(),
            parts: vec![
                MeshPart { first_index: 0, index_count: 3, material: Material { lamp: Some(StartLamp::Red), ..Default::default() } },
                MeshPart { first_index: 3, index_count: 3, material: Material::default() },
            ],
            ..Default::default()
        };
        let mut forest = ForestScene::new(8192.0, true);
        forest.models.push(crate::forest::ForestModel { mesh, card: false });
        forest.add(0, Mat4::from_translation(Vec3::new(1449.5, 192.2, -4060.5)).to_cols_array(), None, None);
        let bars = bars_of(&[], Some(&forest));
        assert_eq!(bars.len(), 1);
        assert!(bars[0].red);
        assert_eq!((bars[0].min.x, bars[0].max.x), (-6.5, -3.9));
        assert_eq!(bars[0].placements, vec![Mat4::from_translation(Vec3::new(1449.5, 192.2, -4060.5))]);
        assert!(bars_of(&[], None).is_empty());
    }

    #[test]
    fn the_nearest_copy_of_the_world_has_the_glows() {
        let f = frame(&[bar(true)], Vec3::new(8192.0, 11.0, 40.0), true, 1.0, false, &[[0.0, 0.0], [8192.0, 0.0]]);
        assert!(f.glows.iter().all(|g| g.centre[0] > 8000.0));
    }
}
