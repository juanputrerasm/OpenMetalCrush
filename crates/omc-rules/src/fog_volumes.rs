//! Community Patch 4's fog volumes (OpenMTM2 `src/game/fog-volumes.js`; docs/CP4_EXE_ANALYSIS.md 4, 15.11; VISUALS.md
//! "Fog volumes"): which are drawn in a frame and the numbers the engine hands its renderer for each, the waterfalls'
//! mist as volumes after the SIT's, the wisps' noise volume and the ground under each volume. Pure: omc-render's
//! `fog_volumes` draws them.

use openphotex::mtm::sit::{SitBox, SitFog, BOX_FOG};
use std::sync::OnceLock;

/// The most volumes a track keeps, and the most drawn in a frame (`FOG_VOLUMES_KEPT`, `FOG_VOLUMES_DRAWN`).
pub const FOG_VOLUMES_KEPT: usize = 64;
pub const FOG_VOLUMES_DRAWN: usize = 16;
const TILE_FT: f64 = 32.0;

/// The light factor on a fog volume's colour in `weather` (`fogVolumeLight`, the engine's `FUN_1403e6370`), floored
/// at 0.05.
pub fn fog_volume_light(weather: i32) -> f64 {
    let l = |w: i32| match w {
        1 => 0.7,
        4 => 0.3,
        6 => 0.375,
        7 => 0.25,
        8 => 0.0,
        _ => 1.0,
    };
    f64::max(0.05, l(crate::weather::plain_weather(weather)) * l(crate::weather::dark_of(weather)))
}

/// One volume as the shader takes it (`fogVolumeOf`): game feet, `centre` the box's middle, `half` its half extents
/// [across, up, along], `heading` the box's psi.
#[derive(Debug, Clone, PartialEq)]
pub struct FogVolume {
    pub centre: [f64; 3],
    pub half: [f64; 3],
    pub heading: f64,
    pub color: [f64; 3],
    pub extinction: f64,
    pub falloff: f64,
    pub edge: f64,
    pub top: f64,
    pub bottom: f64,
    pub max_opacity: f64,
    pub round: f64,
    pub wisp: f64,
    /// One tile of the wisps' noise, feet (wsize x 8, at least 8), and its drift, ft/s.
    pub noise_tile_ft: f64,
    pub drift_ft_per_s: f64,
    pub wmask: u32,
    /// Too thin a side and the engine skips it.
    pub usable: bool,
    /// A waterfall's mist: the fall's slot and the landing stream (`withFallMists`).
    pub fall: Option<(usize, usize)>,
    /// The ground under it (`fogVolumeGround`), `FOG_GROUND_SIDE` squared bytes, where it was made.
    pub ground: Option<Vec<u8>>,
}

/// Whether a volume's wmask lets it be drawn in `weather` (`fogVolumeInWeather`).
pub fn fog_volume_in_weather(v: &FogVolume, weather: i32) -> bool {
    // By its weather, or its time of day under a clear sky.
    let bit = match crate::weather::plain_weather(weather) {
        0 => crate::weather::dark_of(weather),
        sky => sky,
    };
    v.wmask & (1 << bit) != 0
}

/// JavaScript's `x >>> 0` for a field read as a number.
fn to_u32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    (x.trunc().rem_euclid(4294967296.0)) as u32
}

