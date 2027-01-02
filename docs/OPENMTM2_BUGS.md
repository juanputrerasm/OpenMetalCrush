# Bugs found in OpenMTM2 during the port

OpenMetalCrush matches OpenMTM2 1:1, bugs included, until the port is done. Bugs found in OpenMTM2 while porting
are listed here, then fixed in both builds (OpenMTM2 first, then OMC) after the port.

Each entry names the OpenMTM2 source, what goes wrong, and where OMC copies it.

The fixes OMC already made ahead of OpenMTM2 are the entries under Open marked "OMC: fixed". The features OMC added
at the user's request, which OpenMTM2 does not have yet, are listed under New features: port them to OpenMTM2 when its
fixes are done.

## New features

### "Follow the slope": a chase camera that keeps its angle to the truck

- **OpenMTM2:** none; `src/ui/screens/race.js` (`placeCamera`) and `src/game/cameras.js` (`createChaseCamera`) pitch
  the chase views from the horizon, as MTM2 does.
- **What players see:** up a hill the chase camera looks down on the truck's roof, down a hill at its rear bumper; only
  on the flat it has the angle they want (a forum request, 2026-12-06: "similar to Wreckfest").
- **Both games:** Hill Following names are Off, Standard (formerly Classic), Balanced and Aggressive (formerly Advanced).
  Balanced averages the two modes' slope corrections and halves the terrain-preview framing before clearance is applied.
  The existing modes, saved selections and preset defaults are unchanged.
- **OMC (2026-12-25):** now "Hill Following" with Off, Classic (this) and Advanced (`hill_preview`, reads the road ahead;
  PR #47), Advanced by default. In OpenMTM2 too since the same day (`game/cameras.js` `hillPreview`).
- **OMC (2026-12-07):** Options, Cameras, "Follow the slope", on by default and in the OpenMTM2 preset, off in the
  MTM1 and MTM2 classic presets (`settings.camera_follow_slope`, `cameraFollowSlope`). `cameras.rs` `truck_slope`: the truck body's slope along the way the camera looks (its forward
  and right axes, so a camera turned to the side follows the side slope), 0 under 2 degrees (bumps), held to 35, and 0
  while the truck's up axis is under 0.5 (on its side, upside down). `ChaseCamera::update` eases it in at 3 a second
  and takes it off the view's pitch, the floor of the pitch lowered by an uphill slope; the player's tilt, the
  clearance lift and the ground and box rules work on top unchanged. The body's slope, not the terrain's: on a bridge or
  a deck the terrain under the truck is the gorge's. Tests: `the_trucks_slope_along_the_view`,
  `following_the_slope_keeps_the_angle_to_the_truck`, `the_slope_is_eased_in`.

### Ray-traced shadows (OMC only)

- **OpenMTM2:** none; the browser's WebGPU has no ray queries. `src/render/sun-shadows.js` draws the sun's shadows
  into the cascades alone.
- **OMC (2026-12-07, the user's request):** Options, Display, "Ray-traced shadows" (at the bottom of the tab, under
  "Ray tracing"), off by default
  (`settings.rt_shadows`, `rtShadows`; `--rt-shadows` for one run). Greyed out where the graphics card has no ray
  queries (wgpu `EXPERIMENTAL_RAY_QUERY`; Vulkan, Direct3D 12 and Metal through the same code). The device is asked
  for them as the game starts, so switching it on asks for a restart. `rt_shadows.rs` builds a bottom level structure
  for each solid placed model, the ground boxes, the ground (Natural light, the fine level in the camera's copy) and
  each truck part, once, and the top level every frame; view.wgsl's `sun_shadow` (`RT_SHADOWS`) casts rays toward
  the sun and multiplies them into the cascades: four within 400 ft of the eye, spread over a sun disc of 0.012 rad
  turned per pixel, so edges soften with the distance from what casts them; one further out.
- **Ray-traced ambient occlusion (OMC, 2026-12-07):** Options, Display, under Ray-traced shadows and only with them,
  off by default (`settings.rt_ao`, `rtAo`; `--rt-ao`). view.wgsl `rt_ao` (`RT_AO`): six rays over the surface's side by
  the cosine, 6 ft long (14 ft since 2026-12-08), nearer hits darker, at most 0.8 (1.0 since), faded out from 400 to 500 ft; it darkens the light with no
  direction (light.wgsl `lambert_ao`, `lambert_foliage`'s `ao`, CP3's ambient) on the world's models and the ground. Cut-outs, camera-facing and keyframed models, Community Patch 4's
  vegetation and 4x4 Evolution's forest still cast into the cascades, which then hold only those. Not traced: dented
  bodies (the undented shape casts), the bars, shocks and driveshafts, loose wheels, the helicopters and the blimp.
- **Ray-traced global illumination and reflections (OMC, 2026-12-07):** Options, Display, under Ray tracing and only
  with Ray-traced shadows, both off by default (`settings.rt_gi`, `rt_reflections`; `--rt-gi`, `--rt-reflections`).
  Either reads the surface a ray hits (view.wgsl `RT_HIT`, `rt_surface`): each instance's custom data is its mesh's
  first entry in the run table (rt_shadows.rs `run_table`: first index, base vertex, the array's first layer in the
  atlas), the hit's geometry index the run; its triangle's uv, colour and normal come from the track's vertex and
  index buffers (bindings 5 and 6, made `STORAGE`), its texture from the atlas (`atlas`: every layer of every array
  shrunk to 64 by 64 by its texels' mean, binding 16), and it is lit by the sun through one shadow ray and the light
  with no direction (`rt_hit_light`). Global illumination (`RT_GI`, `bounced_light`): two rays by the cosine, 40 ft,
  within 400 ft of the eye, the light they bring back times the surface's colour added to its light, on the world's
  models and the ground (not the 3D cockpit). Reflections (`RT_REFLECT`, `reflected_light`): Glossy paint's mirrored
  sky (gloss.wgsl `shine`), Community Patch 3's reflective materials' sky and the rain puddles' sky (ground.wgsl
  `mirror`) take the nearest solid thing within 300 ft along the mirrored ray, within 600 ft of the eye; the water
  keeps its own mirror. What the rays cannot see is as for the shadows (cut-outs, vegetation, the forest).
  Tests: `rt_shadows_need_the_enhanced_look`, `a_run_reaches_its_largest_index`, `rows_put_the_translation_last`,
  `the_run_table_finds_each_runs_texture`, `the_atlas_takes_each_layer_shrunk`, the `RT_*` variants in
  `the_shaders_compose`.
- **Stronger, with the cut-outs, the water and a sharper atlas (OMC, 2026-12-08, the user's request):** the occlusion
  reaches 14 ft at full strength (1.0), a hit weighed `1 - (t / reach)^2`, so the ground under a truck's body darkens;
  the bounce reaches 60 ft at twice its light (`RT_GI_STRENGTH`). The occlusion, the bounce and the reflections see
  the cut-outs (trees, fences, signs) and the models turned to the camera: rt_shadows.rs puts a placed model's cut-out
  runs, or every run of one turned to the camera (turned to the eye each frame, `facing_turn`), in a mesh of their own,
  not opaque, on the instance mask `MASK_CUT`; view.wgsl `rt_query` traces both masks and confirms a candidate hit only
  where the atlas's texel is not see-through (`rt_cut_solid`, alpha 0.5). The sun's rays trace `MASK_SOLID` alone, so
  its shadows of the cut-outs stay the cascades'. With the occlusion on, `RT_HIT` is defined too. "Reflective water"
  mirrors the trucks and the world by the traced reflections (water.wgsl, the mirrored land and sky as `open`). The
  atlas is 256, 128 or 64 texels a side, the largest whose layers fit 96 MB (`atlas_side`). Still not traced:
  Community Patch 4's vegetation, 4x4 Evolution's forest, the keyframed models. Tests: `a_ray_finds_a_placed_quad`
  (a cut-out quad confirmed, not confirmed, unseen by a shadow's ray), `the_atlas_side_fits_the_budget`,
  `a_facing_model_turns_its_front_to_the_eye`.

### Paint's sun glint ignores the weather, and Dusk's and Night's sky and backdrops are too bright

- **OpenMTM2:** gloss.js draws the sun's glint on shiny paint with the same broad lobe (a power of 260, plus a soft one
  of 18) in every weather, scaled only by the sun's light; Community Patch 3's Blinn-Phong highlight on track
  materials likewise. The sky dome draws NITESKY's art as painted.
- **What happened:** in Clear on TPARK a truck's back showed a big round spot like a lamp; Cloudy and the other
  overcast weathers still showed a sun glint; Dusk's was as large as Clear's; Night's sky looked too bright (user,
  2026-12-08).
- **OMC (2026-12-08):** `light_rig::sun_glint` gives each weather a glint strength and tightness (`gloss_sun.w`,
  `gloss_horizon.w`): Clear 0.6 at a power of 1200, Dusk 0.5 and Night's moon 0.4 at 4000, none in Cloudy, Foggy,
  Dense Fog, Rain, Snow and Pitch Black, where Community Patch 3's sun highlight is off too. `light_rig::sky_shade`
  draws Night's dome at 0.35 (`sky_light.w`, sky.wgsl). A backdrop's faces the sun does not light took the classic
  ground's brightness, which the lamp-lit weathers leave at 1, so the far hills stood in daylight at Dusk and Night
  (user, 2026-12-08): `light_rig::backdrop_shade` shades them in linear rgb, Night 0.06 and Dusk (0.06, 0.045, 0.04),
  dark and warm to match the far terrain under Dusk's orange light (TPARK, by the median: backdrop sRGB 30, 21, 18,
  terrain 31, 23, 19), in the view uniform's `backdrop` (world.wgsl under `BACKDROP`). Ported to OpenMTM2 (2026-12-20: `lighting.js` `sunGlint`,
  `skyShade`, `backdropShade`; `gloss.js`, `sun-shine.js`, `track-scene.js`).

