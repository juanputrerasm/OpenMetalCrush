//! The toggleable FPS counter: a small debug panel in the top right corner of a race or replay. Ports OpenMTM2
//! `src/ui/fps-counter.js` (`createFpsCounter`); the rate is `omc_rules::fps`'s tracker. A click copies its figures
//! and the screen's report lines, for a report of a slow race.

use egui::{Color32, Context, Id, Pos2, Rect, Sense, Vec2};
use omc_rules::fps::{format_fps, FpsTracker};

/// Frame times at or under this read as good (60 FPS) on the graph, milliseconds (`FPS_GOOD_MS`).
pub const FPS_GOOD_MS: f64 = 1000.0 / 60.0;
/// At or under this, okay (30 FPS) (`FPS_OKAY_MS`).
pub const FPS_OKAY_MS: f64 = 1000.0 / 30.0;
/// The graph clips frame times above this (`FPS_GRAPH_MAX_MS`).
pub const FPS_GRAPH_MAX_MS: f64 = 50.0;
const GRAPH_W: usize = 200;
const GRAPH_H: f32 = 48.0;
/// The text is written again this often, milliseconds (`TEXT_MS`).
const TEXT_MS: f64 = 250.0;

/// A frame within this of a threshold reads as under it, ms (`FPS_BAR_SLACK_MS`): a 60 Hz display's frames come 16.67
/// ms apart give or take a fraction, and were half of them yellow.
pub const FPS_BAR_SLACK_MS: f64 = 1.0;

fn bar_color(ms: f64) -> Color32 {
    if ms <= FPS_GOOD_MS + FPS_BAR_SLACK_MS {
        Color32::from_rgb(0x7f, 0xd6, 0x7f)
    } else if ms <= FPS_OKAY_MS + FPS_BAR_SLACK_MS {
        Color32::from_rgb(0xf2, 0xc1, 0x4e)
    } else {
        Color32::from_rgb(0xe0, 0x55, 0x55)
    }
}

/// The counter's figures (`stats`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FpsStats {
    pub fps: f64,
    pub average: f64,
    pub low1: f64,
    pub avg_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub worst_ms: f64,
    pub count: usize,
}

#[derive(Debug, Clone)]
pub struct FpsCounter {
    tracker: FpsTracker,
    visible: bool,
    main: String,
    sub: String,
    sim_line: Option<String>,
    draw_line: Option<String>,
    last_text: f64,
    sim: (f64, u32, u64, f64, f64, f64),
    draw: (f64, u32, u64, u64),
    copied_at: Option<f64>,
    now: f64,
}

