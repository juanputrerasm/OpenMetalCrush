//! Combat's debris, ported from OpenMTM2 `src/game/extensions/combat-debris.js` (docs/EXTENSIONS.md): the bits a hit
//! tears off. From one impact, a seeded set of shards: the harder the hit, the more of them, the faster, and a few
//! bigger, up to `MOST`. Mostly small grey bits of metal in several shades, some flecks of the body's paint and of
//! glass. The same impact always gives the same shards, so a hit looks the same however often it is drawn. The shards
//! only fly and settle on the ground (the drawing's, render/extensions/combat-scene.js); nothing hits them.
//!
//! `seeded` is also the runtimes' dice (combat-core.js, loose-wheels-session.js): mulberry32, in 32-bit integers.

// The JS's comparisons are kept as written: `!(a > b)` is not `a <= b` with NaN.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

/// The figures (`DEBRIS`): hit points taken under `LEAST` throw nothing; `PER_HP` shards per hit point after that, at
/// most `MOST`; sizes from `SIZE_FT` growing by `SIZE_GROW` per 100 hit points; speeds from `SPEED_FT_S`, faster by
/// `SPEED_GROW` per 100; each lives `LIFE_S` seconds.
pub const LEAST: f64 = 8.0;
pub const PER_HP: f64 = 0.5;
pub const MOST: usize = 120;
pub const SIZE_FT: [f64; 2] = [0.08, 0.3];
pub const SIZE_GROW: f64 = 0.12;
pub const SPEED_FT_S: [f64; 2] = [10.0, 35.0];
pub const SPEED_GROW: f64 = 12.0;
pub const LIFE_S: [f64; 2] = [5.0, 9.0];
/// The kinds of shard and how often each comes: grey metal, the body's paint, glass (`SHARD_KINDS`).
pub const SHARD_KINDS: [(&str, f64); 3] = [("metal", 0.7), ("body", 0.2), ("glass", 0.1)];

/// A small seeded random generator (mulberry32, `seeded`): the same seed, the same numbers, in [0, 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seeded(u32);

impl Seeded {
    pub fn new(seed: u32) -> Seeded {
        Seeded(seed)
    }

    /// The next number in [0, 1).
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }
}

/// How many shards a hit taking `force` hit points throws (`debrisCount`).
pub fn debris_count(force: f64) -> usize {
    if !(force > LEAST) {
        return 0;
    }
    MOST.min(((force - LEAST) * PER_HP).round() as usize + 2)
}

/// One shard: where, how fast, its spin (rad/s), size (width, height, feet), kind, a metal's grey shade (0 to 1), and
/// the seconds it has left; `still` once it lies on the ground.
#[derive(Debug, Clone, PartialEq)]
pub struct Shard {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub spin: [f64; 3],
    pub size: [f64; 2],
    pub kind: &'static str,
    pub shade: f64,
    pub life: f64,
    pub still: bool,
}

