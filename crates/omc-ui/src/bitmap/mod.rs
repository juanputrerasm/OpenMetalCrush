//! The game menus as the bitmap UI: drawn from the original skin art (`UI\*.BMP`) in the classic skin, or on OpenMTM2's
//! plain modern stage, with the text in the system's fonts as OpenMTM2's page writes it. Ported from OpenMTM2
//! `src/ui/frame.js`, `src/ui/screens/*`, `src/ui/gamepad-nav.js` and `src/ui/loading-board.js`. Nothing here touches
//! the GPU: a frame is a `DrawList` the app hands to the renderer's 2D layer.

pub mod context;
pub mod draw;
pub mod font;
pub mod menus;
pub mod net;
pub mod nav;
pub mod screens;
pub mod shapes;
pub mod stage;
pub mod ttf;
pub mod ui;
