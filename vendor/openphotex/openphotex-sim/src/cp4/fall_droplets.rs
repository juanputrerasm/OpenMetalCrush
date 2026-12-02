//! Ports `src/sim/cp4/fall-droplets.ts`: Community Patch 4 beta 0.53 hotfix 3's waterfall droplets (OpenMTM2
//! docs/CP4_EXE_ANALYSIS.md 16.5, read from monster.exe; its author published no source code).
//!
//! The emitter the engine runs every frame, per landing stream, dry streams included. It decides when a stream
//! throws a burst and with what; drawing the burst (the renderer DLL's spray: 80 drops and 3 blobs, 2 s of life,
//! drag, gravity) is the host's. Pure and deterministic: the state is plain arrays, the clock is the caller's.

// The TS tests `!(a < b)` on purpose: they hold for NaN, which `a >= b` does not.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::falls::BuiltFall;
use serde::Serialize;

/// The emitter's constants (16.5). `FALL_DROPLETS`.
#[derive(Clone, Copy, Debug)]
pub struct FallDroplets;

impl FallDroplets {
    /// Bursts banked per second, and at most.
    pub const BUDGET_PER_SEC: f64 = 500.0;
    pub const BUDGET_MAX: f64 = 80.0;
    /// Bursts a stream may throw in one frame.
    pub const PER_STREAM_FRAME: usize = 6;
    /// A stream throws only within this horizontal distance of the player, ft.
    pub const RANGE_FT: f64 = 150.0;
    /// Streams a fall has at most.
    pub const STREAMS: usize = 4;
    /// `[Graphics] waterfallDroplets` (percent): default, range; 0 is off.
    pub const DEFAULT_PCT: f64 = 100.0;
    pub const MAX_PCT: f64 = 400.0;
    /// The interval: (0.4 + 1.2 u) * 0.02 / kS s.
    pub const INTERVAL_BASE: f64 = 0.4;
    pub const INTERVAL_SPREAD: f64 = 1.2;
    pub const INTERVAL_SCALE: f64 = 0.02;
}
use FallDroplets as D;

/// The DLL's spray model the bursts are drawn with (16.5), for the host's renderer. Units: ft, s. `FALL_SPRAY`.
#[derive(Clone, Copy, Debug)]
pub struct FallSpray;

impl FallSpray {
    /// Records kept, and how long one is drawn.
    pub const RING: usize = 4096;
    pub const RETENTION_SEC: f64 = 2.4;
    pub const DROPS: usize = 80;
    pub const BLOBS: usize = 3;
    /// Life of a drop (times 0.65 + 0.35 h6) and of a blob.
    pub const LIFE_SEC: f64 = 2.0;
    /// Drag, 1/s, and gravity, ft/s^2 (8192 units of 1/256 ft).
    pub const DRAG: f64 = 0.5;
    pub const GRAVITY: f64 = 32.0;
    /// The slowest a burst's spread is figured from, ft/s (768 units / s).
    pub const MIN_SPEED: f64 = 3.0;
    /// The speed that thins the drops: saturate((|v| - 1500 / 256) / (6200 / 256)).
    pub const THIN_FROM: f64 = 1500.0 / 256.0;
    pub const THIN_OVER: f64 = 6200.0 / 256.0;
}

/// The droplet hash (16.5). `fallDropletHash`.
pub fn fall_droplet_hash(x: u32) -> u32 {
    let mut x = x;
    x ^= x >> 16;
    x = x.wrapping_mul(0x85ebca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2ae35);
    x ^= x >> 16;
    x
}

/// The DLL's sprite hash (16.5). `fallSprayHash`.
pub fn fall_spray_hash(x: u32) -> u32 {
    let mut x = x;
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846ca68b);
    x ^= x >> 16;
    x
}

/// A hash as a uniform number in [0, 1): (h >> 8) * 2^-24.
fn unit(h: u32) -> f64 {
    (h >> 8) as f64 * (2.0f64).powi(-24)
}

