//! The sky dome's shape, ported from OpenMTM2 `src/render/track-scene.js` (`skyGeometry`, `createSky`;
//! MONSTER_EXE_ANALYSIS.md 11c, 0x42bca0): sixteen sides, four rings, each quad 64 texels of the art across (four
//! times round the horizon) and the rows from the art's bottom at the horizon to its top at 67.5 degrees; over that the
//! flat cap in one colour. A unit dome here; the shader scales it by the radius. And the flat sky (`createFlatSky`):
//! MTM1's, or a Terminal Velocity, Fury3 or Hellbender level's ceiling fixed in the world.

use std::f32::consts::PI;

const SIDES: usize = 16;
/// Elevation of each ring: a hair over the horizon, then 22.5, 45 and 67.5 degrees.
const RINGS: [f32; 4] = [0.019634955, PI / 8.0, PI / 4.0, (PI * 3.0) / 8.0];
/// Where each ring reads the art, in pixels of its 256 rows.
const ROWS: [f32; 4] = [254.0, 170.0 + 2.0 / 3.0, 85.0 + 1.0 / 3.0, 2.0];

/// Positions (scene frame, radius 1), uvs (u < 0 marks the cap), and triangle indices.
pub fn dome() -> (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>) {
    let (mut p, mut uv, mut index) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..=SIDES {
        let az = (i as f32 / SIDES as f32) * PI * 2.0;
        for (ring, e) in RINGS.iter().enumerate() {
            p.push([az.sin() * e.cos(), e.sin(), -az.cos() * e.cos()]);
            uv.push([(i * 64) as f32 / 256.0, ROWS[ring] / 256.0]);
        }
    }
    let at = |i: usize, r: usize| (i * RINGS.len() + r) as u32;
    for i in 0..SIDES {
        for r in 0..RINGS.len() - 1 {
            index.extend_from_slice(&[at(i, r), at(i + 1, r), at(i + 1, r + 1), at(i, r), at(i + 1, r + 1), at(i, r + 1)]);
        }
    }
    // The cap: a square of half side 0.5556 at the dome's top (the game fills the hole over the rings with it). Drawn
    // first, as the game and track-scene.js (`cap.renderOrder = 1`, the dome 2) draw it: neither writes depth, so the
    // rings drawn after it cover the square's corners and only the round hole over them shows the cap. Its triangles
    // lead the index list; after the rings, the whole square showed over them.
    let base = p.len() as u32;
    let h = 0.5556;
    for (x, z) in [(-h, -h), (h, -h), (h, h), (-h, h)] {
        p.push([x, 1.0, z]);
        uv.push([-1.0, 0.0]);
    }
    let mut ordered = vec![base, base + 1, base + 2, base, base + 2, base + 3];
    ordered.extend_from_slice(&index);
    (p, uv, ordered)
}

/// MTM1's flat sky: how high over the camera it hangs, the feet one tile of its art spans, and its half width
/// (track-scene.js `FLAT_SKY_HEIGHT_FT`, `FLAT_SKY_TILE_FT`, `FLAT_SKY_HALF_FT`: JSTrackViewer's figures, in feet).
pub const FLAT_SKY_HEIGHT_FT: f32 = 512.0;
pub const FLAT_SKY_TILE_FT: f32 = 2048.0;
pub const FLAT_SKY_HALF_FT: f32 = 16384.0;
/// The flat sky's `ceiling` for one hung over the camera wherever it goes (`-1e9`).
pub const FLAT_SKY_FREE: f32 = -1.0e9;
const FLAT_SKY_SEGMENTS: usize = 32;

/// The flat sky's plane (`PlaneGeometry(FLAT_SKY_HALF_FT * 2, ..., 32, 32).rotateX(PI / 2).translate(0,
/// FLAT_SKY_HEIGHT_FT, 0)`): positions in feet about the camera's column (the shader places it), uvs unused (the shader
/// takes them from the world), triangle indices. Drawn from both sides.
pub fn flat_plane() -> (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>) {
    let n = FLAT_SKY_SEGMENTS;
    let (mut p, mut uv, mut index) = (Vec::new(), Vec::new(), Vec::new());
    for iy in 0..=n {
        // PlaneGeometry's rows run from +y down; turned about x by a quarter they run along +z.
        let y = FLAT_SKY_HALF_FT - (iy as f32 / n as f32) * FLAT_SKY_HALF_FT * 2.0;
        for ix in 0..=n {
            let x = (ix as f32 / n as f32) * FLAT_SKY_HALF_FT * 2.0 - FLAT_SKY_HALF_FT;
            p.push([x, FLAT_SKY_HEIGHT_FT, y]);
            uv.push([ix as f32 / n as f32, 1.0 - iy as f32 / n as f32]);
        }
    }
    let at = |ix: usize, iy: usize| (iy * (n + 1) + ix) as u32;
    for iy in 0..n {
        for ix in 0..n {
            let (a, b, c, d) = (at(ix, iy), at(ix, iy + 1), at(ix + 1, iy + 1), at(ix + 1, iy));
            index.extend_from_slice(&[a, b, d, b, c, d]);
        }
    }
    (p, uv, index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flat_sky_is_a_level_square_of_32_by_32_quads_512_ft_up() {
        let (p, uv, index) = flat_plane();
        assert_eq!(p.len(), 33 * 33);
        assert_eq!(uv.len(), p.len());
        assert_eq!(index.len(), 32 * 32 * 6);
        assert!(p.iter().all(|v| v[1] == FLAT_SKY_HEIGHT_FT && v[0].abs() <= FLAT_SKY_HALF_FT && v[2].abs() <= FLAT_SKY_HALF_FT));
    }
}
