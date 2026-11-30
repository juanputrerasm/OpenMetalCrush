//! Text in the game's bitmap fonts, ported from OpenMTM2 `src/render/bitmap-text.js` (`drawText`, `textWidth`,
//! `glyphFor`, `wrapText`) and `fontSpacing` of `src/worker/bitmap-font.js`. The sheet is a mask, tinted as it is drawn.

use super::draw::Image;
use std::collections::HashMap;

/// bitmap-text.js `SYSTEM_FONT_SIZE`: OpenMTM2's own font's size as a share of the bitmap font's line.
const SYSTEM_FONT_SIZE: f32 = 0.86;

/// A glyph's box on the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Glyph {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// A font ready to draw: its glyphs and its sheet as a white image whose alpha is the mask.
#[derive(Debug, Clone)]
pub struct Font {
    pub glyphs: HashMap<u32, Glyph>,
    pub line_height: u32,
    pub sheet: Image,
    /// Options' "OpenMTM2 font in-game" (bitmap-text.js `useSystemFont`, `systemFontFor`): drawn in OpenMTM2's own
    /// font (`OMTM2_FONT`, the menus' body family) at this size in font pixels, centred in the bitmap font's line;
    /// `None` for the bitmap sheet.
    pub vector: Option<f32>,
}

impl Font {
    /// From a parsed sheet (`omc_assets::ui_art::BitmapFont`'s parts).
    pub fn new(id: u64, width: u32, height: u32, line_height: u32, glyphs: impl IntoIterator<Item = (u32, Glyph)>, mask: &[u8]) -> Font {
        let mut rgba = vec![255u8; (width * height * 4) as usize];
        for (i, &m) in mask.iter().enumerate().take((width * height) as usize) {
            rgba[i * 4 + 3] = m;
        }
        Font { glyphs: glyphs.into_iter().collect(), line_height, sheet: Image::new(id, width, height, rgba), vector: None }
    }

    /// `systemFontFor`: OpenMTM2's own font standing for a bitmap font whose line is `line_height` sheet pixels, its
    /// size 0.86 of that (`SYSTEM_FONT_SIZE`, at least 6).
    pub fn system(line_height: u32) -> Font {
        let size = ((line_height as f32 * SYSTEM_FONT_SIZE).round()).max(6.0);
        Font { glyphs: HashMap::new(), line_height, sheet: Image::new(0, 0, 0, Vec::new()), vector: Some(size) }
    }

    /// The vector font's style at `scale` window pixels a font pixel (`vectorFont`).
    pub fn vector_style(&self, scale: f32) -> Option<super::ttf::Style> {
        self.vector.map(|size| super::ttf::Style { family: super::ttf::Family::Body, px: size * scale, weight: 400, italic: false, spacing: 0.0 })
    }

    /// `measureVector`: the vector text's width in window pixels at `scale`.
    pub fn vector_width(&self, text: &str, scale: f32) -> Option<f32> {
        let style = self.vector_style(scale)?;
        Some(super::ttf::SystemFonts::shared().map_or(text.chars().count() as f32 * style.px * 0.5, |f| f.width(&style, text)))
    }

    /// `fontSpacing`: the width of a space and the gap between glyphs.
    pub fn spacing(&self) -> (u32, u32) {
        (((self.line_height as f64) * 0.4).round() as u32, 1)
    }

    /// `glyphFor`: the character's own glyph, else its letter without the accent, else the missing-glyph box.
    pub fn glyph(&self, ch: char) -> Option<Glyph> {
        if let Some(g) = self.glyphs.get(&(ch as u32)) {
            return Some(*g);
        }
        let bare = bare_letter(ch);
        if bare != ch {
            if let Some(g) = self.glyphs.get(&(bare as u32)) {
                return Some(*g);
            }
        }
        self.glyphs.get(&0x7f).copied()
    }

    /// `textWidth` in font pixels.
    pub fn width(&self, text: &str) -> u32 {
        if let Some(w) = self.vector_width(text, 1.0) {
            return w.round() as u32;
        }
        let (space, gap) = self.spacing();
        let mut w = 0;
        for ch in text.chars() {
            if ch == ' ' {
                w += space;
            } else if let Some(g) = self.glyph(ch) {
                w += g.w + gap;
            }
        }
        w.saturating_sub(gap)
    }

    /// `wrapText`: lines no wider than `max` font pixels (a single longer word stays whole).
    pub fn wrap(&self, text: &str, max: u32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split_whitespace() {
            let trial = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && self.width(&trial) > max {
                lines.push(std::mem::replace(&mut line, word.to_string()));
            } else {
                line = trial;
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }

    /// The text cut to `max` font pixels with "..." when it is longer (a table cell's ellipsis).
    pub fn ellipsize(&self, text: &str, max: u32) -> String {
        if self.width(text) <= max {
            return text.to_string();
        }
        let mut out: String = text.to_string();
        while !out.is_empty() && self.width(&format!("{out}...")) > max {
            out.pop();
        }
        format!("{}...", out.trim_end())
    }
}

/// The letter without its accent (`ch.normalize("NFD")[0]`), for the Latin-1 letters.
fn bare_letter(ch: char) -> char {
    match ch {
        'À'..='Å' => 'A',
        'Ç' => 'C',
        'È'..='Ë' => 'E',
        'Ì'..='Ï' => 'I',
        'Ñ' => 'N',
        'Ò'..='Ö' => 'O',
        'Ù'..='Ü' => 'U',
        'Ý' => 'Y',
        'à'..='å' => 'a',
        'ç' => 'c',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ñ' => 'n',
        'ò'..='ö' => 'o',
        'ù'..='ü' => 'u',
        'ý' | 'ÿ' => 'y',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> Font {
        let glyphs = [('A' as u32, Glyph { x: 0, y: 0, w: 5, h: 10 }), ('b' as u32, Glyph { x: 5, y: 0, w: 4, h: 10 }), (0x7f, Glyph { x: 9, y: 0, w: 3, h: 10 })];
        Font::new(1, 16, 16, 10, glyphs, &[0; 256])
    }

    #[test]
    fn widths_spaces_and_missing_glyphs() {
        let f = font();
        assert_eq!(f.spacing(), (4, 1));
        assert_eq!(f.width("Ab"), 5 + 1 + 4);
        assert_eq!(f.width("A b"), 5 + 1 + 4 + 4);
        assert_eq!(f.width("Á"), 5);
        assert_eq!(f.width("?"), 3);
        assert_eq!(f.width(""), 0);
    }

    #[test]
    fn wrapping() {
        let f = font();
        assert_eq!(f.wrap("A A A", 16), ["A A", "A"]);
        assert_eq!(f.wrap("AAAA", 3), ["AAAA"]);
        assert!(f.width(&f.ellipsize("AAAAAAAA", 30)) <= 30);
    }
}
