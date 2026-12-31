//! Physically based material layers over stock game models, trucks and tracks (OpenMetalCrush desktop addition,
//! docs/PBR_MATERIALS.md).
//!
//! Pure rules with no IO and no threads, so this crate continues to build for wasm32.
//!
//! A material layer never contains or modifies copyrighted game assets. Instead, it attaches physically based
//! surface parameters (roughness, metallic, automotive clearcoat, normal relief, occlusion, emissive glow,
//! weather wetness response), UV-region sub-material overrides, and references to separate author-supplied
//! material maps onto stock assets by target matching (scope, track, truck, model, texture stem, or `.TTY`
//! terrain surface kind). Layers compose in priority order: built-in clean-room stock defaults first, built-in
//! semantic stem rules second, and external user or community material packs on top.

use serde::{Deserialize, Serialize};

/// Format tag every external material pack manifest carries (`pack.json` / `materials.json`).
pub const MATERIAL_PACK_FORMAT: &str = "omc-material-layer";
/// Current manifest schema version.
pub const MATERIAL_PACK_VERSION: u32 = 1;
/// Default surface relief strength percent (Options -> Display -> Advanced -> Material layers).
pub const DEFAULT_PBR_STRENGTH: u32 = 100;
/// Maximum surface relief strength percent.
pub const MAX_PBR_STRENGTH: u32 = 200;

/// What kind of game surface a rule targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MaterialScope {
    #[default]
    Any,
    TruckBody,
    TruckTire,
    TruckAxle,
    TruckDriveshaft,
    TruckSuspension,
    TruckCockpit,
    TrackModel,
    Terrain,
    GroundBox,
}

impl MaterialScope {
    /// Whether this scope matches a query's scope.
    pub fn matches(self, query: MaterialScope) -> bool {
        self == MaterialScope::Any || self == query
    }

    /// Whether this scope belongs to a vehicle part.
    pub fn is_vehicle(self) -> bool {
        matches!(
            self,
            MaterialScope::TruckBody
                | MaterialScope::TruckTire
                | MaterialScope::TruckAxle
                | MaterialScope::TruckDriveshaft
                | MaterialScope::TruckSuspension
                | MaterialScope::TruckCockpit
        )
    }
}

/// High-level physical surface presets that set coherent PBR defaults and guide in-memory map synthesis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SurfacePreset {
    #[default]
    Generic,
    AutomotivePaint,
    PaintedMetal,
    Chrome,
    BrushedMetal,
    RustedMetal,
    Rubber,
    Glass,
    Wood,
    Concrete,
    Asphalt,
    Brick,
    Rock,
    Dirt,
    Grass,
    Mud,
    Sand,
    Snow,
    Ice,
    Foliage,
    Fabric,
    Plastic,
    EmissiveLamp,
}

impl SurfacePreset {
    /// How much of rain's shine ground of this matter holds, 0 to 1 (ground.wgsl `GroundMat::sheen`): earth, sand and
    /// grass drink the rain and only darken, while water stands as a film on what does not let it in. It holds whatever
    /// wet roughness a pack gives the ground.
    pub fn rain_sheen(self) -> f32 {
        match self {
            Self::Dirt | Self::Sand | Self::Grass | Self::Foliage | Self::Fabric => 0.08,
            Self::Snow | Self::Generic => 0.12,
            Self::Wood | Self::Brick | Self::Rubber => 0.2,
            Self::Rock | Self::Mud => 0.25,
            Self::Concrete => 0.35,
            Self::Asphalt => 0.45,
            Self::RustedMetal => 0.5,
            Self::AutomotivePaint | Self::PaintedMetal | Self::Chrome | Self::BrushedMetal | Self::Glass | Self::Ice | Self::Plastic | Self::EmissiveLamp => 1.0,
        }
    }

    /// Whether the preset is ground or the plain matter laid in it: dirt, grass, sand, mud, rock, concrete, asphalt,
    /// brick and wood. Ground of these kinds shares `GROUND_REFLECTANCE`.
    pub fn is_ground(self) -> bool {
        matches!(
            self,
            SurfacePreset::Dirt
                | SurfacePreset::Grass
                | SurfacePreset::Sand
                | SurfacePreset::Mud
                | SurfacePreset::Rock
                | SurfacePreset::Concrete
                | SurfacePreset::Asphalt
                | SurfacePreset::Brick
                | SurfacePreset::Wood
        )
    }
}

/// The reflectance all ground of a kind that `SurfacePreset::is_ground` names takes in the terrain and ground box scopes
/// (F0 about 0.023, as dirt and grass), unless a rule sets its own. Their presets differ (rock and concrete 0.5, dirt
/// 0.35) for the models that take them, but on the ground a gravel lane beside dirt then shone twice as bright in the
/// sky's reflection: a patch that stood out for no reason anyone could see.
pub const GROUND_REFLECTANCE: f32 = 0.38;

/// How a terrain rule's `normalMap` and `ormMap` lie on the ground (`mapSpace`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MapSpace {
    /// One repeat of the map covers the stock tile exactly as its diffuse does, and turns and mirrors with the tile.
    #[default]
    Tile,
    /// The map repeats every `mapFeet` feet along the world's X and Z, whatever way the cell turns its tile. Its +X
    /// faces game +X and its +Y (the image's top) game +Z, as an unturned tile lies.
    World,
}

/// Feet a world-space terrain map repeats over when its rule gives no `mapFeet`: one terrain cell, the ground a tile
/// covers.
pub const DEFAULT_MAP_FEET: f32 = 32.0;
/// The shortest and longest repeat a world-space terrain map may take, feet.
pub const MIN_MAP_FEET: f32 = 0.25;
pub const MAX_MAP_FEET: f32 = 1024.0;

/// Normalized UV rectangle `[u0, v0, u1, v1]` in `0..=1` overriding PBR properties on part of a stock texture
/// (for example, separating a windshield, chrome bumper, grille, or headlight on a single stock truck sheet
/// without shipping any copyrighted pixels).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UvRegionOverride {
    /// `[u_min, v_min, u_max, v_max]`, clamped to `0..=1` when rasterized.
    pub rect: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<SurfacePreset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearcoat: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearcoat_roughness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ao: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_color: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_night_only: Option<bool>,
}

/// Filter selecting which stock textures, models, trucks, tracks or terrain tiles a rule applies to.
/// All specified fields must match (case-insensitive `*` and `?` wildcards).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialTarget {
    #[serde(default)]
    pub scope: MaterialScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truck: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    /// Terrain `.TTY` surface kind name (e.g. `"cement"`, `"dirt"`, `"grass"`, `"mud"`, `"rock"`, `"wood"`, `"metal"`, `"ice"`, `"snow"`, `"sand"`, `"gravel"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_kind: Option<String>,
}

/// Sparse PBR material overrides carried by a rule. Any `None` field leaves the lower layer's value intact.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialLayer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<SurfacePreset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearcoat: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearcoat_roughness: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ao_strength: Option<f32>,
    /// Dielectric F0 reflectance control (`0.5` -> standard 0.04 dielectric F0, `1.0` -> 0.16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reflectance: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_color: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_night_only: Option<bool>,
    /// Multiplier applied to roughness when the surface is wet in Rain (`0.1..=1.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wet_roughness: Option<f32>,
    /// Porosity darkening applied in Rain (`0.0..=0.6`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wet_darken: Option<f32>,
    /// Micro-detail normal relief strength (`0.0..=2.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail_strength: Option<f32>,
    /// Whether the engine may synthesize normal/ORM/clearcoat maps in memory when no external map is supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_synthesize: Option<bool>,
    /// External sidecar maps relative to the pack root (never stock diffuse textures).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orm_map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness_map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic_map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ao_map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearcoat_map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_map: Option<String>,
    /// How a terrain rule's maps lie on the ground: over the tile (the default) or over the world (`MapSpace`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_space: Option<MapSpace>,
    /// Feet a world-space terrain map repeats over along X and Z (`DEFAULT_MAP_FEET` when none composes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_feet: Option<f32>,
    /// Clean-room UV-region overrides rasterized into the resolved material maps at load time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<UvRegionOverride>,
}

/// One rule inside a material layer pack.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialRule {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub target: MaterialTarget,
    #[serde(default)]
    pub layer: MaterialLayer,
}

