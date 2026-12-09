//! The ruts under PBR material layers: OpenMetalCrush's own desktop graphics addition, with no OpenMTM2 counterpart
//! (docs/PBR_MATERIALS.md, "Ruts in soft ground"). It extends the PBR layers, which are off by default; with them off
//! the ruts are OpenMTM2's (render/tire-tracks.js, ported by `particles` `RUT` and omc-render `tire_tracks`).
//!
//! With PBR on, a tire's rut in soft ground is the ground pressed down: a shallow trench with a small berm either side
//! and the tread pressed in its floor, lit by the ground's own PBR light, in place of OpenMTM2's ribbon that darkens
//! the ground; of the ribbon only the tread's lugs are left, drawn at the picture's own size, which a map cannot hold.
//! Soft ground is where the game lays a dust or a mud rut (`TrackKind::Dust`, `TrackKind::Mud`), so which
//! ground keeps a track stays the game's rule (`tire_effects::keeps_tread`, and in Rain dirt and gravel are mud). Snow
//! keeps its ploughed snow; ice, rubber and a rut on a bridge's deck stay ribbons.
//!
//! The ruts are drawn into one map about the eye, of the same reach as the ploughed snow's and drawn again by the same
//! schedule (`ploughed_snow::PloughMapClock`), which the ground reads; beyond it each rut is a ribbon again, the two
//! blended over the map's last `PLOUGH_MAP.edge`. Here: how deep a tire presses (`soft_trench`), the shape across a rut
//! (`soft_profile`), how much the ground darkens it (`soft_dark`) and the ribbon's lugs over that, so the two darken as
//! the ribbon did (`ribbon_dark`, `lug_dark`), how the map keeps it (`SOFT_MAP`), how the ground takes it
//! (`SOFT_LOOK`), and the light of ploughed snow under PBR (`SNOW_PBR`). The
//! drawing is omc-render `tire_tracks` (tracks.wgsl `vs_soft`, `fs_soft`) and ground.wgsl.

use crate::particles::{smoothstep, TrackKind, PLOUGH_MAP, RUT};

/// How a tire presses soft ground (`SOFT_RUT`), at a press of 1 (a tire rolling; up to `1 + RUT.slide_deeper` as it
/// slides or spins, and less as it runs into a puddle: race_effects' `press`):
/// - `dust_ft`: the trench in dry ground, feet. A stock truck weighs some five tons on four tires of about 66 by 43
///   inches at low pressure: on dry dirt it packs the ground down some half an inch.
/// - `mud_ft`: in mud (dirt and gravel in Rain) it sinks a good deal deeper, some three inches.
/// - `dust_berm`, `mud_berm`: the berm either side, against the trench's depth. Dry ground is mostly packed down, with
///   little pushed aside; mud is squeezed out from under the tire and stands up beside it.
/// - `shoulder`: the tire's rounded shoulder, across which the wall rises from the floor to the rim, as a share of the
///   rut's width (0.4 ft on a stock track, the ploughed snow's `PLOUGH_MAP.shoulder_ft`).
/// - `berm_reach`: how far out a berm reaches past the rim, as a share of the rut's width; `berm_peak` how far out
///   along that it stands highest.
///
/// The tread's lugs are not in this shape: the ribbon still draws them, crisp (`lug_dark`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoftRutRule {
    pub dust_ft: f64,
    pub mud_ft: f64,
    pub dust_berm: f64,
    pub mud_berm: f64,
    pub shoulder: f64,
    pub berm_reach: f64,
    pub berm_peak: f64,
}
pub const SOFT_RUT: SoftRutRule = SoftRutRule { dust_ft: 0.05, mud_ft: 0.25, dust_berm: 0.25, mud_berm: 0.4, shoulder: 0.15, berm_reach: 0.25, berm_peak: 0.3 };

/// The hardest a tire presses: a full slide on soft ground (race_effects' `press`).
pub const PRESS_MOST: f64 = 1.0 + RUT.slide_deeper;

/// Each of the six points across a soft rut, along its texture (`ACROSS_U` off snow, with its outer points out at the
/// berms' feet): the left berm's foot twice, the rut's left edge, its right edge, the right berm's foot twice.
pub const SOFT_ACROSS_U: [f64; 6] = [-SOFT_RUT.berm_reach, -SOFT_RUT.berm_reach, 0.0, 1.0, 1.0 + SOFT_RUT.berm_reach, 1.0 + SOFT_RUT.berm_reach];

