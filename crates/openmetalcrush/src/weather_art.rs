//! What the renderer's weather draws with, read from the install and the race (`omc_render::atmosphere::WeatherScene`):
//! the sun's lens flare (OpenMTM2 `src/worker/asset-worker.js` `flare`: `DATA\SUN.TXT` and its `ART\*.RAW`), the
//! game's rain and snow sprites (`src/worker/effects-art.js`: `NDROP1-3` joined in halves, `src/game/sheets.js`
//! `joinSheets`, and `SNOFLAKS`), and the fog's floor (`src/render/scenery.js`: `buildFogFloor` over the drawn ground
//! and the course, with "Volumetric weather" on and a world of 8192 ft).

use omc_assets::pod_set::PodSet;
use omc_render::atmosphere::{CoverMap, Sheet, WeatherScene};
use omc_render::sun_flare::{FlareArt, FlareImage, FlareLayer};
use openphotex::texture::act::decode_act_palette;
use openphotex::texture::raw::{decode_raw_texture, DecodeRawTextureOptions};

/// A texture `ART\<name>.RAW` through its own `.ACT`, MOON keyed on black (the asset worker's `flare`).
fn art(vfs: &PodSet, name: &str) -> Option<FlareImage> {
    let raw = vfs.read(&format!("ART\\{name}.RAW")).ok().flatten()?;
    let act = vfs.read(&format!("ART\\{name}.ACT")).ok().flatten()?;
    let palette = decode_act_palette(&act)?;
    let image = decode_raw_texture(&raw, &palette, DecodeRawTextureOptions { cutout: name == "MOON", ..Default::default() }).ok()?;
    Some(FlareImage { width: image.width as u32, height: image.height as u32, rgba: image.rgba })
}

/// The sun's lens flare, or None when the install lacks `DATA\SUN.TXT`.
pub fn flare_art(vfs: &PodSet) -> Option<FlareArt> {
    let text = vfs.read("DATA\\SUN.TXT").ok().flatten()?;
    let sun = openphotex::mtm::sun::parse_mtm_sun(&text);
    let key = |t: &str| {
        let upper = t.to_uppercase();
        upper.strip_suffix(".RAW").unwrap_or(&upper).to_string()
    };
    let mut names: Vec<String> = sun.layers.iter().map(|l| key(&l.texture)).collect();
    names.extend(["SUN02".to_string(), "MOON".to_string()]);
    names.sort();
    names.dedup();
    let textures = names.into_iter().filter_map(|n| art(vfs, &n).map(|i| (n, i))).collect();
    Some(FlareArt {
        master_radius: sun.master_radius as f32,
        layers: sun.layers.iter().map(|l| FlareLayer { texture: key(&l.texture), axis: l.axis_position as f32, radius: l.radius as f32, tex: l.tex.map(|v| v as f32) }).collect(),
        rays: sun.rays.iter().map(|r| [r[0] as f32, r[1] as f32]).collect(),
        textures,
    })
}

/// Sheets of the game's effect art (`joinSheets`): `images` side by side, each in two halves where `halves`.
fn join_sheets(images: &[omc_assets::image::Image], halves: bool) -> Option<Sheet> {
    let first = images.first()?;
    let pieces: Vec<(&omc_assets::image::Image, Option<usize>)> = if halves { images.iter().flat_map(|i| [(i, Some(0)), (i, Some(1))]).collect() } else { images.iter().map(|i| (i, None)).collect() };
    let cell = if halves { first.width / 2 } else { first.width };
    let height = first.height;
    let mut rgba = vec![0u8; cell * pieces.len() * height * 4];
    for (n, (image, half)) in pieces.iter().enumerate() {
        for y in 0..height {
            for x in 0..cell {
                let src = (y * image.width + x + half.map(|h| h * cell).unwrap_or(0)) * 4;
                let dst = (y * cell * pieces.len() + n * cell + x) * 4;
                if let Some(px) = image.rgba.get(src..src + 4) {
                    rgba[dst..dst + 4].copy_from_slice(px);
                }
            }
        }
    }
    Some(Sheet { width: (cell * pieces.len()) as u32, height: height as u32, rgba, cells: [pieces.len() as u32, 1] })
}

/// The drawn ground's heights and what stands over them where the build made them (render/ground-textures.js
/// `createGroundTexture`: against the water's level), for the rain and the snow to stop at.
fn ground_map(render: &omc_assets::render_data::RenderData) -> Option<omc_render::atmosphere::GroundMap> {
    let heights = render.ground_maps.ground.clone()?;
    let side = omc_rules::ground_maps::GROUND_MAP_SIDE;
    Some(omc_render::atmosphere::GroundMap {
        side: side as u32,
        heights,
        reference_ft: render.water_level_ft.unwrap_or(0.0) as f32,
    })
}

/// The coarse cover map the precipitation stops at, from the track build (`render.ground_maps.cover`).
fn cover_map(render: &omc_assets::render_data::RenderData) -> Option<CoverMap> {
    let c = render.ground_maps.cover.as_ref().filter(|c| c.side > 0 && c.top.len() == c.side * c.side)?;
    Some(CoverMap { side: c.side as u32, top: c.top.clone(), reference_ft: render.water_level_ft.unwrap_or(0.0) as f32 })
}

/// The weather's art for a race: the flare in the enhanced look, the game's rain and snow sprites, the ground map.
pub fn weather_art(vfs: &PodSet, render: &omc_assets::render_data::RenderData, enhanced: bool) -> WeatherScene {
    let drops: Option<Vec<omc_assets::image::Image>> = ["NDROP1", "NDROP2", "NDROP3"].iter().map(|s| omc_assets::effects_art::load_effect_image(vfs, s)).collect();
    let flakes = omc_assets::effects_art::load_effect_image(vfs, "SNOFLAKS").map(|i| Sheet { width: i.width as u32, height: i.height as u32, rgba: i.rgba, cells: [4, 4] });
    WeatherScene { drops: drops.and_then(|d| join_sheets(&d, true)), flakes, flare: if enhanced { flare_art(vfs) } else { None }, ground_map: ground_map(render), cover: cover_map(render), fog_floor: None, backdrops: false }
}

/// The fog's floor (omc-rules `fog_floor`) over `ground` (game feet) along the course's straights; None where the world
/// is not 8192 ft (scenery.js).
pub fn fog_floor(ground: &dyn Fn(f64, f64) -> f64, straights: &[omc_rules::cameras::Straight], world_ft: f64) -> Option<Vec<f32>> {
    if (world_ft - 8192.0).abs() > 0.5 {
        return None;
    }
    let segments: Vec<omc_rules::fog_floor::Segment> = straights.iter().map(|s| omc_rules::fog_floor::Segment { start_ft: s.start_ft, end_ft: s.end_ft }).collect();
    Some(omc_rules::fog_floor::build_fog_floor(ground, &segments).data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_raindrops_are_six_half_cells_side_by_side() {
        let img = |v: u8| omc_assets::image::Image { width: 4, height: 2, rgba: (0..32).map(|i| v + (i / 4) as u8).collect() };
        let s = join_sheets(&[img(0), img(100)], true).unwrap();
        assert_eq!((s.width, s.height, s.cells), (8, 2, [4, 1]));
        // Row 0: image 0's left half, its right half, image 1's left half, its right half.
        let px = |x: usize, y: usize| s.rgba[(y * 8 + x) * 4];
        assert_eq!([px(0, 0), px(2, 0), px(4, 0), px(6, 0)], [0, 2, 100, 102]);
        assert_eq!(px(0, 1), 4);
    }
}
