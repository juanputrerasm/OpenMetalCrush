# Changelog

## v0.9.0_b2

- **MTM2.2 trucks in one `.TRK`**, the format's new form: one file that older games show in one piece and this one with its
  parts, flags and engine sounds. `.TR2` trucks go on working. Where both are there, the `.TRK` is used if it has parts.
  Community Patch 4's axle entries are read but not drawn yet (OpenMTM2's `docs/DESTRUCTIBLE_TRUCKS.md`).
- **Rocking trucks flip back** (Options, Advanced, CP4; off by default), from Community Patch 4 beta 0.56 hotfix 5: the 5 second
  count that turns your overturned truck back onto its wheels keeps going while the truck rocks or bounces on its side or
  roof. Under the OpenMTM2 and CommPatch4 physics (`cp4_flip_hold`).
- **Hood view for every truck**, from Community Patch 4: the camera sits over the back of the hood, at a height worked out from
  the truck's own body. It comes after the cockpit on the Camera key, in every camera system and in replays, and can join
  the short view cycle. 4x4 Evolution vehicles keep the Hood view they had (`cameras.rs` `cp4_hood_eye`).
- **Sunrise** (Races, Time & Weather, Custom; PR #66 by och-dx), on tracks that have both Day and Dusk, with any weather. The
  sun stands low, opposite Dusk's. In single races and fly-bys only: replays and online races keep the weather's own time.
- **The sun and the moon show better** (PR #66): the sun stands at 7 degrees at Sunrise and 10 at Dusk, the moon at 12 at Night, and
  their discs no longer depend on Lens flare. Lens flare now draws one soft glare, hidden by whatever stands before the
  sun and dimmed by clouds, in place of the flare pictures of `SUN.TXT` (`sun_flare.rs`).
- **Hill Following has clearer names and a new choice** (Options, Advanced, Cameras; PR #71 by och-dx): Classic is now Standard,
  Advanced is now Aggressive, and **Balanced** is halfway between the two. Your setting and the default stay as they were.
- **Crashes and the suspension sound apart** (PR #64 by och-dx), for every truck: a crash is as loud as the hit is hard, and the
  suspension thumps only near the end of its travel. Engines, tires, crashes and suspension are balanced separately, and a hard
  hit lowers your engine for a moment. Replays keep the sounds they had.
- **4x4 Evolution 2's own recordings** (PRs #64 and #75 by och-dx) for its vehicles' engines and tires, when its `SOUND.POD` is
  mounted beside MTM2's ([VEHICLE_AUDIO.md](VEHICLE_AUDIO.md)). Each recording is looked for by itself, so an archive
  with only some of them works too, a retail one among them. An object whose own sound is missing makes the standard one
  for its type. **Sound file preference** (Options, Sound) picks whose file plays when MTM's and Evolution's have the same name.
- **Trucks no longer shake against walls and posts under the OpenMTM2 physics** (PR #74 by och-dx). The original lets a truck up
  to 3 inches into a wall, then pushes it out at once, over and over; MTM1, MTM2, CommPatch4 and the other physics keep
  that. Narrow posts stop the truck where its body or tires meet them. Not in OpenMTM2 yet.
- **Fixed a crash with Direct3D 12**, at some moment while a race loaded or after it. Shaders built on several threads
  could be freed while still in use, by a bug in the graphics library (wgpu) that its next version fixes; its fix is
  taken over in `vendor/wgpu-hal`. The party modes, Deathmatch among them, build more of them at once than a plain race.
- **V-sync keeps to the display's exact refresh on Windows.** Windows lists a display's rate as a whole number, 75 for
  one that refreshes 74.97 times a second. Where the driver or the desktop did not hold the frames back itself, the
  pictures slipped against the display: some seconds of slow motion, then smooth again, over and over, with the frame
  rate counter steady. The exact refresh is now asked of Windows, and a frame is timed to be finished halfway between
  two. (`openmetalcrush` `display_clock.rs`, `omc-rules` `frame_limit.rs`)

## v0.9.0

- **Extension Manager** (Options, Extensions), as in OpenMTM2: every extension in one list by name,
  and beside it the chosen one's category, version, author and the game versions it works in, its settings, and a button
  to disable or enable it. The ten built-in modes can be switched
  off, which takes them out of the Races screen's Mode list (`omc-ui` `extension_manager.rs`).
- **A mode's laps, minutes or goals are set on the Races screen alone**, no longer in Options too.
- **"Names over the trucks" is no longer an option of Combat and Deathmatch.** Both start with the drivers' names on, as
  the other modes do, and the Names key (N) changes it in the race.
- **Extensions can be imported from a POD**, exported, switched off and removed. The same file works in OpenMTM2; the
  format is on the OpenMTM2 Project site (`proposals/extension-format.md`). This version runs mutators that change how
  wheels drive and brake, in single races only. Imported modes and online rooms are still to come. Races with a mutator
  on give no Hall of Fame entry, Time Attack record or ghost.
- **MTM Drivetrain**, PR #45 by och-dx as an extension, is the first: a handbrake and seven wheelspin choices.
- **32 Trucks**, a new extension: races of up to 32 trucks, wherever eight can race. The others line up behind the first
  eight along the road. Not on drag strips, in Parallel races or online. Pick them in Computer Opponents, or press Fill:
  up to 31 against your own truck, or 32 with Spectator mode ticked.
- **Simulation Drivetrain**, a new extension from OpenMetalCrush PR #58 by och-dx: the engine, torque converter, gearbox,
  differentials and brakes of a real monster truck, for the player's truck. Its diesel, supercharger and nitrous have their
  sounds, the exhaust can smoke and burn, and trucks crash by their weights. A 4x4 Evolution truck under its own physics
  is driven by its own engine, gears and differentials. A readout shows the torque and speed of each wheel. It is not part
  of the game itself.
- **Extensions can do more**: replace a truck's whole drivetrain, change its weight, springs and gears, make room for more
  trucks, and read a new key, Extension Action (E; Options, Keys). They can also have sounds of their own, throw smoke and
  fire, draw on the race screen, decide what happens when two trucks crash, and keep settings for each truck ("Settings for" on the extension's
  page).
- **Type filter in Computer Opponents**, as in Driver Check-in.
- **Time & Weather**, as in Community Patch 4 beta 0.56: "Custom..." at the end of the list picks the weather and the time
  of day apart, such as rain at night. It works in online rooms too.
- **The pit stop (X) takes as long as "Wheels back on after"** (Options, Game), or 2 seconds when that is never.
- **Trees of 4x4 Evolution tracks are solid, and lean when a truck pushes them.** They were not solid at all. As in
  4x4 Evolution 2, the trunk stops the truck and the tree leans up to 10 degrees while it is pushed, less the thicker it is.
- **A fly-by has the loading bar.** The menu no longer freezes while its track is built.
- **About** names the project, then OpenMetalCrush with its version and build, in bold on the menu's own background.
- OpenPhotex 1.7.10.
- OpenPhotex: an optional wheel hook in the MTM truck step (`wheel_hook.rs`).
- **Races screen redone on the modern menus.** A tab for each game with tracks (MTM2 with MTM1's, EVO with both
  Evolutions, CPR, TV/F3, HB), no header row, and more room for the names. The track's picture has the games' own shape
  and fills its frame, with "Circuit (MTM2, SI2)", its POD and its location in the corner. Clicking it opens
  everything known of the track, its `.TXV` included. Mode, laps, weather and Computer Opponents are larger, in one row
  under it. "Selected" is gone. (`omc-ui` `races.rs`)
  The game tabs are drawn as folder tabs on one box with the filter and the list, and the labels are Arial, as
  Driver Check-in's.
- **Driver Check-in says which truck format a truck is**: MTM2 (Classic), MTM2 (2.1) or MTM2 (2.2).
- **The game no longer looks at MONSTER.EXE.** What is mounted decides: the classic menus are offered when their
  pictures are there (the trial, the full game and its official patches), the 3D cockpit when Community Patch 4's or
  the free pack's default cockpit is. Only the start-up files, sounds and trucks are required, found by their files and
  not by archive names. The installed version is no longer shown. (`omc-rules` `mounts.rs` `GameFeatures`)
- **PODs can be dragged to a new place in the POD manager.** Up and Down stay. (`omc-ui` `pod_manager.rs`)
- **TXV6 sky and fog settings** (Options, Advanced, OMTM2): Track sky colors, Track sky image and Track fog, each on by
  default, switch a version 6 track's own sky and haze on or off (`txvSky`, `txvSkyImage`, `txvFog`). They apply from
  the next race. The track's light tint has no switch.
- **Options tidied up:**
  - "3D cockpit" and "Cockpit shadows" are gone from Advanced, CP4. The cockpit is the one the mounted archives hold, 2D or
    3D, and a 3D one always has its shadows. A choice stored as off no longer counts.
  - "Skip hidden scenery" is gone from Advanced, OMTM2: hidden scenery is never drawn.
  - Course map, Checkpoints on the map, Map line thickness and Map transparency have their own section, "Minimap", in
    Advanced, OMTM2. "Race rule walls" moved from MTM1 to CP4.
  - Renamed: "MTM2 Classic water reflections", "MTM2 Classic truck reflections", "Default Circuit laps", "Default Rally
    laps", "Default Summit rumble minutes" and "CPR user skill level".
  - "Combine roof lights" is an ordinary row below "Roof light intensity", and the Keys pages' headings have the size of
    every other section's.
- **A track's sky picture is drawn at any size.** Only square ones were, so most were left out without a word. One at
  least 6 times as wide as high goes once round the horizon; any other covers a quarter, four times round. Without sky
  colours it lies over the level's own sky.
- **Realistic sky draws a version 6 track's sky colours and picture**, which it left out. The picture stands in front of
  the clouds and the sun ([SKY.md](SKY.md)).
- **Ground models no longer look wet with PBR.** Their `.SRF` surface was lost, so dirt was drawn as concrete, and the
  model's shiny flag lacquered it. That flag now counts on a track only with a normal map or a material record.
- **A message or the question whether to quit takes every click and key.** The Races, Tournament and drag weekend
  screens still took them underneath, so Cancel could open the track's details over the question (`ui.rs` `held`).
- **Parts with an animated texture glow, as in Community Patch 4.** On ZooN MooN in Pitch Black the track lights'
  lamps, the lightning, the flag and the static now stay bright. Only the animated part glows, not the post or tower
  that carries it. (`track_scene.rs` `full_bright`)
- **4x4 Evolution trucks have their suspension**: the drive shafts, control arms, shocks, leaf springs and driveshaft,
  each as the truck's `.TRK` asks. The game makes them in code, so no model file holds them, and trucks without a solid
  axle (the race trucks, HumEVsRE.POD's Hummer) stood on nothing. AMT.TRK's bars and shocks, which OpenMTM2 had,
  are drawn too. (`omc-rules` `evo_suspension.rs`)
- **From Community Patch 4 beta 0.56** (read from its EXE; its author provided no source code), in both games:
  - **CommPatch4 and OMTM2 physics:** the automatic gearbox no longer costs 10 % of the torque, Reverse pulls while the
    truck still rolls forward, and a pushed prop comes out of the ground as it travels instead of popping out. The MTM2
    and MTM1 physics are unchanged. (`omc-sim` `session.rs`, OpenPhotex)
  - **Accurate hit spin** (Options, Advanced, CP4; off by default), for the same two physics: a prop hit off its center
    spins, moves less for it, and slows by the ground's friction. A prop whose model has Community Patch 4's `MPHY`
    record turns about its own center of gravity. An online room uses its owner's choice. (OpenPhotex `cp4/hit_spin.rs`, `omc-sim` `session.rs`)
  - **Loops built of flat boxes hold a truck**, for the same two physics (not with Classic collision), and the chase
    cameras follow it round, in replays too. An edge of a crushable car met at a glancing angle no longer throws a wheel
    further than two tire radii.
  - **Modern ramps:** a truck whose rear wheels still touch a box or ramp level with the lip gets the ramp's launch too;
    one standing on end is neither turned nor launched; and the slope is right where an axle stands on a box or the ramp's
    foot is off the ground. (OpenPhotex `cp4/box_loops.rs`,
    `modern_ramp.rs`, `edge_depth_radii`; `omc-assets` `surface_models.rs` `camera_hit`)
  - **Vehicles that crush where they are pressed**, for the same two physics: a vehicle box whose model has Community
    Patch 4's `MCRU` record dents under the tires and the truck's body toward the crushed shape its author made, and
    trucks drive over it and over rows of them without hanging between two. With the MTM2 and MTM1 physics it stays a solid
    box. "Realistic car crushing" adds the glass, dust and sparks. Replays show the dents, the fly-by does not. (OpenPhotex
    `cp4/crush_car.rs`, `omc-rules` `model_crush.rs`)
  - **AI Speed** goes from 50 to 130 %, with its own value for drag races and for Summit Rumbles (Options, Game), and
    one remembered for each track, set in Computer Opponents. An online room uses its owner's. (`omc-rules` `settings.rs`)
  - **Hide** in the replay's controls, or H, puts the bar away; H brings it back. (`replay_bar.rs`)
  - **The racing line lies on ground boxes and ramps**, and crosses short gaps between them. (`omc-rules` `line_ground.rs`)
- **The lobby downloads what you don't have.** A track or truck in the room that is not installed is named under the list,
  and "Get them" opens a window that finds each one on mtm2.com, downloads it, adds it to POD.INI and mounts it without
  leaving the room. One that is installed but switched off is offered to be switched on. (`omc-rules` `lobby_missing.rs`,
  `openmetalcrush` `lobby_missing.rs`)
  Where several of mtm2.com's items hold the file, a track with the host's own checksum comes first, then the newest.
- **Snow on props**, as in OpenMTM2. With Snow cover, snow settles on the track's objects as it does on the ground: on what
  faces up, less along the course, none under a roof. A prop that is knocked away sheds its snow and has it back after
  four minutes. (`omc-rules` `prop_snow.rs`, `world.wgsl` `PROP_SNOW`)
- **Drag weekends in online rooms**, with computer trucks: on a drag strip the room's owner fills the field to 4, 8 or 16
  trucks or leaves it to the people. Everybody qualifies at once, a round's pairings are run at once, and who is out
  watches. A computer truck is driven by the machine of the person it races. Rooms are shared with OpenMTM2. Needs a
  room server with `dragWeekend/1`. (`omc-rules` `net_weekend.rs`; OpenMTM2's `docs/MULTIPLAYER.md`, "Drag weekends")
- **Community Patch 4 beta 0.56's new 3D cockpits** (cockpit_hipol.pod, cockpit_lopol.pod), mounted above cockpit.pod: the
  shifter shows the gear by its lamp's own letter, in the gear's color, at any resolution; the six small needles are lit
  with the headlights (where they are is from OpenMetalCrush PR #48 by och-dx); rubber and padding are dull and the metal
  shines, as the files' reversed shine masks mean it. The 3D cockpit's normal and occlusion maps are loaded.
  (`omc-assets` `cockpit_atlas.rs`)
- **A 3D cockpit added in the POD manager follows the mount order.** An archive holding only a cockpit was not known as
  MTM2's, so it was looked through last wherever it was; one listed in `POD.INI` was already right. (`omc-assets`
  `addons.rs` `detect_archive_game`)
- **Five ray tracing and anti-aliasing improvements by och-dx:**
  - **Global illumination has a new method, RTGI V2** (PR #49), in four presets from Low to Ultra (Display, Ray tracing).
    It removes the shimmer in bounced light. Your setting stays as it was: Off or Original.
  - **Ray-traced ambient occlusion is steadier** with every anti-aliasing mode (PR #50). It traces two rays a point.
  - **TAA no longer shakes lights and reflections** while parked or pulling away, and follows moving objects better, with
    temporal upscaling too (PR #51).
  - **The soft edge of ray-traced sun shadows is sampled more evenly** (PR #52).
  - **Less headlight light leaks onto the ground behind obstacles** (PR #53).
- **OpenPhotex's newest fixes** (1.7.9, after 8fae578): MOD music plays arpeggios, loops and repeated rows right, a "->" or
  "//" inside quotes no longer splits a line of a 4x4 Evolution script, and damaged files with impossible counts no longer
  hang the game.
- **The finder (F) works with Community Patch 4's new cockpit.pod in the place of the game's own.** Its art is only in the
  original COCKPIT.POD, so nothing was drawn. The game now draws the ring, arrow and dot itself where the art is missing.
- **The 3D cockpit is no longer pale and blue-gray in the shade.** Natural light lit the inside of the cab with the whole
  blue sky, as if it had no roof. That light is now half as strong there, and nearly neutral. (`light.wgsl` `cab_tint`)
- **No more black screen on a Mac with ray tracing and MSAA.** Together they took a third of a second a frame until the
  picture went black. SMAA takes MSAA's place while ray tracing is on (`visuals.rs` `traced_aa`).
- **Knocked objects no longer vanish** (PR #57 by CH-MM5). A placed model with a placement knocked loose (signs, cones,
  crates, posts) could be left out of the picture by its old box, where it had stood. It is now always drawn from the
  frame it first moves (`occlusion.rs` `prepare_culled`, `renderer.rs`).
- **GOLD's collision boxes (Ctrl+B) follow what moves** (PR #55 by CH-MM5): trains, 4x4 Evolution's path objects and
  boxes knocked away. Animated objects without a collision box get one round all their frames. (`track_scene.rs`
  `CollisionBoxes`)
- **Tracks with thick vegetation run much faster.** On Terramar Speedway (OOPSTERR.POD: 8,500 trees and 570,000 clumps of
  grass), at 2560x1440 with everything on, a frame on an M5 went from 25.3 to 13.7 ms, from 26.9 to 15.1 ms with global
  illumination, and from 64.6 to 43.5 ms with every ray-traced part. Tracks without vegetation gain by what the mirrors, the water and the sky no longer draw.
  - Each picture draws only the vegetation in its own view, in smaller chunks. Before, all of it round the camera was drawn.
  - Shadow maps take only what can throw a shadow into them, and grass only within 500 ft. Driving past plants no longer
    has every shadow map drawn again. (`vegetation.rs`, `renderer.rs` `KeptCasters`)
  - Rays see grass only within 500 ft. (`rt.rs` `Plants`)
  - The fine ground of version 6 tracks is drawn in chunks, coarser past 2,400 ft. (`ground.rs` `chunk_plain`)
  - The mirrors, replays, fly-bys and the headset leave out what is outside their view. (`occlusion.rs` `seen_by`)
  - The water's reflection is not drawn while hills hide all the water. (`occlusion.rs` `WaterWatch`)
  - Realistic sky's clouds skip the noise where there can be no cloud. The picture is the same.
- **Ray-traced sun shadows cost much less.** Each pixel now asks for one ray, for what is seen there, in a pass before the
  world is drawn. Before, everything drawn asked for one, hidden or not. On the same track and Mac a frame went from 33.8
  to 17.3 ms with sun shadows alone, and from 39.1 to 29.1 ms with every ray-traced part. Tracks without vegetation gain 2 to 3
  ms. With MSAA the rays are traced as before. (`sun_pass.rs`, RAY_TRACING.md)
- **Vegetation no longer comes and goes suddenly in the distance**, in OpenMTM2 too.
  - Between 900 and 1,000 ft, where a tree's model turns into its flat card, nothing shows through it any more: each takes
    exactly the pixels the other leaves. With TAA or TAAU the pattern changes each frame, so it reads as a smooth fade.
  - Far trees fade over 400 ft before their square of the world goes to its other side. They came and went a whole
    square at a time. (world.wgsl `VEG_FADE`)
  - Trees cast ray-traced shadows at any distance, not only within about 1,000 ft, and grass's thin out from 300 to 500 ft.
    Both appeared in squares while driving. With every tree of OOPSTERR.POD in the rays' scene a frame takes 0.1 to 0.8
    ms more. (view.wgsl `sun_blocked`, `MASK_GRASS`)
  - With ray tracing off, a tree's shadow fades with it instead of going at once. (shadow.wgsl)
- **The 3D cockpit's mirror is solid.** The edges of leaves and grass in it let the windshield show through. (`race_hud.rs`)
- **On a Mac the mouse pointer shows in a race while Command is held**, for the crosshair of the system's screenshot of an
  area (Cmd+Shift+4). macOS keeps the keyboard until an area is picked or Escape is pressed, so with the crosshair
  unseen the truck only stopped answering. Also in OpenMTM2. (`app.rs` `hides_cursor`)
- **Two switches for vegetation shadows**, both on by default, from the next race: "Vegetation shadows" (Options, Advanced,
  CP4; also in OpenMTM2) and "Ray-traced vegetation shadows" (Options, Display, Ray tracing). They cover Community Patch 4
  vegetation and 4x4 Evolution's trees. (`cp4VegetationShadows`, `rtVegetationShadows`)

## v0.8.2_b2

### Saved races

- **Load race starts the track it was saved on.** Races on MTM1, CART Precision Racing and 4x4 Evolution tracks all loaded
  as Farm Road 29. Files saved before this load rightly too, and one whose track is not installed says so
  (`saved_race.rs` `saved_track`).

### Tracks

- **Tracks of two games with one file name are told apart** (4x4 Evolution 2's Castle Rock and Monster Truck Madness 1's
  Highlands Rally are both `CASTLE.SIT`): races, fly-by, tournaments, the last track, the Hall of Fame, ghosts, Save race
  and the replay after a race all take the one picked, not the first of that name. The later one is kept as
  `EVO2:CASTLE.SIT`; every other track keeps its plain name, so nothing saved is lost (`catalog.rs` `CatalogTrack::key`).
  Online, the title sent with the file says which. A saved `.RPL` names the file alone, so it still opens the first.
- Other games' tracks are read through their own game's archives first, as in OpenMTM2 (`track.rs` `scoped_view`).

### Cameras

- **Hill Following** (Options, Advanced, Cameras; PR #47 by och-dx) replaces the "Follow the slope" checkbox: Off, Classic
  (what the checkbox did) or Advanced, which reads the road 42 to 128 ft ahead so the camera eases over a crest before the
  truck does, knows bridge decks, and works out where a jump lands. **Advanced is the default** and the OpenMTM2 preset's;
  the classic presets stay Off. Settings with the checkbox off stay Off, and the rest move to Advanced
  (`cameras.rs` `hill_preview`).
- **Chase cameras no longer drop inside low cars** (rally cars made for 4x4 Evolution, Tiny trucks): the line from the
  truck to the camera starts at least 5 ft over the ground (`cameras.rs` `CAMERA_LINE_FT`, the port's own). The game's
  trucks are placed as before.

### Display

- **Automatic full screen** (Options, Display; `autoFullscreen`, off by default): entering a race puts a windowed game full
  screen, and the first menu screen after it returns to a window. A race started while the menus were already full
  screen stays full screen.

### 4x4 Evolution trucks

- **Fitted parts, as the games draw them:** a truck shows the bush guard, fog lights, skid plates, roll bar and so on that
  it is sold with, and no others. This needs 4x4 Evolution 2's `PARTS.POD` mounted, which serves Evo 1's trucks too;
  without it trucks show no parts. Before, every truck wore every part its model holds (`foreign_truck.rs`).
- **Evo engine counters** (Options, Advanced, EVO; `evoEngineCounters`, on by default): oil pressure, water temperature, fuel
  and boost over the drive mode, for Evo 1 and 2 vehicles. Neither game works these out, so the figures are the port's
  own and never affect driving (`evo_engine.rs`).

### Community Patch 4 beta 0.55 hotfix 3

- **Modern Ramps:** a ramp with Traxx's Modern Ramp values launches trucks by them.
- **Rumbles in tournaments:** a season may hold Summit Rumbles, 1 to 20 minutes each, scored by place.
- **Cockpit shadows** (Options, Advanced, CP4; `cockpitShadows`, on by default): the 3D cockpit's roof and pillars throw the
  sun's shadow on the dash, with ray-traced sun shadows too (`shadows.rs` `cab_fit`).
- **`BACKLIT`:** a `.CPT` may name the cockpit textures that light with the headlights.
- **Online with beta 0.55:** the game announces and accepts its network version, 0x3406. Before, each side refused the other.

### Ray tracing

- **Ray-traced global illumination is much faster on large pictures:** it traces fewer rays the more pixels there are, one to
  2 by 2 pixels up to about 1280x800 and one to 8 by 8 at 4K (`post.rs` `rtgi_divisor`).

### Top-crush cars

- **Realistic car crushing** (Options, Effects; `realistic_crush`, on by default): a top-crush car dents where the tires
  press it. One wheel leaves its own track, the next pass flattens more, and the sides bulge and crease (`car_crush.rs`).
  Glass, bits of metal and paint, dust and a few sparks fly with a crunch, more the faster it is crushed, and a flattened
  car steams for a while (`crush_effects.rs`). It is a sight only: the trucks drive over the car as before.
- **The flattened cab stops level with the body,** as in Monster Truck Madness 2. Before, it was played on to its last
  frame and vanished inside the car. This holds with the option off, too.

### Fixes

- **The helicopter has its two rotors:** the game's own, one over each end, in place of the port's single one.
- **Muddy trucks keep their sun shadow:** on some grounds the mud's colour was read as a flag that hides a truck's shadow
  (`shadow.wgsl`, `MODE_TRUCK`). Ray-traced shadows were not affected.

### Destructible trucks

- **Flags:** a `.TR2` truck may fly up to four flags that hang, stream out with the speed and swing with turns and jumps.
  A flag hangs with its part and goes with it. It is a sight only: nothing about it is sent or recorded (`flag_cloth.rs`, `truck_flags.rs`).
- **Real cloth for flags near the camera** (`flag_sheet.rs`): within 150 ft a flag folds, curls at its free end, flutters with the
  speed, and drops and settles when the truck stops. Farther off it keeps the lighter motion.
- **Engine sounds:** a `.TR2` may bring its own engine and gear change sounds, heard by everyone in the race and in its
  replay. A sound that is missing leaves the game's.
- **Trucks' own engine sounds** (Options, Advanced, OMTM2; `truckEngineSounds`, on by default): off, every truck keeps
  MTM2's engine. It works at once, in a race too.

### Weather

- **Classic rain and snow stop under cover** (`omc-render` `precipitation`, `precipitation.wgsl`; ported from
  OpenMTM2's `weather-scene.js` `fall`): the game's rain sprites, streaks and snow points are hidden below the ground,
  the cover map and the water as the fields are. The cover map is built wherever rain or snow may fall (`omc-rules`
  `visuals::track_visuals`), whatever the graphics preset draws, so Off and Low no longer rain or snow under bridges,
  ground boxes, tunnels and large models.
- **The cover map is coarse** (`omc-rules` `ground_maps::build_cover_map`): one sample a 32 ft terrain cell, from the
  ground boxes' `.RA0`/`.RA1` cells and the bounding boxes of static models at least 32 ft across, with no triangle
  scan; only huge cover shelters, not poles, signs or truck-sized props. Without a ground map the cover alone is bound
  as one 256 x 256 half-float texture.
## v0.8.2

### Classic menus

- **Hall of Fame from the Winner's Circle:** the Hall of Fame button opens the track's board on the place the race just took and highlights it, scrolling it into view, instead of always highlighting the first entry.

### User reports (RuDeE)

- **Clipped cones no longer ride the truck:** light objects (Crazy 98's cones, mass 0.09) were never given a motion of
  their own, so one that a truck clipped stayed on its nose all race. Any object with a mass over 0 moves now, as in
  MONSTER.EXE (its test is the mass's sign, misread as "at least 1"; OpenPhotex, OpenMTM2 MTM2_PHYSICS.md 14.15).
- **Pushed objects move smoothly:** objects trucks push about were drawn at the simulation's 60 steps a second while the
  trucks beside them were drawn between steps. They are drawn between steps too (`truck.rs` `interpolate_object`).
- **Trucks falling again and again on 4x4 Evolution tracks:** Evolution 2's Egypt and Yukon end on a straight that runs
  beside their first one, a join the course rule cannot make. The whole course was dropped, and the trucks were lifted and
  dropped at the start for ever. That one join is now a straight (`bridge_broken_joins`). The EVO drivers also no longer get
  MTM2's resets and helicopter.
- **Combat and Deathmatch:** a badly hurt truck's smoke and flames come from the bed, over the rear axle.

### Steering wheels

- **Options, Keys, Gamepad, Steering wheel:** set the wheel, the accelerator and the brake one by one by moving each
  when asked, so any make works, pedals on their own USB device too. Turn for full lock and a dead zone are sliders.
  The wheel's buttons and paddles are given to actions as a gamepad's are. No force feedback, clutch or H-shifter yet
  (`input/wheel.rs`).

### Tiny trucks

- **A new mode in the Races screen:** the track's own race with every truck a quarter of its size, as heavy and as fast
  as ever, under any physics (`extensions/mod.rs`, `omc-sim` `truck_scale.rs`).

### Destructible trucks

- **MTM2.2 trucks (`TRUCK\<name>.TR2`):** hoods, bumpers, beds and cabs hang from their hinges and come off wherever
  trucks are damaged: with Crash damage, Wheels damage, in Combat and in Deathmatch. A loose part is an object trucks
  push about, its lamps glowing for three seconds. Any repair puts the parts back. It is a sight only: driving and hit
  points are as before. The rules are OpenMTM2's (its docs/DESTRUCTIBLE_TRUCKS.md).
- The parts are fibreglass: a crash bends and crushes them wider and deeper than the frame, up to 2.5 ft, and a hard hit
  or two already loosens them.
- Of a `.TR2` and a `.TRK` of one name only the `.TR2` is listed. Saved games, the classic network game and replays
  saved for MTM2 name the `.TRK`.
- Rooms carry the parts with the damage code (server update needed; without it the parts stay on for the others), and
  replays keep them.

### Race look

- **Rain on the ground with PBR materials** (user report): dirt, sand and grass no longer shine white in Rain as if under
  snow. Each kind of ground now holds only its own share of the rain's shine (`SurfacePreset::rain_sheen`): earth and
  grass soak it up and darken, rock and mud shine a little, concrete and asphalt more, and lamps leave no white spots on
  wet grass. This holds with material packs too, on the terrain and the ground boxes. Puddles are unchanged.
- **The 2D cockpit in weather** (`hud_art`, user report): in every weather but Clear the cockpit's dark parts (the roof,
  the wheel, the dash) no longer turn see-through. Only the art's own cut-out colour is cut; a colour the weather's
  light table darkens to black stays solid.
- **Dust takes the scene's light** (Natural light, an OpenMetalCrush addition): the game's dust puffs dim in a shadow and
  take the sun's colour at dusk, by the sky's and the sun's light and the sun's shadow cascades read at each puff
  (`classic_effects.wgsl` `puff_light`); in the open they stay as bright as before. "Rich particles" puffs are kept from
  the sun where the scene shades them (`particles.wgsl` `puff_sunlit`). With
  ray-traced sun shadows a puff's shade is a ray to the sun (`view.wgsl` `air_shadow`). The sun's light on dust falls off
  with its height as it does on the ground (`light.wgsl` `sun_on_dust`), so dust at Dusk no longer glows several times
  brighter than its road (user, 2026-12-22).

## v0.8.1

### Classic menus

- **Winner's Circle and Hall of Fame** use larger place icons, black text, a blue selection and shorter
  times. The Hall of Fame button sweeps gold, the record notice sits lower, and the globe fits its frame.
  Open Winner's Circle from Options to revisit your latest results this session without scoring the race again.
- **Races** now shows track icons and keeps the selected track in view. Click either funnel to show a filter
  above its column. You can type immediately after opening the name filter. Hiding a filter pauses it without
  clearing it. Both filters remember their values and visibility when you restart the game.
  The location now runs vertically along the right edge, outside the track picture.
- **Multiplayer** shows a single Ready button with transparent corners. Chat uses black for regular messages,
  red with a green exclamation badge for high priority, and blue for private messages. The priority checkbox
  has separate check and uncheck sounds. Room controls have a solid background for readability.
- **Garage** lets you click the tire and suspension labels as well as the buttons. Selections show a wheel nut
  and play an air wrench sound. The transfer gear slider and readout are bright green.
- **Classic menus** use the original button states and animated highlights. Driver Check-in
  and Races controls fit their artwork more closely. Hovering over a field gives it keyboard
  focus and turns its text yellow without a focus outline. Up and Down step through dropdown choices.
- **Menu sounds** stay quiet on hover. Dragging off a pressed button plays a tick, and turning a key on
  the main screen plays the ignition sound.
- **Window controls** now match the original close button and activate on release. Drag off a button before
  releasing to cancel. The new artwork is included with the game.

## v0.8.0

- The main menu’s **Web Page** button now opens [mtm2.com](https://mtm2.com/) in your default browser, matching OpenMTM2.
- **Version 0.8.0**, as OpenMTM2.
- **Free pack builds** (`tools/release/add-free-pack.sh`): each system's build again with OpenMTM2's free pack and its
  `POD.INI` beside the game (`OpenMetalCrush-<version>-<system>-freepack`), playing with no MTM2 installed. The pack
  comes from the openmtm2.github.io repository's `freepack/` folder (`OMC_FREE_PACK`), every archive checked against
  `pack.json`'s SHA-1. The release workflow builds all six files on a `v*` tag and puts them on a draft release.
- **CI passes on GitHub:** `macos-14` (no longer offered) replaced by `macos-latest`, Linux added, the OpenPhotex
  checkout dropped (vendored), dependencies cached and older runs of a branch cancelled. Tests that read
  `~/games/mtm2` now skip without a `POD.INI` (mounting a missing folder succeeded with nothing in it, so they ran and
  failed); the CP3 host takeover test waits for both clients' rosters instead of 300 ms; the headlight pool test
  follows PR #13's `POOL_STRENGTH` and `POOL_REACH`.
- **Driver Check-in's truck list:** the open list's scroll bar was drawn but took no clicks (a press there picked the
  row under it), and the wheel over the list also zoomed the garage under it. The bar now works as the other drop-downs'
  do (pressed, held and dragged, a press off the thumb jumps there), and the wheel over any open drop-down's list
  scrolls that list alone (`UiState::popup_list`).
- **Merged** Phomias's chase camera fix (#17: turns on the shortest arc after several revolutions) and GOLD mode fix
  (#16: SIT boxes and ramps drawn and seen with the simulation's axes, so driver names stay shown beside a turned post).
- **OpenPhotex d5358da**: och-dx's manual shifting (2377133) is now OpenPhotex's own, so the vendored copy has no
  local change and OpenMTM2 shifts the same.
- **Model UVs over 256 texels, wrapped** (`omc-assets` `model.rs` `UV_SCALE`, as OpenMTM2): a .BIN UV is a 16.16
  texel coordinate in a 256-texel square whatever the picture's size, so one texture is 2^24, not 0xFF0000. The art
  sampler already repeated, but at 255 texels a face whole squares away slid k/255 of a texture: kf2416's Masters of
  Metal trucks and Half-Life Black Mesa SUV now draw as in Community Patch 4.
- **OpenPhotex 3697de8**: `BIN_UV_SCALE` is OpenPhotex's own now and `model.rs` imports it; CPR's `.CMD` cars take
  the same 256-texel square (`CMD_UV_SCALE`, was 0xFF0000). The relief test's SUMMIT1 row follows OpenMTM2 again (two
  cells a ground box holds are left undrawn since v0.7.5's `terrainCellsInBoxes`).
- **Small fixes from the tester (2026-12-15):** the Winner's Circle's Hall of Fame note no longer lies over the buttons
  (the modern table is shortened to make room); the watermark is 30% smaller, so it clears the tachometer; the gear strip
  is 20% smaller with its gears 20% closer; the timing board's times are set from the left edge of an all-zero time
  (`hud_draw::time_template`), so they no longer wander as the figures change; Computer Opponents reads in the big
  buttons' italic Arial.
- **Mouse look in the cockpit and the Hood** (`camera_rig`): the mouse looks round the cab in the cockpit (3D, 2D or
  none) and from 4x4 Evolution's and CPR's Hood view, as it looks round the truck on the chase views, under the same
  free look options; Backspace still looks back.
- **Evo forest model distance** (Options, Advanced, EVO; `settings.evo_forest_model_ft`, 128 to 4096 ft, 512 by default,
  at once): how near a forest chunk's trees are 3D models before they turn to flat pictures, a fixed 512 ft before.
- **Other games' archives listed in POD.INI** (omc-assets `addons::listed_game`, user report): each archive the
  install's POD.INI lists mounts as the game its contents tell, as it would added in the POD manager, so a 4x4
  Evolution track, an MTM1 truck or a CPR car listed there is no longer read as MTM2 and lost. Archives told only by
  stray levels (FIXMORE4.POD) stay MTM2.
- **Auto (by vehicle) physics on 4x4 Evolution tracks** (omc-rules `settings::resolve_physics`, user report): the
  vehicle's game decides there too, so an MTM2 truck races OpenMTM2's physics and no longer revs near the limit in every
  gear under the Evolution model; every other setting still takes the Evolution track's model. The race console's `info`
  gives the physics model.
- **The finder without a 2D cockpit** (`hud_art`, `race_hud`): the free pack's cockpit is Fila's 3D one alone, so
  `DATA\POWERBIG.480` may be missing; the finder then draws alone and the gauges stand in for the dashboard.
- **README** rewritten: features, requirements, the free pack, building, CI, project layout and credits.
- **The POD manager's mtm2.com tab** (Community Patch 4 beta 0.55's Pod Manager; omc-rules `pod_catalog`, omc-ui
  `panels::mtm2_browser`, `pod_downloads.rs`): mtm2.com's 5,300 tracks and 6,500 trucks from its public catalog
  (`https://mtm2.com/api/`), searched, filtered by type and sorted, with their pictures. Download checks the file's
  SHA-256, takes the PODs the catalog lists out of the ZIP, writes them into the game folder's `NewDownloads` (an older
  one of the same name moved to `PodBackup`), adds them at the end of `pod.ini` (keeping `pod.ini.bak`) and tells
  mtm2.com's download counter as CP4 does (a form POST with an install id kept in `podmgr/podmgr.ini`); closing the
  manager mounts them. The catalog is kept in the settings folder's
  `podmgr` by etag and asked at most every five minutes. HTTPS by ureq over the rooms' rustls with ring; SHA-256 by
  sha2; the pictures by zune-jpeg. MTM2 Pack (`.m2pod`) archives are not unpacked yet. The tab replaces the Mounted
  tab's line of links to mtm2.com's pages.
- **Community Patch 4 beta 0.55's race rules**, each its own switch under Options, Advanced, CP4, off by default and a
  host rule online: no helicopter in drags, crashed drag trucks stay crashed (no reset, stuck count or lift in a drag)
  the helicopter to the segment start (where the game's own helicopter takes a computer truck), sideways drag landings
  disqualify (state 100), computer trucks right themselves (OpenPhotex's recovery `cpu_self_right`, copied into
  vendor/openphotex: righted in place at rest, facing the course 100 ft on, the helicopter only after 5 s within 30 ft)
  and Neutral from 1st only when slow (`cp4_shift`: OMC's manual box refuses 1st to Neutral and Neutral to Reverse above
  44 ft/s).
- **FM109's train stays on its bridge** (user report): a 4x4 Evolution train rides the solid scenery under it, the
  bridge's deck, not only the terrain (docs/OPENMTM2_BUGS.md).
- **The gear strip** (the G view's gauges) draws in the in-game font while it is chosen (user report).
- **Merged** och-dx's camera controls with a separate rear-view mirror binding (#4) and cockpit gauges lit with the
  headlights (#6).
- **POD.INI only**: the game mounts what its POD.INI lists and nothing else; `--pod` stays a test switch. The free
  pack is an optional download from OMC's web page with its own POD.INI.
- **The install check reads files, not archive names** (omc-rules `mounts::REQUIRED_ROLES`): a POD.INI is complete when
  its archives hold, whatever they are called or however they are merged, the startup files (`DATA\SUN.TXT`,
  `MODELS\GARAGE.BIN`), the sounds (`SOUND\ACCEL3B` as WAV, OGG or MP3), the cockpit (`DATA\POWERBIG.480`,
  `ART\FI480.RAW`) and the trucks (a `TRUCK\*.TRK`, `MODELS\AXLE3.BIN`). The POD manager and Kpodman lite keep an
  archive that holds the last copy of one of them, and say which.
- **Dropped files** go to the POD manager (not during a race or in Setup); it links mtm2.com's tracks and trucks.
- **Russo One** is the in-game font (settings version 17, OpenMTM2's presets): every bitmap-font text, the loading
  screen's too, draws in it while it is on or when the archives hold no bitmap font. The classic presets keep the
  bitmap fonts.
- **MTM2's own songs** that community tracks name play OMC's stand-ins when no archive has them.
- **About** credits everyone whose work the free pack is made from; GOLD mode's fast step takes Shift.
- **Options during a race**: what can do nothing in a race is greyed out ("Not while a race is on": Hall of Fame,
  Instant Replay, Start screen, About, Load race, POD manager, POD.INI, imports); what takes effect when a race is
  built says "(from the next race)" (physics, detail, texture size, track lighting, waterfalls, Evo grass, the
  computer trucks, the presets, the Extensions tab).
- **The EVO camera system names the Hood first**, as 4x42.exe numbers it (a view slot takes modes 0 to 6: Hood,
  Cockpit, Window, Inertia, Sky Cam, Chase Near, Chase Far; the pause menu's handler at `0x45bdfe`). A vehicle without
  a Hood goes without it, and the system still starts in the Inertia view.
- **Track ambience** (OpenMTM2 0.8.0, `src/game/ambience.js`; track format version 6 "Ambience"): a track's .TXV may
  give its own sky, haze and light (`skyTopColor`, `skyBottomColor`, `skyHorizon`, `skyImage`, `fogColor`,
  `fogStartFt`, `fogEndFt`, `lightTint`, read by OpenPhotex `read_txv_ambience`). In Clear weather its sky (a 256 x 256
  gradient, with the picture over the bottom 160 rows, its top quarter fading out) takes the level's place, also after
  a weather change back to Clear, and its haze takes the clear day's, scaled to the same range
  (`min(7000, drawDistance * 0.97)`). Its light tint colours the sun, the light with no direction and the classic
  look's unlit ground in every weather. omc-rules `ambience`, omc-assets `track::load_sky` and `weather_sky`,
  omc-render `fog::track_fog` and `light_rig::tint_light` (view.wgsl `tint`).
- **Tilted camera-facing cards** (OpenMTM2 0.8.0, track-build.js `tilt`, track-scene.js `tiltedParts`): a type 8 or 9
  box (or a CPR tree) keeps its pitch and roll built into its geometry; the turn to the camera is about the upright and
  replaces only its heading. Placements tilted differently are drawn as separate batches, animated ones too.
- **No sun shadow on camera-facing cards** (OpenMTM2 0.8.0, render/sun-shadows.js): types 8 and 9, CPR's trees and
  4x4 Evolution's far cards take no sun shadow, which their own shadow, cast held square to the sun, would lay down the
  card's middle.
