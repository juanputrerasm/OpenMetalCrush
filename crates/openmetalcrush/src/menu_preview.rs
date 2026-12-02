//! The menus' truck previews, ported from OpenMTM2 `src/render/truck-preview.js` and `src/ui/truck-preview-slot.js`
//! (MONSTER_EXE_ANALYSIS.md, "Truck previews"):
//! - "turn" (Driver Check-in): the camera circles the truck standing in the mini garage (`MODELS\GARAGE.BIN`).
//! - "still" (the Winner's Circle's second place): the same garage seen from one fixed place, drawn once.
//! - "crown" (first place and the Hall of Fame): the truck on top of the globe with the crown over it
//!   (`MODELS\WINNER.BIN`), the whole stage turning slowly.
//!
//! The browser gives each preview a canvas; here the one renderer draws one world view a frame, in the screen's
//! rectangle. A still, drawn once in the JS too, is drawn once into the hidden picture, read back and then shown as an
//! image, so a screen can have a still beside a live preview (the Winner's Circle's two places).

use crate::track_scene::{adapt, Look};
use omc_assets::pod_set::PodSet;
use omc_assets::preview::{truck_previews, PreviewLayout, WINNER_AT, WINNER_INDEX};
use omc_render::{CameraInput, MovedObject, Renderer, TruckDraw, TruckPose};
use omc_ui::bitmap::context::PreviewRequest;
use omc_ui::bitmap::draw::{DrawList, Image, Quad};
use omc_ui::bitmap::ui::StageMap;
use std::collections::HashMap;

/// Radians a second the camera goes round the truck, or the crowned stage turns (`ORBIT_RATE`, `TURN_RATE`).
const ORBIT_RATE: f64 = 0.3;
const TURN_RATE: f64 = 0.5;
/// Where the truck stands in the garage, game feet; the camera's circle round it (`STAND`, `ORBIT_RADIUS_FT`,
/// `CAMERA_HEIGHT_FT`).
const STAND: [f64; 3] = [2.0, 0.0, 3.0];
const ORBIT_RADIUS_FT: f64 = 20.0;
const CAMERA_HEIGHT_FT: f64 = 11.5;
/// The still shot looks at the truck's side, a little from the front (`STILL_ANGLE`).
const STILL_ANGLE: f64 = std::f64::consts::FRAC_PI_2 + 0.4;
/// The ids of the stills' images, apart from the art's.
const STILL_IDS: u64 = 1 << 40;

/// A truck as it stands: lifted so its tires meet the floor, its axles at rest.
#[derive(Debug, Clone, Copy)]
struct Stand {
    model: usize,
    lift: f64,
    travel: [f64; 2],
}

struct Loaded {
    key: (Vec<String>, bool),
    layout: PreviewLayout,
    stands: HashMap<String, Stand>,
    orbit: f64,
    turn: f64,
    stills: HashMap<String, Image>,
}

/// One frame of the previews: what the renderer draws, and a still to read back after it.
pub struct PreviewFrame {
    pub trucks: Vec<TruckDraw>,
    pub camera: CameraInput,
    pub moved: Vec<MovedObject>,
    /// The truck whose still this frame draws, and its rectangle in window pixels: read back after the frame.
    pub capture: Option<(String, [f32; 4])>,
}

#[derive(Default)]
pub struct MenuPreview {
    loaded: Option<Loaded>,
    next_id: u64,
}

fn turned(a: f64) -> [f64; 9] {
    let (c, s) = (a.cos(), a.sin());
    [c, 0.0, -s, 0.0, 1.0, 0.0, s, 0.0, c]
}

fn camera(eye: [f64; 3], at: [f64; 3], fov: f64) -> CameraInput {
    CameraInput { position: eye, forward: [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]], up: [0.0, 1.0, 0.0], fov_deg: fov }
}

impl MenuPreview {
    /// Forget what is loaded (the archives changed, a race took the renderer).
    pub fn forget(&mut self) {
        self.loaded = None;
    }

