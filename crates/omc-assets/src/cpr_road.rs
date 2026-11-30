//! A CART Precision Racing track's road layer, for drawing and for driving. Ports OpenMTM2 `src/worker/cpr-road.js`
//! (`buildCprRoadLayer`, `roadMask`, `catchFenceStandIn`, `quadNormal`, `cprLapCheckpointBoxes`, `alongCourse`,
//! `CPR_SURFACE_VALUES`) and the CPR part of `buildTrackRender` (the road ground, `overRoad`).
//!
//! CPR's road, curbs and walls are the `.TRK` beside the terrain `.RAW`, textured from the `.TTX`. OpenPhotex lays the
//! geometry out (`build_cpr_road`); here the textures are decoded and the geometry becomes one mesh per texture
//! (scene frame) and, for the simulation, the road's triangles with a surface value each and the walls as thin
//! upright boxes.

pub use crate::ground::terrain_of_level;
use crate::art::stem_of;
use crate::level::Level;
use crate::pod_set::PodSet;
use crate::render_data::{ArtSource, Mesh, RenderData, RoadMesh, RoadRender, Texture};
use crate::sim_data::{CprLinePoint, SurfaceTriangles, Wall};
use crate::render_data::Bounds;
use openphotex::cpr::road::{build_cpr_road, cpr_centreline, CprRoadQuad};
use openphotex::cpr::track::{parse_cpr_trk, parse_cpr_ttx, CPR_CATCH_FENCE_NAMES};
use openphotex::mtm::sit::{SitBox, SitCourseSegment};
use openphotex::pod::pod_path_title;
use openphotex::texture::act::decode_act_palette;
use openphotex::texture::raw::{decode_raw_texture, raw_texture_side, DecodeRawTextureOptions, RawTextureFamily};
use openphotex_sim::mtm2::constants::MTM2_RULES;
use openphotex_sim::mtm2::world::ground::{create_terrain_ground, Mtm2Ground, TerrainGround};
use openphotex_sim::mtm2::world::road::{create_road_ground, RoadGround, RoadTriangles};
use openphotex_sim::mtm2::world::terrain::create_terrain_ft;
use rayon::prelude::*;

const MASK_TEXELS_PER_FT: f64 = 1.0;
const MASK_MAX_SIDE: f64 = 4096.0;
/// MTM2 surface values by the `.TTX` surface type: Road, Curb, Grass, Dirt, Rocks (`CPR_SURFACE_VALUES`).
pub const CPR_SURFACE_VALUES: [i32; 5] = [100, 100, 600, 200, 1200];
const WALL_THICKNESS_FT: f64 = 1.0;

/// A road mesh before its textures are in the table: the `.TTX` slot, or the fence.
pub struct RoadMeshData {
    pub slot: Option<usize>,
    pub wall: bool,
    pub mesh: Mesh,
}

/// The road layer for drawing, its textures by `.TTX` slot.
pub struct RoadLayerRender {
    pub meshes: Vec<RoadMeshData>,
    pub textures: Vec<Option<Texture>>,
    pub fence: Option<Texture>,
    pub mask: Option<(u32, u32, Vec<u8>, [f64; 4])>,
}

/// `buildCprRoadLayer`'s result.
pub struct CprRoadLayer {
    pub missing: Vec<String>,
    pub lap_length_ft: Option<f64>,
    pub render: RoadLayerRender,
    pub sim_road: SurfaceTriangles,
    pub sim_walls: Vec<Wall>,
    pub sim_line: Vec<CprLinePoint>,
}

