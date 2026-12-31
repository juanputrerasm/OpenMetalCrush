//! A truck's lamps, the switch and the base look's rules, ported from OpenMTM2 `src/game/truck-lights.js`
//! (MONSTER_EXE_ANALYSIS.md 11b, 0x579f10 and 0x57a080): `lampsAtStart`, `toggleLamps`, `lightIntensity`, `blinkOn`,
//! `lampHeading`, `freshKnock`, `knockLamp`, `beamShows`, `lensFacesViewer`, and the base look's lens and beam as
//! src/render/truck-object.js `createLamps` draws them. The renderer evaluates the lens facing for the main camera,
//! mirror and headset. A beacon's optical flash and projected light share its phase.
//! The port's own enhanced lamps (`lampLevel`, `lensGlow`, `headlightPool`, `placeHeadlightPools`, the start gantry). Pure.

/// The lamp switch the truck starts a race with: on (2) when the weather lights the lamps.
pub fn lamps_at_start(weather_headlights: bool) -> u8 {
    if weather_headlights {
        2
    } else {
        0
    }
}

/// Whether a race in `weather` starts with every truck's lamps on: the game's lamp weathers (Dusk, Night, Pitch Black:
/// `WeatherLook::headlights`) and, OMC only (user, 2026-12-08), Foggy, Dense Fog, Rain and Snow, where the game left
/// them off. The weather's other lamp rules (the beams in the base look, the pools, the lit ground) stay the game's.
pub fn weather_lamps(weather: i32) -> bool {
    crate::weather::weather_look(weather).headlights || crate::weather::plain_weather(weather) >= 2
}

/// The Headlights key: normal trucks switch off/on. Trucks with auxiliary roof lights
/// cycle off -> all -> main headlights only -> off. Use the existing network light levels.
pub fn toggle_lamps(lamps: u8, has_aux: bool) -> u8 {
    match lamps {
        0 => 2,
        2 if has_aux => 1,
        _ => 0,
    }
}

/// The intermediate level keeps main headlights, tail lights and instruments lit.
pub fn main_lamps_on(lamps: u8) -> bool { matches!(lamps, 1 | 2) }

pub fn has_roof_lamps(lights: &[Lamp]) -> bool {
    lights.iter().any(|l| l.kind == 3)
}

/// A lamp as the rules read it (the TRK's light).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Lamp {
    pub kind: i32,
    pub pos: [f64; 3],
    pub heading: f64,
    pub pitch: f64,
    pub spin: f64,
    pub ms_on: f64,
    pub ms_off: f64,
    pub cone_length: f64,
    /// The cone's radius at the lamp and at its far end, feet (`coneBase`, `coneRim`).
    pub cone_base: f64,
    pub cone_rim: f64,
    /// The lens bitmap's radius, feet.
    pub radius: f64,
    /// Explicit coloured headlight cone art; None preserves the standard warm-white beam and pool.
    pub beam_tone: Option<[f64; 3]>,
    /// Colour from the beacon's cone or lens art, shared by its flash and surface light.
    pub beacon_tone: Option<[f64; 3]>,
}

/// What a lamp's brightness depends on: the switch, the brakes, the gear, the viewer sitting in this truck's cockpit,
/// and the weather's lamps flag.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LampState {
    pub lamps: u8,
    pub braking: bool,
    pub reverse: bool,
    pub cockpit: bool,
    pub night: bool,
}

/// Rear brake pressure above this lights a brake lamp (`0x617e80`).
pub const BRAKE_ON: f64 = 0.01;

/// `lightIntensity`: how bright a lamp is, 0 to 1.
pub fn light_intensity(light: &Lamp, s: &LampState) -> f64 {
    let on = |b: bool| if b { 1.0 } else { 0.0 };
    match light.kind {
        0 => on(main_lamps_on(s.lamps)),
        3 => on(s.lamps == 2),
        1 => {
            if s.cockpit {
                0.0
            } else if light.pos[0] == 0.0 {
                // The cab's third brake light shines only when braking.
                if s.braking {
                    if s.lamps > 0 {
                        1.0
                    } else {
                        0.6
                    }
                } else {
                    0.0
                }
            } else {
                (if s.braking { 0.6 } else { 0.0 }) + if s.lamps > 0 { 0.4 } else { 0.0 }
            }
        }
        2 => on(!s.cockpit && s.lamps > 0),
        5 => on(!s.cockpit && s.reverse),
        k if k < 0 => on(s.night),
        _ => on(s.lamps > 1),
    }
}

/// A blinking lamp (`ms_off` above 0) is on for `ms_on` of every `ms_on + ms_off` milliseconds.
pub fn blink_on(light: &Lamp, ms: f64) -> bool {
    if light.ms_off <= 0.0 {
        return true;
    }
    ms % (light.ms_on + light.ms_off) < light.ms_on
}

/// A lamp's heading at `seconds`: a beacon turns by its spin speed.
pub fn lamp_heading(light: &Lamp, seconds: f64) -> f64 {
    light.heading + light.spin * seconds
}

/// A lamp within this of the dented zone's point (feet, the current position) is knocked (MONSTER_EXE_ANALYSIS.md
/// 11b, `0x5323e0`).
pub const LAMP_KNOCK_REACH_FT: f64 = 2.0;
/// The most a knock turns a lamp's heading or pitch away from its own, and the most one knock turns it, radians (20
/// degrees).
pub const LAMP_KNOCK_RAD: f64 = 0.349066;

/// How far damage has knocked a lamp from the TRK's: its position (body axes, feet), heading and pitch (radians).
/// `Default` is a lamp not knocked yet (`freshKnock`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Knock {
    pub pos: [f64; 3],
    pub heading: f64,
    pub pitch: f64,
    /// How far a dent took the panel of the part the lamp is on (truck-object.js `fit`), body axes.
    pub shift: [f64; 3],
    /// The lamp went with the part it was on (a destructible truck's; truck-object.js `pose`: `{ gone }`).
    pub gone: bool,
    /// Its part hangs: the lamp's place and aim turn with it (`{ pivot, turn }`).
    pub hung: Option<Hung>,
}

/// How a hanging part is turned: about `pivot` (body axes, feet) by `turn` (row-major).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hung {
    pub pivot: [f64; 3],
    pub turn: [f64; 9],
}

impl Hung {
    fn turned(&self, v: [f64; 3], about: [f64; 3]) -> [f64; 3] {
        let d: [f64; 3] = std::array::from_fn(|k| v[k] - about[k]);
        std::array::from_fn(|r| about[r] + (0..3).map(|k| self.turn[r * 3 + k] * d[k]).sum::<f64>())
    }
    /// A place of the part, as it hangs.
    pub fn place(&self, at: [f64; 3]) -> [f64; 3] {
        self.turned(at, self.pivot)
    }
    /// A direction of the part, as it hangs.
    pub fn aim(&self, direction: [f64; 3]) -> [f64; 3] {
        self.turned(direction, [0.0; 3])
    }
}

