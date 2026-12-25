//! The ten camera views, ported from OpenMTM2 `src/game/cameras.js` (MONSTER_EXE_ANALYSIS.md 11): the chase cameras of
//! 0x52b780 (their distance, pitch, heading offset and zoom) placed as 0x52b110 does, with its terrain avoidance.
//! Angles are the game's, 65536 to the turn; distances are 1/256 ft there and feet here. The cockpit (0), BlimpCam (3)
//! and RaceCam (4) are not chase views (`blimp_camera`, `race_camera`). Also the other games' views and the port's own
//! (the camera systems), and the lens.

use crate::surface_models::{clear_sight, LoopView, LoopViewInput};
use std::f64::consts::PI;

const TURN: f64 = 65536.0;
/// Game angle units to radians.
pub fn angle(units: f64) -> f64 {
    (units / TURN) * PI * 2.0
}

/// How a chase view takes the truck's heading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    /// Eased at `follow_rate` a second of the remaining difference (4 unless the view says).
    Eased,
    /// MTM1's: the truck's heading each frame.
    Instant,
}

/// A view: the exe's raw `dist`, `pitch`, `offset`, `zoom` (0 for the views that are not chase views).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraMode {
    pub id: u32,
    pub name: &'static str,
    /// The camera system that lists the view, for the other games' and the port's own.
    pub choice: Option<&'static str>,
    pub system: Option<&'static str>,
    pub dist: f64,
    pub pitch: f64,
    pub offset: f64,
    pub zoom: f64,
    pub follow: Follow,
    pub follow_rate: Option<f64>,
    pub ahead_ft: f64,
    pub aim_ft: f64,
    pub inertia: bool,
    pub evo_inertia: bool,
}

const fn view(id: u32, name: &'static str) -> CameraMode {
    CameraMode {
        id,
        name,
        choice: None,
        system: None,
        dist: 0.0,
        pitch: 0.0,
        offset: 0.0,
        zoom: 0.0,
        follow: Follow::Eased,
        follow_rate: None,
        ahead_ft: 0.0,
        aim_ft: 0.0,
        inertia: false,
        evo_inertia: false,
    }
}

const fn chase(id: u32, name: &'static str, dist: f64, pitch: f64, offset: f64, zoom: f64) -> CameraMode {
    CameraMode { dist, pitch, offset, zoom, ..view(id, name) }
}

/// The ten, in the order the View key steps through them (`CAMERA_MODES`).
pub const CAMERA_MODES: [CameraMode; 10] = [
    view(0, "Cockpit"),
    chase(1, "Chase Near", 0x1555 as f64, 0x800 as f64, 0.0, 0xc000 as f64),
    chase(2, "Chase Far", 0x2aaa as f64, 0x800 as f64, 0.0, 0x10000 as f64),
    view(3, "BlimpCam"),
    view(4, "RaceCam"),
    chase(5, "Chase Front", 0x1555 as f64, 0x800 as f64, 0x8000 as f64, 0xc000 as f64),
    chase(6, "Chase Left", 0x1555 as f64, 0x800 as f64, 0x4000 as f64, 0xc000 as f64),
    chase(7, "Chase Right", 0x1555 as f64, 0x800 as f64, 0xc000 as f64, 0xc000 as f64),
    chase(8, "Chase Big Rear", 0x1555 as f64, 0xa00 as f64, 0.0, 0x6000 as f64),
    chase(9, "Chase Big Front", 0x1555 as f64, 0x800 as f64, 0x8000 as f64, 0x6000 as f64),
];

/// The Inertia view (the Z-mode cameras option adds it after the ten): from behind, its distance following the speed.
pub const INERTIA_MODE: CameraMode =
    CameraMode { inertia: true, ..chase(10, "Inertia", 0x1555 as f64, 0x800 as f64, 0.0, 0xc000 as f64) };
/// Feet per second at which the Inertia view sits at Chase Near, at Chase Far, and at its farthest (1.5 x Chase Far).
pub const INERTIA_SPEEDS_FT: [f64; 3] = [10.0, 45.0, 80.0];
/// "Inertia widens the lens": flat out, the lens opens to this many times Chase Near's zoom.
pub const INERTIA_LENS_MOST: f64 = 4.0;

fn smooth(t: f64) -> f64 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

/// The Inertia view's distance (feet) and zoom factor at a speed (ft/s), before easing (`inertiaView`).
pub fn inertia_view(speed_ft: f64, lens: bool) -> (f64, f64) {
    let [slow, fast, top] = INERTIA_SPEEDS_FT;
    let (near, far) = (0x1555 as f64 / 256.0, 0x2aaa as f64 / 256.0);
    if lens {
        let a = smooth((speed_ft - slow) / (top - slow));
        return (near, (0xc000 as f64 / 0x10000 as f64) * (1.0 + (INERTIA_LENS_MOST - 1.0) * a));
    }
    let a = smooth((speed_ft - slow) / (fast - slow));
    let b = smooth((speed_ft - fast) / (top - fast));
    (near + (far - near) * a + far * 0.5 * b, (0xc000 as f64 + (0x10000 - 0xc000) as f64 * a) / 0x10000 as f64)
}

/// OMTM2's chase distances, 1/256 ft (MTM2's Chase Near and Chase Far for now).
pub const OMTM2_CHASE_NEAR: f64 = 0x1555 as f64;
pub const OMTM2_CHASE_FAR: f64 = 0x2aaa as f64;

const fn extra(id: u32, name: &'static str, choice: &'static str, system: &'static str, dist: f64, pitch: f64, zoom: f64) -> CameraMode {
    CameraMode { choice: Some(choice), system: Some(system), ..chase(id, name, dist, pitch, 0.0, zoom) }
}

/// The other games' chase views and the port's own (`EXTRA_MODES`).
pub const EXTRA_MODES: [CameraMode; 9] = [
    CameraMode { follow: Follow::Instant, ..extra(11, "Chase Near", "MTM1 Chase Near", "mtm1", 0x2aaa as f64, 0x800 as f64, 0x6000 as f64) },
    CameraMode { follow: Follow::Instant, ..extra(12, "Chase Far", "MTM1 Chase Far", "mtm1", 0x4000 as f64, 0x1000 as f64, 0x10000 as f64) },
    CameraMode {
        follow: Follow::Instant,
        ahead_ft: 32.0,
        ..extra(13, "Goodyear Blimp", "MTM1 Goodyear Blimp", "mtm1", 0x4000 as f64, 0x3fff as f64, 0x10000 as f64)
    },
    extra(19, "Chase Near", "OMTM2 Chase Near", "omtm2", OMTM2_CHASE_NEAR, 0x800 as f64, 0x10000 as f64),
    extra(14, "Chase Far", "OMTM2 Chase Far", "omtm2", OMTM2_CHASE_FAR, 0x800 as f64, 0x10000 as f64),
    // 4x4 Evolution 2 (EVO2_EXE_ANALYSIS.md 10): Inertia, Sky Cam, Chase Near, Chase Far.
    CameraMode {
        evo_inertia: true,
        aim_ft: 5.0,
        follow_rate: Some(3.5),
        ..extra(15, "Inertia", "EVO Inertia", "evo", 0x100 as f64, 0.0, 0x10000 as f64)
    },
    CameraMode {
        follow_rate: Some(0.5),
        // Math.round(100 * Math.SQRT2 * 256)
        ..extra(16, "Sky Cam", "EVO Sky Cam", "evo", 36204.0, 0x2000 as f64, 0x10000 as f64)
    },
    CameraMode { aim_ft: 7.0, ..extra(17, "Chase Near", "EVO Chase Near", "evo", 0x1964 as f64, 0.0, 0xc000 as f64) },
    CameraMode { aim_ft: 10.0, ..extra(18, "Chase Far", "EVO Chase Far", "evo", 0x1fff as f64, 0x800 as f64, 0x10000 as f64) },
];

/// 4x4 Evolution 2's Inertia view (0x5f4840): speed share eased at 5 a second toward forward ft/s x 0.01, the eye
/// 40 s + 1 ft behind the driver's head and 5 ft over it; the head 3 ft over the origin for every vehicle.
pub const EVO_INERTIA_PER_FT_S: f64 = 0.01;
pub const EVO_INERTIA_EASE: f64 = 5.0;
pub const EVO_INERTIA_REACH: f64 = 40.0;
pub const EVO_INERTIA_BASE: f64 = 1.0;
pub const EVO_INERTIA_HEAD_FT: f64 = 3.0;

/// 4x4 Evolution 2's Hood view (EVO2_EXE_ANALYSIS.md 10.1, mode 0, `0x5f3920`), for an Evolution 1 or 2 vehicle in any
/// camera system (OMC only, user 2026-12-14; not in OpenMTM2): rigid in the body frame, at `evo_hood_eye`, looking
/// along the body, zoom 1.0 (90 degrees across).
pub const HOOD_MODE: CameraMode = CameraMode { choice: Some("EVO Hood"), system: Some("evo"), ..view(20, "Hood") };

/// The Hood view's eye in the body frame (game feet, z forward): (0, head.y + 0.667, head.z + 2.9), `head` the TRK's
/// `driverHead.initBPos` (EVO2_EXE_ANALYSIS.md 10.1).
pub fn evo_hood_eye(head: [f64; 3]) -> [f64; 3] {
    [0.0, head[1] + 0.667, head[2] + 2.9]
}

