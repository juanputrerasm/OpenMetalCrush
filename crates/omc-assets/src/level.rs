//! One MTM-family track's files read through the archives into plain data. Ports OpenMTM2
//! `src/worker/level-load.js` (`loadLevel`, `readLevelLakes`, `readSidecar`, `situationLevelStem`, `readV6World`,
//! `lvlWaterLevelFt`) and the limits of `src/game/cp4-limits.js` (`withCp4Limits`, `checkpointRefusal`,
//! `withCp4VegLimits`) that the load applies.
//!
//! `WORLD\<name>.SIT` names the level; `LEVELS\<name>.LVL` names the heightfield, colour grid, palette, texture list,
//! sky and lighting in `DATA\` and `ART\`. Community Patch 4's records beside the level (`.TXV`, `.WTR`, `.VEG`) are
//! read as the engine reads them; a sidecar counts only in the archive of the level's `.LVL`.
//!
//! Deferred: Community Patch 4 2.0.52.4's race rules (`.CPX`, game/cpx-rules.js `cpxPresence`, `checkCpx`) are not
//! read yet, so a `.SI2`/`.SI3` with a `.CPX` races by the old rules (a notice says so); beta 0.53's waterfalls
//! (`.WFL`, `readLevelFalls`) are Phase 5.

use crate::art::stem_of;
use crate::pod_set::PodSet;
use openphotex::mtm::heights::{decode_mtm2_height_png, decode_mtm2_heights, decode_mtm2_v6_heights, mtm2_engine_heights_ft, mtm2_v6_heights_ft, Mtm2TerrainMode, Mtm2V6HeightOptions, Mtm2V6Mode};
use openphotex::mtm::sit::{is_mtm2_v6_situation, parse_mtm_lvl, parse_mtm_sit, parse_tex_list, parse_tty, MtmLvl, MtmSit, TtyEntry};
use openphotex::mtm::txv::{parse_txv_as_engine, read_txv_info, read_txv_v6, txv_uses_v6_keys, TxvInfo, TxvV6};
use openphotex::mtm::veg::{is_mtm2_veg, parse_mtm2_veg, Veg};
use openphotex::mtm::wtr::{parse_wtr, wtr_height_range, wtr_v1_height_ok, V6HeightWindow, Wtr};
use openphotex::pod::pod_path_title;
use openphotex::terrain::ground_boxes::{check_mtm2_grid_size, decode_clr_grid, mtm2_ground_box_depth};
use openphotex::texture::act::decode_act_palette;
use openphotex_sim::mtm2::world::surface::{texture_type_values, TtyValue};
use std::collections::HashSet;

const GRID: usize = 256;

/// Why a track does not load: missing files, or a race Community Patch 4 2.0.52.4 refuses ("Race not started: ...").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    Missing(String),
    Refused(String),
    Invalid(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Missing(s) | LoadError::Invalid(s) => f.write_str(s),
            LoadError::Refused(s) => write!(f, "Race not started: {s}"),
        }
    }
}
impl std::error::Error for LoadError {}

/// The ground boxes' layers: lower and upper heights a cell (bytes, or u16 little endian at depth 16) and faces.
#[derive(Clone, Debug, Default)]
pub struct GroundBoxLayers {
    pub ra0: Option<Vec<u8>>,
    pub ra1: Option<Vec<u8>>,
    pub cl0: Option<Vec<u8>>,
    pub depth: u8,
    pub step_ft: f64,
    pub base_ft: f64,
}

/// The level's sky art and its palette file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelSky {
    pub name: String,
    pub act_name: Option<String>,
}

