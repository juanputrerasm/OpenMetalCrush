//! External PBR material layer packs and fast in-memory PBR map synthesis (OpenMetalCrush desktop addition,
//! docs/PBR_MATERIALS.md).
//!
//! External material packs live completely separate from the game's POD archives. Each pack is a folder containing
//! `pack.json` (or `materials.json`) plus optional original sidecar textures (`_N`, `_ORM`, `_R`, `_M`, `_AO`, `_E`,
//! `_C`, `_H` in `maps/` or `art/`). Packs never contain or copy copyrighted game textures or models; nothing is
//! written or cached to disk.
//!
//! When a stock texture has no authored sidecar maps and `auto_synthesize` is enabled, `build_pbr_maps` analyzes
//! the texture in memory to generate tangent-space normals, cavity ambient occlusion, spatially varying roughness,
//! metallic, clearcoat and optional emissive maps, and rasterizes any clean-room UV-region overrides on top.

use crate::image::{decode_true_color_texture, shrink_image, Image};
use crate::render_data::RenderData;
use omc_rules::materials::{
    asset_stem, tty_surface_kind, MaterialLayer, MaterialLayerStack, MaterialPackManifest, MaterialQuery, MaterialRule,
    MaterialScope, MaterialTarget, ResolvedMaps, ResolvedMaterial, SurfacePreset, UvRegionOverride,
};
use rayon::prelude::*;
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

/// Largest dimension synthesized procedurally in memory (keeps load times fast and VRAM compact).
pub const SYNTH_MAX_DIM: usize = 512;
/// Largest dimension accepted for an external pack sidecar map.
pub const PACK_MAP_MAX_DIM: usize = 2048;

/// Where a pack's file is: on disk, or in a mounted POD (`MATERIALS\\<pack>\\`, `MaterialPackSet::add_pod_packs`). No
/// pack is built into OpenMetalCrush: the stock trucks' and tracks' packs are MATERIALS.POD, an optional download
/// mounted through POD.INI as the free pack is (user, 2026-12-17: they took 45 MB of the binary).
#[derive(Clone)]
enum FileSource {
    Disk(PathBuf),
    Pod(crate::pod_set::PodSet, String),
}

impl std::fmt::Debug for FileSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileSource::Disk(path) => write!(f, "Disk({})", path.display()),
            FileSource::Pod(_, path) => write!(f, "Pod({path})"),
        }
    }
}

/// The folder of a POD the material packs are in, one folder a pack (`MATERIALS\\<pack>\\pack.json` and its `maps\\`).
pub const POD_PACKS_FOLDER: &str = "MATERIALS/";

/// A file of a pack: its path inside the pack (lower case) and where its bytes are.
#[derive(Debug, Clone, Copy)]
pub struct PackFile<'a> {
    pub rel: &'a str,
    source: &'a FileSource,
}

impl PackFile<'_> {
    /// Its bytes, read from disk or from its POD.
    fn bytes(&self) -> Option<Cow<'static, [u8]>> {
        match self.source {
            FileSource::Disk(path) => std::fs::read(path).ok().map(Cow::Owned),
            FileSource::Pod(vfs, path) => vfs.read(path).ok().flatten().map(Cow::Owned),
        }
    }
}

/// One loaded material pack (manifest + where its sidecar maps are): a folder on disk.
#[derive(Debug, Clone)]
pub struct LoadedMaterialPack {
    pub root: PathBuf,
    pub manifest: MaterialPackManifest,
    /// Lowercase relative map index (`maps/bigfoot_n.png` -> its file) for case-insensitive lookup on Linux.
    files: HashMap<String, FileSource>,
}

impl LoadedMaterialPack {
    /// Loads a pack folder containing `pack.json` or `materials.json`.
    pub fn load_dir(dir: &Path) -> Result<Self, String> {
        let manifest_path = ["pack.json", "materials.json"]
            .into_iter()
            .map(|f| dir.join(f))
            .find(|p| p.is_file())
            .ok_or_else(|| format!("{}: no pack.json or materials.json found", dir.display()))?;
        let text = std::fs::read_to_string(&manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
        let mut manifest = MaterialPackManifest::parse_json(&text).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
        if manifest.name.is_empty() {
            manifest.name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "unnamed-pack".into());
        }
        let mut files = HashMap::new();
        index_pack_files(dir, dir, &mut files, 0);
        Ok(Self { root: dir.to_path_buf(), manifest, files })
    }

    /// The packs in the mounted PODs (`POD_PACKS_FOLDER`), each folder there with a `pack.json` or `materials.json`
    /// one pack, in lookup order; a folder's path seen once, from the mount that wins it.
    pub fn in_pods(vfs: &crate::pod_set::PodSet) -> (Vec<Self>, Vec<String>) {
        let (mut packs, mut warnings) = (Vec::new(), Vec::new());
        let files = vfs.list(&[""]);
        let in_folder = |path: &str| path.strip_prefix(POD_PACKS_FOLDER).and_then(|rest| rest.split_once('/')).map(|(dir, rel)| (dir.to_string(), rel.to_string()));
        let mut dirs: Vec<String> = Vec::new();
        for hit in &files {
            if let Some((dir, rel)) = in_folder(&hit.path) {
                if (rel == "PACK.JSON" || rel == "MATERIALS.JSON") && !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
        for dir in dirs {
            let manifest_path = ["PACK.JSON", "MATERIALS.JSON"].iter().map(|f| format!("{POD_PACKS_FOLDER}{dir}/{f}")).find(|p| vfs.find(p).is_some());
            let Some(manifest_path) = manifest_path else { continue };
            let text = match vfs.read(&manifest_path) {
                Ok(Some(b)) => String::from_utf8_lossy(&b).into_owned(),
                _ => {
                    warnings.push(format!("{manifest_path}: could not be read"));
                    continue;
                }
            };
            let mut manifest = match MaterialPackManifest::parse_json(&text) {
                Ok(m) => m,
                Err(e) => {
                    warnings.push(format!("{manifest_path}: {e}"));
                    continue;
                }
            };
            if manifest.name.is_empty() {
                manifest.name = dir.to_ascii_lowercase();
            }
            let files = files
                .iter()
                .filter_map(|hit| {
                    let (d, rel) = in_folder(&hit.path)?;
                    (d == dir).then(|| (rel.to_ascii_lowercase(), FileSource::Pod(vfs.clone(), hit.path.clone())))
                })
                .collect();
            packs.push(Self { root: PathBuf::from(format!("<pod>/{}", dir.to_ascii_lowercase())), manifest, files });
        }
        (packs, warnings)
    }

    /// Resolves a safe relative path inside this pack (rejects absolute paths and `..` traversal).
    pub fn resolve_file(&self, rel: &str) -> Option<PackFile<'_>> {
        let normalized = sanitize_rel_path(rel)?;
        self.files.get_key_value(&normalized).map(|(rel, source)| PackFile { rel, source })
    }

    /// Looks up a convention-based sidecar map by stem and suffix (`_N`, `_ORM`, `_R`, `_M`, `_AO`, `_E`, `_C`, `_H`)
    /// inside `maps/`, `art/`, or the pack root.
    pub fn find_sidecar(&self, stem: &str, suffix: &str) -> Option<PackFile<'_>> {
        if stem.is_empty() {
            return None;
        }
        let key_base = format!("{}{}", stem.to_ascii_lowercase(), suffix.to_ascii_lowercase());
        for folder in ["maps/", "art/", ""] {
            for ext in ["png", "tga"] {
                let candidate = format!("{folder}{key_base}.{ext}");
                if let Some((rel, source)) = self.files.get_key_value(&candidate) {
                    return Some(PackFile { rel, source });
                }
            }
        }
        None
    }
}

fn sanitize_rel_path(rel: &str) -> Option<String> {
    let clean = rel.replace('\\', "/");
    let path = Path::new(&clean);
    let mut parts = Vec::new();
    for c in path.components() {
        match c {
            Component::Normal(s) => parts.push(s.to_string_lossy().to_ascii_lowercase()),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

fn index_pack_files(root: &Path, dir: &Path, out: &mut HashMap<String, FileSource>, depth: usize) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            index_pack_files(root, &path, out, depth + 1);
        } else if path.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                let rel_s = rel.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
                out.insert(rel_s, FileSource::Disk(path));
            }
        }
    }
}

/// Active set of external material packs plus their composed `MaterialLayerStack`.
#[derive(Debug, Clone)]
pub struct MaterialPackSet {
    /// Packs ordered by `(priority, load_order)` from lowest to highest.
    pub packs: Vec<LoadedMaterialPack>,
    pub stack: MaterialLayerStack,
    pub warnings: Vec<String>,
    /// The packs the settings keep (`discover`'s `enabled_filter`; empty for all), for the packs in the PODs.
    enabled_filter: Vec<String>,
}

impl Default for MaterialPackSet {
    fn default() -> Self {
        Self::new(Vec::new(), true)
    }
}

impl MaterialPackSet {
    /// Builds a pack set from already-loaded packs.
    pub fn new(mut packs: Vec<LoadedMaterialPack>, auto_synthesize: bool) -> Self {
        let mut order: Vec<(usize, i32)> = packs.iter().enumerate().map(|(i, p)| (i, p.manifest.priority)).collect();
        order.sort_by_key(|&(i, prio)| (prio, i));
        let mut sorted = Vec::with_capacity(packs.len());
        let mut slots: Vec<Option<LoadedMaterialPack>> = packs.drain(..).map(Some).collect();
        for (i, _) in order {
            if let Some(p) = slots[i].take() {
                sorted.push(p);
            }
        }
        let manifests: Vec<MaterialPackManifest> = sorted.iter().map(|p| p.manifest.clone()).collect();
        let stack = MaterialLayerStack::new(manifests, auto_synthesize);
        Self { packs: sorted, stack, warnings: Vec::new(), enabled_filter: Vec::new() }
    }