/// Whether a rut of `kind` is soft ground's, drawn as the ground pressed down under PBR.
pub fn is_soft(kind: TrackKind) -> bool {
    matches!(kind, TrackKind::Dust | TrackKind::Mud)
}

/// What a tire pressing `press` hard leaves in soft ground of `kind`: how deep its trench is and how high its berms
/// stand, feet; none for a rut that is not soft ground's.
pub fn soft_trench(kind: TrackKind, press: f64) -> Option<(f64, f64)> {
    let p = press.clamp(0.0, PRESS_MOST);
    let (depth, berm) = match kind {
        TrackKind::Dust => (SOFT_RUT.dust_ft, SOFT_RUT.dust_berm),
        TrackKind::Mud => (SOFT_RUT.mud_ft, SOFT_RUT.mud_berm),
        _ => return None,
    };
    Some((depth * p, depth * p * berm))
}

/// The shape across a soft rut at `u` along its texture (0 its left edge, 1 its right; the berms outside), a trench
/// `depth_ft` deep with berms `berm_ft` high: how far under the ground about it the floor or the wall is, and how high a
/// berm stands, feet. The surface is the berm less the cut.
pub fn soft_profile(u: f64, depth_ft: f64, berm_ft: f64) -> (f64, f64) {
    let edge = u.min(1.0 - u);
    if edge >= 0.0 {
        (depth_ft * smoothstep(0.0, SOFT_RUT.shoulder, edge), 0.0)
    } else {
        let t = -edge / SOFT_RUT.berm_reach;
        (0.0, berm_ft * smoothstep(0.0, SOFT_RUT.berm_peak, t) * smoothstep(1.0, SOFT_RUT.berm_peak, t))
    }
}

/// How much a soft rut of `kind`'s ribbon darkens the ground at `u` across it, the tread `lug` there (1 where a lug
/// pressed), pressed `press` hard (tracks.wgsl `fs_main`, tire-tracks.js `ALBEDO`): its floor by `RUT.earth` (mud:
/// `RUT.mud`) between the lugs and under them, the foot of each wall by `RUT.wall` more, all of it by how hard it was
/// pressed, at most 0.9. Nothing outside the rut's own width, where no ribbon is drawn.
pub fn ribbon_dark(kind: TrackKind, u: f64, lug: f64, press: f64) -> f64 {
    if !(0.0..=1.0).contains(&u) {
        return 0.0;
    }
    let shares = if kind == TrackKind::Mud { RUT.mud } else { RUT.earth };
    let floor_in = smoothstep(0.02, 0.2, u) * smoothstep(0.98, 0.8, u);
    let walls = (-((u - 0.12) / 0.08).powi(2)).exp() + (-((u - 0.88) / 0.08).powi(2)).exp();
    ((floor_in * (shares[0] + (shares[1] - shares[0]) * lug) + RUT.wall * walls) * press.max(0.0)).min(0.9)
}

/// How much the ground darkens a soft rut at `u` across it, pressed `press` hard, from the map: its ribbon's darkening
/// with no lug pressed, the floor between the lugs and the foot of each wall. The lugs are the ribbon's (`lug_dark`).
pub fn soft_dark(kind: TrackKind, u: f64, press: f64) -> f64 {
    ribbon_dark(kind, u, 0.0, press)
}

/// What the ribbon darkens still, inside the map, over the ground that has darkened the rut by `ground` (its
/// `soft_dark`, by how much of the rut the map gives the ground): the rest of `ribbon` (its `ribbon_dark`), so the two
/// together darken as the ribbon alone did, the light the ground leaves times the light the ribbon leaves. That is the
/// lugs' own darkening, drawn at the picture's own size; where the map gives the ground nothing it is the whole ribbon.
pub fn lug_dark(ribbon: f64, ground: f64) -> f64 {
    ((ribbon - ground) / (1.0 - ground)).max(0.0)
}

