# Parity with OpenMTM2

OpenMetalCrush matches one OpenMTM2 release and carries its version number. A release is made only when every
row below is done for that version.

**Tracking:** OpenMTM2 v0.7.5, OpenPhotex 1.7.6. The simulation (`omc-sim`) follows OpenMTM2 commit 7b6a923 (CP4 beta
0.54 hotfix 4: `meshFullSupport` on surface models, and under the OpenMTM2 physics the surface models of any track
colliding by their triangles; see below), and before that 0a7455a (CP4 beta 0.54 hotfix 2's physics: keyframed
collision for animated models on the race clock, and the computer drag grip only under CP4's classic drag AI) and OpenMTM2 commit 98ea29a (the
computer trucks on converted courses: `course-repair.js`, the fall rule against the drivable surface, the mesh drop
look-ahead's steep-road re-look). Its reference traces are recorded from a clean checkout of OpenMTM2 at 7b6a923 (the init
with `keyframedSoups`, `v6World` and `surfaceTriangles`, `tools/sim-traces.mjs`); none of the reference cases has an animated collision
model or a drag race. CHICAGO-cp4's fastest lap is 84.85 s against OpenMTM2's 76.84 s, but
OpenMTM2 moved by 1e-9 ft gives 84.70 s itself: that lap is chaotic, not a port difference. So a race quantity fails
only when the Rust run is outside the bound against both OpenMTM2 runs (`omc_sim::trace::race_differences_enveloped`). Its CP4 room rules
(`progressOut`, `remoteSplit`, the 0x2b and 0x27 handling, `dragCollision`) follow OpenMTM2 commit 85a9040, which
changes nothing those traces check. The network session (`omc-net` `legacy_session`, `net_race`) follows OpenMTM2 commit
7b6a923 (a CP4 host's cancel ends the results barrier) and 85a9040 (CP4's fixed build: a racer leaving mid-race no longer ends the race, the host drives the departed truck, a new
host takes departed trucks over, 0x17 by truck index) and ea13920 (CP4's mixed races 2 to 5: 0x0b's checkpoint the one just
crossed, the results barrier's last copy, the host's End Race to the lobby, 0x11 9 at the release).

## Targets

Windows players on low-to-mid hardware come first: integrated GPUs and older CPUs, delivered as a plain binary. The
performance bar is Community Patch 4 on the same machine and maps, measured with PresentMon. Windows backends,
Direct3D 12 and Vulkan on Windows, Metal on macOS; no OpenGL. The macOS build comes first, then Windows x64.

Two hard rules from the player's side:
- **Nothing is stored twice.** PODs are read in place; no copies, no on-disk caches of built tracks or textures.
- **Short loads.** No step at load time that precomputes shadows or anything else for minutes, as CP4 does
  ("Loading shadows"). The load-time test track is the Crazy Taxi Arcade conversion (`CTARCADE.POD`, 20 MB, 5+
  minutes in CP4).

## Not ported (browser features)

| OpenMTM2 | Why |
|---|---|
| Touch controls (`ui/touch-controls.js`, `game/input/touch.js`) | no touch screens targeted |
| OPFS install copy, POD manager uploads (`worker/addon-store.js`) | the install is mounted in place through `POD.INI`; nothing is copied |
| Offline copy and service worker (`app/offline.js`, `sw.js`) | a desktop app is already offline |
| Setup's disc image, ZIP and trial download, "Copy the game's videos", "Clear browser game data", ZIP and `.LTE` add-ons in the POD manager (`ui/screens/install.js`, `ui/options-panel.js`, `ui/pod-manager.js`) | each unpacks or copies into the browser's storage; the desktop reads the install and add-ons where they lie and stores only their paths (`settings.omcMounts`) |
| OpenMTM2's install copy in the browser's storage (`worker/install-store.js`) | the game folder is found in place (`crates/openmetalcrush/src/game_folder.rs`): `--install`, else the folder Options keeps, else the folder holding the executable when it has a `POD.INI`, else `$OPENMTM2_GAMES/mtm2` or ~/games/mtm2. A folder found that way is not stored, so it is looked for again at each start. The POD manager lists that folder's archives, as the menus mount them. A file is mounted once (`addons::mount_all`): OpenMTM2 stores a copy of each add-on, so the install's own folder added with Add POD.INI is two sets of files there, and here would be the same files listed twice. `POD.INI` is never written by the mounting, as in OpenMTM2: the mount order and unmounted archives live in the settings (`settings.omcMounts`); only Kpodman lite writes it, when the player saves there (below), and the POD manager's mtm2.com tab, which adds what it installs at the end of it as Community Patch 4 beta 0.55 does (`pod_downloads.rs`; the PODs are written into the game folder's `NewDownloads`, a replaced one moved to `PodBackup`, `pod.ini.bak` kept). A download is new content, not a second copy of a mounted file |
| The browser-only settings `touchControls`, `offline`, `installTipSeen`, `copyVideos` | kept untouched in the settings JSON (`Settings::extra`) so an options file goes back to OpenMTM2 whole |
| The classic games' desktop helper (`net/bridge-transport.js`; net-connect.js's helper status, pairing token and `helperPort`) | DirectPlay and CP3's direct connect are opened by the game itself (`omc-net` `classic`); Connect shows what OpenMTM2's shows with the helper running, and `helperToken` and `helperPort` are kept in the settings untouched |

## Phases

