//! What the trucks throw up and leave behind, with "Rich particles": the rich half of OpenMTM2
//! `src/render/tire-effects.js` (`createTireEffects` with `rich`: `richTruck`, `layDust`, `layMist`, `throwPuff`,
//! `throwStreak`, `throwSpray`, `throwRooster`, `throwBubbles`, `land`, `floatWheel`, `hit`, `touch`, `_contactSmoke`),
//! and the part of `src/render/scenery.js` it reads the world through (`particles`: `groundAt`, `floorAt`). The rules
//! are `omc_rules::particles` and `omc_rules::tire_effects`; what is thrown flies in `omc_render::particle_pool` and the
//! ruts are `omc_render::tire_tracks`.
//!
//! With the switch off nothing here is made: OMC draws none of the game's own dust, drops, sparks or treads yet (the
//! base look's half of tire-effects.js), so Off draws today's picture.
//!
//! A wheel stands in the snow lying on the drawn ground and in the puddles as the ground draws them (scenery.js
//! `snowLying`, `puddleAt`); on a deck (an MTM track's ground boxes or a version 6 track's, game/ground-boxes.js
//! `createDecks`) the snow lies flat by its drift and as thin along the course as the road's. A Community Patch 4 lake is
//! water as the track's is (game/lakes.js `waterLevelAt`). A rut runs out into a puddle (`puddleRut`) and is seen under
//! it (tire_tracks.rs `TRACK_POOLS`). Wheels landing on the ice and the hull coming down on it or dragged over it star
//! and score it (`ice_strikes`, `ice_drags`: game/ice.js, drawn by the Reflective water's ice). A rut is laid on the bare
//! ground with the snow's settled depth at each point (scenery.js `bareGround`, `snowDepth`), which the snow that is
//! down lifts and a tire in deep snow ploughs; a truck's body that goes into the snow leaves a hollow there (`pressBody`:
//! game/snow-scour.js, the rules omc-rules `snow_scour`, drawn with the ruts). Departures, for now: where the drawn mesh
//! carries no snow the snow lies flat at half the deepest (OpenMTM2 works the cover's depth out afresh where the mesh
//! has none); of the drivable meshes only the surface models are looked at (`EffectsWorld::surfaces`), and only for
//! the floor. In a race begun in a
//! weather that lights the lamps a shower of sparks lights what is about it (`SPARK_LIGHT`: `spark_light`, one of the
//! view's pool lights, a point light as three.js's `PointLight`).

use omc_render::particle_pool::{Eye, Landed, ParticlePool, PuffLook, StreakLook, World};
use omc_render::tire_tracks::{RutGround, RutRing, ScourChain, Strip};
use omc_rules::particles::{
    dust_colour, dust_weather, footing, grip_demand, ground_dust, landing_throws, mist_spacing_ft, muddy_water, rooster_drops, rooster_velocity, rooster_wading, scrape_puff, scrape_throws, slide_amount, slide_throws, spark_shower, spark_velocity,
    puddle_rut, spray_drops, spray_velocity, tire_throws, track_kind, Ground, TrackKind, Puff, SimTire, Stood, Streak, BUBBLES, DUST, LANDING_AIR_S, MIST, PUFF_MIST, ROOSTER, RUT, SPARK_LIGHT, SPRAY, STREAK_CLOD, SUBMERGED_FT,
};
use omc_rules::sound_model::{surface_family, SurfaceFamily};
use omc_rules::tire_effects::{
    track_contact,
    dust_puffs, dust_share, grey_dust_on, keeps_tread, pack_dust, raises_dust, rich_dust, scrape_sparks, sliding_dust, spark_rules, sparks_for_hit, sparks_for_hit_random, CONTACT_GAP_S, DUST_TICK_S, GREY_DUST_TONE, PACK_FT, SMOKE_AFTER_S, SMOKE_EVERY_S,
    SPARK_BURST_GAP_S, SPARK_HIT_SPEED, SPARK_MIN_SPEED, TIRE_SPARK_SHARE,
};
use openphotex_sim::mtm2::{terrain_height_at, Mtm2Terrain};

const GRAVITY: f64 = 32.2;
const RAIN: i32 = 4;
const SNOW: i32 = 5;
const CELL_FT: f64 = 32.0;
const STILL: [f64; 3] = [0.0; 3];

/// One of the level's ground textures, for the dust raised off it (scenery.js `textures`): its mean colour, its `.TTY`
/// type and how readily it gives dust.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundTexture {
    pub tone: [f64; 3],
    pub kind: i32,
    pub dust: f64,
}

/// What the effects read of a track, made as it loads (scenery.js `particles`), kept only while the switch is on.
#[derive(Debug, Clone, Default)]
pub struct EffectsWorld {
    /// The track's water's level, feet.
    pub water_ft: Option<f64>,
    /// The ground boxes' lower and upper heights and their scale: a bridge's deck (game/ground-boxes.js `createDecks`).
    pub decks: Option<Decks>,
    /// Community Patch 4's lakes: each 32 ft tile's lake id, the cells a side, each id's surface (game/lakes.js).
    pub lakes: Option<(Vec<u8>, usize, Vec<f32>)>,
    /// A stadium's footprint, the only cells whose terrain is drawn (the build's `render.stadium`, terrain_mesh.rs):
    /// outside it nothing is drawn on the ground, though trucks may drive there.
    pub stadium: Option<omc_assets::render_data::Footprint>,
    /// For a race that began in Snow, how thin the course keeps the snow (scenery.js `settled.courseShareAt`): what lies
    /// on a deck.
    pub snow_course: Option<SnowCourse>,
    /// Each cell's `.CLR` word (bits 0-11 its texture), and the cells a side: shared by every effect that reads it (the
    /// rich and the classic effects, a replay's, the tire debris), never copied.
    pub clr: std::sync::Arc<Vec<u16>>,
    pub cells: usize,
    pub textures: Vec<GroundTexture>,
    /// The level's ground colour (game/lighting.js `meanTone`).
    pub ground_tone: Option<[f64; 3]>,
    /// The game's `TREAD` art, RGBA, its side.
    pub tread: Option<(Vec<u8>, u32)>,
    /// With "Rich particles" off: the twelve frames of `PUFF2` and of `PUFF3`, RGBA, 64 texels a side.
    pub puff2: Vec<Option<Vec<u8>>>,
    pub puff3: Vec<Option<Vec<u8>>>,
    /// Where rain stands (the build's puddle map, track-build.js `puddles`), with "Rich particles" and "Rain puddles",
    /// for the puddles a wheel stands in (render/ground-surface.js `puddleAt`).
    pub puddles: Option<omc_rules::ground_maps::Puddles>,
    /// A 4x4 Evolution track (`/^EVO/.test(build.game)`), and AUTUMN's, whose tires throw leaves (race.js
    /// `createEvoParticles`): for "Evo particles" (`tire_debris`).
    pub evo_track: bool,
    pub autumn: bool,
    /// The race's surface models (.SRF meshes, `App::surface_models`): the ground a tire on one stands on, for its
    /// tracks, dust and spray (race.js `effectsMesh`; user 2026-12-17).
    pub surfaces: Option<std::sync::Arc<omc_sim::mesh_ground::MeshGround>>,
}

/// The course's circles of a race begun in Snow (game/snow-cover.js `createSnowCover`, its `courseShareAt` alone).
#[derive(Clone)]
pub struct SnowCourse(std::sync::Arc<omc_rules::snow_cover::SnowCover<'static>>);

impl std::fmt::Debug for SnowCourse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SnowCourse")
    }
}

/// A level's ground boxes as decks (game/ground-boxes.js `createDecks`, `groundBoxGrids`): MTM's byte layers in 2 ft
/// steps, or a track format version 6 track's (8 or 16-bit layers on its own step and base).
#[derive(Debug, Clone)]
pub struct Decks {
    layers: Layers,
    scale: openphotex_sim::mtm2::collide::moving_object::GroundBoxScale,
}

#[derive(Debug, Clone)]
enum Layers {
    Byte(Vec<u8>, Vec<u8>),
    Wide(Vec<u16>, Vec<u16>),
}

impl Decks {
    /// From the lower and upper layers (bytes, or 16-bit little-endian pairs when the version 6 depth is 16) and the
    /// version 6 depth, step and base (None: MTM's 2 ft from 0). None where no cell has a box.
    pub fn new(ra0: Option<&[u8]>, ra1: Option<&[u8]>, v6: Option<(u8, f64, f64)>) -> Option<Decks> {
        let (ra0, ra1) = (ra0?, ra1?);
        let scale = match v6 {
            Some((depth, step, base)) if depth > 0 && step > 0.0 => openphotex_sim::mtm2::collide::moving_object::GroundBoxScale { step_ft: step, base_ft: base },
            _ => Default::default(),
        };
        let layers = if v6.is_some_and(|(depth, _, _)| depth == 16) {
            let wide = |b: &[u8]| b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<u16>>();
            Layers::Wide(wide(ra0), wide(ra1))
        } else {
            Layers::Byte(ra0.to_vec(), ra1.to_vec())
        };
        let any = match &layers {
            Layers::Byte(a, b) => a.iter().zip(b).any(|(x, y)| x != y),
            Layers::Wide(a, b) => a.iter().zip(b).any(|(x, y)| x != y),
        };
        any.then_some(Decks { layers, scale })
    }
}

/// The ground's weather this frame as the effects read it (render/ground-surface.js): how much of the snow is down
/// with "Snow cover" (`snowDown`, 0 without it) and how wet the ground is and how full its puddles with "Rain puddles".
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GroundState {
    pub snow_down: f64,
    pub wet: f64,
    pub filled: f64,
}

/// What the effects read of a track (scenery.js), from its build: for both looks, whichever the race is drawn with
/// (`on` false only where nothing is thrown, a fly-by).
pub fn prepare(vfs: &omc_assets::pod_set::PodSet, build: &omc_assets::track::TrackBuild, on: bool) -> EffectsWorld {
    // The game's effects art, whichever look the race is drawn with (Auto may pick either as the window opens): its
    // puff frames, for the game's own effects (render/tire-effects.js without `rich`), and its tread.
    let tread = omc_assets::effects_art::load_effect_image(vfs, "TREAD").filter(|i| i.width == i.height && i.width > 0).map(|i| (i.rgba, i.width as u32));
    let frames = |kind: u32| (1..=12).map(|n| omc_assets::effects_art::load_effect_image(vfs, &format!("PUFF{kind}_{n:02}")).filter(|i| i.width == 64 && i.height == 64).map(|i| i.rgba)).collect::<Vec<_>>();
    let (puff2, puff3) = (frames(2), frames(3));
    if !on {
        return EffectsWorld::default();
    }
    let sim = &build.sim;
    let atlas = &build.render.terrain.atlas;
    let textures = if !atlas.rgba.is_empty() && !sim.clr.is_empty() {
        omc_rules::lighting::tile_tones(&atlas.rgba, atlas.width, atlas.tile_side.max(1), atlas.padding, atlas.slots as usize)
            .into_iter()
            .enumerate()
            .map(|(slot, tone)| {
                let kind = sim.texture_values.get(slot).copied().unwrap_or(0).div_euclid(100);
                GroundTexture { tone, kind, dust: ground_dust(Some(tone), kind) }
            })
            .collect()
    } else {
        Vec::new()
    };
    EffectsWorld {
        water_ft: sim.water_level_ft,
        decks: Decks::new(sim.ra0.as_deref(), sim.ra1.as_deref(), sim.ground_box_v6),
        lakes: sim.lakes.as_ref().map(|l| (l.tile_map.clone(), l.cells, l.level_ft.clone())),
        stadium: build.render.stadium,
        snow_course: build.render.ground_maps.snow.as_ref().map(|s| SnowCourse(std::sync::Arc::new(omc_rules::snow_cover::SnowCover::new(|_, _| 0.0, &s.calm, None, None)))),
        clr: std::sync::Arc::new(sim.clr.clone()),
        cells: sim.world_cells.max(1),
        textures,
        ground_tone: (!atlas.rgba.is_empty()).then(|| omc_rules::lighting::mean_tone(Some(&atlas.rgba))),
        tread,
        puff2,
        puff3,
        puddles: build.render.ground_maps.puddles.clone(),
        evo_track: false,
        autumn: false,
        surfaces: None,
    }
}

/// How far over a point and down from there a surface model's face is looked for (`EffectsWorld::floor`), feet.
const MESH_PROBE_UP_FT: f64 = 3.0;
const MESH_PROBE_DEPTH_FT: f64 = 40.0;

