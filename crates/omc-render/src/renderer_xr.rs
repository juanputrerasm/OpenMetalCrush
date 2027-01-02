//! Stereo VR rendering on `Renderer` (included from `renderer.rs`, as `renderer_particles.rs` is).
//!
//! Draws shared per-frame work once (shadows, keyframed geometry, water ripples, volumetric fog
//! slices from the cyclops mid-eye, trucks, lamps), then renders Left and Right eyes with their
//! exact OpenXR asymmetric projections and scale-stripped poses (view space stays in feet,
//! docs/VR.md "View space stays in feet"), overlays the VR cab, HUD boards, menu board and beams,
//! submits to OpenXR, and blits a companion view to the desktop window.
//!
//! OMC's own: between races the game's menus hang on a pane (`XrPane`), and its truck previews are windows onto the
//! world, which each eye sees through them with its depth (`window_eyes`, docs/VR.md "The menus' pane").

use super::*;
use crate::xr::overlay::{VrOverlayPass, SLOT_CAB};
use crate::xr::vr_cab::{build_modelled_cab, build_stock_panel_quads, STOCK_PANEL_IDS};
use crate::xr::{asymmetric_perspective_rh, StockPanelsArt, XrBoard, XrEyePose, XrFrameState, XrHaptic, XrPane, XrPaneWindow, XrRenderInput, XrSession};
use glam::{Mat4, Quat, Vec3};
use omc_rules::vr::pose::{tracking_pose_to_scene_feet, Calibration};
use omc_rules::vr::settings::CabStyle;
use omc_rules::vr::FEET_PER_METRE;

/// Near plane in feet for headset views (~10 cm, docs/VR.md "View space stays in feet").
const XR_NEAR_FT: f32 = 0.33;

/// One eye's view of the scene: where it is, the way it looks, its view and its projection (scene feet).
type EyeView = (Vec3, Vec3, Mat4, Mat4);

/// The eyes' views of the world through `window`, a truck preview's window in the menus' pane (OMC's own, docs/VR.md
/// "The menus' pane"), and the eyes' projections uncut. The window stands where the preview's camera stands and faces
/// the way it looks; the world beyond is made small round it, so the camera's subject `focus_ft` ahead fills the window
/// as it fills the preview on the desktop (never larger than life), and what lies before the window is cut away (an
/// oblique near plane, as the water's mirror is cut: `renderer.rs`). None when an eye is at or past the window.
fn window_eyes(pane: &XrPane, window: &XrPaneWindow, cal: Calibration, eyes: &[XrEyePose; 2], far: f32) -> Option<([EyeView; 2], [Mat4; 2])> {
    let [_, _, _, rect_h] = window.rect;
    let [tl, tr, br, bl] = pane.corners(window.rect);
    let centre = (tl + tr + br + bl) * 0.25;
    let dist = centre.length();
    let half_h = rect_h * pane.size_m[1] * 0.5;
    if dist < 0.05 || half_h <= 0.0 {
        return None;
    }
    let c = &window.camera;
    let at = to_scene(c.position).as_vec3();
    let fwd = to_scene(c.forward).as_vec3().normalize_or(Vec3::NEG_Z);
    let up = to_scene(c.up).as_vec3().normalize_or(Vec3::Y);
    // How far behind the window the seat stands in the scene, feet: the preview's frustum and the window's meet at the
    // subject.
    let half_fov = ((c.fov_deg as f32).to_radians() * 0.5).tan();
    let back = (window.focus_ft as f32 * (half_fov * dist / half_h - 1.0)).max(dist * FEET_PER_METRE as f32);
    let scale = back / dist;
    // Seat space turned so the way to the window is the camera's.
    let look = |f: Vec3, u: Vec3| {
        let r = f.cross(u).normalize_or(Vec3::X);
        Quat::from_mat3(&glam::Mat3::from_cols(r, r.cross(f), -f))
    };
    let turn = (look(fwd, up) * look(centre / dist, Vec3::Y).inverse()).normalize();
    let seat = at - fwd * back;
    let ahead = turn * Vec3::NEG_Z;
    let mut views = [(Vec3::ZERO, Vec3::NEG_Z, Mat4::IDENTITY, Mat4::IDENTITY); 2];
    let mut uncut = [Mat4::IDENTITY; 2];
    for i in 0..2 {
        let ep = &eyes[i];
        let (pos, quat) = tracking_pose_to_scene_feet(
            seat.as_dvec3().to_array(),
            [turn.x as f64, turn.y as f64, turn.z as f64, turn.w as f64],
            cal,
            scale as f64,
            [ep.pos_m[0] as f64, ep.pos_m[1] as f64, ep.pos_m[2] as f64],
            [ep.quat[0] as f64, ep.quat[1] as f64, ep.quat[2] as f64, ep.quat[3] as f64],
        );
        let p = Vec3::new(pos[0] as f32, pos[1] as f32, pos[2] as f32);
        if (p - at).dot(ahead) > -1e-3 {
            return None;
        }
        let eq = Quat::from_xyzw(quat[0] as f32, quat[1] as f32, quat[2] as f32, quat[3] as f32).normalize();
        let f = (eq * Vec3::NEG_Z).normalize_or(Vec3::NEG_Z);
        let view = look_to_rh(p, f, (eq * Vec3::Y).normalize_or(Vec3::Y));
        let proj = asymmetric_perspective_rh(ep.fov, XR_NEAR_FT * scale / FEET_PER_METRE as f32, far.max(back * 4.0));
        views[i] = (p, f, view, cut_at(proj, view, at, ahead));
        uncut[i] = proj;
    }
    Some((views, uncut))
}

/// `proj` with its near plane moved onto the plane through `point` facing `normal` (scene), seen by `view`: what lies
/// before the plane is not drawn (Lengyel's oblique near plane, depth 0 to 1).
fn cut_at(proj: Mat4, view: Mat4, point: Vec3, normal: Vec3) -> Mat4 {
    let n = view.transform_vector3(normal);
    let p = view.transform_point3(point);
    let clip = glam::Vec4::new(n.x, n.y, n.z, -n.dot(p));
    let q = proj.inverse() * glam::Vec4::new(clip.x.signum(), clip.y.signum(), 1.0, 1.0);
    let c = clip * (1.0 / clip.dot(q));
    let mut out = proj;
    out.x_axis.z = c.x;
    out.y_axis.z = c.y;
    out.z_axis.z = c.z;
    out.w_axis.z = c.w;
    out
}

impl Renderer {
    /// Whether an XR session (OpenXR or Mock) is currently active.
    pub fn xr_active(&self) -> bool {
        self.xr.is_some()
    }

