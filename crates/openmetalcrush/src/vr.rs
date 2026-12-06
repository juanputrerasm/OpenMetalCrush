//! Headset mode (VR) runtime controller for `openmetalcrush` (OpenMTM2 `src/app/xr.js`,
//! `src/render/xr/race-vr.js`, `src/render/xr/vr-panel.js`, `src/render/xr/vr-hud.js`).
//!
//! Owns the VR calibration, horizon tracker, chase seat, controller input state, 3D menu boards
//! (Lobby, Loading, Pause, VR Options, Winner's Circle), 3D HUD boards (Timing, Messages, Gauges),
//! and crisp RGBA8 software rasterisation using the embedded League Spartan font (`ab_glyph`).

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use omc_render::xr::{XrBeam, XrBoard, XrFrameState};
use omc_rules::settings::Settings;
use omc_rules::strings::Strings;
use omc_rules::vr::cab::{CabFit, GEAR_LETTERS};
use omc_rules::vr::controls::{xr_menu_input, XrInputMemory, XrMenuOut};
use omc_rules::vr::hud::{fps_rows, BoardPacer, FrameCost};
use omc_rules::vr::lobby::LobbyState;
use omc_rules::vr::menu::{VrMenu, VrMenuEvent, VrMenuItem, VrTableRow};
use omc_rules::vr::pose::{calibrate, Calibration, ChaseSeat, HorizonTracker, NO_CALIBRATION};
use omc_rules::vr::seat::{move_seat, SEAT_STEP_FT};
use omc_rules::vr::settings::VrView;
use omc_ui::bitmap::context::RaceResults;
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
pub const BOARD_MENU: u32 = 4;

// Menu board geometry in seat space metres (OpenMTM2 `vr-panel.js`).
const MENU_WIDTH_PX: u32 = 1024;
const MENU_WIDTH_M: f32 = 1.15;
const MENU_PLACE_M: [f32; 3] = [0.0, -0.08, -1.45];
const PAD: f32 = 44.0;
const TITLE_H: f32 = 96.0;
const LINE_H: f32 = 48.0;
const ROW_H: f32 = 48.0;
const ITEM_H: f32 = 74.0;
const GAP: f32 = 18.0;

const ACCENT: [u8; 4] = [0xf2, 0xa5, 0x16, 0xff];
const TEXT: [u8; 4] = [0xf1, 0xed, 0xe2, 0xff];
const MUTED: [u8; 4] = [0x9a, 0xa3, 0xab, 0xff];
const WHITE: [u8; 4] = [0xff, 0xff, 0xff, 0xff];

/// Lightweight RGBA8 software canvas for VR HUD and menu boards.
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

/// Which menu board is currently open in the headset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VrMenuKind {
    None,
    Lobby,
    Loading,
    Pause,
    VrOptions,
    Results,
}

#[derive(Debug, Clone, Copy)]
struct ItemRect {
    top: f32,
    bottom: f32,
    arrow_mid: f32,
}

/// Keeps the rasterised VR menu board and hit-tests controller beams against it.
#[derive(Default)]
pub struct MenuBoardCache {
    canvas: Option<RgbaCanvas>,
    version: u64,
    last_hash: String,
    rects: Vec<ItemRect>,
}