impl EffectsWorld {
    /// What something at game (x, y, z) stands over: a bridge's deck it is over (`groundBoxHeight`), else the drawn
    /// ground (`drawn`, with Smooth terrain) or the terrain (scenery.js `floorAt`).
    /// On a surface model, its face under the point (from 3 ft over it, 40 ft down, as OpenMTM2 reads a CP4 track's
    /// meshes: race.js `meshFloor`) where that is over the ground.
    pub fn floor(&self, terrain: Option<&Mtm2Terrain>, drawn: Option<&crate::race_ground::RaceGround>, x: f64, z: f64, y: f64) -> f64 {
        let Some(t) = terrain else { return 0.0 };
        let ground = |x: f64, z: f64| self.deck_at(t, x, z, y).unwrap_or_else(|| drawn.map_or_else(|| terrain_height_at(t, x, z), |g| g.ground_at(x, z)));
        match self.surfaces.as_deref().filter(|_| y.is_finite()) {
            Some(m) => m.surface_below(x, y + MESH_PROBE_UP_FT, z, MESH_PROBE_DEPTH_FT, None, ground).unwrap_or_else(|| ground(x, z)),
            None => ground(x, z),
        }
    }

    /// Whether what is at game (x, y, z) stands over a surface model's face rather than the ground (`floor`).
    pub fn on_surface_model(&self, terrain: Option<&Mtm2Terrain>, drawn: Option<&crate::race_ground::RaceGround>, x: f64, z: f64, y: f64) -> bool {
        let Some(t) = terrain.filter(|_| self.surfaces.is_some() && y.is_finite()) else { return false };
        let ground = self.deck_at(t, x, z, y).unwrap_or_else(|| drawn.map_or_else(|| terrain_height_at(t, x, z), |g| g.ground_at(x, z)));
        self.floor(terrain, drawn, x, z, y) > ground + 0.25
    }

    /// The bridge's deck something at game (x, y, z) is over, its height (scenery.js `deckAt`), or none.
    fn deck_at(&self, t: &Mtm2Terrain, x: f64, z: f64, y: f64) -> Option<f64> {
        use openphotex_sim::mtm2::collide::moving_object::ground_box_height_at;
        let d = self.decks.as_ref()?;
        if y.is_nan() || y == f64::NEG_INFINITY {
            return None;
        }
        let bare = terrain_height_at(t, x, z);
        let top = match &d.layers {
            Layers::Byte(a, b) => ground_box_height_at(t, Some((a.as_slice(), b.as_slice())), x, z, y, false, d.scale),
            Layers::Wide(a, b) => ground_box_height_at(t, Some((a.as_slice(), b.as_slice())), x, z, y, false, d.scale),
        };
        ((top - bare).abs() > 1e-9).then_some(top)
    }

    /// The water's level at game (x, z): a Community Patch 4 lake's surface on its tiles, else the track's (game/lakes.js
    /// `waterLevelAt`).
    pub fn water_at(&self, x: f64, z: f64) -> Option<f64> {
        let lakes = self.lakes.as_ref().map(|(tile_map, cells, level_ft)| omc_rules::water::LakeMap { tile_map, cells: *cells, level_ft });
        omc_rules::water::water_level_at(lakes, x, z, self.water_ft)
    }

    /// The ground texture the terrain wears at game (x, z) (scenery.js `groundAt`).
    pub fn ground_at(&self, x: f64, z: f64) -> Option<GroundTexture> {
        if self.textures.is_empty() || self.cells == 0 {
            return None;
        }
        let n = self.cells as i64;
        let (cx, cz) = (((x / CELL_FT).floor() as i64) & (n - 1), ((z / CELL_FT).floor() as i64) & (n - 1));
        let word = *self.clr.get((cz * n + cx) as usize)?;
        self.textures.get((word & 0x0fff) as usize).copied()
    }

    /// Whether the terrain at game (x, z) is drawn: everywhere but outside a stadium's footprint (terrain_mesh.rs
    /// `build_terrain_mesh`, whose cells outside it have no faces).
    pub fn terrain_drawn_at(&self, x: f64, z: f64) -> bool {
        let Some(f) = self.stadium else { return true };
        let n = self.cells.max(1) as i64;
        let (col, row) = (((x / CELL_FT).floor() as i64) & (n - 1), ((z / CELL_FT).floor() as i64) & (n - 1));
        (f.col0 as i64..f.col1 as i64).contains(&col) && (f.row0 as i64..f.row1 as i64).contains(&row)
    }
}

/// The Effects options (Options, Effects): the Dust slider, water splashes, the Sparks slider, tire tracks, MTM2's
/// classic dust colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flags {
    pub dust: u32,
    pub splash: bool,
    pub sparks: u32,
    pub tracks: bool,
    pub grey: bool,
}

impl Flags {
    pub fn of(s: &omc_rules::settings::Settings) -> Flags {
        Flags {
            dust: omc_rules::tire_effects::dust_level(s.dust_effects, Some(s.dust_amount)),
            splash: s.water_splash,
            sparks: omc_rules::tire_effects::spark_level(s.sparks, Some(s.spark_amount)),
            tracks: s.tire_tracks,
            grey: s.grey_dust,
        }
    }
    fn lets(&self, puff: Option<Puff>, streak: Option<Streak>) -> bool {
        // Mist and drops are the water's; the rest the dust's.
        match (puff, streak) {
            (Some(Puff::Mist), _) | (_, Some(Streak::Drop)) => self.splash,
            _ => self.dust > 0,
        }
    }
}

/// A truck for a frame: where it is drawn (game feet, at the copy nearest the eye), its rotation (row-major), each
/// wheel's hub (game feet) and whether it is on the ground, the simulation's tires (none in a replay), the ground type it
/// stands on, how fast it goes forward, whether the helicopter has it, its tires' radius, and its hull's points.
#[derive(Debug, Clone)]
pub struct TruckIn {
    pub pos: [f64; 3],
    pub hubs: [[f64; 3]; 4],
    pub on_ground: [bool; 4],
    pub tires: Option<[SimTire; 4]>,
    pub kind: i32,
    pub forward: f64,
    pub heli: bool,
    pub radius: f64,
    pub yaw: f64,
    /// How much it throws and how wide its tracks are against a stock truck (race.js `wheels`, `tread`: game/tire-effects.js
    /// `wheelShare`, `treadShare` of the vehicle's tire; 1 for an MTM truck).
    pub wheels: f64,
    pub tread: f64,
}

#[derive(Debug, Clone, Default)]
struct PerTruck {
    contact: f64,
    since_contact: f64,
    smoke_timer: f64,
    timer: f64,
    scrape: std::collections::HashMap<u32, f64>,
    last_burst: Option<f64>,
    last_hit_smoke: Option<f64>,
    stamp: Option<f64>,
    ruts: [Strip; 4],
    stood: [Option<Stood>; 4],
    air: [f64; 4],
    fall: [f64; 4],
    hub_y: [Option<f64>; 4],
    before: Option<[f64; 3]>,
    vel: [f64; 3],
    dust_at: [Option<[f64; 2]>; 4],
    dust_owed: [f64; 4],
    mist_at: [Option<[f64; 2]>; 4],
    mist_owed: [f64; 4],
    afloat: [bool; 4],
    pos: [f64; 3],
    kind: i32,
    /// The truck's `wheels` last frame (tire-effects.js `lastTrucks[i].wheels`), for its sparks.
    wheels: f64,
    /// Its hull's points over the ice last frame (game/ice.js `iceHullContacts`' `last`), and whether its body is
    /// scoring a band in it.
    ice_hull: std::collections::HashMap<usize, omc_rules::ice::HullLast>,
    ice_dragging: bool,
    /// The hollow its body left in the snow last, and its chain of them (tire-effects.js `scour`, `scourChain`).
    scour: Option<omc_rules::snow_scour::Scour>,
    scour_chain: ScourChain,
}