/// A vehicle's head when its TRK has no `driverHead.initBPos` (Evolution 1's older TRKs): 3 ft over the origin, the
/// head 4x42.exe's Inertia view takes for every vehicle (`EVO_INERTIA_HEAD_FT`).
pub const EVO_DEFAULT_HEAD: [f64; 3] = [0.0, EVO_INERTIA_HEAD_FT, 0.0];

/// A view by its number: the game's ten, the Inertia view, one of `EXTRA_MODES`, or the Hood view.
pub fn camera_mode(id: u32) -> Option<&'static CameraMode> {
    if (id as usize) < CAMERA_MODES.len() {
        return Some(&CAMERA_MODES[id as usize]);
    }
    if id == INERTIA_MODE.id {
        return Some(&INERTIA_MODE);
    }
    if id == HOOD_MODE.id {
        return Some(&HOOD_MODE);
    }
    EXTRA_MODES.iter().find(|m| m.id == id)
}

/// A camera system: its name and the views the Camera key steps through (`CAMERA_SYSTEMS`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraSystem {
    pub id: &'static str,
    pub name: &'static str,
    pub views: &'static [u32],
}

pub const CAMERA_SYSTEMS: [CameraSystem; 4] = [
    CameraSystem { id: "omtm2", name: "OMTM2", views: &[0, 19, 14] },
    CameraSystem { id: "mtm2", name: "MTM2", views: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9] },
    CameraSystem { id: "mtm1", name: "MTM1", views: &[0, 11, 12, 13, 4] },
    // 4x4 Evolution 2's views a slot can take, in 4x42.exe's order (the pause menu's View 1 to 3 step a slot through
    // modes 0 to 6 at 0x45bdfe, stored by 0x516240), the Window view (2) not ported: Hood, Cockpit, Inertia, Sky Cam,
    // Chase Near, Chase Far. The Hood stays only for a vehicle that has one (`CameraRig::view_list`).
    CameraSystem { id: "evo", name: "EVO", views: &[HOOD_MODE.id, 0, 15, 16, 17, 18] },
];
pub const DEFAULT_CAMERA_SYSTEM: &str = "omtm2";

/// A camera system by its id, the default for an unknown one.
pub fn camera_system(id: &str) -> &'static CameraSystem {
    CAMERA_SYSTEMS.iter().find(|s| s.id == id).unwrap_or(&CAMERA_SYSTEMS[0])
}

/// A localized camera name with the actual view's system(s), never an ambiguous bare Chase Near or Chase Far.
pub fn camera_display_name(mode: &CameraMode, strings: &crate::strings::Strings) -> String {
    let translated = strings.tr(mode.name);
    let mut name = translated.trim();
    // An installed LOC can give a generic camera name a system suffix that does not match this view.
    // Keep its wording, but replace any existing system suffix with the authoritative camera membership.
    while let Some((base, suffix)) = name.strip_suffix(')').and_then(|s| s.rsplit_once('(')) {
        if !suffix.split('/').all(|part| {
            ["OMTM2", "MTM2", "MTM1", "EVO", "OMC", "Z-mode"].iter().any(|system| part.trim().eq_ignore_ascii_case(system))
        }) {
            break;
        }
        name = base.trim_end();
    }
    if name.is_empty() {
        name = mode.name;
    }
    let systems = if mode.id == INERTIA_MODE.id {
        "OMC / Z-mode".to_string()
    } else {
        CAMERA_SYSTEMS.iter().filter(|system| system.views.contains(&mode.id))
            .map(|system| system.name).collect::<Vec<_>>().join(" / ")
    };
    format!("{name} ({systems})")
}

/// The views the Camera key steps through: the system's, and the Inertia view with `inertia`.
pub fn system_views(id: &str, inertia: bool) -> Vec<u32> {
    let mut v = camera_system(id).views.to_vec();
    if inertia {
        v.push(INERTIA_MODE.id);
    }
    v
}

/// The view a number key picks in a system (`modeForShortcut`'s index): the system's views in order, else None.
pub fn system_shortcut(id: &str, index: Option<usize>) -> Option<u32> {
    camera_system(id).views.get(index?).copied()
}

/// The mode after `mode` going forward (View) or back (Shift + View), wrapping 0 to `count - 1`.
pub fn next_mode(mode: u32, back: bool, count: u32) -> u32 {
    (mode.min(count - 1) + if back { count - 1 } else { 1 }) % count
}

/// The short camera cycle as the port first had it.
pub const DEFAULT_SHORT_VIEWS: [u32; 3] = [0, 1, 2];

/// Every view the short cycle may hold, in order: the game's ten, the Inertia view and every system's own.
pub fn short_view_choices() -> Vec<&'static CameraMode> {
    CAMERA_MODES.iter().chain(std::iter::once(&INERTIA_MODE)).chain(EXTRA_MODES.iter()).collect()
}

/// The views in the short cycle: those of `list` that are views, once each, in order; the default when none are.
pub fn short_views(list: Option<&[u32]>) -> Vec<u32> {
    let ids: Vec<u32> = match list {
        Some(l) => short_view_choices().iter().map(|m| m.id).filter(|id| l.contains(id)).collect(),
        None => Vec::new(),
    };
    if ids.is_empty() { DEFAULT_SHORT_VIEWS.to_vec() } else { ids }
}

/// The ten direct number-key slots. A custom short cycle takes priority; otherwise preserve the system shortcuts.
pub fn shortcut_views(system: &str, short: Option<&[u32]>) -> Vec<u32> {
    let mut views = match short {
        Some(list) => short_views(Some(list)),
        None => camera_system(system).views.to_vec(),
    };
    views.truncate(10);
    views
}

/// The view after `mode` in `views`, or before it going back; from a view not in the list, its first (or last).
pub fn next_in_list(mode: u32, views: &[u32], back: bool) -> u32 {
    match views.iter().position(|&v| v == mode) {
        None => {
            if back {
                views[views.len() - 1]
            } else {
                views[0]
            }
        }
        Some(i) => views[(i + if back { views.len() - 1 } else { 1 }) % views.len()],
    }
}

/// The view index a number key picks: "Digit1".."Digit9" and "Digit0" (or the keypad's) pick the ten views in order.
/// None for any other key, and for a number with Ctrl, Alt or Cmd held (`modeForShortcut`).
pub fn mode_for_shortcut(code: &str, combination: bool) -> Option<usize> {
    if combination {
        return None;
    }
    let digit = code.strip_prefix("Digit").or_else(|| code.strip_prefix("Numpad"))?;
    let n: usize = match digit.as_bytes() {
        [d] if d.is_ascii_digit() => (d - b'0') as usize,
        _ => return None,
    };
    Some(if n == 0 { 9 } else { n - 1 })
}

/// The game's lens: 90 degrees across a 4:3 screen at zoom 0x10000, 73.7 up its 480 lines (vertical, degrees).
pub fn game_fov_deg() -> f64 {
    2.0 * 0.75f64.atan() * 180.0 / PI
}
pub const GAME_FOV_ACROSS_DEG: f64 = 90.0;
pub const FOV_ACROSS_MIN: f64 = 60.0;
pub const FOV_ACROSS_MAX: f64 = 120.0;

/// The vertical base field of view of the external views for the Field of view option (degrees across a 4:3 screen).
pub fn fov_base(chase_fov: Option<f64>) -> f64 {
    match chase_fov {
        Some(across) if across.is_finite() && across != GAME_FOV_ACROSS_DEG => {
            let a = across.clamp(FOV_ACROSS_MIN, FOV_ACROSS_MAX);
            2.0 * ((a * PI / 360.0).tan() * 0.75).atan() * 180.0 / PI
        }
        _ => game_fov_deg(),
    }
}

/// The vertical field of view of a mode, degrees; the game's zoom factor scales the view plane.
pub fn fov_for(mode: u32, base_degrees: f64) -> f64 {
    if mode == 0 || mode == HOOD_MODE.id {
        return game_fov_deg();
    }
    let zoom = camera_mode(mode).map(|m| if m.zoom > 0.0 { m.zoom } else { 0x10000 as f64 }).unwrap_or(0x10000 as f64) / 0x10000 as f64;
    2.0 * ((base_degrees * PI / 360.0).tan() * zoom).atan() * 180.0 / PI
}

/// The chase camera's pitch as the player turns it: 0x4000 a second, held to 0..0x3fff.
pub const CAMERA_PITCH_RATE: f64 = 0x4000 as f64;
pub const CAMERA_PITCH_MAX: f64 = 0x3fff as f64;
pub const CAMERA_TILT_RATE: f64 = CAMERA_PITCH_RATE;
pub const CAMERA_PITCH_MIN: f64 = 0.0;

/// The pitch a mode is turned to by `pitch_by` (game angle units), held to the game's pitches.
pub fn turned_pitch(mode: u32, pitch_by: f64) -> f64 {
    (camera_mode(mode).map(|m| m.pitch).unwrap_or(0.0) + pitch_by).clamp(CAMERA_PITCH_MIN, CAMERA_PITCH_MAX)
}

/// "Camera clearance" (the port's own): feet kept over the ground, and the settling rate per second.
pub const CAMERA_CLEAR_FT: f64 = 6.0;
pub const CAMERA_SETTLE_PER_S: f64 = 2.0;
/// The steepest the clearance tilts the camera, game angle units (67.5 degrees).
pub const CAMERA_CLEAR_MAX_PITCH: f64 = 0x3000 as f64;
/// How high over the ground the line from the truck to a chase camera starts, feet, at the least (the port's own). The
/// game walks that line out from the truck's origin and stops where it meets the ground, which suits its own trucks,
/// whose origins ride 6 to 7 ft up. A low car's rides inches up (the hubs of a rally car made for 4x4 Evolution are over
/// its origin), so any rise met the line at once and left the camera inside the car. Those start from here instead.
pub const CAMERA_LINE_FT: f64 = 5.0;

