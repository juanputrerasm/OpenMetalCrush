//! What is hidden behind something else is not drawn ("Skip hidden scenery", always on). Ports OpenMTM2
//! `src/render/occlusion.js` `createOcclusion`.
//!
//! In a city most of what lies inside the view is behind the nearest walls. Each frame, once the solid scene is drawn,
//! the box round each such thing in view is asked of the graphics card (an occlusion query: did any sample of the box
//! pass the scene's depth). A thing whose box was hidden two frames running is left out of the picture, and its box is
//! asked again every frame, so it comes back the frame after its box shows. The box is `MARGIN_FT` larger every way than
//! the thing, which covers the frame or two an answer takes. Only the race camera's picture is culled this way.
//!
//! What is watched is OpenMTM2's (track-scene.js `occludees`): each placed model's draws in each world copy, its box the
//! one round all its placements (`boundInstances`), and the drawn ground's chunks in each copy. three.js leaves a hidden
//! mesh out of its list; here the placed models are drawn from render bundles recorded once, so the race camera's bundles
//! draw each model indirectly and a hidden one has its instance count set to 0 in the arguments buffer (`set_hidden`),
//! which the GPU reads as it draws: the bundles stay as they are and the processor does no more work a frame. The ground's
//! chunks are drawn one call each and are simply not called. The answers come back through a ring of read buffers, as
//! the GPU's pass times do (timing.rs), a frame or two late, as WebGL's queries do.
//!
//! The same watch also leaves out what lies wholly outside the view (`Frustum::meets_box`), as three.js does for every
//! mesh (`frustumCulled`) and OpenMTM2 gets for free: each placed model's box and each ground chunk in each copy, and a
//! whole copy of the world whose box is out of view. That part needs no answer from the GPU, so it is decided the same
//! frame and is on even without Skip hidden scenery (`Occlusion::queries` off: nothing asked, nothing occluded). A
//! placed model one of whose placements has come loose (`pin_slot`) is never left out of the picture at all: its box is
//! where it stood, not where it draws, so it is neither frustum-culled nor hidden by an answer about the old box.
//!
//! The other pictures of the world (the driving mirror's, the water's, the headset's eyes', a replay's) leave out what
//! lies outside their own view the same way (`seen_by`), asking the GPU nothing.
//!
//! OpenMetalCrush's own: the water is counted as it is drawn, and while none of it has shown for `HIDDEN_FRAMES` answers
//! the picture of the world it mirrors is not drawn (`WaterWatch`). Terrain hides a river or a lake for most of a lap of
//! many tracks, and that picture costs a tenth of the frame. The water itself is always drawn, so it is asked every
//! frame, and it mirrors the sky alone for the frame or two between its first pixel and the answer about it.

use glam::{Mat4, Vec3, Vec4};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// How much larger than the thing its box is, feet every way (`MARGIN_FT`).
pub const MARGIN_FT: f32 = 8.0;
/// How many frames running a box must have been hidden for its thing to be left out (`HIDDEN_FRAMES`).
pub const HIDDEN_FRAMES: u32 = 2;
/// The most boxes asked in one frame (a query set's size); the rest wait for a later frame.
pub const MAX_ASKED: usize = 4096;
/// Read buffers in flight.
const RING: usize = 3;
/// How much larger every way than what is watched a copy's box is, feet.
const COPY_MARGIN_FT: f32 = 256.0;

/// A box: its middle and half its size each way, scene feet.
pub type Bounds = ([f32; 3], [f32; 3]);

/// One watched thing's state (`watched`'s items).
#[derive(Debug, Clone, Copy, Default)]
struct Item {
    hidden: bool,
    runs: u32,
    /// Its box is being asked (an answer is on its way).
    pending: bool,
    /// The frame its box was last asked in.
    asked: u64,
    /// The frame from which it has been in view all along.
    since: u64,
    /// Wholly outside the view this frame (left out without asking).
    outside: bool,
}

/// The view's six planes (`THREE.Frustum.setFromProjectionMatrix`), each `n.p + d >= 0` inside, for wgpu's 0 to 1 depth.
#[derive(Debug, Clone, Copy)]
pub struct Frustum {
    planes: [Vec4; 6],
}

impl Frustum {
    pub fn new(view_proj: &Mat4) -> Frustum {
        let r = |i: usize| view_proj.row(i);
        let planes = [r(3) + r(0), r(3) - r(0), r(3) + r(1), r(3) - r(1), r(2), r(3) - r(2)].map(|p| p / p.truncate().length().max(1e-12));
        Frustum { planes }
    }

    /// `intersectsSphere`.
    pub fn meets_sphere(&self, centre: Vec3, radius: f32) -> bool {
        self.planes.iter().all(|p| p.truncate().dot(centre) + p.w >= -radius)
    }

    /// Whether a box (its middle and half its size) is not wholly outside any one plane (`intersectsBox`): the corner
    /// furthest along each plane's normal is tested.
    pub fn meets_box(&self, centre: Vec3, half: Vec3) -> bool {
        self.planes.iter().all(|p| {
            let n = p.truncate();
            n.dot(centre) + n.abs().dot(half) + p.w >= 0.0
        })
    }
}

