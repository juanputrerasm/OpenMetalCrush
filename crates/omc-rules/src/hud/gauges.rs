//! The chase-view speedometer, tachometer and gear strip, ported from OpenMTM2 `src/render/race-gauges.js` (the layout,
//! sweeps and labels; the drawing is the app's), and the HUD's font scales (`hudFontScale` of
//! `src/render/bitmap-text.js`, `nameTagScale` of `src/render/name-tag-style.js`).

pub fn mph_from_feet_per_second(speed: f64) -> f64 {
    speed.abs() * 3600.0 / 5280.0
}

pub fn kph_from_feet_per_second(speed: f64) -> f64 {
    speed.abs() * 0.3048 * 3.6
}

/// P, R, N, then the forward gears 1, 2, 3... (the game's numbers: 1 park, 2 reverse, 3 neutral, 4 first).
pub fn gear_label(gear: i32) -> String {
    match gear {
        1 => "P".into(),
        2 => "R".into(),
        3 => "N".into(),
        g if g >= 4 => (g - 3).to_string(),
        _ => String::new(),
    }
}

/// The speedometer's full scale and tick spacing: mph, kph.
pub const SPEED_SCALE_MPH: (u32, u32) = (110, 10);
pub const SPEED_SCALE_KPH: (u32, u32) = (180, 20);

/// A dial: its centre at 640 x 480, the exe's start angle less 90 (canvas degrees, clockwise from +x), degrees a unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dial {
    pub x: f64,
    pub y: f64,
    pub start: f64,
    pub per_unit: f64,
}

pub const SPEEDO: Dial = Dial { x: 106.0, y: 391.0, start: 304.5 - 90.0, per_unit: 2.65 };
pub const TACHO: Dial = Dial { x: 533.0, y: 391.0, start: 153.0 - 90.0, per_unit: 0.0261 };
const LABEL_R: f64 = 73.0;
const TICK_FROM: f64 = 51.0;
const TICK_TO: f64 = 56.0;
const NEEDLE_R: f64 = 47.0;
const GEAR_X: f64 = 321.0;
const GEAR_Y: f64 = 461.0;
const GEAR_PITCH: f64 = 10.0;

/// `gaugeLayout`: everything on a `width` x `height` picture with the font `scale` times its size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GaugeLayout {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    pub speedo: [f64; 2],
    pub tacho: [f64; 2],
    pub label_r: f64,
    pub tick_from: f64,
    pub tick_to: f64,
    pub needle_r: f64,
    pub tick_width: f64,
    /// The gear strip's middle, baseline and letter pitch.
    pub gear: [f64; 3],
}

pub fn gauge_layout(width: f64, height: f64, scale: f64) -> GaugeLayout {
    let (sx, sy) = (width / 640.0, height / 480.0);
    GaugeLayout {
        width,
        height,
        scale,
        speedo: [SPEEDO.x * sx, SPEEDO.y * sy],
        tacho: [TACHO.x * sx, TACHO.y * sy],
        label_r: LABEL_R * sy,
        tick_from: TICK_FROM * sy,
        tick_to: TICK_TO * sy,
        needle_r: NEEDLE_R * sy,
        tick_width: (sy / 2.0).max(1.0),
        gear: [(GEAR_X * sx).round(), (GEAR_Y * sy).round(), GEAR_PITCH * scale],
    }
}

/// `gaugeAngle`: canvas radians for `value` from `start` degrees at `per_unit` degrees a unit, held in 0..=max.
pub fn gauge_angle(value: f64, start: f64, per_unit: f64, maximum: f64) -> f64 {
    (start + per_unit * value.min(maximum).max(0.0)).to_radians()
}

/// The speedometer's angle for a reading in the unit shown.
pub fn speed_angle(reading: f64, kph: bool) -> f64 {
    let max = if kph { SPEED_SCALE_KPH.0 } else { SPEED_SCALE_MPH.0 } as f64;
    gauge_angle(reading, SPEEDO.start, if kph { SPEEDO.per_unit / 1.609344 } else { SPEEDO.per_unit }, max)
}

/// The tachometer's angle for thousands of rpm.
pub fn rpm_angle(thousands: f64) -> f64 {
    gauge_angle(thousands * 1000.0, TACHO.start, TACHO.per_unit, 9000.0)
}

