//! Classic 8-bit texture palettes by OpenPhotex's JSTrackViewer ranking. Ports OpenMTM2
//! `src/worker/palette-resolver.js` (`createPaletteResolver`).
//!
//! OpenPhotex's `palette_candidates` takes one archive, so the view's visible entries are merged into one
//! (`PodSet::merged_archive`); the candidates are read back by path through the view, keeping first-match lookup.
//! Resolved palettes are kept by kind and stem for the build, and the resolver may be used from several threads.

use crate::pod_set::PodSet;
use openphotex::pod::PodEntry;
use openphotex::texture::act::decode_act_palette;
use openphotex::texture::bundled_palettes::bundled_palette;
use openphotex::texture::palette_rank::{palette_candidates, texture_stem, PaletteCandidate, PaletteCandidateOptions, PaletteTextureKind};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// A decoded 768-byte RGB palette.
pub type Palette = Arc<Vec<u8>>;

/// The palettes of one view and origin ("MTM1", "MTM2", "CPR"), with the level's own palette when there is one.
pub struct PaletteResolver {
    vfs: PodSet,
    origin: String,
    track: Option<Palette>,
    cache: Mutex<HashMap<String, Option<Palette>>>,
}

impl PaletteResolver {
    /// `createPaletteResolver(vfs, origin, trackPalette)`.
    pub fn new(vfs: &PodSet, origin: &str, track_palette: Option<&[u8]>) -> Self {
        Self {
            vfs: vfs.clone(),
            origin: origin.into(),
            track: track_palette.map(|p| Arc::new(p.to_vec())),
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// The palette for a texture (`resolve(...).palette`): the first candidate that decodes to a full palette.
    /// `raw_entry` is the texture's own entry when the caller has found it (its POD1 palette name counts).
    pub fn palette_for(&self, texture_name: &str, raw_entry: Option<&PodEntry>, kind: PaletteTextureKind) -> Option<Palette> {
        let key = format!("{}:{}", if kind == PaletteTextureKind::Terrain { "terrain" } else { "model" }, texture_stem(texture_name));
        if let Some(hit) = self.cache.lock().unwrap().get(&key) {
            return hit.clone();
        }
        let archive = self.vfs.merged_archive();
        let options = PaletteCandidateOptions {
            origin: Some(self.origin.clone()),
            automatic: Some(true),
            kind,
            track_palette: self.track.is_some(),
        };
        let mut found = None;
        for candidate in palette_candidates(archive, texture_name, raw_entry, &options) {
            let palette = match candidate {
                PaletteCandidate::Track => self.track.clone().filter(|p| p.len() >= 768),
                PaletteCandidate::Bundled { bundled } => decode_act_palette(bundled_palette(bundled)).map(Arc::new),
                PaletteCandidate::PodMetadata { entry: None, bundled, .. } => {
                    bundled.and_then(|b| decode_act_palette(bundled_palette(b))).map(Arc::new)
                }
                PaletteCandidate::PodMetadata { entry: Some(e), .. }
                | PaletteCandidate::SameStem { entry: e }
                | PaletteCandidate::Archive { entry: e }
                | PaletteCandidate::SameFolder { entry: e } => {
                    self.vfs.read(&e.normalized_name).ok().flatten().and_then(|b| decode_act_palette(&b)).map(Arc::new)
                }
            };
            if let Some(p) = palette.filter(|p| p.len() >= 768) {
                found = Some(p);
                break;
            }
        }
        self.cache.lock().unwrap().insert(key, found.clone());
        found
    }

    pub fn vfs(&self) -> &PodSet {
        &self.vfs
    }
}
