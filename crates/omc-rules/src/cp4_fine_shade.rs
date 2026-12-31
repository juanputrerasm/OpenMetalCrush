//! Community Patch 4's light on a Spline or Full Map track's 8 ft grid (docs/CP4_EXE_ANALYSIS.md 1.8; beta 0.53 hotfix
//! 4). Ports OpenMTM2 `src/game/cp4-fine-shade.js`. The .LTE lights only the 32 ft corners, so the engine builds a light
//! for each of the 1024 x 1024 fine points at load:
//!
//! 1. At each 32 ft corner, how far the .LTE's light is from the engine's own sun light (a Lambert over the corner's
//!    32 ft normal) is kept: what the .LTE adds of shadow and shade.
//! 2. At each fine point, the sun light over the fine grid's own 8 ft normal, plus that difference between the four
//!    corners around it, bilinearly, from 0 to 255.
//!
//! The sun and its ambient floor are the level's (.LVL line 18, the sun vector, and the value after it), as the weather
//! leaves them: Dusk halves the sun with an ambient of 0x8000, Night quarters it with 0x4000, Pitch Black takes an
//! eighth with none. All of it is the engine's integer arithmetic.

pub const FINE_SIDE: usize = 1024;
const COARSE: usize = 256;

/// The sun (16.16, the light's travel) and the ambient floor (0..0xffff) the ground is lit with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroundLight {
    pub sun: [i64; 3],
    pub ambient: i64,
}

/// The ground's light in `weather` (`cp4GroundLight`).
pub fn cp4_ground_light(weather: i32, sun_vector: Option<[f64; 3]>, ambient: Option<f64>) -> GroundLight {
    let [x, y, z] = sun_vector.unwrap_or([0.0; 3]);
    let (mut amb, mut div) = (ambient.unwrap_or(0.0), 1.0);
    match crate::weather::dark_of(weather) {
        6 => (div, amb) = (2.0, 0x8000 as f64),
        7 => (div, amb) = (4.0, 0x4000 as f64),
        8 => (div, amb) = (8.0, 0.0),
        _ => {}
    }
    // `amb | 0`: to a 32-bit integer.
    let amb = if amb.is_finite() { amb.trunc() as i64 as i32 as i64 } else { 0 };
    GroundLight { sun: [(x / div).trunc() as i64, (y / div).trunc() as i64, (z / div).trunc() as i64], ambient: amb.clamp(0, 0xffff) }
}

/// The engine's fixed-point product (a 64-bit product shifted down 16).
fn mul16(a: i64, b: i64) -> i64 {
    (a * b).div_euclid(65536)
}

/// A normal scaled to 65535, each part truncated.
fn unit(x: i64, y: i64, z: i64) -> [i64; 3] {
    let (fx, fy, fz) = (x as f64, y as f64, z as f64);
    let len = (fx * fx + fy * fy + fz * fz).sqrt();
    if len == 0.0 {
        return [0; 3];
    }
    [((fx / len) * 65535.0).trunc() as i64, ((fy / len) * 65535.0).trunc() as i64, ((fz / len) * 65535.0).trunc() as i64]
}

/// The engine's light on a unit normal, 0..255: the ambient floor plus the rest by the sun's cosine (`cp4LambertByte`).
pub fn cp4_lambert_byte(light: &GroundLight, n: [i64; 3]) -> i64 {
    let [sx, sy, sz] = light.sun;
    let d = (-(mul16(sx, n[0]) + mul16(sy, n[1]) + mul16(sz, n[2]))).clamp(0, 0xffff);
    let v = (mul16(0xffff - light.ambient, d) + light.ambient).clamp(0, 0xffff);
    v >> 8
}

