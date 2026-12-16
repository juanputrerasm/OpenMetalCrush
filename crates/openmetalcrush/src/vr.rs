//! Headset mode (VR) runtime controller for `openmetalcrush` (OpenMTM2 `src/app/xr.js`,
//! `src/render/xr/race-vr.js`, `src/render/xr/vr-panel.js`, `src/render/xr/vr-hud.js`).
//!
//! Owns the VR calibration, horizon tracker, chase seat, controller input state, 3D HUD boards (Timing, Messages,
//! Gauges), and crisp RGBA8 software rasterisation using the embedded League Spartan font (`ab_glyph`).
//!
//! OMC's own: the game's menus, its loading screen, the race's pause menu and the panels hang on a pane in the headset
//! (`crate::vr_pane`), the picture the window shows, in place of OpenMTM2's boards of its own: the Lobby
//! (`src/game/vr/vr-lobby.js`), the Winner's Circle, Loading, VR Pause and VR Options (`src/game/vr/vr-menus.js`).
//! Options' Headset tab has the VR Options board's rows.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use omc_render::xr::{XrBeam, XrBoard};
use omc_rules::strings::Strings;
use omc_rules::vr::cab::{CabFit, GEAR_LETTERS};
use omc_rules::vr::controls::XrInputMemory;
use omc_rules::vr::hud::{fps_rows, BoardPacer, FrameCost};
use omc_rules::vr::pose::{calibrate, Calibration, ChaseSeat, HorizonTracker, NO_CALIBRATION};
use omc_rules::vr::settings::VrView;
use std::sync::OnceLock;

/// Embedded League Spartan font (SIL OFL 1.1, shared with `omc-ui`).
const FONT_BYTES: &[u8] = include_bytes!("../../../assets/fonts/league-spartan-latin.ttf");

fn ui_font() -> &'static FontRef<'static> {
    static FONT: OnceLock<FontRef<'static>> = OnceLock::new();
    FONT.get_or_init(|| FontRef::try_from_slice(FONT_BYTES).expect("embedded font"))
}

// Board IDs for `XrBoard`.
pub const BOARD_TIMING: u32 = 1;
pub const BOARD_MESSAGE: u32 = 2;
pub const BOARD_GAUGES: u32 = 3;

const ACCENT: [u8; 4] = [0xf2, 0xa5, 0x16, 0xff];
const TEXT: [u8; 4] = [0xf1, 0xed, 0xe2, 0xff];
const WHITE: [u8; 4] = [0xff, 0xff, 0xff, 0xff];

/// Lightweight RGBA8 software canvas for the VR HUD's boards.
pub struct RgbaCanvas {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl RgbaCanvas {
    pub fn new(w: u32, h: u32) -> Self {
        RgbaCanvas { w, h, px: vec![0u8; (w * h * 4) as usize] }
    }

    fn blend_px(&mut self, x: i32, y: i32, color: [u8; 4], cov: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let sa = (color[3] as f32 / 255.0) * cov.clamp(0.0, 1.0);
        if sa <= 0.002 {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        let da = self.px[i + 3] as f32 / 255.0;
        let out_a = sa + da * (1.0 - sa);
        if out_a <= 1e-4 {
            return;
        }
        for c in 0..3 {
            let sc = color[c] as f32;
            let dc = self.px[i + c] as f32;
            let oc = (sc * sa + dc * da * (1.0 - sa)) / out_a;
            self.px[i + c] = oc.round().clamp(0.0, 255.0) as u8;
        }
        self.px[i + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
    }

    pub fn fill_round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: [u8; 4]) {
        let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
        let x0 = (x.floor() as i32).max(0);
        let y0 = (y.floor() as i32).max(0);
        let x1 = ((x + w).ceil() as i32).min(self.w as i32);
        let y1 = ((y + h).ceil() as i32).min(self.h as i32);
        for py in y0..y1 {
            for px in x0..x1 {
                let fx = px as f32 + 0.5;
                let fy = py as f32 + 0.5;
                let cx = fx.clamp(x + r, x + w - r);
                let cy = fy.clamp(y + r, y + h - r);
                let d = (fx - cx).hypot(fy - cy);
                if d <= r + 0.5 {
                    let cov = (r + 0.5 - d).clamp(0.0, 1.0);
                    self.blend_px(px, py, color, cov);
                }
            }
        }
    }

    pub fn stroke_round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, thickness: f32, color: [u8; 4]) {
        let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
        let x0 = (x.floor() as i32).max(0);
        let y0 = (y.floor() as i32).max(0);
        let x1 = ((x + w).ceil() as i32).min(self.w as i32);
        let y1 = ((y + h).ceil() as i32).min(self.h as i32);
        for py in y0..y1 {
            for px in x0..x1 {
                let fx = px as f32 + 0.5;
                let fy = py as f32 + 0.5;
                let cx = fx.clamp(x + r, x + w - r);
                let cy = fy.clamp(y + r, y + h - r);
                let d = (fx - cx).hypot(fy - cy);
                let outer = d <= r + 0.5;
                let inner = d <= (r - thickness).max(0.0)
                    && fx >= x + thickness
                    && fx <= x + w - thickness
                    && fy >= y + thickness
                    && fy <= y + h - thickness;
                if outer && !inner {
                    self.blend_px(px, py, color, 1.0);
                }
            }
        }
    }

