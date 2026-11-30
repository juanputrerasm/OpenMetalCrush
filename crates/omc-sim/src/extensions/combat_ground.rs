//! The ground a truck that has lost wheels drives on, ported from OpenMTM2 `src/game/extensions/combat-ground.js`
//! (docs/EXTENSIONS.md; Combat, Deathmatch and Wheels damage). The simulation (OpenPhotex, left as it is) finds a
//! wheel's ground by probing a tire's radius under its anchor; for a wheel that is gone this ground answers lower there
//! by the tire's radius less the stub's, so the corner comes down until the bare axle end (the stub) meets the ground.
//! The stub carries the corner but has no grip (the runtime takes the wheel off the ground before each step) and drags.
//! Everywhere else it is the truck's ground as it was.
//!
//! The JS reads the truck's live state at every query (`state()`), so its patches move with the truck as the step moves
//! it. Rust cannot share the state the step is changing: each ground probe tells the ground its truck's pose first
//! (OpenPhotex `Mtm2Ground::at_pose`, from `probe_ground`), and the patches are placed again whenever that pose has
//! changed, as the JS's `placeSpots` does. The other queries of a step (a tire's surface, the water) are not lowered.

use openphotex_sim::mtm2::{Mtm2Ground, Mtm2Rules, Mtm2TruckParams, SimRamp};
use std::cell::Cell;

/// The bare axle end's radius, feet: a lost wheel's corner rides this high over the ground.
pub const STUB_RADIUS_FT: f64 = 0.6;
/// The hidden patch's radius round a lost wheel's probe, feet, never more than this share of the way to a scrape point.
pub const LOST_REACH_FT: f64 = 1.6;
pub const LOST_REACH_SHARE: f64 = 0.45;

/// The ground of one truck with lost wheels (`lostWheelGround`) over `base`, following its pose.
pub struct LostWheelGround<'a> {
    base: &'a dyn Mtm2Ground,
    drop: f64,
    lost: [bool; 4],
    /// Each wheel's probe anchor (body x, y, z) and its patch's reach.
    anchors: [[f64; 4]; 4],
    /// The pose the patches are placed for, and each lost wheel's probe there: world x, z and the patch's reach.
    pose: Cell<([f64; 3], [f64; 9])>,
    placed: Cell<Option<([f64; 3], [f64; 9])>>,
    spots: Cell<[[f64; 3]; 4]>,
    count: Cell<usize>,
}

impl<'a> LostWheelGround<'a> {
    /// The ground for a truck now at `pos`, `matrix`; the probes tell it the pose they are made at.
    pub fn new(base: &'a dyn Mtm2Ground, pos: &[f64; 3], matrix: &[f64; 9], params: &Mtm2TruckParams, lost: &[bool; 4]) -> LostWheelGround<'a> {
        Self::of_parts(base, pos, matrix, &params.hubs, params.tire_width_ft, params.tire_radius_ft, &params.scrape_points, lost)
    }

    /// The ground from the truck's figures one by one: its hubs, tire width and radius, and scrape points.
    #[allow(clippy::too_many_arguments)]
    pub fn of_parts(
        base: &'a dyn Mtm2Ground, pos: &[f64; 3], matrix: &[f64; 9], hubs: &[[f64; 3]; 4], tire_width_ft: f64, tire_radius_ft: f64, scrape_points: &[[f64; 3]],
        lost: &[bool; 4],
    ) -> LostWheelGround<'a> {
        let drop = (tire_radius_ft - STUB_RADIUS_FT).max(0.0);
        let anchors = std::array::from_fn(|i| {
            let hub = hubs[i];
            // The patch round each wheel: no wider than a share of the way to the nearest scrape point, so the body
            // still meets the ground.
            let nearest = scrape_points.iter().map(|p| (p[0] - hub[0]).hypot(p[2] - hub[2])).fold(f64::INFINITY, f64::min);
            let reach = (nearest * LOST_REACH_SHARE).clamp(0.4, LOST_REACH_FT);
            // The probe is half a tire width inward of the anchor (OpenPhotex postStepTruck); the hub is close enough.
            let sign = if i % 2 == 0 { -1.0 } else { 1.0 };
            [hub[0] + sign * tire_width_ft * 0.5, hub[1], hub[2], reach]
        });
        LostWheelGround {
            base,
            drop,
            lost: *lost,
            anchors,
            pose: Cell::new((*pos, *matrix)),
            placed: Cell::new(None),
            spots: Cell::new([[0.0; 3]; 4]),
            count: Cell::new(0),
        }
    }

    /// The lost wheels' probes for the pose now, worked out again only when it has changed (`placeSpots`).
    fn place_spots(&self) {
        let pose = self.pose.get();
        if self.placed.get() == Some(pose) {
            return;
        }
        self.placed.set(Some(pose));
        let (pos, m) = pose;
        let (mut spots, mut count) = ([[0.0; 3]; 4], 0);
        for i in 0..4 {
            if !self.lost[i] {
                continue;
            }
            let [px, ay, az, reach] = self.anchors[i];
            spots[count] = [pos[0] + m[0] * px + m[1] * ay + m[2] * az, pos[2] + m[6] * px + m[7] * ay + m[8] * az, reach];
            count += 1;
        }
        self.spots.set(spots);
        self.count.set(count);
    }

