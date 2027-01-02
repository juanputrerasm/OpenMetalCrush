//! The player's preferences. Ports OpenMTM2 `src/app/settings.js`: every setting with its default, the migration of
//! settings stored by any earlier version, the options file Options (Data) exports and imports, and the three presets.
//!
//! Pure: no IO. The app stores the JSON in the platform's config folder (`openmetalcrush/src/storage.rs`). The JSON is
//! OpenMTM2's own shape (its keys, its values), so a file exported by OpenMTM2 reads here and one written here reads
//! there. What OpenMetalCrush does not port keeps its place in `extra` untouched: the browser-only settings
//! (`touchControls`, `offline`, `installTipSeen`, `copyVideos`; docs/PARITY.md) and keys of a newer release.
//!
//! The one desktop addition is `mounts` (stored as `omcMounts`): the install folder and the add-on archives as paths,
//! the desktop's counterpart of OpenMTM2's OPFS copy, which is never exported in an options file.
//!
//! A stored value of the wrong type, or a choice that is not one, takes the default, as an unknown `aa` or `graphics`
//! does in OpenMTM2.

use crate::aa::AaChoice;
use crate::extension_settings::{extension_setting_defaults, migrate_extension_settings};
use crate::graphics::{write_flags, GraphicsChoice, GRAPHICS_PRESETS};
use crate::mounts::Mounts;
use crate::visuals::VISUAL_OPTIONS;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The settings' format, stored with them and with an export (`SETTINGS_VERSION`).
/// Options' Evo forest model distance, feet: its default (the fixed distance before), least, most and step.
pub const EVO_FOREST_MODEL_FT: u32 = 512;
pub const EVO_FOREST_MODEL_FT_MIN: u32 = 128;
pub const EVO_FOREST_MODEL_FT_MAX: u32 = 4096;
pub const EVO_FOREST_MODEL_FT_STEP: u32 = 64;

/// OMC's preferred Options dialog height, in logical (egui) points. The display clamps the actual height.
pub const OPTIONS_DEFAULT_HEIGHT: u32 = 708;

pub const SETTINGS_VERSION: u32 = 17;
/// The format name an exported options file carries (`OPTIONS_FILE_FORMAT`).
pub const OPTIONS_FILE_FORMAT: &str = "openmtm2-options";

crate::choice_enum! {
    /// Smooth textures (Options, Display): `look`.
    pub enum Look { Enhanced = "enhanced", Classic = "classic" }
}
crate::choice_enum! {
    /// The gauges' speed unit.
    pub enum Units { Mph = "mph", Kph = "kph" }
}
crate::choice_enum! {
    /// The menus: classic where the archives hold their art (`mounts::GameFeatures`) unless Modern is picked.
    pub enum Skin { Auto = "auto", Classic = "classic", Modern = "modern" }
}
crate::choice_enum! {
    /// A stick's steering curve (Community Patch 3's models).
    pub enum SteerModel { Original = "original", Expo = "expo" }
}
crate::choice_enum! {
    /// A gamepad's steering: the game's joystick mode, or its gamepad mode where the stick presses the keys.
    pub enum PadSteeringSetting { Analog = "analog", Digital = "digital" }
}
crate::choice_enum! {
    /// A gamepad's throttle and brake (`PAD_PEDALS`).
    pub enum PadPedalsSetting { Triggers = "triggers", Stick = "stick", Both = "both" }
}
crate::choice_enum! {
    /// How the computer trucks drive (`AI_BEHAVIOURS`).
    pub enum AiBehaviour { Omtm2 = "omtm2", Physics = "physics", Mtm2 = "mtm2", Mtm1 = "mtm1", Evo = "evo" }
}
crate::choice_enum! {
    /// Player rescue timing. Both choices follow the same route.
    pub enum HeliResponse { Fast = "fast", Classic = "classic" }
}
crate::choice_enum! {
    /// The course map: OpenMTM2's strip or MTM2's own.
    pub enum MapStyle { Openmtm2 = "openmtm2", Classic = "classic" }
}
crate::choice_enum! {
    /// The chase mirror's size.
    pub enum ChaseMirrorSize { Original = "original", Small = "small" }
}
crate::choice_enum! {
    /// The CommPatch4 physics' collisions.
    pub enum Cp4Collision { Triangles = "triangles", Classic = "classic" }
}
crate::choice_enum! {
    /// CART Precision Racing's Skill Level under its physics.
    pub enum CprSkill { Rookie = "rookie", Intermediate = "intermediate", Professional = "professional" }
}
crate::choice_enum! {
    /// OMC only (user, 2026-11-29; not in OpenMTM2): the graphics API on Windows. Auto is Vulkan (user 2026-12-10), then
    /// Direct3D 12 where it fails; a pick falls back to the other when the driver cannot open it. macOS always runs Metal.
    pub enum GraphicsApi { Auto = "auto", Dx12 = "dx12", Vulkan = "vulkan" }
}
crate::choice_enum! {
    /// How the fly-by camera is flown (`game/fly-camera.js` `FLY_SCHEMES`).
    pub enum FlyControls { Traxx = "traxx", Tv = "tv", Hb = "hb" }
}
crate::choice_enum! {
    /// The physics a race runs under (`PHYSICS_MODELS`).
    pub enum Physics {
        Auto = "auto", Track = "track", Omtm2 = "omtm2", Mtm2 = "mtm2", Cp4 = "cp4", Mtm1 = "mtm1", Evo2 = "evo2", Evo1 = "evo1", Cpr = "cpr",
    }
}

impl AiBehaviour {
    /// The name Options shows (`AI_BEHAVIOUR_NAMES`).
    pub fn label(self) -> &'static str {
        match self {
            AiBehaviour::Omtm2 => "OMTM2",
            AiBehaviour::Physics => "Same as physics",
            AiBehaviour::Mtm2 => "MTM2",
            AiBehaviour::Mtm1 => "MTM1",
            AiBehaviour::Evo => "EVO",
        }
    }
}

impl FlyControls {
    /// `FLY_SCHEME_NAMES`.
    pub fn label(self) -> &'static str {
        match self {
            FlyControls::Traxx => "Traxx",
            FlyControls::Tv => "Terminal Velocity",
            FlyControls::Hb => "Hellbender",
        }
    }
}

impl PadSteeringSetting {
    pub fn input(self) -> crate::input::drive::PadSteering {
        match self {
            PadSteeringSetting::Analog => crate::input::drive::PadSteering::Analog,
            PadSteeringSetting::Digital => crate::input::drive::PadSteering::Digital,
        }
    }
}

impl PadPedalsSetting {
    pub fn input(self) -> crate::input::gamepad::PadPedals {
        crate::input::gamepad::PadPedals::parse(self.as_str())
    }
}

/// A physics model as Options and the console list it: its name and what it does.
pub struct PhysicsModel {
    pub id: Physics,
    pub label: &'static str,
    pub note: &'static str,
}

pub const PHYSICS_MODELS: [PhysicsModel; 9] = [
    PhysicsModel { id: Physics::Auto, label: "Auto (by vehicle)", note: "The model of the player's vehicle's game, on any track: 4x4 Evolution 2 or 4x4 Evolution for their vehicles, CART Precision Racing for its cars, Monster Truck Madness for MTM1 trucks, OpenMTM2 for the rest on MTM2 and 4x4 Evolution tracks (Monster Truck Madness 2 on other games' tracks)" },
    PhysicsModel { id: Physics::Track, label: "Auto (by track)", note: "The model of the track's game: 4x4 Evolution 2 or 4x4 Evolution on their tracks, CART Precision Racing on its tracks, Monster Truck Madness on MTM1 tracks, OpenMTM2 on the rest" },
    PhysicsModel { id: Physics::Omtm2, label: "OpenMTM2", note: "Monster Truck Madness 2's, with the port's own additions: on a track made for Community Patch 4, its placed models collide by their triangles, so the trucks drive on the streets, decks and ramps they are built of" },
    PhysicsModel { id: Physics::Mtm2, label: "Monster Truck Madness 2", note: "The 1998 game's" },
    PhysicsModel { id: Physics::Cp4, label: "CommPatch4", note: "Community Patch 4's: MTM2's trucks on a fixed 25 Hz tick (100 Hz online), props that collide by their own shapes instead of their boxes, a gentler suspension, computer trucks that grip 30% harder offline" },
    PhysicsModel { id: Physics::Mtm1, label: "Monster Truck Madness", note: "The 1996 game's: tires that touch throw trucks twice as hard, water stops a truck, no deep water, weather does not change the grip, no crash damage, and its own drag rules" },
    PhysicsModel { id: Physics::Evo2, label: "4x4 Evolution 2", note: "The 2001 game's vehicle model: each Evo vehicle on its own engine, gears, springs and tires; others on MTM2's figures. Airborne vehicles fall at 1.75 g, the centre of gravity sits 2 ft forward, hard steering at speed loosens the rear" },
    PhysicsModel { id: Physics::Evo1, label: "4x4 Evolution", note: "The 2000 game's vehicle model, as Evo 2's but floatier in the air, with the centre of gravity at the middle and bodies that slide further on the ground" },
    PhysicsModel { id: Physics::Cpr, label: "CART Precision Racing", note: "The 1998 game's car model for its cars: six gears, springs and dampers from the Garage's setup, grip that falls with the load, wings that press the car down; other vehicles on MTM2's model. The torque curve and the wings' figures are the port's" },
];

/// A physics model by id (`physicsModel`); an unknown id is MTM2's.
pub fn physics_model(id: &str) -> &'static PhysicsModel {
    PHYSICS_MODELS.iter().find(|m| m.id.as_str() == id).unwrap_or(&PHYSICS_MODELS[3])
}

/// The model a race runs (`resolvePhysics`): Auto (by vehicle) the player's vehicle's game (its `<GAME>:<file>` name) on
/// any track, so an MTM2 truck on a 4x4 Evolution track runs OpenMTM2's, not Evo's (user 2026-12-15: on Evo's model its
/// torque spun the wheels at the rev limit); every other setting on a 4x4 Evolution track that game's; elsewhere the
/// setting, Track the track's game (`"EVO2"`, `"MTM1"`...). Either Auto picks OpenMTM2's where it would pick MTM2's on
/// an MTM2 track or, by vehicle, on an Evo track. Never Auto or Track.
pub fn resolve_physics(id: Physics, vehicle: Option<&str>, track_game: Option<&str>) -> Physics {
    let by_game = |game: &str| match game {
        "EVO2" => Physics::Evo2,
        "EVO1" => Physics::Evo1,
        "MTM1" => Physics::Mtm1,
        "CPR" => Physics::Cpr,
        _ => Physics::Mtm2,
    };
    let track = track_game.unwrap_or("").to_uppercase();
    let evo_track = track == "EVO1" || track == "EVO2";
    if evo_track && id != Physics::Auto {
        return by_game(&track);
    }
    if id != Physics::Auto && id != Physics::Track {
        return id;
    }
    let game = if id == Physics::Track {
        track.clone()
    } else {
        // `/^([A-Z0-9]+):/i` on the vehicle's name.
        let v = vehicle.unwrap_or("");
        match v.split_once(':') {
            Some((g, _)) if !g.is_empty() && g.chars().all(|c| c.is_ascii_alphanumeric()) => g.to_uppercase(),
            _ => String::new(),
        }
    };
    let picked = by_game(&game);
    if picked == Physics::Mtm2 && (track.is_empty() || track == "MTM2" || evo_track) {
        Physics::Omtm2
    } else {
        picked
    }
}

/// How a race's computer trucks drive (`resolveAiBehaviour`): the setting, or with Same as physics the one of the
/// race's physics model; OMTM2 for anything else.
pub fn resolve_ai_behaviour(setting: AiBehaviour, physics: Physics) -> AiBehaviour {
    if setting != AiBehaviour::Physics {
        return setting;
    }
    match physics {
        Physics::Omtm2 => AiBehaviour::Omtm2,
        Physics::Mtm1 => AiBehaviour::Mtm1,
        Physics::Mtm2 | Physics::Cp4 | Physics::Cpr => AiBehaviour::Mtm2,
        Physics::Evo1 | Physics::Evo2 => AiBehaviour::Evo,
        _ => AiBehaviour::Omtm2,
    }
}

/// The `tileOverlap` a track build takes (`tileOverlapOf`): `Some(false)` with Terrain overlap off; `None` (each track
/// as its own game drew it) with "No overlap on MTM1 tracks" on; `Some(true)` otherwise.
pub fn tile_overlap_of(s: &Settings) -> Option<bool> {
    if !s.terrain_overlap {
        return Some(false);
    }
    if s.mtm1_no_overlap {
        None
    } else {
        Some(true)
    }
}

/// Community Patch 4's Normal-Terrain and Normal-Water Strength sliders, percent (`CP4_NORMAL_STRENGTH`).
pub const CP4_NORMAL_STRENGTH_MIN: f64 = 0.0;
pub const CP4_NORMAL_STRENGTH_MAX: f64 = 300.0;
pub const CP4_NORMAL_STRENGTH_STEP: f64 = 5.0;

/// What the track build needs of Community Patch 4's hotfix options (`cp4NormalsOf`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cp4Normals {
    pub terrain_always: bool,
    pub terrain_strength: f64,
    pub water_always: bool,
    pub water_strength: f64,
}

/// Which parts of a track's own ambience are used (`txvAmbienceOf`; Options, Advanced, OMTM2).
pub fn txv_ambience_of(s: &Settings) -> crate::ambience::AmbienceParts {
    crate::ambience::AmbienceParts { sky: s.txv_sky, image: s.txv_sky_image, fog: s.txv_fog }
}

pub fn cp4_normals_of(s: &Settings) -> Cp4Normals {
    let percent = |v: f64| if v.is_finite() { v.clamp(CP4_NORMAL_STRENGTH_MIN, CP4_NORMAL_STRENGTH_MAX) } else { 100.0 };
    Cp4Normals {
        terrain_always: s.cp4_terrain_normal_always,
        terrain_strength: percent(s.cp4_terrain_normal_strength),
        water_always: s.cp4_water_normal_always,
        water_strength: percent(s.cp4_water_normal_strength),
    }
}

/// The languages the app's own wording comes in (`LANGUAGES`), in Setup's order.
pub const LANGUAGES: [(&str, &str); 2] = [("en", "English"), ("es", "Espa\u{f1}ol")];