    pub fn measure_text(text: &str, px: f32) -> f32 {
        let font = ui_font().as_scaled(PxScale::from(px));
        let mut x = 0.0f32;
        let mut prev = None;
        for ch in text.chars() {
            let gid = font.glyph_id(ch);
            if let Some(p) = prev {
                x += font.kern(p, gid);
            }
            x += font.h_advance(gid);
            prev = Some(gid);
        }
        x
    }

    /// Draws text aligned Left (0), Centre (1), or Right (2), shrinking `px` down if wider than `max_w`.
    pub fn draw_text(&mut self, text: &str, x: f32, top_y: f32, mut px: f32, align: u8, max_w: f32, color: [u8; 4]) -> f32 {
        while px > 14.0 && Self::measure_text(text, px) > max_w {
            px -= 2.0;
        }
        let w = Self::measure_text(text, px);
        let left = match align {
            1 => x - w * 0.5,
            2 => x - w,
            _ => x,
        };
        let font = ui_font().as_scaled(PxScale::from(px));
        let baseline = top_y + font.ascent();
        let mut cursor = left;
        let mut prev = None;
        for ch in text.chars() {
            let gid = font.glyph_id(ch);
            if let Some(p) = prev {
                cursor += font.kern(p, gid);
            }
            let glyph = gid.with_scale_and_position(PxScale::from(px), ab_glyph::point(cursor, baseline));
            if let Some(outlined) = ui_font().outline_glyph(glyph) {
                let bb = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let px_x = bb.min.x as i32 + gx as i32;
                    let px_y = bb.min.y as i32 + gy as i32;
                    self.blend_px(px_x + 2, px_y + 2, [0, 0, 0, 170], cov);
                    self.blend_px(px_x, px_y, color, cov);
                });
            }
            cursor += font.h_advance(gid);
            prev = Some(gid);
        }
        w
    }
}

/// What an in-race HUD board shows, painted by `HudPainter`.
#[derive(Debug, Clone, PartialEq)]
enum HudJob {
    Timing(Vec<(String, String)>),
    Message(String),
    Gauges { speed: f64, units_kph: bool, rpm: f64, gear: i32 },
}

impl HudJob {
    /// The board it paints: Timing, Message, Gauges.
    fn kind(&self) -> usize {
        match self {
            HudJob::Timing(_) => 0,
            HudJob::Message(_) => 1,
            HudJob::Gauges { .. } => 2,
        }
    }