/// Top-level JSON manifest of an external material layer pack (`pack.json` / `materials.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialPackManifest {
    #[serde(default = "default_format")]
    pub format: String,
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    /// Optional load priority (higher overrides lower; ties break by pack order).
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub rules: Vec<MaterialRule>,
}

fn default_format() -> String {
    MATERIAL_PACK_FORMAT.to_string()
}

fn default_version() -> u32 {
    MATERIAL_PACK_VERSION
}

impl Default for MaterialPackManifest {
    fn default() -> Self {
        Self {
            format: default_format(),
            version: default_version(),
            name: String::new(),
            author: String::new(),
            description: String::new(),
            priority: 0,
            rules: Vec::new(),
        }
    }
}

impl MaterialPackManifest {
    /// Parses a manifest from JSON, verifying its format tag and version.
    pub fn parse_json(text: &str) -> Result<Self, String> {
        let m: Self = serde_json::from_str(text).map_err(|e| format!("invalid material pack JSON: {e}"))?;
        if !m.format.is_empty() && m.format != MATERIAL_PACK_FORMAT {
            return Err(format!("unexpected material pack format {:?} (expected {:?})", m.format, MATERIAL_PACK_FORMAT));
        }
        if m.version == 0 || m.version > MATERIAL_PACK_VERSION {
            return Err(format!("unsupported material pack version {} (max supported {})", m.version, MATERIAL_PACK_VERSION));
        }
        Ok(m)
    }
}

/// Context describing one stock surface being resolved against the layer stack.
#[derive(Debug, Clone, Copy, Default)]
pub struct MaterialQuery<'a> {
    pub scope: MaterialScope,
    pub track: Option<&'a str>,
    pub truck: Option<&'a str>,
    pub model: Option<&'a str>,
    pub texture: Option<&'a str>,
    /// Terrain `.TTY` value (`type * 100 + depth`), if this is a terrain tile.
    pub tty_value: Option<i32>,
    pub cutout: bool,
    pub blended: bool,
    pub shiny: bool,
    pub foliage: bool,
}

/// External map paths selected by the highest-priority matching rule (plus its pack index).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedMaps {
    pub pack_index: Option<usize>,
    /// The packs whose convention sidecar maps (`<STEM>_N.png` and the rest, named by no rule) may serve this
    /// surface, lowest priority first: every pack except one whose rules name this texture only for other scopes,
    /// tracks, trucks or models. So a truck's own pack does not lend its tire or running gear maps to other trucks.
    pub sidecar_packs: Vec<usize>,
    pub normal_map: Option<String>,
    pub orm_map: Option<String>,
    pub roughness_map: Option<String>,
    pub metallic_map: Option<String>,
    pub ao_map: Option<String>,
    pub emissive_map: Option<String>,
    pub clearcoat_map: Option<String>,
    pub height_map: Option<String>,
}

/// Final resolved PBR surface properties after composing every matching layer.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedMaterial {
    pub preset: SurfacePreset,
    pub roughness: f32,
    pub metallic: f32,
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    pub normal_strength: f32,
    pub ao_strength: f32,
    pub reflectance: f32,
    pub emissive_color: [f32; 3],
    pub emissive_strength: f32,
    pub emissive_night_only: bool,
    pub wet_roughness: f32,
    pub wet_darken: f32,
    pub detail_strength: f32,
    pub auto_synthesize: bool,
    pub maps: ResolvedMaps,
    /// How terrain maps lie on the ground, and feet a world-space map repeats over.
    pub map_space: MapSpace,
    pub map_feet: f32,
    pub regions: Vec<UvRegionOverride>,
}

impl Default for ResolvedMaterial {
    fn default() -> Self {
        Self::from_preset(SurfacePreset::Generic)
    }
}

