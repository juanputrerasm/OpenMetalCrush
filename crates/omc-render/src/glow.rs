//! The trucks' lamps, ported from OpenMTM2 `src/render/truck-object.js` (`createLamps`'s and `createRichLamps`'s beams,
//! `lensTexture`) and `src/render/light-beam.js` (`beamGeometry`, `beamMaterial`, and with "Truck lamps" `shaftGeometry`,
//! `shaftMaterial`, `aimShaft`): the frame's lenses and beams as world-space triangles, drawn by `shaders/glow.wgsl`
//! added to the picture. Which lamp is lit, how bright and where it aims are the app's (`omc_rules::truck_lights`); this
//! only draws them. To keep asymmetric lamp art aligned as the truck rolls, each view projects the body's up axis
//! onto the lens and mirrors right-side art. The lens keeps the same profile when ray-traced lamp shadows change.
//! Beams keep their own world-space geometry.

use crate::scene::Beam;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};

/// The cone's sides, and how its fuzz repeats: twice around, once every 12 ft along (at least once).
const BEAM_SIDES: usize = 24;
const BEAM_TEXTURE_FEET: f32 = 12.0;
const BEAM_TEXTURE_AROUND: f32 = 2.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, PartialEq)]
pub(crate) struct GlowVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub along: f32,
    pub strength: f32,
    pub layer: u32,
    pub kind: u32,
    pub normal: [f32; 3],
}

/// A run of the frame's glow vertices drawn with one texture array.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GlowRun {
    pub array: usize,
    pub first: u32,
    pub count: u32,
}

/// Appends `verts` as a run of `array`, joined to the last run when it is the same array.
pub(crate) fn push_run(runs: &mut Vec<GlowRun>, out: &mut Vec<GlowVertex>, array: usize, verts: &[GlowVertex]) {
    let first = out.len() as u32;
    out.extend_from_slice(verts);
    match runs.last_mut() {
        Some(r) if r.array == array && r.first + r.count == first => r.count += verts.len() as u32,
        _ => runs.push(GlowRun { array, first, count: verts.len() as u32 }),
    }
}

/// Shader tags are shared with the beam and track-light passes in glow.wgsl.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum LensKind {
    Base,
    Soft([f32; 3]),
    Toned([f32; 3]),
    Beacon([f32; 3]),
}

/// A lens quad `half * 2` across in its own plane (`right`, `up` its axes in the scene) at `centre`, its bitmap at
/// `strength` (the base look's opacity, "Truck lamps"' glow). Its bitmap's first row is at the top of the quad, so a
/// rolled lamp stays upright relative to the truck (v = 0 is a texture's first row in WebGPU).
#[allow(clippy::too_many_arguments)]
pub(crate) fn lens_quad(centre: Vec3, half: f32, right: Vec3, up: Vec3, strength: f32, layer: u32, kind: LensKind) -> [GlowVertex; 6] {
    let (kind, tone) = match kind {
        LensKind::Base => (0, [0.0, 1.0, 0.0]),
        LensKind::Soft(tone) => (2, tone),
        LensKind::Toned(tone) => (7, tone),
        LensKind::Beacon(tone) => (8, tone),
    };
    let corner = |sx: f32, sy: f32, uv: [f32; 2]| GlowVertex {
        pos: (centre + right * (sx * half) + up * (sy * half)).to_array(),
        uv,
        along: 0.0,
        strength,
        layer,
        kind,
        normal: tone,
    };
    let (a, b, c, d) = (corner(-1.0, -1.0, [0.0, 1.0]), corner(1.0, -1.0, [1.0, 1.0]), corner(1.0, 1.0, [1.0, 0.0]), corner(-1.0, 1.0, [0.0, 0.0]));
    [a, b, c, a, c, d]
}