### Trucks' lamps in Foggy, Dense Fog, Rain and Snow (OMC only)

- **The game and OpenMTM2:** a race starts with every truck's lamp switch on only in Dusk, Night and Pitch Black
  (MONSTER_EXE_ANALYSIS.md 11b: the weather's lamp flag at `0x657878 + 4`); in Rain the computer trucks drove dark.
- **OMC (2026-12-08, the user's request):** omc-rules `truck_lights::weather_lamps`: Foggy, Dense Fog, Rain and Snow
  start with the lamps on too (the race, app.rs, and the replays, replay.rs, which record no switch). The beams in the
  base look, the pools and the lit ground stay the game's lamp weathers'. A weather changed during a race leaves the
  switches as they are, as the game does. Test: `the_switch` (extended).
- **The beams by the light (OMC, 2026-12-08):** with "Truck lamps" a headlight's beam was as strong in Dusk, Rain, fog
  and Snow as at night (light-beam.js: `SHAFT_INTENSITY * level * BEAM_AIR[weather]`), white cones against a grey day
  (user). `truck_lights::beam_contrast` weighs the air by how dark it is (`WeatherLook::light`): full from Night's
  light (0.25) down, `0.08 + 0.92 * ((1 - light) / 0.75)^1.5` above it: about half in Dusk and Rain, a trace in
  Foggy, Dense Fog and Snow (race_looks.rs `RichLamps::in_weather`). Ported to OpenMTM2 (2026-12-20: `truck-lights.js` `weatherLamps`, `beamContrast`). Test:
  `a_beam_is_seen_by_what_is_in_the_air_and_the_pools_as_the_day_lets_them` (extended).

### Truck lamp lenses and rotating beacons (OMC only)

- **The game and OpenMTM2:** MONSTER_EXE_ANALYSIS.md 11b has a lit lamp's lens as a flat bitmap decal at its body
  position, rotated by its heading and mirrored for lamps with x > 0. OpenMTM2 instead draws each lens as a three.js
  `Sprite` facing the camera (`src/render/truck-object.js` `createLamps`, `createRichLamps`), pulled toward the eye.
- **What players see:** the lens bitmaps stay upright and screen-aligned as the truck rolls or is seen obliquely, and
  a truck with a left-right asymmetric lamp bitmap (the ~RX7~ car's RX7REAR.RAW) shows the same unmirrored image on both
  sides. With the sprites pulled toward the eye they can also read as floating off the body.
- **OMC (2026-12-19)** switched to body decals in both looks. This restored roll and mirroring, but the flat
  quads could intersect the body or turn edge-on. The mirror reused the main view's quad and brightness.
- **Current rendering** uses the TRK position and radius for one glow per lamp in each view
  (`glow.rs` `append_vehicle_lens`). Dedicated art follows the truck's roll and mirrors on the right. Generic
  flares use a soft round profile. Moving a glow slightly toward the eye to clear the panel also reduces its
  size to preserve its projection. A rotating beacon's highlight moves within a quarter of the lamp radius
  and fades as the reflector turns away. See `mirrored_art_rolls_with_the_truck_in_base_and_rich_modes`,
  `lens_and_reflector_scale_with_the_truck` and `beacon_sweep_stays_inside_the_dome_and_follows_the_eye`.

### Wet and dirty trucks (OMC only)

- **The game and OpenMTM2:** a truck stays as clean and dry as its art whatever it drives through: mud, dust, snow,
  rain or a lake.
- **OMC (2026-12-08, the user's request):** Options, Display, Effects, "Wet and dirty trucks" (settings `truckGrime`, on
  by default and in the OpenMTM2 preset, off in the MTM1 and MTM2 Classic presets; from the next race). omc-rules
  `truck_grime` keeps each truck's cover of its wheels and its body, its colour and how wet it is: every tire on the
  ground adds its `.TTY` type's muck as fast as the truck runs (full at 44 ft/s), up to the most that ground gives
  (`Muck`): mud and, in the rain, soft ground as mud cover the wheels nearly whole and about half the body, dry dirt,
  sand, grass and gravel lay a thin film over a minute or more (wheels at most 0.36 to 0.6, the body 0.14 to 0.36; every rate and most raised 30% and 20% on the user's word, 2026-12-08), snow
  packs white, a road in the rain throws a thin grey film; the colours greyed and darker than the ground's. Rain wets a
  truck in seconds and rinses the cover (45 s), deep water (`Sound::in_water`) washes the wheels in 1.5 s and the body
  in 6 s, a fully wet truck dries in 15 s outside rain and water and stays damp in Snow; a race starts clean, wet in the
  rain. The app steps it each frame from the simulation's tire surfaces (app.rs) and the renderer packs it in the truck
  parts' spare instance words (`TruckGrime::words`: flag 8 every part of a truck with grime, 16 a wheel, 32 a wheel
  whose inner side is its +x). world.wgsl lays the cover as a soft film over the art, whose pattern shows through
  (`grime_cover`, no hard-edged blots): on a wheel the tread more than the sidewalls (the wheel's own normal along its
  axle) and the faces of the blocks more than the grooves (the art's brightness against a small mip of it), so a tire
  stays rubber (user, 2026-12-08: the first cut turned a tire into a yellow torus with paintball splashes); on the body
  below the tops of its tires (the hubs as drawn plus the tire's radius), splashed less above, faces turned down more.
  Without the ray-traced ambient occlusion a grimed part keeps less of the sky where it shades itself (`grime_shade`:
  faces turned down, a wheel's inner side, the body under its mud line), fully under the cover and half on the clean
  art; with it the traced occlusion does that. Wet, the cover and the tires are darker and shine (Glossy paint), the
  cover dulls the paint's shine (the film at most 0.9 of the body's art and 0.78 of a tire's). Replays draw clean trucks for now. Ported to OpenMTM2 (2026-12-20: `game/truck-grime.js`,
  `render/truck-grime.js`, the non-ray-traced shade only). Tests: `truck_grime` (7), the
  presets'.

### Helicopter response and landing preview (OMC only)

Options → Advanced → MTM2 → Helicopter response changes the timing of manual rescues from the next race.
OpenMTM2 defaults to Fast (1.5 seconds to arrive, 5.5 seconds to carry the truck). MTM2 Classic defaults
to Classic (5 seconds to arrive, 10 seconds to carry the truck). Both use the same route.

Based on CH's observations of helicopter flight routes in MTM2, OMC connects pickup and release with
straight segments over terrain, ground boxes and solid models. OMC adds a little smoothing to avoid
instantaneous height changes. The truck eases into motion and the minimum terrain clearance rises to
8 ft over the first 16 ft of horizontal travel. Solid obstacles keep their full clearance.

The upper convex hull joins the points needed to clear the route. The last segment ends 8 ft above
the landing surface, where gravity takes over. The truck moves forward during ascent and descent unless
pickup and landing coincide. Obstacles are checked at pickup, so moving objects can change position later.

The player's rescue sets the truck down 200 ft back along the course from the point nearest it, so it
never drops the truck where it picked it up (user's request, 2026-12-22). The route from pickup to that
point is flown as above. Ported to OpenMTM2 (`game/heli-flight.js` `courseSpotBehind`, `worker/sim-worker.js`).

In the race console, `helipath` cycles from off to direct to full path and back to off. Each race starts off.
`helipath 1` (direct, on) connects the current truck position to the landing surface. `helipath 2` (path)
shows the planned segments, keeping the full route visible after pickup. Both draw through scenery
and mark the landing surface with a ring. `helipath 0` (off) disables the preview.

Ported to OpenMTM2 (2026-12-20: `game/heli-flight.js`, `worker/sim-worker.js`, `render/heli-path.js`).

### A console command for the camera (OMC only)

- **OpenMTM2:** the race console has no camera command; the views, the cycle and the free look are the Camera key's
  and the Options' alone.
- **OMC (2026-12-10, the user's request):** `camera` (race_console.rs): alone, the view, the camera system, the cycle,
  the free look switches and every view by number and name; `camera <view>` a view by its number or its name (whole,
  its start or a part; of two of the same name the one the Camera key reaches, another game's by its own label, "MTM1
  Chase Far"), any of `cameras::short_view_choices`; `camera cycle <normal|short>`; `camera freelook`, `clicklook`,
  `reverse <0|1>` (Free look, Click to look, Reverse free look); `camera reset` the camera options, each view's tilt,
  zoom and turn and the view back to their defaults (Z-mode cameras, a GOLD mode choice, kept). The settings are stored
  and the race's camera follows at once (app.rs `camera_request`, `DeskRequest::Camera`), the view's caption as the
  Camera key's. Ported to OpenMTM2 (2026-12-20: `ui/camera-console.js`). Tests: `camera_finds_a_view_by_number_or_name_the_camera_keys_first`,
  `camera_changes_the_settings_and_asks_the_race_to_follow`.

### Idle menus are not redrawn (OMC only)

- **OpenMTM2:** the page is redrawn every animation frame (`requestAnimationFrame`), and the browser itself stops
  drawing a page that does not change.
- **What happened in OMC:** a native window has no browser to do that: the menus drew and presented every frame at up
  to 75 FPS (`MENU_FPS_MAX`) on a still screen, and a laptop ran hot on the races screen (user, 2026-12-07).
- **OMC (2026-12-07):** `screens.rs` `MenuIdle`: a menus frame whose picture (the bitmap menus' quads and images, the
  window's size: `MenuPicture`) and panels (`Renderer::ui_changed`, egui's shapes) look as the last one drawn is not
  drawn, and the window keeps showing that one. A live truck preview, a still to read back, a resize, a window shown
  again and a hidden run are always drawn. With no input and no change for 1 s the menus run at 15 FPS
  (`MENU_IDLE_FPS`) in place of the limit; any window event brings the full rate back at once (`FramePacer::reset`).
  Start videos and the loading screen keep the full rate. `unload_track` also lets the race's ray-traced scene go.

### Auto picks Vulkan under Wine and Proton (OMC only)

- **OpenMTM2:** none; the browser picks its own graphics API.
- **What happened in OMC:** on a Steam Deck (Proton) Auto took Direct3D 12, whose shaders Wine's d3dcompiler compiles;
  it has no shader model 5.1 resource arrays, so the "shadow casters" pipeline failed (E5017). The fallback to Vulkan
  only covers an adapter that cannot open, not a shader that cannot compile.
- **OMC (2026-12-07):** `renderer.rs` `under_wine` (ntdll exports `wine_get_version`): Auto tries Vulkan first there.
  `--graphics-api vulkan` (or Options, Graphics API) forces it anywhere.

### Auto is Vulkan on Windows; Direct3D 12 ray traces only with a dxcompiler.dll (OMC only)

- **OpenMTM2:** none; the browser picks its own graphics API.
- **What happened in OMC:** with Direct3D 12 (Auto's first pick) ray tracing was off on an RTX 3070. wgpu compiles
  Direct3D 12 shaders with FXC (shader model 5.1) unless DXC is there, and offers ray queries only from shader model
  6.5. Linking DXC in made the exe 60 MB, which the user turned down (2026-12-10).
- **OMC (2026-12-10):** Auto tries Vulkan first everywhere (`renderer.rs` `backends`; `under_wine` is gone, the Wine
  case is covered). Direct3D 12 stays a pick: wgpu loads a `dxcompiler.dll` the player puts beside the exe (DXC
  1.8.2502 or later), and Options' Ray-traced shadows hint says so when Direct3D 12 runs without one
  (`Renderer::is_dx12`, `PanelHost::rt_needs_dxc`).

### Default race lengths for each race type

- **OpenMTM2:** none; the Races screen's box starts at the track's own length (`src/ui/screens/race-select.js`
  `lengthFor`, the catalogue's `defaultLaps`).
- **OMC (2026-12-05):** Options, Advanced, MTM2: "Circuit laps", "Rally laps" and "Summit Rumble minutes", each a
  toggle and a number 1..99 (`settings.default_circuit_laps_on` / `default_circuit_laps` and so on;
  `Settings::race_length`). While a toggle is on, the Races screen and the demo races start with that number; an
  extension's own length setting still wins.

### Each view's turn round the truck kept

- See the Open entry "The chase camera's turn round the truck starts from behind each race" (2026-12-07).

### UI rework, 2026-12-14 (approved; ported to OpenMTM2 on Openmtm2v080, 2026-12-14)

The user's list of 2026-12-14. Each item is OMC's now; OpenMTM2 gets the same in the file named. The classic skin
keeps the art's places wherever the art has the control.

- **The corner: gear, window box, X, then POD Manager.** OpenMTM2: `src/ui/frame.js` (`.stage-utilities`) has an
  Options text button and the browser's full screen button elsewhere. OMC: three even squares at the top right, 2 px
  apart: a gear for Options (`ButtonStyle::Gear`, `Ui::gear_icon`, `gear_rect`), a box like the desktop's maximise
  (the restore pair while full screen) that toggles full screen as F11 does (`ButtonStyle::Window`, `window_rect`,
  `MenuAction::ToggleFullscreen`, `MenuContext::fullscreen`), and the X (`quit_rect`, now square). A "POD Manager"
  text button sits where Options was, on every screen that shows Options, and opens the POD manager panel
  (`MenuAction::OpenPodManager`); the screen's other corner buttons (Tournament, Classic TCP/IP, the view switch) sit
  left of it (`stage::corner_right`). The open upstream PR #11 (a text button on the Start screen only) was not
  merged.
- **Driver Check-in: the drivers' names under the name box.** OpenMTM2: `src/ui/screens/drivers.js` (the name
  `<input>` with its `<datalist>`; OMC drew it as a small drop-down beside the box). OMC: a combo box, the list dropping
  just under the box as every other list does, a name picked or typed checks that driver in (`ui.rs` `Ui::combo`,
  `drivers.rs`).
- **Driver Check-in: the truck's list filters as it is typed, and by type.** OpenMTM2: `drivers.js` (a `<select>`).
  OMC: the same combo box with `filter`: typing narrows the list to the trucks holding every word, Up and Down and
  Enter pick, the truck kept shows faded until something is typed (`combo_rows`). A Type drop-down flush at the box's
  end, as on Races: All, then each vehicle type the catalogue holds (MTM2, EVO1, EVO2, CPR...; `truck_kind`), the
  list cut to that type (`Drivers::truck_type`).
- **Driver Check-in: a bigger garage and the vehicle's type and POD.** OpenMTM2: `drivers.js` and
  `src/ui/screens.css` (the preview in the art's 242 x 184 opening). OMC, modern stage: the truck's list and its garage
  take the whole right of the screen (376 x 252, ending at y 376 as Races' last row does, so the gap above the
  bottom buttons is the same on every screen), the name and skill boxes moved up to meet them; inside the garage's
  bottom left corner, on a dark plate, two lines, "Type: MTM2" (the catalogue's `game`, MTM2 for MTM's own) and
  "Pod: TRUCK2.POD", a long path cut to its last two folders, `../games/evo2/truck.pod` (`short_pod_path`). The open upstream PR #10 (a POD line over the preview)
  was not merged.
- **Races: the Type button.** OpenMTM2: `src/ui/screens/race-select.js` (the filter box alone). OMC: a Type drop-down
  flush against the filter box's end (no gap): All, then each track type the list holds (`typeLabel`), the list cut to that type; the
  caption gold while one is chosen (`Ui::select_captioned`, `Races::type_filter`).
- **Races: a 4x4 Evolution track's picture.** OpenMTM2: `src/worker/track-picture.js` reads `UI\<SIT logo>` only, so
  an Evolution track shows its facts. OMC: `ART\<its SIT>.TIF` among its own game's archives (ASPEN.POD's
  `ART\ASPEN.TIF`, 256 x 256, the game's own track-list shot; the missions have none and keep the facts;
  `ui_art::evo_track_picture`, `Art::evo_track_picture`; test `evo_track_picture.rs`).
- **Races: Computer Opponents centred over the picture.** OpenMTM2: `screens.css` (`.stage-panel-opponents`). OMC:
  the modern stage centres the button on the picture's middle (`races.rs` `opp_r`).
- **Races: a "SELECT TRACK" heading** over "Selected: <track>". Gone since both games' Races screens were redone
  alike (2026-12-26: tabs by game, the large picture, the details dialog, one row of controls); the Type button and
  Computer Opponents' place above are the same in both now.
- **Garage: one box per game, each setting in its own box.** OpenMTM2: `src/ui/screens/garage.js` (the rings at the
  art's places, the names centred in 80 px boxes, which on the plain stage look scattered, "TIRE CUT" and "SHALLOW"
  under Options; an Evolution or CPR vehicle's settings in a second panel beside them). OMC, modern stage
  (`garage.rs` `Garage::modern`): one box headed "<game> setup" with the vehicle's game in full ("Monster Truck
  Madness 2 setup", "Monster Truck Madness setup", "4x4 Evolution 2 setup", "CART Precision Racing setup";
  `track_game_name` of Driver Check-in's `truck_kind`), and inside it:
  - an MTM1 or MTM2 truck: Tire Cut and Suspension side by side, each in its own box, the rings on a half circle
    ("(" from top to bottom, no line drawn), the names right of their rings (`RING_ARC`);
  - a 4x4 Evolution vehicle: the tire type with Default Settings in one box, the five sliders in another (`evo_modern`);
  - a CPR car: Wings, Suspension and Car each in a box (the differential, the tires and Load / Save / Default
    Settings in Car's), the names and readings wide enough to be read whole; the differential and tires drop-downs in
    the labels' small font (`Ui::select_in`), and each button as wide as its label in the buttons' own font (Default
    Settings was measured in the small font and cut) (`cpr_modern`);
  - for every game, the transfer gear in its own box along the bottom (`TRANSFER_BOX`).
  The physics note ("Used when the race runs on...") sits in the header's free right part. The classic skin keeps the
  art's places. `OMC_SHOT_TRUCK=<file>` (a dev switch) sets the driver's truck for a hidden `--menu ... --shot` run.
- **Multiplayer: nothing to create, list or join until connected.** OpenMTM2: `src/ui/screens/rooms.js` (`mount`
  draws Create a room, Join by code and Rooms at once). OMC: they appear once the server has answered
  (`RoomsView::connected`); the server line above says where it is connecting or why it is not.
- **Multiplayer: "Hidden room".** OpenMTM2: `rooms.js` "Show it in the list (otherwise by code only)", ticked. OMC:
  "Hidden room", unticked; ticked makes a room reached by code only (`public: !hidden`).
- **Multiplayer: Create a room, Join by code and Rooms each in a box of its own**, Join by code 14 px under Create
  a room (`rooms.rs` `section_box`, `create_height`).
- **Multiplayer: Classic TCP/IP's Host a game and Join a game each in a box of its own**, as Online rooms' sections
  are, down to the panel's foot, the status message under them; the games found are cut to what the Join box holds
  (`net_connect.rs` `classic_card`, `BOX_PAD`). `OMC_SHOT_NET_CLASSIC` (a dev switch) opens Multiplayer on Classic
  TCP/IP. OpenMTM2: `src/ui/screens/net-connect.js` (`.net-columns`, unboxed).
- **Multiplayer: the same gap above the bottom buttons as Races.** The connect page and Online rooms end at y 376
  (`net_connect.rs` `MODERN_REGION`), the in-room page's message row too (`multiplayer.rs` `MODERN`).
- **About: the build on one line with the version; the versions said once.** (Since 2026-12-26 neither game shows an
  installed version.) OpenMTM2: `src/ui/screens/about.js` (`aboutText`: the product and version, then the installed version, in
  the info box and again at the top of the text box). OMC: "OpenMetalCrush  Version 0.7.5, build b10+16" on one line
  (`product::BUILD`, which build.rs reads from the newest `v<version>_b<n>` tag, with the commits since it; "dev"
  outside git), the text box starting with the product's sentence.
  OpenMTM2's build number: its own (`src/app/version.js`).
- **Spanish** for each new label (`es.json`: "Windowed", "Pod", "Hidden room", "Version <<1>>, build <<2>>",
  "Hood", "POD Manager", "Select Track", "<<1>> setup"; "Fullscreen", "Type" and "All" were there).

### 4x4 Evolution's Hood view (ported to OpenMTM2 on Openmtm2v080, 2026-12-14: `game/evo-hood.js`, view 20)

- **OpenMTM2:** none; `src/game/cameras.js` has Evolution 2's Inertia, Sky Cam and chase views only.
- **4x42.exe:** view mode 0, Hood (`0x5f3920`, EVO2_EXE_ANALYSIS.md 10.1): rigid in the body frame at (0, head.y +
  0.667, head.z + 2.9) ft, `head` the TRK's `driverHead.initBPos`, zoom 1.0. Evolution 1's exe has no Hood.
- **OMC (2026-12-14):** view 20, "Hood" (`cameras.rs` `HOOD_MODE`, `evo_hood_eye`), for an Evolution 1 or 2
  vehicle in every camera system, right after the cockpit in the Camera key's views while the watched truck is one
  (`CameraRig::hood_eyes`, `view_list`, `set_hood_eyes`: a saved Hood view comes back for the next Evolution race).
  The head is `TruckRender::driver_head` (`foreign_truck.rs` `evo_driver_head`; 3 ft over the origin when the TRK has
  none, Evolution 1's older TRKs). Like the cockpit it stays on its truck and takes no mouse look or wheel zoom; the
  body is drawn. Test: `an_evo_vehicle_has_the_hood_view_after_the_cockpit`.

### Steering wheels and Tiny trucks (in both games, 2026-12-23)

- **Steering wheel:** Options, Keys, Gamepad; `input/wheel.rs` and OpenMTM2's `src/game/input/wheel.js` are the same
  rules. Not tried on a real wheel yet.
- **Tiny trucks:** a mode at a quarter of the trucks' size; `omc-sim` `truck_scale.rs` and OpenMTM2's
  `src/game/truck-scale.js` (its docs/EXTENSIONS.md).

## Open

### Slow contact with a vertical obstacle repeatedly pushes the truck backwards

- **OpenPhotex:** `src/sim/mtm2/truck/dynamics.ts` (`postStepTruck`), and the corresponding Rust
  `post_step_truck`. Stored contact depths are in the normal direction, but the test for correction uses
  a fixed vertical ground skin of 0.25 ft, then subtracts a skin projected onto the normal.
- **What happens:** vertical wall contacts are allowed to accumulate nearly three inches of overlap before a
  whole-depth correction. Continuing to move into the wall produces abrupt backward steps at low speed.
- **Proposed OMC fix:** for stored contacts with nonnegative normal Y, use the same projected threshold
  (`normalY * SKIN`) as the existing correction. A vertical wall has no skin; its positive overlap is
  corrected that step. Flat ground, the separate ground-probe path, underside contacts and the force law are
  unchanged. This is not a new collision shape or an impact damping change.
- **Verification:** the corresponding change was made first in OpenPhotex's TypeScript and Rust sources on
  2efe299. The TypeScript test `a shallow horizontal wall overlap is removed on the same step` fails before
  and passes after. The Rust source here is copied from that candidate; the matching TypeScript expression is
  `const threshold = ny >= 0 ? ny * SKIN : SKIN;` and the push expression tests `st > threshold`.
  The race-session regression `stock_wall_contact.rs` exercises straight and oblique low-speed approaches.

### Light objects never move, pushed objects stutter, and two Evolution tracks lose their course

- **OpenMTM2:** the vendored `sim/mtm2/collide/box.js` (`dynamic: mass >= 1`), `src/ui/screens/race.js` (level boxes
  drawn at the last step's pose), `src/game/course-repair.js` (a course with one arc of no finite size was no course).
- **What happened:** a clipped Crazy 98 cone rode the truck all race; pushed objects stuttered beside the truck; the
  trucks of 4x4 Evolution 2's EGYPT and YUKON were lifted and dropped at the start for ever.
- **Fixed in both games (2026-12-23):** any mass over 0 is dynamic, objects are drawn between steps, and the join is
  bridged under every computer driver. Tests here: `omc-assets` `light_objects.rs`, `evo_falling.rs`, `course_repair.rs`.

### The race screen does not load, and the "cannot be loaded" report does not close (OpenMTM2 only)

- **OpenMTM2:** `src/ui/screens/race.js` took `extensionTruckScale` from `race-loader.js`, which does not export it (it is
  in `extensions/loader.js`), so no race could start; its load report's button called a `leave` that did not exist there.
- **Fixed in OpenMTM2 (2026-12-23):** the import, and `leave` handed to the report. OMC never had either.

### A checkpoint passed one tick late counts as missed

- **OpenMTM2:** `src/vendor/openphotex/sim/mtm2/race/race.js` (`testCheckpoint`: the detector, then the gate) as
  the session acts on it (`src/worker/sim-worker.js`: the helicopter, the player's warning).
- **What happens:** the race rules (MTM2_PHYSICS.md 14.24, `0x485af0`) decide on the first tick a hull point
  crosses the detector: a miss unless the gate is crossed that same tick. When the leading point is one the gate
  does not cover, the next tick is a pass, but the miss has already been acted on: a computer truck is lifted, the
  player reads "Missed checkpoint! Turn around." over a checkpoint that counted. Low cars hit it at every raised gate:
  4x4 Evolution 1 rally cars on Sidewinder Canyon's checkpoint 1 (gate floor 6 ft over the road, only the roof
  inside) all did, one lifted. Stock trucks hit it rarely, a nose corner just outside a gate's side (Aztec
  checkpoint 0, twice in 5 minutes). The original game does the same by that rule.
- **OMC:** fixed (2026-12-07), user's choice: Community Patch 4 2.0.52.4's held miss for split checkpoints
  (CP4_ENGINE_UPDATES.md 8.2) for every checkpoint, vehicle and physics. `omc-sim` `miss_hold.rs`, applied in
  `session.rs` `race_step`: a miss stands only once the truck leaves the checkpoint's reach (the rules' sphere
  pretest) without passing it; a pass meanwhile clears it. The helicopter, the drive back, the pace learning and
  the warning (`miss_stands`) read the standing miss. The race rules themselves (vendored) are unchanged. Cost: a real
  miss is acted on 3 to 7 s later than in retail (measured on SNAKE, TPARK, BAJA and CRAZY98).

### Low-slung 4x4 Evolution vehicles fall through bridges

- **OpenMTM2:** `src/worker/sim-worker.js` (`meshGround.below(() => state.pos[1] - 1)`): on a 4x4 Evolution track a
  rock or deck counts as a truck's ground only while it lies at least a foot under the truck's origin.
- **What happens:** a vehicle whose wheels sit high on its body rests with its origin under a foot over the deck, so
  the deck it stands on stops counting and it drops through. The 4x4 Evolution 1 rally cars (RallyCars.POD: hubs
  0.5 ft over the origin, tires 1.23 ft) rest 0.39 ft over TERRAMAR's ROADBRG3 deck and fall 100 ft to the gorge;
  the stock trucks (hubs 0.7 to 1.0 ft under) rest 1.34 to 1.82 ft over it, so they hold, with a third of a foot to
  spare at worst, which a hard landing or a bump can take (the player's Hummer falling on one bridge and not another).
- **OMC:** fixed (2026-12-07): `session.rs` `mesh_limit_drop`: the meshes count down to a foot under the origin or
  to the lowest wheel centre, whichever is higher. A truck with its hubs a foot or more under its origin keeps the
  foot, so MTM2's trucks and the monster trucks are unchanged.

### A wide checkpoint's bar on the OpenMTM2 map sits off the course line

- **OpenMTM2:** `src/render/open-map.js` (the gates: `across = min(half, 60 * u / k)` either side of the gate's
  centre).
- **What happens:** a gate wider than the bar's 60 px limit is drawn as a short bar round its centre. When the course
  passes near one end of the gate (Cape Hatteras, per a Windows tester), the bar floats far off the line.
- **OMC:** fixed (2026-12-07): `course_map.rs` `gate_crossing` finds, once a race, where the drawn course (course 0)
  crosses each gate, and `gate_bar_span` centres the shortened bar there, kept inside the gate (`race_hud.rs`). The
  classic map already draws each bar its gate's full width and is unchanged.

### The chase camera's turn round the truck starts from behind each race

- **OpenMTM2:** `src/ui/screens/race.js` (`placeCamera`: `headingBy` back to 0 for each view
  and race); the tilt and the wheel's zoom are kept (`cameraTilt`, `cameraZoom`), the turn is not.
- **What happens:** players turn the chase view round the truck with View Left / View Right, and the next race (or a
  restart) puts it back behind the truck.
- **OMC:** fixed (2026-12-07), user's rule that every camera adjustment is kept: `camera_rig.rs` `kept_turn` a view,
  stored as `settings.camera_turn` (`{ [view]: radians }`) beside `camera_tilt`.

### The terrain fights a ground box's top for the same depth

- **OpenMTM2:** `src/worker/terrain-mesh.js` (`buildTerrainMesh`), `src/worker/relief-mesh.js`: every terrain cell is
  drawn, also one a ground box holds.
- **What happens:** where a box's top lies on the terrain (Sidewinder Canyon's wooden bridge, cells 206,168 and
  207,168: box 195..200, terrain 200 at all four corners), the two flicker through each other. MONSTER.EXE leaves such
  a cell out (0x4fc370): a cell with a box whose four terrain corners all lie from the box's lower height to its upper
  one, both included, is not drawn.
- **OMC:** fixed (2026-12-06): `ground_box_mesh.rs` `terrain_cells_in_boxes`, honoured by the plain, fine and smoothed
  ground meshes (`hidden`). Only the drawing changes; the simulation's ground is as before.

### The course map draws the course raced, not course 0

- **OpenMTM2:** `src/ui/screens/race.js` (`createCourseMap(build.sim.course, ...)` with the race's course).
- **What happens:** on a track with more courses (Sidewinder Canyon) the map follows the Professional course.
- **OMC:** fixed (2026-12-06), user's rule: both maps always draw the SIT's course 0 (`race_hud.rs` `map_course`);
  a race with no course to show still has none.

### Ground detail's grain changes at a cell's edge between kinds of ground

- **OpenMTM2:** `src/render/ground-detail.js` (`uDetShare`, a share a slot from `src/game/ground-detail.js`
  `grainShare`).
- **What happens:** each 32 ft cell takes its texture's share of the grain whole (snow 0.3, dirt 0.85, rocks 1), so
  where snow meets dirt the grain's strength jumps along the cells' edges in a hard staircase. Fix: blend the share
  across the cells.
- **OMC:** fixed already, at the user's request (2026-12-05): `ground.rs` `share_map` (a texel a cell, the mean share
  of the ground's triangles in it), read filtered in `ground.wgsl`; the slot's own share is `place`'s alpha.

### The smoothed ground's sun shadow (OMC only)

- **OpenMTM2:** none; `src/render/sun-shadows.js` casts each chunk by the level it shows.
- **What happened in OMC:** with Natural light only the ground's plain level (the game's facets) cast, so smoothed hills
  threw faceted shadows with hard edges over their rounded shape.
- **OMC:** fixed (2026-12-05), and chunk by chunk as OpenMTM2 since 2026-12-30: `ground.rs` `Ground::casts` takes each
  chunk by the level it may show before the cascade's kept copy is drawn again.

### Every shadow copy drawn again as plants come into reach

- **OpenMTM2:** `src/render/vegetation.js` `update` told `src/render/track-scene.js` to draw every cascade's kept copy
  again (`bumpShadowStatic`) in each frame that a chunk of Community Patch 4's plants moved, came into its band or left it.
- **What happened:** driving on a track with thick vegetation, the kept copies were drawn afresh all the time, with all
  of the track's plants in them.
- **Both:** fixed (2026-12-30). A copy holds the plants as far past their bands as the eye goes before it is drawn again,
  only those its light meets, and only a caster that goes to another copy of the world has it drawn again.

### Trees see-through between model and card, and far ones gone at once

- **OpenMTM2:** `src/render/vegetation.js`: a model fading out and its card fading in were dithered with the same noise, so
  halfway both left the same half of the pixels open; and a chunk went to the copy of the world on its other side at once,
  half a world off, which a long view has in sight.
- **What happened:** a coarse pattern of holes in every tree between 900 and 1,000 ft, and squares of far trees that came
  and went.
- **Both:** fixed (2026-12-30). The card takes the pixels the model leaves, the noise moves by the frame under TAA, and a
  chunk fades over 400 ft before it goes to the other side.

### The blimp flies through raised drivable surfaces

- **OpenMTM2:** `src/ui/screens/race.js` (`createBlimp(straights, ground)`, `ground = scenery.surfaceAt`) with
  `src/game/blimp.js`.
- **What happens:** the blimp keeps 100 ft over the terrain only. On a version 6 (`.SI3`) track whose roads are
  drivable surface models (CP4 `.SRF` meshes) raised over the terrain, as the converted cities are, it flies through
  them and the buildings they carry. Fix: give it the highest drivable face under each point too (the race's
  `surfaceModelsFromBuild` mesh).
- **OMC:** fixed already, at the user's request (2026-12-04): `app.rs` gives `omc_rules::blimp` the higher of the
  drawn ground and `MeshGround::surface_below` from far over the world.

### Time Attack's ghost is never kept

- **OpenMTM2:** `src/ui/screens/race.js` (`ghostKey = \`ghost:${track.file}\``) with `src/worker/user-data.js`
  `validKey` (`/^[a-z0-9-]+$/`).
- **What happens:** the ghost's key has a colon, capitals and a dot, so `readUserData` and `writeUserData` throw
  "Bad data key" and race.js's `.catch(() => {})` swallows it: a beaten lap's ghost is never saved and never read back,
  so every Time Attack session starts without a ghost and races only the ghost of its own laps. Fix: a key the store
  takes (`ghost-tpark-sit`), or a store that keeps any key.
- **OMC:** `race_mode` asks `user_data::UserData` for the same key, whose `valid_key` refuses it the same way.

### Night 2D cockpit speckle

- **OpenMTM2:** `src/render/cockpit-art.js`, the night shading of the 2D cockpit art.
- **What happens:** at night the 2D cockpit shows speckles. The shading uses VGA.LTE's light table on cockpit
  art drawn with the cockpit's own palettes, so some entries land on unrelated colours.
- **OMC:** the cockpit port does the same, to match OpenMTM2.

### Room messages accept a list as the message type

- **OpenMTM2:** `src/net/vendor/mtmnet/room-messages.js` (generated from OpenMTM2-Server 0.4.3 `protocol/room-messages.js`),
  `checkClient`.
- **What happens:** the type is looked up with `Object.hasOwn(CLIENT_MESSAGES, m.type)`, which turns the value into
  text, so `{"type":["hello"]}` passes as a `hello` and keeps `type: ["hello"]`. `{"type":["race"],"e":{...}}` passes
  without its race event being checked, since that check runs only for the string `"race"`. Fix: require
  `typeof m.type === "string"`.
- **OMC:** `mtmnet::room::check_client` does the same (its fixtures record both cases).

### Joining a room without its track shows no notice

- **OpenMTM2:** `src/net/room-session.js` `createRoomSession`.
- **What happens:** `adopt(room)` runs `checkTrack()` before any listener is attached, so a player joining a room
  whose track they lack never sees "You do not have this track". The profile with crc -1 is still sent.
- **OMC:** `omc_net::room_session` does the same.

### A CP4 relay room shows no room code, and its chat box counts to 160

- **OpenMTM2:** `src/ui/screens/multiplayer.js` (`rooms = session.state().kind === "rooms"`) and `src/ui/race-chat.js`
  (`CHAT_MAX[net.kind === "rooms" ? "rooms" : "classic"]`), with `src/app/net.js` `attachRoom`.
- **What happens:** a CP4 relay room runs the classic session, whose `state()` has no `kind` and no `room`, so the
  Multiplayer screen shows it as a classic game: no room code, no Copy invite. The race chat goes by `net.kind`, which
  is "rooms" there, so its box allows 160 characters while the classic session cuts a line to the game's 81.
- **OMC:** the same: `omc_net::game::GameState::rooms` is the room session's alone, and the race chat's limit follows
  `NetRaceParams::rooms`.

### HD backdrop panels show a faint light line far off

- **OpenMTM2:** `src/render/track-scene.js` `createBackdrops` (`sealPanels`, reach 3) with `modelTexture`
  (`cp4MipChain`, src/shared/cp4-mips.js).
- **What happens:** an HD backdrop's see-through texels are white (Community Patch 3's backdropsHD.pod, TPARK's
  EE4DROP.PNG). The seal makes solid only the 3 texels round each panel; the smaller mip levels still take the white
  beyond them (Community Patch 4's chain keeps a texel solid if any of its four is, and counts white as a colour). Where
  the picture is drawn small (a wide view, at 1600 x 400 the TPARK panels are read at mip 1 to 2) a faint light line
  shows at some panel joins, and the skyline has a light fringe. A seal wide enough to cover the levels used (24 texels
  tried) removes the line but smears the skyline up into the sky. Fix: make the mips from the sealed picture with the
  see-through texels left out of the colour, or seal by panel rather than by distance.
- **OMC:** `track_scene.rs` `seal_panels` and the CP4 chain do the same, to match OpenMTM2.

### Coplanar model faces z-fight on converted city tracks

- **OpenMTM2:** `src/render/track-scene.js` `modelMaterial` and `placeObjects` (InstancedMesh: `instanceMatrix` then
  `modelViewMatrix`, so a vertex is in world feet before the camera is taken off), `src/ui/screens/race.js` (camera
  near 0.5 ft, far the draw distance, the default 24-bit depth).
- **What happens:** Community Patch 4 tracks converted from other games (Crazy Taxi's CTARCADE.POD) have faces laid
  on others in the same plane: lane marks and kerb strips over the road (CAB101.BIN's CA119 over CA84, both at 99.9
  ft), leaf cards on leaf cards, and pairs of faces back to back. A Community Patch 3 material's TWOSIDED draws both
  of a back-to-back pair from either side (CTARCADE: about 60 such pairs on 0x81 and 0x89 materials). Nothing offsets
  them (no `polygonOffset` on model parts), and the vertex math at 10,000 ft from the origin rounds each vertex by
  about 1/1000 ft, so the two faces win pixel by pixel as the camera moves. Fix: a small depth offset for a part that
  lies on another of its model (found at build time), or the camera taken off in double precision (`modelViewMatrix`
  per placement).
- **OMC:** the same: `crates/omc-render/src/shaders/world.wgsl` works the vertex out in world feet and then
  `view.view_proj`, no bias on model parts, and `omc-assets` `model.rs` takes TWOSIDED as OpenMTM2 does. Tried and
  kept out (no change seen on CTARCADE's marks): the opaque pipelines' compare as three.js's LessEqual, and the
  camera taken off per instance before the projection.

### Hockey's rink drops the race's physics rules

- **OpenMTM2:** `src/game/extensions/hockey.js` `rinkGround`, used by `src/worker/sim-worker.js` as every truck's
  `ownGround` (`extensionSessionGround`).
- **What happens:** the rink's ground is a new object with `height`, `normal`, `ramps`, `waterLevelFt`, `weather` and
  `surface` only. The worker sets `rules` on the track's ground before the rink is made from it, so the rink has none,
  and the truck step's `ctx.ground.rules` is undefined: on Breakneck Ridge's rink every truck runs by plain MTM2's
  rules whatever the physics chosen (OMTM2's handling, CP4's limits, the weather grip rule are not applied). It has no
  `tireSurface`, `waterLevelAt` or `worldFt` either. Fix: give the rink the ground's `rules` (and the rest) through,
  as it does the weather.
- **OMC:** `omc-sim` `extensions::hockey::RinkGround` answers `rules()` with none, the other three as their defaults.

### Cops & Robbers' labels are one line

- **OpenMTM2:** `src/game/extensions/race-loader.js` `CNR.labels` (`` `${label}\n${role}` ``), drawn by
  `src/render/name-tags.js`.
- **What happens:** the label is made one string with a newline in it, where the other modes add a line to the
  label's list. The name tags take a string as one line, so the role is not drawn on a line of its own; with the
  Names key on both names the label is a list, and the string joins it with a comma ("Mark,Bigfoot\nCop"). Fix: add
  the role as a line (`withLine`), as Hockey's teams and Race & Rumble's roles are.
- **OMC:** `omc-rules` `extensions::party_race::labels` makes the same one line.

### A Terminal Velocity, Fury3 or Hellbender level's replay never loads

- **OpenMTM2:** `src/ui/screens/race.js` (`level: track.path.split(/[\\/]/).pop().toLowerCase()`) with
  `src/game/replay.js` `levelPath` (`` `WORLD\\${...}` ``) and `src/ui/screens/replay.js`.
- **What happens:** the replay keeps the level's file name (`canyon.lvl`) and the replay screen looks the track up as
  `WORLD\CANYON.LVL`, but a level is `LEVELS\CANYON.LVL`: the build reads nothing and fails with "is not a Terminal
  Velocity, Fury3 or Hellbender surface level", so the Winner's Circle's replay and a saved one of these levels never
  play. Fix: keep the folder for a `.LVL` (`LEVELS\`), or look the level up in the catalogue by its file.
- **OMC:** `omc_rules::replay::level_path` makes the same `WORLD\` path, and `omc_assets::tv_track` refuses it the
  same way.

### A Terminal Velocity, Fury3 or Hellbender level's dust takes the first tile's tone everywhere

- **OpenMTM2:** `src/worker/tv-track-build.js` (`sim.clr: new Uint16Array(GRID * GRID)`) with `src/render/scenery.js`
  (`const cells = ... build.sim.clr`, `textures` by `tileTones(build.terrain.atlas)`).
- **What happens:** the effects find a cell's tile in `sim.clr`, which these levels leave all 0 (the simulation reads
  no surface table there), so the dust and the ruts take tile 0's mean colour on every cell, whatever tile the ground
  draws. Fix: hand the effects the drawn tile grid (the level's `.CLR` words) apart from the simulation's.
- **OMC:** `openmetalcrush` `race_effects::prepare` reads the same all-0 `sim.clr`.

### Lens effects' glow is too strong on white

- **OpenMTM2:** `src/game/lighting.js` `LENS` (`glowFrom: 0.95`, `glowFull: 1.5`) with `src/render/lens.js` (`GLOW_STRENGTH
  0.42`, `GLOW_RADIUS 0.55`).
- **What happens:** the glow starts at 95% of white, so a white surface lit near full white (Zo0N Kitchen 2's floor
  tiles, white walls) glows and bleeds over what is next to it, hazing the whole picture (a black pot beside a white
  counter turns grey). The user finds it too strong (2026-11-30). Fix: `glowFrom` 1.2, `glowFull` 2.0.
- **OMC:** already changed (the user's call, reported twice): `omc-rules` `lighting::LENS` is 1.2 to 2.0. OpenMTM2 is to
  follow, which brings the two back in step.

### A fly-by's console does not say where the camera is

- **OpenMTM2:** `src/ui/screens/fly-by.js` (`createConsole`'s `banner`: the watermark, the track and the controls).
- **What happens:** a race's console opens with the truck's position (`Position X: Y: Z:`), but a fly-by's has no
  position at all, so the place the camera has flown to cannot be read (to note a spot, or to report a bug there, as
  with a race). Fix: a `Camera X: Y: Z:` line, read when the console opens.
- **OMC:** already changed (the user's call, 2026-11-30): `fly_by::banner` adds the camera's position, kept up by
  `update_desk` every frame. Fixed the same way in OpenMTM2 (`fly-by.js` `cameraLine`).

### Name tags show through hills and buildings

- **OpenMTM2:** `src/render/name-tags.js` `update` ("Shown at any distance ... only a truck behind the camera or off
  the screen has no label").
- **What happens:** a truck behind a hill, a building or a wall keeps its name over it, floating on the hill's or the
  wall's face, so the names give away where every truck hidden from view is. Fix: no tag when the ground or a fixed
  object stands between the camera and both the truck's body and its tag.
- **OMC:** already changed (the user's call, 2026-11-30): `name_sight` marches the line over the terrain and tests it
  against the track's boxes that never move (no mass, no path), filed in a 256 ft grid; `race_hud::name_tags` skips a
  hidden truck. The boxes are the model's bounds, so an arch or an open shed hides what is under it from outside.
  Fixed the same way in OpenMTM2 (`name-tags.js`, `game/name-sight.js`).

### A truck missing its models or textures says nothing

- **OpenMTM2:** `src/worker/foreign-truck-build.js` `evoTruck` (and `cprCar`), `src/worker/truck-build.js`
  `buildTruckRender`; `src/worker/evo-models.js` `loadEvoModelTextures` collects the art it could not find in
  `missing`, which `evoTruck` never reads. The race's "Files this track names are missing" report
  (`src/ui/screens/race.js`, `build.problems`) covers the track's files only.
- **What happens:** a truck whose manifest or models name files no mounted archive has is built without them and
  without a word. A 4x4 Evolution 2 add-on that uses the stock tires of Evo 2's `TRUCK.POD` (HumEVsRE.POD's Hummer
  names `Class3Tire`, `MODELS\CLASS3TIRE16L.SMF`), raced without Evo 2's archives mounted, has no wheels and rolls on
  MTM2's 3 by 4 ft tires (`sim-worker.js`: `tire?.radiusFt ?? S.TRUCK.tireRadiusFt`), so it stands high on invisible
  wheels; a missing texture draws grey. Neither the player nor the modder is told which file failed to resolve. Fix:
  the builders list what they could not find, and the race tells it once per truck (log and a notice).
- **OMC:** already changed (the maintainer's request, 2026-12-01): `TruckRender::missing` (the body, the tires, the
  art the models name, from `truck::build_truck_render` and `foreign_truck`), worded by `truck::missing_notice`; a
  race logs it and shows it in the chat box or the caption as it starts (`load::truck_notices`), the Drivers preview
  logs it, each once per truck in a run. Fixed the same way in OpenMTM2 (`truckMissing`, `truckNotices`).

### Animated models are drawn at a frame time of their own

- **OpenMTM2:** `src/render/track-scene.js` `placeAnimatedObjects` (sets `mesh.userData.frameSeconds` only from a 4x4
  Evolution placement's `object.frameSeconds`), the `parts.morphing` loop of `updateTrackWorld`
  (`mesh.userData.frameSeconds || 0.5`) and `keyframedOnClock` (`|| DEFAULT_FRAME_SECONDS`, 1 s).
- **What happens:** the model's own frame time (its control file's `frameSeconds`, kept by `createModelLibrary` as
  each part's `frameSeconds`) is never read for a placed model. Outback's PUMPJACK.BIN (0.5 s a frame) plays at 0.5 s
  only by the loop's default; under the CommPatch4 physics with keyframed collision it is drawn at 1 s a frame while
  `keyframedCollisionSoup` poses its collision at 0.5 s, so the model the trucks meet is not where it is drawn, which
  `keyframedOnClock` means to give. The loop also runs straight between frames where the game, and the traverse path
  for worlds without parts, use the spline. Fix: the part's `frameSeconds` as the fallback before the defaults.
- **OMC:** omc-render `keyframed::pose` does the same (`LOOP_FRAME_SECONDS`, `DEFAULT_FRAME_SECONDS`, the
  placement's own time only).

### The Garage keeps a removed truck's settings

- **OpenMTM2:** `src/ui/screens/garage.js` (`vehicleGame(driver.lastTruck)`), where the race, the tournament and the
  network game take `trucks.find((t) => t.file === driver.lastTruck) ?? trucks[0]` (`src/app/flow.js`,
  `src/ui/screens/race-select.js`).
- **What happens:** a driver whose truck is a 4x4 Evolution 2 vehicle keeps it as `lastTruck` after its archive is
  removed. Driver Check-in and the race fall back to the first truck shown (an MTM2 truck), but the Garage still reads
  the stored name, so it shows the Evo garage (the tread with Studded, the five sliders) for a truck that has none.
  Fix: the Garage takes the same truck as the race.
- **OMC:** already changed (the user's report, 2026-12-03): `screens::garage::Garage::new` reads
  `MenuContext::player_truck` (the driver's truck, or the first shown). Fixed the same way in OpenMTM2 (`garage.js` `driverTruck`).

### The Driver Check-in preview cannot be turned or zoomed, and circles too low

- **OpenMTM2:** `src/render/truck-preview.js` (`placeCamera`: `CAMERA_HEIGHT_FT` 11.5, `ORBIT_RADIUS_FT` 20, a 60
  degree lens, the circling never stopped) with `src/ui/screens/drivers.js`.
- **What happens:** the camera circles the truck from 11.5 ft up and the player cannot steer it: no look at a side or
  the tires of the player's choosing, no closer or wider view. The user wants it a little higher, as classic MTM2's
  garage view feels (MONSTER_EXE_ANALYSIS.md, "Driver Check-in truck preview", the exact camera unknown).
- **OMC:** already changed (the user's request, 2026-12-03, OMC's own features): the turn camera circles higher
  than OpenMTM2's (its eye 14 ft over the floor against 11.5), looking at the truck 2.5 ft up. A drag across the preview turns the camera round the truck
  left or right, and the circling comes back 3 s after the press is let go, easing up to speed over 1.5 s; the wheel
  zooms, the circle from 8 ft out to the garage's walls (`MODELS\GARAGE.BIN`'s box less 1.5 ft), and past them
  zooming out widens the lens from 60 degrees up to the widest the Field of view option gives (120 degrees across a
  4:3 screen, about 104.8 up it). Zooming back in narrows the lens first. The zoom is kept while the screen stays,
  for any truck picked. `menu_preview` with `ui::Ui::drag_area` and `context::PreviewControl` (`screens::drivers`),
  the room's box from omc-assets `preview::PreviewLayout::room`. The Winner's Circle's still keeps the old camera.
  Fixed the same way in OpenMTM2 (`game/preview-camera.js`, `render/truck-preview.js`).

### The race HUD's text has no size of its own

- **OpenMTM2:** `src/ui/screens/race.js` (the timing board and the drive mode, `driveHud`, at
  `render/bitmap-text.js` `hudFontScale`: one whole step per 720 lines), `src/render/race-gauges.js` (the gauges'
  figures) and `src/ui/loading-board.js`.
- **What happens:** the HUD's text grows only with the window's height, in whole steps, so on some screens the timing
  board (Lap, Best, Clock, Back, Place) and the other race text are too big, and nothing makes them smaller. Fix: an
  Options setting for the race HUD's text size.
- **OMC:** already added (the user's request, 2026-12-03, an OMC feature): Options, Advanced, "HUD text size", 50% to
  150% in steps of 10, 100% the game's look (`Settings::hud_text_size`, JSON `hudTextSize`, saved with the others;
  `omc-rules` `options_lists::hud_text_scale`). It scales the timing board (every kind: the race's, a drag's, a Summit
  Rumble's, a mode's own rows, the free camera's), the gauges' figures (the dials keep their size), the drive mode and
  the race's end loading board. The version mark (`hud_draw::watermark`) keeps its own size on every screen. OpenMTM2
  is to get the same setting.

### The FPS graph reads a limited rate the display does not divide as slow frames

- **OpenMTM2:** `src/ui/fps-counter.js` (`barColor`, one column per pixel taking its worst frame) fed by
  `src/ui/screens/race.js` `loop` with the animation frames' timestamps (`frameTime`, render/frame-limit.js).
- **What happens:** under the Frame rate limit the frames are shown on the display's refreshes, so at a rate the
  display's does not divide they come a whole number of refreshes apart, one under the interval and one over it: 60
  FPS on a 165 Hz display is 3, 3, 3 and 2 refreshes (18.18 and 12.12 ms, 16.67 ms on average). Three frames in four
  are over 16.67 + `FPS_BAR_SLACK_MS`, and with 300 frames over 200 columns nearly every column holds one: the graph
  is all yellow while the race runs smoothly at 60. Fix: a frame on the refreshes either side of the limit's interval
  counts as the interval; a frame a refresh or more further off still shows.
- **OMC:** already changed (the user's report, 2026-12-03): `omc-rules` `frame_limit::counted_frame_ms`, the FPS
  counter's time in `app.rs` (`counted_dt`). Fixed the same way in OpenMTM2 (`frame-limit.js` `countedFrameMs`).

### A 4x4 Evolution 2 vehicle whose tires have no detail level is drawn without wheels

- **OpenMTM2:** `src/worker/foreign-truck-build.js` `evoTruck` (its `tire` looks up only
  `MODELS\<tireModelBaseName><16|12|08><L|R>.SMF`), and `src/worker/sim-worker.js` (the MTM2 model's
  `S.createTruckParams` for an Evo vehicle, `spec.truck.evo`, from its full-droop anchors).
- **What happens:** 4x42.exe names a vehicle's tires one of three ways (`0x5ef9ac`, its `%s16l%s` and `%sl%s`
  formats): `<base>16l.smf` and its 12 and 08 levels when `MODELS\<base>16l.smf` exists, else `<base>l.smf` and
  `<base>r.smf` for every level when `<base>l.smf` exists, else `<base>l.bin` and `<base>r.bin`. Add-ons use the
  second: fordWRC.pod's Ford (`Tire Model Name: XLS12`) carries `MODELS\XLS12l.smf` and `XLS12r.smf` with its own art
  (`ART\XLs12de.RAW`). OpenMTM2 finds neither, so the car is drawn without wheels and rolls on MTM2's 3 ft tires.
  Found, the tires show a second fault: under MTM2's physics (the default rules) the vehicle hangs on MTM2's springs
  from its `static_bpos`, which 4x42.exe treats as full droop (EVO2_PHYSICS.md 5.4), with MTM2's 1 ft sag where the
  game's default springs give half the travel (`setSprings`, 0x5ecba0; 0.5 ft for the Ford's 1 ft). The Ford sat
  half a foot low, its sills in the ground and its origin at the ground's height, so the chase camera, which steps
  out from the origin and stops at the ground, stood at the origin under the ground. Fix: the exe's three names in
  `evoTruck`'s `tire`; and in sim-worker.js, for an Evo vehicle without `restHubs`, the anchors
  `cprAnchorsForSag(anchors raised by min(faxle.maxcompr, raxle.maxcompr) * 0.5, params.sagFt)` (OpenPhotex
  `evoSprings` at 0.5 gives that sag), as it does for a CPR car. The Evo physics and the session's init are unchanged.
- **OMC:** already changed (the user's report, 2026-12-03): omc-assets `foreign_truck` `evo_truck` (the `tire`
  lookup) and omc-sim `cpr_anchors::evo_rest_hubs`, used by `session::create_truck`'s MTM2 branch; tests
  `crates/omc-assets/tests/evo_tire_names.rs` (Evo 2's TRUCK.POD; the Ford itself with `OMC_FORDWRC=<fordWRC.pod>`)
  and `cpr_anchors`' own. Every Evo vehicle raced under MTM2's physics now rests at 4x42.exe's ride height, not only
  the Ford. Fixed the same way in OpenMTM2 (`foreign-truck-build.js`, `evoRestHubs`).

### The next race forgets a view the short camera cycle picked

- **OpenMTM2:** `src/ui/screens/race.js` (`viewMode`'s start: `viewList().includes(savedView)`, with `nextView`
  saving `settings.view` from `shortViews` when "Short camera cycle" is on).
- **What happens:** with Options, Advanced, "Short camera cycle" on, the Camera key steps through the views the player
  listed, which may be views of another camera system: the default list is MTM2's Cockpit, Chase Near and Chase Far
  (0, 1, 2), and the default system is OMTM2's (0, 19, 14). The view picked is saved, but the next race keeps a saved
  view only when it is one of the camera system's own, so every race after the first starts in OMTM2's Chase Far.
  Fix: the start keeps a saved view the Camera key reaches, the system's views and, with the short cycle on, its views.
- **OMC:** already changed (a player's report, 2026-12-03): `omc-rules` `camera_rig::CameraRig::new`, test
  `the_short_cycles_view_is_kept_for_the_next_race`. Fixed the same way in OpenMTM2 (`cameras.js` `startView`).

### A tilted animated camera-facing model loses its tilt past its first frame

- **OpenMTM2:** `src/render/track-scene.js` `tiltedParts` (0.8.0), used by `placeAnimatedObjects`: it tilts each part
  with `geometry.clone().applyMatrix4(tilt)`, which takes the geometry's `position` and `normal` but not its
  `morphAttributes`. The morph targets are absolute (`morphTargetsRelative` false), so a keyframed type 8 or 9 model
  with a pitch or roll is tilted at its first frame and drawn upright as it plays the others. Fix: tilt the morph
  targets too.
- **OMC:** `track_scene::adapt_with` does the same: the mesh and frame 0 of its keyframes tilted, the other frames as
  the model has them.

### A crushed car's cab vanishes inside its body

- **OpenMTM2:** `src/render/track-scene.js` `poseCrushed` played the cab's model by its crush as a share of the most it can
  be, 0 to 1, so at the full crush it stood at the flat frame, 2.3 ft under the body's top on the stock wreck. MONSTER.EXE
  (0x54ec00) takes the crushed fraction itself, 0.4375 at most there, which leaves the roof level with the body's top.
- **OMC (fixed, 2026-12-24):** `omc-rules` `keyframe_spline::crush_weights`. Fixed the same way in OpenMTM2
  (`shared/keyframe-spline.js` `crushWeights`).

### FM109's train falls off its bridge to the valley floor

- **OpenMTM2:** `worker/evo-track-build.js` runs 4x4 Evolution 2's CTrain as MTM2's moving object
  (`moving-object.ts` `stepMovingObject`): its height is the terrain's, or an MTM2 ground box's (`ra0`/`ra1`), which a
  4x4 Evolution level has none of. FM109's bridge deck is a CCollisionBox (25 x 3.8 x 699.5 ft, top 508 ft) over a
  valley up to 70 ft deep, so the train drops to the valley floor and climbs back out. 4x42.exe sets a train's height
  from the ground under it (EVO2_EXE_ANALYSIS.md 5), and the train crosses on the deck.
- **OMC (fixed, 2026-12-15, user report):** with `evoWorld` (the 4x4 Evolution track build) a moving object rides the
  highest of the ground (the meshes too) and the solid scenery boxes under it, counting only surfaces under its bottom
  or a 4 ft step over it (`session.rs` `box_top_under`). crates/omc-assets/tests/evo_train.rs checks FM109's train
  stays at 508 ft across the valley. Fixed the same way in OpenMTM2 0.8.0 (`sim-worker.js` `boxTopUnder`).

### A sliding tire's snow rut is laid brighter than the snow, in blocks

- **OpenMTM2:** `src/render/tire-tracks.js` (the rut's colour: `trackCover *= trackPress`, then `trackOutput`), with
  `trackPress` from `src/render/tire-effects.js` (`1 + RUT.slideDeeper * sliding` on soft ground, `slideDeeper` 0.5
  in `src/game/particles.js`).
- **What happens:** a tire sliding on snow presses up to 1.5, and the rut's cover of its own lit colour is multiplied
  by it with no limit. Over 1 the rut is drawn up to half again as bright as it is lit, with a negative alpha that
  takes the snow under it away (the scene is drawn into half floats under lens effects and anti-aliasing, so nothing
  clamps it). The press is a piece's own, so ploughed snow where trucks slid shows as bright and dark rectangles a
  piece long. Fix: `trackCover = min( trackCover * trackPress, 1.0 )`. The darkening beside it is already held to 0.9.
- **OMC:** copied (2026-12-08): `tracks.wgsl` `fs_main` (`cover *= press`). Checked with the clamp in a test build:
  the rectangles go and the ruts read as packed snow.

### The smoothed ground's light steps under a low sun

- **OpenMTM2:** `src/worker/relief-mesh.js` (`buildReliefMesh`, `put`: a vertex's normal kept in normalized bytes).
- **What happens:** a byte's steps of 1/127 tip the normal by up to 0.45 degrees from one vertex to the next. Under a
  sun 8 degrees up (Dusk) one step is about 5% of the light on flat ground, so a smooth hill's light can fall in faint
  terraces along its contours. Fix: keep the normal in floats.
- **OMC:** fixed (2026-12-13): `relief_mesh.rs` `put` keeps the normal whole (the vertex holds floats either way);
  rounded to bytes the normals are still the JS's (`js_mesh::the_mesh_is_openmtm2s`). Fixed the same way in OpenMTM2 (2026-12-20: `relief-mesh.js`, floats).

### The helicopter sets trucks down inside a converted track's ground

- **OpenMTM2:** `src/worker/sim-worker.js`: `heliGround` (the computer trucks' lift) and `courseGround` (the player's
  drop) read the meshes from 6 ft over the course's height, and the game's lift (`liftOff`) takes its hover over the
  truck's own ground, the bare terrain under the meshes.
- **What happens:** on mcm1conversion's Sky Lane (MCSKYLANE.POD) the whole ground is ground models with triangle
  collision. The course runs up to 26 ft under the jumps, and the heightfield lies up to 20 ft under the models. So the
  helicopter carried computer trucks through the hills and set them down inside the ground, where they stuck (and
  were lifted again and again) or fell through to the heightfield. The player's helicopter sometimes dropped the truck
  inside the ground too (user report 2026-12-18, with images).
- **OMC (fixed, 2026-12-18):** `session.rs`: `HeliGround` takes the highest surface up to `SURFACE_ABOVE_FT` (15 ft,
  OpenMTM2's spawn rule) over the course's height or the carried truck, whichever is higher. A lift just begun has its
  hover made over that, and a truck inside the ground there is set over it. `World::course_ground` reads 15 ft over the
  course. Where the course runs inside the ground (only the bare terrain under it, the meshes over the terrain 48 ft
  all round), the drop goes on the lowest mesh face within 40 ft over it. The computer trucks' course height
  (`CourseGround`) keeps 6 ft: at 15, SNAKE under CP4 left OpenMTM2's trace. Measured on Sky Lane with 8 computer
  trucks over 10 minutes: OpenMTM2's physics went from trucks stuck under the ground and lifted in loops to none. CP4's
  physics went from 51 times under the ground (32 while driving) to 10, all while driving fast, which is CP4's own
  40 ms step passing through a face (not fixed). Player drops at 130 course spots: 4 inside the ground before, none
  after. Fixed the same way in OpenMTM2 (`sim-worker.js`).

### Computer trucks are set down below ground boxes by the helicopter

- **OpenMTM2:** `src/worker/sim-worker.js`: `heliGround` (the computer trucks' lift) is made only on tracks of
  meshes, and the flight ground otherwise reads the bare terrain, not the `.RA0`/`.RA1` ground boxes.
- **What happens:** on a track whose course crosses ground boxes raised over the terrain (Montana's 148 to 150 ft
  slabs over 128 ft terrain), the helicopter targets a segment start or arc entry on a box but descends to the terrain
  height there. The computer truck is dropped below the box top and wedged in it, and is lifted again and again.
- **OMC (fixed, 2026-12-21):** `session.rs`: `HeliGround` includes the top of the ground box under `(x, z)` when it is
  higher than the terrain or mesh surface, and is used whenever the track has ground boxes as well as meshes. Fixed
  the same way in OpenMTM2 (`sim-worker.js` `heliGround` and `groundBoxTop`). Tests:
  `crates/omc-sim/tests/heli_ground_boxes.rs` and OpenMTM2's `tests/heli-rescue.test.mjs`.

### The sky and the backdrop show through Foggy with the fog as a volume

- **OpenMTM2:** `src/render/weather-scene.js`: `skyShown` drew the sky in every weather when the fog is a volume, and
  the track's backdrop was drawn in every weather, for the volume to veil.
- **What happens:** in Foggy (and Dense Fog, Snow and Pitch Black, the weathers that show fog alone) the realistic sky's
  clouds and the backdrop's hills showed through the fog (user report 2026-12-18, with an image).
- **OMC (fixed, 2026-12-18):** `renderer.rs` `sky_in_weather`: the sky, the realistic sky and the backdrop are drawn
  only in the weathers with a sky, the fog as a volume or not. Fixed the same way in OpenMTM2: `skyShown` no longer
  reads the volume, and `applyFog` hides the backdrop (and tells the volume there is none) in those weathers.

### An MTM1 track's start lights stay near black with "Truck lamps" off

- **OpenMTM2:** `src/worker/track-build.js` `startLightColours` filled the lamps with level palette indices 1 (red)
  and 2 (green), MONSTER.EXE 2.00.42's (`FUN_00548de0`), on every track. MTM1's `0x41d830` fills `STRTRED.RAW` with
  0x9c and `STRTGRN.RAW` with 0xd6 (`MTM1_MONSTER_EXE_ANALYSIS.md` 5.6); an MTM1 palette holds (8, 8, 8) and
  (16, 16, 16) at 1 and 2, so on CIRC1 to CIRC5, CASTLE, DEMO and ISLAND neither lamp lit.
- **OMC:** copied it in `omc-assets` `track.rs` (`render.start_light_colours`).
- **Fixed in both (2026-12-18, user):** `START_LIGHT_INDICES` and `MTM1_START_LIGHT_INDICES` in both builds; MTM1
  tracks take 0x9c and 0xd6.

### Far scenery paler than the fog in Foggy, Dense Fog and Snow

- **OpenMTM2:** `src/render/atmosphere.js` `mtmFogOver` gives what the fog hides its tint toward the sun (`mtmFogTint`)
  lit as the fog where the eye stands (`mtmFogHere`). Where the weather draws no sky the picture behind the world is
  the plain fog colour, so far trees and hills hidden by the fog came out paler than it (Foggy on TPARK at Max:
  158 against 138).
- **OMC:** copied it in `atmosphere.wgsl` `over_from`.
- **Fixed in both (2026-12-18, user):** in the no-sky weathers what the fog hides wholly takes the fog's own colour
  (`mtmFog[ 9 ].x`, `atmosphere.fills`; OMC `misc.w`); partly fogged things keep the tint.

## Found in OpenMTM2-Server (the LAN codecs OMC ports natively)

These are in the server project's code that OMC speaks directly instead of through the desktop helper. They are
listed here so they are fixed in the same pass.

- **`dplay/codec.js` `writeSuperPackedPlayer`:** a non-system player without `systemPlayerId` gets 0, where
  `writePackedPlayer` writes the player's own id (`?? p.id`). The provider always sets it.
- **`dplay/codec.js` `frame`/`prefix`:** a body of 1 MiB minus 20 bytes or more wraps the 20-bit size and corrupts
  the stream without an error.
- **`dplay/codec.js` `splitDatagram`:** a bare UDP player message can be misread as prefixed when its idFrom's top
  12 bits form a valid token and idTo's low 16 bits are 2 (rare; ids are XORed with a random key).
- **`dplay/provider.js` PING:** `machineOf(msg.fromId).chatter++` throws when the player is known but its machine is
  not (caught and logged).
- **`cp3udp/node.js`:** DATA and RELIABLE trust the sender id in field B, and DATA is taken from unknown addresses,
  so anyone on the network can inject or spoof messages, which the host relays.
- **`cp3udp/codec.js` `encodeRoster`:** an address of more than 4 parts writes into the next entry or throws
  `RangeError` (cannot happen with real peer addresses).
- **`dplay/provider.js` with OpenMTM2's `src/net/legacy-session.js`, no seating at a joiner's start:** the host
  sends the 0x87 slots and 0x8a over UDP but the 0x14 start over TCP, and Node's async `dgram.send` lets the start
  overtake the slots, so the joiner's start event has no entrants (seen JS against JS). OMC joining a JS host does
  the same; the slots land just after.
- **`dplay/provider.js` `join()`:** a failed second REQUESTPLAYERREPLY leaves `session` set, so the next join says
  "Already in a session"; `host()` does the same when 47624 is taken.
- **`dplay/provider.js` `onAddForwardRequest`:** a session reset while the ADDFORWARDACKs are pending makes the
  reply read `session.name` on null, an unhandled rejection that kills the helper.
- **`dplay/provider.js` `resetSession`:** its 200 ms timer ends every outgoing connection, including ones a new
  session opened in that time.
- **`dplay/provider.js` `start()`:** when TCP binds and UDP fails, it never retries and UDP sends are dropped silently.
- **`cp3udp/node.js`:** the host relaying a payload over 1200 bytes throws inside the datagram handler, so one
  datagram can crash the host. OMC's port drops that relay instead of crashing (the one place it differs).