impl ResolvedMaterial {
    /// Baseline physical parameters for a semantic surface preset.
    pub fn from_preset(preset: SurfacePreset) -> Self {
        let mut m = Self {
            preset,
            roughness: 0.72,
            metallic: 0.0,
            clearcoat: 0.0,
            clearcoat_roughness: 0.12,
            normal_strength: 0.85,
            ao_strength: 0.65,
            reflectance: 0.5,
            emissive_color: [0.0; 3],
            emissive_strength: 0.0,
            emissive_night_only: false,
            wet_roughness: 0.45,
            wet_darken: 0.22,
            detail_strength: 0.4,
            auto_synthesize: true,
            maps: ResolvedMaps::default(),
            map_space: MapSpace::Tile,
            map_feet: DEFAULT_MAP_FEET,
            regions: Vec::new(),
        };
        match preset {
            SurfacePreset::Generic => {}
            SurfacePreset::AutomotivePaint => {
                // Solid gloss colour under a deep clear coat, as monster truck bodies of the late 1990s were
                // painted; a metallic paint is a pack's choice.
                m.roughness = 0.22;
                m.metallic = 0.04;
                m.clearcoat = 0.92;
                m.clearcoat_roughness = 0.07;
                m.normal_strength = 0.75;
                m.ao_strength = 0.70;
                m.wet_roughness = 0.28;
                m.wet_darken = 0.04;
                m.detail_strength = 0.25;
            }
            SurfacePreset::PaintedMetal => {
                m.roughness = 0.44;
                m.metallic = 0.35;
                m.clearcoat = 0.35;
                m.clearcoat_roughness = 0.16;
                m.normal_strength = 0.85;
                m.wet_roughness = 0.35;
                m.wet_darken = 0.08;
            }
            SurfacePreset::Chrome => {
                m.roughness = 0.14;
                m.metallic = 0.96;
                m.clearcoat = 0.0;
                m.normal_strength = 0.45;
                m.ao_strength = 0.55;
                m.wet_roughness = 0.50;
                m.wet_darken = 0.0;
                m.detail_strength = 0.15;
            }
            SurfacePreset::BrushedMetal => {
                m.roughness = 0.36;
                m.metallic = 0.84;
                m.clearcoat = 0.10;
                m.clearcoat_roughness = 0.20;
                m.normal_strength = 0.90;
                m.ao_strength = 0.72;
                m.wet_roughness = 0.42;
                m.wet_darken = 0.05;
                m.detail_strength = 0.55;
            }
            SurfacePreset::RustedMetal => {
                m.roughness = 0.78;
                m.metallic = 0.38;
                m.clearcoat = 0.0;
                m.normal_strength = 1.15;
                m.ao_strength = 0.80;
                m.wet_roughness = 0.40;
                m.wet_darken = 0.26;
                m.detail_strength = 0.75;
            }
            SurfacePreset::Rubber => {
                m.roughness = 0.86;
                m.metallic = 0.0;
                m.clearcoat = 0.0;
                m.normal_strength = 1.20;
                m.ao_strength = 0.85;
                m.reflectance = 0.42;
                m.wet_roughness = 0.48;
                m.wet_darken = 0.18;
                m.detail_strength = 0.70;
            }
            SurfacePreset::Glass => {
                m.roughness = 0.06;
                m.metallic = 0.04;
                m.clearcoat = 1.0;
                m.clearcoat_roughness = 0.03;
                m.normal_strength = 0.15;
                m.ao_strength = 0.25;
                m.reflectance = 0.65;
                m.wet_roughness = 0.40;
                m.wet_darken = 0.0;
                m.detail_strength = 0.05;
            }
            SurfacePreset::Wood => {
                m.roughness = 0.76;
                m.metallic = 0.0;
                m.clearcoat = 0.0;
                m.normal_strength = 1.05;
                m.ao_strength = 0.75;
                m.wet_roughness = 0.42;
                m.wet_darken = 0.32;
                m.detail_strength = 0.65;
            }
            SurfacePreset::Concrete => {
                m.roughness = 0.82;
                m.metallic = 0.0;
                m.clearcoat = 0.0;
                m.normal_strength = 0.95;
                m.ao_strength = 0.75;
                m.wet_roughness = 0.32;
                m.wet_darken = 0.30;
                m.detail_strength = 0.60;
            }
            SurfacePreset::Asphalt => {
                m.roughness = 0.74;
                m.metallic = 0.0;
                m.clearcoat = 0.0;
                m.normal_strength = 0.90;
                m.ao_strength = 0.72;
                m.reflectance = 0.48;
                m.wet_roughness = 0.22;
                m.wet_darken = 0.34;
                m.detail_strength = 0.65;
            }
            SurfacePreset::Brick => {
                m.roughness = 0.84;
                m.metallic = 0.0;
                m.clearcoat = 0.0;
                m.normal_strength = 1.25;
                m.ao_strength = 0.85;
                m.wet_roughness = 0.38;
                m.wet_darken = 0.32;
                m.detail_strength = 0.75;
            }
            SurfacePreset::Rock => {
                m.roughness = 0.84;
                m.metallic = 0.0;
                m.clearcoat = 0.0;
                m.normal_strength = 1.25;
                m.ao_strength = 0.82;
                m.wet_roughness = 0.34;
                m.wet_darken = 0.28;
                m.detail_strength = 0.80;
            }
            SurfacePreset::Dirt => {
                m.roughness = 0.92;
                m.metallic = 0.0;
                m.clearcoat = 0.0;
                m.normal_strength = 1.05;
                m.ao_strength = 0.75;
                m.reflectance = 0.35;
                m.wet_roughness = 0.36;
                m.wet_darken = 0.35;
                m.detail_strength = 0.70;
            }
            SurfacePreset::Grass => {
                m.roughness = 0.90;
                m.metallic = 0.0;
                m.clearcoat = 0.0;
                m.normal_strength = 0.85;
                m.ao_strength = 0.70;
                m.reflectance = 0.36;
                m.wet_roughness = 0.55;
                m.wet_darken = 0.22;
                m.detail_strength = 0.55;
            }
            SurfacePreset::Mud => {
                m.roughness = 0.44;
                m.metallic = 0.0;
                m.clearcoat = 0.28;
                m.clearcoat_roughness = 0.20;
                m.normal_strength = 0.95;
                m.ao_strength = 0.78;
                m.wet_roughness = 0.28;
                m.wet_darken = 0.25;
                m.detail_strength = 0.60;
            }
            SurfacePreset::Sand => {
                m.roughness = 0.88;
                m.metallic = 0.0;
                m.clearcoat = 0.0;
                m.normal_strength = 0.75;
                m.ao_strength = 0.60;
                m.reflectance = 0.42;
                m.wet_roughness = 0.34;
                m.wet_darken = 0.34;
                m.detail_strength = 0.50;
            }
            SurfacePreset::Snow => {
                m.roughness = 0.70;
                m.metallic = 0.0;
                m.clearcoat = 0.18;
                m.clearcoat_roughness = 0.30;
                m.normal_strength = 0.65;
                m.ao_strength = 0.50;
                m.reflectance = 0.52;
                m.wet_roughness = 0.55;
                m.wet_darken = 0.08;
                m.detail_strength = 0.45;
            }
            SurfacePreset::Ice => {
                m.roughness = 0.14;
                m.metallic = 0.0;
                m.clearcoat = 0.92;
                m.clearcoat_roughness = 0.06;
                m.normal_strength = 0.40;
                m.ao_strength = 0.35;
                m.reflectance = 0.45;
                m.wet_roughness = 0.40;
                m.wet_darken = 0.04;
                m.detail_strength = 0.25;
            }
            SurfacePreset::Foliage => {
                m.roughness = 0.76;
                m.metallic = 0.0;
                m.clearcoat = 0.0;
                m.normal_strength = 0.55;
                m.ao_strength = 0.50;
                m.reflectance = 0.38;
                m.wet_roughness = 0.50;
                m.wet_darken = 0.15;
                m.detail_strength = 0.30;
            }
            SurfacePreset::Fabric => {
                m.roughness = 0.92;
                m.metallic = 0.0;
                m.clearcoat = 0.0;
                m.normal_strength = 0.70;
                m.ao_strength = 0.75;
                m.reflectance = 0.32;
                m.wet_roughness = 0.65;
                m.wet_darken = 0.38;
                m.detail_strength = 0.55;
            }
            SurfacePreset::Plastic => {
                m.roughness = 0.42;
                m.metallic = 0.0;
                m.clearcoat = 0.30;
                m.clearcoat_roughness = 0.18;
                m.normal_strength = 0.50;
                m.ao_strength = 0.60;
                m.wet_roughness = 0.35;
                m.wet_darken = 0.05;
                m.detail_strength = 0.20;
            }
            SurfacePreset::EmissiveLamp => {
                m.roughness = 0.12;
                m.metallic = 0.05;
                m.clearcoat = 0.85;
                m.clearcoat_roughness = 0.06;
                m.normal_strength = 0.25;
                m.ao_strength = 0.20;
                m.emissive_color = [1.0, 0.94, 0.80];
                m.emissive_strength = 1.6;
                m.emissive_night_only = true;
                m.wet_roughness = 0.45;
                m.wet_darken = 0.0;
                m.detail_strength = 0.10;
            }
        }
        m
    }

    /// A preset's values as the ground takes them when no rule names the ground: its own, with the reflectance ground
    /// shares when it is ground (`GROUND_REFLECTANCE`).
    pub fn ground_preset(preset: SurfacePreset) -> Self {
        let mut m = Self::from_preset(preset);
        if preset.is_ground() {
            m.reflectance = GROUND_REFLECTANCE;
        }
        m
    }

    /// Dielectric F0 reflectance derived from `reflectance` (`0.16 * r^2`, matching Filament/glTF).
    pub fn dielectric_f0(&self) -> f32 {
        let r = self.reflectance.clamp(0.0, 1.0);
        0.16 * r * r
    }

    /// Applies a sparse `MaterialLayer` on top of this resolved material.
    pub fn apply(&mut self, layer: &MaterialLayer, pack_index: Option<usize>) {
        if let Some(preset) = layer.preset {
            let base = Self::from_preset(preset);
            self.preset = preset;
            self.roughness = base.roughness;
            self.metallic = base.metallic;
            self.clearcoat = base.clearcoat;
            self.clearcoat_roughness = base.clearcoat_roughness;
            self.normal_strength = base.normal_strength;
            self.ao_strength = base.ao_strength;
            self.reflectance = base.reflectance;
            self.emissive_color = base.emissive_color;
            self.emissive_strength = base.emissive_strength;
            self.emissive_night_only = base.emissive_night_only;
            self.wet_roughness = base.wet_roughness;
            self.wet_darken = base.wet_darken;
            self.detail_strength = base.detail_strength;
        }
        if let Some(v) = layer.roughness {
            self.roughness = v.clamp(0.04, 1.0);
        }
        if let Some(v) = layer.metallic {
            self.metallic = v.clamp(0.0, 1.0);
        }
        if let Some(v) = layer.clearcoat {
            self.clearcoat = v.clamp(0.0, 1.0);
        }
        if let Some(v) = layer.clearcoat_roughness {
            self.clearcoat_roughness = v.clamp(0.02, 1.0);
        }
        if let Some(v) = layer.normal_strength {
            self.normal_strength = v.clamp(0.0, 3.0);
        }
        if let Some(v) = layer.ao_strength {
            self.ao_strength = v.clamp(0.0, 1.0);
        }
        if let Some(v) = layer.reflectance {
            self.reflectance = v.clamp(0.0, 1.0);
        }
        if let Some(c) = layer.emissive_color {
            self.emissive_color = c.map(|x| x.clamp(0.0, 4.0));
        }
        if let Some(v) = layer.emissive_strength {
            self.emissive_strength = v.clamp(0.0, 8.0);
        }
        if let Some(v) = layer.emissive_night_only {
            self.emissive_night_only = v;
        }
        if let Some(v) = layer.wet_roughness {
            self.wet_roughness = v.clamp(0.08, 1.0);
        }
        if let Some(v) = layer.wet_darken {
            self.wet_darken = v.clamp(0.0, 0.6);
        }
        if let Some(v) = layer.detail_strength {
            self.detail_strength = v.clamp(0.0, 2.0);
        }
        if let Some(v) = layer.auto_synthesize {
            self.auto_synthesize = v;
        }
        let any_map = layer.normal_map.is_some()
            || layer.orm_map.is_some()
            || layer.roughness_map.is_some()
            || layer.metallic_map.is_some()
            || layer.ao_map.is_some()
            || layer.emissive_map.is_some()
            || layer.clearcoat_map.is_some()
            || layer.height_map.is_some();
        if any_map {
            self.maps.pack_index = pack_index;
        }
        if let Some(p) = &layer.normal_map {
            self.maps.normal_map = Some(p.clone());
        }
        if let Some(p) = &layer.orm_map {
            self.maps.orm_map = Some(p.clone());
        }
        if let Some(p) = &layer.roughness_map {
            self.maps.roughness_map = Some(p.clone());
        }
        if let Some(p) = &layer.metallic_map {
            self.maps.metallic_map = Some(p.clone());
        }
        if let Some(p) = &layer.ao_map {
            self.maps.ao_map = Some(p.clone());
        }
        if let Some(p) = &layer.emissive_map {
            self.maps.emissive_map = Some(p.clone());
        }
        if let Some(p) = &layer.clearcoat_map {
            self.maps.clearcoat_map = Some(p.clone());
        }
        if let Some(p) = &layer.height_map {
            self.maps.height_map = Some(p.clone());
        }
        if let Some(v) = layer.map_space {
            self.map_space = v;
        }
        if let Some(v) = layer.map_feet.filter(|v| v.is_finite()) {
            self.map_feet = v.clamp(MIN_MAP_FEET, MAX_MAP_FEET);
        }
        if !layer.regions.is_empty() {
            self.regions.extend(layer.regions.iter().cloned());
        }
    }
}

