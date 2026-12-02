//! Ports `src/cpr/road.ts`: the CPR road layer as geometry, the quads and wall panels a `.TRK` describes, laid out
//! once for whatever draws the track and whatever drives on it (JSTrackViewer's road layer, docs/LEVELS.md).
//!
//! Each record owns the stretch to the next (a closed circuit's last runs back to record 0); only the slots between
//! the outermost walls are there; a slot's U is the record's own u1..u4 and its V runs along the stretch, one tile
//! every 128 ft. A wall stands on a cross section point and spans to the next record's same point, stacked by its
//! type. Positions are the file's `[x, altitude, along]`, feet.

use super::track::{
    cpr_segment_pairs, cpr_texture_index, cpr_texture_slice, cpr_texture_u, cpr_visible_slots, cpr_wall_layers,
    is_degenerate_slot, CprTrackSurface, CPR_CROSS_SECTION_MIDPOINT, CPR_SLOT_CURB, CPR_SLOT_ROAD, CPR_TREE_WALL,
};
use serde::Serialize;

/// Height of one wall panel, feet (CART.EXE 0x44a1a0, 0x448a80).
pub const CPR_WALL_PART_HEIGHT_FT: f64 = 4.0;
const ROAD_TILE_FT: f64 = 128.0;
const DEFAULT_U_INNER: f64 = 262144.0;
const DEFAULT_U_OUTER: f64 = 16384000.0;

pub type Point = [f64; 3];

/// One road quad. `CprRoadQuad`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CprRoadQuad {
    /// The record that owns the stretch, and the cross section slot.
    pub segment: usize,
    pub slot: usize,
    /// This record's point `slot`, the next record's, the next record's `slot + 1`, this record's.
    pub corners: [Point; 4],
    /// Index into the `.TTX`.
    pub texture: i32,
    /// `[u, v]` per corner, v down the texture.
    pub uvs: [[f64; 2]; 4],
}

/// One panel of a wall's stack. `CprRoadWallPanel`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CprRoadWallPanel {
    pub base_ft: f64,
    pub top_ft: f64,
    /// The catch fence (its texture is not in the `.TTX`; `texture` is -1).
    pub fence: bool,
    pub texture: i32,
    /// The strip's V range, top then bottom.
    pub v_top: f64,
    pub v_bottom: f64,
}

/// One wall. `CprRoadWall`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CprRoadWall {
    pub segment: usize,
    pub point: usize,
    pub wall_type: f64,
    /// Every wall but a tree (CART.EXE makeWallList 0x44be30).
    pub solid: bool,
    pub from: Point,
    pub to: Point,
    pub height_ft: f64,
    pub u_repeat: f64,
    /// +1 when the track lies toward increasing cross section offset (a wall left of the midpoint), else -1.
    pub facing: i8,
    pub panels: Vec<CprRoadWallPanel>,
}

/// The road layer. `CprRoad`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CprRoad {
    pub quads: Vec<CprRoadQuad>,
    pub walls: Vec<CprRoadWall>,
}

fn point(p: Option<&Vec<f64>>) -> Point {
    let g = |k: usize| p.and_then(|p| p.get(k)).copied().unwrap_or(0.0);
    [g(0), g(1), g(2)]
}

