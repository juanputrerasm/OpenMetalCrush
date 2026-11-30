//! The ice of Snow and the marks the trucks leave in it, ported from OpenMTM2 `src/game/ice.js` (`ICE`, `crackPlane`,
//! `ICE_STARS`, `starReachFt`, `ICE_SCRAPES`, `ICE_HULL`, `ICE_MARKS`, `seenAsideFt`, `markReachFt`, `lineToCellFt`,
//! `iceHullContacts`, `createIceMarks`). Pure: the renderer's ice (omc-render water_surface.rs, water_ice.wgsl) reads
//! the two lists `IceMarks` keeps; the rich effects (openmetalcrush race_effects.rs) strike and drag it.

use std::collections::HashMap;

pub use crate::water::stand_on_ft;

/// The ice's own cracks (`ICE`): plates, hairlines and floes, how deep each runs, how the ice bends the eye's line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IceRule {
    pub plate_ft: f64,
    pub hairline_ft: f64,
    pub floe_ft: f64,
    pub crack_depth_ft: f64,
    pub hairline_depth_ft: f64,
    pub floe_depth_ft: f64,
    pub bend: f64,
    pub flattest: f64,
    pub floes_kept: f64,
    pub plates_kept: [f64; 2],
    pub hairlines_kept: f64,
    pub patch_ft: f64,
    pub warp: f64,
    pub vary: f64,
}
pub const ICE: IceRule = IceRule {
    plate_ft: 13.0,
    hairline_ft: 4.2,
    floe_ft: 70.0,
    crack_depth_ft: 0.9,
    hairline_depth_ft: 0.25,
    floe_depth_ft: 1.6,
    bend: 0.75,
    flattest: 0.3,
    floes_kept: 0.7,
    plates_kept: [0.3, 0.9],
    hairlines_kept: 0.55,
    patch_ft: 240.0,
    warp: 0.45,
    vary: 0.5,
};

/// Where the eye's line meets a crack's face, feet down into the ice, or none (`crackPlane`): the point is `away_ft`
/// from the crack's line, the eye's line closes on it by `closing_ft` a foot down, the crack runs `depth_ft` down.
pub fn crack_plane(away_ft: f64, closing_ft: f64, depth_ft: f64) -> Option<f64> {
    if closing_ft.is_nan() || closing_ft <= 1e-3 {
        return (away_ft <= 0.0).then_some(0.0);
    }
    let down = away_ft.max(0.0) / closing_ft;
    (down <= depth_ft).then_some(down)
}

/// Stars a blow leaves (`ICE_STARS`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StarRule {
    pub min_speed_ft_s: f64,
    pub full_speed_ft_s: f64,
    pub min_reach_ft: f64,
    pub max_reach_ft: f64,
    pub run_seconds: f64,
    pub join_ft: f64,
    pub spokes: u32,
    pub spokes_more: u32,
    pub crushed: f64,
    pub spread: f64,
    pub shortest: f64,
    pub lopsided: f64,
    pub kink: f64,
    pub ragged_ft: f64,
    pub forks: f64,
    pub rings: [f64; 2],
    pub rings_vary: f64,
    pub joins: f64,
    pub deep_ft: f64,
    pub tilt_rad: f64,
    pub wet: f64,
}
pub const ICE_STARS: StarRule = StarRule {
    min_speed_ft_s: 7.0,
    full_speed_ft_s: 45.0,
    min_reach_ft: 3.5,
    max_reach_ft: 20.0,
    run_seconds: 0.22,
    join_ft: 2.5,
    spokes: 7,
    spokes_more: 5,
    crushed: 0.14,
    spread: 0.42,
    shortest: 0.3,
    lopsided: 0.4,
    kink: 0.24,
    ragged_ft: 0.07,
    forks: 0.6,
    rings: [0.3, 0.6],
    rings_vary: 0.45,
    joins: 0.55,
    deep_ft: 1.2,
    tilt_rad: 0.045,
    wet: 2.4,
};

/// How far the cracks of a blow at `speed_ft_s` reach, feet; 0 for one too light (`starReachFt`).
pub fn star_reach_ft(speed_ft_s: f64) -> f64 {
    let s = ICE_STARS;
    if speed_ft_s.is_nan() || speed_ft_s < s.min_speed_ft_s {
        return 0.0;
    }
    let t = ((speed_ft_s - s.min_speed_ft_s) / (s.full_speed_ft_s - s.min_speed_ft_s)).min(1.0);
    s.min_reach_ft + (s.max_reach_ft - s.min_reach_ft) * t * t * (3.0 - 2.0 * t)
}

/// The bands a body dragged over the ice scores (`ICE_SCRAPES`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrapeRule {
    pub least_half_ft: f64,
    pub most_half_ft: f64,
    pub margin_ft: f64,
    pub step_ft: f64,
    pub true_ft: f64,
    pub longest_ft: f64,
    pub break_ft: f64,
    pub spur_every_ft: f64,
    pub spurs: f64,
    pub spur_angle: [f64; 2],
    pub spur_ft: [f64; 2],
    pub spur_deep_ft: f64,
}
pub const ICE_SCRAPES: ScrapeRule = ScrapeRule {
    least_half_ft: 0.6,
    most_half_ft: 5.0,
    margin_ft: 0.3,
    step_ft: 1.5,
    true_ft: 0.4,
    longest_ft: 16.0,
    break_ft: 10.0,
    spur_every_ft: 3.5,
    spurs: 0.45,
    spur_angle: [0.7, 1.25],
    spur_ft: [0.7, 2.6],
    spur_deep_ft: 0.8,
};

