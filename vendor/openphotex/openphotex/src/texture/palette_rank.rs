//! Ports `src/texture/palette-rank.ts`: choosing the `.ACT` palette for an 8-bit `.RAW` texture.
//!
//! MTM2 mostly ships a same-stem palette beside each texture, but TV, Fury3, Hellbender, MTM1 and a fair number
//! of CPR and MTM2 assets have no same-name palette at all, and a texture handed the wrong palette does not fail,
//! it renders in the wrong colours. Ranked, highest first:
//!
//! 1. A same-stem `.ACT` beside the texture: a direct statement, never overridden.
//! 2. The palette named in the POD1 entry metadata (`PodEntry::palette_name`). Named but not packed,
//!    METALCR2.ACT is standard enough to supply from the bundled copy.
//! 3. The archive's own METALCR2.ACT, then its VGA.ACT; its copy beats a bundled one (CPR's METALCR2 is not
//!    MTM1's).
//! 4. The bundled palettes.
//! 5. Any other `.ACT` in the texture's own folder, offered but never chosen automatically.
//!
//! With a known game (origin), the bundled palette for that game is selected outright, and the level's own
//! palette (the `.SIT`/`.LVL` ACT slot) joins the chain. In MTM1, MTM2 and CPR shared object art is authored
//! against METALCR2, so for a MODEL texture the shared palette outranks the track palette (ROCKQRY's CKBOX,
//! STRTGRN and STRTRED). MTM2 terrain joins that ranking: a tile with no same-stem `.ACT` is stock art drawn in
//! METALCR2's grey ramp (CRAZY98's start line and bridge sides came out blue speckle otherwise). MTM1's levels
//! name their palette on purpose (Arizona's DEMO.ACT), so they keep theirs. The flight games are the other way
//! round: one global palette, named by the `.LVL`, real data out of the archive, so it outranks anything bundled.

use super::bundled_palettes::BundledPaletteId;
use crate::pod::{find_pod_entry_by_title, normalize_pod_path, pod_path_title, PodArchive, PodEntry};
use crate::text::js_trim;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

/// The game a texture belongs to, as the level files name it. `PaletteOrigin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaletteOrigin {
    Mtm1,
    Mtm2,
    Cpr,
    TvF3,
    Tv,
    F3,
    Hb,
}

impl PaletteOrigin {
    /// The origin for a level file's game name (`"MTM1"`, `"TV/F3"`, ...); `None` for any other string.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "MTM1" => Self::Mtm1,
            "MTM2" => Self::Mtm2,
            "CPR" => Self::Cpr,
            "TV/F3" => Self::TvF3,
            "TV" => Self::Tv,
            "F3" => Self::F3,
            "HB" => Self::Hb,
            _ => return None,
        })
    }
}

/// Which ranking a texture follows when the origin is known. `PaletteTextureKind`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaletteTextureKind {
    #[default]
    Model,
    Terrain,
}

/// One palette a texture could be drawn with. `PaletteCandidate`. It serializes as the TypeScript object with
/// each entry written as its directory index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteCandidate<'a> {
    /// Rule 1.
    SameStem { entry: &'a PodEntry },
    /// Rule 2. `entry` `None` with `bundled` set is METALCR2 named but not packed; neither set is unresolved.
    PodMetadata { name: String, entry: Option<&'a PodEntry>, bundled: Option<BundledPaletteId> },
    /// Rule 3.
    Archive { entry: &'a PodEntry },
    /// The level's own palette; only with a known origin and `track_palette`.
    Track,
    /// Rule 4.
    Bundled { bundled: BundledPaletteId },
    /// Rule 5; never in an automatic chain.
    SameFolder { entry: &'a PodEntry },
}

impl PaletteCandidate<'_> {
    /// The TypeScript `source` string.
    pub fn source(&self) -> &'static str {
        match self {
            Self::SameStem { .. } => "same-stem",
            Self::PodMetadata { .. } => "pod-metadata",
            Self::Archive { .. } => "archive",
            Self::Track => "track",
            Self::Bundled { .. } => "bundled",
            Self::SameFolder { .. } => "same-folder",
        }
    }
}

impl Serialize for PaletteCandidate<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("source", self.source())?;
        match self {
            Self::SameStem { entry } | Self::Archive { entry } | Self::SameFolder { entry } => {
                map.serialize_entry("entry", &entry.index)?;
            }
            Self::PodMetadata { name, entry, bundled } => {
                map.serialize_entry("name", name)?;
                map.serialize_entry("entry", &entry.map(|e| e.index))?;
                map.serialize_entry("bundled", bundled)?;
            }
            Self::Track => {}
            Self::Bundled { bundled } => map.serialize_entry("bundled", bundled)?,
        }
        map.end()
    }
}