/// Draw the lens once per view. TRK anchors are body-local. Only optical light
/// faces the observer, and the offset along the sightline preserves its projection.
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_vehicle_lens(
    runs: &mut Vec<GlowRun>, verts: &mut Vec<GlowVertex>, body: &Mat4, at: Vec3, aim: Vec3,
    eye: Vec3, right: Vec3, up: Vec3, lamp: &crate::scene::TruckLamp,
    strength: f32, tone: [f32; 3], beacon: Option<bool>, mirror: bool, rich: bool,
) {
    let world = body.transform_point3(at);
    let delta = eye - world;
    let distance = delta.length();
    // The model stores full-size radii. View axes are unit vectors, so carry the body's uniform scale explicitly.
    let radius = lamp.radius * body.x_axis.truncate().length();
    if distance <= 1e-5 || strength <= 0.0 || radius <= 0.0 { return; }
    let toward = delta / distance;
    let mut axes = (right, up);
    let mut sweep = Vec3::ZERO;
    let mut texture = None;
    let (kind, glow, size, clearance) = if let Some(rotating) = beacon {
        let local = body.inverse().transform_point3(eye) - at;
        let flash = omc_rules::truck_lights::beacon_flash(
            aim.to_array().map(f64::from), local.to_array().map(f64::from), rotating);
        if rotating {
            // Project the reflector onto the dome seen by this eye. Keep its
            // optical centre within one quarter of the authored radius.
            let horizontal = Vec3::new(aim.x, 0.0, aim.z);
            let axis = body.transform_vector3(horizontal).normalize_or_zero();
            sweep = (axis - toward * axis.dot(toward)) * 0.25;
        }
        (LensKind::Beacon(tone), strength * flash as f32, 1.25, 0.5)
    } else {
        let facing = body.transform_vector3(aim).normalize_or_zero().dot(toward);
        if facing <= 0.0 { return; }
        let level = strength.min(if rich { 3.5 } else { 1.0 });
        if let Some(tex) = lamp.lens {
            // The bitmap already contains the glow. Roll it with the truck and
            // foreshorten the width without exposing an edge-on sheet of light.
            let vertical = body.transform_vector3(Vec3::Y);
            let roll = glam::Vec2::new(vertical.dot(right), vertical.dot(up)).normalize_or(glam::Vec2::Y);
            let horizontal = right * roll.y - up * roll.x;
            let width = 0.5 + 0.5 * facing;
            axes = (horizontal * if mirror { -width } else { width }, right * roll.x + up * roll.y);
            texture = Some(tex);
            let art = if rich { LensKind::Toned(tone) } else { LensKind::Base };
            (art, level * facing, 1.0, 0.18)
        } else {
            (LensKind::Soft(tone), level * 0.78 * facing.sqrt(), 1.05, 0.18)
        }
    };
    if glow <= 0.0 { return; }
    let pull = (radius * clearance).min(distance * 0.25);
    let half = radius * size * (1.0 - pull / distance);
    let (array, layer) = texture.map_or((0, 0), |tex| (tex.array as usize + 1, tex.layer));
    let centre = world + toward * pull + sweep * (half / size);
    let halo = lens_quad(centre, half, axes.0, axes.1, glow, layer, kind);
    push_run(runs, verts, array, &halo);
}

