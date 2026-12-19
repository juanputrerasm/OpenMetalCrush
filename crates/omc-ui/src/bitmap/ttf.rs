//! The menus' text in the system's fonts, as OpenMTM2's page writes it (`styles/base.css`, `styles/screens.css`): the
//! body in `"Trebuchet MS", "Segoe UI", system-ui, sans-serif`, the stage's buttons and labels in `Arial, sans-serif`,
//! and the screen titles in `"League Spartan", "Arial Black", Arial, sans-serif`; the in-game text, with "OpenMTM2 font
//! in-game" or when the archives hold no bitmap font, in `"Russo One", "Trebuchet MS", ...` (render/bitmap-text.js
//! `OMTM2_FONT`, v0.8.0). League Spartan and Russo One are built in, as OpenMTM2 serves its own copies; the others are read from the system where they are installed. A family that is missing
//! falls through its list as the browser's does, and a face the family lacks is synthesised as the browser does (a
//! slanted or thickened regular).
//!
//! Glyphs are rasterised with ab_glyph at the window's own pixel size, kept in one alpha atlas and drawn as tinted quads
//! whose image id is filled in when the frame is finished (`Ui::finish`), since the atlas may grow during the frame.

use super::draw::{Image, Quad};
use ab_glyph::{point, Font as _, FontVec, GlyphId, PxScale, VariableFont};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// The image id the text quads carry until the frame's atlas is known (`Ui::finish` puts the atlas's own id in).
pub const PENDING_ATLAS: u64 = u64::MAX - 0x7474;

/// A CSS font-family list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// `"Trebuchet MS", "Segoe UI", system-ui, sans-serif` (base.css `:root`).
    Body,
    /// `Arial, sans-serif` (screens.css `.stage-button`, `.stage-label`, `.race-track-table th`).
    Arial,
    /// `"League Spartan", "Arial Black", Arial, sans-serif` (base.css `--font-heading`).
    Heading,
    /// `"Russo One", "Trebuchet MS", "Segoe UI", system-ui, sans-serif` (render/bitmap-text.js `OMTM2_FONT`): the
    /// in-game text in OpenMTM2's own font.
    Game,
}

/// A CSS font: family, size in stage pixels, weight, style and letter-spacing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub family: Family,
    pub px: f32,
    /// The CSS `font-weight`: 400, 700 (`bold`) or the title's 800.
    pub weight: u16,
    pub italic: bool,
    pub spacing: f32,
}

impl Style {
    pub const fn new(family: Family, px: f32, bold: bool, italic: bool) -> Style {
        Style { family, px, weight: if bold { 700 } else { 400 }, italic, spacing: 0.0 }
    }

    pub const fn spaced(self, spacing: f32) -> Style {
        Style { spacing, ..self }
    }

    pub const fn weighted(self, weight: u16) -> Style {
        Style { weight, ..self }
    }

    pub const fn bold(&self) -> bool {
        self.weight >= 600
    }
}

/// The weights the menus ask for.
const WEIGHTS: [u16; 3] = [400, 700, 800];

/// One family of a CSS list: its four faces' file names (regular, bold, italic, bold italic), lower case, the first
/// found taken. `heavy`: a single face of one weight that serves every weight (Arial Black). `wght`: a variable font
/// whose weight is its `wght` axis. `embedded`: the family's own files built into the program (League Spartan, as
/// OpenMTM2 serves its copy), one after the other as its `@font-face` unicode ranges are.
struct Entry {
    files: [&'static [&'static str]; 4],
    heavy: bool,
    wght: bool,
    embedded: &'static [&'static [u8]],
}

