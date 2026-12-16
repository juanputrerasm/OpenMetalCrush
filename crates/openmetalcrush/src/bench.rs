//! The perf harness, after OpenMTM2's `tools/perf-race.mjs`: the player's truck on the autopilot for a window of
//! seconds (or, with `--freeze`, one held picture for a steady GPU figure) and a JSON report of what the frames cost.

use serde_json::{json, Value};

#[derive(Default)]
pub struct Bench {
    frame_ms: Vec<f64>,
    main_ms: Vec<f64>,
    render_cpu_ms: Vec<f64>,
    gpu: Vec<omc_render::timing::GpuTimes>,
    draws: Vec<u32>,
    triangles: Vec<u64>,
    sim_busy_start: Option<(f64, u64)>,
    sim_busy_end: (f64, u64),
    sim_steps: u64,
    /// Each frame's wait for the simulation, whole `render` call, steps read, last tick's time, wait for the swap chain's
    /// picture, wait for the GPU and the GPU's span of the frame (`OMC_BENCH_FRAMES`).
    detail: Vec<[f64; 7]>,
}

fn pct(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

impl Bench {
    /// One frame: the time since the last frame ended, the main thread's work on it, the renderer's share, and its stats.
    pub fn frame(&mut self, frame_ms: f64, main_ms: f64, stats: &omc_render::FrameStats) {
        self.frame_ms.push(frame_ms);
        self.main_ms.push(main_ms);
        self.render_cpu_ms.push(stats.cpu_ms);
        if let Some(g) = stats.gpu {
            self.gpu.push(g);
        }
        self.draws.push(stats.draw_calls);
        self.triangles.push(stats.triangles);
    }

    pub fn detail(&mut self, d: [f64; 7]) {
        self.detail.push(d);
    }

    /// The simulation thread's busy total (ms) and ticks so far, and its steps this frame.
    pub fn sim(&mut self, busy_ms_total: f64, ticks: u64, steps: u32) {
        if self.sim_busy_start.is_none() {
            self.sim_busy_start = Some((busy_ms_total, ticks));
        }
        self.sim_busy_end = (busy_ms_total, ticks);
        self.sim_steps += steps as u64;
    }

    pub fn report(&self, meta: Value) -> Value {
        // Each frame's figures, for a look at the slow ones (`OMC_BENCH_FRAMES=<file.csv>`, a dev check).
        if let Some(path) = std::env::var_os("OMC_BENCH_FRAMES") {
            let mut csv = String::from("frame_ms,main_ms,render_ms,draws,sim_wait_ms,render_call_ms,steps,tick_ms,acquire_ms,gpu_wait_ms,gpu_span_ms\n");
            for i in 0..self.frame_ms.len() {
                let d = self.detail.get(i).copied().unwrap_or_default();
                csv += &format!("{:.3},{:.3},{:.3},{},{:.3},{:.3},{},{:.3},{:.3},{:.3},{:.3}\n", self.frame_ms[i], self.main_ms[i], self.render_cpu_ms[i], self.draws[i], d[0], d[1], d[2], d[3], d[4], d[5], d[6]);
            }
            let _ = std::fs::write(path, csv);
        }
        let n = self.frame_ms.len().max(1) as f64;
        let mean = self.frame_ms.iter().sum::<f64>() / n;
        let mut sorted = self.frame_ms.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        // 1% lows: the frame rate of the slowest one percent of frames.
        let worst = (sorted.len() / 100).max(1);
        let low_ms = sorted.iter().rev().take(worst).sum::<f64>() / worst as f64;
        let avg = |v: &[f64]| if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 };
        let (b0, _) = self.sim_busy_start.unwrap_or((0.0, 0));
        let (b1, _) = self.sim_busy_end;
        let gpu = if self.gpu.is_empty() {
            Value::Null
        } else {
            let pass = |k: usize| {
                let v: Vec<f64> = self.gpu.iter().filter_map(|g| g.passes[k]).collect();
                if v.is_empty() { Value::Null } else { json!({ "mean": r2(avg(&v)), "samples": v.len() }) }
            };
            let mut span: Vec<f64> = self.gpu.iter().map(|g| g.span).collect();
            span.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let mut out = json!({
                "frameSpan": { "mean": r2(avg(&span)), "p50": r2(pct(&span, 0.5)), "p95": r2(pct(&span, 0.95)) },
                "samples": self.gpu.len(),
            });
            // Each phase of the frame (timing.rs `PASSES`: the shadows, the mirror, the world, the lamps, the passes
            // over the picture, the HUD).
            for (k, name) in omc_render::timing::PASSES.iter().enumerate() {
                out[*name] = pass(k);
            }
            out
        };
        json!({
            "meta": meta,
            "frames": self.frame_ms.len(),
            "fps": r2(1000.0 / mean.max(1e-9)),
            "frameMs": { "mean": r2(mean), "p50": r2(pct(&sorted, 0.5)), "p95": r2(pct(&sorted, 0.95)), "p99": r2(pct(&sorted, 0.99)) },
            "onePercentLowFps": r2(1000.0 / low_ms.max(1e-9)),
            "cpuMsPerFrame": {
                "main": r2(avg(&self.main_ms)),
                "render": r2(avg(&self.render_cpu_ms)),
                "sim": r2((b1 - b0) / n),
                "simPerStep": r2(if self.sim_steps > 0 { (b1 - b0) / self.sim_steps as f64 } else { 0.0 }),
            },
            "simStepsPerFrame": r2(self.sim_steps as f64 / n),
            "gpuMsPerPass": gpu,
            "drawCalls": r2(avg(&self.draws.iter().map(|&d| d as f64).collect::<Vec<_>>())),
            "triangles": avg(&self.triangles.iter().map(|&d| d as f64).collect::<Vec<_>>()).round(),
        })
    }
}

/// Peak resident memory of the process, bytes (None where it is not read).
pub fn peak_rss() -> Option<u64> {
    #[cfg(unix)]
    {
        let mut u: libc::rusage = unsafe { std::mem::zeroed() };
        // SAFETY: getrusage fills the struct it is given.
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u) } == 0 {
            let v = u.ru_maxrss as u64;
            // macOS reports bytes, Linux kilobytes.
            return Some(if cfg!(target_os = "macos") { v } else { v * 1024 });
        }
        None
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// A 24-bit BMP of RGBA8 rows, top first.
pub fn write_bmp(path: &str, w: u32, h: u32, rgba: &[u8]) -> std::io::Result<()> {
    let row = (w * 3).div_ceil(4) * 4;
    let size = 54 + row * h;
    let mut b = Vec::with_capacity(size as usize);
    b.extend_from_slice(b"BM");
    for v in [size, 0, 54, 40] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&(w as i32).to_le_bytes());
    b.extend_from_slice(&(h as i32).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    for v in [0u32, row * h, 2835, 2835, 0, 0] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    for y in (0..h).rev() {
        let start = b.len();
        for x in 0..w {
            let p = ((y * w + x) * 4) as usize;
            b.extend_from_slice(&[rgba[p + 2], rgba[p + 1], rgba[p]]);
        }
        b.resize(start + row as usize, 0);
    }
    std::fs::write(path, b)
}