/// A fog record at a position, size and heading as a volume (`fogVolumeOf`): a zero w, l or h takes the box's own
/// width, length or height; the centre is raised by base + h / 2, so base is the bottom face.
pub fn fog_volume_of(fog: &SitFog, position_ft: [f64; 3], size_ft: Option<[f64; 3]>, psi: f64) -> FogVolume {
    let [length, width, height] = size_ft.unwrap_or([0.0; 3]);
    let w = if fog.w > 0.0 { fog.w } else { width };
    let l = if fog.l > 0.0 { fog.l } else { length };
    let h = if fog.h > 0.0 { fog.h } else { height };
    let [x, y, z] = position_ft;
    FogVolume {
        centre: [x, y + fog.base + h * 0.5, z],
        half: [w * 0.5, h * 0.5, l * 0.5],
        heading: psi,
        color: fog.color,
        extinction: 3.0 / fog.vis.max(1e-3),
        falloff: if fog.half > 0.0 { 1.0 / fog.half } else { 0.0 },
        edge: fog.edge.min(0.5 * w.min(l)).max(0.0),
        top: fog.top.min(h).max(0.0),
        bottom: fog.bot.min(h).max(0.0),
        max_opacity: fog.max_op.clamp(0.0, 1.0),
        round: fog.round.clamp(0.0, 1.0),
        wisp: fog.wisp.clamp(0.0, 1.0),
        noise_tile_ft: 8.0 * fog.wsize.max(1.0),
        drift_ft_per_s: if fog.wspd.is_finite() { fog.wspd } else { 0.0 },
        wmask: to_u32(fog.wmask),
        usable: w > 0.5 && l > 0.5 && h > 0.5,
        fall: None,
        ground: None,
    }
}

/// A SIT's fog volumes, in its order: its type 14 boxes with fog, at most `FOG_VOLUMES_KEPT` (`fogVolumesOf`).
pub fn fog_volumes_of(boxes: &[SitBox]) -> Vec<FogVolume> {
    let mut out = Vec::new();
    for b in boxes.iter().filter(|b| b.box_type == BOX_FOG) {
        if let (Some(fog), Some(p)) = (&b.fog, b.position_ft) {
            out.push(fog_volume_of(fog, p, b.size_ft, b.psi));
        }
        if out.len() == FOG_VOLUMES_KEPT {
            break;
        }
    }
    out
}

/// OpenMTM2's own: how much of a waterfall mist's box its fades take (`FALL_MIST_SOFTEN`): the sides over 0.85 of the
/// footprint's smaller half extent, the top over 0.6 of the box's height.
pub const FALL_MIST_EDGE_SHARE: f64 = 0.85;
pub const FALL_MIST_TOP_SHARE: f64 = 0.6;

/// A waterfall's mist (OpenPhotex `fall_mist`) as a volume, softened (`fallMistVolume`, `softenFallMist`).
pub fn fall_mist_volume(mist: &openphotex_sim::cp4::falls::FallMist) -> FogVolume {
    let [wx, wz] = mist.axis_w;
    // A box's width lies along the game's (cos psi, -sin psi), so psi turns it onto axisW.
    let psi = (-wz).atan2(wx);
    let mut v = fog_volume_of(&mist.fog, [mist.centre[0], mist.floor_ft, mist.centre[1]], Some([mist.length_ft, mist.width_ft, mist.height_ft]), psi);
    let [hx, hy, hz] = v.half;
    v.edge = v.edge.max(FALL_MIST_EDGE_SHARE * hx.min(hz));
    v.top = v.top.max(FALL_MIST_TOP_SHARE * 2.0 * hy);
    v
}

/// The SIT's volumes with the waterfalls' mist after them, while the 64 slots last (`withFallMists`); the streams
/// left without a slot as (fall slot, stream).
pub fn with_fall_mists(volumes: Vec<FogVolume>, mists: &[openphotex_sim::cp4::falls::FallMistSlot]) -> (Vec<FogVolume>, Vec<(usize, usize)>) {
    let mut out = volumes;
    let mut no_slot = Vec::new();
    for m in mists {
        if out.len() >= FOG_VOLUMES_KEPT {
            no_slot.push((m.slot, m.stream));
            continue;
        }
        let mut v = fall_mist_volume(&m.mist);
        v.fall = Some((m.slot, m.stream));
        out.push(v);
    }
    (out, no_slot)
}

fn wrap(d: f64, world_ft: f64) -> f64 {
    d - (d / world_ft + 0.5).floor() * world_ft
}

