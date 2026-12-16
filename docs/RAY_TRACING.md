# Hardware ray tracing

OpenMetalCrush's own, not in OpenMTM2: OpenMTM2 draws through WebGPU, which has no ray queries. On a desktop graphics
card that traces rays in hardware, four parts of the Enhanced picture can be traced instead of drawn the way OpenMTM2
draws them. Each is off by default, set on its own in Options (Display, Advanced, Ray tracing), and taken from the
next race. On a card that cannot trace, the switches are greyed out and the stored choices kept.

| Setting (settings JSON) | Part | In place of |
|---|---|---|
| Ray-traced sun shadows (`rtShadows`) | the sun's shadow, a ray to the sun from each point drawn | the shadow cascades (render/sun-shadows.js) |
| Ray-traced reflections (`rtReflections`) | Reflective water and Rain puddles reflect what a ray meets | screen-space reflections (they are not drawn while this is on) |
| Ray-traced ambient occlusion (`rtAmbientOcclusion`) | short rays from each point, at half size, kept from frame to frame with TAA, through GTAO's blur | GTAO's estimate from the depth buffer |
| Ray-traced lamp shadows (`rtLampShadows`) | the trucks' lamps are lights, their beams the light the air scatters and what they light their own light, cut by what stands in it; their lenses that light's glass, turned with the truck | the trucks' pools and the stylised beams, which cast nothing, and the lens sprites upright on the screen |

For a run only: `--rt all`, or any of `shadows`, `reflections`, `ao`, `lamps` comma separated (not stored).

A save from OMC 0.8.0 with its Ray-traced vehicle lights (`rtVehicleLights`, hard shadows from the trucks' light pools
on the ray tracing this replaced) and no `rtLampShadows` takes the lamps' shadows from it (`settings::migrate_map`); the
old key is kept as it was. On Direct3D 12 without `dxcompiler.dll` beside the game, Options says to bring it or to pick
Vulkan.

## What a card needs