    fn paint(&self) -> RgbaCanvas {
        match self {
            HudJob::Timing(rows) => {
                let w = 440u32;
                let row_h = 38.0f32;
                let h = ((rows.len().max(1) as f32) * row_h + 32.0) as u32;
                let mut c = RgbaCanvas::new(w, h);
                c.fill_round_rect(0.0, 0.0, w as f32, h as f32, 14.0, [9, 12, 16, 175]);
                c.stroke_round_rect(1.0, 1.0, w as f32 - 2.0, h as f32 - 2.0, 13.0, 2.0, [0xf2, 0xa5, 0x16, 130]);
                for (i, (label, val)) in rows.iter().enumerate() {
                    let y = 16.0 + i as f32 * row_h;
                    c.draw_text(label, 18.0, y + 4.0, 26.0, 0, 200.0, ACCENT);
                    c.draw_text(val, w as f32 - 18.0, y + 4.0, 26.0, 2, 220.0, TEXT);
                }
                c
            }
            HudJob::Message(s) => {
                let (w, h) = (860u32, 92u32);
                let mut c = RgbaCanvas::new(w, h);
                c.fill_round_rect(0.0, 0.0, w as f32, h as f32, 16.0, [9, 12, 16, 190]);
                c.stroke_round_rect(1.0, 1.0, w as f32 - 2.0, h as f32 - 2.0, 15.0, 2.0, [0xf2, 0xa5, 0x16, 165]);
                c.draw_text(s, w as f32 * 0.5, 22.0, 40.0, 1, w as f32 - 48.0, WHITE);
                c
            }
            HudJob::Gauges { speed, units_kph, rpm, gear } => {
                let (w, h) = (520u32, 120u32);
                let mut c = RgbaCanvas::new(w, h);
                c.fill_round_rect(0.0, 0.0, w as f32, h as f32, 14.0, [9, 12, 16, 175]);
                c.stroke_round_rect(1.0, 1.0, w as f32 - 2.0, h as f32 - 2.0, 13.0, 2.0, [0xf2, 0xa5, 0x16, 120]);
                let spd = if *units_kph { speed * 1.60934 } else { *speed };
                let unit = if *units_kph { "KPH" } else { "MPH" };
                c.draw_text(&format!("{:.0} {unit}", spd.abs()), 22.0, 32.0, 42.0, 0, 190.0, WHITE);
                let g = GEAR_LETTERS[(gear - 1).clamp(0, 5) as usize];
                c.draw_text(g, w as f32 * 0.5, 28.0, 50.0, 1, 80.0, ACCENT);
                c.draw_text(&format!("{:.0} RPM", rpm.max(0.0)), w as f32 - 22.0, 32.0, 36.0, 2, 200.0, TEXT);
                c
            }
        }
    }
}

/// Paints the HUD boards on a thread of its own (OMC only: a debug build took 7 ms on the race's thread for the timing
/// board, 20 times a second, and a headset's frame has 11). Each board's latest job wins: one asked for while the board
/// is being painted waits, and is replaced by a later one.
struct HudPainter {
    jobs: std::sync::mpsc::Sender<HudJob>,
    done: std::sync::mpsc::Receiver<(HudJob, RgbaCanvas)>,
    busy: [bool; 3],
    waiting: [Option<HudJob>; 3],
}

