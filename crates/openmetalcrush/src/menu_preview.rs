//! The menus' truck previews, ported from OpenMTM2 `src/render/truck-preview.js` and `src/ui/truck-preview-slot.js`
//! (MONSTER_EXE_ANALYSIS.md, "Truck previews"):
//! - "turn" (Driver Check-in): the camera circles the truck standing in the mini garage (`MODELS\GARAGE.BIN`).
//! - "still" (the Winner's Circle's second place): the same garage seen from one fixed place, drawn once.
//! - "crown" (first place and the Hall of Fame): the truck on top of the globe with the crown over it
//!   (`MODELS\WINNER.BIN`), the whole stage turning slowly.
//!
//! OMC's own (user 2026-12-03, listed in docs/OPENMTM2_BUGS.md for OpenMTM2 to follow): the "turn" camera circles
//! higher than OpenMTM2's (`TURN_EYE_FT`, 14 ft against 11.5), looking a little more down on the truck. A drag across the preview turns the camera round the truck by
//! hand, and the circling picks up again `RESUME_S` after the player lets go; the wheel zooms in and out, the circle
//! kept inside the garage's walls, and past them zooming out widens the field of view up to the widest the game's Field
//! of view option allows (omc-rules `cameras::FOV_ACROSS_MAX`).
//!
//! The browser gives each preview a canvas; here the one renderer draws one world view a frame, in the screen's
//! rectangle. A still, drawn once in the JS too, is drawn once into the hidden picture, read back and then shown as an
//! image, so a screen can have a still beside a live preview (the Winner's Circle's two places).
//!
//! OMC's own: in the headset the menus hang on a pane (`crate::vr_pane`), and every preview, a still too, is a window in
//! it onto the world, live, which the eyes see with its depth (`PreviewFrame::windows`).

use crate::track_scene::{adapt_with_pbr, Look, PbrAdapt};
use omc_assets::pod_set::PodSet;
use omc_assets::preview::{truck_previews, PreviewLayout, WINNER_AT, WINNER_INDEX};
use omc_render::{CameraInput, MovedObject, Renderer, TruckDraw, TruckPose};
use omc_rules::settings::Settings;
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
/// The "turn" camera's eye over the floor, feet (OMC only: OpenMTM2's is `CAMERA_HEIGHT_FT`).
const TURN_EYE_FT: f64 = 14.0;
/// The height on the truck the turn camera looks at, feet (OpenMTM2's).
const TURN_AIM_FT: f64 = 2.5;
/// The turn preview's field of view as it opens (vertical degrees, as OpenMTM2's).
const TURN_FOV: f64 = 60.0;
/// The closest the turn camera comes to the truck, feet; and how far from the garage's walls it keeps.
const ZOOM_NEAREST_FT: f64 = 8.0;
const WALL_CLEAR_FT: f64 = 1.5;
/// A wheel line's zoom: the circle's radius by this factor, or past the walls the field of view by these degrees.
const ZOOM_STEP: f64 = 1.12;
const FOV_STEP: f64 = 4.0;
/// Radians the camera turns for a stage pixel dragged across the preview.
const DRAG_RATE: f64 = 0.012;
/// Seconds after the player lets go before the circling starts again, and the seconds it takes to come up to speed.
const RESUME_S: f64 = 3.0;
const RESUME_EASE_S: f64 = 1.5;
/// The still shot looks at the truck's side, a little from the front (`STILL_ANGLE`).
const STILL_ANGLE: f64 = std::f64::consts::FRAC_PI_2 + 0.4;
/// The ids of the stills' images, apart from the art's.
const STILL_IDS: u64 = 1 << 40;

/// A truck as it stands: lifted so its tires meet the floor, its axles at rest.
#[derive(Debug, Clone)]
struct Stand {
    model: usize,
    flags: Vec<omc_render::TruckFlag>,
    lift: f64,
    travel: [f64; 2],
}

