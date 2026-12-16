//! The terrain as a mesh in the scene frame (feet, z mirrored) and its tiles packed in one atlas. Ports OpenMTM2
//! `src/worker/terrain-mesh.js` (`decodeTerrainTextures`, `buildTerrainAtlas`, `tileCropTexels`, `cellTileUvs`,
//! `buildTerrainMesh`, `buildFineTerrainMesh`, `slotsInUse`). Pure; rows are built in parallel.
//!
//! The surface is the one the simulation stands on: N x N cells of 32 ft, rows along z, each cell split along
//! (r, c)-(r+1, c+1) when row + col is even and along the other diagonal when odd, the far row and column joining the
//! first. Each cell has its own vertices so it can carry its own tile; the tile comes from the cell's `.CLR` word
//! (bits 0-11 the slot, 12-13 mirror, 14-15 quarter turns). Shading is the `.LTE`'s first byte a grid point.
//!
//! The HD tile stacks are here too (`planTileStacks`, `buildTileStack`, `buildTileStacks`, `mergeTileStacks`,
//! `inSlotOrder`). Phase 5 hooks: the tiles' normal atlas and the smooth (bilinear) atlas scaling of the enhanced look. The far levels of detail of the fine mesh
//! (`fineTerrainLevel`) are left to the renderer.

use crate::render_data::{Atlas, Mesh, Terrain, TileStack, TileStacks};
use openphotex_sim::mtm2::world::terrain::cell_splits_main_diagonal;
use rayon::prelude::*;
use std::collections::HashSet;

const CELL_FT: f64 = 32.0;
const STEP_FT: f64 = 2.0;
const LTE_BYTES_PER_POINT: usize = 7;
pub const ATLAS_PADDING: usize = 2;
const MAX_ATLAS_SIDE: usize = 8192;

/// A tile image for the atlas: RGBA and, for an HD tile, the width of the legacy tile it replaces.
#[derive(Clone, Debug, Default)]
pub struct TileImage {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub legacy_width: usize,
}

/// The atlas with what the meshes need of it.
#[derive(Clone, Debug, Default)]
pub struct BuiltAtlas {
    pub atlas: Atlas,
    /// Atlas texels to one of a tile's legacy pixels.
    pub texels_per_pixel: Vec<f64>,
}

/// One tile a slot, each `side` wide with a clamped skirt (`buildTerrainAtlas`). A tile narrower than the slot is scaled
/// up in blocks or, with `smooth` (the enhanced look's smooth textures, race.js `smoothTiles`), blended: a level whose
/// list also names a 256 px picture makes every slot 256 wide, and its 64 px grass would otherwise show 4x4 blocks
/// however it is filtered. A missing slot is a grey checker.
pub fn build_terrain_atlas(decoded: &[Option<TileImage>], forced_side: usize, smooth: bool) -> BuiltAtlas {
    let mut side = if forced_side > 0 { forced_side } else { 64 };
    if forced_side == 0 {
        for image in decoded.iter().flatten() {
            side = side.max(image.width);
        }
    }
    let slots = decoded.len().max(1);
    let mut tile = side + ATLAS_PADDING * 2;
    let mut cols = (MAX_ATLAS_SIDE / tile).min(slots).max(1);
    while slots.div_ceil(cols) * tile > MAX_ATLAS_SIDE && side > 16 {
        side >>= 1;
        tile = side + ATLAS_PADDING * 2;
        cols = (MAX_ATLAS_SIDE / tile).min(slots).max(1);
    }
    let rows = slots.div_ceil(cols);
    let (width, height) = (cols * tile, rows * tile);
    let mut rgba = vec![0u8; width * height * 4];
    let mut rects = Vec::with_capacity(slots);
    let mut texels_per_pixel = Vec::with_capacity(slots);
    for s in 0..slots {
        let image = decoded.get(s).and_then(Option::as_ref);
        let (ox, oy) = ((s % cols) * tile, (s / cols) * tile);
        rects.push([(ox + ATLAS_PADDING) as u32, (oy + ATLAS_PADDING) as u32, side as u32, side as u32]);
        texels_per_pixel.push(match image {
            Some(i) => side as f64 / if i.legacy_width > 0 { i.legacy_width } else if i.width > 0 { i.width } else { side } as f64,
            None => 1.0,
        });
    }
    // Rows of the atlas in parallel: each row of texels belongs to one band of slots.
    rgba.par_chunks_mut(width * 4).enumerate().for_each(|(ay, row)| {
        let band = ay / tile;
        let y = ay % tile;
        for c in 0..cols {
            let s = band * cols + c;
            if s >= slots {
                break;
            }
            let image = decoded.get(s).and_then(Option::as_ref);
            let ox = c * tile;
            let sy = y.saturating_sub(ATLAS_PADDING).min(side - 1);
            for x in 0..tile {
                let sx = x.saturating_sub(ATLAS_PADDING).min(side - 1);
                let d = (ox + x) * 4;
                match image {
                    Some(img) if smooth && img.width < side => {
                        sample_bilinear(img, (sx as f64 + 0.5) * img.width as f64 / side as f64 - 0.5, (sy as f64 + 0.5) * img.height as f64 / side as f64 - 0.5, row, d);
                    }
                    Some(img) => {
                        let ix = (sx * img.width / side).min(img.width - 1);
                        let iy = (sy * img.height / side).min(img.height - 1);
                        let o = (iy * img.width + ix) * 4;
                        row[d..d + 3].copy_from_slice(&img.rgba[o..o + 3]);
                    }
                    None => {
                        let v = if ((x >> 3) ^ (y >> 3)) & 1 != 0 { 150 } else { 100 };
                        row[d..d + 3].fill(v);
                    }
                }
                row[d + 3] = 255;
            }
        }
    });
    BuiltAtlas {
        atlas: Atlas {
            width: width as u32,
            height: height as u32,
            rgba,
            tile_side: side as u32,
            padding: ATLAS_PADDING as u32,
            slots: slots as u32,
            rects,
            slot_values: Vec::new(),
            slot_names: Vec::new(),
            stacks: None,
        },
        texels_per_pixel,
    }
}

