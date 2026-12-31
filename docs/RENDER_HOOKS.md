# Render hooks for Phase 5

Where the parts of OpenMTM2's `docs/VISUALS.md` plug into OpenMetalCrush's renderer (`crates/omc-render`). Wave A
built the switches, Natural light, Glossy paint, the lens and the anti-aliasing; the ground, the water, the weather,
the particles and the lamps plug in here. Line numbers are as Wave A left them.

## The rules every part keeps

- **Its switch off draws today's picture.** A part's code is in a shader only while its switch is on: add a define in
  `visuals.rs` `RenderVisuals::defines` (visuals.rs:51) and wrap the part's lines in `#ifdef`. Off, the shader must
  compile to what it was. Check it with a hidden shot (`--graphics off --aa off --shot x.bmp`) against one taken
  before the change: the only differences allowed are the run to run ones (about a thousand bytes at 1280 x 720 on
  TPARK, the HUD and the trucks' last tick).
- **Read the switch from `RenderVisuals`.** `Renderer::load_track` gets it (renderer.rs:894); `visuals.on` holds every
  part's switch (`water`, `weather`, `puddles`, `snow`, `detail`, `particles`, `lamps`, `replay`, `smoothing`),
  `visuals.weather_level` the Volumetric weather slider. A change takes effect from the next race.
- **Every pipeline is built while the track loads.** The world's pipelines for a race are one `WorldSet`
  (renderer.rs `SetKey`, line 400), built on a thread by `Renderer::prepare_visuals` (renderer.rs:758) while the menus
  build the track, and adopted by `load_track`. A part's own pipelines belong there too: build them in
  `prepare_visuals`'s thread (or in `load_track` when they need the scene), never on the first frame.
- **Pipelines are compiled on many threads.** The driver compiles a pipeline's shaders as it is made (Metal's
  `newLibraryWithSource`, Direct3D's and Vulkan's pipeline compiles): that, not naga_oil's composing, is the load's
  cost on a cold driver cache. A part with several pipelines builds them with `shader::parallel` (each on a thread of
  its own, results in order), or `shader::parallel_shared` where several share a module and entry points (one of each
  source first, so the driver finds the rest in its cache). The weather's and the water's parts (atmosphere,
  precipitation, flare, water, truck reflections) are built together by `renderer.rs` `build_parts` on a thread while
  `load_track` uploads the track; the world's, the ground's and the lens's are `prepare_visuals`' threads, which
  `load_track` starts itself where the menus did not (the `--track` path). There the window's renderer is made with
  the first race's switches (`RenderOptions::first`) and builds that race's world set in place of the game's own
  picture's. Build only what the race can draw: the ground's faded pipelines only with the volume and the backdrops
  drawn (`GroundKey::fade`, `RenderVisuals::backdrops`), the rain's and snow's fields at the start only in rain or snow
  (`RenderVisuals::weather`), else on a thread as a weather first needs them (precipitation.rs `FieldRecipe`).
  Dev checks (not stored): `OMC_SHADER_SALT=<word>` renames the shared modules so every shader is new to the driver's
  cache (a cold load), `OMC_PIPE_TRACE=1` prints each group's build time.
- **A solid part's three shaders.** With the ray-traced sun and no MSAA (`SUN_PASS` in the set's defines, `sun_pass.rs`
  `marked`) a solid part is drawn twice: first by a pipeline with `SUN_PRE` (`PrePipeline`), which returns where the sun's
  ray starts and nothing else, then by its lit one with `SUN_SEEN`, which reads the ray's answer. Its blended pipelines
  keep `RT_SHADOWS` alone and trace their own. A new solid part in the world's pass needs both, or it traces its own rays
  (a define that moves its vertices or cuts its texels out goes into `pre_defines`). A lit shader reads the shadow through
  `omc::view::sun_shadow_at(in.clip.xy, world, n, depth, card)`, never through the bits themselves.
- **A weather change.** A race whose pipelines have no `POOLS` (begun in a light weather without Truck lamps) builds
  the ones with them on a thread once GOLD mode is on (`Renderer::prepare_weather_change`, app.rs), and takes them
  when a weather that lights the lamps comes (`Renderer::light_weather`, from app.rs `set_weather`; built then where
  they were not ahead): the world set is swapped, the scenery's bundles recorded again (renderer.rs `Scenery`), the
  ground's pipelines replaced (`Ground::set_pipelines`). The harness changes the weather halfway through the settling
  with `OMC_SHOT_WEATHER=<n>` (with `--bench`) and prints the change's time. A Random weather is picked before the
  menus prepare the race (screens.rs `start_loading`), so its pipelines are the race's.
