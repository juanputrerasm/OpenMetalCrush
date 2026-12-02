//! Port of `src/sim/mtm2/truck/traffic.ts`: autopilot traffic (`0x483600`, MTM2_PHYSICS.md §14.25): the truck picks a
//! truck just ahead to pass and a side, aims beside it, and caps its target speed behind the nearest truck ahead. It
//! reads the other trucks' values from their last step (segment, progress, time to the segment's end, cross-track
//! error and correction), so the order the trucks step in matters as it does in the game. Every truck is taken to be
//! on the primary course, and the reversed course is not in.
//!
//! The TS lists the trucks as `{ s, p }` and tells the stepping truck by identity; here the trucks are any slice of
//! `TrafficTruck` and the stepping truck is an index into it.

use crate::mtm2::math::{hypot2, hypot3, max, min, to_body};
use crate::mtm2::truck::autopilot::{heading_of, tire_forward_speed, wrap_game, AutopilotContext};
use crate::mtm2::truck::params::Mtm2TruckParams;
use crate::mtm2::truck::recovery::truck_radius;
use crate::mtm2::truck::state::{autopilot_gain, Mtm2TruckState};
use crate::mtm2::world::course::{next_segment_index, CourseSegment};
use std::f64::consts::PI;

/// A truck as traffic and the race see it: its state and parameters (the TS `{ s, p }`).
pub trait TrafficTruck {
    fn state(&self) -> &Mtm2TruckState;
    fn params(&self) -> &Mtm2TruckParams;
    /// The state to change and the parameters, at once.
    fn parts_mut(&mut self) -> (&mut Mtm2TruckState, &Mtm2TruckParams);
}

/// A truck's state and parameters, owned.
#[derive(Debug, Clone)]
pub struct TruckEntry {
    pub s: Mtm2TruckState,
    pub p: Mtm2TruckParams,
}

impl TrafficTruck for TruckEntry {
    fn state(&self) -> &Mtm2TruckState {
        &self.s
    }
    fn params(&self) -> &Mtm2TruckParams {
        &self.p
    }
    fn parts_mut(&mut self) -> (&mut Mtm2TruckState, &Mtm2TruckParams) {
        (&mut self.s, &self.p)
    }
}

impl TrafficTruck for (Mtm2TruckState, Mtm2TruckParams) {
    fn state(&self) -> &Mtm2TruckState {
        &self.0
    }
    fn params(&self) -> &Mtm2TruckParams {
        &self.1
    }
    fn parts_mut(&mut self) -> (&mut Mtm2TruckState, &Mtm2TruckParams) {
        (&mut self.0, &self.1)
    }
}

/// The other trucks of a list split round the stepping one (`me`).
pub struct Others<'a, T: TrafficTruck> {
    pub before: &'a [T],
    pub after: &'a [T],
    pub me: usize,
}

impl<T: TrafficTruck> Others<'_, T> {
    fn len(&self) -> usize {
        self.before.len() + 1 + self.after.len()
    }
    /// Truck `k`, None for the stepping truck itself.
    fn get(&self, k: usize) -> Option<(&Mtm2TruckState, &Mtm2TruckParams)> {
        let t = if k < self.me {
            self.before.get(k)?
        } else if k > self.me {
            self.after.get(k - self.me - 1)?
        } else {
            return None;
        };
        Some((t.state(), t.params()))
    }
}

/// A truck counts as on the line within this cross-track error, ft.
const ON_LINE: f64 = 32.0;
const HALF_PI: f64 = PI / 2.0;
const QUARTER_PI: f64 = PI / 4.0;

fn dist3(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    hypot3(a[0] - b[0], a[1] - b[1], a[2] - b[2])
}

fn on_line(s: &Mtm2TruckState) -> bool {
    s.ap.cross_track.abs() < ON_LINE
}

fn straight(seg: Option<CourseSegment>) -> bool {
    seg.is_some_and(|s| s.ctype() == 1)
}

/// Traffic for truck `i` of `trucks` this step (§14.25), given the segment heading `hs`, the clamped correction `c`
/// and the target speed of §14.22. Returns them, possibly changed, and updates the truck's pass target, side and
/// truck to follow.
pub fn apply_traffic<T: TrafficTruck>(
    trucks: &mut [T], i: usize, ctx: &AutopilotContext<'_>, hs: f64, c: f64, target: f64,
) -> (f64, f64) {
    let (before, rest) = trucks.split_at_mut(i);
    let (me, after) = rest.split_first_mut().expect("truck index in range");
    let (s, p) = me.parts_mut();
    apply_traffic_with(s, p, ctx, &Others { before, after, me: i }, hs, c, target)
}