impl Knock {
    /// Where the lamp is now, body axes (`hungLamp`).
    pub fn place(&self, light: &Lamp) -> [f64; 3] {
        let at = std::array::from_fn(|k| light.pos[k] + self.pos[k] + self.shift[k]);
        self.hung.map_or(at, |h| h.place(at))
    }
    /// The aim `direction`, turned with the part the lamp is on.
    pub fn aim(&self, direction: [f64; 3]) -> [f64; 3] {
        self.hung.map_or(direction, |h| h.aim(direction))
    }
}

/// The lamps still on the truck, for the light they throw together (race.js: `headlightPool` of the lamps not in
/// `lampsGone()`).
pub fn lamps_left<'a>(lights: &'a [Lamp], knocks: &[Knock]) -> std::borrow::Cow<'a, [Lamp]> {
    if knocks.iter().any(|k| k.gone) {
        lights.iter().enumerate().filter(|(i, _)| !knocks.get(*i).is_some_and(|k| k.gone)).map(|(_, l)| *l).collect::<Vec<_>>().into()
    } else {
        lights.into()
    }
}

/// `knockLamp`: one damage call on zone point `point` with the zone's direction `direction` (body axes). A lamp near it
/// turns by a random step either way, held within LAMP_KNOCK_RAD of its own aim (only a lamp with a cone), and moves
/// along the direction by up to half a foot on x and y and a fifth of that on z. `random()` is in [0, 1). Whether it
/// was near.
pub fn knock_lamp(knock: &mut Knock, light: &Lamp, point: [f64; 3], direction: [f64; 3], random: &mut dyn FnMut() -> f64) -> bool {
    let at: [f64; 3] = std::array::from_fn(|k| light.pos[k] + knock.pos[k]);
    let d2: f64 = (0..3).map(|k| (at[k] - point[k]).powi(2)).sum();
    if d2.is_nan() || d2 >= LAMP_KNOCK_REACH_FT * LAMP_KNOCK_REACH_FT {
        return false;
    }
    if light.cone_length > 0.0 {
        let mut turn = |now: f64| (now + random() * 2.0 * LAMP_KNOCK_RAD - LAMP_KNOCK_RAD).clamp(-LAMP_KNOCK_RAD, LAMP_KNOCK_RAD);
        knock.heading = turn(knock.heading);
        knock.pitch = turn(knock.pitch);
    }
    let u = random() * 0.5;
    knock.pos[0] += direction[0] * u;
    knock.pos[1] += direction[1] * u;
    knock.pos[2] += direction[2] * u * 0.2;
    true
}

/// A lamp's direction in the body's game axes: heading about the vertical, pitch up from the horizon (truck-object.js
/// `lampDirection`).
pub fn lamp_direction(heading: f64, pitch: f64) -> [f64; 3] {
    [heading.sin() * pitch.cos(), pitch.sin(), heading.cos() * pitch.cos()]
}

/// The complete animated lamp phase, in body coordinates. Both visual and projected lights use this same clock,
/// switch, blink gate, damage position, heading and pitch. An off lamp has no phase.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LampPhase {
    pub level: f64,
    pub at: [f64; 3],
    pub aim: [f64; 3],
}

pub fn lamp_phase(light: &Lamp, state: &LampState, knock: Knock, clock_ms: f64, rich: bool) -> Option<LampPhase> {
    let level = if rich { lamp_level(light, state) } else { light_intensity(light, state) };
    if knock.gone || level <= 0.0 || !blink_on(light, clock_ms) { return None; }
    Some(LampPhase {
        level,
        at: knock.place(light),
        aim: knock.aim(lamp_direction(lamp_heading(light, clock_ms / 1000.0) + knock.heading, light.pitch + knock.pitch)),
    })
}

/// Preserve the original wide surface cone. The visible rotating flash uses the same azimuthal angular profile.
pub const BEACON_HALF_ANGLE: f64 = 1.35;
/// A beacon's visible maximum emission, independent of the intensity of its projected light.
pub const BEACON_EMISSION: f64 = 6.0;

/// A rotating beacon flashes strongest as its reflector passes the viewer. Project the viewing
/// direction and the reflector into the body's horizontal plane, as in light.wgsl `pool_spot`.
pub fn beacon_flash(aim: [f64; 3], toward: [f64; 3], spinning: bool) -> f64 {
    if !spinning { return 1.0; }
    let denom = aim[0].hypot(aim[2]) * toward[0].hypot(toward[2]);
    let facing = if denom > 1e-9 { (aim[0] * toward[0] + aim[2] * toward[2]) / denom } else { 0.0 };
    // Match the surface shader's azimuthal profile exactly. The original dome art stays visible,
    // but no artificial luminous hotspot remains when the reflector points away.
    smoothstep(BEACON_HALF_ANGLE.cos(), 1.0, facing)
}

fn smoothstep(a: f64, b: f64, v: f64) -> f64 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A beam's intensity at full level (render/light-beam.js `BEAM_INTENSITY`): the base look's cone at `level` is drawn
/// at `BEAM_INTENSITY * level`.
pub const BEAM_INTENSITY: f64 = 0.14;

/// The cone shows at night for a lit lamp that has a length.
pub fn beam_shows(light: &Lamp, intensity: f64, night: bool) -> bool {
    night && intensity > 0.0 && light.cone_length > 0.0
}

/// Is the viewer (body axes) in the half space the lamp faces? Only the heading counts, as in the game.
pub fn lens_faces_viewer(light: &Lamp, viewer: [f64; 3]) -> bool {
    let (dx, dz) = (viewer[0] - light.pos[0], viewer[2] - light.pos[2]);
    dx * light.heading.sin() + dz * light.heading.cos() > 0.0
}

// The port's own lamps, with "Truck lamps" (docs/VISUALS.md, "Lamps"; game/truck-lights.js): a tail lamp that runs dim
// and brakes bright, lenses several times white so the lens flares them, beams seen by what is in the air, headlights
// that light the ground as the day lets them, and the start gantry's lamps.

/// A lit lamp's own colour, linear, by its type (`lampTone`): a headlight's warm white, a tail or brake lamp's red, a
/// reversing lamp's white; none for another kind, which keeps its art's colour.
pub fn lamp_tone(light: &Lamp) -> Option<[f64; 3]> {
    match light.kind {
        0 | 3 => Some(light.beam_tone.unwrap_or([1.0, 0.92, 0.8])),
        1 => Some([1.0, 0.045, 0.02]),
        5 => Some([1.0, 0.97, 0.92]),
        _ => None,
    }
}

/// With the lamps on and the brakes off a tail lamp burns at this share of its brake light (`TAIL_RUNNING`).
pub const TAIL_RUNNING: f64 = 0.22;

/// How bright a lamp is, 0 to 1 (`lampLevel`): as `light_intensity`, but a tail lamp runs at `TAIL_RUNNING` with the
/// switch on and burns full under the brakes, switch on or off; the cab's third lamp, on the centre line, is a brake
/// lamp only.
pub fn lamp_level(light: &Lamp, s: &LampState) -> f64 {
    if light.kind != 1 {
        return light_intensity(light, s);
    }
    if s.cockpit {
        return 0.0;
    }
    if s.braking {
        return 1.0;
    }
    if light.pos[0] == 0.0 || s.lamps == 0 {
        0.0
    } else {
        TAIL_RUNNING
    }
}