/// A small xorshift for the effects' chances (the JS's Math.random).
pub struct Random(u64);
impl Random {
    pub fn seeded(seed: u64) -> Random {
        Random(seed | 1)
    }
    pub fn next(&mut self) -> f64 {
        let mut s = self.0;
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        self.0 = s;
        (s >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// The race's (or the replay's) effects: what is in the air and the ruts, and each truck's state.
pub struct RaceEffects {
    exhaust_gear: i32,
    flame_time: f64,
    exhaust_clock: f64,
    exhaust_rng: Random,
    pub world: EffectsWorld,
    pub pool: ParticlePool,
    pub ring: RutRing,
    per: Vec<PerTruck>,
    rng: Random,
    clock: f64,
    frame_dt: f64,
    weather: i32,
    landed: Vec<Landed>,
    /// The drawn ground with Smooth terrain (`race_ground`), which the ruts and the dust lie on.
    pub drawn: Option<std::sync::Arc<crate::race_ground::RaceGround>>,
    /// The ground's snow and puddles this frame (the app's `GroundClock`), which a wheel stands in.
    pub ground: GroundState,
    /// The frame's marks in the ice for the renderer (scenery.js `strikeIce`, `dragIce`; `Renderer::mark_ice`): each
    /// blow (game x, z, the speed it came down at), and each truck's points down on it (none: its band ends).
    pub ice_strikes: Vec<[f64; 3]>,
    pub ice_drags: Vec<(usize, Vec<[f64; 2]>)>,
    /// The sparks' light in the dark (tire-effects.js `sparkLight`, `shower`): made only for a race begun in a weather
    /// that lights the lamps; where the eye was last frame (`listenerAt`).
    shower: Option<Shower>,
    listener_at: [f64; 3],
}

/// The shower nearest the eye and how bright its light is (tire-effects.js `shower`), and the light this frame.
#[derive(Debug, Clone, Copy)]
struct Shower {
    at: [f64; 3],
    near: f64,
    flash: f64,
    intensity: f64,
}

impl PerTruck {
    /// Its `wheels`, a stock truck's before its first frame (`lastTrucks[i]?.wheels ?? 1`).
    fn wheels_or_stock(&self) -> f64 {
        if self.wheels > 0.0 {
            self.wheels
        } else {
            1.0
        }
    }
}

/// The world as the effects look at it for a frame.
struct Here<'a> {
    world: &'a EffectsWorld,
    terrain: Option<&'a Mtm2Terrain>,
    drawn: Option<&'a crate::race_ground::RaceGround>,
    weather: i32,
    ground: GroundState,
}

impl Here<'_> {
    fn floor(&self, x: f64, z: f64, y: f64) -> f64 {
        self.world.floor(self.terrain, self.drawn, x, z, y)
    }
    fn water(&self, x: f64, z: f64) -> Option<f64> {
        self.world.water_at(x, z)
    }
    /// Whether ground at height `floor` lies under the ice: in Snow the water is solid (game/ice.js `standOnFt`).
    fn iced(&self, floor: f64, x: f64, z: f64) -> bool {
        self.weather == SNOW && self.water(x, z).is_some_and(|w| w > floor)
    }
    /// What a tire at `hub` of `radius` stands on (`stoodOn`).
    fn stood_on(&self, hub: [f64; 3], radius: f64, family: SurfaceFamily, kind: i32) -> Stood {
        let level = self.water(hub[0], hub[2]);
        let floor = self.floor(hub[0], hub[2], hub[1]);
        footing(&Ground {
            family: Some(family),
            kind,
            weather: self.weather,
            snow_ft: self.snow_lying(hub[0], hub[2], hub[1]),
            in_water: level.is_some_and(|l| floor < l && hub[1] - l < 5.0),
            submerged: level.is_some_and(|l| hub[1] + radius < l - SUBMERGED_FT),
            puddle_ft: self.puddle_at(hub[0], hub[2]),
        })
    }
    /// How deep the snow that lies at game (x, z) will settle under something at height `y`, feet, or less while the
    /// first of a fall still creeps out (scenery.js `snowLying`): the drawn mesh's own depth where it has one, else flat,
    /// half the deepest; on a deck flat too, by its drift and as thin along the course as the road's (where the race began
    /// in Snow; half the deepest in GOLD's).
    fn snow_lying(&self, x: f64, z: f64, y: f64) -> f64 {
        use omc_rules::snow_cover::{SNOW_LINE, SNOW_MAX_FT};
        let down = (self.ground.snow_down / SNOW_LINE.creeps_until).min(1.0);
        if down <= 0.0 {
            return 0.0;
        }
        if self.terrain.is_some_and(|t| self.world.deck_at(t, x, z, y).is_some()) {
            return self.world.snow_course.as_ref().map_or(SNOW_MAX_FT * 0.5, |c| SNOW_MAX_FT * omc_rules::snow_cover::snow_drift(x, z) * c.0.course_share_at(x, z)) * down;
        }
        self.drawn.and_then(|g| g.settled_snow_at(x, z)).unwrap_or(SNOW_MAX_FT * 0.5) * down
    }
    /// How deep the snow settles at game (x, z) under something at height `y`, feet, as the drawn mesh has it: what lifts
    /// a rut with the ground (scenery.js `snowDepth`). None where the snow lies flat, as on a deck, or where the mesh
    /// carries none.
    fn snow_depth(&self, x: f64, z: f64, y: f64) -> f64 {
        if self.terrain.is_some_and(|t| self.world.deck_at(t, x, z, y).is_some()) {
            return 0.0;
        }
        self.drawn.and_then(|g| g.settled_snow_at(x, z)).unwrap_or(0.0)
    }
    /// What a rut under something at height `y` lies on (tire-effects.js `createTireTracks`' `ground`, `onIce`,
    /// `snowDepth`): the ice over the water in Snow, else what it is over; whether that is the ice; and the snow's settled
    /// depth there, none on the ice.
    fn rut_ground(&self, x: f64, z: f64, y: f64) -> f64 {
        let f = self.floor(x, z, y);
        if self.iced(f, x, z) {
            self.water(x, z).unwrap_or(f)
        } else {
            f
        }
    }
    fn rut_on_ice(&self, x: f64, z: f64, y: f64) -> bool {
        self.iced(self.floor(x, z, y), x, z)
    }
    /// Whether a rut under something at height `y` lies on no ground the ground draws: a bridge's deck, a surface model,
    /// or terrain left undrawn, outside a stadium's footprint (OMC only: with PBR material layers a rut in soft ground is the ground
    /// pressed down, drawn by the ground from its map, which neither a deck nor undrawn terrain reads; omc-rules
    /// `pbr_ruts`).
    fn rut_off_ground(&self, x: f64, z: f64, y: f64) -> bool {
        !self.world.terrain_drawn_at(x, z) || self.terrain.is_some_and(|t| self.world.deck_at(t, x, z, y).is_some()) || self.world.on_surface_model(self.terrain, self.drawn, x, z, y)
    }
    fn rut_snow(&self, x: f64, z: f64, y: f64) -> f64 {
        if self.rut_on_ice(x, z, y) {
            0.0
        } else {
            self.snow_depth(x, z, y)
        }
    }
    /// How deep the puddle that stands at game (x, z) is now, feet (render/ground-surface.js `puddleAt`).
    fn puddle_at(&self, x: f64, z: f64) -> f64 {
        let g = self.ground;
        let Some(p) = self.world.puddles.as_ref().filter(|_| g.wet > 0.0 && g.filled > 0.0) else { return 0.0 };
        (omc_rules::ground_maps::puddle_depth_at(Some(p), x, z) - (1.0 - g.filled) * omc_rules::water::PUDDLE_FILL_DROP_FT).max(0.0)
    }
    /// The height of what a wheel that stands on `stood` stands on (`floorAt`).
    fn floor_at(&self, hub: [f64; 3], stood: Stood) -> f64 {
        let floor = self.floor(hub[0], hub[2], hub[1]);
        match self.water(hub[0], hub[2]) {
            Some(l) if (stood == Stood::Water || stood == Stood::Ice) && floor < l => l,
            _ => floor,
        }
    }
    /// The ground texture under (x, z) where it is the ground the tire stands on (`softGround`).
    fn soft_ground(&self, x: f64, z: f64, kind: i32) -> Option<GroundTexture> {
        self.world.ground_at(x, z).filter(|g| g.kind == kind && omc_rules::particles::dust_by_type(g.kind) > 0.0)
    }
    /// How thick the dust off the ground at (x, z) is, 0 to 1, in the weather (`dustOff`).
    fn dust_off(&self, x: f64, z: f64, kind: i32) -> f64 {
        self.soft_ground(x, z, kind).map(|g| g.dust).unwrap_or_else(|| ground_dust(None, kind)) * dust_weather(self.weather)
    }
    /// The colour of dust and clods off ground of `family` and `kind` at (x, z) (`earthTone`).
    fn earth_tone(&self, family: SurfaceFamily, kind: i32, clod: bool, x: f64, z: f64) -> [f64; 3] {
        let ground = self.soft_ground(x, z, kind).map(|g| g.tone).or(self.world.ground_tone);
        if !clod {
            return dust_colour(ground, family, kind);
        }
        let own = STREAK_CLOD.tone;
        let level = ground.unwrap_or(own);
        std::array::from_fn(|k| own[k] + (level[k] - own[k]) * STREAK_CLOD.ground)
    }
}

impl RaceEffects {
    pub fn new(world: EffectsWorld, trucks: usize, weather: i32, seed: u64) -> RaceEffects {
        let ring = RutRing::default();
        let per = (0..trucks).map(|_| PerTruck { ruts: std::array::from_fn(|_| ring.strip()), ..Default::default() }).collect();
        // The sparks' light only in the dark the race begins in (`rich && dark`).
        let shower = omc_rules::weather::weather_look(weather).headlights.then_some(Shower { at: [0.0; 3], near: f64::INFINITY, flash: 0.0, intensity: 0.0 });
        RaceEffects { exhaust_gear: 0, flame_time: 0.0, exhaust_clock: 0.0, exhaust_rng: Random(seed | 3),
            world, pool: ParticlePool::default(), ring, per, rng: Random(seed | 1), clock: 0.0, frame_dt: 1.0 / 60.0, weather, landed: Vec::new(), drawn: None, ground: GroundState::default(), ice_strikes: Vec::new(), ice_drags: Vec::new(), shower, listener_at: [0.0; 3] }
    }

    /// The weather the effects follow (GOLD's weather key changes it).
    pub fn set_weather(&mut self, w: i32) {
        self.weather = w;
    }

    /// Lets every truck's state go, keeping the ruts (a replay jumped: nothing new is thrown across the jump).
    pub fn forget(&mut self) {
        for p in &mut self.per {
            let ruts = std::mem::take(&mut p.ruts);
            *p = PerTruck { ruts, ..Default::default() };
            for s in &mut p.ruts {
                RutRing::lift(s);
            }
        }
    }

    /// One frame (`update`): every truck's wheels, then what is in the air moves on and is written for the eye.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&mut self, dt: f64, trucks: &[Option<TruckIn>], flags: Flags, terrain: Option<&Mtm2Terrain>, eye: &Eye) {
        let world = std::mem::take(&mut self.world);
        let drawn = self.drawn.clone();
        let here = Here { world: &world, terrain, drawn: drawn.as_deref(), weather: self.weather, ground: self.ground };
        self.ice_strikes.clear();
        self.ice_drags.clear();
        self.clock += dt;
        if dt > 0.0 {
            self.frame_dt = dt.min(0.1);
        }
        // How much of its dust each truck raises, by how many trucks it runs among (`packDust`).
        let packs: Vec<f64> = trucks
            .iter()
            .map(|t| match t {
                Some(t) => pack_dust(trucks.iter().flatten().filter(|o| !o.heli && (o.pos[0] - t.pos[0]).hypot(o.pos[2] - t.pos[2]) < PACK_FT).count()),
                None => 1.0,
            })
            .collect();
        for (i, t) in trucks.iter().enumerate() {
            let (Some(t), true) = (t, i < self.per.len()) else { continue };
            let mut state = std::mem::take(&mut self.per[i]);
            state.since_contact += dt;
            if state.since_contact > CONTACT_GAP_S {
                state.contact = 0.0;
            }
            state.timer += dt;
            let tick = state.timer >= DUST_TICK_S;
            if tick {
                state.timer %= DUST_TICK_S;
            }
            let far = (t.pos[0] - eye.pos[0]).hypot(t.pos[2] - eye.pos[2]) > DUST.far_ft;
            self.rich_truck(&here, &mut state, t, dt, flags, tick, far, packs[i]);
            self.per[i] = state;
        }
        self.listener_at = eye.pos;
        if let Some(sh) = self.shower.as_mut() {
            // The sparks' light dies with them, and flickers while they fly.
            sh.flash *= (-dt / SPARK_LIGHT.fade_s).exp();
            if sh.flash < 0.02 {
                sh.flash = 0.0;
                sh.near = f64::INFINITY;
            }
            sh.intensity = SPARK_LIGHT.strength * sh.flash * (0.7 + 0.6 * self.rng.next());
        }
        let floor = |x: f64, z: f64, y: f64| here.floor(x, z, y);
        let water = |x: f64, z: f64| here.water(x, z);
        let w = World { floor: &floor, water: &water, frozen: self.weather == SNOW };
        self.landed.clear();
        self.pool.update(dt, &w, eye, &mut self.landed);
        self.world = world;
    }