/// A hull point within this of the ice is down on it (`ICE_HULL.downFt`).
pub const ICE_HULL_DOWN_FT: f64 = 0.4;

/// Where the marks are kept (`ICE_MARKS`).
pub const ICE_MARKS_KEPT: usize = 1024;
pub const ICE_MARKS_CELL_FT: f64 = 32.0;
pub const ICE_MARKS_CELLS: usize = 64;
pub const ICE_MARKS_PER_CELL: usize = 16;
pub const ICE_MARKS_PER_ROW: usize = 64;

/// How far aside a crack `depth_ft` deep is seen (`seenAsideFt`).
pub fn seen_aside_ft(depth_ft: f64) -> f64 {
    (depth_ft * ICE.bend) / ICE.flattest + 0.2
}

/// A mark in the ice: a star, or a piece of a scored band.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    Star { x: f64, z: f64, from_ft: f64, full_ft: f64, age: f64, seed: f64 },
    Scrape { from: [f64; 2], to: [f64; 2], half_ft: f64, seed: f64, start_ft: f64 },
}

/// How far a mark reaches from its line, cracks and all (`markReachFt`).
pub fn mark_reach_ft(mark: &Mark) -> f64 {
    match mark {
        Mark::Star { full_ft, .. } => full_ft + seen_aside_ft(ICE_STARS.deep_ft),
        Mark::Scrape { half_ft, .. } => half_ft + ICE_SCRAPES.spur_ft[1] + seen_aside_ft(ICE_SCRAPES.spur_deep_ft),
    }
}

/// How near the line from (ax, az) to (bx, bz) comes to the square (x0, z0) to (x1, z1), feet (`lineToCellFt`).
#[allow(clippy::too_many_arguments)]
pub fn line_to_cell_ft(ax: f64, az: f64, bx: f64, bz: f64, x0: f64, z0: f64, x1: f64, z1: f64) -> f64 {
    let (dx, dz) = (bx - ax, bz - az);
    let (mut t0, mut t1, mut inside) = (0.0f64, 1.0f64, true);
    for (p, q) in [(-dx, ax - x0), (dx, x1 - ax), (-dz, az - z0), (dz, z1 - az)] {
        if p == 0.0 {
            if q < 0.0 {
                inside = false;
            }
            continue;
        }
        let r = q / p;
        if p < 0.0 {
            if r > t1 {
                inside = false;
            } else {
                t0 = t0.max(r);
            }
        } else if r < t0 {
            inside = false;
        } else {
            t1 = t1.min(r);
        }
    }
    if inside && t0 <= t1 {
        return 0.0;
    }
    let to_square = |px: f64, pz: f64| (x0 - px).max(0.0).max(px - x1).hypot((z0 - pz).max(0.0).max(pz - z1));
    let long2 = dx * dx + dz * dz;
    let to_line = |px: f64, pz: f64| {
        let t = if long2 > 0.0 { (((px - ax) * dx + (pz - az) * dz) / long2).clamp(0.0, 1.0) } else { 0.0 };
        (px - ax - dx * t).hypot(pz - az - dz * t)
    };
    [to_square(ax, az), to_square(bx, bz), to_line(x0, z0), to_line(x1, z0), to_line(x0, z1), to_line(x1, z1)].into_iter().fold(f64::INFINITY, f64::min)
}

/// A hull point's last frame over the ice (`iceHullContacts`' `last`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HullLast {
    over: f64,
    fall: f64,
}

/// A point that came down on the ice this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blow {
    pub x: f64,
    pub z: f64,
    pub speed_ft_s: f64,
}

/// One frame of a truck's hull over the ice (`iceHullContacts`): `hull` its points (none for one it lacks), `level_ft`
/// the ice's level, `over_ice(x, z, y)` whether the ground there lies under the ice, `last` the truck's own map, `dt`
/// the frame. Returns the blows and every point down on it now, `[x, z]` each.
pub fn ice_hull_contacts(hull: &[Option<[f64; 3]>], level_ft: f64, over_ice: impl Fn(f64, f64, f64) -> bool, last: &mut HashMap<usize, HullLast>, dt: f64) -> (Vec<Blow>, Vec<[f64; 2]>) {
    let (mut blows, mut down) = (Vec::new(), Vec::new());
    if dt.is_nan() || dt <= 0.0 {
        return (blows, down);
    }
    for (k, at) in hull.iter().enumerate() {
        let Some(at) = at else { continue };
        let over = at[1] - level_ft;
        let before = last.get(&k).copied();
        let fall = before.map_or(0.0, |b| (b.over - over) / dt);
        if over > ICE_HULL_DOWN_FT || !over_ice(at[0], at[2], at[1]) {
            last.insert(k, HullLast { over, fall: fall.max(0.0) });
            continue;
        }
        last.insert(k, HullLast { over, fall: 0.0 });
        if let Some(b) = before.filter(|b| b.over > ICE_HULL_DOWN_FT) {
            blows.push(Blow { x: at[0], z: at[2], speed_ft_s: b.fall.max(fall) });
        }
        down.push([at[0], at[2]]);
    }
    (blows, down)
}

