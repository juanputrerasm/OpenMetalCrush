//! A flag near the camera as real cloth: ports OpenMTM2 `src/game/flag-sheet.js`. A sheet of points, each held at its
//! distance from its neighbours, pulled down by gravity and pushed by the air it goes through, hard across the cloth and
//! lightly along it. Eddies ride down the sheet from the pole and grow with the speed. The cloth passes through itself and
//! the truck.
//!
//! It moves in the world, feet and seconds, in steps of its own, so it waves alike at any frame rate.

pub const COLUMNS: usize = 13;
pub const ROWS: usize = 7;
const POINTS: usize = COLUMNS * ROWS;
pub const STEP: f64 = 1.0 / 120.0;
/// How often a step goes over the links, and how much of what one is off by each kind puts right.
const PASSES: usize = 3;
const SLANT: f64 = 0.35;
const BEND: f64 = 0.1;
/// Of that, what a link pressed together puts right: cloth gives way.
const PUSH: f64 = 0.3;
/// The most a link along the rows stretches, and nearly the most down the columns.
const GIVE: f64 = 1.06;
const GRAVITY: f64 = 32.2;
/// The air's hold on the cloth: across it and along it for each ft/s, and `STILL` when it hardly moves, 1/s.
const ACROSS: f64 = 0.4;
const ALONG: f64 = 0.026;
const STILL: f64 = 2.0;
/// The eddies' speed for each ft/s of the flag's, and the most of that which counts, ft/s.
const GUST: f64 = 0.18;
const MOST_FT_S: f64 = 150.0;
/// Slower than this the pole stands: the cloth eases to a stop between these seconds of it, and is then not worked out.
const REST_FT_S: f64 = 1.0;
const EASE_S: f64 = 4.0;
const REST_S: f64 = 6.0;

type V3 = [f64; 3];

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Two points, the distance they are held at, and how far each is moved of what it is off by.
#[derive(Debug, Clone, Copy)]
struct Link {
    a: usize,
    b: usize,
    rest: f64,
    move_a: f64,
    move_b: f64,
}

#[derive(Debug, Clone)]
pub struct FlagSheet {
    /// Where each point is and was a step ago, row by row from the top and each from the pole outward.
    pub at: [V3; POINTS],
    pub was: [V3; POINTS],
    /// The pole's top corner's speed, smoothed.
    pub speed: V3,
    across: f64,
    down: f64,
    links: Vec<Link>,
    phase: f64,
    stood: f64,
}

impl FlagSheet {
    /// A sheet `length` by `height` feet in the world; `phase` is where in its waving it starts.
    pub fn new(length: f64, height: f64, phase: f64) -> FlagSheet {
        let (dx, dy) = (length / (COLUMNS - 1) as f64, height / (ROWS - 1) as f64);
        let slant = dx.hypot(dy);
        let mut links = Vec::new();
        let mut link = |a: usize, b: usize, rest: f64, hold: f64| {
            // The pole's own points are not moved by the cloth.
            let (move_a, move_b) = match (a % COLUMNS == 0, b % COLUMNS == 0) {
                (true, true) => return,
                (true, false) => (0.0, hold),
                (false, true) => (hold, 0.0),
                (false, false) => (hold * 0.5, hold * 0.5),
            };
            links.push(Link { a, b, rest, move_a, move_b });
        };
        for r in 0..ROWS {
            for c in 0..COLUMNS {
                let i = r * COLUMNS + c;
                let (right, below) = (c + 1 < COLUMNS, r + 1 < ROWS);
                if right {
                    link(i, i + 1, dx, 1.0);
                }
                if below {
                    link(i, i + COLUMNS, dy, 1.0);
                }
                if right && below {
                    link(i, i + COLUMNS + 1, slant, SLANT);
                    link(i + 1, i + COLUMNS, slant, SLANT);
                }
                if c + 2 < COLUMNS {
                    link(i, i + 2, 2.0 * dx, BEND);
                }
                if r + 2 < ROWS {
                    link(i, i + 2 * COLUMNS, 2.0 * dy, BEND);
                }
            }
        }
        FlagSheet { at: [[0.0; 3]; POINTS], was: [[0.0; 3]; POINTS], speed: [0.0; 3], across: dx, down: dy, links, phase, stood: 0.0 }
    }

    /// The sheet is all of a sudden `by` farther on.
    pub fn carry(&mut self, by: V3) {
        for p in self.at.iter_mut().chain(&mut self.was) {
            *p = [p[0] + by[0], p[1] + by[1], p[2] + by[2]];
        }
    }

