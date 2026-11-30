//! The water's own waves (docs/VISUALS.md, "Water", "Waves"), for "Reflective water": a field of wind waves worked out
//! once, as waves on water are, and laid over the water at four sizes. Ports OpenMTM2 `src/game/water-waves.js`.
//!
//! The field is a square of `side` points that repeats every way and runs through `frames` pictures that loop: a sum of
//! waves, one for each whole number of waves across the square, from `band_low` to `band_high` across, as high as the
//! wind's waves are, mostly with the wind, each at deep water's pace. Each picture holds the slope along both axes, the
//! height and the square of the slope, for the graphics card to filter into roughness far off.

use std::f64::consts::PI;

/// The field's measures (`WATER_WAVES`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaveSpec {
    pub side: usize,
    pub frames: usize,
    pub band_low: f64,
    pub band_high: f64,
    pub size_ratio: f64,
    pub spread: f64,
    pub slowest: f64,
    /// The field's slope, its root mean square along each axis.
    pub slope_rms: f64,
    /// What a byte of slope spans either way, and of height in the field's root mean squares.
    pub slope_range: f64,
    pub height_range: f64,
    pub seed: u32,
}

pub const WATER_WAVES: WaveSpec = WaveSpec {
    side: 128,
    frames: 32,
    band_low: 12.0 / (2.0 * std::f64::consts::SQRT_2),
    band_high: 12.0 * 2.0 * std::f64::consts::SQRT_2,
    size_ratio: 2.0 * std::f64::consts::SQRT_2,
    spread: 3.0,
    slowest: 2.0,
    slope_rms: 0.1,
    slope_range: 0.45,
    height_range: 4.0,
    seed: 20251016,
};

/// The same random numbers for the same seed (mulberry32, as the JS's `random`).
fn random(seed: u32) -> impl FnMut() -> f64 {
    let mut a = seed;
    move || {
        a = a.wrapping_add(0x6d2b79f5);
        let mut t = a;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64) / 4294967296.0
    }
}

/// How much of a wave `across` waves across the square the band holds (`bandShare`).
pub fn band_share(across: f64, band_low: f64, band_high: f64) -> f64 {
    if across.is_nan() || across < band_low || across > band_high {
        return 0.0;
    }
    let middle = (band_low * band_high).sqrt();
    let half = (band_high / middle).ln();
    ((PI / 2.0) * ((across / middle).ln() / half)).cos().powi(2)
}

/// One wave of the field: `x`, `y` waves across the square, its height (the square's side is 1), its phase and how
/// many times it comes round in a loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wave {
    pub x: i32,
    pub y: i32,
    pub height: f64,
    pub phase: f64,
    pub turns: i32,
}

/// The waves of the field (`waveComponents`).
pub fn wave_components(spec: &WaveSpec) -> Vec<Wave> {
    let mut next = random(spec.seed);
    let half = (spec.side >> 1) as i32;
    let mut out = Vec::new();
    let mut slope_sum = 0.0;
    for y in -half + 1..half {
        for x in -half + 1..half {
            let across = (x as f64).hypot(y as f64);
            let share = band_share(across, spec.band_low, spec.band_high);
            if share <= 0.0 {
                continue;
            }
            let off = (y as f64).atan2(x as f64);
            let towards = (off / 2.0).cos().powf(2.0 * spec.spread);
            if towards < 1e-4 {
                continue;
            }
            let weight = share * towards / across.powi(4);
            let u1 = next().max(1e-12);
            let u2 = next();
            let height = weight.sqrt() * (-2.0 * u1.ln()).sqrt() / std::f64::consts::SQRT_2;
            let phase = 2.0 * PI * u2;
            let turns = ((spec.slowest * (across / spec.band_low).sqrt()).round() as i32).max(1);
            out.push(Wave { x, y, height, phase, turns });
            slope_sum += (2.0 * PI * height * across).powi(2) / 2.0;
        }
    }
    let scale = (2.0 * spec.slope_rms * spec.slope_rms / slope_sum).sqrt();
    for w in &mut out {
        w.height *= scale;
    }
    out
}

/// The discrete Fourier sum over `n` numbers (a power of two) with e^(+i...), in place.
struct Fourier {
    n: usize,
    order: Vec<usize>,
    cos: Vec<f64>,
    sin: Vec<f64>,
}

impl Fourier {
    fn new(n: usize) -> Fourier {
        let mut order = vec![0usize; n];
        let mut j = 0usize;
        for o in order.iter_mut().skip(1) {
            let mut bit = n >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j ^= bit;
            *o = j;
        }
        let cos = (0..n / 2).map(|k| (2.0 * PI * k as f64 / n as f64).cos()).collect();
        let sin = (0..n / 2).map(|k| (2.0 * PI * k as f64 / n as f64).sin()).collect();
        Fourier { n, order, cos, sin }
    }

