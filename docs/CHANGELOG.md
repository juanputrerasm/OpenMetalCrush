# Changelog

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

### Neural autopilot

- **Computer trucks drive as** now uses one combined Options selector, in order: **`<Best>`**, **`<Hash it up>`**, **`Same as Physics`**, **`MTM1`**, **`MTM2`**, **`EVO`**, **`OMTM2 - Stock`**, **`OMTM2 - NN3 Cruiser (Polite)`**, **`OMTM2 - NN7 Workhorse (Reliable)`**, **`OMTM2 - NN8 Brawler (Best)`**. **`<Hash it up>`** is the default; **`<Best>`** (and the legacy `latest` alias) selects the best single snapshot, NN8 Traffic Selector v2. The embedded snapshots live in `crates/openmetalcrush/assets/nn_versions/`.
- **`<Hash it up>`** assigns each computer truck NN3, NN7, or NN8 from a stable hash of its truck model file name (not its driver name), so the same truck always gets the same neural driver.
- **Name computer trucks after NN nicknames** (Options, off by default; `<Hash it up>` mode only): when on, each computer truck in `<Hash it up>` uses the nickname of the NN its truck model hashes to (`Cruiser`, `Workhorse`, `Brawler`) as its race driver name. Other NN choices, the player and network races keep their names.
- Neural obstacle features cover live moving objects, trains, and dynamic boxes at current positions (no trajectory prediction), and neural control-path performance improvements are included.
