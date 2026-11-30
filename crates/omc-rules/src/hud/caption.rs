//! The in-race message bar, ported from OpenMTM2 `src/render/caption.js` (MONSTER_EXE_ANALYSIS.md 11, message system
//! 0x414280 to 0x4165a0): a dark bar at the bottom of a 640 x 480 picture kept in shape over the view, with the game's
//! large font; each message comes in with one of seven random transitions over a second, stays for its time, and goes
//! out with one of four over a second. This holds the message's state and poses; the app draws the letters.

pub const IN_SECONDS: f64 = 1.0;
pub const OUT_SECONDS: f64 = 1.0;
pub const IN_TRANSITIONS: u32 = 7;
pub const OUT_TRANSITIONS: u32 = 4;
pub const W: f64 = 640.0;
pub const H: f64 = 480.0;
pub const BAR_HEIGHT: f64 = 30.0;
pub const LINE_HEIGHT: f64 = 27.0;
/// The bar's colour, rgba(24, 28, 24, 0.82).
pub const BAR: [u8; 4] = [24, 28, 24, 209];
/// The widest a line may be: the canvas less a margin either side.
pub const MAX_LINE_WIDTH: f64 = W - 24.0;

/// `readingSeconds`: a second and a half, and a second for every 16 letters past the first 24.
pub fn reading_seconds(text: &str) -> f64 {
    1.5 + (text.chars().count() as f64 - 24.0).max(0.0) / 16.0
}

fn ease_out(t: f64) -> f64 {
    (2.0 - t) * t
}

#[derive(Debug, Clone, PartialEq)]
pub struct CaptionLine {
    pub text: String,
    pub width: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CaptionLayout {
    pub lines: Vec<CaptionLine>,
    pub width: f64,
    pub height: f64,
}

/// A line's width: `advance(ch, last)` is how far the pen moves for a letter (`advanceOf`).
fn width_of(text: &str, advance: &dyn Fn(char, bool) -> f64) -> f64 {
    let n = text.chars().count();
    text.chars().enumerate().map(|(i, c)| advance(c, i + 1 == n)).sum()
}

/// `layoutCaption`: the lines broken at spaces where one would pass `max_width`, and the bar's size.
pub fn layout_caption(text: &str, advance: &dyn Fn(char, bool) -> f64, max_width: f64) -> CaptionLayout {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let trial = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if !line.is_empty() && width_of(&trial, advance) > max_width {
            lines.push(std::mem::replace(&mut line, word.to_string()));
        } else {
            line = trial;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    let laid: Vec<CaptionLine> = lines.into_iter().map(|t| CaptionLine { width: width_of(&t, advance), text: t }).collect();
    let widest = laid.iter().map(|l| l.width).fold(0.0, f64::max);
    let height = BAR_HEIGHT + LINE_HEIGHT * (laid.len().max(1) - 1) as f64;
    CaptionLayout { width: (widest + 8.0).ceil(), height, lines: laid }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    In,
    Hold,
    Out,
}

/// A letter's offset and opacity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Letter {
    pub dx: f64,
    pub dy: f64,
    pub alpha: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum LetterRule {
    Whole,
    Reveal { e: f64, from_right: bool },
    Interlaced { left: f64, right: f64 },
    Fall { e: f64, t: f64 },
}

/// `captionPose`: the bar's top left, its rows' offsets and each letter's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub x: f64,
    pub y: f64,
    pub bar: bool,
    rule: LetterRule,
}

impl Pose {
    pub fn row_offset(&self, r: usize) -> f64 {
        match self.rule {
            LetterRule::Interlaced { left, right } => {
                if r % 2 == 1 {
                    right
                } else {
                    left
                }
            }
            _ => 0.0,
        }
    }

