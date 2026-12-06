//! Headset (VR) support for `omc-render`, ported from OpenMTM2 `src/render/xr/` onto native
//! OpenXR + Vulkan (Windows PCVR, Linux PCVR, and future standalone Android / Quest 3 headsets),
//! plus a cross-platform desktop stereo mock backend (`--vr-mock`) for testing without hardware.
//!
//! All wgpu and OpenXR types stay inside `omc-render`; the app talks in plain poses, boards and
//! hand snapshots.

pub mod mock_backend;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
pub mod openxr_backend;
pub mod overlay;
pub mod vr_cab;

use glam::Mat4;
use omc_rules::vr::cab::CabFit;
use omc_rules::vr::controls::XrHands;
use omc_rules::vr::pose::Calibration;
use omc_rules::vr::settings::CabStyle;

/// Which XR backend the renderer is opened with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum XrMode {
    #[default]
    Off,
    /// Native OpenXR via Vulkan (`XR_KHR_vulkan_enable2`).
    OpenXr,
    /// Cross-platform simulated stereo headset drawn side-by-side in the desktop window.
    Mock,
}

/// Whether an OpenXR runtime and head-mounted display are reachable on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XrAvailability {
    Available { runtime: String, system: String },
    Unavailable(String),
}

impl XrAvailability {
    pub fn is_available(&self) -> bool {
        matches!(self, XrAvailability::Available { .. })
    }
}

/// Probes whether OpenXR is available without opening a session.
pub fn probe_xr() -> XrAvailability {
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
    {
        openxr_backend::probe()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "android")))]
    {
        XrAvailability::Unavailable("OpenXR is not supported on this platform".into())
    }
}

/// Asymmetric frustum tangents (radians, OpenXR `XrFovf` convention: left/down negative, right/up positive).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct XrFov {
    pub angle_left: f32,
    pub angle_right: f32,
    pub angle_up: f32,
    pub angle_down: f32,
}

impl Default for XrFov {
    fn default() -> Self {
        let half = 45f32.to_radians();
        XrFov { angle_left: -half, angle_right: half, angle_up: half, angle_down: -half }
    }
}

/// Right-handed asymmetric perspective matrix for wgpu depth range `[0, 1]` (near -> 0, far -> 1).
pub fn asymmetric_perspective_rh(fov: XrFov, near: f32, far: f32) -> Mat4 {
    let l = fov.angle_left.tan();
    let r = fov.angle_right.tan();
    let u = fov.angle_up.tan();
    let d = fov.angle_down.tan();
    let w = (r - l).max(1e-6);
    let h = (u - d).max(1e-6);
    let depth = (far - near).max(1e-6);
    Mat4::from_cols_array(&[
        2.0 / w,
        0.0,
        0.0,
        0.0,
        0.0,
        2.0 / h,
        0.0,
        0.0,
        (r + l) / w,
        (u + d) / h,
        -far / depth,
        -1.0,
        0.0,
        0.0,
        -(far * near) / depth,
        0.0,
    ])
}

/// One eye's pose in tracking space (metres, right-handed Y up, -Z forward) and its FOV.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct XrEyePose {
    pub pos_m: [f32; 3],
    pub quat: [f32; 4],
    pub fov: XrFov,
}

impl Default for XrEyePose {
    fn default() -> Self {
        XrEyePose { pos_m: [0.0; 3], quat: [0.0, 0.0, 0.0, 1.0], fov: XrFov::default() }
    }
}

/// Frame pose and controller state returned by `Renderer::xr_begin_frame`.
#[derive(Debug, Clone, Default)]
pub struct XrFrameState {
    pub head_pos_m: [f32; 3],
    pub head_quat: [f32; 4],
    pub eyes: [XrEyePose; 2],
    pub hands: XrHands,
    /// OpenXR says this frame should render and submit layers.
    pub should_render: bool,
    /// Runtime reported a reference space recenter (`ReferenceSpaceChangePending`).
    pub recentered: bool,
    /// The XR session is active and running.
    pub session_running: bool,
    /// The runtime asked to exit the XR session (headset menu quit or disconnect).
    pub session_exited: bool,
    /// Predicted display time, seconds since session start (monotonic).
    pub display_time_s: f64,
}

/// A haptic vibration pulse sent to a controller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct XrHaptic {
    pub right: bool,
    pub amplitude: f32,
    pub duration_ms: f32,
    pub frequency_hz: f32,
}

/// One 3D overlay board hung in seat space (metres, x right, y up, -z ahead).
#[derive(Debug, Clone)]
pub struct XrBoard<'a> {
    /// Stable slot id (e.g. 0 = timing, 1 = message, 2 = gauges, 3 = menu).
    pub id: u32,
    /// Position in seat space (metres).
    pub place_m: [f32; 3],
    /// Width and height in metres.
    pub size_m: [f32; 2],
    /// Turn the board to face the seat origin (as `vr-hud.js` does), else face +z.
    pub face_origin: bool,
    /// Texture upload payload: width, height, RGBA8 sRGB pixels and monotonic revision.
    pub width: u32,
    pub height: u32,
    pub version: u64,
    pub rgba: Option<&'a [u8]>,
    /// Optional UV crop `[u0, v0, u1, v1]` (default `[0, 0, 1, 1]`).
    pub uv: [f32; 4],
}

