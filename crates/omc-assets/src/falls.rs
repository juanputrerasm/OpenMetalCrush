//! Community Patch 4 beta 0.53's waterfalls as the track build hands them on (OpenMTM2 `src/worker/level-load.js`
//! `readLevelFalls`, `src/worker/cp4-falls.js` `fallHeights`, `buildFalls`, `fallReadNotices`, `fallBuildNotices`;
//! docs/CP4_EXE_ANALYSIS.md 12 and 16): `WORLD\<stem>.WFL` read by the engine's parser (OpenPhotex `read_fall_file`),
//! only from the archive that holds the level's .LVL, and each fall's sheet built by OpenPhotex `build_fall_meshes` on
//! the track's terrain as the engine holds it and its water. Falls never touch the simulation.

use crate::level::Level;
use omc_rules::strings::{Notice, NoticeArg};
use crate::pod_set::PodSet;
use openphotex::mtm::heights::Mtm2TerrainMode;
use openphotex_sim::cp4::falls::{build_fall_meshes, fall_ground, fall_height_range, fall_water, read_fall_file, FallBuildOptions, FallFile, FallHeights, FallLake, FallLakes, FallMeshes, FallSamples};

/// A level name's stem as the waterfall loader takes it: up to the first '.', at most 63 characters (`fallStem`).
pub fn fall_stem(name: &str) -> String {
    let title = openphotex::pod::pod_path_title(name);
    title.split('.').next().unwrap_or("").chars().take(63).collect()
}

/// `WORLD\<stem>.WFL` by the stems in order, read only when it is in the level's archive (`level_mount`); its size and
/// what the parser read (`readLevelFalls`). A version 2 file on a track that is not version 6 "needs a newer build".
pub fn read_level_falls(vfs: &PodSet, stems: &[String], level_mount: Option<&str>, cells: usize, v6: bool) -> Option<(usize, FallFile)> {
    for stem in stems.iter().filter(|s| !s.is_empty()) {
        let path = format!("WORLD\\{stem}.WFL");
        let Some(hit) = vfs.find(&path) else { continue };
        if level_mount.is_some_and(|m| m != hit.mount.name) {
            return None;
        }
        let bytes = hit.mount.source.read(hit.entry).ok()?;
        let mut file = read_fall_file(&bytes, Some(if v6 { cells } else { 256 }));
        if !v6 && file.major == 2 {
            file.status = 4;
            file.falls.clear();
        }
        return Some((bytes.len(), file));
    }
    None
}

/// The messages the loader shows when the file itself fails (`fallReadNotices`).
pub fn fall_read_notices(size: usize, file: &FallFile) -> Vec<Notice> {
    if size == 0 {
        return vec![Notice::plain("This track's waterfalls file could not be read.")];
    }
    match file.status {
        0 => Vec::new(),
        4 => vec![Notice::plain("This track's waterfalls need a newer build.")],
        s => {
            let why = match s {
                1 => "empty file",
                2 => "not a waterfall file (bad magic)",
                3 => "file truncated (header)",
                5 => "bad header size or chunk directory runs past the end",
                6 => "authored for a different terrain size",
                _ => "no usable waterfall list",
            };
            vec![Notice { text: "This track's waterfalls file is damaged (<<1>>) and was not loaded.".into(), args: vec![NoticeArg::Tag(why.into())] }]
        }
    }
}

/// The messages after the build (`fallBuildNotices`).
pub fn fall_build_notices(m: &FallMeshes) -> Vec<Notice> {
    let mut out = Vec::new();
    if m.skipped {
        out.push(Notice::plain("Some of this track's waterfalls were skipped."));
    }
    if m.too_big {
        out.push(Notice::plain("Some of this track's waterfalls were too big and were left out."));
    }
    out
}

/// `mapWrap`: the shortest way along a world that wraps every `world_ft`.
fn map_wrap(d: f64, world_ft: f64) -> f64 {
    let mut r = d % world_ft;
    if r >= world_ft / 2.0 {
        r -= world_ft;
    } else if r < -world_ft / 2.0 {
        r += world_ft;
    }
    r
}