/// One volume drawn this frame: its index and the shortest way from the eye to it, game feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogShown {
    pub index: usize,
    pub dx: f64,
    pub dz: f64,
    pub dist: f64,
}

/// The volumes drawn this frame (`fogVolumesShown`, the engine's `FUN_1401b7610`): those the weather allows, not too
/// thin, and not further than the draw range plus a tile (horizontal, wrapped at `world_ft`, less the volume's
/// radius); the nearest `FOG_VOLUMES_DRAWN`, nearest first. `eye` is game [x, z].
pub fn fog_volumes_shown(volumes: &[FogVolume], eye: [f64; 2], weather: i32, range_ft: f64, world_ft: f64) -> Vec<FogShown> {
    let mut shown: Vec<FogShown> = Vec::new();
    for (index, v) in volumes.iter().enumerate() {
        if !v.usable || !fog_volume_in_weather(v, weather) {
            continue;
        }
        let dx = wrap(v.centre[0] - eye[0], world_ft);
        let dz = wrap(v.centre[2] - eye[1], world_ft);
        let dist = dx.hypot(dz);
        if dist - v.half[0].hypot(v.half[2]) > range_ft + TILE_FT {
            continue;
        }
        shown.push(FogShown { index, dx, dz, dist });
    }
    // A stable sort, as Array.prototype.sort is.
    shown.sort_by(|a, b| a.dist.total_cmp(&b.dist));
    shown.truncate(FOG_VOLUMES_DRAWN);
    shown
}

/// The wisps' drift phase after `seconds` (`fogDriftPhase`): how far through one tile of the noise, 0 to 1.
pub fn fog_drift_phase(v: &FogVolume, seconds: f64) -> f64 {
    let p = v.drift_ft_per_s * seconds / v.noise_tile_ft;
    let f = p - p.floor();
    if f >= 1.0 {
        0.0
    } else {
        f
    }
}

/// The side of the wisps' noise volume, texels (the DLL's 64 x 64 x 64, one byte each).
pub const FOG_NOISE_SIDE: usize = 64;
/// Its three octaves: lattice cells across the volume, hash seed and weight (15.11).
const FOG_NOISE_OCTAVES: [(u32, u32, f64); 3] = [(16, 2, 0.3), (8, 1, 0.5), (32, 3, 0.2)];

fn noise_hash(seed: u32, x: u32, y: u32, z: u32) -> f64 {
    let mut h = seed.wrapping_mul(0x9e3779b9) ^ x.wrapping_mul(0x8da6b343) ^ y.wrapping_mul(0xd8163841) ^ z.wrapping_mul(0xcb1ab31f);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846ca68b);
    h ^= h >> 16;
    (h >> 8) as f64 / 16777216.0
}