    #[allow(clippy::too_many_arguments)]
    fn rich_truck(&mut self, here: &Here, state: &mut PerTruck, t: &TruckIn, dt: f64, flags: Flags, tick: bool, far: bool, pack: f64) {
        let on_ground = t.on_ground.map(|on| on && !t.heli);
        let family = surface_family(t.kind);
        let kind = t.kind;
        state.kind = kind;
        state.wheels = t.wheels;
        state.pos = t.pos;
        // The truck's own velocity over the ground, from where it was a frame ago; none across a jump.
        if let (Some(b), true) = (state.before, dt > 0.0) {
            let v: [f64; 3] = std::array::from_fn(|k| (t.pos[k] - b[k]) / dt);
            state.vel = if (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() < 400.0 { v } else { STILL };
        }
        if dt > 0.0 {
            state.before = Some(t.pos);
        }
        let vel = state.vel;
        let speed = vel[0].hypot(vel[2]);
        let forward = [t.yaw.sin(), t.yaw.cos()];
        let forward_ft_s = vel[0] * forward[0] + vel[2] * forward[1];
        let sideways_ft_s = vel[0] * forward[1] - vel[2] * forward[0];
        // The game's rule for dust: which tires raise it this tick, on the types with its dust flag, dry.
        let dry: [bool; 4] = std::array::from_fn(|k| on_ground[k] && matches!(state.stood[k], Some(Stood::Dust) | Some(Stood::Hard)));
        let dusty = if tick && flags.dust > 0 && raises_dust(kind) { dust_puffs(t.forward, &dry, true, dust_share(kind), &mut || self.rng.next()) } else { Vec::new() };
        let radius = t.radius;
        for k in 0..4 {
            let hub = t.hubs[k];
            let tire = t.tires.as_ref().map(|x| &x[k]);
            if let (Some(y), true, false) = (state.hub_y[k], dt > 0.0, on_ground[k]) {
                state.fall[k] = ((y - hub[1]) / dt).max(0.0);
            }
            if dt > 0.0 {
                state.hub_y[k] = Some(hub[1]);
            }
            if !on_ground[k] {
                state.dust_at[k] = None;
                RutRing::lift(&mut state.ruts[k]);
                // Afloat: a wheel off the ground with its tread in the water's surface throws as one wading does.
                if self.float_wheel(here, state, t, k, hub, vel, forward, speed, flags, tick, far) {
                    state.air[k] = 0.0;
                    continue;
                }
                state.afloat[k] = false;
                if state.air[k] > LANDING_AIR_S {
                    state.stood[k] = None;
                }
                state.air[k] += dt;
                state.mist_at[k] = None;
                continue;
            }
            state.afloat[k] = false;
            let landed = state.air[k] > LANDING_AIR_S;
            let was = state.stood[k];
            state.air[k] = 0.0;
            // What it stands on is looked at on a tick and when it lands, not every frame.
            if tick || landed || was.is_none() {
                state.stood[k] = Some(here.stood_on(hub, radius, family, kind));
            }
            let stood = state.stood[k].unwrap_or(Stood::Hard);
            let sliding = slide_amount(tire, radius, forward_ft_s, sideways_ft_s);
            // Every tire leaves its own track; on dry soft ground only the types with the game's track flag keep one. Only a
            // tire on the floor under its hub: not one on a loop's wall or roof (`trackContact`).
            let touching = track_contact(hub[1], radius, here.floor(hub[0], hub[2], hub[1]));
            let rut = if flags.tracks && touching && !(stood == Stood::Dust && !keeps_tread(kind)) { track_kind(Some(stood), sliding) } else { None };
            match rut {
                None => RutRing::lift(&mut state.ruts[k]),
                Some(rk) => {
                    // Coming to a puddle, a rut runs out into the water (`puddleRut`).
                    let wading = if here.weather == RAIN && rk != TrackKind::Rubber { puddle_rut(here.puddle_at(hub[0], hub[2])) } else { 1.0 };
                    let press = if stood == Stood::Hard { sliding } else { 1.0 + RUT.slide_deeper * sliding } * wading;
                    let (ground, snow_depth, on_ice, off_ground) = (|x, z, y| here.rut_ground(x, z, y), |x, z, y| here.rut_snow(x, z, y), |x, z, y| here.rut_on_ice(x, z, y), |x, z, y| here.rut_off_ground(x, z, y));
                    let g = RutGround { ground: &ground, snow_depth: &snow_depth, on_ice: &on_ice, off_ground: &off_ground };
                    self.ring.lay(&mut state.ruts[k], hub[0], hub[2], rk, press, hub[1], t.tread, &g);
                }
            }
            if landed {
                self.land(here, hub, stood, state.fall[k], vel, flags, family, kind);
            } else if stood == Stood::Water && !matches!(was, Some(Stood::Water) | Some(Stood::Under) | None) && speed > 12.0 {
                // A wheel meeting water at speed throws a burst, as it always did.
                self.land(here, hub, stood, 8.0 + speed * 0.5, vel, flags, family, kind);
            }
            state.fall[k] = 0.0;
            if !tick {
                continue;
            }
            let floor = here.floor_at(hub, stood);
            // Out from the truck's side: the right wheels are the even ones.
            let side = if k % 2 == 0 { 1.0 } else { -1.0 };
            let out = [forward[1] * side, -forward[0] * side];
            // A vehicle on smaller wheels than a stock truck's raises that much less (game/tire-effects.js `wheelShare`).
            let puffed = pack * t.wheels;
            // Off Cement, only as much as the tire asks more of the road than it holds.
            let raised = dusty.iter().filter(|&&d| d == k).count() as f64
                * sliding_dust(kind, if grey_dust_on(kind) { grip_demand(tire, radius, forward_ft_s, sideways_ft_s) } else { 1.0 });
            if raised > 0.0 {
                self.lay_dust(here, state, k, hub, floor, vel, out, family, kind, raised, puffed, far, flags);
            } else {
                state.dust_owed[k] = 0.0;
            }
            state.dust_at[k] = Some([hub[0], hub[2]]);
            // On wet ground, and wading in the level's water, the tread's finest spray hangs behind it as mist.
            if (stood == Stood::Wet || stood == Stood::Water) && flags.splash {
                self.lay_mist(state, k, hub, floor, vel, forward, speed, stood, radius, far);
            } else {
                state.mist_owed[k] = 0.0;
            }
            state.mist_at[k] = Some([hub[0], hub[2]]);
            let thrown = tire_throws(stood, speed, &mut || self.rng.next());
            if let Some(p) = thrown.puff.filter(|p| flags.lets(Some(*p), None)) {
                if self.rng.next() < puffed {
                    self.throw_puff(here, p, hub, floor, vel, out, family, kind, 1.0, 1.0, flags);
                }
            }
            // Standing water is thrown aside in sheets.
            if (stood == Stood::Puddle || stood == Stood::Water) && flags.splash {
                let bed = here.floor(hub[0], hub[2], hub[1]);
                let level = here.water(hub[0], hub[2]);
                let depth = level.map(|l| l - bed).unwrap_or(0.0);
                self.throw_spray(hub, floor, depth, vel, forward, speed, radius);
                if let Some(level) = level {
                    let tread = tire.map(|x| (x.spin.abs() * x.rolls.unwrap_or(radius)).max(speed)).unwrap_or(speed);
                    self.throw_rooster(hub, level, rooster_wading(level - (hub[1] - radius), radius), tread, vel, forward, radius);
                }
            }
            if thrown.streak == Some(Streak::Bubble) {
                if thrown.streaks > 0 && flags.lets(None, Some(Streak::Bubble)) {
                    self.throw_bubbles(thrown.streaks, hub, floor, vel, forward, radius);
                }
            } else if let Some(s) = thrown.streak.filter(|s| flags.lets(None, Some(*s))) {
                for _ in 0..thrown.streaks {
                    self.throw_streak(here, s, hub, floor, vel, speed, family, kind);
                }
            }
            // A tire that slides or spins: smoke off hard ground, and soft ground, snow and water dug out and flung, the
            // way the tire pushes the ground.
            if sliding > 0.0 {
                let flung = slide_throws(stood, sliding, &mut || self.rng.next());
                let (fx, fz) = tire.map(|x| (x.force[0], x.force[2])).unwrap_or((0.0, 0.0));
                let pull = fx.hypot(fz);
                let push = if pull > 1.0 {
                    [-(fx * forward[1] + fz * forward[0]) / pull, -(-fx * forward[0] + fz * forward[1]) / pull]
                } else {
                    [-sideways_ft_s.signum() * forward[1], sideways_ft_s.signum() * forward[0]]
                };
                let fast = 8.0 + 22.0 * sliding;
                let back = [vel[0] + push[0] * fast, vel[1], vel[2] + push[1] * fast];
                let thick = if flung.puff == Some(Puff::Dust) { here.dust_off(hub[0], hub[2], kind) } else { 1.0 };
                if let Some(p) = flung.puff {
                    let allowed = if p == Puff::Rubber { flags.dust > 0 } else { flags.lets(Some(p), None) };
                    if thick >= DUST.least && allowed && self.rng.next() < puffed {
                        self.throw_puff(here, p, hub, floor, back, out, family, kind, 1.0 + 0.4 * sliding, thick, flags);
                    }
                }
                if let Some(s) = flung.streak.filter(|s| flags.lets(None, Some(*s))) {
                    for _ in 0..flung.streaks {
                        if s == Streak::Bubble {
                            self.throw_bubbles(1, hub, floor, back, forward, radius);
                        } else {
                            self.throw_streak(here, s, hub, floor, back, speed + fast, family, kind);
                        }
                    }
                }
            }
        }
    }

    /// Wheel `k` afloat in water (`floatWheel`): whether its tread is in the surface, and if so what it throws.
    #[allow(clippy::too_many_arguments)]
    fn float_wheel(&mut self, here: &Here, state: &mut PerTruck, t: &TruckIn, k: usize, hub: [f64; 3], vel: [f64; 3], forward: [f64; 2], speed: f64, flags: Flags, tick: bool, far: bool) -> bool {
        let radius = t.radius;
        let Some(level) = here.water(hub[0], hub[2]) else { return false };
        if !flags.splash || t.heli || here.weather == SNOW {
            return false;
        }
        let bed = here.floor(hub[0], hub[2], hub[1]);
        if !(bed < level && hub[1] - radius < level && hub[1] + radius >= level - SUBMERGED_FT) {
            return false;
        }
        let family = surface_family(t.kind);
        // Not a wheel that was wading on the bed and has only lifted off it.
        if !state.afloat[k] && state.stood[k] != Some(Stood::Water) && speed > 12.0 {
            self.land(here, hub, Stood::Water, 8.0 + speed * 0.5, vel, flags, family, t.kind);
        }
        state.afloat[k] = true;
        state.stood[k] = Some(Stood::Water);
        if !tick {
            return true;
        }
        self.lay_mist(state, k, hub, level, vel, forward, speed, Stood::Water, radius, far);
        state.mist_at[k] = Some([hub[0], hub[2]]);
        self.throw_spray(hub, level, level - bed, vel, forward, speed, radius);
        let tire = t.tires.as_ref().map(|x| &x[k]);
        let tread = tire.map(|x| (x.spin.abs() * x.rolls.unwrap_or(radius)).max(speed)).unwrap_or(speed);
        self.throw_rooster(hub, level, rooster_wading(level - (hub[1] - radius), radius), tread, vel, forward, radius);
        true
    }

    /// A puff of `kind` from a wheel at `hub`, whose foot is at `floor` (`throwPuff`).
    #[allow(clippy::too_many_arguments)]
    fn throw_puff(&mut self, here: &Here, kind: Puff, hub: [f64; 3], floor: f64, vel: [f64; 3], out: [f64; 2], family: SurfaceFamily, ground_kind: i32, scale: f64, thick: f64, flags: Flags) {
        let spec = kind.kind();
        let dusty = kind == Puff::Dust;
        let amount = rich_dust(flags.dust);
        let tone = if dusty && flags.grey {
            GREY_DUST_TONE
        } else if spec.ground > 0.0 {
            here.earth_tone(family, ground_kind, false, hub[0], hub[2])
        } else {
            spec.tone
        };
        let life = if dusty { amount.life } else { 1.0 };
        let scale = if dusty { scale * amount.scale } else { scale };
        let r = &mut self.rng;
        // Dust and a sliding tire's smoke hang where they were raised; powder and mist are flung up and out by the tire.
        let hangs = kind == Puff::Dust || kind == Puff::Rubber;
        let spread = if kind == Puff::Rubber { 1.1 } else { 0.6 };
        let carried = match kind {
            Puff::Dust => 0.2,
            Puff::Rubber => 0.1,
            _ => 0.42,
        };
        let flung = if hangs { 0.8 } else { 2.0 + r.next() * 2.5 };
        let up = if hangs { 0.6 + r.next() * 1.4 } else { 2.0 + r.next() * 3.5 };
        let mut j = || (r.next() - 0.5) * 2.0;
        let at = [hub[0] + j() * spread, floor + 0.5, hub[2] + j() * spread];
        let v = [vel[0] * carried + out[0] * flung + j() * 1.2, up, vel[2] * carried + out[1] * flung + j() * 1.2];
        self.pool.puff(spec, at, v, PuffLook { tone: Some(tone), scale, thick, life }, &mut || self.rng.next());
    }

    /// The mist off a wet tread laid along the way it rolled since the last tick (`layMist`).
    #[allow(clippy::too_many_arguments)]
    fn lay_mist(&mut self, state: &mut PerTruck, k: usize, hub: [f64; 3], floor: f64, vel: [f64; 3], forward: [f64; 2], speed: f64, stood: Stood, radius: f64, far: bool) {
        let spacing = mist_spacing_ft(speed, stood) * if far { DUST.far_spacing } else { 1.0 };
        let larger = if far { DUST.far_scale } else { 1.0 };
        let Some(from) = state.mist_at[k].filter(|_| spacing.is_finite()) else {
            state.mist_owed[k] = 0.0;
            return;
        };
        let (dx, dz) = (hub[0] - from[0], hub[2] - from[1]);
        let rolled = dx.hypot(dz);
        if rolled > 40.0 {
            return;
        }
        state.mist_owed[k] += rolled / spacing;
        let count = state.mist_owed[k].floor();
        state.mist_owed[k] -= count;
        let count = count as u32;
        for n in 0..count {
            let r = &mut self.rng;
            let along = (n as f64 + r.next()) / count as f64 - 1.0;
            let across = (r.next() - 0.5) * 2.0 * 0.9;
            let behind = radius * (0.4 + 0.6 * r.next());
            let up = MIST.up_ft_s[0] + (MIST.up_ft_s[1] - MIST.up_ft_s[0]) * r.next();
            let at = [hub[0] + dx * along - forward[0] * behind + forward[1] * across, floor + 0.3 + r.next() * 0.9, hub[2] + dz * along - forward[1] * behind - forward[0] * across];
            let v = [vel[0] * MIST.carried + (r.next() - 0.5) * 2.0, up, vel[2] * MIST.carried + (r.next() - 0.5) * 2.0];
            let scale = (0.7 + 0.6 * r.next()) * larger;
            self.pool.puff(&PUFF_MIST, at, v, PuffLook { scale, ..Default::default() }, &mut || self.rng.next());
        }
    }

    /// The dust a tire raises laid along the way it rolled since the last tick (`layDust`).
    #[allow(clippy::too_many_arguments)]
    fn lay_dust(&mut self, here: &Here, state: &mut PerTruck, k: usize, hub: [f64; 3], floor: f64, vel: [f64; 3], out: [f64; 2], family: SurfaceFamily, kind: i32, raised: f64, few: f64, far: bool, flags: Flags) {
        let Some(from) = state.dust_at[k] else { return };
        let thick = here.dust_off(hub[0], hub[2], kind);
        if thick < DUST.least {
            state.dust_owed[k] = 0.0;
            return;
        }
        let (dx, dz) = (hub[0] - from[0], hub[2] - from[1]);
        let rolled = dx.hypot(dz);
        if rolled > 40.0 {
            return;
        }
        state.dust_owed[k] += rolled / (DUST.spacing_ft * if far { DUST.far_spacing } else { 1.0 }) * raised * few * rich_dust(flags.dust).count;
        let count = state.dust_owed[k].floor();
        state.dust_owed[k] -= count;
        for n in 0..count as u32 {
            let along = (n as f64 + 0.5) / count - 1.0;
            let at = [hub[0] + dx * along, hub[1], hub[2] + dz * along];
            self.throw_puff(here, Puff::Dust, at, floor, vel, out, family, kind, if far { DUST.far_scale } else { 1.0 }, thick, flags);
        }
    }

    /// A little cloud of bubbles let go by a tire under the water (`throwBubbles`).
    fn throw_bubbles(&mut self, count: u32, hub: [f64; 3], floor: f64, vel: [f64; 3], forward: [f64; 2], radius: f64) {
        let r = &mut self.rng;
        let back = radius * (0.4 + r.next() * 0.6);
        let across = (r.next() - 0.5) * 1.6;
        let up = r.next() * radius * 1.1;
        let x = hub[0] - forward[0] * back + forward[1] * across;
        let z = hub[2] - forward[1] * back - forward[0] * across;
        for _ in 0..count {
            let r = &mut self.rng;
            let mut j = || (r.next() - 0.5) * 2.0 * BUBBLES.jitter_ft_s;
            let v = [vel[0] * BUBBLES.carried + j(), 0.5 + j(), vel[2] * BUBBLES.carried + j()];
            let at = [x + (r.next() - 0.5) * 0.6, floor + up + r.next() * 0.4, z + (r.next() - 0.5) * 0.6];
            self.pool.streak(Streak::Bubble, at, v, StreakLook::default(), &mut || self.rng.next());
        }
    }

    /// A streak thrown up and back off a tire at `hub` (`throwStreak`).
    #[allow(clippy::too_many_arguments)]
    fn throw_streak(&mut self, here: &Here, kind: Streak, hub: [f64; 3], floor: f64, vel: [f64; 3], speed: f64, family: SurfaceFamily, ground_kind: i32) {
        let tone = (kind.kind().ground > 0.0).then(|| here.earth_tone(family, ground_kind, true, hub[0], hub[2]));
        let r = &mut self.rng;
        let carried = 0.3 + r.next() * 0.45;
        let wide = 2.0 + speed * 0.06;
        let mut j = || (r.next() - 0.5) * 2.0;
        let at = [hub[0] + j() * 0.8, floor + 0.3, hub[2] + j() * 0.8];
        let vx = vel[0] * carried + j() * wide;
        let vy = 4.0 + r.next() * (4.0 + speed * 0.2);
        let vz = vel[2] * carried + (r.next() - 0.5) * 2.0 * wide;
        self.pool.streak(kind, at, [vx, vy, vz], StreakLook { tone, ..Default::default() }, &mut || self.rng.next());
    }

    /// Spray off standing water from a tire at `hub` (`throwSpray`): sheets to either side and drops off its tread.
    #[allow(clippy::too_many_arguments)]
    fn throw_spray(&mut self, hub: [f64; 3], surface: f64, depth: f64, vel: [f64; 3], forward: [f64; 2], speed: f64, radius: f64) {
        let (sheet, tread) = spray_drops(speed, depth, &mut || self.rng.next());
        let right = [forward[1], -forward[0]];
        let tone = muddy_water(None);
        let one = |me: &mut Self, side: i32| {
            let v = spray_velocity(vel, forward, side, &mut || me.rng.next());
            let since = me.rng.next() * DUST_TICK_S;
            let s = side as f64;
            let (out, back, up) = (s * 1.1, if side != 0 { 0.0 } else { radius * 0.8 }, if side != 0 { 0.1 } else { radius * 0.5 });
            let x = hub[0] + right[0] * out - forward[0] * back - vel[0] * since + v[0] * since;
            let z = hub[2] + right[1] * out - forward[1] * back - vel[2] * since + v[2] * since;
            let y = surface + up + v[1] * since - 0.5 * GRAVITY * since * since;
            // Most of a sheet's drops are drawn large and faint, together a veil of water; the rest small and plain.
            let veil = side != 0 && me.rng.next() < SPRAY.veil;
            let [narrow, wide] = if veil { SPRAY.veil_width_ft } else { SPRAY.width_ft };
            let width = narrow + (wide - narrow) * me.rng.next();
            let look = StreakLook { tone: Some(tone), width: Some(width), opacity: Some(if veil { SPRAY.veil_opacity } else { SPRAY.opacity }) };
            me.pool.streak(Streak::Drop, [x, y, z], [v[0], v[1] - GRAVITY * since, v[2]], look, &mut || me.rng.next());
        };
        for _ in 0..sheet {
            one(self, 1);
            one(self, -1);
        }
        for _ in 0..tread {
            one(self, 0);
        }
    }

    /// A rooster tail off a tire wading in the level's water (`throwRooster`).
    #[allow(clippy::too_many_arguments)]
    fn throw_rooster(&mut self, hub: [f64; 3], surface: f64, wading: f64, tread: f64, vel: [f64; 3], forward: [f64; 2], radius: f64) {
        let count = rooster_drops(tread, wading, self.rng.next());
        for _ in 0..count {
            let r = &mut self.rng;
            let v = rooster_velocity(vel, tread, &mut || r.next());
            let since = r.next() * DUST_TICK_S;
            let back = radius * (0.6 + 0.4 * r.next());
            let across = (r.next() - 0.5) * 1.6;
            let x = hub[0] - forward[0] * back + forward[1] * across - vel[0] * since + v[0] * since;
            let z = hub[2] - forward[1] * back - forward[0] * across - vel[2] * since + v[2] * since;
            let y = surface + r.next() * radius * 0.7 + v[1] * since - 0.5 * GRAVITY * since * since;
            let veil = r.next() < ROOSTER.veil;
            let [narrow, wide] = if veil { ROOSTER.veil_width_ft } else { SPRAY.width_ft };
            let look = StreakLook { tone: None, width: Some(narrow + (wide - narrow) * r.next()), opacity: Some(if veil { ROOSTER.veil_opacity } else { SPRAY.opacity }) };
            self.pool.streak(Streak::Drop, [x, y, z], [v[0], v[1] - GRAVITY * since, v[2]], look, &mut || self.rng.next());
        }
    }

    /// What a wheel throws as it lands at `fall` ft/s (`land`): a ring of puffs and a burst of streaks.
    #[allow(clippy::too_many_arguments)]
    fn land(&mut self, here: &Here, hub: [f64; 3], stood: Stood, fall: f64, vel: [f64; 3], flags: Flags, family: SurfaceFamily, kind: i32) {
        let Some(thrown) = landing_throws(stood, fall) else { return };
        let floor = here.floor_at(hub, stood);
        // Only the level's frozen water stars: ground that is ice has no sheet to crack.
        if stood == Stood::Ice && here.water(hub[0], hub[2]) == Some(floor) {
            self.ice_strikes.push([hub[0], hub[2], fall]);
        }
        // Dust only as thick as the ground there gives it, and none off ground that gives none.
        let thick = if thrown.puff == Some(Puff::Dust) { here.dust_off(hub[0], hub[2], kind) } else { 1.0 };
        if let Some(p) = thrown.puff.filter(|p| flags.lets(Some(*p), None) && thick >= DUST.least) {
            for _ in 0..thrown.puffs {
                let a = self.rng.next() * std::f64::consts::TAU;
                let out = 3.0 + self.rng.next() * (3.0 + fall * 0.2);
                let at = [hub[0] + a.cos(), hub[1], hub[2] + a.sin()];
                self.throw_puff(here, p, at, floor, [vel[0] + a.cos() * out * 2.0, 0.0, vel[2] + a.sin() * out * 2.0], [0.0, 0.0], family, kind, 1.15, thick, flags);
            }
        }
        if !flags.lets(None, Some(thrown.streak)) {
            return;
        }
        let spec = thrown.streak.kind();
        let tone = if spec.ground > 0.0 {
            Some(here.earth_tone(family, kind, true, hub[0], hub[2]))
        } else if stood == Stood::Puddle {
            Some(muddy_water(None))
        } else {
            None
        };
        for _ in 0..thrown.streaks {
            let r = &mut self.rng;
            let a = r.next() * std::f64::consts::TAU;
            let out = 4.0 + r.next() * (5.0 + fall * 0.35);
            let at = [hub[0] + a.cos() * 1.2, floor + 0.3, hub[2] + a.sin() * 1.2];
            let v = [vel[0] * 0.4 + a.cos() * out, 5.0 + r.next() * (4.0 + fall * 0.45), vel[2] * 0.4 + a.sin() * out];
            self.pool.streak(thrown.streak, at, v, StreakLook { tone, ..Default::default() }, &mut || self.rng.next());
        }
    }

    /// A hit's burst of sparks, once for a contact that lasts (`burst`).
    fn burst(&mut self, i: usize, force: f64, share: f64) -> u32 {
        let since = self.per[i].last_burst.map(|b| self.clock - b).unwrap_or(f64::INFINITY);
        if since < SPARK_BURST_GAP_S {
            return 0;
        }
        let thrown = sparks_for_hit_random(force, share, &mut || self.rng.next());
        if thrown > 0 {
            self.per[i].last_burst = Some(self.clock);
        }
        thrown
    }

    /// `count` of the game's sparks struck at `at` between a truck moving at `vel` and what it strikes (`sparkShowerAt`).
    #[allow(clippy::too_many_arguments)]
    fn spark_shower_at(&mut self, at: [f64; 3], count: u32, vel: [f64; 3], other: [f64; 3], normal: [f64; 3], hit: bool, single: bool) {
        let speed = ((vel[0] - other[0]).powi(2) + (vel[1] - other[1]).powi(2) + (vel[2] - other[2]).powi(2)).sqrt();
        let mut thrown = 0u32;
        for _ in 0..count {
            let flecks = if single {
                1
            } else if hit {
                1 + (self.rng.next() * 2.0).floor() as u32
            } else {
                spark_shower(speed, self.rng.next())
            };
            for _ in 0..flecks {
                let v = spark_velocity(vel, other, normal, hit, &mut || self.rng.next());
                if self.pool.streak(Streak::Spark, at, v, StreakLook::default(), &mut || self.rng.next()) {
                    thrown += 1;
                }
            }
        }
        // The light in the dark: at the shower nearest the eye.
        if let (Some(sh), true) = (self.shower.as_mut(), thrown > 0) {
            let l = self.listener_at;
            let away = ((at[0] - l[0]).powi(2) + (at[1] - l[1]).powi(2) + (at[2] - l[2]).powi(2)).sqrt();
            if away < SPARK_LIGHT.within_ft && (away <= sh.near * 1.2 || sh.flash < 0.2) {
                sh.at = [at[0], at[1] + 0.4, at[2]];
                sh.near = away;
            }
            if away < SPARK_LIGHT.within_ft {
                sh.flash = SPARK_LIGHT.most.min(sh.flash + thrown as f64 * SPARK_LIGHT.per_fleck);
            }
        }
    }

    /// The sparks' light this frame (tire-effects.js `sparkLight`: a `PointLight` of the warm spark's colour over its
    /// red, reaching `SPARK_LIGHT.reach_ft`, decay 2), none while it is out or the race began in daylight.
    pub fn spark_light(&self) -> Option<omc_render::renderer::PoolLight> {
        let sh = self.shower.filter(|s| s.intensity > 0.0)?;
        let warm = omc_rules::particles::SPARKS.warm;
        let at = [sh.at[0] as f32, sh.at[1] as f32, -sh.at[2] as f32];
        // A spot opened all round (its aim straight down) stands for the point light.
        Some(omc_render::renderer::PoolLight {
            vehicle: false,
            roof_only: false,
            cabin_blocked: false,
            beacon_up: [0.0; 3],
            position: at,
            target: [at[0], at[1] - 1.0, at[2]],
            angle: std::f32::consts::PI,
            penumbra: 0.01,
            distance: SPARK_LIGHT.reach_ft as f32,
            decay: 2.0,
            intensity: sh.intensity as f32,
            colour: [1.0, (warm[1] / warm[0]) as f32, (warm[2] / warm[0]) as f32],
        })
    }

    /// A hull contact on truck `i` (`hit`): hull point `zone` at `where_` (game feet), `steps` simulation steps of it
    /// this frame, its `force`, the truck's speed.
    #[allow(clippy::too_many_arguments)]
    pub fn hit(&mut self, i: usize, zone: u32, where_: [f64; 3], steps: u32, force: f64, speed_ft_s: f64, flags: Flags, terrain: Option<&Mtm2Terrain>) {
        if i >= self.per.len() {
            return;
        }
        let world = std::mem::take(&mut self.world);
        let drawn = self.drawn.clone();
        let here = Here { world: &world, terrain, drawn: drawn.as_deref(), weather: self.weather, ground: self.ground };
        let bed = here.floor(where_[0], where_[2], where_[1]);
        let level = here.water(where_[0], where_[2]);
        let under_water = here.weather != SNOW && level.is_some_and(|l| bed < l && where_[1] < l);
        // What it struck: the ground, or the ice over the water, when the point is down on it; else a thing.
        let on_ice = here.iced(bed, where_[0], where_[2]);
        let floor = if on_ice { level.unwrap_or(bed) } else { bed };
        let on_ground = where_[1] - floor < 1.2;
        // A vehicle on smaller wheels than a stock truck's throws that much less (game/tire-effects.js `wheelShare`).
        let (share, many) = spark_rules(flags.sparks);
        let share = share * self.per[i].wheels_or_stock();
        let kind = self.per[i].kind;
        if share > 0.0 {
            let thrown = scrape_throws(on_ground, under_water, on_ice, surface_family(kind), kind, here.weather, 0.0);
            let (t, sparks) = scrape_sparks(self.per[i].scrape.get(&zone).copied().unwrap_or(0.0), steps as f64 / 60.0, speed_ft_s, share, SPARK_MIN_SPEED, false, &mut || self.rng.next());
            self.per[i].scrape.insert(zone, t);
            let vel = self.per[i].vel;
            if thrown == Streak::Spark {
                // Off the ground, up; off a thing, out from it toward the truck, along the ground.
                let pos = self.per[i].pos;
                let normal = if on_ground { [0.0, 1.0, 0.0] } else { [pos[0] - where_[0], 0.0, pos[2] - where_[2]] };
                let struck = if many { sparks_for_hit(force, speed_ft_s) } else { self.burst(i, force, share) };
                self.spark_shower_at(where_, sparks, vel, STILL, normal, false, !many);
                self.spark_shower_at(where_, struck, vel, STILL, normal, true, !many);
            } else {
                let n = sparks + self.burst(i, force, share);
                for _ in 0..n {
                    self.spark(&here, where_, 14.0, 8.0, vel, thrown);
                }
            }
        }
        if !under_water {
            self.contact_smoke(&here, i, where_, flags, force, speed_ft_s, on_ground, on_ice);
        }
        self.world = world;
    }

    /// A streak of what a hull struck from (`spark` with "Rich particles"): slower and lower for what is not a spark.
    fn spark(&mut self, here: &Here, at: [f64; 3], speed: f64, up: f64, vel: [f64; 3], kind: Streak) {
        let a = self.rng.next() * std::f64::consts::TAU;
        if kind == Streak::Bubble {
            let r = &mut self.rng;
            let p = [at[0] + (r.next() - 0.5) * 1.5, at[1] + r.next() * 0.5, at[2] + (r.next() - 0.5) * 1.5];
            let v = [a.cos() * 2.0, 1.0 + r.next() * 2.0, a.sin() * 2.0];
            self.pool.streak(kind, p, v, StreakLook::default(), &mut || self.rng.next());
            return;
        }
        let lively = if kind == Streak::Spark { 1.0 } else { 0.55 };
        let v = speed * (0.4 + self.rng.next() * 0.8) * lively;
        let vy = up * (0.3 + self.rng.next()) * lively + vel[1].max(0.0) * 0.3;
        let tone = (kind.kind().ground > 0.0).then(|| here.earth_tone(SurfaceFamily::Dirt, 0, true, at[0], at[2]));
        self.pool.streak(kind, at, [a.cos() * v + vel[0] * 0.35, vy, a.sin() * v + vel[2] * 0.35], StreakLook { tone, ..Default::default() }, &mut || self.rng.next());
    }

    /// Smoke from a hull contact that has gone on a while, and a hull scraping the ground raises what it gives
    /// (`_contactSmoke`).
    #[allow(clippy::too_many_arguments)]
    fn contact_smoke(&mut self, here: &Here, i: usize, where_: [f64; 3], flags: Flags, force: f64, speed_ft_s: f64, scraping: bool, on_ice: bool) {
        let clock = self.clock;
        let frame_dt = self.frame_dt;
        {
            let s = &mut self.per[i];
            s.since_contact = 0.0;
            // Real time in contact, counted once a frame however many zones or steps report it.
            if s.stamp != Some(clock) {
                s.stamp = Some(clock);
                s.contact += frame_dt;
                s.smoke_timer += frame_dt;
            }
        }
        // Smoke is of something being torn at speed, as sparks are.
        if flags.dust == 0 || speed_ft_s < SPARK_HIT_SPEED {
            return;
        }
        let vel = self.per[i].vel;
        let kind = self.per[i].kind;
        let family = surface_family(kind);
        let mut puff = Some(Puff::Smoke);
        let mut thick = 1.0;
        if scraping {
            let stood = footing(&Ground { family: Some(family), kind, weather: here.weather, in_water: on_ice, ..Default::default() });
            puff = scrape_puff(stood);
            thick = if puff == Some(Puff::Dust) { here.dust_off(where_[0], where_[2], kind) } else { 1.0 };
            if puff.is_none() || thick < DUST.least {
                return;
            }
        }
        let Some(p) = puff else { return };
        let floor = if on_ice { here.water(where_[0], where_[2]).unwrap_or(where_[1]) } else { here.floor(where_[0], where_[2], where_[1]) };
        let smoke = |me: &mut Self, y: f64| {
            if p == Puff::Smoke {
                let amount = rich_dust(flags.dust);
                let r = &mut me.rng;
                let v = [vel[0] * 0.2 + (r.next() - 0.5) * 3.0, 1.0 + r.next() * 2.0, vel[2] * 0.2 + (r.next() - 0.5) * 3.0];
                let tone = flags.grey.then_some(GREY_DUST_TONE);
                me.pool.puff(Puff::Smoke.kind(), [where_[0], y + 0.5, where_[2]], v, PuffLook { tone, scale: amount.scale, thick: 1.0, life: amount.life }, &mut || me.rng.next());
            } else {
                me.throw_puff(here, p, where_, floor, vel, [0.0, 0.0], family, kind, 1.2, thick, flags);
            }
        };
        // A hard hit smokes at once; a lasting contact keeps smoking after a moment.
        if force >= 900.0 && self.per[i].last_hit_smoke.is_none_or(|t| clock - t > 0.5) {
            self.per[i].last_hit_smoke = Some(clock);
            smoke(self, where_[1] - 0.5);
            smoke(self, where_[1] - 0.2);
        }
        if self.per[i].contact < SMOKE_AFTER_S {
            return;
        }
        if self.per[i].smoke_timer >= SMOKE_EVERY_S {
            self.per[i].smoke_timer %= SMOKE_EVERY_S;
            smoke(self, where_[1] - 0.5);
        }
    }

    /// Truck `i` met another truck (`touch`): `where_` the simulation's meeting place, half way between the two trucks'
    /// middles; it is how fast the two move against each other that throws the sparks; `hull` bodywork met.
    #[allow(clippy::too_many_arguments)]
    pub fn touch(&mut self, i: usize, where_: [f64; 3], steps: u32, force: f64, speed_ft_s: f64, flags: Flags, hull: bool, terrain: Option<&Mtm2Terrain>, body_point: &dyn Fn(usize, [f64; 3]) -> Option<[f64; 3]>) {
        if i >= self.per.len() {
            return;
        }
        let world = std::mem::take(&mut self.world);
        let drawn = self.drawn.clone();
        let here = Here { world: &world, terrain, drawn: drawn.as_deref(), weather: self.weather, ground: self.ground };
        let mine = self.per[i].pos;
        // The other truck is as far beyond the meeting place as this one is short of it.
        let other = [2.0 * where_[0] - mine[0], 2.0 * where_[1] - mine[1], 2.0 * where_[2] - mine[2]];
        let mut theirs = STILL;
        let mut slide = speed_ft_s;
        let mut least = 30.0;
        let mut j = None;
        for (k, p) in self.per.iter().enumerate() {
            let d = ((p.pos[0] - other[0]).powi(2) + (p.pos[1] - other[1]).powi(2) + (p.pos[2] - other[2]).powi(2)).sqrt();
            if k != i && d < least {
                least = d;
                j = Some(k);
            }
        }
        let mut at = where_;
        if let Some(j) = j {
            // The point of this body nearest the other truck, then the point of the other body nearest that, and back:
            // where they touch.
            let a = body_point(i, self.per[j].pos);
            let b = a.and_then(|a| body_point(j, a));
            if let Some((b, c)) = b.and_then(|b| body_point(i, b).map(|c| (b, c))) {
                at = std::array::from_fn(|k| (b[k] + c[k]) / 2.0);
            }
            theirs = self.per[j].vel;
            let v = self.per[i].vel;
            slide = ((v[0] - theirs[0]).powi(2) + (v[1] - theirs[1]).powi(2) + (v[2] - theirs[2]).powi(2)).sqrt();
        }
        let level = here.water(at[0], at[2]);
        let under_water = here.weather != SNOW && level.is_some_and(|l| here.floor(at[0], at[2], at[1]) < l && at[1] < l);
        let (rule_share, many) = spark_rules(flags.sparks);
        let rule_share = rule_share * self.per[i].wheels_or_stock();
        if rule_share > 0.0 {
            let share = if hull { 1.0 } else { TIRE_SPARK_SHARE } * rule_share;
            let (t, sparks) = scrape_sparks(self.per[i].scrape.get(&0).copied().unwrap_or(0.0), steps as f64 / 60.0, slide, share, SPARK_MIN_SPEED, false, &mut || self.rng.next());
            self.per[i].scrape.insert(0, t);
            let vel = self.per[i].vel;
            if !under_water {
                let normal = [mine[0] - at[0], 0.0, mine[2] - at[2]];
                let struck = if many { sparks_for_hit(force, slide) } else { self.burst(i, force, share) };
                self.spark_shower_at(at, sparks, vel, theirs, normal, false, !many);
                self.spark_shower_at(at, struck, vel, theirs, normal, true, !many);
            } else {
                let n = sparks + self.burst(i, force, share);
                for _ in 0..n {
                    self.spark(&here, at, 14.0, 8.0, vel, Streak::Bubble);
                }
            }
        }
        if !under_water {
            self.contact_smoke(&here, i, at, flags, force, slide, false, false);
        }
        self.world = world;
    }
}

impl RaceEffects {
    /// Truck `i`'s hull on the ice over `dt` seconds (tire-effects.js `hullOnIce`, game/ice.js `iceHullContacts`): a
    /// point that comes down on it stars it as hard as it came down, and while any stays down the body scores a band.
    /// `hull` its twelve points where it is drawn, `pos` where it is.
    pub fn hull_on_ice(&mut self, i: usize, hull: &[Option<[f64; 3]>], pos: [f64; 3], dt: f64, terrain: Option<&Mtm2Terrain>) {
        let Some(state) = self.per.get_mut(i) else { return };
        let level = self.world.water_at(pos[0], pos[2]);
        let Some(level) = level.filter(|_| self.weather == SNOW) else {
            state.ice_hull.clear();
            if std::mem::take(&mut state.ice_dragging) {
                self.ice_drags.push((i, Vec::new()));
            }
            return;
        };
        if dt.is_nan() || dt <= 0.0 {
            return;
        }
        let drawn = self.drawn.clone();
        let here = Here { world: &self.world, terrain, drawn: drawn.as_deref(), weather: self.weather, ground: self.ground };
        let over_ice = |x: f64, z: f64, y: f64| here.iced(here.floor(x, z, y), x, z);
        let (blows, down) = omc_rules::ice::ice_hull_contacts(hull, level, over_ice, &mut state.ice_hull, dt);
        self.ice_strikes.extend(blows.iter().map(|b| [b.x, b.z, b.speed_ft_s]));
        if !down.is_empty() || state.ice_dragging {
            state.ice_dragging = !down.is_empty();
            self.ice_drags.push((i, down));
        }
    }