/// "Follow the slope" (OMC's own, a Wreckfest-like chase camera; user 2026-12-07): how fast the camera takes up the
/// truck's slope (a share a second), the slope below which it stays level (radians, 2 degrees: bumps), the most it
/// follows (35 degrees), and how upright the truck must be for its slope to count (its up axis' height, 0.5: 60
/// degrees of roll or pitch; past that it eases back to level).
pub const SLOPE_FOLLOW_PER_S: f64 = 3.0;
pub const SLOPE_DEAD: f64 = 2.0 * PI / 180.0;
pub const SLOPE_MOST: f64 = 35.0 * PI / 180.0;
pub const SLOPE_UPRIGHT: f64 = 0.5;

/// The slope of the truck along the way the camera looks (`facing`, radians), from its body (`matrix` row-major, body
/// to world, z forward and x right), uphill positive; 0 while it is on its side or upside down. Below `SLOPE_DEAD`, 0.
pub fn truck_slope(matrix: &[f64; 9], yaw: f64, facing: f64) -> f64 {
    if matrix[4] < SLOPE_UPRIGHT {
        return 0.0;
    }
    let rel = facing - yaw;
    let (c, s) = (rel.cos(), rel.sin());
    let d = [c * matrix[2] + s * matrix[0], c * matrix[5] + s * matrix[3], c * matrix[8] + s * matrix[6]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len <= 1e-9 {
        return 0.0;
    }
    let slope = (d[1] / len).clamp(-1.0, 1.0).asin();
    if slope.abs() < SLOPE_DEAD { 0.0 } else { slope.clamp(-SLOPE_MOST, SLOPE_MOST) }
}
/// How far short of something solid the camera stops (game/mesh-ground.js `VIEW_MARGIN_FT`).
pub const VIEW_MARGIN_FT: f64 = 1.5;

/// The shortest signed turn in radians. Unlike cameras.js's signed remainder, Euclidean
/// remainder keeps the turn in [-π, π) even after the camera accumulates several revolutions.
fn turn_between(from: f64, to: f64) -> f64 {
    (to - from + PI).rem_euclid(2.0 * PI) - PI
}

/// A placed camera: where it is, the point it looks at, and the Inertia or special views' zoom factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPlace {
    pub position: [f64; 3],
    pub target: [f64; 3],
    pub zoom: Option<f64>,
}

/// The look (camera_look.rs), radians.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Look {
    pub yaw: f64,
    pub pitch: f64,
}

/// Whether a point (game feet) is inside something solid.
pub type SolidFn<'a> = &'a dyn Fn(f64, f64, f64) -> bool;
/// The share of the line from the first point to the second at which something solid stands, or None.
pub type BlockedFn<'a> = &'a dyn Fn([f64; 3], [f64; 3]) -> Option<f64>;

/// Highest elevated surface at x,z below a local elevation limit.
pub type DeckFn<'a> = &'a dyn Fn(f64, f64, f64) -> Option<f64>;

/// What `ChaseCamera::update` takes beyond the truck and the ground.
pub struct ChaseOptions<'a> {
    /// Swings the camera round the truck (radians): the View Left and Right keys, the replay's rotate.
    pub turn: f64,
    /// Stretches the distance: the wheel's zoom.
    pub scale: f64,
    /// The truck's speed, ft/s, which the Inertia views follow.
    pub speed_ft: f64,
    /// Turns the camera up or down from the mode's pitch, game angle units.
    pub pitch_by: f64,
    /// "Camera clearance": feet kept over the ground; 0 is the game's rule.
    pub clear_ft: f64,
    pub look: Option<Look>,
    /// A point inside a ground box (game/ground-boxes.js `createBoxSolid`).
    pub solid: Option<SolidFn<'a>>,
    /// The share of the line from the truck to the camera at which something solid stands (game/mesh-ground.js).
    pub blocked: Option<BlockedFn<'a>>,
    pub inertia_lens: bool,
    /// The race's surface models' `segment_hit` (omc-assets `surface_models`) and `matrix` the truck's (row-major, body
    /// to world): Community Patch 4 beta 0.54 hotfix 4's chase camera on a loop and its line of sight
    /// (CP4_EXE_ANALYSIS.md 21.3, 21.4; crate::surface_models).
    pub surfaces: Option<BlockedFn<'a>>,
    pub deck: Option<DeckFn<'a>>,
    pub matrix: Option<[f64; 9]>,
    /// "Follow the slope": the camera keeps its angle to the truck up and down hills (needs `matrix`).
    pub follow_slope: bool,
    pub advanced_follow_hill: bool,
    /// The truck's size against its own (Tiny trucks): seen from that share of the distance, aimed at that share of the
    /// height.
    pub truck_scale: f64,
}

impl Default for ChaseOptions<'_> {
    fn default() -> Self {
        ChaseOptions {
            turn: 0.0,
            scale: 1.0,
            speed_ft: 0.0,
            pitch_by: 0.0,
            clear_ft: 0.0,
            look: None,
            solid: None,
            blocked: None,
            inertia_lens: false,
            surfaces: None,
            deck: None,
            matrix: None,
            follow_slope: false,
            advanced_follow_hill: false,
            truck_scale: 1.0,
        }
    }
}

/// A chase camera's state: the smoothed heading and what eases (`createChaseCamera`).
#[derive(Debug, Clone, Default)]
pub struct ChaseCamera {
    heading: Option<f64>,
    last_mode: Option<u32>,
    settle: f64,
    inertia: Option<(f64, f64)>,
    lifted: Option<f64>,
    last_pitch: Option<f64>,
    evo_share: Option<f64>,
    loop_view: LoopView,
    /// "Follow the slope": the truck's slope as the camera has taken it up so far, radians.
    slope: Option<f64>,
    preview: Option<(f64, f64)>,
    previous_pos: Option<[f64; 3]>,
}

// Angles in radians, distances in feet. A short cross-track filter rejects narrow ruts.
// Measure the change of grade separately so the camera rises as the crest approaches.
fn hill_preview(pos: [f64; 3], prev: Option<[f64; 3]>, facing: f64, speed: f64, dt: f64,
                height: &dyn Fn(f64, f64) -> f64, deck: Option<DeckFn<'_>>) -> (f64, f64) {
    let (dx, dz) = facing.sin_cos();
    let road = |x, z, ceiling| {
        let ground = height(x, z);
        match deck.and_then(|f| f(x, z, ceiling)) {
            Some(y) if y > ground => (y, true),
            _ => (ground, false),
        }
    };
    let sample = |d: f64, ceiling: f64| {
        let x = pos[0] + dx * d;
        let z = pos[2] + dz * d;
        let (center, elevated) = road(x, z, ceiling);
        let side = |offset: f64| {
            let (y, edge) = road(x + dz * offset, z - dx * offset, ceiling);
            // A side probe can hang off a deck while the center is still on it.
            if (elevated || edge) && (center - y).abs() > 4.0 { center } else { y }
        };
        (2.0 * center + side(3.0) + side(-3.0)) * 0.25
    };
    let reach = (42.0 + speed.abs() * 0.75).min(128.0);
    let h = sample(0.0, pos[1]);
    // Walk the current road level forward. A high crossing cannot pull a
    // low road up, and a rising approach can reach a deck above the truck.
    let advance = |start: f64, mut level: f64| {
        let half = reach * 0.5;
        let steps = (half / 8.0).ceil() as usize;
        for i in 1..steps {
            let d = start + half * i as f64 / steps as f64;
            level = road(pos[0] + dx*d, pos[2] + dz*d, level + 5.0).0;
        }
        sample(start + half, level + 5.0)
    };
    let mid = advance(0.0, h);
    let end = advance(reach * 0.5, mid);
    if ![h, mid, end].iter().all(|x| x.is_finite()) {
        return (0.0, 0.0);
    }
    let near = (mid - h).atan2(reach * 0.5);
    let far = (end - mid).atan2(reach * 0.5);
    let crest = (near - far - 0.07).clamp(0.0, 0.85);
    let mut grade = 0.56 * near + 0.44 * far - 0.38 * crest;
    // Well above ground, estimate touchdown from observed travel, independent of chassis pitch.
    let air = smooth((pos[1] - h - 9.0) / 10.0);
    if let Some(p) = prev.filter(|_| air > 0.0 && dt > 0.0001 && dt < 0.2) {
        let [vx, vy, vz] = std::array::from_fn(|i| (pos[i] - p[i]) / dt);
        let v = vx.hypot(vz);
        if v > 5.0 && v < 300.0 && vy.abs() < 180.0 && vx * dx + vz * dz > v * 0.5 {
            for i in 1..=20 {
                let t = i as f64 * 0.1;
                let previous_t = t - 0.1;
                let ceiling = pos[1] + vy * previous_t - 16.1 * previous_t * previous_t;
                let y = road(pos[0] + vx * t, pos[2] + vz * t, ceiling).0;
                if pos[1] + vy * t - 16.1 * t * t <= y + 5.0 || i == 20 {
                    if y.is_finite() {
                        grade += air * ((y + 5.0 - pos[1]).atan2(v * t) - grade);
                    }
                    break;
                }
            }
        }
    }
    grade = grade.clamp(-0.85, SLOPE_MOST);
    grade *= smooth((grade.abs() - 0.025) / 0.065);
    (grade, (grade * 0.32).clamp(-0.055, 0.14))
}