impl HudPainter {
    fn spawn() -> Option<HudPainter> {
        let (jobs, rx) = std::sync::mpsc::channel::<HudJob>();
        let (tx, done) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("vr hud".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let c = job.paint();
                    if tx.send((job, c)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(HudPainter { jobs, done, busy: [false; 3], waiting: [None, None, None] })
    }

    fn ask(&mut self, job: HudJob) {
        let k = job.kind();
        if self.busy[k] {
            self.waiting[k] = Some(job);
        } else if self.jobs.send(job).is_ok() {
            self.busy[k] = true;
        }
    }

    /// The boards painted since the last call; the jobs that waited go out.
    fn take(&mut self) -> Vec<(HudJob, RgbaCanvas)> {
        let got: Vec<(HudJob, RgbaCanvas)> = self.done.try_iter().collect();
        for (job, _) in &got {
            let k = job.kind();
            self.busy[k] = false;
            if let Some(next) = self.waiting[k].take() {
                self.ask(next);
            }
        }
        got
    }
}

/// The in-race VR HUD boards (Timing, Message, Gauges): their pictures, painted by a `HudPainter`, each with the version
/// the overlay's upload checks.
#[derive(Default)]
pub struct VrHudCache {
    pacer: BoardPacer,
    timing: Option<(RgbaCanvas, u64)>,
    message: Option<(RgbaCanvas, u64, String)>,
    gauges: Option<(RgbaCanvas, u64)>,
    /// The message asked for last: a picture painted for an older one is not shown.
    message_wanted: Option<String>,
    painter: Option<HudPainter>,
}

impl VrHudCache {
    fn ask(&mut self, job: HudJob) {
        if self.painter.is_none() {
            self.painter = HudPainter::spawn();
        }
        match self.painter.as_mut() {
            Some(p) => p.ask(job),
            // No thread to paint on: painted here.
            None => {
                let c = job.paint();
                self.keep(job, c);
            }
        }
    }

    fn keep(&mut self, job: HudJob, c: RgbaCanvas) {
        let next = |v: Option<u64>| v.map_or(1, |v| v.wrapping_add(1).max(1));
        match job {
            HudJob::Timing(_) => self.timing = Some((c, next(self.timing.as_ref().map(|t| t.1)))),
            HudJob::Message(s) => {
                if self.message_wanted.as_deref() == Some(s.as_str()) {
                    self.message = Some((c, next(self.message.as_ref().map(|m| m.1)), s));
                }
            }
            HudJob::Gauges { .. } => self.gauges = Some((c, next(self.gauges.as_ref().map(|g| g.1)))),
        }
    }

    /// The boards painted since the last frame, ready for `boards`.
    pub fn collect(&mut self) {
        let got = self.painter.as_mut().map(HudPainter::take).unwrap_or_default();
        for (job, c) in got {
            self.keep(job, c);
        }
    }

    pub fn update_timing(&mut self, now_s: f64, rows: &[(String, String)]) {
        if !self.pacer.due(now_s) && self.timing.is_some() {
            return;
        }
        self.ask(HudJob::Timing(rows.to_vec()));
    }

    pub fn update_message(&mut self, text: Option<&str>) {
        let s = text.unwrap_or("").trim();
        if s.is_empty() {
            self.message = None;
            self.message_wanted = None;
            return;
        }
        if self.message_wanted.as_deref() == Some(s) {
            return;
        }
        self.message_wanted = Some(s.to_string());
        self.ask(HudJob::Message(s.to_string()));
    }

    pub fn update_gauges(&mut self, speed: f64, units_kph: bool, rpm: f64, gear: i32) {
        self.ask(HudJob::Gauges { speed, units_kph, rpm, gear });
    }

    pub fn boards<'a>(&'a self, show_timing: bool, show_message: bool, show_gauges: bool) -> Vec<XrBoard<'a>> {
        let mut out = Vec::new();
        if show_timing {
            if let Some((c, ver)) = &self.timing {
                let w_m = 0.66f32;
                let h_m = w_m * c.h as f32 / c.w as f32;
                out.push(XrBoard {
                    id: BOARD_TIMING,
                    place_m: [-0.80, 0.31, -1.80],
                    size_m: [w_m, h_m],
                    face_origin: true,
                    width: c.w,
                    height: c.h,
                    version: *ver,
                    rgba: Some(&c.px),
                    uv: [0.0, 0.0, 1.0, 1.0],
                });
            }
        }
        if show_message {
            if let Some((c, ver, _)) = &self.message {
                let w_m = 1.65f32;
                let h_m = w_m * c.h as f32 / c.w as f32;
                out.push(XrBoard {
                    id: BOARD_MESSAGE,
                    place_m: [0.0, 0.56, -2.30],
                    size_m: [w_m, h_m],
                    face_origin: true,
                    width: c.w,
                    height: c.h,
                    version: *ver,
                    rgba: Some(&c.px),
                    uv: [0.0, 0.0, 1.0, 1.0],
                });
            }
        }
        if show_gauges {
            if let Some((c, ver)) = &self.gauges {
                let w_m = 0.72f32;
                let h_m = w_m * c.h as f32 / c.w as f32;
                out.push(XrBoard {
                    id: BOARD_GAUGES,
                    place_m: [0.0, -0.46, -1.25],
                    size_m: [w_m, h_m],
                    face_origin: true,
                    width: c.w,
                    height: c.h,
                    version: *ver,
                    rgba: Some(&c.px),
                    uv: [0.0, 0.0, 1.0, 1.0],
                });
            }
        }
        out
    }
}

/// Complete VR session state persisted across menus, loading, racing, and results.
pub struct VrSession {
    pub calibration: Calibration,
    pub calibrated: bool,
    pub horizon: HorizonTracker,
    pub chase: ChaseSeat,
    pub drive_mem: XrInputMemory,
    pub hud: VrHudCache,
    /// Per-race truck geometry for the seat and cab.
    pub truck_file: String,
    pub base_eye: [f64; 3],
    pub cab_fit: CabFit,
    pub last_truck_pos: Option<[f64; 3]>,
    /// Simulated head angles for `--vr-mock` (radians).
    pub mock_yaw: f32,
    pub mock_pitch: f32,
    /// Last frame's laser beams and where the pointing one meets the pane, seat space (`crate::vr_pane`).
    pub beams: Vec<XrBeam>,
    pub hit_dot_m: Option<[f32; 3]>,
}