/// How brightly a lit lamp's lens glows against the screen's white (`lensGlow`): a headlight 3.5 times, a tail lamp 2.25,
/// others 3, and by day (`daylight` 1) 0.45 of that.
pub fn lens_glow(light: &Lamp, level: f64, daylight: f64) -> f64 {
    let full = match light.kind {
        0 | 3 => 3.5,
        1 => 2.25,
        _ => 3.0,
    };
    level * full * (1.0 - 0.55 * daylight.clamp(0.0, 1.0))
}

/// A weather's air from a table of them; at a time of day of its own the thicker of the two.
fn air_of(table: &[f64; 10], weather: i32) -> f64 {
    table[crate::weather::plain_weather(weather) as usize].max(table[crate::weather::dark_of(weather) as usize])
}

/// How much there is in the air to show a beam, by weather (`BEAM_AIR`).
pub const BEAM_AIR: [f64; 10] = [0.04, 0.08, 1.3, 1.7, 0.6, 0.7, 0.4, 0.5, 0.55, 0.04];
pub fn beam_air(weather: i32) -> f64 {
    air_of(&BEAM_AIR, weather)
}

/// How much there is in the air to scatter a ray-traced lamp's light, by weather (OMC only, user 2026-12-17): `BEAM_AIR`
/// is how much of the game's drawn beam shows, and as real haze its Dusk, Night and Pitch Black (half Foggy's) filled
/// a clear evening with fog lit white by every lamp. The fogs, Rain and Snow keep theirs; the dark clear weathers a clear
/// day's haze, a beam seen faintly near its lamp: at 0.1 to 0.15 Pitch Black's beams still looked like fog, which it has
/// none of (its fog is the dark, user 2026-12-18).
pub const TRACED_BEAM_AIR: [f64; 10] = [0.04, 0.08, 1.3, 1.7, 0.6, 0.7, 0.04, 0.04, 0.04, 0.04];
pub fn traced_beam_air(weather: i32) -> f64 {
    air_of(&TRACED_BEAM_AIR, weather)
}

/// How strongly a lit headlight lights the ground, against its strength in the dark (`headlightReach`).
pub fn headlight_reach(daylight: f64) -> f64 {
    (1.2 - 1.15 * daylight).clamp(0.06, 1.0)
}

/// How far past its drawn cone a lamp's light still reaches the ground, as a share of the cone's length (`POOL_REACH`).
pub const POOL_REACH: f64 = 4.0;

/// A beam as light in the air at full level and in air that shows it fully (render/light-beam.js `SHAFT_INTENSITY`).
pub const SHAFT_INTENSITY: f64 = 0.035;

/// How much of a beam shows against the weather's own light (OMC only, user 2026-12-08): a beam is light added to the
/// air, which the eye sees only against the dark. Full from Night's light (0.25, `WeatherLook::light`) down, fading
/// as the day comes up, to `BEAM_DAY_SHARE` in daylight: faint in Dusk and Rain, a trace in Foggy, Dense Fog and Snow,
/// where OpenMTM2 draws it as strong as at night.
pub const BEAM_DAY_SHARE: f64 = 0.08;
pub fn beam_contrast(daylight: f64) -> f64 {
    let dark = ((1.0 - daylight) / 0.75).clamp(0.0, 1.0);
    BEAM_DAY_SHARE + (1.0 - BEAM_DAY_SHARE) * dark.powf(1.5)
}

/// Whether a lamp throws light ahead of the truck (`throwsBeam`): a headlight or a roof lamp, with a cone.
pub fn throws_beam(light: &Lamp) -> bool {
    (light.kind == 0 || light.kind == 3) && light.cone_length > 0.0
}

/// The light a truck's own lamps throw on the ground (`headlightPool`), body game axes: from the middle of its
/// headlights (its roof lamps when it has none), along their mean aim, in a cone of half-angle `angle` that holds each
/// lamp's cone widened by how far apart the lamps stand, reaching `reach` feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadlightPool {
    pub pos: [f64; 3],
    pub dir: [f64; 3],
    pub angle: f64,
    pub reach: f64,
    pub colour: [f64; 3],
    /// This is the fallback pool for a truck with roof lamps but no main headlights.
    pub roof_only: bool,
}

/// `headlightPool`: none for a truck whose lamps throw no beam.
pub fn headlight_pool(lights: &[Lamp]) -> Option<HeadlightPool> {
    let heads = lamp_pool_for_kind(lights, 0);
    heads.or_else(|| lamp_pool_for_kind(lights, 3))
}

/// A second pool from the truck's authored roof lamps, independent of the main headlights.
pub fn supplemental_roof_pool(lights: &[Lamp]) -> Option<HeadlightPool> {
    lamp_pool_for_kind(lights, 0)?;
    lamp_pool_for_kind(lights, 3)
}

fn lamp_pool_for_kind(lights: &[Lamp], kind: i32) -> Option<HeadlightPool> {
    let roof_only = kind == 3;
    let lamps: Vec<&Lamp> = lights.iter().filter(|l| l.kind == kind && throws_beam(l)).collect();
    if lamps.is_empty() {
        return None;
    }
    let n = lamps.len() as f64;
    let pos: [f64; 3] = std::array::from_fn(|k| lamps.iter().map(|l| l.pos[k]).sum::<f64>() / n);
    let mut dir = [0.0; 3];
    for l in &lamps {
        dir[0] += l.heading.sin() * l.pitch.cos();
        dir[1] += l.pitch.sin();
        dir[2] += l.heading.cos() * l.pitch.cos();
    }
    let length = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    let length = if length > 0.0 { length } else { 1.0 };
    let dir = dir.map(|v| v / length);
    let spread = lamps.iter().map(|l| (l.pos[0] - pos[0]).hypot(l.pos[1] - pos[1])).fold(f64::NEG_INFINITY, f64::max);
    let cone_length = lamps.iter().map(|l| l.cone_length).fold(f64::NEG_INFINITY, f64::max);
    let angle = lamps.iter().map(|l| (l.cone_rim.max(l.cone_base) + spread).atan2(l.cone_length)).fold(f64::NEG_INFINITY, f64::max);
    // Custom patch: broaden the surface pool without changing the visible lamp cone or its aim.
    // Keep the existing single pool and its intensity. For mixed colours, blend the selected lamps in linear RGB.
    let colour = if lamps.iter().any(|l| l.beam_tone.is_some()) {
        std::array::from_fn(|k| lamps.iter().map(|l| l.beam_tone.unwrap_or(POOL_COLOUR)[k]).sum::<f64>() / n)
    } else {
        POOL_COLOUR
    };
    Some(HeadlightPool { pos, dir, angle: (angle * 2.5).clamp(0.85, std::f64::consts::PI / 3.0), reach: cone_length * POOL_REACH, colour, roof_only })
}

