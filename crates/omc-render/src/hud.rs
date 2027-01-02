//! The race's HUD drawn over the picture with egui. It stands where OpenMTM2's race view stacks its 2D canvases over the
//! WebGL one (`src/ui/screens/race.js`: the timing board, gauges, cockpit, finder, course map, name tags, caption):
//! `shapes` are those canvases' drawings in window pixels (the game's art and bitmap fonts as textured quads, the
//! needles and map marks as triangles, lines and dots), then the plain `panels` and `texts` placed in points from a
//! corner. What to draw is the app's; this only draws it. egui composites in gamma space, as the page does.

/// Where a text's position is measured from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    TopRight,
    TopCentre,
    Centre,
    BottomLeft,
    BottomRight,
    /// Centred on the point `at` from the top left (a cell of a panel).
    CentredAt,
    /// From the point `at` on, or up to it, its middle at that height.
    LeftAt,
    RightAt,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HudText {
    pub text: String,
    /// Points from the anchor's corner (inward).
    pub at: [f32; 2],
    pub size: f32,
    pub color: [u8; 4],
    pub anchor: Anchor,
}

/// A filled rectangle, points from the top left.
#[derive(Debug, Clone, PartialEq)]
pub struct HudPanel {
    pub rect: [f32; 4],
    pub color: [u8; 4],
}

/// A layer's fade toward the edges of a box (open-map.js's `destination-in` gradients): fully drawn between `top`
/// and `1 - bottom` of its height and `side` and `1 - side` of its width, nothing at the edges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudFade {
    pub rect: [f32; 4],
    pub top: f32,
    pub bottom: f32,
    pub side: f32,
}

impl HudFade {
    /// How solid the layer is at window pixel `at`.
    pub fn at(&self, at: [f32; 2]) -> f32 {
        let ramp = |f: f32, lead: f32, tail: f32| {
            if f <= 0.0 || f >= 1.0 {
                0.0
            } else if f < lead {
                f / lead
            } else if f > 1.0 - tail {
                (1.0 - f) / tail
            } else {
                1.0
            }
        };
        let [x, y, w, h] = self.rect;
        ramp((at[1] - y) / h.max(1e-6), self.top, self.bottom) * ramp((at[0] - x) / w.max(1e-6), self.side, self.side)
    }
}

/// One drawing of the canvases' layer, window pixels. Colours are sRGB with straight alpha.
#[derive(Debug, Clone, PartialEq)]
pub enum HudShape {
    /// `src` of the image (its pixels `[x, y, w, h]`) drawn into `dst`, tinted (a font sheet is white with its mask in
    /// the alpha), each texel a block (the canvases' `image-rendering: pixelated`).
    Image { image: u64, src: [f32; 4], dst: [f32; 4], color: [u8; 4] },
    /// A filled triangle (a needle's facet, a map chevron).
    Tri { pts: [[f32; 2]; 3], color: [u8; 4] },
    /// A filled rectangle `[x, y, w, h]`.
    Rect { rect: [f32; 4], color: [u8; 4] },
    /// A stroked segment with round ends when `round`.
    Line { a: [f32; 2], b: [f32; 2], width: f32, color: [u8; 4], round: bool },
    /// A polyline stroked as one shape, as a canvas `stroke()` of one path: its joins drawn once, so a see-through
    /// colour does not darken where the pieces meet. `fade`: faded toward a box's edges.
    Path { points: Vec<[f32; 2]>, width: f32, color: [u8; 4], fade: Option<HudFade> },
    /// A filled disc.
    Disc { centre: [f32; 2], radius: f32, color: [u8; 4] },
    /// A circle's outline.
    Ring { centre: [f32; 2], radius: f32, width: f32, color: [u8; 4] },
}

/// The image id of the rear-view mirror's live picture (the renderer's own texture, `Renderer::render` with a
/// `MirrorView`): an `HudShape::Image` naming it draws the picture as last drawn, nothing before the first.
pub const MIRROR_IMAGE: u64 = u64::MAX;

#[derive(Clone, Default)]
pub struct Hud {
    /// Every image `shapes` name (cheap: shared). Images the pass holds that are not here are let go.
    pub images: Vec<crate::sprites::SpriteImage>,
    pub shapes: Vec<HudShape>,
    /// Shapes over the FPS counter (the finder: race.js stacks `.race-finder` where the counter does not hide it).
    pub over: Vec<HudShape>,
    pub panels: Vec<HudPanel>,
    pub texts: Vec<HudText>,
}