/// The watching itself, without the GPU (`prepare`'s and the answers' bookkeeping).
#[derive(Debug, Default)]
pub struct Watch {
    items: Vec<Item>,
    frame: u64,
}

impl Watch {
    pub fn new(count: usize) -> Watch {
        Watch { items: vec![Item::default(); count], frame: 0 }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn hidden(&self, i: usize) -> bool {
        self.items.get(i).is_some_and(|t| t.hidden)
    }

    /// Left out of the picture this frame: hidden behind something, or wholly outside the view.
    pub fn left_out(&self, i: usize) -> bool {
        self.items.get(i).is_some_and(|t| t.hidden || t.outside)
    }

    /// The answer for item `i`'s box: whether any of it showed. An answer about a frame in which it was not in view all
    /// along says nothing now.
    pub fn answer(&mut self, i: usize, seen: bool) {
        let Some(t) = self.items.get_mut(i) else { return };
        t.pending = false;
        if t.asked >= t.since {
            t.runs = if seen { 0 } else { t.runs + 1 };
            t.hidden = t.runs >= HIDDEN_FRAMES;
        }
    }

    /// Before the race camera's picture (`prepare`): which items are in view (their box in the world as `bounds(i)`, None
    /// while not drawn at all), which of those are left out, and which are asked (pushed onto `ask` with their boxes,
    /// grown by the margin, up to `max_ask`). Returns how many are left out.
    pub fn prepare(&mut self, frustum: &Frustum, eye: Vec3, bounds: &dyn Fn(usize) -> Option<Bounds>, ask: &mut Vec<(u32, Bounds)>, max_ask: usize) -> usize {
        self.prepare_culled(frustum, eye, bounds, &|_| true, ask, max_ask)
    }

    /// `prepare`, and the items `cull(i)` allows are left out while their box is wholly outside the view (counted in the
    /// return). Such an item is out of view for the watching too: when it comes back it is drawn until its box has been
    /// hidden anew, so nothing learnt while it was outside leaves it out at the edge of the picture. An item `cull(i)`
    /// refuses (a placed model with a placement come loose) is left in the picture altogether: its box no longer holds
    /// what it draws, so it is neither left out for being out of view nor hidden by an answer about the old box.
    pub fn prepare_culled(&mut self, frustum: &Frustum, eye: Vec3, bounds: &dyn Fn(usize) -> Option<Bounds>, cull: &dyn Fn(usize) -> bool, ask: &mut Vec<(u32, Bounds)>, max_ask: usize) -> usize {
        self.frame += 1;
        let frame = self.frame;
        let mut left_out = 0;
        for (i, t) in self.items.iter_mut().enumerate() {
            t.outside = false;
            if !cull(i) {
                // A loose object's model: its box is where it stood, not where it draws. Keep it drawn, and ignore
                // any answer about the old box.
                t.hidden = false;
                t.runs = 0;
                t.since = frame + 1;
                continue;
            }
            let in_view = bounds(i).is_some_and(|(c, h)| {
                let (c, h) = (Vec3::from(c), Vec3::from(h) + Vec3::splat(MARGIN_FT));
                // The eye in the box: it is about the eye, and no answer could say it is hidden.
                let inside = ((eye - c).abs() - (h + Vec3::splat(2.0))).max_element() < 0.0;
                if !inside && !frustum.meets_box(c, h) {
                    t.outside = true;
                    return false;
                }
                let in_view = !inside && frustum.meets_sphere(c, h.length());
                if in_view && !t.pending && ask.len() < max_ask {
                    ask.push((i as u32, (c.to_array(), h.to_array())));
                    t.pending = true;
                    t.asked = frame;
                }
                in_view
            });
            if !in_view {
                // Out of view, or not drawn at all: when it comes back it is drawn until its box has been hidden anew.
                t.hidden = false;
                t.runs = 0;
                t.since = frame + 1;
                if t.outside {
                    left_out += 1;
                }
                continue;
            }
            if t.hidden {
                left_out += 1;
            }
        }
        left_out
    }

    /// Every pending question forgotten (its answer lost): asked again when next in view.
    fn drop_pending(&mut self, items: &[u32]) {
        for &i in items {
            if let Some(t) = self.items.get_mut(i as usize) {
                t.pending = false;
            }
        }
    }
}

/// Whether any of the water has shown lately, for the picture it mirrors (renderer.rs "water mirror").
#[derive(Debug, Default)]
pub struct WaterWatch {
    /// Answers running in which none of it showed.
    runs: u32,
    /// The mirror's camera last frame, None where the water was not in view then.
    last: Option<(Vec3, Vec3)>,
    /// Its answers from frames before this say nothing: the camera was elsewhere.
    since: u64,
    frame: u64,
    /// Asked in this frame's pass.
    wanted: bool,
}

impl WaterWatch {
    /// How far the eye goes in a frame, feet, and the least its way before and now agree, before it is another camera's.
    const CUT_FT: f32 = 60.0;
    const CUT_COS: f32 = 0.9;