/// The slots the level's cells and ground boxes name (`slotsInUse`).
pub fn slots_in_use(clr: &[u16], box_slots: &[i32]) -> HashSet<i32> {
    let mut used: HashSet<i32> = box_slots.iter().copied().collect();
    used.extend(clr.iter().map(|&w| (w & 0x0fff) as i32));
    used
}

/// How much the ground's tile stacks may take before their smaller copies (`TILE_STACK_BUDGET`).
pub const TILE_STACK_BUDGET: u64 = 512 * 1024 * 1024;

/// `planTileStacks`' limits: nothing is stacked unless a tile is wider than `min_side`; a layer is at most `max_side`;
/// the stacks take at most `budget_bytes` before their smaller copies, in at most `max_stacks` widths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StackLimits {
    pub min_side: usize,
    pub max_side: usize,
    pub budget_bytes: u64,
    pub max_stacks: usize,
}

impl Default for StackLimits {
    fn default() -> Self {
        StackLimits { min_side: 0, max_side: 1024, budget_bytes: TILE_STACK_BUDGET, max_stacks: 4 }
    }
}

/// Which stack each tile goes in (`planTileStacks`): the stacks' sides, narrowest first, and each slot's.
#[derive(Clone, Debug, PartialEq)]
pub struct StackPlan {
    pub sides: Vec<usize>,
    pub slot_side: Vec<usize>,
}

/// Which stack each tile goes in (`planTileStacks`): one stack for each tile width, so a 1024 px building front and a
/// 64 px patch of grass each keep their own size. A tile's width is its own, rounded down to a power of two and at
/// most `max_side`; a missing tile goes with the narrowest. While all of them would take more than `budget_bytes` the
/// widest are halved; while there are more than `max_stacks` widths the narrowest go up to the next. None when nothing
/// is wider than `min_side`: the stack is then copied from the atlas.
pub fn plan_tile_stacks(images: &[Option<&TileImage>], l: &StackLimits) -> Option<StackPlan> {
    let widest = images.iter().flatten().map(|i| i.width).max().unwrap_or(0);
    if l.max_side.min(widest) <= l.min_side || images.is_empty() {
        return None;
    }
    let pow2 = |w: usize| 1usize << (usize::BITS - 1 - w.max(1).leading_zeros());
    let own: Vec<usize> = images.iter().map(|i| i.map_or(0, |i| l.max_side.min(pow2(i.width)))).collect();
    let narrowest = own.iter().copied().filter(|&s| s > 0).min().unwrap_or(0);
    let mut slot_side: Vec<usize> = own.iter().map(|&s| if s > 0 { s } else { narrowest }).collect();
    let bytes = |sides: &[usize]| sides.iter().map(|&s| (s * s * 4) as u64).sum::<u64>();
    while bytes(&slot_side) > l.budget_bytes {
        let top = slot_side.iter().copied().max().unwrap_or(0);
        if top <= 1 {
            break;
        }
        for s in slot_side.iter_mut().filter(|s| **s == top) {
            *s = top >> 1;
        }
    }
    let mut sides: Vec<usize> = slot_side.clone();
    sides.sort_unstable();
    sides.dedup();
    while sides.len() > l.max_stacks {
        let (low, next) = (sides[0], sides[1]);
        for s in slot_side.iter_mut().filter(|s| **s == low) {
            *s = next;
        }
        sides.remove(0);
    }
    Some(StackPlan { sides, slot_side })
}