/// The app language for the system's preferred ones (`detectLanguage`): the first the app has, else English.
pub fn detect_language<S: AsRef<str>>(preferred: &[S]) -> &'static str {
    for tag in preferred {
        let id = tag.as_ref().to_lowercase();
        let id = id.split(['-', '_']).next().unwrap_or("");
        if let Some((lang, _)) = LANGUAGES.iter().find(|(l, _)| *l == id) {
            return lang;
        }
    }
    "en"
}

/// The language in force (`languageOf`): the saved one, or the system's.
pub fn language_of<S: AsRef<str>>(s: &Settings, preferred: &[S]) -> &'static str {
    match s.language.as_deref().and_then(|l| LANGUAGES.iter().find(|(id, _)| *id == l)) {
        Some((id, _)) => id,
        None => detect_language(preferred),
    }
}

/// The weather a race starts in: one of the nine, or at random (a track may not allow it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherChoice {
    Fixed(u32),
    Random,
}

impl Default for WeatherChoice {
    fn default() -> Self {
        WeatherChoice::Fixed(0)
    }
}

impl Serialize for WeatherChoice {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            WeatherChoice::Fixed(n) => s.serialize_u32(*n),
            WeatherChoice::Random => s.serialize_str("random"),
        }
    }
}

impl<'de> Deserialize<'de> for WeatherChoice {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::String(s) if s == "random" => Ok(WeatherChoice::Random),
            Value::Number(n) if n.as_u64().is_some_and(|v| v <= 8) => Ok(WeatherChoice::Fixed(n.as_u64().unwrap_or(0) as u32)),
            other => Err(serde::de::Error::custom(format!("not a weather: {other}"))),
        }
    }
}

/// Multiplayer (docs/MULTIPLAYER.md): the classic helper, the room servers, the chat.
/// Options' "Night sky brightness" range and "Night glow" top, percent of OMC's own (`Settings::night_sky`,
/// `Settings::night_glow`).
pub const NIGHT_SKY_RANGE: (u32, u32) = (0, 400);
pub const NIGHT_GLOW_MAX: u32 = 150;
/// Headlight ray length is stored as an absolute percentage of the original 0.8.1 shaft.
/// The Options slider displays the extension above this original length (0 to +50%).
pub const HEADLIGHT_RAY_LENGTH_MIN: u32 = 100;
pub const HEADLIGHT_RAY_LENGTH_MAX: u32 = 150;

/// Custom Patch: independently tune surface reach and visible beam length for each driving lamp bank.
/// Percentages are relative to the 0.8.1 renderer, except width (0 native, 100 broad individual cones)
/// and beacon intensity (50 is the original beacon's half-headlight strength).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LightingSettings {
    pub headlight_range: u32,
    pub headlight_width: u32,
    pub beam_length: u32,
    pub beam_softness: u32,
    pub roof_light_range: u32,
    pub roof_light_width: u32,
    pub roof_beam_length: u32,
    pub roof_beam_brightness: u32,
    pub roof_beam_softness: u32,
    pub combine_roof_lights: bool,
    pub beacon_intensity: u32,
}

impl Default for LightingSettings {
    fn default() -> Self {
        Self { headlight_range: 100, headlight_width: 0, beam_length: 100, beam_softness: 0, roof_light_range: 100, roof_light_width: 0, roof_beam_length: 100, roof_beam_brightness: 0, roof_beam_softness: 0, combine_roof_lights: false, beacon_intensity: 50 }
    }
}

impl LightingSettings {
    pub const fn modern() -> Self {
        // The 2.81 ground reach is the same 4x TRK length; retain that reach and widen the individual headlight cones.
        // Keep the R8 full headlight beam length and reach; soften its shaft, and extend/brighten the roof bank.
        Self { headlight_range: 100, headlight_width: 100, beam_length: 100, beam_softness: 100, roof_light_range: 3000, roof_light_width: 50, roof_beam_length: 3000, roof_beam_brightness: 100, roof_beam_softness: 50, combine_roof_lights: false, beacon_intensity: 50 }
    }

    pub fn clamped(self) -> Self {
        Self {
            headlight_range: self.headlight_range.clamp(100, 200),
            headlight_width: self.headlight_width.min(100),
            beam_length: self.beam_length.clamp(HEADLIGHT_RAY_LENGTH_MIN, HEADLIGHT_RAY_LENGTH_MAX),
            beam_softness: self.beam_softness.min(100),
            roof_light_range: self.roof_light_range.clamp(100, 3000),
            roof_light_width: self.roof_light_width.min(100),
            roof_beam_length: self.roof_beam_length.clamp(50, 3000),
            roof_beam_brightness: self.roof_beam_brightness.min(100),
            roof_beam_softness: self.roof_beam_softness.min(100),
            combine_roof_lights: self.combine_roof_lights,
            beacon_intensity: self.beacon_intensity.min(100),
        }
    }

    pub fn range_scale(self) -> f32 { self.headlight_range.clamp(100, 200) as f32 / 100.0 }
    pub fn width_mix(self) -> f32 { self.headlight_width.min(100) as f32 / 100.0 }
    pub fn beam_length_scale(self) -> f32 { self.beam_length.clamp(HEADLIGHT_RAY_LENGTH_MIN, HEADLIGHT_RAY_LENGTH_MAX) as f32 / 100.0 }
    /// Soften the visible shafts down to 20% without reducing the light falling on surfaces.
    pub fn beam_alpha(self) -> f32 { 1.0 - 0.8 * self.beam_softness.min(100) as f32 / 100.0 }
    pub fn roof_range_scale(self) -> f32 { self.roof_light_range.clamp(100, 3000) as f32 / 100.0 }
    pub fn roof_width_mix(self) -> f32 { self.roof_light_width.min(100) as f32 / 100.0 }
    pub fn roof_beam_length_scale(self) -> f32 { self.roof_beam_length.clamp(50, 3000) as f32 / 100.0 }
    /// Visible air brightness relative to an unsoftened main headlight.
    pub fn roof_beam_strength_ratio(self) -> f32 {
        let t = self.roof_beam_brightness.min(100) as f32 / 100.0;
        0.303 + (3.0 - 0.303) * t
    }
    /// Surface power relative to each authored lamp's native 0.8.1 strength.
    /// Keep Default exactly native, and apply the same relative intensity adjustment as the rays.
    pub fn roof_surface_scale(self) -> f32 { self.roof_beam_strength_ratio() / 0.303 }
    pub fn roof_beam_alpha(self) -> f32 { 1.0 - 0.8 * self.roof_beam_softness.min(100) as f32 / 100.0 }
    pub fn beacon_scale(self) -> f32 { self.beacon_intensity.min(100) as f32 / 50.0 }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NetSettings {
    pub helper_port: u16,
    pub helper_token: String,
    pub last_host: String,
    pub server_url: String,
    /// The room servers used, newest first (app/net.js `rememberServer`); a stored list's other entries left out.
    #[serde(deserialize_with = "string_list")]
    pub recent_servers: Vec<String>,
    pub latency_display: bool,
    /// "all", "team" or "off"; an older save's true or false (the game's networkChatFlag) reads as "all" or "off".
    #[serde(deserialize_with = "chat_mode")]
    pub chat: String,
    pub chat_lines: u32,
    pub chat_fade_s: u32,
    /// Only the strings of a stored list (`chatSettings` filters the rest).
    #[serde(deserialize_with = "string_list")]
    pub muted: Vec<String>,
    pub allow_missing_trucks: bool,
    pub classic_kind: String,
    pub cp3_port: u16,
    pub cp4_cross_play: bool,
    /// Keys a newer release adds, kept as they are.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `settings.net.chat`: a mode, or the game's old switch.
fn chat_mode<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Bool(false) => "off".into(),
        Value::String(s) => s,
        _ => "all".into(),
    })
}

/// A list of names, its other entries left out.
fn string_list<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(a) => a.into_iter().filter_map(|v| v.as_str().map(String::from)).collect(),
        _ => Vec::new(),
    })
}

impl Default for NetSettings {
    fn default() -> Self {
        NetSettings {
            helper_port: 47650,
            helper_token: String::new(),
            last_host: String::new(),
            server_url: String::new(),
            recent_servers: Vec::new(),
            latency_display: true,
            chat: "all".into(),
            chat_lines: 6,
            chat_fade_s: 8,
            muted: Vec::new(),
            allow_missing_trucks: true,
            classic_kind: "dplay".into(),
            cp3_port: 2350,
            cp4_cross_play: false,
            extra: Map::new(),
        }
    }
}

/// Which source to prefer for ambiguous sound filenames. Automatic uses
/// the requesting vehicle or track's sound context; each sample may fall back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SoundPreference {
    #[default]
    Auto,
    Mtm,
    Evo,
}

/// The volumes, 0 to 1, and the switches of the Sound page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SoundSettings {
    pub master: f64,
    pub effects: f64,
    pub music: f64,
    pub muted: bool,
    /// Community Patch 3: the announcer on a surround system's centre speaker.
    pub centre_commentary: bool,
    pub file_preference: SoundPreference,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for SoundSettings {
    fn default() -> Self {
        SoundSettings { master: 1.0, effects: 1.0, music: 0.8, muted: false, centre_commentary: true, file_preference: SoundPreference::Auto, extra: Map::new() }
    }
}

/// One place of the Drag weekend's field: a driver and a truck, "" for the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DragEntry {
    pub name: String,
    pub truck: String,
}