    pub fn letter(&self, i: usize, count: usize) -> Letter {
        match self.rule {
            LetterRule::Whole => Letter { dx: 0.0, dy: 0.0, alpha: 1.0 },
            LetterRule::Reveal { e, from_right } => {
                let along = if count > 1 { i as f64 / (count - 1) as f64 } else { 0.0 };
                let progress = e * 2.0 - if from_right { 1.0 - along } else { along };
                Letter { dx: 0.0, dy: 0.0, alpha: progress.clamp(0.0, 1.0) }
            }
            LetterRule::Interlaced { left, right } => Letter { dx: if i % 2 == 1 { right } else { left }, dy: 0.0, alpha: 1.0 },
            LetterRule::Fall { e, t } => Letter { dx: (((i * 7) % 5) as f64 - 2.0) * 14.0 * e, dy: (50.0 + (i % 4) as f64 * 25.0) * e, alpha: 1.0 - t },
        }
    }
}

pub fn caption_pose(phase: Phase, t: f64, kind: u32, bar: (f64, f64)) -> Pose {
    let (bw, bh) = bar;
    let (rest_x, rest_y) = ((W - bw) / 2.0, H * 0.98 - bh);
    let mut pose = Pose { x: rest_x, y: rest_y, bar: true, rule: LetterRule::Whole };
    match phase {
        Phase::Hold => {}
        Phase::In => {
            let e = ease_out(t);
            let k = 1.0 - e;
            match kind {
                0 => pose.x = rest_x + (W + bw * 0.1 - rest_x) * k,
                1 => pose.x = rest_x - (rest_x + bw * 1.1) * k,
                2 => pose.y = rest_y + (H - rest_y + bh * 0.1) * k,
                3..=5 => {
                    if kind == 3 {
                        pose.x = rest_x + (W - rest_x) * k;
                    } else if kind == 4 {
                        pose.y = rest_y + (H - rest_y) * k;
                    } else {
                        pose.x = rest_x - (rest_x + W * 0.5 + bw / 2.0) * k;
                    }
                    pose.rule = LetterRule::Reveal { e, from_right: kind == 5 };
                }
                _ => {
                    let left = -(bw * 0.5 + W * 0.5) * k;
                    pose.rule = LetterRule::Interlaced { left, right: -left };
                }
            }
        }
        Phase::Out => {
            let c = t * t;
            match kind {
                0 => pose.x = rest_x - (rest_x + bw * 1.1) * c,
                1 => pose.x = rest_x + (W + bw * 0.1 - rest_x) * c,
                2 => pose.y = rest_y + (H - rest_y + bh * 0.1) * c,
                _ => {
                    pose.bar = false;
                    pose.rule = LetterRule::Fall { e: ease_out(t), t };
                }
            }
        }
    }
    pose
}

/// The message on the bar (`createCaption`'s state).
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub text: String,
    pub layout: CaptionLayout,
    pub hold: f64,
    pub phase: Phase,
    pub elapsed: f64,
    pub in_kind: u32,
    pub out_kind: u32,
}

impl Message {
    /// Where the bar is now.
    pub fn pose(&self) -> Pose {
        let (kind, span) = match self.phase {
            Phase::Out => (self.out_kind, OUT_SECONDS),
            _ => (self.in_kind, IN_SECONDS),
        };
        let t = if self.phase == Phase::Hold { 1.0 } else { (self.elapsed / span).min(1.0) };
        caption_pose(self.phase, t, kind, (self.layout.width, self.layout.height))
    }
}

/// `createCaption`: one message at a time.
#[derive(Debug, Clone, Default)]
pub struct Caption {
    pub message: Option<Message>,
    seed: u64,
}

impl Caption {
    pub fn new(seed: u64) -> Caption {
        Caption { message: None, seed: seed | 1 }
    }