/// The gear strip's letters: P, R, N and every forward gear the gearbox has.
pub fn gear_strip(gear: i32, gears: i32) -> Vec<String> {
    let forward = gears.max(gear - 3);
    ["P", "R", "N"].iter().map(|s| s.to_string()).chain((1..=forward).map(|g| g.to_string())).collect()
}

/// `hudFontScale`: whole device pixels a HUD font pixel, one per 720 lines.
pub fn hud_font_scale(device_height: f64) -> f64 {
    (device_height / 720.0).round().max(1.0)
}

/// `nameTagScale`: the name tags' font scale, one per 1080 lines.
pub fn name_tag_scale(device_height: f64) -> f64 {
    (device_height / 1080.0).round().max(1.0)
}

/// The needle model's colours (`needleFill`): the hub stays dark, the first face lit red, the others darker red.
pub fn needle_fill(color: u32, lit: bool) -> [u8; 3] {
    if color & 0xffffff == 0x202020 {
        [0x20, 0x20, 0x20]
    } else if lit {
        [0xff, 0x2a, 0x36]
    } else {
        [0xb0, 0x00, 0x16]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feet_per_second_and_clamped_sweeps() {
        assert_eq!(mph_from_feet_per_second(88.0), 60.0);
        assert_eq!(mph_from_feet_per_second(-88.0), 60.0);
        assert_eq!(gauge_angle(-1.0, 214.5, 2.65, 110.0), gauge_angle(0.0, 214.5, 2.65, 110.0));
        assert_eq!(gauge_angle(120.0, 214.5, 2.65, 110.0), gauge_angle(110.0, 214.5, 2.65, 110.0));
        assert!((kph_from_feet_per_second(88.0) - 96.56).abs() < 0.01);
        assert!(SPEED_SCALE_KPH.0 as f64 >= 110.0 * 1.609);
    }

    #[test]
    fn gear_labels() {
        let l: Vec<String> = (1..=6).map(gear_label).collect();
        assert_eq!(l, ["P", "R", "N", "1", "2", "3"]);
        assert_eq!(gear_strip(5, 3), ["P", "R", "N", "1", "2", "3"]);
    }

    #[test]
    fn an_evo_gearbox_shows_all_its_forward_gears() {
        // A 4x4 Evolution vehicle's own gearbox (sim-worker.js `forwardGears = maxGear - 3`): five forward gears.
        assert_eq!(gear_label(8), "5");
        assert_eq!(gear_strip(4, 5), ["P", "R", "N", "1", "2", "3", "4", "5"]);
        // A gear past the strip's count still has its letter (race-gauges.js `Math.max(gears, gear - 3)`).
        assert_eq!(gear_strip(10, 5).last().map(String::as_str), Some("7"));
        assert_eq!(gear_label(0), "");
    }

    #[test]
    fn the_exes_sweeps() {
        let inf = f64::INFINITY;
        assert!((gauge_angle(0.0, 214.5, 2.65, inf).to_degrees() - 214.5).abs() < 1e-9);
        assert!((gauge_angle(50.0, 214.5, 2.65, inf).to_degrees() - 347.0).abs() < 1e-9);
        assert!((gauge_angle(8000.0, 63.0, 0.0261, inf).to_degrees() - 271.8).abs() < 1e-9);
    }

    #[test]
    fn community_patch_3_layout_at_1440() {
        assert_eq!(hud_font_scale(1440.0), 2.0);
        assert_eq!(hud_font_scale(480.0), 1.0);
        assert_eq!(hud_font_scale(200.0), 1.0);
        let l = gauge_layout(2560.0, 1440.0, 2.0);
        assert_eq!(l.speedo, [424.0, 1173.0]);
        assert_eq!(l.tacho, [2132.0, 1173.0]);
        assert_eq!(l.label_r, 219.0);
        assert_eq!(gauge_layout(640.0, 480.0, 1.0).speedo, [106.0, 391.0]);
        assert_eq!(name_tag_scale(1080.0), 1.0);
        assert_eq!(name_tag_scale(2160.0), 2.0);
    }
}
