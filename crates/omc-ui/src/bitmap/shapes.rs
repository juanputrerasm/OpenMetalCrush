//! The page's rounded boxes as images: a CSS box with `border-radius`, a 1 px border, a flat or top-to-bottom
//! `linear-gradient` background and the stage buttons' inset highlight (`box-shadow: inset 0 1px 0`), drawn at the
//! window's own pixel size with antialiased corners (a rounded-rectangle distance field) and kept while it is drawn.
//! The renderer's 2D layer draws it as any other picture.

use super::draw::Image;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// A box's look, in window pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxLook {
    pub radius: f32,
    pub border: f32,
    /// The background at the top and at the bottom (the same for a flat one), sRGB with alpha.
    pub top: [u8; 4],
    pub bottom: [u8; 4],
    pub edge: [u8; 4],
    /// `inset 0 1px 0` of this colour inside the border, its thickness in window pixels (0 for none).
    pub highlight: ([u8; 4], f32),
}

type Key = (u32, u32, [u32; 3], [[u8; 4]; 4]);

fn cache() -> &'static Mutex<HashMap<Key, Image>> {
    static C: OnceLock<Mutex<HashMap<Key, Image>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The box `w` x `h` window pixels as an image.
pub fn rounded_box(w: u32, h: u32, look: &BoxLook) -> Image {
    let (w, h) = (w.max(1), h.max(1));
    let q = |v: f32| (v * 8.0).round() as u32;
    let key: Key = (w, h, [q(look.radius), q(look.border), q(look.highlight.1)], [look.top, look.bottom, look.edge, look.highlight.0]);
    let mut c = cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = c.get(&key) {
        return i.clone();
    }
    // A few hundred boxes at most are ever on screen; a window resize starts the set again.
    if c.len() > 512 {
        c.clear();
    }
    let img = draw_box(w, h, look, id_of(&key));
    c.insert(key, img.clone());
    img
}

fn id_of(key: &Key) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    // Clear of the art's and the fonts' ids (those count down from the top or up from 0).
    (hasher.finish() >> 2) | (1 << 61)
}

/// Distance from the point to a rounded rectangle centred on the origin with half size `b` (negative inside).
fn sd_round_box(p: [f32; 2], b: [f32; 2], r: f32) -> f32 {
    let qx = p[0].abs() - b[0] + r;
    let qy = p[1].abs() - b[1] + r;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

fn draw_box(w: u32, h: u32, look: &BoxLook, id: u64) -> Image {
    let (fw, fh) = (w as f32, h as f32);
    let r = look.radius.min(fw / 2.0).min(fh / 2.0).max(0.0);
    let half = [fw / 2.0, fh / 2.0];
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let mix = |a: [u8; 4], b: [u8; 4], t: f32| -> [f32; 4] { std::array::from_fn(|i| a[i] as f32 + (b[i] as f32 - a[i] as f32) * t) };
    for y in 0..h {
        let t = if h > 1 { (y as f32 + 0.5) / fh } else { 0.0 };
        let mut fill = mix(look.top, look.bottom, t);
        // The inset highlight: a line just inside the top border.
        let hy = y as f32 + 0.5 - look.border;
        if look.highlight.1 > 0.0 && hy >= 0.0 && hy < look.highlight.1 {
            let a = look.highlight.0[3] as f32 / 255.0;
            for c in 0..3 {
                fill[c] += (look.highlight.0[c] as f32 - fill[c]) * a;
            }
        }
        for x in 0..w {
            let p = [x as f32 + 0.5 - half[0], y as f32 + 0.5 - half[1]];
            let d = sd_round_box(p, half, r);
            let outer = (0.5 - d).clamp(0.0, 1.0);
            let inner = if look.border > 0.0 { (0.5 - (d + look.border)).clamp(0.0, 1.0) } else { outer };
            let ring = (outer - inner).max(0.0);
            let (fa, ea) = (fill[3] / 255.0 * inner, look.edge[3] as f32 / 255.0 * ring);
            let a = fa + ea;
            if a <= 0.0 {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            for c in 0..3 {
                rgba.push(((fill[c] * fa + look.edge[c] as f32 * ea) / a).round().clamp(0.0, 255.0) as u8);
            }
            rgba.push((a * 255.0).round().clamp(0.0, 255.0) as u8);
        }
    }
    Image::new(id, w, h, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_cut_and_the_middle_is_filled() {
        let look = BoxLook { radius: 8.0, border: 1.0, top: [255, 0, 0, 255], bottom: [0, 0, 255, 255], edge: [0, 255, 0, 255], highlight: ([0; 4], 0.0) };
        let img = rounded_box(40, 20, &look);
        let px = |x: u32, y: u32| &img.rgba[((y * 40 + x) * 4) as usize..((y * 40 + x) * 4 + 4) as usize];
        assert_eq!(px(0, 0)[3], 0);
        assert_eq!(px(20, 0), [0, 255, 0, 255]);
        assert!(px(20, 2)[0] > px(20, 17)[0]);
        assert_eq!(rounded_box(40, 20, &look).id, img.id);
    }
}
