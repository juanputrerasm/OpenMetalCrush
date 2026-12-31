//! The weather and water effect art in `STARTUP.POD` (MONSTER_EXE_ANALYSIS.md 13), each a 64 x 64 indexed image with its
//! own `.ACT`. Ports OpenMTM2 `src/worker/effects-art.js` (`loadEffectsArt`, `loadWaterFrames`), with the two shapes the
//! water takes them in: `cropWaterFrame` (render/water-effects.js) and `iceMosaic` (game/sheets.js).
//!
//! `SNOFLAKS` (a 4 x 4 sheet of snowflakes), `NDROP1-3` (two raindrops each), `SNOW0-3` (grey cloud noise, the ice drawn
//! over water in Snow, one per cell parity), `WAKEBLOB` (a wheel's spray), `SPLATRIP` (a ripple's rings), `SPLAT1-2`
//! (splashes), `RIPPL100-800` (the eight frames of the water surface), `PUFF2_01-12` and `PUFF3_01-12` (the twelve
//! frames of a dust puff, two kinds) and `TREAD` (a tire's tread). Black is background: they are drawn added to the
//! picture, so no alpha is made.

use crate::image::Image;
use crate::pod_set::PodSet;
use openphotex::texture::act::decode_act_palette;
use openphotex::texture::raw::decode_indexed_image;

const SIDE: usize = 64;

/// The water surface's frames (`NAMES.water`).
pub const WATER_FRAMES: [&str; 8] = ["RIPPL100", "RIPPL200", "RIPPL300", "RIPPL400", "RIPPL500", "RIPPL600", "RIPPL700", "RIPPL800"];
/// The ice over the water in Snow (`NAMES.ice`).
pub const ICE_FRAMES: [&str; 4] = ["SNOW0", "SNOW1", "SNOW2", "SNOW3"];

/// One of these 64 x 64 images, `ART\<stem>.RAW` with its own `.ACT` (`loadEffectImage`), or `None` when missing.
pub fn load_effect_image(vfs: &PodSet, stem: &str) -> Option<Image> {
    let raw = vfs.read(&format!("ART\\{stem}.RAW")).ok().flatten()?;
    let act = vfs.read(&format!("ART\\{stem}.ACT")).ok().flatten()?;
    if raw.len() < SIDE * SIDE {
        return None;
    }
    let palette = decode_act_palette(&act)?;
    let img = decode_indexed_image(&raw, &palette, SIDE, SIDE, false).ok()?;
    Some(Image { width: img.width, height: img.height, rgba: img.rgba })
}

/// The effect art of `NAMES` (`loadEffectsArt`); a missing file is `None`.
#[derive(Debug, Clone, Default)]
pub struct EffectsArt {
    pub flakes: Option<Image>,
    pub drops: Vec<Option<Image>>,
    pub ice: Vec<Option<Image>>,
    pub blob: Option<Image>,
    pub ripple: Option<Image>,
    pub splash: Vec<Option<Image>>,
    pub puff2: Vec<Option<Image>>,
    pub puff3: Vec<Option<Image>>,
    pub tread: Option<Image>,
    pub water: Vec<Option<Image>>,
}

pub fn load_effects_art(vfs: &PodSet) -> EffectsArt {
    let all = |stems: &[String]| stems.iter().map(|s| load_effect_image(vfs, s)).collect::<Vec<_>>();
    let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let puffs = |kind: u32| (1..=12).map(|i| format!("PUFF{kind}_{i:02}")).collect::<Vec<_>>();
    EffectsArt {
        flakes: load_effect_image(vfs, "SNOFLAKS"),
        drops: all(&names(&["NDROP1", "NDROP2", "NDROP3"])),
        ice: all(&names(&ICE_FRAMES)),
        blob: load_effect_image(vfs, "WAKEBLOB"),
        ripple: load_effect_image(vfs, "SPLATRIP"),
        splash: all(&names(&["SPLAT1", "SPLAT2"])),
        puff2: all(&puffs(2)),
        puff3: all(&puffs(3)),
        tread: load_effect_image(vfs, "TREAD"),
        water: all(&names(&WATER_FRAMES)),
    }
}

/// The water surface's eight `RIPPL` frames alone (`loadWaterFrames`), `None` where one is missing.
pub fn load_water_frames(vfs: &PodSet) -> Vec<Option<Image>> {
    WATER_FRAMES.iter().map(|s| load_effect_image(vfs, s)).collect()
}

/// The game's water art for a level with water (render/water-effects.js `createWaterSurface`, `createWaterEffects`):
/// the eight frames cropped, or none where one is missing, and the ice's mosaic where all four images are there.
pub fn water_art(vfs: &PodSet) -> crate::render_data::WaterArt {
    let frames: Option<Vec<Image>> = load_water_frames(vfs).into_iter().collect();
    let ice: Option<Vec<Image>> = ICE_FRAMES.iter().map(|s| load_effect_image(vfs, s)).collect();
    crate::render_data::WaterArt {
        frames: frames.map(|f| f.iter().map(crop_water_frame).collect()).unwrap_or_default(),
        ice: ice.map(|i| ice_mosaic(&i)),
        blob: load_effect_image(vfs, "WAKEBLOB"),
        ripple: load_effect_image(vfs, "SPLATRIP"),
    }
}

