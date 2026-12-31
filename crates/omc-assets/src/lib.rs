//! Install, `POD.INI` mounting, and the track build, ported from OpenMTM2 `src/worker/` and `src/install/`.
//!
//! Mounting follows the install's `POD.INI`, in its order, as the original game does (no OPFS copy); archives are
//! read in place. `track::build_track` builds a race's track from the mounted archives in process (what the
//! simulation reads, `sim_data`, and what the base look draws, `render_data`), and `session::session_init` makes the
//! race session's init from it.

#![recursion_limit = "512"]
// The ports keep the JS's comparisons as written (`!(a < b)` is not `a >= b` with NaN) and its index loops.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::needless_range_loop, clippy::too_many_arguments, clippy::type_complexity)]

pub mod addons;
pub mod art;
pub mod catalog;
pub mod cockpit3d;
pub mod cockpit_atlas;
pub mod cpr_road;
pub mod effects_art;
pub mod falls;
pub mod evo_models;
pub mod evo_track;
pub mod extension_store;
pub mod foreign_truck;
pub mod ground;
pub mod ground_box_mesh;
pub mod image;
pub mod install;
pub mod kpodman_lite;
pub mod level;
pub mod materials;
pub mod model;
pub mod palette;
pub mod pod_ini;
pub mod pod_set;
pub mod preview;
pub mod relief_mesh;
pub mod render_data;
pub mod session;
pub mod sounds;
pub mod sim_data;
pub mod surface_models;
pub mod jukebox_list;
pub mod lake_sheets;
pub mod terrain_mesh;
pub mod track;
pub mod truck;
pub mod tv_track;
pub mod twin_props;
pub mod ui_art;

pub use track::{build_track, BuildOptions, TrackBuild};
