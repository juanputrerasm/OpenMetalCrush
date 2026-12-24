//! Community Patch 3's track lights (box type 12), ported from OpenMTM2 `src/worker/track-build.js` (`trackLights`,
//! `TRACK_LIGHTS_MAX`) and the rules of `src/render/track-lights.js` (`lampBrightness`, `BRIGHT_STEP_FT`, `update`), with
//! `src/shared/object-chunks.js` `blockShift`. They are night features: shown while the weather lights the trucks'
//! lamps, except that a light with `allWx` shows its glow and cone in every weather (its pool keeps to the lamp
//! weather). Each frame (`lights_frame`) gives what is drawn: the glows (a square in the box's own XY plane at the lamp
//! head, seen only from in front), the cones (from the lamp head along the box's facing) and the pools (the nearest
//! `POOL_LIGHTS` spot lights). Game feet and the game's axes; the renderer turns them into the scene's.

use openphotex::mtm::sit::{SitBox, BOX_LIGHT};
use openphotex_sim::mtm2::math::euler_matrix;

/// The engine's MAX_LIGHT_PROPS: the first 128 in the SIT's order are kept (track-build.js `TRACK_LIGHTS_MAX`).
pub const TRACK_LIGHTS_MAX: usize = 128;
/// The pools lit at once, the nearest the camera (track-lights.js `POOL_LIGHTS`).
pub const POOL_LIGHTS: usize = 8;
/// The engine's brightness step: groundVisX (120 at its default visibleTiles) x 32 ft along the view (`BRIGHT_STEP_FT`).
pub const BRIGHT_STEP_FT: f64 = 120.0 * 32.0;
/// A headlight's pool strength in the scene (render/weather-scene.js SPOT_INTENSITY); `bright` scales it.
pub const HEADLIGHT_POOL: f64 = 2.4;
/// The cone's strength as a skin (light-beam.js `BEAM_INTENSITY` times 1.5) and as light in the air (`SHAFT_INTENSITY`).
pub const BEAM_INTENSITY: f64 = 0.14 * 1.5;
pub const SHAFT_INTENSITY: f64 = 0.2;
/// The pools' soft edge (the spot lights' `penumbra`).
pub const POOL_PENUMBRA: f64 = 0.6;

/// A track light as the track build places it (track-build.js `trackLights`): the lamp head and the pool's place (x, z)
/// with the ground's height under it, the box's frame (`axes`: its x, y and z, z the facing), and the `L` block's values.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackLight {
    pub sit_index: usize,
    pub head: [f64; 3],
    pub pool: [f64; 2],
    pub pool_y: f64,
    pub axes: [[f64; 3]; 3],
    pub rad: f64,
    pub color: [f64; 3],
    pub glow: i32,
    pub glow_rad: f64,
    pub cone_len: f64,
    pub cone_rim: f64,
    pub cone_base: f64,
    pub bright: f64,
    pub all_wx: bool,
}

impl TrackLight {
    /// The box's facing, its +Z.
    pub fn facing(&self) -> [f64; 3] {
        self.axes[2]
    }
}

/// The SIT's lights (track-build.js): the lamp head at box-local (0, hgt, 0) turned by the box's matrix, and the lit
/// pool `aimOff` along the box's horizontal facing, unnormalised (m2, m8 of its matrix), as the engine places them; the
/// first `TRACK_LIGHTS_MAX` in the SIT's order. `ground(x, z)` is the terrain's height under the pool (render/track-lights.js
/// `poolY`).
pub fn track_lights_of(boxes: &[SitBox], ground: &dyn Fn(f64, f64) -> f64) -> Vec<TrackLight> {
    let mut out = Vec::new();
    for (sit_index, b) in boxes.iter().enumerate() {
        if out.len() >= TRACK_LIGHTS_MAX {
            break;
        }
        let (Some(l), Some([x, y, z]), true) = (&b.light, b.position_ft, b.box_type == BOX_LIGHT) else { continue };
        let m = euler_matrix(b.theta, b.phi, b.psi);
        let pool = [x + l.aim_off * m[2], z + l.aim_off * m[8]];
        out.push(TrackLight {
            sit_index,
            head: [x + l.hgt * m[1], y + l.hgt * m[4], z + l.hgt * m[7]],
            pool,
            pool_y: ground(pool[0], pool[1]),
            axes: [[m[0], m[3], m[6]], [m[1], m[4], m[7]], [m[2], m[5], m[8]]],
            rad: l.rad,
            color: l.color,
            glow: l.glow as i32,
            glow_rad: l.glow_rad,
            cone_len: l.cone_len,
            cone_rim: l.cone_rim,
            cone_base: l.cone_base,
            bright: l.bright,
            all_wx: l.all_wx != 0.0,
        });
    }
    out
}