| # | Phase | State |
|---|---|---|
| 0 | Scaffold: workspaces, CI, fixture generator | done |
| 1 | OpenPhotex formats (POD, textures, models, SIT family, TRK, sounds, Smacker, scenery files, saves) | done: every MTM2 format matches the TS on all game data under ~/games; POD.INI and the mount table in `omc-assets` |
| 2 | OpenPhotex simulation and the race session (`omc-sim`), behaviour within tolerances of OpenMTM2 (mtm2, cp4, then MTM1, Evo, CPR) | done: `openphotex-sim` (mtm2, cp4, evo, cpr); `omc-sim` session for the OMTM2, MTM2, MTM1, CP4, 4x4 Evolution 1 and 2 and CPR physics with their drivers, paths and scripts, all 31 reference cases within tolerances; extensions (Phase 7) hooked only |
| 3 | First drive: window, assets, base-look renderer, input, one race, perf harness | coded, awaiting user test: races build in-process from the PODs (`omc-assets`, all 31 inits and 15 render summaries match OpenMTM2's build), wgpu renderer at the Off look (with the enhanced look's sun shadow cascades, which OpenMTM2 draws at every preset), sim thread, keyboard and gamepads, the ten cameras, a minimal HUD, `--bench` harness; CTARCADE 304 ms launch to first frame |
| 4 | Game shell: menus in both skins, profiles, Garage, options, sound, videos, replays, saves, Hall of Fame | coded, awaiting user test: bitmap menus (both skins) and the screen flow, drag weekend, tournaments (.TRN), egui Options/POD manager/console/error dialog/jukebox, settings in the config folder, sound (kira), start and result videos, replays, saved races, pause menu, race console, GOLD mode, fly-by, the race HUD, 2D and 3D cockpits with the live mirror, crash damage, truck lamps The race's gamepad buttons as its keys (ui/gamepad-nav.js, the driving loop; `pad_bindings::pad_key_changes`, app.rs `pad_race_keys`): Y Helicopter, X Camera, A Dashboard, B Map, Start Pause, D-pad up Drive Mode, Back Drag beam lines by default, each pressing and letting go of its action's first key; B is Escape on the instant replay; the D-pad's zoom in GOLD's Z mode (gold-mode.js `padZoom`). The pads' buttons are kept by name from gilrs's events as well as by its codes, so a pad whose D-pad is a hat has its D-pad buttons. Loops (engines, music, ambience, skids, rain) hold their KLP loop inside the sample (`engine.rs` `loop_frames`): `loop_seconds` rounds the length up, which can put the loop's end a frame past the sample; Web Audio loops at the buffer's end there, kira played off it and stopped the voice, so engines fell silent, the music played once and the ambience stopped loop by loop. |
| 5 | Enhanced graphics (`VISUALS.md` parts, each with its switch and preset) | Wave A coded, awaiting user test: the presets and switches (`omc-rules` `graphics`, `visuals`, `aa`, `lighting`, OpenMTM2's test cases ported), Auto picked again at game start and as each race, replay and fly-by loads from wgpu's adapter name; the renderer built per race from them (`omc-render` `visuals`: naga_oil defines, the race's pipelines built on a thread while the track loads); Natural light (the weather's sun, the hemisphere light from the sky and ground art, the curve, cascades at 150, 560, 1900 and 6400 ft, the ground casting from behind in every copy of the world in reach); Glossy paint; Lens effects (half floats, the five-blur glow, the final pass with the corners); anti-aliasing Off, MSAA (the default), FXAA, SMAA and TAA, and Picture size; GPU time per phase in `--bench`. Off with anti-aliasing Off draws today's picture at today's cost. Hooks for the other parts: `docs/RENDER_HOOKS.md`. Ground (wave B) coded, awaiting user test: the ground and its boxes by a material of their own after the rest of what is opaque (`omc-render` `ground`, ground.wgsl), their tiles from a stack a layer a slot, each filtered down by itself, at every preset (render/ground-detail.js `createGroundTiles`; a level whose tiles cannot be stacked reads its atlas without smaller copies, clamped, and the atlas is not kept on the card beside the stack); Smooth terrain (`omc-rules` `terrain_relief`, `drawn_ground`; `omc-assets` `relief_mesh`, the fine and coarse levels by chunk, fine within 2400 ft; trucks seated on the drawn ground by `conform_pose`, the cameras on it; TPARK, ROCKQRY and SUMMIT1 match OpenMTM2's mesh to the bit, 60 to 70 ms of load on TPARK); Ground detail (the grain at two scales from three sides, the cliffs, the beds, the patches, on the boxes with Ground box grain; `ground_detail`, `noise_textures`); Rain puddles and Snow cover (`ground_maps`: the ground, cover, shelter and puddle maps, `snow_cover`, `ground_weather`; wet ground and its film, puddles with their bank, murk and the sky mirrored with the rain's rings, snow with depth lifting the mesh, its line, specks, damp edge, ridges and glints, boxes' tops thin along the course, nothing under cover, the 100 s clock, GOLD's changes); Community Patch 4's fine shade on Spline and Full Map tracks (`cp4_fine_shade`). Natural light's shade under a truck (`contact-shade.js`, `ground::contact_patch`). HD ground tiles at their own size in up to four stacks (`buildTileStacks`, within the Texture size option). Auto picked with the graphics card's name in the `--track` path too. The noises made once a run and shared (`ground::SharedNoise`). The replay's camera and its trucks' shade follow the snow lying on the drawn ground (replay.js `ground = scenery.surfaceAt`); the shade turns by the body's heading `atan2(m[2], m[8])`, which is `matrixToEuler`'s `euler[2]` exactly. Left: the classic look's nearest magnification is chosen in the shader from the derivatives (wgpu allows no anisotropy with a nearest filter), and atmosphere.rs and water_surface.rs still upload their own cloud noise. Measured (`--bench 8`, 1280 x 720, Apple M5, median of runs; other agents sharing the GPU): the world phase at Off 0.86 to 0.77 ms on TPARK and 1.15 to 1.08 ms on CTARCADE; at Max 0.88 to 0.5 ms on TPARK and 1.2 to 1.1 ms on CTARCADE. Particles, tracks, lamps, replays (wave B) coded, awaiting user test: Rich particles (`omc-rules` `particles`, `tire_effects` with OpenMTM2's test cases; `omc-render` `particle_pool`, `particles`, `tire_tracks`; `openmetalcrush` `race_effects`): dust laid along the way as thick as the ground's type and colour give it, powder, mist, sheets of spray, rooster tails, chips, clods, bubbles, landings, slides, sparks from hull and truck contacts, puffs drawn the light way or the heavy way (a quarter-size picture with its own depth, brought back up by the scene's depth), ruts in a ring of 65 536 drawn on while straight, on bridge decks, lifted by the snow that is down; deep snow ploughed by them into a trench between two ridges, and the hollows a body leaves in it, drawn from one map of the ploughed snow about the eye (`omc-rules` `ploughed_snow`, `snow_scour`; see the gaps closed below); Truck lamps' tail lamps and lenses (`lamp_level`, `rich_lens`); Replay effects (the film's dust, ruts and sparks, no sun shadows when off). A replay's ruts and treads are in GPU rings of their own while it plays, and closing it leaves the race's as they were. With Rich particles off, the game's own effects (`omc-render` `classic_effects`, `openmetalcrush` `classic_effects`): the twelve-frame puff sprites of dust and a hit's smoke at the Dust slider's size, flat tread ribbons gone after 70 s, points for sparks and drops, each kind one draw, blended in gamma space as three.js's canvas does, in races, replays and the rear-view mirror; the effects' art is loaded for every race whichever look Auto picks. The rich tracks' tread has its smaller copies. A wheel stands in the snow lying on the drawn ground and in the puddles as the ground draws them (`race_effects` `Here::stood_on`: scenery.js `snowLying`, ground-surface.js `puddleAt`; the puddle map kept once, by the rich effects alone), so puddles splash and lying snow throws powder. Truck lamps (lamps wave) coded, awaiting user test (`omc-rules` `truck_lights`: `throws_beam`, `headlight_pool`, `place_headlight_pools`, OpenMTM2's test cases ported; `omc-render` `glow`, `start_lamps`, glow.wgsl, light.wgsl `pools_light`; `openmetalcrush` `race_looks`): a beam as light in the air (light-beam.js `shaftMaterial`: the frustum marched in ten steps, no edge, glowing round the eye inside it, seen by `BEAM_AIR`, dimmed by the fog), lenses glowing past white in their colour (the glow in the colour, so without the lens a lamp saturates to its colour's white as three.js's sprite does), a soft round lens for a lamp without a bitmap (`lensTexture`, worked out in the shader), headlight pools on the ground and on everything lit (four spot lights by `placeHeadlightPools`: each truck's own lamps' pool with Truck lamps, the game's 6 ft ahead in the weathers that light the lamps without; all summed while any is lit, none while none is, define `POOLS` only in a race with Truck lamps or begun in such a weather, so a clear day at Off compiles and pays nothing), the classic ground's lit twin in those weathers (weather-scene.js `set`: Lambert with its baked shade, where it was drawn unlit), the rich start gantry (start-lamps.js: the bar's face as round lamps behind glass, lit three times white, a glow each from in front for the nearest copy, the lit bar's light over the grid in the dark), replays' pools as replay.js gives them. Measured (`--bench 6 --autopilot`, 1280 x 720, Apple M5, median of three, GPU ms): TPARK Off clear frame 0.80 (world 0.70), Off Night 0.89 (world 0.80, lamps 0.06), Max clear 1.09 (world 0.40), Max Night 1.24 (world 0.42, lamps 0.04); CTARCADE Off clear 1.02 (world 1.00), Off Night 1.22 (world 1.01, lamps 0.08), Max clear 1.58 (world 1.08), Max Night 1.94 (world 1.08, lamps 0.07). Particles' and lamps' leftovers, 4x4 Evolution's and MTM1's particles and Community Patch 3's track lights (wave C) coded, awaiting user test. The ice's stars and scored bands (`omc-rules` `ice` with tests/ice.test.mjs's cases; water_ice.wgsl `iceStar`, `iceScrape`, `iceMarks` from two number textures): wheels landing on the frozen water and hull points coming down on it star it, and a body dragged over it scores bands with spurs, in races and replays. Ruts go under the puddles (`TRACK_POOLS`, `puddleRut`). Version 6 ground boxes are decks, Community Patch 4 lakes are water to the rich effects, and snow on a deck lies by its drift and the course's share. The sparks' light in the dark (tire-effects.js `sparkLight`: at the shower nearest the eye, flickering, dying with the sparks; one of the view's pool lights, only in a race begun in a lamps' weather with Rich particles). 4x4 Evolution's and CART's vehicles throw and mark as their tires' size says (`wheelShare`, `treadShare` from the build's tire: dust, puffs and sparks, the rich ruts' and the classic treads' width). Two trucks meeting strike sparks where their dented bodies are nearest (truck-object.js `nearestBodyPoint`). The rich particles (the light way) and the ruts in the rear-view mirror. A replay's ruts and the game's treads in rings of their own, its effects standing in the ground's snow and puddles as the race's do (`fx.ground` each frame). The start gantry's bars each with their own shape (start-lamps.js: a `uLampBar` a bar, the first eight). 4x4 Evolution's particles and MTM1 particles (`omc-rules` `evo_particles`, `mtm1_particles` with tests/mtm1-particles.test.mjs's and evo-effects.test.mjs's cases; `omc-render` `tire_debris`, tire_debris.wgsl; `openmetalcrush` `tire_debris`): Evo debris in the ground's texel colour from spinning and sliding tires by surface, and AUTUMN's leaves, drawn as camera-facing chunk and leaf squares; MTM1's points in the ground's colour, which mark where they land, and tracks darkened into up to 32 marked cells of 32 by 32 texels laid over the ground, in place of the dust, spray and tracks; the `.CLR` words shared by every effect (one copy). Community Patch 3 track lights (box type 12; `omc-rules` `track_lights` with tests/cp4-hotfix4.test.mjs's checks; `omc-render` `track_lights`, glow.wgsl kinds 4 and 5): the first 128 of the SIT's lights; glows as squares in the box's own plane seen only from in front, with the engine's 3840 ft brightness step; cones as the beam's tinted skin, or with Truck lamps as light in the air; the 8 nearest pools as spot lights beside the trucks' (view slots raised to 16); each lamp at its copy nearest the camera, at night, and allWx glows and cones in every weather, in races and replays (checked on a synthetic TPARK add-on: no CP3 track with lights is installed). A fly-by's Random weather is picked before its pipelines are prepared (screens.rs `start_fly_by`). Measured after (`--bench 6 --autopilot`, 1280 x 720, AA off, Apple M5, median of three, GPU ms; other agents building and benching on the machine, so the frame spans are inflated and the phases are the figure): TPARK Off clear world 0.74 (lamps 0.06), Off Night world 0.73 (lamps 0.11), Max clear world 0.49, Max Night world 0.53 (lamps 0.10); CTARCADE Off clear world 1.07, Off Night 1.11, Max clear 1.19, Max Night 1.13: the world phase as before within the noise. Left: where the drawn mesh carries no snow it lies flat at half the deepest; a Community Patch 4 track's drivable meshes are not the effects' floor (the terrain and decks are); the classic effects read the track's water, not CP4's lakes; Evo and MTM1 particles are not in the rear-view mirror, and the rich particles there are drawn the light way; the gantry's bars past the eighth take their colour's first bar's shape; the shafts and the track lights' glows in the rear-view mirror are aimed and faced at the race camera's eye, as OpenMTM2's (once a frame); the ice marks were checked by the tests only (no hidden shot landed on ice). Weather and sky (wave B) coded, awaiting user test: Volumetric weather at its three levels (`omc-rules` `atmosphere`, `fog_floor`, OpenMTM2's test cases ported; `omc-render` `atmosphere`, atmosphere.wgsl, fog.wgsl): the layer on the fog's floor, its banks in five slices, Foggy's lit top and billows, the far fade, the glow toward the sun, the sky's veil, the backdrop's haze and the dark weathers' veil over it, lamps dimmed by the fog (`setLightsInFog`); the slices worked out once a frame by a compute pass (fog_state.wgsl, phase `weather`); rain and snow as two fields and rain's splashes stopping at the ground and the cover map (precipitation.wgsl); lightning lighting the fog. In the base look at every preset: the game's rain and snow sprites (`NDROP1-3`, `SNOFLAKS`), lightning with its thunder and `applyLight`'s sun (`omc-rules` `lightning`), the sky hidden in the weathers that show fog alone (`skyShown`, also after a weather change), and in the enhanced look the sun's and moon's discs and the lens flare (`sun_flare`, SUN.TXT, the rays marched over the ground); the shadow cascades refitted when the sun moves (a weather change in GOLD mode). Also: the far world dissolving into a drawn backdrop (`mtmFogDissolve`, the solid copies drawn blended where they reach the fade), the flare hidden by the 3D cockpit's cab, lightning and thunder in replays, the debug lines in the volume, the plain streaks and points where the game's sprite art is missing, the fields drawn after the lamps in the screen's encoding, the fog mixed in the screen's encoding without the lens (three.js's order), the classic look's unlit ground darkened by the weather's light (`applyLight`), the sky art changing with a weather changed in a race (`updateSky`), rain and snow stopping at the water's level, the fog's banks reading the ground's shared cloud noise. The ground and its boxes dissolve into a drawn backdrop too (ground.wgsl `FADE_SOLID`: each chunk that reaches the far fade drawn blended, `solidWhenNear` by mesh; the boxes and a plain ground by copy). Water (wave B) coded, awaiting user test (`omc-rules` `water`, `water_waves`, `detail_normal`, with tests/water.test.mjs, water-waves.test.mjs, cp4-world.test.mjs's and lake-shore.test.mjs's cases; `omc-assets` `effects_art`, `lake_sheets`, `falls`; `omc-render` `water`, `water_surface`, `water_ripples`, `water_land`, `water_sprites`, `water_falls`, `underwater`, `truck_reflection`): Off is the game's water as OpenMTM2 draws it (the `RIPPL` frames with steady mipmaps on a plane three worlds wide, the weather's opacity, the bob or CP4's tide, the `SNOW0-3` ice in Snow, CP4's lakes in every copy, the 320 ft fog and no sky under water, the `WAKEBLOB` spray and `SPLATRIP` rings while Rich particles is off) where Phase 3 drew a flat teal sheet; MTM2 Water reflections and Truck reflections (CLOUDENV); Reflective water: waves in gusts, roughness far off, the sky mirrored (veiled by the volume, following a weather change), the glint, the light through the depth, the bed (`dressBed`), the shore's lace, rain rings, Snell's window, the ice, the lakes' shores, Normal-Water, the ripples and wakes as a compute field shared with the puddles (read by the ground's `GROUND_RIPPLES`), the land in the water (hazed by the volume), the water's fog under it, the lens's tint, the motes and shafts, the far edge dissolving into a drawn backdrop; the live level for the rain's floor; one ground map and one cloud noise with the weather and the ground; CP4's waterfalls (looks 0 and 3 with the ripple or the fall's own still, SPLASH's foam, the loop at its landing, Options' Waterfalls; checked on the CP4 sandbox's FOGTEST); the spray's ground under each wheel and blob, added in gamma space; phase `water` in `--bench`. Lakes, vegetation and fog volumes (Community Patch 4) and the waterfalls' rest coded, awaiting user test (checked on the CP4 sandbox's FOGTEST): fog volumes in both looks at every preset (`omc-rules` `fog_volumes` with tests/cp4-fog-volumes-dll.test.mjs's cases; `omc-assets` track build; `omc-render` `fog_volumes`, fog_volumes.wgsl): the SIT's type 14 boxes, then each landing stream's mist (softened, `FALL_MIST_SOFTEN`) while the 64 slots last, each with a 32 x 32 map of the drawn ground under it made at load; the nearest 16 the weather's mask allows within the draw range plus a tile, at the copy nearest the eye; 12 jittered steps through the box, the density halving upward, the DLL's 64 cubed wisp noise drifting, the superellipse footprint, smootherstep sides, top and bottom, maxOp, the weather's light on the colour, the scene's fog (or the volume) over it; near faces depth tested from outside, far faces over everything from inside. Vegetation in both looks (`omc-rules` `vegetation`: `vegDistances`, `bandShare`, `grassKept`, `buildVegetation`; `omc-render` `vegetation`, world.wgsl `VEG_FADE`): each species' model and far card by chunks (512 and 2048 ft) at the copy nearest the eye, a chunk wholly beyond its band not drawn, each instance faded by its own distance as a dither, trees above the scenery detail left out, grass with the Grass slider not None; the instances in the track's instance buffer, the chunks' shifts and the bands a group of their own. Waterfalls: the enhanced look in the enhanced picture (waterfall-water.js: the water's colour seen through the sheet as thick as the engine has it, churned milky, the sky mirrored through the Fresnel term, the glint, the riding ripples, hotfix 3's whitewater with its flow map, Worley froth, lip, veil, dry foot, back face), on the Reflective water's light and sky where it is drawn and on the falls' own otherwise; the track's .ANI animations (OpenPhotex `tv::ani`, ported with fixtures) and the stills, each texture once; the droplets (`omc-render` `waterfall_spray`, OpenPhotex `step_fall_droplets`, Options' "Waterfall droplets"); the mist (above); the loops nearest the player's start first; Options' "Waterfalls" off now leaves out the mist, the loops and the messages too. Measured (`--bench`, 1280 x 720, Apple M5, release, AA off): TPARK Off frame p50 0.74 ms (world 0.64 ms GPU), Max 1.56 ms; FOGTEST start Off 0.92 ms, Max 1.6 ms; looking into a fog volume Off 1.62 ms (world 0.81), Max 2.25 ms; at a fall Off 1.31 ms, Max 2.13 ms; over the sandbox's grass strip (131 072 horse models as grass, 23 million triangles in reach) Off 23.5 ms, Max 30.3 ms, as OpenMTM2 draws it (every instance of a chunk in reach goes through the vertex shader). Also (CP4 leftovers): the trees' and the grass's sun shadows (a species' model with its cast shadow flag, its card with far shadow; `omc-render` `vegetation` `draw_shadow`, shadow.wgsl `VEG_SHADOW`: into the cascades' kept copies, only where the eye draws the instance, at half its fade; a chunk that moves or turns on or off draws the kept copies again); foliage lit from behind (track-scene.js `foliage`: a lit CP3 material's translucency, in sixteenths in the vertex flags' bits 27 to 31, light.wgsl `lambert_foliage`); CP4's cut-out mipmaps for a model's see-through picture in the enhanced look (`omc-rules` `cp4_mips`, shared/cp4-mips.js with its test cases: each level's alpha the OR of the four texels under it, its colour the mean of those not black; `TextureSet::cp4_mips`, renderer.rs `upload_array_with`); the shadow shells (`omc-rules` `shadow_shells`, game/shadow-shells.js with tests/shadow-shells.test.mjs's cases; `omc-assets` track build `buildShadowShells`; `omc-render` `shells`: a shell model's placements leave the cascades while the camera is in one, Options' "Roofed arenas lit as outdoors"); the vegetation walls (`omc-rules` `vegetation` `trunk_of`, `vegetation_walls`, tests/cp4-world.test.mjs's cases: the sim's static walls with `cp4_tree`); Normal-Water on the falls' enhanced look (waterfall-water.js: the Reflective water's detail and mask read where they are, two layers in the sheet's own feet, the mirror leaning half as much again, the facets' shade). Measured (`--bench 6`, 1280 x 720, Apple M5, release, AA off): FOGTEST start Off 0.92 ms (as before), Max 1.26 ms; the forest's casters cost only when the kept copies are drawn again (shadows 0.05 ms mean). Differences: the foliage's translucency is kept in sixteenths, and the headlight pools take the plain cosine (three.js's lamps take the foliage's too); a moved piece of a shell's model casts again once the simulation moves it. 4x4 Evolution's grass, AI life and forest coded, awaiting user test: the grass (`omc-rules` `evo_grass`, `omc-render` `evo_grass`, evo_grass.wgsl; render/evo-grass.js): the level's tuft pattern by each cell's vegetation class in a square of cells round the camera as the Evo grass slider asks (8, 16, 24 or 32 each way), refilled only when the camera crosses a cell, each tuft a quad turned to the camera, shrinking away over the outer fifth, pressed down under the trucks (`presses`), none under the water, unlit by the painted shade map in the classic look and lit and shadowed as flat ground in the enhanced look; a tuft is an instance of six vertices rather than four written corners. AI life (`omc-rules` `evo_life` with the flock and bird rules of game/evo-life.js, `omc-render` `evo_life`, evo_life.wgsl; render/evo-life.js): four flocks of eight LIFE.POD birds along the computer drivers' line, sitting, taking off near a truck, their wings a blend of BIRD.SMF's frames read from a storage buffer, at the copy nearest the eye, Options' "Evo AI life". The forest (`omc-render` `forest`; track-scene.js `createForest`, `placeForest`): the trees by 1024 ft chunks at the copy nearest the eye, a chunk within 512 ft (64 ft of play) drawn as its models and the rest as their cards turned to the camera, where they were every model in every copy of the world; the models still cast into the kept shadow copies. `--pod <folder>` mounts a game folder (4x4 Evolution, CPR) whole for a `--track` run. Measured (`--bench 3 --freeze --autopilot`, 1280 x 720, Apple M5, release, grass and life off): the forest QUARRY Off 23.9 to 5.1 ms a frame (world 22.5 to 4.6 ms GPU, 26.6 to 8.8 million triangles), Max 29.3 to 5.8 ms; DESERT Off 23.1 to 4.4 ms, Max 29.0 to 5.7 ms. Grass (Medium) and birds on QUARRY add 0.2 to 0.4 ms of GPU at Off and at Max. Left: a knocked tree is not drawn falling (`addFallingTree`: OMC's Evo trees carry no SIT index), the card chunks cast no shadow and the far model chunks still do (three.js casts what each chunk shows), the cards are not lit as round things with Natural light (`facingMaterial`'s `rounded`), the birds take no headlight pools, the grass faces the race camera in the rear-view mirror too, and a replay's camera does not refill the grass. Load time (the pipelines' compile, docs/RENDER_HOOKS.md "Pipelines are compiled on many threads"): every part's pipelines built on threads (`shader::parallel`, `parallel_shared`), the weather's and the water's parts beside the world's (`build_parts`), the `--track` path's renderer made with the race's own switches (`RenderOptions::first`) and its ground and passes started at once, the ground's faded pipelines only with the backdrops drawn, the rain's and snow's fields built as a weather first needs them; a weather changed to one that lights the lamps (GOLD's Ctrl+W, the console) takes pipelines with the pools, built on a thread once GOLD is on, so the classic ground is lit and the game's pools drawn as in a race begun in it; a menus' Random weather picked before the race is prepared. Measured (`--track`/`--pod`, 1280 x 720, Apple M5, min of two, other agents building on the machine): cold driver cache (`OMC_SHADER_SALT`) CTARCADE High 5549 to 2205 ms launch to first frame (GPU upload 4491 to 1100), Max 2402, Low 1452, Off 1244; TPARK Off 1114, High 1981, Max 2324; warm cache CTARCADE Off 401, Low 463, High 533, Max 506; TPARK Off 391, High 622, Max 613. Metal compiles about four shaders at once (its compiler service), so a cold load is bounded by the number of distinct shaders; wgpu's `PipelineCache` is Vulkan's alone and is not used yet. Recovery flights, overlays, the frame rate limit and Skip hidden scenery coded, awaiting user test: the recovery helicopter and the pterodactyl drawn (`omc-render` `heli`, render/heli-object.js): HELI.BIN with the port's main and tail rotors and their faint discs, drawn with the trucks; TERYL.BIN keyframed by its four wing frames (`omc-assets` `decode_vehicle`, `resolveKeyframeModel`) and flapped on the game's spline (`omc-rules` `keyframe_spline`, tests/keyframes.test.mjs's cases) by the AI life's morph drawer, which now takes four weights a vertex; each flight at the copy nearest the watched truck. Community Patch 3's racing line (`omc-rules` `race_line`, tests/race-line.test.mjs; drawn with the debug view's lines in a Circuit or a Rally). GOLD's Ctrl+B collision boxes and ramps, wireframe, solid, off (`omc-render` `collision_overlay`, made when first asked for; moving and moved boxes follow the simulation, and animated objects without collision boxes get boxes over their frames). Options' frame rate limit (`omc-rules` `frame_limit`, tests/frame-limit.test.mjs; `openmetalcrush` `FramePacer` in the races and the menus): the loop sleeps until a frame is due and a redraw that comes early is not drawn, the present still waiting for the display with V-sync on; none under `--bench`. Skip hidden scenery (`omc-render` `occlusion`, occlusion.wgsl; render/occlusion.js): each placed model's box round its placements and each drawn ground chunk, in each world copy, asked by occlusion queries after the solid scene in the race camera's pass, left out after two hidden answers, the answers read back through a ring a frame or two late; the race camera's own bundles draw the placed models indirectly and a hidden one's instance count is set to 0 in the arguments (the bundles stay recorded: no processor work a frame), while the mirror, the water's picture and the shadows draw everything; not in replays. Measured (`--bench 8 --autopilot`, 1280 x 720, Apple M5, release, Max, another agent sharing the GPU so single runs vary by 10 to 20 percent; Skip hidden scenery off/on): LIBCITY world GPU 3.50/2.84 ms, triangles 2.31/2.03 M, 190/201 fps; held still on a street (`--freeze`) world 4.33/2.67 ms, 153/210 fps; CHICAGO world 3.81/2.86 ms, triangles 2.20/2.03 M, 158/227 fps; at Off LIBCITY world 3.37/2.66 ms, CHICAGO 3.51/3.07 ms; TPARK at Off has nothing to leave out, frame p50 1.66/1.79 ms (the queries' cost, within the run to run spread). LIBCITY's frames are bound by the processor's 6300 draws a frame (4 ms of render CPU), which the culling does not change. Left: the classic look's ground (one mesh, no chunks) and the ground boxes are not watched; a copy dissolving into the backdrop draws its faded bundle unculled; at most 4096 boxes are asked a frame; the helicopters cast no sun shadow; MTM2's blimp (`blimp.js`) is not drawn. Ground tiles in the enhanced look: a tile narrower than the atlas's slot is blended up, not scaled in blocks (`build_terrain_atlas` `smooth`, track-build.js `smoothTiles`), so a level whose list also names a 256 px picture (Zo0NeTTe-EURO.pod) keeps its 64 px grass smooth at Low to Max. Frame pacing (user's report, 2026-11-28): the FPS counter made anew for each race and replay as race.js and replay.js make theirs, on the process clock (it stopped after the first race, its clock having started again); a frame whose time is past the newest tick's step waits up to 4 ms for the tick the frame's controls just woke (`SIM_WAIT_MS`), where it held the trucks at the old pose and then jumped (the session thread's timed wake came 0.3 to 7 ms late on the M5 and up to 15.6 ms on Windows; `--bench` reports these frames as `simHeld`: TPARK about 80 a run before, 0 to 2 after), and Windows's timer at 1 ms for the run (`timeBeginPeriod`); the menus at 75 fps at most (`MENU_FPS_MAX`; not in OpenMTM2, user's request), or the lower frame rate limit, no cap with V-sync on a display of 75 Hz or less; Options, Advanced, OMTM2, Saved shader cache (on by default; not in OpenMTM2, user's decision): on Vulkan the driver's compiled pipelines are kept in the platform's cache folder (`omc-render` `pipeline_cache`, `storage::save_pipeline_cache` after each race's first frame and at exit), the file checked whole by its own length and checksum and wgpu dropping one from another adapter or driver; Direct3D 12 and Metal keep their own, and no file is made there. Options, Advanced, OMTM2, Graphics API on Windows (Auto, Direct3D 12, Vulkan; not in OpenMTM2, user, 2026-11-29) and `--graphics-api` for one run: the picked API is tried first and the other if it cannot open, from the next start (`omc-render` `choose_backend`). Lens effects' glow starts at 1.2 of white and is full at 2.0 (OpenMTM2: 0.95 and 1.5), the user's call on 2026-11-30, logged in docs/OPENMTM2_BUGS.md for OpenMTM2 to follow. Quitting (not in OpenMTM2, which runs in a browser tab; user, 2026-11-30): an X beside Options on the Start screen and Escape there ask "Quit OpenMetalCrush?"; Escape on any other menu screen goes home to the Start screen (the pad's B still goes one screen back, and in a network game Escape does too) (`omc-ui` `menus` `home`, `Nav::AskQuit`, `Key::Escape`). The first window sized to the screen in points (16:9, three quarters of the screen, not under 960 x 540; `--size` still exact pixels), so a Retina or high-DPI screen no longer opens it at a quarter of the size (user, 2026-11-30). The mouse no longer turns or zooms the race camera under the pause menu or a panel (race.js `lookFree`, which OMC had missed). A fly-by's console opens with the camera's position, and a truck behind the ground or a fixed object has no name tag (`name_sight`): both not in OpenMTM2, the user's calls on 2026-11-30, logged in docs/OPENMTM2_BUGS.md for OpenMTM2 to follow. Software drawing told (OMC only, user 2026-12-01): a graphics card is taken before Windows's WARP ("Microsoft Basic Render Driver") or a software Vulkan on any backend (`omc-render` `pick_adapter`, `is_software`), and when only a software adapter is left the Start screen says so once, with the log (`app::software_warning`); Auto already picks Low for it, as OpenMTM2. Options' Graphics API first on Display (it was under Advanced, OMTM2; a Windows player's report). A drop-down's open list scrolls with the wheel and a scroll bar, 14 rows at a time (OpenMTM2's are the browser's own `<select>`; the Drivers screen's truck list had neither). The hitch log (OMC only): a race frame at least 50 ms and three times the usual gap after the one before is written to `logs/hitches.txt` in the settings folder, with the previous frame's work, the simulation's wait, the renderer's time and a guess at where the time went (`hitch_log`); not in hidden or benchmark runs. Community Patch 3 material records (track-scene.js `modelMaterial`) coded, awaiting user test: TWOSIDED, NOZWRITE, ALPHAREF, TINT, ADDITIVE, LIT off, EMISSIVE, BLEND at the base alpha, TEXSOLID with its glass, and a lit record's Phong (the highlight, the shine mask, `<stem>_N` normal maps and `<stem>_AO` occlusion, the sky mirrored with Reflections on, the Fresnel term), in pipelines built only for a track that has them (renderer.rs `PipeKey::rare`); the vegetation, forest and birds take ADDITIVE and NOZWRITE but not the Phong shading. |
| 6 | Multiplayer: rooms (cross-play with browser OpenMTM2), classic DirectPlay, CP3 UDP | in progress (steps A to C coded; cross-play and LAN play tests are yours): `mtmnet` `packets`, `room`, `track_crc`: OpenMTM2's vendored protocol (server 0.4.4) ported, every packet, profile, room check and checksum matching its fixtures (`tools/mtmnet-fixtures.mjs`). Online rooms (B1) coded: `omc-net` `room_transport` (room-transport.js: the address, hello with caps, keepalive, ping and the server's clock, requests, state and relay frames; a WebSocket on its own thread's tokio runtime, wss by rustls with ring and webpki's roots), `relay_transport`, `room_session` (room-session.js: lobby, track checks by CRC, the loading and results barriers), `net_race` (net-race.js: the send schedule, mode and Wheels packets), all poll driven with injected clocks; `omc-sim` `cp4_sync` gets `sender_state` and tests/cp4-netsync.test.mjs's cases. OpenMTM2's room, relay and net-race tests ported; `tools/net/rooms-live.sh` runs two OMC clients and cross-play with OpenMTM2's own room client under Node against a local openmtm2d (state frames and events both ways). Classic play (B2) coded, natively where OpenMTM2 needs its desktop helper: `omc-net` `dplay_provider` (the server's dplay/provider.js: enumeration, hosting, joining, ADDFORWARD fan-out, keepalive, host migration, on std sockets and threads, inbound handled in read order), `cp3_node` (cp3udp/node.js: CP3's star over one UDP port, reliable channel, roster, migration), `classic` (bridge-transport.js's enumerate, host, join and CP3 calls with the helper's one-node rule, as transports whose ids are DPIDs) and `legacy_session` (legacy-session.js: lobby, profiles retail, CP3 and CP4, barriers, pings, track check by CRC; poll driven, clock and random injected). OpenMTM2's legacy-session tests and the server's provider, cp3udp and bridge socket tests ported; `tools/classic-interop.mjs` runs the server's own provider and CP3 node, and OpenMTM2's own classic session, under Node against OMC both ways (localhost, `tests/interop.rs`). App and screens (C) coded: `openmetalcrush` `net` (app/net.js: the game kept across screens and races, the room server and its recent list in the settings, classic and CP3 host and join natively, rooms list, create, join, Quick Join, invite links (`--invite`), `startProblem`, `netGo`, `applyRaceConfig`, `startNetRace`, the Status location by screen; the hello's client name is `product::NAME`), `omc-net` `game` (one face over the classic and room sessions, their race events as net-race.js's), the screens `omc-ui` `net_connect`, `rooms`, `multiplayer` (both skins, the modern one 1:1), the race (`race_net`: the loading barrier behind the board, the host's start positions, our trucks on the link's schedule from every simulation step, the others' updates as session commands, horn, YeeHaw, lights, damage, a leaver to the autopilot or the race's end in a Community Patch room, Parallel penalties, the results barrier, leaving; no pause, GOLD, restart or save, no replay with two humans), `race_chat` (race-chat.js: feed, box, channels, commands, the pad's wheel, latency) and `net_console` (net-console.js). OpenMTM2's room-servers, chat, net-console and start-rule tests ported. Hidden runs (`OMC_NET_TEST`, `net_test`): two OMC instances race on TPARK in one room of a local openmtm2d, and OMC hosts OpenMTM2's own room session under Node, states and events both ways. Differences: the extension modes are Phase 7 (OMC as owner sets none, a browser owner's mode is raced as the track, so no team chat); the single-player chat box is not wired; the classic helper's status and pairing are gone (native) |
| 7 | Extensions and other games' content | coded, awaiting user test (every extension mode, and the Terminal Velocity, Fury3 and Hellbender levels): `omc-rules` `extensions` (loader.js: every manifest, the choices made from them, the dialog's picks; track-kinds.js, teams.js, net-wire.js, race-rumble.js, time-attack.js, race-loader.js's generic adapter and Race & Rumble's entry) and `race_setup::fill_grid`; `omc-sim` `extensions` (session-loader.js: the runtime trait, its factory, party-common.js's shared parts, Race & Rumble's runtime) at every session hook (tick, drive, held, touch, the helicopter's refusal and spot, `afterTruckStep`, out of the race, threats, the timing truck, view, score, finish, `netState`/`applyNet`, `modeAuthority`); the Races screen's Mode list with the ported modes (filter, locked track, length setting, locked weather, GO short of trucks, Settings beside Mode), goRace's rules, the race (`openmetalcrush` `race_mode`: the board, messages and sounds, labels and colours, the finder, Time Attack's laps, splits, ghost key and Hall of Fame on leaving), results (score as points, no Hall of Fame), rooms (the owner's mode set by `roomMode` and adopted, its state over race-loader.js's wire, the authority taken over, the team channel). OpenMTM2's track-kinds, Time Attack, Race & Rumble, team-pick, fill-grid, mode-list and Race & Rumble wire tests ported; `omc-sim/tests/extensions.rs` runs the chase and the classic teams on TPARK's recorded init. Work package C coded, awaiting user test: Freestyle (`omc-rules` `extensions::freestyle`, freestyle.js: the judge's seven categories, moments, combos, deductions, weights, Trick physics' strengths held to their limits; `freestyle_race`, race-loader.js `FREESTYLE`: the payload, the board, the moments announced with YeeHaw, the result time and the Winner's Circle's score to one decimal and its breakdown under the table, `winners::ResultRow::score_text`, `detail`; `omc-sim` `extensions::freestyle`, freestyle-session.js, and `extension_sim_rules` on the session's rules for every physics model; OpenPhotex's trick.ts was ported already); a mode that does not keep the track's race brings its own (`race_mode::own_race`: no checkpoints, one lap) and ends as a Rumble does. The render side (`omc-render` `extensions`, render/extensions/: `party_scene` with `tint_objects`, `it_marker`, `combat_scene`, `gpu` and extensions.wgsl; `openmetalcrush` `race_scene`; docs/RENDER_HOOKS.md "The extension modes"): Hockey's boards and rails, Soccer's ball walls as glass, the goals tinted over a grey picture, the arrow over the mode's truck (Tag's It, the robber, the chase's suspect), Combat's and Deathmatch's shards, flying shocks, bars and axles, smoke, flames, flashes, sparks, lost wheels hidden, hurt ones wobbling, a wreck's axles gone, the loose wheels as the truck's own tire, Time Attack's see-through ghost; each pipeline built as the track loads and only for a mode that draws it. The map's marks and points in both map styles (a marked truck kept at the edge, team colours, the ball) and its checkpoints hidden where the mode has none; the labels in the mode's colour on every line (name-tag-style.js). The Computer Opponents dialog's team and role picks (`omc-ui` `opponents`, `.opponent-teams`), kept on Done. OpenMTM2's freestyle.test.mjs and the It marker's test ported. Cleanup pass: Combat's, Deathmatch's and Wheels damage's drawing on their runtimes' views (`race.extension`, `SimFrame::wheels`; dev check `OMC_LOOSE_WHEELS=<repair s>` rides Wheels damage on a `--track` race); the extension scene in the rear-view mirror (race.js `renderMirror`: the one scene again) and in replays (the dressing alone, replay.js; `ReplayFile::extension` carries the dress to the Winner's Circle's replay); Hockey's boards and rails are the track's own placed models (`party_scene::board_models`), so they cast and take the sun's shadow as party-scene.js's do; Time Attack's ghost is world.wgsl itself (gloss, pools, the sun's shadow), laid over at 0.35 by the blend constant (a see-through part keeps 0.35, not 0.35 of its alpha); the labels' coloured pieces (B's `combat_race::label_pieces`); the dialog's teams panel scrolls past what fits under the wheel (`.opponent-teams-scroll`). Work package A coded, awaiting user test: Hockey, Soccer, Tag and Cops & Robbers. `omc-rules` `extensions`: `hockey` (hockey.js: the rink read from the puck, the goal frames and their posts, the ice and the shore, the boards cut at the corners; face-off and helicopter spots, goals, own goals, face-offs, the clock and sudden death, places, roles and the computer trucks' aim, the rink's surface, the wire), `soccer` (soccer.js: the pitch from the ball and its four posts, the walls only the ball meets, its tune and driving), `tag` (tag.js: OpenMTM2's and MTM64's rules, the zone's scoring from Options, transfers, ranks, the chase, shadow, cover, flee, ramps, routes round objects, slopes and water, the wire), `cops_robbers` (cops-robbers.js) and `party_race` (race-loader.js `BALL_GAME`, `HOCKEY`, `SOCCER`, `TAG`, `tag64Hud`, `CNR`: the race data with the track's rink or pitch, `prepare_extension_race_on`'s layout of no course, the boards as walls and the face-off starts, labels, colours, map marks and the ball, the arrow's truck, the finder, the result time `extension_result_time_at`, the boards and messages, the wire); `hud::name_tags` (name-tag-style.js). `omc-sim` `extensions`: `hockey` (createHockeyRuntime with Soccer, the special box hooks `special_box`, `special_touched`, `special_walls` in the session's truck and box pairs, `RinkGround` under the trucks chosen before they are made, `extension_rink_ground`), `tag`, `cops_robbers`, and party-common.js's `placeTruck` (`Session::set_truck_down`) and `chaseField`. `openmetalcrush` `party_layout` (race.js: `rinkBoxes`, `pitchBoxes`, the init the mode changes). Rooms carry the four modes' states on race-loader.js's wire. Departure: the chase modes' runtimes draw from their own generator seeded by the race screen (the payload's `seed`) where the JS takes `Math.random`. OpenMTM2's Hockey, Soccer, Tag, Cops & Robbers, MTM64 Tag, wire and name-tag-style tests ported; `omc-sim/tests/party_modes.rs` runs Tag (Farm Road 29's hold and touch, a follower, MTM64's round) and Cops & Robbers on TPARK's recorded init, `party_layout`'s tests Hockey on Breakneck Ridge from the install (the rink, a goal and the face-off, the computer trucks at the puck). OpenMTM2 bugs copied: the rink drops the race's physics rules; Cops & Robbers' labels are one line (docs/OPENMTM2_BUGS.md). Combat, Deathmatch and Wheels damage (B) coded: `omc-rules` `extensions` combat.js, combat-ai.js, combat-debris.js, deathmatch.js, deathmatch-ai.js, loose-wheels.js and race-loader.js's COMBAT and DEATHMATCH entries (`combat_race`: the race data with Deathmatch's spawn spots and starts, the labels and the board in coloured pieces, who is out, the finder, the Crash Damage key's action, the HUD's messages and sounds, the Winner's Circle's lines, both wires); `omc-sim` `extensions` combat-core.js, combat-ground.js (a lost wheel's ground over the truck's own), combat-session.js, deathmatch-session.js, loose-wheels-core.js, loose-wheels-session.js (the mutator beside any mode) and game/spawn-ground.js (`spawn_ground`), at new session hooks: the truck's own ground (`lost_wheels`), the runtimes' loose boxes (listed, stepped and met after the level's, in the box pairs and the chain), `net_own` / `apply_net_own` (`Command::ModeOwn`, `Command::WheelsOwn`, `Advance::mode_own`, `wheels_own`, `wheels`), the mutator's tick, touch, after-step and pit action. The race screen: the spawn ground under the filled grid and Deathmatch's spots, Wheels damage's payload (offline, or a room's rule), race_net's ModeOwn and WheelsOwn both ways, the Crash Damage key (the mode's repair, the pit crew), damage always on in a mode that owns the key, Leave and watch as the mode's quit and watching once out, the coloured board and labels, the dents a repair or a respawn takes out, Wheels damage's board line, names' percent, news, dents and pit repairs. OpenMTM2's combat, deathmatch, loose-wheels, spawn-ground and net-extension Combat tests ported (`omc-sim/tests/combat.rs` on TPARK's recorded init). The lost-wheel ground follows the truck's live pose at every probe (OpenPhotex Rust's neutral `Mtm2Ground::at_pose`, told by `probe_ground`), on 4x4 Evolution's mesh ground too; Hockey's rink ground carries CP4's surface meshes' tire surfaces (`withSurfaceMeshes` over it). `tools/net/rooms-mode-crossplay.sh` plays Combat, Deathmatch and Tag in a room between a hidden OMC and OpenMTM2's own room session, net-race and runtimes under Node, each side owning it once (mode states and each machine's trucks cross both ways). Departure: the runtimes' `Math.random` is their seeded generator. Other games' content: Terminal Velocity, Fury3 and Hellbender levels coded, awaiting user test: `omc-assets` `tv_track` (worker/tv-track-build.js: `drivableTvLevel`, `tvClrWords`, `tileGrid`, `tileRecords`, `binCornerRadius`, `settleTvPlacement`, `tvEditorToFeet`, the level's sky; the heightfield, tiles, ground boxes drawn and solid at the level's own step, the objects where each engine puts them and laid out with a Hellbender level's four copies, the start point, MTM2's trucks, blimp and helicopter), on OpenPhotex Rust's `tv::lvl`, `tv::def`, `tv::nav`, `tv::hb_nav`; `build_track` takes a `.LVL` through its own game's view (asset-worker.js `scoped`); `catalog` `tv_levels` (catalog.js `tvLevels`: the surface levels as "Level (TV/F3)" and "Level (HB)", free roam and fly-by only, no tournament); `addons::detect_archive_game` tells "TV" and "HB" archives by their `LEVELS\*.LVL`; the simulation gets `dirtEverywhere`, no water, the ground boxes' step (`TrackSim::ground_box_step_ft`, race.js `groundBoxStepFt`); the flat sky (track-scene.js `createFlatSky`, `placeSky`): `omc-render` `sky::flat_plane` and sky.wgsl's flat branch, a ceiling fixed in the world that can be flown up to and seen from above, the art fixed to the world, fading into the horizon colour, which is the clear and fog colour (`skyColor`); a weather change keeps the level's one sky. OpenMTM2's tests/tv-levels.test.mjs ported (`tv_track` tests, the real-file ones on ~/games/tv and ~/games/hb). OpenMTM2 bugs copied: a Terminal Velocity level's replay never loads; its dust takes the first tile's tone everywhere (docs/OPENMTM2_BUGS.md). Not built, as in OpenMTM2: tunnel levels, chamber ceilings, Hellbender's cavern, moving terrain, powerups, texture animation, star-field skies. CPR and 4x4 Evolution tracks, cars and physics are ported (Phases 1 to 3). An Evo vehicle's HUD: the gear strip shows its own forward gears and the 4WD indicator (2WD, 4WD High, 4WD Low) sits over it, the Drive Mode key answered in the caption (race.js `driveHud`, race-gauges.js; `TruckFrame::gears`, `transfer`). Its cockpit view has no MTM2 dashboard (race.js `fullCockpit`, `dashMode`): the gauges and that gear strip, the G key going between them and nothing; a CART Precision Racing car the same (`app::dash_mode`). An MTM truck's art brings its Community Patch 3 normal map and occlusion (`<stem>_N`, `<stem>_AO`; truck-build.js `loadNormalMap`, `loadAoMap`; `truck::build_truck_render`), so a truck's records and shiny faces are masked by the normal map's alpha as OpenMTM2 masks them (GMC1500TT.POD's window net was mirroring the sky white). A blended part's opaque texels drawn again as a solid that writes depth (track-scene.js `SOLID_TEXEL`; `track_scene::blended_solid`), which an Evo 2 add-on whose every group is see-through needs (HumEVsRE.POD's Hummer). A truck naming a file no mounted archive has says so once in the race's chat box or caption and the log (`TruckRender::missing`, `truck::missing_notice`; not in OpenMTM2, docs/OPENMTM2_BUGS.md). |
| 8 | Release: macOS arm64 app, Windows x64 build | coded; signing waits on a Developer ID: `tools/release/package-macos.sh` (the .app, ad hoc or Developer ID with the hardened runtime, notarised when a notary profile is given), `tools/release/package-windows.sh` (cargo xwin, static C runtime checked, icon and version information from `build.rs`), `.github/workflows/release.yml` on version tags, `docs/RELEASE_NOTES.md`; the bundle finds `POD.INI` beside the `.app` (`game_folder::exe_candidates`) |