- **Nothing stored twice, no precomputation at load beyond OpenMTM2's.** What the level gives once (the sky's tones,
  the ground's colour) is read where OpenMTM2 reads it: `light_rig::LightScene::new` (light_rig.rs:17) is the example.
- **Measure.** Each frame's GPU time is split into phases (`timing.rs` `PASSES`, timing.rs:21): shadows, mirror,
  sun (the ray-traced sun's pass), world, lamps, post, hud. A pass of a new phase gets `timer.begin(phase)` as its `timestamp_writes` (the first pass of
  a phase stamps it); add a phase to `PASSES` when a part is a pass of its own. `--bench N` reports each phase.
- Comments name the OpenMTM2 file they port; no em dashes.

## The world's shaders

- **The view uniform.** `view.wgsl` `View` (fields end at line 40) and renderer.rs `ViewUniform` (ends at line 245)
  are one struct: add a part's fields after `gloss_sun`, in both, in the same order (vec4s).
- **The light.** `light.wgsl` (module `omc::light`) is the light every lit material takes: `sun_light()` (line 12),
  `ambient_light(n)` (line 22, the hemisphere light with Natural light), `lambert(c, n, shadow)` (line 32) and
  `tone(rgb)` (line 45, the curve where the materials go to the screen themselves). A surface that shades itself (the
  ground's detail and weather, the water) calls these, then `tone`, then its fog, as `world.wgsl` does (lines 141 to
  153). The sun's direction is `view.sun.xyz` (with Natural light the weather's, Dusk's 11 degrees included), its
  shadow `omc::view::sun_shadow`.
- **The fog.** `view.wgsl` `fog_mix` (line 49) is the game's linear fog, the Off path. With Volumetric weather the
  world's shaders take the define `VOLUMETRIC` (visuals.rs) and call `omc::fog::fog_volume(rgb, world, depth,
  frag)` (fog.wgsl) where they would call `fog_mix`: the volume where the weather has one, `fog_mix` where it has none
  (Dusk, Night, Pitch Black, under the water). A surface that shades itself (the ground, the water) does the same,
  under `#ifdef VOLUMETRIC` with `#import omc::fog::fog_volume`, `frag` its `@builtin(position)`'s xy. What adds its
  light to the picture (a lamp, a spark, a sprite) is dimmed instead: `omc::fog::fog_dims(world, depth, frag)` is
  the share of its light it keeps (glow.wgsl). The fog's state, noises and floor are the view group's bindings 8 to
  14 (atmosphere.rs `layout_entries`); a part that adds bindings to the view group takes 16 and up.
- **The backdrop dissolve.** With the volume and a drawn backdrop, the far fade does not take the world to the fog's
  colour but makes it see-through (`mtmFogDissolve`): an opaque pipeline that wants it is drawn blended (source alpha,
  one less source alpha; alpha kept) and writes `1 - omc::fog::fog_dissolve(world)` as its alpha (world.wgsl
  `FADE_SOLID`, renderer.rs `fade_pipelines`; the ground's chunks and boxes the same way, ground.wgsl `FADE_SOLID`,
  `GroundPipelines::fading`, a chunk by itself); one that does not is not faded at its far edge.