/// The glow and cone's brightness at `z_view_ft` along the camera's forward (CP4_EXE_ANALYSIS.md 17.3: the engine's
/// integer division; full while nearer than `BRIGHT_STEP_FT`, a fifth past it). `lampBrightness`.
pub fn lamp_brightness(z_view_ft: f64) -> f64 {
    if ((z_view_ft * 256.0) / (BRIGHT_STEP_FT * 256.0)).trunc() == 0.0 {
        1.0
    } else {
        0.2
    }
}

/// The whole worlds to add to (x, z) for its copy nearest the camera (object-chunks.js `blockShift`).
pub fn block_shift(x: f64, z: f64, camera_x: f64, camera_z: f64, world_ft: f64) -> [f64; 2] {
    [((camera_x - x) / world_ft).round() * world_ft + 0.0, ((camera_z - z) / world_ft).round() * world_ft + 0.0]
}

/// A glow this frame: the square's middle and its two axes in the box's XY plane (the box's x and y), its half side
/// (`glowRad`), colour and opacity (the step times how squarely it faces the eye).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlowDraw {
    pub centre: [f64; 3],
    pub x: [f64; 3],
    pub y: [f64; 3],
    pub half: f64,
    pub color: [f64; 3],
    pub opacity: f64,
}

/// A cone this frame: from the lamp head along the facing, `length` long, `base` radius at the lamp and `rim` at its
/// end, in its colour at `intensity` (the skin's or the shaft's, times the step); `shaft` drawn as light in the air.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConeDraw {
    pub head: [f64; 3],
    pub dir: [f64; 3],
    pub length: f64,
    pub base: f64,
    pub rim: f64,
    pub color: [f64; 3],
    pub intensity: f64,
    pub shaft: bool,
}

/// A pool this frame: a spot light at the lamp head aimed at the pool, opened to its radius on the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PoolSpot {
    pub position: [f64; 3],
    pub target: [f64; 3],
    pub angle: f64,
    pub distance: f64,
    pub intensity: f64,
    pub color: [f64; 3],
}

/// What the track's lights draw this frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LightsFrame {
    pub glows: Vec<GlowDraw>,
    pub cones: Vec<ConeDraw>,
    pub pools: Vec<PoolSpot>,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: [f64; 3]) -> [f64; 3] {
    let l = dot(a, a).sqrt();
    if l > 0.0 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        a
    }
}