    /// Truck `i`'s body in the snow (tire-effects.js `pressBody`, game/snow-scour.js): where it is through the snow's
    /// surface it leaves a hollow the shape of what went in, and while it goes on through it, one long hollow as it goes.
    /// `hull` its twelve points where it is drawn, so a replay's trucks leave them as the race's did; `tracks` whether
    /// tracks are laid. Nothing over a frame that does not move on (`dt`): a replay played backward or jumped about in
    /// lays nothing new.
    pub fn press_body(&mut self, i: usize, hull: &[Option<[f64; 3]>], dt: f64, tracks: bool, terrain: Option<&Mtm2Terrain>) {
        use omc_rules::snow_scour::{body_in_snow, scour_shape, scour_steps, SnowHere};
        let Some(state) = self.per.get_mut(i) else { return };
        if !tracks {
            state.scour = None;
            return;
        }
        let snow_now = self.ground.snow_down;
        if self.weather != SNOW || snow_now.is_nan() || snow_now <= 0.0 {
            state.scour = None;
            state.scour_chain = ScourChain::default();
            return;
        }
        if dt.is_nan() || dt <= 0.0 {
            return;
        }
        let drawn = self.drawn.clone();
        let here = Here { world: &self.world, terrain, drawn: drawn.as_deref(), weather: self.weather, ground: self.ground };
        let points: Vec<[f64; 3]> = hull.iter().flatten().copied().collect();
        let body = body_in_snow(&points, |x, z, y| {
            let thick = here.snow_depth(x, z, y) * snow_now;
            SnowHere { surface_ft: here.floor(x, z, y) + thick, thick_ft: thick }
        });
        let Some(body) = body else {
            state.scour = None;
            state.scour_chain = ScourChain::default();
            return;
        };
        let (ground, snow_depth, on_ice, off_ground) = (|x, z, y| here.rut_ground(x, z, y), |x, z, y| here.rut_snow(x, z, y), |x, z, y| here.rut_on_ice(x, z, y), |x, z, y| here.rut_off_ground(x, z, y));
        let g = RutGround { ground: &ground, snow_depth: &snow_depth, on_ice: &on_ice, off_ground: &off_ground };
        for step in scour_steps(state.scour.as_ref(), scour_shape(&body.outline, body.depth_ft)) {
            if step.drag.is_none() {
                state.scour_chain = ScourChain::default();
            }
            self.ring.scour(&step, body.y, &mut state.scour_chain, &g);
            state.scour = Some(step);
        }
    }

