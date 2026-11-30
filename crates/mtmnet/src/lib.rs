//! The game's packets, the room protocol's messages and truck state, and the track checksum.
//!
//! Ported from the OpenMTM2 Server project's `protocol/` and checked against byte fixtures exported from it, so OpenMetalCrush and browser OpenMTM2 play in the same rooms.

pub mod cp3udp;
pub mod dplay;
pub mod packets;
pub mod room;
pub mod track_crc;