/// A loaded level (`loadLevel`'s result).
pub struct Level {
    pub title: String,
    pub stem: String,
    pub lvl_title: String,
    pub sit: MtmSit,
    pub lvl: MtmLvl,
    /// MTM's byte heights (2 ft steps), or corner heights in feet where the level is finer (then `heights` is None).
    pub heights: Option<Vec<u8>>,
    pub heights_ft: Option<Vec<f32>>,
    /// Community Patch 4's 8 ft grid in feet (Spline or Full Map), 4N x 4N.
    pub fine_ft: Option<Vec<f32>>,
    pub clr: Vec<u16>,
    pub lte: Option<Vec<u8>>,
    /// "classic8", "classic16", "spline", "fine" or "cpr".
    pub terrain_mode: String,
    pub terrain_warning: Option<String>,
    pub txv: Option<TxvInfo>,
    pub notices: Vec<String>,
    /// Cells a side and the world's size.
    pub cells: usize,
    pub world_ft: f64,
    pub v6: Option<TxvV6>,
    pub lakes: Option<Wtr>,
    pub vegetation: Option<Veg>,
    pub texture_names: Vec<String>,
    pub tty: Vec<TtyEntry>,
    pub texture_values: Vec<i32>,
    pub palette: Option<Vec<u8>>,
    pub ground_boxes: GroundBoxLayers,
    pub sky: Option<LevelSky>,
    pub water_level_ft: Option<f64>,
    /// Community Patch 4 beta 0.53's waterfalls as the engine's parser read them (`crate::falls`): the file's size and
    /// what was read; None without a .WFL in the level's archive, or on a CART Precision Racing level.
    pub falls: Option<(usize, openphotex_sim::cp4::falls::FallFile)>,
    box_step: f64,
    box_base: f64,
}

impl Level {
    /// Whether a lake or fall height (half feet) is one CP4 2.0.52.4 keeps (`lakeHeightOk`).
    pub fn lake_height_ok(&self, height: f64, major: u16) -> bool {
        if self.v6.is_none() {
            return height.fract() == 0.0 && (1.0..=4096.0).contains(&height);
        }
        if major == 1 {
            return wtr_v1_height_ok(height, Some(V6HeightWindow { step: self.box_step, base: self.box_base }));
        }
        let [lo, hi] = wtr_height_range(major, self.box_step, self.box_base);
        height >= lo && height <= hi
    }
}

/// The track's water level in feet from the `.LVL`'s `!waterHeight` (half feet), `None` for none (`lvlWaterLevelFt`).
pub fn lvl_water_level_ft(water_height: Option<f64>) -> Option<f64> {
    water_height.filter(|&w| w != 0.0 && !w.is_nan()).map(|w| w / 2.0)
}

/// The level a situation names as CP4 takes it: line 1's first token, cut at the first dot, upper case
/// (`situationLevelStem`).
pub fn situation_level_stem(sit_bytes: &[u8]) -> String {
    let head = &sit_bytes[..sit_bytes.len().min(512)];
    let text = openphotex::text::decode_latin1(head);
    let first_line = text.split(['\r', '\n']).next().unwrap_or("");
    let first = openphotex::text::js_trim(first_line).split_whitespace().next().unwrap_or("");
    pod_path_title(first).split('.').next().unwrap_or("").to_uppercase()
}

/// A per-track sidecar by its paths in order, counted only in the archive of the level's `.LVL` (`readSidecar`).
fn read_sidecar(vfs: &PodSet, paths: &[String], level_mount: Option<&str>) -> Option<Vec<u8>> {
    for path in paths {
        let Some(hit) = vfs.find(path) else { continue };
        if level_mount.is_some_and(|m| m != hit.mount.name) {
            return None;
        }
        return hit.mount.source.read(hit.entry).ok();
    }
    None
}

fn read(vfs: &PodSet, path: &str) -> Option<Vec<u8>> {
    vfs.read(path).ok().flatten()
}

fn read_in(vfs: &PodSet, folder: &str, name: &str) -> Option<Vec<u8>> {
    if name.is_empty() {
        return None;
    }
    read(vfs, &format!("{folder}\\{}", pod_path_title(name)))
}

/// `WTR` lakes, or `None` when the file is damaged or does not fit (`readLevelLakes`).
pub fn read_level_lakes(bytes: Option<&[u8]>, cells: usize, v6: bool) -> Option<Wtr> {
    let wtr = parse_wtr(bytes?, if v6 { Some(cells as u32) } else { None }).ok()?;
    if !v6 && wtr.major != 1 {
        return None;
    }
    Some(wtr)
}