wgpu's ray queries (`EXPERIMENTAL_RAY_QUERY`: Vulkan with `VK_KHR_ray_query`, Direct3D 12 with DXR 1.1), two
acceleration structures and eight storage buffers a shader stage, and room for 65,536 instances
(`omc_render::rt::can_trace`). The headset (VR) never traces. The load's report says what the race's scene holds, for
example `ray tracing: 79 models of 449761 triangles, 2782 instances standing still and room for 2981 moving, art at
256 texels, 83 MB` (16 MB of it the beams' maps, with ray-traced lamp shadows or not).

## The scene the rays see

`crates/omc-render/src/rt.rs`, `shaders/rt.wgsl`.

- Each model (the ground and its boxes, each placed model, Community Patch 4's casting plants, 4x4 Evolution's trees,
  each truck's body, wheels and axles, the helicopter) is built once as the track loads, from the track's own vertex
  and index buffers. Blended and added parts are left out: they cast nothing and mirror nothing.
- Two top-level structures. What stands still: the ground and the placed models in every copy of the world in reach,
  the plants and trees at the copy nearest the eye; made again only when that changes (a copy comes into reach, a
  chunk moves, a model comes loose, the sun turns by 0.02 rad). What moves: the trucks, the loose wheels, the
  helicopters, the placed models that came loose and the keyframed ones; made every frame.
- A dented body is built again from its own vertices as it is dented; a keyframed model as its pose changes.
- A camera-facing card stands turned to the sun, so its shadow is its whole face, and the cards do not shadow each
  other.
- Cut-out texels let rays through (the alpha test as world.wgsl's). The rays read the art from a copy of their own:
  each layer of the track's texture arrays resampled once, at load, to one square side (256 texels, smaller for a
  track with very many layers) in a storage buffer (`Texels`, `shaders/rt_texels.wgsl`). wgpu does not allow an array
  of textures in a bind group beside a uniform buffer, and the view's group holds the view's uniform.
- The rays' bindings are the view's group 0, bindings 20 to 25, on every device that traces (an empty scene where the
  race traces nothing), and group 1 of the ambient occlusion's pass. Bindings 26 and 27 are the beams' maps and the
  frame's beams (`BEAM_BINDING`).

## The parts

- **Sun shadows** (view.wgsl `sun_shadow_of`): a ray from just off the face, on the sun's side whichever way its
  normal was made, to the sun, 20,000 ft. Where the temporal anti-aliasing gathers frames, each frame's ray goes to a
  point of the sun's disc (0.008 rad) for a soft edge. A smooth-shaded face turned from the sun is shadowed by its own
  model, which the cascades miss.
- **Reflections** (rt_shade.wgsl `rt_seen`, water.wgsl, ground.wgsl): a ray along the mirrored view, 4,000 ft; the
  surface it meets is lit as world.wgsl lights it, its own sun shadow by a second ray. A rough surface spreads its ray
  from frame to frame. Where nothing is met, the sky and the land map as before.
- **Ambient occlusion** (gtao.wgsl `fs_rtao`): cosine-weighted rays of 8 ft a pixel at half size. With TAA
  (`RTAO_KEPT`, post.rs `Chain::rtao_kept`) one ray a frame, averaged with what the frames before found at the same
  point, up to four of them (gtao.wgsl `rtao_kept`): the point is found again by the trucks' motion vectors under TAAU,
  or by the camera's move, and what was kept is dropped where the distance there does not agree, so the ground coming
  out from behind a truck starts afresh. Without TAA, two rays a frame and nothing kept. Then GTAO's bilateral blur
  (post.wgsl `ao_seen`). With TAA, GTAO's estimate too, it is laid on inside TAA's pass (taa.wgsl `TAA_AO`, post.rs
  `Chain::ao_in_taa`) instead of by a pass of its own over the whole picture: on the frame's light once it is gathered,
  and on the bounds the frame before is held to.
- **Lamps** (lamps.wgsl, glow.wgsl `lamp_air`, light.wgsl `pools_light`): each lamp with a beam, the base look's too,
  is a light, as a real lamp is. A spot light whose lamp is its lens, not a point (glow.rs `lamp_shaft`, `lamp_back`):
  the lens is as wide as the drawn cone where it leaves the lamp (its radius at least 0.25 ft), and the light comes
  through it from the point behind it where the cone through the lens comes to its point (some 4 ft behind a
  headlight), so a beam leaves its lamp as wide as the lens. Its light falls off as the square of the distance from
  that point, so it is finite at the lamp, across its beam as a bell that is an eighth of its middle's at the drawn
  cone's edge and ends at 1.3 times that angle, out to twice the cone's length as its pool reached (`POOL_REACH`),
  thinned by the air it crosses. A pair of headlights 0.6 of the cone's length ahead light the ground as their truck's
  pool did (glow.rs `lamp_strength`, the pool's strength by daylight with "Truck lamps"); nearer they light it more,
  farther less. The track lights' beams with "Truck lamps" are lights the same way, as strong as their pools.
  - In the air (glow.wgsl `lamp_air`): a beam is the light the air scatters toward the eye. It is summed along the line
    of sight inside the light's own cone, six points a pixel spread evenly in the angle they make at the point the
    light comes from (equi-angular sampling, Kulla and Fajardo 2012), moved from frame to frame for the temporal
    anti-aliasing to gather, each lit where its beam's map says, out to 1.5 times the cone's length, where the air's
    light is let down to nothing (glow.rs `AIR_REACH`). The air sends most of the light on and some back (two
    Henyey-Greenstein lobes), so a lamp facing the eye glows and a beam seen from behind is fainter. The line of sight
    stops where the scene's depth says something stands, so a beam behind a truck or a wall is not seen through it. The
    air thins the light by 0.012 a foot for each unit of the weather's air (`BEAM_AIR`, at least 0.25 times how dark the
    weather is: a night's 0.006 a foot), and shows four times what that thinning scatters (lamps.wgsl `AIR_GLOW`, as
    engines give each light a volumetric scattering intensity): the haze and dust lit about a race's trucks, without
    dimming the light on the ground as that much air would. Spread over the lens, the light by a lamp shows as a soft
    beam as wide as the lamp, not a bright point.
  - On what it falls on (lamps.wgsl `lamps_light`): the trucks' lamps light each face with their own light, cut where
    their beams' maps say something stands between, in place of the trucks' headlight pools (but the cockpit's own
    truck's, whose lamps are not drawn from inside it). The gantry's light and the track lights' pools stay three.js's
    spot lights, each reaching a point only along a clear ray; the game's own headlight pool stands inside its truck
    (truck_lights.rs `place_headlight_pools`), so a pool's ray leaves out the truck it stands in (renderer.rs
    `pool_owners`).
  - Its lens, with "Truck lamps" (glow.rs `lamp_glare`, `turned_with`; glow.wgsl kinds 6 and 7). OpenMTM2 draws a lens
    as a three.js sprite, upright on the screen, in the lamp's own bitmap and colours several times white
    (truck-object.js `createRichLamps`); over a headlight's traced light its bitmap reads as a flare stuck on. Traced, a
    lamp with a beam shows its lit glass, a disc within the lens its light leaves by, and a glare about it gone by three
    lenses out, in its lamp's colour (a headlight's warm white). The glass fills far more of its quad than the lens's
    bitmap, so it is drawn at about a third of the bitmap's glow, lest the lens's glow wash out the picture about it,
    and up to twice that seen straight down its light, following its light across its beam. The glare is drawn two
    lenses nearer the eye and smaller by as much, so the body before the lamp does not cut it. A lamp without a beam (a
    tail, brake or reversing lamp) keeps its bitmap's shape lit in its lamp's colour, a tail lamp's red rather than the
    art's pink; a kind with no colour of its own keeps its art's. Each still faces the camera but turns with its truck,
    its up the truck's up as seen, so it rolls and tips as the truck does, as MTM2's own lens was a decal on the body
    (MONSTER_EXE_ANALYSIS.md 11b). Without ray-traced lamp shadows, and in the base look, the lenses are OpenMTM2's.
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