    fn sum(&self, re: &mut [f64], im: &mut [f64]) {
        let n = self.n;
        for (i, &j) in self.order.iter().enumerate().skip(1) {
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let (mut length, mut stride) = (2, n >> 1);
        while length <= n {
            let half = length >> 1;
            let mut start = 0;
            while start < n {
                for k in 0..half {
                    let (a, b) = (start + k, start + k + half);
                    let (wr, wi) = (self.cos[k * stride], self.sin[k * stride]);
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
                start += length;
            }
            length <<= 1;
            stride >>= 1;
        }
    }

    /// The field from its waves, in place: a sum over the square's rows and then its columns.
    fn field(&self, re: &mut [f64], im: &mut [f64], side: usize) {
        let (mut row_re, mut row_im) = (vec![0.0; side], vec![0.0; side]);
        for j in 0..side {
            let o = j * side;
            row_re.copy_from_slice(&re[o..o + side]);
            row_im.copy_from_slice(&im[o..o + side]);
            self.sum(&mut row_re, &mut row_im);
            re[o..o + side].copy_from_slice(&row_re);
            im[o..o + side].copy_from_slice(&row_im);
        }
        for i in 0..side {
            for j in 0..side {
                row_re[j] = re[j * side + i];
                row_im[j] = im[j * side + i];
            }
            self.sum(&mut row_re, &mut row_im);
            for j in 0..side {
                re[j * side + i] = row_re[j];
                im[j * side + i] = row_im[j];
            }
        }
    }
}

/// The field's pictures (`waveTile`): `side` x `side` x `frames` points, four bytes each, row by row and picture by
/// picture: the slope along x and y, the height, the slope's square.
#[derive(Debug, Clone)]
pub struct WaveTile {
    pub data: Vec<u8>,
    pub side: usize,
    pub frames: usize,
    pub height_rms: f64,
    pub waves: Vec<Wave>,
}

pub fn wave_tile(spec: &WaveSpec) -> WaveTile {
    let (side, frames) = (spec.side, spec.frames);
    let waves = wave_components(spec);
    let count = side * side;
    let height_rms = waves.iter().map(|w| w.height * w.height / 2.0).sum::<f64>().sqrt();
    let (mut a_re, mut a_im, mut b_re, mut b_im) = (vec![0.0; count], vec![0.0; count], vec![0.0; count], vec![0.0; count]);
    let mut data = vec![0u8; count * frames * 4];
    let fourier = Fourier::new(side);
    let s = side as i32;
    let at: Vec<(usize, usize)> = waves
        .iter()
        .map(|w| ((((w.y + s) % s) * s + ((w.x + s) % s)) as usize, (((s - w.y) % s) * s + ((s - w.x) % s)) as usize))
        .collect();
    let to_slope = 255.0 / (2.0 * spec.slope_range);
    let to_height = 255.0 / (2.0 * spec.height_range * height_rms);
    let to_square = 255.0 / (2.0 * spec.slope_range * spec.slope_range);
    let byte = |v: f64| if v <= 0.0 { 0 } else if v >= 255.0 { 255 } else { (v + 0.5) as u8 };
    for f in 0..frames {
        a_re.fill(0.0);
        a_im.fill(0.0);
        b_re.fill(0.0);
        b_im.fill(0.0);
        for (w, &(p, q)) in waves.iter().zip(&at) {
            // This wave now as half its height at its number across and its conjugate at the opposite one. A is the
            // height and i times the slope along x; B the slope along y.
            let angle = w.phase - 2.0 * PI * w.turns as f64 * (f as f64 / frames as f64);
            let (re, im) = ((w.height / 2.0) * angle.cos(), (w.height / 2.0) * angle.sin());
            let (gx, gy) = (2.0 * PI * w.x as f64, 2.0 * PI * w.y as f64);
            a_re[p] += (1.0 - gx) * re;
            a_im[p] += (1.0 - gx) * im;
            b_re[p] -= gy * im;
            b_im[p] += gy * re;
            a_re[q] += (1.0 + gx) * re;
            a_im[q] -= (1.0 + gx) * im;
            b_re[q] -= gy * im;
            b_im[q] -= gy * re;
        }
        fourier.field(&mut a_re, &mut a_im, side);
        fourier.field(&mut b_re, &mut b_im, side);
        for k in 0..count {
            let o = (f * count + k) * 4;
            let (h, sx, sy) = (a_re[k], a_im[k], b_re[k]);
            data[o] = byte(127.5 + sx * to_slope);
            data[o + 1] = byte(127.5 + sy * to_slope);
            data[o + 2] = byte(127.5 + h * to_height);
            data[o + 3] = byte((sx * sx + sy * sy) * to_square);
        }
    }
    WaveTile { data, side, frames, height_rms, waves }
}

/// How the field is laid over the water (`WATER_WAVE_LAYOUT`).
pub struct WaveLayout {
    pub sizes_ft: [f64; 4],
    pub turns: [f64; 4],
    pub gains: [f64; 4],
    pub finest_ft: f64,
    pub roughness: f64,
    pub wind_way: [f64; 2],
    pub gust_ft: f64,
    pub gust_ft_per_s: f64,
    pub gust_reach: [f64; 2],
    /// Clear, Cloudy, Foggy, Dense Fog, Rain, Snow (frozen), Dusk, Night, Pitch Black.
    pub weather: [f64; 9],
}

const R: f64 = 2.0 * std::f64::consts::SQRT_2;
pub const WATER_WAVE_LAYOUT: WaveLayout = WaveLayout {
    sizes_ft: [120.0, 120.0 / R, 120.0 / (R * R), 120.0 / (R * R * R)],
    turns: [0.0, 0.35, -0.42, 0.61],
    gains: [0.66, 0.6, 0.54, 0.45],
    finest_ft: 180.0,
    roughness: 0.004,
    wind_way: [-0.93, 0.37],
    gust_ft: 900.0,
    gust_ft_per_s: 6.0,
    gust_reach: [0.25, 1.45],
    weather: [1.0, 1.1, 0.45, 0.35, 1.35, 1.0, 0.8, 0.75, 0.75],
};

/// Feet a second squared.
const G: f64 = 32.17;

/// How long the field laid at `size_ft` a side takes to come round its loop, seconds (`waveLoopSeconds`).
pub fn wave_loop_seconds(size_ft: f64) -> f64 {
    (WATER_WAVES.slowest * 2.0 * PI) / ((G * 2.0 * PI * WATER_WAVES.band_low) / size_ft).sqrt()
}

#[cfg(test)]
#[allow(clippy::assertions_on_constants)]
mod tests {
    //! tests/water-waves.test.mjs.
    use super::*;
    use std::sync::OnceLock;

    fn tile() -> &'static WaveTile {
        static T: OnceLock<WaveTile> = OnceLock::new();
        T.get_or_init(|| wave_tile(&WATER_WAVES))
    }
    fn decode_slope(b: u8) -> f64 {
        (b as f64 / 255.0 - 0.5) * 2.0 * WATER_WAVES.slope_range
    }

    #[test]
    fn the_field_repeats_across_its_square_and_around_its_loop() {
        let t = tile();
        assert!(t.waves.len() > 1000, "{} waves", t.waves.len());
        assert!(t.waves.iter().all(|w| w.turns >= 1));
        assert_eq!(t.data.len(), 128 * 128 * 32 * 4);
    }

    #[test]
    fn the_waves_run_with_the_wind_less_across_it_and_none_against_it() {
        let t = tile();
        let (mut down, mut against, mut all) = (0.0, 0.0, 0.0);
        for w in &t.waves {
            let e = w.height * w.height;
            all += e;
            if w.x > 0 {
                down += e;
            }
            if (w.y as f64).atan2(w.x as f64).cos() < -(PI / 6.0).cos() {
                against += e;
            }
        }
        assert!(down / all > 0.9, "{}", down / all);
        assert!(against / all < 2e-3);
        let (mut sx, mut sy) = (0.0, 0.0);
        for k in 0..128 * 128 {
            sx += decode_slope(t.data[k * 4]).powi(2);
            sy += decode_slope(t.data[k * 4 + 1]).powi(2);
        }
        assert!(sx > sy * 1.2);
    }

    #[test]
    fn longer_waves_run_slower() {
        let t = tile();
        for w in &t.waves {
            let across = (w.x as f64).hypot(w.y as f64);
            let exact = WATER_WAVES.slowest * (across / WATER_WAVES.band_low).sqrt();
            assert!((w.turns as f64 - exact.max(1.0)).abs() <= 0.5 + 1e-9);
        }
        let speed = |w: &Wave| w.turns as f64 / (w.x as f64).hypot(w.y as f64);
        let across = |w: &&Wave| (w.x as f64).hypot(w.y as f64);
        let longest = t.waves.iter().min_by(|a, b| across(a).total_cmp(&across(b))).unwrap();
        let shortest = t.waves.iter().max_by(|a, b| across(a).total_cmp(&across(b))).unwrap();
        assert!(speed(longest) > speed(shortest) * 1.5);
    }

    #[test]
    fn the_sizes_add_up_to_one_even_spread() {
        let sizes = WATER_WAVE_LAYOUT.sizes_ft;
        for i in 0..3 {
            assert!((sizes[i] / sizes[i + 1] - WATER_WAVES.size_ratio).abs() < 1e-9);
        }
        let mut length = sizes[0] / (WATER_WAVES.band_low * WATER_WAVES.size_ratio);
        while length > sizes[3] / WATER_WAVES.band_high * WATER_WAVES.size_ratio {
            let total: f64 = sizes.iter().map(|s| band_share(s / length, WATER_WAVES.band_low, WATER_WAVES.band_high)).sum();
            assert!((total - 1.0).abs() < 1e-6, "{length}: {total}");
            length *= 0.93;
        }
        let mut octave = std::collections::BTreeMap::new();
        for w in &tile().waves {
            let across = (w.x as f64).hypot(w.y as f64);
            let band = ((across / WATER_WAVES.band_low).log2() * 2.0).floor() as i32;
            *octave.entry(band).or_insert(0.0) += (2.0 * PI * w.height * across).powi(2) / 2.0;
        }
        let middle: Vec<f64> = octave.iter().filter(|(b, _)| (1..=4).contains(*b)).map(|(_, v)| *v).collect();
        let (lo, hi) = middle.iter().fold((f64::INFINITY, 0.0f64), |(l, h), &v| (l.min(v), h.max(v)));
        assert!(hi / lo < 2.5);
    }

    #[test]
    fn the_fields_slope_is_as_steep_as_it_is_told_and_its_slopes_are_its_heights() {
        let t = tile();
        let n = 128 * 128;
        let sum: f64 = (0..n).map(|k| decode_slope(t.data[k * 4]).powi(2) + decode_slope(t.data[k * 4 + 1]).powi(2)).sum();
        let rms = (sum / (2.0 * n as f64)).sqrt();
        assert!((rms - WATER_WAVES.slope_rms).abs() < 0.15 * WATER_WAVES.slope_rms, "{rms}");
        let side = 128i64;
        let height = |i: i64, j: i64| (t.data[((((j + side) % side) * side + ((i + side) % side)) * 4 + 2) as usize] as f64 / 255.0 - 0.5) * 2.0 * WATER_WAVES.height_range * t.height_rms;
        let (mut off, mut size) = (0.0, 0.0);
        for j in (0..side).step_by(3) {
            for i in (0..side).step_by(3) {
                let slope = decode_slope(t.data[((j * side + i) * 4) as usize]);
                let differs = (height(i + 1, j) - height(i - 1, j)) * side as f64 / 2.0;
                off += (slope - differs).powi(2);
                size += slope * slope;
            }
        }
        assert!((off / size).sqrt() < 0.15);
        let k = 1234;
        let (sx, sy) = (decode_slope(t.data[k * 4]), decode_slope(t.data[k * 4 + 1]));
        assert!((t.data[k * 4 + 3] as f64 / 255.0 * 2.0 * WATER_WAVES.slope_range.powi(2) - (sx * sx + sy * sy)).abs() < 0.003);
    }

    #[test]
    fn a_sizes_loop_is_as_long_as_its_longest_wave_takes_to_pass() {
        for size in WATER_WAVE_LAYOUT.sizes_ft {
            let k = 2.0 * PI * WATER_WAVES.band_low / size;
            assert!(((G * k).sqrt() * wave_loop_seconds(size) - 2.0 * PI * WATER_WAVES.slowest).abs() < 1e-9);
        }
        assert!((wave_loop_seconds(200.0) / wave_loop_seconds(100.0) - std::f64::consts::SQRT_2).abs() < 1e-9);
    }

    #[test]
    fn the_wind_drops_in_the_fogs_and_rises_in_rain() {
        let w = WATER_WAVE_LAYOUT.weather;
        assert_eq!(w[0], 1.0);
        assert!(w[2] < 0.6 && w[3] < w[2] && w[4] > 1.0);
        let [least, most] = WATER_WAVE_LAYOUT.gust_reach;
        assert!(least < 0.5 && most > 1.0);
        assert!(WATER_WAVE_LAYOUT.finest_ft > 50.0 && WATER_WAVE_LAYOUT.finest_ft < 500.0);
        assert!(WATER_WAVE_LAYOUT.roughness > 0.0 && WATER_WAVE_LAYOUT.roughness < 0.02);
    }
}