/// Two texels cropped from every edge of a 64 x 64 image, as the game's cell UVs (8 to 248 of 256) do
/// (render/water-effects.js `cropWaterFrame`).
pub fn crop_water_frame(image: &Image) -> Image {
    let side = image.width - 4;
    let mut out = vec![0u8; side * side * 4];
    for y in 0..side {
        let from = ((y + 2) * image.width + 2) * 4;
        out[y * side * 4..(y + 1) * side * 4].copy_from_slice(&image.rgba[from..from + side * 4]);
    }
    Image { width: side, height: side, rgba: out }
}

/// The four ice images as one 2 x 2 mosaic, image `cx + cz * 2` at cell (cx, cz) (game/sheets.js `iceMosaic`).
pub fn ice_mosaic(ice: &[Image]) -> Image {
    let n = ice[0].width;
    let mut rgba = vec![0u8; n * 2 * n * 2 * 4];
    for cz in 0..2 {
        for cx in 0..2 {
            let image = &ice[cx + cz * 2];
            for y in 0..n {
                let src = y * n * 4;
                let dst = ((cz * n + y) * n * 2 + cx * n) * 4;
                rgba[dst..dst + n * 4].copy_from_slice(&image.rgba[src..src + n * 4]);
            }
        }
    }
    Image { width: n * 2, height: n * 2, rgba }
}

/// The texture MTM2 mirrors on a truck's body with "MTM2 Classic truck reflections" (OpenMTM2 `src/worker/env-map.js`
/// `truckEnvMap`): `ART\CLOUDENV.RAW`, 256 x 256, in its own palette; in Rain, Dusk and Night each index i becomes one of
/// the sixteen sky colours, entries 192 + (i >> 4) of that weather's sky `.ACT`. `None` without a CLOUDENV.
pub fn truck_env_map(vfs: &PodSet, weather: i32) -> Option<Image> {
    const ENV: usize = 256;
    let raw = vfs.read("ART\\CLOUDENV.RAW").ok().flatten()?;
    if raw.len() != ENV * ENV {
        return None;
    }
    let sky = match if omc_rules::weather::plain_weather(weather) == 4 { 4 } else { omc_rules::weather::dark_of(weather) } {
        4 => Some("CCLOUDS"),
        6 => Some("DUSKSKY"),
        7 => Some("NITESKY"),
        _ => None,
    };
    let sky_palette = sky.and_then(|s| vfs.read(&format!("ART\\{s}.ACT")).ok().flatten()).and_then(|a| decode_act_palette(&a));
    if let Some(p) = sky_palette.filter(|p| p.len() >= 208 * 3) {
        let mut rgba = vec![255u8; ENV * ENV * 4];
        for (i, &index) in raw.iter().enumerate() {
            let at = (192 + (index >> 4) as usize) * 3;
            rgba[i * 4..i * 4 + 3].copy_from_slice(&p[at..at + 3]);
        }
        return Some(Image { width: ENV, height: ENV, rgba });
    }
    let palette = decode_act_palette(&vfs.read("ART\\CLOUDENV.ACT").ok().flatten()?)?;
    let img = decode_indexed_image(&raw, &palette, ENV, ENV, false).ok()?;
    Some(Image { width: img.width, height: img.height, rgba: img.rgba })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(w: usize, f: impl Fn(usize, usize) -> u8) -> Image {
        let mut rgba = vec![0u8; w * w * 4];
        for y in 0..w {
            for x in 0..w {
                rgba[(y * w + x) * 4] = f(x, y);
                rgba[(y * w + x) * 4 + 3] = 255;
            }
        }
        Image { width: w, height: w, rgba }
    }

    #[test]
    fn a_water_frame_loses_two_texels_from_every_edge() {
        let frame = crop_water_frame(&image(64, |x, y| (x + y * 3) as u8));
        assert_eq!((frame.width, frame.height), (60, 60));
        assert_eq!(frame.rgba[0], (2 + 2 * 3) as u8);
        assert_eq!(frame.rgba[(59 * 60 + 59) * 4], (61 + 61 * 3) as u8);
    }

    #[test]
    fn the_ice_is_four_images_one_a_cell_parity() {
        let ice: Vec<Image> = (0..4).map(|k| image(2, move |_, _| k as u8 * 10)).collect();
        let m = ice_mosaic(&ice);
        assert_eq!((m.width, m.height), (4, 4));
        let at = |x: usize, y: usize| m.rgba[(y * 4 + x) * 4];
        assert_eq!([at(0, 0), at(3, 0), at(0, 3), at(3, 3)], [0, 10, 20, 30]);
    }
}
