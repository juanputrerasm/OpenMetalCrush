//! What a race frame draws besides the world and the trucks, as OpenMTM2's `src/ui/screens/race.js` sets it each frame:
//! the truck the cockpit view sits in left out, each truck's lamps (`drawn[i].update` with `lamps`, `night`,
//! `cockpit`: render/truck-object.js `createLamps`), the 3D cockpit's instruments (render/cockpit3d.js `update`), the
//! rear-view mirror (`renderMirror` for the 2D cockpit, `drawMirror` for the 3D one) and the drag tree's face
//! (`treeLamps.set`, render/drag-tree-lamps.js). The rules are `omc_rules`'s; this only gathers them for the renderer
//! and the HUD.

use crate::sim_thread::SimFrame;
use crate::track_scene::RaceLooks;
use omc_render::renderer::{CockpitDraw, LampDraw, LampGlow, LensDraw, MirrorView};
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
    /// The lamps on the parts that just came off, still glowing (`loose_parts`).
    pub glowing: &'a [crate::loose_parts::Glowing],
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

/// A world point in the body's game axes (the row-major body-to-world matrix's transpose), full-size feet.
fn to_body(p: &TruckPose, world: [f64; 3]) -> [f64; 3] {
    let d = sub(world, p.pos);
    let m = &p.matrix;
    [m[0] * d[0] + m[3] * d[1] + m[6] * d[2], m[1] * d[0] + m[4] * d[1] + m[7] * d[2], m[2] * d[0] + m[5] * d[1] + m[8] * d[2]].map(|v| v / p.scale)
}

fn f32s(v: [f64; 3]) -> [f32; 3] {
    v.map(|x| x as f32)
}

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