impl ChaseCamera {
    pub fn new() -> ChaseCamera {
        ChaseCamera::default()
    }

    pub fn reset(&mut self) {
        *self = ChaseCamera::default();
    }

    /// Places the camera for a truck at `pos` (game feet) heading `yaw`; `height(x, z)` is the ground's height. The
    /// camera stays above it, first by tilting up and then by moving in, as the game does. None for a mode that is
    /// not a chase view.
    pub fn update(&mut self, mode: u32, pos: [f64; 3], yaw: f64, height: &dyn Fn(f64, f64) -> f64, dt: f64, o: &ChaseOptions) -> Option<CameraPlace> {
        let m = camera_mode(mode).filter(|m| m.dist > 0.0)?;
        // Choosing a view arms a two second timer (0x52b780); only the heading takes time to catch up.
        if self.last_mode != Some(mode) {
            self.last_mode = Some(mode);
            self.settle = 2.0;
            self.preview = None;
            self.previous_pos = None;
            self.lifted = None;
            self.slope = None;
        }
        let wanted = yaw + angle(m.offset) + o.turn;
        let heading = match self.heading {
            None => wanted,
            Some(h) if m.id == 5 || m.id == 9 => {
                // The front views ease the heading only until the timer runs out or it has nearly caught up; after
                // that they hold it rigidly (0x52b110).
                self.settle -= dt;
                let gap = turn_between(h, wanted);
                if self.settle > 0.0 && gap.abs() >= (0x100 as f64 / 65536.0) * PI * 2.0 {
                    h + gap * (4.0 * dt).min(1.0)
                } else {
                    self.settle = 0.0;
                    wanted
                }
            }
            Some(_) if m.follow == Follow::Instant => wanted,
            Some(h) => h + turn_between(h, wanted) * (m.follow_rate.unwrap_or(4.0) * dt).min(1.0),
        };
        self.heading = Some(heading);
        let origin = pos;
        let mut pos = pos;
        if m.aim_ft != 0.0 {
            pos[1] += m.aim_ft * o.truck_scale;
        }
        // A view that looks ahead of the truck (MTM1's Goodyear Blimp) stands over that point instead.
        if m.ahead_ft != 0.0 {
            let ahead = m.ahead_ft * o.truck_scale;
            pos = [pos[0] + yaw.sin() * ahead, pos[1], pos[2] + yaw.cos() * ahead];
        }
        let scale = o.scale * o.truck_scale;
        let mut dist = (m.dist / 256.0) * scale;
        let mut zoom = None;
        if m.inertia {
            // Eased, about a second to settle.
            let want = inertia_view(o.speed_ft, o.inertia_lens);
            let k = (1.5 * dt).min(1.0);
            let mut i = self.inertia.unwrap_or(want);
            i.0 += (want.0 - i.0) * k;
            i.1 += (want.1 - i.1) * k;
            self.inertia = Some(i);
            dist = i.0 * scale;
            zoom = Some(i.1);
        }
        let mut evo_pitch = 0.0;
        if m.evo_inertia {
            let want = (o.speed_ft * EVO_INERTIA_PER_FT_S).max(0.0);
            let s = match self.evo_share {
                None => want,
                Some(s) => s + (want - s) * (EVO_INERTIA_EASE * dt).min(1.0),
            };
            self.evo_share = Some(s);
            let back = EVO_INERTIA_REACH * s + EVO_INERTIA_BASE;
            dist = back.hypot(EVO_INERTIA_HEAD_FT) * scale;
            evo_pitch = EVO_INERTIA_HEAD_FT.atan2(back);
        }
        let look = o.look.unwrap_or_default();
        let base_pitch = angle(if o.pitch_by != 0.0 { turned_pitch(mode, o.pitch_by) } else { m.pitch });
        let player_pitch = (base_pitch + evo_pitch + look.pitch).clamp(angle(CAMERA_PITCH_MIN), angle(CAMERA_PITCH_MAX));
        let facing = heading + look.yaw;
        // "Follow the slope": the camera keeps its angle to the truck, not to the horizon. Uphill it drops (below the
        // horizon as far as the slope), downhill it rises; eased, so bumps and landings do not shake it.
        // Sample the rendered terrain before resolving clearance and line of sight.
        // Keep the original orbit for front, side and aerial views. Fade out during manual turns.
        let advanced = o.advanced_follow_hill && matches!(mode, 1 | 2 | 8 | 10..=12 | 14 | 15 | 17..=19);
        let mut aim = 0.0;
        let slope = if advanced {
            let blend = smooth(((facing - yaw).cos() - 0.25) / 0.65);
            let (grade, bias) = hill_preview(origin, self.previous_pos, facing, o.speed_ft, dt, height, o.deck);
            self.previous_pos = Some(origin);
            let (old, old_bias) = self.preview.unwrap_or((grade, bias));
            let rate = if grade < old { 7.0 } else { 4.5 };
            let k = 1.0 - (-dt.max(0.0) * rate / 0.75).exp();
            let eased = old + (grade - old) * k;
            let framing = old_bias + (bias - old_bias) * k;
            self.preview = Some((eased, framing));
            self.slope = None;
            aim = framing * blend;
            eased * blend
        } else {
            self.previous_pos = None;
            self.preview = None;
            match (o.follow_slope, o.matrix.as_ref()) {
                (true, Some(matrix)) => {
                    let want = truck_slope(matrix, yaw, facing);
                    let s = match self.slope {
                        None => want,
                        Some(s) => s + (want - s) * (SLOPE_FOLLOW_PER_S * dt).min(1.0),
                    };
                    self.slope = Some(s);
                    s
                }
                _ => {
                    self.slope = None;
                    0.0
                }
            }
        };
        let pitch = (player_pitch - slope).clamp(angle(CAMERA_PITCH_MIN) - slope.max(0.0), angle(CAMERA_PITCH_MAX));
        let at = |t: f64, p: f64| [pos[0] - facing.sin() * p.cos() * t, pos[1] + p.sin() * t, pos[2] - facing.cos() * p.cos() * t];
        // Tilt up in 0x200 steps (at most 0x3fff) until the camera at full distance is over the ground, or `clear` feet
        // over it; `most` caps the pitch. Returns the tilt and whether it got there.
        let raise = |clear: f64, most: f64| -> (f64, bool) {
            let mut tilt = pitch;
            let mut extra = 0.0;
            for _ in 0..32 {
                if pitch + angle(extra) > most {
                    return (tilt, false);
                }
                tilt = pitch + angle(extra);
                let c = at(dist, tilt);
                if height(c[0], c[2]) + clear <= c[1] {
                    return (tilt, true);
                }
                if extra + 0x200 as f64 > 0x3fff as f64 {
                    break;
                }
                extra += 0x200 as f64;
            }
            (tilt, false)
        };
        let (mut tilt, _) = raise(0.0, f64::INFINITY);
        // With a clearance the camera tilts on to clear the ground by that much, no steeper than the cap, rising at
        // once and settling back slowly.
        if o.clear_ft > 0.0 {
            let (lift, clear) = raise(o.clear_ft, angle(CAMERA_CLEAR_MAX_PITCH));
            if clear && lift > tilt {
                tilt = lift;
            }
            // A pitch the player changed (a tilt, a look) is followed at once, down as fast as up.
            if self.last_pitch.is_some_and(|lp| (player_pitch - lp).abs() > 1e-6) {
                self.lifted = None;
            }
            let lifted = match self.lifted {
                Some(l) if tilt <= l => l + (tilt - l) * (CAMERA_SETTLE_PER_S * dt).min(1.0),
                _ => tilt,
            };
            self.lifted = Some(lifted);
            tilt = lifted;
        }
        self.last_pitch = Some(player_pitch);
        // Then the largest of 32 steps along the ray that is still over the ground (the game's rule). A ground box
        // counts once the line has been out of every box.
        // A low truck's line starts `CAMERA_LINE_FT` over the ground, and comes down to the camera's own place at its far end.
        let lift = (height(pos[0], pos[2]) + CAMERA_LINE_FT - pos[1]).max(0.0);
        let along = |s: f64| {
            let mut c = at(s, tilt);
            if lift > 0.0 && dist > 0.0 {
                c[1] += lift * (1.0 - s / dist);
            }
            c
        };
        let from = along(0.0);
        let mut t = dist;
        let mut clear_of_boxes = !o.solid.is_some_and(|s| s(from[0], from[1], from[2]));
        for i in 1..=32 {
            let c = along((dist * i as f64) / 32.0);
            if c[1] < height(c[0], c[2]) {
                t = (dist * (i - 1) as f64) / 32.0;
                break;
            }
            let Some(solid) = o.solid else { continue };
            if !solid(c[0], c[1], c[2]) {
                clear_of_boxes = true;
            } else if clear_of_boxes {
                t = (dist * (i - 1) as f64) / 32.0;
                break;
            }
        }
        if let (Some(blocked), true) = (o.blocked, t > 0.0) {
            if let Some(f) = blocked(from, along(t)) {
                t = (f * t - VIEW_MARGIN_FT).max(0.0);
            }
        }
        let mut position = along(t);
        // CP4 beta 0.54 hotfix 4 (21.4): over a surface model and tipped past the vertical, the view swings into the
        // truck's own frame, so it follows round a loop; then (21.3) the line from just over the truck is kept clear.
        match (o.surfaces, &o.matrix) {
            (Some(surfaces), Some(matrix)) => {
                let offset = angle(m.offset) + o.turn + look.yaw;
                let (share, swing) =
                    self.loop_view.update(&LoopViewInput { pos, matrix, dist, pitch: tilt, offset, dt, blocked: Some(surfaces) });
                if let (true, Some(swing)) = (share > 0.0, swing) {
                    position = std::array::from_fn(|k| position[k] + (swing[k] - position[k]) * share);
                }
                position = clear_sight(Some(surfaces), pos, position);
            }
            (None, _) => self.loop_view.reset(),
            _ => {}
        }
        // Keep the truck close to centre even with a short, obstructed camera arm.
        let mut target = pos;
        if aim != 0.0 {
            target[1] += (position[0] - pos[0]).hypot(position[2] - pos[2]) * aim.tan();
        }
        Some(CameraPlace { position, target, zoom })
    }
}