/// `loadLevel`. `sit_bytes` when the caller has read the situation already.
pub fn load_level(vfs: &PodSet, sit_path: &str, sit_bytes: Option<Vec<u8>>) -> Result<Level, LoadError> {
    let sit_bytes = match sit_bytes {
        Some(b) => b,
        None => read(vfs, sit_path).ok_or_else(|| LoadError::Missing(format!("{sit_path} is not in the mounted archives.")))?,
    };
    let title = pod_path_title(sit_path);
    let mut sit = parse_mtm_sit(&sit_bytes, &title, 8192.0);
    let stem = stem_of(&title);
    let v6_track = is_mtm2_v6_situation(sit_path);

    let lvl_title = if sit.lvl_name.is_empty() { format!("{stem}.LVL") } else { pod_path_title(&sit.lvl_name) };
    let lvl_bytes = read(vfs, &format!("LEVELS\\{lvl_title}"))
        .or_else(|| read(vfs, &format!("LEVELS\\{stem}.LVL")))
        .ok_or_else(|| LoadError::Missing(format!("LEVELS\\{lvl_title} is missing.")))?;
    let lvl = parse_mtm_lvl(&lvl_bytes).ok_or_else(|| LoadError::Invalid(format!("LEVELS\\{lvl_title} is not a level.")))?;
    let lvl_stem = stem_of(&lvl_title);
    let either = |a: String, b: String| read(vfs, &a).or_else(|| read(vfs, &b));
    let raw_heights = read_in(vfs, "DATA", &lvl.raw_name);
    let clr_bytes = read_in(vfs, "DATA", &lvl.clr_name);
    let tex_bytes = read_in(vfs, "DATA", &lvl.tex_name);
    let tty_bytes = read(vfs, &format!("DATA\\{}.TTY", stem_of(&lvl.tex_name)));
    let act_bytes = read_in(vfs, "ART", &lvl.act_name);
    let lte = lvl.lte_name.as_deref().and_then(|n| read_in(vfs, "DATA", n));
    let ra0 = either(format!("DATA\\{lvl_stem}.RA0"), format!("DATA\\{stem}.RA0"));
    let ra1 = either(format!("DATA\\{lvl_stem}.RA1"), format!("DATA\\{stem}.RA1"));
    let cl0_read = either(format!("DATA\\{lvl_stem}.CL0"), format!("DATA\\{stem}.CL0"));

    let cpr = sit.origin == openphotex::mtm::sit::SitOrigin::Cpr;
    let lvl_mount = vfs
        .find(&format!("LEVELS\\{lvl_title}"))
        .or_else(|| vfs.find(&format!("LEVELS\\{stem}.LVL")))
        .map(|h| h.mount.name.clone());
    let (txv_bytes, wtr_bytes, veg_bytes) = if cpr {
        (None, None, None)
    } else {
        (
            either(format!("DATA\\{lvl_stem}.TXV"), format!("DATA\\{stem}.TXV")),
            read_sidecar(vfs, &[format!("WORLD\\{lvl_stem}.WTR"), format!("WORLD\\{stem}.WTR")], lvl_mount.as_deref()),
            read_sidecar(vfs, &[format!("WORLD\\{lvl_stem}.VEG"), format!("WORLD\\{stem}.VEG")], lvl_mount.as_deref()),
        )
    };
    let txv_lines = txv_bytes.as_deref().map(parse_txv_as_engine);
    let txv = txv_lines.as_deref().map(read_txv_info);
    if !v6_track && !cpr && txv_lines.as_deref().is_some_and(txv_uses_v6_keys) {
        return Err(LoadError::Refused(format!("{title}: this level is a version 6 level")));
    }
    let v6 = if v6_track {
        Some(read_txv_v6(txv_lines.as_deref()).map_err(|e| LoadError::Invalid(format!("{title}: {e}")))?)
    } else {
        None
    };
    if let Some(v6) = &v6 {
        let level = lvl_stem.to_uppercase();
        if classic_levels(vfs).contains(&level) {
            return Err(LoadError::Refused(format!("{title}: the version 6 level {level} is shared with a classic track")));
        }
        let top = 2.0 * (v6.terrain_height_base + 65536.0 / v6.terrain_height_step);
        let water = lvl.water_height.unwrap_or(0.0);
        if water < 0.0 || water > top {
            return Err(LoadError::Refused(format!("{title}: !waterHeight={water} is outside 0..{top} half feet")));
        }
    }
    let cells = v6.as_ref().map_or(GRID, |v| v.world_cells as usize);
    let world_ft = v6.as_ref().map_or(GRID as f64 * 32.0, |v| v.world_ft);
    if v6.is_some() && world_ft != GRID as f64 * 32.0 {
        sit = parse_mtm_sit(&sit_bytes, &title, world_ft);
    }
    let mut notices = Vec::new();
    if !cpr {
        sit = with_cp4_limits(sit, v6_track);
        // Race rules (`.CPX`) are not read yet (see the module's doc); the old rules' checkpoint cap applies.
        let level_name = lvl_stem.split('.').next().unwrap_or("").to_uppercase();
        let classic_sit = title.ends_with(".SIT");
        if !classic_sit && read_sidecar(vfs, &[format!("WORLD\\{level_name}.CPX")], lvl_mount.as_deref()).is_some() {
            notices.push(format!("{level_name}.CPX: race rules are not read by this build; the track races by the old rules."));
        }
        if let Some(note) = checkpoint_refusal(&sit) {
            return Err(LoadError::Refused(format!("{title}: {note}")));
        }
    }

    let mut ground_box_depth = 8u8;
    let mut cl0 = cl0_read.clone();
    let cl0_name = format!("{stem}.CL0");
    if !cpr {
        if let Some(c) = &cl0_read {
            let bad = if v6.is_some() {
                check_mtm2_grid_size(&cl0_name, c.len() as u64, cells as u32).err()
            } else if c.len() != cells * cells * 6 && c.len() < cells * cells * 12 {
                Some(format!("{cl0_name} is {} bytes, not {} or {}", c.len(), cells * cells * 6, cells * cells * 12))
            } else {
                None
            };
            if let Some(bad) = bad {
                let bad = if bad.ends_with('.') { bad } else { format!("{bad}.") };
                notices.push(format!("{bad} The ground boxes take their default faces."));
                cl0 = None;
            }
        } else if ra0.is_some() {
            notices.push(format!("{cl0_name} is missing: the ground boxes take their default faces."));
        }
    }
    let grid_check = |name: &str, bytes: &Option<Vec<u8>>| -> Result<(), LoadError> {
        if let Some(b) = bytes {
            check_mtm2_grid_size(name, b.len() as u64, cells as u32).map_err(LoadError::Invalid)?;
        }
        Ok(())
    };
    if v6.is_some() {
        let clr_name = if lvl.clr_name.is_empty() { format!("{stem}.CLR") } else { lvl.clr_name.clone() };
        grid_check(&clr_name, &clr_bytes)?;
        let lte_name = lvl.lte_name.clone().filter(|n| !n.is_empty()).unwrap_or(format!("{stem}.LTE"));
        grid_check(&lte_name, &lte)?;
        if let (Some(a), Some(b)) = (&ra0, &ra1) {
            ground_box_depth = mtm2_ground_box_depth(a, b, cells as u32, ["RA0", "RA1"]).map_err(LoadError::Invalid)?;
        } else {
            grid_check(&format!("{stem}.RA0"), &ra0)?;
            grid_check(&format!("{stem}.RA1"), &ra1)?;
        }
        if clr_bytes.is_none() {
            let name = if lvl.clr_name.is_empty() { format!("{stem}.CLR") } else { lvl.clr_name.clone() };
            return Err(LoadError::Refused(format!("{title}: {} is missing", pod_path_title(&name))));
        }
        if ra0.is_some() && ra1.is_none() {
            return Err(LoadError::Refused(format!("{title}: {stem}.RA1 is missing")));
        }
    } else if !cpr && ra0.is_some() && ra1.is_none() {
        return Err(LoadError::Refused(format!("{title}: {stem}.RA0 is there but {stem}.RA1 is missing")));
    }

    let (mut heights, mut heights_ft, mut fine_ft) = (None, None, None);
    let terrain_mode;
    let mut terrain_warning = None;
    if cpr {
        let raw = raw_heights.as_ref().filter(|r| r.len() == GRID * GRID * 2).ok_or_else(|| {
            LoadError::Invalid(format!("{}: not a 256 x 256 16-bit heightfield.", lvl.raw_name))
        })?;
        heights_ft = Some(raw.as_chunks::<2>().0.iter().map(|b| (b[0] as u32 | (b[1] as u32) << 8) as f32 / 16.0).collect());
        terrain_mode = "cpr".to_string();
    } else if let Some(map) = v6.as_ref().and_then(|v| v.terrain_height_map.clone()) {
        let v6 = v6.as_ref().unwrap();
        let path = if map.contains('\\') { map.clone() } else { format!("DATA\\{}", pod_path_title(&map)) };
        let bytes = read(vfs, &path).ok_or_else(|| LoadError::Missing(format!("{map} (the track's .TXV terrainHeightMap) is missing.")))?;
        let decoded = decode_mtm2_v6_heights(
            &bytes,
            &Mtm2V6HeightOptions {
                name: map.clone(),
                cells: cells as f64,
                step: Some(v6.terrain_height_step),
                base: Some(v6.terrain_height_base),
                terrain_grid: v6.terrain_grid.clone(),
            },
        )
        .map_err(|e| LoadError::Invalid(format!("{map}: {e}")))?;
        terrain_mode = match decoded.mode {
            Mtm2V6Mode::Classic => "classic16",
            Mtm2V6Mode::Spline => "spline",
            Mtm2V6Mode::Fine => "fine",
        }
        .to_string();
        terrain_warning = decoded.warning.clone();
        let ft = |s: &[u16]| mtm2_v6_heights_ft(s, v6.terrain_height_step, v6.terrain_height_base).map_err(LoadError::Invalid);
        heights_ft = Some(ft(&decoded.coarse)?);
        if let Some(f) = &decoded.fine {
            fine_ft = Some(ft(f)?);
        }
    } else {
        let png_name = txv.as_ref().and_then(|t| t.terrain_heights.clone()).filter(|n| !n.is_empty());
        let png_bytes = png_name.as_ref().and_then(|n| {
            read(vfs, &if n.contains('\\') { n.clone() } else { format!("DATA\\{}", pod_path_title(n)) })
        });
        if let (Some(n), None, None) = (&png_name, &png_bytes, &raw_heights) {
            return Err(LoadError::Missing(format!("{n} (the track's .TXV terrainHeights) is missing.")));
        }
        let grid_key = txv.as_ref().and_then(|t| t.terrain_grid.clone());
        let decoded = match (&png_bytes, &raw_heights) {
            (Some(p), _) => decode_mtm2_height_png(p, grid_key.as_deref())
                .map(|h| h.heights)
                .map_err(|e| LoadError::Invalid(format!("{}: {e}", png_name.clone().unwrap_or_default())))?,
            (None, Some(r)) => decode_mtm2_heights(r, grid_key.as_deref()).map_err(|e| LoadError::Invalid(format!("{}: {e}", lvl.raw_name)))?,
            (None, None) => return Err(LoadError::Missing(format!("{} is missing.", lvl.raw_name))),
        };
        terrain_mode = match decoded.mode {
            Mtm2TerrainMode::Classic8 => "classic8",
            Mtm2TerrainMode::Classic16 => "classic16",
            Mtm2TerrainMode::Spline => "spline",
            Mtm2TerrainMode::Fine => "fine",
        }
        .to_string();
        terrain_warning = decoded.warning.clone();
        if decoded.mode == Mtm2TerrainMode::Classic8 && raw_heights.as_ref().is_some_and(|r| r.len() == GRID * GRID) {
            heights = raw_heights.clone();
        } else {
            heights_ft = Some(mtm2_engine_heights_ft(&decoded.coarse));
            fine_ft = decoded.fine.as_deref().map(mtm2_engine_heights_ft);
        }
    }

    let clr: Vec<u16> = if v6.is_some() {
        clr_bytes.as_deref().and_then(|b| decode_clr_grid(b, cells)).unwrap_or_else(|| vec![0; cells * cells])
    } else {
        let mut clr = vec![0u16; GRID * GRID];
        if let Some(b) = clr_bytes.as_ref().filter(|b| b.len() >= GRID * GRID * 2) {
            for (i, w) in clr.iter_mut().enumerate() {
                *w = b[i * 2] as u16 | (b[i * 2 + 1] as u16) << 8;
            }
        }
        clr
    };
    let texture_names: Vec<String> = tex_bytes.as_deref().map(parse_tex_list).unwrap_or_default().iter().map(|n| pod_path_title(n)).collect();
    let tty = tty_bytes.as_deref().map(parse_tty).unwrap_or_default();
    let tty_values: Vec<TtyValue> = tty.iter().map(|t| TtyValue { name: t.name.clone(), value: t.value as i32 }).collect();
    let texture_values = texture_type_values(&texture_names, &tty_values);
    let palette = act_bytes.as_deref().and_then(decode_act_palette);

    let has_map = v6.as_ref().is_some_and(|v| v.terrain_height_map.is_some());
    let box_step = if has_map { v6.as_ref().unwrap().terrain_height_step } else { 128.0 };
    let box_base = if has_map { v6.as_ref().unwrap().terrain_height_base } else { 0.0 };
    let ground_boxes = GroundBoxLayers {
        ra0,
        ra1,
        cl0,
        depth: ground_box_depth,
        step_ft: if ground_box_depth == 16 { 1.0 / box_step } else { 2.0 },
        base_ft: box_base,
    };
    let sky = lvl.sky_raw_name.as_ref().map(|n| LevelSky {
        name: pod_path_title(n),
        act_name: lvl.sky_act_name.as_ref().filter(|a| !a.is_empty()).map(|a| pod_path_title(a)),
    });
    let lakes = read_level_lakes(wtr_bytes.as_deref(), cells, v6.is_some());
    let vegetation = veg_bytes
        .as_deref()
        .filter(|b| is_mtm2_veg(b))
        .and_then(|b| parse_mtm2_veg(b).ok())
        .filter(|veg| v6.is_none() || openphotex::mtm::veg::check_mtm2_veg_bounds(&veg.trees, &veg.clumps, cells as u32).is_ok());
    let water_level_ft = lvl_water_level_ft(lvl.water_height);
    // Beta 0.53's waterfalls, beside the lakes (CP4_EXE_ANALYSIS.md 12.1; level-load.js `readLevelFalls`).
    let falls = if cpr {
        None
    } else {
        let mut stems = vec![crate::falls::fall_stem(&lvl_title)];
        let own = crate::falls::fall_stem(&stem);
        if !stems.contains(&own) {
            stems.push(own);
        }
        crate::falls::read_level_falls(vfs, &stems, lvl_mount.as_deref(), cells, v6.is_some())
    };
    Ok(Level {
        title,
        stem,
        lvl_title,
        sit,
        lvl,
        heights,
        heights_ft,
        fine_ft,
        clr,
        lte,
        terrain_mode,
        terrain_warning,
        txv,
        notices,
        cells,
        world_ft,
        v6,
        lakes,
        vegetation,
        texture_names,
        tty,
        texture_values,
        palette,
        ground_boxes,
        sky,
        water_level_ft,
        falls,
        box_step,
        box_base,
    })
}