/// Record lamp output once. The renderer evaluates direction for the main camera, mirror and headset.
pub fn truck_lamps(index: usize, list: &[tl::Lamp], state: &LampState, knocks: &[Knock], clock_ms: f64, rich: Option<RichLamps>) -> Vec<LampDraw> {
    let mut out = Vec::new();
    for (k, lamp) in list.iter().enumerate() {
        let knock = knocks.get(k).copied().unwrap_or_default();
        let Some(phase) = tl::lamp_phase(lamp, state, knock, clock_ms, rich.is_some()) else { continue };
        let level = phase.level;
        let dir = phase.aim;
        let at = phase.at;
        let beacon = lamp.beacon_tone.map(|_| lamp.spin.abs() > 1e-6);
        let lens = (!state.cockpit).then(|| {
            let strength = if beacon.is_some() {
                let daylight = rich.map_or(if state.night { 0.0 } else { 1.0 }, |r| r.daylight);
                tl::BEACON_EMISSION * level * (1.0 - 0.55 * daylight.clamp(0.0, 1.0))
            } else {
                rich.map_or(level, |r| tl::lens_glow(lamp, level, r.daylight))
            };
            LensDraw { at: f32s(at), aim: f32s(dir), strength: strength as f32, mirror: lamp.pos[0] > 0.0 }
        });
        let beam = match rich {
            Some(_) if beacon.is_some() => None,
            Some(r) => (tl::throws_beam(lamp) && r.air > 0.01).then(|| (f32s(at), f32s(dir), (tl::SHAFT_INTENSITY * level * r.air) as f32)),
            None => tl::beam_shows(lamp, level, state.night).then(|| (f32s(at), f32s(dir), (tl::BEAM_INTENSITY * level) as f32)),
        };
        if lens.is_some() || beam.is_some() {
            // A lamp's own colour (`lampTone`); a kind without one glows white (`artTone` of no bitmap).
            let tone = lamp.beacon_tone.or_else(|| tl::lamp_tone(lamp)).map(f32s).unwrap_or([1.0; 3]);
            out.push(LampDraw { truck: index, lamp: k, roof: lamp.kind == 3, beacon, lens, beam, rich: rich.is_some(), tone, on: None });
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
        out.extend(truck_lamps(i, list, &state, cx.knocks.get(i).copied().unwrap_or(&[]), cx.lamp_clock_ms, rich));
        // Its parts just off: their lenses alone, where they lie, the truck's own switch and brakes lighting them.
        for g in cx.glowing.iter().filter(|g| g.truck == i) {
            out.extend(loose_lamps(g, list, &LampState { cockpit: false, ..state }, cx.lamp_clock_ms, rich));
        }
        if let Some(g) = cx.slot_models.get(i).and_then(|m| cx.looks.truck_glows.get(*m)).filter(|g| !g.is_empty()) {
            glows.extend(evo_glows(i, pose, list, g, &state, cx.camera.position, cx.lamp_clock_ms));
        }
    }
    (out, glows)
}

/// The lenses of a part that came off (truck-object.js `looseLens`), without their beams. Departure: OpenMTM2 keeps each
/// lens as bright as it last shone, seen from anywhere; here it is drawn as the truck's lamps are, by their switch now
/// and by how it faces the eye.
fn loose_lamps(g: &crate::loose_parts::Glowing, list: &[tl::Lamp], state: &LampState, clock_ms: f64, rich: Option<RichLamps>) -> Vec<LampDraw> {
    let mut lamps = truck_lamps(g.truck, list, state, &[], clock_ms, rich);
    lamps.retain(|l| g.lights.contains(&l.lamp) && l.lens.is_some());
    for l in &mut lamps {
        l.beam = None;
        l.on = Some(g.on);
    }
    lamps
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
            instruments_on: cx.lamp_switches.get(cx.target).copied().unwrap_or(0) != 0,
            cockpit: k,
            truck: cx.target,
            turns,
            sun_shadows: cx.settings.cockpit_shadows,
            // The printed selector needs the selected row even if a separate lamp model is absent.
            // Custom layouts without a lamp have an empty draw for that row.
            gear_lamp: Some(lit),
            shift_light: layout.shift_light.as_ref().is_some_and(|l| l.model.is_some())
                && if cx.target==0 && cx.frame.diesel {rpm>=4500.} else {c3::shift_light_lit(layout.shift_light.as_ref(), rpm)},
        });
        // Its rear-view mirror, once View Forward has switched it on (`drawMirror`): where the mirror's corners fall on
        // the screen, drawn again every frame, from the eye looking back, the cab left out.
        let eye_body = layout.eye.unwrap_or(c3::DEFAULT_EYE);
        let (yaw, pitch) = cx.cockpit_look;
        if let Some(m) = layout.mirror.as_ref().filter(|m| cx.settings.mirror_on && c3::mirror_faces(Some(m), eye_body, c3::view_direction(turn + yaw, pitch))) {
            let corners = c3::mirror_corners(m).map(|c| pose.place(c));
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
            vehicle: true,
            roof_only: s.roof_only,
            cabin_blocked: s.cabin_blocked,
            beacon_up: [0.0; 3],
            position: f32s(s.position),
            target: f32s(s.target),
            angle: s.angle as f32,
            penumbra: tl::POOL_PENUMBRA as f32,
            distance: s.distance as f32,
            decay: 0.0,
            intensity: s.intensity as f32,
            colour: f32s(s.colour),
        })
        .collect()
}

/// Supplementary directional roof pools, only with all the truck's lights on and with
/// Truck lamps enabled. The same pool budget/nearest sort applies as to main headlights.
pub fn roof_pool_truck(pose: &TruckPose, lamps: u8, list: &[tl::Lamp]) -> Option<tl::PoolTruck> {
    if lamps != 2 { return None; }
    let pool = tl::supplemental_roof_pool(list)?;
    Some(tl::PoolTruck { pool: Some(pool), ..pool_truck(pose, lamps, list) })
}

pub fn roof_ground_pools(trucks: &[tl::PoolTruck], rich: bool, weather: i32, camera: [f64; 3]) -> Vec<omc_render::renderer::PoolLight> {
    if !rich { return Vec::new(); }
    let mut pools = ground_pools(trucks, true, weather, camera);
    // A conservative second pool; unlike mapped individual lights this represents a whole bank.
    pools.retain(|p| p.intensity > 0.0);
    for p in &mut pools { p.intensity *= 0.5; }
    pools
}

/// Custom Patch: the projected colour of an existing animated TRK lamp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeaconLamp {
    pub lamp: usize,
    pub colour: [f64; 3],
}

const BEACON_STRENGTH: f64 = tl::POOL_STRENGTH * 0.5;
const BEACON_RANGE_FT: f32 = 95.0;
const BEACON_SLOTS: usize = 8;

