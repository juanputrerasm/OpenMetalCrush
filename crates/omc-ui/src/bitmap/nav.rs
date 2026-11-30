//! The menus with a gamepad or the keyboard alone, ported from OpenMTM2 `src/ui/gamepad-nav.js`: the D-pad, the left
//! stick or the arrow keys move the focus to the nearest control that way; A (Enter) presses it, B (Escape) goes back
//! or puts an edited value back; LB and RB step through tabs. A held direction repeats after 380 ms, then every 130 ms.
//!
//! What a press does to each kind of control (a list opened, a slider taken to edit) is the widgets' (`ui.rs`); this
//! is the picking and the pad's timing.

/// Standard-mapping button numbers (`PAD`).
pub mod pad {
    pub const A: usize = 0;
    pub const B: usize = 1;
    pub const X: usize = 2;
    pub const Y: usize = 3;
    pub const LB: usize = 4;
    pub const RB: usize = 5;
    pub const BACK: usize = 8;
    pub const START: usize = 9;
    pub const UP: usize = 12;
    pub const DOWN: usize = 13;
    pub const LEFT: usize = 14;
    pub const RIGHT: usize = 15;
}

pub const STICK: f64 = 0.5;
pub const REPEAT_FIRST_MS: f64 = 380.0;
pub const REPEAT_MS: f64 = 130.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// A rectangle `[x, y, w, h]`.
pub type Rect = [f32; 4];

/// `pickInDirection`: the rectangle nearest `from` that way, as an index into `rects`. A candidate must lie that way
/// from the centre; it scores its distance along the way plus twice its offset across it.
pub fn pick_in_direction(from: Rect, rects: &[Rect], dir: Dir) -> Option<usize> {
    let c = |r: &Rect| (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
    let (fx, fy) = c(&from);
    let mut best = None;
    let mut best_score = f32::INFINITY;
    for (i, r) in rects.iter().enumerate() {
        let (x, y) = c(r);
        let (dx, dy) = (x - fx, y - fy);
        let (along, across) = match dir {
            Dir::Up => (-dy, dx.abs()),
            Dir::Down => (dy, dx.abs()),
            Dir::Left => (-dx, dy.abs()),
            Dir::Right => (dx, dy.abs()),
        };
        if along <= 1.0 {
            continue;
        }
        let score = along + across * 2.0;
        if score < best_score {
            best_score = score;
            best = Some(i);
        }
    }
    best
}

/// A menu press of the pad, as the keyboard's: what the menus hear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavPress {
    Move(Dir),
    Accept,
    Back,
    TabPrev,
    TabNext,
    Start,
}

/// The pad's menu timing (the `loop`): button edges and the repeating directions.
#[derive(Debug, Default)]
pub struct PadNav {
    prev: Vec<bool>,
    repeat_at: [Option<f64>; 4],
}

impl PadNav {
    /// One poll: `pressed` by standard button number, `axes` the left stick's x and y (down positive), `now_ms`.
    pub fn poll(&mut self, pressed: &[bool], axes: [f64; 2], now_ms: f64) -> Vec<NavPress> {
        let mut out = Vec::new();
        let down = |i: usize| pressed.get(i).copied().unwrap_or(false);
        let edge = |i: usize| down(i) && !self.prev.get(i).copied().unwrap_or(false);
        for (b, p) in [(pad::A, NavPress::Accept), (pad::B, NavPress::Back), (pad::LB, NavPress::TabPrev), (pad::RB, NavPress::TabNext), (pad::START, NavPress::Start)] {
            if edge(b) {
                out.push(p);
            }
        }
        let held = [
            (Dir::Up, down(pad::UP) || axes[1] < -STICK),
            (Dir::Down, down(pad::DOWN) || axes[1] > STICK),
            (Dir::Left, down(pad::LEFT) || axes[0] < -STICK),
            (Dir::Right, down(pad::RIGHT) || axes[0] > STICK),
        ];
        for (k, (dir, on)) in held.into_iter().enumerate() {
            if !on {
                self.repeat_at[k] = None;
                continue;
            }
            match self.repeat_at[k] {
                None => {
                    self.repeat_at[k] = Some(now_ms + REPEAT_FIRST_MS);
                    out.push(NavPress::Move(dir));
                }
                Some(at) if now_ms >= at => {
                    self.repeat_at[k] = Some(now_ms + REPEAT_MS);
                    out.push(NavPress::Move(dir));
                }
                _ => {}
            }
        }
        self.prev = pressed.to_vec();
        out
    }

    /// No pad: nothing held.
    pub fn reset(&mut self) {
        self.prev.clear();
        self.repeat_at = [None; 4];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // OpenMTM2 tests/gamepad.test.mjs, "gamepad menus: the nearest control that way, across counting double".
    #[test]
    fn the_nearest_control_that_way() {
        let b = |l: f32, t: f32| [l, t, 100.0, 40.0];
        let from = b(0.0, 0.0);
        let rects = [b(0.0, 100.0), b(300.0, 60.0), b(200.0, 0.0), b(-200.0, 0.0)];
        assert_eq!(pick_in_direction(from, &rects, Dir::Down), Some(0));
        assert_eq!(pick_in_direction(from, &rects, Dir::Right), Some(2));
        assert_eq!(pick_in_direction(from, &rects, Dir::Left), Some(3));
        assert_eq!(pick_in_direction(from, &rects, Dir::Up), None);
    }

    #[test]
    fn edges_and_repeats() {
        let mut n = PadNav::default();
        let mut p = vec![false; 17];
        p[pad::A] = true;
        p[pad::DOWN] = true;
        assert_eq!(n.poll(&p, [0.0, 0.0], 0.0), [NavPress::Accept, NavPress::Move(Dir::Down)]);
        assert!(n.poll(&p, [0.0, 0.0], 100.0).is_empty());
        assert_eq!(n.poll(&p, [0.0, 0.0], 380.0), [NavPress::Move(Dir::Down)]);
        assert!(n.poll(&p, [0.0, 0.0], 400.0).is_empty());
        assert_eq!(n.poll(&p, [0.0, 0.0], 510.0), [NavPress::Move(Dir::Down)]);
        assert_eq!(n.poll(&[false; 17], [0.9, 0.0], 520.0), [NavPress::Move(Dir::Right)]);
    }
}