/// An image's colour at texel coordinates (x, y), blended from the four texels about it, clamped at its edges, into
/// `out` at `at` (`sampleBilinear`).
fn sample_bilinear(image: &TileImage, x: f64, y: f64, out: &mut [u8], at: usize) {
    let (w, h) = (image.width, image.height);
    let cx = x.clamp(0.0, (w - 1) as f64);
    let cy = y.clamp(0.0, (h - 1) as f64);
    let (x0, y0) = (cx.floor() as usize, cy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (cx - x0 as f64, cy - y0 as f64);
    let px = |x: usize, y: usize, c: usize| image.rgba[(y * w + x) * 4 + c] as f64;
    for c in 0..3 {
        let top = px(x0, y0, c) * (1.0 - fx) + px(x1, y0, c) * fx;
        let bottom = px(x0, y1, c) * (1.0 - fx) + px(x1, y1, c) * fx;
        out[at + c] = crate::model::js_round(top * (1.0 - fy) + bottom * fy) as u8;
    }
}

/// The tiles as a stack at `side` texels a layer, one layer a slot, from the images at their own size
/// (`buildTileStack`): a wider image is box-filtered down, a narrower one scaled up in blocks or, with `smooth`, blended;
/// a missing slot is the atlas's grey checker.
pub fn build_tile_stack(images: &[Option<&TileImage>], side: usize, smooth: bool) -> TileStack {
    let slots = images.len().max(1);
    let layer = side * side * 4;
    let mut data = vec![0u8; layer * slots];
    data.par_chunks_mut(layer).enumerate().for_each(|(s, out)| {
        let Some(image) = images.get(s).copied().flatten() else {
            for y in 0..side {
                for x in 0..side {
                    let d = (y * side + x) * 4;
                    let v = if ((x >> 3) ^ (y >> 3)) & 1 != 0 { 150 } else { 100 };
                    out[d..d + 4].copy_from_slice(&[v, v, v, 255]);
                }
            }
            return;
        };
        let (w, h) = (image.width, image.height);
        let step = w as f64 / side as f64;
        for y in 0..side {
            for x in 0..side {
                let d = (y * side + x) * 4;
                if step > 1.0 {
                    // Box filter: the mean of the image texels under this one.
                    let n = (crate::model::js_round(step) as usize).max(1);
                    let (x0, y0) = ((x as f64 * step).floor() as usize, (y as f64 * step).floor() as usize);
                    let mut sum = [0u32; 3];
                    for j in 0..n {
                        for i in 0..n {
                            let o = ((y0 + j).min(h - 1) * w + (x0 + i).min(w - 1)) * 4;
                            for (c, v) in sum.iter_mut().enumerate() {
                                *v += image.rgba[o + c] as u32;
                            }
                        }
                    }
                    // A Uint8Array takes the mean's whole part.
                    for c in 0..3 {
                        out[d + c] = (sum[c] / (n * n) as u32) as u8;
                    }
                } else if smooth && step < 1.0 {
                    sample_bilinear(image, (x as f64 + 0.5) * step - 0.5, (y as f64 + 0.5) * step - 0.5, out, d);
                } else {
                    let o = (((y as f64 * step).floor() as usize).min(h - 1) * w + ((x as f64 * step).floor() as usize).min(w - 1)) * 4;
                    out[d..d + 3].copy_from_slice(&image.rgba[o..o + 3]);
                }
                out[d + 3] = 255;
            }
        }
    });
    TileStack { side: side as u32, slots: slots as u32, data }
}

/// The tiles as stacks at their own size (`buildTileStacks`): each slot's place, its stack, then its layer there, low
/// byte first. None as the plan is.
pub fn build_tile_stacks(images: &[Option<&TileImage>], limits: &StackLimits, smooth: bool) -> Option<TileStacks> {
    let plan = plan_tile_stacks(images, limits)?;
    let mut place = vec![0u8; images.len() * 4];
    let stacks = plan
        .sides
        .iter()
        .enumerate()
        .map(|(index, &side)| {
            let members: Vec<usize> = (0..plan.slot_side.len()).filter(|&slot| plan.slot_side[slot] == side).collect();
            for (layer, &slot) in members.iter().enumerate() {
                place[slot * 4..slot * 4 + 4].copy_from_slice(&[index as u8, (layer & 255) as u8, (layer >> 8) as u8, 0]);
            }
            let picked: Vec<Option<&TileImage>> = members.iter().map(|&slot| images[slot]).collect();
            build_tile_stack(&picked, side, smooth)
        })
        .collect();
    Some(TileStacks { stacks, place })
}

/// The stacks with two neighbouring widths made one (`mergeTileStacks`), for a graphics card that cannot give the
/// ground's shader a texture for each stack. The pair that grows the least is joined at the wider side, its narrower
/// tiles scaled up, while all of them stay within `budget_bytes`; past that the two widest are joined, at the widest
/// side between theirs that keeps within it. None with fewer than two stacks.
pub fn merge_tile_stacks(t: &TileStacks, smooth: bool, budget_bytes: u64) -> Option<TileStacks> {
    let stacks = &t.stacks;
    if stacks.len() < 2 {
        return None;
    }
    let size = |s: &TileStack| (s.side as u64).pow(2) * 4 * s.slots as u64;
    let bytes: u64 = stacks.iter().map(size).sum();
    let (mut pick, mut growth) = (0usize, u64::MAX);
    for i in 0..stacks.len() - 1 {
        let grow = stacks[i].slots as u64 * ((stacks[i + 1].side as u64).pow(2) - (stacks[i].side as u64).pow(2)) * 4;
        if grow < growth {
            growth = grow;
            pick = i;
        }
    }
    if bytes + growth > budget_bytes {
        pick = stacks.len() - 2;
    }
    let (low, high) = (&stacks[pick], &stacks[pick + 1]);
    // The widest side between the two that keeps all of them within the budget.
    let others = bytes - size(low) - size(high);
    let mut side = high.side as u64;
    while side > low.side as u64 && others + side * side * 4 * (low.slots + high.slots) as u64 > budget_bytes {
        side >>= 1;
    }
    let layers_of = |s: &TileStack| -> Vec<TileImage> {
        let n = (s.side * s.side * 4) as usize;
        (0..s.slots as usize).map(|l| TileImage { width: s.side as usize, height: s.side as usize, rgba: s.data[l * n..(l + 1) * n].to_vec(), legacy_width: 0 }).collect()
    };
    let images: Vec<TileImage> = layers_of(low).into_iter().chain(layers_of(high)).collect();
    let refs: Vec<Option<&TileImage>> = images.iter().map(Some).collect();
    let joined = build_tile_stack(&refs, side as usize, smooth);
    let mut moved = vec![0u8; t.place.len()];
    for at in (0..t.place.len()).step_by(4) {
        let (stack, layer) = (t.place[at] as usize, t.place[at + 1] as usize | (t.place[at + 2] as usize) << 8);
        let (s, l) = if stack < pick {
            (stack, layer)
        } else if stack == pick {
            (pick, layer)
        } else if stack == pick + 1 {
            (pick, layer + low.slots as usize)
        } else {
            (stack - 1, layer)
        };
        moved[at..at + 4].copy_from_slice(&[s as u8, (l & 255) as u8, (l >> 8) as u8, 0]);
    }
    let mut out: Vec<TileStack> = stacks[..pick].to_vec();
    out.push(joined);
    out.extend(stacks[pick + 2..].iter().cloned());
    Some(TileStacks { stacks: out, place: moved })
}

/// One stack with its layers moved so that slot n is layer n, as its table (`place`) says where each is now
/// (`inSlotOrder`); the stack itself where they already are.
pub fn in_slot_order<'a>(stack: &'a TileStack, place: &[u8]) -> std::borrow::Cow<'a, TileStack> {
    let slots = place.len() / 4;
    let size = (stack.side * stack.side * 4) as usize;
    let layer_of = |slot: usize| place[slot * 4 + 1] as usize | (place[slot * 4 + 2] as usize) << 8;
    if slots == stack.slots as usize && (0..slots).all(|slot| layer_of(slot) == slot) {
        return std::borrow::Cow::Borrowed(stack);
    }
    let mut data = vec![0u8; size * slots];
    for slot in 0..slots {
        let layer = layer_of(slot);
        data[slot * size..(slot + 1) * size].copy_from_slice(&stack.data[layer * size..(layer + 1) * size]);
    }
    std::borrow::Cow::Owned(TileStack { side: stack.side, slots: slots as u32, data })
}

