# Hardware ray tracing

OpenMetalCrush's own, not in OpenMTM2: OpenMTM2 draws through WebGPU, which has no ray queries. On a desktop graphics
card that traces rays in hardware, four parts of the Enhanced picture can be traced instead of drawn the way OpenMTM2
draws them. Each is off by default, set on its own in Options (Display, Advanced, Ray tracing), and taken from the
next race. On a card that cannot trace, the switches are greyed out and the stored choices kept.

| Setting (settings JSON) | Part | In place of |
|---|---|---|
| Ray-traced sun shadows (`rtShadows`) | the sun's shadow, a ray to the sun from each point drawn | the shadow cascades (render/sun-shadows.js) |
| Ray-traced reflections (`rtReflections`) | Reflective water and Rain puddles reflect what a ray meets | screen-space reflections (they are not drawn while this is on) |
| Ray-traced ambient occlusion (`rtAmbientOcclusion`) | short rays from each point, at half size, through GTAO's blur and apply | GTAO's estimate from the depth buffer |
| Ray-traced lamp shadows (`rtLampShadows`) | the lights on the ground and the trucks' beams are cut by what stands in their light | three.js's spot lights, which cast nothing |

For a run only: `--rt all`, or any of `shadows`, `reflections`, `ao`, `lamps` comma separated (not stored).

## What a card needs

wgpu's ray queries (`EXPERIMENTAL_RAY_QUERY`: Vulkan with `VK_KHR_ray_query`, Direct3D 12 with DXR 1.1), two
acceleration structures and eight storage buffers a shader stage, and room for 65,536 instances
(`omc_render::rt::can_trace`). The headset (VR) never traces. The load's report says what the race's scene holds, for
example `ray tracing: 79 models of 449761 triangles, 2782 instances standing still and room for 2980 moving, art at
256 texels, 67 MB`.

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
  race traces nothing), and group 1 of the ambient occlusion's pass.

## The parts

- **Sun shadows** (view.wgsl `sun_shadow_of`): a ray from just off the face, on the sun's side whichever way its
  normal was made, to the sun, 20,000 ft. Where the temporal anti-aliasing gathers frames, each frame's ray goes to a
  point of the sun's disc (0.008 rad) for a soft edge. A smooth-shaded face turned from the sun is shadowed by its own
  model, which the cascades miss.
- **Reflections** (rt_shade.wgsl `rt_seen`, water.wgsl, ground.wgsl): a ray along the mirrored view, 4,000 ft; the
  surface it meets is lit as world.wgsl lights it, its own sun shadow by a second ray. A rough surface spreads its ray
  from frame to frame. Where nothing is met, the sky and the land map as before.
- **Ambient occlusion** (gtao.wgsl `fs_rtao`): two cosine-weighted rays of 8 ft a pixel at half size, then GTAO's
  bilateral blur and apply.
- **Lamps** (light.wgsl `pools_light`, glow.wgsl `fs_shaft`): a light on the ground reaches a point only along a clear
  ray. The game's own headlight pool stands inside its truck (truck_lights.rs `place_headlight_pools`), so a pool's ray
  leaves out the truck it stands in (renderer.rs `pool_owners`). Every beam, the base look's too, is drawn as "Truck
  lamps"' light in the air, each of its ten steps lit only where a ray back to the lamp is clear: a truck ahead, the
  ground or a wall cuts it. The beams are seen in a slight haze however clear the night: the weather's air
  (`BEAM_AIR`) is at least 0.25 times how dark the weather is.

## Cost

GPU time a frame on a Radeon RX 9070 XT (Mesa RADV), 1280x720, Max preset, frozen frame:

| Scene | Not traced | All four traced |
|---|---|---|
| TPARK, clear | 0.22 ms | 0.27 ms |
| SNAKE, clear | 0.24 ms | 0.29 ms |
| ROCKQRY, dusk (beams) | 0.26 ms | 0.75 ms |
| CRAZY98, night (beams) | 0.28 ms | 0.87 ms |

The beams are most of it: each pixel of a beam traces up to ten rays.

## Known limits

- The track lights' beams in the base look (Community Patch 3) are not traced; with "Truck lamps" they are.
- A truck's own headlight pool is never shadowed by that truck.
- The mirror's beams take the race camera's line of sight for their rays.
- The reflected art has no mipmaps: far off it is a little grainy where the temporal anti-aliasing is off.