/// The cockpit's eye in the truck's own frame, feet: 4 up and 1 forward of the truck's origin (0x553cf0).
pub const COCKPIT_EYE: [f64; 3] = [0.0, 4.0, 1.0];

/// The field of view that goes with the game's zoom factor in the two special views.
pub fn zoom_to_fov(zoom: f64, base_degrees: f64) -> f64 {
    2.0 * ((base_degrees * PI / 360.0).tan() * zoom).atan() * 180.0 / PI
}

/// The special views' zoom from their horizontal distance to the truck: 65536 / (distance x 0.0625), held to
/// 0x1000..0x8000, as a factor.
pub fn distance_zoom(horizontal_ft: f64) -> f64 {
    (65536.0 / (horizontal_ft * 0.0625).max(1e-9)).clamp(0x1000 as f64, 0x8000 as f64) / 65536.0
}

/// The camera's view of `target` from `position`: yaw and pitch clamped as the game does, plus the zoom.
fn look_from(position: [f64; 3], target: [f64; 3], max_pitch: f64) -> CameraPlace {
    let (dx, dy, dz) = (target[0] - position[0], target[1] - position[1], target[2] - position[2]);
    let horizontal = dx.hypot(dz);
    let yaw = dx.atan2(dz);
    let pitch = (-dy).atan2(horizontal).clamp(-max_pitch, max_pitch);
    let reach = 100.0;
    CameraPlace {
        position,
        zoom: Some(distance_zoom(horizontal)),
        target: [
            position[0] + yaw.sin() * pitch.cos() * reach,
            position[1] - pitch.sin() * reach,
            position[2] + yaw.cos() * pitch.cos() * reach,
        ],
    }
}

/// A course straight's ends, feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Straight {
    pub start_ft: [f64; 3],
    pub end_ft: [f64; 3],
}

/// The average of the course's straights' midpoints, feet (the game's `0x730728`).
pub fn course_centroid(course: &[Straight]) -> Option<[f64; 3]> {
    if course.is_empty() {
        return None;
    }
    let mut sum = [0.0; 3];
    for g in course {
        for k in 0..3 {
            sum[k] += (g.start_ft[k] + g.end_ft[k]) / 2.0;
        }
    }
    Some(sum.map(|v| v / course.len() as f64))
}

/// BlimpCam (0x52c280): 100 ft from the truck on the line to a point 1000 ft above the course's centre, looking back
/// at it (pitch within 67.5 degrees), zoomed by its horizontal distance.
pub const BLIMP_CAM_HEIGHT_FT: f64 = 1000.0;
pub const BLIMP_CAM_REACH_FT: f64 = 100.0;
pub fn blimp_camera(truck_pos: [f64; 3], centroid: [f64; 3]) -> CameraPlace {
    let high = [centroid[0], centroid[1] + BLIMP_CAM_HEIGHT_FT, centroid[2]];
    let d = [high[0] - truck_pos[0], high[1] - truck_pos[1], high[2] - truck_pos[2]];
    let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let k = if length > BLIMP_CAM_REACH_FT { BLIMP_CAM_REACH_FT / length } else { 1.0 };
    let position = [truck_pos[0] + d[0] * k, truck_pos[1] + d[1] * k, truck_pos[2] + d[2] * k];
    look_from(position, truck_pos, (0x3000 as f64 / 65536.0) * PI * 2.0)
}

/// Without a course the BlimpCam looks down from above and behind.
pub fn blimp_camera_no_course(pos: [f64; 3], yaw: f64, height: &dyn Fn(f64, f64) -> f64) -> CameraPlace {
    let position = [pos[0] - yaw.sin() * 160.0, (pos[1] + 250.0).max(height(pos[0], pos[2]) + 40.0), pos[2] - yaw.cos() * 160.0];
    CameraPlace { position, target: pos, zoom: Some(1.0) }
}

/// RaceCam (0x52ba90): on the straight the truck is heading for, a quarter of the way along it (the middle of a
/// straight longer than 320 ft when the truck is nearer the middle than the start), at least 14 ft over the highest
/// ground between it and the truck, and no farther than the view allows. `segment` is the truck's index in the course
/// with the arcs in (straights at the even places); `view_cells` the view range in cells.
pub fn race_camera(straights: &[Straight], truck_pos: [f64; 3], segment: usize, height: &dyn Fn(f64, f64) -> f64, view_cells: f64) -> Option<CameraPlace> {
    if straights.is_empty() {
        return None;
    }
    let k = (if segment.is_multiple_of(2) { segment / 2 } else { segment.div_ceil(2) }) % straights.len();
    let (a, b) = (straights[k].start_ft, straights[k].end_ft);
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let mut spot = [a[0] + d[0] * 0.25, a[1] + d[1] * 0.25, a[2] + d[2] * 0.25];
    let dist = |p: [f64; 3], q: [f64; 3]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
    if (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() > 320.0 {
        let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0];
        if dist(truck_pos, mid) < dist(truck_pos, a) {
            spot = mid;
        }
    }
    // Over the highest ground along the line of sight, plus 14 ft.
    let mut top = f64::NEG_INFINITY;
    for i in 0..10 {
        let t = i as f64 / 10.0;
        top = top.max(height(spot[0] + (truck_pos[0] - spot[0]) * t, spot[2] + (truck_pos[2] - spot[2]) * t));
    }
    if spot[1] < top + 14.0 {
        spot[1] = top + 14.0;
    }
    let v = [spot[0] - truck_pos[0], spot[1] - truck_pos[1], spot[2] - truck_pos[2]];
    let (horizontal, limit) = (v[0].hypot(v[2]), (view_cells - 2.0) * 32.0);
    if horizontal > limit {
        let s = limit / horizontal;
        spot = [truck_pos[0] + v[0] * s, truck_pos[1] + v[1] * s, truck_pos[2] + v[2] * s];
    }
    Some(look_from(spot, truck_pos, (0x37ff as f64 / 65536.0) * PI * 2.0))
}

/// Community Patch 3's chase-view mirror figures: width percent, height percent of the width, the drag race's width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MirrorFigures {
    pub pct: f64,
    pub aspect: f64,
    pub drag_pct: f64,
}
pub const CHASE_MIRROR: MirrorFigures = MirrorFigures { pct: 25.0, aspect: 30.0, drag_pct: 16.0 };
pub const CHASE_MIRROR_SMALL: MirrorFigures = MirrorFigures { pct: 16.0, aspect: 30.0, drag_pct: 12.0 };

/// The figures for the `chaseMirrorSize` setting: "small" or anything else (CP3's).
pub fn chase_mirror_figures(size: Option<&str>) -> MirrorFigures {
    if size == Some("small") { CHASE_MIRROR_SMALL } else { CHASE_MIRROR }
}

/// The mirror's rectangle in screen pixels: x, top, w, h.
pub fn chase_mirror_rect(size: (f64, f64), drag: bool, f: MirrorFigures) -> (f64, f64, f64, f64) {
    let pct = if drag && f.drag_pct > 0.0 { f.drag_pct } else { f.pct };
    let w = js_round(pct * size.0 / 100.0);
    let h = if f.aspect >= 1.0 { js_round(w * f.aspect / 100.0) } else { js_round(pct * size.0 / 400.0) };
    (js_round((size.0 - w) / 2.0), (size.1 / 32.0).floor(), w, h)
}