/// Atlas texels a tile is cropped by at each edge for an overlap of `inset` legacy pixels (`tileCropTexels`).
pub fn tile_crop_texels(atlas: &BuiltAtlas, slot: usize, inset: f64) -> f64 {
    let r = atlas.atlas.rects[slot];
    let scale = atlas.texels_per_pixel.get(slot).copied().unwrap_or(1.0);
    (inset * scale).min(((r[2].min(r[3]) as f64 - 1.0) / 2.0).max(0.0))
}

/// A cell's texture coordinates for its corners v0..v3 ((row, col), (row, col + 1), (row + 1, col + 1),
/// (row + 1, col)), turned and mirrored as its `.CLR` word says (`cellTileUvs`).
pub fn cell_tile_uvs(word: u16, atlas: &BuiltAtlas, inset: f64) -> [f64; 8] {
    let a = &atlas.atlas;
    let slot = ((word & 0x0fff) as usize).min(a.rects.len() - 1);
    let mirror = (word >> 12) & 3;
    let rot = (word >> 14) & 3;
    let [rx, ry, rw, rh] = a.rects[slot].map(|v| v as f64);
    let crop = tile_crop_texels(atlas, slot, inset);
    let (w, h) = (a.width as f64, a.height as f64);
    let (u0, u1) = ((rx + crop) / w, (rx + rw - crop) / w);
    let (t0, t1) = ((ry + crop) / h, (ry + rh - crop) / h);
    let mut out = [0.0; 8];
    for k in 0..4u16 {
        let mut corner = k;
        if mirror & 1 != 0 {
            corner = (3 - corner) & 3;
        }
        if mirror & 2 != 0 {
            corner = (1u16.wrapping_sub(corner)) & 3;
        }
        corner = (rot + corner) & 3;
        out[k as usize * 2] = if corner == 0 || corner == 3 { u0 } else { u1 };
        out[k as usize * 2 + 1] = if corner < 2 { t1 } else { t0 };
    }
    out
}

/// A stadium's footprint: the cells drawn, `[col0, col1) x [row0, row1)`.
pub type FootprintCells = Option<crate::render_data::Footprint>;

/// What `build_terrain_mesh` reads.
pub struct TerrainInput<'a> {
    /// MTM's byte heights, or corner heights in feet.
    pub heights: Option<&'a [u8]>,
    pub heights_ft: Option<&'a [f32]>,
    pub clr: &'a [u16],
    pub lte: Option<&'a [u8]>,
    pub atlas: &'a BuiltAtlas,
    pub footprint: FootprintCells,
    /// Cells a ground box holds, not drawn (`terrain_cells_in_boxes`).
    pub hidden: Option<&'a [bool]>,
    pub tile_inset: f64,
    pub grid: usize,
}