/// Custom patch: stronger surface illumination, independent of the visible beam and lens glow.
pub const POOL_STRENGTH: f64 = 7.2;
/// The scene's pools, one a truck that can be lit at once (weather-scene.js `SPOTS`).
pub const POOL_SLOTS: usize = 4;
/// The pool of the game's own lamps, the same for every truck (`DEFAULT_POOL`): its half-angle (rad) and reach (feet).
pub const DEFAULT_POOL_ANGLE: f64 = 0.85;
pub const DEFAULT_POOL_DISTANCE: f64 = 600.0;
/// Custom patch: fade the surface pool from its axis to its outer edge.
pub const POOL_PENUMBRA: f64 = 1.0;
pub const POOL_COLOUR: [f64; 3] = [1.0, 0.887_923, 0.686_685];

/// A truck as the pools see it (`placeHeadlightPools`'s `trucks`): game feet, its heading (rad), whether its lamps are
/// lit, its own pool and its body's rotation (row-major, body to world, game axes). `own_pool` false is a truck given
/// without its lamps (replay.js passes the weather's lamps alone): it takes the game's pool.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PoolTruck {
    pub pos: [f64; 3],
    pub heading: f64,
    pub lit: bool,
    pub own_pool: bool,
    /// The truck whose 3D cockpit is being drawn.
    pub cabin_owner: bool,
    pub pool: Option<HeadlightPool>,
    pub matrix: Option<[f64; 9]>,
}

/// What the pools are placed by (`placeHeadlightPools`'s `env`): "Truck lamps" (`rich`), the weather's lamps flag
/// (`headlights`), its daylight, a pool's strength in the dark, and the scene camera's x and z.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PoolEnv {
    pub rich: bool,
    pub headlights: bool,
    pub daylight: f64,
    pub strength: f64,
    pub camera_x: f64,
    pub camera_z: f64,
}

/// A pool as placed: the spot light's place and target in the scene's axes (z mirrored), half-angle, reach and
/// strength (0: put out).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PoolSlot {
    pub position: [f64; 3],
    pub target: [f64; 3],
    pub angle: f64,
    pub distance: f64,
    pub intensity: f64,
    pub colour: [f64; 3],
    pub roof_only: bool,
    /// Direct roof lamp lighting must not pass through this truck's roof into its own cockpit.
    pub cabin_blocked: bool,
}

/// `placeHeadlightPools`: whether the pools are shown (all of them while any is lit, none while none is: a shader
/// sums every pool shown) and `slots` pools, the nearest lit trucks' first, the spare ones put out. As the game has
/// it a weather that lights the lamps lights every truck's ground; with "Truck lamps" each truck's own switch does, as
/// strongly as the day leaves it to be seen (`headlight_reach`), its pool its own lamps' (none for lamps that throw no
/// beam).
pub fn place_headlight_pools(trucks: &[PoolTruck], env: &PoolEnv, slots: usize) -> (bool, Vec<PoolSlot>) {
    let on = if env.rich { trucks.iter().any(|t| t.lit) } else { env.headlights };
    let reach = if env.rich { env.strength * headlight_reach(env.daylight) } else { env.strength };
    let mut nearest: Vec<(&PoolTruck, f64)> = if on {
        trucks.iter().filter(|t| !env.rich || (t.lit && (!t.own_pool || t.pool.is_some()))).map(|t| (t, (t.pos[0] - env.camera_x).hypot(t.pos[2] + env.camera_z))).collect()
    } else {
        Vec::new()
    };
    nearest.sort_by(|a, b| a.1.total_cmp(&b.1));
    let out = (0..slots)
        .map(|i| {
            let Some((t, _)) = nearest.get(i) else { return PoolSlot::default() };
            if let (true, true, Some(pool), Some(m)) = (env.rich, t.own_pool, t.pool, t.matrix) {
                // The truck's own lamps: from their middle, along their aim, as wide and as far as their cones.
                let turn = |v: [f64; 3]| -> [f64; 3] { std::array::from_fn(|r| m[r * 3] * v[0] + m[r * 3 + 1] * v[1] + m[r * 3 + 2] * v[2]) };
                let (at, way, far) = (turn(pool.pos), turn(pool.dir), pool.reach);
                let (x, y, z) = (t.pos[0] + at[0], t.pos[1] + at[1], t.pos[2] + at[2]);
                return PoolSlot { position: [x, y, -z], target: [x + way[0] * far, y + way[1] * far, -(z + way[2] * far)], angle: pool.angle, distance: far, intensity: reach, colour: pool.colour, roof_only: pool.roof_only, cabin_blocked: t.cabin_owner && pool.roof_only };
            }
            let (fx, fz) = (t.heading.sin(), t.heading.cos());
            PoolSlot {
                position: [t.pos[0] + fx * 6.0, t.pos[1] + 3.0, -(t.pos[2] + fz * 6.0)],
                target: [t.pos[0] + fx * 90.0, t.pos[1] - 2.0, -(t.pos[2] + fz * 90.0)],
                angle: DEFAULT_POOL_ANGLE,
                distance: DEFAULT_POOL_DISTANCE,
                intensity: reach,
                colour: t.pool.map_or(POOL_COLOUR, |p| p.colour),
                roof_only: t.pool.is_some_and(|p| p.roof_only),
                cabin_blocked: t.cabin_owner && t.pool.is_some_and(|p| p.roof_only),
            }
        })
        .collect();
    (on, out)
}

/// The start gantry's light in the dark (start-lamps.js): a spot light of the lit bar's colour, `START_LAMPS.reach_ft`
/// long, of half-angle 1.15 with its edge soft all the way in (penumbra 1) and falling off with the distance (decay 1),
/// aimed from the bar's middle forward and down by `START_LIGHT_AIM` (the bar's model axes, feet).
pub const START_LIGHT_ANGLE: f64 = 1.15;
pub const START_LIGHT_AIM: [f64; 3] = [0.0, -6.0, 10.0];

/// The start gantry's lamps (`START_LAMPS`): the lit colours, the pitch and radius of the lamps on a bar, a lit lamp's
/// face and glow against white, its light in the dark and how far it reaches.
pub struct StartLamps {
    pub red: [f64; 3],
    pub green: [f64; 3],
    pub pitch_ft: f64,
    pub radius_ft: f64,
    pub face: f64,
    pub glow: f64,
    pub light: f64,
    pub reach_ft: f64,
}
pub const START_LAMPS: StartLamps = StartLamps { red: [1.0, 0.045, 0.02], green: [0.1, 1.0, 0.32], pitch_ft: 2.2, radius_ft: 0.72, face: 3.0, glow: 5.0, light: 2.2, reach_ft: 70.0 };
/// Which bar is lit (`startLampsLit`): the red through the countdown, the green from the start, as `(red, green)`.
pub fn start_lamps_lit(counting: bool) -> (f64, f64) {
    if counting {
        (1.0, 0.0)
    } else {
        (0.0, 1.0)
    }
}
/// How many lamps a bar `length_ft` long holds (`startLampCount`).
pub fn start_lamp_count(length_ft: f64) -> u32 {
    ((length_ft / START_LAMPS.pitch_ft).round() as u32).max(1)
}
/// How bright a lit start lamp's glow is against white (`startLampGlow`).
pub fn start_lamp_glow(lit: f64, daylight: f64) -> f64 {
    lit * START_LAMPS.glow * (1.0 - 0.55 * daylight.clamp(0.0, 1.0))
}

