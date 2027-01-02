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

/// One lens for both eyes, turned as the first: as wide as the two eyes' together, so that all either sees falls in it.
/// Each eye is its way ahead, its up (scene axes) and its lens; with the lens comes how many times the first eye's width
/// and height it spans. The realistic sky's clouds are marched once through it for both eyes (real_sky.rs): they are so
/// far off that the two see them alike. OMC's own, as the realistic sky is (docs/SKY.md). The lens reaches at most
/// `BOTH_EYES_MAX_RAD` from the first eye's way ahead: a wide headset's canted eyes can see past 90 degrees of it, where
/// a lens has no edge, and the far side of the second eye takes the lens's edge there.
pub fn both_eyes_fov(eyes: [(glam::Vec3, glam::Vec3, XrFov); 2]) -> (XrFov, [f32; 2]) {
    use glam::Vec3;
    let turn = |fwd: Vec3, up: Vec3| {
        let f = fwd.normalize_or(Vec3::NEG_Z);
        let s = f.cross(up).normalize_or(Vec3::X);
        (f, s, s.cross(f))
    };
    let (f0, s0, u0) = turn(eyes[0].0, eyes[0].1);
    let reach = BOTH_EYES_MAX_RAD.tan();
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for (fwd, up, fov) in eyes {
        let (f, s, u) = turn(fwd, up);
        // The corners of the eye's lens, a way each, as the first eye's lens has them: the edges between them are straight
        // there too, so the corners bound all of it.
        for tx in [fov.angle_left.tan(), fov.angle_right.tan()] {
            for ty in [fov.angle_down.tan(), fov.angle_up.tan()] {
                let d = f + s * tx + u * ty;
                let ahead = d.dot(f0).max(1e-3);
                for (k, t) in [d.dot(s0) / ahead, d.dot(u0) / ahead].map(|t| t.clamp(-reach, reach)).into_iter().enumerate() {
                    lo[k] = lo[k].min(t);
                    hi[k] = hi[k].max(t);
                }
            }
        }
    }
    let first = eyes[0].2;
    let span = [first.angle_right.tan() - first.angle_left.tan(), first.angle_up.tan() - first.angle_down.tan()];
    let fov = XrFov { angle_left: lo[0].atan(), angle_right: hi[0].atan(), angle_up: hi[1].atan(), angle_down: lo[1].atan() };
    (fov, [0, 1].map(|k| (hi[k] - lo[k]) / span[k].max(1e-6)))
}

/// How far `both_eyes_fov`'s lens reaches from the first eye's way ahead: 80 degrees.
pub const BOTH_EYES_MAX_RAD: f32 = 80.0 * std::f32::consts::PI / 180.0;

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
    /// The head's pose was located this frame (its orientation at least): only such a pose calibrates the seat. Before
    /// the session runs the poses are the defaults, the quaternion all zeros.
    pub tracked: bool,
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
    /// Hit dot where a beam meets the menus' pane, in seat metres.
    pub hit_dot_m: Option<[f32; 3]>,
    /// The game's menus on a pane (`XrPane`), over the idle stage or the race.
    pub pane: Option<&'a XrPane>,
}

/// The game's menus on a pane in the headset. OMC's own: OpenMTM2's headset shows a lobby board of its own between
/// races and leaves its menus on the flat screen (docs/VR.md, "The menus' pane"). The pane shows the window's picture
/// of the menus, which the renderer keeps (`Renderer::draw_menu_pane`); the lasers point at it as the mouse would.
#[derive(Debug, Clone, Default)]
pub struct XrPane {
    /// The pane's centre in seat space (metres). It faces the seat (+z).
    pub place_m: [f32; 3],
    /// Width and height, metres.
    pub size_m: [f32; 2],
    /// The menus' truck previews: windows in the pane onto the world, which the eyes see with its depth.
    pub windows: Vec<XrPaneWindow>,
}

/// A truck preview's window in the menus' pane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct XrPaneWindow {
    /// Where on the pane, as fractions of its size `[x, y, w, h]` from the top left.
    pub rect: [f32; 4],
    /// The preview's camera (game frame, feet).
    pub camera: crate::CameraInput,
    /// How far ahead of the camera its subject stands, feet: the subject fills the window as it fills the preview on the
    /// window.
    pub focus_ft: f64,
}

impl XrPane {
    /// The point of the pane at `uv` (fractions of its size from the top left), seat metres.
    pub fn at(&self, uv: [f32; 2]) -> glam::Vec3 {
        let [x, y, z] = self.place_m;
        glam::Vec3::new(x + (uv[0] - 0.5) * self.size_m[0], y + (0.5 - uv[1]) * self.size_m[1], z)
    }

    /// The corners of `rect` (fractions of the pane, `[x, y, w, h]`): top left, top right, bottom right, bottom left.
    pub fn corners(&self, rect: [f32; 4]) -> [glam::Vec3; 4] {
        let [x, y, w, h] = rect;
        [self.at([x, y]), self.at([x + w, y]), self.at([x + w, y + h]), self.at([x, y + h])]
    }

