# Realistic water

OpenMetalCrush's own, not in OpenMTM2. OpenMTM2's Reflective water (`docs/VISUALS.md` there, "Water"; ported as
`water.wgsl`) is drawn in one pass that needs no second view of the scene: it mirrors the sky art and a small map of the
land round the water. Realistic water builds on it and spends what that leaves out. It is on by default, so it is the
water of Enhanced graphics wherever Reflective water is on (High, Max and Setup's Enhanced; Low and the game's own
picture, the default, have no Reflective water; user 2026-12-13). Taken from the next race; off, the picture is
OpenMTM2's.

| Setting (settings JSON) | Options (Display, Advanced) | What it does |
|---|---|---|
| `realisticWater` (bool) | Realistic water (needs Reflective water) | the water below in Reflective water's place |

For a run only: `--realistic-water`, which turns Reflective water on too (not stored).

## What it draws

- **The world in the water.** The world is drawn mirrored in the water's plane into a picture of its own, half the
  screen's size, cut at the plane (the pass MTM2's own Water reflections use, `renderer.rs` "water mirror"), and its
  smaller pictures are made from it (`water_half.wgsl`). The banks, the trees, the trucks, the clouds and the sun stand
  whole and upside down in the water. Each wave tilts the way a point's reflection leaves it, so the picture is read
  where that way leads: the reflection breaks up near the eye and is drawn out up and down far off. It is blurred as
  much as the water is rough there: across the reflection by the smaller pictures, up and down by three reads along the
  streak. Where the mirror's picture does not reach (its edges, a lake at a level of its own, the eye under the water)
  the water mirrors as Reflective water does, with the screen's or the rays' reflections where those are on. The mirror
  is drawn only while the eye is above the water's level; a headset draws without it.
- **Reflections that stand where they should.** The way a point's reflection leaves it is followed as far as the
  mirror's own depth says the thing mirrored stands, and short of a bank it meets on the way (six steps over the ground
  map), so the far shore of a lake stands in the water at its foot and not in a patch of sky. The waves turn the way
  less than they tilt it (40 %), so a tree's reflection breaks up without coming apart into sky.
- **The crests.** Looking toward a low sun, the light that went into a wave's sunward face comes out through its thin
  top in the water's colour, so the crests glow green over deep water.
- **Clearer water.** A foot of it takes 30 % of red, 7.5 % of green and 5.5 % of blue (Reflective water's pond water
  takes 42, 11.5 and 8 %), so a truck's depth still shows its bed and the colour deepens from the shore out. Seen low
  over deep water it sends back more of its own light, as a longer path through it does.
- **The waves' light on the bed.** Sunlight is bent at the surface toward each facet's normal, a quarter of the facet's
  slope aside per foot of depth. Each of the 32 pictures of Reflective water's wave field is lit so once a run
  (`omc-rules` `caustics`): every point sends its light down and adds it where it lands, which gathers it into bright
  lines where the waves focus it. The bed (`water_bed.wgsl` `WATER_BED_REAL`) reads it at the two finest sizes the waves
  are laid at, in step with them, from the finest under a little water to the next deeper, where the sun's light came in
  through the surface. It comes in over the first foot, fades out between 7 and 16 ft, and is as strong as the weather
  shows the sun and the wind raises waves; none under ice.
- **Foam that runs in.** Over Reflective water's lace at the shore, bands of foam run in toward the shoreline through
  the shallows and break up.

The waves, the ripples and wakes, the rain's rings, Normal-Water, the glint, the shadows, the ice and the water seen
from below are Reflective water's.

## Cost

The mirror's picture costs a draw of the world at a quarter of the screen's points. In its place the water traces no
reflection rays and reads no screen-space reflections where the mirror reaches, and the land in the water is not worked
out while the mirror is drawn. The mirror is kept cheap:

- **Only what the water can read.** The track's water is cut into 64 x 64 squares (`water.rs` `WetTiles`), each with
  its lowest ground and the box of its wet part. The squares in view that the ground does not wholly hide, with a margin
  for the waves' turn, bound a scissor and a narrower view for the mirror (`Water::mirror_reach`); none in view, and no
  mirror is drawn at all. Water at the ground map's edge, which runs on past it, takes the whole picture.
- **Not while the water is hidden.** The water's own draw is counted (an occlusion query, occlusion.rs `WaterWatch`), and
  after two frames with none of it seen behind the land the mirror is not drawn until some shows. MTM2's own water
  reflections gain by it too. On OOPSTERR (version 6, M5, 2560x1440) it took 1.5 ms off a frame of 14.6.
- **Less of the world in it.** The ground's chunks, the placed models and the vegetation outside that view are not drawn
  (`Ground::chunks_seen`, `Occlusion::seen_by`, vegetation.rs `VegView`), the ground more than 150 ft off is drawn coarse,
  grass only within 150 ft, and nothing casts a shadow in it.

Measured (`--bench 6`, 1600 x 900, RX 9070 XT, RADV, release; graphics Max with TAA, ray-traced shadows, reflections and
ambient occlusion, screen-space reflections; GPU frame span, median, in ms):

| View | Reflective water | Realistic water |
|---|---|---|
| CRAZY98, over its pond | 1.695 | 1.555 |
| ROCKQRY, over the quarry's water | 1.490 | 1.353 |
| SNAKE, the overlook over its lake | 1.605 | 1.638 |
| CRAZY98, 15 s of the race camera | 1.629 | 1.630 |
| SNAKE, 15 s of the race camera | 1.507 | 1.506 |
| ROCKQRY, 15 s of the race camera | 1.324 | 1.324 |

With rays on, the mirror costs less than the reflection rays it replaces, or as much. Without rays the mirror is an
added cost: about 0.1 ms over Reflective water with screen-space reflections or neither (CRAZY98 1.520 to 1.536 and
SNAKE 1.565 to 1.664 with screen-space reflections; 1.415 to 1.513 and 1.522 to 1.637 with neither). Of the mirror's
0.11 to 0.14 ms, about half is the world's points and the rest its triangles and its smaller pictures.

## Code

`crates/omc-render/src/shaders/water_real.wgsl` (the open water), `water_surface.rs` (`SurfaceInputs::realistic`,
`set_mirror`, `mirror_matrix`, `caustic_levels`, `caustic_frame`), `water.rs` (`Bed`, `mirror_level`, `mirror_reach`,
`WetTiles`), `ground.rs` (`chunks_seen`), `renderer.rs` (`MirrorTarget::with_mips`, `make_mips`, the "water mirror"
pass), `crates/omc-rules/src/caustics.rs`, Options' row in `omc_ui::panels::options`.
