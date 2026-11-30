//! Port of OpenMTM2's `src/game/cp4-limits.js`, the limits the session applies (docs/CP4_EXE_ANALYSIS.md 17.1,
//! CP4_ENGINE_UPDATES.md 6). Trimming a SIT to them (`withCp4Limits`, `withCp4VegLimits`, `checkpointRefusal`) is the
//! track build's.

/// Trucks the SIT's vehicle list places (besides the player's slot).
pub const TRUCKS: usize = 10;
/// Entries of the SIT's ramp section.
pub const RAMPS: usize = 100;
/// Backdrop models the SIT lists.
pub const BACKDROPS: usize = 5;
/// AI courses: the primary and four extended ones.
pub const COURSES: usize = 5;
/// Segments a course keeps.
pub const SEGMENTS: usize = 249;
/// Placed objects of a `.SIT`/`.SI2`, and of a `.SI3`.
pub const OBJECTS: usize = 4608;
pub const OBJECTS_SI3: usize = 16384;
/// Checkpoint slots on every track type; more refuses the track.
pub const CHECKPOINTS: usize = 100;
/// Top-crush cars.
pub const TOP_CRUSH: usize = 100;
/// Movers: trains (type 10) and moving boxes (type 13).
pub const MOVERS: usize = 100;
/// Surface (.SRF) boxes a track.
pub const SURFACE_BOXES: usize = 64;
/// Vegetation: species, trees, ground-cover clumps, clumps a tile.
pub const VEG_SPECIES: usize = 64;
pub const VEG_TREES: usize = 32768;
pub const VEG_CLUMPS: usize = 2097152;
pub const VEG_CLUMPS_PER_TILE: usize = 1024;