/// Project the original beacon phases onto surrounding terrain, models and other trucks using the
/// same surface-light and optional ray-traced visibility path as the headlights. Do not change the
/// authored phases; each emitter retains its own colour, direction and constant energy share.
pub fn beacon_pools(pose: &TruckPose, list: &[tl::Lamp], beacons: &[BeaconLamp], state: &LampState, knocks: &[Knock], daylight: f64, clock_ms: f64) -> Vec<omc_render::renderer::PoolLight> {
    let m = &pose.matrix;
    let turn = |v: [f64; 3]| -> [f64; 3] { std::array::from_fn(|r| m[r * 3] * v[0] + m[r * 3 + 1] * v[1] + m[r * 3 + 2] * v[2]) };
    let state = LampState { cockpit: false, ..*state };
    // Use a fixed per-emitter share: when a beacon blinks off the remaining lights must not jump brighter.
    let count = beacons.len().max(1) as f64;
    beacons.iter().filter_map(|b| {
        let lamp = list.get(b.lamp)?;
        let knock = knocks.get(b.lamp).copied().unwrap_or_default();
        let phase = tl::lamp_phase(lamp, &state, knock, clock_ms, true)?;
        let level = phase.level;
        // The same emitter and rotation as the visible flash. A rotating reflector sweeps in azimuth;
        // elevation is handled by the receiving surface, not by a second down-tilted spotlight.
        let at = turn(phase.at).map(|v| v * pose.scale);
        let spinning = lamp.spin.abs() > 1e-6;
        let aim = if spinning {
            let [x, _, z] = phase.aim;
            let length = x.hypot(z);
            if length <= 1e-9 { return None; }
            [x / length, 0.0, z / length]
        } else {
            [0.0, -1.0, 0.0]
        };
        let up = if spinning { turn([0.0, 1.0, 0.0]) } else { [0.0; 3] };
        let dir = turn(aim);
        let pos: [f64; 3] = std::array::from_fn(|j| pose.pos[j] + at[j]);
        let target: [f64; 3] = std::array::from_fn(|j| pos[j] + dir[j] * 10.0);
        Some(omc_render::renderer::PoolLight {
            vehicle: true,
            roof_only: false,
            cabin_blocked: false,
            beacon_up: f32s([up[0], up[1], -up[2]]),
            position: f32s([pos[0], pos[1], -pos[2]]),
            target: f32s([target[0], target[1], -target[2]]),
            angle: if spinning { tl::BEACON_HALF_ANGLE as f32 } else { std::f32::consts::PI },
            penumbra: if spinning { 1.0 } else { 0.01 },
            distance: BEACON_RANGE_FT,
            decay: 0.0,
            intensity: (BEACON_STRENGTH * level * tl::headlight_reach(daylight) / count) as f32,
            colour: f32s(b.colour),
        })
    }).collect()
}

/// Keep a bounded number of beacon lights, prioritising those nearest the camera.
pub fn nearest_beacon_pools(mut lights: Vec<omc_render::renderer::PoolLight>, camera: [f64; 3]) -> Vec<omc_render::renderer::PoolLight> {
    let distance = |p: &omc_render::renderer::PoolLight| (f64::from(p.position[0]) - camera[0]).hypot(f64::from(p.position[2]) + camera[2]);
    lights.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
    lights.truncate(BEACON_SLOTS);
    lights
}

/// Custom Patch: dim only the projected rear lights, not their visible lenses.
const REAR_SURFACE_LIGHT_SCALE: f64 = 0.70;