/// `PaletteCandidateOptions`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaletteCandidateOptions {
    /// The texture's game. Without it the result is a ranked picker list; with it, an automatic chain. Another
    /// game's name still gives a chain: MTM1's bundled METALCR2, flight ranking.
    pub origin: Option<String>,
    /// An automatic chain even without an origin; defaults to whether `origin` is given.
    pub automatic: Option<bool>,
    pub kind: PaletteTextureKind,
    /// Whether the caller holds the level's own palette; adds a `Track` candidate.
    pub track_palette: bool,
}

/// Where a texture's sibling files are looked for, in order, before any folder by name. `TEXTURE_SIBLING_DIRS`.
pub const TEXTURE_SIBLING_DIRS: [&str; 5] = ["ART/", "MODELS/", "DATA/", "TEXTURES/", ""];

/// The bundled palette each game's art is authored against. `BUNDLED_PALETTE_BY_ORIGIN`.
pub fn bundled_palette_by_origin(origin: PaletteOrigin) -> BundledPaletteId {
    match origin {
        PaletteOrigin::Mtm1 | PaletteOrigin::Mtm2 => BundledPaletteId::Metalcr2Mtm1,
        PaletteOrigin::Cpr => BundledPaletteId::Metalcr2Cpr,
        PaletteOrigin::Hb => BundledPaletteId::VgaHB,
        PaletteOrigin::Tv | PaletteOrigin::F3 | PaletteOrigin::TvF3 => BundledPaletteId::VgaTV,
    }
}

/// `SHARED_MODEL_PALETTE`: the games whose model art is authored against the shared METALCR2.
fn shared_model_palette(origin: PaletteOrigin) -> bool {
    matches!(origin, PaletteOrigin::Mtm1 | PaletteOrigin::Mtm2 | PaletteOrigin::Cpr)
}

/// A texture's name without folder or extension, upper-cased: `art\Rd4a.raw` is `RD4A`. `textureStem`.
pub fn texture_stem(name: &str) -> String {
    let title = pod_path_title(name);
    match title.rfind('.') {
        Some(dot) => title[..dot].to_string(),
        None => title,
    }
}

/// `<stem><ext>` for a texture: first in the usual art folders, in `TEXTURE_SIBLING_DIRS` order, then anywhere
/// by file name. `ext` includes the dot. `findTextureSibling`.
pub fn find_texture_sibling<'a>(archive: &'a PodArchive, name: &str, ext: &str) -> Option<&'a PodEntry> {
    let stem = texture_stem(name);
    if stem.is_empty() {
        return None;
    }
    let target = stem + &ext.to_uppercase();
    for dir in TEXTURE_SIBLING_DIRS {
        let key = format!("{dir}{target}");
        if let Some(hit) = archive.entries.iter().find(|e| e.normalized_name == key) {
            return Some(hit);
        }
    }
    find_pod_entry_by_title(archive, &target)
}