const TREBUCHET: Entry = Entry {
    files: [&["trebuchet ms.ttf", "trebuc.ttf"], &["trebuchet ms bold.ttf", "trebucbd.ttf"], &["trebuchet ms italic.ttf", "trebucit.ttf"], &["trebuchet ms bold italic.ttf", "trebucbi.ttf"]],
    heavy: false,
    wght: false,
    embedded: &[],
};
const SEGOE_UI: Entry = Entry { files: [&["segoeui.ttf"], &["segoeuib.ttf"], &["segoeuii.ttf"], &["segoeuiz.ttf"]], heavy: false, wght: false, embedded: &[] };
/// `system-ui` on macOS (on Windows it is Segoe UI, already above it).
const SYSTEM_UI: Entry = Entry { files: [&["sfns.ttf"], &[], &["sfnsitalic.ttf"], &[]], heavy: false, wght: true, embedded: &[] };
/// Arial, or on Linux the metric-compatible Liberation Sans that fontconfig puts in its place.
const ARIAL: Entry = Entry {
    files: [
        &["arial.ttf", "liberationsans-regular.ttf"],
        &["arial bold.ttf", "arialbd.ttf", "liberationsans-bold.ttf"],
        &["arial italic.ttf", "ariali.ttf", "liberationsans-italic.ttf"],
        &["arial bold italic.ttf", "arialbi.ttf", "liberationsans-bolditalic.ttf"],
    ],
    heavy: false,
    wght: false,
    embedded: &[],
};
const ARIAL_BLACK: Entry = Entry { files: [&["arial black.ttf", "ariblk.ttf"], &[], &[], &[]], heavy: true, wght: false, embedded: &[] };
/// League Spartan (SIL OFL 1.1, `assets/fonts/OFL.txt`): OpenMTM2's `assets/fonts/league-spartan-latin*.woff2` as
/// TrueType, built in; the Latin file first, then the Latin Extended one (base.css `@font-face`).
const LEAGUE_SPARTAN: Entry = Entry {
    files: [&[], &[], &[], &[]],
    heavy: false,
    wght: true,
    embedded: &[include_bytes!("../../../../assets/fonts/league-spartan-latin.ttf"), include_bytes!("../../../../assets/fonts/league-spartan-latin-ext.ttf")],
};
/// Russo One (SIL OFL 1.1, `assets/fonts/russo-one-OFL.txt`): OpenMTM2's in-game font, one static regular face, built
/// in (base.css `@font-face`); bold is synthesised as the browser does.
const RUSSO_ONE: Entry = Entry { files: [&[], &[], &[], &[]], heavy: false, wght: false, embedded: &[include_bytes!("../../../../assets/fonts/russo-one.ttf")] };
/// The generic `sans-serif` where the named families are all missing.
const SANS_SERIF: Entry = Entry {
    files: [
        &["arial.ttf", "dejavusans.ttf", "liberationsans-regular.ttf", "freesans.ttf"],
        &["arial bold.ttf", "arialbd.ttf", "dejavusans-bold.ttf", "liberationsans-bold.ttf", "freesansbold.ttf"],
        &["arial italic.ttf", "ariali.ttf", "dejavusans-oblique.ttf", "liberationsans-italic.ttf", "freesansoblique.ttf"],
        &["arial bold italic.ttf", "arialbi.ttf", "dejavusans-boldoblique.ttf", "liberationsans-bolditalic.ttf", "freesansboldoblique.ttf"],
    ],
    heavy: false,
    wght: false,
    embedded: &[],
};

fn stack(family: Family) -> &'static [Entry] {
    match family {
        Family::Body => &[TREBUCHET, SEGOE_UI, SYSTEM_UI, SANS_SERIF],
        Family::Arial => &[ARIAL, SANS_SERIF],
        Family::Heading => &[LEAGUE_SPARTAN, ARIAL_BLACK, ARIAL, SANS_SERIF],
        Family::Game => &[RUSSO_ONE, TREBUCHET, SEGOE_UI, SYSTEM_UI, SANS_SERIF],
    }
}