    /// Every drawn truck's body in the snow (`press_body`): `trucks` each one's pose and model, where drawn.
    pub fn press_bodies<'a>(&mut self, trucks: impl Iterator<Item = Option<(&'a omc_render::TruckPose, &'a omc_render::TruckModel)>>, dt: f64, tracks: bool, terrain: Option<&Mtm2Terrain>) {
        for (i, t) in trucks.enumerate() {
            let Some((pose, model)) = t else { continue };
            let hull: Vec<Option<[f64; 3]>> = (1..=12).map(|zone| hull_point(pose, model, zone)).collect();
            self.press_body(i, &hull, dt, tracks, terrain);
        }
    }

    /// Every drawn truck's hull on the ice (`hull_on_ice`): `trucks` each one's pose and model, where drawn.
    pub fn hulls_on_ice<'a>(&mut self, trucks: impl Iterator<Item = Option<(&'a omc_render::TruckPose, &'a omc_render::TruckModel)>>, dt: f64, terrain: Option<&Mtm2Terrain>) {
        for (i, t) in trucks.enumerate() {
            let Some((pose, model)) = t else { continue };
            let hull: Vec<Option<[f64; 3]>> = (1..=12).map(|zone| hull_point(pose, model, zone)).collect();
            self.hull_on_ice(i, &hull, pose.pos, dt, terrain);
        }
    }
}