/// Every setting, as `DEFAULT_SETTINGS` lists them. The JSON keys are OpenMTM2's (camelCase of the field names).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub version: u32,
    pub look: Look,
    /// The camera view the race starts in (the exe's modes 0 to 9): Chase Far.
    pub view: u32,
    pub units: Units,
    pub dashboard: bool,
    pub finder: bool,
    pub replay_free_look: bool,
    /// The classic course map: 0 off, 1 places, 2 truck names, 3 driver names.
    pub minimap: u32,
    /// MONSTER.INI detailLevel: boxes with a higher priority are not drawn.
    pub detail_level: u32,
    /// 0 Rookie, 1 Intermediate, 2 Professional.
    pub difficulty: u32,
    pub laps: u32,
    /// OMC remembers explicit race length edits by track file (minutes for Summit Rumble).
    pub track_lengths: BTreeMap<String, u32>,
    pub weather: WeatherChoice,
    pub time_of_day: crate::weather::TimeOfDay,
    pub opponents: u32,
    pub net: NetSettings,
    pub opponent_trucks: Vec<String>,
    pub game_mode: String,
    /// The shipped extensions' settings, by extension id (`extension_settings`).
    pub extensions: Map<String, Value>,
    /// Imported extensions' settings a truck has of its own: by extension id, .TRK file and key.
    pub extension_trucks: Map<String, Value>,
    /// The extensions switched off in the Extension Manager, built in or imported, by id.
    pub disabled_extensions: Vec<String>,
    pub team_picks: Map<String, Value>,
    /// A `.LOC` from the install that rewords the game's text, "" for the standard wording.
    pub wording: String,
    pub skin: Skin,
    /// OMC's local Options window height. Saved independently of the options draft.
    pub options_window_height: u32,
    pub pod_window_height: u32,
    pub developer: bool,
    pub sound: SoundSettings,
    pub commentary: bool,
    pub text_commentary: bool,
    pub commentary_truck_names: bool,
    pub cp3_commentary: bool,
    pub menu_music: bool,
    pub intro_videos: bool,
    pub result_videos: bool,
    pub kooky_horn: bool,
    pub crash_damage: bool,
    pub loose_wheels: bool,
    pub loose_wheels_repair_s: u32,
    pub auto_shift: bool,
    pub steering_response: u32,
    pub steer_model: SteerModel,
    pub steer_range: u32,
    pub steer_expo: u32,
    pub steer_speed_sens: u32,
    pub pad_steering: PadSteeringSetting,
    pub pad_dead_zone: u32,
    pub pad_rumble: bool,
    pub pad_rumble_strength: u32,
    pub pad_rumble_level: u8,
    pub pad_pedals: PadPedalsSetting,
    /// A steering wheel and its pedals (`input::wheel`).
    pub wheel: crate::input::wheel::WheelSettings,
    /// Marks settings with independently bindable right-stick directions, including explicit unassignments.
    pub pad_axis_bindings: bool,
    /// Key code overrides by action (`input::bindings`).
    pub bindings: BTreeMap<String, Vec<String>>,
    pub ai_behaviour: AiBehaviour,
    pub checkpoint_heli: bool,
    pub heli_response: HeliResponse,
    /// The Camera key's views: an id of `cameras::CAMERA_SYSTEMS`.
    pub camera_system: String,
    pub inertia_lens: bool,
    pub map_checkpoint: bool,
    pub map_line_width: f64,
    pub map_transparency: f64,
    pub map_style: MapStyle,
    pub open_map_mode: u32,
    /// The OpenMTM2 map's zoom, one of render/open-map.js `OPEN_MAP_ZOOMS` (0.1 to 4).
    pub open_map_zoom: f64,
    pub names: u32,
    pub name_transparency: f64,
    /// Every in-game text in OpenMTM2's own font (Russo One) instead of an installed game's bitmap fonts; on by default
    /// from v0.8.0 (settings version 17), off in the classic presets.
    pub system_font: bool,
    /// Open Driver Check-in at launch instead of the Start screen. Off by default (Options, Advanced, OMTM2).
    pub skip_start_screen: bool,
    /// Enter full screen when a race starts and return to a window after it, unless the menus were already full screen
    /// (Options, Display; off by default).
    pub auto_fullscreen: bool,
    /// OMC only (user, 2026-12-03; not in OpenMTM2): the race HUD's text size, percent (`options_lists::hud_text_scale`):
    /// the timing board, the gauges' figures, the drive mode and the loading board. The version mark keeps its size.
    pub hud_text_size: u32,
    pub solo_chat: bool,
    pub caption_bar: bool,
    pub shift_in_auto: bool,
    /// Gamepad button overrides by action (`input::pad_bindings`).
    pub pad_bindings: BTreeMap<String, Vec<usize>>,
    pub hd_weather: bool,
    pub mtm1_trucks_apart: bool,
    pub mtm1_particles: bool,
    /// A version 6 track's own sky colours, sky picture and haze (.TXV) in Clear weather (`txv_ambience_of`; Advanced, OMTM2).
    pub txv_sky: bool,
    pub txv_sky_image: bool,
    pub txv_fog: bool,
    pub original_backdrops: bool,
    pub mtm1_sounds: bool,
    /// A `.TR2` truck's own engine and gear change sounds (Advanced, OMTM2).
    pub truck_engine_sounds: bool,
    pub mtm1_earth_sky: bool,
    pub terrain_overlap: bool,
    pub mtm1_no_overlap: bool,
    pub vsync: bool,
    pub aa: AaChoice,
    pub fps_limit: bool,
    pub fps_limit_value: u32,
    pub opponent_fps: u32,
    pub ai_speed: u32,
    /// The same in drag races and in Summit Rumbles, None as `ai_speed` (CP4 beta 0.56; game/ai-speed.js).
    pub ai_speed_drag: Option<u32>,
    pub ai_speed_rumble: Option<u32>,
    /// And on the tracks it was set for (Computer Opponents), by track key.
    pub track_ai_speeds: BTreeMap<String, u32>,
    pub timing_hud: bool,
    pub fps_counter: bool,
    pub short_view_cycle: bool,
    pub short_views: Vec<u32>,
    pub camera_clearance: bool,
    /// "Follow the slope" (OMC's own, user 2026-12-07): the chase camera keeps its angle to the truck up and down
    /// hills, as Wreckfest's does; off, MTM2's camera, level with the horizon. Hill Following's Standard
    /// (`hill_following`), the default until 2026-12-25.
    pub camera_follow_slope: bool,
    /// Hill Following's Aggressive: the chase camera reads the road ahead. On by default and in the OpenMTM2 preset, off in
    /// the classic ones (user 2026-12-25).
    pub advanced_follow_hill: bool,
    /// Balanced blends Standard and Aggressive. Keep the old advanced flag for older settings readers.
    pub balanced_follow_hill: bool,
    pub drag_roster: Vec<DragEntry>,
    pub drag_roster_size: u32,
    pub ai_names: Vec<String>,
    pub z_mode_cameras: bool,
    pub full_autopilot: bool,
    pub cpr_skill: CprSkill,
    pub free_look: bool,
    /// Mouse wheel zoom is independent of mouse look.
    pub mouse_wheel_zoom: bool,
    pub mouse_wheel_zoom_reverse: bool,
    /// Shift + wheel is a separate optical FOV control.
    pub mouse_wheel_fov_zoom: bool,
    /// Shared keyboard/gamepad Look Back behavior for each camera group.
    pub momentary_cockpit_look_back: bool,
    pub momentary_external_look_back: bool,
    pub free_look_invert: bool,
    pub free_look_hold: bool,
    pub free_look_drag: bool,
    pub chase_fov: f64,
    pub camera_tilt_swap: bool,
    pub chase_mirror: bool,
    pub chase_mirror_size: ChaseMirrorSize,
    pub mirror_on: bool,
    pub cockpit_look: bool,
    pub cp4_collision: Cp4Collision,
    /// Community Patch 4 beta 0.56's Accurate Hit Spin (`[Game] hitSpin`, off there too): props turn as where they were
    /// hit says, under the OpenMTM2 and CommPatch4 physics (a host rule online).
    pub cp4_hit_spin: bool,
    pub cp4_substeps_offline: bool,
    pub cp4_shadow_shells: bool,
    /// The trees and grass of a track's .VEG and 4x4 Evolution's trees cast the sun's shadow in the shadow maps (the rays'
    /// is `rt_vegetation_shadows`). From the next race.
    pub cp4_vegetation_shadows: bool,
    pub cp4_waterfalls: bool,
    pub cp4_waterfall_droplets: bool,
    pub cp4_terrain_normal_always: bool,
    pub cp4_terrain_normal_strength: f64,
    pub cp4_water_normal_always: bool,
    pub cp4_ground_box_detail: bool,
    pub cp4_normal_map_strength: f64,
    pub cp4_water_normal_strength: f64,
    // Community Patch 4 beta 0.55's race rules (OpenMTM2 docs/CP4_EXE_ANALYSIS.md 24), each off by default (Advanced, CP4).
    pub cp4_drag_no_heli: bool,
    pub cp4_drag_stay_crashed: bool,
    pub cp4_drag_sideways_dq: bool,
    pub cp4_heli_segment_start: bool,
    pub cp4_cpu_self_right: bool,
    pub cp4_low_speed_neutral: bool,
    /// Beta 0.56 hotfix 5: the player's flip count-down keeps running through bounces shorter than 1 s (OpenMTM2
    /// docs/CP4_056_HOTFIX5.md; a host rule online).
    pub cp4_flip_hold: bool,
    pub race_line: bool,
    pub drag_beams: bool,
    pub cpx_walls: bool,
    pub drag_split_screen: bool,
    pub ai_horn: bool,
    pub ai_yee_haw: bool,
    pub ai_sfx_reduce: bool,
    pub camera_tilt: Map<String, Value>,
    pub z_mode_zoom: f64,
    /// Independently adjustable race lens, using the original Z zoom units.
    pub camera_fov_zoom: f64,
    pub camera_zoom: Map<String, Value>,
    /// Each view's turn round the truck (View Left, View Right), radians, kept for the next races (OMC; user
    /// 2026-12-07): `{ [view]: number }` as `camera_tilt`.
    pub camera_turn: Map<String, Value>,
    pub auto_stage: bool,
    pub dust_effects: bool,
    pub tire_tracks: bool,
    pub water_splash: bool,
    /// Top-crush cars dent where the tires press them and throw bits, dust and steam (`car_crush`, `crush_effects`;
    /// OpenMTM2 `realisticCrush`); off, the game's two-frame model.
    pub realistic_crush: bool,
    /// OMC only (user, 2026-12-08; not in OpenMTM2): the trucks pick up mud, dust and snow off the ground they run on and
    /// get wet in the rain and in water (`truck_grime`). On by default; off in the classic presets.
    pub truck_grime: bool,
    pub water_reflections: bool,
    pub truck_reflections: bool,
    pub sparks: bool,
    pub dust_amount: u32,
    pub grey_dust: bool,
    /// OMC only (user, 2026-12-04; not in OpenMTM2, which always has it): MTM2's blimp flies the course on Circuit and
    /// Rally tracks at detail level 2 or more (`blimp`). Off, it is not there and its hum is not heard.
    pub mtm2_blimp: bool,
    pub spark_amount: u32,
    pub sonic_trucks: bool,
    pub default_opponents: u32,
    /// OMC only (user, 2026-12-05): Options, Advanced, MTM2's own length for a Circuit (laps), a Rally (laps) and a
    /// Summit Rumble (minutes), each used in place of the track's (`catalog::default_laps`) while its switch is on.
    pub default_circuit_laps_on: bool,
    pub default_circuit_laps: u32,
    pub default_rally_laps_on: bool,
    pub default_rally_laps: u32,
    pub default_summit_minutes_on: bool,
    pub default_summit_minutes: u32,
    pub start_place: u32,
    pub render_scale: f64,
    /// OMC only (user, 2026-11-28; not in OpenMTM2): the driver's compiled shaders kept in a file between runs, where
    /// the graphics backend has a pipeline cache (Vulkan).
    pub pipeline_cache: bool,
    pub graphics_api: GraphicsApi,
    /// OMC desktop graphics additions (not in OpenMTM2): GTAO screen-space ambient occlusion, screen-space reflections
    /// for reflective water and rain puddles, temporal upscaling (TAAU) with per-object motion vectors and native
    /// history accumulation, and RCAS sharpening intensity (0 to 100 percent).
    pub ambient_occlusion: bool,
    pub screen_space_reflections: bool,
    pub taau: bool,
    pub sharpness: u32,
    /// OMC desktop graphics additions (not in OpenMTM2), on graphics cards with hardware ray tracing: the sun's shadow,
    /// the reflections on water, puddles, glossy paint and shiny materials, the ambient occlusion, one-bounce global
    /// illumination and the lamps' shadows by rays (omc-render rt.rs, docs/RAY_TRACING.md). Each is off by default and
    /// takes effect from the next race.
    pub rt_shadows: bool,
    pub rt_reflections: bool,
    #[serde(alias = "rtAo")]
    pub rt_ambient_occlusion: bool,
    pub rt_gi: bool,
    /// Zero keeps the legacy algorithm. V2 quality ranges from 1 through 4.
    pub rt_gi_quality: u8,
    pub rt_lamp_shadows: bool,
    /// The trees and grass stand in the way of the shadows', the ambient occlusion's and the bounced light's rays; off,
    /// only the reflections see them. On by default, it does nothing without one of the parts above.
    pub rt_vegetation_shadows: bool,
    /// OMC desktop graphics additions (not in OpenMTM2): the realistic sky in place of the game's painted one, and the
    /// weather's clouds in it at a quality step (0 none to 3 High; omc-rules `sky`, docs/SKY.md). Off by default, from
    /// the next race.
    pub realistic_sky: bool,
    pub cloud_quality: u32,
    /// The clouds' cover and size (user, 2026-12-17): "Random clouds" rolls both afresh each race (`sky::cloud_shape`);
    /// off, "Cloud cover" (percent of the sky, for the weathers with heaps: the decks of the fogs, Rain, Snow and Pitch
    /// Black keep theirs) and "Cloud size" (percent of the weather's heaps).
    pub random_clouds: bool,
    pub cloud_cover: u32,
    pub cloud_size: u32,
    /// How bright the realistic sky is at Night and Pitch Black, percent of OMC's own (omc-render
    /// `light_rig::real_sky_shade`), 0 to 400 (user, 2026-12-18).
    pub night_sky: u32,
    /// How strongly bright paint glows at Dusk, Night and Pitch Black, percent of OMC's own (omc-render
    /// `light_rig::DARK_GLOW`): the lamps' light on models and the lens's glow, 0 to 150 (user, 2026-12-18).
    pub night_glow: u32,
    pub lighting: LightingSettings,
    /// OMC desktop graphics addition (not in OpenMTM2; user, 2026-12-13): with Reflective water, the water mirrors the
    /// world in its plane as a picture of its own, broken up by the waves, its wave crests let the light through, its
    /// shallows show the bed and the light the waves focus on it, and foam runs in to the shore (omc-render
    /// water_surface.rs, docs/WATER.md). On by default, so it is Enhanced graphics' water wherever Reflective water is on
    /// (High, Max, Setup's Enhanced; user, 2026-12-13); the game's own picture has no Reflective water. From the next
    /// race.
    pub realistic_water: bool,
    /// OMC desktop graphics additions (not in OpenMTM2): physically based material layers over stock models, trucks
    /// and terrain (omc-rules `materials`, docs/PBR_MATERIALS.md). Off by default, from the next race.
    pub pbr_materials: bool,
    pub pbr_auto_maps: bool,
    pub pbr_material_strength: u32,
    pub pbr_packs: Vec<String>,
    pub texture_size: u32,
    pub draw_cells: u32,
    pub backdrops: bool,
    pub sun_flare: bool,
    pub evo_particles: bool,
    /// A 4x4 Evolution vehicle's oil, water, fuel and boost over its drive mode (`evo_engine`; the port's own figures).
    pub evo_engine_counters: bool,
    pub evo_forest: bool,
    /// How near a 4x4 Evolution forest chunk's nearest edge must be for its trees to be drawn as models, feet; beyond
    /// it they are flat pictures (cards). 512 was the fixed distance (`FOREST_MODEL_FT`); user 2026-12-15.
    pub evo_forest_model_ft: u32,
    pub evo_life: bool,
    pub evo_grass: bool,
    pub evo_grass_range: u32,
    pub terrain_detail: bool,
    pub reflections: bool,
    pub track_filter: String,
    pub track_type: Option<String>,
    pub track_filter_open: bool,
    pub track_type_open: bool,
    pub show_hidden_tracks: bool,
    pub graphics: GraphicsChoice,
    pub terrain_smoothing: bool,
    pub enhanced_water: bool,
    pub volumetric_weather: bool,
    pub weather_amount: u32,
    pub rain_puddles: bool,
    pub snow_cover: bool,
    pub ground_detail: bool,
    pub ground_box_grain: bool,
    pub natural_light: bool,
    pub glossy_paint: bool,
    pub lens_effects: bool,
    pub truck_lamps: bool,
    pub rich_particles: bool,
    pub replay_effects: bool,
    pub physics: Physics,
    pub fly_controls: FlyControls,
    /// One of `LANGUAGES` by id; `None` until Setup picks it from the system's.
    pub language: Option<String>,
    /// Headset mode preferences (`vr::settings`, OpenMTM2 `game/vr/settings.js`).
    pub vr: crate::vr::settings::VrSettings,
    /// The desktop's install folder and add-on archives, as paths (never exported).
    #[serde(rename = "omcMounts")]
    pub mounts: Mounts,
    /// What is not ported (the browser-only settings) or comes from a newer release, kept as stored.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: SETTINGS_VERSION,
            look: Look::Enhanced,
            view: 2,
            units: Units::Mph,
            dashboard: true,
            finder: true,
            replay_free_look: false,
            minimap: 0,
            detail_level: 2,
            difficulty: 1,
            laps: 3,
            track_lengths: BTreeMap::new(),
            weather: WeatherChoice::Fixed(0),
            time_of_day: Default::default(),
            opponents: 3,
            net: NetSettings::default(),
            opponent_trucks: Vec::new(),
            game_mode: "default".into(),
            extensions: extension_setting_defaults(),
            extension_trucks: Map::new(),
            disabled_extensions: Vec::new(),
            team_picks: Map::new(),
            wording: String::new(),
            skin: Skin::Auto,
            options_window_height: OPTIONS_DEFAULT_HEIGHT,
            pod_window_height: OPTIONS_DEFAULT_HEIGHT,
            developer: false,
            sound: SoundSettings::default(),
            commentary: true,
            text_commentary: false,
            commentary_truck_names: false,
            cp3_commentary: false,
            menu_music: true,
            intro_videos: true,
            result_videos: true,
            kooky_horn: false,
            crash_damage: true,
            loose_wheels: false,
            loose_wheels_repair_s: 8,
            auto_shift: true,
            steering_response: 10,
            steer_model: SteerModel::Original,
            steer_range: 90,
            steer_expo: 100,
            steer_speed_sens: 35,
            pad_steering: PadSteeringSetting::Analog,
            pad_dead_zone: 12,
            pad_rumble: true,
            pad_rumble_strength: 70,
            pad_rumble_level: 3,
            pad_pedals: PadPedalsSetting::Triggers,
            wheel: Default::default(),
            pad_axis_bindings: true,
            bindings: BTreeMap::new(),
            ai_behaviour: AiBehaviour::Omtm2,
            checkpoint_heli: false,
            heli_response: HeliResponse::Fast,
            camera_system: "omtm2".into(),
            inertia_lens: false,
            map_checkpoint: true,
            map_line_width: 1.0,
            map_transparency: 0.5,
            map_style: MapStyle::Openmtm2,
            open_map_mode: 1,
            open_map_zoom: 2.0,
            names: 0,
            name_transparency: 0.5,
            system_font: true,
            skip_start_screen: false,
            auto_fullscreen: false,
            hud_text_size: 100,
            solo_chat: true,
            caption_bar: false,
            shift_in_auto: true,
            pad_bindings: BTreeMap::new(),
            hd_weather: true,
            mtm1_trucks_apart: true,
            mtm1_particles: false,
            txv_sky: true,
            txv_sky_image: true,
            txv_fog: true,
            original_backdrops: false,
            mtm1_sounds: false,
            truck_engine_sounds: true,
            mtm1_earth_sky: false,
            terrain_overlap: true,
            mtm1_no_overlap: true,
            vsync: true,
            aa: AaChoice::Auto,
            fps_limit: false,
            fps_limit_value: 60,
            opponent_fps: 30,
            ai_speed: 100,
            ai_speed_drag: None,
            ai_speed_rumble: None,
            track_ai_speeds: BTreeMap::new(),
            timing_hud: true,
            fps_counter: false,
            short_view_cycle: false,
            short_views: vec![0, 1, 2],
            camera_clearance: true,
            camera_follow_slope: false,
            advanced_follow_hill: true,
            balanced_follow_hill: false,
            drag_roster: Vec::new(),
            drag_roster_size: 8,
            ai_names: Vec::new(),
            z_mode_cameras: false,
            full_autopilot: false,
            cpr_skill: CprSkill::Rookie,
            free_look: true,
            mouse_wheel_zoom: true,
            mouse_wheel_zoom_reverse: false,
            mouse_wheel_fov_zoom: true,
            momentary_cockpit_look_back: true,
            momentary_external_look_back: true,
            free_look_invert: false,
            free_look_hold: false,
            free_look_drag: false,
            chase_fov: 90.0,
            camera_tilt_swap: false,
            chase_mirror: false,
            chase_mirror_size: ChaseMirrorSize::Original,
            mirror_on: false,
            cockpit_look: false,
            cp4_collision: Cp4Collision::Triangles,
            cp4_hit_spin: false,
            cp4_substeps_offline: false,
            cp4_shadow_shells: true,
            cp4_vegetation_shadows: true,
            cp4_waterfalls: true,
            cp4_waterfall_droplets: true,
            cp4_terrain_normal_always: false,
            cp4_terrain_normal_strength: 100.0,
            cp4_water_normal_always: false,
            cp4_ground_box_detail: false,
            cp4_normal_map_strength: 100.0,
            cp4_water_normal_strength: 100.0,
            cp4_drag_no_heli: false,
            cp4_drag_stay_crashed: false,
            cp4_drag_sideways_dq: false,
            cp4_heli_segment_start: false,
            cp4_cpu_self_right: false,
            cp4_low_speed_neutral: false,
            cp4_flip_hold: false,
            race_line: false,
            drag_beams: true,
            cpx_walls: false,
            drag_split_screen: false,
            ai_horn: true,
            ai_yee_haw: true,
            ai_sfx_reduce: false,
            camera_tilt: Map::new(),
            z_mode_zoom: 65536.0,
            camera_fov_zoom: 65536.0,
            camera_zoom: Map::new(),
            camera_turn: Map::new(),
            auto_stage: true,
            dust_effects: true,
            tire_tracks: true,
            water_splash: true,
            realistic_crush: true,
            truck_grime: true,
            water_reflections: false,
            truck_reflections: false,
            sparks: true,
            dust_amount: 1,
            grey_dust: false,
            mtm2_blimp: true,
            spark_amount: 2,
            sonic_trucks: false,
            default_opponents: 3,
            default_circuit_laps_on: false,
            default_circuit_laps: 3,
            default_rally_laps_on: false,
            default_rally_laps: 1,
            default_summit_minutes_on: false,
            default_summit_minutes: 5,
            start_place: 0,
            render_scale: 1.0,
            pipeline_cache: true,
            graphics_api: GraphicsApi::Auto,
            ambient_occlusion: false,
            screen_space_reflections: false,
            taau: false,
            sharpness: 50,
            rt_shadows: false,
            rt_reflections: false,
            rt_ambient_occlusion: false,
            rt_gi: false,
            rt_gi_quality: 0,
            rt_lamp_shadows: false,
            rt_vegetation_shadows: true,
            realistic_sky: false,
            cloud_quality: crate::sky::DEFAULT_CLOUD_QUALITY,
            random_clouds: true,
            cloud_cover: crate::sky::DEFAULT_CLOUD_COVER,
            cloud_size: crate::sky::DEFAULT_CLOUD_SIZE,
            night_sky: 100,
            night_glow: 100,
            lighting: LightingSettings::default(),
            realistic_water: true,
            pbr_materials: false,
            pbr_auto_maps: true,
            pbr_material_strength: crate::materials::DEFAULT_PBR_STRENGTH,
            pbr_packs: Vec::new(),
            texture_size: 2048,
            draw_cells: 128,
            backdrops: false,
            sun_flare: true,
            evo_particles: true,
            evo_engine_counters: true,
            evo_forest: true,
            evo_forest_model_ft: EVO_FOREST_MODEL_FT,
            evo_life: true,
            evo_grass: true,
            evo_grass_range: 2,
            terrain_detail: true,
            reflections: true,
            track_filter: String::new(),
            track_type: None,
            track_filter_open: false,
            track_type_open: false,
            show_hidden_tracks: true,
            graphics: GraphicsChoice::Off,
            terrain_smoothing: false,
            enhanced_water: false,
            volumetric_weather: false,
            weather_amount: 2,
            rain_puddles: false,
            snow_cover: false,
            ground_detail: false,
            ground_box_grain: false,
            natural_light: false,
            glossy_paint: false,
            lens_effects: false,
            truck_lamps: false,
            rich_particles: false,
            replay_effects: false,
            physics: Physics::Auto,
            fly_controls: FlyControls::Traxx,
            language: None,
            vr: crate::vr::settings::VrSettings::default(),
            mounts: Mounts::default(),
            extra: Map::new(),
        }
    }
}