/// Custom patch: rear surface lights are independent of camera-facing lens sprites.
/// Use the actual TRK lamp positions and aim down slightly to illuminate the road.
pub fn rear_pools(pose: &TruckPose, list: &[tl::Lamp], state: &LampState, knocks: &[Knock], daylight: f64, clock_ms: f64) -> Vec<omc_render::renderer::PoolLight> {
    let m = &pose.matrix;
    let turn = |v: [f64; 3]| -> [f64; 3] { std::array::from_fn(|r| m[r * 3] * v[0] + m[r * 3 + 1] * v[1] + m[r * 3 + 2] * v[2]) };
    let mut out = Vec::new();
    for (i, lamp) in list.iter().enumerate() {
        if !matches!(lamp.kind, 1 | 5) || !tl::blink_on(lamp, clock_ms) { continue; }
        let level = tl::lamp_level(lamp, &LampState { cockpit: false, ..*state });
        if level <= 0.0 { continue; }
        let knock = knocks.get(i).copied().unwrap_or_default();
        if knock.gone { continue; }
        let at = turn(knock.place(lamp)).map(|v| v * pose.scale);
        let dir = turn(knock.aim(tl::lamp_direction(std::f64::consts::PI + knock.heading, -0.55 + knock.pitch)));
        let position: [f64; 3] = std::array::from_fn(|j| pose.pos[j] + at[j]);
        let target: [f64; 3] = std::array::from_fn(|j| position[j] + dir[j] * 10.0);
        let (distance, intensity) = if lamp.kind == 5 { (45.0, 1.5) } else { (22.0, 1.2) };
        out.push(omc_render::renderer::PoolLight {
            vehicle: true,
            roof_only: false,
            cabin_blocked: false,
            beacon_up: [0.0; 3],
            position: f32s([position[0], position[1], -position[2]]),
            target: f32s([target[0], target[1], -target[2]]),
            angle: 1.35, penumbra: 1.0, distance, decay: 0.0,
            intensity: (intensity * level * REAR_SURFACE_LIGHT_SCALE * tl::headlight_reach(daylight)) as f32,
            colour: f32s(tl::lamp_tone(lamp).unwrap_or([1.0; 3])),
        });
    }
    out
}

