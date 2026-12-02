//! Ports `src/mtm/level-palette.ts`: the MTM2 level palette, ART\<track>.ACT, and its RGB555 lookup,
//! FOG\<track>.MAP.
//!
//! These matter more than "HD track" suggests. HD registration (a PNG drawn at its own colour depth) is a
//! DX11/Vulkan path; the software and DX9 renderers read the same PNG but quantise it into this palette on the
//! way in, so a palette that does not describe the track's art leaves the track posterised for most players.

use crate::texture::encode::{colour_cube, median_cut_palette, ColourHistogram};

/// The indices reserved below the authored band, byte for byte as stock levels write them: the Windows system
/// colours.
const SYSTEM_LOW: [u8; 30] = [
    0, 0, 0, 128, 0, 0, 0, 128, 0, 128, 128, 0, 0, 0, 128, 128, 0, 128, 0, 128, 128, 192, 192, 192, 192, 220, 192,
    166, 202, 240,
];
/// The system/UI band from 230 up.
const SYSTEM_HIGH: [u8; 78] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 251, 240, 160, 160, 164, 128, 128, 128, 255, 0, 0, 0, 255, 0, 255, 255, 0,
    0, 0, 255, 255, 0, 255, 0, 255, 255, 255, 255, 255,
];

/// 229 is white and is not available to author. STARTUP.POD's FOG\VGA.LTE is a 32-level shade table whose top
/// row maps every index to 229, and every stock level's 229 is white or near it (TPARK 252,252,252; BAJA
/// 255,255,255). Letting a median cut have it hands the brightest shade row whatever colour the track used most.
pub const MTM2_PALETTE_WHITE_INDEX: usize = 229;
/// The first index a level authors.
pub const MTM2_PALETTE_FIRST_AUTHORED: usize = 10;
/// How many it authors: 10..228.
pub const MTM2_PALETTE_AUTHORED_COUNT: usize = MTM2_PALETTE_WHITE_INDEX - MTM2_PALETTE_FIRST_AUTHORED;
/// The first index of the system/UI band.
const SYSTEM_HIGH_FIRST: usize = 230;

/// An MTM2 level palette: the system bands, the authored band median-cut from `histogram` (see
/// `sample_for_palette`), and white at 229. Without a histogram (or an empty one) the authored band is a colour
/// cube. `mtm2LevelPalette`.
pub fn mtm2_level_palette(histogram: Option<&ColourHistogram>) -> Vec<u8> {
    let mut act = vec![0u8; 768];
    act[..SYSTEM_LOW.len()].copy_from_slice(&SYSTEM_LOW);
    act[SYSTEM_HIGH_FIRST * 3..SYSTEM_HIGH_FIRST * 3 + SYSTEM_HIGH.len()].copy_from_slice(&SYSTEM_HIGH);
    let authored = match histogram {
        Some(h) if !h.is_empty() => median_cut_palette(h, MTM2_PALETTE_AUTHORED_COUNT),
        _ => colour_cube(),
    };
    for i in 0..MTM2_PALETTE_AUTHORED_COUNT {
        let colour = authored.get(i).or(authored.last()).copied().unwrap_or([0, 0, 0]);
        let o = (MTM2_PALETTE_FIRST_AUTHORED + i) * 3;
        act[o..o + 3].copy_from_slice(&colour);
    }
    let o = MTM2_PALETTE_WHITE_INDEX * 3;
    act[o..o + 3].copy_from_slice(&[252, 252, 252]);
    act
}

/// FOG\<track>.MAP: MTM2's RGB555-to-palette lookup for its indexed-art loader, 32,768 bytes indexed
/// `r5 * 1024 + g5 * 32 + b5`. Each entry is the nearest colour in the authored band and white (10..229), sampled
/// at the centre of its RGB555 cell, the last of equal ones winning; the system bands are never targets.
/// `buildFogMap`.
///
/// Byte zero is a palette selector an editor may scribble on, not an RGB555 entry. Every stock map stores 0
/// there and Traxx forces 0 back on save. A palette entry past the end of a short `palette` is never chosen (the
/// TypeScript's NaN distance never compares).
pub fn build_fog_map(palette: &[u8]) -> Vec<u8> {
    let targets: Vec<(usize, [i32; 3])> = (MTM2_PALETTE_FIRST_AUTHORED..=MTM2_PALETTE_WHITE_INDEX)
        .filter_map(|index| {
            let c = palette.get(index * 3..index * 3 + 3)?;
            Some((index, [c[0] as i32, c[1] as i32, c[2] as i32]))
        })
        .collect();
    let mut map = Vec::with_capacity(32 * 32 * 32);
    for r5 in 0..32 {
        for g5 in 0..32 {
            for b5 in 0..32 {
                let (r, g, b) = (r5 * 8 + 3, g5 * 8 + 3, b5 * 8 + 3);
                let (mut best, mut distance) = (MTM2_PALETTE_FIRST_AUTHORED, i32::MAX);
                for &(index, p) in &targets {
                    let (dr, dg, db) = (p[0] - r, p[1] - g, p[2] - b);
                    let candidate = dr * dr + dg * dg + db * db;
                    if candidate <= distance {
                        distance = candidate;
                        best = index;
                    }
                }
                map.push(best as u8);
            }
        }
    }
    map[0] = 0;
    map
}