fn js_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(_: f64, _: f64) -> f64 {
        0.0
    }
    fn near(a: f64, b: f64, e: f64) {
        assert!((a - b).abs() < e, "{a} vs {b}");
    }
    fn place(mode: u32, pos: [f64; 3], yaw: f64, h: &dyn Fn(f64, f64) -> f64, o: &ChaseOptions) -> [f64; 3] {
        ChaseCamera::new().update(mode, pos, yaw, h, 0.016, o).unwrap().position
    }
    fn plain() -> ChaseOptions<'static> {
        ChaseOptions::default()
    }

    #[test]
    fn preview_anticipates_both_breaks_while_truck_is_level() {
        let p = [0.0, 5.0, 0.0];
        let o = ChaseOptions { advanced_follow_hill: true, clear_ft: 6.0, speed_ft: 60.0, ..plain() };
        let base = place(2, p, 0.0, &flat, &o);
        let rise = |_: f64, z: f64| (z - 12.0).max(0.0) * 0.5;
        let up = ChaseCamera::new().update(2, p, 0.0, &rise, 0.016, &o).unwrap();
        assert!(up.position[1] < base[1] && up.target[1] > p[1]);
        let down = place(2, p, 0.0, &|x,z| -rise(x,z), &o);
        assert!(down[1] > base[1] + 6.0);
        // The line to the road 60 feet ahead clears the lip at z=12.
        let lip = |a: [f64;3]| a[1] + (-24.0-a[1])*(12.0-a[2])/(60.0-a[2]);
        assert!(lip(base) < 0.0 && lip(down) > 0.0);
    }

    #[test]
    fn preview_follows_bridge_level_and_preserves_the_exit() {
        let deck = |x: f64, z: f64, ceiling: f64| {
            (x.abs() <= 10.0 && z <= 100.0 && ceiling >= 30.0).then_some(30.0)
        };
        let preview = |x, y, z| hill_preview([x, y, z], Some([x, y, z - 1.0]),
            0.0, 60.0, 1.0 / 60.0, &flat, Some(&deck)).0;
        assert_eq!(preview(0.0, 35.0, 0.0), 0.0);
        assert_eq!(preview(9.0, 35.0, 0.0), 0.0);
        assert_eq!(preview(0.0, 5.0, 0.0), 0.0);
        assert!(preview(0.0, 35.0, 45.0) < -0.1);
    }

    #[test]
    fn preview_reach_and_view_selection() {
        let h = |_: f64, z: f64| -(z - 55.0).max(0.0);
        let p = [0.0, 5.0, 0.0];
        let mut o = ChaseOptions { advanced_follow_hill: true, ..plain() };
        let base = place(1, p, 0.0, &h, &o);
        assert_eq!(base, place(1, p, 0.0, &h, &plain()));
        o.speed_ft = 90.0;
        assert!(place(1, p, 0.0, &h, &o)[1] > base[1] + 2.0);
        for mode in [5,6,7,9,13,16] {
            assert_eq!(place(mode,p,0.0,&h,&o), place(mode,p,0.0,&h,&plain()));
        }
    }

    #[test]
    fn preview_air_uses_velocity_and_ignores_body_pitch() {
        let flight = |pitch| {
            let mut cam = ChaseCamera::new();
            let o = ChaseOptions { matrix: Some(pitched(pitch)), advanced_follow_hill: true, follow_slope: true, ..plain() };
            for i in 0..10 {
                cam.update(2, [0.0, 30.0, i as f64], 0.0, &flat, 1.0/60.0, &o);
            }
            cam.preview.unwrap().0
        };
        assert!(flight(30.0) < -0.1);
        assert_eq!(flight(30.0), flight(-30.0));
    }

    /// A truck pitched nose up by `deg` degrees, heading +z (row-major, body to world).
    fn pitched(deg: f64) -> [f64; 9] {
        let (s, c) = (deg.to_radians().sin(), deg.to_radians().cos());
        [1.0, 0.0, 0.0, 0.0, c, s, 0.0, -s, c]
    }

    #[test]
    fn the_trucks_slope_along_the_view() {
        assert_eq!(truck_slope(&pitched(0.0), 0.0, 0.0), 0.0);
        assert!((truck_slope(&pitched(20.0), 0.0, 0.0) - 20f64.to_radians()).abs() < 1e-9);
        assert!((truck_slope(&pitched(-15.0), 0.0, 0.0) + 15f64.to_radians()).abs() < 1e-9);
        assert_eq!(truck_slope(&pitched(1.0), 0.0, 0.0), 0.0, "a bump under the dead band");
        assert!((truck_slope(&pitched(60.0), 0.0, 0.0) - SLOPE_MOST).abs() < 1e-9, "held to the most it follows");
        assert_eq!(truck_slope(&pitched(180.0), 0.0, 0.0), 0.0, "upside down: level");
        assert!(truck_slope(&pitched(20.0), 0.0, PI / 2.0).abs() < 1e-9, "looking across a slope: level");
    }

    /// Up a 20 degree hill the settled camera sits 20 degrees lower than MTM2's, at the same angle to the truck as on
    /// the flat; on the flat, following the slope changes nothing.
    #[test]
    fn following_the_slope_keeps_the_angle_to_the_truck() {
        let deep = |_: f64, _: f64| -1000.0;
        let pos = [0.0, 0.0, 0.0];
        let settle = |m: [f64; 9], follow: bool| {
            let mut cam = ChaseCamera::new();
            let o = ChaseOptions { matrix: Some(m), follow_slope: follow, ..plain() };
            let mut last = [0.0; 3];
            for _ in 0..300 {
                last = cam.update(2, pos, 0.0, &deep, 1.0 / 60.0, &o).unwrap().position;
            }
            last
        };
        let elevation = |c: [f64; 3]| (c[1] - pos[1]).atan2((c[0] - pos[0]).hypot(c[2] - pos[2]));
        let flat_off = settle(pitched(0.0), false);
        let flat_on = settle(pitched(0.0), true);
        assert_eq!(flat_off, flat_on);
        let hill_off = settle(pitched(20.0), false);
        let hill_on = settle(pitched(20.0), true);
        assert!((elevation(hill_off) - elevation(flat_off)).abs() < 1e-9, "MTM2's camera ignores the hill");
        assert!((elevation(hill_on) - (elevation(flat_off) - 20f64.to_radians())).abs() < 1e-3);
        let down_on = settle(pitched(-20.0), true);
        assert!((elevation(down_on) - (elevation(flat_off) + 20f64.to_radians())).abs() < 1e-3);
    }

    /// The slope is taken up over a few tenths of a second, not at once.
    #[test]
    fn the_slope_is_eased_in() {
        let deep = |_: f64, _: f64| -1000.0;
        let mut cam = ChaseCamera::new();
        let flat = ChaseOptions { matrix: Some(pitched(0.0)), follow_slope: true, ..plain() };
        let level = cam.update(2, [0.0; 3], 0.0, &deep, 1.0 / 60.0, &flat).unwrap().position;
        let hill = ChaseOptions { matrix: Some(pitched(20.0)), follow_slope: true, ..plain() };
        let next = cam.update(2, [0.0; 3], 0.0, &deep, 1.0 / 60.0, &hill).unwrap().position;
        let settled = (0..300).map(|_| cam.update(2, [0.0; 3], 0.0, &deep, 1.0 / 60.0, &hill).unwrap().position).last().unwrap();
        assert!(next[1] < level[1] && next[1] > settled[1], "one frame moves it a little way only");
    }

    // tests/cameras.test.mjs
    #[test]
    fn ten_views_in_the_exes_order() {
        let names: Vec<_> = CAMERA_MODES.iter().map(|m| m.name).collect();
        assert_eq!(
            names,
            ["Cockpit", "Chase Near", "Chase Far", "BlimpCam", "RaceCam", "Chase Front", "Chase Left", "Chase Right", "Chase Big Rear", "Chase Big Front"]
        );
        assert_eq!(next_mode(9, false, 10), 0);
        assert_eq!(next_mode(0, true, 10), 9);
    }

    #[test]
    fn chase_near_sits_behind_and_up() {
        let p = ChaseCamera::new().update(1, [100.0, 10.0, 200.0], 0.0, &flat, 0.016, &plain()).unwrap();
        let (d, pitch) = (0x1555 as f64 / 256.0, angle(0x800 as f64));
        near(p.position[0], 100.0, 1e-6);
        near(p.position[2], 200.0 - d * pitch.cos(), 1e-6);
        near(p.position[1], 10.0 + d * pitch.sin(), 1e-6);
        assert_eq!(p.target, [100.0, 10.0, 200.0]);
    }

    #[test]
    fn far_left_right_front() {
        let low = |_: f64, _: f64| -1000.0;
        let at = |m: u32| place(m, [0.0; 3], 0.0, &low, &plain());
        near(at(2)[2], 2.0 * at(1)[2], 1e-3);
        assert!(at(6)[0] < -20.0, "left of a truck facing +z is -x");
        assert!(at(7)[0] > 20.0);
        assert!(at(5)[2] > 20.0, "front is ahead of it");
        assert!(at(8)[1] > at(1)[1], "Big Rear is tilted up more");
    }

    #[test]
    fn chase_far_takes_the_short_turn_after_multiple_revolutions() {
        for mode in [2, 14] {
            for sign in [1.0, -1.0] {
                let heading = sign * 716_f64.to_radians();
                let mut cam = ChaseCamera { heading: Some(heading), ..ChaseCamera::new() };
                cam.update(mode, [0.0; 3], sign * 1_f64.to_radians(), &flat, 1.0 / 60.0, &plain());
                // At 4 per second the first frame closes 1/15 of the five-degree gap.
                near((cam.heading.unwrap() - heading).to_degrees(), sign * 5.0 / 15.0, 1e-9);
            }
        }
    }

    #[test]
    fn a_tiny_truck_is_seen_from_a_quarter_of_the_distance() {
        // tests/tiny.test.mjs
        let flat = |_: f64, _: f64| -1000.0;
        let at = |s: f64| ChaseCamera::new().update(1, [0.0; 3], 0.0, &flat, 0.1, &ChaseOptions { truck_scale: s, ..plain() }).unwrap().position;
        let (full, tiny) = (at(1.0), at(0.25));
        for k in 0..3 {
            assert!((tiny[k] - full[k] / 4.0).abs() < 1e-6, "{tiny:?} against {full:?}");
        }
    }

    #[test]
    fn the_heading_follows_at_4_per_second() {
        let mut cam = ChaseCamera::new();
        cam.update(1, [0.0; 3], 0.0, &flat, 0.016, &plain());
        let turned = cam.update(1, [0.0; 3], PI / 2.0, &flat, 0.1, &plain()).unwrap().position;
        let direct = ChaseCamera::new().update(1, [0.0; 3], PI / 2.0, &flat, 0.1, &plain()).unwrap().position;
        assert!((turned[0] - direct[0]).hypot(turned[2] - direct[2]) > 5.0);
    }

    #[test]
    fn tilted_then_pulled_in_over_a_hill() {
        let hill = |_: f64, z: f64| if z < -10.0 { 40.0 } else { 0.0 };
        let p = place(1, [0.0, 10.0, 0.0], 0.0, &hill, &plain());
        assert!(p[1] >= hill(p[0], p[2]) || p[2].abs() < 1.0);
    }

    #[test]
    fn zoom_and_fov() {
        let base = game_fov_deg();
        near(fov_for(2, base), 73.7397952917, 1e-6);
        near(fov_for(2, base), fov_for(0, base), 1e-9);
        assert!(fov_for(8, base) < fov_for(1, base) && fov_for(1, base) < fov_for(2, base));
        near(2.0 * ((fov_for(1, base) * PI / 360.0).tan() / 0.75).atan() * 180.0 / PI, 73.7397952917, 1e-6);
    }

    #[test]
    fn the_field_of_view_option() {
        near(fov_base(None), game_fov_deg(), 1e-12);
        near(fov_base(Some(90.0)), game_fov_deg(), 1e-12);
        assert!(fov_base(Some(100.0)) > game_fov_deg() && fov_base(Some(70.0)) < game_fov_deg());
        near(fov_base(Some(500.0)), fov_base(Some(120.0)), 1e-12);
    }

    #[test]
    fn the_courses_centre() {
        let course = [
            Straight { start_ft: [0.0, 10.0, 0.0], end_ft: [100.0, 10.0, 0.0] },
            Straight { start_ft: [100.0, 30.0, 100.0], end_ft: [100.0, 30.0, 300.0] },
        ];
        assert_eq!(course_centroid(&course), Some([75.0, 20.0, 100.0]));
        assert_eq!(course_centroid(&[]), None);
    }

    #[test]
    fn distance_zoom_is_held() {
        near(distance_zoom(100.0), 65536.0 / 6.25 / 65536.0, 1e-6);
        assert_eq!(distance_zoom(1000.0), 0x1000 as f64 / 65536.0);
        assert_eq!(distance_zoom(5.0), 0x8000 as f64 / 65536.0);
        assert!(zoom_to_fov(0.16, game_fov_deg()) < 14.0 && zoom_to_fov(0.5, game_fov_deg()) < zoom_to_fov(1.0, game_fov_deg()));
    }

    #[test]
    fn blimp_cam() {
        let v = blimp_camera([2000.0, 100.0, 0.0], [0.0, 100.0, 0.0]);
        let away = ((v.position[0] - 2000.0).powi(2) + (v.position[1] - 100.0).powi(2) + v.position[2].powi(2)).sqrt();
        near(away, 100.0, 1e-6);
        assert!(v.position[0] < 2000.0 && v.position[1] > 100.0);
        let over = blimp_camera([0.0, 100.0, 0.0], [0.0, 100.0, 0.0]);
        assert!(over.position[1] > 190.0);
        let l = [over.target[0] - over.position[0], over.target[1] - over.position[1], over.target[2] - over.position[2]];
        assert!((-l[1]).atan2(l[0].hypot(l[2])) <= angle(0x3000 as f64) + 1e-6);
    }

    #[test]
    fn race_cam() {
        let s = |a: [f64; 3], b: [f64; 3]| Straight { start_ft: a, end_ft: b };
        let straights = [s([0.0, 0.0, 0.0], [200.0, 0.0, 0.0]), s([0.0, 0.0, 400.0], [200.0, 0.0, 400.0])];
        near(race_camera(&straights, [50.0, 0.0, 0.0], 0, &flat, 32.0).unwrap().position[0], 50.0, 1e-6);
        near(race_camera(&straights, [50.0, 0.0, 100.0], 1, &flat, 32.0).unwrap().position[2], 400.0, 1e-6);
        let hill = |_: f64, z: f64| if z > 185.0 && z < 195.0 { 80.0 } else { 0.0 };
        assert!(race_camera(&straights, [50.0, 0.0, 100.0], 1, &hill, 32.0).unwrap().position[1] >= 94.0 - 1e-9);
        let long = [s([0.0, 0.0, 0.0], [1000.0, 0.0, 0.0])];
        near(race_camera(&long, [600.0, 0.0, 50.0], 0, &flat, 32.0).unwrap().position[0], 500.0, 1e-6);
        near(race_camera(&long, [10.0, 0.0, 50.0], 0, &flat, 32.0).unwrap().position[0], 250.0, 1e-6);
        let far = race_camera(&straights, [50.0, 0.0, -5000.0], 1, &flat, 32.0).unwrap();
        near((far.position[0] - 50.0).hypot(far.position[2] + 5000.0), 30.0 * 32.0, 1.0);
        assert!(race_camera(&[], [0.0; 3], 0, &flat, 32.0).is_none());
    }

    #[test]
    fn number_keys_pick_views() {
        assert_eq!(mode_for_shortcut("Digit1", false), Some(0));
        assert_eq!(mode_for_shortcut("Digit2", false), Some(1));
        assert_eq!(mode_for_shortcut("Digit3", false), Some(2));
        assert_eq!(mode_for_shortcut("Numpad5", false), Some(4));
        assert_eq!(mode_for_shortcut("Digit0", false), Some(9));
        assert_eq!(mode_for_shortcut("KeyA", false), None);
        assert_eq!(mode_for_shortcut("Digit1", true), None);
    }

    #[test]
    fn number_slots_follow_the_short_cycle_or_the_original_system() {
        assert_eq!(shortcut_views("omtm2", None), [0, 19, 14]);
        assert_eq!(shortcut_views("evo", None), [HOOD_MODE.id, 0, 15, 16, 17, 18]);
        assert_eq!(shortcut_views("omtm2", Some(&[18, 0, 19, 16])), [0, 19, 16, 18]);
        assert_eq!(shortcut_views("omtm2", Some(&[])), DEFAULT_SHORT_VIEWS);
        let all: Vec<_> = short_view_choices().iter().map(|m| m.id).collect();
        assert_eq!(shortcut_views("omtm2", Some(&all)), (0..10).collect::<Vec<u32>>());
        assert_eq!(short_views(Some(&all)).len(), 20, "V still reaches every selected camera");
    }

    #[test]
    fn camera_labels_use_the_actual_mode_even_when_loc_names_are_misleading() {
        let loc = crate::strings::Strings::new([
            ("Chase Near".into(), "Chase Close (EVO)".into()),
            ("Chase Far".into(), "Chase Far (EVO)".into()),
        ]);
        assert_eq!(camera_display_name(camera_mode(19).unwrap(), &loc), "Chase Close (OMTM2)");
        assert_eq!(camera_display_name(camera_mode(14).unwrap(), &loc), "Chase Far (OMTM2)");
        assert_eq!(camera_display_name(camera_mode(17).unwrap(), &loc), "Chase Close (EVO)");
        assert_eq!(camera_display_name(camera_mode(2).unwrap(), &loc), "Chase Far (MTM2)");
        let plain = crate::strings::Strings::default();
        assert_eq!(camera_display_name(camera_mode(0).unwrap(), &plain), "Cockpit (OMTM2 / MTM2 / MTM1 / EVO)");
        assert_eq!(camera_display_name(camera_mode(10).unwrap(), &plain), "Inertia (OMC / Z-mode)");
    }

    #[test]
    fn the_short_cycle() {
        assert_eq!(short_views(None), DEFAULT_SHORT_VIEWS);
        assert_eq!(short_views(Some(&[])), [0, 1, 2]);
        assert_eq!(short_views(Some(&[10, 2, 2, 42, 0])), [0, 2, INERTIA_MODE.id]);
        let views = [1, 2, 10];
        assert_eq!(next_in_list(1, &views, false), 2);
        assert_eq!(next_in_list(10, &views, false), 1);
        assert_eq!(next_in_list(1, &views, true), 10);
        assert_eq!(next_in_list(4, &views, false), 1);
        assert_eq!(next_in_list(4, &views, true), 10);
    }

    #[test]
    fn tilt_within_the_games_pitches_and_clearance() {
        assert_eq!(CAMERA_PITCH_RATE, 0x4000 as f64);
        assert_eq!(turned_pitch(2, 0x400 as f64), 0xc00 as f64);
        assert_eq!(turned_pitch(2, -(0x2000 as f64)), 0.0);
        assert_eq!(turned_pitch(2, -(0x8000 as f64)), CAMERA_PITCH_MIN);
        assert_eq!(turned_pitch(2, 0x8000 as f64), CAMERA_PITCH_MAX);
        assert_eq!(CAMERA_TILT_RATE, CAMERA_PITCH_RATE);
        let level = place(2, [0.0, 5.0, 0.0], 0.0, &flat, &plain());
        let up = place(2, [0.0, 5.0, 0.0], 0.0, &flat, &ChaseOptions { pitch_by: 0x800 as f64, ..plain() });
        assert!(up[1] > level[1] + 5.0);
        let slope = |_: f64, z: f64| -z * 0.6;
        let touching = place(2, [0.0, 1.0, 0.0], 0.0, &slope, &plain());
        let clear = place(2, [0.0, 1.0, 0.0], 0.0, &slope, &ChaseOptions { clear_ft: CAMERA_CLEAR_FT, ..plain() });
        assert!(clear[1] - slope(clear[0], clear[2]) >= CAMERA_CLEAR_FT - 1e-6);
        assert!(touching[1] - slope(touching[0], touching[2]) < CAMERA_CLEAR_FT);
    }

    #[test]
    fn inertia_is_all_the_way_out_by_55_mph() {
        assert_eq!(INERTIA_SPEEDS_FT, [10.0, 45.0, 80.0]);
        let far = 0x2aaa as f64 / 256.0;
        assert!((inertia_view(80.0, false).0 - far * 1.5).abs() < 1e-9);
        assert!((inertia_view(45.0, false).0 - far).abs() < 1e-9);
    }

    #[test]
    fn where_the_clearance_cannot_be_had_the_game_places_it() {
        let pit = |x: f64, z: f64| 4.5 + 3.0 * x.hypot(z);
        let game = place(1, [0.0, 5.0, 0.0], 0.0, &pit, &plain());
        let clear = place(1, [0.0, 5.0, 0.0], 0.0, &pit, &ChaseOptions { clear_ft: CAMERA_CLEAR_FT, ..plain() });
        assert_eq!(clear, game);
        assert!(clear[2] < 0.0);
    }

    #[test]
    fn a_low_car_keeps_its_chase_camera_over_rough_ground() {
        // A foot of bumps, and a car whose origin rides from half a foot over the ground to half a foot under it.
        let rough = |x: f64, z: f64| (x * 0.9).sin() * 0.5 + (z * 0.7).sin() * 0.5;
        for mode in [1, 2, 5, 6, 7, 8, 9, 11, 12, 14, 19] {
            let far = camera_mode(mode).unwrap().dist / 256.0;
            for i in 0..200 {
                let (x, z) = (i as f64 * 1.7, i as f64 * 2.3);
                for over in [0.5, 0.0, -0.5] {
                    let pos = [x, rough(x, z) + over, z];
                    let c = place(mode, pos, 0.0, &rough, &ChaseOptions { clear_ft: CAMERA_CLEAR_FT, ..plain() });
                    let d = (0..3).map(|k| (c[k] - pos[k]).powi(2)).sum::<f64>().sqrt();
                    assert!(d > far * 0.9, "view {mode} at {x}: {d} ft from the car");
                }
            }
        }
        // The game's own trucks ride over the line's start: on a hill they are placed as they were.
        let hill = |_: f64, z: f64| if z < -10.0 { 40.0 } else { 0.0 };
        let c = place(1, [0.0, 6.8, 0.0], 0.0, &hill, &plain());
        assert!(c[2] >= -10.0 && c[1] > 6.8);
    }

    #[test]
    fn with_clearance_a_tilt_down_is_followed_at_once() {
        let mut cam = ChaseCamera::new();
        cam.update(2, [0.0, 5.0, 0.0], 0.0, &flat, 0.016, &ChaseOptions { pitch_by: 0x2000 as f64, clear_ft: CAMERA_CLEAR_FT, ..plain() });
        let after = cam.update(2, [0.0, 5.0, 0.0], 0.0, &flat, 0.016, &ChaseOptions { clear_ft: CAMERA_CLEAR_FT, ..plain() }).unwrap().position;
        let fresh = place(2, [0.0, 5.0, 0.0], 0.0, &flat, &ChaseOptions { clear_ft: CAMERA_CLEAR_FT, ..plain() });
        assert!((after[1] - fresh[1]).abs() < 1e-6);
    }

    #[test]
    fn looking_back_puts_the_camera_ahead() {
        let behind = place(1, [0.0, 5.0, 0.0], 0.0, &flat, &plain());
        let front = place(1, [0.0, 5.0, 0.0], 0.0, &flat, &ChaseOptions { look: Some(Look { yaw: PI, pitch: 0.0 }), ..plain() });
        assert!(behind[2] < 0.0 && front[2] > 0.0);
    }

    #[test]
    fn a_ground_box_deck_keeps_the_camera_and_a_wall_pulls_it_in() {
        let p0 = [0.0, 21.0, 0.0];
        let full = place(2, p0, 0.0, &flat, &plain());
        let full = ((full[0] - p0[0]).powi(2) + (full[1] - p0[1]).powi(2) + (full[2] - p0[2]).powi(2)).sqrt();
        // A deck from 0 to 20 ft over the whole world.
        let deck = |_: f64, y: f64, _: f64| (0.0..20.0).contains(&y);
        let on = place(2, [0.0, 20.8, 0.0], 0.0, &flat, &ChaseOptions { solid: Some(&deck), ..plain() });
        assert!(((on[0].powi(2) + (on[1] - 20.8).powi(2) + on[2].powi(2)).sqrt() - full).abs() < 1e-6);
        let wall = |_: f64, y: f64, z: f64| z < -20.0 && z > -40.0 && y < 100.0;
        let blocked = place(2, [0.0, 5.0, 0.0], 0.0, &flat, &ChaseOptions { solid: Some(&wall), ..plain() });
        assert!(blocked[2] >= -20.0);
    }

    #[test]
    fn camera_systems() {
        assert_eq!(system_views("mtm2", false), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(system_views("omtm2", true), [0, 19, 14, 10]);
        assert_eq!(system_views("nonsense", false), system_views(DEFAULT_CAMERA_SYSTEM, false));
        assert_eq!(system_shortcut("mtm1", Some(2)), Some(12));
        assert_eq!(system_shortcut("mtm1", Some(7)), None);
        for s in CAMERA_SYSTEMS {
            for id in s.views.iter().filter(|&&id| id != HOOD_MODE.id) {
                assert!(short_view_choices().iter().any(|m| m.id == *id));
            }
        }
        assert_eq!(camera_mode(11).unwrap().dist, 0x2aaa as f64);
        assert_eq!(camera_mode(19).unwrap().zoom, 0x10000 as f64);
        assert_eq!(camera_mode(14).unwrap().zoom, 0x10000 as f64);
        assert!(camera_mode(14).unwrap().dist > camera_mode(19).unwrap().dist);
        let (slow, fast) = (inertia_view(0.0, true), inertia_view(200.0, true));
        assert_eq!(slow.0, fast.0);
        assert!((fast.1 / slow.1 - INERTIA_LENS_MOST).abs() < 1e-9);
        let mut cam = ChaseCamera::new();
        let o0 = ChaseOptions { speed_ft: 0.0, ..plain() };
        let o1 = ChaseOptions { speed_ft: 100.0, ..plain() };
        let n = cam.update(15, [0.0; 3], 0.0, &flat, 1.0 / 60.0, &o0).unwrap();
        for _ in 0..300 {
            cam.update(15, [0.0; 3], 0.0, &flat, 1.0 / 60.0, &o1);
        }
        let f = cam.update(15, [0.0; 3], 0.0, &flat, 1.0 / 60.0, &o1).unwrap();
        assert!(f.position[2].abs() > n.position[2].abs() + 20.0);
    }

    // tests/camera-controls.test.mjs
    #[test]
    fn the_chase_mirror() {
        assert_eq!(chase_mirror_rect((1280.0, 720.0), false, CHASE_MIRROR), (480.0, 22.0, 320.0, 96.0));
        assert_eq!(chase_mirror_rect((1000.0, 720.0), true, CHASE_MIRROR).2, 160.0);
        assert_eq!(chase_mirror_figures(Some("original")), CHASE_MIRROR);
        assert_eq!(chase_mirror_figures(None), CHASE_MIRROR);
        assert_eq!(chase_mirror_rect((1000.0, 640.0), false, chase_mirror_figures(Some("small"))), (420.0, 20.0, 160.0, 48.0));
        assert_eq!(chase_mirror_rect((1000.0, 640.0), true, chase_mirror_figures(Some("small"))).2, 120.0);
    }

    // tests/cp4-054-hotfix4.test.mjs
    #[test]
    fn the_chase_camera_takes_the_loop_view_and_the_line_of_sight_when_given_surface_models() {
        // A truck matrix rolled about the forward (z) axis.
        let rolled = |a: f64| [a.cos(), -a.sin(), 0.0, a.sin(), a.cos(), 0.0, 0.0, 0.0, 1.0];
        let (mut plain_cam, mut cp4) = (ChaseCamera::new(), ChaseCamera::new());
        // Upright over open ground: the same view.
        let nothing = |_: [f64; 3], _: [f64; 3]| None;
        let a = plain_cam.update(1, [0.0, 10.0, 0.0], 0.0, &flat, 1.0 / 60.0, &plain()).unwrap();
        let b = cp4.update(1, [0.0, 10.0, 0.0], 0.0, &flat, 1.0 / 60.0, &ChaseOptions { surfaces: Some(&nothing), matrix: Some(rolled(0.0)), ..plain() }).unwrap();
        assert_eq!(b.position, a.position);
        // Upside down over a surface model for a second: the camera moves into the truck's frame, under it.
        let over = |p: [f64; 3], q: [f64; 3]| if q[1] > p[1] { Some(0.9) } else { None };
        let o = ChaseOptions { surfaces: Some(&over), matrix: Some(rolled(PI)), ..plain() };
        let mut v = None;
        for _ in 0..60 {
            v = cp4.update(1, [0.0, 500.0, 0.0], 0.0, &flat, 1.0 / 60.0, &o);
        }
        let v = v.unwrap();
        assert!(v.position[1] < 500.0, "{:?}", v.position);
    }
}