/// A body's band over the ice (`drag`'s `chain`): where it has got to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IceChain {
    last: Option<[f64; 2]>,
    open: Option<(usize, u64, Vec<[f64; 2]>)>,
    seed: f64,
    along: f64,
}

impl IceChain {
    /// Whether the band is under way (`chain.last`).
    pub fn going(&self) -> bool {
        self.last.is_some()
    }
}

#[derive(Debug, Clone)]
struct Slot {
    mark: Mark,
    born: u64,
    cells: Vec<usize>,
}

/// The marks in a sheet of ice and the two lists the graphics card draws them from (`createIceMarks`): `marks`, eight
/// numbers a place (a star: x, z, how far it has run, its number, 0, how far it will run, 0, 0; a piece of a band: its
/// ends, 1, its half width, the band's number, where along the band it begins), and `grid`, `ICE_MARKS_PER_CELL`
/// places a cell (oldest first, then -1).
pub struct IceMarks {
    pub marks: Vec<f32>,
    pub grid: Vec<f32>,
    slots: Vec<Option<Slot>>,
    lists: Vec<Vec<usize>>,
    born: u64,
    marks_changed: bool,
    grid_changed: bool,
}

impl Default for IceMarks {
    fn default() -> Self {
        IceMarks::new()
    }
}

fn reach_of(mark: &Mark) -> f64 {
    match *mark {
        Mark::Star { from_ft, full_ft, age, .. } => {
            if age >= ICE_STARS.run_seconds * 12.0 {
                full_ft
            } else {
                from_ft + (full_ft - from_ft) * (1.0 - (-age / ICE_STARS.run_seconds).exp())
            }
        }
        Mark::Scrape { .. } => 0.0,
    }
}

fn cell_index(x: f64, z: f64) -> usize {
    let m = ICE_MARKS_CELLS as i64 - 1;
    ((((z / ICE_MARKS_CELL_FT).floor() as i64) & m) * ICE_MARKS_CELLS as i64 + (((x / ICE_MARKS_CELL_FT).floor() as i64) & m)) as usize
}

/// The cells a mark reaches into.
fn cells_of(mark: &Mark) -> Vec<usize> {
    let reach = mark_reach_ft(mark);
    let (a, b) = match *mark {
        Mark::Star { x, z, .. } => ([x, z], [x, z]),
        Mark::Scrape { from, to, .. } => (from, to),
    };
    let c = ICE_MARKS_CELL_FT;
    let m = ICE_MARKS_CELLS as i64 - 1;
    let mut out = Vec::new();
    for cz in ((a[1].min(b[1]) - reach) / c).floor() as i64..=((a[1].max(b[1]) + reach) / c).floor() as i64 {
        for cx in ((a[0].min(b[0]) - reach) / c).floor() as i64..=((a[0].max(b[0]) + reach) / c).floor() as i64 {
            let (x0, z0) = (cx as f64 * c, cz as f64 * c);
            if line_to_cell_ft(a[0], a[1], b[0], b[1], x0, z0, x0 + c, z0 + c) <= reach {
                let i = ((cz & m) * ICE_MARKS_CELLS as i64 + (cx & m)) as usize;
                if !out.contains(&i) {
                    out.push(i);
                }
            }
        }
    }
    out
}

impl IceMarks {
    pub fn new() -> IceMarks {
        IceMarks {
            marks: vec![0.0; ICE_MARKS_KEPT * 8],
            grid: vec![-1.0; ICE_MARKS_CELLS * ICE_MARKS_CELLS * ICE_MARKS_PER_CELL],
            slots: vec![None; ICE_MARKS_KEPT],
            lists: vec![Vec::new(); ICE_MARKS_CELLS * ICE_MARKS_CELLS],
            born: 0,
            marks_changed: true,
            grid_changed: true,
        }
    }

    fn write_cell(&mut self, c: usize) {
        let list = &self.lists[c];
        for k in 0..ICE_MARKS_PER_CELL {
            self.grid[c * ICE_MARKS_PER_CELL + k] = list.get(k).map_or(-1.0, |&s| s as f32);
        }
        self.grid_changed = true;
    }

    fn write_mark(&mut self, slot: usize) {
        let o = slot * 8;
        let v: [f64; 8] = match self.slots[slot].as_ref().map(|s| &s.mark) {
            None => [0.0; 8],
            Some(m @ Mark::Star { x, z, full_ft, seed, .. }) => [*x, *z, reach_of(m), *seed, 0.0, *full_ft, 0.0, 0.0],
            Some(Mark::Scrape { from, to, half_ft, seed, start_ft }) => [from[0], from[1], to[0], to[1], 1.0, *half_ft, *seed, *start_ft],
        };
        for (k, n) in v.iter().enumerate() {
            self.marks[o + k] = *n as f32;
        }
        self.marks_changed = true;
    }

    fn unlist(&mut self, slot: usize) {
        let cells = std::mem::take(&mut self.slots[slot].as_mut().expect("a mark").cells);
        for c in cells {
            self.lists[c].retain(|&s| s != slot);
            self.write_cell(c);
        }
    }

