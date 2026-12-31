//! Sound, ported from OpenMTM2 `src/audio/`.
//!
//! Engines, skids, impacts, world and weather sounds, commentary and music, on kira. The players (`truck`, `world`,
//! `commentary`, `jukebox`, `menu`) run against the `mixer::Mixer` trait; `engine::Audio` is the real mixer.

pub mod commentary;
pub mod engine;
pub mod extension;
pub mod jukebox;
pub mod menu;
pub mod mixer;
pub mod settings;
pub mod truck;
pub mod world;
