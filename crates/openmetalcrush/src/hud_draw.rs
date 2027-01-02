//! The 2D canvas calls the race HUD's OpenMTM2 modules make, as shapes of the renderer's HUD layer: the bitmap font
//! (`src/render/bitmap-text.js` `drawText`, `textWidth`, `createTextPanel`), images, the needle (`src/render/race-gauges.js`
//! `drawNeedle`) and plain strokes and fills. Window pixels throughout; `alpha` is the canvas's `globalAlpha` times
//! its element's opacity.

use crate::hud_art::{image_of, NeedleShape};
use omc_render::{Hud, HudShape, SpriteImage};
use omc_ui::bitmap::font::Font;

pub type Rgb = [u8; 3];

pub const BLACK: Rgb = [0, 0, 0];
/// The HUD's light grey (race.js `HUD_GREY`, race-gauges.js `GREY`).
pub const HUD_GREY: Rgb = [0xcf, 0xcf, 0xcf];

pub struct Canvas<'a> {
    pub hud: &'a mut Hud,
    pub alpha: f64,
    /// The window, pixels.
    pub size: [f64; 2],
}

/// The version mark in the corner of every screen (OpenMTM2 `src/ui/watermark.js`): "OpenMetalCrush v0.8.0" in the HUD's
/// font (FNT1_480, or OpenMTM2's own with "OpenMTM2 font in-game") at 0.7 of the HUD's whole-number scale (smaller than
/// OpenMTM2's, user report: it ran into the tachometer's figures), white over a black
/// shadow one font pixel down and right, at 0.7, 8 by 6 points from the right and bottom edges, `lift` points higher
/// (`liftWatermark`, over the replay's bar). Without the font, plain 12.6 point text (`.watermark`'s 18 at 0.7).
/// The watermark's size against OpenMTM2's (user report, 2026-12-15).
const WATERMARK_SIZE: f64 = 0.7;

/// The watermark's width in window pixels (0 when it could not be measured).
pub fn watermark(hud: &mut Hud, size: [f64; 2], ppp: f64, font: Option<&Font>, lift: f64) -> f64 {
    let text = crate::product::watermark();
    let [w, h] = size;
    if w < 1.0 || h < 1.0 {
        return 0.0;
    }
    let Some(font) = font else {
        hud.texts.push(omc_render::HudText { text, at: [8.0, (6.0 + lift) as f32], size: 18.0 * WATERMARK_SIZE as f32, color: [255, 255, 255, 178], anchor: omc_render::Anchor::BottomRight });
        return 0.0;
    };
    let scale = omc_rules::hud::gauges::hud_font_scale(h) * WATERMARK_SIZE;
    let width = Canvas::width(font, &text, scale).ceil() + scale;
    let height = (font.line_height as f64 * scale).ceil() + scale;
    let left = (w - width - (8.0 * ppp).round()).max(0.0);
    let top = (h - height - ((6.0 + lift) * ppp).round()).max(0.0);
    let mut c = Canvas::new(hud, size);
    c.alpha = 0.7;
    c.text(font, &text, left + scale, top + scale, BLACK, scale);
    c.text(font, &text, left, top, [255, 255, 255], scale);
    width
}

/// The vector text's quads name the shared glyph atlas as it is once the HUD is drawn (it may grow during the frame).
impl Drop for Canvas<'_> {
    fn drop(&mut self) {
        let pending = omc_ui::bitmap::ttf::PENDING_ATLAS;
        if !self.hud.shapes.iter().chain(&self.hud.over).any(|s| matches!(s, HudShape::Image { image, .. } if *image == pending)) {
            return;
        }
        let Some(fonts) = omc_ui::bitmap::ttf::SystemFonts::shared() else { return };
        let atlas = fonts.atlas_image();
        for s in self.hud.shapes.iter_mut().chain(self.hud.over.iter_mut()) {
            if let HudShape::Image { image, .. } = s {
                if *image == pending {
                    *image = atlas.id;
                }
            }
        }
        self.hud.use_image(&SpriteImage { id: atlas.id, width: atlas.width, height: atlas.height, rgba: atlas.rgba.clone() });
    }
}