    /// Where a ray from `origin` along `dir` (seat metres) meets the pane: the point as fractions of the pane from its
    /// top left, and in seat metres. Only from in front of it, and within `reach` metres.
    pub fn pick(&self, origin: [f32; 3], dir: [f32; 3], reach: f32) -> Option<([f32; 2], [f32; 3])> {
        let (o, d) = (glam::Vec3::from(origin), glam::Vec3::from(dir));
        let z = self.place_m[2];
        if d.z >= -1e-5 || o.z <= z {
            return None;
        }
        let t = (z - o.z) / d.z;
        if !(0.0..=reach).contains(&t) {
            return None;
        }
        let hit = o + d * t;
        let u = (hit.x - self.place_m[0]) / self.size_m[0] + 0.5;
        let v = 0.5 - (hit.y - self.place_m[1]) / self.size_m[1];
        ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some(([u, v], hit.to_array()))
    }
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
            XrSession::Mock(_) => {
                let _ = h;
            }
        }
    }

    pub fn set_mock_pose(&mut self, pos_m: [f32; 3], yaw: f32, pitch: f32) {
        match self {
            XrSession::Mock(m) => m.set_head_pose(pos_m, yaw, pitch),
            #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
            XrSession::OpenXr(_) => {}
        }
    }

    pub fn set_mock_trigger(&mut self, pressed: bool) {
        match self {
            XrSession::Mock(m) => m.set_trigger(pressed),
            #[cfg(any(target_os = "windows", target_os = "linux", target_os = "android"))]
            XrSession::OpenXr(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_lens_holds_what_both_eyes_see() {
        use glam::Vec3;
        let deg = |d: f32| d.to_radians();
        // A headset's eyes: each wider toward its own side, turned alike.
        let left = XrFov { angle_left: deg(-52.0), angle_right: deg(42.0), angle_up: deg(48.0), angle_down: deg(-50.0) };
        let right = XrFov { angle_left: deg(-42.0), angle_right: deg(52.0), angle_up: deg(48.0), angle_down: deg(-50.0) };
        let (fov, share) = both_eyes_fov([(Vec3::NEG_Z, Vec3::Y, left), (Vec3::NEG_Z, Vec3::Y, right)]);
        assert!((fov.angle_left - deg(-52.0)).abs() < 1e-4 && (fov.angle_right - deg(52.0)).abs() < 1e-4);
        assert!((fov.angle_up - deg(48.0)).abs() < 1e-4 && (fov.angle_down - deg(-50.0)).abs() < 1e-4);
        let want = 2.0 * deg(52.0).tan() / (deg(42.0).tan() + deg(52.0).tan());
        assert!((share[0] - want).abs() < 1e-4 && (share[1] - 1.0).abs() < 1e-4);
        // Canted eyes (each turned 10 degrees out): the lens takes in both sides.
        let out = |a: f32| Vec3::new(a.sin(), 0.0, -a.cos());
        let even = XrFov { angle_left: deg(-45.0), angle_right: deg(45.0), angle_up: deg(45.0), angle_down: deg(-45.0) };
        let (fov, _) = both_eyes_fov([(out(deg(-10.0)), Vec3::Y, even), (out(deg(10.0)), Vec3::Y, even)]);
        assert!((fov.angle_right - deg(65.0)).abs() < 1e-3 && (fov.angle_left - deg(-45.0)).abs() < 1e-3, "{fov:?}");
        // A wide headset's canted eyes, the second's far edge 95 degrees from the first's way ahead: the lens stops at
        // 80 degrees each way, a few times one eye's size and not a thousand.
        let wide = XrFov { angle_left: deg(-85.0), angle_right: deg(85.0), angle_up: deg(50.0), angle_down: deg(-50.0) };
        let (fov, share) = both_eyes_fov([(out(deg(-5.0)), Vec3::Y, wide), (out(deg(10.0)), Vec3::Y, wide)]);
        let reach = BOTH_EYES_MAX_RAD + 1e-4;
        assert!([fov.angle_right, fov.angle_up].iter().all(|a| *a <= reach) && [fov.angle_left, fov.angle_down].iter().all(|a| *a >= -reach), "{fov:?}");
        assert!(share.iter().all(|s| *s < 5.0), "{share:?}");
    }

    #[test]
    fn asymmetric_projection_maps_near_and_far_to_wgpu_depth() {
        let p = asymmetric_perspective_rh(XrFov::default(), 0.5, 20000.0);
        let near = p * glam::Vec4::new(0.0, 0.0, -0.5, 1.0);
        let far = p * glam::Vec4::new(0.0, 0.0, -20000.0, 1.0);
        assert!((near.z / near.w - 0.0).abs() < 1e-5);
        assert!((far.z / far.w - 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_ray_meets_the_pane_from_in_front_only() {
        let pane = XrPane { place_m: [0.0, 0.0, -2.0], size_m: [2.0, 1.0], windows: Vec::new() };
        let (uv, hit) = pane.pick([0.0, 0.0, 0.0], [0.0, 0.0, -1.0], 5.0).expect("ahead");
        assert!((uv[0] - 0.5).abs() < 1e-6 && (uv[1] - 0.5).abs() < 1e-6);
        assert!((hit[2] + 2.0).abs() < 1e-6);
        // Up and to the left is the top left of the picture.
        let (uv, _) = pane.pick([-0.9, 0.4, 0.0], [0.0, 0.0, -1.0], 5.0).expect("top left");
        assert!((uv[0] - 0.05).abs() < 1e-5 && (uv[1] - 0.1).abs() < 1e-5, "{uv:?}");
        assert!(pane.pick([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], 5.0).is_none(), "behind");
        assert!(pane.pick([0.0, 0.0, -3.0], [0.0, 0.0, -1.0], 5.0).is_none(), "from behind the pane");
        assert!(pane.pick([0.0, 0.0, 0.0], [0.0, 0.0, -1.0], 1.0).is_none(), "out of reach");
        assert!(pane.pick([3.0, 0.0, 0.0], [0.0, 0.0, -1.0], 5.0).is_none(), "beside it");
        let c = pane.corners([0.25, 0.5, 0.5, 0.5]);
        assert_eq!(c[0], glam::Vec3::new(-0.5, 0.0, -2.0));
        assert_eq!(c[2], glam::Vec3::new(0.5, -0.5, -2.0));
    }
}