/// The shards of one impact (`debrisShards`): `pos` where (world feet), `normal` the way out from the struck body (any
/// length), `vel` the truck's velocity, `force` the hit points taken, `seed` the impact's own number.
pub fn debris_shards(pos: [f64; 3], normal: [f64; 3], vel: [f64; 3], force: f64, seed: u32) -> Vec<Shard> {
    let count = debris_count(force);
    let mut rand = Seeded::new(seed);
    let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    let len = if len == 0.0 || len.is_nan() { 1.0 } else { len };
    let n = [normal[0] / len, normal[1] / len, normal[2] / len];
    let grow = force.max(0.0) / 100.0;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        // Out from the body in a wide cone, and up.
        let dx = n[0] + (rand.next() - 0.5) * 1.6;
        let dy = n[1] + 0.4 + rand.next() * 0.8;
        let dz = n[2] + (rand.next() - 0.5) * 1.6;
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        let d = if d == 0.0 { 1.0 } else { d };
        let speed = SPEED_FT_S[0] + rand.next() * (SPEED_FT_S[1] - SPEED_FT_S[0]) + SPEED_GROW * grow * rand.next();
        // Most are small; one in eight is a bigger piece.
        let big = if rand.next() < 0.125 { 2.0 } else { 1.0 };
        let size = (SIZE_FT[0] + rand.next() * (SIZE_FT[1] - SIZE_FT[0]) * (1.0 + SIZE_GROW * grow)) * big;
        // A grey's shade, from dark to light, for the metal.
        let shade = 0.18 + rand.next() * 0.42;
        let mut pick = rand.next();
        let mut kind = SHARD_KINDS[0].0;
        for (name, share) in SHARD_KINDS {
            if pick < share {
                kind = name;
                break;
            }
            pick -= share;
        }
        let p = [pos[0] + (rand.next() - 0.5), pos[1] + (rand.next() - 0.5) * 0.5, pos[2] + (rand.next() - 0.5)];
        let v = [vel[0] * 0.6 + (dx / d) * speed, vel[1] * 0.3 + (dy / d) * speed, vel[2] * 0.6 + (dz / d) * speed];
        let spin = [(rand.next() - 0.5) * 24.0, (rand.next() - 0.5) * 24.0, (rand.next() - 0.5) * 24.0];
        let h = size * (0.3 + rand.next() * 0.7);
        let life = LIFE_S[0] + rand.next() * (LIFE_S[1] - LIFE_S[0]);
        out.push(Shard { pos: p, vel: v, spin, size: [size, h], kind: if kind == "glass" && size > 0.3 { "metal" } else { kind }, shade, life, still: false });
    }
    out
}

/// One step of a shard's flight (`dt` s) over the ground at height `floor` (`stepShard`): it falls, bounces once or
/// twice and lies still.
pub fn step_shard(shard: &mut Shard, dt: f64, floor: f64) {
    if shard.still {
        shard.life -= dt;
        return;
    }
    shard.vel[1] -= 32.2 * dt;
    for k in 0..3 {
        shard.pos[k] += shard.vel[k] * dt;
    }
    shard.life -= dt;
    if shard.pos[1] < floor + 0.05 {
        shard.pos[1] = floor + 0.05;
        if shard.vel[1].abs() < 4.0 {
            shard.still = true;
            shard.vel = [0.0; 3];
            shard.spin = [0.0; 3];
            return;
        }
        shard.vel = [shard.vel[0] * 0.45, shard.vel[1].abs() * 0.3, shard.vel[2] * 0.45];
        for s in shard.spin.iter_mut() {
            *s *= 0.5;
        }
    }
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/combat.test.mjs "debris: none for a scrape, more and the same each time for a harder hit; a shard
    // falls and lies still".
    use super::*;

    #[test]
    fn debris_none_for_a_scrape_more_for_a_harder_hit() {
        assert_eq!(debris_count(2.0), 0);
        assert!(debris_count(200.0) > debris_count(40.0));
        let a = debris_shards([0.0, 5.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3], 120.0, 7);
        let b = debris_shards([0.0, 5.0, 0.0], [0.0, 1.0, 0.0], [0.0; 3], 120.0, 7);
        assert_eq!(a, b);
        assert_eq!(a.len(), debris_count(120.0));
        let mut shard = a[0].clone();
        for _ in 0..600 {
            step_shard(&mut shard, 1.0 / 60.0, 0.0);
        }
        assert!(shard.still);
        assert!((shard.pos[1] - 0.05).abs() < 1e-9);
    }

    #[test]
    fn mulberry32_as_the_js_has_it() {
        // seeded(1)'s first numbers under Node: 0.6270739405881613, 0.002735721180215478.
        let mut r = Seeded::new(1);
        assert!((r.next() - 0.627_073_940_588_161_3).abs() < 1e-15);
        assert!((r.next() - 0.002_735_721_180_215_478).abs() < 1e-15);
    }
}