impl<'a> Canvas<'a> {
    pub fn new(hud: &'a mut Hud, size: [f64; 2]) -> Canvas<'a> {
        Canvas { hud, alpha: 1.0, size }
    }

    fn rgba(&self, c: Rgb, a: f64) -> [u8; 4] {
        [c[0], c[1], c[2], (255.0 * (a * self.alpha).clamp(0.0, 1.0)).round() as u8]
    }

    /// `drawText`: `text` with its top left at (x, y), each font pixel `scale` window pixels; its width.
    pub fn text(&mut self, font: &Font, text: &str, x: f64, y: f64, color: Rgb, scale: f64) -> f64 {
        // OpenMTM2's own font (`font.vector`): the line's top at y, the letters centred in the bitmap font's line.
        if let (Some(style), Some(size)) = (font.vector_style(scale as f32), font.vector) {
            let Some(fonts) = omc_ui::bitmap::ttf::SystemFonts::shared() else { return 0.0 };
            let top = y + ((font.line_height as f64 - size as f64) * scale / 2.0).round();
            let mut quads = Vec::new();
            let w = fonts.draw(&style, text, x as f32, top as f32, 1.0, [0.0, 0.0], self.rgba(color, 1.0), None, 0.0, &mut quads);
            for q in quads {
                self.hud.shapes.push(HudShape::Image { image: q.image, src: q.src, dst: q.dst, color: q.color });
            }
            return w as f64;
        }
        let (space, gap) = font.spacing();
        let img = image_of(font);
        let tint = self.rgba(color, 1.0);
        self.hud.use_image(&img);
        let mut cx = x;
        for ch in text.chars() {
            if ch == ' ' {
                cx += space as f64 * scale;
                continue;
            }
            let Some(g) = font.glyph(ch) else { continue };
            let dst = [cx as f32, y as f32, (g.w as f64 * scale) as f32, (g.h as f64 * scale) as f32];
            self.hud.shapes.push(HudShape::Image { image: img.id, src: [g.x as f32, g.y as f32, g.w as f32, g.h as f32], dst, color: tint });
            cx += (g.w + gap) as f64 * scale;
        }
        cx - x
    }

    /// `textWidth`.
    pub fn width(font: &Font, text: &str, scale: f64) -> f64 {
        match font.vector_width(text, scale as f32) {
            Some(w) => w as f64,
            None => font.width(text) as f64 * scale,
        }
    }

    /// The whole image drawn into `dst` (window pixels).
    pub fn image(&mut self, img: &SpriteImage, dst: [f64; 4]) {
        self.hud.use_image(img);
        let color = self.rgba([255, 255, 255], 1.0);
        self.hud.shapes.push(HudShape::Image { image: img.id, src: [0.0, 0.0, img.width as f32, img.height as f32], dst: dst.map(|v| v as f32), color });
    }

    pub fn rect(&mut self, r: [f64; 4], color: Rgb, a: f64) {
        let color = self.rgba(color, a);
        self.hud.shapes.push(HudShape::Rect { rect: r.map(|v| v as f32), color });
    }

    pub fn line(&mut self, a: [f64; 2], b: [f64; 2], width: f64, color: Rgb, alpha: f64, round: bool) {
        let color = self.rgba(color, alpha);
        self.hud.shapes.push(HudShape::Line { a: a.map(|v| v as f32), b: b.map(|v| v as f32), width: width as f32, color, round });
    }

    /// A polyline stroked as one shape (a canvas path's `stroke()`), faded toward `fade`'s edges.
    pub fn path(&mut self, pts: &[[f64; 2]], width: f64, color: Rgb, alpha: f64, fade: Option<omc_render::HudFade>) {
        if pts.len() < 2 {
            return;
        }
        let color = self.rgba(color, alpha);
        self.hud.shapes.push(HudShape::Path { points: pts.iter().map(|p| p.map(|v| v as f32)).collect(), width: width as f32, color, fade });
    }

    pub fn disc(&mut self, c: [f64; 2], r: f64, color: Rgb, a: f64) {
        let color = self.rgba(color, a);
        self.hud.shapes.push(HudShape::Disc { centre: c.map(|v| v as f32), radius: r as f32, color });
    }

    pub fn ring(&mut self, c: [f64; 2], r: f64, width: f64, color: Rgb, a: f64) {
        let color = self.rgba(color, a);
        self.hud.shapes.push(HudShape::Ring { centre: c.map(|v| v as f32), radius: r as f32, width: width as f32, color });
    }

    pub fn tri(&mut self, pts: [[f64; 2]; 3], color: Rgb, a: f64) {
        let color = self.rgba(color, a);
        self.hud.shapes.push(HudShape::Tri { pts: pts.map(|p| p.map(|v| v as f32)), color });
    }

    /// `drawNeedle`: the model from (cx, cy) along `angle` (canvas radians), its tip `reach` out; a plain red line
    /// without the model.
    pub fn needle(&mut self, needle: Option<&[NeedleShape]>, cx: f64, cy: f64, angle: f64, reach: f64) {
        let Some(shapes) = needle else {
            let tip = [cx + angle.cos() * reach, cy + angle.sin() * reach];
            self.line([cx, cy], tip, (reach / 16.0).max(3.0), [0xe0, 0x10, 0x1e], 1.0, false);
            return;
        };
        let tip = shapes.iter().flat_map(|s| s.points.iter().map(|p| p[1])).fold(f32::MIN, f32::max) as f64;
        let k = reach / tip.max(1e-6);
        // Turned by angle + 90 degrees; the model's y is up.
        let (s, c) = (angle + std::f64::consts::FRAC_PI_2).sin_cos();
        let at = |p: [f32; 2]| {
            let (x, y) = (p[0] as f64 * k, -(p[1] as f64) * k);
            [cx + x * c - y * s, cy + x * s + y * c]
        };
        for (n, shape) in shapes.iter().enumerate() {
            let fill = omc_rules::hud::gauges::needle_fill(shape.color, n == 0);
            for t in shape.points.as_chunks::<3>().0 {
                self.tri([at(t[0]), at(t[1]), at(t[2])], fill, 1.0);
            }
        }
    }
}

/// A row of `createTextPanel`: a label, a value at the right, and an optional middle value after the label.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub label: String,
    pub value: Option<String>,
    pub middle: Option<String>,
    /// The label's colour where it is not the panel's (the player's row on a Rumble board).
    pub label_color: Option<Rgb>,
    /// The value as coloured pieces (render/bitmap-text.js `[{ text, color }]`: Combat's hit points), in place of
    /// `value`; a piece without a colour is the panel's.
    pub value_pieces: Option<Vec<(String, Option<Rgb>)>>,
}