/// What a race's frame gives the effects (race.js: `tireFx.update`, then each new reply's `hit` and `touch`).
pub struct RaceFrame<'a> {
    pub sim: &'a crate::sim_thread::SimFrame,
    /// The trucks as drawn this frame (seated, at the copy nearest the eye), and each one's model.
    pub shown: &'a [omc_render::TruckPose],
    pub models: &'a [omc_render::TruckModel],
    pub slot_models: &'a [usize],
    pub seats: &'a [crate::race_ground::Seat],
    pub camera: &'a omc_render::CameraInput,
    /// The picture's width over its height.
    pub aspect: f64,
    pub world_ft: f64,
    /// The bodies as dented (`truck_damage::BodyDents`), where the sparks of two trucks meeting fly from (truck-object.js
    /// `nearestBodyPoint`); none: the meeting place as the simulation gives it.
    pub bodies: Option<&'a crate::truck_damage::BodyDents>,
}

/// The trucks of a race's frame as the effects take them: where drawn, the wheels, the simulation's tires.
pub fn trucks_in(f: &RaceFrame) -> Vec<Option<TruckIn>> {
    f
        .shown
        .iter()
        .enumerate()
        .map(|(i, pose)| {
            let slot = f.slot_models.get(i).copied().unwrap_or(0);
            let model = f.models.get(slot)?;
            let sound = f.sim.sounds.get(i)?;
            let radius = f.seats.get(slot).map(|s| s.radius).filter(|r| *r > 0.0).unwrap_or(sound.tires[0].rolls.max(0.5));
            Some(TruckIn {
                pos: pose.pos,
                hubs: tire_hubs(pose, model),
                on_ground: sound.tires.map(|t| t.on_ground),
                tires: Some(sound.tires.map(|t| SimTire { on_ground: t.on_ground, grip: t.grip, force: t.force, spin: t.spin, rolls: Some(t.rolls) })),
                kind: sound.surface,
                forward: sound.forward,
                heli: sound.heli,
                radius,
                yaw: f.sim.trucks.get(i).map(|t| t.yaw).unwrap_or(0.0),
                wheels: f.seats.get(slot).map_or(1.0, |s| s.wheels()),
                tread: f.seats.get(slot).map_or(1.0, |s| s.tread()),
            })
        })
        .collect()
}

/// Each wheel's hub where the truck is drawn, game feet (truck-object.js `tireHub`).
pub fn tire_hubs(pose: &omc_render::TruckPose, model: &omc_render::TruckModel) -> [[f64; 3]; 4] {
    let (_, wheels, _) = omc_render::truck::truck_matrices(pose, &model.hubs, &model.tire_lift);
    wheels.map(|m| [m.w_axis.x as f64, m.w_axis.y as f64, -m.w_axis.z as f64])
}

/// A hull point (`zone` 1 to 12) where the truck is drawn, game feet, from its model's points (body feet).
pub fn hull_point(pose: &omc_render::TruckPose, model: &omc_render::TruckModel, zone: u32) -> Option<[f64; 3]> {
    let p = model.hull.get((zone as usize).checked_sub(1)?)?;
    Some(pose.place(*p))
}

/// The point of truck `k`'s body as drawn (dented, where it is) nearest `to`, game feet (truck-object.js
/// `nearestBodyPoint`: the nearest vertex of the body's meshes).
pub fn nearest_body_point(f: &RaceFrame, k: usize, to: [f64; 3]) -> Option<[f64; 3]> {
    let pose = f.shown.get(k)?;
    let model = f.models.get(*f.slot_models.get(k)?)?;
    let positions = f.bodies.and_then(|b| b.positions(k)).unwrap_or(&model.body.positions);
    let m = &pose.matrix;
    // Into the body's frame (game axes; the mesh's are the scene's, z mirrored): the matrix is a rotation.
    let d = [to[0] - pose.pos[0], to[1] - pose.pos[1], to[2] - pose.pos[2]];
    let local: [f64; 3] = std::array::from_fn(|c| (m[c] * d[0] + m[3 + c] * d[1] + m[6 + c] * d[2]) / pose.scale);
    let mut best: Option<([f64; 3], f64)> = None;
    // Not a place on a part that is off or hangs open.
    let away = f.bodies.map_or(0, |b| b.away(k));
    let gone = |v: usize| away != 0 && model.destructible.iter().enumerate().any(|(p, part)| away & (1 << p) != 0 && part.vertices.contains(&(v as u32)));
    for (_, p) in positions.as_chunks::<3>().0.iter().enumerate().filter(|(v, _)| !gone(*v)) {
        let v = [p[0] as f64, p[1] as f64, -p[2] as f64];
        let away = (v[0] - local[0]).powi(2) + (v[1] - local[1]).powi(2) + (v[2] - local[2]).powi(2);
        if best.is_none_or(|(_, least)| away < least) {
            best = Some((v, away));
        }
    }
    let (v, _) = best?;
    Some(pose.place(v))
}

/// The eye for the particles (game axes) from the camera.
pub fn eye_of(camera: &omc_render::CameraInput, aspect: f64) -> Eye {
    let norm = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        v.map(|c| c / l)
    };
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let f = norm(camera.forward);
    // The game's axes mirror the scene's z: the camera's right there is up times forward.
    let right = norm(cross(camera.up, f));
    let up = cross(f, right);
    Eye { pos: camera.position, forward: f, right, up, focal: 1.0 / (camera.fov_deg.to_radians() / 2.0).tan(), aspect, near: 0.5 }
}

impl RaceEffects {
    /// Two outlets just behind the rear hull. The model supplies the width and rear overhang.
    pub fn exhaust(&mut self, f: &RaceFrame, dt: f64) {
        use omc_rules::particles::PuffKind;
        if dt <= 0.0 { return; }
        let options = f.sim.crazy;
        if !options.flames && !options.coal { return; }
        let (Some(t), Some(body), Some(model)) = (f.sim.trucks.first(), f.shown.first(),
            f.slot_models.first().and_then(|&id| f.models.get(id))) else { return; };
        let previous = std::mem::replace(&mut self.exhaust_gear, t.gear);
        if t.heli.is_some() || t.gear < 4 {
            self.flame_time = 0.0;
            return;
        }
        if previous >= 4 && previous != t.gear && t.rpm > 1700.0 { self.flame_time = 0.19; }
        let fire = options.flames && (f.sim.nitrous_active || self.flame_time > 0.0);
        self.flame_time = (self.flame_time - dt).max(0.0);
        let coal = options.coal && t.throttle > 0.77 && t.brake_rear < 0.05;
        if !fire && !coal { return; }
        self.exhaust_clock += dt.min(0.08);
        let period = if fire { 1.0 / 60.0 } else { 1.0 / 28.0 };
        if self.exhaust_clock < period { return; }
        self.exhaust_clock %= period;
        let width = (model.hubs[2][0].abs() * 0.62).clamp(1.0, 3.5);
        let rear = model.hull.iter().map(|v| v[2]).fold(model.hubs[2][2] - 2.0, f64::min) - 0.15;
        let scale = body.scale;
        let speed = f.sim.sounds.first().map_or(t.speed, |s| s.forward);
        let axis = [body.matrix[2], body.matrix[5], body.matrix[8]];
        let rng = &mut self.exhaust_rng;
        for side in [-1.0, 1.0] {
            let outlet = body.place([side * width, -0.35, rear]);
            if coal {
                let mut v = axis.map(|u| u * (speed * 0.34 - 14.0 * scale));
                v[1] += 3.0 * scale;
                let look = PuffLook { tone: Some([0.013, 0.012, 0.011]), scale: 0.63 * scale,
                    thick: 1.72, life: 0.61 };
                self.pool.puff(Puff::Smoke.kind(), outlet, v, look, &mut || rng.next());
            }
            if fire {
                // A short-lived bright core and flickering orange plume moving with the truck.
                let length = (if f.sim.nitrous_active { 3.1 } else { 1.8 }) * (0.75 + 0.5 * rng.next());
                for j in (0..5).rev() {
                    let u = j as f64 / 4.0;
                    let at = body.place([side * width + u * (rng.next() - 0.5) * 0.22,
                        -0.35 + u * (rng.next() - 0.32) * 0.35, rear - u * length]);
                    let kind = PuffKind {
                        tone: if j == 0 { [15.0, 14.0, 9.0] } else { [13.0, 4.0 * (1.0-u) + 0.4, 0.08] },
                        ground: 0.0, size_ft: [0.55, 0.74], grow_ft: 0.09, squash: 1.0,
                        life_s: [0.065, 0.095], opacity: 1.0, rise_ft_per_s: 0.5, drag: 0.0,
                    };
                    let look = PuffLook { scale: scale * (1.0 - 0.56 * u), ..Default::default() };
                    self.pool.puff(&kind, at, axis.map(|x| x * (speed - 8.0 * scale)), look, &mut || rng.next());
                }
            }
        }
    }