/// The falls' looping sounds (`fallSoundObjects`, OpenPhotex `fall_sound`): each loud fall's (the SOUND flag, a stem,
/// not a FREEZE fall in Snow) at its landing, nearest the player's truck at load first (`player` its game feet, None
/// for file order), while the track's 30 looping sounds (`FALL_SOUND_LOOP_ROOM`) have room after its own `used`; and
/// the stems left silent.
pub fn fall_sound_objects(m: &FallMeshes, weather: i32, used: usize, player: Option<[f64; 3]>) -> (Vec<crate::sounds::SoundObject>, Vec<String>) {
    use openphotex_sim::cp4::falls::{fall_sound, FallSound, FALL_SOUND_LOOP_ROOM};
    let mut loud: Vec<(f64, String, [f64; 3], f64, f64)> = Vec::new();
    for f in &m.falls {
        if let FallSound::Loud { stem, position, volume, hearing, .. } = fall_sound(f, None, omc_rules::weather::plain_weather(weather) == 5) {
            let d2 = player.map_or(0.0, |p| map_wrap(position[0] - p[0], f.world_ft).powi(2) + map_wrap(position[2] - p[2], f.world_ft).powi(2));
            loud.push((d2, stem, position, volume, hearing));
        }
    }
    // A stable sort, as Array.prototype.sort is: equal distances keep the file's order.
    if player.is_some() {
        loud.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    let room = FALL_SOUND_LOOP_ROOM.saturating_sub(used);
    let (mut out, mut silent) = (Vec::new(), Vec::new());
    for (i, (_, stem, position, volume, hearing)) in loud.into_iter().enumerate() {
        if i >= room {
            silent.push(stem);
            continue;
        }
        out.push(crate::sounds::SoundObject { sit_index: -1, position_ft: position, sound: stem, moving: false, train: false, model: String::new(), fall: Some((volume, hearing)) });
    }
    (out, silent)
}

/// The track's animation list (`trackAnimations`, CP4_EXE_ANALYSIS.md 12.8.2): the .LVL's `.ANI` in DATA\ (or the
/// level's own name), as OpenPhotex `parse_animations` reads it.
pub fn track_animations(vfs: &PodSet, ani_name: Option<&str>, lvl_title: &str) -> Vec<openphotex::tv::ani::TextureAnimation> {
    let named = ani_name.filter(|n| !n.is_empty() && !n.to_uppercase().starts_with("NULL")).map(|n| format!("DATA\\{}", openphotex::pod::pod_path_title(n)));
    let stem = match lvl_title.rfind('.') {
        Some(i) => &lvl_title[..i],
        None => lvl_title,
    };
    let bytes = named.and_then(|p| vfs.read(&p).ok().flatten()).or_else(|| vfs.read(&format!("DATA\\{stem}.ANI")).ok().flatten());
    bytes.map(|b| openphotex::tv::ani::parse_animations(&b)).unwrap_or_default()
}

/// An animation holds at most 8 frames, a track at most 64 animations (the engine's `Animate.cpp`, 12.8.2).
const ANIMATION_FRAMES: usize = 8;
const ANIMATIONS: usize = 64;

/// Each built fall's texture (`fallTextures`, 12.8): an empty stem the ripple; else the track's animation of that name
/// (matched as given and with ".RAW") when it has frames and a delay and every frame loads; else the stem as a still;
/// else the ripple. `load(name)` gives `ART\<name>` (or its HD picture). The distinct textures, and each fall's
/// index there (None for the ripple).
pub fn fall_textures(m: &FallMeshes, animations: &[openphotex::tv::ani::TextureAnimation], load: &dyn Fn(&str) -> Option<crate::render_data::Texture>) -> (Vec<crate::render_data::FallTexture>, Vec<Option<usize>>) {
    let anims = &animations[..animations.len().min(ANIMATIONS)];
    let mut textures: Vec<crate::render_data::FallTexture> = Vec::new();
    let mut by_name: std::collections::HashMap<String, Option<usize>> = std::collections::HashMap::new();
    let mut of = Vec::new();
    for f in &m.falls {
        if f.texture_name.is_empty() {
            of.push(None);
            continue;
        }
        let given = f.texture_name.to_uppercase();
        let name = openphotex_sim::cp4::falls::fall_texture_name(&f.texture_name).to_uppercase();
        let k = *by_name.entry(name.clone()).or_insert_with(|| {
            let anim = anims.iter().find(|a| a.base_name == given || a.base_name == name);
            let made = anim
                .filter(|a| !a.frames.is_empty() && a.rate >= 1.0)
                .and_then(|a| {
                    let frames: Vec<_> = a.frames.iter().take(ANIMATION_FRAMES).map(|n| load(n)).collect();
                    if frames.iter().all(Option::is_some) {
                        Some(crate::render_data::FallTexture { name: name.clone(), frames: frames.into_iter().flatten().collect(), delay: a.rate })
                    } else {
                        eprintln!("Waterfall texture {name}: an animation frame cannot be loaded - not animated");
                        None
                    }
                })
                .or_else(|| load(&name).map(|t| crate::render_data::FallTexture { name: name.clone(), frames: vec![t], delay: 0.0 }));
            made.map(|t| {
                textures.push(t);
                textures.len() - 1
            })
        });
        of.push(k);
    }
    (textures, of)
}

/// The falls of a read file built on the level's terrain and water (`fallHeights`, `buildFalls`): None for a file that
/// was not read, or a ground that cannot be walked.
pub fn build_level_falls(level: &Level, size: usize, file: &FallFile, lake_heights: &[(u8, f64)]) -> Option<FallMeshes> {
    if size == 0 || file.status != 0 {
        return None;
    }
    // The walk's ground as the engine holds it: 1/128 ft a step, on the 8 ft grid for a Spline or Full Map track.
    let units = |ft: &[f32]| ft.iter().map(|&v| (v as f64 * 128.0).round() as u16).collect::<Vec<u16>>();
    let h128 = |ft: &[f32]| ft.iter().map(|&v| (v as f64 * 128.0).round() as i32).collect::<Vec<i32>>();
    let fine_mode = if level.terrain_mode == "fine" { Mtm2TerrainMode::Fine } else { Mtm2TerrainMode::Spline };
    let v6_map = level.v6.as_ref().is_some_and(|v| v.terrain_height_map.is_some());
    let (coarse16, fine16, coarse32, fine32);
    let heights = if v6_map {
        coarse32 = level.heights_ft.as_deref().map(h128).unwrap_or_default();
        fine32 = level.fine_ft.as_deref().map(h128);
        FallHeights {
            mode: if level.fine_ft.is_some() { fine_mode } else { Mtm2TerrainMode::Classic16 },
            coarse: Some(FallSamples::I32(&coarse32)),
            fine: fine32.as_deref().map(FallSamples::I32),
        }
    } else if let Some(fine) = &level.fine_ft {
        coarse16 = level.heights_ft.as_deref().map(units).unwrap_or_default();
        fine16 = units(fine);
        FallHeights { mode: fine_mode, coarse: Some(FallSamples::U16(&coarse16)), fine: Some(FallSamples::U16(&fine16)) }
    } else if let Some(h) = &level.heights {
        coarse16 = h.iter().map(|&b| (b as u16) << 8).collect();
        FallHeights { mode: Mtm2TerrainMode::Classic8, coarse: Some(FallSamples::U16(&coarse16)), fine: None }
    } else {
        coarse16 = level.heights_ft.as_deref().map(units).unwrap_or_default();
        FallHeights { mode: Mtm2TerrainMode::Classic16, coarse: Some(FallSamples::U16(&coarse16)), fine: None }
    };
    let cells = level.cells;
    let ground = fall_ground(&heights, Some(cells), v6_map).ok()?;
    let table: Vec<FallLake> = lake_heights.iter().map(|&(id, h)| FallLake { id: id as f64, height: h }).collect();
    let tile_map = level.lakes.as_ref().and_then(|w| w.tile_map.as_deref());
    let lakes = FallLakes { lakes: &table, tile_map, cells: Some(cells) };
    let water = fall_water(Some(&lakes), level.water_level_ft);
    let range = level.v6.as_ref().filter(|_| v6_map).map(|v| (v.terrain_height_step, v.terrain_height_base));
    let opts = FallBuildOptions {
        lakes,
        ground: &ground,
        water: &water,
        height_range: Some(fall_height_range(file.major, range.map(|r| r.0), range.map(|r| r.1), false)),
        wf_depth_scale: None,
        waterfall_bulk: None,
    };
    Some(build_fall_meshes(&file.falls, &opts))
}