/// A controller laser beam in seat space (metres): origin, unit direction, length in metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct XrBeam {
    pub origin_m: [f32; 3],
    pub dir: [f32; 3],
    pub length_m: f32,
}

/// What the VR cab draws around the driver in Cab view (when no CP4 3D cockpit is active, or
/// when the player wants the VR roll cage / stock panels).
#[derive(Debug, Clone, Copy)]
pub struct XrCabRender {
    pub style: CabStyle,
    /// Truck body matrix in scene feet (modelled cab pitches/rolls with the truck).
    pub truck_matrix: [f32; 16],
    /// Seat base eye in truck body scene feet (`to_scene(base_eye)`).
    pub base_eye_scene: [f32; 3],
    /// Cowl fit dimensions (`cab_fit`).
    pub fit: CabFit,
    /// Live instrument readings.
    pub speed_mph: f32,
    pub rpm: f32,
    pub gear: i32,
    pub steer_rad: f32,
    pub steer_lock_rad: f32,
    /// Weather light level (0..1) that dims the cab surfaces.
    pub light: f32,
}

/// Stock 2D cockpit panel pictures (`front, right, back, left`) uploaded for the stock-panels VR cab style.
#[derive(Debug, Clone)]
pub struct StockPanelsArt {
    pub panels: [Option<(u32, u32, Vec<u8>)>; 4],
}

/// Everything `Renderer::render_xr` needs for one stereo frame.
pub struct XrRenderInput<'a> {
    /// Seat position in scene feet.
    pub seat_pos_scene: [f64; 3],
    /// Seat orientation quaternion `[x, y, z, w]` in scene frame.
    pub seat_quat: [f64; 4],
    /// Head calibration in tracking metres.
    pub calibration: Calibration,
    /// Eye poses from `xr_begin_frame`.
    pub eyes: [XrEyePose; 2],
    /// Draw the idle stage dark floor grid (Lobby, Loading, Winner's Circle with no race).
    pub idle_stage: bool,
    /// Optional VR cab (modelled cage or stock 4-panel box).
    pub cab: Option<XrCabRender>,
    /// 3D boards hung from the seat (HUD timing, messages, gauges, menu/lobby/pause).
    pub boards: &'a [XrBoard<'a>],
    /// Controller aim beams (shown while a VR menu is open).
    pub beams: &'a [XrBeam],
    /// Hit dot where a beam meets the menu board, in seat metres.
    pub hit_dot_m: Option<[f32; 3]>,
}

/// Render attachment views for one stereo eye (sRGB + gamma views for lamps/particles).
pub(crate) struct EyeViews<'a> {
    pub color: &'a wgpu::TextureView,
    pub resolve: Option<&'a wgpu::TextureView>,
    pub gamma: &'a wgpu::TextureView,
    pub resolve_gamma: Option<&'a wgpu::TextureView>,
    pub depth: &'a wgpu::TextureView,
    pub size: [u32; 2],
}

/// Unified runtime XR session (either native OpenXR or cross-platform Mock).
pub(crate) enum XrSession {
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
    OpenXr(Box<openxr_backend::OpenXrHost>),
    Mock(mock_backend::MockXrHost),
}

impl XrSession {
    pub fn eye_format(&self) -> wgpu::TextureFormat {
        match self {
            #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
            XrSession::OpenXr(oxr) => oxr.format(),
            XrSession::Mock(m) => m.format(),
        }
    }

    pub fn eye_size(&self) -> [u32; 2] {
        match self {
            #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
            XrSession::OpenXr(oxr) => oxr.eye_size(),
            XrSession::Mock(m) => m.eye_size(),
        }
    }

    pub fn eye_samples(&self) -> u32 {
        match self {
            #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
            XrSession::OpenXr(oxr) => oxr.samples(),
            XrSession::Mock(m) => m.samples(),
        }
    }

    pub fn is_mock(&self) -> bool {
        matches!(self, XrSession::Mock(_))
    }

    pub fn begin_frame(&mut self, cal: Calibration) -> XrFrameState {
        match self {
            #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
            XrSession::OpenXr(oxr) => oxr.begin_frame(cal),
            XrSession::Mock(m) => m.begin_frame(cal),
        }
    }

    pub fn apply_haptic(&mut self, h: XrHaptic) {
        match self {
            #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
            XrSession::OpenXr(oxr) => oxr.apply_haptic(h),
            XrSession::Mock(_) => {}
        }
    }

    pub fn set_mock_pose(&mut self, pos_m: [f32; 3], yaw: f32, pitch: f32) {
        if let XrSession::Mock(m) = self {
            m.set_head_pose(pos_m, yaw, pitch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asymmetric_projection_maps_near_and_far_to_wgpu_depth() {
        let p = asymmetric_perspective_rh(XrFov::default(), 0.5, 20000.0);
        let near = p * glam::Vec4::new(0.0, 0.0, -0.5, 1.0);
        let far = p * glam::Vec4::new(0.0, 0.0, -20000.0, 1.0);
        assert!((near.z / near.w - 0.0).abs() < 1e-5);
        assert!((far.z / far.w - 1.0).abs() < 1e-5);
    }
}