impl FpsCounter {
    pub fn new(visible: bool) -> FpsCounter {
        FpsCounter {
            tracker: FpsTracker::default(),
            visible,
            main: format_fps(60.0),
            sub: "warming up".into(),
            sim_line: None,
            draw_line: None,
            last_text: -TEXT_MS,
            sim: (0.0, 0, 0, 0.0, 0.0, 0.0),
            draw: (0.0, 0, 0, 0),
            copied_at: None,
            now: 0.0,
        }
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    pub fn set_visible(&mut self, on: bool) {
        self.visible = on;
        if on {
            self.last_text = -TEXT_MS;
            self.write_text();
        }
    }

    /// The FPS counter key (`toggle`); the new state.
    pub fn toggle(&mut self) -> bool {
        self.set_visible(!self.visible);
        self.visible
    }

    pub fn stats(&self) -> FpsStats {
        let t = &self.tracker;
        FpsStats { fps: t.fps(), average: t.average(), low1: t.low1(), avg_ms: t.avg_ms(), p95_ms: t.p95_ms(), p99_ms: t.p99_ms(), worst_ms: t.worst_ms(), count: t.count() }
    }

    fn write_text(&mut self) {
        let t = &self.tracker;
        self.main = format!("{} FPS avg {} 1% low {}", t.fps().round(), t.average().round(), t.low1().round());
        self.sub = format!("{:.1} ms avg {:.1} ms p99 {:.1} ms worst ({})", t.avg_ms(), t.p99_ms(), t.worst_ms(), t.count());
    }

    /// A drawn frame of `dt` seconds at `now_ms` (`update`): the smoothed rate.
    pub fn update(&mut self, dt: f64, now_ms: f64) -> f64 {
        self.now = now_ms;
        let fps = self.tracker.update(dt);
        // A clock that went back (a caller's clock started again) writes at once rather than never.
        if now_ms < self.last_text {
            self.last_text = -TEXT_MS;
        }
        if self.visible && now_ms - self.last_text >= TEXT_MS {
            self.last_text = now_ms;
            self.write_text();
        }
        fps
    }

    /// The simulation's side (`noteSim`): one reply carrying `steps`, its round trip.
    pub fn note_sim(&mut self, now_ms: f64, steps: u32, trip_ms: f64) {
        let (from, replies, total, gap, trip, last) = &mut self.sim;
        if *last > 0.0 {
            *gap = gap.max(now_ms - *last);
        }
        *last = now_ms;
        *replies += 1;
        *total += steps as u64;
        *trip = trip.max(trip_ms);
        if now_ms - *from < 1000.0 {
            return;
        }
        let secs = (now_ms - *from) / 1000.0;
        self.sim_line = Some(format!(
            "sim {} steps/s, {} replies/s, gap {:.0} ms, trip {:.1} ms",
            (*total as f64 / secs).round(),
            (*replies as f64 / secs).round(),
            gap,
            trip
        ));
        *from = now_ms;
        *replies = 0;
        *total = 0;
        *gap = 0.0;
        *trip = 0.0;
    }

    /// What the frame cost to draw (`noteDraw`): draw calls and triangles, averaged over a second.
    pub fn note_draw(&mut self, now_ms: f64, calls: u64, triangles: u64) {
        let (from, frames, c, tri) = &mut self.draw;
        *frames += 1;
        *c += calls;
        *tri += triangles;
        if now_ms - *from < 1000.0 {
            return;
        }
        self.draw_line = Some(format!("draw {} calls, {}k triangles", (*c as f64 / *frames as f64).round(), (*tri as f64 / *frames as f64 / 1000.0).round()));
        *from = now_ms;
        *frames = 0;
        *c = 0;
        *tri = 0;
    }

    /// The panel's figures and the screen's own lines, as text (`reportText`).
    pub fn report_text(&self, report: &[String]) -> String {
        let mut lines = vec![self.main.clone(), self.sub.clone()];
        lines.extend(self.sim_line.clone());
        lines.extend(self.draw_line.clone());
        lines.extend(report.iter().cloned());
        lines.retain(|l| !l.is_empty());
        lines.join("\n")
    }

    /// Draw it in the top right corner while shown; `report` are the lines a click copies with the figures, `hint`
    /// its hover text.
    pub fn show(&mut self, ctx: &Context, hint: Option<&str>, report: &[String]) {
        if !self.visible {
            return;
        }
        let copied = self.copied_at.is_some_and(|t| self.now - t < 600.0);
        let border = if copied { Color32::from_rgb(0x7f, 0xd6, 0x7f) } else { Color32::from_gray(0x55) };
        let r = egui::Area::new(Id::unique("omc-fps-counter")).anchor(egui::Align2::RIGHT_TOP, [-10.0, 8.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::new().fill(Color32::from_black_alpha(140)).stroke((1.0, border)).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                let main = egui::RichText::new(&self.main).monospace().strong().color(Color32::from_gray(0xcf));
                ui.label(main);
                for line in std::iter::once(&self.sub).chain(self.sim_line.iter()).chain(self.draw_line.iter()) {
                    ui.label(egui::RichText::new(line).monospace().small().color(Color32::from_gray(0x9f)));
                }
                let (rect, _) = ui.allocate_exact_size(Vec2::new(GRAPH_W as f32, GRAPH_H), Sense::hover());
                self.paint_graph(ui.painter(), rect);
            });
        });
        // Clicked, not focusable: an egui widget with the focus would take the race's keys (egui-winit hands every key
        // to the focused widget), and the arrows give the focus to the nearest focusable one.
        let response = r.response.interact(Sense::CLICK);
        let response = match hint {
            Some(h) => response.on_hover_text(h),
            None => response,
        };
        if response.clicked() {
            ctx.copy_text(self.report_text(report));
            self.copied_at = Some(self.now);
        }
    }

    /// One column per point, the worst frame in it, so hitches stay visible; the 60 and 30 FPS lines.
    fn paint_graph(&self, painter: &egui::Painter, rect: Rect) {
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(90));
        let y_of = |ms: f64| rect.bottom() - (ms.min(FPS_GRAPH_MAX_MS) / FPS_GRAPH_MAX_MS) as f32 * GRAPH_H;
        for ms in [FPS_GOOD_MS, FPS_OKAY_MS] {
            let y = y_of(ms).round() + 0.5;
            painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], (1.0, Color32::from_white_alpha(90)));
        }
        let samples: Vec<f64> = self.tracker.samples().collect();
        if samples.is_empty() {
            return;
        }
        for x in 0..GRAPH_W {
            let from = x * samples.len() / GRAPH_W;
            let to = ((x + 1) * samples.len() / GRAPH_W).max(from + 1).min(samples.len());
            let worst = samples[from.min(samples.len() - 1)..to].iter().fold(0.0f64, |w, s| w.max(s * 1000.0));
            let h = ((worst.min(FPS_GRAPH_MAX_MS) / FPS_GRAPH_MAX_MS) as f32 * GRAPH_H).round().max(1.0);
            let left = rect.left() + x as f32;
            painter.rect_filled(Rect::from_min_max(Pos2::new(left, rect.bottom() - h), Pos2::new(left + 1.0, rect.bottom())), 0.0, bar_color(worst));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_follows_the_frames_and_the_report_holds_the_lines() {
        let mut c = FpsCounter::new(false);
        assert_eq!(c.sub, "warming up");
        for i in 0..120 {
            c.update(1.0 / 60.0, i as f64 * 16.7);
        }
        assert_eq!(c.sub, "warming up", "hidden: the text is not written");
        assert!(c.toggle());
        assert!(c.main.starts_with("60 FPS avg 60"));
        for i in 0..70 {
            c.note_sim(i as f64 * 16.7, 1, 0.5);
            c.note_draw(i as f64 * 16.7, 120, 50_000);
        }
        let text = c.report_text(&["Track: TPARK".into()]);
        assert!(text.contains("sim ") && text.contains("draw 120 calls, 50k triangles") && text.ends_with("Track: TPARK"));
        let ctx = Context::default();
        crate::panels::test_pass(&ctx, |ctx| c.show(ctx, None, &[]));
    }

    #[test]
    fn the_text_keeps_moving_when_the_clock_starts_again() {
        let mut c = FpsCounter::new(true);
        for i in 0..600 {
            c.update(1.0 / 60.0, 10_000.0 + i as f64 * 16.7);
        }
        // A second race whose clock starts from zero: the text follows its frames, not the first race's last time.
        for i in 0..60 {
            c.update(1.0 / 30.0, i as f64 * 33.3);
        }
        assert!(c.main.starts_with("3"), "{}", c.main);
    }

    // OpenMTM2 tests/fps.test.mjs: "the FPS graph shows a 60 Hz display's frames as good".
    #[test]
    fn a_60_hz_displays_frames_read_as_good() {
        let (good, okay, bad) = (bar_color(16.0), bar_color(25.0), bar_color(40.0));
        assert_eq!(bar_color(16.8), good);
        assert_eq!(bar_color(17.5), good);
        assert_eq!(bar_color(19.0), okay);
        assert_eq!(bar_color(34.0), okay);
        assert_eq!(bar_color(35.0), bad);
        assert_ne!(good, okay);
        assert_ne!(okay, bad);
    }
}