/// The palettes a `.RAW` texture could be drawn with, best first. `paletteCandidates`.
///
/// `name` is the name the texture is referred to by, and `entry` its archive entry when the caller has it (rule 2
/// lives in the entry; without it the texture's `.RAW` sibling is looked up). Candidates name entries and bundled
/// palettes rather than holding bytes: the caller reads them, and should skip one shorter than 768 bytes.
///
/// Without an origin the list is for a person to choose from: every rule, all four bundled palettes and the
/// same-folder palettes, with no entry listed twice (entries are compared by identity, as the TypeScript `Set`
/// does). With an origin it is an automatic chain: one bundled palette, the track palette when there is one, and
/// no same-folder guesses.
pub fn palette_candidates<'a>(
    archive: &'a PodArchive,
    name: &str,
    entry: Option<&'a PodEntry>,
    options: &PaletteCandidateOptions,
) -> Vec<PaletteCandidate<'a>> {
    let origin = options.origin.as_deref();
    let automatic = options.automatic.unwrap_or(origin.is_some());
    let mut out = Vec::new();
    let entry = entry.or_else(|| find_texture_sibling(archive, name, ".RAW"));

    let same_stem = find_texture_sibling(archive, name, ".ACT");
    if let Some(e) = same_stem {
        out.push(PaletteCandidate::SameStem { entry: e });
    }

    let metadata_name = entry.and_then(|e| e.palette_name.as_deref()).map_or("", js_trim).to_string();
    let mut metadata_entry = None;
    if metadata_name.to_uppercase().ends_with(".ACT") {
        metadata_entry = find_pod_entry_by_title(archive, &metadata_name);
        let bundled = (metadata_entry.is_none() && metadata_name.to_uppercase() == "METALCR2.ACT")
            .then_some(BundledPaletteId::Metalcr2Mtm1);
        out.push(PaletteCandidate::PodMetadata { name: metadata_name, entry: metadata_entry, bundled });
    }

    let archive_metal = find_pod_entry_by_title(archive, "METALCR2.ACT");
    let archive_vga = find_pod_entry_by_title(archive, "VGA.ACT");

    if automatic {
        let archive_palette = archive_metal.or(archive_vga).map(|e| PaletteCandidate::Archive { entry: e });
        let known = origin.and_then(PaletteOrigin::from_name);
        let bundled = PaletteCandidate::Bundled {
            bundled: known.map_or(BundledPaletteId::Metalcr2Mtm1, bundled_palette_by_origin),
        };
        let track = options.track_palette.then_some(PaletteCandidate::Track);
        let shared_first = (options.kind == PaletteTextureKind::Model && known.is_some_and(shared_model_palette))
            || (options.kind == PaletteTextureKind::Terrain && known == Some(PaletteOrigin::Mtm2));
        if shared_first {
            out.extend(archive_palette);
            out.push(bundled);
            out.extend(track);
        } else {
            out.extend(track);
            out.extend(archive_palette);
            out.push(bundled);
        }
        return out;
    }

    let mut listed: Vec<&PodEntry> = [same_stem, metadata_entry].into_iter().flatten().collect();
    let is_listed = |listed: &[&PodEntry], e: &PodEntry| listed.iter().any(|l| std::ptr::eq(*l, e));
    for e in [archive_metal, archive_vga].into_iter().flatten() {
        if !is_listed(&listed, e) {
            out.push(PaletteCandidate::Archive { entry: e });
            listed.push(e);
        }
    }
    for id in super::bundled_palettes::BUNDLED_PALETTE_IDS {
        out.push(PaletteCandidate::Bundled { bundled: id });
    }

    let folder = folder_of(&match entry {
        Some(e) => e.normalized_name.clone(),
        None => normalize_pod_path(name),
    })
    .to_string();
    for e in &archive.entries {
        if !e.title.ends_with(".ACT") || is_listed(&listed, e) {
            continue;
        }
        if folder_of(&e.normalized_name) == folder {
            out.push(PaletteCandidate::SameFolder { entry: e });
        }
    }
    out
}

/// `normalizedName.replace(/\/[^/]+$/, "")`: the path without its last component, when it has a folder and a
/// non-empty last component.
fn folder_of(normalized_name: &str) -> &str {
    match normalized_name.rfind('/') {
        Some(slash) if slash + 1 < normalized_name.len() => &normalized_name[..slash],
        _ => normalized_name,
    }
}
