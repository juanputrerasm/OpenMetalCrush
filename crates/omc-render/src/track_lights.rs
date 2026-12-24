//! Community Patch 3's track lights drawn, ported from OpenMTM2 `src/render/track-lights.js` (`createTrackLights`): what
//! a frame shows (`omc_rules::track_lights::lights_frame`) turned into the lamps' pass's triangles and the view's spot
//! lights. A glow is a square in the box's own XY plane at the lamp head (`PlaneGeometry(2 glowRad)`, both sides drawn),
//! its soft round texture worked out in the shader (glow.wgsl `kind` 5: track-lights.js `glowTexture`'s `(1 - r)^2`) in
//! the light's colour at its opacity, added to the view; a cone is the beam's skin with a white map in the light's colour
//! (light-beam.js `beamGeometry`, `beamMaterial(null, ...)`, glow.wgsl `kind` 4) or, with "Truck lamps", light in the
//! air (`shaftGeometry`, `shaftMaterial`, `aimShaft` at the frame's eye), with ray-traced lamp shadows its lamp's light
//! in the air (an OpenMetalCrush desktop addition, docs/RAY_TRACING.md: glow.rs `lamp_shaft`). The pools are the nearest
//! `POOL_LIGHTS` spot lights, summed with the trucks' pools where the race's pipelines have `POOLS`. Nothing here is
//! made for a track without lights: they go into the lamps' pass the trucks' lamps already use.

use crate::glow::{GlowRun, GlowVertex, ShaftVertex};
use crate::renderer::PoolLight;
use crate::scene::Beam;
use glam::{Mat4, Vec3};
use omc_rules::track_lights::{LightsFrame, HEADLIGHT_POOL, POOL_PENUMBRA, SHAFT_INTENSITY};

/// Game feet and axes into the scene's (z mirrored).
fn scene(v: [f64; 3]) -> Vec3 {
    Vec3::new(v[0] as f32, v[1] as f32, -v[2] as f32)
}

/// A colour (0 to 2 a channel, ten bits each) packed into a glow vertex's `layer` for a tinted cone (glow.wgsl `kind` 4).
pub(crate) fn pack_tint(c: [f64; 3]) -> u32 {
    let q = |v: f64| ((v.clamp(0.0, 2.0) / 2.0) * 1023.0).round() as u32;
    q(c[0]) | (q(c[1]) << 10) | (q(c[2]) << 20)
}

/// The frame's cones (skins, or shafts aimed at `eye`, scene) and glows, after the trucks' beams: cones first
/// (`renderOrder` 1), then the glows (`renderOrder` 2), all one run of array 0. `traced`: with ray-traced lamp shadows,
/// a shaft is its lamp's light in the air, as strong as its pool where its cone is 0.6 along (glow.rs `lamp_strength`).
pub(crate) fn append(frame: &LightsFrame, eye: Vec3, traced: bool, runs: &mut Vec<GlowRun>, verts: &mut Vec<GlowVertex>, shafts: &mut Vec<ShaftVertex>) {
    let mut out: Vec<GlowVertex> = Vec::new();
    for c in &frame.cones {
        let beam = Beam { length: c.length as f32, base: c.base as f32, rim: c.rim as f32, fuzz: None };
        let (at, dir) = (scene(c.head), scene(c.dir));
        if c.shaft && traced {
            let strength = (c.intensity / SHAFT_INTENSITY) as f32 * crate::glow::lamp_strength(&beam, HEADLIGHT_POOL as f32, 1.0);
            let light = [c.color[0] as f32 * strength, c.color[1] as f32 * strength, c.color[2] as f32 * strength];
            shafts.extend(crate::glow::lamp_shaft(&Mat4::IDENTITY, at, dir, &beam, eye, light));
            continue;
        }
        if c.shaft {
            let tint = [(c.color[0] * c.intensity) as f32, (c.color[1] * c.intensity) as f32, (c.color[2] * c.intensity) as f32];
            shafts.extend(crate::glow::shaft(&Mat4::IDENTITY, at, dir, &beam, eye, tint));
            continue;
        }
        let tint = pack_tint(c.color);
        out.extend(crate::glow::beam_cone(&Mat4::IDENTITY, at, dir, &beam, c.intensity as f32).into_iter().map(|v| GlowVertex { kind: 4, layer: tint, ..v }));
    }
    for g in &frame.glows {
        let (centre, x, y, half) = (scene(g.centre), scene(g.x), scene(g.y), g.half as f32);
        let tone = [g.color[0] as f32, g.color[1] as f32, g.color[2] as f32];
        let corner = |sx: f32, sy: f32| GlowVertex { pos: (centre + x * (sx * half) + y * (sy * half)).to_array(), uv: [(sx + 1.0) / 2.0, (sy + 1.0) / 2.0], along: 0.0, strength: g.opacity as f32, layer: 0, kind: 5, normal: tone };
        let (a, b, c, d) = (corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0));
        out.extend([a, b, c, a, c, d]);
    }
    if !out.is_empty() {
        crate::glow::push_run(runs, verts, 0, &out);
    }
}