impl MenuBoardCache {
    fn ensure_drawn(&mut self, menu: &VrMenu) {
        let key = format!(
            "{}|{:?}|{:?}|{:?}|{:?}",
            menu.title,
            menu.lines,
            menu.table,
            menu.index,
            menu.items.iter().map(|i| (&i.label, &i.value, i.stepped, i.disabled)).collect::<Vec<_>>()
        );
        if key == self.last_hash && self.canvas.is_some() {
            return;
        }
        self.last_hash = key;
        self.version = self.version.wrapping_add(1).max(1);

        let height = (PAD
            + if menu.title.is_empty() { 0.0 } else { TITLE_H }
            + menu.lines.len() as f32 * LINE_H
            + if menu.lines.is_empty() { 0.0 } else { GAP }
            + menu.table.len() as f32 * ROW_H
            + if menu.table.is_empty() { 0.0 } else { GAP }
            + menu.items.len() as f32 * ITEM_H
            + PAD)
            .ceil()
            .max(160.0) as u32;

        let mut c = RgbaCanvas::new(MENU_WIDTH_PX, height);
        c.fill_round_rect(0.0, 0.0, MENU_WIDTH_PX as f32, height as f32, 26.0, [9, 12, 16, 232]);
        c.stroke_round_rect(2.0, 2.0, MENU_WIDTH_PX as f32 - 4.0, height as f32 - 4.0, 24.0, 4.0, [0xf2, 0xa5, 0x16, 195]);

        let mut y = PAD;
        if !menu.title.is_empty() {
            c.draw_text(&menu.title, MENU_WIDTH_PX as f32 * 0.5, y + 6.0, 56.0, 1, MENU_WIDTH_PX as f32 - PAD * 2.0, ACCENT);
            y += TITLE_H;
        }
        for line in &menu.lines {
            c.draw_text(line, MENU_WIDTH_PX as f32 * 0.5, y + 4.0, 32.0, 1, MENU_WIDTH_PX as f32 - PAD * 2.0, TEXT);
            y += LINE_H;
        }
        if !menu.lines.is_empty() {
            y += GAP;
        }
        if !menu.table.is_empty() {
            let cols = menu.table.iter().map(|r| r.cells.len()).max().unwrap_or(1).max(1);
            let col_w = (MENU_WIDTH_PX as f32 - PAD * 2.0) / cols as f32;
            for row in &menu.table {
                let col = if row.highlight { ACCENT } else { TEXT };
                for (ci, cell) in row.cells.iter().enumerate() {
                    c.draw_text(cell, PAD + ci as f32 * col_w, y + 6.0, 26.0, 0, col_w - 10.0, col);
                }
                y += ROW_H;
            }
            y += GAP;
        }

        self.rects.clear();
        for (i, item) in menu.items.iter().enumerate() {
            let top = y + i as f32 * ITEM_H;
            let selected = menu.index == Some(i);
            if selected {
                c.fill_round_rect(PAD * 0.5, top + 4.0, MENU_WIDTH_PX as f32 - PAD, ITEM_H - 8.0, 14.0, [0xf2, 0xa5, 0x16, 62]);
            }
            let color = if item.disabled { MUTED } else if selected { WHITE } else { TEXT };
            let mut arrow_mid = 0.0;
            if !item.value.is_empty() || item.stepped {
                c.draw_text(&item.label, PAD, top + 16.0, 36.0, 0, MENU_WIDTH_PX as f32 * 0.45, color);
                let right = MENU_WIDTH_PX as f32 - PAD;
                if item.stepped && !item.disabled {
                    c.draw_text(">", right, top + 16.0, 36.0, 2, 40.0, ACCENT);
                    let w = c.draw_text(&item.value, right - 44.0, top + 16.0, 36.0, 2, MENU_WIDTH_PX as f32 * 0.40, color);
                    c.draw_text("<", right - 58.0 - w, top + 16.0, 36.0, 2, 40.0, ACCENT);
                    arrow_mid = right - 44.0 - w * 0.5;
                } else {
                    c.draw_text(&item.value, right, top + 16.0, 36.0, 2, MENU_WIDTH_PX as f32 * 0.40, color);
                }
            } else {
                c.draw_text(&item.label, MENU_WIDTH_PX as f32 * 0.5, top + 16.0, 36.0, 1, MENU_WIDTH_PX as f32 - PAD * 2.0, color);
            }
            self.rects.push(ItemRect { top, bottom: top + ITEM_H, arrow_mid });
        }
        self.canvas = Some(c);
    }