/// The quads and walls. `texture_count` is the `.TTX`'s length (`None`: unbounded); a reference outside it reads
/// as texture 0. `buildCprRoad`.
pub fn build_cpr_road(surfaces: &[CprTrackSurface], texture_count: Option<usize>) -> CprRoad {
    let mut road = CprRoad::default();
    let texture_of = |value: f64| {
        let index = cpr_texture_index(value);
        if index >= 0 && match texture_count { None => true, Some(n) => (index as usize) < n } { index } else { 0 }
    };
    for [from, to] in cpr_segment_pairs(surfaces) {
        let (a, b) = (&surfaces[from], &surfaces[to]);
        let point_count = a.points.len().min(b.points.len());
        if point_count < 2 {
            continue;
        }
        let (first, last) = cpr_visible_slots(a);
        let mut slot = first.max(0);
        while slot <= (point_count as i64 - 2).min(last) {
            let s = slot as usize;
            slot += 1;
            if is_degenerate_slot(a, s) && is_degenerate_slot(b, s) {
                continue;
            }
            let coords = a.texture_coordinates.get(s);
            let c = |k: usize| coords.and_then(|c| c.get(k)).copied();
            let (p0, p1, p2, p3) = (point(a.points.get(s)), point(b.points.get(s)), point(b.points.get(s + 1)), point(a.points.get(s + 1)));
            let v_repeat = ((p1[0] - p0[0]).hypot(p1[2] - p0[2]) / ROAD_TILE_FT).max(1.0);
            let texture = c(0).or_else(|| a.texture_indexes.get(s).copied()).unwrap_or(0.0);
            road.quads.push(CprRoadQuad {
                segment: from,
                slot: s,
                corners: [p0, p1, p2, p3],
                texture: texture_of(texture),
                uvs: [
                    [cpr_texture_u(c(1).unwrap_or(DEFAULT_U_INNER)), 1.0],
                    [cpr_texture_u(c(3).unwrap_or(DEFAULT_U_INNER)), 1.0 - v_repeat],
                    [cpr_texture_u(c(4).unwrap_or(DEFAULT_U_OUTER)), 1.0 - v_repeat],
                    [cpr_texture_u(c(2).unwrap_or(DEFAULT_U_OUTER)), 1.0],
                ],
            });
        }
        for index in 0..point_count {
            let wall_type = a.wall_types.get(index).copied().unwrap_or(0.0);
            let Some(layers) = cpr_wall_layers(wall_type) else { continue };
            let parts: &[f64] = a.wall_textures.get(index).map(Vec::as_slice).unwrap_or(&[]);
            let (p0, p1) = (point(a.points.get(index)), point(b.points.get(index)));
            let mut panels = Vec::new();
            let mut base = 0.0;
            for layer in layers {
                let top = base + layer.units * CPR_WALL_PART_HEIGHT_FT;
                let value = parts.get(layer.part.unwrap_or(0)).or(parts.first()).copied().unwrap_or(0.0);
                // CART.EXE 0x448a80 reads a strip's rows 1 to 63 of its 64.
                let slice = cpr_texture_slice(value) as f64;
                panels.push(CprRoadWallPanel {
                    base_ft: base,
                    top_ft: top,
                    fence: layer.fence,
                    texture: if layer.fence { -1 } else { texture_of(value) },
                    v_top: if layer.fence { 0.0 } else { (slice * 64.0 + 1.0) / 256.0 },
                    v_bottom: if layer.fence { 1.0 } else { (slice * 64.0 + 63.0) / 256.0 },
                });
                base = top;
            }
            road.walls.push(CprRoadWall {
                segment: from,
                point: index,
                wall_type,
                solid: wall_type != CPR_TREE_WALL,
                from: p0,
                to: p1,
                height_ft: base,
                u_repeat: 1.0,
                facing: if index < CPR_CROSS_SECTION_MIDPOINT { 1 } else { -1 },
                panels,
            });
        }
    }
    road
}

/// A centreline point and how far the road reaches either side of it (feet, both positive). `CprLinePoint`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct CprLinePoint {
    pub pos: Point,
    pub left: f64,
    pub right: f64,
}

/// The track's centreline, one point per cross section: the place at lateral offset 0, with the reach of the run of
/// road and curb slots round it. Sections without points are skipped. `cprCentreline`.
pub fn cpr_centreline(surfaces: &[CprTrackSurface]) -> Vec<CprLinePoint> {
    let mut out = Vec::new();
    for s in surfaces {
        let (pts, offs) = (&s.points, &s.point_offsets);
        let n = pts.len().min(offs.len());
        if n < 2 {
            continue;
        }
        let mut pos = None;
        for i in 0..n - 1 {
            let (a, b) = (offs[i], offs[i + 1]);
            if a <= 0.0 && b >= 0.0 {
                let t = if b == a { 0.0 } else { -a / (b - a) };
                let (p, q) = (point(pts.get(i)), point(pts.get(i + 1)));
                pos = Some([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t, p[2] + (q[2] - p[2]) * t]);
                break;
            }
        }
        let Some(pos) = pos else { continue };
        let types = &s.segment_types;
        let slots = types.len().min(n - 1);
        let road = |k: usize| {
            let t = types[k];
            t == CPR_SLOT_ROAD as f64 || t == CPR_SLOT_CURB as f64 || (offs[k + 1] - offs[k]).abs() < 0.5
        };
        let centre = (0..slots).find(|&k| offs[k] <= 0.0 && offs[k + 1] >= 0.0 && road(k));
        let (mut left, mut right) = (0.0f64, 0.0f64);
        if let Some(c) = centre {
            let mut k = c as i64;
            while k >= 0 && road(k as usize) {
                let u = k as usize;
                left = left.max(-offs[u].min(offs[u + 1]));
                k -= 1;
            }
            let mut k = c;
            while k < slots && road(k) {
                right = right.max(offs[k].max(offs[k + 1]));
                k += 1;
            }
        }
        out.push(CprLinePoint { pos, left, right });
    }
    out
}
