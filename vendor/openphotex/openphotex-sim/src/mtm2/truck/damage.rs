//! Port of `src/sim/mtm2/truck/damage.ts`: crash damage (OpenMTM2 docs/MONSTER_EXE_ANALYSIS.md section 10,
//! core/TruckDmg.c).
//!
//! The 12 zones are the truck's 12 hull points. Each frame a hull point is in contact, the zone gets the truck's last
//! impact force: its level (0 to 3, two bits of the damage code, only ever rising) follows the force, and the body's
//! vertices near the point are pushed along the zone's direction, a little more at every level, every time. The model
//! is in 1/256 ft units; the functions here work in feet.

use crate::mtm2::math::js_round;
use std::collections::HashMap;

pub const DAMAGE_ZONES: usize = 12;
/// The impact forces (lb) that end level 1 and level 2; above the second is level 3.
pub const DAMAGE_LEVEL_1_FORCE: f64 = 10000.0;
pub const DAMAGE_LEVEL_2_FORCE: f64 = 30000.0;
/// Model units per foot, as the BIN stores vertices.
pub const MODEL_UNITS_PER_FT: f64 = 256.0;

/// The push radius of zones 1 to 12 in model units (index 0 is unused): 512 for 1 to 4, 384 for 5 to 12.
pub const ZONE_RADIUS_UNITS: [f64; 13] =
    [0.0, 512.0, 512.0, 512.0, 512.0, 384.0, 384.0, 384.0, 384.0, 384.0, 384.0, 384.0, 384.0];

/// The direction a zone pushes, three signs in body axes (x right, y up, z forward), zones 1 to 12 (index 0 unused).
pub const ZONE_PUSH: [[f64; 3]; 13] = [
    [0.0, 0.0, 0.0], [1.0, 1.0, -1.0], [-1.0, 1.0, -1.0], [1.0, -1.0, -1.0], [-1.0, -1.0, -1.0], [1.0, -1.0, -1.0],
    [-1.0, -1.0, -1.0], [1.0, -1.0, 1.0], [-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [-1.0, -1.0, 1.0], [1.0, 1.0, 1.0],
    [-1.0, 1.0, 1.0],
];

/// The damage level a force gives: 0 for none, 1 up to 10000, 2 up to 30000, 3 above.
pub fn damage_level_for_force(force: f64) -> u32 {
    if force > DAMAGE_LEVEL_2_FORCE {
        return 3;
    }
    if force > DAMAGE_LEVEL_1_FORCE {
        return 2;
    }
    if force > 0.0 { 1 } else { 0 }
}

/// Zone `zone` (1 to 12)'s level in a damage code.
pub fn zone_level(code: u32, zone: u32) -> u32 {
    code.wrapping_shr(zone * 2) & 3
}

/// Whether any zone is damaged (the hull sound changes).
pub fn is_damaged(code: u32) -> bool {
    code != 0
}

/// A zone hit's result: the new code, the level the force gives, and whether the zone's level rose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZoneHit {
    pub code: u32,
    pub level: u32,
    pub raised: bool,
}

/// The new damage code after `force` hits `zone` (1 to 12); a zone only gets worse.
pub fn record_zone_hit(code: u32, zone: u32, force: f64) -> ZoneHit {
    let level = damage_level_for_force(force);
    let raised = zone_level(code, zone) < level;
    let next = if raised { (code & !3u32.wrapping_shl(zone * 2)) | level.wrapping_shl(zone * 2) } else { code };
    ZoneHit { code: next, level, raised }
}

/// How far one vertex moves in one push, in model units: `((level + 1) * 0xfffe + rand) * 16 >> 16` with `rand` 0 to
/// 32767 (`random` in [0, 1)), which is 16 to 24 at level 0 and 64 to 72 at level 3.
pub fn dent_units(level: u32, random: f64) -> f64 {
    ((((level as f64 + 1.0) * 65534.0 + (random * 32768.0).floor()) * 16.0) / 65536.0).floor()
}

/// A zone's push radius in feet and direction in body axes.
pub fn zone_dent(zone: usize) -> (f64, [f64; 3]) {
    (
        ZONE_RADIUS_UNITS.get(zone).copied().unwrap_or(0.0) / MODEL_UNITS_PER_FT,
        ZONE_PUSH.get(zone).copied().unwrap_or([0.0; 3]),
    )
}

/// A float a vertex array holds: f32 (a model's) or f64.
pub trait DentFloat: Copy {
    fn to_f64(self) -> f64;
    fn from_f64(v: f64) -> Self;
}
impl DentFloat for f32 {
    fn to_f64(self) -> f64 {
        self as f64
    }
    fn from_f64(v: f64) -> Self {
        v as f32
    }
}
impl DentFloat for f64 {
    fn to_f64(self) -> f64 {
        self
    }
    fn from_f64(v: f64) -> Self {
        v
    }
}

/// Push the vertices of `positions` (x, y, z in feet, flat, in place) that are within `radius_ft` of `center` by
/// `direction` times the level's dent, each vertex drawing its own amount from `random`. Vertices that share a
/// position (a mesh repeats them per face) get the same amount so a model stays welded. `center` and `direction` are
/// in the same axes as `positions`. Returns how many vertices moved.
pub fn dent_vertices<F: DentFloat>(
    positions: &mut [F], center: &[f64; 3], direction: &[f64; 3], radius_ft: f64, level: u32,
    random: &mut dyn FnMut() -> f64,
) -> usize {
    let limit = radius_ft * radius_ft;
    let mut amounts: HashMap<[i64; 3], f64> = HashMap::new();
    let mut moved = 0;
    let mut i = 0;
    while i + 2 < positions.len() {
        let (x, y, z) = (positions[i].to_f64(), positions[i + 1].to_f64(), positions[i + 2].to_f64());
        let (dx, dy, dz) = (x - center[0], y - center[1], z - center[2]);
        if dx * dx + dy * dy + dz * dz >= limit {
            i += 3;
            continue;
        }
        let key = [js_round(x * 1e4) as i64, js_round(y * 1e4) as i64, js_round(z * 1e4) as i64];
        let amount = *amounts.entry(key).or_insert_with(|| dent_units(level, random()) / MODEL_UNITS_PER_FT);
        positions[i] = F::from_f64(x + direction[0] * amount);
        positions[i + 1] = F::from_f64(y + direction[1] * amount);
        positions[i + 2] = F::from_f64(z + direction[2] * amount);
        moved += 1;
        i += 3;
    }
    moved
}