/// The soft ground's map (`SOFT_MAP`): `PLOUGH_MAP.side` points a side, `PLOUGH_MAP.texel_ft` apart, about the eye, as
/// the ploughed snow's; four bytes a point (16 MiB), each number the larger of what is there and what is drawn but the
/// last, which is multiplied: red, how far under the ground about it a trench lies, as the root of its share of
/// `cut_ft` (more steps where a rut is shallow, as dry ground's are); green, a berm's height as its share of `berm_ft`;
/// blue, how much of it is a mud rut's trench; alpha, how much of the ground's light the ruts leave (one less their
/// darkening, which ruts that cross darken twice over, as their ribbons do).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoftMapRule {
    pub side: u32,
    pub texel_ft: f64,
    pub cut_ft: f64,
    pub berm_ft: f64,
}
pub const SOFT_MAP: SoftMapRule = SoftMapRule { side: PLOUGH_MAP.side, texel_ft: PLOUGH_MAP.texel_ft, cut_ft: 0.6, berm_ft: 0.25 };
/// The map's bytes on the card.
pub const SOFT_MAP_BYTES: u64 = SOFT_MAP.side as u64 * SOFT_MAP.side as u64 * 4;

/// A trench's depth, feet, as the map keeps it (0 to 1).
pub fn encode_cut(depth_ft: f64) -> f64 {
    (depth_ft / SOFT_MAP.cut_ft).clamp(0.0, 1.0).sqrt()
}
/// The depth, feet, the map's red stands for.
pub fn decode_cut(r: f64) -> f64 {
    r * r * SOFT_MAP.cut_ft
}
/// A berm's height, feet, as the map keeps it (0 to 1).
pub fn encode_berm(berm_ft: f64) -> f64 {
    (berm_ft / SOFT_MAP.berm_ft).clamp(0.0, 1.0)
}

/// How the ground takes the soft ground's map (`SOFT_LOOK`):
/// - `relief_ft`: its slopes tip the ground's light fully near the eye, fading out between these distances, feet, as a
///   terrain map's relief does (and the stock relief: docs/PBR_MATERIALS.md, "Terrain maps").
/// - `ao_per_ft`: a trench's floor sees less of the sky, this much less for each foot down.
/// - `smoother`: pressed ground is smoother: its roughness this share less, fully where the rut darkens it by
///   `pressed_dark` or more (a floor's least darkening, `RUT.earth[0]`).
/// - `mud_wet`: a mud rut's trench is this wet, at the least.
/// - `pool_ramp`: in the rain a trench holds the water deeper by its depth, and a berm shallower by its height, where the
///   puddle map knows the ground (ground.wgsl `pool_lifted`). At the map's floor it knows only that the ground lies over
///   any puddle's face, some quarter of a foot or more, and there a rut holds no water; over the map's lowest `pool_ramp`
///   (of its whole range, 0.50197 ft) it comes to hold as deep as it is. So the ruts hold water first by the puddles,
///   before the ground about them, and a mud rut does not flood across open ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoftLookRule {
    pub relief_ft: [f64; 2],
    pub ao_per_ft: f64,
    pub smoother: f64,
    pub pressed_dark: f64,
    pub mud_wet: f64,
    pub pool_ramp: f64,
}
pub const SOFT_LOOK: SoftLookRule = SoftLookRule { relief_ft: [45.0, 260.0], ao_per_ft: 0.4, smoother: 0.15, pressed_dark: RUT.earth[0], mud_wet: 0.6, pool_ramp: 0.06 };

/// Ploughed snow under PBR is lit as the ground lights the snow that covers it (`SNOW_PBR`; ground.wgsl's PBR path: the
/// snow's roughness, metal and clear coat in place of the tile's, the ground's clear coat roughness), its reflectance
/// the snow surface's (`materials::SurfacePreset::Snow`, `0.16 r^2`), its own occlusion none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnowPbrRule {
    pub roughness: f64,
    pub clearcoat: f64,
    pub clearcoat_roughness: f64,
    pub reflectance: f64,
}
pub const SNOW_PBR: SnowPbrRule = SnowPbrRule { roughness: 0.70, clearcoat: 0.16, clearcoat_roughness: 0.12, reflectance: 0.52 };

