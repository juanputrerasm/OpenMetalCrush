//! The placed models that animate (keyframed BINs: Outback's pump jacks, a top-crush car's cab, a 4x4 Evolution
//! placement's animated model). Ports OpenMTM2 `src/render/track-scene.js` `placeAnimatedObjects` and the morphing
//! loop of `updateTrackWorld`, with `keyframedOnClock` (commit 0a7455a).
//!
//! three.js gives each placement a mesh with its own morph targets. Here a placed model whose placements share a pose
//! (every placement of a model on the world's clock does, as in OpenMTM2) keeps one copy of its vertices in the
//! track's vertex buffer, drawn by the placed objects' own instanced draws in every copy of the world, with the
//! Community Patch 3 shading, the sun's shadows and the moved objects' places as any placed model. Each frame the CPU
//! works out the frames' weights (`pose`) and, where they changed, a compute pass (keyframed.wgsl) blends the frames'
//! positions and normals, kept in a storage buffer, into those vertices: the morph drawer's blend (evo_life.rs), done
//! once a pose instead of once a vertex drawn.

use bytemuck::{Pod, Zeroable};
use omc_rules::keyframe_spline::{crush_weights, keyframe_weights, DEFAULT_FRAME_SECONDS};

/// A placed model's frames, as the scene hands them over: each frame's positions and normals in the scene mesh's
/// vertex order (frame 0 the mesh's own), with what poses it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Keyframes {
    pub frames: Vec<(Vec<f32>, Vec<f32>)>,
    /// The placement's own time a frame (`mesh.userData.frameSeconds`: a 4x4 Evolution placement's `timePerFrame`);
    /// `None` for the rest, which take the defaults below, not the model's control file (see `pose`).
    pub frame_seconds: Option<f64>,
    /// A top-crush car's cab (`crushCar`): it stands at its car's crush, not played in time.
    pub crush: Option<CrushedCab>,
    /// A model whose vertices are given as it changes (Options, "Realistic car crushing"): its number for
    /// `Keyframed::set_live`. Its two frames are the model as it was and as it now is.
    pub live: Option<u32>,
}

/// A top-crush car's cab: its car, the most of its height it can lose, and its control file's time a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrushedCab {
    pub car: usize,
    pub most: f64,
    pub frame_seconds: Option<f64>,
}

/// The time a frame of the morphing loop when the placement gives none (`mesh.userData.frameSeconds || 0.5`).
pub const LOOP_FRAME_SECONDS: f64 = 0.5;
/// The frames CP4's keyframed shapes take from a model (`keyframedOnClock`: `Math.min(n, 16)`).
pub const CLOCK_FRAMES: usize = 16;

/// Each frame's weight this frame (`updateTrackWorld`'s `parts.morphing` loop): frame 0 is the mesh, which takes what
/// the morph targets leave of 1 (three.js's `morphTargetBaseInfluence`).
///
/// - A top-crush cab: the game's spline at its crush (`crush_weights`), `crush[car]` (0 before any).
/// - With the session's race clock (`keyframedOnClock`, `clock` finite: the CommPatch4 physics with keyframed
///   collision): the game's spline through the first `CLOCK_FRAMES` frames at the placement's frame time or
///   `DEFAULT_FRAME_SECONDS`.
/// - Otherwise the loop on the world's `time`: straight between a frame and the next at the placement's frame time or
///   `LOOP_FRAME_SECONDS`, the last running into frame 0.
///
/// As OpenMTM2's race world draws them: the model's own frame time (its control file's) is read for a cab alone
/// (docs/OPENMTM2_BUGS.md).
pub fn pose(frame_count: usize, frame_seconds: Option<f64>, cab: Option<CrushedCab>, time: f64, clock: Option<f64>, crush: &[f64]) -> Vec<f64> {
    let n = frame_count;
    let mut w = vec![0.0; n];
    if n == 0 {
        return w;
    }
    let own = frame_seconds.filter(|s| *s > 0.0);
    if let Some(cab) = cab {
        w = crush_weights(crush.get(cab.car).copied().unwrap_or(0.0), cab.most, n, cab.frame_seconds);
    } else if let Some(clock) = clock.filter(|c| c.is_finite()) {
        let frames = n.min(CLOCK_FRAMES);
        let s = keyframe_weights(clock, frames, own.unwrap_or(DEFAULT_FRAME_SECONDS));
        w[1..frames].copy_from_slice(&s[1..frames]);
    } else {
        let p = (time / own.unwrap_or(LOOP_FRAME_SECONDS)) % n as f64;
        let from = (p.floor() as usize).min(n - 1);
        let to = (from + 1) % n;
        let t = p - from as f64;
        if from > 0 {
            w[from] += 1.0 - t;
        }
        if to > 0 {
            w[to] += t;
        }
    }
    w[0] = 1.0 - w[1..].iter().sum::<f64>();
    w
}