    /// Before the frame's pictures: `camera` the eye and its way where the water may be in view. Whether none of it
    /// shows, so that its mirror need not be drawn. A cut to another camera starts the watching afresh, and so does
    /// water that comes back into view: what is not known to be hidden is mirrored.
    pub fn hidden(&mut self, camera: Option<(Vec3, Vec3)>) -> bool {
        self.frame += 1;
        self.wanted = camera.is_some();
        let same = camera.zip(self.last).is_some_and(|((e, f), (le, lf))| e.distance(le) < Self::CUT_FT && f.dot(lf) > Self::CUT_COS);
        self.last = camera;
        if !same {
            self.runs = 0;
            self.since = self.frame;
        }
        self.wanted && self.runs >= HIDDEN_FRAMES
    }

    /// The answer for frame `asked`: whether any of the water showed in it.
    pub fn answer(&mut self, asked: u64, seen: bool) {
        if asked >= self.since {
            self.runs = if seen { 0 } else { self.runs + 1 };
        }
    }
}

/// The box round a model's placements (track-scene.js `boundInstances`): each placement's matrix (column-major, the
/// local scale folded in) over the mesh's own box; a camera-facing model as wide every way across as it is at its widest.
pub fn instances_box(positions: &[f32], matrices: &[Mat4], facing: bool) -> Option<Bounds> {
    let n = positions.len() / 3;
    if n == 0 || matrices.is_empty() {
        return None;
    }
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    let points = positions.as_chunks::<3>().0;
    for p in points {
        lo = lo.min(Vec3::from_array(*p));
        hi = hi.max(Vec3::from_array(*p));
    }
    let (mc, mh) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
    // The geometry's bounding sphere, for a facing model's turn.
    let radius = points.iter().map(|p| (Vec3::from_array(*p) - mc).length()).fold(0.0, f32::max);
    let (mut blo, mut bhi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for m in matrices {
        let c = m.transform_point3(mc);
        // The turned box's half size: each axis' reach along the world's (`Box3.applyMatrix4`).
        let a = glam::Mat3::from_mat4(*m);
        let h = glam::Mat3::from_cols(a.x_axis.abs(), a.y_axis.abs(), a.z_axis.abs()) * mh;
        blo = blo.min(c - h);
        bhi = bhi.max(c + h);
    }
    let turn = if facing { radius } else { 0.0 };
    let h = (bhi - blo) * 0.5;
    Some((((blo + bhi) * 0.5).to_array(), [h.x + turn, h.y, h.z + turn]))
}

/// A slot of the ring: a query set, where it resolves, where it is read, and the items its queries were about.
struct Slot {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    ready: Arc<AtomicBool>,
    /// In use: resolved this frame or waiting for its map.
    busy: bool,
    items: Vec<u32>,
    /// The frame (`WaterWatch::frame`) whose water the query after the boxes' counts.
    water: Option<u64>,
}

/// One frame's questions: which slot, how many.
#[derive(Debug, Clone, Copy)]
pub struct Asking {
    slot: usize,
    count: u32,
    /// The water is counted too, by the query after the boxes'.
    water: bool,
}

impl Asking {
    fn queries(&self) -> u32 {
        self.count + self.water as u32
    }
}

/// The culling of one loaded track: the watching, the boxes' pipeline and buffer, the ring, and the placed models' draw
/// arguments.
pub struct Occlusion {
    watch: Watch,
    /// Whether the water shows, for its mirror.
    pub water: WaterWatch,
    /// The items' boxes in the world's first copy: the placed models' (`statics`), then the ground's chunks.
    boxes: Vec<Option<Bounds>>,
    /// How many of the items are placed models' draws in one copy, and how many copies there are.
    statics: usize,
    copies: usize,
    pipeline: wgpu::RenderPipeline,
    box_buf: wgpu::Buffer,
    group: wgpu::BindGroup,
    ring: Vec<Slot>,
    next: usize,
    asking: Vec<(u32, Bounds)>,
    /// The placed models' indirect draws: per copy, per static draw, `DrawIndexedIndirectArgs`; `draws_of[j]` the static
    /// draws of watched model `j`, `counts[s]` each one's instances.
    pub args: wgpu::Buffer,
    draws_of: Vec<Vec<usize>>,
    counts: Vec<u32>,
    /// Each static draw's watched model, None for what is always drawn (`seen_by`).
    watched: Vec<Option<usize>>,
    /// Whether last frame was culled (a replay's frames are not).
    was_active: bool,
    /// Each item's state as its draw arguments last had it.
    shown_hidden: Vec<bool>,
    /// Triangles left out this frame (for the frame's count).
    pub left_triangles: u64,
    triangles: Vec<u64>,
    /// Whether the race camera's picture is culled this frame (not in a replay: OpenMTM2's replay screen draws all).
    pub active: bool,
    /// Skip hidden scenery: boxes asked of the GPU and left out when hidden. Off, only what is out of view is left out.
    pub queries: bool,
    /// Each watched model's run of instances in the first copy (first, count), for `pin_slot`.
    runs: Vec<(u32, u32)>,
    /// The watched models with a placement come loose: never left out for being out of view.
    pinned: Vec<bool>,
    /// The box round the whole world in the first copy, for leaving a copy out (`copy_seen`).
    world: Bounds,
    /// Which copies of the world are in view this frame (all while not culling).
    seen: [bool; 9],
}

/// What the occlusion needs to make its draws' arguments: each static draw's index run, base vertex and instances, and
/// the box round its model's placements where it is a placed model's.
pub struct StaticDraw {
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: i32,
    pub first_instance: u32,
    pub instance_count: u32,
    pub watched: Option<Bounds>,
}

impl Occlusion {
    /// Made with the track (`createOcclusion` and the `watch` of every occludee): `statics` the scenery's draws in the
    /// order the bundles record them, `copies` 9 or 1, `instance_stride` the instances a copy takes, `chunks` the
    /// ground's chunks' boxes, `target` the race picture's format and samples, `world_ft` the world's side (a copy's
    /// box takes in at least its square), `queries` Skip hidden scenery.
    #[allow(clippy::too_many_arguments)]
    pub fn new(d: &wgpu::Device, shaders: &mut crate::shader::Shaders, view_layout: &wgpu::BindGroupLayout, target: crate::water::Target, statics: &[StaticDraw], copies: usize, instance_stride: u32, chunks: &[Bounds], world_ft: f32, queries: bool) -> Result<Occlusion, String> {
        use wgpu::util::DeviceExt;
        // The items: each watched static draw's model (draws of one model share its box), then each chunk; a copy each.
        let mut boxes: Vec<Option<Bounds>> = Vec::new();
        let mut triangles: Vec<u64> = Vec::new();
        let mut watched: Vec<Option<usize>> = Vec::with_capacity(statics.len());
        let mut by_model: std::collections::HashMap<(u32, u32), usize> = std::collections::HashMap::new();
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for s in statics {
            watched.push(s.watched.map(|b| {
                let j = *by_model.entry((s.first_instance, s.instance_count)).or_insert_with(|| {
                    boxes.push(Some(b));
                    triangles.push(0);
                    runs.push((s.first_instance, s.instance_count));
                    boxes.len() - 1
                });
                triangles[j] += (s.index_count / 3) as u64 * s.instance_count as u64;
                j
            }));
        }
        let models = boxes.len();
        boxes.extend(chunks.iter().map(|b| Some(*b)));
        let world = world_box(&boxes, world_ft);
        triangles.extend(std::iter::repeat_n(0, chunks.len()));
        let mut args: Vec<u32> = Vec::with_capacity(statics.len() * copies * 5);
        for k in 0..copies as u32 {
            for s in statics {
                args.extend([s.index_count, s.instance_count, s.first_index, s.base_vertex as u32, k * instance_stride + s.first_instance]);
            }
        }
        let args = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("occlusion draws"), contents: bytemuck::cast_slice(&args), usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST });
        let module = shaders.module(d, crate::shader::OCCLUSION, &[])?;
        let box_buf = d.create_buffer(&wgpu::BufferDescriptor { label: Some("occlusion boxes"), size: (MAX_ASKED * 32) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("occlusion"),
            entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None }],
        });
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("occlusion"), layout: &layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: box_buf.as_entire_binding() }] });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("occlusion"), bind_group_layouts: &[Some(view_layout), Some(&layout)], immediate_size: 0 });
        // Drawn into nothing: no colour, the depth tested and kept (`colorMask` and `depthMask` false), from both sides.
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("occlusion boxes"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState { format: wgpu::TextureFormat::Depth32Float, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: target.samples, ..Default::default() },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: target.format, blend: None, write_mask: wgpu::ColorWrites::empty() })] }),
            multiview_mask: None,
            cache: crate::pipeline_cache::get(d),
        });
        let size = (MAX_ASKED * 8) as u64;
        let ring = (0..RING)
            .map(|_| Slot {
                set: d.create_query_set(&wgpu::QuerySetDescriptor { label: Some("occlusion"), ty: wgpu::QueryType::Occlusion, count: MAX_ASKED as u32 }),
                resolve: d.create_buffer(&wgpu::BufferDescriptor { label: Some("occlusion resolve"), size, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false }),
                read: d.create_buffer(&wgpu::BufferDescriptor { label: Some("occlusion read"), size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
                ready: Arc::new(AtomicBool::new(false)),
                busy: false,
                items: Vec::new(),
                water: None,
            })
            .collect();
        let items = boxes.len() * copies;
        Ok(Occlusion {
            watch: Watch::new(items),
            water: WaterWatch::default(),
            boxes,
            statics: models,
            copies,
            pipeline,
            box_buf,
            group,
            ring,
            next: 0,
            asking: Vec::new(),
            args,
            draws_of: (0..models).map(|j| watched.iter().enumerate().filter(|(_, w)| **w == Some(j)).map(|(s, _)| s).collect()).collect(),
            counts: statics.iter().map(|s| s.instance_count).collect(),
            watched,
            shown_hidden: vec![false; items],
            was_active: true,
            left_triangles: 0,
            triangles,
            active: true,
            queries,
            runs,
            pinned: vec![false; models],
            world,
            seen: [true; 9],
        })
    }

    /// The placed model whose placement has instance `slot` (first copy) has come loose: its box no longer holds it, so
    /// it is never left out of the race camera's picture from now on, whether out of view or by an answer about the old
    /// box. In OpenMTM2 a knocked placement is drawn by itself, outside the watched instanced mesh (`occlusion.js`
    /// never sees `loosen`'s loose group).
    pub fn pin_slot(&mut self, slot: u32) {
        if let Some(j) = self.runs.iter().position(|&(first, count)| slot >= first && slot < first + count) {
            self.pinned[j] = true;
        }
    }

    /// Whether copy `k` of the world is in the race camera's view this frame.
    pub fn copy_seen(&self, k: usize) -> bool {
        self.seen.get(k).copied().unwrap_or(true)
    }

    /// Which static draws of world copy `k` (standing at `copy`, as `prepare`'s) a view other than the race camera's sees
    /// (a mirror's, an eye's in the headset, a replay's): all but the placed models whose box is wholly outside it, none
    /// come loose among them. None where none of the copy is in it. Nothing is asked of the GPU for these views.
    pub fn seen_by(&self, frustum: &Frustum, k: usize, copy: [f32; 4]) -> Option<Vec<bool>> {
        let at = Vec3::new(copy[0], 0.0, copy[1]);
        if k != 0 && !frustum.meets_box(Vec3::from(self.world.0) + at, Vec3::from(self.world.1)) {
            return None;
        }
        let models: Vec<bool> = (0..self.statics).map(|j| self.pinned[j] || self.boxes[j].is_none_or(|(c, h)| frustum.meets_box(Vec3::from(c) + at, Vec3::from(h) + Vec3::splat(MARGIN_FT)))).collect();
        Some(self.watched.iter().map(|w| w.is_none_or(|j| models[j])).collect())
    }

    /// The bytes on the card.
    pub fn bytes(&self) -> u64 {
        self.args.size() + self.box_buf.size() + RING as u64 * (MAX_ASKED as u64 * 16)
    }

    fn item(&self, thing: usize, copy: usize) -> usize {
        thing * self.copies + copy
    }

    /// Whether ground chunk `c` in copy `k` is left out of the race camera's picture.
    pub fn chunk_hidden(&self, c: usize, k: usize) -> bool {
        self.active && self.watch.left_out(self.item(self.statics + c, k))
    }

    /// Before the race camera's picture: the boxes in view, those left out (their draws' instances set to 0, the rest's
    /// back), those asked this frame (written for the GPU). `copies` are the frame's world copies (scene offsets, w 1
    /// when drawn), `drawn(copy)` whether a copy's solid bundle is the culled one, `chunk_drawn(c, k)` whether a chunk is
    /// drawn at all. Returns the frame's questions, or None.
    pub fn prepare(&mut self, q: &wgpu::Queue, view_proj: &Mat4, eye: Vec3, copies: &[[f32; 4]; 9], drawn: &dyn Fn(usize) -> bool, chunk_drawn: &dyn Fn(usize, usize) -> bool) -> Option<Asking> {
        self.asking.clear();
        let slot = (!self.ring[self.next].busy).then_some(self.next);
        if !self.active && self.was_active {
            // A replay: everything drawn, the watching starts afresh when the race comes back.
            let n = self.watch.len();
            self.watch = Watch::new(n);
            for r in &mut self.ring {
                r.items.clear();
                r.water = None;
            }
        }
        self.was_active = self.active;
        let frustum = Frustum::new(view_proj);
        // A copy other than the one the eye is over is left out whole while its box is out of view.
        let (wc, wh) = (Vec3::from(self.world.0), Vec3::from(self.world.1));
        for (k, seen) in self.seen.iter_mut().enumerate() {
            let copy = copies[k];
            *seen = !self.active || k == 0 || (copy[3] != 0.0 && frustum.meets_box(wc + Vec3::new(copy[0], 0.0, copy[1]), wh));
        }
        let (statics, n_copies, boxes, seen, pinned) = (self.statics, self.copies, &self.boxes, self.seen, &self.pinned);
        let bounds = |i: usize| -> Option<Bounds> {
            let (thing, k) = (i / n_copies, i % n_copies);
            let copy = copies[k];
            if k != 0 && (copy[3] == 0.0 || !seen[k]) {
                return None;
            }
            let shown = if thing < statics { drawn(k) } else { chunk_drawn(thing - statics, k) };
            let (c, h) = boxes[thing].filter(|_| shown)?;
            Some(([c[0] + copy[0], c[1], c[2] + copy[1]], h))
        };
        let mut asking = std::mem::take(&mut self.asking);
        // One query is kept for the water.
        let max = if slot.is_some() && self.active && self.queries { MAX_ASKED - 1 } else { 0 };
        let water = max > 0 && self.water.wanted;
        let cull = |i: usize| {
            let thing = i / n_copies;
            thing >= statics || !pinned[thing]
        };
        if self.active {
            self.watch.prepare_culled(&frustum, eye, &bounds, &cull, &mut asking, max);
        }
        // The placed models' draws whose state changed.
        let stride = (self.counts.len() * 20) as u64;
        self.left_triangles = 0;
        for i in 0..self.watch.len() {
            let hidden = self.active && self.watch.left_out(i);
            let thing = i / n_copies;
            if hidden && thing < statics {
                self.left_triangles += self.triangles[thing];
            }
            if hidden == self.shown_hidden[i] {
                continue;
            }
            self.shown_hidden[i] = hidden;
            if thing >= statics {
                continue;
            }
            let k = (i % n_copies) as u64;
            for &s in &self.draws_of[thing] {
                let count = if hidden { 0 } else { self.counts[s] };
                q.write_buffer(&self.args, k * stride + s as u64 * 20 + 4, bytemuck::bytes_of(&count));
            }
        }
        let out = match (slot, asking.is_empty() && !water) {
            (Some(k), false) => {
                let data: Vec<[f32; 8]> = asking.iter().map(|(_, (c, h))| [c[0], c[1], c[2], 0.0, h[0], h[1], h[2], 0.0]).collect();
                q.write_buffer(&self.box_buf, 0, bytemuck::cast_slice(&data));
                let r = &mut self.ring[k];
                r.items.clear();
                r.items.extend(asking.iter().map(|(i, _)| *i));
                r.water = water.then_some(self.water.frame);
                r.busy = true;
                self.next = (k + 1) % RING;
                Some(Asking { slot: k, count: asking.len() as u32, water })
            }
            _ => None,
        };
        self.asking = asking;
        out
    }

    /// The query set the race camera's pass counts the boxes with.
    pub fn query_set(&self, a: Asking) -> &wgpu::QuerySet {
        &self.ring[a.slot].set
    }

    /// After the solid scene in the race camera's pass (`ask`): each asked box, drawn into nothing, counted by the GPU.
    pub fn ask(&self, pass: &mut wgpu::RenderPass, group0: &wgpu::BindGroup, a: Asking) -> u32 {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        for i in 0..a.count {
            pass.begin_occlusion_query(i);
            pass.draw(0..36, i..i + 1);
            pass.end_occlusion_query();
        }
        a.count
    }

    /// Round the water's own draw in the race camera's pass, after `ask`: how much of it shows.
    pub fn ask_water(&self, pass: &mut wgpu::RenderPass, a: Asking, draw: impl FnOnce(&mut wgpu::RenderPass)) {
        if a.water {
            pass.begin_occlusion_query(a.count);
        }
        draw(pass);
        if a.water {
            pass.end_occlusion_query();
        }
    }

    /// After the pass: the answers into the slot's read buffer.
    pub fn resolve(&self, encoder: &mut wgpu::CommandEncoder, a: Asking) {
        let r = &self.ring[a.slot];
        encoder.resolve_query_set(&r.set, 0..a.queries(), &r.resolve, 0);
        encoder.copy_buffer_to_buffer(&r.resolve, 0, &r.read, 0, a.queries() as u64 * 8);
    }

    /// After the submit: asks for the slot's bytes.
    pub fn map(&self, a: Asking) {
        let ready = self.ring[a.slot].ready.clone();
        self.ring[a.slot].read.map_async(wgpu::MapMode::Read, ..a.queries() as u64 * 8, move |r| {
            if r.is_ok() {
                ready.store(true, Ordering::Release);
            }
        });
    }

    /// Reads the answers that have come (after a device poll).
    pub fn collect(&mut self) {
        for r in &mut self.ring {
            if !r.busy || !r.ready.load(Ordering::Acquire) {
                continue;
            }
            let n = r.items.len() + r.water.is_some() as usize;
            if n > 0 {
                let Ok(view) = r.read.get_mapped_range(..n as u64 * 8) else { continue };
                for (c, &i) in view.as_chunks::<8>().0.iter().zip(&r.items) {
                    self.watch.answer(i as usize, u64::from_le_bytes(*c) != 0);
                }
                if let (Some(asked), Some(c)) = (r.water, view.as_chunks::<8>().0.get(r.items.len())) {
                    self.water.answer(asked, u64::from_le_bytes(*c) != 0);
                }
            }
            r.read.unmap();
            r.ready.store(false, Ordering::Release);
            r.busy = false;
            r.items.clear();
            r.water = None;
        }
    }

    /// A frame asked but not submitted (the window had no picture): its questions are forgotten.
    pub fn cancel(&mut self, a: Asking) {
        let r = &mut self.ring[a.slot];
        self.watch.drop_pending(&r.items);
        r.items.clear();
        r.water = None;
        r.busy = false;
    }
}

