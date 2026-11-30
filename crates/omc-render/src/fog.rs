//! The weather's fog and clear colour at the classic look, ported from OpenMTM2 `src/render/weather-scene.js`
//! (`applyFog`) with the race's draw distance (`src/ui/screens/race.js`): a weather with a fog of its own fades to its
//! colour from its start to its end; a clear day's haze starts close and thickens to the edge of what is drawn, in the
//! sky's average colour. Under water, the backdrops and the fog as a volume come with later phases.

use omc_rules::weather::weather_look;

/// A linear fog in the view's depth, feet, and the clear colour (sRGB, 0..1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fog {
    pub color: [f32; 3],
    pub near: f32,
    pub far: f32,
}

/// `applyFog`: `sky_average` the sky art's mean colour (sRGB 0..1, `skyColor`), `draw_distance_ft` the view's range.
pub fn weather_fog(weather: i32, sky_average: [f32; 3], draw_distance_ft: f32) -> Fog {
    let w = weather_look(weather);
    let shade = (w.fog_shade / 255.0) as f32;
    let color = w.fog_color.map(|c| c as f32 * shade);
    match w.fog_end_ft {
        Some(end) => Fog { color, near: (w.fog_start_ft as f32).min(draw_distance_ft * 0.5), far: (end as f32).min(draw_distance_ft) },
        None => Fog { color: sky_average, near: 1200f32.min(draw_distance_ft * 0.15), far: 7000f32.min(draw_distance_ft * 0.97) },
    }
}

/// The average colour of the sky art (track-scene.js `skyColor`), sRGB 0..1; the default blue without a sky.
pub fn sky_average(rgba: &[u8]) -> [f32; 3] {
    if rgba.len() < 4 {
        return [0x8f as f32 / 255.0, 0xb6 as f32 / 255.0, 0xd8 as f32 / 255.0];
    }
    let n = (rgba.len() / 4) as f64;
    let mut s = [0f64; 3];
    for p in rgba.as_chunks::<4>().0 {
        for k in 0..3 {
            s[k] += p[k] as f64;
        }
    }
    s.map(|v| (v / n / 255.0) as f32)
}

/// sRGB to linear, for colours the shaders mix.
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_haze_and_foggy() {
        let f = weather_fog(0, [0.5; 3], 4096.0);
        assert!((f.near - 614.4).abs() < 1e-3 && (f.far - 3973.12).abs() < 1e-2);
        let f = weather_fog(2, [0.5; 3], 4096.0);
        assert_eq!((f.near, f.far), (0.0, 320.0));
    }
}
