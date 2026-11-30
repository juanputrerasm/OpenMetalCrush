//! The Christmas tree model's lamps (TREE.BIN, texture TRLFACE.RAW), ported from OpenMTM2 `src/game/drag-tree-face.js`:
//! painted as MTM1 paints them each frame of a drag race (MTM1_MONSTER_EXE_ANALYSIS.md 5.6, `0x41d490`), the 64 x 64
//! texture cleared to palette index 0, then a filled rectangle of each lit lamp's colour over its row, grid slot 0's
//! lamps at x 36-63 and slot 1's at x 0-27. The lamp bits are the drag race's (`omc_sim::drag_race::lamp`), one word a
//! lane. Pure.

/// The face's side, texels.
pub const TREE_FACE_SIZE: usize = 64;
/// Each lamp's rows, top to bottom (y first and last, inclusive), in the lamp bits' order.
pub const TREE_FACE_ROWS: [[usize; 2]; 7] = [[0, 6], [9, 16], [19, 26], [30, 36], [39, 46], [49, 54], [57, 63]];
/// Each lamp's level palette index, in the same order.
pub const TREE_FACE_COLOURS: [u8; 7] = [0x69, 0x69, 0x6f, 0x6f, 0x6f, 0xd6, 0x9c];
/// The columns (first and last, inclusive) of each grid slot's lamps.
pub const TREE_FACE_COLUMNS: [[usize; 2]; 2] = [[36, 63], [0, 27]];
/// Every palette index the face uses: unlit first.
pub const TREE_FACE_INDICES: [u8; 5] = [0, 0x69, 0x6f, 0xd6, 0x9c];
/// The texture the tree's lamps are drawn with.
pub const TREE_FACE_TEXTURE: &str = "TRLFACE.RAW";

/// `treeFace`: the face's palette indices, row by row from the top, for `by_slot` (the lamp word of grid slot 0 and
/// 1), into `out` (`TREE_FACE_SIZE` squared).
pub fn tree_face(by_slot: [u32; 2], out: &mut [u8]) {
    out.fill(0);
    for (slot, [x0, x1]) in TREE_FACE_COLUMNS.iter().enumerate() {
        let bits = by_slot[slot];
        for (k, [y0, y1]) in TREE_FACE_ROWS.iter().enumerate() {
            if bits & (1 << k) == 0 {
                continue;
            }
            for y in *y0..=*y1 {
                out[y * TREE_FACE_SIZE + x0..=y * TREE_FACE_SIZE + x1].fill(TREE_FACE_COLOURS[k]);
            }
        }
    }
}

/// The face as RGBA8, rows top first, each index in the level palette's colour (`colours`: index and RGB, the track
/// build's `dragTreeColours`); an index it lacks is black (render/drag-tree-lamps.js `paint`).
pub fn tree_face_rgba(by_slot: [u32; 2], colours: &[(u8, [u8; 3])]) -> Vec<u8> {
    let mut indices = vec![0u8; TREE_FACE_SIZE * TREE_FACE_SIZE];
    tree_face(by_slot, &mut indices);
    indices
        .iter()
        .flat_map(|i| {
            let [r, g, b] = colours.iter().find(|(k, _)| k == i).map(|(_, c)| *c).unwrap_or([0, 0, 0]);
            [r, g, b, 255]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/drag-tree-face.test.mjs; the bits are game/drag-race.js `LAMP`.
    const PRESTAGE: u32 = 1;
    const STAGE: u32 = 2;
    const AMBER2: u32 = 8;
    const GO: u32 = 32;
    const DQ: u32 = 64;

    fn face(by_slot: [u32; 2]) -> Vec<u8> {
        let mut out = vec![9; TREE_FACE_SIZE * TREE_FACE_SIZE];
        tree_face(by_slot, &mut out);
        out
    }
    fn at(face: &[u8], x: usize, y: usize) -> u8 {
        face[y * TREE_FACE_SIZE + x]
    }

    #[test]
    fn each_lit_lamp_is_a_rectangle_of_its_colour_over_its_row() {
        let f = face([PRESTAGE | STAGE, GO]);
        assert_eq!(at(&f, 36, 0), 0x69);
        assert_eq!(at(&f, 63, 6), 0x69);
        assert_eq!(at(&f, 50, 16), 0x69);
        assert_eq!(at(&f, 50, 7), 0, "the gap between rows stays unlit");
        assert_eq!(at(&f, 35, 0), 0, "the middle columns stay unlit");
        assert_eq!(at(&f, 50, 49), 0, "slot 0's green is off");
        assert_eq!(at(&f, 0, 49), 0xd6);
        assert_eq!(at(&f, 27, 54), 0xd6);
        assert_eq!(at(&f, 28, 50), 0);
        assert_eq!(at(&f, 10, 0), 0, "slot 1's prestage is off");
    }

    #[test]
    fn the_ambers_the_red_and_nothing_lit_with_no_words() {
        let f = face([AMBER2, DQ]);
        assert_eq!(at(&f, 40, 30), 0x6f);
        assert_eq!(at(&f, 40, 19), 0, "only the amber asked for");
        assert_eq!(at(&f, 5, 57), 0x9c);
        assert_eq!(at(&f, 5, 63), 0x9c);
        assert_eq!(TREE_FACE_COLOURS, [0x69, 0x69, 0x6f, 0x6f, 0x6f, 0xd6, 0x9c]);
        assert!(face([0, 0]).iter().all(|v| *v == 0));
    }

    #[test]
    fn painted_in_the_level_palette() {
        let rgba = tree_face_rgba([GO, 0], &[(0, [1, 2, 3]), (0xd6, [0, 200, 0])]);
        let px = |x: usize, y: usize| &rgba[(y * TREE_FACE_SIZE + x) * 4..(y * TREE_FACE_SIZE + x) * 4 + 4];
        assert_eq!(px(40, 50), [0, 200, 0, 255]);
        assert_eq!(px(40, 0), [1, 2, 3, 255]);
        assert_eq!(tree_face_rgba([DQ, 0], &[])[(60 * 64 + 40) * 4..(60 * 64 + 40) * 4 + 4], [0, 0, 0, 255], "an index the palette lacks is black");
    }
}