struct Loaded {
    key: (Vec<String>, bool, bool, bool, u32),
    layout: PreviewLayout,
    stands: HashMap<String, Stand>,
    orbit: f64,
    turn: f64,
    stills: HashMap<String, Image>,
}

/// One frame of the previews: what the renderer draws, and a still to read back after it.
pub struct PreviewFrame {
    pub trucks: Vec<TruckDraw>,
    /// Their flags, hanging.
    pub flags: Vec<omc_render::renderer::FlagSheet>,
    pub camera: CameraInput,
    pub moved: Vec<MovedObject>,
    /// The truck whose still this frame draws, and its rectangle in window pixels: read back after the frame.
    pub capture: Option<(String, [f32; 4])>,
    /// In the headset, every preview: its rectangle in window pixels, its camera, and how far ahead of the camera its
    /// subject stands (feet).
    pub windows: Vec<([f32; 4], CameraInput, f64)>,
}

#[derive(Default)]
pub struct MenuPreview {
    loaded: Option<Loaded>,
    next_id: u64,
    /// The turn camera's zoom, kept while the previews stay up (a new truck keeps it).
    zoom: Option<Zoom>,
    /// Seconds since the player last held the turn camera (`None`: not since the preview opened).
    since_held: Option<f64>,
}

/// The turn camera's circle and lens (OMC only).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Zoom {
    radius: f64,
    fov: f64,
}

impl Default for Zoom {
    fn default() -> Zoom {
        Zoom { radius: ORBIT_RADIUS_FT, fov: TURN_FOV }
    }
}

/// The widest vertical field of view the game's Field of view option gives (120 degrees across a 4:3 screen).
fn widest_fov() -> f64 {
    omc_rules::cameras::fov_base(Some(omc_rules::cameras::FOV_ACROSS_MAX))
}

/// The widest circle round the stand that keeps the camera `WALL_CLEAR_FT` inside the garage's walls; without the
/// garage, the default circle's double.
fn farthest(room: Option<[[f64; 3]; 2]>) -> f64 {
    let far = match room {
        Some([lo, hi]) => (STAND[0] - lo[0]).min(hi[0] - STAND[0]).min(STAND[2] - lo[2]).min(hi[2] - STAND[2]) - WALL_CLEAR_FT,
        None => ORBIT_RADIUS_FT * 2.0,
    };
    far.max(ZOOM_NEAREST_FT)
}

