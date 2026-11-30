//! Port of OpenMTM2's `src/game/loading-bar.js`, the part the session reads: the loading bar's step counts
//! (MONSTER_EXE_ANALYSIS.md, "The loading bar"). The bar's drawing and messages are the UI's.

/// A race load's steps; the game's eight messages stop one short of full.
pub const LOAD_STEPS: u32 = 9;
/// "Determining times for remaining trucks": a step every 32 of 960 frames.
pub const FINISH_STEPS: u32 = 30;