/// The terrain mesh, four vertices a cell (`buildTerrainMesh`).
pub fn build_terrain_mesh(input: &TerrainInput) -> Terrain {
    let grid = input.grid;
    let mask = grid as i64 - 1;
    let cells = grid * grid;
    let has_lte = input.lte.is_some_and(|l| l.len() >= cells * LTE_BYTES_PER_POINT);
    let h = |row: i64, col: i64| -> f64 {
        let i = ((row & mask) * grid as i64 + (col & mask)) as usize;
        match input.heights_ft {
            Some(ft) => ft[i] as f64,
            None => input.heights.map_or(0.0, |b| b[i] as f64 * STEP_FT),
        }
    };
    const CORNERS: [(i64, i64); 4] = [(0, 0), (0, 1), (1, 1), (1, 0)];
    let mut positions = vec![0f32; cells * 12];
    let mut normals = vec![0f32; cells * 12];
    let mut uvs = vec![0f32; cells * 8];
    let mut shade = vec![0f32; cells * 4];
    let mut indices = vec![0u32; cells * 6];
    positions
        .par_chunks_mut(grid * 12)
        .zip(normals.par_chunks_mut(grid * 12))
        .zip(uvs.par_chunks_mut(grid * 8))
        .zip(shade.par_chunks_mut(grid * 4))
        .zip(indices.par_chunks_mut(grid * 6))
        .enumerate()
        .for_each(|(row, ((((pos, nor), uv), sh), idx))| {
            for col in 0..grid {
                let cell = row * grid + col;
                let v = cell * 4;
                for (k, &(dr, dc)) in CORNERS.iter().enumerate() {
                    let (r, c) = (row as i64 + dr, col as i64 + dc);
                    let p = (col * 4 + k) * 3;
                    pos[p] = (c as f64 * CELL_FT) as f32;
                    pos[p + 1] = h(r, c) as f32;
                    pos[p + 2] = -(r as f64 * CELL_FT) as f32;
                    let dx = (h(r, c + 1) - h(r, c - 1)) / (2.0 * CELL_FT);
                    let dz = (h(r + 1, c) - h(r - 1, c)) / (2.0 * CELL_FT);
                    let len = (dx * dx + 1.0 + dz * dz).sqrt();
                    nor[p] = (-dx / len) as f32;
                    nor[p + 1] = (1.0 / len) as f32;
                    nor[p + 2] = (dz / len) as f32;
                    sh[col * 4 + k] = if has_lte {
                        input.lte.unwrap()[(((r & mask) * grid as i64 + (c & mask)) as usize) * LTE_BYTES_PER_POINT] as f32 / 255.0
                    } else {
                        1.0
                    };
                }
                let tile = cell_tile_uvs(input.clr[cell], input.atlas, input.tile_inset);
                for k in 0..8 {
                    uv[col * 8 + k] = tile[k] as f32;
                }
                let i = col * 6;
                let v = v as u32;
                let outside = input.footprint.is_some_and(|f| {
                    (col as i32) < f.col0 || col as i32 >= f.col1 || (row as i32) < f.row0 || row as i32 >= f.row1
                }) || input.hidden.is_some_and(|h| h[cell]);
                if outside {
                    idx[i..i + 6].fill(v);
                } else if cell_splits_main_diagonal(row as i32, col as i32) {
                    idx[i..i + 6].copy_from_slice(&[v, v + 1, v + 2, v, v + 2, v + 3]);
                } else {
                    idx[i..i + 6].copy_from_slice(&[v, v + 1, v + 3, v + 1, v + 2, v + 3]);
                }
            }
        });
    Terrain {
        mesh: Mesh { positions, normals, uvs, shade, indices },
        atlas: input.atlas.atlas.clone(),
        has_lte,
        grid: grid as u32,
        indices_per_cell: 6,
        relief: None,
    }
}

/// What `build_fine_terrain_mesh` reads.
pub struct FineTerrainInput<'a> {
    /// `sub` heights a cell side, (grid * sub)^2, rows along z.
    pub fine_ft: &'a [f32],
    pub sub: usize,
    pub clr: &'a [u16],
    pub lte: Option<&'a [u8]>,
    /// Community Patch 4's own light a fine point (game/cp4-fine-shade.js), 0..255.
    pub fine_shade: Option<&'a [f32]>,
    pub atlas: &'a BuiltAtlas,
    /// Cells a ground box holds, not drawn (`terrain_cells_in_boxes`).
    pub hidden: Option<&'a [bool]>,
    pub tile_inset: f64,
    pub grid: usize,
}

