//! The VR cab around the driver, ported from OpenMTM2 `src/game/vr/cab.js`, `src/game/vr/cab-cage.js`,
//! and `src/game/vr/panels.js` (docs/VR.md, "The cab" and "The stock panels"). Pure.

use crate::vr::seat::body_top;
use std::f64::consts::{FRAC_PI_2, PI};

/// One gauge dial's layout on the 640 x 480 cockpit panel (`STOCK_GAUGES`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StockGauge {
    pub center: [f64; 2],
    pub radius: f64,
    pub zero_angle: f64,
    pub degrees_per_unit: f64,
}

pub const STOCK_SPEEDO: StockGauge = StockGauge { center: [153.0, 319.0], radius: 32.0, zero_angle: 304.5, degrees_per_unit: 2.65 };
pub const STOCK_TACH: StockGauge = StockGauge { center: [435.0, 307.0], radius: 24.0, zero_angle: 153.0, degrees_per_unit: 0.0261 };

/// Each dial's bezel radius on the 480-line panel, pixels.
pub const SPEEDO_FACE_RADIUS_480: f64 = 55.0;
pub const TACH_FACE_RADIUS_480: f64 = 48.0;
pub const SPEEDOMETER_MAX_MPH: f64 = 110.0;
pub const TACHOMETER_MAX_RPM: f64 = 9000.0;
/// Steering wheel turn at full lock, radians (110 degrees).
pub const WHEEL_TURN_RAD: f64 = 110.0 * PI / 180.0;
/// Shift light RPM threshold (`SHIFT_LIGHT_RPM`).
pub const SHIFT_LIGHT_RPM: f64 = 7500.0;
/// Scale factor from art feet to cab feet (`CAB_SCALE`).
pub const CAB_SCALE: f64 = 1.25;
/// Art camera focal length and panel size in pixels.
pub const ART_FOCAL_PX: f64 = 240.0;
pub const PANEL_W: f64 = 640.0;
pub const PANEL_H: f64 = 480.0;
/// How far ahead of the eyes the stock front panel hangs, feet.
pub const PANEL_HALF_FT: f64 = 5.0;
/// Lift ahead of the front panel for overlay pieces, feet.
pub const PANEL_LIFT_FT: f64 = 0.05;
/// The gear letters in order (1 Park to 6 third).
pub const GEAR_LETTERS: [&str; 6] = ["P", "R", "N", "1", "2", "3"];

/// A needle's angle for a reading, degrees clockwise from twelve o'clock (`needleDegrees`).
pub fn needle_degrees(gauge: &StockGauge, reading: f64, maximum: f64) -> f64 {
    let r = if reading.is_finite() { reading.clamp(0.0, maximum) } else { 0.0 };
    gauge.zero_angle + gauge.degrees_per_unit * r
}

/// Steering wheel turn for a road-wheel angle, radians, positive to the right (`wheelTurn`).
pub fn wheel_turn(steer: f64, steer_lock: f64) -> f64 {
    if steer_lock.abs() < 1e-6 {
        return 0.0;
    }
    (steer / steer_lock).clamp(-1.0, 1.0) * WHEEL_TURN_RAD
}

/// Cowl fit dimensions (`cabFit`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CabFit {
    pub half_width: f64,
    pub cowl: f64,
}

pub const COWL_AHEAD_FT: f64 = 5.0;
const COWL_FALLBACK_FT: f64 = -0.75;
const SIDE_INSET_FT: f64 = 0.3;

pub fn cab_fit(triangles: &[[[f64; 3]; 3]], bounds_x: Option<[f64; 2]>, eye: [f64; 3]) -> CabFit {
    let top = body_top(triangles, eye[2] + COWL_AHEAD_FT - 0.25, eye[2] + COWL_AHEAD_FT + 0.25, crate::vr::seat::CAB_HALF_WIDTH);
    let half = bounds_x.map(|[lo, hi]| lo.abs().max(hi.abs())).unwrap_or(3.5);
    CabFit {
        half_width: (half - SIDE_INSET_FT).clamp(2.6, 3.6),
        cowl: top.map_or(COWL_FALLBACK_FT, |t| t - eye[1]).clamp(-1.6, -0.4),
    }
}

/// One side of the stock 4-panel cockpit box (`panelBox`), in scene feet around the eyes (`x` right, `y` up, `-z` ahead).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelSide {
    pub position: [f64; 3],
    pub rotation_y: f64,
    pub width: f64,
    pub height: f64,
    /// Horizontal pixel slice `[from, to]` of the 640 px picture.
    pub columns: [f64; 2],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelBox {
    pub front: PanelSide,
    pub right: PanelSide,
    pub left: PanelSide,
    pub back: PanelSide,
}

/// The box of stock cockpit panels around the eyes (`panelBox`).
pub fn panel_box(half: f64) -> PanelBox {
    let edge = PANEL_W / 2.0 / ART_FOCAL_PX;
    let wide = half * edge;
    let deep = wide * edge;
    let corner = PANEL_W / 2.0 - ART_FOCAL_PX * half / wide;
    let rear = ART_FOCAL_PX * wide / deep;
    let middle = (deep - half) / 2.0;
    PanelBox {
        front: PanelSide { position: [0.0, 0.0, -half], rotation_y: 0.0, width: 2.0 * wide, height: 2.0 * half, columns: [0.0, PANEL_W] },
        right: PanelSide { position: [wide, 0.0, middle], rotation_y: -FRAC_PI_2, width: half + deep, height: 2.0 * wide, columns: [corner, PANEL_W] },
        left: PanelSide { position: [-wide, 0.0, middle], rotation_y: FRAC_PI_2, width: half + deep, height: 2.0 * wide, columns: [0.0, PANEL_W - corner] },
        back: PanelSide { position: [0.0, 0.0, deep], rotation_y: PI, width: 2.0 * wide, height: 2.0 * deep, columns: [PANEL_W / 2.0 - rear, PANEL_W / 2.0 + rear] },
    }
}

