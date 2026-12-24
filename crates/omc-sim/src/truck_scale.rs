//! A truck at another size (a mode's `truck_scale`: Tiny trucks), with OpenMTM2 `src/game/truck-scale.js`: the port's
//! own rule, not the game's. The simulation's figures of a truck, whichever physics made them, at `s` times its lengths,
//! with its weight, its grip and its speed in each gear kept:
//! - every length (hubs, hull, tires, CG, suspension travel) goes by s, the inertia by s squared;
//! - the springs carry the same weight over s times the sag, so they are 1/s as stiff, and the dampers 1/sqrt(s), which
//!   keeps their share of critical damping;
//! - the tires turn 1/s as fast at a speed, so the overall gearing goes by s: the engine's speed and its push on the
//!   road are as before.

use openphotex_sim::cpr::CprTruckParams;
use openphotex_sim::evo::EvoTruckParams;
use openphotex_sim::mtm2::Mtm2TruckParams;

/// Whether a truck is scaled at all: 1 (and what is no size) leaves it as it is.
fn scales(s: f64) -> bool {
    s > 0.0 && s != 1.0
}

/// `scaleTruckParams` of MTM2's figures, which the other physics keep too.
pub fn scale_params(p: &mut Mtm2TruckParams, s: f64) {
    if !scales(s) {
        return;
    }
    let point = |v: &mut [f64; 3]| *v = v.map(|x| x * s);
    p.hubs.iter_mut().for_each(point);
    p.draw_hubs.iter_mut().for_each(point);
    p.scrape_points.iter_mut().for_each(point);
    point(&mut p.cg_offset);
    p.front_axle_z *= s;
    p.rear_axle_z *= s;
    p.inertia = p.inertia.map(|x| x * (s * s));
    p.tire_radius_ft *= s;
    p.tire_width_ft *= s;
    p.sag_ft *= s;
    // The model's own where the truck has none (OpenPhotex dynamics.rs): 2 ft of travel, a 5 ft spring arm.
    p.bump_travel_ft = Some(p.bump_travel_ft.unwrap_or([2.0; 2]).map(|x| x * s));
    p.spring_arm_ft = Some(p.spring_arm_ft.unwrap_or(5.0) * s);
    p.spring = p.spring.map(|x| x * (1.0 / s));
    p.damper = p.damper.map(|x| x * (1.0 / s.sqrt()));
    p.transfer_ratio *= s;
}

/// An Evolution vehicle's: its final drive too.
pub fn scale_evo(p: &mut EvoTruckParams, s: f64) {
    if scales(s) {
        scale_params(&mut p.base, s);
        p.evo.spec.final_drive *= s;
    }
}

/// A CPR car's: its gears, its wheel rates and its setup's four-way dampers, which the model reads in place of `damper`.
pub fn scale_cpr(p: &mut CprTruckParams, s: f64) {
    if !scales(s) {
        return;
    }
    scale_params(&mut p.base, s);
    p.cpr.wheel_rate = p.cpr.wheel_rate.map(|x| x * (1.0 / s));
    p.cpr.gears.iter_mut().for_each(|g| *g *= s);
    let setup = &mut p.cpr.spec.setup;
    for d in [&mut setup.damping_slow_bump, &mut setup.damping_fast_bump, &mut setup.damping_slow_rebound, &mut setup.damping_fast_rebound] {
        *d = d.map(|x| x * (1.0 / s.sqrt()));
    }
}

/// The hull points checkpoints judge a truck at `s` times its size by: the full-size truck's, standing in the same place
/// (`fullHull`). Tracks' gates are laid for that hull, and some start 6 ft up (Sidewinder Canyon's), over a tiny truck.
/// The last four points, the tires' contacts, are left alone.
pub fn full_hull(points: &[f64; 48], p: &Mtm2TruckParams, s: f64) -> [f64; 48] {
    let mut out = *points;
    if scales(s) {
        // How far the origin stands over the ground, at this size; the full-size truck's stands 1/s as high.
        let stand = p.tire_radius_ft - p.hubs.iter().map(|h| h[1]).fold(f64::INFINITY, f64::min);
        for v in out[..36].chunks_exact_mut(3) {
            (v[0], v[1], v[2]) = (v[0] / s, v[1] / s + stand * (1.0 / s - 1.0), v[2] / s);
        }
    }
    out
}

/// A destructible truck's part (its box and its pivot, body feet) at `s` times the size (`scaleParts`).
pub fn scale_part(p: &mut omc_rules::truck_parts::PartSpec, s: f64) {
    for v in [&mut p.min, &mut p.max, &mut p.pivot] {
        *v = v.map(|x| x * s);
    }
}

#[cfg(test)]
mod tests {
    // tests/tiny.test.mjs
    use super::*;
    use openphotex_sim::mtm2::{create_truck_params, Mtm2TruckGeometry, Mtm2TruckSetup};

    #[test]
    fn a_scaled_truck_keeps_its_weight_its_push_and_its_road_speed_for_an_engine_speed() {
        let full = create_truck_params(&Mtm2TruckGeometry::default(), &Mtm2TruckSetup::default());
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6 * b.abs().max(1.0), "{a} against {b}");
        let mut p = full.clone();
        scale_params(&mut p, 1.0);
        assert_eq!(p, full);
        scale_params(&mut p, 0.25);
        assert_eq!(p.mass_slug, full.mass_slug);
        near(p.hubs[0][0], full.hubs[0][0] / 4.0);
        near(p.transfer_ratio / p.tire_radius_ft, full.transfer_ratio / full.tire_radius_ft);
        near(p.spring[0] * p.sag_ft, full.spring[0] * full.sag_ft);
        near(p.damper[0] / p.spring[0].sqrt(), full.damper[0] / full.spring[0].sqrt());
        near(p.inertia[1], full.inertia[1] / 16.0);
        // A roof point 4 ft over the full truck's origin is as high over the ground for a checkpoint at either size.
        let mut points = [0.0; 48];
        (points[1], points[37]) = (1.0, 7.0);
        let stands = |p: &Mtm2TruckParams| p.tire_radius_ft - p.hubs[0][1];
        let judged = full_hull(&points, &p, 0.25);
        near(judged[1] + stands(&p), 4.0 + stands(&full));
        assert_eq!(judged[37], 7.0);
        assert_eq!(full_hull(&points, &full, 1.0), points);
    }
}