## Imported extensions

OpenMTM2's docs/EXTENSIONS.md, "Imported extensions", says what runs and where; the rules here are the same. In place of
its modules: `omc-rules` `extensions/format.rs` and `mutators.rs`, `omc-assets` `extension_store.rs`, `omc-sim`
`imported_mutators.rs`, `omc-ui` `panels/extension_manager.rs`. The sandbox is `crates/omc-script`; OpenMTM2 loads that
crate as WebAssembly, so after changing it run `tools/vendor-script-wasm.sh` to renew OpenMTM2's copy.

**Checked:** `crates/omc-assets/tests/extensions.rs` drives a race with MTM Drivetrain under the MTM1, MTM2, OpenMTM2 and
CP4 physics, within 1e-6 (relative) of OpenMTM2's trace (`tools/extension-trace.mjs` makes it).

**Different here:** Import takes `.POD` and `.EPD` files, not ZIPs, as the POD manager does. Archives are read where they
lie, so Remove takes one off the list and leaves the file on disk.

## How the simulation is checked

`tools/sim-traces.mjs` runs OpenMTM2's own session (`createSession` in `src/worker/sim-worker.js`) headless in
Node on the reference tracks (TPARK, SNAKE, CIRC5, DEMO, ZO0NKITC, BEAVER, CHICAGO, LIBCITY) under the OMTM2, MTM2
and CP4 physics, TPARK also under 4x4 Evolution 2's with MTM2's trucks, and on the other games' tracks with their own
vehicles under their own physics: Aspen and The Hill (Evo 1), Quarry and Desert (Evo 2: object paths, track scripts,
AI lines, rocks and decks, trees) and Laguna Seca and Michigan (CPR: road layer, walls, centreline, CART.EXE's
autopilot). Each is a 60 s race of the full grid on autopilot at Professional. The other games' folders
(OPENMTM2_GAMES/evo1, evo2, cpr) are added beside the MTM2 install as OpenMTM2's POD manager adds a game folder. Each case is the session's init payload
(exact bytes), every truck at 10 Hz, and the same race with every start moved 1e-9 ft (`envelope.json`); a second session from the written JSON must replay the same trace, so a
fixture holds everything the session reads. The fixtures come from local game files and are never committed; the
current ones were recorded from OpenMTM2 98ea29a.