    fn hidden(&self, x: f64, z: f64) -> bool {
        if !self.lost.iter().any(|l| *l) {
            return false;
        }
        self.place_spots();
        let spots = self.spots.get();
        spots[..self.count.get()].iter().any(|&[sx, sz, r]| {
            let (dx, dz) = (x - sx, z - sz);
            dx * dx + dz * dz < r * r
        })
    }
}

impl Mtm2Ground for LostWheelGround<'_> {
    fn height(&self, x: f64, z: f64) -> f64 {
        self.base.height(x, z) - if self.hidden(x, z) { self.drop } else { 0.0 }
    }
    fn normal(&self, x: f64, z: f64, out: &mut [f64; 3]) {
        self.base.normal(x, z, out)
    }
    fn surface(&self, x: f64, y: f64, z: f64) -> i32 {
        self.base.surface(x, y, z)
    }
    fn tire_surface(&self, x: f64, y: f64, z: f64) -> Option<i32> {
        self.base.tire_surface(x, y, z)
    }
    fn water_level_ft(&self) -> Option<f64> {
        self.base.water_level_ft()
    }
    fn water_level_at(&self, x: f64, z: f64) -> Option<f64> {
        self.base.water_level_at(x, z)
    }
    fn weather(&self) -> i32 {
        self.base.weather()
    }
    fn ramps(&self) -> &[SimRamp] {
        self.base.ramps()
    }
    fn rules(&self) -> Option<&Mtm2Rules> {
        self.base.rules()
    }
    fn world_ft(&self) -> Option<f64> {
        self.base.world_ft()
    }
    /// The pose the next probe is made at: the truck's live state, as the JS's `state()`.
    fn at_pose(&self, pos: &[f64; 3], matrix: &[f64; 9]) {
        self.pose.set((*pos, *matrix));
        self.base.at_pose(pos, matrix);
    }
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/combat.test.mjs "the ground under a lost wheel is lowered to its stub; everywhere else it is the
    // ground".
    use super::*;

    struct Flat;
    impl Mtm2Ground for Flat {
        fn height(&self, _: f64, _: f64) -> f64 {
            10.0
        }
        fn normal(&self, _: f64, _: f64, out: &mut [f64; 3]) {
            *out = [0.0, 1.0, 0.0];
        }
        fn surface(&self, _: f64, _: f64, _: f64) -> i32 {
            1
        }
        fn water_level_ft(&self) -> Option<f64> {
            None
        }
        fn weather(&self) -> i32 {
            0
        }
        fn ramps(&self) -> &[SimRamp] {
            &[]
        }
        fn rules(&self) -> Option<&Mtm2Rules> {
            None
        }
    }

    #[test]
    fn the_ground_under_a_lost_wheel_is_lowered_to_its_stub() {
        let hubs = [[4.0, -3.0, 6.0], [-4.0, -3.0, 6.0], [4.0, -3.0, -6.0], [-4.0, -3.0, -6.0]];
        let scrape = [[5.0, 0.0, 9.0], [-5.0, 0.0, 9.0]];
        let ground = |pos: &[f64; 3], m: &[f64; 9], lost: &[bool; 4]| LostWheelGround::of_parts(&Flat, pos, m, &hubs, 2.0, 3.0, &scrape, lost);
        let mut pos = [100.0, 20.0, 200.0];
        let mut m = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let mut lost = [false; 4];
        let probe = (100.0 + 4.0 - 1.0, 200.0 + 6.0);
        let stub = 10.0 - (3.0 - STUB_RADIUS_FT);
        assert_eq!(ground(&pos, &m, &lost).height(probe.0, probe.1), 10.0);
        lost[0] = true;
        let g = ground(&pos, &m, &lost);
        assert_eq!(g.height(probe.0, probe.1), stub);
        assert_eq!(g.height(100.0 - 3.0, 206.0), 10.0, "the other wheels' ground is the ground");
        assert_eq!(g.height(105.0, 209.0), 10.0, "and so is the body's");
        assert_eq!(g.weather(), 0, "the rest is the truck's ground's");
        // The patch goes with the truck: the probe tells the ground where it is now.
        pos[0] += 50.0;
        g.at_pose(&pos, &m);
        assert_eq!(g.height(probe.0, probe.1), 10.0, "the old place is the ground again");
        assert_eq!(g.height(probe.0 + 50.0, probe.1), stub);
        let g = ground(&pos, &m, &lost);
        assert_eq!(g.height(probe.0 + 50.0, probe.1), stub);
        // Turned half round, the front right probe is on the other side behind.
        m = [-1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, -1.0];
        assert_eq!(ground(&pos, &m, &lost).height(150.0 - 3.0, 194.0), stub);
        lost[0] = false;
        assert_eq!(ground(&pos, &m, &lost).height(150.0 - 3.0, 194.0), 10.0, "a wheel put back has its ground again");
    }
}