impl Default for VrSession {
    fn default() -> Self {
        VrSession {
            calibration: NO_CALIBRATION,
            calibrated: false,
            horizon: HorizonTracker::new(),
            chase: ChaseSeat::new(),
            drive_mem: XrInputMemory::new(),
            hud: VrHudCache::default(),
            truck_file: String::new(),
            base_eye: [0.0, 3.9, 1.0],
            cab_fit: CabFit { half_width: 3.2, cowl: -0.75 },
            last_truck_pos: None,
            mock_yaw: 0.0,
            mock_pitch: 0.0,
            beams: Vec::new(),
            hit_dot_m: None,
        }
    }
}

impl VrSession {
    pub fn reset_race(&mut self, truck_file: String, base_eye: [f64; 3], cab_fit: CabFit) {
        self.truck_file = truck_file;
        self.base_eye = base_eye;
        self.cab_fit = cab_fit;
        self.horizon.reset();
        self.chase.reset();
        self.last_truck_pos = None;
        self.hud.pacer.reset();
        self.drop_lasers();
    }

    pub fn recenter(&mut self, head_pos_m: [f32; 3], head_quat: [f32; 4]) {
        self.calibration = calibrate(
            [head_pos_m[0] as f64, head_pos_m[1] as f64, head_pos_m[2] as f64],
            [head_quat[0] as f64, head_quat[1] as f64, head_quat[2] as f64, head_quat[3] as f64],
        );
        self.calibrated = true;
    }

    /// No lasers drawn: the pane went down.
    pub fn drop_lasers(&mut self) {
        self.beams.clear();
        self.hit_dot_m = None;
    }

    /// Formats the timing rows for the VR timing HUD board.
    pub fn timing_rows(
        race: Option<&omc_sim::session::RaceView>,
        player_idx: usize,
        fps: Option<(f64, f64, Option<FrameCost>)>,
        strings: &Strings,
    ) -> Vec<(String, String)> {
        let mut rows = Vec::new();
        if let Some(r) = race {
            if let Some(t) = r.trucks.get(player_idx) {
                rows.push((strings.tr("Pos:"), format!("{}/{}", t.place, r.trucks.len())));
                if r.laps > 0 {
                    rows.push((strings.tr("Lap:"), format!("{}/{}", t.lap.min(r.laps), r.laps)));
                }
                let mins = (r.clock / 60.0).floor() as u32;
                let secs = r.clock - mins as f64 * 60.0;
                rows.push((strings.tr("Time:"), format!("{mins}:{secs:05.2}")));
            }
        }
        if let Some((avg, low1, cost)) = fps {
            for (k, v) in fps_rows(avg, low1, cost) {
                rows.push((strings.tr(k), v));
            }
        }
        rows
    }

    /// Next VR view in cycle (`VR_VIEWS`).
    pub fn cycle_view(view: VrView, dir: i32) -> VrView {
        if dir < 0 { view.prev() } else { view.next() }
    }
}

/// Computes the VR driver eye (body game feet) and cowl fit from a truck's body `SceneMesh`.
pub fn compute_truck_seat(mesh: &omc_render::SceneMesh) -> ([f64; 3], CabFit) {
    let verts: Vec<[f32; 3]> = mesh.positions.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
    let base_eye = omc_rules::vr::seat::seat_from_scene_mesh(&verts, &mesh.indices);
    let mut tris = Vec::with_capacity(mesh.indices.len() / 3);
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    for v in &verts {
        let x = v[0] as f64;
        if x < min_x {
            min_x = x;
        }
        if x > max_x {
            max_x = x;
        }
    }
    for tri in mesh.indices.chunks_exact(3) {
        if let (Some(&a), Some(&b), Some(&c)) = (verts.get(tri[0] as usize), verts.get(tri[1] as usize), verts.get(tri[2] as usize)) {
            let to_body = |p: [f32; 3]| [p[0] as f64, p[1] as f64, -(p[2] as f64)];
            tris.push([to_body(a), to_body(b), to_body(c)]);
        }
    }
    let bounds_x = (min_x.is_finite() && max_x.is_finite()).then_some([min_x, max_x]);
    let fit = omc_rules::vr::cab::cab_fit(&tris, bounds_x, base_eye);
    (base_eye, fit)
}