/// The folders the system keeps its fonts in.
fn font_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut dirs = Vec::new();
    if cfg!(target_os = "macos") {
        dirs.extend(["/System/Library/Fonts", "/Library/Fonts"].map(PathBuf::from));
        dirs.extend(home.map(|h| h.join("Library/Fonts")));
    } else if cfg!(windows) {
        let windir = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        dirs.push(windir.join("Fonts"));
        dirs.extend(std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join(r"Microsoft\Windows\Fonts")));
    } else {
        dirs.extend(["/usr/share/fonts", "/usr/local/share/fonts"].map(PathBuf::from));
        dirs.extend(home.iter().flat_map(|h| [h.join(".local/share/fonts"), h.join(".fonts")]));
    }
    dirs
}

/// Every font file under the folders, by its lower-case file name (the first found kept).
fn index_files() -> HashMap<String, PathBuf> {
    fn walk(dir: &Path, depth: u32, out: &mut HashMap<String, PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 4 {
                    walk(&p, depth + 1, out);
                }
            } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                out.entry(name.to_lowercase()).or_insert(p);
            }
        }
    }
    let mut out = HashMap::new();
    for d in font_dirs() {
        walk(&d, 0, &mut out);
    }
    out
}

struct Face {
    font: FontVec,
    upem: f32,
    ascent: f32,
    descent: f32,
    gap: f32,
}

impl Face {
    fn load(path: &Path, wght: Option<f32>) -> Option<Face> {
        Face::from_bytes(std::fs::read(path).ok()?, wght)
    }

    fn from_bytes(bytes: Vec<u8>, wght: Option<f32>) -> Option<Face> {
        let mut font = FontVec::try_from_vec_and_index(bytes, 0).ok()?;
        if let Some(w) = wght {
            font.set_variation(b"wght", w);
        }
        let upem = font.units_per_em()?;
        Some(Face { ascent: font.ascent_unscaled() / upem, descent: -font.descent_unscaled() / upem, gap: font.line_gap_unscaled().max(0.0) / upem, upem, font })
    }

    fn scale(&self, px: f32) -> PxScale {
        PxScale::from(px * self.font.height_unscaled() / self.upem)
    }
}

/// A face picked for a style, with what the browser synthesises over it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Pick {
    face: usize,
    fake_bold: bool,
    fake_italic: bool,
}

/// A glyph in the atlas: its box there and where it sits from the pen at the baseline, window pixels.
#[derive(Debug, Clone, Copy)]
struct Cached {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    left: i32,
    top: i32,
}

struct Atlas {
    width: u32,
    height: u32,
    alpha: Vec<u8>,
    /// The shelf being filled: its top, its height, and the next free x.
    shelf: (u32, u32, u32),
    /// By face, glyph, size and blur (both in quarter window pixels).
    glyphs: HashMap<(Pick, u16, u32, u32), Option<Cached>>,
    generation: u64,
    image: Option<Image>,
}

const ATLAS_WIDTH: u32 = 1024;
const ATLAS_MAX_HEIGHT: u32 = 4096;

impl Atlas {
    fn new() -> Atlas {
        Atlas { width: ATLAS_WIDTH, height: 512, alpha: vec![0; (ATLAS_WIDTH * 512) as usize], shelf: (0, 0, 0), glyphs: HashMap::new(), generation: 0, image: None }
    }

    /// Room for a `w` x `h` glyph, the atlas grown (or, full, emptied) when it has none.
    fn place(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w + 1 > self.width {
            return None;
        }
        let (mut top, mut shelf_h, mut x) = self.shelf;
        if x + w + 1 > self.width {
            top += shelf_h;
            shelf_h = 0;
            x = 0;
        }
        while top + h + 1 > self.height {
            if self.height >= ATLAS_MAX_HEIGHT {
                // Full: start again (the glyphs come back as they are drawn).
                *self = Atlas { generation: self.generation + 1, ..Atlas::new() };
                return self.place(w, h);
            }
            self.height *= 2;
            self.alpha.resize((self.width * self.height) as usize, 0);
        }
        self.shelf = (top, shelf_h.max(h + 1), x + w + 1);
        Some((x, top))
    }