/// The fine grid's light, 1024 x 1024 bytes as 0..255 (rows along z), or None (`cp4FineShade`). `fine_ft` the 8 ft
/// heights in feet (the engine's 1/64 ft steps), `lte` the level's .LTE (7 bytes a corner, the light first).
pub fn cp4_fine_shade(fine_ft: &[f32], lte: Option<&[u8]>, light: &GroundLight) -> Option<Vec<f32>> {
    if fine_ft.len() != FINE_SIDE * FINE_SIDE {
        return None;
    }
    // Math.round on the height in 1/64 ft.
    let f = |r: i64, c: i64| ((fine_ft[((r & 1023) as usize) * FINE_SIDE + (c & 1023) as usize] as f64 * 64.0) + 0.5).floor() as i64;
    // The 32 ft corners are the fine grid's every fourth point.
    let h = |r: i64, c: i64| f((r & 255) * 4, (c & 255) * 4);
    let lte = lte.filter(|l| l.len() >= COARSE * COARSE * 7);
    // Math.trunc of an integer division.
    let tdiv = |a: i64, b: i64| a / b;
    let mut rest = vec![0i64; COARSE * COARSE];
    for r in 0..COARSE as i64 {
        for c in 0..COARSE as i64 {
            let nx = tdiv(tdiv(h(r, c + 1) - h(r, c - 1), 2) * -4, 256);
            let nz = tdiv(tdiv(h(r + 1, c) - h(r - 1, c), 2) * -4, 256);
            let own = cp4_lambert_byte(light, unit(nx, 32, nz));
            let k = r as usize * COARSE + c as usize;
            // Int16Array.
            rest[k] = ((lte.map_or(own, |l| l[k * 7] as i64) - own) as i16) as i64;
        }
    }
    let mut out = vec![0f32; FINE_SIDE * FINE_SIDE];
    for r in 0..FINE_SIDE {
        let (r0, r1, fz) = ((r >> 2) * COARSE, (((r >> 2) + 1) & 255) * COARSE, (r & 3) as i64);
        for c in 0..FINE_SIDE {
            let (c0, c1, fx) = (c >> 2, ((c >> 2) + 1) & 255, (c & 3) as i64);
            let sum = ((4 - fx) * rest[r0 + c0] + fx * rest[r0 + c1]) * (4 - fz) + ((4 - fx) * rest[r1 + c0] + fx * rest[r1 + c1]) * fz;
            let between = if sum < 0 { -((8 - sum) / 16) } else { (sum + 8) >> 4 };
            let (ri, ci) = (r as i64, c as i64);
            let lit = cp4_lambert_byte(light, unit((f(ri, ci - 1) - f(ri, ci + 1)) * 4, 0x1000, (f(ri - 1, ci) - f(ri + 1, ci)) * 4));
            out[r * FINE_SIDE + c] = (between + lit).clamp(0, 255) as f32;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    //! tests/cp4-fine-shade.test.mjs (the rule cases; the render ones check JS text).
    use super::*;

    const UP: [i64; 3] = [0, 65535, 0];

    #[test]
    fn the_ground_light_the_levels_sun_and_ambient_dusk_night_and_pitch_black() {
        let sun = Some([35771.0, -33876.0, -31057.0]);
        assert_eq!(cp4_ground_light(0, sun, Some(28111.0)), GroundLight { sun: [35771, -33876, -31057], ambient: 28111 });
        assert_eq!(cp4_ground_light(6, sun, Some(28111.0)), GroundLight { sun: [17885, -16938, -15528], ambient: 0x8000 });
        assert_eq!(cp4_ground_light(7, sun, Some(28111.0)), GroundLight { sun: [8942, -8469, -7764], ambient: 0x4000 });
        assert_eq!(cp4_ground_light(8, sun, Some(28111.0)), GroundLight { sun: [4471, -4234, -3882], ambient: 0 });
        assert_eq!(cp4_lambert_byte(&GroundLight { sun: [0, -65536, 0], ambient: 0 }, UP), 255);
        assert_eq!(cp4_lambert_byte(&GroundLight { sun: [0, 65536, 0], ambient: 0x8000 }, UP), 128);
    }

    #[test]
    fn fine_shading_flat_ground_the_lte_between_its_corners_a_slope_by_its_own_normal() {
        let light = GroundLight { sun: [0, -46341, 46341], ambient: 0x4000 };
        let flat = vec![100f32; FINE_SIDE * FINE_SIDE];
        let own = cp4_lambert_byte(&light, UP) as f32;
        assert!(cp4_fine_shade(&flat, None, &light).unwrap().iter().all(|&v| v == own));
        let lte: Vec<u8> = (0..256 * 256 * 7).map(|i| if i % 7 == 0 { if (i / 7) % 2 == 1 { 200 } else { 100 } } else { 0 }).collect();
        let lit = cp4_fine_shade(&flat, Some(&lte), &light).unwrap();
        assert_eq!(lit[0], 100.0);
        assert_eq!(lit[4], 200.0);
        assert_eq!(lit[2], 150.0);
        let ramp: Vec<f32> = (0..FINE_SIDE * FINE_SIDE).map(|i| ((i / FINE_SIDE) % 64) as f32).collect();
        assert!(cp4_fine_shade(&ramp, None, &light).unwrap()[10 * FINE_SIDE + 10] > own);
        assert!(cp4_fine_shade(&[0.0; 16], None, &light).is_none());
    }
}
