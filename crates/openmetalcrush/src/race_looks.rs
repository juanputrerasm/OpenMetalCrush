//! What a race frame draws besides the world and the trucks, as OpenMTM2's `src/ui/screens/race.js` sets it each frame:
//! the truck the cockpit view sits in left out, each truck's lamps (`drawn[i].update` with `lamps`, `night`,
//! `cockpit`: render/truck-object.js `createLamps`), the 3D cockpit's instruments (render/cockpit3d.js `update`), the
//! rear-view mirror (`renderMirror` for the 2D cockpit, `drawMirror` for the 3D one) and the drag tree's face
//! (`treeLamps.set`, render/drag-tree-lamps.js). The rules are `omc_rules`'s; this only gathers them for the renderer
//! and the HUD.

use crate::sim_thread::SimFrame;
use crate::track_scene::RaceLooks;
use omc_render::renderer::{CockpitDraw, LampDraw, LampGlow, MirrorView};
use omc_render::{CameraInput, TruckPose};
use omc_rules::cockpit3d::{self as c3, Eye};
use omc_rules::hud::cockpit::{mirror_shown, mirror_target_size, MirrorCase, MIRROR_EVERY_FRAMES, MIRROR_FOV_DEG};
use omc_rules::settings::Settings;
use omc_rules::truck_lights::{self as tl, Knock, LampState};

/// What the frame's look needs from the app.
pub struct LooksCx<'a> {
    pub looks: &'a RaceLooks,
    pub settings: &'a Settings,
    pub frame: &'a SimFrame,
    /// The trucks as drawn this frame, and the one the camera is on.
    pub shown: &'a [TruckPose],
    pub target: usize,
    pub slot_models: &'a [usize],
    pub camera: &'a CameraInput,
    /// The 3D cockpit the view sits in: its cockpit, the head's turn (radians) and its eye.
    pub seated: Option<(usize, f64, Eye)>,
    pub cockpit_look: (f64, f64),
    pub view: u32,
    pub dash_mode: u32,
    /// The head's turn in game units (`cockpitTurn`).
    pub turn: u32,
    pub flying: bool,
    pub fly_by: bool,
    /// Each truck's lamp switch, and its lamps' knocks.
    pub lamp_switches: &'a [u8],
    pub knocks: &'a [&'a [Knock]],
    pub weather: i32,
    pub lamp_clock_ms: f64,
    /// The 2D cockpit's mirror window, `[x, y, w, h]` of its 640 x 480 layout.
    pub mirror_window: Option<[f64; 4]>,
    /// The window's size, pixels.
    pub size: (u32, u32),
}