/// Canonical `.TTY` surface kind name from a terrain texture value (`type * 100 + depth`, MTM2_PHYSICS.md 2.3).
pub fn tty_surface_kind(texture_value: i32) -> &'static str {
    match texture_value / 100 {
        1 => "cement",
        2 => "dirt",
        3 | 13 => "water",
        4 => "mud",
        5 => "sand",
        6 => "grass",
        7 => "gravel",
        8 => "ice",
        9 => "snow",
        10 => "metal",
        11 => "wood",
        12 => "rock",
        _ => "default",
    }
}

/// Default semantic preset for a terrain `.TTY` value.
pub fn tty_surface_preset(texture_value: i32) -> SurfacePreset {
    match texture_value / 100 {
        1 => SurfacePreset::Asphalt,
        2 => SurfacePreset::Dirt,
        3 | 13 => SurfacePreset::Mud,
        4 => SurfacePreset::Mud,
        5 => SurfacePreset::Sand,
        6 => SurfacePreset::Grass,
        7 => SurfacePreset::Rock,
        8 => SurfacePreset::Ice,
        9 => SurfacePreset::Snow,
        10 => SurfacePreset::BrushedMetal,
        11 => SurfacePreset::Wood,
        12 => SurfacePreset::Rock,
        _ => SurfacePreset::Dirt,
    }
}

/// Normalizes a path or asset name to its uppercase stem without folder or extension.
pub fn asset_stem(name: &str) -> String {
    let base = name.rsplit(['\\', '/']).next().unwrap_or("");
    let stem = match base.rfind('.') {
        Some(i) if i > 0 => &base[..i],
        _ => base,
    };
    stem.to_ascii_uppercase()
}

/// Case-insensitive glob matching supporting `*` (any sequence) and `?` (single character).
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<u8> = pattern.bytes().map(|b| b.to_ascii_uppercase()).collect();
    let t: Vec<u8> = text.bytes().map(|b| b.to_ascii_uppercase()).collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_pi, mut star_ti) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_pi = Some(pi);
            pi += 1;
            star_ti = ti;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

impl MaterialTarget {
    /// Whether this target names `texture` by its own pattern (a target with no texture pattern names none).
    pub fn names_texture(&self, texture: Option<&str>) -> bool {
        match (&self.texture, texture) {
            (Some(p), Some(v)) => {
                let stem = asset_stem(v);
                glob_match(p, v) || (!stem.is_empty() && glob_match(p, &stem))
            }
            _ => false,
        }
    }

    /// Whether this target matches `q`.
    pub fn matches(&self, q: &MaterialQuery<'_>) -> bool {
        if !self.scope.matches(q.scope) {
            return false;
        }
        let check = |pat: &Option<String>, val: Option<&str>| match pat {
            None => true,
            Some(p) => match val {
                Some(v) => {
                    let stem = asset_stem(v);
                    glob_match(p, v) || (!stem.is_empty() && glob_match(p, &stem))
                }
                None => false,
            },
        };
        if !check(&self.track, q.track) {
            return false;
        }
        if !check(&self.truck, q.truck) {
            return false;
        }
        if !check(&self.model, q.model) {
            return false;
        }
        if !check(&self.texture, q.texture) {
            return false;
        }
        if let Some(kind) = &self.surface_kind {
            let Some(v) = q.tty_value else { return false };
            if !glob_match(kind, tty_surface_kind(v)) {
                return false;
            }
        }
        true
    }
}

/// Ordered stack of material layer packs (built-in clean-room defaults + external packs).
#[derive(Debug, Clone, Default)]
pub struct MaterialLayerStack {
    builtin: Vec<MaterialRule>,
    /// External packs sorted by `(priority, load_order)` along with their original pack index.
    packs: Vec<(usize, MaterialPackManifest)>,
    /// Global switch for procedural in-memory map synthesis when a material has no external maps.
    pub auto_synthesize: bool,
}

impl MaterialLayerStack {
    /// Creates a stack with the built-in clean-room stock rules and optional external packs.
    pub fn new(external: Vec<MaterialPackManifest>, auto_synthesize: bool) -> Self {
        let mut indexed: Vec<(usize, MaterialPackManifest)> = external.into_iter().enumerate().collect();
        indexed.sort_by_key(|(idx, m)| (m.priority, *idx));
        Self { builtin: builtin_stock_rules(), packs: indexed, auto_synthesize }
    }

    /// Number of external packs attached on top of the built-in rules.
    pub fn pack_count(&self) -> usize {
        self.packs.len()
    }

    /// Resolves the final PBR surface material for `q`.
    pub fn resolve(&self, q: &MaterialQuery<'_>) -> ResolvedMaterial {
        let mut out = base_for_query(q);
        // Whether a rule that matched set the reflectance itself (below).
        let mut reflectance_set = false;
        // Layer 1: built-in clean-room semantic rules (stock texture/model naming patterns).
        for rule in &self.builtin {
            if rule.target.matches(q) {
                out.apply(&rule.layer, None);
                reflectance_set |= rule.layer.reflectance.is_some();
            }
        }
        // Mesh-level hints from stock model flags (foliage translucency, shiny facets, blended glass).
        if q.foliage {
            out.apply(&MaterialLayer { preset: Some(SurfacePreset::Foliage), ..Default::default() }, None);
        } else if q.blended && matches!(out.preset, SurfacePreset::Generic | SurfacePreset::AutomotivePaint | SurfacePreset::PaintedMetal) {
            out.apply(&MaterialLayer { preset: Some(SurfacePreset::Glass), ..Default::default() }, None);
        } else if q.shiny
            && q.scope != MaterialScope::TruckTire
            && !matches!(out.preset, SurfacePreset::Rubber | SurfacePreset::Foliage | SurfacePreset::Dirt | SurfacePreset::Grass)
            && out.clearcoat < 0.5
            && out.metallic < 0.5
        {
            out.clearcoat = out.clearcoat.max(0.65);
            out.roughness = out.roughness.min(0.32);
        }
        // Custom Patch: legacy face flags and the generic cockpit plastic preset do not
        // distinguish soft interior trim from metal. Resolve specific default cockpit
        // materials before external pack overrides and map synthesis.
        if let Some(layer) = default_cockpit_surface(q) {
            out.apply(&layer, None);
        }
        // Layer 2+: external user/community material layer packs in priority order.
        for (pack_idx, pack) in &self.packs {
            let mut matched = false;
            for rule in &pack.rules {
                if rule.target.matches(q) {
                    out.apply(&rule.layer, Some(*pack_idx));
                    reflectance_set |= rule.layer.reflectance.is_some();
                    matched = true;
                }
            }
            if matched || !pack.rules.iter().any(|rule| rule.target.names_texture(q.texture)) {
                out.maps.sidecar_packs.push(*pack_idx);
            }
        }
        if !self.auto_synthesize {
            out.auto_synthesize = false;
        }
        // Ground of every kind shares one reflectance, so kinds meet without a seam in their sheen.
        let typed_model = q.scope == MaterialScope::TrackModel && q.tty_value.is_some();
        if (matches!(q.scope, MaterialScope::Terrain | MaterialScope::GroundBox) || typed_model) && !reflectance_set && out.preset.is_ground() {
            out.reflectance = GROUND_REFLECTANCE;
        }
        out
    }
}

