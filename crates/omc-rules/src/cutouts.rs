//! Cut-out pictures (a tree, a fence, a truss): texels of one palette entry are see-through (OpenMTM2
//! `src/game/cutouts.js`, docs/VISUALS.md "Light"). Pure.

/// Gives the see-through texels of a cut-out picture the colour of the picture beside them (`bleedCutout`). A cut-out's
/// background is one palette entry, black as often as not, and a filtered texture blends it into the picture's edge: a
/// dark line round every leaf. `passes` carry the picture's own colour that many texels out (3 in OpenMTM2), which is as
/// far as filtering reaches. Only colours change: what is see-through stays so. The picture repeats, so its edges are
/// neighbours. In place; a buffer that is not `width * height * 4` bytes is left alone.
pub fn bleed_cutout(rgba: &mut [u8], width: u32, height: u32, passes: u32) {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || rgba.len() != w * h * 4 {
        return;
    }
    let mut solid: Vec<bool> = (0..w * h).map(|i| rgba[i * 4 + 3] >= 128).collect();
    for _ in 0..passes {
        let mut next = solid.clone();
        for y in 0..h {
            for x in 0..w {
                let at = y * w + x;
                if solid[at] {
                    continue;
                }
                let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
                for dy in [h - 1, 0, 1] {
                    for dx in [w - 1, 0, 1] {
                        let o = ((y + dy) % h) * w + (x + dx) % w;
                        if !solid[o] {
                            continue;
                        }
                        r += rgba[o * 4] as u32;
                        g += rgba[o * 4 + 1] as u32;
                        b += rgba[o * 4 + 2] as u32;
                        n += 1;
                    }
                }
                if n == 0 {
                    continue;
                }
                // Math.round of a non-negative mean.
                let mean = |s: u32| ((s as f64 / n as f64) + 0.5).floor() as u8;
                rgba[at * 4] = mean(r);
                rgba[at * 4 + 1] = mean(g);
                rgba[at * 4 + 2] = mean(b);
                next[at] = true;
            }
        }
        solid = next;
    }
}

#[cfg(test)]
mod tests {
    //! tests/cutouts.test.mjs's cases.
    use super::bleed_cutout;

    /// An image from rows of letters: `G` a solid green texel, `R` a solid red one, `.` see-through black.
    fn picture(rows: &[&str]) -> (Vec<u8>, u32, u32) {
        let (w, h) = (rows[0].len(), rows.len());
        let mut rgba = vec![0u8; w * h * 4];
        for (y, row) in rows.iter().enumerate() {
            for (x, c) in row.chars().enumerate() {
                let t = match c {
                    'G' => [0, 200, 0, 255],
                    'R' => [200, 0, 0, 255],
                    _ => [0, 0, 0, 0],
                };
                rgba[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&t);
            }
        }
        (rgba, w as u32, h as u32)
    }

    fn texel(img: &(Vec<u8>, u32, u32), x: usize, y: usize) -> [u8; 4] {
        let i = (y * img.1 as usize + x) * 4;
        img.0[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn the_background_takes_the_pictures_colour_three_texels_out_and_stays_see_through() {
        let mut rows = vec!["..........."; 11];
        rows[5] = ".....G.....";
        let mut img = picture(&rows);
        bleed_cutout(&mut img.0, img.1, img.2, 3);
        assert_eq!(texel(&img, 5, 5), [0, 200, 0, 255]);
        for (x, y) in [(4, 5), (6, 6), (5, 3), (8, 5), (2, 2), (8, 8)] {
            assert_eq!(texel(&img, x, y), [0, 200, 0, 0], "({x}, {y})");
        }
        for (x, y) in [(1, 5), (5, 1), (10, 5), (5, 10)] {
            assert_eq!(texel(&img, x, y), [0, 0, 0, 0], "({x}, {y})");
        }
        let mut once = picture(&["....", ".G..", "....", "...."]);
        bleed_cutout(&mut once.0, once.1, once.2, 1);
        assert_eq!(texel(&once, 2, 1), [0, 200, 0, 0]);
        assert_eq!(texel(&once, 3, 1), [0, 0, 0, 0]);
    }

    #[test]
    fn between_two_colours_the_mean_and_the_edges_are_neighbours_across_the_repeat() {
        let mut img = picture(&["G.R"]);
        bleed_cutout(&mut img.0, img.1, img.2, 1);
        assert_eq!(texel(&img, 1, 0), [100, 100, 0, 0]);
        let mut wrapped = picture(&["G...", "....", "....", "...."]);
        bleed_cutout(&mut wrapped.0, wrapped.1, wrapped.2, 1);
        assert_eq!(texel(&wrapped, 3, 0), [0, 200, 0, 0]);
        assert_eq!(texel(&wrapped, 3, 3), [0, 200, 0, 0]);
        assert_eq!(texel(&wrapped, 2, 2), [0, 0, 0, 0]);
        let mut solid = picture(&["GR", "RG"]);
        let before = solid.0.clone();
        bleed_cutout(&mut solid.0, solid.1, solid.2, 3);
        assert_eq!(solid.0, before);
        let mut empty = picture(&["..", ".."]);
        bleed_cutout(&mut empty.0, empty.1, empty.2, 3);
        assert_eq!(empty.0, vec![0; 16]);
    }
}
