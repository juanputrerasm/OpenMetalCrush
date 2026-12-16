# OpenMetalCrush phases

OpenMetalCrush (OMC) is the Rust port of OpenMTM2. It has the same features as the OpenMTM2 release it tracks
(now v0.7.5) and carries that release's version number. This page explains what each phase of the port covers,
how it is checked, and where it stands. `docs/PARITY.md` holds the detailed status of each part; this page is the
overview.

Last updated: 2026-12-08.

## Goals

- **Windows players on low-to-mid hardware** (integrated GPUs, older CPUs), and players who want a plain
  download: one statically linked exe with no installer.
- **Beat Community Patch 4** (C++ on the 1998 code) in frame rate, smoothness and load time, on the same Windows
  machine and maps. This is measured with PresentMon.
- **1:1 with OpenMTM2.** No new features and no changed behaviour until 1.0.0. The only things not ported are the
  browser-only features (touch, the browser's storage, headset mode, the offline copy). OpenMTM2 bugs found on
  the way are copied and listed in `docs/OPENMTM2_BUGS.md`, to be fixed in both builds after the port.

Hard rules:
- Direct3D 12 and Vulkan on Windows, Metal on macOS; no OpenGL.
- Nothing is stored twice. PODs are read in place, with no copies and no caches of built tracks or textures on disk.
- Loads stay short. No load step precomputes shadows or anything else. CTARCADE.POD, which takes over 5 minutes
  to load in CP4, is the load-time test.
- The classic look (Off) must not get slower when a part is added.
- macOS on Apple silicon comes first, then Windows x64.

## Stack

| Part | Choice |
|---|---|
| Language | Rust only |
| Graphics | wgpu, with WGSL shaders composed by naga_oil (`#import`, `#ifdef`); each graphics preset is a set of defines |
| Window and input | winit, gilrs (gamepads and rumble) |
| Sound | kira |
| Menus | the game's own menus drawn by OMC (both skins); egui for Options, the POD manager, the console and dialogs |
| Game files | OpenPhotex's Rust port (in the OpenPhotex repo, `rust/`), kept in step with the TypeScript library by shared fixtures |

| Crate | Ports from OpenMTM2 |
|---|---|
| `omc-rules` | `src/game` (race rules, cameras, weather, graphics presets), with OpenMTM2's test cases |
| `omc-assets` | `src/worker` and `src/install` (building tracks, terrain and meshes from the PODs) |
| `omc-sim` | the race session around OpenPhotex's physics |
| `omc-render` | `src/render`; the only crate that uses wgpu |
| `omc-ui` | `src/ui` |
| `omc-audio` | `src/audio` |
| `mtmnet` | the network protocol (packets, room messages, track checksum, DirectPlay and CP3 UDP formats) |
| `omc-net` | `src/net` (transports and sessions) |
| `openmetalcrush` | `src/app`: the program itself |

## The phases

### Phase 0: Scaffold (done)

**What:** the cargo workspaces (OMC and OpenPhotex's `rust/`), CI for Windows x64, macOS arm64 and a wasm32 check
of the pure crates, and the Node script that writes fixtures from the TypeScript library.

**Why:** the pure crates (formats, physics, rules, protocol) never touch threads or files. A later browser build
(WASM + WebGPU) then only needs a new platform layer, not a rewrite.

### Phase 1: Game file formats (done)

**What:** the Rust OpenPhotex reads everything MTM2 needs: POD and EPD archives, POD.INI and the mount order,
textures (RAW, ACT, OPA, TIF), models (BIN, SMF), the SIT family, TRK, sounds, Smacker videos, scenery files and
saves.

**Checked by:** fixtures from the TypeScript library. Every format matches the TS on all the game data under
~/games: integers, text and bytes exactly, floats within a tolerance.

### Phase 2: Physics and the race session (done)

**What:** `openphotex-sim` (the MTM2, CP4, 4x4 Evolution and CPR physics) and the `omc-sim` race session. The
session covers the OMTM2, MTM2, MTM1, CP4, Evo 1 and 2 and CPR rules, with their computer drivers, paths and
scripts.

**Checked by:** 31 reference cases recorded from OpenMTM2 (`tools/sim-traces.mjs`). The same scripted drive gives
positions, lap times, contacts and race events that agree within set bounds. The target is retail MTM2's behaviour
in natural Rust, not JavaScript's exact numbers.

### Phase 3: First drive (coded, awaiting your test)

**What:** the window, track building from the PODs, the renderer in the classic look, the sim on its own thread,
keyboard and gamepads, the ten cameras, a minimal HUD, and one race from start to finish. Also the performance
harness: `openmetalcrush --track TPARK [--pod X.POD] [--autopilot] [--bench N] [--freeze]`.

**Results:** track building is 4 to 10 times faster than OpenMTM2's. CTARCADE takes 304 ms from launch to the
first frame.

### Phase 4: Game shell (coded, awaiting your test)

**What:** everything around the race:
- the menus in both skins and the screen flow;
- profiles, the Garage, the drag weekend and tournaments;
- Options, the POD manager, the console, the error dialog and the jukebox;
- settings in the platform's config folder;
- sound, the start and result videos, replays, saved races and the Hall of Fame;
- the pause menu, GOLD mode and fly-bys;
- the race HUD, the 2D and 3D cockpits with the live mirror, crash damage and truck lamps.

**Since then:** the fixes from the 2026-11-28 tester report, awaiting a retest:
- looping sounds (music, engines, dropouts);
- POD.INI found next to the exe, and the POD manager;
- the FPS counter, V-sync pacing and the 75 fps menu cap;
- the controller's race buttons;
- smooth terrain tiles.

### Phase 5: Enhanced graphics (coded, awaiting your test)

**What:** the parts in OpenMTM2's `VISUALS.md`, each behind its own switch and preset:
- the graphics presets and Auto;
- Natural light and sun shadows, Glossy paint, lens effects, and anti-aliasing (MSAA, FXAA, SMAA, TAA);
- the ground: Smooth terrain, ground detail, rain puddles and snow cover;
- particles, tire tracks (deep snow ploughed by them, and the hollows a truck leaves in it), truck lamps and track
  lights;
- the sky, fog and weather (volumetric fog, rain, snow, lightning);
- water, ice and waterfalls;
- CP4's lakes, vegetation and fog volumes;
- 4x4 Evolution's grass, birds and forest;
- the recovery helicopter, the frame rate limit, and Skip hidden scenery.

Each part's cost is measured with GPU timers.

**Left:** the smaller gaps listed in PARITY.md.

### Phase 6: Multiplayer (in progress)

**What:** the same three kinds of game OpenMTM2 has:
- **Online rooms** through a room server over WebSocket, with cross-play: OMC and browser OpenMTM2 in one room.
- **Classic DirectPlay** over TCP/IP, which plays with retail MTM2.
- **Community Patch 3's UDP games.**

The browser needs a desktop helper for the classic games. OMC speaks DirectPlay and CP3 UDP itself.

**Steps:**
1. **Protocol** (`mtmnet`), done:
   - the packets for retail, CP3 and CP4;
   - the room messages and the track checksum;
   - the DirectPlay and CP3 UDP formats.

   They match the JS byte for byte on about 9,000 recorded cases.
2. **Transports and sessions** (`omc-net`), done:
   - the room server connection, relay rooms, the room session and the race send schedule;
   - the native DirectPlay host and join, CP3 UDP, and the classic session.
   - CP4 rooms: every truck number on the wire is the host's 0x87 slot less one (OpenMTM2 2a3cc60).
   - CP4 rooms follow CP4's fixed build (OpenMTM2 85a9040): a racer leaving mid-race no longer ends the race (the
     host drives the departed truck, a new host takes them over), a second 0x26 after a lap closes, 0x17 by truck index.

   They will be tested against the server project's own code on this machine.
3. **App and screens**, coded:
   - the network game kept across screens and races (`openmetalcrush` `net`, app/net.js), over one face for both
     sessions (`omc-net` `game`);
   - Connect, the room list and the Multiplayer screen, in both skins;
   - the race: the loading barrier, trucks sent and received, the results barrier, leaving (`race_net`), the race chat
     and the network console.

   Checked by hidden runs against a local room server: two OMC instances, and OMC with OpenMTM2's own room session.
4. **Cross-play tests:**
   - OMC and browser OpenMTM2 in one room;
   - OMC with retail MTM2 or CP3 on a LAN.

   Your tests.

### Phase 7: Extensions and other games' content (coded, awaiting user test)

**What:** OpenMTM2's extension modes (hockey, tag, combat and the rest) and other games' tracks and content
(CPR, 4x4 Evolution, Terminal Velocity) as OpenMTM2 plays them.

**Where each part goes:** pure rules (game/extensions/*.js) in `omc-rules` `extensions`; the runtimes
(session-loader.js and each mode's `*-session.js`) in `omc-sim` `extensions`, at the session's hooks; the drawing
(render/extensions/*.js) in `omc-render`; the Races screen and the dialog in `omc-ui`; the race screen's glue in
`openmetalcrush` `race_mode`. A mode is offered once its runtime is ported (`extensions::PORTED`).

**Done:** the framework, Race & Rumble and Time Attack; coded and awaiting user test: (A) Hockey, Soccer, Tag, Cops &
Robbers; (B) Combat, Deathmatch, Wheels damage, spawn-ground.js; (C) Freestyle, the render side of every mode and the
dialog's team picks; and Terminal Velocity, Fury3 and Hellbender levels (`omc-assets` `tv_track`, the catalogue's
levels, the archives' detection, the level's flat sky fixed in the world: docs/PARITY.md).

### Phase 8: Release (coded; signing waits on a Developer ID)

**What:** a signed and notarised macOS app (arm64) and a Windows x64 zip. The release notes
(`docs/RELEASE_NOTES.md`) present it as OpenMetalCrush, an OpenMTM2 port.

**How:**
- `tools/release/package-macos.sh` builds `OpenMetalCrush.app` (macOS 11 or later, its icon made from OpenMTM2's
  app icon art) and `dist/OpenMetalCrush-<version>-macos-arm64.zip`. With `OMC_SIGN_ID` it signs with that
  Developer ID and the hardened runtime (no entitlements are needed); without it, ad hoc. With
  `OMC_NOTARY_PROFILE` (a `xcrun notarytool store-credentials` profile) it notarises and staples.
- `tools/release/package-windows.sh` cross builds the exe with `cargo xwin` (the C runtime linked in, with an icon
  and version information from `build.rs`), checks that it imports no C runtime DLL, and writes
  `dist/OpenMetalCrush-<version>-windows-x64.zip` with LICENSE, NOTICE and README.txt.
- `tools/release/package-linux.sh` cross builds a Linux x64 binary with `cargo zigbuild` against glibc 2.17 (ALSA and
  udev linked against Debian 10's libraries, fetched and hash checked; Vulkan, Wayland and X11 loaded at run time),
  checks its shared libraries and newest glibc symbol, and writes `dist/OpenMetalCrush-<version>-linux-x64.tar.gz`
  with the icon, a desktop entry installer (SteamOS: then "Add to Steam"), LICENSE, NOTICE and README.txt.
- `.github/workflows/release.yml` runs all three on a version tag and keeps the zips as artifacts; it signs and
  notarises only when the signing secrets are set.
- An app bundle looks for `POD.INI` beside the `.app` as the bare executable does beside itself.

**Left:** a Developer ID certificate and a notary profile. Until then the Mac app is ad-hoc signed and Gatekeeper
rejects it on other Macs (Control-click, Open).

## Later

- Linux (Vulkan).
- The OMC browser build (WASM + WebGPU), served next to classic OpenMTM2, so the same harness can compare the two.
- Headset mode through OpenXR.

## Keeping up with OpenMTM2

- **Versions:** an OMC release has the version number of the OpenMTM2 tag it matches, and is made only when every
  phase row in PARITY.md is done for that tag.
- **Fixtures:** a JS change to formats or physics comes with new fixtures, and Rust's tests then show what is out
  of step.
- **Rules:** these are ported with their test cases, so a JS rule change shows up as a failing Rust case.

## How checking is split

- **The agent:** builds, unit tests, fixture comparisons, and runs with no visible window (`--bench`, offscreen
  shots, local network tests).
- **You:** playing in a visible window, on the Mac and on Windows. Each phase's "awaiting your test" means it is
  ready for that.
