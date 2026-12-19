# Changelog

## Unreleased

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