impl Hud {
    /// The image is drawn this frame.
    pub fn use_image(&mut self, image: &crate::sprites::SpriteImage) {
        if !self.images.iter().any(|i| i.id == image.id) {
            self.images.push(image.clone());
        }
    }
}

pub(crate) struct HudPass {
    ctx: egui::Context,
    renderer: egui_wgpu::Renderer,
    /// The pass the app ran this frame with its panels (`run_ui`), drawn by the next `prepare`.
    pending: Option<egui::FullOutput>,
    textures: Textures,
    /// The shapes of the last pass `run_ui` ran, and whether this one's picture differs from it or egui asks to be run
    /// again at once (an animation): the menus skip drawing a frame that would look the same (OMC only).
    last_shapes: Vec<egui::epaint::ClippedShape>,
    changed: bool,
    busy: bool,
}

impl Drop for HudPass {
    /// A pass `run_ui` ran and no `prepare` drew (the headset draws no HUD; a renderer let go for another, as Enter VR
    /// opens one on the headset's device) goes with its textures: epaint stops a debug build that drops texture changes
    /// still to be made.
    fn drop(&mut self) {
        if let Some(out) = self.pending.as_mut() {
            out.textures_delta.clear();
        }
    }
}

/// The HUD's images as egui textures, by image id, and the renderer's own textures registered with egui (the mirror).
#[derive(Default)]
struct Textures(std::collections::HashMap<u64, egui::TextureHandle>, std::collections::HashMap<u64, (egui::TextureId, [usize; 2])>);

impl Textures {
    fn get(&self, id: u64) -> Option<(egui::TextureId, [usize; 2])> {
        self.1.get(&id).copied().or_else(|| self.0.get(&id).map(|t| (t.id(), t.size())))
    }

    /// Loads the images new this frame and lets go of those no longer named.
    fn sync(&mut self, ctx: &egui::Context, images: &[crate::sprites::SpriteImage]) {
        self.0.retain(|id, _| images.iter().any(|i| i.id == *id));
        for img in images {
            if self.0.contains_key(&img.id) {
                continue;
            }
            let (w, h) = (img.width.max(1) as usize, img.height.max(1) as usize);
            let pixels = if img.rgba.len() >= w * h * 4 { &img.rgba[..w * h * 4] } else { continue };
            let color = egui::ColorImage::from_rgba_unmultiplied([w, h], pixels);
            let handle = ctx.load_texture(format!("hud-{}", img.id), color, egui::TextureOptions::NEAREST);
            self.0.insert(img.id, handle);
        }
    }
}

fn color32(c: [u8; 4]) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

/// A segment clipped to `rect` (Liang-Barsky), in the same coordinates as `a`, `b`.
fn clip_segment(mut a: egui::Pos2, mut b: egui::Pos2, rect: egui::Rect) -> Option<(egui::Pos2, egui::Pos2)> {
    let d = b - a;
    let mut t0 = 0.0f32;
    let mut t1 = 1.0f32;
    for (p, q) in [
        (-d.x, a.x - rect.min.x),
        (d.x, rect.max.x - a.x),
        (-d.y, a.y - rect.min.y),
        (d.y, rect.max.y - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 {
                    return None;
                }
                t1 = t1.min(r);
            }
        }
    }
    a += d * t0;
    b = a + d * (t1 - t0);
    Some((a, b))
}