/*
  4x4 Evolution's lamp groups (EVO2_EXE_ANALYSIS.md 6.6). An Evolution truck's body model has a group per lamp lens
  (LIGHTHL and the rest). At load 4x42.exe moves each a little off the body (`0x5d6f50`) and pairs it with a TRK light
  by the light's type and side. After the body it draws each group again, added to the picture, in white at the
  light's brightness this frame (`0x5f8a40`): the lamp's level times how squarely it faces the viewer.
*/

/// The lamp groups 4x42.exe knows, in `EVO_LAMP_NUDGE`'s order.
pub const EVO_LAMP_GROUPS: [&str; 9] = ["BC", "BL", "BR", "FL", "FR", "HL", "HR", "RL", "RR"];

/// How many times `0x5f8a40` draws each group's glow (`EVO_LAMP_PASSES`): twice for the head, fog and brake lamps,
/// once for the rest.
pub fn evo_lamp_passes(group: &str) -> f64 {
    match group {
        "BC" | "RL" | "RR" => 1.0,
        _ => 2.0,
    }
}

/// A body group's lamp (`evoLampGroup`: "HL" for LIGHTHL), or None for a group that is not one.
pub fn evo_lamp_group(group_name: &str) -> Option<&'static str> {
    let upper = group_name.to_uppercase();
    let rest = upper.strip_prefix("LIGHT")?;
    EVO_LAMP_GROUPS.iter().copied().find(|g| *g == rest)
}

/// Each lamp group's light by its index in `lights` (`evoLampLights`), as `0x5d6f50` pairs them: a headlight (type 0)
/// with HL and FL left of the middle, HR and FR right of it; a brake lamp (type 1) more than 0.1 ft off the middle
/// with BL or BR, else BC; a reversing lamp (type 5) with RL or RR. A later light of the same place takes it.
pub fn evo_lamp_lights(lights: &[Lamp]) -> Vec<(&'static str, usize)> {
    let mut paired: Vec<(&'static str, usize)> = Vec::new();
    let mut set = |g: &'static str, i: usize| match paired.iter_mut().find(|(k, _)| *k == g) {
        Some(slot) => slot.1 = i,
        None => paired.push((g, i)),
    };
    for (i, light) in lights.iter().enumerate() {
        let x = light.pos[0];
        match light.kind {
            1 if x <= -0.1 || x > 0.1 => set(if x >= 0.0 { "BR" } else { "BL" }, i),
            1 => set("BC", i),
            0 if x >= 0.0 => {
                set("HR", i);
                set("FR", i);
            }
            0 => {
                set("HL", i);
                set("FL", i);
            }
            5 => set(if x >= 0.0 { "RR" } else { "RL" }, i),
            _ => {}
        }
    }
    paired
}

/// The light a lamp group is paired with (`evoLampLights(lights)[group]`).
pub fn evo_lamp_light(lights: &[Lamp], group: &str) -> Option<usize> {
    evo_lamp_lights(lights).into_iter().find(|(g, _)| *g == group).map(|(_, i)| i)
}

/// A lamp's level, 0 to 1, by `0x44cc50` (`evoLampLevel`). With the lamp switch as MTM2's (0 or 2): a headlight (types
/// 0 and 3) at 2, type 2 at 1 or more, a reversing lamp (5) in reverse, a lamp of another type at 2. A brake lamp (1)
/// off the middle runs at half and is full under the brakes; on the middle it shines only under the brakes. None from
/// the truck's own cockpit.
pub fn evo_lamp_level(light: &Lamp, s: &LampState) -> f64 {
    if light.kind < 0 {
        return if s.night { 1.0 } else { 0.0 };
    }
    if s.cockpit {
        return 0.0;
    }
    let on = |b: bool| if b { 1.0 } else { 0.0 };
    match light.kind {
        0 => on(main_lamps_on(s.lamps)),
        3 => on(s.lamps == 2),
        1 if s.braking => 1.0,
        1 => if light.pos[0] != 0.0 { 0.5 } else { 0.0 },
        2 => on(s.lamps >= 1),
        5 => on(s.reverse),
        _ => on(s.lamps >= 2),
    }
}