/// A beam (`beamGeometry`): an open cone of 24 sides from `at` along `dir` (both in the body's scene frame), placed by
/// the body's matrix, at `intensity`. three.js's `CylinderGeometry` laid along +z: the rim at v = 1, the lamp at 0.
pub(crate) fn beam_cone(body: &Mat4, at: Vec3, dir: Vec3, beam: &Beam, intensity: f32) -> Vec<GlowVertex> {
    let rot = Quat::from_rotation_arc(Vec3::Z, dir.normalize_or(Vec3::Z));
    let place = *body * Mat4::from_rotation_translation(rot, at);
    let turn = glam::Mat3::from_mat4(place);
    let (len, base, rim) = (beam.length.max(1e-3), beam.base.max(0.01), beam.rim.max(0.01));
    let slope = (base - rim) / len;
    let repeat = [BEAM_TEXTURE_AROUND, (len / BEAM_TEXTURE_FEET).max(1.0)];
    let vertex = |i: usize, top: bool| {
        let u = i as f32 / BEAM_SIDES as f32;
        let theta = u * std::f32::consts::TAU;
        let (s, c) = theta.sin_cos();
        let r = if top { rim } else { base };
        // The cylinder's (r sin, y, r cos), turned by rotateX(pi / 2): (x, -z, y).
        let local = Vec3::new(r * s, -r * c, if top { len } else { 0.0 });
        let normal = turn * Vec3::new(s, -c, slope).normalize();
        let v = if top { 1.0 } else { 0.0 };
        GlowVertex { pos: place.transform_point3(local).to_array(), uv: [u * repeat[0], v * repeat[1]], along: v, strength: intensity, layer: beam.fuzz.map(|f| f.layer).unwrap_or(0), kind: 1, normal: normal.to_array() }
    };
    let mut out = Vec::with_capacity(BEAM_SIDES * 6);
    for i in 0..BEAM_SIDES {
        let (a, b, c, d) = (vertex(i, false), vertex(i + 1, false), vertex(i + 1, true), vertex(i, true));
        out.extend([a, b, c, a, c, d]);
    }
    out
}

/// A vertex of a beam as light in the air (glow.wgsl `vs_shaft`): where it is (scene), where in the beam's own frame,
/// the eye in that frame, the beam's shape (length, radius at the lamp and at its end, 1 with the eye inside), its
/// colour times its intensity, and the lamp (scene), which the ray-traced lamps trace back to (glow.wgsl
/// `RT_LAMP_SHADOWS`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, PartialEq)]
pub(crate) struct ShaftVertex {
    pub pos: [f32; 3],
    pub local: [f32; 3],
    pub eye: [f32; 3],
    pub shape: [f32; 4],
    pub tint: [f32; 3],
    pub lamp: [f32; 3],
}

/// The vertices of one beam as light in the air (`shaft`): twelve a side (glow.wgsl `SHAFT_VERTS`).
pub(crate) const SHAFT_VERTS: usize = BEAM_SIDES * 12;

/// A beam's lamp, frame and shape in the scene, read back from its `SHAFT_VERTS` vertices (`shaft`): its first side's
/// ring point (0, -radius at the lamp, 0), the lamp (0, 0, 0) and the end (0, 0, length) are its vertices 0, 6 and 9.
/// The beam is a lamp's light in the air (`lamp_shaft`), whose light reaches on past it (`LAMP_REACH` against
/// `AIR_REACH`). The ways its map holds (rt_beams.wgsl) are those its lamp's light goes along (lamps.wgsl), the cone
/// through its lens (its radius at the lamp) from `lamp_back` behind it. With `lights` its light lights what it falls on
/// (lamps.wgsl `lamps_light_of`). For the beams' maps the rays trace (rt.rs `trace_beams`).
pub(crate) fn shaft_frame(v: &[ShaftVertex], lights: bool) -> crate::rt::BeamFrame {
    let lamp = Vec3::from(v[6].pos);
    let z = (Vec3::from(v[9].pos) - lamp).normalize_or(Vec3::Z);
    let y = (lamp - Vec3::from(v[0].pos)).normalize_or(Vec3::Y);
    let x = y.cross(z);
    let w = |a: Vec3| [a.x, a.y, a.z, 0.0];
    let [len, base, rim, _] = v[0].shape;
    let [r, g, b] = v[0].tint;
    let slope = (rim - base).max(0.01) / len;
    let reach = len * (LAMP_REACH / AIR_REACH);
    crate::rt::BeamFrame { lamp: [lamp.x, lamp.y, lamp.z, len], x: w(x), y: w(y), z: w(z), shape: [reach, base, base + slope * reach, slope], light: [r, g, b, lights as u32 as f32] }
}