/// A path clipped to `rect` and subdivided into polylines so a per-vertex fade is sampled along the visible part.
fn fade_lines(pts: &[egui::Pos2], rect: egui::Rect, step: f32) -> Vec<Vec<egui::Pos2>> {
    let mut out: Vec<Vec<egui::Pos2>> = Vec::new();
    let mut cur: Vec<egui::Pos2> = Vec::new();
    for w in pts.windows(2) {
        match clip_segment(w[0], w[1], rect) {
            Some((a, b)) => {
                if cur.last().is_none_or(|last| (*last - a).length() > 0.01) {
                    if cur.len() > 1 {
                        out.push(std::mem::take(&mut cur));
                    } else {
                        cur.clear();
                    }
                    cur.push(a);
                }
                let steps = (((b - a).length() / step).ceil() as usize).max(1);
                for i in 1..=steps {
                    let q = a + (b - a) * (i as f32 / steps as f32);
                    if cur.last().is_none_or(|last| (*last - q).length() > 0.001) {
                        cur.push(q);
                    }
                }
            }
            None => {
                if cur.len() > 1 {
                    out.push(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
            }
        }
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}

/// The canvases' layer: quads of one image in a row go in one mesh.
fn paint_shapes(painter: &egui::Painter, textures: &Textures, shapes: &[HudShape], ppp: f32) {
    let p = |v: [f32; 2]| egui::pos2(v[0] / ppp, v[1] / ppp);
    let mut mesh: Option<(u64, egui::Mesh)> = None;
    let flush = |mesh: &mut Option<(u64, egui::Mesh)>| {
        if let Some((_, m)) = mesh.take() {
            painter.add(egui::Shape::mesh(m));
        }
    };
    for s in shapes {
        if let HudShape::Image { image, src, dst, color } = *s {
            let Some((tex, size)) = textures.get(image) else { continue };
            if mesh.as_ref().is_some_and(|(id, _)| *id != image) {
                flush(&mut mesh);
            }
            let m = &mut mesh.get_or_insert_with(|| (image, egui::Mesh::with_texture(tex))).1;
            let [tw, th] = size.map(|v| v as f32);
            let uv = egui::Rect::from_min_max(egui::pos2(src[0] / tw, src[1] / th), egui::pos2((src[0] + src[2]) / tw, (src[1] + src[3]) / th));
            m.add_rect_with_uv(egui::Rect::from_min_max(p([dst[0], dst[1]]), p([dst[0] + dst[2], dst[1] + dst[3]])), uv, color32(color));
            continue;
        }
        flush(&mut mesh);
        if let HudShape::Path { points, width, color, fade } = s {
            if points.len() > 1 {
                let pts: Vec<egui::Pos2> = points.iter().map(|&v| p(v)).collect();
                let c = color32(*color);
                match *fade {
                    None => {
                        painter.add(egui::Shape::line(pts, egui::epaint::PathStroke::new(width / ppp, c)));
                    }
                    Some(f) => {
                        // The fade is a per-pixel mask in the canvases ("destination-in" gradients), not just a
                        // per-vertex colour: a long straight can cross the whole strip with both its endpoints
                        // outside the fade box, and its vertices would all be transparent. Clip each segment to the
                        // fade box and subdivide it there so the ramp is sampled along the drawn part.
                        let rect = egui::Rect::from_min_size(
                            egui::pos2(f.rect[0] / ppp, f.rect[1] / ppp),
                            egui::vec2(f.rect[2] / ppp, f.rect[3] / ppp),
                        );
                        let step = 3.0f32;
                        for poly in fade_lines(&pts, rect, step) {
                            let stroke = egui::epaint::PathStroke::new_uv(width / ppp, move |_, at| {
                                c.gamma_multiply(f.at([at.x * ppp, at.y * ppp]))
                            });
                            painter.add(egui::Shape::line(poly, stroke));
                        }
                    }
                }
            }
            continue;
        }
        match *s {
            HudShape::Tri { pts, color } => {
                let mut m = egui::Mesh::default();
                for v in pts {
                    m.colored_vertex(p(v), color32(color));
                }
                m.add_triangle(0, 1, 2);
                painter.add(egui::Shape::mesh(m));
            }
            HudShape::Rect { rect, color } => {
                painter.rect_filled(egui::Rect::from_min_size(p([rect[0], rect[1]]), egui::vec2(rect[2] / ppp, rect[3] / ppp)), 0.0, color32(color));
            }
            HudShape::Line { a, b, width, color, round } => {
                let stroke = egui::Stroke::new(width / ppp, color32(color));
                painter.line_segment([p(a), p(b)], stroke);
                if round && width > 2.0 {
                    painter.circle_filled(p(a), width / 2.0 / ppp, color32(color));
                    painter.circle_filled(p(b), width / 2.0 / ppp, color32(color));
                }
            }
            HudShape::Path { .. } => {}
            HudShape::Disc { centre, radius, color } => {
                painter.circle_filled(p(centre), radius / ppp, color32(color));
            }
            HudShape::Ring { centre, radius, width, color } => {
                painter.circle_stroke(p(centre), radius / ppp, egui::Stroke::new(width / ppp, color32(color)));
            }
            HudShape::Image { .. } => {}
        }
    }
    flush(&mut mesh);
}

/// The HUD's panels and texts, on the foreground layer of the pass.
fn paint_hud(ctx: &egui::Context, textures: &mut Textures, hud: &Hud, points: egui::Vec2) {
    textures.sync(ctx, &hud.images);
    // Under the app's windows (the pause menu's dim goes over it), over the picture.
    let shapes = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::unique("hud-canvases")));
    paint_shapes(&shapes, textures, &hud.shapes, ctx.pixels_per_point());
    // A foreground layer that is not an area: egui paints it after the areas of its order, the FPS counter among them.
    if !hud.over.is_empty() {
        let over = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("hud-over")));
        paint_shapes(&over, textures, &hud.over, ctx.pixels_per_point());
    }
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("hud")));
    for p in &hud.panels {
        let [x, y, w, h] = p.rect;
        let c = egui::Color32::from_rgba_unmultiplied(p.color[0], p.color[1], p.color[2], p.color[3]);
        painter.rect_filled(egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h)), 4.0, c);
    }
    for t in &hud.texts {
        let (pos, align) = match t.anchor {
            Anchor::TopLeft => (egui::pos2(t.at[0], t.at[1]), egui::Align2::LEFT_TOP),
            Anchor::TopRight => (egui::pos2(points.x - t.at[0], t.at[1]), egui::Align2::RIGHT_TOP),
            Anchor::TopCentre => (egui::pos2(points.x / 2.0 + t.at[0], t.at[1]), egui::Align2::CENTER_TOP),
            Anchor::Centre => (egui::pos2(points.x / 2.0 + t.at[0], points.y / 2.0 + t.at[1]), egui::Align2::CENTER_CENTER),
            Anchor::BottomLeft => (egui::pos2(t.at[0], points.y - t.at[1]), egui::Align2::LEFT_BOTTOM),
            Anchor::BottomRight => (egui::pos2(points.x - t.at[0], points.y - t.at[1]), egui::Align2::RIGHT_BOTTOM),
            Anchor::CentredAt => (egui::pos2(t.at[0], t.at[1]), egui::Align2::CENTER_CENTER),
            Anchor::LeftAt => (egui::pos2(t.at[0], t.at[1]), egui::Align2::LEFT_CENTER),
            Anchor::RightAt => (egui::pos2(t.at[0], t.at[1]), egui::Align2::RIGHT_CENTER),
        };
        let c = egui::Color32::from_rgba_unmultiplied(t.color[0], t.color[1], t.color[2], t.color[3]);
        let font = egui::FontId::monospace(t.size);
        // A dark edge so the text reads over any ground.
        painter.text(pos + egui::vec2(1.5, 1.5), align, &t.text, font.clone(), egui::Color32::from_black_alpha(200));
        painter.text(pos, align, &t.text, font, c);
    }
}