    fn normals(&self) -> [V3; POINTS] {
        std::array::from_fn(|i| {
            let (r, c) = (i / COLUMNS, i % COLUMNS);
            let a = if c > 0 { i - 1 } else { i };
            let b = if c < COLUMNS - 1 { i + 1 } else { i };
            let d = if r > 0 { i - COLUMNS } else { i };
            let e = if r < ROWS - 1 { i + COLUMNS } else { i };
            let (u, v) = (sub(self.at[b], self.at[a]), sub(self.at[e], self.at[d]));
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let size = dot(n, n).sqrt();
            let k = if size > 0.0 { 1.0 / size } else { 1.0 };
            n.map(|x| x * k)
        })
    }

    /// Point `i` no farther than `most` from the one `back` before it.
    fn hold(&mut self, i: usize, back: usize, most: f64) {
        let o = self.at[i - back];
        let d = sub(self.at[i], o);
        let far = dot(d, d).sqrt();
        if far > most {
            let k = most / far;
            self.at[i] = [o[0] + d[0] * k, o[1] + d[1] * k, o[2] + d[2] * k];
        }
    }

    /// One step: the pole's top corner comes to `to`, the pole pointing along `pole` (of length 1).
    pub fn step(&mut self, to: V3, pole: V3) {
        for a in 0..3 {
            self.speed[a] += ((to[a] - self.at[0][a]) / STEP - self.speed[a]) * 0.08;
        }
        let speed = self.speed;
        let (fast, level) = (dot(speed, speed).sqrt().min(MOST_FT_S), speed[0].hypot(speed[2]));
        self.stood = if fast < REST_FT_S { self.stood + STEP } else { 0.0 };
        if self.stood > REST_S {
            return self.carry(sub(to, self.at[0]));
        }
        let (side_x, side_z) = if level > 1e-6 { (speed[2] / level, -speed[0] / level) } else { (0.0, 0.0) };
        self.phase += STEP * (1.2 + fast * 0.16);
        let (phase, calm) = (self.phase, STILL / (1.0 + fast / 10.0));
        let normals = self.normals();
        for r in 0..ROWS {
            let down = r as f64 / (ROWS - 1) as f64;
            for c in 1..COLUMNS {
                let i = r * COLUMNS + c;
                let share = c as f64 / (COLUMNS - 1) as f64;
                let eddy = fast * GUST * (0.4 + share)
                    * ((5.2 * share - phase + 1.4 * down).sin() + 0.6 * (9.7 * share - 1.63 * phase - 1.9 * down + 1.0).sin() + 0.35 * (0.31 * phase + 2.0 * down).sin());
                let v = sub(self.at[i], self.was[i]).map(|x| x / STEP);
                let through = [v[0] - eddy * side_x, v[1] - eddy * 0.25 * (phase * 0.7 + 4.0 * share).sin(), v[2] - eddy * side_z];
                let n = normals[i];
                let (face, air) = (dot(through, n), dot(through, through).sqrt());
                let (hard, light) = (ACROSS * air * STEP, (ALONG * air + calm) * STEP);
                let (a, b) = (face * hard / (1.0 + hard), light / (1.0 + light));
                self.was[i] = self.at[i];
                for k in 0..3 {
                    let fall = if k == 1 { GRAVITY * STEP } else { 0.0 };
                    self.at[i][k] += (v[k] - (n[k] * a + (through[k] - face * n[k]) * b + fall)) * STEP;
                }
            }
            let pin = r * COLUMNS;
            self.was[pin] = self.at[pin];
            self.at[pin] = std::array::from_fn(|k| to[k] - pole[k] * r as f64 * self.down);
        }
        for _ in 0..PASSES {
            for l in &self.links {
                let (a, b) = (self.at[l.a], self.at[l.b]);
                let d = sub(b, a);
                let far = dot(d, d).sqrt().max(1e-9);
                let off = far - l.rest;
                let part = if off < 0.0 { off * PUSH } else { off } / far;
                let (ka, kb) = (part * l.move_a, part * l.move_b);
                self.at[l.a] = [a[0] + d[0] * ka, a[1] + d[1] * ka, a[2] + d[2] * ka];
                self.at[l.b] = [b[0] - d[0] * kb, b[1] - d[1] * kb, b[2] - d[2] * kb];
            }
        }
        // What the passes left of its stretch goes: down the columns first, then along the rows from the pole.
        let free = |i: &usize| !i.is_multiple_of(COLUMNS);
        for i in (COLUMNS..POINTS).filter(free) {
            self.hold(i, COLUMNS, self.down * GIVE);
        }
        for i in (1..POINTS).filter(free) {
            self.hold(i, 1, self.across * GIVE);
        }
        if self.stood > EASE_S {
            let share = (REST_S - self.stood) / (REST_S - EASE_S);
            for i in (1..POINTS).filter(free) {
                self.at[i] = std::array::from_fn(|k| self.was[i][k] + (self.at[i][k] - self.was[i][k]) * share);
            }
        }
    }
}