/// Layer 0 baseline derived from the surface's scope and `.TTY` terrain kind.
fn base_for_query(q: &MaterialQuery<'_>) -> ResolvedMaterial {
    match q.scope {
        MaterialScope::TruckBody => ResolvedMaterial::from_preset(SurfacePreset::AutomotivePaint),
        MaterialScope::TruckTire => ResolvedMaterial::from_preset(SurfacePreset::Rubber),
        MaterialScope::TruckAxle | MaterialScope::TruckDriveshaft | MaterialScope::TruckSuspension => {
            ResolvedMaterial::from_preset(SurfacePreset::BrushedMetal)
        }
        MaterialScope::TruckCockpit => ResolvedMaterial::from_preset(SurfacePreset::Plastic),
        MaterialScope::Terrain => ResolvedMaterial::from_preset(q.tty_value.map(tty_surface_preset).unwrap_or(SurfacePreset::Dirt)),
        MaterialScope::GroundBox => ResolvedMaterial::from_preset(q.tty_value.map(tty_surface_preset).unwrap_or(SurfacePreset::Concrete)),
        // A surface model's face (its .SRF type, `tty_value`) is the ground it says.
        MaterialScope::TrackModel if !q.cutout && q.tty_value.is_some() => ResolvedMaterial::from_preset(q.tty_value.map(tty_surface_preset).unwrap_or(SurfacePreset::Dirt)),
        MaterialScope::TrackModel | MaterialScope::Any => {
            if q.cutout {
                ResolvedMaterial::from_preset(SurfacePreset::Foliage)
            } else {
                ResolvedMaterial::from_preset(SurfacePreset::Concrete)
            }
        }
    }
}

/// Both default 3D cockpit exports share these textures. Other cockpit models,
/// metalwork, gauges and any external material-pack overrides remain independent.
fn default_cockpit_surface(q: &MaterialQuery<'_>) -> Option<MaterialLayer> {
    if q.scope != MaterialScope::TruckCockpit {
        return None;
    }
    let model = asset_stem(q.model?);
    let stem = asset_stem(q.texture?);
    // Community Patch 4 beta 0.56's cockpits are baked into atlases: rubber, cloth and metal in one picture, told apart by
    // its normal map's shine mask alone, which takes the metallic part away (omc-assets `cockpit_atlas`). Satin, as the
    // wheel's metal below: chrome has its highlights painted in.
    if matches!(model.as_str(), "_DEFAULT_CP" | "_DEFAULT_CPW" | "_DEFAULT_CPS")
        && matches!(stem.as_str(), "_DEFAULT0" | "_DEFAULT1" | "_DEFAULT2" | "_DEFAULT3" | "_DEFAULT4" | "_DEFAULT5" | "_DEFAULTW" | "_DEFAULTS")
    {
        return Some(MaterialLayer {
            preset: Some(SurfacePreset::PaintedMetal),
            roughness: Some(0.74),
            metallic: Some(0.18),
            clearcoat: Some(0.0),
            reflectance: Some(0.32),
            ..Default::default()
        });
    }
    if model == "_DEFAULT_CP" {
        // Closed-cell protective padding on the cage, and the fibrous roof liner.
        // The generic plastic preset gives them a clearcoat even without a shiny flag.
        return match stem.as_str() {
            "CPD_FOAM" | "CPD_ROOF" => Some(MaterialLayer {
                preset: Some(SurfacePreset::Fabric),
                roughness: Some(if stem == "CPD_FOAM" { 0.94 } else { 0.96 }),
                metallic: Some(0.0),
                clearcoat: Some(0.0),
                reflectance: Some(0.32),
                ..Default::default()
            }),
            _ => None,
        };
    }
    if model != "_DEFAULT_CPW" {
        return None;
    }
    match stem.as_str() {
        // The granular, suede-like grip is matte rather than a lacquered plastic surface.
        "CPD_GRIP" => Some(MaterialLayer {
            preset: Some(SurfacePreset::Fabric),
            roughness: Some(0.92),
            metallic: Some(0.0),
            clearcoat: Some(0.0),
            reflectance: Some(0.32),
            ..Default::default()
        }),
        // The spoke tubes already have a highlight painted into the texture. Retain a
        // broad satin metal response, but no clear coat or narrow mirror-like sun glint.
        "CPD_TUBE" | "CPD_PLATE" => Some(MaterialLayer {
            preset: Some(SurfacePreset::PaintedMetal),
            roughness: Some(if stem == "CPD_TUBE" { 0.72 } else { 0.80 }),
            metallic: Some(0.18),
            clearcoat: Some(0.0),
            reflectance: Some(0.40),
            normal_strength: Some(0.55),
            detail_strength: Some(0.25),
            ..Default::default()
        }),
        _ => None,
    }
}

fn tex_rule(name: &str, scope: MaterialScope, pattern: &str, preset: SurfacePreset) -> MaterialRule {
    MaterialRule {
        name: name.into(),
        target: MaterialTarget { scope, texture: Some(pattern.into()), ..Default::default() },
        layer: MaterialLayer { preset: Some(preset), ..Default::default() },
    }
}