    fn remove(&mut self, slot: usize) {
        self.unlist(slot);
        self.slots[slot] = None;
        self.write_mark(slot);
    }

    fn list(&mut self, slot: usize) {
        let cells = cells_of(&self.slots[slot].as_ref().expect("a mark").mark);
        for &c in &cells {
            while self.lists[c].len() >= ICE_MARKS_PER_CELL {
                let Some(&other) = self.lists[c].iter().find(|&&o| o != slot) else { break };
                self.remove(other);
            }
        }
        let born = self.slots[slot].as_ref().expect("a mark").born;
        for &c in &cells {
            let mut at = self.lists[c].len();
            while at > 0 && self.slots[self.lists[c][at - 1]].as_ref().is_some_and(|s| s.born > born) {
                at -= 1;
            }
            self.lists[c].insert(at, slot);
            self.write_cell(c);
        }
        self.slots[slot].as_mut().expect("a mark").cells = cells;
        self.write_mark(slot);
    }

    fn place(&mut self) -> usize {
        if let Some(free) = self.slots.iter().position(Option::is_none) {
            return free;
        }
        let oldest = (0..ICE_MARKS_KEPT).min_by_key(|&i| self.slots[i].as_ref().map_or(0, |s| s.born)).unwrap_or(0);
        self.remove(oldest);
        oldest
    }

    fn add(&mut self, mark: Mark) -> usize {
        let slot = self.place();
        self.slots[slot] = Some(Slot { mark, born: self.born, cells: Vec::new() });
        self.born += 1;
        self.list(slot);
        slot
    }

    fn change(&mut self, slot: usize, f: impl FnOnce(&mut Mark)) {
        self.unlist(slot);
        f(&mut self.slots[slot].as_mut().expect("a mark").mark);
        self.list(slot);
    }

    /// A blow at game (x, z) coming down at `speed_ft_s`; `seed` (0 to 1) the star's own number. Returns how far its
    /// cracks will reach, feet (`strike`).
    pub fn strike(&mut self, x: f64, z: f64, speed_ft_s: f64, seed: f64) -> f64 {
        let reach = star_reach_ft(speed_ft_s);
        if reach == 0.0 {
            return 0.0;
        }
        let near = self.lists[cell_index(x, z)].iter().copied().find(|&s| matches!(self.slots[s].as_ref().map(|m| &m.mark), Some(Mark::Star { x: sx, z: sz, .. }) if (sx - x).hypot(sz - z) < ICE_STARS.join_ft));
        if let Some(near) = near {
            let mark = self.slots[near].as_ref().expect("a star").mark.clone();
            let Mark::Star { full_ft, .. } = mark else { unreachable!() };
            if reach > full_ft {
                let from = reach_of(&mark);
                self.change(near, |m| {
                    if let Mark::Star { from_ft, full_ft, age, .. } = m {
                        *from_ft = from;
                        *full_ft = reach;
                        *age = 0.0;
                    }
                });
                return reach;
            }
            return full_ft;
        }
        self.add(Mark::Star { x, z, from_ft: 0.0, full_ft: reach, age: 0.0, seed });
        reach
    }

    /// A body dragged over the ice (`drag`): `points` those of it down on the ice this frame, `chain` the body's own,
    /// `seed` a new band's number. With no points the band ends.
    pub fn drag(&mut self, chain: &mut IceChain, points: &[[f64; 2]], seed: f64) {
        let r = ICE_SCRAPES;
        if points.is_empty() {
            Self::lift(chain);
            return;
        }
        let n = points.len() as f64;
        let (mx, mz) = points.iter().fold((0.0, 0.0), |(a, b), p| (a + p[0] / n, b + p[1] / n));
        let Some(last) = chain.last else {
            *chain = IceChain { last: Some([mx, mz]), open: None, seed, along: 0.0 };
            return;
        };
        let (dx, dz) = (mx - last[0], mz - last[1]);
        let step = dx.hypot(dz);
        if step > r.break_ft {
            *chain = IceChain { last: Some([mx, mz]), open: None, seed, along: 0.0 };
            return;
        }
        if step < r.step_ft {
            return;
        }
        let (ax, az) = (-dz / step, dx / step);
        let (mut least, mut most) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in points {
            let across = (p[0] - mx) * ax + (p[1] - mz) * az;
            least = least.min(across);
            most = most.max(across);
        }
        let shift = (least + most) / 2.0;
        let half = ((most - least) / 2.0 + r.margin_ft).clamp(r.least_half_ft, r.most_half_ft);
        let to = [mx + ax * shift, mz + az * shift];
        // The piece being laid is drawn on while it goes straight, if it is still there.
        let open = chain.open.clone().filter(|(slot, born, _)| self.slots[*slot].as_ref().is_some_and(|s| s.born == *born));
        let ends = |s: &IceMarks, slot: usize| match s.slots[slot].as_ref().map(|m| &m.mark) {
            Some(Mark::Scrape { from, to, half_ft, .. }) => (*from, *to, *half_ft),
            _ => ([0.0; 2], [0.0; 2], 0.0),
        };
        if let Some((slot, born, passed)) = &open {
            let (from, open_to, open_half) = ends(self, *slot);
            let long = (to[0] - from[0]).hypot(to[1] - from[1]);
            let mut passed = passed.clone();
            passed.push(open_to);
            let straight = long <= r.longest_ft
                && passed.iter().all(|p| {
                    let t = (((p[0] - from[0]) * (to[0] - from[0]) + (p[1] - from[1]) * (to[1] - from[1])) / (long * long)).clamp(0.0, 1.0);
                    (p[0] - from[0] - (to[0] - from[0]) * t).hypot(p[1] - from[1] - (to[1] - from[1]) * t) <= r.true_ft
                });
            if straight {
                let wide = open_half.max(half);
                self.change(*slot, |m| {
                    if let Mark::Scrape { to: t, half_ft, .. } = m {
                        *t = to;
                        *half_ft = wide;
                    }
                });
                chain.open = Some((*slot, *born, passed));
                chain.last = Some(to);
                return;
            }
        }
        let from = match &open {
            Some((slot, _, _)) => {
                let (f, t, _) = ends(self, *slot);
                chain.along += (t[0] - f[0]).hypot(t[1] - f[1]);
                t
            }
            None => last,
        };
        let slot = self.add(Mark::Scrape { from, to, half_ft: half, seed: chain.seed, start_ft: chain.along });
        let born = self.slots[slot].as_ref().expect("a piece").born;
        chain.open = Some((slot, born, Vec::new()));
        chain.last = Some(to);
    }