impl SnowPbrRule {
    /// Its dielectric F0.
    pub fn f0(&self) -> f64 {
        0.16 * self.reflectance * self.reflectance
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_ground_packs_down_a_few_hundredths_of_a_foot_and_mud_takes_the_tire_deeper() {
        let (dust, dust_berm) = soft_trench(TrackKind::Dust, 1.0).unwrap();
        let (mud, mud_berm) = soft_trench(TrackKind::Mud, 1.0).unwrap();
        assert!((0.02..=0.08).contains(&dust), "{dust}");
        assert!(mud >= 4.0 * dust && (0.15..=0.5).contains(&mud), "{mud}");
        // Mud is squeezed up beside the tire: higher berms, and higher against the trench too.
        assert!(mud_berm > 5.0 * dust_berm && mud_berm / mud > dust_berm / dust);
        // A sliding tire digs half again deeper, and no deeper; one running into a puddle presses less.
        assert!((soft_trench(TrackKind::Dust, PRESS_MOST).unwrap().0 - 1.5 * dust).abs() < 1e-12);
        assert_eq!(soft_trench(TrackKind::Mud, 9.0), soft_trench(TrackKind::Mud, PRESS_MOST));
        assert!(soft_trench(TrackKind::Mud, 0.4).unwrap().0 < mud);
        assert_eq!(soft_trench(TrackKind::Mud, -1.0), Some((0.0, 0.0)));
        // Only soft ground: snow is ploughed, ice scuffed and rubber laid as OpenMTM2 draws them.
        for k in [TrackKind::Snow, TrackKind::Ice, TrackKind::Rubber] {
            assert!(!is_soft(k) && soft_trench(k, 1.0).is_none());
        }
        assert!(is_soft(TrackKind::Dust) && is_soft(TrackKind::Mud));
    }

    #[test]
    fn across_a_rut_its_floor_its_walls_and_a_berm_either_side() {
        let (d, b) = soft_trench(TrackKind::Mud, 1.0).unwrap();
        // The floor in the middle, the trench's full depth (the lugs are the ribbon's).
        assert!((soft_profile(0.5, d, b).0 - d).abs() < 1e-12);
        // The wall rises over the shoulder to nothing at the rim, either side, and the berm starts there from nothing.
        assert!((soft_profile(SOFT_RUT.shoulder, d, b).0 - d).abs() < 1e-12);
        assert!(soft_profile(SOFT_RUT.shoulder / 2.0, d, b).0 < d);
        assert_eq!(soft_profile(0.0, d, b), (0.0, 0.0));
        assert_eq!(soft_profile(1.0, d, b), (0.0, 0.0));
        assert!(soft_profile(-1e-6, d, b).1 < 1e-6);
        // The berm stands highest a little way out and is gone at its reach, on either side alike.
        let peak = -SOFT_RUT.berm_peak * SOFT_RUT.berm_reach;
        assert!((soft_profile(peak, d, b).1 - b).abs() < 1e-12);
        assert!((soft_profile(1.0 - peak, d, b).1 - b).abs() < 1e-12);
        assert_eq!(soft_profile(-SOFT_RUT.berm_reach, d, b), (0.0, 0.0));
        assert_eq!(soft_profile(SOFT_ACROSS_U[5], d, b), (0.0, 0.0));
        // The points across: the berms' feet outside the rut, its edges at 0 and 1.
        assert!(SOFT_ACROSS_U.windows(2).all(|w| w[0] <= w[1]) && SOFT_ACROSS_U[2] == 0.0 && SOFT_ACROSS_U[3] == 1.0);
        // On a stock track the shoulder is the ploughed snow's.
        assert!((SOFT_RUT.shoulder * crate::particles::TRACK_WIDTH_FT - PLOUGH_MAP.shoulder_ft).abs() < 0.01);
    }

    #[test]
    fn a_rut_darkens_the_ground_as_its_ribbon_does() {
        // The ribbon: the floor between the lugs and under them, by its own shares.
        assert!((ribbon_dark(TrackKind::Dust, 0.5, 0.0, 1.0) - RUT.earth[0]).abs() < 1e-9);
        assert!((ribbon_dark(TrackKind::Dust, 0.5, 1.0, 1.0) - RUT.earth[1]).abs() < 1e-9);
        assert!((ribbon_dark(TrackKind::Mud, 0.5, 1.0, 1.0) - RUT.mud[1]).abs() < 1e-9);
        // A sliding tire digs half again darker; the foot of each wall darker yet; at most nine tenths.
        assert!((ribbon_dark(TrackKind::Dust, 0.5, 0.0, PRESS_MOST) - RUT.earth[0] * PRESS_MOST).abs() < 1e-9);
        assert!(ribbon_dark(TrackKind::Dust, 0.12, 0.0, 1.0) > ribbon_dark(TrackKind::Dust, 0.5, 0.0, 1.0));
        assert_eq!(ribbon_dark(TrackKind::Mud, 0.12, 1.0, 9.0), 0.9);
        // Not on the berms, where no ribbon lies.
        assert_eq!(ribbon_dark(TrackKind::Mud, -0.01, 1.0, 1.0), 0.0);
        assert_eq!(ribbon_dark(TrackKind::Mud, 1.01, 1.0, 1.0), 0.0);
        // The ground from the map: the floor between the lugs, and the walls; no lugs.
        assert!((soft_dark(TrackKind::Mud, 0.5, 1.0) - RUT.mud[0]).abs() < 1e-9);
        assert!(soft_dark(TrackKind::Dust, 0.12, 1.0) > soft_dark(TrackKind::Dust, 0.5, 1.0));
        // The ribbon over it draws the rest: the two together leave the light the ribbon alone left, wherever across,
        // whatever the lug, however hard pressed, and however much of the rut the map gives the ground.
        for kind in [TrackKind::Dust, TrackKind::Mud] {
            for u in [0.03, 0.12, 0.3, 0.5, 0.9] {
                for lug in [0.0, 0.4, 1.0] {
                    for press in [0.3, 1.0, PRESS_MOST, 4.0] {
                        let ribbon = ribbon_dark(kind, u, lug, press);
                        for given in [0.0, 0.5, 1.0] {
                            let ground = soft_dark(kind, u, press) * given;
                            let rest = lug_dark(ribbon, ground);
                            assert!((0.0..=ribbon + 1e-12).contains(&rest));
                            assert!(((1.0 - ground) * (1.0 - rest) - (1.0 - ribbon)).abs() < 1e-12, "{kind:?} {u} {lug} {press} {given}");
                        }
                    }
                }
            }
        }
        // Off the map the ribbon is whole; on it, between the lugs, it draws nothing, and under a lug only the lug's share.
        assert_eq!(lug_dark(0.3, 0.0), 0.3);
        assert!(lug_dark(ribbon_dark(TrackKind::Dust, 0.5, 0.0, 1.0), soft_dark(TrackKind::Dust, 0.5, 1.0)) < 1e-12);
        let under = lug_dark(RUT.earth[1], RUT.earth[0]);
        assert!((under - (RUT.earth[1] - RUT.earth[0]) / (1.0 - RUT.earth[0])).abs() < 1e-12);
    }

    #[test]
    fn the_map_is_the_ploughed_snows_reach_in_16_mib() {
        assert_eq!((SOFT_MAP.side, SOFT_MAP.texel_ft), (PLOUGH_MAP.side, PLOUGH_MAP.texel_ft));
        assert_eq!(SOFT_MAP_BYTES, 16 * 1024 * 1024);
        // The deepest trench and the highest berm fit in it.
        let (d, b) = soft_trench(TrackKind::Mud, PRESS_MOST).unwrap();
        assert!(d < SOFT_MAP.cut_ft && b < SOFT_MAP.berm_ft);
        // Kept in order, so the deepest and the highest are kept; back again to within a byte's step.
        let depths = [0.0, 0.01, 0.05, 0.075, 0.25, 0.375, 0.6];
        assert!(depths.windows(2).all(|w| encode_cut(w[0]) < encode_cut(w[1])));
        for depth in depths {
            let byte = (encode_cut(depth) * 255.0).round() / 255.0;
            assert!((decode_cut(byte) - depth).abs() < 0.003, "{depth}");
        }
        // A dry rut's floor lies some seventy of red's steps down.
        let (dust, _) = soft_trench(TrackKind::Dust, 1.0).unwrap();
        assert!(encode_cut(dust) * 255.0 > 70.0);
        assert_eq!(encode_berm(1.0), 1.0);
    }

    #[test]
    fn the_ground_takes_the_relief_as_a_terrain_maps_and_ploughed_snow_its_light_as_the_snows() {
        assert_eq!(SOFT_LOOK.relief_ft, [45.0, 260.0]);
        // Nearly gone where the map gives way to the ribbons.
        let edge_ft = PLOUGH_MAP.side as f64 * PLOUGH_MAP.texel_ft / 2.0 * (1.0 - PLOUGH_MAP.edge);
        assert!(1.0 - smoothstep(SOFT_LOOK.relief_ft[0], SOFT_LOOK.relief_ft[1], edge_ft) < 0.05);
        // A deep mud rut's floor sees a tenth less of the sky; a dry one's next to nothing.
        assert!((SOFT_LOOK.ao_per_ft * SOFT_RUT.mud_ft - 0.1).abs() < 1e-12);
        assert!(SOFT_LOOK.ao_per_ft * SOFT_RUT.dust_ft < 0.03);
        assert_eq!(SOFT_LOOK.pressed_dark, RUT.earth[0]);
        assert!((SNOW_PBR.f0() - 0.0433).abs() < 1e-4);
    }
}