/// How squarely a lamp faces the viewer (`viewer` in body game axes), by `0x44cc50` (`evoLampFacing`): the share of the
/// way to the viewer that lies along the lamp's heading, not below 0. A brake or reversing lamp shows at least 0.7.
pub fn evo_lamp_facing(light: &Lamp, viewer: [f64; 3]) -> f64 {
    let d = [viewer[0] - light.pos[0], viewer[1] - light.pos[1], viewer[2] - light.pos[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let len = if len > 0.0 { len } else { 1.0 };
    let facing = ((d[0] * light.heading.sin() + d[2] * light.heading.cos()) / len).max(0.0);
    if (light.kind == 1 || light.kind == 5) && facing < 0.7 {
        0.7
    } else {
        facing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OFF: LampState = LampState { lamps: 0, braking: false, reverse: false, cockpit: false, night: false };
    const LIT: LampState = LampState { lamps: 2, night: true, ..OFF };
    fn lamp(kind: i32, x: f64) -> Lamp {
        Lamp { kind, pos: [x, 2.0, 3.0], ..Default::default() }
    }

    #[test]
    fn the_switch() {
        assert_eq!((lamps_at_start(true), lamps_at_start(false)), (2, 0));
        // Lit at the start: Foggy to Pitch Black; not in Clear nor Cloudy.
        assert_eq!((0..9).map(weather_lamps).collect::<Vec<_>>(), [false, false, true, true, true, true, true, true, true]);
        assert_eq!((toggle_lamps(0, false), toggle_lamps(2, false)), (2, 0));
        assert_eq!((toggle_lamps(0, true), toggle_lamps(2, true), toggle_lamps(1, true)), (2, 1, 0));
        let heads = LampState { lamps: 1, ..OFF };
        assert_eq!(light_intensity(&lamp(0, 1.0), &heads), 1.0);
        assert_eq!(light_intensity(&lamp(3, 1.0), &heads), 0.0);
        assert_eq!(light_intensity(&lamp(4, 1.0), &heads), 0.0);
        assert_eq!(light_intensity(&lamp(1, 1.0), &heads), 0.4);
        assert_eq!(evo_lamp_level(&lamp(0, 1.0), &heads), 1.0);
        assert_eq!(evo_lamp_level(&lamp(3, 1.0), &heads), 0.0);
    }

    #[test]
    fn intensities() {
        let head = lamp(0, 1.0);
        assert_eq!(light_intensity(&head, &OFF), 0.0);
        assert_eq!(light_intensity(&head, &LIT), 1.0);
        assert_eq!(light_intensity(&head, &LampState { cockpit: true, ..LIT }), 1.0);
        let side = lamp(1, 1.0);
        assert_eq!(light_intensity(&side, &OFF), 0.0);
        assert_eq!(light_intensity(&side, &LampState { braking: true, ..OFF }), 0.6);
        assert_eq!(light_intensity(&side, &LampState { lamps: 2, ..OFF }), 0.4);
        assert_eq!(light_intensity(&side, &LampState { braking: true, ..LIT }), 1.0);
        assert_eq!(light_intensity(&side, &LampState { braking: true, cockpit: true, ..OFF }), 0.0);
        let centre = lamp(1, 0.0);
        assert_eq!(light_intensity(&centre, &LIT), 0.0);
        assert_eq!(light_intensity(&centre, &LampState { braking: true, ..OFF }), 0.6);
        assert_eq!(light_intensity(&centre, &LampState { braking: true, ..LIT }), 1.0);
        assert_eq!(light_intensity(&lamp(5, 0.0), &LampState { reverse: true, ..OFF }), 1.0);
        assert_eq!(light_intensity(&lamp(5, 0.0), &OFF), 0.0);
        assert_eq!(light_intensity(&lamp(4, 0.0), &LIT), 1.0);
        assert_eq!(light_intensity(&lamp(4, 0.0), &OFF), 0.0);
        assert_eq!(light_intensity(&lamp(2, 0.0), &LIT), 1.0);
        assert_eq!(light_intensity(&lamp(-1, 0.0), &LampState { night: true, ..OFF }), 1.0);
    }

    #[test]
    fn blinking_spin_and_beams() {
        let blink = Lamp { ms_on: 300.0, ms_off: 700.0, ..Default::default() };
        assert!(blink_on(&blink, 100.0));
        assert!(!blink_on(&blink, 300.0));
        assert!(blink_on(&blink, 1100.0));
        assert!(blink_on(&Lamp::default(), 5000.0));
        let beacon = Lamp { heading: 1.0, spin: -std::f64::consts::TAU, ..Default::default() };
        assert_eq!(lamp_heading(&beacon, 0.25), 1.0 - std::f64::consts::FRAC_PI_2);
        let cone = Lamp { cone_length: 75.0, ..Default::default() };
        assert!(beam_shows(&cone, 1.0, true));
        assert!(!beam_shows(&cone, 1.0, false));
        assert!(lens_faces_viewer(&Lamp::default(), [0.0, 0.0, 5.0]));
        assert!(!lens_faces_viewer(&Lamp::default(), [0.0, 0.0, -5.0]));
    }

    #[test]
    fn rotating_beacon_shares_blink_gate_and_azimuth() {
        let l = Lamp { kind: 4, pos: [1.0, 8.0, 2.0], spin: std::f64::consts::TAU, ms_on: 300.0, ms_off: 700.0, ..Default::default() };
        let state = LampState { lamps: 2, ..Default::default() };
        let k = Knock { pos: [0.2, 0.0, 0.0], heading: 0.1, pitch: 0.0, ..Default::default() };
        let p = lamp_phase(&l, &state, k, 250.0, true).unwrap();
        assert_eq!(p.at, [1.2, 8.0, 2.0]);
        let dir = p.aim;
        assert_eq!(dir, lamp_direction(std::f64::consts::FRAC_PI_2 + 0.1, 0.0));
        assert!((beacon_flash(dir, dir, true) - 1.0).abs() < 1e-9);
        assert!((beacon_flash(dir, dir.map(|x| -x), true) - 0.0).abs() < 1e-9);
        assert_eq!(beacon_flash(dir, dir.map(|x| -x), false), 1.0);
        assert!(lamp_phase(&l, &state, k, 300.0, true).is_none());
        assert!(lamp_phase(&l, &LampState::default(), k, 0.0, true).is_none());
        assert_eq!(lamp_phase(&l, &state, k, 250.0, false), Some(p));
    }

    // tests/lamp-knock.test.mjs
    const HEADLIGHT: Lamp = Lamp { kind: 0, pos: [1.0, 3.0, 8.0], heading: 0.0, pitch: 0.0, spin: 0.0, ms_on: 0.0, ms_off: 0.0, cone_length: 75.0, cone_base: 0.0, cone_rim: 0.0, radius: 0.5, beam_tone: None, beacon_tone: None };

    #[test]
    fn a_lamp_near_the_zone_turns_and_moves_one_farther_is_left_alone() {
        let mut knock = Knock::default();
        assert!(knock_lamp(&mut knock, &HEADLIGHT, [1.0, 3.0, 9.9], [1.0, 1.0, -1.0], &mut || 0.75));
        assert!((knock.heading - 0.5 * LAMP_KNOCK_RAD).abs() < 1e-9);
        assert!((knock.pitch - 0.5 * LAMP_KNOCK_RAD).abs() < 1e-9);
        let pos = knock.pos.map(|v| (v * 1e4).round() / 1e4);
        assert_eq!(pos, [0.375, 0.375, -0.075]);
        let mut far = Knock::default();
        assert!(!knock_lamp(&mut far, &HEADLIGHT, [1.0, 3.0, 10.5], [1.0, 1.0, -1.0], &mut || 0.5));
        assert_eq!(far, Knock::default());
    }

    #[test]
    fn knocks_build_up_but_the_aim_never_strays_past_20_degrees() {
        let mut knock = Knock::default();
        for _ in 0..20 {
            knock_lamp(&mut knock, &HEADLIGHT, [1.0, 3.0, 8.0], [0.0; 3], &mut || 0.999);
        }
        assert!((knock.heading - LAMP_KNOCK_RAD).abs() < 1e-9 && (knock.pitch - LAMP_KNOCK_RAD).abs() < 1e-9);
        let mut tail = Knock::default();
        let lamp = Lamp { pos: [0.0, 3.0, -8.0], ..Default::default() };
        knock_lamp(&mut tail, &lamp, [0.0, 3.0, -8.0], [0.0, 1.0, 0.0], &mut || 0.5);
        assert_eq!(tail.heading, 0.0);
        assert_eq!(tail.pos[1], 0.25);
    }

    #[test]
    fn a_tail_lamp_runs_dim_with_the_lamps_on_and_burns_full_under_the_brakes() {
        let side = Lamp { kind: 1, pos: [-3.0, 2.0, -9.0], ..Default::default() };
        let centre = Lamp { kind: 1, pos: [0.0, 5.0, -6.0], ..Default::default() };
        let lit = LampState { lamps: 2, ..OFF };
        assert_eq!(TAIL_RUNNING, 0.22);
        assert_eq!(lamp_level(&side, &OFF), 0.0);
        assert_eq!(lamp_level(&side, &lit), TAIL_RUNNING);
        assert_eq!(lamp_level(&side, &LampState { braking: true, ..OFF }), 1.0);
        assert_eq!(lamp_level(&side, &LampState { braking: true, ..lit }), 1.0);
        assert_eq!(lamp_level(&centre, &lit), 0.0);
        assert_eq!(lamp_level(&centre, &LampState { braking: true, ..OFF }), 1.0);
        assert_eq!(lamp_level(&side, &LampState { braking: true, cockpit: true, ..lit }), 0.0);
        for kind in [0, 2, 3, 5] {
            let lamp = Lamp { kind, ..Default::default() };
            for state in [OFF, lit, LampState { reverse: true, ..lit }] {
                assert_eq!(lamp_level(&lamp, &state), light_intensity(&lamp, &state), "type {kind}");
            }
        }
    }

    #[test]
    fn a_lamp_glows_in_its_own_colour_far_brighter_than_white() {
        let [r, g, b] = lamp_tone(&Lamp { kind: 1, ..Default::default() }).unwrap();
        assert!(r > 0.9 && g < 0.1 && b < 0.1);
        for kind in [0, 3] {
            let t = lamp_tone(&Lamp { kind, ..Default::default() }).unwrap();
            assert!(t[2] < t[0], "warm");
        }
        assert!(lamp_tone(&Lamp { kind: 5, ..Default::default() }).unwrap().iter().all(|c| *c > 0.9));
        assert_eq!(lamp_tone(&Lamp { kind: 2, ..Default::default() }), None);
        let head = Lamp { kind: 0, ..Default::default() };
        let tail = Lamp { kind: 1, ..Default::default() };
        assert!(lens_glow(&head, 1.0, 0.0) > lens_glow(&tail, 1.0, 0.0) && lens_glow(&tail, 1.0, 0.0) > 1.0);
        assert!(lens_glow(&head, 1.0, 1.0) < lens_glow(&head, 1.0, 0.1));
        assert!(lens_glow(&tail, TAIL_RUNNING, 0.0) < lens_glow(&tail, 1.0, 0.0) / 3.0);
        assert_eq!(lens_glow(&head, 0.0, 0.0), 0.0);
    }

    #[test]
    fn a_beam_is_seen_by_what_is_in_the_air_and_the_pools_as_the_day_lets_them() {
        const { assert!(BEAM_AIR[3] > BEAM_AIR[2] && BEAM_AIR[2] > BEAM_AIR[5] && BEAM_AIR[5] > BEAM_AIR[4]) };
        for dark in [6, 7, 8] {
            assert!(BEAM_AIR[dark] > BEAM_AIR[0] * 5.0 && BEAM_AIR[dark] < BEAM_AIR[2]);
        }
        const { assert!(BEAM_AIR[0] <= 0.05 && BEAM_AIR[1] < 0.1) };
        assert_eq!(beam_air(99), BEAM_AIR[0]);
        // Traced, the fogs, Rain and Snow as drawn; the dark clear weathers a haze well under the drawn beam's.
        for w in [2, 3, 4, 5] {
            assert_eq!(TRACED_BEAM_AIR[w], BEAM_AIR[w]);
        }
        for dark in [6, 7, 8] {
            assert!(TRACED_BEAM_AIR[dark] <= BEAM_AIR[dark] * 0.3 && TRACED_BEAM_AIR[dark] >= BEAM_AIR[0]);
        }
        assert_eq!(traced_beam_air(99), TRACED_BEAM_AIR[0]);
        assert_eq!(headlight_reach(0.0), 1.0);
        // Against the dark in full, faint in Dusk's and Rain's light, a trace in the day's.
        assert_eq!(beam_contrast(0.25), 1.0);
        assert_eq!(beam_contrast(0.015), 1.0);
        assert!((0.4..0.65).contains(&beam_contrast(0.5)));
        assert!(beam_contrast(0.9) < 0.15 && beam_contrast(1.0) == BEAM_DAY_SHARE);
        assert!(headlight_reach(1.0) > 0.0 && headlight_reach(1.0) < 0.1);
    }

    #[test]
    fn the_start_gantry_red_through_the_countdown_and_green_from_the_start() {
        assert_eq!(start_lamps_lit(true), (1.0, 0.0));
        assert_eq!(start_lamps_lit(false), (0.0, 1.0));
        assert_eq!(start_lamp_count(13.2), 6);
        assert_eq!(start_lamp_count(0.5), 1);
        assert!(start_lamp_glow(1.0, 1.0) < start_lamp_glow(1.0, 0.0));
    }

    fn trk(kind: i32, x: f64) -> Lamp {
        Lamp { kind, pos: [x, 2.0, 8.7], pitch: -0.1745, cone_length: 75.0, cone_base: 0.7, cone_rim: 11.0, ..Default::default() }
    }
    const DAY: PoolEnv = PoolEnv { rich: true, headlights: false, daylight: 1.0, strength: 2.4, camera_x: 0.0, camera_z: 0.0 };
    fn truck(pos: [f64; 3], heading: f64, lit: bool) -> PoolTruck {
        PoolTruck { pos, heading, lit, own_pool: true, cabin_owner: false, pool: None, matrix: None }
    }

    #[test]
    fn headlights_and_roof_lamps_with_a_cone_throw_a_beam() {
        assert!(throws_beam(&Lamp { kind: 0, cone_length: 40.0, ..Default::default() }));
        assert!(throws_beam(&Lamp { kind: 3, cone_length: 40.0, ..Default::default() }));
        assert!(!throws_beam(&Lamp { kind: 0, ..Default::default() }));
        assert!(!throws_beam(&Lamp { kind: 1, cone_length: 40.0, ..Default::default() }));
    }

    #[test]
    fn switching_the_headlights_on_puts_a_pool_on_the_ground_shown_together_and_hidden_together() {
        // The pool's own lamps aside (none here: the base look's pool), by day with the switch off nothing is shown.
        let mut t = truck([10.0, 4.0, 20.0], 0.0, false);
        t.pool = headlight_pool(&[trk(0, 0.0)]);
        let env = PoolEnv { rich: false, headlights: true, ..DAY };
        let (on, slots) = place_headlight_pools(&[t], &PoolEnv { headlights: false, ..env }, 4);
        assert!(!on && slots.iter().all(|s| s.intensity == 0.0));
        let (on, slots) = place_headlight_pools(&[t], &env, 4);
        assert!(on);
        assert_eq!(slots[0].intensity, 2.4);
        assert!(slots[1..].iter().all(|s| s.intensity == 0.0));
        // Thrown forward from just ahead of the truck; the scene's z is the game's mirrored.
        assert_eq!(slots[0].position, [10.0, 7.0, -26.0]);
        assert_eq!(slots[0].target, [10.0, 2.0, -110.0]);
        // "Truck lamps": the truck's own switch, as strongly as the day lets it be seen.
        t.matrix = Some([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
        let (on, slots) = place_headlight_pools(&[t], &DAY, 4);
        assert!(!on && slots[0].intensity == 0.0);
        t.lit = true;
        let (on, slots) = place_headlight_pools(&[t], &DAY, 4);
        assert!(on);
        assert_eq!(slots[0].intensity, 2.4 * headlight_reach(1.0));
    }

    #[test]
    fn the_pools_light_the_nearest_trucks_and_without_truck_lamps_only_a_weather_that_lights_the_lamps() {
        let base = [truck([0.0, 0.0, 300.0], 0.0, true), truck([0.0, 0.0, 40.0], std::f64::consts::FRAC_PI_2, true), truck([0.0, 0.0, 80.0], 0.0, false)];
        let (_, slots) = place_headlight_pools(&base, &PoolEnv { rich: false, headlights: true, daylight: 0.25, ..DAY }, 2);
        assert_eq!((slots[0].intensity, slots[1].intensity), (2.4, 2.4));
        assert!((slots[0].position[0] - 6.0).abs() < 1e-9);
        assert_eq!(slots[1].position[2], -86.0);
        let (on, slots) = place_headlight_pools(&base, &PoolEnv { rich: false, headlights: false, ..DAY }, 2);
        assert!(!on && slots.iter().all(|s| s.intensity == 0.0));
        // With "Truck lamps", an unlit truck and one whose lamps throw no beam light no ground.
        let (_, slots) = place_headlight_pools(&base, &PoolEnv { daylight: 0.0, ..DAY }, 2);
        assert!(slots.iter().all(|s| s.intensity == 0.0));
    }

    #[test]
    fn a_trucks_pool_is_its_own_lamps() {
        let roof = Lamp { kind: 3, pos: [0.0, 5.0, -0.5], cone_length: 40.0, cone_rim: 3.0, ..trk(3, 0.0) };
        let tail = Lamp { kind: 1, cone_length: 0.0, ..trk(1, 3.0) };
        let lights = [trk(0, -2.4), trk(0, 2.4), roof, tail];
        let pool = headlight_pool(&lights).unwrap();
        assert!(pool.pos.iter().zip([0.0, 2.0, 8.7]).all(|(a, b)| (a - b).abs() < 1e-9));
        assert!((pool.dir[1] - (-0.1745f64).sin()).abs() < 1e-9 && pool.dir[2] > 0.98);
        assert!((pool.angle - 0.85).abs() < 1e-9);
        assert_eq!(pool.reach, 300.0);
        assert!(!pool.roof_only);
        assert_eq!(headlight_pool(&[roof]).unwrap().reach, 160.0);
        assert!(headlight_pool(&[roof]).unwrap().roof_only);
        let extra = supplemental_roof_pool(&lights).unwrap();
        assert!(extra.roof_only);
        assert_eq!(extra, headlight_pool(&[roof]).unwrap());
        assert!(supplemental_roof_pool(&[roof]).is_none());
        assert!(headlight_pool(&[tail]).is_none() && headlight_pool(&[]).is_none());
        // Placed by the truck's rotation: turned to face +x, it throws along +x from its own lamps.
        let turned = [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0];
        let t = PoolTruck { pos: [100.0, 10.0, 50.0], heading: std::f64::consts::FRAC_PI_2, lit: true, own_pool: true, cabin_owner: false, pool: Some(pool), matrix: Some(turned) };
        let (_, slots) = place_headlight_pools(&[t], &PoolEnv { daylight: 0.0, ..DAY }, 1);
        let p = slots[0].position;
        assert!((p[0] - 108.7).abs() < 1e-9 && (p[1] - 12.0).abs() < 1e-9 && (p[2] + 50.0).abs() < 1e-9);
        assert!(slots[0].target[0] > 200.0);
        assert_eq!((slots[0].angle, slots[0].distance), (pool.angle, 300.0));
        // A replay's truck, given without its lamps, takes the game's pool 6 ft ahead of it.
        let (_, slots) = place_headlight_pools(&[PoolTruck { own_pool: false, pool: None, ..t }], &PoolEnv { daylight: 0.0, ..DAY }, 1);
        assert_eq!((slots[0].intensity, slots[0].angle), (2.4, DEFAULT_POOL_ANGLE));
    }

    #[test]
    fn roof_pools_shield_only_the_seated_trucks_cockpit() {
        let roof = Lamp { kind: 3, pos: [0.0, 5.0, 0.0], cone_length: 40.0, cone_rim: 3.0, ..trk(3, 0.0) };
        let own = PoolTruck { cabin_owner: true, pool: headlight_pool(&[roof]), matrix: Some([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]), ..truck([0.0; 3], 0.0, true) };
        let other = PoolTruck { cabin_owner: false, pos: [10.0, 0.0, 0.0], ..own };
        let head = PoolTruck { pool: headlight_pool(&[trk(0, 0.0)]), pos: [20.0, 0.0, 0.0], ..own };
        for rich in [true, false] {
            let (_, slots) = place_headlight_pools(&[own, other, head], &PoolEnv { rich, headlights: true, camera_x: 0.0, camera_z: 0.0, daylight: 0.0, ..DAY }, 4);
            assert_eq!(slots.iter().map(|s| s.cabin_blocked).collect::<Vec<_>>(), [true, false, false, false]);
            assert!(slots[..3].iter().all(|s| s.intensity > 0.0));
        }
    }

    /// game/truck-lights.js's 4x4 Evolution lamp groups (tests/truck-lights.test.mjs).
    #[test]
    fn evolution_lamp_groups_pair_light_and_glow() {
        assert_eq!(evo_lamp_group("LightHL"), Some("HL"));
        assert_eq!(evo_lamp_group("LIGHTX"), None);
        assert_eq!(evo_lamp_group("BODY"), None);
        let lamp = |kind: i32, x: f64, heading: f64| Lamp { kind, pos: [x, 1.0, if kind == 0 { 5.0 } else { -5.0 }], heading, ..Default::default() };
        let lights = [lamp(0, -2.0, 0.0), lamp(0, 2.0, 0.0), lamp(1, -2.0, std::f64::consts::PI), lamp(1, 0.0, std::f64::consts::PI), lamp(5, 1.0, std::f64::consts::PI)];
        assert_eq!(evo_lamp_light(&lights, "HL"), Some(0));
        assert_eq!(evo_lamp_light(&lights, "FR"), Some(1));
        assert_eq!(evo_lamp_light(&lights, "BL"), Some(2));
        assert_eq!(evo_lamp_light(&lights, "BC"), Some(3));
        assert_eq!(evo_lamp_light(&lights, "RR"), Some(4));
        assert_eq!(evo_lamp_light(&lights, "RL"), None);
        let on = LampState { lamps: 2, ..Default::default() };
        assert_eq!(evo_lamp_level(&lights[0], &on), 1.0);
        assert_eq!(evo_lamp_level(&lights[0], &LampState::default()), 0.0);
        assert_eq!(evo_lamp_level(&lights[2], &LampState::default()), 0.5);
        assert_eq!(evo_lamp_level(&lights[3], &LampState::default()), 0.0);
        assert_eq!(evo_lamp_level(&lights[3], &LampState { braking: true, ..Default::default() }), 1.0);
        assert_eq!(evo_lamp_level(&lights[0], &LampState { cockpit: true, ..on }), 0.0);
        // Straight ahead of a headlight it faces in full, behind it not at all; a brake lamp always shows 0.7.
        assert!((evo_lamp_facing(&lights[0], [-2.0, 1.0, 50.0]) - 1.0).abs() < 1e-9);
        assert_eq!(evo_lamp_facing(&lights[0], [-2.0, 1.0, -50.0]), 0.0);
        assert_eq!(evo_lamp_facing(&lights[2], [-2.0, 1.0, 50.0]), 0.7);
        assert_eq!((evo_lamp_passes("HL"), evo_lamp_passes("RL")), (2.0, 1.0));
    }
}