    /// The body left the ice: its band ends here (`lift`).
    pub fn lift(chain: &mut IceChain) {
        chain.last = None;
        chain.open = None;
    }

    /// `dt` seconds on: the stars' cracks run out. Returns whether the marks and the grid changed since the last time.
    pub fn update(&mut self, dt: f64) -> (bool, bool) {
        if dt > 0.0 {
            for slot in 0..ICE_MARKS_KEPT {
                let running = match self.slots[slot].as_mut().map(|s| &mut s.mark) {
                    Some(Mark::Star { age, .. }) if *age < ICE_STARS.run_seconds * 12.0 => {
                        *age += dt;
                        true
                    }
                    _ => false,
                };
                if running {
                    self.write_mark(slot);
                }
            }
        }
        let changed = (self.marks_changed, self.grid_changed);
        self.marks_changed = false;
        self.grid_changed = false;
        changed
    }

    /// The ice is new (a thaw, or a race beginning): no marks.
    pub fn clear(&mut self) {
        self.slots.iter_mut().for_each(|s| *s = None);
        self.lists.iter_mut().for_each(Vec::clear);
        self.marks.fill(0.0);
        self.grid.fill(-1.0);
        self.marks_changed = true;
        self.grid_changed = true;
    }

    /// The marks, oldest first: (slot, born, the mark, a star's reach now).
    pub fn listed(&self) -> Vec<(usize, u64, Mark, f64)> {
        let mut out: Vec<_> = self.slots.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|s| (i, s.born, s.mark.clone(), reach_of(&s.mark)))).collect();
        out.sort_by_key(|m| m.1);
        out
    }

    /// The places the cell at game (x, z) lists, oldest first.
    pub fn listed_at(&self, x: f64, z: f64) -> Vec<usize> {
        let c = cell_index(x, z);
        self.grid[c * ICE_MARKS_PER_CELL..(c + 1) * ICE_MARKS_PER_CELL].iter().take_while(|&&n| n >= 0.0).map(|&n| n as usize).collect()
    }

    pub fn count(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }
}

#[cfg(test)]
mod tests {
    //! tests/ice.test.mjs.
    use super::*;

    fn near(a: f64, b: f64, e: f64) {
        assert!((a - b).abs() < e, "{a} is not {b}");
    }

    fn star_reach(m: &(usize, u64, Mark, f64)) -> f64 {
        m.3
    }

    #[test]
    fn the_ices_own_cracks_lie_in_three_fields() {
        assert_eq!(ICE.plate_ft, 13.0);
        const { assert!(ICE.hairline_ft < ICE.plate_ft / 2.0) };
        const { assert!(ICE.floe_ft > ICE.plate_ft * 4.0) };
        const { assert!(ICE.hairline_depth_ft < ICE.crack_depth_ft && ICE.crack_depth_ft < ICE.floe_depth_ft) };
        const { assert!(ICE.plates_kept[0] < ICE.plates_kept[1]) };
        const { assert!(ICE.warp > 0.2 && ICE.warp < 0.5) };
        const { assert!(ICE.bend > 0.0 && ICE.bend < 1.0) };
    }

    #[test]
    fn in_snow_what_is_over_the_water_stands_on_the_ice() {
        assert_eq!(stand_on_ft(180.0, 5, Some(185.0)), 185.0);
        assert_eq!(stand_on_ft(190.0, 5, Some(185.0)), 190.0);
        for w in [0, 1, 2, 3, 4, 6, 7, 8] {
            assert_eq!(stand_on_ft(180.0, w, Some(185.0)), 180.0);
        }
        assert_eq!(stand_on_ft(180.0, 5, None), 180.0);
    }