/// One roll-cage tube segment in scene feet around the eyes (`x` right, `y` up, `-z` ahead).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CageTube {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub radius: f32,
    /// 0: black painted steel, 1: bright silver steel, 2: black padded foam.
    pub material: u8,
}

/// Builds the modelled roll-cage tubes around the driver's eyes in scene feet (x right, y up, -z ahead),
/// scaled by `CAB_SCALE` = 1.25 (docs/VR.md, "The cage").
pub fn roll_cage_tubes() -> Vec<CageTube> {
    let s = CAB_SCALE as f32;
    let r_main = 0.048 * s;
    let r_bright = 0.025 * s;
    let r_pad = 0.1125 * s;
    let pt = |x: f32, y: f32, z_ahead: f32| [x * s, y * s, -z_ahead * s];

    let mut tubes = Vec::new();
    // Header over windscreen (padded).
    tubes.push(CageTube { a: pt(-0.93, 0.67, 0.95), b: pt(0.93, 0.67, 0.95), radius: r_pad, material: 2 });
    // Padded bar across behind head.
    tubes.push(CageTube { a: pt(-0.93, 0.54, -0.43), b: pt(0.93, 0.54, -0.43), radius: r_pad, material: 2 });
    // Rear hoop top and crossbar (bright).
    tubes.push(CageTube { a: pt(-0.93, 0.60, -0.96), b: pt(0.93, 0.60, -0.96), radius: r_bright * 1.4, material: 1 });
    tubes.push(CageTube { a: pt(-1.05, -0.42, -0.96), b: pt(1.05, -0.42, -0.96), radius: r_bright * 1.4, material: 1 });
    // Dash bars (bright).
    tubes.push(CageTube { a: pt(-1.55, -0.52, 1.15), b: pt(1.55, -0.52, 1.15), radius: r_bright * 1.3, material: 1 });
    tubes.push(CageTube { a: pt(-1.55, -0.76, 1.15), b: pt(1.55, -0.76, 1.15), radius: r_bright * 1.3, material: 1 });
    tubes.push(CageTube { a: pt(-0.50, -0.98, 1.15), b: pt(0.50, -0.98, 1.15), radius: r_bright, material: 1 });

    // Symmetric left/right cage members.
    let mut both = |a: [f32; 3], b: [f32; 3], radius: f32, material: u8| {
        tubes.push(CageTube { a, b, radius, material });
        tubes.push(CageTube { a: [-a[0], a[1], a[2]], b: [-b[0], b[1], b[2]], radius, material });
    };
    // Roof rails (front climb + padded middle + bare rear).
    both(pt(0.93, 0.67, 0.95), pt(0.93, 0.52, 0.50), r_pad, 2);
    both(pt(0.93, 0.52, 0.50), pt(0.93, 0.52, -0.78), r_pad, 2);
    both(pt(0.93, 0.52, -0.78), pt(0.93, 0.60, -0.96), r_main, 0);
    // A-pillars (black painted).
    both(pt(0.93, 0.62, 0.95), pt(1.02, -0.50, 1.23), r_main, 0);
    // Padded uprights beside head + bare feet.
    both(pt(0.93, 0.52, 0.02), pt(0.93, -0.35, 0.10), r_pad, 2);
    both(pt(0.93, -0.35, 0.10), pt(0.93, -0.90, 0.18), r_main, 0);
    // Door bars.
    both(pt(0.93, -0.36, 1.12), pt(0.93, -0.36, -0.96), r_main, 0);
    both(pt(0.93, -0.56, 1.12), pt(0.93, -0.56, -0.96), r_main, 0);
    // Side window front diagonal (black painted).
    both(pt(0.93, 0.35, 0.42), pt(1.00, -0.34, 1.15), r_main * 0.85, 0);
    // Rear hoop vertical posts (bright).
    both(pt(0.93, 0.60, -0.96), pt(0.93, -1.20, -0.96), r_bright * 1.4, 1);
    // Rear inverted V behind seat (padded).
    both(pt(0.10, 0.58, -0.95), pt(0.85, -0.42, -0.95), r_pad * 0.85, 2);
    // Roof diagonals.
    both(pt(0.45, 0.60, -0.96), pt(0.93, 0.52, -0.30), r_main * 0.85, 0);

    tubes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gauge_angles_match_powerbig() {
        assert!((needle_degrees(&STOCK_SPEEDO, 20.0, SPEEDOMETER_MAX_MPH) - 357.5).abs() < 1e-6);
        assert!((needle_degrees(&STOCK_TACH, 1000.0, TACHOMETER_MAX_RPM) - 179.1).abs() < 1e-6);
        assert!((wheel_turn(0.5, 0.5) - WHEEL_TURN_RAD).abs() < 1e-6);
    }

    #[test]
    fn panel_box_and_cage_geometry() {
        let b = panel_box(PANEL_HALF_FT);
        assert!((b.front.position[2] - (-5.0)).abs() < 1e-9);
        assert!(b.front.width > 13.0 && b.front.height == 10.0);
        assert!(roll_cage_tubes().len() > 20);
    }
}