/// One burst, as the engine hands it to gpuSprayBurst (16.5), in feet and feet a second. `FallDropletBurst`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallDropletBurst {
    pub fall: usize,
    pub stream: usize,
    /// Where it starts, ft (x, z the copy of the world nearest the player, as given).
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    /// 0..1: the share of its sprites drawn.
    pub intensity: f64,
    /// The landing's height: the drops die below it.
    pub water_y: f64,
    /// Half the width the sprites spread across, ft.
    pub half_width: f64,
    /// The sprites' size scale (1.5 + 1.5 u) * clamp(k, 0.3, 4).
    pub size_scale: f64,
    /// The burst's 32-bit seed for its sprites.
    pub seed: u32,
}

/// `FallDropletState`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FallDropletState {
    /// Banked bursts.
    pub budget: f64,
    /// Per fall slot and stream (slot * 4 + stream): the timer and the current interval, s.
    pub timers: Vec<f64>,
    pub intervals: Vec<f64>,
    /// Per fall slot: the RNG state (the fall's rngSeed at the start).
    pub rng: Vec<u32>,
}

/// A fresh emitter for the built falls. `createFallDroplets`.
pub fn create_fall_droplets(falls: &[BuiltFall]) -> FallDropletState {
    let mut rng = vec![0u32; 64];
    for f in falls {
        rng[f.slot] = f.rng_seed;
    }
    FallDropletState { budget: 0.0, timers: vec![0.0; 64 * 4], intervals: vec![0.0; 64 * 4], rng }
}

/// `FallDropletStep`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallDropletStep {
    /// Seconds since the last step (the engine's ticks / 65536).
    pub dt: f64,
    /// The player's view position, ft (x, z).
    pub player: [f64; 2],
    /// Whether the droplets may show at all (the engine: water look 1 or 2, a player view, the spray options).
    pub enabled: bool,
    pub weather: Option<u32>,
    /// `[Graphics] waterfallDroplets` percent (100 when `None`).
    pub droplets_pct: Option<f64>,
}

const SNOW: u32 = 5;
const FREEZE: u16 = 1;
const SPLASH: u16 = 2;

/// The next interval of a stream, s: the fall's RNG advanced once.
fn draw(state: &mut FallDropletState, slot: usize, k_s: f64) -> f64 {
    state.rng[slot] = state.rng[slot].wrapping_add(0x9e3779b1);
    (D::INTERVAL_BASE + D::INTERVAL_SPREAD * unit(fall_droplet_hash(state.rng[slot]))) * D::INTERVAL_SCALE / k_s
}

/// One frame of the emitter (16.5): the bursts it throws, in order. With `enabled` false every timer is cleared and
/// nothing is thrown. The state is changed in place. `stepFallDroplets`.
pub fn step_fall_droplets(state: &mut FallDropletState, falls: &[BuiltFall], step: &FallDropletStep) -> Vec<FallDropletBurst> {
    let mut out = Vec::new();
    let pct = step.droplets_pct.unwrap_or(D::DEFAULT_PCT).clamp(0.0, D::MAX_PCT);
    if !step.enabled || pct <= 0.0 {
        state.timers.fill(0.0);
        state.intervals.fill(0.0);
        return out;
    }
    let k = pct / 100.0;
    let dt = step.dt.max(0.0);
    state.budget = (state.budget + dt * D::BUDGET_PER_SEC).min(D::BUDGET_MAX);
    let snow = step.weather == Some(SNOW);
    for f in falls {
        let w = f.world_ft;
        for s in 0..D::STREAMS {
            let slot = f.slot * 4 + s;
            let st = match f.streams.get(s) {
                Some(st) if f.flags & SPLASH != 0 && !(snow && f.flags & FREEZE != 0) => *st,
                _ => {
                    state.timers[slot] = 0.0;
                    state.intervals[slot] = 0.0;
                    continue;
                }
            };
            // The stream's x, z wrapped into [0, W), then to the copy nearest the player.
            let mut x = st.x - (st.x / w).floor() * w;
            let mut z = st.z - (st.z / w).floor() * w;
            let mut dx = x - step.player[0];
            let mut dz = z - step.player[1];
            dx -= (dx / w + 0.5).floor() * w;
            dz -= (dz / w + 0.5).floor() * w;
            x = step.player[0] + dx;
            z = step.player[1] + dz;
            if dx * dx + dz * dz > D::RANGE_FT * D::RANGE_FT {
                state.timers[slot] = 0.0;
                state.intervals[slot] = 0.0;
                continue;
            }
            let total = f.total_columns;
            let k_s = if total > 0 { ((k * st.columns as f64) / total as f64).max(0.001) } else { k };
            if !(state.intervals[slot] > 0.0) {
                state.intervals[slot] = draw(state, f.slot, k_s);
            }
            state.timers[slot] += dt;
            let v_land = (f.crest_speed_ft_per_sec.powi(2) + 64.0 * st.drop).max(0.0).sqrt();
            let size_k = (st.drop / 60.0).clamp(0.3, 1.0);
            let mut n = 0;
            while state.timers[slot] >= state.intervals[slot] && state.budget >= 1.0 && n < D::PER_STREAM_FRAME {
                state.timers[slot] -= state.intervals[slot];
                state.intervals[slot] = draw(state, f.slot, k_s);
                state.budget -= 1.0;
                n += 1;
                out.push(fall_droplet_burst(state, f, s, x, z, v_land, size_k, k));
            }
            if state.timers[slot] >= state.intervals[slot] {
                state.timers[slot] = 0.999 * state.intervals[slot];
            }
        }
    }
    out
}