/// Built-in clean-room rules classifying common stock MTM2 / MTM1 / 4x4 Evolution / CPR surface patterns.
/// Contains zero copyrighted assets, textures, or coordinates.
pub fn builtin_stock_rules() -> Vec<MaterialRule> {
    let mut rules = Vec::new();
    // Foliage and natural scenery on track models.
    for pat in ["*TREE*", "*LEAF*", "*LEAV*", "*BUSH*", "*PINE*", "*PALM*", "*PLANT*", "*SHRUB*", "*CACT*", "*WEED*", "*HEDGE*", "*FERN*", "*IVY*"] {
        rules.push(tex_rule("foliage", MaterialScope::TrackModel, pat, SurfacePreset::Foliage));
    }
    // Wood structures (barns, fences, crates, docks, bridges, utility poles).
    for pat in ["*WOOD*", "*BARN*", "*PLANK*", "*LOG*", "*BARK*", "*FENC*", "*CRATE*", "*POST*", "*POLE*", "*DOCK*", "*PIER*", "*SHED*", "*CABIN*", "*TIMB*"] {
        rules.push(tex_rule("wood", MaterialScope::TrackModel, pat, SurfacePreset::Wood));
    }
    // Masonry, brick, concrete, stone and asphalt structures.
    for pat in ["*BRICK*", "*MASON*", "*TILE*"] {
        rules.push(tex_rule("brick", MaterialScope::TrackModel, pat, SurfacePreset::Brick));
    }
    for pat in ["*ROCK*", "*STONE*", "*CLIF*", "*BOULD*", "*CANYON*", "*MTN*"] {
        rules.push(tex_rule("rock", MaterialScope::TrackModel, pat, SurfacePreset::Rock));
    }
    for pat in ["*ASPH*", "*ROAD*", "*PAVE*", "*HWY*", "*STREET*", "*TARMAC*", "*TRACK*"] {
        rules.push(tex_rule("asphalt", MaterialScope::TrackModel, pat, SurfacePreset::Asphalt));
    }
    for pat in ["*CONC*", "*CMNT*", "*WALL*", "*BLDG*", "*STAD*", "*GRAND*", "*BLEACH*", "*TOWER*", "*PILLAR*", "*BRIDGE*"] {
        rules.push(tex_rule("concrete", MaterialScope::TrackModel, pat, SurfacePreset::Concrete));
    }
    // Painted and bare metals on track models (bridges, rails, roofs, signs, crush cars, containers).
    for pat in ["*METAL*", "*MTL*", "*STEEL*", "*IRON*", "*ALUM*", "*TIN*", "*ROOF*", "*RAIL*", "*GUARD*", "*GIRD*", "*TRUSS*", "*BEAM*", "*GATE*", "*PIPE*", "*TANK*", "*SILO*"] {
        rules.push(tex_rule("metal", MaterialScope::TrackModel, pat, SurfacePreset::BrushedMetal));
    }
    for pat in ["*RUST*", "*SCRAP*", "*JUNK*"] {
        rules.push(tex_rule("rust", MaterialScope::TrackModel, pat, SurfacePreset::RustedMetal));
    }
    for pat in ["*SIGN*", "*BILL*", "*BANN*", "*AD*", "*LOGO*", "*FLAG*"] {
        rules.push(tex_rule("painted-sign", MaterialScope::TrackModel, pat, SurfacePreset::PaintedMetal));
    }
    // Track vehicles, crush cars, buses, planes, helicopters, blimps.
    for pat in ["*CAR*", "*BUS*", "*VAN*", "*TAXI*", "*COP*", "*AMBU*", "*SEMI*", "*TRAIL*", "*HELI*", "*PLANE*", "*BOAT*", "*BLIMP*"] {
        rules.push(tex_rule("scenery-vehicle", MaterialScope::TrackModel, pat, SurfacePreset::AutomotivePaint));
    }
    // Fabric, tents, tarps, hay bales.
    for pat in ["*TENT*", "*TARP*", "*CANV*", "*CLOTH*", "*HAY*", "*BALE*", "*STRAW*"] {
        rules.push(tex_rule("fabric", MaterialScope::TrackModel, pat, SurfacePreset::Fabric));
    }
    // Chrome and glass across both vehicles and track models.
    for pat in ["*CHROM*", "*CHRM*", "*MIRR*", "*EXH*", "*BUMP*", "*ROLL*", "*RIM*", "*HUB*"] {
        rules.push(tex_rule("chrome", MaterialScope::Any, pat, SurfacePreset::Chrome));
    }
    for pat in ["*GLASS*", "*GLAS*", "*WIND*", "*SHIELD*", "*WNDW*", "*WINDO*"] {
        rules.push(tex_rule("glass", MaterialScope::Any, pat, SurfacePreset::Glass));
    }
    // Tire and rubber textures regardless of scope.
    for pat in ["*TIRE*", "*TYRE*", "*TREAD*", "*RUBB*"] {
        rules.push(tex_rule("rubber", MaterialScope::Any, pat, SurfacePreset::Rubber));
    }
    // Emissive lamps, neon signs, scoreboards and beacons (glow strongly at Dusk/Night).
    for pat in ["*LAMP*", "*LITE*", "*LIGHT*", "*NEON*", "*GLOW*", "*BEACON*", "*SCORE*", "*STRT*"] {
        rules.push(tex_rule("lamp", MaterialScope::TrackModel, pat, SurfacePreset::EmissiveLamp));
    }
    // Terrain tile stem refinements (e.g. asphalt roads marked as cement, snow/ice/mud/rock tiles).
    for pat in ["*ASPH*", "*ROAD*", "*PAVE*", "*TARM*", "*STREET*"] {
        rules.push(tex_rule("terrain-asphalt", MaterialScope::Terrain, pat, SurfacePreset::Asphalt));
    }
    for pat in ["*CONC*", "*CMNT*", "*SIDEW*", "*CURB*"] {
        rules.push(tex_rule("terrain-concrete", MaterialScope::Terrain, pat, SurfacePreset::Concrete));
    }
    for pat in ["*MUD*", "*BOG*", "*SWAMP*", "*SILT*"] {
        rules.push(tex_rule("terrain-mud", MaterialScope::Terrain, pat, SurfacePreset::Mud));
    }
    for pat in ["*ICE*", "*FROZ*", "*GLAC*"] {
        rules.push(tex_rule("terrain-ice", MaterialScope::Terrain, pat, SurfacePreset::Ice));
    }
    for pat in ["*SNOW*", "*DRIFT*"] {
        rules.push(tex_rule("terrain-snow", MaterialScope::Terrain, pat, SurfacePreset::Snow));
    }
    for pat in ["*WOOD*", "*PLANK*", "*DECK*", "*BRIDG*"] {
        rules.push(tex_rule("terrain-wood", MaterialScope::Terrain, pat, SurfacePreset::Wood));
    }
    for pat in ["*METAL*", "*STEEL*", "*GRATE*"] {
        rules.push(tex_rule("terrain-metal", MaterialScope::Terrain, pat, SurfacePreset::BrushedMetal));
    }
    // Ground box buildings: subtle warm night-time window reflection/gloss response on building faces.
    rules.push(MaterialRule {
        name: "ground-box-building".into(),
        target: MaterialTarget { scope: MaterialScope::GroundBox, texture: Some("*WIN*".into()), ..Default::default() },
        layer: MaterialLayer { preset: Some(SurfacePreset::Glass), ..Default::default() },
    });
    rules
}