    fn image(&mut self) -> Image {
        if let Some(i) = &self.image {
            return i.clone();
        }
        let mut rgba = vec![255u8; self.alpha.len() * 4];
        for (i, a) in self.alpha.iter().enumerate() {
            rgba[i * 4 + 3] = *a;
        }
        let img = Image::new(PENDING_ATLAS - 1 - (self.generation % 0xffff_ffff), self.width, self.height, rgba);
        self.image = Some(img.clone());
        img
    }
}

/// The system's fonts for the menus' three families.
pub struct SystemFonts {
    faces: Vec<Face>,
    picks: HashMap<(Family, u16, bool), Vec<Pick>>,
    atlas: Mutex<Atlas>,
}

impl std::fmt::Debug for SystemFonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SystemFonts({} faces)", self.faces.len())
    }
}

/// The pen position of each character and the face drawing it.
struct Laid {
    pick: Pick,
    glyph: GlyphId,
    x: f32,
}

impl SystemFonts {
    /// The system's fonts, read once; `None` when none of the families (nor a sans-serif) is installed.
    pub fn shared() -> Option<Arc<SystemFonts>> {
        static FONTS: OnceLock<Option<Arc<SystemFonts>>> = OnceLock::new();
        FONTS.get_or_init(|| SystemFonts::load().map(Arc::new)).clone()
    }