/// The box round everything watched (`boxes`, first copy) and the world's own square (scene x 0 to `world_ft`, z
/// `-world_ft` to 0), grown by `COPY_MARGIN_FT` every way for what is not watched (keyframed models, the ground boxes,
/// what has come loose).
fn world_box(boxes: &[Option<Bounds>], world_ft: f32) -> Bounds {
    let (mut lo, mut hi) = (Vec3::new(0.0, f32::MAX, -world_ft), Vec3::new(world_ft, f32::MIN, 0.0));
    for (c, h) in boxes.iter().flatten() {
        let (c, h) = (Vec3::from(*c), Vec3::from(*h));
        lo = lo.min(c - h);
        hi = hi.max(c + h);
    }
    if lo.y > hi.y {
        (lo.y, hi.y) = (0.0, 0.0);
    }
    let (lo, hi) = (lo - Vec3::splat(COPY_MARGIN_FT), hi + Vec3::splat(COPY_MARGIN_FT));
    (((lo + hi) * 0.5).to_array(), ((hi - lo) * 0.5).to_array())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looking_down_z() -> (Frustum, Vec3) {
        let eye = Vec3::ZERO;
        // A right-handed projection to wgpu's 0 to 1 depth, the eye at the origin looking down -z.
        let (f, aspect, near, far) = (1.0 / 0.6f32.tan(), 1.5, 1.0, 10_000.0);
        let vp = Mat4::from_cols(Vec4::new(f / aspect, 0.0, 0.0, 0.0), Vec4::new(0.0, f, 0.0, 0.0), Vec4::new(0.0, 0.0, far / (near - far), -1.0), Vec4::new(0.0, 0.0, near * far / (near - far), 0.0));
        (Frustum::new(&vp), eye)
    }

    #[test]
    fn a_box_is_left_out_after_two_hidden_answers_and_back_after_one_seen() {
        let (f, eye) = looking_down_z();
        let mut w = Watch::new(1);
        let b = |_: usize| Some(([0.0, 0.0, -500.0], [10.0, 10.0, 10.0]));
        let mut ask = Vec::new();
        w.prepare(&f, eye, &b, &mut ask, 10);
        assert_eq!(ask.len(), 1);
        // Asked again only once answered.
        ask.clear();
        w.prepare(&f, eye, &b, &mut ask, 10);
        assert!(ask.is_empty());
        w.answer(0, false);
        assert!(!w.hidden(0));
        ask.clear();
        w.prepare(&f, eye, &b, &mut ask, 10);
        w.answer(0, false);
        assert!(w.hidden(0));
        ask.clear();
        assert_eq!(w.prepare(&f, eye, &b, &mut ask, 10), 1);
        w.answer(0, true);
        assert!(!w.hidden(0));
    }

    #[test]
    fn out_of_view_starts_afresh_and_an_old_answer_says_nothing() {
        let (f, eye) = looking_down_z();
        let mut w = Watch::new(1);
        let ahead = |_: usize| Some(([0.0, 0.0, -500.0], [10.0, 10.0, 10.0]));
        let behind = |_: usize| Some(([0.0, 0.0, 500.0], [10.0, 10.0, 10.0]));
        let mut ask = Vec::new();
        w.prepare(&f, eye, &ahead, &mut ask, 10);
        // Turned away before the answer comes: the answer is about a frame before it was in view all along.
        w.prepare(&f, eye, &behind, &mut ask, 10);
        w.prepare(&f, eye, &ahead, &mut ask, 10);
        w.answer(0, false);
        w.answer(0, false);
        assert!(!w.hidden(0));
    }

    #[test]
    fn a_box_meets_the_view_unless_wholly_outside_one_plane() {
        let (f, _) = looking_down_z();
        assert!(f.meets_box(Vec3::new(0.0, 0.0, -500.0), Vec3::splat(10.0)));
        assert!(!f.meets_box(Vec3::new(0.0, 0.0, 500.0), Vec3::splat(10.0)));
        // Far off to the side, but wide enough to reach into the view.
        assert!(!f.meets_box(Vec3::new(2000.0, 0.0, -500.0), Vec3::splat(10.0)));
        assert!(f.meets_box(Vec3::new(2000.0, 0.0, -500.0), Vec3::new(1700.0, 10.0, 10.0)));
        // Straddling the eye's plane.
        assert!(f.meets_box(Vec3::new(0.0, 0.0, 0.0), Vec3::splat(5.0)));
    }

    #[test]
    fn out_of_view_is_left_out_at_once_and_drawn_the_frame_it_comes_back() {
        let (f, eye) = looking_down_z();
        let mut w = Watch::new(2);
        let behind = |_: usize| Some(([0.0, 0.0, 500.0], [10.0, 10.0, 10.0]));
        let mut ask = Vec::new();
        // Item 1 may not be culled (a loose model's): it stays drawn.
        assert_eq!(w.prepare_culled(&f, eye, &behind, &|i| i == 0, &mut ask, 10), 1);
        assert!(w.left_out(0) && !w.hidden(0) && !w.left_out(1));
        assert!(ask.is_empty());
        let ahead = |_: usize| Some(([0.0, 0.0, -500.0], [10.0, 10.0, 10.0]));
        assert_eq!(w.prepare_culled(&f, eye, &ahead, &|i| i == 0, &mut ask, 10), 0);
        assert!(!w.left_out(0));
    }

    #[test]
    fn a_pinned_item_is_never_hidden_or_left_out() {
        let (f, eye) = looking_down_z();
        let mut w = Watch::new(1);
        let ahead = |_: usize| Some(([0.0, 0.0, -500.0], [10.0, 10.0, 10.0]));
        let mut ask = Vec::new();
        // Two hidden answers hide an ordinary item: its box no longer tells where a knocked object is drawn.
        w.prepare_culled(&f, eye, &ahead, &|_| true, &mut ask, 10);
        w.answer(0, false);
        ask.clear();
        w.prepare_culled(&f, eye, &ahead, &|_| true, &mut ask, 10);
        w.answer(0, false);
        ask.clear();
        assert_eq!(w.prepare_culled(&f, eye, &ahead, &|_| true, &mut ask, 10), 1);
        assert!(w.hidden(0));
        // Pinned (a placement came loose): drawn, not asked again, not left out near or behind the camera.
        ask.clear();
        assert_eq!(w.prepare_culled(&f, eye, &ahead, &|_| false, &mut ask, 10), 0);
        assert!(!w.left_out(0) && !w.hidden(0) && ask.is_empty());
        let behind = |_: usize| Some(([0.0, 0.0, 500.0], [10.0, 10.0, 10.0]));
        assert_eq!(w.prepare_culled(&f, eye, &behind, &|_| false, &mut ask, 10), 0);
        assert!(!w.left_out(0) && ask.is_empty());
    }

    #[test]
    fn nothing_learnt_outside_the_view_hides_it_when_it_comes_back() {
        let (f, eye) = looking_down_z();
        let mut w = Watch::new(1);
        let ahead = |_: usize| Some(([0.0, 0.0, -500.0], [10.0, 10.0, 10.0]));
        let behind = |_: usize| Some(([0.0, 0.0, 500.0], [10.0, 10.0, 10.0]));
        let mut ask = Vec::new();
        w.prepare_culled(&f, eye, &ahead, &|_| true, &mut ask, 10);
        w.answer(0, false);
        w.prepare_culled(&f, eye, &behind, &|_| true, &mut ask, 10);
        w.answer(0, false);
        w.prepare_culled(&f, eye, &ahead, &|_| true, &mut ask, 10);
        assert!(!w.left_out(0));
    }

    #[test]
    fn the_water_is_not_mirrored_while_none_of_it_shows() {
        let mut w = WaterWatch::default();
        let at = |x: f32| Some((Vec3::new(x, 0.0, 0.0), Vec3::NEG_Z));
        // Mirrored until two answers say that none of it shows, and again after one that says some does.
        assert!(!w.hidden(at(0.0)));
        w.answer(1, false);
        assert!(!w.hidden(at(2.0)));
        w.answer(2, false);
        assert!(w.hidden(at(4.0)));
        w.answer(3, true);
        assert!(!w.hidden(at(6.0)));
        // Another camera, and water that comes back into view, are mirrored at once; an answer from before says nothing.
        w.answer(4, false);
        w.answer(4, false);
        assert!(w.hidden(at(8.0)));
        assert!(!w.hidden(at(500.0)));
        w.answer(5, false);
        w.answer(5, false);
        assert!(!w.hidden(at(500.0)));
        w.answer(7, false);
        w.answer(7, false);
        assert!(w.hidden(at(500.0)));
        assert!(!w.hidden(None));
        assert!(!w.hidden(at(500.0)));
    }

    #[test]
    fn the_world_box_holds_its_square_and_what_is_watched() {
        let (c, h) = world_box(&[Some(([100.0, 50.0, -100.0], [10.0, 60.0, 10.0])), None], 8192.0);
        let (lo, hi) = (Vec3::from(c) - Vec3::from(h), Vec3::from(c) + Vec3::from(h));
        assert!(lo.x <= -COPY_MARGIN_FT + 0.01 && hi.x >= 8192.0 + COPY_MARGIN_FT - 0.01);
        assert!(lo.z <= -8192.0 - COPY_MARGIN_FT + 0.01 && hi.z >= COPY_MARGIN_FT - 0.01);
        assert!(lo.y <= -10.0 - COPY_MARGIN_FT + 0.01 && hi.y >= 110.0 + COPY_MARGIN_FT - 0.01);
    }

    #[test]
    fn the_eye_inside_a_box_never_asks_it() {
        let (f, eye) = looking_down_z();
        let mut w = Watch::new(1);
        let mut ask = Vec::new();
        w.prepare(&f, eye, &|_| Some(([0.0, 0.0, -5.0], [10.0, 10.0, 10.0])), &mut ask, 10);
        assert!(ask.is_empty());
    }

    #[test]
    fn the_box_round_placements_takes_each_ones_turn() {
        let cube = [-1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
        let at = [Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)), Mat4::from_translation(Vec3::new(-10.0, 0.0, 0.0)) * Mat4::from_rotation_y(0.7)];
        let (c, h) = instances_box(&cube, &at, false).unwrap();
        // The turned one reaches cos 0.7 + sin 0.7 each way across: from -11.41 to the other's 11.
        let reach = 0.7f32.cos() + 0.7f32.sin();
        assert!((c[0] - (11.0 - 10.0 - reach) / 2.0).abs() < 1e-4 && (h[1] - 1.0).abs() < 1e-5);
        assert!((h[0] - (21.0 + reach) / 2.0).abs() < 1e-4);
        let (_, hf) = instances_box(&cube, &at[..1], true).unwrap();
        assert!((hf[0] - (1.0 + 3f32.sqrt())).abs() < 1e-4);
    }
}
