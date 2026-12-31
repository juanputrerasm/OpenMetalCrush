//! GPU time per pass from timestamp queries, where the device has them (the plan's "a measured cost for every part";
//! OpenMTM2's `tools/perf-race.mjs` read one figure per frame through EXT_disjoint_timer_query). The results are read a
//! few frames late from a ring of buffers, so the frame never waits for them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// One frame's GPU times, ms: each phase where its stamps came in order, and the frame's span (the latest stamp less the
/// earliest). A phase runs from the start of its first pass to the start of the next phase drawn (the HUD to its end),
/// so the copies between its passes count to it. Apple GPUs stamp a pass at its stages' boundaries, and passes overlap
/// on a tiled GPU, so a phase's own figure can be missing there while the span still holds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GpuTimes {
    pub passes: [Option<f64>; PASSES.len()],
    pub span: f64,
}

/// The phases timed, in the order a frame draws them: the water's own passes before the rest ("Reflective water":
/// `water`, the ripples' field and the land in the water, submitted first), the realistic sky's pictures (`sky`:
/// real_sky.rs), the scenes the rays see made again (`build`, rt.rs `frame`), the beams' maps by rays (`rays`, rt.rs
/// `trace_beams`), the sun's shadow cascades, the rear-view mirror, the fog along every way from the eye ("Volumetric
/// weather": `weather`, fog-state.js), the ray-traced sun's rays (`sun`, sun_pass.rs), the world, the lamps' light over
/// it, the particles over that ("Rich particles": `particles`), the passes over the finished picture (`ao`: the ambient occlusion, `ao_apply` its filter over the
/// picture where TAA does not lay it on; `taa`: TAA or TAAU; `glow`: the lens's glow; `final`: the lens's final pass;
/// `post`: FXAA or SMAA, the sharpening, the stretch), the HUD. A phase runs from its first pass to the next phase's, so
/// they are in the order the GPU runs them.
pub const PASSES: [&str; 18] = ["water", "sky", "build", "rays", "shadows", "mirror", "weather", "sun", "world", "lamps", "particles", "ao", "ao_apply", "taa", "glow", "final", "post", "hud"];
pub const WATER: usize = 0;
pub const SKY: usize = 1;
pub const BUILD: usize = 2;
pub const RAYS: usize = 3;
pub const SHADOWS: usize = 4;
pub const MIRROR: usize = 5;
pub const WEATHER: usize = 6;
pub const SUN: usize = 7;
pub const WORLD: usize = 8;
pub const LAMPS: usize = 9;
pub const PARTICLES: usize = 10;
pub const AO: usize = 11;
pub const AO_APPLY: usize = 12;
pub const TAA: usize = 13;
pub const GLOW: usize = 14;
pub const FINAL: usize = 15;
pub const POST: usize = 16;
pub const HUD: usize = 17;
const QUERIES: u32 = PASSES.len() as u32 * 2;
const RING: usize = 3;

struct Slot {
    buffer: wgpu::Buffer,
    ready: Arc<AtomicBool>,
    pending: bool,
    /// The phases stamped in the frame this slot holds.
    stamped: u32,
}

pub struct GpuTimer {
    pub set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    ring: Vec<Slot>,
    next: usize,
    period_ns: f32,
    /// The latest result.
    pub last: Option<GpuTimes>,
    /// The phases stamped so far this frame.
    stamped: std::cell::Cell<u32>,
}