    pub fn board(&self) -> Option<XrBoard<'_>> {
        let c = self.canvas.as_ref()?;
        let h_m = MENU_WIDTH_M * c.h as f32 / MENU_WIDTH_PX as f32;
        Some(XrBoard {
            id: BOARD_MENU,
            place_m: MENU_PLACE_M,
            size_m: [MENU_WIDTH_M, h_m],
            face_origin: false,
            width: c.w,
            height: c.h,
            version: self.version,
            rgba: Some(&c.px),
            uv: [0.0, 0.0, 1.0, 1.0],
        })
    }

    /// Raycasts a seat-space ray `(origin_m, dir)` onto the menu board plane `z = MENU_PLACE_M[2]`.
    /// Returns `(item_index_if_any, side (-1 left / +1 right), hit_point_m)`.
    pub fn pick(&self, origin: [f32; 3], dir: [f32; 3]) -> Option<(Option<usize>, i32, [f32; 3])> {
        let c = self.canvas.as_ref()?;
        if dir[2] >= -1e-5 {
            return None;
        }
        let t = (MENU_PLACE_M[2] - origin[2]) / dir[2];
        if !(0.05..=8.0).contains(&t) {
            return None;
        }
        let hx = origin[0] + dir[0] * t;
        let hy = origin[1] + dir[1] * t;
        let h_m = MENU_WIDTH_M * c.h as f32 / MENU_WIDTH_PX as f32;
        let nx = (hx - MENU_PLACE_M[0]) / MENU_WIDTH_M + 0.5;
        let ny = 0.5 - (hy - MENU_PLACE_M[1]) / h_m;
        if !(0.0..=1.0).contains(&nx) || !(0.0..=1.0).contains(&ny) {
            return None;
        }
        let px = nx * c.w as f32;
        let py = ny * c.h as f32;
        let idx = self.rects.iter().position(|r| py >= r.top && py < r.bottom);
        let side = idx
            .and_then(|i| self.rects.get(i))
            .map(|r| if r.arrow_mid > 0.0 && px < r.arrow_mid { -1 } else { 1 })
            .unwrap_or(1);
        Some((idx, side, [hx, hy, MENU_PLACE_M[2]]))
    }
}

/// Cached RGBA canvases for the in-race VR HUD boards (Timing, Message, Gauges).
#[derive(Default)]
pub struct VrHudCache {
    pacer: BoardPacer,
    timing: Option<(RgbaCanvas, u64)>,
    message: Option<(RgbaCanvas, u64, String)>,
    gauges: Option<(RgbaCanvas, u64)>,
}

impl VrHudCache {
    pub fn update_timing(&mut self, now_s: f64, rows: &[(String, String)]) {
        if !self.pacer.due(now_s) && self.timing.is_some() {
            return;
        }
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
        let ver = self.timing.as_ref().map_or(1, |(_, v)| v.wrapping_add(1).max(1));
        self.timing = Some((c, ver));
    }

    pub fn update_message(&mut self, text: Option<&str>) {
        let s = text.unwrap_or("").trim();
        if s.is_empty() {
            self.message = None;
            return;
        }
        if self.message.as_ref().is_some_and(|(_, _, prev)| prev == s) {
            return;
        }
        let (w, h) = (860u32, 92u32);
        let mut c = RgbaCanvas::new(w, h);
        c.fill_round_rect(0.0, 0.0, w as f32, h as f32, 16.0, [9, 12, 16, 190]);
        c.stroke_round_rect(1.0, 1.0, w as f32 - 2.0, h as f32 - 2.0, 15.0, 2.0, [0xf2, 0xa5, 0x16, 165]);
        c.draw_text(s, w as f32 * 0.5, 22.0, 40.0, 1, w as f32 - 48.0, WHITE);
        let ver = self.message.as_ref().map_or(1, |(_, v, _)| v.wrapping_add(1).max(1));
        self.message = Some((c, ver, s.to_string()));
    }