/// `lines` of the wheel (out positive): the circle widens up to `far`, then the lens up to `widest`; zooming in
/// narrows the lens back to `TURN_FOV` first, then the circle down to `ZOOM_NEAREST_FT`.
fn zoomed(z: Zoom, lines: f64, far: f64, widest: f64) -> Zoom {
    let Zoom { mut radius, mut fov } = z;
    if lines > 0.0 {
        let wanted = radius * ZOOM_STEP.powf(lines);
        if wanted <= far {
            radius = wanted;
        } else {
            let used = if radius < far { (far / radius).ln() / ZOOM_STEP.ln() } else { 0.0 };
            radius = radius.max(far);
            fov = (fov + (lines - used) * FOV_STEP).min(widest.max(fov));
        }
    } else if lines < 0.0 {
        let mut left = -lines;
        if fov > TURN_FOV {
            let narrow = left.min((fov - TURN_FOV) / FOV_STEP);
            fov -= narrow * FOV_STEP;
            left -= narrow;
        }
        radius = (radius / ZOOM_STEP.powf(left)).max(ZOOM_NEAREST_FT.min(radius));
    }
    Zoom { radius, fov }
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
    /// `headset`: every preview is a window in the menus' pane, seen live (`PreviewFrame::windows`).
    pub fn frame(&mut self, renderer: &mut Renderer, vfs: &PodSet, look: Look, settings: &Settings, reqs: &[PreviewRequest], at: (f64, StageMap), out: &mut DrawList, headset: bool) -> PreviewFrame {
        let (dt, map) = at;
        let mut f = PreviewFrame { trucks: Vec::new(), flags: Vec::new(), camera: camera([0.0, 12.0, -40.0], [0.0, 7.5, 0.0], 60.0), moved: Vec::new(), capture: None, windows: Vec::new() };
        if !reqs.iter().any(|r| r.mode == "turn") {
            self.zoom = None;
            self.since_held = None;
        }
        if reqs.is_empty() {
            if self.loaded.take().is_some() {
                renderer.unload_track();
            }
            return f;
        }
        let pbr_on = settings.pbr_materials && look != Look::Classic;
        let key = (
            reqs.iter().map(|r| r.truck.clone()).collect::<Vec<_>>(),
            reqs.iter().any(|r| r.mode == "crown"),
            pbr_on,
            settings.pbr_auto_maps,
            settings.pbr_material_strength,
        );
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
            let pbr_packs = pbr_on.then(|| {
                let install = crate::game_folder::game_folder(&settings.mounts);
                crate::storage::Storage::new().load_material_packs(settings, &[], Some(&install))
            });
            let pbr_adapt = pbr_packs.as_ref().map(|packs| PbrAdapt { packs, track: None });
            let a = adapt_with_pbr(&data, look, false, settings.reflections, settings.cp4_normal_map_strength, pbr_adapt.as_ref());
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
                stands.insert(file.clone(), Stand { model: *i, flags: model.map(|m| m.flags.clone()).unwrap_or_default(), lift: radius - front, travel: [front, rear] });
            }
            if layout.trucks.is_empty() && !layout.garage {
                renderer.unload_track();
            } else {
                let vis = if pbr_on {
                    omc_render::RenderVisuals { light: true, pbr: true, pbr_relief_percent: settings.pbr_material_strength, ..Default::default() }
                } else {
                    omc_render::RenderVisuals::default()
                };
                renderer.load_track(&a.scene, &a.trucks, &vis);
            }
            self.loaded = Some(Loaded { key, layout, stands, orbit: 0.8, turn: 0.6, stills: HashMap::new() });
        }
        let l = self.loaded.as_mut().expect("loaded");
        // The player's hand on the turn camera: a drag turns it and holds the circling, which comes back `RESUME_S`
        // after the press is let go, easing up to speed; the wheel zooms.
        let mut rate = ORBIT_RATE;
        if let Some(c) = reqs.iter().find(|r| r.mode == "turn").map(|r| r.control) {
            if c.held {
                self.since_held = Some(0.0);
                l.orbit -= c.drag as f64 * DRAG_RATE;
            } else if let Some(s) = self.since_held.as_mut() {
                *s += dt;
            }
            if let Some(s) = self.since_held {
                rate *= ((s - RESUME_S) / RESUME_EASE_S).clamp(0.0, 1.0);
            }
            if c.zoom != 0.0 {
                self.zoom = Some(zoomed(self.zoom.unwrap_or_default(), c.zoom as f64, farthest(l.layout.room), widest_fov()));
            }
        }
        l.orbit += dt * rate;
        l.turn += dt * TURN_RATE;
        // The stills already drawn, as pictures.
        for r in reqs.iter().filter(|r| r.mode == "still" && !headset) {
            if let Some(img) = l.stills.get(&r.truck) {
                out.use_image(img);
                out.over.push(Quad { rotate_ccw: false, image: img.id, src: [0.0, 0.0, img.width as f32, img.height as f32], dst: map.to_window(r.rect), color: [255; 4], smooth: true, clip: None });
            }
        }
        // This frame's view: a still not drawn yet (read back after the frame), else the live one. In the headset, each.
        let pending = reqs.iter().find(|r| r.mode == "still" && !l.stills.contains_key(&r.truck) && l.stands.contains_key(&r.truck)).filter(|_| !headset);
        let shown: Vec<&PreviewRequest> = if headset { reqs.iter().collect() } else { pending.or_else(|| reqs.iter().find(|r| r.mode != "still")).into_iter().collect() };
        if shown.is_empty() || !renderer.has_track() {
            return f;
        }
        for (k, req) in shown.into_iter().enumerate() {
            let window_rect = map.to_window(req.rect);
            let crown = req.mode == "crown" && l.layout.winner;
            if crown {
                f.moved.push(MovedObject { sit_index: WINNER_INDEX as i64, pos: WINNER_AT, matrix: turned(l.turn) });
            }
            if let Some(st) = l.stands.get(&req.truck) {
                let heading = if crown { 0.5 + l.turn } else if req.mode == "still" { 0.0 } else { 0.6 };
                let at = if crown { [WINNER_AT[0], WINNER_AT[2]] } else { [STAND[0], STAND[2]] };
                let pose = TruckPose { pos: [at[0], st.lift, at[1]], matrix: turned(heading), axles: [(0.0, st.travel[0]), (0.0, st.travel[1])], steer: 0.0, rear_steer: 0.0, tire_angles: [0.0; 4], scale: 1.0 };
                f.flags.extend(crate::truck_flags::hanging(f.trucks.len(), &st.flags, &pose));
                f.trucks.push(TruckDraw { model: st.model, pose });
            }
            let (eye, at, fov) = if crown {
                ([WINNER_AT[0], 12.0, WINNER_AT[2] - 40.0], [WINNER_AT[0], 7.5, WINNER_AT[2]], 38.0)
            } else if req.mode == "crown" {
                // No globe in the archives: the crowned truck alone, as the browser would show it.
                ([STAND[0], 12.0, STAND[2] - 40.0], [STAND[0], 7.5, STAND[2]], 38.0)
            } else if req.mode == "still" {
                let a = STILL_ANGLE;
                ([STAND[0] + a.sin() * ORBIT_RADIUS_FT, CAMERA_HEIGHT_FT, STAND[2] - a.cos() * ORBIT_RADIUS_FT], [STAND[0], 2.5, STAND[2]], 60.0)
            } else {
                // The low circle (OMC only), at the player's zoom.
                let (a, z) = (l.orbit, self.zoom.unwrap_or_default());
                ([STAND[0] + a.sin() * z.radius, TURN_EYE_FT, STAND[2] - a.cos() * z.radius], [STAND[0], TURN_AIM_FT, STAND[2]], z.fov)
            };
            let view = camera(eye, at, fov);
            if headset {
                let focus = ((at[0] - eye[0]).powi(2) + (at[1] - eye[1]).powi(2) + (at[2] - eye[2]).powi(2)).sqrt();
                f.windows.push((window_rect, view, focus));
            } else {
                out.world_viewport = Some(window_rect);
                if pending.is_some() {
                    f.capture = Some((req.truck.clone(), window_rect));
                }
            }
            if k == 0 {
                f.camera = view;
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooming_out_widens_the_circle_to_the_walls_then_the_lens() {
        let widest = widest_fov();
        assert!((widest - 104.82).abs() < 0.01, "{widest}");
        let room = Some([[-22.2, 0.0, -21.2], [25.8, 24.0, 26.8]]);
        let far = farthest(room);
        assert!((far - (23.8 - WALL_CLEAR_FT)).abs() < 1e-9, "{far}");
        let mut z = Zoom::default();
        z = zoomed(z, 0.5, far, widest);
        assert!(z.radius > ORBIT_RADIUS_FT && z.fov == TURN_FOV);
        z = zoomed(z, 3.0, far, widest);
        assert_eq!(z.radius, far);
        assert!(z.fov > TURN_FOV);
        z = zoomed(z, 100.0, far, widest);
        assert_eq!((z.radius, z.fov), (far, widest));
        // Back in: the lens narrows first, then the circle, down to the nearest.
        z = zoomed(z, -1.0, far, widest);
        assert_eq!(z.radius, far);
        assert!(z.fov < widest);
        z = zoomed(z, -100.0, far, widest);
        assert_eq!((z.radius, z.fov), (ZOOM_NEAREST_FT, TURN_FOV));
    }
}
