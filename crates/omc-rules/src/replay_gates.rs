//! The checkpoint and lap sounds of a replay, ported from OpenMTM2 `src/game/replay-gates.js`. A replay file keeps no
//! checkpoint passes, so they are found from the film: a truck passes its next checkpoint when its centre goes forward
//! through the gate's middle plane (the box's local z = 0, +z the way through, MTM2_PHYSICS.md 14.24) inside the gate's
//! width and height. The checkpoints are passed in order, and the last one closes a lap. After a jump in the film the
//! order is not known: the first gate a truck then goes through sets it, silently.

/// A gate: its middle, size (width, height, depth) and matrix rows as the simulation keeps them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gate {
    pub position: [f64; 3],
    pub size: [f64; 3],
    pub matrix: [f64; 9],
}

/// What a truck passed this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passed {
    Checkpoint,
    Lap,
}

fn local(g: &Gate, p: [f64; 3]) -> [f64; 3] {
    let m = &g.matrix;
    let d = [p[0] - g.position[0], p[1] - g.position[1], p[2] - g.position[2]];
    [m[0] * d[0] + m[3] * d[1] + m[6] * d[2], m[1] * d[0] + m[4] * d[1] + m[7] * d[2], m[2] * d[0] + m[5] * d[1] + m[8] * d[2]]
}

/// Whether going from `from` to `to` (game feet) crosses `gate` forward, within its width and height.
pub fn crosses_gate(gate: &Gate, from: [f64; 3], to: [f64; 3]) -> bool {
    let (a, b) = (local(gate, from), local(gate, to));
    if !(a[2] < 0.0 && b[2] >= 0.0) {
        return false;
    }
    let k = -a[2] / (b[2] - a[2]);
    let x = a[0] + (b[0] - a[0]) * k;
    let y = a[1] + (b[1] - a[1]) * k;
    x.abs() <= gate.size[0] / 2.0 && y.abs() <= gate.size[1] / 2.0
}

/// The gates of a film (`createReplayGates`).
#[derive(Debug, Clone, Default)]
pub struct ReplayGates {
    gates: Vec<Gate>,
    /// Each truck's next gate (-1 unknown); None: unknown for all until the next pass.
    next: Option<Vec<i64>>,
    last: Vec<Option<[f64; 3]>>,
}

impl ReplayGates {
    pub fn new(gates: Vec<Gate>) -> ReplayGates {
        ReplayGates { gates, next: Some(Vec::new()), last: Vec::new() }
    }

    /// After a jump: `known` true at the film's start (every truck's next gate is the first), false elsewhere.
    pub fn reset(&mut self, known: bool) {
        self.next = if known { Some(Vec::new()) } else { None };
        self.last.clear();
    }

    /// The film moved without playing forward (paused, rewound): the positions taken, nothing passed.
    pub fn follow(&mut self, trucks: &[Option<[f64; 3]>]) {
        self.last = trucks.to_vec();
    }

    /// Each truck's position (None for none): per truck what it passed.
    pub fn pass(&mut self, trucks: &[Option<[f64; 3]>]) -> Vec<Option<Passed>> {
        let next = self.next.get_or_insert_with(|| vec![-1; trucks.len()]);
        let n = self.gates.len();
        let mut out = Vec::with_capacity(trucks.len());
        for (i, pos) in trucks.iter().enumerate() {
            if self.last.len() <= i {
                self.last.resize(i + 1, None);
            }
            let from = std::mem::replace(&mut self.last[i], *pos);
            let (Some(pos), Some(from)) = (*pos, from) else {
                out.push(None);
                continue;
            };
            if n == 0 {
                out.push(None);
                continue;
            }
            if next.len() <= i {
                next.resize(i + 1, 0);
            }
            let want = next[i];
            if want < 0 {
                // Not known: whichever gate is gone through sets the order.
                if let Some(k) = self.gates.iter().position(|g| crosses_gate(g, from, pos)) {
                    next[i] = ((k + 1) % n) as i64;
                }
                out.push(None);
                continue;
            }
            let want = want as usize;
            if !crosses_gate(&self.gates[want], from, pos) {
                out.push(None);
                continue;
            }
            next[i] = ((want + 1) % n) as i64;
            out.push(Some(if want == n - 1 { Passed::Lap } else { Passed::Checkpoint }));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(z: f64) -> Gate {
        Gate { position: [0.0, 0.0, z], size: [40.0, 20.0, 4.0], matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] }
    }
    fn course() -> Vec<Gate> {
        vec![gate(0.0), gate(100.0), gate(200.0)]
    }
    fn at(z: f64) -> [Option<[f64; 3]>; 1] {
        [Some([0.0, 0.0, z])]
    }

    #[test]
    fn crossing() {
        let g = gate(0.0);
        assert!(crosses_gate(&g, [0.0, 0.0, -2.0], [0.0, 0.0, 2.0]));
        assert!(!crosses_gate(&g, [0.0, 0.0, 2.0], [0.0, 0.0, -2.0]));
        assert!(!crosses_gate(&g, [30.0, 0.0, -2.0], [30.0, 0.0, 2.0]));
    }

    #[test]
    fn in_order_and_laps() {
        let mut g = ReplayGates::new(course());
        g.reset(true);
        let mut run = |a: f64, b: f64| {
            g.pass(&at(a));
            g.pass(&at(b))[0]
        };
        assert_eq!(run(150.0, 210.0), None);
        assert_eq!(run(-5.0, 5.0), Some(Passed::Checkpoint));
        assert_eq!(run(95.0, 105.0), Some(Passed::Checkpoint));
        assert_eq!(run(195.0, 205.0), Some(Passed::Lap));
        assert_eq!(run(-5.0, 5.0), Some(Passed::Checkpoint));
    }

    #[test]
    fn after_a_jump() {
        let mut g = ReplayGates::new(course());
        g.reset(false);
        g.pass(&at(95.0));
        assert_eq!(g.pass(&at(105.0))[0], None);
        g.pass(&at(195.0));
        assert_eq!(g.pass(&at(205.0))[0], Some(Passed::Lap));
    }

    #[test]
    fn paused_passes_nothing() {
        let mut g = ReplayGates::new(course());
        g.reset(true);
        g.pass(&at(-5.0));
        g.follow(&at(50.0));
        assert_eq!(g.pass(&at(60.0))[0], None);
    }
}