    #[test]
    fn a_blow_stars_the_ice_by_how_hard_it_is() {
        assert_eq!(star_reach_ft(0.0), 0.0);
        assert_eq!(star_reach_ft(6.9), 0.0);
        assert_eq!(star_reach_ft(f64::NAN), 0.0);
        assert_eq!(star_reach_ft(7.0), 3.5);
        assert_eq!(star_reach_ft(45.0), 20.0);
        assert_eq!(star_reach_ft(200.0), 20.0);
        let mut last = 0.0;
        let mut s = 7.0;
        while s <= 45.0 {
            assert!(star_reach_ft(s) >= last);
            last = star_reach_ft(s);
            s += 2.0;
        }
    }

    #[test]
    fn a_stars_cracks_run_out_in_a_moment_and_stay() {
        let mut ice = IceMarks::new();
        assert_eq!(ice.strike(100.0, 200.0, 3.0, 0.5), 0.0);
        assert_eq!(ice.count(), 0);
        let reach = ice.strike(100.0, 200.0, 30.0, 0.37);
        assert_eq!(reach, star_reach_ft(30.0));
        ice.update(0.0);
        let star = ice.listed()[0].clone();
        assert!(matches!(star.2, Mark::Star { x, z, seed, .. } if x == 100.0 && z == 200.0 && seed == 0.37));
        assert_eq!(star_reach(&star), 0.0);
        ice.update(ICE_STARS.run_seconds);
        near(star_reach(&ice.listed()[0]), reach * (1.0 - (-1.0f64).exp()), 1e-9);
        ice.update(3.0);
        near(star_reach(&ice.listed()[0]), reach, 1e-4);
        ice.update(600.0);
        near(star_reach(&ice.listed()[0]), reach, 1e-9);
        ice.update(-5.0);
        near(star_reach(&ice.listed()[0]), reach, 1e-9);
        let slot = ice.listed()[0].0;
        let r = reach as f32;
        assert_eq!(&ice.marks[slot * 8..slot * 8 + 8], &[100.0, 200.0, r, 0.37f32, 0.0, r, 0.0, 0.0]);
    }

    #[test]
    fn while_a_stars_cracks_run_the_card_is_told_each_frame() {
        let mut ice = IceMarks::new();
        assert_eq!(ice.update(0.0), (true, true));
        assert_eq!(ice.update(0.016), (false, false));
        ice.strike(50.0, 50.0, 30.0, 0.5);
        assert_eq!(ice.update(0.016), (true, true));
        assert_eq!(ice.update(0.016), (true, false));
        ice.update(5.0);
        assert_eq!(ice.update(0.016), (false, false));
    }

    #[test]
    fn a_second_blow_widens_the_star_a_lighter_one_leaves_it() {
        let mut ice = IceMarks::new();
        ice.strike(0.0, 0.0, 12.0, 0.1);
        ice.update(5.0);
        let small = star_reach_ft(12.0);
        assert_eq!(ice.strike(1.0, 1.0, 40.0, 0.9), star_reach_ft(40.0));
        assert_eq!(ice.count(), 1);
        ice.update(0.0);
        let star = ice.listed()[0].clone();
        near(star_reach(&star), small, 1e-6);
        assert!(matches!(star.2, Mark::Star { seed, .. } if seed == 0.1));
        ice.update(5.0);
        near(star_reach(&ice.listed()[0]), star_reach_ft(40.0), 1e-6);
        assert_eq!(ice.strike(0.5, 0.0, 9.0, 0.5), star_reach_ft(40.0));
        ice.strike(ICE_STARS.join_ft + 1.0, 0.0, 20.0, 0.2);
        assert_eq!(ice.count(), 2);
    }

    #[test]
    fn the_ice_keeps_1024_marks_the_oldest_making_way() {
        let mut ice = IceMarks::new();
        let at = |i: usize| [(i % 32) as f64 * 64.0 + 16.0, (i / 32) as f64 * 64.0 + 16.0];
        for i in 0..1024 {
            let [x, z] = at(i);
            ice.strike(x, z, 30.0, i as f64 / 2048.0);
        }
        assert_eq!(ice.count(), 1024);
        ice.update(3600.0);
        assert!(matches!(ice.listed()[0].2, Mark::Star { x, .. } if x == 16.0));
        assert_eq!(ice.listed_at(16.0, 16.0).len(), 1);
        let first = ice.listed()[0].0;
        ice.strike(5000.0, 5000.0, 30.0, 0.5);
        assert_eq!(ice.count(), 1024);
        assert!(matches!(ice.listed()[0].2, Mark::Star { x, .. } if x == at(1)[0]));
        assert_eq!(ice.listed().last().unwrap().0, first);
        assert!(ice.listed_at(16.0, 16.0).is_empty());
        ice.clear();
        assert_eq!(ice.count(), 0);
        assert!(ice.grid.iter().all(|&n| n == -1.0) && ice.marks.iter().all(|&n| n == 0.0));
    }

