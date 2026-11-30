//! The product's name and version: the one place they are set. Whether OpenMTM2 and OpenMetalCrush share one
//! name at 1.0.0 is still open, so nothing else spells the name out.

/// The name shown to the player.
pub const NAME: &str = "OpenMetalCrush";

/// The version: always that of the OpenMTM2 release this build matches (docs/PARITY.md).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The watermark, as OpenMTM2 shows "OpenMTM2 v0.7.5" (`src/app/version.js`).
pub fn watermark() -> String {
    format!("{NAME} v{VERSION}")
}