/// What the frame draws: for the renderer (`RaceDraw`) and the HUD (the 3D cockpit in place of the 2D one, and where
/// the mirror's picture goes, `[x, y, w, h]` pixels with its picture's size).
#[derive(Debug, Clone, Default)]
pub struct LooksFrame {
    pub inside: Option<usize>,
    pub lamps: Vec<LampDraw>,
    /// The 4x4 Evolution lens groups glowing (`evo_glows`).
    pub glows: Vec<LampGlow>,
    pub cockpit: Option<CockpitDraw>,
    pub mirror: Option<MirrorView>,
    pub centre_shift: f32,
    pub cockpit3d: bool,
    pub hud_mirror: Option<([f32; 4], [u32; 2])>,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// A world point in the body's game axes (the row-major body-to-world matrix's transpose).
fn to_body(p: &TruckPose, world: [f64; 3]) -> [f64; 3] {
    let d = sub(world, p.pos);
    let m = &p.matrix;
    [m[0] * d[0] + m[3] * d[1] + m[6] * d[2], m[1] * d[0] + m[4] * d[1] + m[7] * d[2], m[2] * d[0] + m[5] * d[1] + m[8] * d[2]]
}

fn f32s(v: [f64; 3]) -> [f32; 3] {
    v.map(|x| x as f32)
}

/// One truck's lamps this frame (render/truck-object.js `createLamps` `update`): each lit lamp's lens toward the eye and
/// its beam in the dark, its aim knocked by the dents. `index` is the truck's place in the frame's list, `eye` the
/// camera (world feet), `clock_ms` the lamps' blink and spin clock.
///
/// "Truck lamps" in a weather (truck-object.js `createRichLamps`'s `state`): how light it is (`daylight`, game/weather.js
/// `light`) and how much there is in the air to show a beam (`air`, `beam_air`).
#[derive(Debug, Clone, Copy, PartialEq)]
/// OMC: `air` is weighed by how dark it is (`beam_contrast`), so a beam is faint where the day still lights the air.
pub struct RichLamps {
    pub daylight: f64,
    pub air: f64,
}

impl RichLamps {
    pub fn in_weather(weather: i32) -> RichLamps {
        let daylight = omc_rules::weather::weather_look(weather).light;
        RichLamps { daylight, air: tl::beam_air(weather) * tl::beam_contrast(daylight) }
    }
}

/// `rich`: "Truck lamps" (truck-object.js `createRichLamps`): a tail lamp runs dim and brakes bright (`lamp_level`), a
/// lens glows several times white in its colour (`rich_lens`, a soft round glow where the lamp has no bitmap), and a
/// headlight's beam is light in the air, seen by what the weather puts in it (`SHAFT_INTENSITY * level * air`).
#[allow(clippy::too_many_arguments)]
pub fn truck_lamps(index: usize, pose: &TruckPose, list: &[tl::Lamp], state: &LampState, knocks: &[Knock], eye: [f64; 3], clock_ms: f64, rich: Option<RichLamps>) -> Vec<LampDraw> {
    let mut out = Vec::new();
    let viewer = to_body(pose, eye);
    let seconds = clock_ms / 1000.0;
    for (k, lamp) in list.iter().enumerate() {
        let lit = if rich.is_some() { tl::lamp_level(lamp, state) } else { tl::light_intensity(lamp, state) };
        let level = if tl::blink_on(lamp, clock_ms) { lit } else { 0.0 };
        if level <= 0.0 {
            continue;
        }
        let knock = knocks.get(k).copied().unwrap_or_default();
        let dir = tl::lamp_direction(tl::lamp_heading(lamp, seconds) + knock.heading, lamp.pitch + knock.pitch);
        let at: [f64; 3] = std::array::from_fn(|j| lamp.pos[j] + knock.pos[j]);
        let lens = match rich {
            Some(r) => tl::rich_lens(lamp, level, r.daylight, state.cockpit, at, dir, viewer),
            None => tl::base_lens(lamp.radius, level, state.cockpit, at, dir, viewer),
        }
        .map(|l| (f32s(l.centre), l.opacity as f32));
        let beam = match rich {
            Some(r) => (tl::throws_beam(lamp) && r.air > 0.01).then(|| (f32s(at), f32s(dir), (tl::SHAFT_INTENSITY * level * r.air) as f32)),
            None => tl::beam_shows(lamp, level, state.night).then(|| (f32s(at), f32s(dir), (tl::BEAM_INTENSITY * level) as f32)),
        };
        if lens.is_some() || beam.is_some() {
            // A lamp's own colour (`lampTone`); a kind without one glows white (`artTone` of no bitmap).
            let tone = tl::lamp_tone(lamp).map(f32s).unwrap_or([1.0; 3]);
            out.push(LampDraw { truck: index, lamp: k, lens, beam, rich: rich.is_some(), tone });
        }
    }
    out
}

/// A 4x4 Evolution truck's lens groups' glow this frame (truck-object.js `createEvoLampGlow` `update`): each group's
/// brightness the level of the lamp it is paired with (`evo_lamp_level`, blinking as the lamp does) times how squarely
/// it faces the camera (`evo_lamp_facing`, the eye in the body's game axes), times the passes 4x42.exe draws it.
/// `glows` are the truck's `(lamp, passes)` (`RaceLooks::truck_glows`).
pub fn evo_glows(index: usize, pose: &TruckPose, list: &[tl::Lamp], glows: &[(usize, f64)], state: &LampState, eye: [f64; 3], clock_ms: f64) -> Vec<LampGlow> {
    let viewer = to_body(pose, eye);
    glows
        .iter()
        .enumerate()
        .filter_map(|(k, &(lamp, passes))| {
            let light = list.get(lamp)?;
            let level = if tl::blink_on(light, clock_ms) { tl::evo_lamp_level(light, state) } else { 0.0 };
            let brightness = if level > 0.0 { level * tl::evo_lamp_facing(light, viewer) } else { 0.0 };
            (brightness > 1.0 / 255.0).then_some(LampGlow { truck: index, glow: k, brightness: (brightness * passes) as f32 })
        })
        .collect()
}

/// Every truck's lamps in a race (race.js: `lamps[i]`, the brakes and the gear; `cockpit` for the player's truck in
/// the cockpit view), and a 4x4 Evolution truck's lens groups' glow.
fn lamps(cx: &LooksCx) -> (Vec<LampDraw>, Vec<LampGlow>) {
    let night = omc_rules::weather::weather_look(cx.weather).headlights;
    let mut out = Vec::new();
    let mut glows = Vec::new();
    for (i, pose) in cx.shown.iter().enumerate() {
        let Some(list) = cx.slot_models.get(i).and_then(|m| cx.looks.truck_lamps.get(*m)) else { continue };
        let tf = cx.frame.trucks.get(i);
        let state = LampState {
            lamps: cx.lamp_switches.get(i).copied().unwrap_or(0),
            braking: tf.is_some_and(|t| t.brake_rear > tl::BRAKE_ON),
            reverse: tf.is_some_and(|t| t.gear == 2),
            // The viewer sits in this truck's own cockpit: the player's, in the cockpit view (race.js).
            cockpit: i == 0 && cx.view == 0,
            night,
        };
        let rich = cx.settings.truck_lamps.then(|| RichLamps::in_weather(cx.weather));
        out.extend(truck_lamps(i, pose, list, &state, cx.knocks.get(i).copied().unwrap_or(&[]), cx.camera.position, cx.lamp_clock_ms, rich));
        if let Some(g) = cx.slot_models.get(i).and_then(|m| cx.looks.truck_glows.get(*m)).filter(|g| !g.is_empty()) {
            glows.extend(evo_glows(i, pose, list, g, &state, cx.camera.position, cx.lamp_clock_ms));
        }
    }
    (out, glows)
}

/// The frame's look.
pub fn frame_looks(cx: &LooksCx, mirror_tick: &mut u32) -> LooksFrame {
    let (lamps, glows) = lamps(cx);
    let mut out = LooksFrame { lamps, glows, ..Default::default() };
    if cx.fly_by || cx.shown.is_empty() {
        return out;
    }
    // The truck the cockpit view sits in is not drawn from inside it.
    if cx.view == 0 && !cx.flying {
        out.inside = Some(cx.target);
    }
    let pose = &cx.shown[cx.target];
    let watched = cx.frame.trucks.get(cx.target);
    let (w, h) = (cx.size.0.max(1) as f64, cx.size.1.max(1) as f64);
    if let Some((k, turn, eye)) = cx.seated {
        let layout = &cx.looks.cockpit_layouts[k];
        out.cockpit3d = true;
        out.centre_shift = c3::centre_row_shift() as f32;
        // The instruments for the truck's state (`update`).
        let (speed, rpm, gear) = watched.map(|t| (t.speed, t.rpm, t.gear as i64)).unwrap_or((0.0, 0.0, 1));
        let turn_of = |part: &Option<c3::Part>, degrees: &dyn Fn(&c3::Part) -> f64| {
            part.as_ref().map(|p| {
                let (axis, radians) = c3::scene_turn(p.axis, degrees(p));
                (f32s(axis), radians as f32)
            })
            .unwrap_or(([0.0, 1.0, 0.0], 0.0))
        };
        let turns = [
            turn_of(&layout.speedo, &|p| c3::speedo_degrees(p, speed)),
            turn_of(&layout.tach, &|p| c3::tach_degrees(p, rpm)),
            turn_of(&layout.wheel, &|p| c3::wheel_degrees(p, pose.steer)),
            turn_of(&layout.shifter, &|p| c3::shifter_degrees(p, gear)),
        ];
        let lit = c3::gear_index(gear);
        out.cockpit = Some(CockpitDraw {
            cockpit: k,
            truck: cx.target,
            turns,
            gear_lamp: layout.gear_lamps[lit].as_ref().and_then(|l| l.model.as_ref()).map(|_| lit),
            shift_light: c3::shift_light_lit(layout.shift_light.as_ref(), rpm) && layout.shift_light.as_ref().is_some_and(|l| l.model.is_some()),
        });
        // Its rear-view mirror, once View Forward has switched it on (`drawMirror`): where the mirror's corners fall on
        // the screen, drawn again every frame, from the eye looking back, the cab left out.
        let eye_body = layout.eye.unwrap_or(c3::DEFAULT_EYE);
        let (yaw, pitch) = cx.cockpit_look;
        if let Some(m) = layout.mirror.as_ref().filter(|m| cx.settings.mirror_on && c3::mirror_faces(Some(m), eye_body, c3::view_direction(turn + yaw, pitch))) {
            let corners = c3::on_body(&pose.matrix, pose.pos, &c3::mirror_corners(m));
            if let Some([x, y, rw, rh]) = c3::mirror_screen_rect(&corners, &eye, cx.camera.fov_deg, c3::centre_row_shift(), [w, h]) {
                let back = c3::mirror_camera(&pose.matrix, eye.position);
                let fov = c3::mirror_vertical_fov(m.zoom, rw as f64 / rh as f64);
                let camera = CameraInput { position: back.position, forward: back.forward, up: back.up, fov_deg: fov };
                out.mirror = Some(MirrorView { camera, size: [rw, rh], redraw: true, hide_cockpit: true });
                out.hud_mirror = Some(([x as f32, y as f32, rw as f32, rh as f32], [rw, rh]));
            }
        }
        return out;
    }
    // The 2D cockpit's mirror (`renderMirror`): a second view looking back from the cockpit's eye, 40 degrees high,
    // twice its window's size, drawn every other frame, the picture turned half a circle (mirrored left to right).
    let case = MirrorCase { view: cx.view, dash_mode: cx.dash_mode, mirror_on: cx.settings.mirror_on, turn: cx.turn, flying: cx.flying, cockpit3d: false };
    match cx.mirror_window.filter(|_| mirror_shown(&case)) {
        Some(win) => {
            let size = mirror_target_size(win);
            let redraw = (*mirror_tick).is_multiple_of(MIRROR_EVERY_FRAMES);
            *mirror_tick = mirror_tick.wrapping_add(1);
            let back = c3::mirror_camera(&pose.matrix, cx.camera.position);
            let camera = CameraInput { position: back.position, forward: back.forward, up: back.up, fov_deg: MIRROR_FOV_DEG };
            out.mirror = Some(MirrorView { camera, size, redraw, hide_cockpit: false });
            let (sx, sy) = (w / 640.0, h / 480.0);
            out.hud_mirror = Some(([(win[0] * sx) as f32, (win[1] * sy) as f32, (win[2] * sx) as f32, (win[3] * sy) as f32], size));
        }
        None => *mirror_tick = 0,
    }
    out
}

/// The drag tree's face for this frame (race.js: `byLane[race.drag.lane[i]] = bits`, `treeLamps.set(byLane)`), when it
/// changed since `shown`: the RGBA8 face to paint into its layer.
pub fn tree_face(looks: &RaceLooks, frame: &SimFrame, shown: &mut Option<[u32; 2]>) -> Option<Vec<u8>> {
    looks.drag_tree?;
    let drag = frame.race.as_ref()?.drag.as_ref()?;
    let mut by_lane = [0u32; 2];
    for (i, bits) in drag.lamps.iter().enumerate() {
        if let Some(slot) = drag.lane.get(i).and_then(|l| by_lane.get_mut(*l)) {
            *slot = *bits;
        }
    }
    if *shown == Some(by_lane) {
        return None;
    }
    *shown = Some(by_lane);
    Some(omc_rules::drag_tree_face::tree_face_rgba(by_lane, &looks.drag_tree_colours))
}

/// The lights the trucks' lamps throw on the ground this frame (render/weather-scene.js `applyFog`:
/// `placeHeadlightPools`): all four pools while any is lit, the spare ones put out, none while none is. As the game has
/// it a weather that lights the lamps lights every truck's ground; with "Truck lamps" each truck's own switch does.
/// `trucks` as the pools take them, `camera` the eye (game feet).
pub fn ground_pools(trucks: &[tl::PoolTruck], rich: bool, weather: i32, camera: [f64; 3]) -> Vec<omc_render::renderer::PoolLight> {
    let look = omc_rules::weather::weather_look(weather);
    let env = tl::PoolEnv { rich, headlights: look.headlights, daylight: look.light, strength: tl::POOL_STRENGTH, camera_x: camera[0], camera_z: -camera[2] };
    let (shown, slots) = tl::place_headlight_pools(trucks, &env, tl::POOL_SLOTS);
    if !shown {
        return Vec::new();
    }
    slots
        .iter()
        .map(|s| omc_render::renderer::PoolLight {
            position: f32s(s.position),
            target: f32s(s.target),
            angle: s.angle as f32,
            penumbra: tl::POOL_PENUMBRA as f32,
            distance: s.distance as f32,
            decay: 0.0,
            intensity: s.intensity as f32,
            colour: f32s(tl::POOL_COLOUR),
        })
        .collect()
}

/// A drawn truck as the pools take it (race.js: `heading: p.euler[2]`, `lit: lamps[i] === 2`, its own lamps' pool and its
/// rotation).
pub fn pool_truck(pose: &TruckPose, lamps: u8, list: &[tl::Lamp]) -> tl::PoolTruck {
    let m = &pose.matrix;
    tl::PoolTruck { pos: pose.pos, heading: m[2].atan2(m[8]), lit: lamps == 2, own_pool: true, pool: tl::headlight_pool(list), matrix: Some(pose.matrix) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(z: f64) -> TruckPose {
        TruckPose { pos: [0.0, 0.0, z], matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], axles: [(0.0, 0.0); 2], steer: 0.0, rear_steer: 0.0, tire_angles: [0.0; 4] }
    }

    #[test]
    fn the_pools_are_in_the_scene_only_while_a_lamp_is_lit() {
        let head = tl::Lamp { kind: 0, pos: [1.0, 3.0, 8.0], cone_length: 75.0, cone_base: 0.5, cone_rim: 10.0, ..Default::default() };
        let trucks = [pool_truck(&pose(40.0), 0, &[head]), pool_truck(&pose(80.0), 0, &[head])];
        // A clear day, the lamps off: no pool, nothing summed, with or without "Truck lamps".
        assert!(ground_pools(&trucks, true, 0, [0.0; 3]).is_empty());
        assert!(ground_pools(&trucks, false, 0, [0.0; 3]).is_empty());
        // Night without "Truck lamps": the game's pools on every truck, four shown.
        let night = ground_pools(&trucks, false, 7, [0.0; 3]);
        assert_eq!(night.len(), 4);
        assert_eq!(night.iter().filter(|p| p.intensity > 0.0).count(), 2);
        // "Truck lamps": a truck's own switch lights its own pool, the spares put out.
        let lit = [pool_truck(&pose(40.0), 2, &[head]), trucks[1]];
        let day = ground_pools(&lit, true, 0, [0.0; 3]);
        assert_eq!(day.len(), 4);
        assert!(day[0].intensity > 0.0 && day[0].intensity < 0.25 && day[1..].iter().all(|p| p.intensity == 0.0));
        assert!((day[0].distance - 150.0).abs() < 1e-3, "twice its cones' length");
    }
}
