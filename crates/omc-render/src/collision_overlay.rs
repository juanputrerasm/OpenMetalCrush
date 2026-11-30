//! The collision boxes and ramps drawn over the world (GOLD's Ctrl+B: solid, wireframe, off). Ports OpenMTM2
//! `src/render/collision-overlay.js` `createCollisionOverlay`: each is the box the simulation collides with, centred on
//! its position, turned by its angles, sized by its model's bounds when it has one, else by the SIT. Made when first asked
//! for (gold-mode.js `overlayNow`), drawn with the world's line pipeline (the edges) and its blended pipeline (the
//! faces), unlit and fogged as three.js's basic materials are.

use crate::renderer::Vertex;
use crate::scene::{Lighting, Material};
use wgpu::util::DeviceExt;

/// `OVERLAY_MODES`.
pub const MODES: [&str; 3] = ["off", "wireframe", "solid"];

/// A box as drawn: its scene matrix (column-major, the size folded in) and whether it is a ramp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayBox {
    pub matrix: [f32; 16],
    pub ramp: bool,
}

/// The line colours (`0xffe14d` boxes, `0x4dd2ff` ramps) and the fills' (`0xff4d4d`, `0x4dd2ff`, opacity 0.35).
const BOX_LINE: [u8; 4] = [0xff, 0xe1, 0x4d, 255];
const RAMP_LINE: [u8; 4] = [0x4d, 0xd2, 0xff, 255];
const BOX_FILL: [u8; 4] = [0xff, 0x4d, 0x4d, 89];
const RAMP_FILL: [u8; 4] = [0x4d, 0xd2, 0xff, 89];

/// The unit box's corners and its twelve edges (`EdgesGeometry(BoxGeometry(1, 1, 1))`) and twelve triangles.
const CORNERS: [[f32; 3]; 8] = [[-0.5, -0.5, -0.5], [0.5, -0.5, -0.5], [0.5, 0.5, -0.5], [-0.5, 0.5, -0.5], [-0.5, -0.5, 0.5], [0.5, -0.5, 0.5], [0.5, 0.5, 0.5], [-0.5, 0.5, 0.5]];
const EDGES: [[usize; 2]; 12] = [[0, 1], [1, 2], [2, 3], [3, 0], [4, 5], [5, 6], [6, 7], [7, 4], [0, 4], [1, 5], [2, 6], [3, 7]];
const FACES: [u32; 36] = [0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 3, 7, 6, 3, 6, 2, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5];

/// A line vertex as the world's line pipeline reads it (renderer.rs `LineVertex`).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LinePoint {
    pos: [f32; 3],
    color: [u8; 4],
}

/// The overlay on the GPU, and which of its modes shows.
pub struct CollisionOverlay {
    lines: Option<(wgpu::Buffer, u32)>,
    faces: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
    mode: usize,
}

fn at(m: &[f32; 16], p: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| m[k] * p[0] + m[4 + k] * p[1] + m[8 + k] * p[2] + m[12 + k])
}

impl CollisionOverlay {
    /// The boxes' edges and faces, in the world's frame, off (`setMode(0)`).
    pub fn new(d: &wgpu::Device, boxes: &[OverlayBox]) -> CollisionOverlay {
        let mut lines: Vec<LinePoint> = Vec::with_capacity(boxes.len() * 24);
        let mut verts: Vec<Vertex> = Vec::with_capacity(boxes.len() * 8);
        let mut indices: Vec<u32> = Vec::with_capacity(boxes.len() * 36);
        for b in boxes {
            let corners = CORNERS.map(|c| at(&b.matrix, c));
            let color = if b.ramp { RAMP_LINE } else { BOX_LINE };
            lines.extend(EDGES.iter().flat_map(|e| e.map(|k| LinePoint { pos: corners[k], color })));
            let fill = Material { color: if b.ramp { RAMP_FILL } else { BOX_FILL }, lighting: Lighting::Unlit, blended: true, double_sided: true, ..Default::default() };
            let base = verts.len() as u32;
            verts.extend(corners.iter().map(|&p| crate::renderer::material_vertex(&fill, p, [0.0, 0.0], None, [255; 4])));
            indices.extend(FACES.iter().map(|i| base + i));
        }
        let buf = |label: &str, bytes: &[u8], usage: wgpu::BufferUsages| d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytes, usage });
        CollisionOverlay {
            lines: (!lines.is_empty()).then(|| (buf("collision edges", bytemuck::cast_slice(&lines), wgpu::BufferUsages::VERTEX), lines.len() as u32)),
            faces: (!indices.is_empty()).then(|| (buf("collision faces", bytemuck::cast_slice(&verts), wgpu::BufferUsages::VERTEX), buf("collision face indices", bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX), indices.len() as u32)),
            mode: 0,
        }
    }

    /// The next mode (`cycle`): off, wireframe, solid. Returns its name.
    pub fn cycle(&mut self) -> &'static str {
        self.mode = (self.mode + 1) % MODES.len();
        MODES[self.mode]
    }

    /// The edges (wireframe) with `line`, or the faces (solid) with `fill` (the world's blended, double-sided, no copies),
    /// over the track's `group0` (the view and its instances) at the identity instance `slot`, `white` the white texture.
    pub fn draw(&self, pass: &mut wgpu::RenderPass, (line, fill): (&wgpu::RenderPipeline, &wgpu::RenderPipeline), group0: &wgpu::BindGroup, white: &wgpu::BindGroup, slot: u32) -> (u32, u64) {
        match (self.mode, &self.lines, &self.faces) {
            (1, Some((buf, n)), _) => {
                pass.set_pipeline(line);
                pass.set_bind_group(0, group0, &[]);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..*n, 0..1);
                (1, 0)
            }
            (2, _, Some((vb, ib, n))) => {
                pass.set_pipeline(fill);
                pass.set_bind_group(0, group0, &[]);
                pass.set_bind_group(1, white, &[]);
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..*n, 0, slot..slot + 1);
                (1, *n as u64 / 3)
            }
            _ => (0, 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modes_cycle_off_wireframe_solid() {
        let mut o = CollisionOverlay { lines: None, faces: None, mode: 0 };
        assert_eq!([o.cycle(), o.cycle(), o.cycle()], ["wireframe", "solid", "off"]);
    }

    #[test]
    fn a_box_is_placed_by_its_matrix() {
        let mut m = [0f32; 16];
        m[0] = 2.0;
        m[5] = 4.0;
        m[10] = 6.0;
        m[12] = 10.0;
        m[15] = 1.0;
        assert_eq!(at(&m, [0.5, 0.5, 0.5]), [11.0, 2.0, 3.0]);
    }
}