    fn random(&mut self) -> f64 {
        let mut s = self.seed.max(1);
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        self.seed = s;
        (s >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn active(&self) -> bool {
        self.message.is_some()
    }

    /// Show `text` for `seconds` between its transitions (`f64::INFINITY` until `clear`); the same text again only
    /// renews its time. `advance` measures the letters (`advanceOf`).
    pub fn show(&mut self, text: &str, seconds: f64, advance: &dyn Fn(char, bool) -> f64) {
        if text.is_empty() {
            return;
        }
        let seconds = seconds.max(reading_seconds(text));
        if let Some(m) = self.message.as_mut().filter(|m| m.text == text && m.phase != Phase::Out) {
            m.hold = seconds;
            if m.phase == Phase::Hold {
                m.elapsed = 0.0;
            }
            return;
        }
        let layout = layout_caption(text, advance, MAX_LINE_WIDTH);
        let in_kind = (self.random() * IN_TRANSITIONS as f64) as u32;
        let out_kind = (self.random() * OUT_TRANSITIONS as f64) as u32;
        self.message = Some(Message { text: text.to_string(), layout, hold: seconds, phase: Phase::In, elapsed: 0.0, in_kind, out_kind });
    }

    pub fn clear(&mut self) {
        if let Some(m) = self.message.as_mut().filter(|m| m.phase != Phase::Out) {
            m.phase = Phase::Out;
            m.elapsed = 0.0;
        }
    }

    pub fn update(&mut self, dt: f64) {
        let Some(m) = self.message.as_mut() else { return };
        m.elapsed += dt;
        if m.phase == Phase::In && m.elapsed >= IN_SECONDS {
            m.phase = Phase::Hold;
            m.elapsed = 0.0;
        } else if m.phase == Phase::Hold && m.elapsed >= m.hold {
            m.phase = Phase::Out;
            m.elapsed = 0.0;
        } else if m.phase == Phase::Out && m.elapsed >= OUT_SECONDS {
            self.message = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR_SIZE: (f64, f64) = (280.0, 30.0);

    #[test]
    fn rests_centred_at_98_percent() {
        let rest = caption_pose(Phase::Hold, 1.0, 0, BAR_SIZE);
        assert_eq!(rest.x, (640.0 - 280.0) / 2.0);
        assert_eq!(rest.y + 30.0, 480.0 * 0.98);
    }

    #[test]
    fn transitions_start_away_and_end_at_rest() {
        let rest = caption_pose(Phase::Hold, 1.0, 0, BAR_SIZE);
        for kind in 0..IN_TRANSITIONS {
            let (start, end) = (caption_pose(Phase::In, 0.0, kind, BAR_SIZE), caption_pose(Phase::In, 1.0, kind, BAR_SIZE));
            assert!((end.x - rest.x).abs() < 1e-6 && (end.y - rest.y).abs() < 1e-6);
            let moved = start.x != rest.x || start.y != rest.y || start.letter(5, 10).alpha < 1.0 || start.letter(1, 10).dx != 0.0;
            assert!(moved, "in {kind} starts away");
        }
        for kind in 0..OUT_TRANSITIONS {
            let (start, end) = (caption_pose(Phase::Out, 0.0, kind, BAR_SIZE), caption_pose(Phase::Out, 1.0, kind, BAR_SIZE));
            assert!((start.x - rest.x).abs() < 1e-6 && (start.y - rest.y).abs() < 1e-6);
            assert!(end.x != rest.x || end.y != rest.y || end.letter(0, 5).alpha == 0.0);
        }
    }

    #[test]
    fn slides_reveals_and_interlace() {
        let rest = caption_pose(Phase::Hold, 1.0, 0, BAR_SIZE);
        assert!(caption_pose(Phase::In, 0.0, 0, BAR_SIZE).x > rest.x);
        assert!(caption_pose(Phase::In, 0.0, 1, BAR_SIZE).x < rest.x);
        assert!(caption_pose(Phase::In, 0.0, 2, BAR_SIZE).y > rest.y);
        let half = caption_pose(Phase::In, 0.5, 0, BAR_SIZE).x - rest.x;
        let start = caption_pose(Phase::In, 0.0, 0, BAR_SIZE).x - rest.x;
        assert!(half < start / 2.0);
        let a = caption_pose(Phase::In, 0.3, 3, BAR_SIZE);
        assert!(a.letter(0, 10).alpha > a.letter(9, 10).alpha);
        let b = caption_pose(Phase::In, 0.3, 5, BAR_SIZE);
        assert!(b.letter(9, 10).alpha > b.letter(0, 10).alpha);
        let p = caption_pose(Phase::In, 0.2, 6, BAR_SIZE);
        assert!(p.row_offset(0) < 0.0 && p.row_offset(1) > 0.0);
        assert!(p.letter(0, 1).dx < 0.0 && p.letter(1, 1).dx > 0.0);
    }

    #[test]
    fn long_messages_break_into_lines() {
        // Every glyph 10 wide, a line 31 high: a letter advances 11, a space 13.
        let advance = |c: char, last: bool| if c == ' ' { (31.0f64 * 0.4).round() + 1.0 } else { 10.0 + if last { 0.0 } else { 1.0 } };
        let short = layout_caption("Chase Near of Snake Bite", &advance, MAX_LINE_WIDTH);
        assert_eq!((short.lines.len(), short.height), (1, 30.0));
        let text = "Fly-by: Terminal Velocity. Arrows steer (Up is nose down), A and Z throttle, Home and Page Up roll";
        let long = layout_caption(text, &advance, MAX_LINE_WIDTH);
        assert_eq!((long.lines.len(), long.height), (2, 57.0));
        assert!(long.lines.iter().all(|l| l.width <= MAX_LINE_WIDTH));
        assert_eq!(long.width, (long.lines.iter().map(|l| l.width).fold(0.0, f64::max) + 8.0).ceil());
        assert_eq!(long.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" "), text);
    }

    #[test]
    fn reading_time() {
        assert_eq!(reading_seconds("Chase Near"), 1.5);
        assert_eq!(reading_seconds(&"x".repeat(24)), 1.5);
        assert_eq!(reading_seconds(&"x".repeat(56)), 3.5);
        assert_eq!(reading_seconds(&"x".repeat(120)), 7.5);
    }

    #[test]
    fn a_message_runs_its_course() {
        let mut c = Caption::new(7);
        let adv = |_: char, _: bool| 10.0;
        c.show("Final lap!", 2.0, &adv);
        c.update(1.0);
        assert_eq!(c.message.as_ref().map(|m| m.phase), Some(Phase::Hold));
        c.update(2.0);
        assert_eq!(c.message.as_ref().map(|m| m.phase), Some(Phase::Out));
        c.update(1.0);
        assert!(!c.active());
    }
}
