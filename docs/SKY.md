# Realistic sky and volumetric clouds

OpenMetalCrush's own, not in OpenMTM2, whose sky is the game's painted dome. With Realistic sky on, a track that has a
dome has a sky worked out from the sun and the air in its place: deep blue overhead and pale at the horizon by day,
warm at Dusk, the stars and the moon at Night, and with Volumetric clouds the weather's clouds as a layer over the
land, lit by the sun where it stands and drifting on the wind. Both are off by default and taken from the next race;
off, the picture is OpenMTM2's.

| Setting (settings JSON) | Options (Display, Advanced, Sky) | What it does |
|---|---|---|
| `realisticSky` (bool) | Realistic sky | the sky worked out from the sun and the air in the painted one's place |
| `cloudQuality` (0 to 3) | Volumetric clouds: Off, Low, Medium, High | the weather's clouds in it (Medium by default once the sky is on) |

For a run only: `--realistic-sky`, or `--clouds <0-3>`, which turns the sky on too (not stored).

A track with a flat sky (MTM1's ceiling, a level's fixed in the world) or none keeps its own, and so does the world in
the menus' 2D screens. The headset (VR) draws the sky too, its clouds marched once for both eyes (below).

## The weathers

`crates/omc-rules/src/sky.rs` (`SKIES`), by weather: the air's haze and how bright it is drawn, the stars, the moon,
and the cloud layer.

| Weather | Air | Clouds (base to top, ft; share of the sky covered) |
|---|---|---|
| Clear | clear blue | a few heaps, 4200 to 7800, 0.16 |
| Cloudy | a little hazier | broken heaps and patches, 3200 to 8000, 0.68 |
| Foggy | pale and hazy | a low grey deck, 1400 to 3600, 0.9 |
| Dense Fog | hazier still | a deck on the hills, 1000 to 3200, 0.98 |
| Rain | grey | a dark storm deck, 1800 to 9000, 0.97 |
| Snow | bright grey | a pale deck, 1800 to 5600, 0.95 |
| Dusk | the sun on the horizon: orange round it, mauve overhead | broken altocumulus lit orange and pink from below, 6500 to 10000, 0.42 |
| Night | moonlit, the stars | a few heaps, 4500 to 7000, 0.18 |
| Pitch Black | black, no stars | a black deck |

The sun stands where the lights have it (`omc_rules::lighting::sun_direction`), so the sky, the shadows and the lens
flare agree; but Dusk's sky has its sun on the horizon (half a degree up, at the lights' bearing: `sky_sun`), so that,
as the game's painted Dusk is, the sky is the sunset's orange and pink, while the lights keep OpenMTM2's 11 degrees and
the land is lit as it is with the painted sky. The sky's colours overhead and at the horizon take the painted sky's
place in the lights and the paint (`SkyTones`), at most white as a painted sky's are.

## How it is drawn

`crates/omc-render/src/real_sky.rs`, `shaders/sky_model.wgsl` (shared), `sky_passes.wgsl`, `sky_dome.wgsl`,
`sky_noise.wgsl`.

- **The air.** Single scattering by the air's molecules (Rayleigh's), its haze (Mie's, Cornette and Shanks' phase)
  and ozone, along the way from an eye 200 m up to the top of the air and toward the sun, with a share added for the
  light scattered more than once. Worked out each frame into a 256 by 128 picture (bearing across, height down, more
  rows near the horizon), which the rest reads. The weather's haze thickens the air, and its exposure sets how bright
  it is drawn, the moon's light at Night being some 400,000 times dimmer than the sun's. The same model on the CPU
  (`omc_rules::sky`) gives the clouds' light and the sky's tones.
- **The sun and the moon.** The disc where the sun is, darker toward its rim; the moon lit on one side (a waxing
  gibbous moon), with darker seas. Behind the clouds, they are hidden as much as the clouds hide them.
- **The stars.** A few cells of a fine grid over each face of a cube, about 5,000 over the whole sky, most faint, a
  pixel across, twinkling near the horizon; shown as the sky darkens.
- **The clouds.** Two noises made once on the graphics card and kept across races (`CloudNoise`, sky_noise.wgsl): a
  128 a side Perlin-Worley noise for the heaps and a broad noise for where they gather, both evened out so that a cut
  at 1 - c leaves a share c of the sky covered; and a 32 a side Worley noise that eats the heaps' edges into wisps and
  billows. The layer curves with the earth. Along each pixel's way through it, the march takes the weather's steps
  (Low 40, Medium 56, High 96), and from each point in a cloud a few steps toward the sun; the light is scattered by
  two lobes (forward and back), in three octaves for the light scattered many times, with the sky's light from above
  and the ground's from below, and a storm's dark underside. Far clouds fade into the sky behind them.
- **At a fraction of the size.** The clouds are marched at a quarter (Low) or half (Medium, High) of the scene's
  width and height, each frame from a point of its own along the way, and gathered over the frames: last frame's
  picture taken to where the clouds now are and held to this frame's neighbours. A cut (the eye moving 300 ft in a
  frame or turning sharply) starts the picture again.
- **In the headset.** The clouds are marched once a frame for both eyes, from between them, through one lens as wide
  as the two eyes' together (xr `both_eyes_fov`) and at the eyes' own sharpness, and each eye finds its ways in that
  picture (sky_dome.wgsl `fs_both`). The clouds are so far off that the eyes' few inches apart do not move them.
  The headset used to draw them from the round picture, a texel to about a degree, and they looked blocky there
  (user 2026-12-13).
- **From the eye.** The clouds' picture is marched and gathered through the eye's turn and lens alone, not where it
  stands: the ways are all it needs. Scene feet run to tens of thousands, and a lens undone in single floats so far
  out turned each way by up to a pixel or two, by a different amount as the eye turned; in the headset the clouds shook
  against the world (user 2026-12-13).
- **With TAA.** The clouds are marched and laid on without TAA's shift of the camera, so TAA (and TAAU) takes the sky
  with them in it from the frame before where each pixel's own place was, and by its way from the eye alone (taa.wgsl
  `before`). Taken, as the world is, from where the shifted sample lies, the clouds' still picture moved with the
  shift, by up to half a pixel from frame to frame, and their edges shimmered.
- **The round picture.** The air with the clouds over it, 512 by 128 (one turn of the horizon across, straight up to
  the horizon down) and its smaller copies, made each frame. The water, the puddles, the waterfalls and Community
  Patch 3's shiny materials mirror it in the painted sky's place; the rear-view mirror and the water's mirrored
  picture draw the dome from it.
- **The lens flare.** One more texel each frame: how much of the sun shows through the clouds, which dims the game's
  flare (sun_flare.rs).
- **The dome.** Drawn where the game's is (renderer.rs `draw_world`), with the game's rings, depth tested and not
  written, veiled by the fog as a volume where Volumetric weather is on.

## What it costs

GPU time per frame (`--bench`, its `sky` phase), Cloudy, 1920 by 1080, an AMD Radeon RX 9070 XT: Low 0.15 ms,
Medium 0.26 ms, High 0.39 ms; the whole frame without it was 0.39 ms. Memory: the noises 8.5 MB once, the air's and
the round pictures about 1 MB, the clouds' three pictures (this frame's and the two gathered) a quarter (Low) or half
(Medium, High) of the scene's width and height each, in half floats.