pub(crate) fn apply_traffic_with<T: TrafficTruck>(
    s: &mut Mtm2TruckState, p: &Mtm2TruckParams, ctx: &AutopilotContext<'_>, trucks: &Others<'_, T>, hs: f64,
    mut c: f64, mut target: f64,
) -> (f64, f64) {
    let Some(seg) = ctx.segment(s.ap.segment) else { return (c, target) };
    let rev = ctx.reversed;
    let g0 = autopilot_gain(ctx.difficulty);
    let r_a = truck_radius(p);
    let old_target = s.ap.pass_target;
    s.ap.candidates = 0;
    s.ap.follow = None;
    let n_trucks = trucks.len();
    let next_seg = next_segment_index(ctx.course, s.ap.segment, rev);

    // 1. Candidates: on this segment, ahead, at most `w` seconds ahead, on the line.
    let mut w = (p.scrape_points.first().map_or(0.0, |sp| sp[2]) / seg.speed()) * g0;
    if s.ap.side != 0.0 {
        w *= 16.0;
    }
    let mut list = [0usize; 64];
    let mut n_list = 0usize;
    let mut push_list = |list: &mut [usize; 64], k: usize| {
        if n_list < list.len() {
            list[n_list] = k;
        }
        n_list += 1;
    };
    let (mut best, mut best_eta) = (None::<usize>, 0.0);
    for k in (0..n_trucks).rev() {
        let Some((os, _)) = trucks.get(k) else { continue };
        if os.ap.segment != s.ap.segment {
            continue;
        }
        if !(s.ap.progress < os.ap.progress) || !(s.ap.eta < os.ap.eta + w) || !on_line(os) {
            continue;
        }
        push_list(&mut list, k);
        s.ap.candidates += 1;
        if best_eta < os.ap.eta {
            best_eta = os.ap.eta;
            best = Some(k);
        }
    }

    // 2. The previous target stays one while it is on the line on the next segment.
    let mut chosen = best;
    if let Some(ot) = old_target {
        if old_target != best {
            if let Some((os, _)) = trucks.get(ot).filter(|(os, _)| on_line(os)) {
                if os.ap.segment == next_seg {
                    chosen = Some(ot);
                    s.ap.candidates += 1;
                    push_list(&mut list, ot);
                }
            }
        }
    }
    s.ap.pass_target = chosen;
    let list = &list[..n_list.min(64)];

    // 3. The side, and the truck to follow.
    let hy = s.ap.side * g0 * 0.2;
    let side_by_frame = |s: &Mtm2TruckState, ts: &Mtm2TruckState| {
        let q = to_body(&ts.matrix, s.pos[0] - ts.pos[0], s.pos[1] - ts.pos[1], s.pos[2] - ts.pos[2]);
        if hy + heading_of(q[0], q[2].abs()) <= 0.0 { -1.0 } else { 1.0 }
    };
    let side_by_correction =
        |s: &Mtm2TruckState, ts: &Mtm2TruckState| if hy + (ts.ap.correction - s.ap.correction) <= 0.0 { -1.0 } else { 1.0 };
    if s.ap.candidates != 0 {
        let mut side = 0.0;
        if s.ap.candidates == 2 {
            for &k in list {
                if Some(k) != s.ap.pass_target {
                    if let Some((ks, _)) = trucks.get(k) {
                        if ks.ap.cross_track.abs() <= ON_LINE {
                            s.ap.follow = Some(k);
                        }
                    }
                }
            }
            if let Some(pt) = s.ap.pass_target {
                let (ts, tp) = trucks.get(pt).expect("a pass target is another truck");
                if straight(ctx.segment(ts.ap.segment)) && straight(Some(seg)) {
                    if dist3(&s.pos, &ts.pos) <= (r_a + truck_radius(tp)) * 3.0 {
                        side = side_by_correction(s, ts);
                    } else {
                        let follow = s.ap.follow.and_then(|f| trucks.get(f));
                        side = match follow {
                            Some((fs, _)) if ts.ap.correction - fs.ap.correction > 0.0 => -1.0,
                            _ => 1.0,
                        };
                    }
                } else {
                    if let Some(f) = s.ap.follow {
                        let (fs, _) = trucks.get(f).expect("a followed truck is another truck");
                        if fs.ap.cross_track < ts.ap.cross_track {
                            s.ap.follow = None;
                            s.ap.pass_target = Some(f);
                        }
                    }
                    let (ts, _) = trucks.get(s.ap.pass_target.expect("set")).expect("another truck");
                    side = side_by_frame(s, ts);
                }
            }
            if let Some(f) = s.ap.follow {
                let (fs, _) = trucks.get(f).expect("another truck");
                if s.ap.eta < fs.ap.eta {
                    s.ap.follow = None;
                }
            }
        } else {
            let mut nearest = 999999.0;
            for k in (0..n_trucks).rev() {
                let Some((os, _)) = trucks.get(k) else { continue };
                if Some(k) == s.ap.pass_target {
                    continue;
                }
                let ahead = (os.ap.segment == s.ap.segment && s.ap.progress < os.ap.progress) || os.ap.segment == next_seg;
                if !ahead || !on_line(os) {
                    continue;
                }
                let d = dist3(&s.pos, &os.pos);
                if d < nearest {
                    s.ap.follow = Some(k);
                    nearest = d;
                }
            }
            if let Some(pt) = s.ap.pass_target {
                let (ts, _) = trucks.get(pt).expect("another truck");
                side = if straight(ctx.segment(ts.ap.segment)) && straight(Some(seg)) {
                    side_by_correction(s, ts)
                } else {
                    side_by_frame(s, ts)
                };
            }
        }
        s.ap.side = side;
    }

    let n = wrap_game(hs + HALF_PI);
    let (sn, cn, sh, ch) = (n.sin(), n.cos(), hs.sin(), hs.cos());
    let mut passing = false;

    // 4. Passing.
    if let Some(pt) = s.ap.pass_target {
        passing = true;
        let (ts, tp) = trucks.get(pt).expect("another truck");
        let rr = r_a + truck_radius(tp);
        let (m, bv) = (&s.matrix, &s.bvel);
        let vx = m[0] * bv[0] + m[1] * bv[1] + m[2] * bv[2];
        let vz = m[6] * bv[0] + m[7] * bv[1] + m[8] * bv[2];
        let beta = wrap_game(heading_of(sn * vx + cn * vz, sh * vx + ch * vz));
        let tsd = wrap_game(hs + s.ap.side * HALF_PI);
        let px = tsd.sin() * rr + ts.pos[0] - s.pos[0];
        let pz = tsd.cos() * rr + ts.pos[2] - s.pos[2];
        let phi = wrap_game(wrap_game(heading_of(sn * px + cn * pz, sh * px + ch * pz)) - beta);
        let go = if s.ap.side >= 1.0 { phi > 0.0 } else { phi < 0.0 };
        if go {
            let mut th = wrap_game(heading_of(ts.pos[0] - s.pos[0], ts.pos[2] - s.pos[2]) + s.ap.side * HALF_PI);
            if s.ap.side == 1.0 {
                if wrap_game(th - hs) < QUARTER_PI {
                    th = wrap_game(hs + QUARTER_PI);
                }
            } else if wrap_game(th - hs) > -QUARTER_PI {
                th = wrap_game(hs - QUARTER_PI);
            }
            let qx = th.sin() * rr + ts.pos[0] - s.pos[0];
            let qz = th.cos() * rr + ts.pos[2] - s.pos[2];
            c = wrap_game(heading_of(qx, qz) - s.euler[2]);
            let cl = match seg.ctype() {
                1 => 0.125,
                2 => 0.25,
                _ => f64::INFINITY,
            };
            c = max(-cl, min(cl, c));
        }
    } else {
        // 5. No target: no side, and the nearest truck ahead to follow.
        s.ap.side = 0.0;
        let mut nearest = 999999.0;
        for k in (0..n_trucks).rev() {
            let Some((os, _)) = trucks.get(k) else { continue };
            let oseg = os.ap.segment;
            let ahead = (oseg == s.ap.segment && s.ap.progress < os.ap.progress) || oseg == next_seg;
            if !ahead {
                continue;
            }
            let d = dist3(&s.pos, &os.pos);
            if d < nearest && on_line(os) {
                s.ap.follow = Some(k);
                nearest = d;
            }
        }
    }

    // 6. Following.
    let Some(fk) = s.ap.follow else { return (c, target) };
    let (fs, fp) = trucks.get(fk).expect("another truck");
    let rr = r_a + truck_radius(fp);
    // The distance from the line through F across the segment (along n), at F's height.
    let (ax, ay, az) = (s.pos[0] - (fs.pos[0] + sn * 100.0), s.pos[1] - fs.pos[1], s.pos[2] - (fs.pos[2] + cn * 100.0));
    let (dx, dz) = (-sn * 200.0, -cn * 200.0);
    let l = hypot3(ay * dz, az * dx - ax * dz, -ay * dx) / hypot2(dx, dz);
    let d = dist3(&fs.pos, &s.pos);
    let same_seg = s.ap.segment == fs.ap.segment;
    let dp = if d < rr / g0 && same_seg { l } else { d };
    let v_f = tire_forward_speed(fs, fp);
    let v2 = v_f * v_f + s.ap.decel * 2.0 * (dp - rr);
    if v2 >= 0.0 {
        target = min(target, v2.sqrt());
    }

    // 7. Beside it: aim 100 ft up the segment, alongside on this truck's side.
    if d < (1.25 / g0) * rr && same_seg && !passing && d > 0.0 && l / d < 0.866 {
        let q = to_body(&fs.matrix, s.pos[0] - fs.pos[0], s.pos[1] - fs.pos[1], s.pos[2] - fs.pos[2]);
        let t = if q[0] < 0.0 { wrap_game(n + PI) } else { n };
        let px = hs.sin() * 100.0 + t.sin() * rr + fs.pos[0] - s.pos[0];
        let pz = hs.cos() * 100.0 + t.cos() * rr + fs.pos[2] - s.pos[2];
        c = wrap_game(heading_of(px, pz) - hs);
    }
    (c, target)
}