    #[test]
    fn each_cell_lists_every_mark_that_reaches_into_it() {
        assert_eq!(ICE_MARKS_PER_CELL % 4, 0);
        assert_eq!(ICE_MARKS_KEPT % ICE_MARKS_PER_ROW, 0);
        near(mark_reach_ft(&Mark::Star { x: 0.0, z: 0.0, from_ft: 0.0, full_ft: 20.0, age: 0.0, seed: 0.0 }), 20.0 + seen_aside_ft(ICE_STARS.deep_ft), 1e-12);
        near(seen_aside_ft(1.2), (1.2 * 0.75) / 0.3 + 0.2, 1e-9);
        let mut ice = IceMarks::new();
        ice.strike(1000.0, 1000.0, 45.0, 0.5);
        let star = ice.listed()[0].clone();
        let reach = mark_reach_ft(&star.2);
        for a in 0..64 {
            for r in [0.0, reach * 0.5, reach * 0.999] {
                let (x, z) = (1000.0 + (a as f64 / 10.0).cos() * r, 1000.0 + (a as f64 / 10.0).sin() * r);
                assert_eq!(ice.listed_at(x, z), vec![star.0], "at {x}, {z}");
            }
        }
        assert!(ice.listed_at(1000.0 + reach + 33.0, 1000.0).is_empty());
        assert!(ice.listed_at(1000.0 + reach + 2.0, 1000.0 + reach + 2.0).is_empty());
        assert_eq!(ICE_MARKS_CELLS as f64 * ICE_MARKS_CELL_FT, 2048.0);
        assert_eq!(ice.listed_at(1000.0 + 2048.0, 1000.0), vec![star.0]);
        assert_eq!(ice.listed_at(1000.0 - 2048.0, 1000.0 - 4096.0), vec![star.0]);
    }

    #[test]
    fn a_line_comes_to_a_square_as_near_as_its_nearest_part() {
        assert_eq!(line_to_cell_ft(-5.0, 5.0, 15.0, 5.0, 0.0, 0.0, 10.0, 10.0), 0.0);
        assert_eq!(line_to_cell_ft(5.0, 5.0, 5.0, 5.0, 0.0, 0.0, 10.0, 10.0), 0.0);
        near(line_to_cell_ft(-5.0, 12.0, 15.0, 12.0, 0.0, 0.0, 10.0, 10.0), 2.0, 1e-9);
        near(line_to_cell_ft(13.0, 14.0, 13.0, 30.0, 0.0, 0.0, 10.0, 10.0), 5.0, 1e-9);
        near(line_to_cell_ft(0.0, 22.0, 22.0, 0.0, 0.0, 0.0, 10.0, 10.0), std::f64::consts::SQRT_2, 1e-9);
    }

    #[test]
    fn a_cell_lists_at_most_16_marks() {
        let mut ice = IceMarks::new();
        for i in 0..16 {
            ice.strike(100.0 + (i % 4) as f64 * 3.0, 100.0 + (i / 4) as f64 * 3.0, 30.0, i as f64 / 32.0);
        }
        let first = ice.listed()[0].clone();
        assert_eq!(ice.listed_at(110.0, 110.0).len(), 16);
        assert!(ice.listed_at(80.0, 110.0).contains(&first.0));
        ice.strike(120.0, 120.0, 30.0, 0.9);
        assert_eq!(ice.count(), 16);
        assert_eq!(ice.listed_at(110.0, 110.0).len(), 16);
        assert!(ice.listed().iter().all(|m| m.1 != first.1));
        assert!(!ice.listed_at(80.0, 110.0).contains(&first.0));
        let listed = ice.listed_at(110.0, 110.0);
        let all = ice.listed();
        let borns: Vec<u64> = listed.iter().map(|s| all.iter().find(|m| m.0 == *s).unwrap().1).collect();
        let mut sorted = borns.clone();
        sorted.sort();
        assert_eq!(borns, sorted);
    }

    #[test]
    fn a_hull_point_that_comes_down_strikes_one_that_stays_drags() {
        let mut last = HashMap::new();
        let dt = 0.02;
        let mut frame = |hull: &[Option<[f64; 3]>]| ice_hull_contacts(hull, 10.0, |_, _, _| true, &mut last, dt);
        assert_eq!(frame(&[Some([0.0, 12.0, 0.0]), None]), (vec![], vec![]));
        assert_eq!(frame(&[Some([0.0, 11.7, 0.0]), None]), (vec![], vec![]));
        let (blows, down) = frame(&[Some([0.5, 10.1, 0.0]), None]);
        assert_eq!(blows.len(), 1);
        near(blows[0].speed_ft_s, 80.0, 1e-9);
        assert_eq!(down, vec![[0.5, 0.0]]);
        let (blows, down) = frame(&[Some([1.5, 10.05, 0.0]), None]);
        assert!(blows.is_empty());
        assert_eq!(down, vec![[1.5, 0.0]]);
        assert_eq!(ice_hull_contacts(&[Some([0.0, 10.0, 0.0])], 10.0, |_, _, _| false, &mut HashMap::new(), dt), (vec![], vec![]));
        assert_eq!(ice_hull_contacts(&[Some([0.0, 10.0, 0.0])], 10.0, |_, _, _| true, &mut HashMap::new(), 0.0), (vec![], vec![]));
    }