    pub fn update_gauges(&mut self, speed: f64, units_kph: bool, rpm: f64, gear: i32) {
        let (w, h) = (520u32, 120u32);
        let mut c = RgbaCanvas::new(w, h);
        c.fill_round_rect(0.0, 0.0, w as f32, h as f32, 14.0, [9, 12, 16, 175]);
        c.stroke_round_rect(1.0, 1.0, w as f32 - 2.0, h as f32 - 2.0, 13.0, 2.0, [0xf2, 0xa5, 0x16, 120]);
        let spd = if units_kph { speed * 1.60934 } else { speed };
        let unit = if units_kph { "KPH" } else { "MPH" };
        c.draw_text(&format!("{:.0} {unit}", spd.abs()), 22.0, 32.0, 42.0, 0, 190.0, WHITE);
        let g = GEAR_LETTERS[(gear - 1).clamp(0, 5) as usize];
        c.draw_text(g, w as f32 * 0.5, 28.0, 50.0, 1, 80.0, ACCENT);
        c.draw_text(&format!("{:.0} RPM", rpm.max(0.0)), w as f32 - 22.0, 32.0, 36.0, 2, 200.0, TEXT);
        let ver = self.gauges.as_ref().map_or(1, |(_, v)| v.wrapping_add(1).max(1));
        self.gauges = Some((c, ver));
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
    pub menu_mem: XrInputMemory,
    pub menu_kind: VrMenuKind,
    pub menu: Option<VrMenu>,
    pub menu_fresh: bool,
    pub menu_board: MenuBoardCache,
    pub hud: VrHudCache,
    pub lobby: Option<LobbyState>,
    /// Per-race truck geometry for the seat and cab.
    pub truck_file: String,
    pub base_eye: [f64; 3],
    pub cab_fit: CabFit,
    pub last_truck_pos: Option<[f64; 3]>,
    /// Simulated head angles for `--vr-mock` (radians).
    pub mock_yaw: f32,
    pub mock_pitch: f32,
    /// Last frame's laser beams and hit dot in seat space.
    pub beams: Vec<XrBeam>,
    pub hit_dot_m: Option<[f32; 3]>,
    pub hover_side: i32,
}

impl Default for VrSession {
    fn default() -> Self {
        VrSession {
            calibration: NO_CALIBRATION,
            calibrated: false,
            horizon: HorizonTracker::new(),
            chase: ChaseSeat::new(),
            drive_mem: XrInputMemory::new(),
            menu_mem: XrInputMemory::new(),
            menu_kind: VrMenuKind::None,
            menu: None,
            menu_fresh: false,
            menu_board: MenuBoardCache::default(),
            hud: VrHudCache::default(),
            lobby: None,
            truck_file: String::new(),
            base_eye: [0.0, 3.9, 1.0],
            cab_fit: CabFit { half_width: 3.2, cowl: -0.75 },
            last_truck_pos: None,
            mock_yaw: 0.0,
            mock_pitch: 0.0,
            beams: Vec::new(),
            hit_dot_m: None,
            hover_side: 1,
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
        self.close_menu();
    }

    pub fn recenter(&mut self, head_pos_m: [f32; 3], head_quat: [f32; 4]) {
        self.calibration = calibrate(
            [head_pos_m[0] as f64, head_pos_m[1] as f64, head_pos_m[2] as f64],
            [head_quat[0] as f64, head_quat[1] as f64, head_quat[2] as f64, head_quat[3] as f64],
        );
        self.calibrated = true;
    }

    pub fn open_menu(&mut self, kind: VrMenuKind, menu: VrMenu) {
        self.menu_kind = kind;
        self.menu = Some(menu);
        self.menu_fresh = true;
    }

    pub fn close_menu(&mut self) {
        self.menu_kind = VrMenuKind::None;
        self.menu = None;
        self.beams.clear();
        self.hit_dot_m = None;
    }

    pub fn open_loading(&mut self, tr: &dyn Fn(&str) -> String, track_name: &str) {
        let menu = VrMenu::new(tr("Loading"), Vec::new(), false).with_lines(vec![track_name.to_string()]);
        self.open_menu(VrMenuKind::Loading, menu);
    }

    pub fn open_results(&mut self, results: &RaceResults, tr: &dyn Fn(&str) -> String) {
        let table: Vec<VrTableRow> = results
            .rows
            .iter()
            .take(8)
            .map(|r| {
                let time_or_score = r.score_text.clone().unwrap_or_else(|| {
                    if r.finished {
                        omc_rules::race_setup::format_race_time(r.race_time + r.penalty_ms / 1000.0)
                    } else if r.dq {
                        tr("DQ")
                    } else {
                        format!("{}/{}", r.laps, results.request.laps)
                    }
                });
                VrTableRow {
                    cells: vec![
                        omc_rules::race_setup::ordinal(r.place),
                        r.name.clone(),
                        r.truck_name.clone(),
                        time_or_score,
                    ],
                    highlight: r.player,
                }
            })
            .collect();
        let items = vec![
            VrMenuItem::action("again", tr("Race again")),
            VrMenuItem::action("lobby", tr("New race")),
            VrMenuItem::action("leave", tr("Leave VR")),
        ];
        let menu = VrMenu::new(tr("Winner's Circle"), items, false).with_table(table);
        self.open_menu(VrMenuKind::Results, menu);
    }

    pub fn build_pause_menu(settings: &Settings, tr: &dyn Fn(&str) -> String, keep_index: Option<usize>) -> VrMenu {
        let items = vec![
            VrMenuItem::action("resume", tr("Resume")),
            VrMenuItem::action("recenter", tr("Recentre view")),
            VrMenuItem::stepped("view", tr("View"), tr(settings.vr.view.name())),
            VrMenuItem::action("vr_options", tr("VR options")),
            VrMenuItem::action("end_race", tr("End race")),
            VrMenuItem::action("leave", tr("Leave VR")),
        ];
        let mut m = VrMenu::new(tr("Paused"), items, true);
        if let Some(i) = keep_index {
            m.hover(i);
        }
        m
    }

    pub fn build_vr_options_menu(&self, settings: &Settings, tr: &dyn Fn(&str) -> String, keep_index: Option<usize>) -> VrMenu {
        let off = settings.vr.seat_offset_for(&self.truck_file);
        let on_off = |b: bool| if b { tr("On") } else { tr("Off") };
        let items = vec![
            VrMenuItem::stepped("horizon_lock", tr("Horizon lock"), on_off(settings.vr.horizon_lock)),
            VrMenuItem::stepped("seat_z", tr("Seat forward"), format!("{:+.2} ft", off[2])),
            VrMenuItem::stepped("seat_y", tr("Seat height"), format!("{:+.2} ft", off[1])),
            VrMenuItem::stepped("seat_x", tr("Seat sideways"), format!("{:+.2} ft", off[0])),
            VrMenuItem::action("seat_reset", tr("Reset seat")),
            VrMenuItem::stepped("cab", tr("Cab"), on_off(settings.vr.cab)),
            VrMenuItem::stepped("cab_style", tr("Cab style"), tr(settings.vr.cab_style.name())),
            VrMenuItem::stepped("hud", tr("HUD"), on_off(settings.vr.hud)),
            VrMenuItem::stepped("steering", tr("Steering"), tr(settings.vr.steering.name())),
            VrMenuItem::stepped("view_distance", tr("View distance"), tr(settings.vr.view_distance.name())),
            VrMenuItem::action("back", tr("Back")),
        ];
        let mut m = VrMenu::new(tr("VR options"), items, true);
        if let Some(i) = keep_index {
            m.hover(i);
        }
        m
    }

    /// Applies a VR Options menu event to `settings`; returns `true` when settings changed,
    /// `false` if Back was chosen.
    pub fn apply_vr_option(&mut self, ev: &VrMenuEvent, settings: &mut Settings) -> Option<bool> {
        let mut step_seat = |axis: usize, dir: i32| {
            let cur = settings.vr.seat_offset_for(&self.truck_file);
            let mut delta = [0.0; 3];
            delta[axis] = dir as f64 * SEAT_STEP_FT;
            settings.vr.set_seat_offset(&self.truck_file, move_seat(cur, delta));
        };
        match ev {
            VrMenuEvent::Back => return Some(false),
            VrMenuEvent::Action(id) if id == "back" => return Some(false),
            VrMenuEvent::Action(id) if id == "seat_reset" => {
                settings.vr.set_seat_offset(&self.truck_file, [0.0; 3]);
                return Some(true);
            }
            VrMenuEvent::Change(id, dir) => match id.as_str() {
                "horizon_lock" => settings.vr.horizon_lock = !settings.vr.horizon_lock,
                "seat_x" => step_seat(0, *dir),
                "seat_y" => step_seat(1, *dir),
                "seat_z" => step_seat(2, *dir),
                "cab" => settings.vr.cab = !settings.vr.cab,
                "cab_style" => settings.vr.cab_style = settings.vr.cab_style.toggle(),
                "hud" => settings.vr.hud = !settings.vr.hud,
                "steering" => settings.vr.steering = settings.vr.steering.toggle(),
                "view_distance" => settings.vr.view_distance = settings.vr.view_distance.step(*dir),
                _ => return None,
            },
            _ => return None,
        }
        Some(true)
    }

    /// Updates menu board texture, laser beams, raycast hover, and controller menu navigation.
    pub fn step_menu(&mut self, xr: &XrFrameState) -> Option<VrMenuEvent> {
        let input: XrMenuOut = xr_menu_input(&xr.hands, &mut self.menu_mem, xr.display_time_s);
        let menu = self.menu.as_mut()?;
        self.menu_board.ensure_drawn(menu);

        // Update beams & raycast hover.
        self.beams.clear();
        self.hit_dot_m = None;
        self.hover_side = 1;
        for hand in [xr.hands.right, xr.hands.left].into_iter().flatten() {
            if let (Some(o), Some(d)) = (hand.aim_origin, hand.aim_dir) {
                let origin = [o[0] as f32, o[1] as f32, o[2] as f32];
                let dir = [d[0] as f32, d[1] as f32, d[2] as f32];
                let mut len = 3.0f32;
                if self.hit_dot_m.is_none() {
                    if let Some((idx, side, hit)) = self.menu_board.pick(origin, dir) {
                        let dx = hit[0] - origin[0];
                        let dy = hit[1] - origin[1];
                        let dz = hit[2] - origin[2];
                        len = (dx * dx + dy * dy + dz * dz).sqrt();
                        self.hit_dot_m = Some(hit);
                        self.hover_side = side;
                        if let Some(i) = idx {
                            menu.hover(i);
                        }
                    }
                }
                self.beams.push(XrBeam { origin_m: origin, dir, length_m: len });
            }
        }

        // Ignore the press that just opened the menu (docs/VR.md "Menus").
        if self.menu_fresh {
            self.menu_fresh = false;
            return None;
        }
        if input.up {
            menu.move_by(-1);
        }
        if input.down {
            menu.move_by(1);
        }
        if input.left {
            return menu.change(-1);
        }
        if input.right {
            return menu.change(1);
        }
        if input.select {
            return menu.select(self.hover_side);
        }
        if input.confirm {
            return menu.select(1);
        }
        if input.back {
            return menu.back();
        }
        None
    }

    /// Handles a keyboard key while a VR menu board is open (Arrows, Enter, Escape).
    pub fn menu_key(&mut self, code: &str) -> Option<VrMenuEvent> {
        let menu = self.menu.as_mut()?;
        match code {
            "ArrowUp" => {
                menu.move_by(-1);
                None
            }
            "ArrowDown" => {
                menu.move_by(1);
                None
            }
            "ArrowLeft" => menu.change(-1),
            "ArrowRight" => menu.change(1),
            "Enter" | "NumpadEnter" => menu.select(1),
            "Escape" => menu.back(),
            _ => None,
        }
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

/// Computes the VR view cycle list count for tests.
#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::vr::settings::VR_VIEWS;

    #[test]
    fn menu_board_rasterises_and_raycasts() {
        let mut cache = MenuBoardCache::default();
        let menu = VrMenu::new(
            "Race",
            vec![
                VrMenuItem::stepped("track", "Track", "Toxic Park"),
                VrMenuItem::action("start", "Start race"),
            ],
            true,
        );
        cache.ensure_drawn(&menu);
        assert!(cache.board().is_some());
        // Straight ahead ray hits the board.
        let hit = cache.pick([0.0, -0.08, 0.0], [0.0, 0.0, -1.0]);
        assert!(hit.is_some());
        // Ray pointing up misses.
        assert!(cache.pick([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]).is_none());
        assert_eq!(VR_VIEWS.len(), 3);
    }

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

    #[test]
    fn vr_options_menu_updates_settings() {
        let mut vr = VrSession::default();
        vr.truck_file = "BIGFOOT.TRK".into();
        let mut settings = Settings::default();
        assert!(settings.vr.horizon_lock);
        assert_eq!(vr.apply_vr_option(&VrMenuEvent::Change("horizon_lock".into(), 1), &mut settings), Some(true));
        assert!(!settings.vr.horizon_lock);
        assert_eq!(vr.apply_vr_option(&VrMenuEvent::Change("seat_y".into(), 2), &mut settings), Some(true));
        assert!((settings.vr.seat_offset_for("BIGFOOT.TRK")[1] - 0.5).abs() < 1e-6);
        assert_eq!(vr.apply_vr_option(&VrMenuEvent::Action("seat_reset".into()), &mut settings), Some(true));
        assert_eq!(settings.vr.seat_offset_for("BIGFOOT.TRK"), [0.0; 3]);
        assert_eq!(vr.apply_vr_option(&VrMenuEvent::Back, &mut settings), Some(false));
    }
}