/// One burst (16.5) of stream `s` at (x, z). The per-draw offsets the engine adds to the state are its own; these
/// draws follow its rules (position, angle, speeds, size) with offsets of their own, so the bursts are alike but not
/// bit for bit the engine's.
#[allow(clippy::too_many_arguments)]
fn fall_droplet_burst(state: &mut FallDropletState, f: &BuiltFall, s: usize, x: f64, z: f64, v_land: f64, size_k: f64, k: f64) -> FallDropletBurst {
    let st = f.streams[s];
    let has_dir = st.dir_x != 0.0 || st.dir_z != 0.0;
    let base = state.rng[f.slot];
    let (mut c, mut sn) = (st.dir_x, st.dir_z);
    let u = |i: u32| unit(fall_droplet_hash(base.wrapping_add((i + 1).wrapping_mul(0x9e3779b9))));
    let ahead;
    if has_dir {
        ahead = 8.0 * u(0);
    } else {
        let ang = 2.0 * std::f64::consts::PI * u(0);
        c = ang.cos();
        sn = ang.sin();
        ahead = (2.0 * u(8) - 1.0) * 4.0;
    }
    let j = (2.0 * u(1) - 1.0) * (st.width / 2.0).min(60.0);
    let px = x + c * ahead - sn * j + 1.5 * (2.0 * u(2) - 1.0);
    let pz = z + sn * ahead + c * j + 1.5 * (2.0 * u(3) - 1.0);
    let theta = (2.0 * u(4) - 1.0) * 1.396;
    let hs = 0.2 * u(5) * v_land;
    let (ca, sa) = (theta.cos(), theta.sin());
    let vx = (c * ca - sn * sa) * hs;
    let vz = (sn * ca + c * sa) * hs;
    let vy = (0.06 + 0.12 * u(6)) * v_land;
    let intensity = ((0.6 + 0.6 * u(7)) * size_k * 0.3 * k).min(1.0);
    let size_scale = (1.5 + 1.5 * u(9)) * k.clamp(0.3, 4.0);
    let seed = fall_droplet_hash(base.wrapping_add(0x78dde6c4));
    state.rng[f.slot] = base.wrapping_add(if has_dir { 0x2e2ac0ea } else { 0x6a99b44c });
    FallDropletBurst {
        fall: f.slot,
        stream: s,
        position: [px, st.y, pz],
        velocity: [vx, vy, vz],
        intensity,
        water_y: st.y,
        half_width: (st.width / 2.0).min(12.0),
        size_scale,
        seed,
    }
}