/// A drawn truck as the pools take it: its heading, switch, main pool and rotation.
pub fn pool_truck(pose: &TruckPose, lamps: u8, list: &[tl::Lamp]) -> tl::PoolTruck {
    let m = &pose.matrix;
    let pool = tl::headlight_pool(list).map(|p| tl::HeadlightPool { pos: p.pos.map(|v| v * pose.scale), ..p });
    tl::PoolTruck { pos: pose.pos, heading: m[2].atan2(m[8]), lit: tl::main_lamps_on(lamps) && !(lamps == 1 && pool.is_some_and(|p| p.roof_only)), own_pool: true, cabin_owner: false, pool, matrix: Some(pose.matrix) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(z: f64) -> TruckPose {
        TruckPose { pos: [0.0, 0.0, z], matrix: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], axles: [(0.0, 0.0); 2], steer: 0.0, rear_steer: 0.0, tire_angles: [0.0; 4], scale: 1.0 }
    }

    #[test]
    fn beacon_surface_light_follows_original_phases_and_colours() {
        let lamp = tl::Lamp { kind: -1, pos: [1.0, 8.0, 2.0], spin: std::f64::consts::TAU, ms_on: 300.0, ms_off: 700.0, ..Default::default() };
        let beacons = [BeaconLamp { lamp: 0, colour: [1.0, 0.0, 0.0] }, BeaconLamp { lamp: 1, colour: [0.0, 0.0, 1.0] }];
        let lamps = [lamp, tl::Lamp { spin: 0.0, ..lamp }];
        let state = LampState { night: true, cockpit: true, ..Default::default() };
        let p = pose(10.0);
        let on = beacon_pools(&p, &lamps, &beacons, &state, &[], 0.0, 0.0);
        assert_eq!(on.len(), 2);
        assert_eq!(on[0].colour, [1.0, 0.0, 0.0]);
        assert_eq!(on[1].colour, [0.0, 0.0, 1.0]);
        assert!(on.iter().all(|l| l.vehicle && l.position[1] == 8.0 && l.position[2] == -12.0));
        assert!((on.iter().map(|l| f64::from(l.intensity)).sum::<f64>() - BEACON_STRENGTH).abs() < 1e-6);
        assert!(beacon_pools(&p, &lamps, &beacons, &state, &[], 0.0, 300.0).is_empty());
        assert!(beacon_pools(&p, &lamps, &beacons, &LampState::default(), &[], 0.0, 0.0).is_empty());
        let turned = beacon_pools(&p, &lamps, &beacons, &state, &[], 0.0, 250.0);
        assert!(turned[0].target[0] > on[0].target[0]);
        assert_eq!(turned[1].target, on[1].target);
    }

    #[test]
    fn beacon_lens_and_pool_share_phase_without_brightening_other_emitters() {
        let red = [1.0, 0.0, 0.0];
        let blue = [0.0, 0.0, 1.0];
        let lamp = tl::Lamp { kind: 4, pos: [1.0, 8.0, 2.0], spin: std::f64::consts::TAU, ms_on: 300.0, ms_off: 700.0, beacon_tone: Some(red), ..Default::default() };
        let lamps = [lamp, tl::Lamp { pos: [-1.0, 8.0, 2.0], ms_on: 100.0, ms_off: 900.0, beacon_tone: Some(blue), ..lamp }];
        let beacons = [BeaconLamp { lamp: 0, colour: red }, BeaconLamp { lamp: 1, colour: blue }];
        let state = LampState { lamps: 2, night: true, ..Default::default() };
        let p = pose(0.0);
        let rich = Some(RichLamps { daylight: 0.0, air: 1.0 });
        let both = beacon_pools(&p, &lamps, &beacons, &state, &[], 0.0, 0.0);
        let pools = beacon_pools(&p, &lamps, &beacons, &state, &[], 0.0, 250.0);
        let lenses = truck_lamps(0, &lamps, &state, &[], 250.0, rich);
        assert_eq!(both.len(), 2);
        assert_eq!(pools.len(), 1);
        assert_eq!(lenses.len(), 1);
        let l = lenses[0].lens.unwrap();
        assert_eq!(lenses[0].beacon, Some(true));
        assert_eq!(pools[0].colour, lenses[0].tone);
        assert_eq!(pools[0].intensity, both[0].intensity);
        assert_eq!(l.strength, tl::BEACON_EMISSION as f32);
        assert!(l.aim[0] > 0.999 && pools[0].target[0] > pools[0].position[0]);
        assert!(lenses[0].beam.is_none(), "do not add a duplicate headlight beam");
        assert!(truck_lamps(0, &lamps, &state, &[], 400.0, rich).is_empty());
        assert!(beacon_pools(&p, &lamps, &beacons, &state, &[], 0.0, 400.0).is_empty());
    }

    #[test]
    fn beacon_budget_keeps_the_eight_nearest_emitters() {
        // The camera uses game coordinates. A pool uses the opposite sign for scene Z.
        let pools = (0..10).map(|i| omc_render::renderer::PoolLight {
            position: [0.0, 8.0, -(i as f32)],
            ..Default::default()
        }).collect();
        let selected = nearest_beacon_pools(pools, [0.0, 0.0, 10.0]);
        assert_eq!(selected.len(), 8);
        assert_eq!(selected[0].position[2], -9.0);
        assert_eq!(selected[7].position[2], -2.0);
    }

    #[test]
    fn beacon_tracks_scaled_damaged_truck_and_goes_out_on_detachment() {
        let colour = [0.0, 0.0, 1.0];
        let lamps = [tl::Lamp { kind: 4, pos: [1.0, 8.0, 2.0], spin: 1.0, beacon_tone: Some(colour), ..Default::default() }];
        let beacons = [BeaconLamp { lamp: 0, colour }];
        let state = LampState { lamps: 2, ..Default::default() };
        let rich = Some(RichLamps { daylight: 1.0, air: 1.0 });
        // A half-scale truck on its side, with the lamp's panel turned a quarter turn.
        let p = TruckPose { scale: 0.5, matrix: [0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0], ..pose(10.0) };
        let hung = tl::Hung { pivot: lamps[0].pos, turn: [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0] };
        let k = Knock { shift: [0.0, 0.0, 1.0], hung: Some(hung), ..Default::default() };
        let lens = truck_lamps(0, &lamps, &state, &[k], 0.0, rich)[0].lens.unwrap();
        assert_eq!(lens.at, [2.0, 8.0, 2.0]);
        assert_eq!(lens.aim, [1.0, 0.0, 0.0]);
        let pool = beacon_pools(&p, &lamps, &beacons, &state, &[k], 1.0, 0.0)[0];
        assert_eq!(pool.position, [-4.0, 1.0, -11.0]);
        assert_eq!(pool.target, [-4.0, 11.0, -11.0]);
        assert_eq!(pool.beacon_up, [-1.0, 0.0, 0.0]);
        let gone = [Knock { gone: true, ..k }];
        assert!(truck_lamps(0, &lamps, &state, &gone, 0.0, rich).is_empty());
        assert!(beacon_pools(&p, &lamps, &beacons, &state, &gone, 1.0, 0.0).is_empty());
    }

    #[test]
    fn cockpit_hides_own_lens_but_loose_lamp_uses_part_transform_without_a_beam() {
        let lamps = [tl::Lamp { kind: 0, cone_length: 75.0, ..Default::default() }; 2];
        let lit = LampState { lamps: 2, night: true, ..Default::default() };
        let on = omc_render::Mat4::from_translation(omc_render::Vec3::X);
        let part = crate::loose_parts::Glowing { truck: 0, on, lights: vec![1] };
        for rich in [None, Some(RichLamps { daylight: 0.0, air: 1.0 })] {
            let cab = truck_lamps(0, &lamps, &LampState { cockpit: true, ..lit }, &[], 0.0, rich);
            assert_eq!(cab.len(), 2);
            assert!(cab.iter().all(|l| l.lens.is_none() && l.beam.is_some()));
            let loose = loose_lamps(&part, &lamps, &lit, 0.0, rich);
            assert_eq!(loose.len(), 1);
            assert_eq!((loose[0].lamp, loose[0].on), (1, Some(on)));
            assert!(loose[0].lens.is_some() && loose[0].beam.is_none());
            assert!(loose_lamps(&part, &lamps, &LampState::default(), 0.0, rich).is_empty());
        }
    }

    #[test]
    fn truck_lenses_keep_their_body_anchors_and_mirror_on_the_right() {
        let left = tl::Lamp { kind: 1, pos: [-2.68, 2.55, -8.59], radius: 0.85, heading: 3.0, ..Default::default() };
        let right = tl::Lamp { pos: [2.68, 2.55, -8.59], ..left };
        let state = LampState { lamps: 2, ..Default::default() };
        for rich in [None, Some(RichLamps { daylight: 0.0, air: 1.0 })] {
            let drawn = truck_lamps(0, &[left, right], &state, &[], 0.0, rich);
            assert_eq!(drawn.len(), 2);
            let (l, r) = (drawn[0].lens.expect("left lens"), drawn[1].lens.expect("right lens"));
            assert!(!l.mirror && r.mirror, "only a lamp on the body's right (x > 0) is mirrored");
            assert_eq!(l.at, [-2.68, 2.55, -8.59], "at the lamp's body position, not pulled toward the eye");
            assert_eq!(r.at, [2.68, 2.55, -8.59]);
            assert_eq!(l.aim, r.aim, "both lenses keep their TRK aim");
            assert!(l.strength > 0.0 && r.strength == l.strength);
        }
    }

    #[test]
    fn rear_lights_follow_switch_brake_and_reverse_even_in_cockpit() {
        let tail = tl::Lamp { kind: 1, pos: [2.0, 3.0, -8.0], ..Default::default() };
        let reverse = tl::Lamp { kind: 5, ..tail };
        let lamps = [tail, reverse];
        let state = LampState { lamps: 2, cockpit: true, ..Default::default() };
        let p = pose(0.0);
        let running = rear_pools(&p, &lamps, &state, &[], 0.0, 0.0);
        let braking = rear_pools(&p, &lamps, &LampState { braking: true, reverse: true, ..state }, &[], 0.0, 0.0);
        assert_eq!(running.len(), 1);
        assert_eq!(braking.len(), 2);
        assert!(braking[0].intensity > running[0].intensity * 3.0);
        let day_factor = tl::headlight_reach(0.0);
        assert!((f64::from(running[0].intensity) - 1.2 * tl::TAIL_RUNNING * day_factor * 0.7).abs() < 1e-6);
        assert!((f64::from(braking[0].intensity) - 1.2 * day_factor * 0.7).abs() < 1e-6);
        assert!((f64::from(braking[1].intensity) - 1.5 * day_factor * 0.7).abs() < 1e-6);
        assert!(braking[1].target[2] > braking[1].position[2]);
        assert!(braking[1].target[1] < braking[1].position[1]);
        assert!(rear_pools(&p, &lamps, &LampState::default(), &[], 0.0, 0.0).is_empty());
    }

    #[test]
    fn coloured_headlights_reach_the_renderer_in_races_and_replays() {
        let head = tl::Lamp { kind: 0, cone_length: 75.0, cone_base: 0.7, cone_rim: 11.0, radius: 1.25, ..Default::default() };
        let red = tl::Lamp { beam_tone: Some([1.0, 0.0, 0.0]), ..head };
        let blue = tl::Lamp { beam_tone: Some([0.0, 0.0, 1.0]), ..head };
        let p = pose(40.0);
        let state = LampState { lamps: 2, night: true, ..Default::default() };
        let draws = truck_lamps(0, &[red, blue, head], &state, &[], 0.0, Some(RichLamps { daylight: 0.0, air: 1.0 }));
        assert_eq!(draws.len(), 3);
        assert!(draws.iter().all(|d| d.beam.is_some()));
        assert_eq!(draws[0].tone, [1.0, 0.0, 0.0]);
        assert_eq!(draws[1].tone, [0.0, 0.0, 1.0]);
        assert_eq!(draws[2].tone, [1.0, 0.92, 0.8]);
        let trucks = [pool_truck(&p, 2, &[red]), pool_truck(&pose(80.0), 2, &[blue]), pool_truck(&pose(120.0), 2, &[head])];
        for rich in [false, true] {
            let pools = ground_pools(&trucks, rich, 7, [0.0; 3]);
            assert_eq!(pools[0].colour, [1.0, 0.0, 0.0]);
            assert_eq!(pools[1].colour, [0.0, 0.0, 1.0]);
            assert_eq!(pools[2].colour, f32s(tl::POOL_COLOUR));
            assert_eq!(pools[0].intensity, pools[1].intensity);
            assert_eq!(pools[1].intensity, pools[2].intensity);
            assert_eq!(pools[3].intensity, 0.0);
        }
        let replay = tl::PoolTruck { own_pool: false, matrix: None, ..trucks[0] };
        let pools = ground_pools(&[replay], true, 7, [0.0; 3]);
        assert_eq!(pools[0].colour, [1.0, 0.0, 0.0]);
        assert_eq!(pools[0].distance, tl::DEFAULT_POOL_DISTANCE as f32);
    }

    #[test]
    fn roof_and_beacon_projection_follow_the_aux_switch() {
        let head = tl::Lamp { kind: 0, pos: [1.0, 2.0, 8.0], cone_length: 75.0, cone_rim: 10.0, ..Default::default() };
        let roof = tl::Lamp { kind: 3, pos: [0.0, 8.0, 1.0], cone_length: 40.0, cone_rim: 5.0, ..Default::default() };
        let beacon = tl::Lamp { kind: 4, pos: [0.0, 8.0, 0.0], ..Default::default() };
        let list = [head, roof, beacon];
        let p = pose(40.0);
        let supplement = roof_pool_truck(&p, 2, &list).unwrap();
        let pools = roof_ground_pools(&[supplement], true, 7, [0.0; 3]);
        assert_eq!(pools.len(), 1);
        assert!(pools[0].roof_only && pools[0].intensity > 0.0);
        assert_eq!(pools[0].distance, 160.0);
        assert!(roof_ground_pools(&[supplement], false, 7, [0.0; 3]).is_empty());
        assert!(roof_pool_truck(&p, 1, &list).is_none());
        assert!(roof_pool_truck(&p, 0, &list).is_none());
        assert!(roof_pool_truck(&p, 2, &[roof]).is_none()); // no double-counting
        assert!(pool_truck(&p, 1, &list).lit);
        assert!(!pool_truck(&p, 1, &[roof]).lit);
        for level in [0, 1, 2] {
            let state = LampState { lamps: level, ..Default::default() };
            let bs = [BeaconLamp { lamp: 2, colour: [1.0, 0.0, 0.0] }];
            assert_eq!(beacon_pools(&p, &list, &bs, &state, &[], 0.0, 0.0).is_empty(), level != 2);
        }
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
        let day_strength = tl::POOL_STRENGTH * tl::headlight_reach(omc_rules::weather::weather_look(0).light);
        assert!((f64::from(day[0].intensity) - day_strength).abs() < 1e-6 && day[1..].iter().all(|p| p.intensity == 0.0));
        assert!((f64::from(day[0].distance) - head.cone_length * tl::POOL_REACH).abs() < 1e-3, "the configured pool reach");
    }
}