/// Live weather state packed for PBR shaders (`view.pbr`):
/// `[wetness, night_factor, env_strength, relief_scale]`.
pub fn weather_pbr_params(weather: i32, indoor: bool, relief_percent: u32) -> [f32; 4] {
    let (sky, dark) = (crate::weather::plain_weather(weather), crate::weather::dark_of(weather));
    let wetness = match sky {
        4 => 1.0, // Rain
        2 | 3 => 0.25, // Foggy / Dense Fog: damp air
        _ => 0.0,
    };
    let night = match if dark > 0 { dark } else { sky } {
        6 => 0.48, // Dusk
        7 => 0.92, // Night
        8 => 1.0,  // Pitch Black
        4 => 0.22, // Stormy Rain: signs and lamps begin to show
        _ => 0.0,
    };
    let env_strength = if indoor {
        0.35
    } else {
        match if dark > 0 { dark } else { sky } {
            0 => 1.0,  // Clear
            1 => 0.85, // Cloudy
            2 => 0.55, // Foggy
            3 => 0.35, // Dense Fog
            4 => 0.65, // Rain
            5 => 0.78, // Snow
            6 => 0.82, // Dusk
            7 => 0.42, // Night
            8 => 0.14, // Pitch Black
            _ => 0.85,
        }
    };
    let relief_scale = (relief_percent.min(MAX_PBR_STRENGTH) as f32) / 100.0;
    [wetness, night, env_strength, relief_scale]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_matches_wildcards_case_insensitively() {
        assert!(glob_match("*chrome*", "TRK_CHROME01"));
        assert!(glob_match("BIG?OOT*", "bigfoot2"));
        assert!(glob_match("TPARK", "tpark"));
        assert!(!glob_match("BIG?OOT", "BIGFOOT2"));
        assert!(!glob_match("*GLASS*", "RUBBER_TIRE"));
    }

    #[test]
    fn a_surface_models_face_is_the_ground_its_srf_says() {
        let stack = MaterialLayerStack::new(Vec::new(), true);
        let typed = stack.resolve(&MaterialQuery { scope: MaterialScope::TrackModel, texture: Some("MTR02.RAW"), tty_value: Some(200), ..Default::default() });
        assert_eq!(typed.preset, SurfacePreset::Dirt);
        assert_eq!(typed.reflectance, GROUND_REFLECTANCE);
        let plain = stack.resolve(&MaterialQuery { scope: MaterialScope::TrackModel, texture: Some("MTR02.RAW"), ..Default::default() });
        assert_eq!(plain.preset, SurfacePreset::Concrete);
        let cutout = stack.resolve(&MaterialQuery { scope: MaterialScope::TrackModel, texture: Some("MTR02.RAW"), tty_value: Some(200), cutout: true, ..Default::default() });
        assert_eq!(cutout.preset, SurfacePreset::Foliage);
    }

    #[test]
    fn default_cockpit_wheel_uses_matte_grip_and_satin_metal() {
        let stack = MaterialLayerStack::new(Vec::new(), true);
        let resolve = |model, texture, shiny| stack.resolve(&MaterialQuery {
            scope: MaterialScope::TruckCockpit, model: Some(model), texture: Some(texture), shiny,
            ..Default::default()
        });
        for shiny in [false, true] {
            let grip = resolve("models/_default_cpw.bin", "CPD_GRIP.RAW", shiny);
            assert_eq!(grip.preset, SurfacePreset::Fabric);
            assert_eq!((grip.roughness, grip.metallic, grip.clearcoat), (0.92, 0.0, 0.0));
            assert!(grip.dielectric_f0() < 0.02);
            for (texture, roughness) in [("CPD_TUBE.RAW", 0.72), ("CPD_PLATE.PNG", 0.80)] {
                let metal = resolve("_DEFAULT_CPW", texture, shiny);
                assert_eq!(metal.preset, SurfacePreset::PaintedMetal);
                assert_eq!((metal.roughness, metal.metallic, metal.clearcoat), (roughness, 0.18, 0.0));
            }
        }
        // The cockpits baked into atlases: one satin surface, whatever part it is.
        for (model, texture) in [("_DEFAULT_CP.BIN", "_DEFAULT4.RAW"), ("_DEFAULT_CPW.BIN", "_DEFAULTW.RAW"), ("_DEFAULT_CPS.BIN", "_DEFAULTS.RAW")] {
            let m = resolve(model, texture, true);
            assert_eq!((m.roughness, m.metallic, m.clearcoat), (0.74, 0.18, 0.0));
        }
        assert_eq!(resolve("CUSTOM_CAB.BIN", "_DEFAULT4.RAW", true).clearcoat, 0.65);
        // The same texture on a non-wheel model and a different wheel have the existing shiny hint.
        assert_eq!(resolve("_DEFAULT_CP.BIN", "CPD_TUBE.RAW", true).clearcoat, 0.65);
        assert_eq!(resolve("CUSTOM_WHEEL.BIN", "CPD_GRIP.RAW", true).clearcoat, 0.65);
        // A user-authored material rule still takes priority.
        let manifest = MaterialPackManifest::parse_json(r#"{
            "format": "omc-material-layer", "version": 1, "name": "Wheel test",
            "rules": [{"target": {"scope": "truck-cockpit", "model": "_DEFAULT_CPW", "texture": "CPD_GRIP"},
                       "layer": {"roughness": 0.75}}]
        }"#).unwrap();
        let pack_stack = MaterialLayerStack::new(vec![manifest], true);
        let grip = pack_stack.resolve(&MaterialQuery {
            scope: MaterialScope::TruckCockpit, model: Some("_DEFAULT_CPW.BIN"), texture: Some("CPD_GRIP.RAW"),
            shiny: true, ..Default::default()
        });
        assert_eq!(grip.roughness, 0.75);
        assert_eq!(grip.clearcoat, 0.0);
    }

    #[test]
    fn default_cockpit_headliner_and_padding_are_matte() {
        let stack = MaterialLayerStack::new(Vec::new(), true);
        for (texture, roughness) in [("CPD_FOAM.RAW", 0.94), ("CPD_ROOF.PNG", 0.96)] {
            for shiny in [false, true] {
                let q = MaterialQuery {
                    scope: MaterialScope::TruckCockpit, model: Some("models/_default_cp.bin"),
                    texture: Some(texture), shiny, ..Default::default()
                };
                let m = stack.resolve(&q);
                assert_eq!(m.preset, SurfacePreset::Fabric);
                assert_eq!((m.roughness, m.metallic, m.clearcoat), (roughness, 0.0, 0.0));
                assert!(m.dielectric_f0() < 0.02);
                assert_eq!(stack.resolve(&MaterialQuery { model: Some("CUSTOM_CAB.BIN"), ..q }).clearcoat,
                    if shiny { 0.65 } else { 0.30 });
            }
        }
        let tube = stack.resolve(&MaterialQuery {
            scope: MaterialScope::TruckCockpit, model: Some("_DEFAULT_CP.BIN"), texture: Some("CPD_TUBE.RAW"),
            shiny: true, ..Default::default()
        });
        assert_eq!(tube.clearcoat, 0.65);
        let pack = MaterialPackManifest::parse_json(r#"{
            "format": "omc-material-layer", "version": 1, "name": "Trim test",
            "rules": [{"target": {"scope": "truck-cockpit", "model": "_DEFAULT_CP", "texture": "CPD_FOAM"},
                       "layer": {"roughness": 0.80, "clearcoat": 0.12}}]
        }"#).unwrap();
        let m = MaterialLayerStack::new(vec![pack], true).resolve(&MaterialQuery {
            scope: MaterialScope::TruckCockpit, model: Some("_DEFAULT_CP.BIN"), texture: Some("CPD_FOAM.RAW"),
            ..Default::default()
        });
        assert_eq!((m.roughness, m.clearcoat), (0.80, 0.12));
    }

    #[test]
    fn stock_defaults_classify_truck_parts_and_terrain_types() {
        let stack = MaterialLayerStack::new(Vec::new(), true);
        let body = stack.resolve(&MaterialQuery { scope: MaterialScope::TruckBody, texture: Some("BODY.RAW"), ..Default::default() });
        assert_eq!(body.preset, SurfacePreset::AutomotivePaint);
        assert!(body.clearcoat > 0.7 && body.roughness < 0.4);

        let tire = stack.resolve(&MaterialQuery { scope: MaterialScope::TruckTire, texture: Some("BF_TIRE.RAW"), ..Default::default() });
        assert_eq!(tire.preset, SurfacePreset::Rubber);
        assert!(tire.roughness > 0.8 && tire.metallic == 0.0 && tire.clearcoat == 0.0);

        let axle = stack.resolve(&MaterialQuery { scope: MaterialScope::TruckAxle, texture: Some("AXLE.RAW"), ..Default::default() });
        assert_eq!(axle.preset, SurfacePreset::BrushedMetal);
        assert!(axle.metallic > 0.7);

        let chrome = stack.resolve(&MaterialQuery { scope: MaterialScope::TruckBody, texture: Some("BUMP_CHROME.RAW"), ..Default::default() });
        assert_eq!(chrome.preset, SurfacePreset::Chrome);
        assert!(chrome.metallic > 0.9 && chrome.roughness < 0.2);

        let road = stack.resolve(&MaterialQuery { scope: MaterialScope::Terrain, tty_value: Some(100), texture: Some("ROAD01.RAW"), ..Default::default() });
        assert_eq!(road.preset, SurfacePreset::Asphalt);
        assert!(road.wet_roughness < 0.3);

        let ice = stack.resolve(&MaterialQuery { scope: MaterialScope::Terrain, tty_value: Some(800), ..Default::default() });
        assert_eq!(ice.preset, SurfacePreset::Ice);
        assert!(ice.clearcoat > 0.8 && ice.roughness < 0.2);
    }

    #[test]
    fn external_packs_compose_in_priority_order_and_preserve_unspecified_fields() {
        let low = MaterialPackManifest::parse_json(
            r#"{
                "format": "omc-material-layer",
                "version": 1,
                "name": "Base Pack",
                "priority": 10,
                "rules": [{
                    "name": "Custom truck gloss",
                    "target": { "scope": "truck-body", "truck": "BIGFOOT*" },
                    "layer": {
                        "roughness": 0.22,
                        "metallic": 0.45,
                        "normalMap": "maps/bigfoot_n.png",
                        "regions": [{
                            "rect": [0.1, 0.2, 0.4, 0.5],
                            "preset": "glass",
                            "roughness": 0.05
                        }]
                    }
                }]
            }"#,
        )
        .unwrap();
        let high = MaterialPackManifest::parse_json(
            r#"{
                "format": "omc-material-layer",
                "version": 1,
                "name": "Track Override",
                "priority": 20,
                "rules": [{
                    "name": "Muddy Bigfoot on TPARK",
                    "target": { "scope": "truck-body", "truck": "BIGFOOT*", "track": "TPARK*" },
                    "layer": {
                        "roughness": 0.58
                    }
                }]
            }"#,
        )
        .unwrap();
        let stack = MaterialLayerStack::new(vec![high, low], true);
        let r = stack.resolve(&MaterialQuery {
            scope: MaterialScope::TruckBody,
            track: Some("WORLD\\TPARK.SIT"),
            truck: Some("BIGFOOT.TRK"),
            texture: Some("BFBODY.RAW"),
            ..Default::default()
        });
        // Higher priority pack overrides roughness, while lower pack's metallic, normalMap and UV regions remain.
        assert!((r.roughness - 0.58).abs() < 1e-5);
        assert!((r.metallic - 0.45).abs() < 1e-5);
        assert_eq!(r.maps.normal_map.as_deref(), Some("maps/bigfoot_n.png"));
        assert_eq!(r.regions.len(), 1);
        assert_eq!(r.regions[0].preset, Some(SurfacePreset::Glass));
    }

    /// A terrain rule's `mapSpace` and `mapFeet` parse, compose as the other fields do (a higher rule keeps what it
    /// leaves out), clamp, and default to the tile and one cell.
    #[test]
    fn terrain_map_space_and_feet_parse_and_compose() {
        let pack = |priority: i32, layer: &str| {
            MaterialPackManifest::parse_json(&format!(
                r#"{{"format":"omc-material-layer","version":1,"priority":{priority},"rules":[
                    {{"target":{{"scope":"terrain","track":"BAJA","surfaceKind":"sand"}},"layer":{layer}}}]}}"#
            ))
            .unwrap()
        };
        let sand = MaterialQuery { scope: MaterialScope::Terrain, track: Some("WORLD\\BAJA.SIT"), texture: Some("BJSAND1"), tty_value: Some(504), ..Default::default() };
        let plain = MaterialLayerStack::new(Vec::new(), true).resolve(&sand);
        assert_eq!((plain.map_space, plain.map_feet), (MapSpace::Tile, DEFAULT_MAP_FEET));

        let world = pack(10, r#"{"normalMap":"maps/ripples_n.png","mapSpace":"world","mapFeet":6}"#);
        let r = MaterialLayerStack::new(vec![world.clone()], true).resolve(&sand);
        assert_eq!((r.map_space, r.map_feet), (MapSpace::World, 6.0));
        assert_eq!(r.maps.normal_map.as_deref(), Some("maps/ripples_n.png"));
        assert_eq!(world.rules[0].layer.map_space, Some(MapSpace::World));

        // A higher pack that names only its own ORM keeps the lower one's space and repeat.
        let orm = pack(20, r#"{"ormMap":"maps/ripples_orm.png"}"#);
        let r = MaterialLayerStack::new(vec![orm, world.clone()], true).resolve(&sand);
        assert_eq!((r.map_space, r.map_feet), (MapSpace::World, 6.0));
        assert_eq!(r.maps.orm_map.as_deref(), Some("maps/ripples_orm.png"));

        // A higher pack turns it back to the tile; a repeat out of range clamps.
        let tile = pack(30, r#"{"mapSpace":"tile","mapFeet":100000}"#);
        let r = MaterialLayerStack::new(vec![tile, world], true).resolve(&sand);
        assert_eq!((r.map_space, r.map_feet), (MapSpace::Tile, MAX_MAP_FEET));
        assert!(MaterialPackManifest::parse_json(r#"{"rules":[{"layer":{"mapSpace":"screen"}}]}"#).is_err());

        // The layer writes only what it sets.
        let json = serde_json::to_string(&MaterialLayer { map_space: Some(MapSpace::World), map_feet: Some(8.0), ..Default::default() }).unwrap();
        assert_eq!(json, r#"{"mapSpace":"world","mapFeet":8.0}"#);
    }

    /// A terrain rule matches a ground texture by its stem or a pattern of it as well as by its surface kind, and a
    /// rule for one stem leaves the track's other textures alone.
    #[test]
    fn a_terrain_rule_matches_a_ground_texture_by_its_stem() {
        let pack = MaterialPackManifest::parse_json(
            r#"{"format":"omc-material-layer","version":1,"rules":[
                {"target":{"scope":"terrain","track":"BAJA","surfaceKind":"gravel"},"layer":{"roughness":0.9}},
                {"target":{"scope":"terrain","track":"BAJA","texture":"BJGRV0?"},"layer":{"roughness":0.5,"normalMap":"maps/grid_n.png"}}]}"#,
        )
        .unwrap();
        let stack = MaterialLayerStack::new(vec![pack], true);
        let at = |texture: &str| {
            stack.resolve(&MaterialQuery { scope: MaterialScope::Terrain, track: Some("BAJA"), texture: Some(texture), tty_value: Some(702), ..Default::default() })
        };
        let named = at("BJGRV01.RAW");
        assert!((named.roughness - 0.5).abs() < 1e-6);
        assert_eq!(named.maps.normal_map.as_deref(), Some("maps/grid_n.png"));
        assert_eq!(named.maps.pack_index, Some(0));
        let other = at("BJGRV10");
        assert!((other.roughness - 0.9).abs() < 1e-6);
        assert!(other.maps.normal_map.is_none());
        // A query without the stem (as before ground textures were named) meets only the kind's rule.
        let unnamed = stack.resolve(&MaterialQuery { scope: MaterialScope::Terrain, track: Some("BAJA"), tty_value: Some(702), ..Default::default() });
        assert!((unnamed.roughness - 0.9).abs() < 1e-6 && unnamed.maps.normal_map.is_none());
    }

    /// Ground of every kind shares one reflectance whatever its preset, unless a rule sets its own; a model keeps its
    /// preset's.
    #[test]
    fn ground_of_every_kind_shares_one_reflectance() {
        let stack = MaterialLayerStack::new(Vec::new(), true);
        let at = |scope: MaterialScope, tty: i32| stack.resolve(&MaterialQuery { scope, tty_value: Some(tty), ..Default::default() });
        // Asphalt, dirt, mud, sand, grass, rock and wood ground.
        for tty in [100, 200, 300, 500, 600, 700, 1100] {
            let r = at(MaterialScope::Terrain, tty);
            assert!(r.preset.is_ground(), "{tty}: {:?}", r.preset);
            assert!((r.reflectance - GROUND_REFLECTANCE).abs() < 1e-6, "{tty}: {:?} {}", r.preset, r.reflectance);
        }
        // Snow and ice keep theirs, as does a rock model.
        assert!((at(MaterialScope::Terrain, 900).reflectance - 0.52).abs() < 1e-6);
        assert!((at(MaterialScope::Terrain, 800).reflectance - 0.45).abs() < 1e-6);
        let rock_model = stack.resolve(&MaterialQuery { scope: MaterialScope::TrackModel, texture: Some("ROCK01"), ..Default::default() });
        assert_eq!(rock_model.preset, SurfacePreset::Rock);
        assert!((rock_model.reflectance - 0.5).abs() < 1e-6);
        assert!((ResolvedMaterial::ground_preset(SurfacePreset::Concrete).reflectance - GROUND_REFLECTANCE).abs() < 1e-6);

        // A pack's rock is ground too, until a rule sets the reflectance itself.
        let pack = |layer: &str| {
            MaterialPackManifest::parse_json(&format!(
                r#"{{"format":"omc-material-layer","version":1,"rules":[
                    {{"target":{{"scope":"terrain","surfaceKind":"gravel"}},"layer":{layer}}}]}}"#
            ))
            .unwrap()
        };
        let r = MaterialLayerStack::new(vec![pack(r#"{"preset":"rock","roughness":0.9}"#)], true).resolve(&MaterialQuery {
            scope: MaterialScope::Terrain,
            tty_value: Some(702),
            ..Default::default()
        });
        assert!((r.reflectance - GROUND_REFLECTANCE).abs() < 1e-6);
        let r = MaterialLayerStack::new(vec![pack(r#"{"preset":"rock","reflectance":0.6}"#)], true).resolve(&MaterialQuery {
            scope: MaterialScope::Terrain,
            tty_value: Some(702),
            ..Default::default()
        });
        assert!((r.reflectance - 0.6).abs() < 1e-6);
    }

    #[test]
    fn manifest_rejects_wrong_format_or_future_version() {
        assert!(MaterialPackManifest::parse_json(r#"{"format":"wrong","version":1}"#).is_err());
        assert!(MaterialPackManifest::parse_json(r#"{"format":"omc-material-layer","version":99}"#).is_err());
    }

    #[test]
    fn rain_shines_on_pavement_and_soaks_into_earth() {
        use SurfacePreset::*;
        for soft in [Dirt, Sand, Grass] {
            assert!(soft.rain_sheen() <= 0.1 && soft.rain_sheen() < Rock.rain_sheen());
        }
        assert!(Rock.rain_sheen() < Concrete.rain_sheen() && Concrete.rain_sheen() < Asphalt.rain_sheen());
        assert!(Asphalt.rain_sheen() < Ice.rain_sheen());
    }

    #[test]
    fn weather_pbr_params_reflect_rain_and_night() {
        let clear = weather_pbr_params(0, false, 100);
        let rain = weather_pbr_params(4, false, 100);
        let night = weather_pbr_params(7, false, 150);
        assert_eq!(clear[0], 0.0);
        assert_eq!(clear[1], 0.0);
        assert_eq!(rain[0], 1.0);
        assert!(night[1] > 0.85);
        assert!((night[3] - 1.5).abs() < 1e-5);
    }
}