/// `stored.version >= n` as the JS reads it: false for a missing or non-numeric version.
fn at_least(stored: &Map<String, Value>, n: f64) -> bool {
    stored.get("version").and_then(Value::as_f64).is_some_and(|v| v >= n)
}

/// The steps of `migrateSettings` on the stored JSON, in place: what each version changed, for what was saved before it.
pub fn migrate_map(stored: &mut Map<String, Value>) {
    let is_preset = |v: Option<&Value>| v.and_then(Value::as_str).is_some_and(|id| GRAPHICS_PRESETS.iter().any(|p| p.as_str() == id));
    // Version 2 made the enhanced look the default and version 3 listed the hidden tracks.
    if !at_least(stored, 2.0) {
        stored.insert("look".into(), "enhanced".into());
    }
    if !at_least(stored, 3.0) {
        stored.insert("showHiddenTracks".into(), true.into());
    }
    // Version 4 made the menus follow the build unless the player picks one.
    if !at_least(stored, 4.0) {
        stored.insert("skin".into(), "auto".into());
    }
    // Version 5 counts the draw distance in terrain cells; the feet saved before are dropped.
    if !at_least(stored, 5.0) {
        stored.remove("drawDistance");
    }
    // Version 7 sets the scenery from a preset: a save that had turned a part off keeps that mix as Custom.
    if !at_least(stored, 7.0) && !is_preset(stored.get("graphics")) {
        if VISUAL_OPTIONS.iter().any(|o| stored.get(o.key) == Some(&Value::Bool(false))) {
            stored.insert("graphics".into(), "custom".into());
        } else {
            stored.remove("graphics");
        }
    }
    // Version 8 keeps MTM1's trucks apart by default.
    if !at_least(stored, 8.0) {
        stored.remove("mtm1TrucksApart");
    }
    // Version 9: MTM2's water and truck reflections off, MTM1's sky one for every track, off.
    if !at_least(stored, 9.0) {
        for k in ["waterReflections", "truckReflections", "mtm1EarthSky"] {
            stored.remove(k);
        }
    }
    // Version 10 keeps the chase camera clear of the ground by default.
    if !at_least(stored, 10.0) {
        stored.remove("cameraClearance");
    }
    // "Follow the slope" turned off before Hill Following had an Advanced stays off; left on, it takes the new default.
    if !stored.contains_key("advancedFollowHill") && stored.get("cameraFollowSlope") == Some(&Value::Bool(false)) {
        stored.insert("advancedFollowHill".into(), false.into());
    }
    // Version 11 moved optional mode settings into the extension namespace.
    if !at_least(stored, 11.0) {
        let moved = migrate_extension_settings(stored);
        stored.insert("extensions".into(), Value::Object(moved));
    }
    // Version 12 drives each vehicle on its own game's physics by default.
    if !at_least(stored, 12.0) && stored.get("physics").and_then(Value::as_str) == Some("mtm2") {
        stored.insert("physics".into(), "auto".into());
    }
    // Version 13 starts races in Chase Far and leaves the ground boxes' grain off.
    if !at_least(stored, 13.0) {
        if stored.get("view").and_then(Value::as_f64) == Some(1.0) {
            stored.remove("view");
        }
        stored.remove("groundBoxGrain");
    }
    // Version 14: Few dust and Auto anti-aliasing by default.
    if !at_least(stored, 14.0) && stored.get("dustAmount").and_then(Value::as_f64) == Some(2.0) {
        stored.insert("dustAmount".into(), 1.into());
    }
    if !at_least(stored, 14.0) && stored.get("aa").and_then(Value::as_str) == Some("msaa") {
        stored.insert("aa".into(), "auto".into());
    }
    // Version 15 lights roofed arenas as outdoors; version 16 draws CP4's waterfalls.
    if !at_least(stored, 15.0) {
        stored.insert("cp4ShadowShells".into(), true.into());
    }
    if !at_least(stored, 16.0) {
        stored.insert("cp4Waterfalls".into(), true.into());
    }
    // Version 17 draws the in-game text in OpenMTM2's own font (Russo One) over any installed game's bitmap fonts.
    if !at_least(stored, 17.0) {
        stored.insert("systemFont".into(), true.into());
    }
    // The old checkbox controlled hard-coded axes separately from the saved button bindings.
    // Keep those axes (and any explicitly assigned physical buttons) for existing enabled saves,
    // or preserve the disabled behavior by explicitly unassigning the default axes.
    let legacy_rotation = stored.remove("padCameraRotation").and_then(|v| v.as_bool()).unwrap_or(true);
    if stored.get("padAxisBindings") != Some(&Value::Bool(true)) {
        use crate::input::pad_bindings::pad;
        let bindings = stored.entry("padBindings").or_insert_with(|| Value::Object(Map::new()));
        if !bindings.is_object() { *bindings = Value::Object(Map::new()); }
        let bindings = bindings.as_object_mut().expect("pad bindings map");
        for (id, direction) in [
            ("viewLeft", pad::RS_LEFT), ("viewRight", pad::RS_RIGHT),
            ("cameraUp", pad::RS_UP), ("cameraDown", pad::RS_DOWN),
        ] {
            if let Some(buttons) = bindings.get_mut(id).and_then(Value::as_array_mut) {
                if legacy_rotation && !buttons.iter().any(|v| v.as_u64() == Some(direction as u64)) {
                    buttons.push(Value::from(direction));
                }
            } else if !legacy_rotation {
                bindings.insert(id.into(), Value::Array(Vec::new()));
            }
        }
        stored.insert("padAxisBindings".into(), true.into());
    }
    // Preserve the old visible lens if Z-mode cameras was enabled. A stale zoom
    // value from a previously disabled Z-mode must not change an ordinary camera.
    if !stored.contains_key("cameraFovZoom") {
        let old = if stored.get("zModeCameras") == Some(&Value::Bool(true)) {
            stored.get("zModeZoom").and_then(Value::as_f64).and_then(crate::z_zoom::kept_zoom)
        } else { None };
        stored.insert("cameraFovZoom".into(), old.unwrap_or(crate::z_zoom::ZOOM_ONE).into());
    }
    stored.insert("version".into(), SETTINGS_VERSION.into());
    stored.remove("showHiddenTrucks");
    stored.remove("mtm1TerrainOverlap");
    stored.remove("padRumbleReadout");
    // The films became videos.
    if stored.get("films") == Some(&Value::Bool(false)) {
        stored.insert("introVideos".into(), false.into());
        stored.insert("resultVideos".into(), false.into());
    }
    if let Some(copy) = stored.get("copyFilms").filter(|v| !v.is_null()).cloned() {
        stored.insert("copyVideos".into(), truthy(&copy).into());
    }
    stored.remove("films");
    stored.remove("copyFilms");
    // Older saves can contain both AO spellings (the old field and an extra
    // field carried forward by the settings writer). Serde treats an alias
    // and its canonical key as duplicate fields, even if both values agree.
    // Normalize before reading the typed settings, or the entire profile
    // can fall back to defaults. Prefer a valid explicit current value.
    if let Some(old) = stored.remove("rtAo") {
        if !stored.get("rtAmbientOcclusion").is_some_and(Value::is_boolean) && old.is_boolean() {
            stored.insert("rtAmbientOcclusion".into(), old);
        }
    }
    // OMC 0.8.0's Ray-traced vehicle lights (shadows from the trucks' light pools) are the lamps' shadows here
    // (docs/RAY_TRACING.md), which shadow every ground light. A save that has none takes them from it; the old key stays
    // in `extra`, untouched.
    if !stored.contains_key("rtLampShadows") {
        if let Some(v) = stored.get("rtVehicleLights").filter(|v| v.is_boolean()).cloned() {
            stored.insert("rtLampShadows".into(), v);
        }
    }
    if !stored.get("aa").and_then(Value::as_str).is_some_and(|id| AaChoice::parse(id).is_some()) {
        stored.remove("aa");
    }
    for key in ["cp4TerrainNormalStrength", "cp4WaterNormalStrength", "cp4NormalMapStrength"] {
        match stored.get(key).map(Value::as_f64) {
            None => {}
            Some(Some(v)) if v.is_finite() => {
                stored.insert(key.into(), crate::extension_settings::json_number(v.clamp(CP4_NORMAL_STRENGTH_MIN, CP4_NORMAL_STRENGTH_MAX)));
            }
            Some(_) => {
                stored.remove(key);
            }
        }
    }
    // Older MTM2 Classic saves predate the response setting. Keep any explicit override.
    if stored.get("physics").and_then(Value::as_str) == Some("mtm2") {
        stored.entry("heliResponse").or_insert_with(|| "classic".into());
    }
    if !is_preset(stored.get("graphics")) {
        stored.remove("graphics");
    }
    // R12 no longer permits shorter-than-stock headlight rays. The saved representation stays absolute.
    // R9/R10 linked roof length to reach. Preserve that appearance for saves without a separate length.
    if let Some(lighting) = stored.get_mut("lighting").and_then(Value::as_object_mut) {
        if let Some(length) = lighting.get("beamLength").and_then(Value::as_u64) {
            lighting.insert("beamLength".into(), Value::from(length.clamp(HEADLIGHT_RAY_LENGTH_MIN as u64, HEADLIGHT_RAY_LENGTH_MAX as u64)));
        }
        if let Some(range) = lighting.get("roofLightRange").and_then(Value::as_u64) {
            lighting.entry("roofBeamLength").or_insert_with(|| Value::from(range.clamp(100, 3000)));
        }
    }
    // Every shipped extension's settings, completed with its defaults.
    let mut extensions = extension_setting_defaults();
    let old = stored.get("extensions").and_then(Value::as_object).cloned().unwrap_or_default();
    for (id, defaults) in extensions.iter_mut() {
        if let (Value::Object(d), Some(Value::Object(saved))) = (defaults, old.get(id)) {
            for (k, v) in saved {
                d.insert(k.clone(), v.clone());
            }
        }
    }
    // An imported extension's are kept as they are, its POD mounted or not: its manifest checks them where they are
    // used (extensions/format.rs `chosen_settings`).
    for (id, values) in old {
        if !extensions.contains_key(&id) && values.is_object() && crate::extensions::format::is_id(&id) {
            extensions.insert(id, values);
        }
    }
    stored.insert("extensions".into(), Value::Object(extensions));
    if !stored.get("extensionTrucks").is_some_and(Value::is_object) {
        stored.remove("extensionTrucks");
    }
    let mut off: Vec<Value> = Vec::new();
    for id in stored.get("disabledExtensions").and_then(Value::as_array).into_iter().flatten() {
        if id.is_string() && !off.contains(id) {
            off.push(id.clone());
        }
    }
    stored.insert("disabledExtensions".into(), Value::Array(off));
}