    /// Discovers external packs in `search_roots` (each child directory containing `pack.json` or `materials.json`)
    /// plus any explicit `extra_dirs` (e.g. from `--material-pack`). When `enabled_filter` is non-empty, only packs
    /// whose directory name or manifest name matches are kept from `search_roots`; explicit `extra_dirs` are always
    /// loaded.
    pub fn discover(search_roots: &[PathBuf], extra_dirs: &[PathBuf], enabled_filter: &[String], auto_synthesize: bool) -> Self {
        let mut loaded = Vec::new();
        let mut warnings = Vec::new();
        let mut seen = BTreeSet::new();

        for root in search_roots {
            if !root.is_dir() {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(root) else { continue };
            let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            dirs.sort();
            for dir in dirs {
                if !dir.join("pack.json").is_file() && !dir.join("materials.json").is_file() {
                    continue;
                }
                let canon = dir.canonicalize().unwrap_or_else(|_| dir.clone());
                if !seen.insert(canon) {
                    continue;
                }
                match LoadedMaterialPack::load_dir(&dir) {
                    Ok(pack) => {
                        if !enabled_filter.is_empty() {
                            let dir_name = dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                            let kept = enabled_filter
                                .iter()
                                .any(|f| f.eq_ignore_ascii_case(&dir_name) || f.eq_ignore_ascii_case(&pack.manifest.name));
                            if !kept {
                                continue;
                            }
                        }
                        loaded.push(pack);
                    }
                    Err(e) => warnings.push(e),
                }
            }
        }

        for dir in extra_dirs {
            let canon = dir.canonicalize().unwrap_or_else(|_| dir.clone());
            if !seen.insert(canon) {
                continue;
            }
            match LoadedMaterialPack::load_dir(dir) {
                Ok(pack) => loaded.push(pack),
                Err(e) => warnings.push(e),
            }
        }

        let mut set = Self::new(loaded, auto_synthesize);
        set.warnings = warnings;
        set.enabled_filter = enabled_filter.to_vec();
        set
    }

    /// Adds the packs in the mounted PODs (`LoadedMaterialPack::in_pods`): MATERIALS.POD with the stock trucks' and
    /// tracks' packs, mounted through POD.INI. Each the settings keep, unless a pack of its name was found on disk,
    /// which takes its place; under the packs found on disk at the same priority.
    pub fn add_pod_packs(&mut self, vfs: &crate::pod_set::PodSet) {
        let (found, warnings) = LoadedMaterialPack::in_pods(vfs);
        self.warnings.extend(warnings);
        let filter = &self.enabled_filter;
        let fresh: Vec<LoadedMaterialPack> = found
            .into_iter()
            .filter(|pack| {
                let dir = pack.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let named = |name: &str| name.eq_ignore_ascii_case(&dir) || name.eq_ignore_ascii_case(&pack.manifest.name);
                !self.packs.iter().any(|p| named(&p.manifest.name)) && (filter.is_empty() || filter.iter().any(|f| named(f)))
            })
            .collect();
        if fresh.is_empty() {
            return;
        }
        let mut packs = fresh;
        packs.append(&mut self.packs);
        let (warnings, filter) = (std::mem::take(&mut self.warnings), std::mem::take(&mut self.enabled_filter));
        *self = Self::new(packs, self.stack.auto_synthesize);
        self.warnings = warnings;
        self.enabled_filter = filter;
    }

    /// Loads a pack's image file (PNG or TGA), capped to `PACK_MAP_MAX_DIM`.
    fn load_pack_image(file: PackFile<'_>) -> Option<Image> {
        let path = Path::new(file.rel);
        let ext = path.extension()?.to_string_lossy().to_ascii_uppercase();
        if ext != "PNG" && ext != "TGA" {
            return None;
        }
        let bytes = file.bytes()?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let img = decode_true_color_texture(&bytes, &name, &ext).ok()?;
        if img.width == 0 || img.height == 0 {
            return None;
        }
        Some(if img.width > PACK_MAP_MAX_DIM || img.height > PACK_MAP_MAX_DIM {
            shrink_image(img, PACK_MAP_MAX_DIM)
        } else {
            img
        })
    }

    /// Finds an explicit map path from `resolved.maps` or falls back to convention-based sidecar lookup across packs
    /// (highest priority first).
    /// An external map: the rule's explicit path in the pack that set it, else in another pack that may serve this
    /// surface; or else the `<STEM><suffix>` sidecar of such a pack, highest priority first (`ResolvedMaps::sidecar_packs`).
    fn find_map(&self, explicit: Option<&str>, maps: &ResolvedMaps, stem: &str, suffix: &str) -> Option<Image> {
        let serving = || maps.sidecar_packs.iter().rev().filter_map(|&i| self.packs.get(i));
        if let Some(rel) = explicit {
            let own = maps.pack_index.and_then(|i| self.packs.get(i));
            for pack in own.into_iter().chain(serving()) {
                if let Some(img) = pack.resolve_file(rel).and_then(Self::load_pack_image) {
                    return Some(img);
                }
            }
        }
        serving().find_map(|pack| pack.find_sidecar(stem, suffix).and_then(Self::load_pack_image))
    }

    /// Which file `find_map` would read, without reading it: its pack (in `packs`) and its path there.
    fn locate_map(&self, explicit: Option<&str>, maps: &ResolvedMaps, stem: &str, suffix: &str) -> Option<(usize, String)> {
        let is_image = |file: &PackFile<'_>| Path::new(file.rel).extension().is_some_and(|e| e.eq_ignore_ascii_case("png") || e.eq_ignore_ascii_case("tga"));
        let serving = || maps.sidecar_packs.iter().rev().filter_map(|&i| self.packs.get(i).map(|p| (i, p)));
        if let Some(rel) = explicit {
            let own = maps.pack_index.and_then(|i| self.packs.get(i).map(|p| (i, p)));
            for (i, pack) in own.into_iter().chain(serving()) {
                if let Some(file) = pack.resolve_file(rel).filter(is_image) {
                    return Some((i, file.rel.to_string()));
                }
            }
        }
        serving().find_map(|(i, pack)| pack.find_sidecar(stem, suffix).filter(is_image).map(|file| (i, file.rel.to_string())))
    }

    /// The normal and ORM maps the packs give the ground's textures (terrain rules' `normalMap`, `ormMap` and the rest,
    /// or the sidecars of a texture's stem): `slots` each slot's texture stem (empty where unknown) and its resolved
    /// material. A slot gets maps only where a pack has a file for it; the same files make one pair, loaded once (in
    /// parallel). Every map is drawn at one square side: the largest present, a power of two, at most
    /// `TERRAIN_MAP_MAX_SIDE`, smaller where the pairs would take more than `TERRAIN_MAP_BUDGET`, and at most
    /// `TERRAIN_MAP_MAX_PAIRS` pairs (a slot past them keeps its scalars). Terrain maps keep their own resolution, not
    /// the stock tile's.
    pub fn build_terrain_maps(&self, slots: &[(&str, &ResolvedMaterial)]) -> TerrainMapSet {
        // What makes a slot's maps: the files found for it and, where an ORM is made, the values it starts from.
        let keys: Vec<Option<String>> = slots
            .iter()
            .map(|&(stem, res)| {
                let m = &res.maps;
                let normal = self.locate_map(m.normal_map.as_deref(), m, stem, "_N");
                let height = if normal.is_none() { self.locate_map(m.height_map.as_deref(), m, stem, "_H") } else { None };
                let orm = [(m.orm_map.as_deref(), "_ORM"), (m.roughness_map.as_deref(), "_R"), (m.metallic_map.as_deref(), "_M"), (m.ao_map.as_deref(), "_AO"), (m.clearcoat_map.as_deref(), "_C")]
                    .map(|(explicit, suffix)| self.locate_map(explicit, m, stem, suffix));
                if normal.is_none() && height.is_none() && orm.iter().all(Option::is_none) {
                    return None;
                }
                let base = (orm.iter().any(Option::is_some) || !res.regions.is_empty())
                    .then(|| ([res.roughness, res.metallic, res.clearcoat].map(to_byte), format!("{:?}", res.regions)));
                Some(format!("{normal:?}|{height:?}|{orm:?}|{base:?}"))
            })
            .collect();
        let mut unique: Vec<&str> = Vec::new();
        let mut first: Vec<usize> = Vec::new();
        let mut slot_pair: Vec<Option<usize>> = Vec::with_capacity(slots.len());
        for (s, key) in keys.iter().enumerate() {
            slot_pair.push(key.as_deref().and_then(|k| match unique.iter().position(|u| *u == k) {
                Some(i) => Some(i),
                None if unique.len() < TERRAIN_MAP_MAX_PAIRS => {
                    unique.push(k);
                    first.push(s);
                    Some(unique.len() - 1)
                }
                None => {
                    eprintln!("materials: terrain slot {s} ({}) has maps past the {TERRAIN_MAP_MAX_PAIRS} pairs the ground holds", slots[s].0);
                    None
                }
            }));
        }
        let built: Vec<SynthesizedPbrMaps> = first
            .par_iter()
            .map(|&s| {
                let (stem, res) = slots[s];
                self.build_pbr_maps(stem, None, res, None, None)
            })
            .collect();
        // A pair that came out empty (its files did not decode) is left out, and its slots get nothing.
        let mut kept = vec![None; built.len()];
        let built: Vec<SynthesizedPbrMaps> = built
            .into_iter()
            .enumerate()
            .filter(|(_, m)| m.normal.is_some() || m.orm.is_some())
            .enumerate()
            .map(|(to, (from, m))| {
                kept[from] = Some(to);
                m
            })
            .collect();
        let widest = built.iter().flat_map(|m| [m.normal.as_ref(), m.orm.as_ref()]).flatten().map(|i| i.width.max(i.height)).max().unwrap_or(1);
        let mut side = widest.next_power_of_two().clamp(1, TERRAIN_MAP_MAX_SIDE);
        let bytes = |side: u32| built.len() as u64 * 2 * side as u64 * side as u64 * 4 * 4 / 3;
        while side > 64 && bytes(side) > TERRAIN_MAP_BUDGET {
            side /= 2;
        }
        let pairs: Vec<TerrainMapPair> = built
            .into_par_iter()
            .map(|m| TerrainMapPair {
                normal: m.normal.map(|n| resample_wrapped(&n, side, true).rgba),
                orm: m.orm.map(|o| resample_wrapped(&o, side, false).rgba),
            })
            .collect();
        let slots = slot_pair.into_iter().map(|p| p.and_then(|i| kept[i])).collect();
        TerrainMapSet { side, pairs, slots }
    }

    /// Resolves PBR maps for a single stock texture, combining (in order):
    /// 1. Procedural in-memory synthesis from the stock texture pixels (if `resolved.auto_synthesize`),
    /// 2. Authored CP3 `_N` / `_AO` maps if provided,
    /// 3. External material pack sidecar maps (`_N`, `_H`, `_ORM`, `_R`, `_M`, `_AO`, `_C`, `_E`),
    /// 4. Clean-room UV-region overrides from `resolved.regions`.
    pub fn build_pbr_maps(
        &self,
        stem: &str,
        diffuse: Option<(u32, u32, &[u8])>,
        resolved: &ResolvedMaterial,
        cp3_normal: Option<(u32, u32, &[u8])>,
        cp3_ao: Option<(u32, u32, &[u8])>,
    ) -> SynthesizedPbrMaps {
        let rm = &resolved.maps;
        let ext_normal = self.find_map(rm.normal_map.as_deref(), rm, stem, "_N");
        let ext_height = if ext_normal.is_none() {
            self.find_map(rm.height_map.as_deref(), rm, stem, "_H")
        } else {
            None
        };
        let ext_orm = self.find_map(rm.orm_map.as_deref(), rm, stem, "_ORM");
        let ext_rough = self.find_map(rm.roughness_map.as_deref(), rm, stem, "_R");
        let ext_metal = self.find_map(rm.metallic_map.as_deref(), rm, stem, "_M");
        let ext_ao = self.find_map(rm.ao_map.as_deref(), rm, stem, "_AO");
        let ext_clearcoat = self.find_map(rm.clearcoat_map.as_deref(), rm, stem, "_C");
        let ext_emissive = self.find_map(rm.emissive_map.as_deref(), rm, stem, "_E");

        let mut out = SynthesizedPbrMaps::default();

        // 1. Normal map: external _N > external _H converted to normal > CP3 _N (Y-flipped to OpenGL) > procedural synthesis.
        if let Some(n) = ext_normal {
            out.normal = Some(PbrImage { width: n.width as u32, height: n.height as u32, rgba: n.rgba });
        } else if let Some(h) = ext_height {
            out.normal = Some(height_image_to_normal(&h, 2.2));
        } else if let Some((w, h, rgba)) = cp3_normal.filter(|(w, h, px)| *w > 0 && *h > 0 && px.len() == (*w * *h * 4) as usize) {
            // CP3 normal maps point green down; flip green to standard OpenGL +Y up and keep alpha (shine mask).
            let mut flipped = rgba.to_vec();
            for px in flipped.chunks_exact_mut(4) {
                px[1] = 255u8.saturating_sub(px[1]);
            }
            out.normal = Some(PbrImage { width: w, height: h, rgba: flipped });
            out.has_cp3_shine_mask = true;
        } else if resolved.auto_synthesize {
            if let Some((w, h, rgba)) = diffuse.filter(|(w, h, px)| *w > 0 && *h > 0 && px.len() == (*w * *h * 4) as usize) {
                let synth = synthesize_from_diffuse(w, h, rgba, resolved);
                out.normal = Some(synth.normal);
                out.orm = Some(synth.orm);
                out.emissive = synth.emissive;
            }
        }

        // 2. ORM+Clearcoat map (R=AO, G=Roughness, B=Metallic, A=Clearcoat).
        let has_any_ext_orm = ext_orm.is_some()
            || ext_rough.is_some()
            || ext_metal.is_some()
            || ext_ao.is_some()
            || ext_clearcoat.is_some()
            || cp3_ao.is_some()
            || !resolved.regions.is_empty();

        if has_any_ext_orm || (out.orm.is_none() && resolved.auto_synthesize && diffuse.is_some()) {
            let (tw, th) = if let Some(ref o) = ext_orm {
                (o.width as u32, o.height as u32)
            } else if let Some(ref r) = ext_rough {
                (r.width as u32, r.height as u32)
            } else if let Some(ref m) = ext_metal {
                (m.width as u32, m.height as u32)
            } else if let Some(ref a) = ext_ao {
                (a.width as u32, a.height as u32)
            } else if let Some(ref o) = out.orm {
                (o.width, o.height)
            } else if let Some((w, h, _)) = diffuse {
                cap_dims(w, h, SYNTH_MAX_DIM as u32)
            } else {
                (64, 64)
            };

            let mut orm = match out.orm.take() {
                Some(existing) if existing.width == tw && existing.height == th => existing,
                Some(existing) => resize_rgba(&existing, tw, th),
                None => {
                    let base = [
                        255u8,
                        to_byte(resolved.roughness),
                        to_byte(resolved.metallic),
                        to_byte(resolved.clearcoat),
                    ];
                    let mut rgba = Vec::with_capacity((tw * th * 4) as usize);
                    for _ in 0..(tw * th) {
                        rgba.extend_from_slice(&base);
                    }
                    PbrImage { width: tw, height: th, rgba }
                }
            };

            // Layer CP3 AO if present (before external pack overrides).
            if let Some((w, h, rgba)) = cp3_ao.filter(|(w, h, px)| *w > 0 && *h > 0 && px.len() == (*w * *h * 4) as usize) {
                overlay_channel(&mut orm, w, h, rgba, 0, 0);
            }
            // External packed ORM replaces R, G, B (and A if not constant 255).
            if let Some(ref o) = ext_orm {
                let has_cc = o.rgba.chunks_exact(4).any(|p| p[3] != 255);
                let src = PbrImage { width: o.width as u32, height: o.height as u32, rgba: o.rgba.clone() };
                let scaled = if src.width == tw && src.height == th { src } else { resize_rgba(&src, tw, th) };
                for (dst, s) in orm.rgba.chunks_exact_mut(4).zip(scaled.rgba.chunks_exact(4)) {
                    dst[0] = s[0];
                    dst[1] = s[1];
                    dst[2] = s[2];
                    if has_cc {
                        dst[3] = s[3];
                    }
                }
            }
            // Separate channel maps override individual ORM channels.
            if let Some(ref a) = ext_ao {
                overlay_channel(&mut orm, a.width as u32, a.height as u32, &a.rgba, 0, 0);
            }
            if let Some(ref r) = ext_rough {
                overlay_channel(&mut orm, r.width as u32, r.height as u32, &r.rgba, 0, 1);
            }
            if let Some(ref m) = ext_metal {
                overlay_channel(&mut orm, m.width as u32, m.height as u32, &m.rgba, 0, 2);
            }
            if let Some(ref c) = ext_clearcoat {
                overlay_channel(&mut orm, c.width as u32, c.height as u32, &c.rgba, 0, 3);
            }

            // 3. External emissive map.
            if let Some(ref e) = ext_emissive {
                let night_a = if resolved.emissive_night_only { 255u8 } else { 0u8 };
                let mut rgba = e.rgba.clone();
                for px in rgba.chunks_exact_mut(4) {
                    px[3] = night_a;
                }
                out.emissive = Some(PbrImage { width: e.width as u32, height: e.height as u32, rgba });
            }

            // 4. Clean-room UV-region overrides rasterized on top of ORM and Emissive.
            if !resolved.regions.is_empty() {
                apply_uv_regions(&mut orm, &mut out.emissive, &resolved.regions);
            }

            out.orm = Some(orm);
        } else if let Some(ref e) = ext_emissive {
            let night_a = if resolved.emissive_night_only { 255u8 } else { 0u8 };
            let mut rgba = e.rgba.clone();
            for px in rgba.chunks_exact_mut(4) {
                px[3] = night_a;
            }
            out.emissive = Some(PbrImage { width: e.width as u32, height: e.height as u32, rgba });
        }

        out
    }

    /// Synthesizes and loads PBR maps for a batch of stock textures in parallel using rayon.
    pub fn build_pbr_maps_batch<'a>(
        &self,
        jobs: &[(&'a str, Option<(u32, u32, &'a [u8])>, &'a ResolvedMaterial, Option<(u32, u32, &'a [u8])>, Option<(u32, u32, &'a [u8])>)],
    ) -> Vec<SynthesizedPbrMaps> {
        jobs.par_iter()
            .map(|&(stem, diff, resolved, cp3_n, cp3_ao)| self.build_pbr_maps(stem, diff, resolved, cp3_n, cp3_ao))
            .collect()
    }
}

/// What a model's mesh asks the material layers for: one place, so every way to a material asks alike.
///
/// A surface model's face is its .SRF's ground (`ModelMesh::surface`). A shiny facet on a track's model shines only with
/// Community Patch 3 art, a normal map or a material record, as without PBR (`model_material_ctx`): it is also the one
/// face type that is shaded smoothly, so roads and hills made of it are not lacquered.
pub fn mesh_query<'a>(scope: MaterialScope, track: Option<&'a str>, truck: Option<&'a str>, model: Option<&'a str>, m: &'a crate::render_data::ModelMesh) -> MaterialQuery<'a> {
    let placed = scope == MaterialScope::TrackModel;
    MaterialQuery {
        scope,
        track,
        truck,
        model,
        texture: (!m.texture_name.is_empty()).then_some(m.texture_name.as_str()),
        cutout: m.cutout,
        blended: m.blended,
        shiny: m.shiny && (!placed || m.normal_texture.is_some() || m.material.is_some()),
        foliage: m.translucency > 0.0,
        tty_value: m.surface.filter(|_| placed),
        ..Default::default()
    }
}

/// Raw RGBA8 image buffer for a PBR map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PbrImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Resolved PBR sidecar maps ready to be packed alongside a diffuse texture.
#[derive(Debug, Clone, Default)]
pub struct SynthesizedPbrMaps {
    /// Tangent-space normal map (OpenGL +X right, +Y up, +Z out).
    pub normal: Option<PbrImage>,
    /// Linear ORM+Clearcoat map: R = AO, G = Roughness, B = Metallic, A = Clearcoat.
    pub orm: Option<PbrImage>,
    /// sRGB emissive RGB + A = night-only weight (255 = night-only, 0 = always active).
    pub emissive: Option<PbrImage>,
    /// True if `normal` came from a legacy CP3 `_N` map whose alpha encodes an inverted shine mask.
    pub has_cp3_shine_mask: bool,
}

/// The widest side a terrain map is drawn at, texels.
pub const TERRAIN_MAP_MAX_SIDE: u32 = 1024;
/// The most unique terrain map pairs a track's ground holds: two layers each in an array of at most 256 (wgpu's default
/// `max_texture_array_layers`).
pub const TERRAIN_MAP_MAX_PAIRS: usize = 128;
/// What the terrain maps may take with their smaller copies before their side is halved, bytes.
pub const TERRAIN_MAP_BUDGET: u64 = 256 << 20;

/// The ground's terrain maps (`MaterialPackSet::build_terrain_maps`).
#[derive(Debug, Clone, Default)]
pub struct TerrainMapSet {
    /// Every map's side, texels (square).
    pub side: u32,
    pub pairs: Vec<TerrainMapPair>,
    /// Each slot's pair in `pairs`, or None.
    pub slots: Vec<Option<usize>>,
}

/// One unique pair of terrain maps, each `side` squared RGBA8, linear: the tangent-space normal (OpenGL +Y up) and the
/// ORM (R occlusion, G roughness, B metallic, A clearcoat), either None where the packs give none.
#[derive(Debug, Clone, Default)]
pub struct TerrainMapPair {
    pub normal: Option<Vec<u8>>,
    pub orm: Option<Vec<u8>>,
}

/// `src` resampled bilinearly to `side` squared, wrapping at its edges (a terrain map repeats); a normal map's texels
/// put back to unit length.
fn resample_wrapped(src: &PbrImage, side: u32, normal: bool) -> PbrImage {
    let (sw, sh, n) = (src.width as usize, src.height as usize, side as usize);
    if sw == n && sh == n && !normal {
        return src.clone();
    }
    let mut out = vec![0u8; n * n * 4];
    for y in 0..n {
        let fy = (y as f32 + 0.5) * sh as f32 / n as f32 - 0.5;
        let (y0, ty) = (fy.floor(), fy - fy.floor());
        let (y0, y1) = ((y0 as isize).rem_euclid(sh as isize) as usize, (y0 as isize + 1).rem_euclid(sh as isize) as usize);
        for x in 0..n {
            let fx = (x as f32 + 0.5) * sw as f32 / n as f32 - 0.5;
            let (x0, tx) = (fx.floor(), fx - fx.floor());
            let (x0, x1) = ((x0 as isize).rem_euclid(sw as isize) as usize, (x0 as isize + 1).rem_euclid(sw as isize) as usize);
            let mut px = [0f32; 4];
            for (c, v) in px.iter_mut().enumerate() {
                let at = |xx: usize, yy: usize| src.rgba[(yy * sw + xx) * 4 + c] as f32;
                *v = (at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx) * (1.0 - ty) + (at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx) * ty;
            }
            if normal {
                let [nx, ny, nz] = [px[0], px[1], px[2]].map(|v| v / 255.0 * 2.0 - 1.0);
                let nz = nz.max(0.01);
                let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
                for (c, v) in [nx, ny, nz].into_iter().enumerate() {
                    px[c] = (v * inv * 0.5 + 0.5) * 255.0;
                }
            }
            let o = (y * n + x) * 4;
            for c in 0..4 {
                out[o + c] = px[c].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    PbrImage { width: side, height: side, rgba: out }
}

struct SynthPair {
    normal: PbrImage,
    orm: PbrImage,
    emissive: Option<PbrImage>,
}

fn to_byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn cap_dims(w: u32, h: u32, max_dim: u32) -> (u32, u32) {
    if w <= max_dim && h <= max_dim {
        return (w.max(1), h.max(1));
    }
    if w >= h {
        let nh = ((h as f64 * max_dim as f64) / w.max(1) as f64).round().max(1.0) as u32;
        (max_dim, nh)
    } else {
        let nw = ((w as f64 * max_dim as f64) / h.max(1) as f64).round().max(1.0) as u32;
        (nw, max_dim)
    }
}

/// Bilinear resize of an RGBA8 image.
fn resize_rgba(src: &PbrImage, dw: u32, dh: u32) -> PbrImage {
    let (sw, sh) = (src.width as usize, src.height as usize);
    let (w, h) = (dw as usize, dh as usize);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let fy = ((y as f32 + 0.5) * sh as f32 / h as f32 - 0.5).max(0.0);
        let (y0, ty) = ((fy.floor() as usize).min(sh - 1), fy.fract());
        let y1 = (y0 + 1).min(sh - 1);
        for x in 0..w {
            let fx = ((x as f32 + 0.5) * sw as f32 / w as f32 - 0.5).max(0.0);
            let (x0, tx) = ((fx.floor() as usize).min(sw - 1), fx.fract());
            let x1 = (x0 + 1).min(sw - 1);
            for c in 0..4 {
                let at = |xx: usize, yy: usize| src.rgba[(yy * sw + xx) * 4 + c] as f32;
                let v = (at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx) * (1.0 - ty)
                    + (at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx) * ty;
                out[(y * w + x) * 4 + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    PbrImage { width: dw, height: dh, rgba: out }
}

fn overlay_channel(dst: &mut PbrImage, sw: u32, sh: u32, src_rgba: &[u8], src_ch: usize, dst_ch: usize) {
    let (dw, dh) = (dst.width as usize, dst.height as usize);
    let (sw, sh) = (sw as usize, sh as usize);
    for y in 0..dh {
        let sy = ((y * sh) / dh.max(1)).min(sh.saturating_sub(1));
        for x in 0..dw {
            let sx = ((x * sw) / dw.max(1)).min(sw.saturating_sub(1));
            dst.rgba[(y * dw + x) * 4 + dst_ch] = src_rgba[(sy * sw + sx) * 4 + src_ch];
        }
    }
}

/// Converts a grayscale height image (`_H`) into an OpenGL tangent-space normal map using a Scharr gradient kernel.
pub fn height_image_to_normal(img: &Image, strength: f32) -> PbrImage {
    let (w, h) = (img.width, img.height);
    let mut lum = vec![0.0f32; w * h];
    for i in 0..(w * h) {
        let p = &img.rgba[i * 4..i * 4 + 4];
        lum[i] = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0;
    }
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let (gx, gy) = scharr_grad(&lum, w, h, x, y, 1);
            let nx = -gx * strength;
            // OpenGL tangent-space +Y up: image rows run top-to-bottom, so upward height increase is -gy.
            let ny = gy * strength;
            let nz = 1.0f32;
            let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
            let o = (y * w + x) * 4;
            rgba[o] = to_byte(nx * inv * 0.5 + 0.5);
            rgba[o + 1] = to_byte(ny * inv * 0.5 + 0.5);
            rgba[o + 2] = to_byte(nz * inv * 0.5 + 0.5);
            rgba[o + 3] = 255;
        }
    }
    PbrImage { width: w as u32, height: h as u32, rgba }
}

/// Multi-scale Scharr gradient on a wrapping height field.
#[inline]
fn scharr_grad(field: &[f32], w: usize, h: usize, x: usize, y: usize, step: usize) -> (f32, f32) {
    let xm = (x + w - step % w) % w;
    let xp = (x + step) % w;
    let ym = (y + h - step % h) % h;
    let yp = (y + step) % h;
    let tl = field[ym * w + xm];
    let tc = field[ym * w + x];
    let tr = field[ym * w + xp];
    let ml = field[y * w + xm];
    let mr = field[y * w + xp];
    let bl = field[yp * w + xm];
    let bc = field[yp * w + x];
    let br = field[yp * w + xp];
    let gx = (3.0 * (tr - tl) + 10.0 * (mr - ml) + 3.0 * (br - bl)) / 16.0;
    let gy = (3.0 * (bl - tl) + 10.0 * (bc - tc) + 3.0 * (br - tr)) / 16.0;
    (gx, gy)
}

/// True where a pixel lies in a gap at most about three pixels wide between brighter neutral (grey, silver or
/// white) pixels on both sides, across or along the sheet: the slots of a grille or a vent. Broad black paint and
/// lines between coloured art and paint, such as lettering outlines, are not gaps.
fn neutral_gap(lum: &[f32], sat: &[f32], w: usize, h: usize, x: usize, y: usize) -> bool {
    let c = lum[y * w + x];
    let at = |dx: isize, dy: isize| {
        let xx = (x as isize + dx).rem_euclid(w as isize) as usize;
        let yy = (y as isize + dy).rem_euclid(h as isize) as usize;
        yy * w + xx
    };
    let lit_side = |sx: isize, sy: isize| {
        let brightest = (1..=3).map(|d| at(sx * d, sy * d)).fold(at(sx, sy), |a, b| if lum[b] > lum[a] { b } else { a });
        lum[brightest] - c > 0.08 && sat[brightest] < 0.25
    };
    (lit_side(-1, 0) && lit_side(1, 0)) || (lit_side(0, -1) && lit_side(0, 1))
}

/// Deterministic micro-grain hash for procedural material micro-normals.
#[inline]
fn hash2(x: usize, y: usize) -> f32 {
    let mut n = (x as u32).wrapping_mul(374_761_393).wrapping_add((y as u32).wrapping_mul(668_265_263));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    ((n ^ (n >> 16)) & 0xffff) as f32 / 65535.0
}

/// Fast in-memory PBR normal, ORM+clearcoat, and optional emissive map synthesizer from stock diffuse pixels.
fn synthesize_from_diffuse(orig_w: u32, orig_h: u32, orig_rgba: &[u8], resolved: &ResolvedMaterial) -> SynthPair {
    let (w_u32, h_u32) = cap_dims(orig_w, orig_h, SYNTH_MAX_DIM as u32);
    let (w, h) = (w_u32 as usize, h_u32 as usize);
    let src_owned;
    let rgba: &[u8] = if w_u32 == orig_w && h_u32 == orig_h {
        orig_rgba
    } else {
        src_owned = resize_rgba(&PbrImage { width: orig_w, height: orig_h, rgba: orig_rgba.to_vec() }, w_u32, h_u32);
        &src_owned.rgba
    };

    let n = w * h;
    let mut lum = vec![0.0f32; n];
    let mut sat = vec![0.0f32; n];
    let mut val = vec![0.0f32; n];

    for i in 0..n {
        let r = rgba[i * 4] as f32 / 255.0;
        let g = rgba[i * 4 + 1] as f32 / 255.0;
        let b = rgba[i * 4 + 2] as f32 / 255.0;
        let hi = r.max(g).max(b);
        let lo = r.min(g).min(b);
        val[i] = hi;
        sat[i] = if hi > 1e-4 { (hi - lo) / hi } else { 0.0 };
        lum[i] = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    }

    // Edge-preserving 3x3 bilateral denoise of luminance to suppress 8-bit palette dithering before normal extraction.
    let mut smooth = vec![0.0f32; n];
    let mut blur_broad = vec![0.0f32; n];
    for y in 0..h {
        let ym = (y + h - 1) % h;
        let yp = (y + 1) % h;
        let ym2 = (y + h - 2.min(h)) % h;
        let yp2 = (y + 2) % h;
        for x in 0..w {
            let xm = (x + w - 1) % w;
            let xp = (x + 1) % w;
            let xm2 = (x + w - 2.min(w)) % w;
            let xp2 = (x + 2) % w;
            let c = lum[y * w + x];
            let mut sum = 0.0f32;
            let mut wsum = 0.0f32;
            for &(ny, wy) in &[(ym, 1.0f32), (y, 2.0), (yp, 1.0)] {
                for &(nx, wx) in &[(xm, 1.0f32), (x, 2.0), (xp, 1.0)] {
                    let v = lum[ny * w + nx];
                    let diff = (v - c).abs();
                    // Preserves sharp panel seams and mortar lines while smoothing small dither steps.
                    let range_w = (-diff * diff * 28.0).exp();
                    let wt = wx * wy * range_w;
                    sum += v * wt;
                    wsum += wt;
                }
            }
            smooth[y * w + x] = if wsum > 1e-5 { sum / wsum } else { c };
            // 5-tap broad neighborhood average for local cavity AO.
            blur_broad[y * w + x] = (c * 2.0
                + lum[ym * w + x]
                + lum[yp * w + x]
                + lum[y * w + xm]
                + lum[y * w + xp]
                + lum[ym2 * w + xm2]
                + lum[ym2 * w + xp2]
                + lum[yp2 * w + xm2]
                + lum[yp2 * w + xp2])
                * 0.1;
        }
    }

    let mut normal_rgba = vec![0u8; n * 4];
    let mut orm_rgba = vec![0u8; n * 4];
    let preset = resolved.preset;
    let detail_amp = resolved.detail_strength;

    // Painted truck bodies and scenery vehicles: murals, fades and lettering were airbrushed under the clear coat
    // or are vinyl on top of it, so the art is not shape. Their relief comes only from grille and vent slots,
    // which sink in.
    let paint = preset == SurfacePreset::AutomotivePaint;
    let gaps: Vec<f32> = if paint {
        (0..n)
            .map(|i| if val[i] < 0.09 && neutral_gap(&lum, &sat, w, h, i % w, i / w) { -1.0 } else { 0.0 })
            .collect()
    } else {
        Vec::new()
    };
    let relief: &[f32] = if paint { &gaps } else { &smooth };

    let base_slope = match preset {
        SurfacePreset::Glass => 0.35,
        SurfacePreset::Chrome => 0.75,
        SurfacePreset::AutomotivePaint => 0.45,
        SurfacePreset::Plastic => 1.25,
        SurfacePreset::Rubber | SurfacePreset::Brick | SurfacePreset::Rock | SurfacePreset::RustedMetal => 2.8,
        SurfacePreset::Wood | SurfacePreset::Concrete | SurfacePreset::Asphalt | SurfacePreset::Dirt => 2.2,
        _ => 1.6,
    };

    for y in 0..h {
        let v_norm = (y as f32 + 0.5) / h as f32;
        for x in 0..w {
            let u_norm = (x as f32 + 0.5) / w as f32;
            let idx = y * w + x;
            let (gx1, gy1) = scharr_grad(relief, w, h, x, y, 1);
            let (gx2, gy2) = scharr_grad(relief, w, h, x, y, 2.min(w.min(h).max(1)));
            let mut gx = (gx1 * 0.65 + gx2 * 0.35) * base_slope;
            let mut gy = (gy1 * 0.65 + gy2 * 0.35) * base_slope;
            let grad_mag = if paint { scharr_grad(&smooth, w, h, x, y, 1) } else { (gx1, gy1) };
            let grad_mag = grad_mag.0.hypot(grad_mag.1);

            // Subtle material-specific micro-normal relief.
            if detail_amp > 0.01 {
                let h0 = hash2(x, y) - 0.5;
                let h1 = hash2(x + 17, y + 31) - 0.5;
                match preset {
                    SurfacePreset::BrushedMetal => {
                        // Fine horizontal brush streaks.
                        let streak = (hash2(x / 4, y) - 0.5) * 0.25 * detail_amp;
                        gy += streak;
                        gx += h0 * 0.04 * detail_amp;
                    }
                    SurfacePreset::Wood => {
                        // Wood grain striations along V.
                        let grain = (hash2(x, y / 3) - 0.5) * 0.32 * detail_amp;
                        gx += grain;
                        gy += h1 * 0.08 * detail_amp;
                    }
                    SurfacePreset::Rubber | SurfacePreset::Asphalt | SurfacePreset::Concrete | SurfacePreset::Dirt | SurfacePreset::Rock | SurfacePreset::Brick => {
                        gx += h0 * 0.16 * detail_amp;
                        gy += h1 * 0.16 * detail_amp;
                    }
                    _ => {
                        gx += h0 * 0.04 * detail_amp;
                        gy += h1 * 0.04 * detail_amp;
                    }
                }
            }

            let nx = -gx;
            let ny = gy;
            let nz = 1.0f32;
            let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();
            let o = idx * 4;
            normal_rgba[o] = to_byte(nx * inv * 0.5 + 0.5);
            normal_rgba[o + 1] = to_byte(ny * inv * 0.5 + 0.5);
            normal_rgba[o + 2] = to_byte(nz * inv * 0.5 + 0.5);
            normal_rgba[o + 3] = 255;

            // Cavity AO: depressions darker than local neighborhood lose indirect light.
            let cavity = (blur_broad[idx] - smooth[idx]).max(0.0);
            let dark_crevice = (1.0 - (smooth[idx] / 0.18).clamp(0.0, 1.0)) * 0.35;
            let mut ao = (1.0 - (cavity * 2.2 + dark_crevice) * resolved.ao_strength).clamp(0.28, 1.0);
            let mut rough = resolved.roughness;
            let mut metal = resolved.metallic;
            let mut cc = resolved.clearcoat;

            let l = lum[idx];
            let s = sat[idx];
            let v = val[idx];

            // Smart pixel-driven material segmentation per semantic preset.
            match preset {
                SurfacePreset::AutomotivePaint => {
                    if gaps[idx] < 0.0 {
                        // Grille and vent slots: matte, non-glossy, deeper AO.
                        rough = 0.84;
                        metal = 0.04;
                        cc = 0.0;
                        ao = ao.min(0.45);
                    } else if s < 0.22 && l > 0.09 && l < 0.34 && grad_mag < 0.10 {
                        // Dark smooth neutral panes: windshields and side windows on single-sheet truck skins.
                        let t = (1.0 - (grad_mag / 0.10)).clamp(0.0, 1.0);
                        rough = lerp(rough, 0.07, t);
                        metal = lerp(metal, 0.04, t);
                        cc = lerp(cc, 0.98, t);
                    } else {
                        // Paint, including white, black and the art on it: one even gloss layer at the rule's
                        // values. A white panel is paint, not chrome; an outline is not a crevice.
                        ao = 1.0;
                    }
                }
                SurfacePreset::Rubber => {
                    // Tire textures often pack the metallic rim/hub near the center or as bright neutral pixels.
                    let radial = (u_norm - 0.5).hypot(v_norm - 0.5);
                    let rim_mask = if s < 0.18 && v > 0.52 {
                        let brightness_w = ((v - 0.52) / 0.24).clamp(0.0, 1.0);
                        let radial_w = if radial < 0.36 { 1.0 } else { 0.75 };
                        brightness_w * radial_w
                    } else {
                        0.0
                    };
                    if rim_mask > 0.05 {
                        metal = lerp(0.0, 0.88, rim_mask);
                        rough = lerp(rough, 0.22, rim_mask);
                        cc = lerp(0.0, 0.12, rim_mask);
                    } else {
                        // Rubber tread grooves are darker and slightly rougher than raised lugs.
                        rough = (rough + (0.35 - l).clamp(-0.08, 0.12)).clamp(0.68, 0.98);
                    }
                }
                SurfacePreset::Concrete | SurfacePreset::Brick | SurfacePreset::Wood => {
                    // Building facades: smooth dark blue/grey patches act like glossy glass windows.
                    let is_window = s < 0.30 && l > 0.07 && l < 0.28 && grad_mag < 0.06;
                    if is_window {
                        rough = 0.12;
                        cc = 0.85;
                    } else {
                        rough = (rough + (0.5 - l) * 0.18 + grad_mag * 0.22).clamp(0.45, 0.98);
                    }
                }
                SurfacePreset::Asphalt => {
                    // Worn wheel tracks are smoother; aggregate peaks rougher.
                    rough = (rough + (l - 0.4) * 0.22 + grad_mag * 0.18).clamp(0.42, 0.94);
                }
                SurfacePreset::BrushedMetal | SurfacePreset::PaintedMetal | SurfacePreset::RustedMetal => {
                    // Bright clean spots are smoother and more metallic; dark grime/rust spots are rougher.
                    let clean = ((l - 0.25) / 0.55).clamp(0.0, 1.0);
                    rough = (rough + (0.5 - clean) * 0.28 + grad_mag * 0.20).clamp(0.14, 0.95);
                    metal = (metal * (0.45 + 0.65 * clean)).clamp(0.0, 1.0);
                }
                _ => {
                    rough = (rough + grad_mag * 0.18).clamp(0.06, 0.98);
                }
            }

            orm_rgba[o] = to_byte(ao);
            orm_rgba[o + 1] = to_byte(rough);
            orm_rgba[o + 2] = to_byte(metal);
            orm_rgba[o + 3] = to_byte(cc);
        }
    }

    SynthPair {
        normal: PbrImage { width: w_u32, height: h_u32, rgba: normal_rgba },
        orm: PbrImage { width: w_u32, height: h_u32, rgba: orm_rgba },
        emissive: None,
    }
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Rasterizes clean-room UV-region overrides onto the ORM+Clearcoat and optional Emissive maps.
fn apply_uv_regions(orm: &mut PbrImage, emissive: &mut Option<PbrImage>, regions: &[UvRegionOverride]) {
    let (w, h) = (orm.width as usize, orm.height as usize);
    let any_emissive = regions.iter().any(|r| r.emissive_strength.unwrap_or(0.0) > 0.0 || r.emissive_color.is_some());
    if any_emissive && emissive.is_none() {
        *emissive = Some(PbrImage { width: orm.width, height: orm.height, rgba: vec![0u8; w * h * 4] });
    }
    for region in regions {
        let u0 = region.rect[0].min(region.rect[2]).clamp(0.0, 1.0);
        let v0 = region.rect[1].min(region.rect[3]).clamp(0.0, 1.0);
        let u1 = region.rect[0].max(region.rect[2]).clamp(0.0, 1.0);
        let v1 = region.rect[1].max(region.rect[3]).clamp(0.0, 1.0);
        if u1 <= u0 || v1 <= v0 {
            continue;
        }
        let base = region.preset.map(ResolvedMaterial::from_preset);
        let r_ao = region.ao;
        let r_rough = region.roughness.or_else(|| base.as_ref().map(|b| b.roughness));
        let r_metal = region.metallic.or_else(|| base.as_ref().map(|b| b.metallic));
        let r_cc = region.clearcoat.or_else(|| base.as_ref().map(|b| b.clearcoat));
        let r_ecolor = region.emissive_color.or_else(|| base.as_ref().filter(|b| b.emissive_strength > 0.0).map(|b| b.emissive_color));
        let r_estrength = region.emissive_strength.or_else(|| base.as_ref().map(|b| b.emissive_strength)).unwrap_or(0.0);
        let r_night = region.emissive_night_only.or_else(|| base.as_ref().map(|b| b.emissive_night_only)).unwrap_or(false);

        let x_start = ((u0 * w as f32).floor() as usize).min(w);
        let x_end = ((u1 * w as f32).ceil() as usize).min(w);
        let y_start = ((v0 * h as f32).floor() as usize).min(h);
        let y_end = ((v1 * h as f32).ceil() as usize).min(h);

        for y in y_start..y_end {
            let v = (y as f32 + 0.5) / h as f32;
            if v < v0 || v > v1 {
                continue;
            }
            for x in x_start..x_end {
                let u = (x as f32 + 0.5) / w as f32;
                if u < u0 || u > u1 {
                    continue;
                }
                let o = (y * w + x) * 4;
                if let Some(a) = r_ao {
                    orm.rgba[o] = to_byte(a);
                }
                if let Some(r) = r_rough {
                    orm.rgba[o + 1] = to_byte(r);
                }
                if let Some(m) = r_metal {
                    orm.rgba[o + 2] = to_byte(m);
                }
                if let Some(c) = r_cc {
                    orm.rgba[o + 3] = to_byte(c);
                }
                if let (Some(em), Some(col)) = (emissive.as_mut(), r_ecolor) {
                    if r_estrength > 0.0 {
                        let scale = (r_estrength / 2.0).clamp(0.0, 1.0);
                        em.rgba[o] = to_byte(col[0] * scale);
                        em.rgba[o + 1] = to_byte(col[1] * scale);
                        em.rgba[o + 2] = to_byte(col[2] * scale);
                        em.rgba[o + 3] = if r_night { 255 } else { 0 };
                    }
                }
            }
        }
    }
}

/// Builds a clean-room starter `MaterialPackManifest` listing every stock truck texture, track model texture,
/// and terrain surface kind in `render_data` (zero copyrighted pixels or geometry). Authors can edit the
/// generated JSON and drop sidecar `_N` / `_ORM` / `_E` PNGs into a `maps/` subfolder.
pub fn dump_track_material_template(track_sit: &str, r: &RenderData, stack: &MaterialLayerStack) -> MaterialPackManifest {
    let track_stem = asset_stem(track_sit);
    let mut rules = Vec::new();
    let mut seen_truck = BTreeSet::new();
    let mut seen_model = BTreeSet::new();
    let mut seen_tty = BTreeSet::new();

    // 1. Trucks and their part textures.
    for truck in &r.trucks {
        let truck_stem = asset_stem(&truck.file);
        // A destructible truck's parts are more of its body.
        let own = truck.parts.iter().map(|p| (p.role.as_str(), &p.model));
        for (role, model) in own.chain(truck.destructible.iter().filter_map(|p| Some(("body", p.model.as_ref()?)))) {
            let scope = match role {
                "body" => MaterialScope::TruckBody,
                r if r.starts_with("tire") => MaterialScope::TruckTire,
                r if r.starts_with("axle") => MaterialScope::TruckAxle,
                "driveshaft" => MaterialScope::TruckDriveshaft,
                _ => MaterialScope::TruckBody,
            };
            for mesh in &model.meshes {
                let tex_stem = asset_stem(&mesh.texture_name);
                if tex_stem.is_empty() || !seen_truck.insert((truck_stem.clone(), scope, tex_stem.clone())) {
                    continue;
                }
                let q = MaterialQuery {
                    scope,
                    track: Some(&track_stem),
                    truck: Some(&truck_stem),
                    model: Some(&model.name),
                    texture: Some(&tex_stem),
                    cutout: mesh.cutout,
                    blended: mesh.blended,
                    shiny: mesh.shiny,
                    foliage: mesh.translucency > 0.0,
                    ..Default::default()
                };
                let res = stack.resolve(&q);
                rules.push(MaterialRule {
                    name: format!("{truck_stem} / {tex_stem}"),
                    target: MaterialTarget {
                        scope,
                        truck: Some(truck_stem.clone()),
                        texture: Some(tex_stem),
                        ..Default::default()
                    },
                    layer: MaterialLayer {
                        preset: Some(res.preset),
                        roughness: Some(res.roughness),
                        metallic: Some(res.metallic),
                        clearcoat: Some(res.clearcoat),
                        normal_strength: Some(res.normal_strength),
                        ..Default::default()
                    },
                });
            }
        }
    }

    // 2. Track placed models.
    for obj in &r.objects {
        let Some(model) = r.models.get(obj.model) else { continue };
        let model_stem = asset_stem(&model.name);
        for mesh in &model.meshes {
            let tex_stem = asset_stem(&mesh.texture_name);
            if tex_stem.is_empty() || !seen_model.insert((model_stem.clone(), tex_stem.clone())) {
                continue;
            }
            let q = MaterialQuery { texture: Some(&tex_stem), ..mesh_query(MaterialScope::TrackModel, Some(&track_stem), None, Some(&model_stem), mesh) };
            let res = stack.resolve(&q);
            rules.push(MaterialRule {
                name: format!("{model_stem} / {tex_stem}"),
                target: MaterialTarget {
                    scope: MaterialScope::TrackModel,
                    track: Some(track_stem.clone()),
                    model: Some(model_stem.clone()),
                    texture: Some(tex_stem),
                    ..Default::default()
                },
                layer: MaterialLayer {
                    preset: Some(res.preset),
                    roughness: Some(res.roughness),
                    metallic: Some(res.metallic),
                    clearcoat: Some(res.clearcoat),
                    normal_strength: Some(res.normal_strength),
                    ..Default::default()
                },
            });
        }
    }

    // 3. Terrain: each surface kind on this track with its values, then each ground texture of that kind by its stem,
    // whose rule a pack can give maps or values of its own (an empty layer changes nothing).
    let atlas = &r.terrain.atlas;
    let mut seen_stem = BTreeSet::new();
    for &tty in &atlas.slot_values {
        let kind = tty_surface_kind(tty).to_string();
        if !seen_tty.insert(kind.clone()) {
            continue;
        }
        let q = MaterialQuery { scope: MaterialScope::Terrain, track: Some(&track_stem), tty_value: Some(tty), ..Default::default() };
        let res = stack.resolve(&q);
        rules.push(MaterialRule {
            name: format!("Terrain ({kind})"),
            target: MaterialTarget { scope: MaterialScope::Terrain, track: Some(track_stem.clone()), surface_kind: Some(kind.clone()), ..Default::default() },
            layer: MaterialLayer {
                preset: Some(res.preset),
                roughness: Some(res.roughness),
                metallic: Some(res.metallic),
                clearcoat: Some(res.clearcoat),
                normal_strength: Some(res.normal_strength),
                wet_roughness: Some(res.wet_roughness),
                ..Default::default()
            },
        });
        for (slot, &value) in atlas.slot_values.iter().enumerate() {
            let stem = atlas.slot_names.get(slot).map(|n| asset_stem(n)).unwrap_or_default();
            if tty_surface_kind(value) != kind || stem.is_empty() || !seen_stem.insert(stem.clone()) {
                continue;
            }
            rules.push(MaterialRule {
                name: format!("Terrain texture {stem} ({kind}, .TTY {value}, slot {slot})"),
                target: MaterialTarget { scope: MaterialScope::Terrain, track: Some(track_stem.clone()), texture: Some(stem), ..Default::default() },
                layer: MaterialLayer::default(),
            });
        }
    }

    MaterialPackManifest {
        name: format!("{track_stem} Material Layer Template"),
        author: String::new(),
        description: format!("Starter PBR material layer pack for {track_stem}. Drop original _N, _ORM, _R, _M, _AO, _E or _H PNGs in maps/."),
        priority: 10,
        rules,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 96x64 truck sheet in six 32x32 cells. Top: red paint carrying yellow lettering with a thin black outline,
    /// white paint, black paint. Bottom: tinted glass, a grille (2 px black slots between 3 px grey bars), blue paint.
    fn synthetic_truck_skin() -> Vec<u8> {
        let (w, h) = (96usize, 64usize);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let (lx, cell) = (x % 32, (x / 32, y / 32));
                let px = match cell {
                    (0, 0) if (8..12).contains(&lx) || (20..24).contains(&lx) => [255, 220, 0, 255], // lettering
                    (0, 0) if (12..14).contains(&lx) => [8, 8, 8, 255],                              // its outline
                    (0, 0) => [210, 30, 30, 255],                                                     // red paint
                    (1, 0) => [230, 232, 235, 255],                                                   // white paint
                    (2, 0) => [10, 10, 12, 255],                                                      // black paint
                    (0, 1) => [48, 52, 56, 255],                                                      // tinted glass
                    (1, 1) if lx % 5 < 2 => [10, 10, 12, 255],                                        // grille slot
                    (1, 1) => [150, 150, 155, 255],                                                   // grille bar
                    _ => [30, 60, 200, 255],                                                          // blue paint
                };
                rgba[(y * w + x) * 4..][..4].copy_from_slice(&px);
            }
        }
        rgba
    }

    /// A ground model's face keeps its .SRF's surface, and its shiny flag alone does not lacquer it (MTRIFIC.POD).
    #[test]
    fn a_track_models_mesh_asks_by_its_surface_and_shines_only_with_art() {
        let mesh = crate::render_data::ModelMesh { shiny: true, surface: Some(3), ..Default::default() };
        let q = mesh_query(MaterialScope::TrackModel, Some("T.SIT"), None, Some("HILL.BIN"), &mesh);
        assert_eq!((q.tty_value, q.shiny), (Some(3), false));
        let q = mesh_query(MaterialScope::TruckBody, None, Some("T.TRK"), Some("BODY.BIN"), &mesh);
        assert_eq!((q.tty_value, q.shiny), (None, true));
    }

    #[test]
    fn synthesizer_keeps_truck_paint_flat_and_glossy_and_finds_glass_and_grille_slots() {
        let skin = synthetic_truck_skin();
        let set = MaterialPackSet::default();
        let resolved = set.stack.resolve(&MaterialQuery { scope: MaterialScope::TruckBody, texture: Some("BFBODY.RAW"), ..Default::default() });
        let maps = set.build_pbr_maps("BFBODY", Some((96, 64, &skin)), &resolved, None, None);
        let normal = maps.normal.expect("synthesized normal");
        let orm = maps.orm.expect("synthesized orm");
        assert_eq!((normal.width, normal.height), (96, 64));
        assert_eq!((orm.width, orm.height), (96, 64));

        let n_at = |x: usize, y: usize| -> [f32; 3] {
            let o = (y * 96 + x) * 4;
            [0, 1, 2].map(|c| normal.rgba[o + c] as f32 / 255.0 * 2.0 - 1.0)
        };
        // Every synthesized normal must point out of the surface and be roughly unit length.
        for y in 0..64 {
            for x in 0..96 {
                let [nx, ny, nz] = n_at(x, y);
                assert!(nz > 0.1, "normal z must point outward: {nz}");
                let len = (nx * nx + ny * ny + nz * nz).sqrt();
                assert!((len - 1.0).abs() < 0.05, "normal should be unit length: {len}");
            }
        }
        // The lettering and its outline are paint, not shape: no relief follows them.
        for y in 4..28 {
            for x in 2..30 {
                let [nx, ny, _] = n_at(x, y);
                assert!(nx.abs() < 0.03 && ny.abs() < 0.03, "painted art must stay flat at ({x},{y}): {nx},{ny}");
            }
        }
        // The grille's slots sink in.
        assert!((34..62).any(|x| n_at(x, 48)[0].abs() > 0.1), "grille slots should have relief");

        let sample = |x: usize, y: usize| -> [u8; 4] {
            let o = (y * 96 + x) * 4;
            [orm.rgba[o], orm.rgba[o + 1], orm.rgba[o + 2], orm.rgba[o + 3]]
        };
        let red = sample(4, 16);
        assert!(red[0] == 255 && red[1] < 70 && red[2] < 20 && red[3] > 220, "solid gloss paint: {red:?}");
        // Lettering, outline, white, black and blue paint are the same gloss layer as the red, with no AO.
        for (what, x, y) in [("lettering", 10, 16), ("outline", 12, 16), ("outline", 13, 16), ("white", 48, 16), ("black", 80, 16), ("blue", 80, 48)] {
            let px = sample(x, y);
            assert_eq!(px, red, "{what} should be the same paint as the red: {px:?} vs {red:?}");
        }
        let glass = sample(16, 48);
        assert!(glass[1] < 35 && glass[3] > 220, "glass should be smooth with strong clearcoat: {glass:?}");
        let slot = sample(42, 48);
        assert!(slot[1] > 180 && slot[3] < 20 && slot[0] < 130, "a grille slot should be rough and occluded: {slot:?}");
        let bar = sample(45, 48);
        assert_eq!(bar, red, "a grille bar is paint: {bar:?}");
    }

    #[test]
    fn uv_region_overrides_rasterize_cleanly_over_orm_and_emissive() {
        let skin = synthetic_truck_skin();
        let pack = MaterialPackManifest::parse_json(
            r#"{
                "format": "omc-material-layer",
                "version": 1,
                "name": "Headlight Override",
                "rules": [{
                    "name": "Emissive headlight box",
                    "target": { "scope": "truck-body", "texture": "TESTSKIN" },
                    "layer": {
                        "regions": [{
                            "rect": [0.0, 0.0, 0.25, 0.25],
                            "preset": "emissive-lamp",
                            "emissiveColor": [1.0, 0.9, 0.7],
                            "emissiveStrength": 2.0,
                            "emissiveNightOnly": true
                        }]
                    }
                }]
            }"#,
        )
        .unwrap();
        let stack = MaterialLayerStack::new(vec![pack], true);
        let set = MaterialPackSet { packs: Vec::new(), stack, warnings: Vec::new(), enabled_filter: Vec::new() };
        let resolved = set.stack.resolve(&MaterialQuery { scope: MaterialScope::TruckBody, texture: Some("TESTSKIN.RAW"), ..Default::default() });
        let maps = set.build_pbr_maps("TESTSKIN", Some((96, 64, &skin)), &resolved, None, None);
        let em = maps.emissive.expect("emissive map created by UV region");
        // Pixel (2, 2) is inside [0, 0, 0.25, 0.25]; pixel (20, 20) is outside.
        let inside = &em.rgba[(2 * 96 + 2) * 4..(2 * 96 + 2) * 4 + 4];
        let outside = &em.rgba[(20 * 96 + 20) * 4..(20 * 96 + 20) * 4 + 4];
        assert!(inside[0] > 200 && inside[3] == 255, "inside region should emit at night: {inside:?}");
        assert_eq!(outside, &[0, 0, 0, 0], "outside region should stay dark");
    }

    #[test]
    fn external_pack_directory_loads_manifest_and_blocks_path_traversal() {
        let tmp = std::env::temp_dir().join(format!("omc-pbr-pack-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("maps")).unwrap();
        std::fs::write(
            tmp.join("pack.json"),
            r#"{"format":"omc-material-layer","version":1,"name":"Test Pack","priority":5,"rules":[]}"#,
        )
        .unwrap();
        std::fs::write(tmp.join("maps").join("test_n.tga"), b"").unwrap();
        let loaded = LoadedMaterialPack::load_dir(&tmp).unwrap();
        assert_eq!(loaded.manifest.name, "Test Pack");
        assert!(loaded.find_sidecar("TEST", "_N").is_some());
        assert!(loaded.resolve_file("../etc/passwd").is_none());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn height_to_normal_tilts_along_slope() {
        // Vertical ramp: height increases with x.
        let mut rgba = vec![0u8; 16 * 16 * 4];
        for y in 0..16 {
            for x in 0..16 {
                let v = (x * 16) as u8;
                let o = (y * 16 + x) * 4;
                rgba[o..o + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        let img = Image { width: 16, height: 16, rgba };
        let n = height_image_to_normal(&img, 2.0);
        // At interior pixel (8, 8), height increases to the right (+x), so normal tilts left (nx < 0 -> r < 128).
        let o = (8 * 16 + 8) * 4;
        assert!(n.rgba[o] < 120, "expected left-tilted normal, got r={}", n.rgba[o]);
        assert!(n.rgba[o + 2] > 128, "expected outward z, got b={}", n.rgba[o + 2]);
    }

    #[test]
    fn shipped_example_material_pack_parses_cleanly() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/material-pack");
        let pack = LoadedMaterialPack::load_dir(&dir).expect("example pack must parse");
        assert_eq!(pack.manifest.format, omc_rules::materials::MATERIAL_PACK_FORMAT);
        assert!(pack.manifest.rules.len() >= 5);
    }

    /// The stock packs' sources (the openmtm2.github.io repository's `materials/src`, packed into MATERIALS.POD there):
    /// `OMC_MATERIALS_SRC`, else that repository checked out beside this one. None (the tests that read them skip) when
    /// neither is there: the packs are not part of OpenMetalCrush.
    fn stock_packs() -> Option<PathBuf> {
        let dir = std::env::var_os("OMC_MATERIALS_SRC")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../openmtm2.github.io/materials/src"));
        if dir.is_dir() {
            Some(dir)
        } else {
            eprintln!("skipped: no stock material packs at {} (OMC_MATERIALS_SRC)", dir.display());
            None
        }
    }

    /// A pack in a mounted POD (`MATERIALS\\<pack>\\`, MATERIALS.POD) is found with its maps, which decode; a pack of
    /// its name on disk takes its place, and the packs named in the settings filter it out. None is built in.
    #[test]
    fn a_pack_in_a_mounted_pod_is_found() {
        use crate::pod_set::{BytesSource, Mount, PodSet};
        use openphotex::pod::{parse_pod, write_pod1, Pod1Entry};
        // A pack of one rule and one map: a 1x1 uncompressed 32-bit TGA, a flat normal.
        let dir = std::env::temp_dir().join(format!("omc-pod-pack-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        let manifest = br#"{"format":"omc-material-layer","version":1,"name":"pod-pack","rules":[
            {"target":{"scope":"track-model","texture":"SIGN"},"layer":{"preset":"wood","normalMap":"maps/SIGN_N.tga"}}]}"#;
        let tga = [&[0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 32, 0x28][..], &[255, 128, 128, 255]].concat();
        std::fs::write(dir.join("pack.json"), manifest).unwrap();
        std::fs::write(dir.join("maps").join("SIGN_N.tga"), &tga).unwrap();
        let disk = LoadedMaterialPack::load_dir(&dir).expect("the pack parses");
        let map_rel = "maps/SIGN_N.tga";
        let entries = vec![
            Pod1Entry { name: "MATERIALS\\P\\PACK.JSON", data: manifest, palette_name: None },
            Pod1Entry { name: "MATERIALS\\P\\MAPS\\SIGN_N.TGA", data: &tga, palette_name: None },
        ];
        let bytes = write_pod1("test", &entries).unwrap();
        let vfs = PodSet::new(vec![Mount { name: "MATERIALS.POD".into(), archive: parse_pod(&bytes).unwrap(), family: None, game: None, source: Box::new(BytesSource(bytes)) }]);

        assert!(MaterialPackSet::discover(&[], &[], &[], false).packs.is_empty(), "no pack is built in");
        let mut set = MaterialPackSet::discover(&[], &[], &[], false);
        set.add_pod_packs(&vfs);
        assert_eq!(set.packs.len(), 1);
        let pack = &set.packs[0];
        assert_eq!(pack.manifest.name, disk.manifest.name);
        assert_eq!(pack.manifest.rules.len(), disk.manifest.rules.len());
        let file = pack.resolve_file(map_rel).expect("the map is in the pack");
        assert!(MaterialPackSet::load_pack_image(file).is_some(), "{map_rel} does not decode");

        let mut replaced = MaterialPackSet::discover(&[], &[dir.clone()], &[], false);
        replaced.add_pod_packs(&vfs);
        assert_eq!(replaced.packs.len(), 1);
        assert!(!replaced.packs[0].root.starts_with("<pod>"));
        let mut filtered = MaterialPackSet::discover(&[], &[], &["another-pack".into()], false);
        filtered.add_pod_packs(&vfs);
        assert!(filtered.packs.is_empty());
        let mut kept = MaterialPackSet::discover(&[], &[], &[disk.manifest.name.clone()], false);
        kept.add_pod_packs(&vfs);
        assert_eq!(kept.packs.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every stock pack (each folder of the site's `materials/src` with a `pack.json`, packed into MATERIALS.POD by its
    /// `pack-materials.mjs`; `stock_packs`) is sound: it parses under a name no other pack has, every file of its `maps/`
    /// decodes and is used (named by a rule, or the
    /// sidecar of a texture a rule names), every map a rule names is in the pack, a rule's normal, ORM and emissive maps
    /// are one size (and square for a terrain rule), every normal (a `_N` map or one a rule names as its `normalMap`)
    /// points outward with unit length, a `mapFeet` is a length, and its maps stay within 4 MiB. A ground terrain rule's
    /// normal map, at the rule's strength, is no steeper than `GROUND_SLOPE_MAX` (root mean square): how far its slopes
    /// spread is how far its sheen spreads, and the ground's kinds meet without one glittering beside the next.
    #[test]
    fn every_stock_pack_is_sound() {
        /// The steepest root mean square slope (rise over run) a ground terrain rule's normal map draws at its strength:
        /// tussocks, clods and gravel at about 0.6, packed dirt and sand from 0.15.
        const GROUND_SLOPE_MAX: f32 = 0.7;
        let Some(root) = stock_packs() else { return };
        let mut dirs: Vec<PathBuf> =
            std::fs::read_dir(&root).unwrap().filter_map(|e| e.ok().map(|e| e.path())).filter(|d| d.join("pack.json").is_file()).collect();
        dirs.sort();
        let mut names = BTreeSet::new();
        for dir in &dirs {
            let folder = dir.file_name().unwrap().to_string_lossy().into_owned();
            let pack = LoadedMaterialPack::load_dir(dir).unwrap_or_else(|e| panic!("{e}"));
            assert!(names.insert(pack.manifest.name.to_ascii_lowercase()), "{folder}: pack name {:?} used twice", pack.manifest.name);
            assert_eq!(pack.manifest.format, omc_rules::materials::MATERIAL_PACK_FORMAT, "{folder}");
            assert!(!pack.manifest.rules.is_empty(), "{folder} has no rules");

            let maps: Vec<&String> = pack.files.keys().filter(|k| k.starts_with("maps/")).collect();
            let bytes: usize = maps.iter().filter_map(|k| match &pack.files[*k] { FileSource::Disk(p) => std::fs::metadata(p).ok().map(|m| m.len() as usize), FileSource::Pod(..) => None }).sum();
            assert!(bytes <= 4 << 20, "{folder}: maps take {bytes} bytes, over 4 MiB");
            let mut images = HashMap::new();
            for rel in &maps {
                let file = pack.resolve_file(rel).unwrap_or_else(|| panic!("{folder}/{rel} not in the pack"));
                let img = MaterialPackSet::load_pack_image(file).unwrap_or_else(|| panic!("{folder}/{rel} does not decode"));
                images.insert(rel.to_string(), img);
            }

            let mut used = BTreeSet::new();
            let mut normals = BTreeSet::new();
            let mut slopes: HashMap<String, f32> = HashMap::new();
            for rule in &pack.manifest.rules {
                let l = &rule.layer;
                if let Some(key) = l.normal_map.as_deref().and_then(sanitize_rel_path) {
                    normals.insert(key);
                }
                let mut size = |path: &Option<String>| {
                    let path = path.as_ref()?;
                    let key = sanitize_rel_path(path).filter(|k| images.contains_key(k));
                    let key = key.unwrap_or_else(|| panic!("{folder}: rule {:?} names {path}, not in the pack", rule.name));
                    let size = (images[&key].width, images[&key].height);
                    used.insert(key);
                    Some(size)
                };
                let sized = [size(&l.normal_map), size(&l.orm_map), size(&l.emissive_map)];
                for path in [&l.roughness_map, &l.metallic_map, &l.ao_map, &l.clearcoat_map, &l.height_map] {
                    size(path);
                }
                let sized: Vec<_> = sized.into_iter().flatten().collect();
                assert!(sized.windows(2).all(|w| w[0] == w[1]), "{folder}: rule {:?} maps differ in size: {sized:?}", rule.name);
                // A terrain map repeats over a square (the tile, or `mapFeet` each way): it is square too.
                if rule.target.scope == MaterialScope::Terrain {
                    assert!(sized.iter().all(|(w, h)| w == h), "{folder}: terrain rule {:?} maps are not square: {sized:?}", rule.name);
                }
                if let Some(feet) = l.map_feet {
                    assert!(feet.is_finite() && feet > 0.0, "{folder}: rule {:?} mapFeet {feet} is not a length", rule.name);
                }
                let ground = l.preset.is_none_or(SurfacePreset::is_ground);
                if let (MaterialScope::Terrain, true, Some(key)) = (rule.target.scope, ground, l.normal_map.as_deref().and_then(sanitize_rel_path)) {
                    let rms = *slopes.entry(key.clone()).or_insert_with(|| {
                        let px = images[&key].rgba.as_chunks::<4>().0;
                        let n = px.len().max(1) as f32;
                        let sum: f32 = px
                            .iter()
                            .map(|p| {
                                let [x, y, z] = [p[0], p[1], p[2]].map(|c| c as f32 / 255.0 * 2.0 - 1.0);
                                (x * x + y * y) / z.max(0.05).powi(2)
                            })
                            .sum();
                        (sum / n).sqrt()
                    });
                    let strength = l.normal_strength.or(l.preset.map(|p| ResolvedMaterial::from_preset(p).normal_strength)).unwrap_or(1.0);
                    assert!(
                        rms * strength <= GROUND_SLOPE_MAX,
                        "{folder}: terrain rule {:?} draws {key} at a slope of {:.2} (map {rms:.2} x strength {strength}), over {GROUND_SLOPE_MAX}",
                        rule.name,
                        rms * strength
                    );
                }
            }
            for rel in &maps {
                if used.contains(rel.as_str()) {
                    continue;
                }
                let name = Path::new(rel.as_str()).file_stem().unwrap().to_string_lossy().into_owned();
                let sidecar = name.rsplit_once('_').filter(|(_, suffix)| ["n", "h", "orm", "ao", "r", "m", "c", "e"].contains(suffix));
                let named = sidecar.is_some_and(|(stem, _)| pack.manifest.rules.iter().any(|r| r.target.names_texture(Some(stem))));
                assert!(named, "{folder}/{rel} is used by no rule");
            }
            for (rel, img) in &images {
                if !(rel.ends_with("_n.png") || rel.ends_with("_n.tga") || normals.contains(rel.as_str())) {
                    continue;
                }
                for px in img.rgba.chunks_exact(4) {
                    let [nx, ny, nz] = [px[0], px[1], px[2]].map(|c| c as f32 / 255.0 * 2.0 - 1.0);
                    assert!(nz > 0.05, "{folder}/{rel}: a normal points inward ({nz})");
                    let len = (nx * nx + ny * ny + nz * nz).sqrt();
                    assert!((len - 1.0).abs() < 0.08, "{folder}/{rel}: a normal is not unit length ({len})");
                }
            }
        }
    }

    /// A truck's own pack does not lend its sidecar maps to other trucks: a stem its rules name only for one truck
    /// gets its maps on that truck alone, while a pack with no rule naming the stem still serves its sidecar.
    #[test]
    fn a_pack_lends_its_sidecars_only_where_its_rules_match() {
        let tmp = std::env::temp_dir().join(format!("omc-sidecar-scope-{}", std::process::id()));
        let maps_only = tmp.join("maps-only");
        let truck_pack = tmp.join("truck-pack");
        // A 1x1 uncompressed 32-bit TGA, top-left origin: a flat normal.
        let tga = [&[0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 32, 0x28][..], &[255, 128, 128, 255]].concat();
        for (dir, manifest, map) in [
            (&maps_only, r#"{"format":"omc-material-layer","version":1,"name":"maps-only","rules":[]}"#, "OTHERTEX_N.tga"),
            (
                &truck_pack,
                r#"{"format":"omc-material-layer","version":1,"name":"truck-pack","priority":25,"rules":[
                    {"target":{"scope":"truck-tire","truck":"ONE","texture":"TIRETEX"},"layer":{"preset":"rubber"}}]}"#,
                "TIRETEX_N.tga",
            ),
        ] {
            std::fs::create_dir_all(dir.join("maps")).unwrap();
            std::fs::write(dir.join("pack.json"), manifest).unwrap();
            std::fs::write(dir.join("maps").join(map), &tga).unwrap();
        }
        let packs = vec![LoadedMaterialPack::load_dir(&maps_only).unwrap(), LoadedMaterialPack::load_dir(&truck_pack).unwrap()];
        let set = MaterialPackSet::new(packs, false);
        let normal = |truck: &str, texture: &str| {
            let q = MaterialQuery { scope: MaterialScope::TruckTire, truck: Some(truck), texture: Some(texture), ..Default::default() };
            set.build_pbr_maps(texture, None, &set.stack.resolve(&q), None, None).normal.is_some()
        };
        assert!(normal("ONE", "TIRETEX"));
        assert!(!normal("TWO", "TIRETEX"), "the truck pack's tire map leaked to another truck");
        assert!(normal("TWO", "OTHERTEX"), "a pack with no rule naming the stem serves its sidecar");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn shipped_snakebite_pbr_pack_resolves_and_decodes_all_maps() {
        let Some(root) = stock_packs() else { return };
        let dir = root.join("snakebite-pbr");
        let pack = LoadedMaterialPack::load_dir(&dir).expect("snakebite-pbr pack must parse");
        assert_eq!(pack.manifest.format, omc_rules::materials::MATERIAL_PACK_FORMAT);
        assert_eq!(pack.manifest.rules.len(), 2);

        let stack = MaterialLayerStack::new(vec![pack.manifest.clone()], false);
        let set = MaterialPackSet { packs: vec![pack], stack, warnings: Vec::new(), enabled_filter: Vec::new() };

        // The body sheets only: the tail and marker lamps are on sheet 1. The truck's tires and running gear are
        // the shared packs'.
        let cases = [(MaterialScope::TruckBody, "SNAKBIT1", true), (MaterialScope::TruckBody, "SNAKBIT2", false)];
        let tire = set.stack.resolve(&MaterialQuery {
            scope: MaterialScope::TruckTire,
            truck: Some("SNAKEBIT"),
            texture: Some("16GRYL1"),
            ..Default::default()
        });
        assert!(set.build_pbr_maps("16GRYL1", None, &tire, None, None).normal.is_none(), "tires are not this pack's");

        for (scope, stem, expect_emissive) in cases {
            let resolved = set.stack.resolve(&MaterialQuery {
                scope,
                truck: Some("SNAKEBIT"),
                texture: Some(stem),
                ..Default::default()
            });
            let maps = set.build_pbr_maps(stem, None, &resolved, None, None);
            let normal = maps.normal.unwrap_or_else(|| panic!("{stem} normal map missing"));
            let orm = maps.orm.unwrap_or_else(|| panic!("{stem} ORM map missing"));
            assert_eq!((normal.width, normal.height), (orm.width, orm.height), "{stem} map size mismatch");
            assert!(normal.width >= 256, "{stem} normal map should be high-res");

            // Verify every pixel normal points outward (+Z) and is roughly unit length.
            for px in normal.rgba.chunks_exact(4) {
                let nx = px[0] as f32 / 255.0 * 2.0 - 1.0;
                let ny = px[1] as f32 / 255.0 * 2.0 - 1.0;
                let nz = px[2] as f32 / 255.0 * 2.0 - 1.0;
                assert!(nz > 0.05, "{stem} normal z must point outward: {nz}");
                let len = (nx * nx + ny * ny + nz * nz).sqrt();
                assert!((len - 1.0).abs() < 0.08, "{stem} normal should be unit length: {len}");
            }

            if expect_emissive {
                let em = maps.emissive.unwrap_or_else(|| panic!("{stem} emissive map missing"));
                assert_eq!((em.width, em.height), (normal.width, normal.height));
                assert!(em.rgba.chunks_exact(4).any(|p| p[0] > 0 || p[1] > 0 || p[2] > 0), "{stem} emissive empty");
            } else {
                assert!(maps.emissive.is_none(), "{stem} should not have an emissive map");
            }
        }
    }
}