/// The frame's pools as the view's spot lights (three.js `SpotLight(.., decay 0)`, penumbra 0.6).
pub(crate) fn pools(frame: &LightsFrame) -> impl Iterator<Item = PoolLight> + '_ {
    frame.pools.iter().map(|p| PoolLight {
        vehicle: false,
        roof_only: false,
        cabin_blocked: false,
        beacon_up: [0.0; 3],
        position: scene(p.position).to_array(),
        target: scene(p.target).to_array(),
        angle: p.angle as f32,
        penumbra: POOL_PENUMBRA as f32,
        distance: p.distance as f32,
        decay: 0.0,
        intensity: p.intensity as f32,
        colour: [p.color[0] as f32, p.color[1] as f32, p.color[2] as f32],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::track_lights::{ConeDraw, GlowDraw, PoolSpot};

    #[test]
    fn a_glow_is_a_square_in_the_boxs_plane_and_a_cone_a_tinted_skin_or_a_shaft() {
        let glow = GlowDraw { centre: [0.0, 20.0, 0.0], x: [1.0, 0.0, 0.0], y: [0.0, 1.0, 0.0], half: 6.0, color: [1.0, 0.5, 0.25], opacity: 0.7 };
        let cone = ConeDraw { head: [0.0, 20.0, 0.0], dir: [0.0, 0.0, 1.0], length: 125.0, base: 1.75, rim: 10.0, color: [1.0, 0.5, 0.25], intensity: omc_rules::track_lights::BEAM_INTENSITY, shaft: false };
        let frame = LightsFrame { glows: vec![glow], cones: vec![cone], pools: vec![PoolSpot { position: [0.0, 20.0, 0.0], target: [0.0, 0.0, 10.0], angle: 0.5, distance: 90.0, intensity: 2.4, color: [1.0; 3] }] };
        let (mut runs, mut verts, mut shafts) = (Vec::new(), Vec::new(), Vec::new());
        append(&frame, Vec3::ZERO, false, &mut runs, &mut verts, &mut shafts);
        assert_eq!(runs.len(), 1);
        assert_eq!(verts.len(), 24 * 6 + 6);
        assert!(shafts.is_empty());
        assert!(verts[..144].iter().all(|v| v.kind == 4 && v.layer == pack_tint([1.0, 0.5, 0.25])));
        // The cone runs along the game's +z, the scene's -z.
        assert!(verts[..144].iter().filter(|v| v.along == 1.0).all(|v| (v.pos[2] + 125.0).abs() < 1e-3));
        let g = &verts[144..];
        assert!(g.iter().all(|v| v.kind == 5 && v.strength == 0.7 && v.normal == [1.0, 0.5, 0.25]));
        assert_eq!(g[0].pos, [-6.0, 14.0, 0.0]);
        let shaft = LightsFrame { cones: vec![ConeDraw { intensity: omc_rules::track_lights::SHAFT_INTENSITY, shaft: true, ..cone }], ..Default::default() };
        let (mut runs, mut verts, mut shafts) = (Vec::new(), Vec::new(), Vec::new());
        append(&shaft, Vec3::ZERO, false, &mut runs, &mut verts, &mut shafts);
        assert!(runs.is_empty() && verts.is_empty() && shafts.len() == 24 * 12);
        // Traced, its lamp's light: half again its cone's length.
        let mut traced = Vec::new();
        append(&shaft, Vec3::ZERO, true, &mut runs, &mut verts, &mut traced);
        assert_eq!(traced.len(), 24 * 12);
        assert!((traced[0].shape[0] - 1.5 * shafts[0].shape[0]).abs() < 1e-3);
        let p: Vec<PoolLight> = pools(&frame).collect();
        assert_eq!(p[0].target, [0.0, 0.0, -10.0]);
        assert_eq!(p[0].penumbra, 0.6);
        assert_eq!(pack_tint([2.0, 0.0, 1.0]), 1023 | (512 << 20));
    }
}
