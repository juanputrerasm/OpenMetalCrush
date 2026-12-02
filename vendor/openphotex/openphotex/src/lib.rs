//! Rust port of OpenPhotex, the Terminal Reality game data formats library.
//!
//! The TypeScript library in this repository (`src/`) is canonical. This crate follows it module by module, so
//! the two can be read side by side, and its tests must reproduce the fixtures that `scripts/rust-fixtures.mjs`
//! writes from the TypeScript library (`rust/fixtures/`).
//!
//! Rules for every module:
//! - It reads byte slices and returns values. No file system, no threads, so it builds for
//!   `wasm32-unknown-unknown`.
//! - It names the TypeScript file it ports, and behaves as that file does, errors included.

/// The TypeScript library version this crate matches.
pub const TS_VERSION: &str = "1.7.6";

pub mod audio;
pub mod cpr;
pub mod errors;
pub mod evo;
pub mod js;
pub mod model;
pub mod mtm;
pub mod pod;
pub mod terrain;
pub mod text;
pub mod texture;
pub mod truck;
pub mod tv;
pub mod video;

pub use errors::{PodError, PodErrorCode, PodFormatError};