/// The terrain over a fine grid, each cell `sub` x `sub` sub-cells (`buildFineTerrainMesh`).
pub fn build_fine_terrain_mesh(input: &FineTerrainInput) -> Terrain {
    let (grid, sub) = (input.grid, input.sub);
    let gmask = grid as i64 - 1;
    let side = grid * sub;
    let mask = side as i64 - 1;
    let step = CELL_FT / sub as f64;
    let n = sub + 1;
    let per_cell = n * n;
    let cells = grid * grid;
    let h = |r: i64, c: i64| input.fine_ft[((r & mask) * side as i64 + (c & mask)) as usize] as f64;
    let has_lte = input.lte.is_some_and(|l| l.len() >= cells * LTE_BYTES_PER_POINT);
    let own_shade = if has_lte { input.fine_shade.filter(|s| s.len() == side * side) } else { None };
    let lit = |r: i64, c: i64| input.lte.unwrap()[(((r & gmask) * grid as i64 + (c & gmask)) as usize) * LTE_BYTES_PER_POINT] as f64 / 255.0;
    let mut positions = vec![0f32; cells * per_cell * 3];
    let mut normals = vec![0f32; cells * per_cell * 3];
    let mut uvs = vec![0f32; cells * per_cell * 2];
    let mut shade = vec![1f32; cells * per_cell];
    let per_idx = sub * sub * 6;
    let mut indices = vec![0u32; cells * per_idx];
    positions
        .par_chunks_mut(grid * per_cell * 3)
        .zip(normals.par_chunks_mut(grid * per_cell * 3))
        .zip(uvs.par_chunks_mut(grid * per_cell * 2))
        .zip(shade.par_chunks_mut(grid * per_cell))
        .zip(indices.par_chunks_mut(grid * per_idx))
        .enumerate()
        .for_each(|(row, ((((pos, nor), uv), sh), idx))| {
            for col in 0..grid {
                let cell = row * grid + col;
                let base = cell * per_cell;
                let local = col * per_cell;
                let tile = cell_tile_uvs(input.clr[cell], input.atlas, input.tile_inset);
                for j in 0..=sub {
                    for i in 0..=sub {
                        let lv = local + j * n + i;
                        let (r, c) = ((row * sub + j) as i64, (col * sub + i) as i64);
                        let (a, b) = (i as f64 / sub as f64, j as f64 / sub as f64);
                        pos[lv * 3] = (c as f64 * step) as f32;
                        pos[lv * 3 + 1] = h(r, c) as f32;
                        pos[lv * 3 + 2] = -(r as f64 * step) as f32;
                        let dx = (h(r, c + 1) - h(r, c - 1)) / (2.0 * step);
                        let dz = (h(r + 1, c) - h(r - 1, c)) / (2.0 * step);
                        let len = (dx * dx + 1.0 + dz * dz).sqrt();
                        nor[lv * 3] = (-dx / len) as f32;
                        nor[lv * 3 + 1] = (1.0 / len) as f32;
                        nor[lv * 3 + 2] = (dz / len) as f32;
                        if let Some(s) = own_shade {
                            sh[lv] = s[((r & mask) * side as i64 + (c & mask)) as usize] / 255.0;
                        } else if has_lte {
                            let (rr, cc) = (row as i64, col as i64);
                            sh[lv] = ((lit(rr, cc) * (1.0 - a) + lit(rr, cc + 1) * a) * (1.0 - b)
                                + (lit(rr + 1, cc) * (1.0 - a) + lit(rr + 1, cc + 1) * a) * b) as f32;
                        }
                        for k in 0..2 {
                            let top = tile[k] * (1.0 - a) + tile[2 + k] * a;
                            let bottom = tile[6 + k] * (1.0 - a) + tile[4 + k] * a;
                            uv[lv * 2 + k] = (top * (1.0 - b) + bottom * b) as f32;
                        }
                    }
                }
                let mut ii = col * per_idx;
                if input.hidden.is_some_and(|h| h[cell]) {
                    idx[ii..ii + per_idx].fill(base as u32);
                    continue;
                }
                for j in 0..sub {
                    for i in 0..sub {
                        let v00 = (base + j * n + i) as u32;
                        let (v01, v10) = (v00 + 1, v00 + n as u32);
                        let v11 = v10 + 1;
                        let quad = if (((row * sub + j) ^ (col * sub + i)) & 1) == 0 {
                            [v00, v01, v11, v00, v11, v10]
                        } else {
                            [v00, v01, v10, v01, v11, v10]
                        };
                        idx[ii..ii + 6].copy_from_slice(&quad);
                        ii += 6;
                    }
                }
            }
        });
    Terrain {
        mesh: Mesh { positions, normals, uvs, shade, indices },
        atlas: input.atlas.atlas.clone(),
        has_lte,
        grid: grid as u32,
        indices_per_cell: per_idx as u32,
        relief: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Zo0NeTTe-EURO.pod's list names 256 px model pictures beside its 64 px grass, so every slot is 256 wide: the
    // enhanced look blends the grass up (`buildTerrainAtlas` `smooth`), the classic one keeps its blocks.
    #[test]
    fn a_small_tile_in_wide_slots_is_blended_when_smooth() {
        let checker = TileImage { width: 2, height: 2, rgba: [0u8, 0, 0, 255, 200, 200, 200, 255, 200, 200, 200, 255, 0, 0, 0, 255].to_vec(), legacy_width: 0 };
        let wide = TileImage { width: 8, height: 8, rgba: vec![255; 8 * 8 * 4], legacy_width: 0 };
        let tiles = [Some(checker), Some(wide)];
        let texel = |a: &BuiltAtlas, x: u32, y: u32| {
            let [ox, oy, _, _] = a.atlas.rects[0];
            a.atlas.rgba[(((oy + y) * a.atlas.width + ox + x) * 4) as usize]
        };
        let blocky = build_terrain_atlas(&tiles, 0, false);
        assert_eq!(blocky.atlas.tile_side, 64);
        // In blocks: the first texel's colour holds across its whole half of the slot.
        assert_eq!((texel(&blocky, 0, 0), texel(&blocky, 31, 0), texel(&blocky, 32, 0)), (0, 0, 200));
        let smooth = build_terrain_atlas(&tiles, 0, true);
        // Blended: the colour climbs from black to grey across the middle rather than stepping.
        let (a, b, c) = (texel(&smooth, 0, 0), texel(&smooth, 31, 0), texel(&smooth, 63, 0));
        assert_eq!(a, 0);
        assert!(b > 50 && b < 150, "mid-slot blend {b}");
        assert_eq!(c, 200);
    }

    #[test]
    fn a_turned_tile_moves_its_corners() {
        let atlas = build_terrain_atlas(&[None], 0, false);
        assert_eq!(atlas.atlas.tile_side, 64);
        let plain = cell_tile_uvs(0, &atlas, 0.0);
        let turned = cell_tile_uvs(1 << 14, &atlas, 0.0);
        // A quarter turn: corner 0 takes corner 1's coordinates.
        assert_eq!(turned[0], plain[2]);
        assert_eq!(turned[1], plain[3]);
    }
}

/// OpenMTM2 tests/tile-stack.test.mjs.
#[cfg(test)]
mod tile_stack_tests {
    use super::*;

    fn solid(side: usize, value: u8) -> TileImage {
        TileImage { width: side, height: side, rgba: vec![value; side * side * 4], legacy_width: 0 }
    }
    fn refs(v: &[Option<TileImage>]) -> Vec<Option<&TileImage>> {
        v.iter().map(Option::as_ref).collect()
    }
    fn limits(min_side: usize) -> StackLimits {
        StackLimits { min_side, ..Default::default() }
    }
    fn shape(t: &TileStacks) -> Vec<(u32, u32)> {
        t.stacks.iter().map(|s| (s.side, s.slots)).collect()
    }
    fn at(t: &TileStacks, slot: usize) -> (usize, usize) {
        let p = &t.place[slot * 4..slot * 4 + 3];
        (p[0] as usize, p[1] as usize | (p[2] as usize) << 8)
    }
    fn red(t: &TileStacks, (stack, layer): (usize, usize)) -> u8 {
        let s = &t.stacks[stack];
        s.data[layer * (s.side * s.side * 4) as usize]
    }

    #[test]
    fn each_tile_keeps_its_own_width_a_missing_one_goes_with_the_narrowest_none_without_hd_art() {
        let legacy = [Some(solid(64, 1)), Some(solid(64, 2))];
        assert_eq!(plan_tile_stacks(&refs(&legacy), &limits(64)), None, "nothing wider than the atlas: no stacks of its own");
        let images = [Some(solid(1024, 1)), Some(solid(512, 2)), Some(solid(64, 3)), None, Some(solid(2048, 4)), Some(solid(300, 5))];
        let plan = plan_tile_stacks(&refs(&images), &limits(256)).unwrap();
        assert_eq!(plan.sides, [64, 256, 512, 1024]);
        assert_eq!(plan.slot_side, [1024, 512, 64, 64, 1024, 256], "2048 is cut to 1024, 300 rounded down to 256");
    }

    #[test]
    fn over_the_budget_the_widest_are_halved_over_four_widths_the_narrowest_go_up() {
        // 40 tiles of 1024 and 200 of 512 under 256 MB: the 1024s become 512s, and 240 of 512 fit. Planned on sizes only.
        let wide = TileImage { width: 1024, height: 1, rgba: Vec::new(), legacy_width: 0 };
        let mid = TileImage { width: 512, height: 1, rgba: Vec::new(), legacy_width: 0 };
        let images: Vec<Option<&TileImage>> = std::iter::repeat_n(Some(&wide), 40).chain(std::iter::repeat_n(Some(&mid), 200)).collect();
        let plan = plan_tile_stacks(&images, &StackLimits { min_side: 256, budget_bytes: 256 * 1024 * 1024, ..Default::default() }).unwrap();
        assert_eq!(plan.sides, [512]);
        let five = [Some(solid(32, 1)), Some(solid(64, 1)), Some(solid(128, 1)), Some(solid(256, 1)), Some(solid(512, 1))];
        let plan = plan_tile_stacks(&refs(&five), &limits(64)).unwrap();
        assert_eq!(plan.sides, [64, 128, 256, 512]);
        assert_eq!(plan.slot_side, [64, 64, 128, 256, 512]);
    }

    #[test]
    fn the_stacks_hold_each_slot_at_its_place() {
        let images = [Some(solid(512, 10)), Some(solid(1024, 20)), Some(solid(512, 30)), Some(solid(64, 40))];
        let built = build_tile_stacks(&refs(&images), &limits(256), false).unwrap();
        assert_eq!(shape(&built), [(64, 1), (512, 2), (1024, 1)]);
        let place = |slot: usize| built.place[slot * 4..slot * 4 + 3].to_vec();
        assert_eq!([place(0), place(1), place(2), place(3)], [vec![1, 0, 0], vec![2, 0, 0], vec![1, 1, 0], vec![0, 0, 0]]);
        assert_eq!([red(&built, (1, 0)), red(&built, (1, 1)), red(&built, (2, 0)), red(&built, (0, 0))], [10, 30, 20, 40]);
        // A layer past 255 says so in its high byte.
        let many: Vec<Option<TileImage>> = std::iter::once(Some(solid(512, 1))).chain((0..300).map(|_| Some(solid(64, 2)))).collect();
        let built = build_tile_stacks(&refs(&many), &limits(256), false).unwrap();
        assert_eq!(built.place[300 * 4..300 * 4 + 3], [0, (299 & 255) as u8, 1]);
    }

    #[test]
    fn each_layer_holds_its_tile_at_the_stacks_size() {
        // A 4 px tile, its left half 0 and its right half 200, and a 1 px one of 50.
        let mut halves = TileImage { width: 4, height: 4, rgba: vec![0; 64], legacy_width: 0 };
        for i in 0..16 {
            let v = if i % 4 < 2 { 0 } else { 200 };
            halves.rgba[i * 4..i * 4 + 3].fill(v);
        }
        let one = solid(1, 50);
        let stack = build_tile_stack(&[Some(&halves), Some(&one), None], 2, false);
        assert_eq!((stack.side, stack.slots, stack.data.len()), (2, 3, 2 * 2 * 4 * 3));
        let r = |slot: usize, x: usize, y: usize| stack.data[(slot * 4 + y * 2 + x) * 4];
        assert_eq!([r(0, 0, 0), r(0, 1, 0), r(0, 1, 1)], [0, 200, 200], "2 x 2 texels averaged into one");
        assert_eq!([r(1, 0, 0), r(1, 1, 1)], [50, 50]);
        assert!([100, 150].contains(&r(2, 0, 0)), "a missing tile is the atlas's grey checker");
        assert!(stack.data.iter().skip(3).step_by(4).all(|&a| a == 255));
        // Scaled up with smooth textures, a tile is blended between its texels.
        let ramp = TileImage { width: 2, height: 1, rgba: vec![0, 0, 0, 255, 255, 255, 255, 255], legacy_width: 0 };
        let smooth = build_tile_stack(&[Some(&ramp)], 8, true);
        let row: Vec<u8> = (0..8).map(|x| smooth.data[x * 4]).collect();
        assert!(row.windows(2).all(|w| w[1] >= w[0]), "{row:?} rises");
        assert!(row.iter().any(|&v| v > 0 && v < 255), "{row:?} blends");
    }

    #[test]
    fn a_slot_no_cell_and_no_box_face_names_takes_no_room() {
        let clr = [3u16, 3 | (1 << 12) | (2 << 14), 5];
        let mut used: Vec<i32> = slots_in_use(&clr, &[9]).into_iter().collect();
        used.sort_unstable();
        assert_eq!(used, [3, 5, 9], "the word's mirror and turn are not part of its slot");
    }

    #[test]
    fn two_widths_made_one_the_pair_that_grows_least_at_the_wider_side() {
        // Valparaiso's mix: many narrow tiles, fewer middle ones, a few wide ones.
        let images: Vec<Option<TileImage>> = (1..=5).map(|v| Some(solid(64, v))).chain([Some(solid(128, 6)), Some(solid(256, 7))]).collect();
        let built = build_tile_stacks(&refs(&images), &limits(32), false).unwrap();
        assert_eq!(shape(&built), [(64, 5), (128, 1), (256, 1)]);
        let merged = merge_tile_stacks(&built, false, TILE_STACK_BUDGET).unwrap();
        assert_eq!(shape(&merged), [(64, 5), (256, 2)]);
        for slot in 0..7 {
            assert_eq!(red(&merged, at(&merged, slot)), slot as u8 + 1, "slot {slot} still reads its own tile");
        }
        assert_eq!([at(&merged, 5), at(&merged, 6)], [(1, 0), (1, 1)], "the narrower's layers first, then the wider's");
        // Again: one stack, and then nothing more to give.
        let one = merge_tile_stacks(&merged, false, TILE_STACK_BUDGET).unwrap();
        assert_eq!(shape(&one), [(256, 7)]);
        for slot in 0..7 {
            assert_eq!(one.stacks[0].data[slot * 256 * 256 * 4], slot as u8 + 1);
        }
        assert_eq!(merge_tile_stacks(&one, false, TILE_STACK_BUDGET), None);
    }

    #[test]
    fn past_the_budget_the_two_widest_are_joined_at_the_narrower_side() {
        let images = [Some(solid(64, 1)), Some(solid(128, 2)), Some(solid(256, 3))];
        let built = build_tile_stacks(&refs(&images), &limits(32), false).unwrap();
        let merged = merge_tile_stacks(&built, false, 1).unwrap();
        assert_eq!(shape(&merged), [(64, 1), (128, 2)]);
        assert_eq!(merged.stacks[1].data[128 * 128 * 4], 3, "the wide tile, filtered down");
    }

    #[test]
    fn one_stack_is_read_without_its_table_its_layers_in_slot_order() {
        let images = [Some(solid(64, 1)), Some(solid(128, 2)), Some(solid(64, 3))];
        let built = build_tile_stacks(&refs(&images), &limits(32), false).unwrap();
        let one = merge_tile_stacks(&built, false, TILE_STACK_BUDGET).unwrap();
        assert_eq!(one.stacks.len(), 1);
        let ordered = in_slot_order(&one.stacks[0], &one.place);
        let side = ordered.side as usize;
        assert_eq!((0..3).map(|slot| ordered.data[slot * side * side * 4]).collect::<Vec<_>>(), [1, 2, 3]);
        // Already in order: the same stack back.
        let identity = TileStack { side: 1, slots: 2, data: vec![0; 8] };
        assert!(matches!(in_slot_order(&identity, &[0, 0, 0, 0, 0, 1, 0, 0]), std::borrow::Cow::Borrowed(_)));
    }

    #[test]
    fn joined_past_the_budget_the_two_widest_keep_the_widest_side_that_fits() {
        // 3 tiles of 4 and 1 of 16 under a budget that holds 4 tiles of 8 but not of 16.
        let images = [Some(solid(4, 1)), Some(solid(4, 2)), Some(solid(4, 3)), Some(solid(16, 4))];
        let small = build_tile_stacks(&refs(&images), &limits(2), false).unwrap();
        let merged = merge_tile_stacks(&small, false, 4 * 8 * 8 * 4).unwrap();
        assert_eq!(shape(&merged), [(8, 4)]);
    }
}
