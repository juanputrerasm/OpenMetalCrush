//! The renderer, ported from OpenMTM2 `src/render/`.
//!
//! The only crate that uses wgpu, as `src/render/` is the only code that imports three.js. Its input is its own plain
//! data (`scene`), so the asset build and the app's debug view feed it the same way. Units: the game's feet come in
//! (truck poses, the camera, moved objects) and are turned to the scene frame here (`frame`).

pub mod aa;
pub mod classic_effects;
pub mod collision_overlay;
pub mod atmosphere;
pub mod fog;
pub mod fog_volumes;
pub mod evo_grass;
pub mod extensions;
pub mod evo_life;
pub mod forest;
/// The scene's matrices, as `LoosePart` and `LampDraw::on` take them.
pub use glam::{Mat4, Vec3};

pub mod frame;
mod glow;
mod start_lamps;
pub mod ground;
pub mod heli;
pub mod keyframed;
pub mod lens;
pub mod motion;
pub mod occlusion;
pub mod light_rig;
pub mod particle_pool;
pub mod particles;
pub mod pipeline_cache;
mod queue_gate;
pub mod post;
pub mod precipitation;
pub mod hud;
pub mod renderer;
pub mod rt;
pub mod scene;
mod shader;
pub mod shadows;
pub mod shells;
mod real_sky;
mod sky;
pub mod sprites;
pub mod ssr;
pub mod sun_flare;
mod sun_pass;
pub mod timing;
pub mod tire_debris;
pub mod tire_tracks;
mod track_lights;
pub mod truck;
mod truck_parts;
pub mod truck_reflection;
pub mod visuals;
pub mod video;
pub mod underwater;
pub mod vegetation;
pub mod water;
pub mod water_falls;
pub mod water_land;
pub mod water_ripples;
pub mod water_sprites;
pub mod water_surface;
pub mod waterfall_spray;
pub mod xr;

pub use fog::Fog;
pub use hud::{Anchor, Hud, HudFade, HudPanel, HudShape, HudText, MIRROR_IMAGE};
pub use renderer::{choose_backend, gpu_name, BackendChoice, CameraInput, FrameInput, Light, FrameStats, MovedObject, RaceLoad, RenderError, RenderOptions, Renderer, TruckDraw};
pub use scene::{Beam, CockpitModel, Cp3, GroundChunk, GroundLevel, GroundLevels, GroundPbrMaps, GroundSlotMap, GroundSlotPbr, GroundStack, GroundStacks, GroundTiles, Lighting, Material, MeshPart, PbrMaterial, PlacedModel, Placement, SceneLine, SceneMesh, Sky, Specular, StartLamp, TextureArray, TextureRef, TextureSet, TrackScene, TruckFlag, TruckLamp, TruckModel, TruckPart, TruckRibbons};
pub use sprites::{Layer2d, Sprite, SpriteImage};
pub use truck::{interpolate_object, interpolate_pose, TruckPose};
pub use visuals::RenderVisuals;