    /// The previews the screen asked for this frame (`reqs`): loaded into the renderer when they changed, the stills
    /// already drawn put in `out`, and the world view to draw. `at`: the seconds since the last frame and the stage.
    pub fn frame(&mut self, renderer: &mut Renderer, vfs: &PodSet, look: Look, reqs: &[PreviewRequest], at: (f64, StageMap), out: &mut DrawList) -> PreviewFrame {
        let (dt, map) = at;
        let mut f = PreviewFrame { trucks: Vec::new(), camera: camera([0.0, 12.0, -40.0], [0.0, 7.5, 0.0], 60.0), moved: Vec::new(), capture: None };
        if reqs.is_empty() {
            if self.loaded.take().is_some() {
                renderer.unload_track();
            }
            return f;
        }
        let key = (reqs.iter().map(|r| r.truck.clone()).collect::<Vec<_>>(), reqs.iter().any(|r| r.mode == "crown"));
        if self.loaded.as_ref().is_none_or(|l| l.key != key) {
            let files: Vec<&str> = key.0.iter().map(String::as_str).collect();
            let (data, layout) = truck_previews(vfs, &files, key.1);
            // OMC only: a truck drawn without some of its files says so in the log, once (a race tells the player too,
            // `load::truck_notices`).
            for t in &data.trucks {
                if let Some(n) = omc_assets::truck::missing_notice(t).filter(|_| omc_assets::truck::first_notice(&format!("preview:{}", t.file))) {
                    eprintln!("truck: {n}");
                }
            }
            let a = adapt(&data, look, false);
            let mut stands = HashMap::new();
            for (file, i) in &layout.trucks {
                let model = a.trucks.get(*i);
                // The tire's radius from its model, for standing the truck on the floor.
                let radius = model
                    .map(|m| {
                        let ys = m.wheels[0].positions.as_chunks::<3>().0.iter().map(|v| v[1]);
                        let (lo, hi) = ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
                        if hi > lo { ((hi - lo) / 2.0) as f64 } else { 2.5 }
                    })
                    .unwrap_or(2.5);
                let hubs = model.map(|m| m.hubs).unwrap_or([[0.0, -4.0, 0.0]; 4]);
                let (front, rear) = (hubs[0][1], hubs[2][1]);
                stands.insert(file.clone(), Stand { model: *i, lift: radius - front, travel: [front, rear] });
            }
            if layout.trucks.is_empty() && !layout.garage {
                renderer.unload_track();
            } else {
                renderer.load_track(&a.scene, &a.trucks, &omc_render::RenderVisuals::default());
            }
            self.loaded = Some(Loaded { key, layout, stands, orbit: 0.8, turn: 0.6, stills: HashMap::new() });
        }
        let l = self.loaded.as_mut().expect("loaded");
        l.orbit += dt * ORBIT_RATE;
        l.turn += dt * TURN_RATE;
        // The stills already drawn, as pictures.
        for r in reqs.iter().filter(|r| r.mode == "still") {
            if let Some(img) = l.stills.get(&r.truck) {
                out.use_image(img);
                out.over.push(Quad { image: img.id, src: [0.0, 0.0, img.width as f32, img.height as f32], dst: map.to_window(r.rect), color: [255; 4], smooth: true, clip: None });
            }
        }
        // This frame's view: a still not drawn yet (read back after the frame), else the live one.
        let pending = reqs.iter().find(|r| r.mode == "still" && !l.stills.contains_key(&r.truck) && l.stands.contains_key(&r.truck));
        let Some(req) = pending.or_else(|| reqs.iter().find(|r| r.mode != "still")) else { return f };
        if !renderer.has_track() {
            return f;
        }
        let window_rect = map.to_window(req.rect);
        out.world_viewport = Some(window_rect);
        if pending.is_some() {
            f.capture = Some((req.truck.clone(), window_rect));
        }
        let crown = req.mode == "crown" && l.layout.winner;
        if crown {
            f.moved.push(MovedObject { sit_index: WINNER_INDEX as i64, pos: WINNER_AT, matrix: turned(l.turn) });
        }
        if let Some(st) = l.stands.get(&req.truck) {
            let heading = if crown { 0.5 + l.turn } else if req.mode == "still" { 0.0 } else { 0.6 };
            let at = if crown { [WINNER_AT[0], WINNER_AT[2]] } else { [STAND[0], STAND[2]] };
            let pose = TruckPose { pos: [at[0], st.lift, at[1]], matrix: turned(heading), axles: [(0.0, st.travel[0]), (0.0, st.travel[1])], steer: 0.0, rear_steer: 0.0, tire_angles: [0.0; 4] };
            f.trucks.push(TruckDraw { model: st.model, pose });
        }
        f.camera = if crown {
            camera([WINNER_AT[0], 12.0, WINNER_AT[2] - 40.0], [WINNER_AT[0], 7.5, WINNER_AT[2]], 38.0)
        } else if req.mode == "crown" {
            // No globe in the archives: the crowned truck alone, as the browser would show it.
            camera([STAND[0], 12.0, STAND[2] - 40.0], [STAND[0], 7.5, STAND[2]], 38.0)
        } else {
            let a = if req.mode == "still" { STILL_ANGLE } else { l.orbit };
            camera([STAND[0] + a.sin() * ORBIT_RADIUS_FT, CAMERA_HEIGHT_FT, STAND[2] - a.cos() * ORBIT_RADIUS_FT], [STAND[0], 2.5, STAND[2]], 60.0)
        };
        f
    }

    /// The still `truck` read back from the hidden picture (`w` x `h`, RGBA), cut to `rect`.
    pub fn keep_still(&mut self, truck: &str, rect: [f32; 4], w: u32, h: u32, px: &[u8]) {
        let Some(l) = self.loaded.as_mut() else { return };
        let x0 = (rect[0].max(0.0) as u32).min(w);
        let y0 = (rect[1].max(0.0) as u32).min(h);
        let x1 = ((rect[0] + rect[2]).max(0.0) as u32).min(w);
        let y1 = ((rect[1] + rect[3]).max(0.0) as u32).min(h);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let mut rgba = Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize);
        for y in y0..y1 {
            let row = ((y * w + x0) * 4) as usize;
            rgba.extend_from_slice(&px[row..row + ((x1 - x0) * 4) as usize]);
        }
        self.next_id += 1;
        l.stills.insert(truck.to_string(), Image::new(STILL_IDS + self.next_id, x1 - x0, y1 - y0, rgba));
    }
}