/// Converts the race's 2D cockpit panel sprites into `StockPanelsArt` (`front, right, back, left`)
/// for the VR stock-panels cab style.
pub fn build_stock_panels(art: &crate::hud_art::CockpitArt) -> omc_render::xr::StockPanelsArt {
    let take = |key: &str| {
        art.panels.get(key).map(|img| (img.width, img.height, (*img.rgba).clone()))
    };
    omc_render::xr::StockPanelsArt {
        panels: [take("front"), take("right"), take("back"), take("left")],
    }
}

/// Converts a row-major game rotation `m` (body to world) and game position `pos` into a
/// column-major 4x4 scene matrix (`[f32; 16]`) and unit scene orientation quaternion `[x, y, z, w]`.
pub fn scene_matrix_and_quat(m: &[f64; 9], pos: [f64; 3]) -> ([f32; 16], [f64; 4]) {
    let r00 = m[0];
    let r01 = m[1];
    let r02 = -m[2];
    let r10 = m[3];
    let r11 = m[4];
    let r12 = -m[5];
    let r20 = -m[6];
    let r21 = -m[7];
    let r22 = m[8];

    let mat = [
        r00 as f32, r10 as f32, r20 as f32, 0.0,
        r01 as f32, r11 as f32, r21 as f32, 0.0,
        r02 as f32, r12 as f32, r22 as f32, 0.0,
        pos[0] as f32, pos[1] as f32, (-pos[2]) as f32, 1.0,
    ];

    let trace = r00 + r11 + r22;
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [(r21 - r12) / s, (r02 - r20) / s, (r10 - r01) / s, 0.25 * s]
    } else if r00 > r11 && r00 > r22 {
        let s = (1.0 + r00 - r11 - r22).max(1e-12).sqrt() * 2.0;
        [0.25 * s, (r01 + r10) / s, (r02 + r20) / s, (r21 - r12) / s]
    } else if r11 > r22 {
        let s = (1.0 + r11 - r00 - r22).max(1e-12).sqrt() * 2.0;
        [(r01 + r10) / s, 0.25 * s, (r12 + r21) / s, (r02 - r20) / s]
    } else {
        let s = (1.0 + r22 - r00 - r11).max(1e-12).sqrt() * 2.0;
        [(r02 + r20) / s, (r12 + r21) / s, 0.25 * s, (r10 - r01) / s]
    };
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt().max(1e-12);
    (mat, [q[0] / len, q[1] / len, q[2] / len, q[3] / len])
}

/// Transforms a local scene point by a column-major 4x4 scene matrix.
pub fn transform_scene_point(mat: &[f32; 16], p: [f64; 3]) -> [f64; 3] {
    [
        mat[0] as f64 * p[0] + mat[4] as f64 * p[1] + mat[8] as f64 * p[2] + mat[12] as f64,
        mat[1] as f64 * p[0] + mat[5] as f64 * p[1] + mat[9] as f64 * p[2] + mat[13] as f64,
        mat[2] as f64 * p[0] + mat[6] as f64 * p[1] + mat[10] as f64 * p[2] + mat[14] as f64,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_matrix_and_quat_round_trip() {
        // 90-degree yaw rotation in game frame (x right, y up, z forward).
        let yaw = std::f64::consts::FRAC_PI_2;
        let (s, c) = (yaw.sin(), yaw.cos());
        let game_rot = [c, 0.0, s, 0.0, 1.0, 0.0, -s, 0.0, c];
        let pos = [10.0, 2.0, 30.0];
        let (mat, quat) = scene_matrix_and_quat(&game_rot, pos);
        let p = transform_scene_point(&mat, [0.0, 4.0, -1.0]);
        assert!((p[1] - 6.0).abs() < 1e-5);
        let rot = omc_rules::vr::pose::quat_rotate(quat, [0.0, 4.0, -1.0]);
        assert!((rot[0] + pos[0] - p[0]).abs() < 1e-5);
        assert!((rot[1] + pos[1] - p[1]).abs() < 1e-5);
        assert!((rot[2] - pos[2] - p[2]).abs() < 1e-5);
    }
}