impl Row {
    pub fn pair(label: impl Into<String>, value: impl Into<String>) -> Row {
        Row { label: label.into(), value: Some(value.into()), middle: None, label_color: None, value_pieces: None }
    }
}

/// `createTextPanel`'s options.
/// The width a value is set by. The in-game font's figures are not all one width, so a time right-aligned as it is
/// would wander a little each tick: a time ("00:11.67") is placed by its shape with every figure a 0 (the widest
/// figure), its first 0 the column's left edge, and drawn from there (user report, 2026-12-15). Other values are
/// right-aligned as they are.
pub fn time_template(v: &str) -> std::borrow::Cow<'_, str> {
    if v.contains(':') && v.chars().all(|c| c.is_ascii_digit() || matches!(c, ':' | '.' | '-' | ' ')) {
        v.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect::<String>().into()
    } else {
        v.into()
    }
}

pub struct Panel {
    pub width: f64,
    pub scale: f64,
    pub row_height: Option<f64>,
    pub fit: bool,
    pub color: Rgb,
}

impl Panel {
    /// The panel's canvas size for these rows (`set`'s sizes).
    pub fn size(&self, font: &Font, rows: &[Row]) -> [f64; 2] {
        let s = self.scale;
        let line_h = self.row_height.unwrap_or(font.line_height as f64 + 1.0) * s;
        let content = rows
            .iter()
            .map(|r| match &r.value {
                Some(v) => font.width(&r.label) as f64 + font.width(&time_template(v)) as f64 + 10.0,
                None => font.width(&r.label) as f64,
            } + 4.0)
            .fold(0.0, f64::max);
        let w = (if self.fit { 0.0 } else { self.width }).max(content.ceil()) * s;
        [w, rows.len() as f64 * line_h + 4.0 * s]
    }

    /// Draws the rows with the canvas's top left at (x, y), a one-pixel black shadow under each text.
    pub fn draw(&self, c: &mut Canvas, font: &Font, rows: &[Row], x: f64, y: f64) {
        let s = self.scale;
        let pad = 2.0 * s;
        let line_h = self.row_height.unwrap_or(font.line_height as f64 + 1.0) * s;
        let [w, _] = self.size(font, rows);
        for (i, row) in rows.iter().enumerate() {
            let ty = y + pad + i as f64 * line_h;
            let lx = x + pad;
            c.text(font, &row.label, lx + s, ty + s, BLACK, s);
            c.text(font, &row.label, lx, ty, row.label_color.unwrap_or(self.color), s);
            if let Some(m) = row.middle.as_deref().filter(|m| !m.is_empty()) {
                let mx = lx + Canvas::width(font, &format!("{} ", row.label), s) + 6.0 * s;
                c.text(font, m, mx + s, ty + s, BLACK, s);
                c.text(font, m, mx, ty, self.color, s);
            }
            if let Some(pieces) = &row.value_pieces {
                let total: f64 = pieces.iter().map(|(t, _)| Canvas::width(font, t, s)).sum();
                let mut vx = x + w - pad - total;
                for (t, col) in pieces {
                    c.text(font, t, vx + s, ty + s, BLACK, s);
                    c.text(font, t, vx, ty, col.unwrap_or(self.color), s);
                    vx += Canvas::width(font, t, s);
                }
            } else if let Some(v) = &row.value {
                let vx = x + w - pad - Canvas::width(font, &time_template(v), s);
                c.text(font, v, vx + s, ty + s, BLACK, s);
                c.text(font, v, vx, ty, self.color, s);
            }
        }
    }
}
