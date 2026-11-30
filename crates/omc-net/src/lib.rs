//! Multiplayer transports and sessions, ported from OpenMTM2 `src/net/`.
//!
//! Online rooms over WebSocket; classic TCP/IP DirectPlay and CP3 UDP directly, without the browser's local helper.

pub mod transport;

// Classic multiplayer (Phase 6 B2): DirectPlay, CP3 direct connect, the helper's operations, the classic session.
pub mod classic;
pub mod cp3_node;
pub mod dplay_provider;
pub mod legacy_session;

// Online rooms (Phase 6 B1): the room server connection, the relay as a transport, the room session, the race glue.
pub mod net_race;
pub mod relay_transport;
pub mod room_session;
pub mod room_transport;

// Either kind of game as one, for the app (`openmetalcrush::net`, app/net.js).
pub mod game;
