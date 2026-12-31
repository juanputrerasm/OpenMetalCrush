# Hardware ray tracing

OpenMetalCrush's own, not in OpenMTM2: OpenMTM2 draws through WebGPU, which has no ray queries. On a desktop graphics
card that traces rays in hardware, four parts of the Enhanced picture can be traced instead of drawn the way OpenMTM2
draws them. Each is off by default, set on its own in Options (Display, Advanced, Ray tracing), and taken from the
next race. On a card that cannot trace, the switches are greyed out and the stored choices kept.

| Setting (settings JSON) | Part | In place of |
|---|---|---|
| Ray-traced sun shadows (`rtShadows`) | the sun's shadow, a ray to the sun from each point seen | the shadow cascades (render/sun-shadows.js) |
| Ray-traced reflections (`rtReflections`) | Reflective water and Rain puddles reflect what a ray meets | screen-space reflections (they are not drawn while this is on) |
| Ray-traced ambient occlusion (`rtAmbientOcclusion`) | short rays from each point, at half size, with independent frame history, through GTAO's blur | GTAO's estimate from the depth buffer |
| Ray-traced lamp shadows (`rtLampShadows`) | rays test which surfaces and parts of a beam receive light, with the same visible lens profile in either mode | unshadowed light pools and stylised beams where individual lamps can be mapped |

"Ray-traced vegetation shadows" (`rtVegetationShadows`, on by default) is no part of its own. Off, a track's Community Patch 4
vegetation and 4x4 Evolution's trees do not stop the rays of the sun's and the lamps' shadows, the ambient occlusion and
the global illumination; the reflections still show them.

For a run only: `--rt all`, or any of `shadows`, `reflections`, `ao`, `lamps` comma separated (not stored).

A save from OMC 0.8.0 with its Ray-traced vehicle lights (`rtVehicleLights`, hard shadows from the trucks' light pools
on the ray tracing this replaced) and no `rtLampShadows` takes the lamps' shadows from it (`settings::migrate_map`); the
old key is kept as it was. On Direct3D 12 without `dxcompiler.dll` beside the game, Options says to bring it or to pick
Vulkan.

## What a card needs

