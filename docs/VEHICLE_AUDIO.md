# Vehicle audio

## Optional 4x4 Evolution 2 recordings

Keep the MTM sound archive mounted. In POD Manager, add the original SOUND.POD from your own 4x4 Evolution 2 installation. If you prefer to keep a copy in the game folder, give it another name such as EVOSOUND.POD and mount it once. No archive contents need editing.

Each recording is looked for by itself in every mounted archive, so an archive with only some of them works too. Where MTM and Evolution have a sound of the same name, each vehicle plays its own game's regardless of mount order; Sound file preference (Options, Sound) can put one game first. The archive supplies engine and tire sounds for both generations of Evolution vehicles, even on an MTM track. An Evolution track can also use its rain, thunder and named object sounds. An object whose named sound no archive has makes the standard sound for its type. No recordings are bundled.

With Trucks' own engine sounds enabled, engine type selects a four, six or eight cylinder bank. Straight sixes share the V6 recordings. V10s and unrecognized types use the V8 bank. Switching the option off restores the base motor and gear sounds while keeping tire and environmental effects. Without this archive the base sounds remain available.

## Live races

A hull knock used to select a suspension sample. The desktop mixer now estimates closing work from the contact speed, force, mass and step duration. It uses the outer 5% of each axle’s travel for compression and extension sounds. Each wheel must move at least 15% away from a stop to rearm that stop. This is an audio observation only. Older replays lack the separate contact and travel signals and retain their original event selection.

Engine, tire, crash and suspension groups compress separately under the effects control. The mixer measures the decoded loops and transients once in memory. Hard impacts briefly lower the player engine. Extension volume controls still apply.

## Listening checks

- Compare a slow approach to a post, sustained contact and a fast wall hit. The initial hit should grow with closing speed. Holding against a wall should stay quiet.
- Compare rolling over a rise with a jump and landing. Listen for suspension extension followed by compression.
- With both archives mounted, race an Evolution vehicle alongside an MTM truck. Switch own engines off and on, then try rain at night on an Evolution track.
- Compare the same race without the Evolution sound archive. Check extension engine muting, pause and announcer ducking.

## Optional local tests

Run `cargo test --locked -p omc-assets --test evo_sound` with these environment variables set. The tests skip unavailable local fixtures.

- `OMC_MTM_SOUND` and `OMC_EVO2_SOUND` point to the two original SOUND.POD files.
- `OMC_EVO_SOUND_INSTALL` points to a game folder with POD.INI, both effects archives and the retail EVO2 truck pack. Add Construction Junction (CON2.POD) for the object sound test.