fn quintic(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// One octave: value noise on a lattice of `cells` across the volume, wrapping, blended with the quintic fade.
fn noise_octave(x: usize, y: usize, z: usize, cells: u32, seed: u32) -> f64 {
    let k = cells as f64 / FOG_NOISE_SIDE as f64;
    let m = cells - 1;
    let (fx, fy, fz) = (x as f64 * k, y as f64 * k, z as f64 * k);
    let (ix, iy, iz) = (fx.floor(), fy.floor(), fz.floor());
    let (tx, ty, tz) = (quintic(fx - ix), quintic(fy - iy), quintic(fz - iz));
    let (ix, iy, iz) = (ix as u32, iy as u32, iz as u32);
    let (x0, x1, y0, y1, z0, z1) = (ix & m, (ix + 1) & m, iy & m, (iy + 1) & m, iz & m, (iz + 1) & m);
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let plane = |zc: u32| lerp(lerp(noise_hash(seed, x0, y0, zc), noise_hash(seed, x1, y0, zc), tx), lerp(noise_hash(seed, x0, y1, zc), noise_hash(seed, x1, y1, zc), tx), ty);
    lerp(plane(z0), plane(z1), tz)
}

/// The wisps' noise (`fogNoiseVolume`, 15.11): a 64 x 64 x 64 volume of bytes that tiles, three octaves of value
/// noise stretched to the whole 0 to 255. Index (z * 64 + y) * 64 + x. Made once a run.
pub fn fog_noise_volume() -> &'static [u8] {
    static VOLUME: OnceLock<Vec<u8>> = OnceLock::new();
    VOLUME.get_or_init(|| {
        let side = FOG_NOISE_SIDE;
        let mut values = vec![0f32; side * side * side];
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut i = 0;
        for z in 0..side {
            for y in 0..side {
                for x in 0..side {
                    let mut v = 0.0;
                    for (cells, seed, weight) in FOG_NOISE_OCTAVES {
                        v += weight * noise_octave(x, y, z, cells, seed);
                    }
                    // Float32Array, as the JS keeps them.
                    let v = v as f32;
                    values[i] = v;
                    lo = lo.min(v as f64);
                    hi = hi.max(v as f64);
                    i += 1;
                }
            }
        }
        let scale = if hi > lo { 255.0 / (hi - lo) } else { 0.0 };
        // Uint8Array's store: the value clamped and truncated.
        values.iter().map(|&v| ((v as f64 - lo) * scale + 0.5).clamp(0.0, 255.0) as u8).collect()
    })
}

/// The side of a volume's ground map, texels.
pub const FOG_GROUND_SIDE: usize = 32;

/// The ground under a volume (`fogVolumeGround`, OpenMTM2's stand-in for the DLL's scene depth): a 32 x 32 map over the
/// box's footprint in its own turned frame (x across, z along, texel centres), each byte the ground's height up the
/// box, 0 at its floor (or below) to 255 at its top (or above). `height_at(x, z)` is the drawn ground at game feet.
pub fn fog_volume_ground(v: &FogVolume, height_at: &dyn Fn(f64, f64) -> f64) -> Vec<u8> {
    let side = FOG_GROUND_SIDE;
    let mut out = vec![0u8; side * side];
    let [cx, cy, cz] = v.centre;
    let [hx, hy, hz] = v.half;
    let (c, s) = (v.heading.cos(), v.heading.sin());
    let floor = cy - hy;
    for j in 0..side {
        let lz = ((j as f64 + 0.5) / side as f64 * 2.0 - 1.0) * hz;
        for i in 0..side {
            let lx = ((i as f64 + 0.5) / side as f64 * 2.0 - 1.0) * hx;
            let ground = height_at(cx + c * lx - s * lz, cz - s * lx - c * lz);
            let up = if ground.is_finite() { (ground - floor) / (2.0 * hy) } else { 0.0 };
            // Math.round: half up.
            out[j * side + i] = (up.clamp(0.0, 1.0) * 255.0 + 0.5).floor() as u8;
        }
    }
    out
}