/// The (at most) four frames that weigh most and their weights; the rest weigh nothing (a spline reaches four frames,
/// the loop and a crush two besides frame 0's remainder).
pub fn four(weights: &[f64]) -> ([u32; 4], [f32; 4]) {
    let mut picked: Vec<(usize, f64)> = weights.iter().copied().enumerate().filter(|(_, x)| *x != 0.0).collect();
    picked.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    let (mut f, mut ws) = ([0u32; 4], [0f32; 4]);
    for (k, (i, x)) in picked.into_iter().take(4).enumerate() {
        f[k] = i as u32;
        ws[k] = x as f32;
    }
    (f, ws)
}

/// One pose's uniform (keyframed.wgsl `Pose`), `POSE_STRIDE` apart.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, PartialEq)]
struct PoseGpu {
    /// x: the first vertex's first word in the bound range of the track's vertices; y: its vertices; z: its frames'
    /// first vec4 in the frames' buffer; w: its frames.
    mesh: [u32; 4],
    frames: [u32; 4],
    weights: [f32; 4],
}

/// The dynamic offset's step between poses (a uniform's offset alignment, at most 256 on every adapter).
const POSE_STRIDE: u64 = 256;
/// A vertex of the track's (renderer.rs `Vertex`), in words: the position at 0, the normal at 7.
const VERTEX_WORDS: u32 = 12;
const WORKGROUP: u32 = 64;

/// A placed model's pose on the GPU.
struct Group {
    frame_count: usize,
    frame_seconds: Option<f64>,
    crush: Option<CrushedCab>,
    /// Its number for `set_live`, and whether it was given vertices since the last blend.
    live: Option<u32>,
    given: bool,
    vertices: u32,
    bind: wgpu::BindGroup,
    gpu: PoseGpu,
    /// The pose last blended (`None` before the first).
    last: Option<([u32; 4], [f32; 4])>,
}

/// The keyframed placed models of a loaded track and the world's animation clock (`world.userData.animationTime`,
/// `keyframeClock`, `crush`).
pub struct Keyframed {
    groups: Vec<Group>,
    pipeline: wgpu::ComputePipeline,
    frames: wgpu::Buffer,
    poses: wgpu::Buffer,
    time: f64,
    clock: Option<f64>,
    crush: Vec<f64>,
    /// Whether the poses need blending this frame (`frame`).
    due: bool,
    pub bytes: u64,
}

/// A keyframed placed model in the track's buffers: its frames, its first vertex and its vertex count.
pub struct KeyframedMesh<'a> {
    pub keyframes: &'a Keyframes,
    pub first_vertex: u32,
    pub vertices: u32,
}