/// A lamp's light across its beam goes out this many times as wide as its drawn cone (lamps.wgsl `lamp_profile`). At
/// 1.3 (its bell the drawn cone's) a headlight lit a spot some 11 degrees across against its pool's 49 and more, and
/// the road was dark about it (user, 2026-12-17): its bell is now twice the cone's.
pub(crate) const LAMP_OUTER: f32 = 2.6;
/// How far a lamp's light reaches, as a share of its drawn cone's length: as far as its pool did (`POOL_REACH`).
const LAMP_REACH: f32 = omc_rules::truck_lights::POOL_REACH as f32;
/// How far its light in the air is drawn, as a share of the cone's length, let down to nothing there (glow.wgsl
/// `lamp_air`): past it the air it lights shows little, and the beams' frusta would cover much more of the picture.
const AIR_REACH: f32 = 1.5;
/// Where along its drawn cone a lamp lights the ground as strongly as its truck's pool did, as a share of the cone's
/// length (`lamp_strength`; lamps.wgsl `LAMP_GROUND_AT` is it over `LAMP_REACH`): nearer, more strongly, as a lamp does;
/// farther, less. At 0.6 with the light falling off as the square the road was dark past the cone (user, 2026-12-17).
const LAMP_AT: f32 = 1.0;
/// The share of its truck's pool a headlight's light is: a pair of them light as one pool did.
pub(crate) const LAMP_SHARE: f32 = 0.5;
/// The least radius of a lamp's lens, feet: a headlight's glass is some inches across, though a cone may start at a point.
const LAMP_LENS: f32 = 0.25;

/// A lamp's lens and the slope of its light (`lamp_shaft`): the lens as wide as its drawn cone where it leaves the lamp
/// (no less than `LAMP_LENS`), the light going out `LAMP_OUTER` times as wide as the cone.
fn lamp_lens(beam: &Beam) -> (f32, f32) {
    let (len, base) = (beam.length.max(1e-3), beam.base.max(0.01));
    (base.max(LAMP_LENS), (beam.rim.max(0.01) - base).max(0.01) / len * LAMP_OUTER)
}

/// How far behind its lamp a lamp's light comes from, feet (lamps.wgsl `lamp_back`): the lamp is its lens, not a point,
/// its light the cone through the lens from a point that far back, so the beam leaves it as wide as the lens and its
/// light by the lamp is finite.
fn lamp_back(beam: &Beam) -> f32 {
    let (lens, slope) = lamp_lens(beam);
    lens / slope
}

/// The strength of a lamp's light (lamps.wgsl, its light falling off from where it comes from, `lamp_back`: in the air as
/// the square of the distance, on the ground as the distance), so that `LAMP_AT` along its drawn cone, straight ahead, it
/// gives `share` of what a pool of `strength` (renderer.rs `PoolLight`, which does not fall off) gave there.
pub(crate) fn lamp_strength(beam: &Beam, strength: f32, share: f32) -> f32 {
    let at = LAMP_AT * beam.length.max(1e-3) + lamp_back(beam);
    share * strength * at * at
}

/// A beam as its lamp's light in the air (`shaft`, lamps.wgsl): the frustum its light fills, from its lens (`lamp_lens`)
/// out to `AIR_REACH` times the drawn cone's length and as wide as it goes, in `light` (its colour times
/// `lamp_strength`).
pub(crate) fn lamp_shaft(body: &Mat4, at: Vec3, dir: Vec3, beam: &Beam, eye: Vec3, light: [f32; 3]) -> Vec<ShaftVertex> {
    let (lens, slope) = lamp_lens(beam);
    let reach = beam.length.max(1e-3) * AIR_REACH;
    shaft(body, at, dir, &Beam { length: reach, base: lens, rim: lens + reach * slope, fuzz: None }, eye, light)
}