/// JavaScript's `!!value`.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// Exclusive destination of a race mouse-wheel event (positive deltas zoom out).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CameraWheelAction {
    Distance(f64),
    Fov(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HillFollowing {
    Off,
    Standard,
    Balanced,
    Aggressive,
}

impl Settings {
    pub fn hill_following(&self) -> HillFollowing {
        // Preserve the old priority when loading files with both legacy flags set.
        if self.advanced_follow_hill {
            if self.balanced_follow_hill { HillFollowing::Balanced } else { HillFollowing::Aggressive }
        } else if self.camera_follow_slope {
            HillFollowing::Standard
        } else {
            HillFollowing::Off
        }
    }

    pub fn set_hill_following(&mut self, mode: HillFollowing) {
        self.camera_follow_slope = mode == HillFollowing::Standard;
        self.advanced_follow_hill = matches!(mode, HillFollowing::Balanced | HillFollowing::Aggressive);
        self.balanced_follow_hill = mode == HillFollowing::Balanced;
    }

    fn resolve_hill_settings(mut self) -> Self {
        self.set_hill_following(self.hill_following());
        self
    }

    /// The wheel is independent of mouse rotation; positive deltas zoom out.
    pub fn camera_wheel_delta(&self, delta: f64) -> Option<f64> {
        if !self.mouse_wheel_zoom || !delta.is_finite() || delta == 0.0 {
            return None;
        }
        Some(if self.mouse_wheel_zoom_reverse { -delta } else { delta })
    }

    /// Shift routes the wheel exclusively to FOV, even with ordinary wheel
    /// zoom disabled. If Shift+wheel is disabled, the wheel acts as usual.
    /// The existing reverse-wheel preference applies to both actions.
    pub fn camera_wheel_action(&self, delta: f64, shift: bool) -> Option<CameraWheelAction> {
        if shift && self.mouse_wheel_fov_zoom {
            if !delta.is_finite() || delta == 0.0 {
                return None;
            }
            return Some(CameraWheelAction::Fov(if self.mouse_wheel_zoom_reverse { -delta } else { delta }));
        }
        self.camera_wheel_delta(delta).map(CameraWheelAction::Distance)
    }

    /// The AI Speed of races of `race_type` that have none of their own (`defaultAiSpeed`): drags and rumbles take the
    /// races' until set.
    pub fn default_ai_speed(&self, race_type: &str) -> u32 {
        let own = match race_type {
            "drag" => self.ai_speed_drag,
            "summit" => self.ai_speed_rumble,
            _ => None,
        };
        crate::options_lists::ai_speed_percent(f64::from(own.unwrap_or(self.ai_speed)))
    }

    /// The AI Speed of a race on the track `key` (`trackAiSpeed`): the one set for it, else its race type's.
    pub fn track_ai_speed(&self, race_type: &str, key: &str) -> u32 {
        self.track_ai_speeds.get(key).map_or_else(|| self.default_ai_speed(race_type), |&v| crate::options_lists::ai_speed_percent(f64::from(v)))
    }

    pub fn track_length(&self, file: &str, race_type: &str, track_default: u32) -> u32 {
        self.track_lengths.get(file).copied().filter(|n| (1..=99).contains(n)).unwrap_or_else(|| self.race_length(race_type, track_default))
    }

    /// A race's length on a track of `race_type` whose own is `track_default` (laps, or a Summit Rumble's minutes):
    /// the one Options, Advanced, MTM2 sets for that kind of race while its switch is on (1 to 99), else the track's.
    pub fn race_length(&self, race_type: &str, track_default: u32) -> u32 {
        let own = match race_type {
            "circuit" => self.default_circuit_laps_on.then_some(self.default_circuit_laps),
            "rally" => self.default_rally_laps_on.then_some(self.default_rally_laps),
            "summit" => self.default_summit_minutes_on.then_some(self.default_summit_minutes),
            _ => None,
        };
        own.map_or(track_default, |n| n.clamp(1, 99))
    }

    /// Settings as stored by any version (or imported), brought up to this one (`migrateSettings`): the steps for what
    /// was saved before them, then the defaults for whatever is missing or not of its kind.
    pub fn migrate(stored: Value) -> Settings {
        let Value::Object(mut map) = stored else { return Settings::default() };
        migrate_map(&mut map);
        Settings::from_map(map)
    }

    /// Typed settings from a migrated map. A value that does not read as its setting takes the default.
    fn from_map(map: Map<String, Value>) -> Settings {
        if let Ok(s) = serde_json::from_value::<Settings>(Value::Object(map.clone())) {
            return s.resolve_hill_settings();
        }
        let good: Map<String, Value> = map
            .into_iter()
            .filter(|(k, v)| {
                let probe: Map<String, Value> = std::iter::once((k.clone(), v.clone())).collect();
                serde_json::from_value::<Settings>(Value::Object(probe)).is_ok()
            })
            .collect();
        serde_json::from_value::<Settings>(Value::Object(good)).unwrap_or_default().resolve_hill_settings()
    }

    /// The settings stored as text (`loadSettings`): anything unreadable is the defaults.
    pub fn from_json(text: &str) -> Settings {
        match serde_json::from_str::<Value>(text) {
            Ok(v) => Settings::migrate(v),
            Err(_) => Settings::default(),
        }
    }

    /// The JSON to store (`saveSettings`).
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// The JSON to store, as text.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// The camera system's id as `cameras` takes it.
    pub fn camera_system_id(&self) -> &str {
        &self.camera_system
    }
}

/// An options file as Options (Data) exports it (`optionsFile`): `{ format, version, exported, settings }` in that
/// order, with `exported` the time as ISO 8601, as pretty JSON text. The desktop's mount paths are left out: they
/// belong to this machine.
pub fn options_file(settings: &Settings, exported_iso: &str) -> String {
    #[derive(Serialize)]
    struct OptionsFile<'a> {
        format: &'a str,
        version: u32,
        exported: &'a str,
        settings: Value,
    }
    let mut s = settings.to_value();
    if let Value::Object(m) = &mut s {
        m.remove("omcMounts");
        m.remove("optionsWindowHeight");
        m.remove("podWindowHeight");
    }
    let file = OptionsFile { format: OPTIONS_FILE_FORMAT, version: SETTINGS_VERSION, exported: exported_iso, settings: s };
    format!("{}\n", serde_json::to_string_pretty(&file).unwrap_or_default())
}

/// The settings in an exported options file (`readOptionsFile`), brought up to this version; an error for a file that
/// is not one or is from a newer release. The result's `mounts` are the defaults: the caller keeps its own.
pub fn read_options_file(text: &str) -> Result<Settings, String> {
    let data: Value = serde_json::from_str(text).map_err(|_| "That file is not a settings file (it is not JSON).".to_string())?;
    let settings = match (data.get("format").and_then(Value::as_str), data.get("settings")) {
        (Some(OPTIONS_FILE_FORMAT), Some(Value::Object(s))) => s.clone(),
        _ => return Err("That file is not an OpenMTM2 settings file.".into()),
    };
    let version = data.get("version").and_then(Value::as_i64).unwrap_or(0);
    if version > SETTINGS_VERSION as i64 {
        return Err(format!("Those settings are from a newer OpenMTM2 (version {version}; this one reads up to {SETTINGS_VERSION})."));
    }
    let mut settings = settings;
    settings.insert("version".into(), version.into());
    settings.remove("omcMounts");
    settings.remove("optionsWindowHeight");
    settings.remove("podWindowHeight");
    Ok(Settings::migrate(Value::Object(settings)))
}

/// The "MTM1 Classic preset" (Options, Advanced; `applyMtm1Classic`).
pub fn apply_mtm1_classic(s: &mut Settings) {
    s.mtm1_earth_sky = true;
    s.terrain_overlap = false;
    s.mtm1_trucks_apart = true;
    s.original_backdrops = true;
    s.mtm1_particles = true;
    s.mtm1_sounds = true;
    s.truck_grime = false;
    s.backdrops = true;
    s.dust_amount = 0;
    s.dust_effects = false;
    s.spark_amount = 0;
    s.sparks = false;
    s.physics = Physics::Mtm1;
    s.graphics = GraphicsChoice::Off;
    s.look = Look::Enhanced;
    s.hd_weather = false;
    s.camera_clearance = true;
    s.set_hill_following(HillFollowing::Off);
    s.camera_system = "mtm1".into();
    s.ai_behaviour = AiBehaviour::Mtm1;
    s.shift_in_auto = false;
    s.map_checkpoint = false;
    s.map_transparency = 0.0;
    s.caption_bar = true;
    s.map_style = MapStyle::Classic;
    s.name_transparency = 0.0;
    s.system_font = false;
}

/// Every MTM1 choice off (`NO_MTM1`).
fn no_mtm1(s: &mut Settings) {
    s.mtm1_earth_sky = false;
    s.terrain_overlap = true;
    s.mtm1_trucks_apart = false;
    s.mtm1_particles = false;
    s.mtm1_sounds = false;
    s.physics = Physics::Auto;
}

/// Community Patch 4 beta 0.55's race rules all off (`NO_CP4_RULES`): the MTM2 Classic preset is the 1998 game's rules.
pub fn no_cp4_rules(s: &mut Settings) {
    s.cp4_drag_no_heli = false;
    s.cp4_drag_stay_crashed = false;
    s.cp4_drag_sideways_dq = false;
    s.cp4_heli_segment_start = false;
    s.cp4_cpu_self_right = false;
    s.cp4_low_speed_neutral = false;
    s.cp4_flip_hold = false;
    s.cp4_hit_spin = false;
}

/// The "MTM2 Classic preset" (`applyMtm2Classic`): the 1998 game's own picture, cameras and drivers.
pub fn apply_mtm2_classic(s: &mut Settings) {
    no_mtm1(s);
    s.physics = Physics::Mtm2;
    s.heli_response = HeliResponse::Classic;
    s.original_backdrops = true;
    s.grey_dust = true;
    s.hd_weather = false;
    s.reflections = false;
    s.water_splash = false;
    s.truck_grime = false;
    s.dust_amount = 1;
    s.dust_effects = true;
    s.spark_amount = 0;
    s.sparks = false;
    s.water_reflections = true;
    s.truck_reflections = true;
    s.backdrops = true;
    s.graphics = GraphicsChoice::Off;
    s.camera_clearance = true;
    s.set_hill_following(HillFollowing::Off);
    s.camera_system = "mtm2".into();
    s.ai_behaviour = AiBehaviour::Mtm2;
    s.shift_in_auto = false;
    s.map_checkpoint = false;
    s.commentary_truck_names = true;
    no_cp4_rules(s);
    s.map_transparency = 0.0;
    s.caption_bar = true;
    s.map_style = MapStyle::Classic;
    s.name_transparency = 0.0;
    s.system_font = false;
}

/// The "OpenMTM2 preset" (Options, Advanced, and Setup's Enhanced graphics; `applyOpenMtm2`): the port's own picture.
pub fn apply_open_mtm2(s: &mut Settings) {
    s.heli_response = HeliResponse::Fast;
    no_mtm1(s);
    s.mtm1_trucks_apart = true;
    s.original_backdrops = false;
    s.grey_dust = false;
    s.water_reflections = false;
    s.truck_reflections = false;
    s.backdrops = true;
    s.tire_tracks = true;
    s.water_splash = true;
    s.truck_grime = true;
    s.dust_amount = 1;
    s.dust_effects = true;
    s.spark_amount = 2;
    s.sparks = true;
    write_flags(s, GraphicsChoice::Max);
    s.glossy_paint = true;
    s.graphics = GraphicsChoice::Max;
    s.look = Look::Enhanced;
    s.terrain_detail = true;
    s.hd_weather = true;
    s.reflections = true;
    s.camera_clearance = true;
    s.set_hill_following(HillFollowing::Aggressive);
    s.ground_box_grain = false;
    s.camera_system = "omtm2".into();
    s.ai_behaviour = AiBehaviour::Omtm2;
    s.shift_in_auto = true;
    s.map_checkpoint = true;
    s.commentary_truck_names = false;
    s.map_transparency = 0.5;
    s.caption_bar = false;
    s.solo_chat = true;
    s.map_style = MapStyle::Openmtm2;
    s.name_transparency = 0.5;
    s.system_font = true;
}