/// Each classic (`.SIT`, `.SI2`) situation's level in the view (`classicLevelsOf`).
fn classic_levels(vfs: &PodSet) -> HashSet<String> {
    vfs.list(&[".SIT", ".SI2"])
        .iter()
        .filter_map(|hit| hit.mount.source.read(hit.entry).ok())
        .map(|b| situation_level_stem(&b))
        .collect()
}

/// Community Patch 4's limits on a SIT's lists (`withCp4Limits`): the first N of each in the file's order.
pub fn with_cp4_limits(mut sit: MtmSit, si3: bool) -> MtmSit {
    use omc_sim::cp4_limits as L;
    let objects = if si3 { L::OBJECTS_SI3 } else { L::OBJECTS };
    sit.boxes.truncate(objects);
    sit.top_crush.truncate(L::TOP_CRUSH);
    let mut movers = 0;
    for b in sit.boxes.iter_mut() {
        if (b.box_type == 10.0 || b.box_type == 13.0) && b.bvel.is_some() {
            movers += 1;
            if movers > L::MOVERS {
                b.bvel = None;
            }
        }
    }
    let placed: Vec<usize> = (0..sit.trucks.len()).filter(|&i| sit.trucks[i].player_slot != Some(true)).collect();
    if placed.len() > L::TRUCKS {
        let keep: HashSet<usize> = placed[..L::TRUCKS].iter().copied().collect();
        let mut i = 0;
        sit.trucks.retain(|t| {
            let k = t.player_slot == Some(true) || keep.contains(&i);
            i += 1;
            k
        });
    }
    if let Some(b) = sit.backdrop_model_names.as_mut() {
        b.truncate(L::BACKDROPS);
    }
    let trim = |c: &mut openphotex::mtm::sit::SitCourse| c.segments.truncate(L::SEGMENTS);
    if let Some(c) = sit.primary_course.as_mut() {
        trim(c);
    }
    sit.extended_courses.truncate(L::COURSES - 1);
    sit.extended_courses.iter_mut().for_each(trim);
    sit
}

/// A track's checkpoint slots against 2.0.52.4's 100 (`checkpointRefusal`).
pub fn checkpoint_refusal(sit: &MtmSit) -> Option<String> {
    let n = sit.boxes.iter().filter(|b| b.box_type == 6.0).count();
    (n > omc_sim::cp4_limits::CHECKPOINTS)
        .then(|| format!("this track has {n} checkpoints; the most a track may have is {}", omc_sim::cp4_limits::CHECKPOINTS))
}