/// One frame (track-lights.js `update`): `night` whether the weather lights the lamps, `eye` and `forward` the camera
/// (game feet and axes), `shafts` the cones drawn as light in the air ("Truck lamps"), `world_ft` the world's size for
/// each lamp's copy nearest the camera.
pub fn lights_frame(lights: &[TrackLight], eye: [f64; 3], forward: [f64; 3], night: bool, shafts: bool, world_ft: f64) -> LightsFrame {
    let mut out = LightsFrame::default();
    if !night && !lights.iter().any(|l| l.all_wx) {
        return out;
    }
    let forward = unit(forward);
    let mut shifts = Vec::with_capacity(lights.len());
    for l in lights {
        let [sx, sz] = block_shift(l.head[0], l.head[2], eye[0], eye[2], world_ft);
        shifts.push([sx, sz]);
        if !(night || l.all_wx) {
            continue;
        }
        let head = [l.head[0] + sx, l.head[1], l.head[2] + sz];
        let to_lamp = sub(head, eye);
        let step = lamp_brightness(dot(to_lamp, forward));
        let facing = unit(l.facing());
        if l.glow >= 1 && l.glow_rad > 0.0 {
            // The eye's direction along the box's +Z, from the lamp: the glow shows only from in front.
            let len = dot(to_lamp, to_lamp).sqrt();
            let facing_me = if len > 0.0 { -dot(to_lamp, facing) / len } else { 0.0 };
            if facing_me > 0.0 {
                out.glows.push(GlowDraw { centre: head, x: unit(l.axes[0]), y: unit(l.axes[1]), half: l.glow_rad, color: l.color, opacity: step * facing_me });
            }
        }
        if l.glow >= 2 && l.cone_len > 0.0 && (l.cone_base > 0.0 || l.cone_rim > 0.0) {
            let strength = if shafts { SHAFT_INTENSITY } else { BEAM_INTENSITY };
            out.cones.push(ConeDraw { head, dir: facing, length: l.cone_len, base: l.cone_base / 2.0, rim: l.cone_rim, color: l.color, intensity: strength * step, shaft: shafts });
        }
    }
    if !night {
        return out;
    }
    // The nearest pools, each at its lamp's copy nearest the camera.
    let mut near: Vec<(f64, usize)> = lights
        .iter()
        .enumerate()
        .filter(|(_, l)| l.rad >= 1.0)
        .map(|(i, l)| ((l.pool[0] + shifts[i][0] - eye[0]).hypot(l.pool[1] + shifts[i][1] - eye[2]), i))
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    for &(_, i) in near.iter().take(POOL_LIGHTS) {
        let (l, [sx, sz]) = (&lights[i], shifts[i]);
        let drop = (l.head[1] - l.pool_y).max(1.0);
        out.pools.push(PoolSpot {
            position: [l.head[0] + sx, l.head[1], l.head[2] + sz],
            target: [l.pool[0] + sx, l.pool_y, l.pool[1] + sz],
            // Opened to the pool's radius on the ground; reaching max(2 x height, rad) as the engine bounds it, and past it.
            angle: (l.rad.atan2(drop)).clamp(0.05, std::f64::consts::PI / 2.2),
            distance: (2.0 * drop).max(l.rad).hypot(l.rad) * 1.2,
            intensity: HEADLIGHT_POOL * l.bright,
            color: l.color,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use openphotex::mtm::sit::parse_sit_light;

    fn lamp_box(pos: [f64; 3], psi: f64, line: &str) -> SitBox {
        SitBox {
            modern_ramp: None,
            position: pos,
            theta: 0.0,
            phi: 0.0,
            psi,
            length: 1.0,
            width: 1.0,
            height: 1.0,
            model_name: "LAMP.BIN".into(),
            mass: 0.0,
            box_type: BOX_LIGHT,
            flags: 0.0,
            checkpoint_sequence: -1.0,
            bvel: None,
            rates: None,
            position_ft: Some(pos),
            size_ft: None,
            priority: None,
            hit_sound: None,
            loop_sound: None,
            light: Some(parse_sit_light(Some(line))),
            light_fields: None,
            fog: None,
            fog_fields: None,
            crush_group: None,
            crush_role: None,
        }
    }

    #[test]
    fn the_build_places_the_head_up_the_box_and_the_pool_along_its_facing_and_keeps_the_first_128() {
        // tests/cp4-hotfix4.test.mjs: `head: [x + l.hgt * m[1], ...]`, `TRACK_LIGHTS_MAX = 128`, `allWx: l.allWx ?? 0`.
        let b = lamp_box([100.0, 10.0, 200.0], std::f64::consts::FRAC_PI_2, "32,20,1,0.8,0.6,2,4,90,8,2,0.5,10,1");
        let l = &track_lights_of(std::slice::from_ref(&b), &|_, _| 3.0)[0];
        assert!((l.head[1] - 30.0).abs() < 1e-9 && (l.head[0] - 100.0).abs() < 1e-9);
        // Turned a quarter: its facing is +x, so the pool is 10 ft along x.
        assert!((l.pool[0] - 110.0).abs() < 1e-9 && (l.pool[1] - 200.0).abs() < 1e-9);
        assert_eq!((l.pool_y, l.glow, l.all_wx), (3.0, 2, true));
        let many: Vec<SitBox> = (0..130).map(|_| b.clone()).collect();
        assert_eq!(track_lights_of(&many, &|_, _| 0.0).len(), TRACK_LIGHTS_MAX);
        let mut other = b;
        other.box_type = 7.0;
        assert!(track_lights_of(&[other], &|_, _| 0.0).is_empty());
    }

    #[test]
    fn the_engines_brightness_step_is_full_to_3840_ft_then_a_fifth() {
        assert_eq!(BRIGHT_STEP_FT, 3840.0);
        assert_eq!(lamp_brightness(100.0), 1.0);
        assert_eq!(lamp_brightness(3839.0), 1.0);
        assert_eq!(lamp_brightness(-3839.0), 1.0);
        assert_eq!(lamp_brightness(3840.0), 0.2);
    }

    #[test]
    fn night_shows_glows_from_in_front_cones_and_the_nearest_eight_pools_by_day_only_all_weather_lamps() {
        // Facing +z (psi 0); the eye 50 ft in front of it looks back.
        let lamps: Vec<TrackLight> = (0..10).map(|i| track_lights_of(&[lamp_box([i as f64 * 100.0, 0.0, 0.0], 0.0, "32,20,1,1,1,2,6,125,10,3.5,1,0")], &|_, _| 0.0)[0].clone()).collect();
        let f = lights_frame(&lamps, [0.0, 20.0, 50.0], [0.0, 0.0, -1.0], true, false, 8192.0);
        assert!(!f.glows.is_empty() && f.glows.iter().all(|g| g.opacity > 0.0 && g.opacity <= 1.0));
        assert_eq!(f.cones.len(), 10);
        assert!((f.cones[0].base - 1.75).abs() < 1e-9, "the base is a diameter");
        assert!((f.cones[0].intensity - BEAM_INTENSITY).abs() < 1e-9);
        assert_eq!(f.pools.len(), POOL_LIGHTS);
        assert_eq!(f.pools[0].position[0], 0.0, "the nearest first");
        assert!((f.pools[0].intensity - HEADLIGHT_POOL).abs() < 1e-9);
        // From behind it: no glow.
        let behind = lights_frame(&lamps[..1], [0.0, 20.0, -50.0], [0.0, 0.0, 1.0], true, false, 8192.0);
        assert!(behind.glows.is_empty() && behind.cones.len() == 1);
        // By day nothing, unless allWx: its glow and cone, and no pool.
        assert_eq!(lights_frame(&lamps, [0.0, 20.0, 50.0], [0.0, 0.0, -1.0], false, false, 8192.0), LightsFrame::default());
        let wx = track_lights_of(&[lamp_box([0.0; 3], 0.0, "32,20,1,1,1,2,6,125,10,3.5,1,0,1")], &|_, _| 0.0);
        let day = lights_frame(&wx, [0.0, 20.0, 50.0], [0.0, 0.0, -1.0], false, true, 8192.0);
        assert!(day.glows.len() == 1 && day.cones.len() == 1 && day.pools.is_empty());
        assert!((day.cones[0].intensity - SHAFT_INTENSITY).abs() < 1e-9 && day.cones[0].shaft);
        // A pool under 1 ft has none (hotfix 4); a lamp a world away is lit at its copy nearest the eye.
        let small = track_lights_of(&[lamp_box([0.0; 3], 0.0, "0.5,20,1,1,1,0,6,125,10,3.5,1,0")], &|_, _| 0.0);
        assert!(lights_frame(&small, [0.0; 3], [0.0, 0.0, 1.0], true, false, 8192.0).pools.is_empty());
        let far = lights_frame(&lamps[..1], [8000.0, 20.0, 50.0], [0.0, 0.0, -1.0], true, false, 8192.0);
        assert_eq!(far.pools[0].position[0], 8192.0);
    }
}