/// The settings the OpenMTM2 preset writes (`ENHANCED_KEYS`), as JSON keys.
pub const ENHANCED_KEYS: &[&str] = &[
    "mtm1EarthSky", "terrainOverlap", "mtm1TrucksApart", "mtm1Particles", "mtm1Sounds", "physics", "originalBackdrops", "greyDust",
    "waterReflections", "truckReflections", "backdrops", "tireTracks", "waterSplash", "dustAmount", "dustEffects", "sparkAmount", "sparks",
    "terrainSmoothing", "enhancedWater", "volumetricWeather", "rainPuddles", "snowCover", "groundDetail", "naturalLight", "glossyPaint",
    "lensEffects", "truckLamps", "richParticles", "replayEffects", "weatherAmount", "graphics", "look", "terrainDetail", "hdWeather",
    "reflections", "cameraClearance", "groundBoxGrain", "cameraSystem", "aiBehaviour", "shiftInAuto", "mapCheckpoint", "heliResponse",
    "commentaryTruckNames", "mapTransparency", "captionBar", "soloChat", "mapStyle", "nameTransparency",
];

/// Setup's "Standard" graphics (`applyStandardGraphics`): every setting the OpenMTM2 preset writes back to its default.
pub fn apply_standard_graphics(s: &mut Settings) {
    let defaults = Settings::default().to_value();
    let Value::Object(mut now) = s.to_value() else { return };
    for k in ENHANCED_KEYS {
        if let Some(v) = defaults.get(*k) {
            now.insert((*k).into(), v.clone());
        }
    }
    *s = Settings::from_map(now);
}

crate::choice_enum! {
    /// Setup's two graphics choices (`SETUP_GRAPHICS`).
    pub enum SetupGraphics { Standard = "standard", Enhanced = "enhanced" }
}

/// Apply one of Setup's graphics choices (`applySetupGraphics`).
pub fn apply_setup_graphics(s: &mut Settings, choice: SetupGraphics) {
    match choice {
        SetupGraphics::Standard => apply_standard_graphics(s),
        SetupGraphics::Enhanced => apply_open_mtm2(s),
    }
}