impl HudPass {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> HudPass {
        HudPass { ctx: egui::Context::default(), renderer: egui_wgpu::Renderer::new(device, format, egui_wgpu::RendererOptions::default()), pending: None, textures: Textures::default(), last_shapes: Vec::new(), changed: true, busy: false }
    }

    /// The egui context the HUD and the app's panels share.
    pub fn context(&self) -> &egui::Context {
        &self.ctx
    }

    /// Run this frame's egui pass with the app's input and panels (`ui`) over the HUD; the next `prepare` draws it in
    /// place of the HUD-only pass. Returns what egui asks of the platform (the cursor, copied text).
    pub fn run_ui(&mut self, input: egui::RawInput, hud: &Hud, mut ui: impl FnMut(&egui::Context)) -> egui::PlatformOutput {
        let points = input.screen_rect.map(|r| r.size()).unwrap_or(egui::vec2(800.0, 600.0));
        let textures = &mut self.textures;
        let mut out = self.ctx.run_pass(input, |ctx| {
            paint_hud(ctx, textures, hud, points);
            ui(ctx);
        });
        let platform = std::mem::take(&mut out.platform_output);
        self.changed = out.shapes != self.last_shapes || !out.textures_delta.is_empty();
        self.busy = out.viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.repaint_delay.is_zero());
        self.last_shapes.clone_from(&out.shapes);
        // A frame that was not drawn keeps its textures for the next one.
        if let Some(mut older) = self.pending.take() {
            older.textures_delta.append(std::mem::take(&mut out.textures_delta));
            out.textures_delta = std::mem::take(&mut older.textures_delta);
        }
        self.pending = Some(out);
        platform
    }

    /// Whether the last `run_ui` pass looks different from the one before it, and whether egui wants another pass at
    /// once.
    pub fn ui_changed(&self) -> (bool, bool) {
        (self.changed, self.busy)
    }

    /// Lays the HUD out (or takes the pass `run_ui` ran) and uploads what it needs; returns the primitives to draw and
    /// the screen.
    pub fn prepare(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, hud: &Hud, size: [u32; 2], scale: f32,
    ) -> (Vec<egui::ClippedPrimitive>, egui_wgpu::ScreenDescriptor) {
        let points = egui::vec2(size[0] as f32 / scale, size[1] as f32 / scale);
        let mut out = match self.pending.take() {
            Some(out) => out,
            None => {
                let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, points)), ..Default::default() };
                if let Some(v) = input.viewports.get_mut(&input.viewport_id) {
                    v.native_pixels_per_point = Some(scale);
                } else {
                    input.viewports.insert(input.viewport_id, egui::ViewportInfo { native_pixels_per_point: Some(scale), ..Default::default() });
                }
                let textures = &mut self.textures;
                self.ctx.run_pass(input, |ctx| paint_hud(ctx, textures, hud, points))
            }
        };
        for (id, deltas) in &out.textures_delta.set {
            for delta in deltas {
                self.renderer.update_texture(device, queue, *id, delta);
            }
        }
        let ppp = if out.pixels_per_point > 0.0 { out.pixels_per_point } else { scale };
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: ppp };
        let prims = self.ctx.tessellate(std::mem::take(&mut out.shapes), ppp);
        let extra = self.renderer.update_buffers(device, queue, encoder, &prims, &screen);
        debug_assert!(extra.is_empty());
        for id in &out.textures_delta.free {
            self.renderer.free_texture(id);
        }
        out.textures_delta.clear();
        (prims, screen)
    }

    /// One of the renderer's own textures drawn by the HUD as image `id` (the mirror's picture), `size` texels;
    /// registered once, then pointed at the new view when it is made again.
    pub fn set_native(&mut self, device: &wgpu::Device, id: u64, view: &wgpu::TextureView, size: [usize; 2]) {
        let filter = wgpu::FilterMode::Linear;
        match self.textures.1.get_mut(&id) {
            Some((tex, s)) => {
                self.renderer.update_egui_texture_from_wgpu_texture(device, view, filter, *tex);
                *s = size;
            }
            None => {
                let tex = self.renderer.register_native_texture(device, view, filter);
                self.textures.1.insert(id, (tex, size));
            }
        }
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'static>, prims: &[egui::ClippedPrimitive], screen: &egui_wgpu::ScreenDescriptor) {
        self.renderer.render(pass, prims, screen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_faded_path_clips_and_subdivides_a_segment_crossing_the_fade_box() {
        let rect = egui::Rect::from_min_max(egui::pos2(10.0, 10.0), egui::pos2(20.0, 20.0));
        let lines = fade_lines(&[egui::pos2(0.0, 15.0), egui::pos2(30.0, 15.0)], rect, 2.0);
        assert_eq!(lines.len(), 1, "one continuous visible piece");
        assert!((lines[0][0] - egui::pos2(10.0, 15.0)).length() < 1e-4);
        assert!((*lines[0].last().unwrap() - egui::pos2(20.0, 15.0)).length() < 1e-4);
        assert!(lines[0].len() >= 6, "subdivided across the box: {}", lines[0].len());
        assert!(lines[0].iter().all(|p| rect.contains(*p)));
        assert!(fade_lines(&[egui::pos2(0.0, 0.0), egui::pos2(5.0, 5.0)], rect, 2.0).is_empty());
    }
}