impl Keyframed {
    /// The blend's pipeline, the frames' buffer and a bind group a placed model over its run of `vertices` (the track's,
    /// made with `STORAGE`). `None` with nothing to animate.
    pub fn new(d: &wgpu::Device, shaders: &mut crate::shader::Shaders, vertices: &wgpu::Buffer, meshes: &[KeyframedMesh]) -> Result<Option<Keyframed>, String> {
        use wgpu::util::DeviceExt;
        let limits = d.limits();
        let vertex_bytes = (VERTEX_WORDS * 4) as u64;
        let align = limits.min_storage_buffer_offset_alignment.max(4) as u64;
        // Every placed model's frames: its positions, then its normals, a vec4 a vertex (evo_life.rs's layout); a frame
        // short of the mesh's vertices takes frame 0's there. A model past the binding's limit keeps frame 0.
        let mut data: Vec<[f32; 4]> = Vec::new();
        let mut kept: Vec<(&KeyframedMesh, u32)> = Vec::new();
        for m in meshes.iter().filter(|m| m.keyframes.frames.len() > 1 && m.vertices > 0) {
            let n = m.vertices as usize;
            let frames = &m.keyframes.frames;
            let size = (frames.len() * n * 2 * 16) as u64;
            if (data.len() * 16) as u64 + size > limits.max_storage_buffer_binding_size {
                eprintln!("keyframed models: past the storage limit, a model keeps its first frame");
                continue;
            }
            let base = data.len() as u32;
            for pick in [0usize, 1] {
                for f in frames {
                    let a = if pick == 0 { &f.0 } else { &f.1 };
                    let own = if pick == 0 { &frames[0].0 } else { &frames[0].1 };
                    data.extend((0..n).map(|v| {
                        let src = if a.len() >= (v + 1) * 3 { a } else { own };
                        let at = |k: usize| src.get(v * 3 + k).copied().unwrap_or(if pick == 1 && k == 1 { 1.0 } else { 0.0 });
                        [at(0), at(1), at(2), 0.0]
                    }));
                }
            }
            kept.push((m, base));
        }
        if kept.is_empty() {
            return Ok(None);
        }
        let frames = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("keyframed frames"), contents: bytemuck::cast_slice(&data), usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST });
        let poses = d.create_buffer(&wgpu::BufferDescriptor { label: Some("keyframed poses"), size: kept.len() as u64 * POSE_STRIDE, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let entry = |binding: u32, ty: wgpu::BufferBindingType, dynamic: bool| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: dynamic, min_binding_size: None }, count: None };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("keyframed"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Storage { read_only: true }, false),
                entry(1, wgpu::BufferBindingType::Storage { read_only: false }, false),
                entry(2, wgpu::BufferBindingType::Uniform, true),
            ],
        });
        let module = shaders.module(d, crate::shader::KEYFRAMED, &[])?;
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("keyframed"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("keyframed"), layout: Some(&pl), module: &module, entry_point: Some("cs_main"), compilation_options: Default::default(), cache: crate::pipeline_cache::get(d) });
        let groups = kept
            .into_iter()
            .map(|(m, base)| {
                // The placed model's run of the track's vertices, from the storage offset's alignment below it.
                let start = m.first_vertex as u64 * vertex_bytes;
                let offset = start / align * align;
                let end = start + m.vertices as u64 * vertex_bytes;
                let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("keyframed"),
                    layout: &layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: frames.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: vertices, offset, size: wgpu::BufferSize::new(end - offset) }) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &poses, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<PoseGpu>() as u64) }) },
                    ],
                });
                let k = m.keyframes;
                Group {
                    frame_count: k.frames.len(),
                    frame_seconds: k.frame_seconds,
                    crush: k.crush,
                    live: k.live,
                    given: false,
                    vertices: m.vertices,
                    bind,
                    gpu: PoseGpu { mesh: [((start - offset) / 4) as u32, m.vertices, base, k.frames.len() as u32], frames: [0; 4], weights: [1.0, 0.0, 0.0, 0.0] },
                    last: None,
                }
            })
            .collect::<Vec<_>>();
        let bytes = (data.len() * 16) as u64 + groups.len() as u64 * POSE_STRIDE;
        Ok(Some(Keyframed { groups, pipeline, frames, poses, time: 0.0, clock: None, crush: Vec::new(), due: false, bytes }))
    }

    /// The world's clock moves on by `dt` (`updateTrackWorld`: `animationTime += dt`); `clock` the session's race clock
    /// this frame (race.js `keyframeClock`, `None` without it); `crush` each top-crush car's share when the frame has
    /// them (kept otherwise, as `world.userData.crush`).
    pub fn advance(&mut self, dt: f64, clock: Option<f64>, crush: Option<&[f64]>) {
        self.time += dt;
        self.clock = clock.filter(|c| c.is_finite());
        if let Some(c) = crush.filter(|c| !c.is_empty()) {
            self.crush.clear();
            self.crush.extend_from_slice(c);
        }
    }

    /// Live model `id`'s vertices as they now are (x, y, z each, in its mesh's order): drawn from the next frame on.
    pub fn set_live(&mut self, q: &wgpu::Queue, id: u32, positions: &[f32], normals: &[f32]) {
        let Some(g) = self.groups.iter_mut().find(|g| g.live == Some(id)) else { return };
        let n = g.vertices as u64;
        if positions.len() as u64 != n * 3 || normals.len() as u64 != n * 3 {
            return;
        }
        // Its second frame: the positions after the first's, the normals after both frames' positions and the first's.
        for (data, at) in [(positions, n), (normals, n * 3)] {
            let v: Vec<[f32; 4]> = data.as_chunks::<3>().0.iter().map(|p| [p[0], p[1], p[2], 0.0]).collect();
            q.write_buffer(&self.frames, (g.gpu.mesh[2] as u64 + at) * 16, bytemuck::cast_slice(&v));
        }
        g.given = true;
    }

    /// The poses this frame: whether any changed (it then casts anew, as `invalidateIfMoved` redraws the shadows of
    /// the keyframed models while the clock runs).
    pub fn frame(&mut self, q: &wgpu::Queue) -> bool {
        let mut changed = false;
        for g in &mut self.groups {
            let now = match (g.live, g.given, g.last) {
                (Some(_), true, _) => ([1, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
                (Some(_), false, last) => last.unwrap_or(([0; 4], [1.0, 0.0, 0.0, 0.0])),
                _ => four(&pose(g.frame_count, g.frame_seconds, g.crush, self.time, self.clock, &self.crush)),
            };
            if std::mem::take(&mut g.given) || g.last != Some(now) {
                g.last = Some(now);
                g.gpu.frames = now.0;
                g.gpu.weights = now.1;
                changed = true;
            }
        }
        if changed {
            let mut bytes = vec![0u8; self.groups.len() * POSE_STRIDE as usize];
            for (k, g) in self.groups.iter().enumerate() {
                let at = k * POSE_STRIDE as usize;
                bytes[at..at + std::mem::size_of::<PoseGpu>()].copy_from_slice(bytemuck::bytes_of(&g.gpu));
            }
            q.write_buffer(&self.poses, 0, &bytes);
        }
        self.due = changed;
        changed
    }

    /// Blends the poses that changed into the track's vertices, before anything draws them.
    pub fn dispatch(&self, encoder: &mut wgpu::CommandEncoder) {
        if !self.due {
            return;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("keyframed"), timestamp_writes: None });
        pass.set_pipeline(&self.pipeline);
        for (k, g) in self.groups.iter().enumerate() {
            pass.set_bind_group(0, &g.bind, &[(k as u64 * POSE_STRIDE) as u32]);
            pass.dispatch_workgroups(g.vertices.div_ceil(WORKGROUP), 1, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(w: &[f64]) -> f64 {
        w.iter().sum()
    }

    #[test]
    fn the_loop_runs_straight_from_frame_to_frame_at_half_a_second() {
        // 8 frames (Outback's PUMPJACK.BIN): 0.75 s is half way from frame 1 to frame 2.
        let w = pose(8, None, None, 0.75, None, &[]);
        assert!((w[1] - 0.5).abs() < 1e-12 && (w[2] - 0.5).abs() < 1e-12);
        assert!(w[0].abs() < 1e-12 && (sum(&w) - 1.0).abs() < 1e-12);
        // The last frame runs into frame 0, which takes what the targets leave.
        let w = pose(8, None, None, 3.75, None, &[]);
        assert!((w[7] - 0.5).abs() < 1e-12 && (w[0] - 0.5).abs() < 1e-12);
        // A placement's own frame time.
        let w = pose(4, Some(2.0), None, 3.0, None, &[]);
        assert!((w[1] - 0.5).abs() < 1e-12 && (w[2] - 0.5).abs() < 1e-12);
    }

    #[test]
    fn on_the_race_clock_the_spline_takes_the_first_sixteen_frames() {
        // Frame 0 until the green flag.
        let w = pose(8, None, None, 5.0, Some(0.0), &[]);
        assert!((w[0] - 1.0).abs() < 1e-12 && w[1..].iter().all(|x| x.abs() < 1e-12));
        // One second a frame without the placement's own time, the game's spline.
        let w = pose(8, None, None, 0.0, Some(2.5), &[]);
        let s = keyframe_weights(2.5, 8, 1.0);
        for k in 0..8 {
            assert!((w[k] - s[k]).abs() < 1e-12);
        }
        // Twenty frames: the clock's spline over sixteen, the rest weighing nothing.
        let w = pose(20, Some(0.25), None, 0.0, Some(3.9), &[]);
        let s = keyframe_weights(3.9, 16, 0.25);
        assert!(w[16..].iter().all(|x| *x == 0.0));
        for k in 0..16 {
            assert!((w[k] - s[k]).abs() < 1e-12);
        }
        // A clock that is not a number is no clock.
        assert_eq!(pose(8, None, None, 0.75, Some(f64::NAN), &[]), pose(8, None, None, 0.75, None, &[]));
    }

    #[test]
    fn a_crushed_cab_stands_at_its_crush() {
        // The stock wreck, two frames of a second, crushed as far as it goes: 0.4375 of its height, where the flat frame
        // weighs 0.407 and the roof (1.66 ft over the cab's middle, 2.34 ft under it when flat) is level with the body.
        let cab = |car| Some(CrushedCab { car, most: 0.4375, frame_seconds: Some(1.0) });
        let w = pose(2, None, cab(1), 9.0, Some(3.0), &[0.0, 1.0]);
        assert!((w[1] - 0.407).abs() < 1e-3 && (sum(&w) - 1.0).abs() < 1e-6);
        assert!((1.664 * w[0] - 2.336 * w[1] - 0.03).abs() < 0.01);
        // No crush yet: intact.
        let w = pose(2, None, cab(3), 9.0, None, &[0.5]);
        assert!((w[0] - 1.0).abs() < 1e-12);
    }

    #[test]
    fn four_keeps_the_heaviest_frames() {
        let (f, w) = four(&[1e-17, 0.1, 0.6, 0.35, -0.05]);
        assert_eq!(f, [2, 3, 1, 4]);
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert_eq!(four(&[1.0, 0.0]), ([0, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]));
    }
}