    fn load() -> Option<SystemFonts> {
        let files = index_files();
        let mut faces = Vec::new();
        let mut loaded: HashMap<(PathBuf, u32), Option<usize>> = HashMap::new();
        let mut face_of = |key: PathBuf, wght: Option<f32>, bytes: Option<&'static [u8]>| -> Option<usize> {
            *loaded.entry((key.clone(), wght.map(|w| w as u32).unwrap_or(0))).or_insert_with(|| {
                let f = match bytes {
                    Some(b) => Face::from_bytes(b.to_vec(), wght)?,
                    None => Face::load(&key, wght)?,
                };
                faces.push(f);
                Some(faces.len() - 1)
            })
        };
        let mut picks = HashMap::new();
        for family in [Family::Body, Family::Arial, Family::Heading, Family::Game] {
            for weight in WEIGHTS {
                for italic in [false, true] {
                    let bold = weight >= 600;
                    let mut chain = Vec::new();
                    for entry in stack(family) {
                        // A built-in family: a variable one's files at the weight, a static one's thickened for bold;
                        // slanted when italic is asked.
                        for (i, bytes) in entry.embedded.iter().enumerate() {
                            let wght = entry.wght.then_some(weight as f32);
                            if let Some(face) = face_of(PathBuf::from(format!("embedded:{family:?}:{i}")), wght, Some(bytes)) {
                                chain.push(Pick { face, fake_bold: bold && !entry.wght && !entry.heavy, fake_italic: italic });
                            }
                        }
                        let find = |slot: usize| entry.files[slot].iter().find_map(|n| files.get(*n)).cloned();
                        let (regular, bold_face, italic_face, both) = (find(0), find(1), find(2), find(3));
                        if regular.is_none() && bold_face.is_none() {
                            continue;
                        }
                        let wants_bold = bold && !entry.heavy;
                        let wght = entry.wght.then_some(weight as f32);
                        // The face nearest the style, and what is left to synthesise.
                        let (path, fake_bold, fake_italic, wght) = match (wants_bold, italic) {
                            (true, true) => match (&both, &bold_face, &italic_face) {
                                (Some(p), _, _) => (p.clone(), false, false, None),
                                (None, Some(p), _) => (p.clone(), false, true, None),
                                (None, None, Some(p)) if entry.wght => (p.clone(), false, false, wght),
                                (None, None, Some(p)) => (p.clone(), true, false, None),
                                _ if entry.wght => (regular.clone().unwrap(), false, true, wght),
                                _ => (regular.clone().unwrap(), true, true, None),
                            },
                            (true, false) => match (&bold_face, &regular) {
                                (Some(p), _) => (p.clone(), false, false, None),
                                (None, Some(p)) if entry.wght => (p.clone(), false, false, wght),
                                (None, Some(p)) => (p.clone(), true, false, None),
                                _ => continue,
                            },
                            (false, true) => match (&italic_face, &regular) {
                                (Some(p), _) => (p.clone(), false, false, wght),
                                (None, Some(p)) => (p.clone(), false, true, wght),
                                (None, None) => (bold_face.clone().unwrap(), false, true, None),
                            },
                            (false, false) => (regular.clone().or(bold_face.clone()).unwrap(), false, false, wght),
                        };
                        if let Some(face) = face_of(path, wght, None) {
                            chain.push(Pick { face, fake_bold, fake_italic });
                        }
                    }
                    if !chain.is_empty() {
                        picks.insert((family, weight, italic), chain);
                    }
                }
            }
        }
        if picks.is_empty() {
            return None;
        }
        Some(SystemFonts { faces, picks, atlas: Mutex::new(Atlas::new()) })
    }

    fn chain(&self, s: &Style) -> &[Pick] {
        // Every family ends in sans-serif, so a style missing here has no font at all; fall back to any.
        let weight = WEIGHTS.iter().copied().min_by_key(|w| w.abs_diff(s.weight)).unwrap_or(400);
        self.picks.get(&(s.family, weight, s.italic)).or_else(|| self.picks.values().next()).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// The first font of the list (the one whose metrics set the line).
    fn primary(&self, s: &Style) -> Option<&Face> {
        self.chain(s).first().map(|p| &self.faces[p.face])
    }

    /// CSS `line-height: normal` in stage pixels.
    pub fn line_height(&self, s: &Style) -> f32 {
        self.primary(s).map(|f| (f.ascent + f.descent + f.gap) * s.px).unwrap_or(s.px * 1.2)
    }

    /// The baseline below the top of a `line_height` line, stage pixels.
    fn baseline(&self, s: &Style) -> f32 {
        self.primary(s).map(|f| (f.gap / 2.0 + f.ascent) * s.px).unwrap_or(s.px)
    }

    /// Each character's face and pen position (stage pixels from the text's start), and the text's width.
    fn lay_out(&self, s: &Style, text: &str) -> (Vec<Laid>, f32) {
        let chain = self.chain(s);
        let mut out = Vec::with_capacity(text.len());
        let mut x = 0.0f32;
        let mut prev: Option<(Pick, GlyphId)> = None;
        for ch in text.chars() {
            if ch.is_control() {
                continue;
            }
            // The first font of the list that has the character (the browser's fallback per character).
            let Some(&pick) = chain.iter().find(|p| self.faces[p.face].font.glyph_id(ch).0 != 0).or(chain.first()) else { break };
            let face = &self.faces[pick.face];
            let glyph = face.font.glyph_id(ch);
            let k = s.px / face.upem;
            if let Some((pp, pg)) = prev {
                if pp.face == pick.face {
                    x += face.font.kern_unscaled(pg, glyph) * k;
                }
            }
            out.push(Laid { pick, glyph, x });
            x += face.font.h_advance_unscaled(glyph) * k + s.spacing;
            prev = Some((pick, glyph));
        }
        // CSS letter-spacing follows every character, the last one too (it counts in the width).
        (out, x)
    }

    /// The text's width in stage pixels.
    pub fn width(&self, s: &Style, text: &str) -> f32 {
        self.lay_out(s, text).1
    }

    /// The glyph rasterised at `size` window pixels to the em, in the atlas.
    fn glyph(&self, atlas: &mut Atlas, pick: Pick, glyph: GlyphId, size: f32, blur: f32) -> Option<Cached> {
        let key = (pick, glyph.0, (size * 4.0).round() as u32, (blur * 4.0).round() as u32);
        if let Some(c) = atlas.glyphs.get(&key) {
            return *c;
        }
        let made = self.rasterise(pick, glyph, size).map(|g| if blur > 0.0 { blurred(g, blur) } else { g }).and_then(|(w, h, left, top, alpha)| {
            let (x, y) = atlas.place(w, h)?;
            for row in 0..h {
                let at = ((y + row) * atlas.width + x) as usize;
                atlas.alpha[at..at + w as usize].copy_from_slice(&alpha[(row * w) as usize..((row + 1) * w) as usize]);
            }
            atlas.image = None;
            atlas.generation += 1;
            Some(Cached { x, y, w, h, left, top })
        });
        atlas.glyphs.insert(key, made);
        made
    }

    /// The glyph's coverage, `(w, h, left, top, alpha)`, its box from the pen at the baseline.
    fn rasterise(&self, pick: Pick, glyph: GlyphId, size: f32) -> Option<(u32, u32, i32, i32, Vec<u8>)> {
        let face = &self.faces[pick.face];
        let outlined = face.font.outline_glyph(glyph.with_scale_and_position(face.scale(size), point(0.0, 0.0)))?;
        let b = outlined.px_bounds();
        let (mut w, h) = (b.width() as u32, b.height() as u32);
        if w == 0 || h == 0 {
            return None;
        }
        let (mut left, top) = (b.min.x as i32, b.min.y as i32);
        let mut alpha = vec![0u8; (w * h) as usize];
        outlined.draw(|x, y, c| {
            if x < w && y < h {
                alpha[(y * w + x) as usize] = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        // Synthetic bold: the strokes thickened by about 1/24 of the size (Skia's fake bold).
        if pick.fake_bold {
            let extra = (size / 24.0).round().max(1.0) as u32;
            let nw = w + extra;
            let mut out = vec![0u8; (nw * h) as usize];
            for y in 0..h {
                for x in 0..nw {
                    let mut m = 0u8;
                    for d in 0..=extra {
                        if x >= d && x - d < w {
                            m = m.max(alpha[(y * w + x - d) as usize]);
                        }
                    }
                    out[(y * nw + x) as usize] = m;
                }
            }
            alpha = out;
            w = nw;
        }
        // Synthetic italic: the rows above the baseline slid right by a quarter of their height (a 14 degree slant).
        if pick.fake_italic {
            const SKEW: f32 = 0.25;
            let shift = |row: u32| -((top + row as i32) as f32 + 0.5) * SKEW;
            let (lo, hi) = (shift(h - 1).min(shift(0)), shift(h - 1).max(shift(0)));
            let base = lo.floor();
            let nw = w + (hi - base).ceil() as u32 + 1;
            let mut out = vec![0u8; (nw * h) as usize];
            for y in 0..h {
                let s = shift(y) - base;
                let (whole, frac) = (s.floor() as u32, s.fract());
                for x in 0..w {
                    let a = alpha[(y * w + x) as usize] as f32;
                    let i = (y * nw + x + whole) as usize;
                    out[i] = (out[i] as f32 + a * (1.0 - frac)).min(255.0) as u8;
                    out[i + 1] = (out[i + 1] as f32 + a * frac).min(255.0) as u8;
                }
            }
            alpha = out;
            w = nw;
            left += base as i32;
        }
        Some((w, h, left, top, alpha))
    }

    /// The text's quads, its line's top left at `(x, y)` stage pixels, at `scale` window pixels per stage pixel and
    /// `offset` the stage's place in the window. The quads name `PENDING_ATLAS`; the width in stage pixels.
    #[allow(clippy::too_many_arguments)]
    /// `blur`: a text-shadow's blur radius in stage pixels (0 for the text itself).
    pub fn draw(&self, s: &Style, text: &str, x: f32, y: f32, scale: f32, offset: [f32; 2], color: [u8; 4], clip: Option<[f32; 4]>, blur: f32, out: &mut Vec<Quad>) -> f32 {
        let (laid, width) = self.lay_out(s, text);
        let size = s.px * scale;
        let baseline = (offset[1] + (y + self.baseline(s)) * scale).round();
        let mut atlas = self.atlas.lock().unwrap_or_else(|e| e.into_inner());
        for l in laid {
            let Some(g) = self.glyph(&mut atlas, l.pick, l.glyph, size, blur * scale) else { continue };
            let pen = (offset[0] + (x + l.x) * scale).round();
            let dst = [pen + g.left as f32, baseline + g.top as f32, g.w as f32, g.h as f32];
            out.push(Quad { rotate_ccw: false, image: PENDING_ATLAS, src: [g.x as f32, g.y as f32, g.w as f32, g.h as f32], dst, color, smooth: false, clip });
        }
        width
    }

    /// The atlas as it is now, for the frame's text quads.
    pub fn atlas_image(&self) -> Image {
        self.atlas.lock().unwrap_or_else(|e| e.into_inner()).image()
    }
}

/// The glyph's coverage spread as a CSS text-shadow blurs it: a Gaussian of sigma half the blur radius (`radius`, window
/// pixels), the box grown to hold it.
fn blurred((w, h, left, top, alpha): (u32, u32, i32, i32, Vec<u8>), radius: f32) -> (u32, u32, i32, i32, Vec<u8>) {
    let sigma = (radius / 2.0).max(0.3);
    let pad = (sigma * 3.0).ceil() as i32;
    let kernel: Vec<f32> = (-pad..=pad).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = kernel.iter().sum();
    let (nw, nh) = (w as i32 + 2 * pad, h as i32 + 2 * pad);
    let src = |x: i32, y: i32| if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 { alpha[(y as u32 * w + x as u32) as usize] as f32 } else { 0.0 };
    // Across, then down.
    let mut across = vec![0f32; (nw * nh) as usize];
    for y in 0..nh {
        for x in 0..nw {
            across[(y * nw + x) as usize] = kernel.iter().enumerate().map(|(k, kv)| kv * src(x - pad + k as i32 - pad, y - pad)).sum::<f32>() / sum;
        }
    }
    let mut out = vec![0u8; (nw * nh) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let v: f32 = kernel.iter().enumerate().map(|(k, kv)| {
                let yy = y + k as i32 - pad;
                if yy >= 0 && yy < nh { kv * across[(yy * nw + x) as usize] } else { 0.0 }
            }).sum::<f32>() / sum;
            out[(y * nw + x) as usize] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
    (nw as u32, nh as u32, left - pad, top - pad, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_atlas_packs_and_grows() {
        let mut a = Atlas::new();
        let first = a.place(10, 20).unwrap();
        let second = a.place(10, 20).unwrap();
        assert_eq!(first, (0, 0));
        assert_eq!(second, (11, 0));
        for _ in 0..2000 {
            a.place(30, 30).unwrap();
        }
        assert!(a.height > 512);
        assert!(a.place(ATLAS_WIDTH + 5, 10).is_none());
    }

    #[test]
    fn system_text_measures_when_a_font_is_there() {
        // Machines without any of the families (a bare CI image) have nothing to measure.
        let Some(f) = SystemFonts::shared() else { return };
        let s = Style::new(Family::Body, 13.0, false, false);
        let w = f.width(&s, "Driver Check-in");
        assert!(w > 60.0 && w < 130.0, "{w}");
        assert!(f.width(&Style::new(Family::Arial, 20.0, true, true), "GO") > f.width(&Style::new(Family::Arial, 13.0, true, true), "GO"));
        let lh = f.line_height(&s);
        assert!(lh > 13.0 && lh < 20.0, "{lh}");
        let mut quads = Vec::new();
        f.draw(&s, "Ab", 0.0, 0.0, 2.0, [0.0, 0.0], [255; 4], None, 0.0, &mut quads);
        let mut soft = Vec::new();
        f.draw(&s, "A", 0.0, 0.0, 2.0, [0.0, 0.0], [0, 0, 0, 255], None, 3.0, &mut soft);
        assert!(soft[0].dst[2] > quads[0].dst[2]);
        assert_eq!(quads.len(), 2);
        assert!(quads.iter().all(|q| q.image == PENDING_ATLAS));
        assert_ne!(f.atlas_image().id, PENDING_ATLAS);
    }
}