/// A road texture coloured by its own palette (`ART\<stem>.ACT`) when it has one, else the level's (`roadTexture`).
fn road_texture(vfs: &PodSet, name: &str, level_palette: Option<&[u8]>, cutout: bool) -> Option<Texture> {
    let stem = stem_of(name);
    let raw = vfs.read(&format!("ART\\{stem}.RAW")).ok().flatten()?;
    if raw_texture_side(raw.len(), RawTextureFamily::Classic) == 0 {
        return None;
    }
    let own = vfs.read(&format!("ART\\{stem}.ACT")).ok().flatten().and_then(|a| decode_act_palette(&a));
    let palette = own.as_deref().or(level_palette)?;
    let image = decode_raw_texture(&raw, palette, DecodeRawTextureOptions { family: RawTextureFamily::Classic, cutout }).ok()?;
    Some(Texture { name: name.to_uppercase(), width: image.width as u32, height: image.height as u32, rgba: image.rgba, source: ArtSource::Raw, has_alpha: image.has_alpha })
}

/// Where the road covers the ground from above: one byte a texel over its bounding box (`roadMask`).
fn road_mask(quads: &[CprRoadQuad]) -> Option<(u32, u32, Vec<u8>, [f64; 4])> {
    let (mut min_x, mut min_z, mut max_x, mut max_z) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for q in quads {
        for p in &q.corners {
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_z = min_z.min(p[2]);
            max_z = max_z.max(p[2]);
        }
    }
    if !(max_x > min_x) || !(max_z > min_z) {
        return None;
    }
    let scale = MASK_TEXELS_PER_FT.min(MASK_MAX_SIDE / (max_x - min_x)).min(MASK_MAX_SIDE / (max_z - min_z));
    let width = (((max_x - min_x) * scale).ceil() as usize).max(1);
    let height = (((max_z - min_z) * scale).ceil() as usize).max(1);
    let mut data = vec![0u8; width * height];
    let mut fill = |a: &[f64; 3], b: &[f64; 3], c: &[f64; 3]| {
        let (ax, az) = ((a[0] - min_x) * scale, (a[2] - min_z) * scale);
        let (bx, bz) = ((b[0] - min_x) * scale, (b[2] - min_z) * scale);
        let (cx, cz) = ((c[0] - min_x) * scale, (c[2] - min_z) * scale);
        let x0 = ax.min(bx).min(cx).floor().max(0.0) as i64;
        let x1 = (ax.max(bx).max(cx).ceil() as i64).min(width as i64 - 1);
        let z0 = az.min(bz).min(cz).floor().max(0.0) as i64;
        let z1 = (az.max(bz).max(cz).ceil() as i64).min(height as i64 - 1);
        for z in z0..=z1 {
            for x in x0..=x1 {
                let (px, pz) = (x as f64 + 0.5, z as f64 + 0.5);
                let d1 = (px - ax) * (bz - az) - (pz - az) * (bx - ax);
                let d2 = (px - bx) * (cz - bz) - (pz - bz) * (cx - bx);
                let d3 = (px - cx) * (az - cz) - (pz - cz) * (ax - cx);
                if !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0)) {
                    data[z as usize * width + x as usize] = 255;
                }
            }
        }
    };
    for q in quads {
        fill(&q.corners[0], &q.corners[1], &q.corners[2]);
        fill(&q.corners[0], &q.corners[2], &q.corners[3]);
    }
    Some((width as u32, height as u32, data, [min_x, min_z, width as f64 / scale, height as f64 / scale]))
}

/// A stand-in for the catch fence when CPR's STARTUP.POD is not mounted (`catchFenceStandIn`).
pub fn catch_fence_stand_in(side: usize) -> Texture {
    let mut rgba = vec![0u8; side * side * 4];
    let s = side as f64;
    let cables: Vec<usize> = [0.0, 1.0, s * 0.22, s * 0.4, s * 0.58, s * 0.76, s - 2.0, s - 1.0].iter().map(|v| (v + 0.5).floor() as usize).collect();
    for y in 0..side {
        for x in 0..side {
            let post = x < 2 || x >= side - 2;
            if !post && !cables.contains(&y) {
                continue;
            }
            let shade = if post { 150 } else { 185 };
            let o = (y * side + x) * 4;
            rgba[o..o + 4].copy_from_slice(&[shade, shade, shade + 6, 255]);
        }
    }
    Texture { name: "fence".into(), width: side as u32, height: side as u32, rgba, source: ArtSource::Generated, has_alpha: true }
}