`omc-sim` builds its session from the same init and is compared with `omc_sim::trace`: sample by sample over the
opening seconds (position, angles, velocity, course segment, checkpoint, laps), then as a race over the whole run
(checkpoints passed, fastest lap). The divergence finder names the first quantity that leaves its bound.

The two sessions agree to the last bit only until a libm last-bit difference (Rust's platform `atan2`, `tan` against
V8's) flips a near tie in a contact, after which trucks in a pack diverge chaotically. OpenMTM2 against itself with
starts moved 1e-9 ft diverges at the same moments and by as much, so the tolerances are set from that envelope: sample
by sample through the 2.5 s countdown, then checkpoints within 35 percent (at least 6) and the fastest lap within 10
percent. The new physics' cases hold to the same bounds; on MICHIGAN-cpr OpenMTM2's own envelope misses the fastest-lap
bound (54.9 s against 49.1 s, the first lap closed by another car), so that figure is chaotic there too. On 4x4
Evolution's rocks and decks the JS reads each truck's ground below its live height while the step and the post-step
move it; Rust cannot read a state a call is changing, so `omc-sim` gives each probe the height it had (see
`post_step_below`), which keeps the Evo cases as close as the MTM2 ones. Rust runs the cases 2 to 6 times faster than Node. The sim is
f64 like JavaScript's numbers, with heights kept as the f32 they are stored as; no JavaScript number emulation.

## OpenMTM2 changes since the tracked release

Silent updates to v0.7.5, ported under the same version:

- **936524d, no CP4 capacity limits:** done.
  - Every track is listed (no 2,048 cap in `catalog.rs`).
  - Tracks of two games with one file name each have a key (`catalog.rs` `key_tracks`; OpenMTM2 `shared/track-files.js`).
  - A track past CP4's counts keeps every object, checkpoint, top-crush car, mover, ramp, placed truck, backdrop, AI
    course and segment (`level::cp4_limit_warnings`), and is no longer refused past 100 checkpoints.
  - Vegetation keeps every species, tree and clump (`level::with_veg_checks`); broken ground-cover tile entries are
    still dropped. OMC had never ported the old vegetation trimming, nor that tile check.
  - Under the CP4 physics every surface box counts and every trunk near a truck collides (`omc-sim` session: the
    first 64 surface boxes and the nearest 24/128 trees are gone).
  - The warnings are said on the race screen in the language's wording, with the 14 new Spanish strings.
  - This also closes a gap: the track build's notices are now said as the race starts (`App::attach`, not in the
    demo), as race.js does. These are a missing `.CL0`, the waterfalls, the looping sounds and the v6 `Track format:`
    warnings, which OMC had built and never shown. They are now `omc_rules::strings::Notice` (`{ text, args }`), not
    English strings.