wgpu's ray queries (`EXPERIMENTAL_RAY_QUERY`: Vulkan with `VK_KHR_ray_query`, Direct3D 12 with DXR 1.1), two
acceleration structures and eight storage buffers a shader stage, and room for 65,536 instances
(`omc_render::rt::can_trace`). The headset (VR) never traces. The load's report says what the race's scene holds, for
example `ray tracing: 79 models of 449761 triangles, room for 2782 instances standing still and 2981 moving, art at
256 texels, 83 MB` (16 MB of it the beams' maps, with ray-traced lamp shadows or not).

## The scene the rays see

`crates/omc-render/src/rt.rs`, `shaders/rt.wgsl`.

- Each model (the ground and its boxes, each placed model, Community Patch 4's casting plants, 4x4 Evolution's trees,
  each truck's body, wheels and axles, the helicopter) is built once as the track loads, from the track's own vertex
  and index buffers. Blended and added parts are left out: they cast nothing and mirror nothing.
- Two top-level structures. What stands still: the ground and the placed models in every copy of the world in reach,
  the plants and trees at the copy nearest the eye; made again only when that changes (a copy comes into reach, a
  chunk of trees moves, a model comes loose, the sun turns by 0.02 rad, the eye goes 160 ft on a track with plants). What
  moves: the trucks, the loose wheels, the
  helicopters, the placed models that came loose and the keyframed ones; made every frame.
- Community Patch 4's trees are in it wherever they stand, past where their cards are drawn too: let in by distance, their
  shadows came up a chunk at a time. Its grass is in it to 500 ft (vegetation.rs `GRASS_SHADOW_FT`) and 160 ft more
  (`PLANTS_STEP_FT`), the way the eye goes before it is chosen again, with a mask of its own (`MASK_GRASS`): the sun's rays
  leave it out for more and more of the pixels from 300 to 500 ft from the eye (view.wgsl `sun_blocked`), so its shadows
  thin out before the scene has no more of it. The room for them is the most any place on the track has in reach
  (`plants_room`), not all the track's.
- With "Ray-traced vegetation shadows" off the plants and trees carry a mask of their own (`MASK_UNCAST`), which every ray
  but the reflections' leaves out.
- A dented body is built again from its own vertices as it is dented; a keyframed model as its pose changes.
- A camera-facing card stands turned to the sun, so its shadow is its whole face, and the cards do not shadow each
  other.
- Cut-out texels let rays through (the alpha test as world.wgsl's). The rays read the art from a copy of their own:
  each layer of the track's texture arrays resampled once, at load, to one square side (256 texels, smaller for a
  track with very many layers) in a storage buffer (`Texels`, `shaders/rt_texels.wgsl`). wgpu does not allow an array
  of textures in a bind group beside a uniform buffer, and the view's group holds the view's uniform.
- The rays' bindings are the view's group 0, bindings 20 to 25, on every device that traces (an empty scene where the
  race traces nothing), and group 1 of the ambient occlusion's pass. Bindings 26 and 27 are the beams' maps and the
  frame's beams (`BEAM_BINDING`), 29 the sun's shadow bits (`sun_pass.rs` `BITS_BINDING`).
- On Metal, naga writes each `rayQueryInitialize` as a scope that declares its own `RayDesc desc`, `ray`, `params`
  and others from the shader's ray. A shader's own ray named `desc` was read as itself, uninitialised, so on a Mac no
  ray met anything: no traced shadow, reflection or occlusion (fixed 2026-12-17). rt.wgsl's ray is `along`, and
  shader.rs `no_ray_reads_itself_on_metal` checks every traced variant's Metal source for a local that copies itself.
- On Apple's chips a race with rays is never multisampled: rays traced from an MSAA picture took 200 to 350 ms a frame on
  an M5 (sun shadows alone, 2026-12-30), then the work failed and the picture stayed black. TAA and no anti-aliasing ran
  at full speed. `RenderVisuals::traced` puts SMAA in MSAA's place there. Why MSAA costs so much is not known.

## The parts

- **Sun shadows** (view.wgsl `sun_blocked`): a ray from just off the face, on the sun's side whichever way its
  normal was made, to the sun, 20,000 ft. Where the temporal anti-aliasing gathers frames, each frame's ray goes to a
  point of the sun's disc (0.008 rad) for a soft edge. Each 64-frame cycle samples 32 opposite pairs, with
  separate per-pixel rotations for squared radius and angle. Without temporal accumulation the ray stays centred. A smooth-shaded face turned from the sun is shadowed by its own
  model, which the cascades miss.
  The rays are traced in a pass of their own (`sun_pass.rs`, `shaders/sun_pass.wgsl`), before each picture that shows the
  world: the race's, the rear-view mirror's and the water mirror's.
  1. What is solid is drawn once with no light (`SUN_PRE`), into how far each pixel's surface is, which way the ray lifts
     off it and whether its shadow is read at all. A face turned from the sun asks for no ray, unless a normal map may turn
     it back (`SUN_PRE_ALL`: Community Patch 3's and PBR materials).
  2. A compute pass traces one ray a pixel and keeps the answer as a bit.
  3. The world's shaders read the bit (`SUN_SEEN`, view.wgsl `sun_shadow_at`).

  The distance is written by the first step itself, not read back from its depth picture: that one was feet off at the
  far side of a town, and far walls shadowed themselves. The side of the face the ray starts on is chosen there too.
  These still trace a ray for every point drawn: what is seen through (blended and additive parts, the water), the ruts,
  4x4 Evolution's grass and birds, an extension's meshes, and everything in a race with MSAA, where a pixel's samples
  lie on several surfaces. `OMC_SUN_PASS=0` (dev check, not stored) has everything trace so, to compare.
- **Reflections** (rt_shade.wgsl `rt_seen`, water.wgsl, ground.wgsl): a ray along the mirrored view, 4,000 ft; the
  surface it meets is lit as world.wgsl lights it, its own sun shadow by a second ray. A rough surface spreads its ray
  from frame to frame. Where nothing is met, the sky and the land map as before.
- **Ambient occlusion** (gtao.wgsl `fs_rtao`) traces two cosine-weighted rays up to 12 ft per half-resolution
  pixel. The pass uses an independent 32-frame sequence with every AA mode. It reprojects history using camera
  matrices and available object velocities. Each of the four neighboring samples must pass depth and normal
  checks. History weight falls with movement and resets on camera cuts and target recreation. The result feeds
  GTAO's bilateral filter (post.wgsl `ao_seen`). The TAA pass applies it when enabled. Otherwise a separate
  full-resolution pass applies it.
- **Lamps** (lamps.wgsl, glow.wgsl `lamp_air`, light.wgsl `pools_light`): each lamp with a beam, the base look's too,
  is a light, as a real lamp is. A spot light whose lamp is its lens, not a point (glow.rs `lamp_shaft`, `lamp_back`):
  the lens is as wide as the drawn cone where it leaves the lamp (its radius at least 0.25 ft), and the light comes
  through it from the point behind it where the cone through the lens comes to its point (some 4 ft behind a
  headlight), so a beam leaves its lamp as wide as the lens. Its light falls off from that point, so it is finite at
  the lamp: in the air as the square of the distance, on what it falls on as the distance (its pool did not fall off
  at all, and as the square the road went dark a cone's length out). Across its beam it is a bell that is an eighth of
  its middle's at twice the drawn cone's angle and ends at 2.6 times it (glow.rs `LAMP_OUTER`: a headlight's spot some
  20 degrees across, between its drawn cone's 8 and its pool's 49 and more), out to four times the cone's length as its
  pool reached (`POOL_REACH`), thinned by the air it crosses. A pair of headlights a cone's length ahead light the
  ground as their truck's pool did (glow.rs `LAMP_AT`, `lamp_strength`, the pool's strength by daylight with "Truck
  lamps"); nearer they light it more, farther less. On a model (a truck, a sign, a tree) the light levels off softly
  at a tenth of what a face turned square to the beam takes there (lamps.wgsl `LAMP_KNEE`), times two thirds and
  Options' "Night glow" (Ray tracing page; light_rig.rs `model_glow`, view.wgsl `pools.z`): the ground takes a beam at a slant, but a
  tailgate or a sign turned to the lamps took five times the road's light and more, and at Dusk and Night yellow
  paint glowed as if lit from within. The pools' light on a model takes the same share, and at Dusk, Night and Pitch
  Black so does the lens's glow (`glow_cut`). "Night glow" runs from 0 to 150% (100% OMC's own, 150% as it was
  before). The track lights' beams with "Truck lamps" are lights the same way, as strong as their pools.
  - In the air (glow.wgsl `lamp_air`): a beam is the light the air scatters toward the eye. It is summed along the line
    of sight inside the light's own cone, six points a pixel spread evenly in the angle they make at the point the
    light comes from (equi-angular sampling, Kulla and Fajardo 2012), moved from frame to frame for the temporal
    anti-aliasing to gather, each lit where its beam's map says, out to 1.5 times the cone's length, where the air's
    light is let down to nothing (glow.rs `AIR_REACH`). The air sends most of the light on and some back (two
    Henyey-Greenstein lobes), so a lamp facing the eye glows and a beam seen from behind is fainter. The line of sight
    stops where the scene's depth says something stands, so a beam behind a truck or a wall is not seen through it. The
    air thins the light by 0.012 a foot for each unit of the weather's air (truck_lights.rs `TRACED_BEAM_AIR`, at least
    0.04 times how dark the weather is: the fogs, Rain and Snow as the drawn beam's `BEAM_AIR`, Dusk, Night and Pitch
    Black a clear day's 0.04, where the drawn beam's 0.4 to 0.55 lit a clear evening's air white and even 0.1 to 0.15
    looked like fog), and shows half
    what that thinning scatters (lamps.wgsl `AIR_GLOW`, as engines give each light a volumetric scattering intensity):
    the haze and dust lit about a race's trucks, without dimming the light on the ground as that much air would. Spread over the lens, the light by a lamp shows as a soft
    beam as wide as the lamp, not a bright point.
    The weather's fog over a beam is taken at its frustum's vertices (glow.wgsl `ShaftOut.seen`), not marched again for
    each of its pixels: Foggy's fog has billows and no picture of the ways, so each pixel marched it whole, and the
    beams' frusta cover much of the picture (Foggy went from 72 to 87 fps at max graphics on an M5, TPARK, 8 trucks). A
    pixel whose line takes no light is not drawn, and a beam wholly past where its light in the air is seen (the
    weather's fog end, or where the air has thinned it to a twentieth; renderer.rs `shaft_seen_ft`) is left out.
  - On what it falls on (lamps.wgsl `lamps_light_of`): the trucks' lamps light each face with their own light, cut where
    their beams' maps say something stands between, in place of the trucks' headlight pools, the PBR materials'
    faces too. The truck the cockpit view sits in lights the way with its lamps' light as well, so the cockpit and the
    outside views see one light; its light in the air is not drawn, which from just behind its lamps was a white blot.
    A camera-facing card (a tree) is lit wherever a beam reaches, its maps unread, and the pools' rays leave the cards
    out: in the scene the rays see each card stands turned to the sun, and its own crossed it down its middle, half
    the tree dark (the ambient occlusion's and the global illumination's rays leave the cards out for the same reason). The gantry's light and the track lights' pools stay three.js's
    spot lights, each reaching a point only along a clear ray; the game's own headlight pool stands inside its truck
    (truck_lights.rs `place_headlight_pools`), so a pool's ray leaves out the truck it stands in (renderer.rs
    `pool_owners`).
  - **Lamp glow** (`glow.rs` `append_vehicle_lens`, `glow.wgsl`). Ray-traced shadows affect the beam and
    the surfaces it lights. The visible lamp uses the same profile with shadows on or off. Dedicated lens art
    supplies the shape. With "Truck lamps" enabled, lamps with a defined colour tint the art and the rest keep
    the bitmap's colours. Generic flares use a soft round glow.
    Each view evaluates the rotating beacon's flash against the same reflector direction and horizontal falloff
    used to light surfaces. The renderer sets the brightness of the flash and projected light separately.
- **Beams' maps** (rt_beams.wgsl, rt.rs `trace_beams`): instead of a ray back to the lamp from each point its light
  reaches, a compute pass traces each beam's map once a frame, from its lens: 256 by 256 ways from the point its light
  comes from, spread evenly over its light's cone, each ray leaving the lens where its way crosses it and keeping how
  far the light gets along it before something stops it (the map's corners, outside the round cone, are not traced). A
  point of the air is lit where it is nearer than what stops the way nearest its own (lamps.wgsl `lamp_seen_near`); a
  face is blended over the four nearest ways, its own distance let by as far as a way spans across it at its slant, so
  it does not shadow itself (`lamp_seen`). Up to 64 beams a frame are mapped (`BEAM_MAX`), the trucks' first; any past
  them trace their own rays for their light in the air, as the headset's beams do, and light nothing. The map does not
  depend on the eye, so the mirror's beams read the same maps.

## Cost

GPU time a frame on a Radeon RX 9070 XT (Mesa RADV), 1280x720, Max preset, frozen frame, from the scenes made again
(`build`) to the HUD:

| Scene | Not traced | All four traced | Of it, the scenes made again |
|---|---|---|---|
| TPARK, clear | 0.22 ms | 0.37 ms | 0.09 ms |
| SNAKE, clear | 0.25 ms | 0.39 ms | 0.09 ms |
| ROCKQRY, dusk (beams) | 0.25 ms | 0.66 ms | 0.09 ms |
| CRAZY98, night (beams) | 0.28 ms | 0.92 ms | 0.27 ms |

The moving scene is made again whole each frame (wgpu has no refit), and CRAZY98's keyframed models are built again as
their poses change. The beams' maps (`rays`) take about 0.2 ms at night whatever the picture's size; the beams' light
in the air reading them, about 0.06 ms at this size, 0.65 to 1 ms at 3840x2160; the lamps' light on the world,
about 0.1 ms there. `--bench` gives each phase's time (`omc_render::timing::PASSES`).

At 3840x2160 with every Enhanced part on (TAA with TAAU, GTAO, screen-space reflections, all four traced), an autopilot
race, frames a second:

| Scene | Mean | 1% low |
|---|---|---|
| TPARK, clear | 519 | 456 |
| SNAKE, clear | 488 | 453 |
| ROCKQRY, dusk (beams) | 324 | 243 |
| CRAZY98, night (beams) | 296 | 235 |
| BAJA, rain | 473 | 377 |
| ALASKA, snow | 430 | 379 |
| AZTEC, fog | 511 | 436 |
| AUSSIE, dust | 482 | 422 |

On Apple's M5, 2560x1440, OOPSTERR with every Enhanced part on, frozen frame (2026-12-30): 12.7 ms with nothing traced, 17.3 ms with the
sun's shadows traced, 29.1 ms with all four and global illumination, 27.6 ms with "Ray-traced vegetation shadows" off as
well. Before the sun's rays had a pass of their own the same frames took 33.8 and 39.1 ms: the cost was in asking for a
ray at every point drawn in the world's own shaders, more than in what the ray meets. The pass gains on plain tracks
too (sun shadows alone, before and after: TPARK 17.3 and 15.1 ms, SUMMIT1 15.3 and 12.2). It keeps 4 MB of bits and 8
bytes a pixel of each picture (29 MB at this size), and its shaders add about a second to a load with nothing in the
driver's cache (10.2 to 11.4 s there), 0.15 s to the next ones. Tried on 2026-12-30 and left out:

- One sun ray at each corner of a plant's faces, the light spread between them: 12 to 19% slower.
- One sun ray for each two by two points on everything: 13 to 19% faster, but the shadows' edges were toothed and grainy.
  On the plants alone it gained nothing that could be measured.

- Drawing the world over the sun pass's own depth instead of a fresh one: 2% faster at most, within the noise, and
  0.8% of the pixels changed.

## Known limits

- The track lights' beams in the base look (Community Patch 3) are not traced; with "Truck lamps" they are, as lights
  in the air, while their pools stay the game's.
- With more than 64 trucks' beams in a frame the trucks' pools come back in place of their lamps' light on the world,
  and a truck's own pool is never shadowed by that truck.
- The mirror's beams are worked out along the race camera's lines of sight, as their frusta are aimed at its eye, and do
  not stop at what stands in the mirror's view.
- A beam's map is 256 ways across, some 0.07 ft apart 50 ft down a headlight's light: the shadow of a thin thing far
  down a beam is a little soft.
- The reflected art has no mipmaps: far off it is a little grainy where the temporal anti-aliasing is off.

## Optional RTGI V2

Under Display → Ray tracing → Global illumination, choose a V2 preset and start a new race.
The original desktop implementation stays available. Existing configurations keep their previous
Off or Original setting. The desktop quality field `rtGiQuality` defaults to 0 (Original) and
values 1 through 4 select Low, Medium, High and Ultra when `rtGi` is enabled.

V2 addresses visible flicker in indirect light on terrain and inside trucks. It traces one
diffuse bounce with one to four primary rays per sample. High and Ultra also increase sampling
density at large resolutions. A surface guide stores depth and world normals for spatial filtering,
temporal rejection and reconstruction. The filter uses camera reprojection and object velocities
even with temporal upscaling off. The final pass applies a fixed 2x gain to indirect diffuse only.
Direct lighting and reflections use their existing paths.

To compare, start Crazy '98 in daylight, watch the road at rest, then drive under the gantry
and switch between cockpit and exterior views. Keep picture size and AA fixed between runs.
Look for shimmer, light bleeding at the dashboard edges, and trailing behind moving trucks.
Ultra can cost substantially more GPU time than Low.