/// `volumes` each with its ground map (`withFogGround`).
pub fn with_fog_ground(volumes: &mut [FogVolume], height_at: &dyn Fn(f64, f64) -> f64) {
    for v in volumes {
        v.ground = Some(fog_volume_ground(v, height_at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fog() -> SitFog {
        SitFog { w: 40.0, l: 60.0, h: 20.0, base: 0.0, vis: 60.0, color: [0.75, 0.78, 0.82], half: 10.0, edge: 20.0, top: 5.0, bot: 0.0, max_op: 1.0, wmask: 511.0, round: 1.0, wisp: 0.6, wsize: 25.0, wspd: 2.0 }
    }

    /// tests/cp4-fog-volumes-dll.test.mjs: "the wisps' noise".
    #[test]
    fn the_wisps_noise_is_stretched_over_0_to_255_and_tiles() {
        let v = fog_noise_volume();
        assert_eq!(v.len(), 64 * 64 * 64);
        assert_eq!(*v.iter().min().unwrap(), 0);
        assert_eq!(*v.iter().max().unwrap(), 255);
        let mean = v.iter().map(|&b| b as f64).sum::<f64>() / v.len() as f64;
        assert!(mean > 90.0 && mean < 165.0, "mean {mean}");
        let at = |x: usize, y: usize, z: usize| v[(z * 64 + y) * 64 + x] as i32;
        let (mut seam, mut inside) = (0, 0);
        for z in (0..64).step_by(7) {
            for y in (0..64).step_by(5) {
                seam = seam.max((at(63, y, z) - at(0, y, z)).abs());
                inside = inside.max((at(31, y, z) - at(32, y, z)).abs());
            }
        }
        assert!(seam <= inside + 8, "seam {seam}, inside {inside}");
    }

    /// "a volume's wisp inputs".
    #[test]
    fn a_volumes_wisp_inputs() {
        let v = fog_volume_of(&fog(), [100.0, 50.0, 200.0], Some([60.0, 40.0, 20.0]), 0.0);
        assert_eq!(v.noise_tile_ft, 200.0);
        assert_eq!(v.drift_ft_per_s, 2.0);
        assert_eq!(v.extinction, 3.0 / 60.0);
        assert_eq!(fog_drift_phase(&v, 50.0), 0.5);
        assert_eq!(fog_drift_phase(&v, 100.0), 0.0);
        assert!((fog_drift_phase(&v, 175.0) - 0.75).abs() < 1e-12);
        assert_eq!(fog_volume_of(&SitFog { wsize: 0.0, ..fog() }, [0.0; 3], Some([1.0; 3]), 0.0).noise_tile_ft, 8.0);
    }

    /// "the ground under a volume".
    #[test]
    fn the_ground_under_a_volume() {
        let v = fog_volume_of(&fog(), [1000.0, 100.0, 2000.0], Some([60.0, 40.0, 20.0]), 0.0);
        assert_eq!(v.half, [20.0, 10.0, 30.0]);
        assert!(fog_volume_ground(&v, &|_, _| 110.0).iter().all(|&b| b == 128));
        assert!(fog_volume_ground(&v, &|_, _| 50.0).iter().all(|&b| b == 0));
        assert!(fog_volume_ground(&v, &|_, _| 500.0).iter().all(|&b| b == 255));
        let sx = fog_volume_ground(&v, &|x, _| 100.0 + (x - 980.0) / 2.0);
        assert!(sx[31] > sx[0] && sx[31 * 32] == sx[0]);
        let sz = fog_volume_ground(&v, &|_, z| 100.0 + (2030.0 - z) / 3.0);
        assert!(sz[31 * 32] > sz[0] && sz[31] == sz[0]);
        let turned = fog_volume_ground(&FogVolume { heading: std::f64::consts::FRAC_PI_2, ..v.clone() }, &|_, z| 100.0 + (2030.0 - z) / 3.0);
        assert!(turned[31] > turned[0]);
    }

    #[test]
    fn the_nearest_sixteen_the_weather_allows_are_shown_wrapped() {
        let mut vols = Vec::new();
        for i in 0..20 {
            vols.push(fog_volume_of(&fog(), [100.0 * i as f64, 0.0, 0.0], None, 0.0));
        }
        vols[0].wmask = 0b10;
        let shown = fog_volumes_shown(&vols, [0.0, 0.0], 0, 20000.0, 8192.0);
        assert_eq!(shown.len(), 16);
        assert_eq!(shown[0].index, 1);
        let far = fog_volumes_shown(&[fog_volume_of(&fog(), [8100.0, 0.0, 0.0], None, 0.0)], [0.0, 0.0], 0, 100.0, 8192.0);
        assert_eq!(far[0].dx, -92.0);
        assert_eq!(fog_volume_light(8), 0.05);
        assert_eq!(fog_volume_light(0), 1.0);
    }
}
