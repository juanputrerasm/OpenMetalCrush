//! Ports `src/texture/sky.ts`: the sky gradient, how Terminal Velocity, Fury3, Hellbender and MTM1 colour their
//! sky.
//!
//! Every sky texture in those games is drawn only in palette slots 240-254, which are black in every `.ACT`. The
//! engine fills them at load (GAME.EXE 0x17be0) by opening the level's sky `.ACT`, seeking to colour 192 and
//! copying 16 colours into slots 240-255. So one shared SKY.RAW is recoloured per level (BLUESKY, DSRTSKY,
//! LAVASKY ...), and the 16th colour, slot 255, is the horizon: the engine clears the screen to it before drawing
//! the sky, and the last row of the `.FOG` table maps every colour onto it. MTM1's ALIENSKY.RAW and NEWSKY.RAW
//! work the same way.

/// The palette slot the gradient is copied into.
pub const SKY_PALETTE_FIRST_SLOT: usize = 240;
/// The `.ACT` colour it is read from.
pub const SKY_ACT_FIRST_COLOUR: usize = 192;
/// How many colours; the last is the horizon.
pub const SKY_GRADIENT_COLOURS: usize = 16;

/// The 16 gradient colours (48 bytes) of a sky `.ACT`, or `None` when it is too short. `skyGradient`.
pub fn sky_gradient(act: Option<&[u8]>) -> Option<Vec<u8>> {
    let start = SKY_ACT_FIRST_COLOUR * 3;
    let end = start + SKY_GRADIENT_COLOURS * 3;
    act?.get(start..end).map(<[u8]>::to_vec)
}

/// The horizon colour: the gradient's last entry. `skyHorizon`. A channel past the end of a short slice is
/// `None`, as the TypeScript reads `undefined`.
pub fn sky_horizon(gradient: &[u8]) -> [Option<u8>; 3] {
    [gradient.get(45).copied(), gradient.get(46).copied(), gradient.get(47).copied()]
}