    #[test]
    fn a_body_dragged_scores_a_band_laid_straight_where_it_goes_straight() {
        let mut ice = IceMarks::new();
        let mut chain = IceChain::default();
        let body = |x: f64| vec![[x - 4.0, -3.0], [x + 4.0, -3.0], [x - 4.0, 3.0], [x + 4.0, 3.0]];
        ice.drag(&mut chain, &body(0.0), 0.25);
        assert_eq!(ice.count(), 0);
        ice.drag(&mut chain, &body(1.0), 0.5);
        assert_eq!(ice.count(), 0);
        ice.drag(&mut chain, &body(ICE_SCRAPES.step_ft), 0.5);
        let marks = ice.listed();
        assert_eq!(marks.len(), 1);
        let Mark::Scrape { from, half_ft, seed, .. } = marks[0].2 else { panic!("a scrape") };
        assert_eq!(from, [0.0, 0.0]);
        near(half_ft, 3.0 + ICE_SCRAPES.margin_ft, 1e-9);
        assert_eq!(seed, 0.25);
        let mut x = 3.0;
        while x <= 30.0 {
            ice.drag(&mut chain, &body(x), 0.5);
            x += 1.5;
        }
        let marks = ice.listed();
        assert_eq!(marks.len(), 2);
        let (Mark::Scrape { from: f0, to: t0, .. }, Mark::Scrape { from: f1, half_ft: h1, start_ft: s1, .. }) = (&marks[0].2, &marks[1].2) else { panic!("scrapes") };
        assert!((t0[0] - f0[0]).hypot(t0[1] - f0[1]) <= ICE_SCRAPES.longest_ft);
        assert_eq!(f1, t0);
        near(*s1, t0[0], 1e-9);
        let slot = marks[1].0;
        assert_eq!(&ice.marks[slot * 8 + 4..slot * 8 + 8], &[1.0, *h1 as f32, 0.25, *s1 as f32]);
        ice.drag(&mut chain, &body(31.5).iter().map(|p| [p[0], p[1] + 3.0]).collect::<Vec<_>>(), 0.5);
        assert_eq!(ice.count(), 3);
        ice.drag(&mut chain, &body(100.0), 0.75);
        ice.drag(&mut chain, &body(102.0), 0.75);
        assert_eq!(ice.count(), 4);
        assert!(matches!(ice.listed().last().unwrap().2, Mark::Scrape { seed, .. } if seed == 0.75));
        ice.drag(&mut chain, &[], 0.5);
        assert!(!chain.going());
        let mut one = IceChain::default();
        ice.drag(&mut one, &[[500.0, 500.0]], 0.5);
        ice.drag(&mut one, &[[500.0, 503.0]], 0.5);
        assert!(matches!(ice.listed().last().unwrap().2, Mark::Scrape { half_ft, .. } if (half_ft - ICE_SCRAPES.least_half_ft).abs() < 1e-9));
    }

    #[test]
    fn a_scored_band_is_listed_wherever_its_cracks_reach() {
        assert!(ICE_SCRAPES.spur_ft[1] * ICE_SCRAPES.spur_angle[0].cos() < ICE_SCRAPES.spur_every_ft);
        let mut ice = IceMarks::new();
        let mut chain = IceChain::default();
        ice.drag(&mut chain, &[[0.0, 0.0]], 0.5);
        ice.drag(&mut chain, &[[3.0, 3.0]], 0.5);
        let piece = ice.listed()[0].clone();
        let reach = mark_reach_ft(&piece.2);
        near(reach, ICE_SCRAPES.least_half_ft + ICE_SCRAPES.spur_ft[1] + seen_aside_ft(ICE_SCRAPES.spur_deep_ft), 1e-9);
        assert_eq!(ice.listed_at(3.0 + reach * 0.7, 3.0 - reach * 0.7 + 0.5), vec![piece.0]);
        assert_eq!(ice.listed_at(-0.01, -0.01), vec![piece.0]);
        assert!(ice.listed_at(40.0, 40.0).is_empty());
    }

    #[test]
    fn a_cracks_face_is_seen_down_to_its_foot() {
        near(crack_plane(0.25, 0.5, ICE.crack_depth_ft).unwrap(), 0.5, 1e-12);
        assert_eq!(crack_plane(0.5, 0.5, ICE.crack_depth_ft), None);
        assert_eq!(crack_plane(0.25, 0.0, ICE.crack_depth_ft), None);
        assert_eq!(crack_plane(0.25, -0.5, ICE.crack_depth_ft), None);
        assert_eq!(crack_plane(0.0, 0.0, ICE.crack_depth_ft), Some(0.0));
    }

    #[test]
    fn a_blow_breaks_the_ice_no_two_stars_alike() {
        const { assert!(ICE_STARS.spread > 0.2 && ICE_STARS.spread < 0.5) };
        assert_eq!(ICE_STARS.spokes, 7);
        assert_eq!(ICE_STARS.spokes + ICE_STARS.spokes_more - 1, 11);
        assert_eq!(ICE_STARS.rings, [0.3, 0.6]);
        const { assert!(ICE_STARS.rings[0] * (1.0 + ICE_STARS.rings_vary) < ICE_STARS.rings[1] * (1.0 - ICE_STARS.rings_vary) + 0.2) };
        const { assert!(ICE_STARS.deep_ft > ICE.crack_depth_ft) };
        const { assert!(ICE_STARS.tilt_rad > 0.01 && ICE_STARS.tilt_rad < 0.1) };
        const { assert!(ICE_STARS.wet > 1.0 && ICE_STARS.wet < 4.0) };
    }
}
