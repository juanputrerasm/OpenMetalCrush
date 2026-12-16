//! Cross-platform desktop stereo mock XR backend (`--vr-mock`).
//!
//! Works on Linux, Windows and macOS without a headset attached: allocates two offscreen eye
//! textures, simulates 64 mm IPD and 90 degree FOV, and lets the renderer present side-by-side
//! stereo to the desktop window (including `--shot` headless stereo verification).

use crate::xr::{XrEyePose, XrFov, XrFrameState};
use glam::{Quat, Vec3};
use omc_rules::vr::controls::{XrHand, XrHands};
use omc_rules::vr::pose::Calibration;
use std::time::Instant;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const MOCK_IPD_M: f32 = 0.064;

struct MockEye {
    size: [u32; 2],
    _color_tex: wgpu::Texture,
    color_view: wgpu::TextureView,
    color_gamma: wgpu::TextureView,
    msaa_view: Option<(wgpu::TextureView, wgpu::TextureView)>,
    depth_view: wgpu::TextureView,
}

/// Simulated stereo headset running on any wgpu device.
pub struct MockXrHost {
    eyes: [MockEye; 2],
    format: wgpu::TextureFormat,
    samples: u32,
    head_pos_m: [f32; 3],
    head_yaw: f32,
    head_pitch: f32,
    /// The simulated right hand's trigger (the right mouse button in `--vr-mock`).
    trigger: bool,
    started: Instant,
}

impl MockXrHost {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, render_scale: f64, samples: u32) -> Self {
        let scale = render_scale.clamp(0.5, 1.5);
        let w = ((960.0 * scale).round() as u32).clamp(320, 2048);
        let h = ((1080.0 * scale).round() as u32).clamp(320, 2048);
        let gamma_f = format.remove_srgb_suffix();
        let extra = [gamma_f];
        let vf: &[wgpu::TextureFormat] = if gamma_f != format { &extra } else { &[] };
        let make = |label: &str| {
            let extent = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
            let color_tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                view_formats: vf,
            });
            let color_view = color_tex.create_view(&Default::default());
            let color_gamma = color_tex.create_view(&wgpu::TextureViewDescriptor { format: Some(gamma_f), ..Default::default() });
            let msaa_view = (samples > 1).then(|| {
                let tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("mock xr msaa"),
                    size: extent,
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: vf,
                });
                (tex.create_view(&Default::default()), tex.create_view(&wgpu::TextureViewDescriptor { format: Some(gamma_f), ..Default::default() }))
            });
            let depth_view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("mock xr depth"),
                    size: extent,
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format: DEPTH_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            MockEye { size: [w, h], _color_tex: color_tex, color_view, color_gamma, msaa_view, depth_view }
        };
        MockXrHost {
            eyes: [make("mock xr left"), make("mock xr right")],
            format,
            samples,
            head_pos_m: [0.0, 0.0, 0.0],
            head_yaw: 0.0,
            head_pitch: 0.0,
            trigger: false,
            started: Instant::now(),
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn eye_size(&self) -> [u32; 2] {
        self.eyes[0].size
    }

    pub fn samples(&self) -> u32 {
        self.samples
    }

    pub fn set_head_pose(&mut self, pos_m: [f32; 3], yaw: f32, pitch: f32) {
        self.head_pos_m = pos_m;
        self.head_yaw = yaw;
        self.head_pitch = pitch;
    }

    pub fn set_trigger(&mut self, pressed: bool) {
        self.trigger = pressed;
    }

    pub fn begin_frame(&mut self, _cal: Calibration) -> XrFrameState {
        let q = Quat::from_rotation_y(self.head_yaw) * Quat::from_rotation_x(self.head_pitch);
        let right = q * Vec3::X;
        let head = Vec3::from(self.head_pos_m);
        let half = MOCK_IPD_M * 0.5;
        let fov = XrFov::default();
        let eyes = [
            XrEyePose { pos_m: (head - right * half).to_array(), quat: q.to_array(), fov },
            XrEyePose { pos_m: (head + right * half).to_array(), quat: q.to_array(), fov },
        ];
        // Provide a gentle forward-pointing simulated right hand so VR menu beams can be tested.
        let aim_dir = (q * Vec3::NEG_Z).normalize();
        let hands = XrHands {
            left: None,
            right: Some(XrHand {
                aim_origin: Some([0.22, -0.18, -0.35]),
                aim_dir: Some([aim_dir.x as f64, aim_dir.y as f64, aim_dir.z as f64]),
                trigger: if self.trigger { 1.0 } else { 0.0 },
                trigger_pressed: self.trigger,
                ..Default::default()
            }),
        };
        XrFrameState {
            head_pos_m: self.head_pos_m,
            head_quat: q.to_array(),
            eyes,
            hands,
            should_render: true,
            tracked: true,
            recentered: false,
            session_running: true,
            session_exited: false,
            display_time_s: self.started.elapsed().as_secs_f64(),
        }
    }

    pub(crate) fn eye_targets(&self) -> [crate::xr::EyeViews<'_>; 2] {
        fn eye_ref(e: &MockEye) -> crate::xr::EyeViews<'_> {
            match &e.msaa_view {
                Some((msaa, msaa_gamma)) => crate::xr::EyeViews {
                    color: msaa,
                    resolve: Some(&e.color_view),
                    gamma: msaa_gamma,
                    resolve_gamma: Some(&e.color_gamma),
                    depth: &e.depth_view,
                    size: e.size,
                },
                None => crate::xr::EyeViews {
                    color: &e.color_view,
                    resolve: None,
                    gamma: &e.color_gamma,
                    resolve_gamma: None,
                    depth: &e.depth_view,
                    size: e.size,
                },
            }
        }
        [eye_ref(&self.eyes[0]), eye_ref(&self.eyes[1])]
    }

    pub fn resolved_views(&self) -> [&wgpu::TextureView; 2] {
        [&self.eyes[0].color_view, &self.eyes[1].color_view]
    }
}