- **0a7455a, CP4 beta 0.54 hotfix 2 physics (OpenPhotex 1.7.6):** done, in the simulation and in the drawn pose.
  - OpenPhotex's Rust port is 1.7.6: `openphotex-sim` `cp4::kf_shape` (the 16.16 pose, the swept grid, the parts and
    caps, the surface velocity, the swept and inside tests, the entry trackers), `truck_tri`'s surface velocity and
    entry side, the contact velocities in the truck state (`set_contact_vel`, `set_support_vel`) that the hull solver,
    the bottoming and the push read, and `StepContext::v6_world`, with OpenPhotex's tests ported
    (`tests/sim_cp4_keyframed.rs`). A keyframed shape is shared by every box of its model and posed in place, its pose
    behind a lock inside the shape (`KfShape::posed`); still shapes are unchanged.
  - The track build keeps each animated collision model's key frames (`model::keyframed_collision_soup`, not a
    top-crush car's), and the init carries them under the CommPatch4 physics with `v6World`. The session poses them
    one tick before each tick's physics while the race runs, restarts their clock on a saved race's load, keeps them
    out of the .SRF surfaces, and replies `Advance::keyframe_clock`. OpenMTM2's tests are ported
    (`omc-sim/tests/cp4_keyframed.rs`, `omc-assets` `model` tests).
  - A computer truck's drag grip (`dragCpuGrip`) now applies only online or on a version 6 (.SI3) world.
  - The drawn pose: every placed animated model is drawn animated (track-scene.js `placeAnimatedObjects` and the
    `parts.morphing` loop of `updateTrackWorld`, in omc-render `keyframed`), and `keyframedOnClock` puts it on the
    session's race clock when the frame has one (`SimFrame::keyframe_clock`, from `Advance::keyframe_clock`, as
    race.js passes `keyframeClock`): the spline over the first 16 frames, frame 0 until the green flag; otherwise the
    morphing loop on the world's clock (straight from frame to frame, 0.5 s a frame without a placement's own time),
    and a top-crush cab at its car's crush (`crush_weights`, from `SimFrame::crush` and a replay's film). The world's
    clock runs on while a race is paused and stops in a paused fly-by, as race.js and fly-by.js pass `dt`; a replay
    has no race clock. Instead of three.js's morph targets per mesh, the placements of a model that share a pose (its
    frame time and crush car) share one copy of its vertices in the track's buffer, into which a compute pass
    (`keyframed.wgsl`) blends the frames' positions and normals when the weights change: the CPU works out only the
    weights, the placements stay in the world's instanced draws (Community Patch 3 shading, every world copy, the
    moved objects' places), they cast with what moves as OpenMTM2's dynamic casters do, and Skip hidden scenery never
    leaves them out (OpenMTM2's occlusion never sees `placeAnimatedObjects`). An animated model flagged as a 4x4
    Evolution forest object is drawn with the placed objects, as OpenMTM2 does. As in OpenMTM2, the drawn pose does
    not read the model's own frame time, so it can run apart from the collision's (docs/OPENMTM2_BUGS.md).
- **7b6a923, CP4 beta 0.54 hotfix 4 (OpenPhotex 1.7.6, a5cc0e2):** done, in the simulation, the cameras, the racing
  line and the CP4 room.
  - Loops on surface models: OpenPhotex's Rust port carries `meshFullSupport` (`register_surface_boxes`,
    `SimBox::surface_box`, `TireState::support_surface`, 8,192 surface boxes). The session marks the surface boxes it
    registers on its own level boxes (the JS's `withSurfaceMeshes` marks the boxes themselves; the Rust ground keeps
    copies, so the marks are copied back) and reports them as indices in the init's boxes
    (`Session::surface_box_sources`, sim-worker.js `surfaceBoxSources`). OpenMTM2's own rule: under the OpenMTM2
    physics on a track not made for CP4, the init's `surfaceTriangles` (`omc-assets` `session`, race.js) gives the
    surface models alone their triangles under CP4's triangle rules; every other prop keeps the game's box. Classic
    boxes clears it and `cp4TrackTriangles` (`race_settings::apply_to_init`, as race.js's `raceRules.cp4Collision`
    test). `cp4_limits::SURFACE_BOXES` is 8,192.
  - Chase cameras: game/surface-models.js is `omc-rules` `surface_models` (`clear_sight`, `LoopView`, `LineHeights`)
    and `omc-assets` `surface_models` (`surface_models_from_build`, a `MeshGround` of the session's surface boxes).
    `ChaseCamera` takes `surfaces` and the truck's `matrix` (`ChaseOptions`), the rig passes them from `CameraWorld`,
    in the race and in its own replays (`ReplayFile::surface_boxes`, kept by the Winner's Circle's replay; a .rpl file
    has none). `MeshGround` no longer wraps on a world of 0 ft (the JS's `NO_WRAP`).
  - Racing line: `race_line::race_line_points` is hotfix 4's closed line through the straights' ends (type 1 entries,
    at most 512 points, 128 pieces a line, sampled twice round the course), its heights from `LineHeights` over the
    surface models and the drawn ground (`track_scene::race_line`, `line_straights`).
  - CP4 room: the host's 0x0e 9 during the results barrier ends it with `cancelled` (`LegacyEvent::Results`,
    `RaceNews::Results`); the race then finishes the link and goes back to the lobby without results (`app.rs`).
  - Tests: tests/cp4-054-hotfix4.test.mjs is `omc-assets/tests/cp4_054_hotfix4.rs` (the session and the mesh),
    `omc-rules` `surface_models`, `cameras` and `race_line` tests (with tests/race-line.test.mjs), and `omc-net`
    `legacy_session` (the cancel).
- **8719536, no tire track on a loop's wall or roof:** done. `omc-rules` `tire_effects::track_contact`
  (game/tire-effects.js `trackContact`): a tire lays a track only when its tread lies within its radius of the floor
  under its hub, in the rich effects (`race_effects`, against the deck or drawn ground, `bareGround`) and the classic
  ones (`classic_effects`, against the terrain). OpenMTM2's rich effects look for a drivable mesh under the hub first
  (race.js `viewMesh`, `meshUnder`), which OMC's effects do not have yet (a gap from before this change): on a track
  made for CP4's meshes a tire on a mesh deck high over the ground lays no track in OMC.
- **37417d8, smooth frames at 60 Hz:** done, as three parts.
  - `omc-rules` `draw_time` (game/draw-time.js `drawAlpha`): a tick that has not reached the frame's time is carried
    on along its last step, one step at most (`interpolate_pose` takes an alpha to 2, truck-object.js), not while
    paused, frozen, finishing or older than `DRAW_STALE_MS`; the keyframed models' clock keeps with it (`drawAheadS`).
    OMC keeps its own short wait for the tick its controls just woke (`SIM_WAIT_MS`, 4 ms): OMC draws the tick of the
    frame itself where OpenMTM2 draws the answer to the frame before, so without the wait a tick is a frame old
    (measured hidden on TPARK at 60 FPS, `OMC_BENCH_FPS=60`: up to a third of the frames then drew a tick more than a
    step old; with the wait, none or one in a run). The carry takes what the wait still misses.
  - `frame_limit::frame_time` (render/frame-limit.js `frameTime`): with V-sync on a frame is timed by the refresh it
    is drawn for, which a native window is not given: `frame_limit::refresh_time` (OMC's own) takes the last frame's
    time on by the whole number of display refreshes (the monitor's rate, asked once a second) nearest to the time
    passed. The race's `dt` and the trucks' place follow it; the FPS counter and the harness keep the real times.
  - The FPS graph (`omc-ui` `fps_counter`): a frame within `FPS_BAR_SLACK_MS` (1 ms) of 60 or 30 FPS reads as under it.
  - Dev switch: `OMC_BENCH_FPS=<n>` paces a `--bench` run at n frames a second.
  - Under the Frame rate limit (the user's report, 2026-12-03: limited to 60 the graph was all yellow while the race
    ran smoothly), two OMC changes. The loop wakes `frame_limit::WAKE_EARLY_MS` (4 ms) before a frame is due
    (`sleep_ms`) instead of OpenMTM2's 1 ms (`nextDelay`): the run loop's timer wakes late by up to a few ms
    (measured hidden on TPARK at 60 FPS, V-sync off: with 1 ms a quarter of the frames came over 17.67 ms, 15 and 18 ms
    apart; with 4 ms all within 0.15 ms of 16.67). With V-sync on the frames come a whole number of refreshes apart
    (60 FPS on this machine's 165 Hz display: 18.18 ms three times in four, then 12.12 ms), so the FPS counter takes
    `frame_limit::counted_frame_ms`: a frame on the refreshes either side of the interval counts as the interval, one a
    refresh or more off as it came (`App::counted_dt`, the race's and the replay's counter). OpenMTM2 reads the same
    refreshes the same way (docs/OPENMTM2_BUGS.md).
- **ea13920, CP4 rooms after mixed races 2 to 5 (reply_to_kmaster_online_rooms_7.md; server protocol 0.4.4):** the
  network part done. The commit's other half (OMC's bug list fixed in OpenMTM2) is OMC's own work already.
  - 0x0b's checkpoint is the one just crossed: `NetEvent::Split` carries both `next` (the room protocol) and `crossed`
    (`net_race` `heading`, the index before the pass); the classic link sends and reads `crossed`
    (`RaceOut`/`RaceEvent::Split`), and `omc-sim` `remote_split` checks a `crossed` against the truck's own index, a
    `next` against the one after it.
  - The results barrier (`legacy_session` `barrier_tick`) sends our 0x18 on every tick, the first at once, even when
    every other result came first; the tick on which the last is in is the last copy. Cancelled or closed, nothing is
    sent.
  - The host's 0x0e 9 in a CP4 room cancels the race whenever it comes (no `results_waiting`); the race screen leaves
    for the lobby at once with no results (`NetFrame::cancel`, race.js `netCancelled`).
  - 0x11 9 to everyone at the race release (`LegacySession::released`, after the sync or CP4's load barrier).
  - Rooms: "A CP4 room" ticked whenever it is shown (rooms.js); a CP4 relay room's code and Copy invite on the
    Multiplayer screen (`GameCtx::net_room`, app/net.js `netRoom`); the race chat's limit by the session's kind, so
    a relay room's lines are 81 characters (chat.js `chatMaxFor`).
  - `mtmnet` `check_client`: a message type that is not text is refused (server 0.4.4; fixtures regenerated).
  - Not needed in OMC: room-session.js's held notices (OMC's room session queues its events, polled after creation).

- **Realistic car crushing (`realistic_crush`, OpenMTM2's docs/VISUALS.md "Crushed cars"):** done. `omc-rules` `car_crush` and
  `crush_effects` are `car-crush.js` and `crush-effects.js`, and a test holds them to the same figures. `openmetalcrush`
  `crushed_cars` gives each car a model of its own whose vertices the renderer is sent (`omc-render` `Keyframes::live`),
  so shadows, mirrors and ray tracing see the dents. The bits and dust are drawn with the extension modes'.
- **Destructible trucks (MTM2.2 `.TRK` and the older `.TR2`, OpenMTM2's docs/DESTRUCTIBLE_TRUCKS.md, not in a release yet):** done. `omc-rules`
  `truck_files` and `truck_parts` (the hinge turn, the crush), `omc-sim` `truck_parts` (when a part hangs and comes
  off), `openmetalcrush` `truck_damage` (the pose) and `loose_parts`. Departures, all in drawing:
  - The parts are vertices and indices of the one body mesh, not models of their own. A part that is off is folded to
    its pivot in the body's buffer, and a loose one is drawn from its own range.
  - Loose parts, as loose wheels, are not in the sun's shadow maps. With ray tracing they are in the rays' scene as
    built, without their dents.
  - Flags (`omc-rules` `flag_cloth` and `flag_sheet`, `openmetalcrush` `truck_flags`) are drawn with the bars and shocks (`omc-render`
    `truck_parts`), so like those they are not on Time Attack's ghost and not in the rays' scene.
- **A truck's own engine sounds (`.TR2`):** done, with the switch (`omc-audio` `truck`, `omc-rules` `sound_model`
  `EngineSounds`).
- **CP4 beta 0.55 hotfix 3 (OpenMTM2's docs/CP4_EXE_ANALYSIS.md 25, not in a release yet):** done in both games: Modern
  Ramps (`openphotex-sim` `cp4::modern_ramp`), Rumbles in tournaments (`omc-rules` `tournament`), cockpit shadows
  (`omc-render` `shadows::cab_fit`), `BACKLIT`, the helicopter's own rotors and the network version 0x3406. Departures:
  the cab's shadow map is also used with ray-traced sun shadows and in the headset, which OpenMTM2 has not.
- **OMC features OpenMTM2 still lacks (2026-12-23):** hardware ray tracing (no browser has it), screen-space reflections,
  temporal upscaling, the realistic sky, clouds and water, the PBR material layers, and Combine roof lights.

## OMC fixes to ported behaviour (2026-12-03)

- **The helicopter on surface models (629cb0c with 7b6a923):** the user's report (the helicopter set the truck down
  on the terrain under a track's drivable surfaces) came from the 0.7.5 b4 build: it had 629cb0c's `course_ground`
  and `flight_ground`, but its OpenMTM2 physics gave only a CP4 track's models their triangles, so on any other track
  the surface models (props with a .SRF) were no meshes and the helicopter asked the terrain. 7b6a923's port (above)
  gives them their triangles and `tri_meshes` (`surface_triangles`), and with it the helicopter's ground. Checked
  against OpenMTM2's own session on the recorded inits (CHICAGO-omtm2, ZO0NKITC-omtm2: the same spot and rest height
  for every trial flight). Tests: heli-flight.test.mjs's two 629cb0c tests in `omc-sim` `heli_flight`, and
  `omc-assets/tests/cp4_054_hotfix4.rs` (a truck beside a surface model's deck is set down on it under the OpenMTM2
  physics on any track and on a CP4 track and under CommPatch4's; on the terrain under MTM2's, as in OpenMTM2).
- **Tab shows the map (bindings.js `map: ["Tab", "KeyM"]`):** egui-winit reports every Tab as consumed (for its focus
  change), so the race never saw it and only M worked. The panels now keep Tab only while an egui text field has the
  keys (the chat box, where Tab turns it to the team as in ui/race-chat.js) or a panel blocks the game
  (`panels::egui_takes`). The menus' own Tab (`screens::menu_key`) now arrives too.
- **MTM2's blimp (game/blimp.js, race.js):** ported (`omc-rules` `blimp`): GOODY.BIN flies the course over each
  straight's start on Circuit and Rally tracks at detail level 2 or more, drawn with the trucks at the world copy
  nearest the camera, hidden in the BlimpCam, with blimp2.wav's hum; not in a fly-by or a replay, as in OpenMTM2.
  OMC's own switch (not in OpenMTM2): Options, Advanced, MTM2, "MTM2 Blimp" (`Settings::mtm2_blimp`, on by default).
  Unlike OpenMTM2 it also clears the drivable surface models of a version 6 track (docs/OPENMTM2_BUGS.md).
- **HUD text size (OMC's own, not in OpenMTM2):** Options, Advanced, 50% to 150% (`Settings::hud_text_size`); the
  version mark keeps its size (docs/OPENMTM2_BUGS.md).
- **The language everywhere, at once (strings-store.js, options-panel.js `use`):** the user's report: Spanish
  reached only the HUD, Options and the pause menu, and only after a restart. Two causes. The bitmap menus had no
  message table at all (`MenuContext` carried none and every screen drew English literals), so the menus, their
  dialogs, the loading board and the app's alerts stayed English. And the table was built once when the window
  opened (`UiPanels::new`); `Shell::reload_strings` was never called, so a new language waited for the next start
  (the `.LOC` wording was never loaded either). Now `omc_rules::strings::StringsStore` holds the table in force and
  what it was made for; `Shell::sync_strings` makes it again after every panel pass when the language or the wording
  changed (Options, Setup, the console's settings commands; the archives changing reads the `.LOC` again), so every
  panel, the HUD and the screens read it from the next frame. The screen under the dialog is made again
  (`Menus::refresh`, options-panel.js `redraw`), and the replay and the free camera take the new table. Every screen
  writes through `ctx.t`/`ctx.tr` with OpenMTM2's English tags (the frame's title, labels, bar and corner buttons,
  the message boxes' buttons, the Monster Manual's text, a `{product}` text found under OpenMTM2's wording), and the
  loading board's messages and info lines, the native file dialogs' titles and the app's alerts (Import and Export
  game saves as options-panel.js words them) too. es.json gains the OMC-only strings (44: the Quit question, the
  desktop wording of Options, Setup and the POD manager, the ordinals 9th to 16th, the About line). Left in English
  as in OpenMTM2: game data (track, truck, driver names, the install's .TXT and TRN descriptions), the classic
  session's chat notices, `Default` (es.json's own wording); and the Monster Manual's OMC-reworded paragraphs (72 of
  182 texts have no Spanish entry yet), and the race console's command answers (OpenMTM2 translates them; the
  console's commands get no table yet). Tests: `strings` (a language change takes effect at once), `screens` (a
  sample of screens in Spanish, a switch between two frames of one screen), and the drivers, drag event, tournament
  and Connect screens' own.
- **A 4x4 Evolution vehicle's lamps (foreign-truck-build.js `evoLights`, truck-object.js `createEvoLampGlow`):** a
  player's report: Evo 1 and 2 vehicles showed no lamps. OMC's `foreign_truck::evo_truck` left the TRK's lights out,
  so they had no lens, beam, headlight pool or Headlights key, and the lens groups' glow (game/truck-lights.js
  `evoLampLights`, `evoLampLevel`, `evoLampFacing`, `EVO_LAMP_PASSES`) was never ported. Now the lights and their art
  are built (`evo_lights`), and each lens group paired with a light is drawn again over the body, added to the picture
  at its brightness (`track_scene::evo_glow_groups`, `race_looks::evo_glows`, renderer `LampGlow`, world.wgsl's glow
  instance). Unlike OpenMTM2, whose glow shares the body's geometry, the glow does not follow a dented panel. Tests:
  `truck_lights` `evolution_lamp_groups_pair_light_and_glow`, `omc-assets/tests/evo_lamps.rs` (Evo 2's TRUCK.POD).
- **A 4x4 Evolution vehicle's fitted parts and engine counters (both games in one pass):** the body's part groups follow
  the TRK's stock parts through PARTS.TXT (`foreign_truck::evo_truck`, `evo_models::decode_smf_model_kept`, OpenPhotex
  `evo_group_drawn`; OpenMTM2 docs/EVO2_EXE_ANALYSIS.md 6.8). The four counters are `omc-rules` `evo_engine` (game/evo-engine.js),
  drawn by `race_hud::engine_hud`. Tests: `evo_engine`, `omc-assets/tests/evo_part_groups.rs`.
- **Community Patch 4's Hood view (game/hood-eye.js):** `cameras.rs` `cp4_hood_eye`, `TruckRender::hood_eye`; view 20 for every
  truck, an Evolution vehicle at its own eye. In replays too (`replay_views`).
- **Sunrise and Hill Following's Balanced (PRs #66 and #71, 2027-01-01) are in both games:** OpenMTM2 `game/weather.js`
  `sceneWeather`, `game/lighting.js` `morningSun`, `game/cameras.js` `balancedHill`. At Sunrise OpenMTM2 draws Dusk's sky art
  as it is painted, where `light_rig::sky_shade` halves it.
- **Only in OpenMetalCrush so far (2027-01-02):** the sun's and moon's new discs and glare (PR #66), and the separate crash and
  suspension sounds, the new mix and Evolution 2's recordings (PR #64).
- **Low cars' chase camera (cameras.js `CAMERA_LINE_FT`):** `cameras.rs` has the same line, starting at least 5 ft over the
  ground, with the same test in both. The dust's shadow read fixed in OpenMTM2 at the same time is WebGL's alone.
- **Each view's tilt and wheel zoom kept (race.js `keptTilt`, `createCameraLook`'s `saved` and `onZoom`):** a
  player's report: the wheel's zoom started afresh every race. OMC never read or wrote `settings.cameraTilt` and
  `settings.cameraZoom`. Now the rig takes them at the start (`CameraRig::keep`) and gives back what the keys and the
  wheel changed (`take_kept`), written 0.4 s after they rest, at the race's end and when the window closes
  (`App::keep_camera`). Tests: `camera_rig` `each_views_tilt_and_zoom_are_kept`, `race_settings`
  `views_kept_values_round_trip`. The same report's view forgotten between races is an OpenMTM2 bug with the short
  camera cycle (docs/OPENMTM2_BUGS.md), changed here.

## OMC's own: Kpodman lite (based on KPodman 1.1.1)

Not in OpenMTM2. The POD manager's Kpodman lite button opens the game folder's `pod.ini` (the folder holding
`POD.INI` that the POD manager lists) in a port of KPodman 1.1.1's main window (`~/dev/KPodman`, by Juan Pablo Utreras
"Kmaster", Apache-2.0): Mounted PODs in `pod.ini` order and the PODs found under the game folder (by the folder
depth) and the extra POD folders, each row with its System, conflict, track and truck groups in KPodman's colours;
<< Add, Remove >> (and double-click), Up, Down, Refresh, POD Lists, live filters; File (Export POD List, Close), Tools
(Refresh, Restore Stock PODs, Restore Minimal Stock PODs, Sort Mounted PODs, POD List Manager, Preferences), Help
(About Kpodman lite); the POD List Manager (saved lists, Import pod.ini..., its own Add..., Add current POD files,
Always include minimal system PODs, Use This List) and Preferences (folder depth, extra POD folders, sort, the minimal
and full system POD lists; 4x4 Evolution folders use their own set as KPodman's `SystemPodPolicy`). Left out:
registry info, the POD limit and its presets, keep on top, the main window's Add..., Open game folder, Open, Save,
Save as `pod.ini`, Save and launch, Save and exit, Fonts & Settings.

- Leaving with changes asks "Save changes to pod.ini?": Save copies the old file to `pod.ini.bak`, writes the new one
  in KPodman's format (the count line, one path a line, UTF-8, CRLF, no BOM) and mounts the archives again as Reload
  POD.INI does (an archive the POD manager had unmounted comes back, and the confirmation names it); the menus read
  the new catalogue. Don't save drops the changes; Cancel stays. Use This List fills Mounted PODs and is saved the
  same way.
- The archives OMC needs (told by the files they hold, `mounts::REQUIRED_ROLES`) cannot be removed, and a list without
  them is not saved.
- Tracks and conflicts follow OMC's track rules (Community Patch 4 2.0.52.4's, as `omc-assets` catalog lists tracks):
  every `.SIT`, `.SI2` and `.SI3` is a track of its own, known by its file name with the extension. There is no
  2,048-track warning, and MONSTER.EXE is not read.
- Preferences and saved lists are `kpodman-lite.json` in the settings folder; on the first run KPodman's own
  `preferences.json` is imported when there is one.
- `POD.INI` reading (`omc-assets` `pod_ini`, `install::find_listed`): a file written one path a line keeps a path
  with spaces whole, and an absolute path (the extra POD folders' archives) is mounted where it lies. Files without
  either read as before.
- About Kpodman lite (Help) follows KPodman's About: "Kpodman lite", "Based on Kpodman 1.1.1", what it is, its author,
  then "openmtm2.github.io" above KPodman's "www.mtm2.com", and the licence. OMC's own About screen is unchanged.

Code: `omc_rules::kpodman_lite` (the rules, pure), `omc_assets::kpodman_lite` (discovery, what each POD holds through
OpenPhotex), `omc_ui::panels::kpodman_lite` (the windows), `crates/openmetalcrush/src/kpodman_lite.rs` (the disk).

## OMC's own: hardware ray tracing (desktop)

Not in OpenMTM2 (WebGPU has no ray queries). On a card that traces rays, the sun's shadows, the reflections on the
water and in the puddles, the ambient occlusion and the lamps' shadows and beams can each be traced in place of
OpenMTM2's way of drawing them; all off by default, settings `rtShadows`, `rtReflections`, `rtAmbientOcclusion`,
`rtLampShadows` (kept in the settings JSON, which OpenMTM2 leaves alone). Off, the picture is OpenMTM2's. See
`docs/RAY_TRACING.md`. "Ray-traced vegetation shadows" (`rtVegetationShadows`, on by default) goes with them: off, the plants
and trees stand in no ray's way but the reflections'. "Vegetation shadows" (`cp4VegetationShadows`), for the shadow maps,
is in both games.

Code: `omc_render::rt`, `shaders/rt.wgsl`, `rt_shade.wgsl`, `rt_texels.wgsl`; Options' Ray tracing rows in
`omc_ui::panels::options`.

## OMC's own: what a frame leaves out

The picture is OpenMTM2's but for the last two. `docs/RENDER_HOOKS.md` has where each is made.

- The mirrors', the replays' and the headset's pictures draw only what is in their view. OpenMTM2 needs no code for it:
  three.js culls each mesh for each camera.
- A version 6 track's own ground on the 8 ft grid (without "Smooth terrain") is drawn in chunks of 1,024 ft with a coarse
  level beyond 2,400 ft; OpenMTM2 draws it whole, two million triangles.
- "Realistic water" mirrors grass only within 150 ft of the eye; its waves blur what is farther.

## OMC's own: realistic sky and volumetric clouds (desktop)

Not in OpenMTM2, whose sky is the game's painted dome. Realistic sky puts a sky worked out from the sun and the air
in the dome's place, with the sun's or the moon's disc and the stars, and with Cloud quality the weather's clouds over
the land; the water, the puddles, the waterfalls and Community Patch 3's shiny materials mirror it, and the lens flare
dims as the clouds hide the sun. Off by default, settings `realisticSky` and `cloudQuality` (kept in the settings
JSON, which OpenMTM2 leaves alone); a track with a flat sky or none keeps its own. Off, the picture is OpenMTM2's. See
`docs/SKY.md`.

Code: `omc_rules::sky`, `omc_render::real_sky`, `shaders/sky_model.wgsl`, `sky_passes.wgsl`, `sky_dome.wgsl`,
`sky_noise.wgsl`; Options' Sky rows in `omc_ui::panels::options`.

## OMC's own: realistic water (desktop)

Not in OpenMTM2, whose Reflective water needs no second view of the scene (user 2026-12-13). With Reflective water on,
Realistic water mirrors the world drawn mirrored in the water's plane (the pass of MTM2's own Water reflections, with
its smaller pictures), broken up by the waves and blurred as the water is rough, in place of the screen-space or
ray-traced reflections and the land in the water; the crests glow toward a low sun, the water is clearer, the bed takes
the light the waves focus on it, and foam runs in to the shore. Setting `realisticWater` (kept in the settings JSON,
which OpenMTM2 leaves alone), on by default (user 2026-12-13): with Reflective water on (High, Max, Setup's Enhanced)
the water departs from OpenMTM2's unless it is switched off; the game's own picture, the default, is untouched. Off, the
picture is OpenMTM2's. See `docs/WATER.md`.

Code: `omc_rules::caustics`, `omc_render::water_surface` (`SurfaceInputs::realistic`), `shaders/water_real.wgsl`,
`water_bed.wgsl` (`WATER_BED_REAL`); Options' Realistic water row in `omc_ui::panels::options`.

## OMC's own: the menus on a pane in the headset

Not in OpenMTM2 (user 2026-12-12, 2026-12-13). In OpenMTM2's headset the menus stay on the flat screen. Between races
the player gets a VR Lobby board of its own (`src/game/vr/vr-lobby.js`, `lobby.js`), and after a race a Winner's
Circle board (OpenMTM2 `docs/VR.md`, "Menus" and "Between races"). Loading, the pause and the VR options are boards of
their own as well (`src/game/vr/vr-menus.js`). In OMC the game's own menus hang in the headset instead. The screens,
the loading screen and the panels (Options, the POD manager, the dialogs) are on a pane 1 m high, 1.6 m ahead of the
calibrated head, over the idle stage's grid. It is the picture the window shows on the desktop. See `docs/VR.md`, "The
menus' pane".

- Each truck preview is a window in the pane with the preview's world behind it, seen in depth with both eyes. That
  covers Driver Check-in's and the Garage's truck, Race Select's track, and the Winner's Circle's crowned winner and
  second place. The world is scaled down so the subject fills the window as on the desktop, and the head can look
  around it. The Winner's Circle's second place, a still drawn once on the desktop, is live there as well.
- Either controller's laser is the mouse: it points, and its trigger clicks and drags. The thumbstick scrolls as the
  wheel, A or X is the menus' Accept and B or Y their Back. A thumbstick click recenters. The keyboard and a gamepad
  work on the menus as on the desktop.
- The race's pause menu, Options, the console, GOLD's prompt and the chat box are on the same pane over the race, in
  front of the seat with the race behind them. While it is up nothing drives, the HUD's boards are hidden, and the
  lasers point. A trigger or button still held from driving does nothing on it until let go. A presses the pause
  menu's button with the focus and B resumes, as a gamepad's do. The pause menu there has Leave VR, which leaves the
  headset with the race still paused, and no Instant replay, whose film is drawn for the window only.
- Options' Headset tab, racing in the headset, has the VR Options board's seat rows for the truck being driven: Seat
  forward, Seat height, Seat sideways (`SEAT_LIMIT_FT`, steps of `SEAT_STEP_FT`) and Reset seat. The board's other rows
  were already the tab's.
- egui is drawn larger in the headset (`vr_pane::pane_zoom`): the pane is at most 720 points tall, so the panels read
  as well there as on a monitor.
- Gone from the headset: the VR Lobby, the Winner's Circle, Loading, VR Pause and VR Options boards. The Recentre
  view row is the thumbstick click and the Recenter key; the View row is Options' View and the camera key.
- The start videos (and any other menu video) do not play in the headset: they end at once and the menu music
  starts.
- Leaving or entering the headset in the menus reloads the screen's preview for the new view. Doing it mid-race loads
  the race's graphics again for the other picture (the eyes and the window take different pipelines and targets):
  the race holds still for that moment, and the tire tracks laid so far are gone. The race keeps its track's scene
  for this while a headset can be entered or left (`App::kept_load`, `race_follows_headset`).

Code: `crates/openmetalcrush/src/vr_pane.rs` (the pane and the lasers), `menu_preview.rs` (the windows),
`screens.rs` (`vr_pane_input`, `vr_pane_draw`), `app.rs` (`pane_up`, `race_pane_input`, `race_follows_headset`),
`pause_menu.rs` (Leave VR); `omc_render::xr::XrPane`, `xr/overlay.rs` (the pane's pictures and the windows' depth
mask), `renderer_xr.rs` (`draw_menu_pane`, `draw_panels_pane`, the windows' passes). OpenMTM2's lobby and board rules
are still in `omc_rules::vr::lobby` and `omc_rules::vr::menu` (with `controls::xr_menu_input`), unused.

## OMC's own: the headset's HUD boards painted on a thread

OpenMTM2 draws its VR HUD boards from the flat race's canvases (`src/render/xr/vr-hud.js`). OMC paints them on the CPU
(`vr::RgbaCanvas`), which took up to 7 ms a board in a debug build, on the frame: enough to miss a headset's frame
(user 2026-12-13, "stutters really badly throughout VR"). A board is now painted on a thread of its own
(`vr::HudPainter`), the newest text winning, and shown when done. The hitch log (`logs/hitches.txt`) records a headset
frame that came twice as late as usual and at least 20 ms after the one before, and how long the runtime held it in
`xrWaitFrame`.

## Gaps closed in the tracked release

- **Ploughed snow and the hollows a crash leaves (render/tire-tracks.js, tire-effects.js `pressBody`):** done. A rut
  laid in snow deeper than `PLOUGHS_FT` carries the bare ground and how deep the snow settles at each point, and is
  drawn as OpenMTM2 draws it: a packed floor with the tread pressed in it; either side a ridge, its outer slope and its
  inner face (`PLOUGH.lipFt`), the crest at the rim, its back faces culled; the trench between seen through a lid by
  parallax, its walls leaning and never narrower than the tire's shoulder, its rims ragged, less of the sky seen the
  deeper it goes; thin snow pressed flat and a mix between. Over a rut's oldest eighth the ridges settle and the floor
  rises. All of it is drawn from one map of the ploughed snow about the eye (`PLOUGH_MAP`: 2048 points a side a quarter
  foot apart, half floats, drawn again by OpenMTM2's rules, `omc-rules` `ploughed_snow::PloughMapClock`), so ruts that
  cross make one snow; beyond it each rut is drawn by itself (`trackSnowTone`, `wallLit`), the two blended over the
  map's last 6%. A truck's body under the snow's surface (`race_effects` `press_body`: `snow_scour` `body_in_snow`,
  `scour_steps`) lays hollows in a ring of 8192, each a patch of 4 by 4 points drawn into the same map, its drag lidded
  as `scourLid` lays them and drawn by itself beyond the map, filling in as the ruts do; a replay's film lays them as
  the race did. Ploughed snow is drawn only where the ground shows snow (`snowLine`, the ground's own reckoning) and lit
  as the snow beside it (the ground's light, sun shadow, puddles' light and fog). Departures: a replay's film keeps a
  ring of its own, as in OpenMTM2, but shares the race's map, drawn from the ring shown and afresh when the film opens
  or closes (OpenMTM2 makes a map with each); OpenMTM2's way without a map (`inRut`, `keepPloughed`: a tire in another's
  snow rut lays none) is not ported, as OMC always has the map. With PBR material layers on, ploughed snow is lit by
  the ground's PBR snow light, as the snow beside it (docs/PBR_MATERIALS.md, "Ruts in soft ground"); with PBR off it
  keeps OpenMTM2's light. An OpenMTM2 bug is copied: a sliding tire's snow rut is
  drawn brighter than the snow, in blocks (`docs/OPENMTM2_BUGS.md`). Cost: on an RX 9070 XT (Vulkan, 2560x1440, high),
  on ALASKA in snow, the world pass takes 0.75 ms (0.34 ms with tire tracks off) from 30 ft over ploughed ruts that fill
  most of the screen, and 0.52 ms (0.42 ms) from 120 ft; the map is drawn again in 0.07 ms (0.17 ms at most, 8100 pieces
  in the ring), about ten times a second. Tests: `omc-rules` `ploughed_snow` (the points across, a hollow's patch, the
  map's schedule) and `particles` (`PLOUGH_MAP`, tests/particles.test.mjs's ploughed trench); `omc-render` `tire_tracks`
  (a rut in deep snow has ridges and ploughs, a hollow is laid with its lids, the shader's numbers are the rules');
  `openmetalcrush` `race_effects` (a body in deep snow leaves a hollow, and one long hollow as it slides).
- **Instant replay's controls (ui/screens/replay.js):** done. The controls' bar along the bottom (`replay_bar`, egui,
  `.replay-controls`' look): To the start, Rewind, Frame back, Play or pause, Frame forward, Fast forward, To the end,
  Slower, Faster, the position slider (moved, the film goes there and stops), the time, the speed ("▶ 1x", "paused"),
  the Truck list ("1. Mark, Bigfoot"), the Camera list (the ten views), Free camera, Free mouse look (Options'
  `replayFreeLook`, kept), Save, Save to classic MTM2 and Close, each button's title its tooltip, every string through
  the message table (all in es.json already). egui's own fonts have no VCR signs, so ⏮ ⏪ ⏸ ▶ ⏩ ⏭ ◀ are painted as
  their shapes. The keys now as replay.js has them: B the free camera (`FlyController`, its keys first, O its list),
  the Names key, the FPS counter key, the arrows turning the chase views round the truck and zooming them
  (`CameraRig::replay_turn`, `replay_zoom`), Backspace to look back; the Camera key and the number keys pick among
  the ten views, and the replay starts in the stored view (one of the ten, Chase Near for the cockpit) on truck 1. The
  View keys no longer act in a replay. The mouse: the wheel zooms the outside views, the free look (not the RaceCam)
  with Free mouse look ticked. The OMC-only S and Shift+S save keys are gone. The names over the trucks, the
  replay's own caption bar (the message font, over the bar) and the version mark lifted over the bar
  (`race_hud::replay_layer`); the FPS counter in the top right; the panels' egui pass (the console) runs over the
  replay. The race's Names mode carries into its instant replay; one from the menus starts with none.
  Tests: `replay` (the VCR, the keys, the free camera, the mouse), `replay_bar` (the controls in order with their
  titles, the Spanish table, the layout), and tests/replay.test.mjs's stock Mud Pie box table as
  `omc-assets/tests/replay_boxes.rs`.