    /// Whether this renderer was initialized with the OpenXR Vulkan bridge (can enter OpenXR without recreating).
    pub fn has_openxr_bridge(&self) -> bool {
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
        {
            self.xr_bridge.is_some()
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "android")))]
        {
            false
        }
    }

    /// Whether the active XR session is the cross-platform mock backend.
    pub fn xr_is_mock(&self) -> bool {
        self.xr.as_ref().is_some_and(XrSession::is_mock)
    }

    /// Whether a headset's runtime paces the frames (`xrWaitFrame`), not the window's display: an OpenXR session. The
    /// mock headset has no clock of its own and keeps the window's.
    pub fn headset_paced(&self) -> bool {
        self.xr.as_ref().is_some_and(|x| !x.is_mock())
    }

    /// Active XR eye texture resolution `[w, h]`.
    pub fn xr_eye_size(&self) -> Option<[u32; 2]> {
        self.xr.as_ref().map(XrSession::eye_size)
    }

    /// Opens an OpenXR session on this renderer (requires `RenderOptions::xr == XrMode::OpenXr`).
    pub fn enter_openxr(&mut self, render_scale: f64) -> Result<(), String> {
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
        {
            let Some(bridge) = self.xr_bridge.as_ref() else {
                return Err("needs_xr_device".into());
            };
            // Use 1 sample by default when format doesn't advertise 4x MSAA, else 4x MSAA for crisp VR edges.
            let samples = self.xr_msaa_samples(wgpu::TextureFormat::Rgba8UnormSrgb);
            let host = crate::xr::openxr_backend::OpenXrHost::new(&self.device, bridge, render_scale, samples)?;
            let fmt = host.format();
            let smp = host.samples();
            self.xr_overlay = Some(VrOverlayPass::new(&self.device, fmt, smp, self.config.format));
            self.xr = Some(XrSession::OpenXr(Box::new(host)));
            // `xrWaitFrame` paces the loop from here: the window stops waiting for its display.
            self.present_as_asked();
            Ok(())
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "android")))]
        {
            let _ = render_scale;
            Err("OpenXR is not supported on this platform".into())
        }
    }

    /// Opens the cross-platform simulated stereo XR backend (`--vr-mock`) on any renderer.
    pub fn enter_mock_xr(&mut self, render_scale: f64) {
        let fmt = self.config.format;
        let samples = self.xr_msaa_samples(fmt);
        let host = crate::xr::mock_backend::MockXrHost::new(&self.device, fmt, render_scale, samples);
        self.xr_overlay = Some(VrOverlayPass::new(&self.device, host.format(), host.samples(), self.config.format));
        self.xr = Some(XrSession::Mock(host));
    }

    /// Leaves the active XR session and returns to flat desktop rendering.
    pub fn leave_xr(&mut self) {
        self.wait_idle();
        self.xr = None;
        self.xr_overlay = None;
        // The window's display paces the frames again, with V-sync as asked.
        self.present_as_asked();
    }

    /// Begins an XR frame (polls OpenXR events, waits for frame timing, locates eyes & hands).
    pub fn xr_begin_frame(&mut self, cal: Calibration) -> Option<XrFrameState> {
        self.xr.as_mut().map(|xr| xr.begin_frame(cal))
    }

    /// Sends a haptic vibration pulse to a VR controller.
    pub fn xr_apply_haptic(&mut self, h: XrHaptic) {
        if let Some(xr) = self.xr.as_mut() {
            xr.apply_haptic(h);
        }
    }

    /// Updates the simulated head pose in `--vr-mock` mode.
    pub fn xr_set_mock_pose(&mut self, pos_m: [f32; 3], yaw: f32, pitch: f32) {
        if let Some(xr) = self.xr.as_mut() {
            xr.set_mock_pose(pos_m, yaw, pitch);
        }
    }

    /// Holds the simulated right hand's trigger in `--vr-mock` (the right mouse button).
    pub fn xr_set_mock_trigger(&mut self, pressed: bool) {
        if let Some(xr) = self.xr.as_mut() {
            xr.set_mock_trigger(pressed);
        }
    }

    /// The menus' picture for the headset's pane (OMC's own, docs/VR.md "The menus' pane"), drawn as `render` draws it on
    /// the window but into the pane's two pictures: `layer`'s sprites under the world (the screen) into the one, those
    /// over it and the HUD with the panels' egui pass (`run_ui`) into the other, which `render_xr` hangs round the
    /// previews it sees through the pane. Nothing outside a headset.
    pub fn draw_menu_pane(&mut self, layer: &crate::sprites::Layer2d, hud: &Hud) {
        self.draw_pane_pictures(Some(layer), hud);
    }

    /// The panels alone for the headset's pane in a race (the pause menu, Options: OMC's own, docs/VR.md "The menus'
    /// pane"): the HUD with the panels' egui pass, over nothing, which `render_xr` hangs over the race.
    pub fn draw_panels_pane(&mut self, hud: &Hud) {
        self.draw_pane_pictures(None, hud);
    }

    fn draw_pane_pictures(&mut self, layer: Option<&crate::sprites::Layer2d>, hud: &Hud) {
        let size = [self.config.width.max(1), self.config.height.max(1)];
        let (format, gamma) = (self.config.format, gamma_format(self.config.format));
        let Some(ov) = self.xr_overlay.as_mut() else { return };
        let t = ov.pane_targets(&self.device, size, format, gamma);
        let (under_view, over_view, over_gamma) = (t.under.clone(), t.over.clone(), t.over_gamma.clone());
        let sprites = layer.map(|l| (l.clear, self.sprites.prepare(&self.device, &self.queue, l, size)));
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("vr pane") });
        let pass = |encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, clear: wgpu::Color| {
            encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("vr pane"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime()
        };
        match &sprites {
            Some((clear, (under, over))) => {
                let [r, g, b] = clear.map(|v| srgb_to_linear(v as f32 / 255.0) as f64);
                {
                    let mut p = pass(&mut encoder, &under_view, wgpu::Color { r, g, b, a: 1.0 });
                    self.sprites.draw(&mut p, under, size);
                }
                let mut p = pass(&mut encoder, &over_view, wgpu::Color::TRANSPARENT);
                self.sprites.draw(&mut p, over, size);
            }
            None => drop(pass(&mut encoder, &over_view, wgpu::Color::TRANSPARENT)),
        }
        let (prims, screen) = self.hud.prepare(&self.device, &self.queue, &mut encoder, hud, size, self.scale);
        {
            let mut p = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("vr pane hud"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &over_gamma,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.hud.draw(&mut p, &prims, &screen);
        }
        crate::queue_gate::submit(&self.queue, std::iter::once(encoder.finish()));
    }

    /// Uploads the 4 stock 2D cockpit pictures (`front, right, back, left`) for the stock-panels VR cab.
    pub fn xr_set_stock_panels(&mut self, art: &StockPanelsArt) {
        let Some(ov) = self.xr_overlay.as_mut() else { return };
        let mut boards = Vec::new();
        for (i, panel) in art.panels.iter().enumerate() {
            if let Some((w, h, rgba)) = panel {
                boards.push(XrBoard {
                    id: STOCK_PANEL_IDS[i],
                    place_m: [0.0; 3],
                    size_m: [1.0, 1.0],
                    face_origin: false,
                    width: *w,
                    height: *h,
                    version: 1,
                    rgba: Some(rgba.as_slice()),
                    uv: [0.0, 0.0, 1.0, 1.0],
                });
            }
        }
        ov.sync_boards(&self.device, &self.queue, &boards);
    }

    fn xr_msaa_samples(&self, format: wgpu::TextureFormat) -> u32 {
        let ok = self
            .sample_counts
            .iter()
            .any(|(f, flags)| *f == format && flags.sample_count_supported(4));
        if ok { 4 } else { 1 }
    }

    /// Renders one stereo VR frame into both headset eyes and blits a companion view to the desktop window.
    pub fn render_xr(&mut self, f: &FrameInput, xr_in: &XrRenderInput) -> FrameStats {
        let started = Instant::now();
        self.drop_track_for_other_picture();
        let mut stats = FrameStats::default();
        if self.xr.is_none() {
            stats.skipped = true;
            return stats;
        }
        let eye_format = self.xr.as_ref().unwrap().eye_format();
        let eye_samples = self.xr.as_ref().unwrap().eye_samples();
        let eye_size = self.xr.as_ref().unwrap().eye_size();
        let is_mock = self.xr.as_ref().unwrap().is_mock();

        // The headset's images for this frame, before any of the frame's work is recorded: a frame the runtime has not
        // begun, or does not ask to be drawn, is ended with nothing in it, and none of the frame's state moves on (the
        // shadows' kept patches, the sky's pictures).
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
        if let Some(XrSession::OpenXr(oxr)) = self.xr.as_mut() {
            if !oxr.acquire() {
                oxr.end_frame(false);
                stats.skipped = true;
                return stats;
            }
        }

        // Ensure overlay pass matches active XR eye format & samples.
        if self.xr_overlay.as_ref().is_none_or(|o| !o.matches(eye_format, eye_samples)) {
            self.xr_overlay = Some(VrOverlayPass::new(&self.device, eye_format, eye_samples, self.config.format));
        }
        if let Some(ov) = self.xr_overlay.as_mut() {
            ov.sync_boards(&self.device, &self.queue, xr_in.boards);
        }

        // Compute both eyes' rigid scene-feet poses and asymmetric projections.
        let far = (f.draw_distance_ft * 1.5).max(1000.0);
        let mut stage_mats = [(Vec3::ZERO, Vec3::NEG_Z, Mat4::IDENTITY, Mat4::IDENTITY); 2];
        for i in 0..2 {
            let ep = &xr_in.eyes[i];
            let (pos_ft, quat) = tracking_pose_to_scene_feet(
                xr_in.seat_pos_scene,
                xr_in.seat_quat,
                xr_in.calibration,
                FEET_PER_METRE,
                [ep.pos_m[0] as f64, ep.pos_m[1] as f64, ep.pos_m[2] as f64],
                [ep.quat[0] as f64, ep.quat[1] as f64, ep.quat[2] as f64, ep.quat[3] as f64],
            );
            let p = Vec3::new(pos_ft[0] as f32, pos_ft[1] as f32, pos_ft[2] as f32);
            let q = Quat::from_xyzw(quat[0] as f32, quat[1] as f32, quat[2] as f32, quat[3] as f32).normalize();
            let fwd = (q * Vec3::NEG_Z).normalize_or(Vec3::NEG_Z);
            let up = (q * Vec3::Y).normalize_or(Vec3::Y);
            let view = look_to_rh(p, fwd, up);
            let proj = asymmetric_perspective_rh(ep.fov, XR_NEAR_FT, far);
            stage_mats[i] = (p, fwd, view, proj);
        }
        // The menus' pane's truck previews: the world through each window (`window_eyes`), the first window's eyes the
        // frame's.
        let windows: Vec<([EyeView; 2], [Mat4; 2], [Vec3; 4])> = match (xr_in.pane, self.track.is_some()) {
            (Some(pane), true) => pane.windows.iter().filter_map(|w| window_eyes(pane, w, xr_in.calibration, &xr_in.eyes, far).map(|(v, u)| (v, u, pane.corners(w.rect)))).collect(),
            _ => Vec::new(),
        };
        let eye_mats = windows.first().map_or(stage_mats, |w| w.0);

        // Cyclops mid-eye for shared per-frame work (shadows, atmosphere fog slices, water, lods, lamps).
        let c = &f.camera;
        let eye = (eye_mats[0].0 + eye_mats[1].0) * 0.5;
        let fwd = (eye_mats[0].1 + eye_mats[1].1).normalize_or(Vec3::NEG_Z);
        let cyclops_view = eye_mats[0].2;
        let cyclops_proj = windows.first().map_or(eye_mats[0].3, |w| w.1[0]);

        // Shared per-frame updates when a track is loaded and not in idle stage, or seen through the pane's windows.
        let draw_track = self.track.is_some() && (!xr_in.idle_stage || !windows.is_empty());
        // What only a race has: its lamps, effects, particles and weather.
        let racing = draw_track && !xr_in.idle_stage;
        let under_fog = if draw_track {
            match self.track.as_mut().and_then(|t| t.water.as_mut()) {
                Some(w) => {
                    w.mirror_matrix(&self.queue, None);
                    w.frame(&self.queue, f);
                    w.under_fog(f.light.weather)
                }
                None => None,
            }
        } else {
            None
        };
        let fog = under_fog.unwrap_or(f.fog);
        let fog_c = fog.color.map(srgb_to_linear);
        let (mut lamp_red, mut lamp_green) = ([1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0]);
        let mut copies = [[0.0f32; 4]; 9];
        copies[0][3] = 1.0;
        let mut instance_count = 1u32;
        let mut sun = [0.0, 1.0, 0.0];

        if draw_track {
            if let Some(fv) = self.track.as_mut().and_then(|t| t.fog_volumes.as_mut()) {
                fv.frame(&self.queue, c.position, f.time_s, f.light.weather, f.draw_distance_ft as f64);
            }
            if let Some(fo) = self.track.as_mut().and_then(|t| t.forest.as_mut()) {
                fo.frame(&self.queue, eye.to_array(), self.forest_model_ft);
            }
            if let Some(v) = self.track.as_mut().and_then(|t| t.vegetation.as_mut()) {
                let jumped = v.frame(&self.queue, eye.to_array());
                if !jumped.is_empty() {
                    self.shadow_frames.cascades.bump_static(Some(jumped));
                }
            }
            if let Some(t) = self.track.as_mut() {
                if let Some(sh) = t.shells.as_mut() {
                    let loose = &self.shadow_frames.loose;
                    if let Some(spheres) = sh.frame(&self.queue, &t.instances, c.position, &|slot| loose.contains_key(&slot)) {
                        self.shadow_frames.cascades.bump_static(Some(spheres));
                    }
                }
            }
            if let Some(t) = &self.track {
                if let Some(b) = &t.water_bed {
                    b.write(&self.queue, t.water.as_ref(), f.light.weather);
                }
                sun = t.sun;
                instance_count = t.instance_count;
                if let Some(cols) = t.lamp_colours {
                    let lin = |k: usize| {
                        let [r, g, b] = cols[k].map(|v| srgb_to_linear(v as f32 / 255.0));
                        [r, g, b, 1.0]
                    };
                    (lamp_red, lamp_green) = if f.start_lights_on { (lin(1), lin(0)) } else { (lin(0), lin(2)) };
                }
                if t.copies {
                    let w = t.world_ft;
                    let (kx, kz) = ((c.position[0] / w).floor(), (c.position[2] / w).floor());
                    let reach = f.draw_distance_ft as f64 + COPY_MARGIN_FT;
                    for (k, [i, j]) in WORLD_COPIES.iter().enumerate() {
                        let (x0, z0) = ((kx + *i as f64) * w, (kz + *j as f64) * w);
                        let dx = (x0 - c.position[0]).max(0.0).max(c.position[0] - (x0 + w));
                        let dz = (z0 - c.position[2]).max(0.0).max(c.position[2] - (z0 + w));
                        let shown = dx.hypot(dz) <= reach;
                        copies[k] = [x0 as f32, -z0 as f32, 0.0, shown as u32 as f32];
                    }
                }
            }
        }

        let mut light_scene = self.track.as_ref().and_then(|t| t.light_scene);
        let mut level_sun = Vec3::from(sun);
        if omc_rules::weather::sunrise(f.light.weather) && !light_scene.is_some_and(|s| s.indoor) {
            level_sun = glam::DVec3::from_array(omc_rules::lighting::morning_sun(level_sun.as_dvec3().to_array())).as_vec3();
        }
        // The realistic sky (real_sky.rs) as the desktop's frame works it out (renderer.rs `render`), for the eyes'
        // middle: its clouds marched once for both eyes, through a lens as wide as the two together (`both_eyes_fov`),
        // at the eyes' sharpness. The menus' preview windows draw no realistic sky.
        let sky_weather = crate::renderer::sky_in_weather(f.light.weather);
        if let (Some(r), true) = (self.real_sky.as_mut(), draw_track) {
            let way = omc_rules::lighting::sun_direction(f.light.weather, level_sun.as_dvec3().to_array(), false);
            level_sun = Vec3::new(way[0] as f32, way[1] as f32, way[2] as f32);
            let both = windows.is_empty();
            let (view, proj, size) = if both {
                let up_of = |m: &Mat4| Vec3::new(m.x_axis.y, m.y_axis.y, m.z_axis.y);
                let (fov, share) = crate::xr::both_eyes_fov([0, 1].map(|i| (eye_mats[i].1, up_of(&eye_mats[i].2), xr_in.eyes[i].fov)));
                let most = self.device.limits().max_texture_dimension_2d;
                let size = [0, 1].map(|k| ((eye_size[k] as f32 * share[k]).ceil() as u32).min(most));
                (look_to_rh(eye, eye_mats[0].1, up_of(&eye_mats[0].2)), asymmetric_perspective_rh(fov, XR_NEAR_FT, far), size)
            } else {
                (cyclops_view, cyclops_proj, eye_size)
            };
            let frame = crate::real_sky::SkyFrame { weather: f.light.weather, to_sun: level_sun, eye, forward: fwd, view, proj, size, time_s: f.time_s, dome_radius: 6000f32.min(far * 0.95), shown: sky_weather, night: self.visuals.night_sky };
            r.frame(&self.device, &self.queue, &frame, both);
            if let (Some(ls), Some(tones)) = (light_scene.as_mut(), r.tones()) {
                ls.tones = tones;
            }
        }
        let mut lit = match &light_scene {
            Some(ls) => crate::light_rig::frame_light(ls, self.visuals.light, level_sun, &f.light),
            None => crate::light_rig::FrameLight { to_sun: level_sun, sun_light: [f.light.sun; 3], sky: [f.light.ambient; 3], ground: [f.light.ambient; 3], shadow: 1.0 },
        };
        // The track's own light tint, as the window's (`Renderer::frame`), and Night's scenery darker
        // (`light_rig::night_scene`).
        let night = crate::light_rig::night_scene(f.light.weather);
        let light_tint = self.track.as_ref().map_or([1.0; 3], |t| t.light_tint).map(|c| c * night);
        crate::light_rig::tint_light(&mut lit, light_tint);
        let sun = lit.to_sun.to_array();
        let sky_on = self.track.as_ref().is_some_and(|t| t.sky.is_some());
        let haze = self.track.as_ref().map(|t| t.weather.atmosphere.uniform.s).filter(|s| s[0][0] > 0.5).map(|s| [s[0][1], s[1][0], s[1][1]]);
        let puddle_drop = self.track.as_ref().and_then(|t| t.ground.as_ref()).map(|g| *g.clock()).filter(|c| c.puddles && c.wet > 0.0 && c.filled > 0.0).map(|c| (1.0 - c.filled) * omc_rules::water::PUDDLE_FILL_DROP_FT);
        if draw_track {
            if let Some(w) = self.track.as_mut().and_then(|t| t.water.as_mut()) {
                w.light(&self.queue, f.light.weather, &lit, self.visuals.light, f.light.ambient, f.light.flash, sky_on, fog_c);
                w.prepare(&self.device, &self.queue, f, &lit, self.visuals.light, &fog, haze, puddle_drop, eye_size[1] as f32, self.timer.as_ref());
            }
        }
        let gloss = light_scene.as_ref().map(|ls| crate::light_rig::gloss_light(ls, &lit, f.light.weather));
        // Headset has no lens bloom pass, so materials always apply their own tone curve when Natural light is on.
        let curve = self.visuals.light as u32 as f32;
        let gantry = match self.track.as_ref().filter(|t| draw_track && !t.gantry.is_empty()) {
            Some(t) => {
                let drawn: Vec<[f32; 2]> = copies.iter().filter(|c| c[3] > 0.5).map(|c| [c[0], c[1]]).collect();
                let look = omc_rules::weather::weather_look(f.light.weather);
                crate::start_lamps::frame(&t.gantry, eye, f.start_lights_on, look.light, look.headlights, if drawn.is_empty() { &[[0.0, 0.0]] } else { &drawn })
            }
            None => Default::default(),
        };
        let track_lights = match self.track.as_ref().filter(|t| draw_track && !t.track_lights.is_empty()) {
            Some(t) => omc_rules::track_lights::lights_frame(&t.track_lights, c.position, c.forward, omc_rules::weather::weather_look(f.light.weather).headlights, self.visuals.on.lamps, t.world_ft),
            None => Default::default(),
        };
        let lighting = self.visuals.lighting;
        // XR uses the non-mapped pool path; share the desktop fallback and effect controls.
        let pools: Vec<PoolLight> = f.race.pools.iter().copied()
            .filter_map(|p| configured_headlight_pool(p, false, lighting))
            .chain(f.race.spark_pool)
            .chain(f.race.beacon_pools.iter().copied().filter_map(|p| configured_beacon_pool(p, lighting)))
            .chain(gantry.light).chain(crate::track_lights::pools(&track_lights)).chain(f.race.rear_pools.iter().copied()).map(|p| PoolLight { intensity: p.intensity * night, ..p }).collect();
        let pool_u = pool_uniform(if self.visuals.pools { &pools } else { &[] }, self.visuals.pools && f.race.ground_lit, crate::light_rig::model_glow(self.visuals.night_glow));

        let mut base_u = ViewUniform {
            view_proj: (cyclops_proj * cyclops_view).to_cols_array(),
            eye: [eye.x, eye.y, eye.z, 0.0],
            forward: [fwd.x, fwd.y, fwd.z, 0.0],
            fog_color: [fog_c[0], fog_c[1], fog_c[2], 1.0],
            fog: [fog.near, fog.far, 1.0, 0.0],
            lamp_red,
            lamp_green,
            sun: [sun[0], sun[1], sun[2], f.light.sun],
            light: [f.light.ambient, 0.0, instance_count as f32, if omc_rules::weather::weather_look(f.light.weather).headlights { 1.0 } else { omc_rules::lightning::weather_light(f.light.weather, f.light.flash as f64).2 as f32 }],
            copies,
            shadow: ShadowUniform::default(),
            sun_light: [lit.sun_light[0], lit.sun_light[1], lit.sun_light[2], curve],
            sky_light: [lit.sky[0], lit.sky[1], lit.sky[2], 0.0],
            ground_light: [lit.ground[0], lit.ground[1], lit.ground[2], 0.0],
            gloss_zenith: gloss.map(|g| g.zenith).unwrap_or_default(),
            gloss_horizon: gloss.map(|g| g.horizon).unwrap_or_default(),
            gloss_ground: gloss.map(|g| g.ground).unwrap_or_default(),
            gloss_sun: gloss.map(|g| g.sun).unwrap_or_default(),
            pool_at: pool_u.0,
            pool_way: pool_u.1,
            pool_cone: pool_u.2,
            pool_beacon_up: beacon_up_uniform(&pools),
            pool_colour: pool_u.3,
            pools: pool_u.4,
            gantry_face: gantry.faces,
            gantry_lit: gantry.lit,
            gantry_bars: gantry.bars,
            gantry_bar_count: [gantry.bar_count as f32, 0.0, 0.0, 0.0],
            backdrop: {
                let (tint, saturation) = crate::light_rig::backdrop_look(f.light.weather);
                [tint[0], tint[1], tint[2], saturation]
            },
            tint: [light_tint[0], light_tint[1], light_tint[2], 0.0],
            // The headset traces no rays (renderer.rs `traces`).
            rt: [0.0; 4],
            pool_owner: [[0.0; 4]; POOL_LIGHTS],
            lamps_air: [0.0; 4],
            pbr: omc_rules::materials::weather_pbr_params(
                f.light.weather,
                self.track.as_ref().and_then(|t| t.light_scene).is_some_and(|l| l.indoor),
                self.visuals.pbr_relief_percent,
            ),
            // Desktop-only precision path; each XR eye retains its own native world projection.
            cab_relative: [[0.0; 16]; 5],
            cab_clip: [[0.0; 16]; 5],
            cab_enabled: [0.0; 4],
            cycles: self.track.as_ref().map_or([[0.0; 4]; 8], |t| cycle_frames(&t.cycles, f.time_s)),
            snow: prop_snow_uniform(self.track.as_ref().and_then(|t| t.ground.as_ref())),
        };

        // Weather & ground updates once from the cyclops mid-eye (docs/VR.md "The ground's points, and the fog").
        if draw_track {
            if let Some(t) = self.track.as_mut() {
                let tw = &mut t.weather;
                let dt = tw.last_time.map(|l| (f.time_s - l).clamp(0.0, 0.25) as f32).unwrap_or(0.0);
                tw.last_time = Some(f.time_s);
                let under = t.water.as_ref().is_some_and(|w| w.eye_under());
                tw.atmosphere.frame(&crate::atmosphere::AtmosFrame {
                    weather: if under { -1 } else { f.light.weather },
                    fog_color: fog_c,
                    flash: f.light.flash,
                    to_sun: lit.to_sun,
                    draw_distance_ft: f.draw_distance_ft,
                    backdrop: f.backdrops && crate::renderer::sky_in_weather(f.light.weather) && !t.backdrops.is_empty(),
                    eye,
                    proj: cyclops_proj,
                    view: cyclops_view,
                    size: eye_size,
                    time_s: f.time_s,
                    encoded: eye_format.is_srgb(),
                });
                tw.atmosphere.write(&self.queue);
                if let Some(p) = tw.precipitation.as_mut() {
                    p.set_floor(t.water.as_ref().and_then(|w| w.level_now()));
                    let frame = crate::precipitation::PrecipFrame { weather: f.light.weather, dt, eye, flash: f.light.flash, view_height: eye_size[1] as f32, focal: cyclops_proj.y_axis.y, hdr: false };
                    p.frame(&self.device, &self.queue, &frame);
                }
                if let Some(fl) = tw.flare.as_mut() {
                    // Sun disc in stereo; 2D flat lens flare overlay is disabled in headset.
                    fl.hide();
                }
                let sky_shown = crate::renderer::sky_in_weather(f.light.weather);
                if let Some(g) = t.ground.as_mut() {
                    let frame = crate::ground::GroundFrame {
                        eye_game: c.position,
                        copies,
                        draw_distance_ft: f.draw_distance_ft as f64,
                        time_s: f.time_s,
                        weather: f.light.weather,
                        flash: f.light.flash,
                        to_sun: lit.to_sun.to_array(),
                        fog: fog_c,
                        sky_shown: sky_shown && t.sky.is_some(),
                    };
                    g.frame(&self.queue, &frame);
                    if self.visuals.light {
                        g.contact(&self.queue, f.race.contact, lit.shadow);
                    }
                }
            }
        }

        // Keyframes, moved objects, trucks, CP4 3D cockpit, helicopters.
        let keyframes_moved = if draw_track {
            self.track.as_mut().and_then(|t| t.keyframed.as_mut()).is_some_and(|k| k.frame(&self.queue))
        } else {
            false
        };
        let mut truck_draws: Vec<(&Draw, u32)> = Vec::new();
        let mut ghost_draws: Vec<(&Draw, u32)> = Vec::new();
        let mut ribbon_draws: Vec<(usize, PipeKey, u32, u32, u32)> = Vec::new();
        let mut ribbon_verts: Vec<Vertex> = Vec::new();
        let mut dented_bodies: Vec<(u32, usize, usize)> = Vec::new();
        let mut movers: Vec<Caster> = Vec::new();
        let mut truck_slots: Vec<u32> = Vec::new();
        let mut loose_now: Vec<(u32, usize)> = Vec::new();
        let mut cast_moved = keyframes_moved;
        let mut bodies: Vec<Option<Mat4>> = vec![None; f.trucks.len()];
        let mut cockpit_draws: Vec<(&Draw, u32)> = Vec::new();
        // The sphere round the 3D cockpit drawn with cockpit shadows, scene feet (`shadows::cab_fit`).
        let mut cab_sphere: Option<(Vec3, f32)> = None;

        // What the simulation moves is in every eye's picture from the frame it first moves (occlusion.rs `pin_slot`): its
        // box is where it was placed.
        if let Some(t) = self.track.as_mut().filter(|_| draw_track) {
            if let Some((o, _, _)) = t.occlusion.as_mut() {
                for slot in f.moved.iter().filter_map(|m| t.moving.slots.get(&m.sit_index)).flatten().map(|ms| ms.slot) {
                    if !self.shadow_frames.loose.contains_key(&slot) {
                        o.pin_slot(slot);
                    }
                }
                for slot in self.came_loose.drain(..) {
                    o.pin_slot(slot);
                }
            }
        }
        if draw_track {
            let frames = &mut self.shadow_frames;
            if let Some(t) = &self.track {
                let stride = std::mem::size_of::<Instance>() as u64;
                let snow_now = t.ground.as_ref().map_or(0.0, |g| g.clock().run);
                for m in f.moved {
                    let Some(slots) = t.moving.slots.get(&m.sit_index) else { continue };
                    let at = to_scene_matrix(&m.matrix, m.pos);
                    for ms in slots {
                        let model = instance_matrix(at, ms.scale, ms.facing);
                        let reach = t.object_draws.get(ms.object).map(|o| o.1).unwrap_or(0.0);
                        match frames.loose.get_mut(&ms.slot) {
                            Some(last) => {
                                if !matrices_close(&last.0, &model) {
                                    last.0 = model;
                                    cast_moved = true;
                                    if ms.snow.is_some() {
                                        self.queue.write_buffer(&t.instances, ms.slot as u64 * stride + 64, bytemuck::bytes_of(&ms.moved_info(snow_now)));
                                    }
                                }
                            }
                            None if !matrices_close(&ms.placed, &model) => {
                                let at = |m: &Mat4| {
                                    let p = m.w_axis;
                                    [p.x, p.y, p.z, reach]
                                };
                                frames.cascades.bump_static(Some(vec![at(&ms.placed), at(&model)]));
                                frames.loose.insert(ms.slot, (model, ms.object, reach));
                                self.came_loose.push(ms.slot);
                                let info = ms.moved_info(snow_now);
                                self.queue.write_buffer(&t.instances, ms.slot as u64 * stride + 64, bytemuck::bytes_of(&info));
                                cast_moved = true;
                            }
                            None => {}
                        }
                        self.queue.write_buffer(&t.instances, ms.slot as u64 * stride, bytemuck::bytes_of(&model.to_cols_array()));
                    }
                }
                let poses: Vec<TruckPose> = f.trucks.iter().map(|d| d.pose).collect();
                if poses.len() != frames.trucks.len() || poses.iter().zip(&frames.trucks).any(|(a, b)| !poses_close(a, b)) {
                    cast_moved = true;
                }
                frames.trucks = poses;
                let mut inst: Vec<Instance> = Vec::with_capacity(f.trucks.len() * TRUCK_SLOTS);
                let mut glows: Vec<(Mat4, f32, &Vec<Draw>)> = Vec::new();
                for (k_truck, d) in f.trucks.iter().take(t.truck_capacity / TRUCK_SLOTS).enumerate() {
                    let Some(model) = t.trucks.get(d.model) else { continue };
                    let (body, wheels, axles) = truck_matrices(&d.pose, &model.hubs, &model.tire_lift);
                    let look = f.race.truck_looks.get(k_truck).copied().unwrap_or_default();
                    let wheels = crate::truck::wobbled_wheels(&d.pose, &model.hubs, &model.tire_lift, look.wobble, wheels);
                    bodies[k_truck] = Some(body);
                    if f.race.inside == Some(k_truck) {
                        continue;
                    }
                    let base = inst.len() as u32;
                    movers.push(Caster { center: body.w_axis.truncate(), radius: model.radius });
                    truck_slots.push(base);
                    let near = (body.w_axis.truncate() - eye).length() < crate::truck_parts::FINE_PARTS_FT;
                    let fine = model.ribbons.filter(|_| near);
                    let shafts = fine.map(|r| crate::truck_parts::shaft_matrices(&d.pose, &model.hubs, &r).map(|m| body * m)).unwrap_or([body; 2]);
                    let shine = |k: usize| match k {
                        0 => crate::light_rig::GLOSS_BODY,
                        5 | 6 => crate::light_rig::GLOSS_GEAR,
                        1..=4 => crate::light_rig::GLOSS_TIRE,
                        _ => 0.0,
                    };
                    for (k, m) in std::iter::once(body).chain(wheels).chain(axles).chain(shafts).enumerate() {
                        inst.push(Instance { model: m.to_cols_array(), info: [0, 0, shine(k).to_bits(), 0] });
                    }
                    if let Some(r) = fine {
                        for k in (0..2u32).filter(|&k| !look.hidden_axles[k as usize]) {
                            truck_draws.extend(model.shaft.iter().map(|dr| (dr, base + 7 + k)));
                        }
                        let (bars, shocks) = crate::truck_parts::ribbon_vertices(&d.pose, &model.hubs, &r, crate::truck_parts::eye_in_body(&body, eye), look.hidden_axles);
                        for ((mut verts, mat), pbr_idx) in [(bars, r.bar), (shocks, r.shock)].into_iter().zip(model.ribbon_pbr) {
                            if verts.is_empty() {
                                continue;
                            }
                            if let Some(idx) = pbr_idx {
                                verts.iter_mut().for_each(|v| v.ext = [idx, 0]);
                            }
                            let array = mat.texture.map(|t| t.array as usize + 1).unwrap_or(0);
                            let key = PipeKey { double_sided: true, pbr: pbr_idx.is_some(), ..Default::default() };
                            ribbon_draws.push((array, key, ribbon_verts.len() as u32, verts.len() as u32, base));
                            ribbon_verts.extend(verts);
                        }
                    }
                    if self.truck_parts.dented.contains_key(&k_truck) {
                        dented_bodies.push((base, k_truck, d.model));
                    }
                    truck_draws.extend(model.body.iter().map(|dr| (dr, base)));
                    glows.extend(f.race.lamp_glows.iter().filter(|g| g.truck == k_truck && g.brightness > 1.0 / 255.0).filter_map(|g| Some((body, g.brightness, model.glows.get(g.glow)?))));
                    for (k, wd) in model.wheels.iter().enumerate().filter(|(k, _)| !look.hidden_tires.get(*k).copied().unwrap_or(false)) {
                        truck_draws.extend(wd.iter().map(|dr| (dr, base + 1 + k as u32)));
                    }
                    for (k, ad) in model.axles.iter().enumerate().filter(|(k, _)| !look.hidden_axles.get(*k).copied().unwrap_or(false)) {
                        truck_draws.extend(ad.iter().map(|dr| (dr, base + 5 + k as u32)));
                    }
                }
                for (body, brightness, draws) in glows {
                    if inst.len() >= t.truck_capacity {
                        break;
                    }
                    truck_draws.extend(draws.iter().map(|dr| (dr, inst.len() as u32)));
                    inst.push(Instance { model: body.to_cols_array(), info: [GLOW_INSTANCE, 0, 0, brightness.to_bits()] });
                }
                // The trucks' flags (truck-flags.js), in their bodies' frames.
                crate::truck_parts::draw_flags(f, &bodies, |d| t.trucks.get(d).map_or(&[][..], |m| &m.flags), t.truck_capacity, &mut inst, &mut ribbon_draws, &mut ribbon_verts);
                for lt in f.race.loose_tires {
                    let Some(model) = f.trucks.get(lt.truck).and_then(|d| t.trucks.get(d.model)) else { continue };
                    let Some(wd) = model.wheels.get(lt.wheel) else { continue };
                    if inst.len() >= t.truck_capacity {
                        break;
                    }
                    truck_draws.extend(wd.iter().map(|dr| (dr, inst.len() as u32)));
                    inst.push(Instance { model: lt.model.to_cols_array(), info: [0, 0, crate::light_rig::GLOSS_TIRE.to_bits(), 0] });
                }
                // The parts that came off destructible trucks (loose-parts.js), each as its truck's model has it, or from its own
                // vertices when it was dented. Like the loose wheels they are in no sun shadow map.
                self.truck_parts.loose_now.clear();
                for lp in f.race.loose_parts {
                    let Some((_, draws)) = t.trucks.get(lp.model).and_then(|m| m.parts.get(lp.part)) else { continue };
                    // Never on a body's place, which the truck reflections go by.
                    if inst.len() % TRUCK_SLOTS == 0 {
                        inst.push(Instance { model: Mat4::ZERO.to_cols_array(), info: [0; 4] });
                    }
                    if inst.len() >= t.truck_capacity {
                        break;
                    }
                    if self.truck_parts.loose.contains_key(&lp.id) {
                        self.truck_parts.loose_now.push((inst.len() as u32, lp.id, lp.model, lp.part));
                    } else {
                        truck_draws.extend(draws.iter().map(|dr| (dr, inst.len() as u32)));
                    }
                    inst.push(Instance { model: lp.matrix.to_cols_array(), info: [0, 0, crate::light_rig::GLOSS_BODY.to_bits(), 0] });
                }
                if !f.race.ghosts.is_empty() && self.extension.as_ref().and_then(|e| e.ghost_pipeline(false)).is_some() {
                    for g in f.race.ghosts {
                        if let Some(model) = t.trucks.get(g.model).filter(|_| inst.len() + 7 <= t.truck_capacity) {
                            let (body, wheels, axles) = truck_matrices(&g.pose, &model.hubs, &model.tire_lift);
                            let base = inst.len() as u32;
                            let shine = [crate::light_rig::GLOSS_BODY, crate::light_rig::GLOSS_TIRE, crate::light_rig::GLOSS_TIRE, crate::light_rig::GLOSS_TIRE, crate::light_rig::GLOSS_TIRE, crate::light_rig::GLOSS_GEAR, crate::light_rig::GLOSS_GEAR];
                            for (k, m) in std::iter::once(body).chain(wheels).chain(axles).enumerate() {
                                inst.push(Instance { model: m.to_cols_array(), info: [0, 0, shine[k].to_bits(), 0] });
                            }
                            ghost_draws.extend(model.body.iter().map(|dr| (dr, base)));
                            for (k, wd) in model.wheels.iter().enumerate() {
                                ghost_draws.extend(wd.iter().map(|dr| (dr, base + 1 + k as u32)));
                            }
                            for (k, ad) in model.axles.iter().enumerate() {
                                ghost_draws.extend(ad.iter().map(|dr| (dr, base + 5 + k as u32)));
                            }
                        }
                    }
                }
                if let Some((cd, lc, Some(body))) = f.race.cockpit.and_then(|cd| Some((cd, t.cockpits.get(cd.cockpit)?, bodies.get(cd.truck).copied().flatten()))) {
                    fn add<'d>(m: Mat4, draws: &'d [Draw], inst: &mut Vec<Instance>) -> (u32, &'d [Draw]) {
                        let slot = inst.len() as u32;
                        inst.push(Instance { model: m.to_cols_array(), info: [2, 0, 0, 0] });
                        (slot, draws)
                    }
                    cab_sphere = cd.sun_shadows.then(|| (body.transform_point3(lc.bound.0), lc.bound.1 * body.x_axis.truncate().length()));
                    let mut placed: Vec<(u32, &[Draw])> = vec![add(body, if cd.instruments_on { &lc.lit_cab } else { &lc.cab }, &mut inst)];
                    // The selected PRN123 row (1..6) in the cab's unused y word, as the window's (`Renderer::frame`).
                    inst[placed[0].0 as usize].info[1] = cd.gear_lamp.filter(|&k| k < 6).map_or(0, |k| k as u32 + 1);
                    for (k, part) in lc.parts.iter().enumerate() {
                        if let Some((draws, pivot)) = part {
                            let (axis, angle) = cd.turns[k];
                            let turn = Quat::from_axis_angle(Vec3::from(axis).normalize_or(Vec3::Y), angle);
                            let draws = if cd.instruments_on { lc.lit_parts.get(k).and_then(|m| m.as_ref()).unwrap_or(draws) } else { draws };
                            placed.push(add(body * Mat4::from_rotation_translation(turn, *pivot), draws, &mut inst));
                        }
                    }
                    let cab_slot = placed[0].0;
                    if let Some(lamp) = cd.gear_lamp.and_then(|k| lc.gear_lamps.get(k)) {
                        placed.push((cab_slot, lamp));
                    }
                    if cd.shift_light {
                        placed.push(add(body, &lc.shift_light, &mut inst));
                    }
                    for (slot, draws) in placed {
                        cockpit_draws.extend(draws.iter().map(|dr| (dr, slot)));
                    }
                }
                if let Some(lh) = &t.heli {
                    for h in lh.flights.iter().flatten().filter(|h| !(h.teryl && lh.teryl.is_some()) && !lh.airframe.is_empty()) {
                        if inst.len() + 5 > t.truck_capacity {
                            break;
                        }
                        let root = crate::heli::root_matrix(h);
                        let mut parts = vec![(root, &lh.airframe)];
                        for r in crate::heli::ROTORS.iter().filter(|_| !lh.blades.is_empty()) {
                            let (blades, disc) = crate::heli::rotor_matrices(root, r, lh.clock);
                            parts.extend([(blades, &lh.blades), (disc, &lh.disc)]);
                        }
                        for (m, draws) in parts {
                            truck_draws.extend(draws.iter().map(|dr| (dr, inst.len() as u32)));
                            inst.push(Instance { model: m.to_cols_array(), info: [0; 4] });
                        }
                    }
                }
                if !inst.is_empty() {
                    self.queue.write_buffer(&t.truck_instances, 0, bytemuck::cast_slice(&inst[..inst.len().min(t.truck_capacity)]));
                }
                self.truck_parts.write_ribbons(&self.device, &self.queue, &ribbon_verts);
                let offset = [copies[0][0], copies[0][1]];
                for (&slot, (m, object, reach)) in &frames.loose {
                    movers.push(Caster { center: m.w_axis.truncate() + Vec3::new(offset[0], 0.0, offset[1]), radius: *reach });
                    loose_now.push((slot, *object));
                }
                if offset != frames.offset {
                    frames.offset = offset;
                    frames.cascades.bump_static(None);
                }
                if let Some((_, ub)) = &t.sky {
                    let radius = 6000f32.min(far * 0.95);
                    self.queue.write_buffer(ub, 0, bytemuck::bytes_of(&radius));
                }
            }
        }
        truck_draws.sort_by_key(|(dr, _)| (dr.key, dr.array));
        cockpit_draws.sort_by_key(|(dr, _)| (dr.key, dr.array));

        // Lamps vertex upload (aimed at cyclops mid-eye).
        let (mut beam_verts, mut lens_verts) = (Vec::new(), Vec::new());
        let (mut beam_runs, mut lens_runs) = (Vec::new(), Vec::new());
        let mut shaft_verts: Vec<crate::glow::ShaftVertex> = Vec::new();
        if draw_track {
            if let Some(t) = &self.track {
                let right = Vec3::new(cyclops_view.x_axis.x, cyclops_view.y_axis.x, cyclops_view.z_axis.x);
                let up_axis = Vec3::new(cyclops_view.x_axis.y, cyclops_view.y_axis.y, cyclops_view.z_axis.y);
                let scene_local = |p: [f32; 3]| Vec3::new(p[0], p[1], -p[2]);
                for l in f.race.lamps {
                    if l.on.is_none() && f.race.inside == Some(l.truck) {
                        continue;
                    }
                    let (Some(Some(body)), Some(d)) = (bodies.get(l.truck), f.trucks.get(l.truck)) else { continue };
                    let body = l.on.as_ref().unwrap_or(body);
                    let Some(lamp) = t.trucks.get(d.model).and_then(|m| m.lamps.get(l.lamp)) else { continue };
                    if let (Some((at, dir, intensity)), Some(beam)) = (l.beam, lamp.beam) {
                        let (length_scale, beam_alpha) = lamp_beam_adjustment(l.roof, lighting);
                        if l.rich {
                            let beam = crate::scene::Beam { rim: beam.base + (beam.rim - beam.base).max(0.0) * 1.5, ..beam };
                            let beam = visible_headlight_beam(beam, length_scale);
                            shaft_verts.extend(crate::glow::shaft(body, scene_local(at), scene_local(dir), &beam, eye, l.tone.map(|c| c * intensity * beam_alpha * non_rt_beam_brightness(l.roof, lighting))).into_iter().map(|mut v| {
                                v.shape[3] += 2.0;
                                v
                            }));
                        } else if let Some(fuzz) = beam.fuzz {
                            let beam = visible_headlight_beam(beam, length_scale);
                            let verts = crate::glow::beam_cone(body, scene_local(at), scene_local(dir), &beam, intensity * beam_alpha * non_rt_beam_brightness(l.roof, lighting));
                            crate::glow::push_run(&mut beam_runs, &mut beam_verts, fuzz.array as usize + 1, &verts);
                        }
                    }
                    let Some(lens) = l.lens.filter(|_| lamp.radius > 0.0) else { continue };
                    crate::glow::append_vehicle_lens(&mut lens_runs, &mut lens_verts, body,
                        scene_local(lens.at), scene_local(lens.aim), eye, right, up_axis, lamp,
                        lens.strength, l.tone, l.beacon, lens.mirror, l.rich);
                }
                for g in &gantry.glows {
                    let quad = crate::glow::lens_quad(Vec3::from(g.centre), g.half, right, up_axis, g.glow, 0, crate::glow::LensKind::Soft(g.tone));
                    crate::glow::push_run(&mut lens_runs, &mut lens_verts, 0, &quad);
                }
                crate::track_lights::append(&track_lights, eye, false, &mut beam_runs, &mut beam_verts, &mut shaft_verts);
            }
        }
        if !shaft_verts.is_empty() {
            let bytes: &[u8] = bytemuck::cast_slice(&shaft_verts);
            if self.shafts.as_ref().is_none_or(|g| g.1 < bytes.len() as u64) {
                let size = (bytes.len() as u64).next_power_of_two().max(64 * 1024);
                let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("lamp shafts"), size, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                self.shafts = Some((buf, size));
            }
            if let Some((buf, _)) = &self.shafts {
                self.queue.write_buffer(buf, 0, bytes);
            }
        }
        let shaft_count = if self.shafts.is_some() { shaft_verts.len() as u32 } else { 0 };
        for r in &mut lens_runs {
            r.first += beam_verts.len() as u32;
        }
        let mut glow_verts = beam_verts;
        glow_verts.append(&mut lens_verts);
        if !glow_verts.is_empty() {
            let bytes: &[u8] = bytemuck::cast_slice(&glow_verts);
            if self.glow.as_ref().is_none_or(|g| g.1 < bytes.len() as u64) {
                let size = (bytes.len() as u64).next_power_of_two().max(64 * 1024);
                let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("lamps"), size, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                self.glow = Some((buf, size));
            }
            if let Some((buf, _)) = &self.glow {
                self.queue.write_buffer(buf, 0, bytes);
            }
        }
        let main_glow: Vec<crate::glow::GlowRun> = beam_runs.iter().chain(&lens_runs).copied().collect();

        // Prepare one command encoder for shadows, atmosphere, both eyes, swapchain copy, and desktop mirror.
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("xr frame") });
        if draw_track {
            if let Some(k) = self.track.as_ref().and_then(|t| t.keyframed.as_ref()) {
                k.dispatch(&mut encoder);
            }
            if let Some(r) = self.real_sky.as_mut() {
                r.encode(&mut encoder, self.timer.as_ref());
            }
        }

        let timer = self.timer.as_ref();
        // Sun shadows once per frame from cyclops mid-eye.
        let sun_up = Vec3::from(sun).y > 0.0 && lit.shadow > 0.0;
        if let Some(t) = self.track.as_ref().filter(|t| draw_track && t.shadows.enabled && sun_up && !self.sun_shadows_held) {
            let fov = (c.fov_deg as f32).to_radians().max(90f32.to_radians());
            let aspect = eye_size[0] as f32 / eye_size[1].max(1) as f32;
            let to_sun = Vec3::from(sun);
            let frames = &mut self.shadow_frames;
            frames.cascades.moved(cast_moved);
            let plans = frames.cascades.update(eye, fov, aspect, far, -to_sun);
            base_u.shadow = frames.cascades.uniform(far, lit.shadow);
            let sh = &t.shadows;
            let turn = shadows::sun_turn(to_sun);
            let mut slots = vec![0u8; CASTER_SLOTS * CASTER_STRIDE as usize];
            for (i, cascade) in frames.cascades.cascades.iter().enumerate() {
                let Some(fit) = cascade.fit else { continue };
                for (slot, skip, offset) in [(SLOT_STATIC, 1, frames.offset), (SLOT_LOOSE, 0, frames.offset), (SLOT_TRUCKS, 0, [0.0; 2])] {
                    let cu = CasterUniform { view_proj: fit.view_proj.to_cols_array(), turn: [turn[0], turn[1], offset[0], offset[1]], mode: [skip, i as u32, if slot == SLOT_TRUCKS { shadows::MODE_TRUCK } else { 0 }, if slot == SLOT_STATIC { fit.margin().to_bits() } else { 0 }], copies: [[0.0; 4]; 9] };
                    let at = (slot + i) * CASTER_STRIDE as usize;
                    slots[at..at + std::mem::size_of::<CasterUniform>()].copy_from_slice(bytemuck::bytes_of(&cu));
                }
                if t.ground_casts {
                    let copies = shadows::ground_copies(&copies, &fit, t.world_ft as f32);
                    let cu = CasterUniform { view_proj: fit.view_proj.to_cols_array(), turn: [turn[0], turn[1], 0.0, 0.0], mode: [1, i as u32, 1, t.identity_slot], copies };
                    let at = (SLOT_GROUND + i) * CASTER_STRIDE as usize;
                    slots[at..at + std::mem::size_of::<CasterUniform>()].copy_from_slice(bytemuck::bytes_of(&cu));
                }
            }
            self.queue.write_buffer(&sh.caster_buf, 0, &slots);
            let layer = |i: usize| wgpu::TexelCopyTextureInfo { texture: &sh.map, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: i as u32 }, aspect: wgpu::TextureAspect::All };
            let kept = |i: usize| wgpu::TexelCopyTextureInfo { texture: &sh.kept, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: i as u32 }, aspect: wgpu::TextureAspect::All };
            let whole = wgpu::Extent3d { width: MAP_SIZE, height: MAP_SIZE, depth_or_array_layers: 1 };
            let depth_pass = |enc: &mut wgpu::CommandEncoder, i: usize, clear: bool| {
                enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("xr shadow cascade"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &sh.map_layers[i],
                        depth_ops: Some(wgpu::Operations { load: if clear { wgpu::LoadOp::Clear(1.0) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: timer.and_then(|t| t.begin(crate::timing::SHADOWS)),
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime()
            };
            for (i, plan) in plans.iter().enumerate().filter(|(_, p)| p.draw) {
                if plan.rebuild {
                    {
                        let mut pass = depth_pass(&mut encoder, i, true);
                        if let Some(fit) = &frames.cascades.cascades[i].fit {
                            let copies = shadows::ground_copies(&copies, fit, t.world_ft as f32);
                            sh.casters.draw(&mut pass, &self.pipelines, t, &KeptView { cascade: i, fit, offset: frames.offset, copies, eye }, &mut stats);
                        }
                        if let Some(v) = &t.vegetation {
                            let (calls, triangles) = v.draw_shadow(&mut pass, &sh.static_group, ((SLOT_STATIC + i) as u64 * CASTER_STRIDE) as u32, &t.arrays, &t.vertices, &t.indices, &frames.cascades.cast_view(i, far, to_sun));
                            stats.draw_calls += calls;
                            stats.triangles += triangles;
                        }
                    }
                    encoder.copy_texture_to_texture(layer(i), kept(i), whole);
                } else {
                    match frames.cascades.cascades[i].drawn.take() {
                        None => encoder.copy_texture_to_texture(kept(i), layer(i), whole),
                        Some(patches) if !patches.is_empty() => {
                            let mut pass = depth_pass(&mut encoder, i, false);
                            pass.set_pipeline(&self.pipelines.shadow_restore);
                            pass.set_bind_group(0, &sh.restore_group, &[(i as u64 * CASTER_STRIDE) as u32]);
                            for [x0, y0, x1, y1] in patches {
                                pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                                pass.draw(0..3, 0..1);
                                stats.draw_calls += 1;
                            }
                        }
                        Some(_) => {}
                    }
                }
                let (shown, patches) = frames.cascades.overlay(i, &movers, eye, fwd, far);
                frames.cascades.cascades[i].drawn = if shown.is_empty() { Some(Vec::new()) } else { shadows::patches_to_restore(patches) };
                if shown.is_empty() {
                    continue;
                }
                let mut pass = depth_pass(&mut encoder, i, false);
                pass.set_vertex_buffer(0, t.vertices.slice(..));
                pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
                let mut dented_casts = (0u32, 0u64);
                let mut draw = |pass: &mut wgpu::RenderPass, dr: &Draw, slot: u32| {
                    pass.set_pipeline(&self.pipelines.shadow_casters[dr.key.double_sided as usize]);
                    pass.set_bind_group(1, &t.arrays[dr.array], &[]);
                    pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, dr.base_vertex, slot..slot + 1);
                    stats.draw_calls += 1;
                    stats.triangles += (dr.index_count / 3) as u64;
                };
                let trucks_shown: Vec<u32> = shown.iter().filter_map(|&k| truck_slots.get(k).copied()).collect();
                if !trucks_shown.is_empty() {
                    pass.set_bind_group(0, &sh.truck_group, &[((SLOT_TRUCKS + i) as u64 * CASTER_STRIDE) as u32]);
                    let dented = |slot: u32| dented_bodies.iter().any(|b| b.0 == slot);
                    for (dr, slot) in &truck_draws {
                        if !dented(*slot) && trucks_shown.iter().any(|b| (*b..*b + TRUCK_SLOTS as u32).contains(slot)) {
                            draw(&mut pass, dr, *slot);
                        }
                    }
                    for &(slot, index, model) in dented_bodies.iter().filter(|b| trucks_shown.contains(&b.0)) {
                        let (Some((_, buf)), Some(m)) = (self.truck_parts.dented.get(&index), t.trucks.get(model)) else { continue };
                        pass.set_vertex_buffer(0, buf.slice(..));
                        for dr in &m.body {
                            pass.set_pipeline(&self.pipelines.shadow_casters[dr.key.double_sided as usize]);
                            pass.set_bind_group(1, &t.arrays[dr.array], &[]);
                            pass.draw_indexed(dr.first_index..dr.first_index + dr.index_count, 0, slot..slot + 1);
                            dented_casts.0 += 1;
                            dented_casts.1 += (dr.index_count / 3) as u64;
                        }
                        pass.set_vertex_buffer(0, t.vertices.slice(..));
                    }
                }
                let loose_shown: Vec<(u32, usize)> = shown.iter().filter_map(|&k| k.checked_sub(truck_slots.len()).and_then(|j| loose_now.get(j).copied())).collect();
                if !loose_shown.is_empty() {
                    pass.set_bind_group(0, &sh.static_group, &[((SLOT_LOOSE + i) as u64 * CASTER_STRIDE) as u32]);
                    for (slot, object) in loose_shown {
                        for dr in t.object_draws.get(object).map(|o| o.0.as_slice()).unwrap_or(&[]) {
                            draw(&mut pass, dr, slot);
                        }
                    }
                }
                stats.draw_calls += dented_casts.0;
                stats.triangles += dented_casts.1;
            }
        }

        // The 3D cockpit's own map, with the cascades or the rays.
        if let (Some(t), Some(sphere), true) = (self.track.as_ref(), cab_sphere, sun_up && !self.sun_shadows_held) {
            if let Some(fit) = self.draw_cab_shadow(&mut encoder, t, Vec3::from(sun), sphere, &cockpit_draws, &mut stats) {
                base_u.shadow.set_cab(&fit, t.shadows.cab_layer.unwrap_or(0));
            }
        }
        // Write both eye view uniforms into dedicated staging buffers before encoding.
        let eye_uniforms: [ViewUniform; 2] = std::array::from_fn(|i| {
            let (ep, ef, ev, eproj) = eye_mats[i];
            // Copy the full uniform before changing the eye fields; avoids a Rust
            // 1.95 disjoint-capture MIR bug on const-sized arrays in struct updates.
            let mut u = base_u;
            u.view_proj = (eproj * ev).to_cols_array();
            u.eye = [ep.x, ep.y, ep.z, 0.0];
            u.forward = [ef.x, ef.y, ef.z, 0.0];
            u
        });
        let u_size = std::mem::size_of::<ViewUniform>() as u64;
        let eye_staging: [wgpu::Buffer; 2] = std::array::from_fn(|i| {
            self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("xr eye view"),
                contents: bytemuck::bytes_of(&eye_uniforms[i]),
                usage: wgpu::BufferUsages::COPY_SRC,
            })
        });
        // Each pane window's eyes (`window_eyes`).
        let window_staging: Vec<[wgpu::Buffer; 2]> = windows
            .iter()
            .map(|(views, _, _)| {
                std::array::from_fn(|i| {
                    let (ep, ef, ev, eproj) = views[i];
                    let mut u = base_u;
                    u.view_proj = (eproj * ev).to_cols_array();
                    u.eye = [ep.x, ep.y, ep.z, 0.0];
                    u.forward = [ef.x, ef.y, ef.z, 0.0];
                    self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("xr pane window view"), contents: bytemuck::bytes_of(&u), usage: wgpu::BufferUsages::COPY_SRC })
                })
            })
            .collect();

        // Precompute modelled cab geometry once for both eyes if active.
        let modelled_cab = xr_in.cab.filter(|c| c.style == CabStyle::Model).map(|c| (build_modelled_cab(&c), c.light));
        let stock_panels = xr_in.cab.filter(|c| c.style == CabStyle::Panels).map(|c| (build_stock_panel_quads(), c.light));
        let seat_rot = Quat::from_xyzw(xr_in.seat_quat[0] as f32, xr_in.seat_quat[1] as f32, xr_in.seat_quat[2] as f32, xr_in.seat_quat[3] as f32);
        let seat_pos = Vec3::new(xr_in.seat_pos_scene[0] as f32, xr_in.seat_pos_scene[1] as f32, xr_in.seat_pos_scene[2] as f32);
        let seat_to_scene = Mat4::from_rotation_translation(seat_rot, seat_pos);

        // Atmosphere fog slices once per frame before the eye passes.
        if draw_track {
            if let Some(t) = &self.track {
                stats.draw_calls += t.weather.atmosphere.dispatch(&mut encoder, timer);
            }
        }

        // The eyes' targets (the headset's images were acquired above).
        let eye_targets = match self.xr.as_ref().unwrap() {
            #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
            XrSession::OpenXr(oxr) => oxr.eye_targets(),
            XrSession::Mock(m) => m.eye_targets(),
        };

        let lamps_lit = racing && ((!main_glow.is_empty() && self.glow.is_some()) || shaft_count > 0);
        let classic_on = racing && self.classic.as_ref().is_some_and(|c| c.any());
        let water_sprites = racing && self.track.as_ref().and_then(|t| t.water.as_ref()).is_some_and(|w| w.sprites_any());
        let rich_particles = racing && self.particles.as_ref().is_some_and(|p| p.any());
        let precip_after = racing && self.track.as_ref().is_some_and(|t| t.weather.precipitation.as_ref().is_some_and(|p| p.falls()));
        let has_cab = modelled_cab.is_some() || stock_panels.is_some();
        let has_overlays = !xr_in.boards.is_empty() || !xr_in.beams.is_empty() || xr_in.hit_dot_m.is_some() || xr_in.pane.is_some();
        // The world drawn round the eyes (a race), not only through the pane's windows.
        let world_round = draw_track && windows.is_empty();
        let extra_after_world = lamps_lit || classic_on || water_sprites || rich_particles || precip_after || has_cab || has_overlays;

        // Render Left Eye (0) and Right Eye (1).
        for i in 0..2 {
            let et = &eye_targets[i];
            let (ep, _, ev, eproj) = eye_mats[i];
            // The seat's view, for the stage, the cab and the boards (the eyes' own but through the pane's windows).
            let vp = stage_mats[i].3 * stage_mats[i].2;
            encoder.copy_buffer_to_buffer(&eye_staging[i], 0, &self.view_buffer, 0, u_size);
            if let Some(ov) = &self.xr_overlay {
                ov.write_boards_uniform(&self.queue, i, xr_in.seat_pos_scene, xr_in.seat_quat, vp);
            }

            // 1. World pass (or idle stage dark clear + floor grid).
            let bg = if world_round {
                wgpu::Color { r: fog_c[0] as f64, g: fog_c[1] as f64, b: fog_c[2] as f64, a: 1.0 }
            } else {
                wgpu::Color { r: 0.012, g: 0.016, b: 0.025, a: 1.0 }
            };
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(if i == 0 { "xr world left" } else { "xr world right" }),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: et.color,
                        depth_slice: None,
                        resolve_target: if extra_after_world { None } else { et.resolve },
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(bg),
                            store: if !extra_after_world && et.resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: et.depth,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: if extra_after_world { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard } }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: if i == 0 { timer.and_then(|t| t.begin(crate::timing::WORLD)) } else { None },
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                if world_round {
                    if let Some(t) = &self.track {
                        let w = WorldDraw {
                            pipelines: &self.pipelines,
                            t,
                            parts: &self.truck_parts,
                            sky_mesh: &self.sky_mesh,
                            truck_draws: &truck_draws,
                            dented_bodies: &dented_bodies,
                            ribbon_draws: &ribbon_draws,
                            cockpit_draws: &cockpit_draws,
                            copies: &copies,
                            backdrops: f.backdrops,
                            drag_beams: f.race.drag_beams,
                            water: t.water.as_ref(),
                            weather: f.light.weather,
                            precipitation: t.weather.precipitation.as_ref(),
                            fields_in_world: false,
                            fade_from: (t.weather.atmosphere.uniform.s[7][3] > 0.5).then(|| (ep, t.weather.atmosphere.uniform.s[1][0], t.world_ft as f32)),
                            sky_weather: crate::renderer::sky_in_weather(f.light.weather),
                            flare: t.weather.flare.as_ref(),
                            truck_reflections: true,
                            ground_fine_ft: None,
                            view: Some(crate::vegetation::VegView { frustum: crate::occlusion::Frustum::new(&(eproj * ev)), grass_ft: f32::INFINITY }),
                            occlusion: None,
                            ssr: self.ssr.as_ref().map(|s| s.disabled_group()),
                            real_sky: self.real_sky.as_ref().map(|r| (r, true)),
                        };
                        draw_world(&w, &mut pass, &mut stats);
                        if let Some(r) = self.ruts.as_ref() {
                            let (triangles, draws) = r.draw(&mut pass, &t.static_group);
                            stats.triangles += triangles;
                            stats.draw_calls += draws;
                        }
                        if let Some(d) = self.debris.as_ref() {
                            stats.draw_calls += d.draw(&mut pass, &t.static_group);
                        }
                        if let Some(x) = self.extension.as_ref() {
                            draw_extension(x, t, &ghost_draws, &mut pass, &mut stats);
                        }
                    }
                } else if let Some(ov) = &self.xr_overlay {
                    ov.draw_idle_grid(&mut pass, i, seat_to_scene, vp, &self.queue);
                    if let Some(pane) = xr_in.pane {
                        ov.draw_pane(&self.device, &mut pass, i, pane, false);
                    }
                }
            }

            // 1b. The world through each of the pane's windows: the depth nearest but in the window, then the world seen
            // through it.
            for (k, (views, _, corners)) in windows.iter().enumerate() {
                let (Some(t), Some(ov)) = (&self.track, &self.xr_overlay) else { break };
                encoder.copy_buffer_to_buffer(&window_staging[k][i], 0, &self.view_buffer, 0, u_size);
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("xr pane window"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: et.color,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: et.depth,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                ov.draw_window_mask(&self.device, &mut pass, i, *corners);
                let w = WorldDraw {
                    pipelines: &self.pipelines,
                    t,
                    parts: &self.truck_parts,
                    sky_mesh: &self.sky_mesh,
                    truck_draws: &truck_draws,
                    dented_bodies: &dented_bodies,
                    ribbon_draws: &ribbon_draws,
                    cockpit_draws: &cockpit_draws,
                    copies: &copies,
                    backdrops: f.backdrops,
                    drag_beams: f.race.drag_beams,
                    water: t.water.as_ref(),
                    weather: f.light.weather,
                    precipitation: None,
                    fields_in_world: false,
                    fade_from: (t.weather.atmosphere.uniform.s[7][3] > 0.5).then(|| (views[i].0, t.weather.atmosphere.uniform.s[1][0], t.world_ft as f32)),
                    sky_weather: crate::renderer::sky_in_weather(f.light.weather),
                    flare: None,
                    truck_reflections: true,
                    ground_fine_ft: None,
                    view: Some(crate::vegetation::VegView { frustum: crate::occlusion::Frustum::new(&(views[i].3 * views[i].2)), grass_ft: f32::INFINITY }),
                    occlusion: None,
                    ssr: self.ssr.as_ref().map(|s| s.disabled_group()),
                    real_sky: None,
                };
                draw_world(&w, &mut pass, &mut stats);
            }

            // 2. VR cab (modelled roll cage or stock 4-panel box), depth-tested against the scene.
            if has_cab {
                let more_after_cab = lamps_lit || classic_on || water_sprites || rich_particles || precip_after || has_overlays;
                if let Some(ov) = &self.xr_overlay {
                    let cab_slot = crate::xr::overlay::slot(i, SLOT_CAB);
                    if let Some(((cab_model, ref cab_verts), _)) = modelled_cab {
                        ov.write_uniform(&self.queue, cab_slot, vp * cab_model, [1.0; 4]);
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("xr cab"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: et.color,
                                depth_slice: None,
                                resolve_target: if more_after_cab { None } else { et.resolve },
                                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: if !more_after_cab && et.resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
                            })],
                            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                                view: et.depth,
                                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: if more_after_cab { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard } }),
                                stencil_ops: None,
                            }),
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                        ov.draw_solid_depth(&self.device, &mut pass, cab_slot, cab_verts);
                    } else if let Some((ref quads, dim)) = stock_panels {
                        let d = dim.clamp(0.15, 1.0);
                        ov.write_uniform(&self.queue, cab_slot, vp * seat_to_scene, [d, d, d, 1.0]);
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("xr stock panels"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: et.color,
                                depth_slice: None,
                                resolve_target: if more_after_cab { None } else { et.resolve },
                                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: if !more_after_cab && et.resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
                            })],
                            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                                view: et.depth,
                                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: if more_after_cab { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard } }),
                                stencil_ops: None,
                            }),
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                        for (id, verts) in quads {
                            ov.draw_quad_depth(&self.device, &mut pass, cab_slot, *id, verts);
                        }
                    }
                }
            }

            // 3. Lamps, classic effects, rich particles, rain/snow.
            let more_after_lamps = classic_on || water_sprites || rich_particles || precip_after || has_overlays;
            if let (Some(t), true) = (&self.track, lamps_lit) {
                let target = GlowTarget {
                    view: et.gamma,
                    resolve: if more_after_lamps { None } else { et.resolve_gamma },
                    depth: et.depth,
                    keep_depth: more_after_lamps,
                };
                // No beams' maps in the headset: every beam traces its own rays.
                let all_shafts = [0..shaft_count];
                let shafts = self.shafts.as_ref().map(|b| (&b.0, &all_shafts[..], 0));
                draw_glow(&mut encoder, target, &self.pipelines, t, self.glow.as_ref().map(|g| &g.0), shafts, None, &main_glow, None, &mut stats);
            }
            let more_after_classic = rich_particles || precip_after || has_overlays;
            if let (Some(t), true) = (self.track.as_ref(), classic_on || water_sprites) {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("xr classic fx"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: et.gamma,
                        depth_slice: None,
                        resolve_target: if more_after_classic { None } else { et.resolve_gamma },
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: if !more_after_classic && et.resolve_gamma.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: et.depth, depth_ops: None, stencil_ops: None }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                if let Some(cl) = self.classic.as_ref() {
                    stats.draw_calls += cl.draw(&mut pass, &t.static_group);
                }
                if let (Some(w), true) = (t.water.as_ref(), water_sprites) {
                    stats.draw_calls += w.draw_sprites(&mut pass, &t.static_group);
                }
            }
            let more_after_particles = precip_after || has_overlays;
            if let (Some(pp), Some(t), true) = (self.particles.as_mut(), self.track.as_ref(), rich_particles) {
                stats.draw_calls += pp.draw_eye(
                    &self.device,
                    &self.queue,
                    &mut encoder,
                    (ev, eproj),
                    et.size,
                    et.gamma,
                    if more_after_particles { None } else { et.resolve_gamma },
                    et.depth,
                    &t.static_group,
                    i,
                );
            }
            if let (Some(t), true) = (self.track.as_ref(), precip_after) {
                if let Some(p) = &t.weather.precipitation {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("xr rain and snow"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: et.gamma,
                            depth_slice: None,
                            resolve_target: if has_overlays { None } else { et.resolve_gamma },
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: if !has_overlays && et.resolve_gamma.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: et.depth, depth_ops: None, stencil_ops: None }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    p.draw(&mut pass, &t.truck_group, &mut stats, Some(true), false);
                }
            }

            // 4. VR HUD boards, VR menu board, laser beams and hit dot (drawn over everything, resolves MSAA).
            if has_overlays {
                if let Some(ov) = &self.xr_overlay {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("xr overlays"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: et.color,
                            depth_slice: None,
                            resolve_target: et.resolve,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: if et.resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: et.depth,
                            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Discard }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    if let Some(pane) = xr_in.pane {
                        ov.draw_pane(&self.device, &mut pass, i, pane, true);
                    }
                    ov.draw_overlays(&self.device, &self.queue, &mut pass, i, xr_in.seat_pos_scene, xr_in.seat_quat, vp, xr_in.boards, xr_in.beams, xr_in.hit_dot_m);
                }
            }
        }
        // Both eyes drew the frame's particles: the next frame draws what is uploaded for it.
        if let Some(pp) = self.particles.as_mut() {
            pp.drawn();
        }

        // Copy resolved eye textures to OpenXR swapchain images.
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
        if let Some(XrSession::OpenXr(oxr)) = self.xr.as_ref() {
            oxr.copy_to_swapchains(&mut encoder);
        }

        // Desktop companion window mirror (or offscreen target for `--shot` / `--hidden`).
        let mut desktop_frame = None;
        let mirror_target: Option<wgpu::TextureView> = if self.draw_offscreen {
            let (w, h) = (self.config.width.max(1), self.config.height.max(1));
            if self.offscreen.as_ref().is_none_or(|o| o.0 != w || o.1 != h) {
                let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("offscreen"),
                    size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.config.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    // The desktop's frame takes this picture over after the headset (`render`): its panels draw
                    // through the gamma view.
                    view_formats: &[gamma_format(self.config.format)],
                });
                let view = tex.create_view(&Default::default());
                self.offscreen = Some((w, h, view, tex));
            }
            stats.offscreen = true;
            self.offscreen.as_ref().map(|o| o.2.clone())
        } else {
            match self.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                    let v = t.texture.create_view(&Default::default());
                    desktop_frame = Some(t);
                    Some(v)
                }
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    self.surface.configure(&self.device, &self.config);
                    None
                }
                _ => None,
            }
        };

        if let (Some(target_view), Some(ov)) = (mirror_target, self.xr_overlay.as_ref()) {
            let [left_v, right_v] = match self.xr.as_ref().unwrap() {
                #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
                XrSession::OpenXr(oxr) => oxr.resolved_views(),
                XrSession::Mock(m) => m.resolved_views(),
            };
            ov.draw_mirror(&self.device, &self.queue, &mut encoder, &target_view, left_v, right_v, is_mock);
        }

        let slot = self.timer.as_mut().and_then(|t| t.resolve(&mut encoder));
        let submitted = crate::queue_gate::submit(&self.queue, std::iter::once(encoder.finish()));
        if let (Some(t), Some(k)) = (self.timer.as_mut(), slot) {
            t.map(k);
        }

        // Release OpenXR swapchains and submit stereo projection layer to the headset.
        #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
        if let Some(XrSession::OpenXr(oxr)) = self.xr.as_mut() {
            oxr.end_frame(true);
        }

        if let Some(frame) = desktop_frame {
            self.queue.present(frame);
        }

        self.in_flight.push_back(submitted);
        if self.in_flight.len() > MAX_IN_FLIGHT {
            let oldest = self.in_flight.pop_front();
            let _ = self.device.poll(wgpu::PollType::Wait { submission_index: oldest, timeout: Some(std::time::Duration::from_secs(1)) });
        } else {
            let _ = self.device.poll(wgpu::PollType::Poll);
        }
        if let Some(t) = self.timer.as_mut() {
            t.collect();
        }
        stats.cpu_ms = started.elapsed().as_secs_f64() * 1e3;
        stats
    }
}