/// Which of Setup's choices `s` matches (`setupGraphicsOf`).
pub fn setup_graphics_of(s: &Settings) -> SetupGraphics {
    let mut enhanced = Settings::default();
    apply_open_mtm2(&mut enhanced);
    let (a, b) = (s.to_value(), enhanced.to_value());
    if ENHANCED_KEYS.iter().all(|k| a.get(*k) == b.get(*k)) {
        SetupGraphics::Enhanced
    } else {
        SetupGraphics::Standard
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hill_modes_are_exclusive_and_survive_reload() {
        let mut s = Settings::default();
        assert_eq!(s.hill_following(), HillFollowing::Aggressive);
        for mode in [HillFollowing::Aggressive, HillFollowing::Balanced, HillFollowing::Standard, HillFollowing::Off] {
            s.set_hill_following(mode);
            assert_eq!(s.camera_follow_slope, mode == HillFollowing::Standard);
            assert_eq!(s.advanced_follow_hill, matches!(mode, HillFollowing::Balanced | HillFollowing::Aggressive));
            assert_eq!(s.balanced_follow_hill, mode == HillFollowing::Balanced);
            assert_eq!(read_options_file(&options_file(&s, "")).unwrap().hill_following(), mode);
            assert_eq!(Settings::from_json(&serde_json::to_string(&s).unwrap()).hill_following(), mode);
        }
    }

    #[test]
    fn old_dual_hill_settings_keep_advanced_only() {
        let old = Settings { camera_follow_slope: true, advanced_follow_hill: true, ..Default::default() };
        for s in [Settings::from_json(&serde_json::to_string(&old).unwrap()),
                  read_options_file(&options_file(&old, "")).unwrap()] {
            assert!(s.advanced_follow_hill && !s.camera_follow_slope && !s.balanced_follow_hill);
        }
    }

    #[test]
    fn advanced_hill_following_is_the_default_and_an_old_off_stays_off() {
        assert_eq!(load(json!({})).hill_following(), HillFollowing::Aggressive);
        assert_eq!(load(json!({ "cameraFollowSlope": true })).hill_following(), HillFollowing::Aggressive);
        assert_eq!(load(json!({ "cameraFollowSlope": false })).hill_following(), HillFollowing::Off);
        // A choice made since is kept.
        assert_eq!(load(json!({ "cameraFollowSlope": true, "advancedFollowHill": false })).hill_following(), HillFollowing::Standard);
        let mut s = Settings::default();
        for preset in [apply_mtm1_classic, apply_mtm2_classic] {
            s.set_hill_following(HillFollowing::Balanced);
            preset(&mut s);
            assert_eq!(s.hill_following(), HillFollowing::Off);
            assert!(!s.balanced_follow_hill);
        }
        s.set_hill_following(HillFollowing::Balanced);
        apply_open_mtm2(&mut s);
        assert_eq!(s.hill_following(), HillFollowing::Aggressive);
        assert!(!s.balanced_follow_hill);
        assert_eq!(load(json!({ "cameraFollowSlope": false, "advancedFollowHill": false, "balancedFollowHill": true })).hill_following(), HillFollowing::Off);
    }

    fn load(v: Value) -> Settings {
        Settings::migrate(v)
    }

    #[test]
    fn lighting_presets_and_old_settings() {
        let d = LightingSettings::default();
        assert_eq!(load(json!({})).lighting, d);
        let partial = load(json!({ "lighting": { "headlightWidth": 65 } })).lighting;
        assert_eq!(partial, LightingSettings { headlight_width: 65, ..d });
        let m = LightingSettings::modern();
        assert_eq!(m.width_mix(), 1.0);
        assert_eq!(m.range_scale(), 1.0);
        assert_eq!(d.range_scale(), 1.0);
        assert_eq!(d.beam_length_scale(), 1.0);
        assert_eq!(m.beam_length_scale(), 1.0);
        assert_eq!(d.beacon_scale(), 1.0);
        assert!((m.beam_alpha() - 0.2).abs() < 1e-6);
        assert_eq!(m.beacon_scale(), 1.0);
        let mut s = Settings::default();
        s.lighting = m;
        assert_eq!(Settings::from_json(&s.to_json()).lighting, m);
    }

    #[test]
    fn lighting_slider_bounds() {
        let l = LightingSettings { headlight_range: 0, headlight_width: 999, beam_length: 0, beam_softness: 999, beacon_intensity: 999, ..LightingSettings::default() }.clamped();
        assert_eq!(l, LightingSettings { headlight_range: 100, headlight_width: 100, beam_length: 100, beam_softness: 100, beacon_intensity: 100, ..LightingSettings::default() });
        assert_eq!(l.beacon_scale(), 2.0);
        assert_eq!(l.beam_length_scale(), 1.0);
        assert_eq!(LightingSettings { beam_length: 50, ..l }.beam_length_scale(), 1.0);
        assert_eq!(LightingSettings { beam_length: 125, ..l }.beam_length_scale(), 1.25);
        let upper = LightingSettings { headlight_range: 999, beam_length: 999, ..l }.clamped();
        assert_eq!((upper.headlight_range, upper.beam_length), (200, 150));
        assert_eq!(LightingSettings { beacon_intensity: 0, ..l }.beacon_scale(), 0.0);
    }

    #[test]
    fn roof_lighting_defaults_bounds_and_roundtrip() {
        for l in [LightingSettings::default(), load(json!({ "lighting": {"headlightWidth": 100} })).lighting] {
            assert_eq!((l.roof_range_scale(), l.roof_width_mix(), l.roof_beam_length_scale(), l.roof_beam_alpha()), (1.0, 0.0, 1.0, 1.0));
            assert_eq!(l.roof_beam_strength_ratio(), 0.303);
            assert!(!l.combine_roof_lights);
        }
        let m = LightingSettings::modern();
        assert_eq!((m.roof_light_range, m.roof_light_width, m.roof_beam_length, m.roof_beam_brightness, m.roof_beam_softness, m.combine_roof_lights), (3000, 50, 3000, 100, 50, false));
        assert_eq!((m.roof_range_scale(), m.roof_width_mix(), m.roof_beam_length_scale(), m.roof_beam_strength_ratio()), (30.0, 0.5, 30.0, 3.0));
        assert!((m.roof_beam_alpha() - 0.6).abs() < 1e-6);
        let l = LightingSettings { roof_light_range: 3999, roof_light_width: 999, roof_beam_length: 3999, roof_beam_brightness: 999, roof_beam_softness: 999, combine_roof_lights: true, ..LightingSettings::default() }.clamped();
        assert_eq!((l.roof_light_range, l.roof_light_width, l.roof_beam_length, l.roof_beam_brightness, l.roof_beam_softness), (3000, 100, 3000, 100, 100));
        assert_eq!(l.roof_range_scale(), 30.0);
        assert_eq!(l.roof_beam_length_scale(), 30.0);
        assert_eq!(LightingSettings { roof_beam_length: 0, ..l }.clamped().roof_beam_length, 50);
        assert!((l.roof_beam_alpha() - 0.2).abs() < 1e-6);
        assert_eq!(l.roof_beam_strength_ratio(), 3.0);
        assert!((LightingSettings { roof_beam_brightness: 50, ..l }.roof_beam_strength_ratio() - 1.6515).abs() < 1e-6);
        assert_eq!(LightingSettings { roof_light_range: 0, ..l }.clamped().roof_light_range, 100);
        let mut s = Settings::default();
        s.lighting = l;
        assert_eq!(Settings::from_json(&s.to_json()).lighting, l);
    }

    #[test]
    fn lighting_settings_restore_independent_ray_lengths() {
        let l = load(json!({"lighting": {"headlightRange": 180, "beamLength": 50, "roofLightRange": 1500, "roofBeamLength": 75, "roofBeamBrightness": 65}})).lighting;
        assert_eq!(l, LightingSettings { headlight_range: 180, beam_length: 100, roof_light_range: 1500, roof_beam_length: 75, roof_beam_brightness: 65, ..LightingSettings::default() });
        // Saved shorter headlight rays return to stock length; independent roof lengths remain unchanged.
        let value = serde_json::to_value(l).unwrap();
        assert_eq!(value["beamLength"], json!(100));
        let longer = load(json!({"lighting": {"beamLength": 125}})).lighting;
        assert_eq!(longer.beam_length, 125);
        assert_eq!(value["roofBeamLength"], json!(75));
        let linked = load(json!({"lighting": {"headlightRange": 180, "roofLightRange": 3000}})).lighting;
        assert_eq!((linked.headlight_range, linked.beam_length, linked.roof_light_range, linked.roof_beam_length), (180, 100, 3000, 3000));
        let mut s = Settings::default();
        s.lighting = l;
        assert_eq!(Settings::from_json(&s.to_json()).lighting, l);
    }

    // tests/ai-speed.test.mjs: drags and rumbles follow the races', a track keeps the one set for it.
    #[test]
    fn ai_speed_by_race_type_and_by_track() {
        let mut s = load(json!({ "aiSpeed": 90 }));
        assert_eq!(["circuit", "rally", "drag", "summit"].map(|t| s.default_ai_speed(t)), [90, 90, 90, 90]);
        s.ai_speed_drag = Some(110);
        s.ai_speed_rumble = Some(60);
        s.track_ai_speeds.insert("TPARK.SIT".into(), 75);
        let s = Settings::from_json(&s.to_json());
        assert_eq!(["circuit", "rally", "drag", "summit"].map(|t| s.default_ai_speed(t)), [90, 90, 110, 60]);
        assert_eq!((s.track_ai_speed("circuit", "TPARK.SIT"), s.track_ai_speed("drag", "OTHER.SIT")), (75, 110));
        // A room is told the one its owner has for the room's track.
        let told = |track| crate::host_rules::host_rules(&s, None, track)["aiSpeed"].as_u64();
        assert_eq!((told(Some(("TPARK.SIT", "circuit"))), told(None)), (Some(75), Some(90)));
    }

    #[test]
    fn track_lengths_survive_reload_and_leave_unedited_tracks_on_defaults() {
        let mut s = load(json!({ "defaultCircuitLapsOn": true, "defaultCircuitLaps": 6 }));
        s.track_lengths.insert("a.sit".into(), 2);
        s.track_lengths.insert("b.sit".into(), 9);
        let s = Settings::from_json(&s.to_json());
        assert_eq!(s.track_length("a.sit", "circuit", 3), 2);
        assert_eq!(s.track_length("b.sit", "circuit", 3), 9);
        assert_eq!(s.track_length("c.sit", "circuit", 3), 6);
        assert_eq!(s.track_length("d.sit", "rally", 1), 1);
    }

    #[test]
    fn track_filters_keep_their_values_independently_of_visibility() {
        let mut settings = load(json!({}));
        assert!(!settings.track_filter_open && !settings.track_type_open);
        settings.track_filter = "Mud".into();
        settings.track_type = Some("Rally Race".into());
        settings.track_type_open = true;
        let restored = Settings::from_json(&settings.to_json());
        assert_eq!(restored.track_filter, "Mud");
        assert!(!restored.track_filter_open);
        assert_eq!(restored.track_type.as_deref(), Some("Rally Race"));
        assert!(restored.track_type_open);
    }

    #[test]
    fn old_saves_move_to_the_enhanced_look_and_the_hidden_tracks_once_and_drop_hidden_trucks() {
        let first = load(json!({ "look": "classic", "showHiddenTracks": false, "showHiddenTrucks": true, "laps": 5 }));
        assert_eq!(first.look, Look::Enhanced);
        assert!(first.show_hidden_tracks);
        assert_eq!(first.laps, 5);
        assert!(!first.extra.contains_key("showHiddenTrucks"));
        let mut later = first.clone();
        later.look = Look::Classic;
        later.show_hidden_tracks = false;
        let second = Settings::from_json(&later.to_json());
        assert_eq!(second.look, Look::Classic);
        assert!(!second.show_hidden_tracks);
    }

    /// OMC 0.8.0's Ray-traced vehicle lights carry over as the lamps' shadows, unless the save has those; the old key is
    /// kept as it was.
    #[test]
    fn vehicle_lights_from_0_8_0_become_the_lamps_shadows() {
        let old = load(json!({ "version": SETTINGS_VERSION, "rtVehicleLights": true }));
        assert!(old.rt_lamp_shadows);
        assert_eq!(old.extra.get("rtVehicleLights"), Some(&Value::Bool(true)));
        let both = load(json!({ "version": SETTINGS_VERSION, "rtVehicleLights": true, "rtLampShadows": false }));
        assert!(!both.rt_lamp_shadows);
        assert!(!load(json!({ "version": SETTINGS_VERSION })).rt_lamp_shadows);
    }

    #[test]
    fn old_and_new_rt_ao_keys_do_not_reset_a_saved_profile() {
        // A complete pre-camera-update configuration can retain both names,
        // including unrelated custom sound, lighting, rendering and control values.
        let mut original = Settings::default();
        original.sound.music = 0.0;
        original.sound.effects = 0.4;
        original.graphics = GraphicsChoice::Custom;
        original.rt_lamp_shadows = true;
        original.menu_music = false;
        original.bindings.insert("accelerate".into(), vec!["ArrowUp".into()]);
        original.ambient_occlusion = true;
        original.rt_ambient_occlusion = false;
        let mut saved = original.to_value();
        saved["rtAo"] = json!(true);
        let restored = Settings::from_json(&saved.to_string());
        assert_eq!(restored, original);
        assert!(!restored.to_value().as_object().unwrap().contains_key("rtAo"));
        assert_eq!(Settings::from_json(&restored.to_json()), restored);
    }

    #[test]
    fn the_legacy_rt_ao_value_is_used_only_without_a_valid_current_value() {
        for (v, expected) in [
            (json!({"rtAo": true}), true),
            (json!({"rtAo": false, "rtAmbientOcclusion": true}), true),
            (json!({"rtAo": true, "rtAmbientOcclusion": false}), false),
            (json!({"rtAo": true, "rtAmbientOcclusion": "invalid"}), true),
            (json!({"rtAo": "invalid", "rtAmbientOcclusion": true}), true),
        ] {
            let mut v = v;
            v["ambientOcclusion"] = json!(true);
            let s = load(v);
            assert!(s.ambient_occlusion);
            assert_eq!(s.rt_ambient_occlusion, expected);
            assert!(!s.to_value().as_object().unwrap().contains_key("rtAo"));
        }
    }

    #[test]
    fn backdrops_stay_off_by_default_and_a_saved_choice_sticks() {
        assert!(!Settings::default().backdrops);
        let first = load(json!({ "version": 5, "backdrops": false, "look": "classic" }));
        assert!(!first.backdrops);
        assert_eq!(first.look, Look::Classic, "what an earlier version settled is left alone");
        assert_eq!(first.version, SETTINGS_VERSION);
        let mut on = first;
        on.backdrops = true;
        assert!(Settings::from_json(&on.to_json()).backdrops);
    }

    #[test]
    fn a_save_from_before_the_presets_takes_off_and_one_that_turned_a_part_off_stays_custom() {
        let plain = load(json!({ "version": 6, "aa": "taa", "look": "classic" }));
        assert_eq!(plain.graphics, GraphicsChoice::Off);
        assert!(!plain.lens_effects);
        assert_eq!(plain.aa, AaChoice::Taa);
        assert_eq!(plain.look, Look::Classic);
        let custom = load(json!({ "version": 6, "naturalLight": false, "look": "classic" }));
        assert_eq!(custom.graphics, GraphicsChoice::Custom);
        assert!(!custom.natural_light);
        let kept = load(json!({ "version": 7, "graphics": "low", "lensEffects": true }));
        assert_eq!(kept.graphics, GraphicsChoice::Low);
        assert!(kept.lens_effects);
        assert_eq!(load(json!({ "version": 7, "graphics": "dlss", "aa": "msaa" })).graphics, GraphicsChoice::Off);
        // aa.test.mjs: an unknown way takes Auto.
        assert_eq!(load(json!({ "version": 6, "aa": "dlss" })).aa, AaChoice::Auto);
    }

    #[test]
    fn options_height_is_a_local_preference_with_a_backward_compatible_default() {
        assert_eq!(Settings::from_json("{}").options_window_height, OPTIONS_DEFAULT_HEIGHT);
        assert_eq!(Settings::from_json(r#"{"optionsWindowHeight":-1}"#).options_window_height, OPTIONS_DEFAULT_HEIGHT);
        let s = Settings { options_window_height: 930, ..Settings::default() };
        assert_eq!(Settings::from_json(&s.to_json()).options_window_height, 930);
        let exported = options_file(&s, "2026-12-20T00:00:00Z");
        assert!(serde_json::from_str::<Value>(&exported).unwrap()["settings"].get("optionsWindowHeight").is_none());
    }

    #[test]
    fn an_exported_file_reads_back_older_ones_brought_up_to_date_and_anything_else_is_refused() {
        let mut s = Settings { look: Look::Classic, ai_names: vec!["Zed".into()], aa: AaChoice::Fxaa, ..Default::default() };
        s.mounts.folder = Some("/games/mtm2".into());
        let text = options_file(&s, "2026-10-14T00:00:00.000Z");
        let at = |k: &str| text.find(&format!("\"{k}\"")).unwrap();
        assert!(at("format") < at("version") && at("version") < at("exported") && at("exported") < at("settings"));
        let file: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(file["format"], OPTIONS_FILE_FORMAT);
        assert_eq!(file["version"], SETTINGS_VERSION);
        assert!(file["settings"].get("omcMounts").is_none(), "the paths stay on this machine");
        let back = read_options_file(&text).unwrap();
        assert_eq!(back.look, Look::Classic);
        assert_eq!(back.ai_names, vec!["Zed".to_string()]);
        assert_eq!(back.aa, AaChoice::Fxaa);
        assert_eq!(back.version, SETTINGS_VERSION);
        assert_eq!(back.graphics, GraphicsChoice::Off);
        assert_eq!(back.mounts, Mounts::default());
        let v4 = read_options_file(&json!({ "format": OPTIONS_FILE_FORMAT, "version": 4, "settings": { "drawDistance": 900 } }).to_string()).unwrap();
        assert!(!v4.extra.contains_key("drawDistance"));
        assert!(read_options_file("not json").unwrap_err().contains("not JSON"));
        assert!(read_options_file(&json!({ "look": "classic" }).to_string()).unwrap_err().contains("not an OpenMTM2 settings file"));
        let newer = json!({ "format": OPTIONS_FILE_FORMAT, "version": SETTINGS_VERSION + 1, "settings": {} });
        assert!(read_options_file(&newer.to_string()).unwrap_err().contains("newer"));
    }

    #[test]
    fn version_8_keeps_mtm1_trucks_apart_and_version_12_moves_the_old_default_physics() {
        assert!(load(json!({ "version": 7, "mtm1TrucksApart": false })).mtm1_trucks_apart);
        assert!(!load(json!({ "version": 8, "mtm1TrucksApart": false })).mtm1_trucks_apart);
        assert_eq!(load(json!({ "version": 11, "physics": "mtm2" })).physics, Physics::Auto);
        assert_eq!(load(json!({ "version": 12, "physics": "mtm2" })).physics, Physics::Mtm2);
        assert_eq!(load(json!({ "version": 11, "physics": "evo2" })).physics, Physics::Evo2);
    }

    #[test]
    fn version_13_starts_in_chase_far_and_leaves_the_grain_off() {
        let d = Settings::default();
        assert_eq!(d.view, 2);
        assert!(!d.ground_box_grain);
        let old = load(json!({ "version": 12, "view": 1, "groundBoxGrain": true }));
        assert_eq!(old.view, 2);
        assert!(!old.ground_box_grain);
        assert_eq!(load(json!({ "version": 12, "view": 3 })).view, 3);
        assert!(load(json!({ "version": 13, "view": 1, "groundBoxGrain": true })).ground_box_grain);
        assert_eq!(d.cpr_skill, CprSkill::Rookie);
        assert!(d.free_look);
    }

    #[test]
    fn look_back_modes_default_to_hold_and_persist_independently() {
        let old = load(json!({ "freeLook": false }));
        assert!(old.momentary_cockpit_look_back && old.momentary_external_look_back);
        for (cockpit, external) in [(true, true), (true, false), (false, true), (false, false)] {
            let settings = Settings { momentary_cockpit_look_back: cockpit, momentary_external_look_back: external, ..Default::default() };
            let saved = Settings::from_json(&settings.to_json());
            assert_eq!((saved.momentary_cockpit_look_back, saved.momentary_external_look_back), (cockpit, external));
        }
    }

    #[test]
    fn camera_device_options_default_and_round_trip() {
        let old = load(json!({ "freeLook": false }));
        assert!(!old.free_look);
        assert!(old.pad_axis_bindings && old.mouse_wheel_zoom);
        assert!(!old.mouse_wheel_zoom_reverse);
        assert_eq!(old.camera_wheel_delta(100.0), Some(100.0));
        assert_eq!(old.camera_wheel_delta(-100.0), Some(-100.0));
        let custom = Settings { mouse_wheel_zoom: false, mouse_wheel_zoom_reverse: true, ..Default::default() };
        let read = Settings::from_json(&custom.to_json());
        assert!(read.pad_axis_bindings && !read.mouse_wheel_zoom);
        assert!(read.mouse_wheel_zoom_reverse);
        assert_eq!(read.camera_wheel_delta(100.0), None);
        let reversed = Settings { mouse_wheel_zoom: true, ..read };
        assert_eq!(reversed.camera_wheel_delta(100.0), Some(-100.0));
        assert_eq!(reversed.camera_wheel_delta(0.0), None);
        assert_eq!(reversed.camera_wheel_delta(f64::NAN), None);
    }

    #[test]
    fn shifted_wheel_routes_to_fov_only_and_respects_independent_switches() {
        use CameraWheelAction::*;
        let mut s = load(json!({ "freeLook": false }));
        assert!(s.mouse_wheel_fov_zoom);
        assert_eq!(s.camera_wheel_action(-100.0, false), Some(Distance(-100.0)));
        assert_eq!(s.camera_wheel_action(-100.0, true), Some(Fov(-100.0)));
        assert_eq!(s.camera_wheel_action(100.0, true), Some(Fov(100.0)));
        s.mouse_wheel_zoom = false;
        assert_eq!(s.camera_wheel_action(-100.0, false), None);
        assert_eq!(s.camera_wheel_action(-100.0, true), Some(Fov(-100.0)));
        s.mouse_wheel_zoom_reverse = true;
        assert_eq!(s.camera_wheel_action(100.0, true), Some(Fov(-100.0)));
        assert_eq!(s.camera_wheel_action(0.0, true), None);
        assert_eq!(s.camera_wheel_action(f64::INFINITY, true), None);
        s.mouse_wheel_fov_zoom = false;
        let s = Settings::from_json(&s.to_json());
        assert!(!s.mouse_wheel_fov_zoom);
        assert_eq!(s.camera_wheel_action(100.0, true), None);
        let s = Settings { mouse_wheel_zoom: true, ..s };
        assert_eq!(s.camera_wheel_action(100.0, true), Some(Distance(-100.0)));
        assert_eq!(s.camera_wheel_action(100.0, false), Some(Distance(-100.0)));
    }

    #[test]
    fn fov_zoom_migration_respects_previously_visible_lens_and_persists() {
        let enabled = load(json!({"zModeCameras": true, "zModeZoom": 32768.0}));
        assert_eq!(enabled.camera_fov_zoom, 32768.0);
        let disabled = load(json!({"zModeCameras": false, "zModeZoom": 32768.0}));
        assert_eq!(disabled.camera_fov_zoom, crate::z_zoom::ZOOM_ONE);
        let custom = Settings { camera_fov_zoom: 81920.0, ..Default::default() };
        assert_eq!(Settings::from_json(&custom.to_json()).camera_fov_zoom, 81920.0);
    }

    #[test]
    fn legacy_stick_checkbox_migrates_to_individual_bindings() {
        use crate::input::pad_bindings::{merge_pad_bindings, pad};
        let enabled = load(json!({"padCameraRotation": true, "padBindings": {"cameraUp": [1], "viewLeft": []}}));
        let b = merge_pad_bindings(Some(&enabled.pad_bindings));
        assert_eq!(b.buttons("cameraUp"), [1, pad::RS_UP]);
        assert_eq!(b.buttons("viewLeft"), [pad::RS_LEFT]);
        assert_eq!(b.buttons("viewRight"), [pad::RS_RIGHT]);
        let mut disabled = load(json!({"padCameraRotation": false, "padBindings": {"cameraUp": [1]}}));
        let b = merge_pad_bindings(Some(&disabled.pad_bindings));
        assert_eq!(b.buttons("cameraUp"), [1]);
        assert!(b.buttons("viewLeft").is_empty());
        assert!(b.buttons("cameraDown").is_empty());
        assert_eq!(b.buttons("zoomIn"), [pad::RIGHT]);
        disabled.pad_bindings.insert("viewLeft".into(), vec![pad::RS_LEFT]);
        disabled.pad_bindings.insert("cameraUp".into(), vec![]);
        let read = Settings::from_json(&disabled.to_json());
        let b = merge_pad_bindings(Some(&read.pad_bindings));
        assert_eq!(b.buttons("viewLeft"), [pad::RS_LEFT]);
        assert!(b.buttons("cameraUp").is_empty());
    }

    #[test]
    fn the_mtm1_classic_preset() {
        let mut s = Settings { graphics: GraphicsChoice::Max, physics: Physics::Mtm2, look: Look::Classic, sparks: true, spark_amount: 3, dust_amount: 3, ..Default::default() };
        apply_mtm1_classic(&mut s);
        assert!(s.mtm1_earth_sky && s.mtm1_trucks_apart && s.original_backdrops && s.mtm1_particles && s.mtm1_sounds && s.backdrops);
        assert!(!s.sparks && !s.dust_effects);
        assert_eq!((s.spark_amount, s.dust_amount), (0, 0));
        assert_eq!(s.look, Look::Enhanced);
        assert!(!s.terrain_overlap);
        assert_eq!(s.physics, Physics::Mtm1);
        assert_eq!(s.graphics, GraphicsChoice::Off);
    }

    #[test]
    fn version_9_turns_the_reflections_off_over_older_saves() {
        let d = Settings::default();
        assert!(!d.water_reflections && !d.truck_reflections && !d.mtm1_earth_sky);
        let old = load(json!({ "version": 8, "waterReflections": true, "truckReflections": true, "mtm1EarthSky": true }));
        assert!(!old.water_reflections && !old.truck_reflections && !old.mtm1_earth_sky);
        let kept = load(json!({ "version": 9, "waterReflections": true, "truckReflections": true, "mtm1EarthSky": true }));
        assert!(kept.water_reflections && kept.truck_reflections && kept.mtm1_earth_sky);
    }

    #[test]
    fn helicopter_response_follows_presets_and_keeps_manual_overrides() {
        let mut s = Settings::default();
        assert_eq!(s.heli_response, HeliResponse::Fast);
        apply_mtm2_classic(&mut s);
        assert_eq!(s.heli_response, HeliResponse::Classic);
        let mut old = s.to_value();
        old.as_object_mut().unwrap().remove("heliResponse");
        assert_eq!(load(old).heli_response, HeliResponse::Classic);
        s.heli_response = HeliResponse::Fast;
        assert_eq!(Settings::from_json(&s.to_json()).heli_response, HeliResponse::Fast);
        apply_mtm2_classic(&mut s);
        apply_open_mtm2(&mut s);
        assert_eq!(s.heli_response, HeliResponse::Fast);
    }

    #[test]
    fn the_mtm2_classic_preset() {
        let mut s = Settings { graphics: GraphicsChoice::Max, sparks: true, spark_amount: 3, water_splash: true, reflections: true, hd_weather: true, ..Default::default() };
        apply_mtm1_classic(&mut s);
        apply_mtm2_classic(&mut s);
        assert!(!s.mtm1_earth_sky && !s.mtm1_trucks_apart && !s.mtm1_particles && !s.mtm1_sounds && !s.hd_weather && !s.reflections && !s.water_splash && !s.sparks && !s.truck_grime);
        assert!(s.original_backdrops && s.grey_dust && s.water_reflections && s.truck_reflections && s.backdrops && s.dust_effects);
        assert!(s.terrain_overlap);
        assert_eq!(s.physics, Physics::Mtm2);
        assert_eq!(s.spark_amount, 0);
        assert_eq!(s.graphics, GraphicsChoice::Off);
    }

    #[test]
    fn the_openmtm2_preset() {
        let mut s = Settings { water_reflections: true, truck_reflections: true, grey_dust: true, ..Default::default() };
        apply_mtm1_classic(&mut s);
        apply_open_mtm2(&mut s);
        assert!(!s.mtm1_earth_sky && !s.mtm1_particles && !s.mtm1_sounds && !s.original_backdrops && !s.grey_dust && !s.water_reflections && !s.truck_reflections);
        assert!(s.tire_tracks && s.water_splash && s.truck_grime && s.terrain_detail && s.hd_weather && s.reflections && s.backdrops);
        assert_eq!(s.physics, Physics::Auto);
        assert_eq!((s.dust_amount, s.spark_amount), (1, 2));
        assert_eq!(s.graphics, GraphicsChoice::Max);
        assert!(VISUAL_OPTIONS.iter().all(|o| (o.get)(&s)));
        let mut grain = Settings { ground_box_grain: true, ..Default::default() };
        apply_open_mtm2(&mut grain);
        assert!(!grain.ground_box_grain);
    }

    #[test]
    fn version_10_keeps_the_chase_camera_clear_and_every_preset_turns_it_on() {
        assert!(Settings::default().camera_clearance);
        assert!(load(json!({ "version": 9, "cameraClearance": false })).camera_clearance);
        assert!(!load(json!({ "version": 10, "cameraClearance": false })).camera_clearance);
        for apply in [apply_mtm1_classic, apply_mtm2_classic, apply_open_mtm2] {
            let mut s = Settings { camera_clearance: false, ..Default::default() };
            apply(&mut s);
            assert!(s.camera_clearance);
        }
    }

    #[test]
    fn the_volumetric_weather_slider_reads_default_where_a_preset_turns_it_on() {
        use crate::visuals::weather_level;
        assert_eq!(weather_level(&Settings::default()), 0);
        assert_eq!(weather_level(&Settings { volumetric_weather: true, ..Default::default() }), 2);
        let mut s = Settings::default();
        apply_open_mtm2(&mut s);
        assert_eq!(weather_level(&s), 2);
    }

    #[test]
    fn an_imported_extensions_settings_and_switch_are_kept() {
        let s = load(json!({ "version": 11, "extensions": { "mtm-drivetrain": { "handbrake": false }, "Bad Id": {}, "x": 3 }, "disabledExtensions": ["tag", "tag", 4, "mtm-drivetrain"] }));
        let s = Settings::from_json(&s.to_json());
        assert_eq!(s.extensions["mtm-drivetrain"], json!({ "handbrake": false }));
        assert!(!s.extensions.contains_key("Bad Id") && !s.extensions.contains_key("x") && s.extensions.contains_key("tag"));
        assert_eq!(s.disabled_extensions, ["tag", "mtm-drivetrain"]);
    }

    #[test]
    fn version_11_moves_mode_settings_into_the_extensions() {
        let moved = load(json!({ "version": 10, "hockeyGoals": 7, "tagMinutes": 12 }));
        assert_eq!(moved.extensions["hockey"], json!({ "goals": 7, "minutes": 10, "suddenDeath": true }));
        assert_eq!(moved.extensions["tag"], json!({ "rules": "openmtm2", "minutes": 12, "proximity": true, "zoneFt": 400, "nearPoints": 1, "farPoints": 5, "itDrain": 1 }));
        assert!(!moved.extra.contains_key("hockeyGoals") && !moved.extra.contains_key("tagMinutes"));
    }

    #[test]
    fn the_classic_presets_set_their_games_trucks_and_cameras() {
        let mut mtm2 = Settings::default();
        apply_mtm2_classic(&mut mtm2);
        assert_eq!(mtm2.ai_behaviour, AiBehaviour::Mtm2);
        assert_eq!(mtm2.camera_system, "mtm2");
        assert!(mtm2.commentary_truck_names);
        let mut mtm1 = Settings::default();
        apply_mtm1_classic(&mut mtm1);
        assert_eq!(mtm1.ai_behaviour, AiBehaviour::Mtm1);
        assert_eq!(mtm1.camera_system, "mtm1");
        assert!(!Settings::default().commentary_truck_names);
        apply_open_mtm2(&mut mtm2);
        assert!(!mtm2.commentary_truck_names);
    }

    #[test]
    fn computer_trucks_drive_as_same_as_physics() {
        assert_eq!(Settings::default().ai_behaviour, AiBehaviour::Omtm2);
        let want = [(Physics::Mtm1, AiBehaviour::Mtm1), (Physics::Mtm2, AiBehaviour::Mtm2), (Physics::Evo1, AiBehaviour::Evo), (Physics::Evo2, AiBehaviour::Evo), (Physics::Cpr, AiBehaviour::Mtm2), (Physics::Auto, AiBehaviour::Omtm2)];
        for (p, ai) in want {
            assert_eq!(resolve_ai_behaviour(AiBehaviour::Physics, p), ai, "{p}");
        }
        assert_eq!(resolve_ai_behaviour(AiBehaviour::Mtm1, Physics::Evo2), AiBehaviour::Mtm1);
        // An unknown stored behaviour is the default, OMTM2.
        assert_eq!(load(json!({ "aiBehaviour": "nonsense" })).ai_behaviour, AiBehaviour::Omtm2);
    }

    #[test]
    fn version_17_turns_the_game_font_on() {
        assert!(load(json!({ "version": 16, "systemFont": false })).system_font);
        assert!(!load(json!({ "version": 17, "systemFont": false })).system_font);
        let mut s = Settings::default();
        apply_mtm2_classic(&mut s);
        assert!(!s.system_font);
        apply_open_mtm2(&mut s);
        assert!(s.system_font);
    }

    #[test]
    fn the_map_and_the_names_by_preset() {
        let d = Settings::default();
        assert_eq!(d.map_transparency, 0.5);
        assert!(d.system_font && !d.caption_bar && d.solo_chat);
        assert_eq!(d.map_style, MapStyle::Openmtm2);
        assert_eq!(d.name_transparency, 0.5);
        assert_eq!((d.open_map_mode, d.open_map_zoom), (1, 2.0));
        let mut mtm2 = d.clone();
        apply_mtm2_classic(&mut mtm2);
        assert_eq!(mtm2.map_transparency, 0.0);
        assert!(mtm2.caption_bar);
        for apply in [apply_mtm1_classic, apply_mtm2_classic] {
            let mut s = Settings::default();
            apply(&mut s);
            assert_eq!(s.map_style, MapStyle::Classic);
            assert_eq!(s.name_transparency, 0.0);
        }
        apply_open_mtm2(&mut mtm2);
        assert_eq!(mtm2.map_transparency, 0.5);
        assert!(!mtm2.caption_bar && mtm2.solo_chat);
        assert_eq!(mtm2.map_style, MapStyle::Openmtm2);
    }

    #[test]
    fn settings_kept_across_races() {
        let d = Settings::default();
        assert_eq!(d.names, 0);
        assert_eq!(d.chase_mirror_size, ChaseMirrorSize::Original);
        assert!(d.drag_roster.is_empty());
        assert_eq!(d.steer_model, SteerModel::Original);
        assert_eq!(d.steer_range, 90);
        assert_eq!(d.pad_steering, PadSteeringSetting::Analog);
        let old = load(json!({ "version": 13, "view": 2 }));
        assert_eq!(old.names, 0);
        assert!(old.drag_beams);
        assert_eq!(load(json!({ "version": 13, "names": 2 })).names, 2);
        assert!(!d.skip_start_screen, "off by default");
        assert!(!old.skip_start_screen);
        assert!(load(json!({ "skipStartScreen": true })).skip_start_screen);
        assert!(Settings::from_json(&Settings { skip_start_screen: true, ..Default::default() }.to_json()).skip_start_screen);
        assert!(!d.auto_fullscreen, "off by default");
        assert!(!old.auto_fullscreen, "older saves leave it off");
        assert!(load(json!({ "autoFullscreen": true })).auto_fullscreen);
        assert!(Settings::from_json(&Settings { auto_fullscreen: true, ..Default::default() }.to_json()).auto_fullscreen);
    }

    #[test]
    fn few_dust_and_auto_aa_from_version_14() {
        assert_eq!(Settings::default().dust_amount, 1);
        assert_eq!(load(json!({ "version": 13, "dustAmount": 2 })).dust_amount, 1);
        assert_eq!(load(json!({ "version": 13, "dustAmount": 3 })).dust_amount, 3);
        assert_eq!(load(json!({ "version": 14, "dustAmount": 2 })).dust_amount, 2);
        assert_eq!(load(json!({ "version": 13, "aa": "msaa" })).aa, AaChoice::Auto);
        assert_eq!(load(json!({ "version": 13, "aa": "smaa" })).aa, AaChoice::Smaa);
        assert_eq!(load(json!({ "version": 14, "aa": "msaa" })).aa, AaChoice::Msaa);
        assert_eq!(Settings::default().aa, AaChoice::Auto);
    }

    #[test]
    fn the_physics_a_race_runs() {
        assert_eq!(resolve_physics(Physics::Auto, Some("EVO2:JEEP.TRK"), Some("MTM2")), Physics::Evo2);
        assert_eq!(resolve_physics(Physics::Auto, Some("BIGFOOT.TRK"), None), Physics::Omtm2);
        assert_eq!(resolve_physics(Physics::Auto, Some("BIGFOOT.TRK"), Some("CPR")), Physics::Mtm2);
        assert_eq!(resolve_physics(Physics::Track, None, Some("MTM1")), Physics::Mtm1);
        assert_eq!(resolve_physics(Physics::Mtm2, None, Some("EVO1")), Physics::Evo1);
        // Auto (by vehicle) keeps the vehicle's model on an Evo track: an MTM2 truck on OpenMTM2's (user 2026-12-15).
        assert_eq!(resolve_physics(Physics::Auto, Some("OVERKILL.TRK"), Some("EVO2")), Physics::Omtm2);
        assert_eq!(resolve_physics(Physics::Auto, Some("EVO2:FRSC4.TRK"), Some("EVO2")), Physics::Evo2);
        assert_eq!(resolve_physics(Physics::Auto, Some("EVO1:CBLS24.TRK"), Some("EVO2")), Physics::Evo1);
        assert_eq!(resolve_physics(Physics::Track, Some("OVERKILL.TRK"), Some("EVO2")), Physics::Evo2);
        assert_eq!(resolve_physics(Physics::Cp4, None, None), Physics::Cp4);
        assert_eq!(physics_model("nonsense").id, Physics::Mtm2);
    }

    #[test]
    fn values_of_the_wrong_kind_take_their_defaults_and_the_rest_is_kept() {
        let s = load(json!({ "version": 16, "laps": "many", "units": "furlongs", "weather": "random", "touchControls": "on", "vr": { "hud": false }, "cp4NormalMapStrength": 900, "sound": { "music": 0.3 } }));
        assert_eq!(s.laps, 3);
        assert_eq!(s.units, Units::Mph);
        assert_eq!(s.weather, WeatherChoice::Random);
        assert_eq!(s.cp4_normal_map_strength, 300.0);
        assert_eq!(s.sound.music, 0.3);
        assert_eq!(s.sound.master, 1.0);
        // The browser's settings stay as they were, for a file taken back to OpenMTM2.
        assert_eq!(s.extra["touchControls"], "on");
        assert!(!s.vr.hud);
        assert_eq!(Settings::from_json("{ not json"), Settings::default());
        assert_eq!(Settings::migrate(json!([1, 2])), Settings::default());
    }

    #[test]
    fn the_json_keys_are_openmtm2s() {
        let v = Settings::default().to_value();
        for key in ["aiYeeHaw", "cp4SubstepsOffline", "zModeZoom", "mtm1NoOverlap", "looseWheelsRepairS", "hdWeather", "fpsLimitValue", "replayFreeLook", "skipStartScreen", "autoFullscreen", "omcMounts"] {
            assert!(v.get(key).is_some(), "{key}");
        }
        assert_eq!(v["net"]["chatFadeS"], 8);
        assert_eq!(v["sound"]["centreCommentary"], true);
        assert_eq!(v["weather"], 0);
        assert_eq!(v["language"], Value::Null);
    }

    #[test]
    fn setup_graphics() {
        let mut s = Settings::default();
        assert_eq!(setup_graphics_of(&s), SetupGraphics::Standard);
        apply_setup_graphics(&mut s, SetupGraphics::Enhanced);
        assert_eq!(setup_graphics_of(&s), SetupGraphics::Enhanced);
        apply_setup_graphics(&mut s, SetupGraphics::Standard);
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn languages_and_overlap() {
        assert_eq!(detect_language(&["es-CL", "en"]), "es");
        assert_eq!(detect_language(&["fr"]), "en");
        assert_eq!(language_of(&Settings { language: Some("es".into()), ..Default::default() }, &["en"]), "es");
        assert_eq!(tile_overlap_of(&Settings::default()), None);
        assert_eq!(tile_overlap_of(&Settings { terrain_overlap: false, ..Default::default() }), Some(false));
        assert_eq!(tile_overlap_of(&Settings { mtm1_no_overlap: false, ..Default::default() }), Some(true));
    }
}