impl GpuTimer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<GpuTimer> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let set = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("pass times"), ty: wgpu::QueryType::Timestamp, count: QUERIES });
        let size = QUERIES as u64 * 8;
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pass times resolve"),
            size,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let ring = (0..RING)
            .map(|_| Slot {
                buffer: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("pass times read"),
                    size,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                ready: Arc::new(AtomicBool::new(false)),
                pending: false,
                stamped: 0,
            })
            .collect();
        Some(GpuTimer { set, resolve, ring, next: 0, period_ns: queue.get_timestamp_period(), last: None, stamped: Default::default() })
    }

    /// The timestamp writes for a pass of `phase`: its start for the phase's first pass this frame, and for the HUD its
    /// end as well; `None` for the phase's later passes.
    pub fn begin(&self, phase: usize) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        if self.stamped.get() & (1 << phase) != 0 {
            return None;
        }
        self.stamped.set(self.stamped.get() | 1 << phase);
        let i = phase as u32;
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: Some(i * 2),
            end_of_pass_write_index: (phase == HUD).then_some(i * 2 + 1),
        })
    }

    /// The same for a compute pass of `phase` (the fog along every way, `WEATHER`; an empty one marks where `BUILD`
    /// begins, the acceleration structures' builds being no pass).
    pub fn begin_compute(&self, phase: usize) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        if self.stamped.get() & (1 << phase) != 0 {
            return None;
        }
        self.stamped.set(self.stamped.get() | 1 << phase);
        Some(wgpu::ComputePassTimestampWrites { query_set: &self.set, beginning_of_pass_write_index: Some(phase as u32 * 2), end_of_pass_write_index: None })
    }

    /// Resolves this frame's queries into a free buffer of the ring; returns its index, or None when all are in use
    /// (that frame is not timed).
    pub fn resolve(&mut self, encoder: &mut wgpu::CommandEncoder) -> Option<usize> {
        let k = self.next;
        let stamped = self.stamped.take();
        if self.ring[k].pending {
            return None;
        }
        self.ring[k].stamped = stamped;
        encoder.resolve_query_set(&self.set, 0..QUERIES, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.ring[k].buffer, 0, QUERIES as u64 * 8);
        self.next = (k + 1) % RING;
        Some(k)
    }

    /// After the submit: asks for the slot's bytes.
    pub fn map(&mut self, k: usize) {
        let slot = &mut self.ring[k];
        slot.pending = true;
        let ready = slot.ready.clone();
        slot.buffer.map_async(wgpu::MapMode::Read, .., move |r| {
            if r.is_ok() {
                ready.store(true, Ordering::Release);
            }
        });
    }

    /// Reads whatever has arrived (after a device poll).
    pub fn collect(&mut self) {
        for slot in &mut self.ring {
            if !slot.pending || !slot.ready.load(Ordering::Acquire) {
                continue;
            }
            {
                let Ok(view) = slot.buffer.get_mapped_range(..) else { continue };
                let t: Vec<u64> = view.as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect();
                let ns = |d: u64| d as f64 * self.period_ns as f64 / 1e6;
                let mut passes = [None; PASSES.len()];
                let on = |i: usize| slot.stamped & (1 << i) != 0 && t[i * 2] != 0;
                for (i, p) in passes.iter_mut().enumerate().filter(|(i, _)| on(*i)) {
                    let b = t[i * 2];
                    let e = match (i + 1..PASSES.len()).find(|&j| on(j)) {
                        Some(j) => t[j * 2],
                        None => t[HUD * 2 + 1],
                    };
                    if e >= b {
                        *p = Some(ns(e - b));
                    }
                }
                let stamps: Vec<u64> = (0..PASSES.len()).filter(|&i| on(i)).map(|i| t[i * 2]).chain((on(HUD) && t[HUD * 2 + 1] != 0).then_some(t[HUD * 2 + 1])).collect();
                let span = match (stamps.iter().min(), stamps.iter().max()) {
                    (Some(a), Some(b)) => ns(b - a),
                    _ => f64::NAN,
                };
                if std::env::var_os("OMC_DEBUG_TIMESTAMPS").is_some() {
                    eprintln!("timestamps {t:?} -> {passes:?} span {span}");
                }
                if span.is_finite() && span < 1000.0 {
                    self.last = Some(GpuTimes { passes, span });
                }
            }
            slot.buffer.unmap();
            slot.ready.store(false, Ordering::Release);
            slot.pending = false;
        }
    }
}