    /// One frame of a race: every truck's wheels, then the contacts of the ticks not yet thrown (`hits_seen` the last).
    pub fn race_frame(&mut self, f: &RaceFrame, dt: f64, flags: Flags, terrain: Option<&Mtm2Terrain>, hits_seen: &mut u64) {
        let trucks = trucks_in(f);
        self.frame(dt, &trucks, flags, terrain, &eye_of(f.camera, f.aspect));
        // Each body in the snow, where it is in it, and on the ice.
        let drawn = || f.shown.iter().enumerate().map(|(i, p)| f.slot_models.get(i).and_then(|&m| f.models.get(m)).map(|m| (p, m)));
        self.press_bodies(drawn(), dt, flags.tracks, terrain);
        self.hulls_on_ice(drawn(), dt, terrain);
        let mut newest = *hits_seen;
        for h in f.sim.hits.iter().filter(|h| h.seq > *hits_seen) {
            newest = newest.max(h.seq);
            let (Some(pose), Some(model)) = (f.shown.get(h.truck), f.slot_models.get(h.truck).and_then(|&m| f.models.get(m))) else { continue };
            let speed = f.sim.trucks.get(h.truck).map(|t| t.speed).unwrap_or(0.0);
            if let Some(t) = &h.touch {
                let at = omc_render::frame::nearest_copy(t.pos, pose.pos, f.world_ft);
                let body_point = |k: usize, to: [f64; 3]| nearest_body_point(f, k, to);
                self.touch(h.truck, at, t.steps, t.force, speed, flags, t.hull, terrain, &body_point);
            }
            for d in &h.damage {
                if let Some(at) = hull_point(pose, model, d.zone) {
                    self.hit(h.truck, d.zone, at, d.steps, d.force, speed, flags, terrain);
                }
            }
        }
        *hits_seen = newest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eye() -> Eye {
        Eye { pos: [0.0, 10.0, -40.0], forward: [0.0, 0.0, 1.0], right: [-1.0, 0.0, 0.0], up: [0.0, 1.0, 0.0], focal: 1.7, aspect: 1.6, near: 0.5 }
    }

    fn truck(z: f64, kind: i32) -> TruckIn {
        TruckIn {
            pos: [0.0, 3.0, z],
            hubs: [[3.0, 2.75, z + 5.0], [-3.0, 2.75, z + 5.0], [3.0, 2.75, z - 5.0], [-3.0, 2.75, z - 5.0]],
            on_ground: [true; 4],
            tires: None,
            kind,
            forward: 50.0,
            heli: false,
            radius: 2.75,
            yaw: 0.0,
            wheels: 1.0,
            tread: 1.0,
        }
    }

    fn flags() -> Flags {
        Flags { dust: 2, splash: true, sparks: 2, tracks: true, grey: false }
    }

    /// tire-effects.js `pressBody`: a body's hull, a box 6 ft wide and 10 long about game (x, z), its underside at
    /// `under` and its top 3 ft over it.
    fn body(x: f64, z: f64, under: f64) -> Vec<Option<[f64; 3]>> {
        [under, under + 3.0].iter().flat_map(|&y| [[-3.0, -5.0], [3.0, -5.0], [3.0, 5.0], [-3.0, 5.0]].map(|[dx, dz]| Some([x + dx, y, z + dz]))).collect()
    }

    #[test]
    fn a_body_in_deep_snow_leaves_a_hollow_and_one_long_hollow_as_it_slides() {
        let mut fx = RaceEffects::new(EffectsWorld::default(), 1, SNOW, 7);
        fx.drawn = Some(std::sync::Arc::new(crate::race_ground::RaceGround::snowy_cell(1.5)));
        fx.ground = GroundState { snow_down: 1.0, ..Default::default() };
        // Its underside 0.6 ft into snow 1.5 ft deep: a dent, with a lid.
        fx.press_body(0, &body(12.0, 12.0, 0.9), 1.0 / 60.0, true, None);
        assert_eq!(fx.ring.patches(), 1);
        assert!(fx.ring.ploughs());
        let first = fx.per[0].scour.expect("a hollow");
        assert!(first.drag.is_none() && (first.depth_ft - 0.6).abs() < 1e-9, "{first:?}");
        assert!(fx.per[0].scour_chain.lid.is_some());
        // Sliding on through it, one long hollow: dragged, every step laid.
        for k in 1..=8 {
            fx.press_body(0, &body(12.0, 12.0 + k as f64 * 0.5, 0.9), 1.0 / 60.0, true, None);
        }
        assert!(fx.ring.patches() > 4, "{}", fx.ring.patches());
        assert_eq!(fx.per[0].scour.and_then(|s| s.drag), Some([0.0, 1.0]));
        // Out of the snow, the chain ends; with tracks off, or out of Snow, nothing is laid.
        fx.press_body(0, &body(12.0, 16.0, 2.0), 1.0 / 60.0, true, None);
        assert!(fx.per[0].scour.is_none() && fx.per[0].scour_chain.lid.is_none());
        let laid = fx.ring.patches();
        fx.press_body(0, &body(12.0, 12.0, 0.9), 1.0 / 60.0, false, None);
        fx.set_weather(0);
        fx.press_body(0, &body(12.0, 12.0, 0.9), 1.0 / 60.0, true, None);
        assert_eq!(fx.ring.patches(), laid);
    }

    #[test]
    fn a_truck_on_dirt_lays_a_trail_of_dust_and_ruts() {
        let mut fx = RaceEffects::new(EffectsWorld::default(), 1, 0, 7);
        for k in 0..120 {
            let t = truck(k as f64 * 50.0 / 60.0, 2);
            fx.frame(1.0 / 60.0, &[Some(t)], flags(), None, &eye());
        }
        let (puffs, _) = fx.pool.counts();
        assert!(puffs > 10, "{puffs} puffs");
        assert!(fx.ring.head() >= 4, "ruts: {}", fx.ring.head());
        assert!(!fx.pool.puff_instances.is_empty());
    }

    #[test]
    fn a_rut_outside_a_stadiums_footprint_lies_on_no_drawn_ground() {
        // SUMMIT1's kind: the terrain is drawn only on the stadium's cells (terrain_mesh.rs), though trucks drive outside
        // them, so a rut laid there is off the drawn ground and keeps its ribbon under PBR (tire_tracks `OFF_GROUND`).
        let open = EffectsWorld { cells: 256, ..Default::default() };
        assert!(open.terrain_drawn_at(10.0, 10.0) && open.terrain_drawn_at(8000.0, 8000.0));
        let stadium = EffectsWorld { cells: 256, stadium: Some(omc_assets::render_data::Footprint { col0: 113, col1: 127, row0: 93, row1: 107 }), ..Default::default() };
        assert!(stadium.terrain_drawn_at(113.0 * 32.0, 93.0 * 32.0));
        assert!(stadium.terrain_drawn_at(126.9 * 32.0, 106.9 * 32.0));
        assert!(!stadium.terrain_drawn_at(127.0 * 32.0, 100.0 * 32.0));
        assert!(!stadium.terrain_drawn_at(120.0 * 32.0, 92.9 * 32.0));
        assert!(!stadium.terrain_drawn_at(10.0, 10.0));
    }

    #[test]
    fn a_body_that_comes_down_on_the_ice_stars_it_and_scores_it_as_it_slides() {
        // tire-effects.js `hullOnIce` with game/ice.js's rules: the level's water frozen at 10 ft over ground at 0.
        let world = EffectsWorld { water_ft: Some(10.0), ..Default::default() };
        let mut fx = RaceEffects::new(world, 1, SNOW, 7);
        let hull = |x: f64, y: f64| vec![Some([x, y, 0.0]), Some([x + 4.0, y, 3.0]), None];
        fx.hull_on_ice(0, &hull(0.0, 12.0), [0.0, 12.0, 0.0], 0.02, None);
        assert!(fx.ice_strikes.is_empty() && fx.ice_drags.is_empty());
        fx.hull_on_ice(0, &hull(0.0, 10.1), [0.0, 10.1, 0.0], 0.02, None);
        assert_eq!(fx.ice_strikes.len(), 2, "both points came down");
        assert!(fx.ice_strikes[0][2] > 50.0);
        assert_eq!(fx.ice_drags.last().map(|d| d.1.len()), Some(2));
        // Lifted off: its band ends once; in another weather nothing marks.
        fx.hull_on_ice(0, &hull(3.0, 14.0), [3.0, 14.0, 0.0], 0.02, None);
        assert_eq!(fx.ice_drags.last().map(|d| d.1.len()), Some(0));
        let before = fx.ice_drags.len();
        fx.hull_on_ice(0, &hull(3.0, 14.0), [3.0, 14.0, 0.0], 0.02, None);
        assert_eq!(fx.ice_drags.len(), before);
        let mut dry = RaceEffects::new(EffectsWorld { water_ft: Some(10.0), ..Default::default() }, 1, 0, 7);
        dry.hull_on_ice(0, &hull(0.0, 12.0), [0.0, 12.0, 0.0], 0.02, None);
        dry.hull_on_ice(0, &hull(0.0, 10.1), [0.0, 10.1, 0.0], 0.02, None);
        assert!(dry.ice_strikes.is_empty());
    }

    #[test]
    fn version_6_ground_boxes_are_decks_and_a_lake_is_water() {
        // game/ground-boxes.js `groundBoxGrids`: 16-bit layers on their own step; game/lakes.js `waterLevelAt`.
        let wide = |v: u16| v.to_le_bytes().repeat(4);
        assert!(Decks::new(Some(&wide(0)), Some(&wide(0)), Some((16, 1.5, -20.0))).is_none(), "no cell has a box");
        assert!(Decks::new(Some(&wide(0)), Some(&wide(4)), Some((16, 1.5, -20.0))).is_some());
        assert!(Decks::new(Some(&[1, 1]), Some(&[1, 1]), None).is_none());
        let world = EffectsWorld { water_ft: Some(5.0), lakes: Some((vec![0, 2, 0, 0], 2, vec![0.0, 0.0, 30.0])), ..Default::default() };
        assert_eq!(world.water_at(10.0, 10.0), Some(5.0));
        assert_eq!(world.water_at(40.0, 10.0), Some(30.0));
    }

    const RAIN: i32 = 4;

    #[test]
    fn rain_raises_no_dust_and_pavement_none_to_a_tire_that_only_rolls() {
        let mut fx = RaceEffects::new(EffectsWorld::default(), 1, RAIN, 7);
        for k in 0..120 {
            fx.frame(1.0 / 60.0, &[Some(truck(k as f64 * 50.0 / 60.0, 2))], flags(), None, &eye());
        }
        let dust = fx.pool.puff_instances.iter().filter(|p| (p.look[0] - 0.75).abs() < 1e-6).count();
        assert_eq!(dust, 0);
        let mut fx = RaceEffects::new(EffectsWorld::default(), 1, 0, 7);
        for k in 0..120 {
            fx.frame(1.0 / 60.0, &[Some(truck(k as f64 * 50.0 / 60.0, 1))], flags(), None, &eye());
        }
        assert_eq!(fx.pool.counts().0, 0, "a rolling tire raises no dust off pavement");
        assert_eq!(fx.ring.head(), 0, "and leaves no track on it");
    }

    #[test]
    fn a_scrape_at_speed_strikes_sparks_off_a_wall_and_none_when_slow() {
        let mut fx = RaceEffects::new(EffectsWorld::default(), 1, 0, 7);
        fx.frame(1.0 / 60.0, &[Some(truck(0.0, 1))], flags(), None, &eye());
        for _ in 0..60 {
            fx.hit(0, 3, [3.0, 4.0, 0.0], 1, 100.0, 4.0, flags(), None);
        }
        assert_eq!(fx.pool.counts().1, 0);
        for _ in 0..60 {
            fx.hit(0, 3, [3.0, 4.0, 0.0], 1, 100.0, 30.0, flags(), None);
        }
        assert!(fx.pool.counts().1 > 0);
    }
}

#[test]
fn custom_exhaust_triggers() {
    use crate::sim_thread::{SimFrame, TruckFrame};
    let mut fx = RaceEffects::new(Default::default(), 1, 0, 123);
    let mut sim = SimFrame::default();
    sim.trucks.push(TruckFrame { gear: 4, throttle: 1.0, rpm: 5000.0, ..Default::default() });
    let mut tick = |sim: &SimFrame| {
        let before = fx.pool.counts().0;
        fx.exhaust(&RaceFrame {
            sim, shown: &[Default::default()], models: &[Default::default()], slot_models: &[0], seats: &[],
            camera: &omc_render::CameraInput { position: STILL, forward: [0.,0.,1.], up: [0.,1.,0.], fov_deg: 60. },
            aspect: 1.5, world_ft: 8192., bodies: None,
        }, 0.05);
        fx.pool.counts().0 - before
    };
    assert_eq!(tick(&sim), 0);
    sim.crazy.coal = true;
    assert_eq!(tick(&sim), 2);
    sim.trucks[0].throttle = 0.2;
    sim.crazy.flames = true;
    assert_eq!(tick(&sim), 0);
    sim.nitrous_active = true;
    assert_eq!(tick(&sim), 10);
    sim.nitrous_active = false;
    assert_eq!(tick(&sim), 0);
    sim.trucks[0].gear = 5;
    assert_eq!(tick(&sim), 10);
    for _ in 0..4 { tick(&sim); }
    assert_eq!(tick(&sim), 0);
}