/// A beam as light in the air (light-beam.js `shaftGeometry`, `aimShaft`): its frustum closed at both ends, from `at`
/// along `dir` (the body's scene frame) placed by the body's matrix, for the eye at `eye` (scene), in `tint` (its tone
/// times its intensity). The faces wind outward, so a face seen from outside is a front face.
pub(crate) fn shaft(body: &Mat4, at: Vec3, dir: Vec3, beam: &Beam, eye: Vec3, tint: [f32; 3]) -> Vec<ShaftVertex> {
    let rot = Quat::from_rotation_arc(Vec3::Z, dir.normalize_or(Vec3::Z));
    let place = *body * Mat4::from_rotation_translation(rot, at);
    let (len, base, rim) = (beam.length.max(1e-3), beam.base.max(0.01), beam.rim.max(0.01));
    let e = place.inverse().transform_point3(eye);
    let radius = base + (rim - base) / len * e.z;
    let inside = e.z > 0.0 && e.z < len && e.x.hypot(e.y) < radius;
    let shape = [len, base, rim, inside as u32 as f32];
    let lamp = place.transform_point3(Vec3::ZERO).to_array();
    let vertex = |local: Vec3| ShaftVertex { pos: place.transform_point3(local).to_array(), local: local.to_array(), eye: e.to_array(), shape, tint, lamp };
    let ring = |i: usize, top: bool| {
        let (s, c) = (i as f32 / BEAM_SIDES as f32 * std::f32::consts::TAU).sin_cos();
        let r = if top { rim } else { base };
        Vec3::new(r * s, -r * c, if top { len } else { 0.0 })
    };
    let mut out = Vec::with_capacity(BEAM_SIDES * 12);
    let (lamp, end) = (Vec3::ZERO, Vec3::new(0.0, 0.0, len));
    for i in 0..BEAM_SIDES {
        let (a, b, c, d) = (ring(i, false), ring(i + 1, false), ring(i + 1, true), ring(i, true));
        out.extend([a, b, c, a, c, d, lamp, b, a, end, d, c].map(vertex));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::TextureRef;

    #[test]
    fn the_ground_light_matches_its_pool_where_the_strength_says() {
        let at = LAMP_AT / LAMP_REACH;
        assert!(include_str!("shaders/lamps.wgsl").contains(&format!("const LAMP_GROUND_AT: f32 = {at};")), "lamps.wgsl LAMP_GROUND_AT != {at}");
    }

    #[test]
    fn a_beam_runs_from_the_lamp_along_its_aim() {
        let beam = Beam { length: 75.0, base: 0.5, rim: 10.0, fuzz: Some(TextureRef { array: 0, layer: 3 }) };
        let v = beam_cone(&Mat4::IDENTITY, Vec3::new(1.0, 3.0, -8.0), Vec3::new(0.0, 0.0, -1.0), &beam, 0.14);
        assert_eq!(v.len(), 24 * 6);
        let lamp = v.iter().filter(|p| p.along == 0.0).map(|p| (Vec3::from(p.pos) - Vec3::new(1.0, 3.0, -8.0)).length()).fold(0.0f32, f32::max);
        assert!((lamp - 0.5).abs() < 1e-4, "the lamp's end is the base radius about it");
        assert!(v.iter().filter(|p| p.along == 1.0).all(|p| (p.pos[2] - (-83.0)).abs() < 1e-3), "the rim 75 ft along the aim");
        assert_eq!(v[0].layer, 3);
        assert!((v.iter().map(|p| p.uv[1]).fold(0.0f32, f32::max) - 75.0 / 12.0).abs() < 1e-4);
    }

    #[test]
    fn a_lens_faces_the_camera() {
        let q = lens_quad(Vec3::new(0.0, 5.0, 0.0), 0.5, Vec3::X, Vec3::Y, 0.7, 2, LensKind::Base);
        assert_eq!(q[0].pos, [-0.5, 4.5, 0.0]);
        assert_eq!(q[2].pos, [0.5, 5.5, 0.0]);
        assert!(q.iter().all(|v| v.strength == 0.7 && v.kind == 0));
        let soft = lens_quad(Vec3::ZERO, 1.3, Vec3::X, Vec3::Y, 7.0, 0, LensKind::Soft([1.0, 0.92, 0.8]));
        assert!(soft.iter().all(|v| v.kind == 2 && v.normal == [1.0, 0.92, 0.8] && v.strength == 7.0));
    }

    #[test]
    fn a_shaft_is_its_beams_frustum_closed_and_wound_outward() {
        let beam = Beam { length: 75.0, base: 0.5, rim: 10.0, fuzz: None };
        let v = shaft(&Mat4::IDENTITY, Vec3::new(0.0, 3.0, 0.0), Vec3::new(0.0, 0.0, -1.0), &beam, Vec3::new(0.0, 3.0, 20.0), [1.0; 3]);
        assert_eq!(v.len(), 24 * 12);
        // Behind the lamp: outside it; the eye in the beam's frame on its axis, 20 ft behind.
        assert_eq!(v[0].shape[3], 0.0);
        assert!((v[0].eye[2] + 20.0).abs() < 1e-3 && v[0].eye[0].abs() < 1e-3);
        // Every face's normal (by its winding) points away from the beam's axis or out of its ends.
        for t in v.chunks(3) {
            let (a, b, c) = (Vec3::from(t[0].local), Vec3::from(t[1].local), Vec3::from(t[2].local));
            let n = (b - a).cross(c - a);
            let mid = (a + b + c) / 3.0;
            let out = if n.z.abs() > n.truncate().length() { Vec3::new(0.0, 0.0, if mid.z < 1.0 { -1.0 } else { 1.0 }) } else { Vec3::new(mid.x, mid.y, 0.0) };
            assert!(n.dot(out) > 0.0, "a face wound inward at {mid}");
        }
        let inside = shaft(&Mat4::IDENTITY, Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), &beam, Vec3::new(0.0, 0.0, -30.0), [1.0; 3]);
        assert_eq!(inside[0].shape[3], 1.0);
    }

    /// The frame read back from a shaft's vertices places every vertex: lamp + x * local.x + y * local.y + z * local.z.
    #[test]
    fn a_shafts_frame_is_read_back_from_its_vertices() {
        let beam = Beam { length: 75.0, base: 0.5, rim: 10.0, fuzz: None };
        let body = Mat4::from_rotation_translation(Quat::from_rotation_y(0.7) * Quat::from_rotation_x(0.2), Vec3::new(30.0, 4.0, -12.0));
        let v = shaft(&body, Vec3::new(1.0, 3.0, -8.0), Vec3::new(0.2, -0.1, -1.0), &beam, Vec3::new(0.0, 3.0, 20.0), [1.0; 3]);
        assert_eq!(v.len(), SHAFT_VERTS);
        let f = shaft_frame(&v, true);
        let axis = |a: [f32; 4]| Vec3::new(a[0], a[1], a[2]);
        for p in &v {
            let l = Vec3::from(p.local);
            let at = axis(f.lamp) + axis(f.x) * l.x + axis(f.y) * l.y + axis(f.z) * l.z;
            assert!((at - Vec3::from(p.pos)).length() < 1e-3, "{at} against {:?}", p.pos);
        }
        // Its light reaches on past the beam drawn (`LAMP_REACH` against `AIR_REACH`), as wide.
        let k = LAMP_REACH / AIR_REACH;
        assert!((f.shape[0] - 75.0 * k).abs() < 1e-3 && f.shape[1] == 0.5 && (f.shape[2] - (0.5 + 9.5 * k)).abs() < 1e-3);
        assert!((f.shape[3] - 9.5 / 75.0).abs() < 1e-6);
        assert_eq!(f.lamp[3], 75.0);
        assert_eq!(f.light, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(shaft_frame(&v, false).light[3], 0.0);
    }

    /// A lamp's light in the air is drawn half again its drawn cone's length and `LAMP_OUTER` as wide, from its lens: the
    /// cone through the lens from `lamp_back` behind it. A pair of them, `LAMP_AT` of the cone along, light as its truck's
    /// pool did.
    #[test]
    fn a_lamps_light_reaches_past_its_drawn_cone() {
        let beam = Beam { length: 75.0, base: 0.5, rim: 10.0, fuzz: None };
        let v = lamp_shaft(&Mat4::IDENTITY, Vec3::new(0.0, 3.0, 0.0), Vec3::new(0.0, 0.0, -1.0), &beam, Vec3::new(0.0, 3.0, 20.0), [2.0; 3]);
        let [len, base, rim, _] = v[0].shape;
        assert_eq!((len, base), (112.5, 0.5));
        let slope = LAMP_OUTER * 9.5 / 75.0;
        assert!(((rim - base) / len - slope).abs() < 1e-6);
        assert_eq!(v[0].tint, [2.0; 3]);
        let back = lamp_back(&beam);
        assert!((back - 0.5 / slope).abs() < 1e-4 && (rim / (len + back) - base / back).abs() < 1e-5);
        let s = lamp_strength(&beam, 2.4, LAMP_SHARE);
        assert!((2.0 * s / (LAMP_AT * 75.0 + back).powi(2) - 2.4).abs() < 1e-4);
        // A cone from a point still leaves a lens.
        let point = Beam { length: 40.0, base: 0.0, rim: 3.0, fuzz: None };
        let v = lamp_shaft(&Mat4::IDENTITY, Vec3::ZERO, Vec3::Z, &point, Vec3::new(0.0, 3.0, 20.0), [1.0; 3]);
        assert_eq!(v[0].shape[1], LAMP_LENS);
        assert!((lamp_back(&point) - LAMP_LENS / (LAMP_OUTER * 2.99 / 40.0)).abs() < 1e-3);
    }

    fn draw_lamp(art: bool, eye: Vec3, beacon: Option<bool>, strength: f32) -> Vec<GlowVertex> {
        let lamp = crate::scene::TruckLamp {
            lens: art.then_some(TextureRef { array: 1, layer: 2 }),
            main_headlight: true, radius: 1.0, beam: None,
        };
        let mut verts = Vec::new();
        let right = Vec3::Y.cross(eye).normalize_or_zero();
        append_vehicle_lens(&mut Vec::new(), &mut verts, &Mat4::IDENTITY,
            Vec3::ZERO, Vec3::Z, eye, right, Vec3::Y, &lamp,
            strength, [1.0, 0.1, 0.1], beacon, false, true);
        verts
    }

    #[test]
    fn stock_flares_only_draw_soft_light_in_front() {
        for eye in [Vec3::Z, Vec3::new(0.9, 0.0, 0.1)] {
            let q = draw_lamp(false, eye * 10.0, None, 1.0);
            assert_eq!(q.len(), 6);
            assert!(q.iter().all(|v| v.kind == 2 && v.strength > 0.0));
            let centre = (Vec3::from(q[0].pos) + Vec3::from(q[2].pos)) * 0.5;
            assert!(centre.cross(eye).length() < 1e-5);
        }
        for eye in [Vec3::ZERO, Vec3::X, Vec3::NEG_Z] {
            assert!(draw_lamp(false, eye, None, 1.0).is_empty());
        }
    }

    #[test]
    fn dedicated_art_is_the_only_glow_and_tracks_the_anchor() {
        let front = draw_lamp(true, Vec3::Z * 10.0, None, 1.0);
        let eye = Vec3::new(10.0, 0.0, 1.0);
        let side = draw_lamp(true, eye, None, 1.0);
        assert_eq!((front.len(), side.len()), (6, 6));
        for v in front.iter().chain(&side) {
            assert_eq!((v.kind, v.layer), (7, 2));
        }
        let centre = (Vec3::from(side[0].pos) + Vec3::from(side[2].pos)) * 0.5;
        assert!(centre.cross(eye).length() < 1e-5);
        assert!(side[0].strength < front[0].strength);
        assert!(draw_lamp(true, Vec3::NEG_Z, None, 1.0).is_empty());
        let brake = draw_lamp(true, Vec3::Z * 10.0, None, 2.25);
        assert_eq!(brake.len(), 6);
        assert!(brake[0].strength > front[0].strength);
    }

    #[test]
    fn mirrored_art_rolls_with_the_truck_in_base_and_rich_modes() {
        let lamp = crate::scene::TruckLamp {
            lens: Some(TextureRef { array: 1, layer: 2 }),
            main_headlight: false, radius: 1.0, beam: None,
        };
        let body = Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2);
        for rich in [false, true] {
            for mirror in [false, true] {
                let (mut runs, mut verts) = (Vec::new(), Vec::new());
                append_vehicle_lens(&mut runs, &mut verts, &body, Vec3::ZERO, Vec3::Z,
                    Vec3::Z * 8.0, Vec3::X, Vec3::Y, &lamp, 1.0, [1.0; 3], None, mirror, rich);
                assert_eq!(runs, [GlowRun { array: 2, first: 0, count: 6 }]);
                assert_eq!(verts[0].kind, if rich { 7 } else { 0 });
                let axis = Vec3::from(verts[1].pos) - Vec3::from(verts[0].pos);
                assert!(axis.x.abs() < 1e-5);
                assert_eq!(axis.y < 0.0, mirror);
            }
        }
    }

    #[test]
    fn beacon_sweep_stays_inside_the_dome_and_follows_the_eye() {
        let offset = |eye: Vec3, rotating| {
            let quad = draw_lamp(true, eye, Some(rotating), 6.0);
            let centre = (Vec3::from(quad[0].pos) + Vec3::from(quad[2].pos)) * 0.5;
            centre.dot(Vec3::Y.cross(eye).normalize())
        };
        let eye = Vec3::new(6.0, 0.0, 8.0);
        let x = offset(eye, true);
        assert!(x < -0.1 && x > -0.25);
        assert!((x + offset(Vec3::new(-6.0, 0.0, 8.0), true)).abs() < 1e-5);
        assert!(offset(eye, false).abs() < 1e-5);
        assert!(offset(Vec3::Z * 10.0, true).abs() < 1e-5);
    }

    #[test]
    fn lens_and_reflector_scale_with_the_truck() {
        let lamp = crate::scene::TruckLamp {
            lens: Some(TextureRef { array: 1, layer: 2 }),
            main_headlight: false, radius: 1.0, beam: None,
        };
        let at = Vec3::new(1.0, 4.0, -2.0);
        let eye = Vec3::new(6.0, 0.0, 8.0);
        let right = Vec3::Y.cross(eye).normalize();
        let body = Mat4::from_scale_rotation_translation(Vec3::splat(0.25),
            Quat::from_euler(glam::EulerRot::YXZ, 0.4, 0.7, -0.2), Vec3::new(20.0, 4.0, -9.0));
        for beacon in [None, Some(true)] {
            let full = draw_lamp(true, eye, beacon, 1.0);
            let mut tiny = Vec::new();
            append_vehicle_lens(&mut Vec::new(), &mut tiny, &body, at, Vec3::Z,
                body.transform_point3(at + eye), body.transform_vector3(right).normalize(),
                body.transform_vector3(Vec3::Y).normalize(), &lamp, 1.0, [1.0, 0.1, 0.1], beacon, false, true);
            assert_eq!((full.len(), tiny.len()), (6, 6));
            for (v, t) in full.iter().zip(tiny) {
                let expected = body.transform_point3(at + Vec3::from(v.pos));
                assert!((Vec3::from(t.pos) - expected).length() < 1e-5);
                assert!((v.strength - t.strength).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn rotating_beacons_keep_their_angular_flash() {
        let front = draw_lamp(true, Vec3::Z * 10.0, Some(true), 6.0);
        assert_eq!(front.len(), 6);
        assert!(front.iter().all(|v| v.kind == 8 && v.strength == 6.0));
        assert!(draw_lamp(true, Vec3::NEG_Z, Some(true), 6.0).is_empty());
        assert_eq!(draw_lamp(true, Vec3::NEG_Z, Some(false), 6.0).len(), 6);
    }
}