- **The classic ground's shade.** Vertex flag bit 26 (`Material::weather_shade`) marks the classic look's unlit ground
  and boxes; a shader that draws them multiplies their colour by `view.light.w`, the weather's light with lightning's
  (world.wgsl, ground.wgsl). Under `POOLS`, where `view.pools.y` is 1 (the weathers that light the lamps), they are lit
  instead, Lambert with their baked shade (weather-scene.js `set`'s lit twin).
- **The lights on the ground.** The headlights' pools and the start gantry's light are spot lights in the view uniform
  (`pool_at`, `pool_way`, `pool_cone`, `pool_colour`, `pools`; renderer.rs `PoolLight`, `RaceDraw::pools`).
  `omc::light::pools_light(world, n)` (light.wgsl, define `POOLS`) is their irradiance; a lit surface adds
  `albedo * pools_light(world, n) / PI` beside `lambert` (world.wgsl, ground.wgsl). `POOLS` is compiled in only with
  Truck lamps or in a race begun in a weather that lights the lamps (`RenderVisuals::pools`, `in_weather`), and the
  loop runs over `view.pools.x` lights, 0 while none is lit (`placeHeadlightPools`: shown together, hidden together).
  A surface that shades itself and is lit (the water) can take them the same way. Sixteen slots (`POOL_LIGHTS`): the
  trucks' four, the sparks' light, the gantry's, Community Patch 3's eight nearest track lights. The sparks' light in the
  dark (tire-effects.js `sparkLight`, a `PointLight`) is a spot opened all round (`RaceEffects::spark_light`, added to
  the race's and the replay's pools by the app), made only with Rich particles in a race begun in a lamps' weather.
- **A new module.** Add it to `shader.rs` `MODULES` (shader.rs:11) after the modules it imports, and its variants to
  the composing test in shader.rs (`the_shaders_compose`), which validates every variant without a GPU.
- **Glossy paint** is compiled into the pipelines that draw once (the trucks); the scenery's (`WORLD_COPIES`) leave
  it out. A part that only some meshes need can do the same (renderer.rs `build_world_set_with`).

## The ground

- The ground and the ground boxes are drawn by `ground.rs` (ground.wgsl) at every preset, after the trucks and before
  the sky (`draw_world`: OpenMTM2's `GROUND_ORDER`), in each copy of the world drawn, the copy being the instance
  (`view.copies[instance]`). `load_track` leaves `terrain[ground]` and the boxes out of the static bundles when the
  ground's pipelines are built; if they cannot be, the world's pipelines draw them as before.
- Its pipelines (`GroundKey`: the set's format, samples and defines, and the Ground detail, Rain puddles and Snow
  cover switches) are built on a thread by `prepare_visuals` (`ground::prepare`), kept for the next race
  (`ground_spare`).
- The tiles are read from a stack, a layer a slot (`ground::stack_layers`, from `TrackScene::ground_art` with
  `TrackScene::ground_tiles`); the atlas is then not uploaded (a white texel stands in its array). A level whose tiles
  cannot be stacked reads its atlas without its smaller copies, clamped.
- The drawn ground (Smooth terrain, snow with depth) is `TrackScene::ground_levels`: the fine level's own mesh, the
  coarse level being `terrain[ground]` itself, both chunk by chunk (`ChunkRuns`). The coarse mesh is what casts the
  sun's shadow into the kept copies.
- The ground in the weather reads `TrackScene::ground_weather` (puddle and shelter maps, the race's weather at the
  start, the ground's colour), and the settled snow's depth from the ground's vertex colours' alpha (the boxes: their
  share of the snow). Its clocks are `ground::GroundClock` (ground-surface.js `set`, `update`), which the app may run
  too for what follows the snow's surface.
- The maps over the ground are built by omc-assets `track.rs` into `RenderData::ground_maps` (omc-rules `ground_maps`,
  `snow_cover`): `ground` (the weather's and the water's ground map, `weather_art::ground_map`), `cover`, `puddles`,
  `snow`.
- The tiles' stacks: a track with HD ground art brings its own (`GroundTiles::stacks`, omc-assets
  `build_tile_stacks`, moved into the scene by `track_scene::move_tile_stacks`, never copied), up to four, each read
  through the place table (ground.wgsl `tile_read`, bindings 13 to 16).
- The noises the scenery shares (`ground::SharedNoise`: `cloud_noise`, `detail_noise`) are made once a run and kept on
  the renderer (`Renderer::shared_noise`). The ground reads them; atmosphere.rs and water_surface.rs still upload
  their own cloud noise, and should take the shared one (`self.shared_noise`, made on first ask) once their parts
  settle: then the cloud noise is on the card once.
- The shade under the trucks (contact-shade.js) is `RaceDraw::contact` (`ground::contact_patch` from each truck's
  hubs, tire radius and drawn pose over the drawn ground, the app's `surface_at`), drawn by `Ground::draw_contact`
  after what is seen through, with Natural light (the race and the replay).
- The puddles read the water's ripple field (`GFX_RIPPLES`): `GroundKey::ripples` (Rain puddles) compiles
  `GROUND_RIPPLES` into the ground, which reads the field through the ground's group 2 (water.rs `Bed`, water_bed.wgsl
  `ripples_at`, `ripple_slope`): the waves lift a puddle's water, its silt and froth darken it, the wakes tip its face.
  The field holds the puddles (`puddleStir`, the puddle map's depth) and runs for them alone where the level has no
  water.

## The water and the weather

- What paint and water mirror is in the view uniform (`gloss_zenith`, `gloss_horizon`, `gloss_ground`, read from the
  sky art by `LightScene`); the water can read them rather than store its own.
- Lightning: the app sets `Light::flash` each frame (omc-rules `lightning`, app.rs `frame`), and the white lights by
  `lightning::weather_light`; with Natural light the rig lifts every light by it and fades the shadows
  (`light_rig::frame_light`), and with the volume the fog is lit by it (atmosphere.rs `frame`).
- The weather (atmosphere.rs, precipitation.rs, sun_flare.rs) is `Track::weather`: `Atmosphere::frame` sets the fog's
  uniform once a frame and `dispatch` works out the fog along every way before the world's pass (phase `weather`);
  the rain and snow are drawn at the end of `draw_world`, the sun's disc after the sky dome and the flare's layers
  over the finished frame. What the app hands it is `TrackScene::weather` (`WeatherScene`): the fog's floor, the game's
  sprites, the flare's art, `ground_map`, the drawn ground's heights when the water or the fields need them
  (ground-textures.js `createGroundTexture`), and `cover`, the coarse 32 ft cover map where rain and snow stop under
  bridges, tunnels and large models (`buildCoverMap`), both taken from the build's `RenderData::ground_maps`
  (weather_art.rs). Its texture (`precipitation.rs`, Rg16Float, heights against the water's level, with the cover
  packed into green when both exist, or the cover alone in red when there is no ground map) is the one OpenMTM2's
  water reads too: the water can be handed it rather than make its own.
- The sky is kept in every weather (track_scene.rs `adapt`): `draw_world` hides it where the weather shows fog alone
  and the volume is off (weather-scene.js `skyShown`).
- Under water: the final pass reads `post.texel.w` (post.wgsl) as how far under the water the eye is; the water sets
  it through `Post::under` each frame (renderer.rs, after `Water::prepare`) and lens.wgsl `fs_final` applies
  `UNDERWATER`'s tint and corners.

## The water

- The water is `Track::water` (water.rs `Water`), made in `load_track` from `TrackScene::water` (`WaterScene`: the
  level, the game's `RIPPL` frames, ice, spray and ring art, the lakes' sheets and shores and their tile map, the land's
  tones, Normal-Water, Community Patch 4's falls) with its own pipelines for the race's picture (its format, samples
  and defines). Off it is the game's look (water_game.wgsl, with MTM2's water mirror where Options asks); with
  "Reflective water" it is water_surface.rs (water.wgsl, water_ice.wgsl, both importing `omc::water_common`), with the
  ripples' field (water_ripples.rs, compute) and the land in the water (water_land.rs), the motes and shafts under it
  (underwater.rs); the base look's spray and rings (water_sprites.rs) while Rich particles is off; the falls
  (water_falls.rs) in both looks.
- Each frame: `Water::frame` early in `render` (the clocks, the bob or CP4's tide, the eye's water, the fog under it,
  `under_fog`, and the sky hidden in `draw_world`); MTM2's water mirror's camera (`mirror_level`, `mirror_matrix`, the
  pass after the rear-view mirror's, the target `Renderer::water_mirror`); `Water::light` once the frame's light is
  known, then `Water::prepare`, which submits the ripples' steps and the land's pass ahead of the frame's encoder
  (phase `water`, first in `timing::PASSES`); `Water::draw` in `draw_world` after the sky and before the blended
  scenery (the falls after the water), `Water::draw_after` after the blended scenery and the trucks' glass (motes,
  shafts, spray, rings).
- What the app hands it besides the scene: `RaceDraw::water` (`WaterInput`: the drawn ground's height (race.js
  `ground`), CP4's tide, the pause, each truck's wheel spins, tire radius, wheels on the ground and whether it is in the
  water, from the simulation's sound state and seats).
- The base look's spray and rings are drawn in the classic effects' pass on the lamps' picture without the sRGB
  encoding (`Water::draw_sprites`), added in gamma space as three.js adds them.
- A waterfall's loop is a sound object with `fall: Some((volume, hearing))` (omc-assets `falls::fall_sound_objects`,
  omc-audio `Emitter::fall`), heard within 1000 ft.
- Dev checks (not stored): `--water-reflections`, `--truck-reflections`, `--normal-water`, `--puddles`.
- The live level, bob and all, is `Water::level_now`: precipitation.rs stops the rain and snow there (`set_floor`).
- The ground map: the water reads the weather's texture (precipitation.rs `ground_view`, Rg16Float, heights in red,
  cover in green when any) where a ground map was made, and makes its own R16Float copy only otherwise: one on the
  card either way. The cloud noise is `Renderer::shared_noise`'s.
- The ground's group 2 (water.rs `Bed`, `bed_layout`) is the ground's under "Reflective water" (`WATER_BED`: the bed,
  water-surface.js `dressBed`) and "Rain puddles" (`GROUND_RIPPLES`).
- A weather change in a race (`Renderer::set_sky`) hands the water the new sky (`Water::set_sky`).
- MTM2's truck reflections are `Track::truck_reflection` (truck_reflection.rs), drawn in `draw_world` after the trucks'
  glass, from `TrackScene::truck_env` (CLOUDENV in the race's weather), not in the water's mirror.
- Ice marks: water_surface.rs keeps game/ice.js `createIceMarks` (omc-rules `ice::IceMarks`) and uploads its two
  lists to group 1 bindings 14 and 15 (Rgba32Float), read by water_ice.wgsl `ice_marks_at`. The app hands the frame's
  strikes and drags to `Renderer::mark_ice` from `RaceEffects::ice_strikes` / `ice_drags` (race and replay).

## Community Patch 4's fog volumes, vegetation and the falls' rest

- **Fog volumes** are `Track::fog_volumes` (fog_volumes.rs, fog_volumes.wgsl), made in `load_track` from
  `TrackScene::fog_volumes` (omc-assets builds `RenderData::fog_volumes`: omc-rules `fog_volumes_of`, `with_fall_mists`,
  `with_fog_ground`). `FogVolumes::frame` picks the nearest 16 each frame (after `Water::frame`); they are drawn in
  `draw_world` after the drag strip's lines and before the rain and snow, on the static group. Group 1 is theirs: the
  volume's uniform (dynamic offset), the wisps' 64 cubed R8 noise, the ground maps' atlas. With `VOLUMETRIC` the
  volume's colour goes through `fog_volume`, else `fog_mix`.
- **Vegetation** is `Track::vegetation` (vegetation.rs). `TrackScene::vegetation` holds a layer per species' model and
  card and each species' places; `load_track` adds the layers' meshes to the track's geometry and their instances to
  the track's instance buffer after the placed objects (`chunk_layers`: `info.y` the chunk, `info.w` the band), so the
  world's copies' stride counts them but no bundle draws them. Its pipelines compile world.wgsl with `VEG_FADE` (no
  `WORLD_COPIES`, no `GLOSS`) over a third group: the bands (as drawn, then as cast) and each chunk's shift (storage).
  `Vegetation::frame` writes a chunk's shift only when it changes; the draw is after the ground and before the sky. A
  picture hands `Vegetation::draw` its own view (`VegView`) and gets the chunks in it, 256 ft a side (cards 1,024),
  neighbours in one draw. A new picture of the world needs a `VegView` of its own camera.
  A fade is a dither: `veg_fade` is below 0 for what fades in with distance, which takes the pixels what fades out
  leaves, and the noise moves by the frame where TAA or TAAU gathers frames (`view.rt.x`), nowhere else. A chunk's shift
  holds the middle of its square in z and w, and the last entry half the world in w (0 where the world does not wrap):
  a chunk fades over `VEG_WRAP_FADE_FT` before it goes to the world's other side. The forest's shifts have no such entry.
  Its casters (a layer's `casts`: the species' cast shadow flag for its model, far shadow for its card) are drawn into
  each cascade's kept copy after what else it keeps (`Vegetation::draw_shadow`, shadow.wgsl `VEG_SHADOW`, group 2 the same
  bands and shifts, the eye after the chunks' shifts): only the chunks the light's view meets whose shadow can fall in
  the cascade's band (`CastView`), grass to 500 ft. They cast as far past their band as the eye may go before the copy
  is drawn again (`Fit::margin`, the caster uniform's `mode.w`), with the same dither over the map's texels, so only a caster that goes to another copy of the world
  bumps the kept copies (`Vegetation::frame`'s spheres to `bump_static`). None are made with "Vegetation shadows" off or
  the sun's shadows traced.
- **The kept copies' other casters** are `KeptCasters` (renderer.rs): the placed objects' draws with the box round their
  placements, the ones that share a pipeline and a texture together, and the ground, by its chunks where it has them
  (`Ground::casts`). `KeptCasters::draw` leaves out what the cascade's light does not meet. They are no longer render
  bundles.
- **The plain ground on the 8 ft grid** (`TrackScene::ground_sub`, version 6) is cut into chunks of 1,024 ft by
  `ground.rs` `chunk_plain`, with a coarse level from the same vertices that keeps every point along a chunk's border.
- **Foliage**: vertex flag bits 27 to 31 are a CP3 material's translucency in sixteenths (`Material::translucency`);
  world.wgsl lights a face with `omc::light::lambert_foliage`, the sun's cosine `mix(max(n.l, 0), |n.l|, t)`, and reads
  the sun's shadow on the back of a translucent face too.
- **CP4's cut-out mipmaps**: `TextureSet::cp4_mips` names the layers (a model's picture in the enhanced look) that
  take `omc_rules::cp4_mips::cp4_mip_chain` instead of the box filter (renderer.rs `upload_array_with`).
- **Shadow shells**: `TrackScene::shadow_shells` (each with its model's entry in `objects`) make `Track::shells`
  (shells.rs) where the sun casts; each frame the shells holding the camera set bit 1 of their placements' `info.y`,
  which shadow.wgsl leaves out of every cascade, and bump the kept copies their spheres reach.
- **Falls**: `FallsScene::textures` are each own texture's frames and delay (the engine's ticks); `Waterfalls::frame`
  runs their clocks and takes a `FallWater` (the Reflective water's `SurfacePass::fall_water`, or the falls' own from
  the scene's lights) for the enhanced look (`fs_water` in waterfalls.wgsl, its pipeline only in the enhanced picture;
  the sky's art reaches `Water::new` from `build_parts`). Normal-Water on the falls: `FallWater::detail` is the
  Reflective water's `uWaterDetailAt` (off with the falls' own water), and the falls' group 1 binds the surface's
  detail, mask and sampler as they are (`SurfacePass::detail_parts`, bindings 5 to 7). `FallsScene::droplets` (the built falls, Options' "Waterfall
  droplets") make `Waterfalls::spray` (waterfall_spray.rs, a ring of 1200 bursts), drawn after the falls.
- A fall's loops are ordered by the player's start in omc-assets `falls::fall_sound_objects`; Options' "Waterfalls" is
  `BuildOptions::waterfalls` (the falls are not read without it).

## 4x4 Evolution's forest, grass and AI life

- **The forest** is `Track::forest` (forest.rs), from `TrackScene::forest` (`ForestScene`: each tree model and far card
  once, the trees by model, lod and 1024 ft chunk), made by the app's `adapt` from the build's `forest` objects, which
  are then left out of the placed objects. `load_track` adds the models' meshes to the track's geometry and the chunks'
  instances to its instance buffer (`info.y` the chunk, `info.x` 1 for a card), and the models' chunks to the kept
  shadow copies' casters. Its pipelines are world.wgsl's with `VEG_FADE` over one band open at both ends, so the
  chunks' shifts reach the shader as the vegetation's do and nothing fades. `Forest::frame` (in `render`) moves each
  chunk to the copy nearest the eye and shows its models or its cards by the nearest edge (`chunk_shown`); it is drawn
  after the ground, before Community Patch 4's vegetation.
- **The grass** is `Track::evo_grass` (evo_grass.rs, evo_grass.wgsl), from `TrackScene::evo_grass` (the grass sheet,
  the slider's radius, lit in the enhanced look), its own group 1 (texture, sampler, uniform). The app works out the
  tufts (omc-rules `evo_grass::refill`, `openmetalcrush` `evo_scenery`) only when the camera crosses a cell and hands
  them with the camera and the trucks pressing the grass to `Renderer::update_evo_grass` before `render`; the tufts are
  instances, the quad's corners the vertex index.
- **AI life** is `Track::evo_life` (evo_life.rs, evo_life.wgsl), from `TrackScene::evo_life` (BIRD.SMF's mesh as the
  look draws it, and its frames in the mesh's vertex order): the mesh in the track's geometry, the frames and the birds
  storage buffers of group 2. The app steps the flocks (omc-rules `evo_life`) and hands the birds to
  `Renderer::update_evo_life` before `render`. Both are drawn after the forest.

## Recovery flights, overlays and Skip hidden scenery

- **The helicopters** (heli.rs): `TrackScene::heli` holds HELI.BIN's airframe and the pterodactyl (`EvoLifeScene`, its
  frames from TERYL.BIN's keyframes). HELI.BIN brings its own two rotors, flat squares whose texture cycles;
  only a model without them gets ours (`blade_mesh`, `disc_mesh`, sized by each instance). They are added to the track's geometry and drawn with the trucks: `render` puts their instances after the trucks' and
  their draws in `truck_draws`. The pterodactyl is a second `evo_life::EvoLife`, drawn after the birds. The app hands
  each truck's flight once a frame (`Renderer::update_helis`, from `TruckFrame::heli`).
- **Lines over the ground** (the racing line, the debug view's course) are `TrackScene::lines`, recorded into copy 0's
  solid bundle with the set's line pipeline.
- **GOLD's collision boxes** (collision_overlay.rs) are made at the first Ctrl+B (`Renderer::cycle_collision_overlay`)
  from `track_scene::collision_overlay_boxes` (collision boxes, ramps and animated objects without a collision box), and
  drawn in `draw_world` before the fog volumes: the edges with the set's line pipeline, the faces with the world's
  blended double-sided one at the identity instance. `Renderer::update_collision_overlay` writes the current poses each
  frame for moving and moved boxes.
- **Skip hidden scenery** (occlusion.rs; always on, no option) is made by `Renderer::load_occlusion` after `load_track` (it needs
  `Features::INDIRECT_FIRST_INSTANCE`, asked for where the adapter has it; without it nothing is culled). It records the
  race camera's own solid and blended bundles (`Scenery::record_culled`), each static draw indirect from
  `Occlusion::args` (a row of `DrawIndexedIndirectArgs` a copy). Each frame `Occlusion::prepare` (after the ground's
  `frame`) reads the answers, writes the changed instance counts and the boxes asked; the race camera's pass takes the
  slot's query set and `draw_world` asks the boxes after the solid scene and the vegetation; the queries are resolved
  after the pass, mapped after the submit and read after the poll, as the pass times are. The ground's chunks left out
  are skipped in `Ground::draw` (`hidden`). A placed model with a placement come loose (`Occlusion::pin_slot`, the
  frame the simulation first moves it) is pinned: never left out for being out of view or hidden, since its box is
  where it was placed, not where it is drawn. Only `WorldDraw::occlusion` culls by the answers. The mirrors', the water's,
  the headset's and the replays' pictures leave out what is outside their own view (`Occlusion::seen_by`,
  `Ground::chunks_seen`) and ask nothing. A part that adds a static draw to `Scenery::statics` is culled
  with its model when its first instance has a box in `Track::object_boxes`.
- **Whether the water shows** is asked too (`WaterWatch`): one query of the slot's set is kept for the water's own draw
  (`Occlusion::ask_water`). After two answers with none of it seen the water mirror's pass is left out (`render`, after
  `mirror_reach`) until one says it shows; a camera cut, or water coming back into view, starts afresh with the mirror
  drawn.
- **The frame rate limit** is the app's (`app::FramePacer`): `about_to_wait` asks for a redraw only once one is due,
  and `RedrawRequested` draws only what `take` allows.
- Harness checks (with `--bench`): `OMC_SHOT_HELI=<n>` presses the helicopter key n times through the settling (the
  third brings the pterodactyl), `OMC_SHOT_BOXES=1` or `2` shows the collision boxes as wireframe or solid.
- Sound check (hidden runs, `--bench`): `OMC_AUDIO_TRACE=1` plays kira's mock backend in step with the race
  (`Audio::pump_mock`), so voices end and free their places as heard ones do, and prints every 5 s the live voices,
  the loops that ended without being stopped (always 0), and each mixer track's sounds against its capacity
  (`Audio::trace`).

## The particles and the lamps

- The lamps' pass (`draw_glow`) follows the world's on the same picture and depth. On an encoded picture it adds
  light in gamma space, on the lens's half float picture as light (glow.wgsl `LINEAR_OUT`). With Truck lamps
  (`LampDraw::rich`) the beams are light in the air (glow.wgsl `vs_shaft`, `fs_shaft`; `glow::shaft`, their own
  vertex buffer, drawn first), the lenses glow in their colour (`kind` 3) or, without a bitmap, as a soft round glow
  worked out in the shader (`kind` 2, its tone in the vertex's `normal`), and the start gantry's glows are soft
  lenses (start_lamps.rs, the gantry's face in world.wgsl `START_LAMPS`, its bars found in `load_track`). Each bar
  keeps its own shape (start-lamps.js: a `uLampBar` a bar): the view's `gantry_bars` hold the first `GANTRY_BARS` (8)
  bars' boxes in their model's frame, and world.wgsl `lamp_bar` picks the box a point lies in (its colour's first bar
  where it lies in none).
- Community Patch 3's track lights are `TrackScene::track_lights` (omc-assets `RenderData::track_lights`, omc-rules
  `track_lights_of`). Each frame `render` works out `omc_rules::track_lights::lights_frame` from the camera and the
  weather. Its pools are chained after the gantry's light, and its cones and glows go into the lamps' pass through
  `track_lights::append` (glow.wgsl `kind` 4 is a tinted cone whose colour is packed in `layer`, `kind` 5 a glow), or
  the shafts' buffer with Truck lamps, so they need no pipelines of their own; a track without lights does nothing.
- What is drawn over the scene goes after the lamps and before the passes over the picture. Rich particles take that
  place (`renderer_particles.rs`, `particles.rs`): a pass of their own (timing phase `particles`) on the lamps' picture
  and the scene's depth, which then resolves the samples (`Post::attachments` is told something follows the world;
  the lamps' pass keeps the depth for it, `GlowTarget::keep_depth`). They are laid straight over the scene's picture,
  through the lens too, so `post.taa.z` and `t2` stay unused: one picture laid over another is the same whichever is
  laid first. While the switch is on the scene's depth is made readable (`Post::read_depth`, the direct chain's own
  depth too) and read in the same pass as a read-only attachment.
- A part that draws over the scene after the particles must take over the resolve the same way.
- The app's side: `Renderer::load_particles` after `load_track` (the pipelines, while the race loads),
  `upload_particles` and `update_ruts` each frame before `render`, `hold_sun_shadows` for a replay with Replay effects
  off. The ruts are drawn at the end of the world's pass, after what is seen through (`TRACK_ORDER`). Ruts under
  puddles: `Ruts::new` takes `Ground::pools()` (the ground's puddle map and cloud noise) and compiles `TRACK_POOLS`;
  `update_ruts` passes the ground clock's `uGfx.y`.
- A replay's film has rings of its own (replay.js draws it in a scene of its own with its own `createTireEffects`):
  `Renderer::film_rings(true)` as it opens makes a second rut ring (`Ruts::film`) and a second classic tread ring
  (`ClassicEffects::film`), fed by `update_film_ruts` and `upload_film_classic` and drawn in place of the race's while
  it plays; `film_rings(false)` as it closes lets them go, and the race's are drawn again as they were.
- In the rear-view mirror (race.js `renderMirror` draws the one scene again): the ruts at the end of its world's pass,
  and the rich particles the light way (`Particles::draw_mirror`, the uniform's third slot) between its world and its
  lamps, reading its depth (`MirrorTarget::readable`, made only while Rich particles is on).
- 4x4 Evolution's and MTM1's tire debris (`tire_debris.rs`) is made by `Renderer::load_tire_debris(evo, mtm1)` after
  `load_track`, with only the pipelines the race throws (none with both off), and is fed each frame by
  `upload_tire_debris`. It is drawn in the world's pass right after the ruts: opaque squares and points write depth;
  the marks are blended with a -2/-2 depth bias. The ground colour reads the atlas layer the app takes from the scene
  after upload (`mem::take`), so it is never stored twice.
- With Rich particles off the game's own puffs, tracks, sparks and drops (`classic_effects`) take the particles'
  place (`load_classic_effects`, `upload_classic`): a pass of their own on the lamps' picture (blended in gamma space
  on an encoded picture, as light through the lens), the depth a read-only attachment and not read as a texture. In
  the rear-view mirror they are a pass between its world and its lamps.

## The passes over the picture

- `post::Chain` decides what a race's picture goes through, and `Chain::passes` (post.rs:109) is the ordered list
  (`PostPass`, post.rs:44): TAA, the bright pass and the blurs and the composite and the final pass of the lens, FXAA
  or SMAA, the stretch of a smaller picture. A new pass is a `PostPass` with its place in that list, its pipeline in
  `Post::new`, what it reads in `Post::prepare`'s bind groups and where it writes in `Post::run` (post.rs:558).
- With the lens the scene is in half floats (`post::HDR`) and the materials leave the curve to the final pass
  (`view.sun_light.w` 0); without it the window's picture is encoded and the materials apply the curve.
- The mirror's picture is drawn with the race's pipelines (its format and samples) and takes no curve, as three.js's
  render targets take no tone mapping.

## The extension modes

- **The scene** (`omc-render` `extensions`, render/extensions/loader.js): `ExtensionScene::new` from the race's `dress`
  (`RaceMode::dress`), whether Loose Wheels rides on it and whether it is Time Attack. `needs()` says which pipelines to
  build; the app's `race_scene::RaceScene::load` calls `Renderer::load_extension_scene` after `load_track` (beside
  `load_tire_debris`), so a race whose mode draws nothing builds nothing and the normal race's picture is unchanged.
- **The parts**: `party_scene` (Hockey's boards and rails, Soccer's ball walls as glass, the goals' tints as SIT index and
  colour), `it_marker` (the arrow over `extension_marker_target`'s truck, turned as the camera, its least size on the
  screen, inside the far plane), `combat_scene` (Combat's, Deathmatch's and Loose Wheels' shards, parts, smoke, flames,
  flashes, the trucks' looks, the loose tires and the sparks, from the mode's view JSON; omc-rules `combat_debris` and
  `combat::axles_lost`), `gpu` (the pipelines: lit meshes, glass, smoke, flames, the arrow, the ghost; extensions.wgsl).
- **Each frame** (`race_scene::RaceScene::frame`, after the camera is placed): `update_marker`, `update`, then
  `Renderer::upload_extension_scene`. What it does to the trucks goes in `RaceDraw`: `truck_looks` (wheels hidden or
  wobbling, axles gone with their shafts and ribbons: truck.rs `wobbled_wheels`), `loose_tires` (a truck's own tire
  drawn on its own, with the trucks, casting), `ghost` (Time Attack's see-through truck at an instance slot after the
  trucks, drawn by world.wgsl through `gpu`'s pipeline with the blend constant 0.35, no shadow cast). The sparks go to
  the race's effects (`touch`). Hockey's boards are the track's placed models (`party_scene::board_models`, added with
  `tint_objects` before `load_track`). A replay uploads `still_frame` (the dressing alone).
- **Drawn** in the world's pass after the tire debris (renderer.rs `draw_extension`): the lit meshes, the ghost, the
  glass and the smoke, the flames and flashes (added), the arrow last with no depth test; the same in the rear-view
  mirror's pass. Not in the water's picture.
- Dev check (not stored): `OMC_DEBUG_SCENE=1` prints the arrow's truck, the camera and the ghost now and then.