/// A quad's normal over all four corners for the winding `o` (Newell's method; `quadNormal`).
pub fn quad_normal(s: &[[f64; 3]; 4], o: [usize; 4]) -> [f64; 3] {
    let mut n = [0.0; 3];
    for i in 0..4 {
        let (a, c) = (s[o[i]], s[o[(i + 1) % 4]]);
        n[0] += (a[1] - c[1]) * (a[2] + c[2]);
        n[1] += (a[2] - c[2]) * (a[0] + c[0]);
        n[2] += (a[0] - c[0]) * (a[1] + c[1]);
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > 0.0 { n.map(|v| v / len) } else { [0.0, 1.0, 0.0] }
}

fn add_quad(m: &mut Mesh, corners: &[[f64; 3]; 4], uvs: &[[f64; 2]; 4], up: bool) {
    let s: [[f64; 3]; 4] = corners.map(|p| [p[0], p[1], -p[2]]);
    let mut order = [0, 1, 2, 3];
    let mut n = quad_normal(&s, order);
    if up && n[1] < 0.0 {
        order = [3, 2, 1, 0];
        n = quad_normal(&s, order);
    }
    let base = (m.positions.len() / 3) as u32;
    for k in order {
        m.positions.extend(s[k].map(|v| v as f32));
        m.normals.extend(n.map(|v| v as f32));
        m.uvs.extend([uvs[k][0] as f32, uvs[k][1] as f32]);
    }
    m.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// `buildCprRoadLayer`: `None` when the track has no road layer.
pub fn build_cpr_road_layer(vfs: &PodSet, level: &Level) -> Option<CprRoadLayer> {
    let mut stems: Vec<String> = Vec::new();
    for s in [stem_of(&level.lvl.raw_name), level.stem.clone()] {
        if !s.is_empty() && !stems.contains(&s) {
            stems.push(s);
        }
    }
    let (stem, trk) = stems.iter().find_map(|s| vfs.read(&format!("DATA\\{s}.TRK")).ok().flatten().map(|b| (s.clone(), b)))?;
    let trk = parse_cpr_trk(&trk)?;
    if trk.surfaces.len() < 2 {
        return None;
    }
    let ttx = vfs.read(&format!("DATA\\{stem}.TTX")).ok().flatten().map(|b| parse_cpr_ttx(&b)).unwrap_or_default();
    let road = build_cpr_road(&trk.surfaces, Some(ttx.len().max(1)));
    let palette = level.palette.as_deref();
    let textures: Vec<Option<Texture>> = ttx.par_iter().map(|e| road_texture(vfs, &pod_path_title(&e.name), palette, false)).collect();
    let missing: Vec<String> = ttx.iter().zip(&textures).filter(|(_, t)| t.is_none()).map(|(e, _)| format!("ART\\{}", pod_path_title(&e.name))).collect();
    let fence = if road.walls.iter().any(|w| w.panels.iter().any(|p| p.fence)) {
        Some(CPR_CATCH_FENCE_NAMES.iter().find_map(|n| road_texture(vfs, &pod_path_title(n), palette, true)).unwrap_or_else(|| catch_fence_stand_in(64)))
    } else {
        None
    };
    // One mesh per texture and kind, in first use order.
    let mut buckets: Vec<((bool, Option<usize>), Mesh)> = Vec::new();
    fn bucket(b: &mut Vec<((bool, Option<usize>), Mesh)>, key: (bool, Option<usize>)) -> &mut Mesh {
        let i = match b.iter().position(|(k, _)| *k == key) {
            Some(i) => i,
            None => {
                b.push((key, Mesh::default()));
                b.len() - 1
            }
        };
        &mut b[i].1
    }
    let mut sim = SurfaceTriangles::default();
    for q in &road.quads {
        add_quad(bucket(&mut buckets, (false, Some(q.texture.max(0) as usize))), &q.corners, &q.uvs, true);
        let [p0, p1, p2, p3] = q.corners;
        for p in [p0, p1, p2, p0, p2, p3] {
            sim.positions.extend(p.map(|v| v as f32));
        }
        let flags = ttx.get(q.texture.max(0) as usize).map_or(0.0, |e| e.flags);
        let value = CPR_SURFACE_VALUES.get(flags as usize).copied().filter(|_| flags >= 0.0 && flags.fract() == 0.0).unwrap_or(CPR_SURFACE_VALUES[0]);
        sim.surface_values.extend([value, value]);
    }
    let mut walls = Vec::new();
    for wall in &road.walls {
        let (from, to) = (wall.from, wall.to);
        for panel in &wall.panels {
            let key = (true, if panel.fence { None } else { Some(panel.texture.max(0) as usize) });
            let uvs = [[0.0, panel.v_bottom], [wall.u_repeat, panel.v_bottom], [wall.u_repeat, panel.v_top], [0.0, panel.v_top]];
            let face = |a: [f64; 3], z: [f64; 3]| {
                [
                    [a[0], a[1] + panel.base_ft, a[2]],
                    [z[0], z[1] + panel.base_ft, z[2]],
                    [z[0], z[1] + panel.top_ft, z[2]],
                    [a[0], a[1] + panel.top_ft, a[2]],
                ]
            };
            let m = bucket(&mut buckets, key);
            add_quad(m, &face(from, to), &uvs, false);
            add_quad(m, &face(to, from), &uvs, false);
        }
        if !wall.solid {
            continue;
        }
        let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
        let length = dx.hypot(dz);
        if length < 0.01 {
            continue;
        }
        let low = from[1].min(to[1]);
        let high = from[1].max(to[1]) + wall.height_ft;
        walls.push(Wall {
            pos: [(from[0] + to[0]) / 2.0, (low + high) / 2.0, (from[2] + to[2]) / 2.0],
            size: [WALL_THICKNESS_FT, high - low, length],
            psi: dx.atan2(dz),
            ..Default::default()
        });
    }
    let line = cpr_centreline(&trk.surfaces).into_iter().map(|p| CprLinePoint { pos: p.pos, left: p.left, right: p.right }).collect();
    Some(CprRoadLayer {
        missing,
        lap_length_ft: trk.length,
        render: RoadLayerRender {
            mask: road_mask(&road.quads),
            meshes: buckets.into_iter().map(|((wall, slot), mesh)| RoadMeshData { slot, wall, mesh }).collect(),
            textures,
            fence,
        },
        sim_road: sim,
        sim_walls: walls,
        sim_line: line,
    })
}

/// The road layer's render data with its textures moved into the build's table.
pub fn add_road_render(render: &mut RenderData, r: RoadLayerRender) -> RoadRender {
    let mut push = |t: Texture| {
        render.textures.push(t);
        render.textures.len() - 1
    };
    let textures: Vec<Option<usize>> = r.textures.into_iter().map(|t| t.map(&mut push)).collect();
    let fence = r.fence.map(&mut push);
    RoadRender {
        meshes: r.meshes.into_iter().map(|m| RoadMesh { slot: m.slot, wall: m.wall, mesh: m.mesh }).collect(),
        textures,
        fence,
        mask: r.mask,
    }
}

/// The ground of a CPR track as the simulation has it: the terrain, and the road layer over it.
pub struct CprGround {
    terrain: TerrainGround,
    road: Option<RoadGround<TerrainGround>>,
}

impl CprGround {
    pub fn new(level: &Level, road: Option<&CprRoadLayer>) -> Self {
        let terrain = create_terrain_ft(level.heights_ft.clone().unwrap_or_else(|| vec![0.0; 65536]), None, None, 256)
            .expect("CPR's heights are 256 x 256");
        let ground = create_terrain_ground(terrain, None, 0, None, &MTM2_RULES);
        let road = road.map(|r| {
            create_road_ground(ground.clone(), RoadTriangles { positions: &r.sim_road.positions, surface_values: &r.sim_road.surface_values })
        });
        Self { terrain: ground, road }
    }

    /// The ground's height, the road where it lies over the terrain.
    pub fn height(&self, x: f64, z: f64) -> f64 {
        match &self.road {
            Some(r) => r.height(x, z),
            None => self.terrain.height(x, z),
        }
    }

    /// Whether a CPR object stands on or over the road layer (its centre, a corner or a side's middle; `overRoad`).
    pub fn over_road(&self, b: &SitBox, bounds: Option<&Bounds>) -> bool {
        let Some(road) = &self.road else { return false };
        let Some(pos) = b.position_ft else { return false };
        let size = b.size_ft.unwrap_or([0.0; 3]);
        let hx = bounds.map_or(size[1] / 2.0, |bd| (bd.max[0] - bd.min[0]) / 2.0);
        let hz = bounds.map_or(size[0] / 2.0, |bd| (bd.max[2] - bd.min[2]) / 2.0);
        let (sin, cos) = (b.psi.sin(), b.psi.cos());
        for a in [-1.0, 0.0, 1.0] {
            for c in [-1.0, 0.0, 1.0] {
                let x = pos[0] + a * hx * cos + c * hz * sin;
                let z = pos[2] - a * hx * sin + c * hz * cos;
                if road.road_height(x, z).is_some() {
                    return true;
                }
            }
        }
        false
    }
}

/// The lap's checkpoints from the type 6 boxes in file order: the three pit-lane ones left out, the fourth (start and
/// finish) last, each turned to face along the course (`cprLapCheckpointBoxes`).
pub fn cpr_lap_checkpoint_boxes(boxes: &[SitBox], course: &[SitCourseSegment]) -> Vec<SitBox> {
    let all: Vec<&SitBox> = boxes.iter().filter(|b| b.box_type == 6.0 && b.position_ft.is_some()).collect();
    let lap: Vec<&SitBox> = if all.len() >= 4 { all[4..].iter().copied().chain(std::iter::once(all[3])).collect() } else { all };
    let straights: Vec<([f64; 3], [f64; 3])> = course.iter().map(|g| (g.start_ft, g.end_ft)).collect();
    lap.into_iter()
        .map(|b| {
            let mut out = b.clone();
            out.psi = along_course(b.position_ft.unwrap(), b.psi, &straights);
            out
        })
        .collect()
}

/// `psi`, or that plus half a turn when it faces against the nearest course straight (`alongCourse`).
pub fn along_course(pos: [f64; 3], psi: f64, course: &[([f64; 3], [f64; 3])]) -> f64 {
    let mut best: Option<[f64; 2]> = None;
    let mut best_distance = f64::INFINITY;
    for (s, e) in course {
        let (ax, az, dx, dz) = (s[0], s[2], e[0] - s[0], e[2] - s[2]);
        let length_sq = dx * dx + dz * dz;
        let length_sq = if length_sq == 0.0 { 1.0 } else { length_sq };
        let t = (((pos[0] - ax) * dx + (pos[2] - az) * dz) / length_sq).clamp(0.0, 1.0);
        let distance = (pos[0] - (ax + dx * t)).hypot(pos[2] - (az + dz * t));
        if distance < best_distance {
            best_distance = distance;
            best = Some([dx, dz]);
        }
    }
    match best {
        Some([dx, dz]) if psi.sin() * dx + psi.cos() * dz < 0.0 => psi + std::f64::consts::PI,
        _ => psi,
    }
}
