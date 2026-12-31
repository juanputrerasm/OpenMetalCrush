//! 4x4 Evolution's trees when a truck touches them (OpenMTM2 `src/game/falling-trees.js`; docs/EVO2_EXE_ANALYSIS.md
//! 2.5), drawn. The game leans a tree away from the truck and lets it spring back (`0x5461e0`): while touched its lean
//! eases toward 10 degrees x min(speed / 44 ft/s, 1) x (1 - min(half / 3, 1)), `half` half its trunk's width, at 7 of the
//! rest a second, and once let go back toward upright at 3 a second, done under 1 degree. The lean is along the truck's
//! velocity.
//!
//! Matrices are column-major 4x4 in the scene's frame.

/// The lean's most (radians), the speed that gives all of it (ft/s), the half width of a trunk that does not lean (ft),
/// the two easing rates (per second) and where a lean is over.
pub const LEAN_MAX: f64 = 0.174533;
pub const LEAN_FULL_SPEED_FT: f64 = 44.0;
pub const LEAN_STIFF_FT: f64 = 3.0;
pub const LEAN_RATE_IN: f64 = 7.0;
pub const LEAN_RATE_OUT: f64 = 3.0;
pub const LEAN_DONE: f64 = std::f64::consts::PI / 180.0;
/// The simulation's ticks and the frames do not come one for one: a touch counts for a tenth of a second.
const CONTACT_S: f64 = 0.1;

/// The game's easing (`0x54d2d0`): `rate * dt` of the way from `now` to `target`, or all of it once that is 1 or more.
pub fn ease(target: f64, rate: f64, now: f64, dt: f64) -> f64 {
    if rate * dt < 1.0 && rate > 0.0 { (target - now) * rate * dt + now } else { target }
}

/// A tree that leans: its number (the build's), its matrix upright, its foot and axis (scene), its lean now.
#[derive(Debug, Clone, PartialEq)]
pub struct Lean {
    pub tree: usize,
    pub matrix: [f32; 16],
    base: [f64; 3],
    axis: [f64; 2],
    pub angle: f64,
    target: f64,
    contact: f64,
    pub done: bool,
}

impl Lean {
    /// `foot` where the tree stands, game feet (`createLean`).
    pub fn new(tree: usize, matrix: [f32; 16], foot: [f64; 3]) -> Lean {
        Lean { tree, matrix, base: [foot[0], foot[1], -foot[2]], axis: [0.0, -1.0], angle: 0.0, target: 0.0, contact: 0.0, done: false }
    }

    /// A truck touches it: `dir` the truck's velocity (x, z, game feet a second), `half` the trunk's half width
    /// (`touchLean`).
    pub fn touch(&mut self, dir: [f64; 2], half: f64) {
        let speed = dir[0].hypot(dir[1]);
        self.target = LEAN_MAX * (speed / LEAN_FULL_SPEED_FT).min(1.0) * (1.0 - (half / LEAN_STIFF_FT).min(1.0));
        if speed > 1.0 {
            // The scene mirrors z: a game direction (x, z) is (x, -z) there; the axis is up x dir.
            self.axis = [-dir[1] / speed, -dir[0] / speed];
        }
        self.contact = CONTACT_S;
    }

    /// On by `dt` seconds: its matrix now (`stepLean`); `done` once it is upright again.
    pub fn step(&mut self, dt: f64) -> [f32; 16] {
        let touched = self.contact > 0.0;
        self.contact -= dt;
        self.angle = if touched { ease(self.target, LEAN_RATE_IN, self.angle, dt) } else { ease(0.0, LEAN_RATE_OUT, self.angle, dt) };
        if !touched && dt > 0.0 && self.angle < LEAN_DONE {
            self.done = true;
            return self.matrix;
        }
        self.turned()
    }

    /// The matrix turned by the lean about its axis (level: x and z) through the foot.
    fn turned(&self) -> [f32; 16] {
        let ([ax, az], c, s) = (self.axis, self.angle.cos(), self.angle.sin());
        let k = 1.0 - c;
        let r = [[c + ax * ax * k, -az * s, ax * az * k], [az * s, c, -ax * s], [az * ax * k, ax * s, c + az * az * k]];
        let mut out = self.matrix;
        for col in 0..4 {
            let v: [f64; 3] = std::array::from_fn(|i| self.matrix[col * 4 + i] as f64 - if col == 3 { self.base[i] } else { 0.0 });
            for (i, row) in r.iter().enumerate() {
                out[col * 4 + i] = (row[0] * v[0] + row[1] * v[1] + row[2] * v[2] + if col == 3 { self.base[i] } else { 0.0 }) as f32;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STILL: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 100.0, 0.0, -200.0, 1.0];

    fn leaned(speed: f64, half: f64) -> Lean {
        let mut l = Lean::new(1, STILL, [100.0, 0.0, 200.0]);
        for _ in 0..240 {
            l.touch([speed, 0.0], half);
            l.step(1.0 / 60.0);
        }
        l
    }

    #[test]
    fn a_touched_tree_leans_by_the_games_rule_and_springs_back_upright() {
        assert!((leaned(60.0, 0.0).angle - LEAN_MAX).abs() < 1e-3);
        assert!((leaned(22.0, 0.0).angle - LEAN_MAX / 2.0).abs() < 1e-3);
        assert!((leaned(60.0, 1.5).angle - LEAN_MAX / 2.0).abs() < 1e-3);
        assert_eq!(leaned(60.0, 4.0).angle, 0.0);
        let mut l = leaned(60.0, 0.0);
        let m = l.step(0.0);
        assert!(m[4] > 0.1, "its top goes the truck's way: {m:?}");
        assert!((m[12] - 100.0).abs() < 1e-3 && (m[14] + 200.0).abs() < 1e-3, "its foot stays");
        let mut m = m;
        for _ in 0..600 {
            if l.done {
                break;
            }
            m = l.step(1.0 / 60.0);
        }
        assert!(l.done);
        assert_eq!(m, STILL);
    }
}
