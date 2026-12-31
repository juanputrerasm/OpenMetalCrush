# OpenMetalCrush

[![CI](https://github.com/juanputrerasm/OpenMetalCrush/actions/workflows/ci.yml/badge.svg)](https://github.com/juanputrerasm/OpenMetalCrush/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/juanputrerasm/OpenMetalCrush?label=release)](https://github.com/juanputrerasm/OpenMetalCrush/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-1.95%2B-B7410E?logo=rust)](https://www.rust-lang.org/)
[![wgpu](https://img.shields.io/badge/wgpu-D3D12%20%7C%20Metal%20%7C%20Vulkan-4B6EAF)](https://wgpu.rs/)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-blue)](#requirements)
[![License](https://img.shields.io/badge/license-Apache%202.0-green)](LICENSE)

**OpenMTM2, the open-source Monster Truck Madness 2, as a native desktop game for Windows, Mac and Linux.**

OpenMetalCrush is the Rust version of [OpenMTM2](https://github.com/juanputrerasm/OpenMTM2). It has the same tracks,
trucks, rules, HUD, enhanced graphics and party modes, and plays in the same online rooms as browser players, but
runs as a single native program: Direct3D 12 or Vulkan on Windows, Metal on the Mac, Vulkan on Linux and the Steam
Deck. It plays your own Monster Truck Madness 2 folder in place through its `POD.INI`, or, with no game installed,
OpenMTM2's [free pack](https://openmtm2.github.io/freepack/).

Each release carries the version of the OpenMTM2 release it matches, feature for feature (`docs/PARITY.md`).

**Website:** [openmtm2.github.io/openmetalcrush](https://openmtm2.github.io/openmetalcrush/) ·
**Download:** [latest release](https://github.com/juanputrerasm/OpenMetalCrush/releases/latest)

![A 23-truck race through the autumn trees of Terramar Speedway, seen from the 3D cockpit in OpenMetalCrush 0.9.0](https://openmtm2.github.io/img/omc-v090.jpg)

---

## Features

- **The whole of OpenMTM2:** Circuit, Rally, Summit Rumble, drag racing and tournaments, driver profiles, the Hall of
  Fame and replays, with up to eight trucks.
- **Party modes:** Hockey, Soccer, Tag, Cops & Robbers, Race & Rumble, Combat, Deathmatch, Time Attack and Freestyle.
- **Classic or enhanced graphics:** presets from Off (the original look) to Max, with shadows, natural light,
  weather, reflective water, dust and tire tracks, and ray-traced shadows, ambient occlusion, global illumination and
  reflections on graphics cards that have ray queries.
- **Physics:** OpenMTM2, classic MTM2 or Community Patch 4 rules.
- **Community Patch 4 tracks:** lakes, waterfalls, vegetation, fog volumes and track lights, with no track or object
  limits.
- **Other games' content:** tracks and vehicles from MTM1, CART Precision Racing and 4x4 Evolution 1 and 2, and
  levels from Terminal Velocity, Fury3 and Hellbender, if you own them.
- **Multiplayer:** OpenMTM2's online rooms, shared with browser players, plus classic DirectPlay over TCP/IP and
  Community Patch 3 UDP games, with no helper program.
- **POD manager and Kpodman lite:** the mounted and unmounted PODs with the tracks, trucks and conflicts each holds,
  saved POD lists, mtm2.com's catalog, and `POD.INI` written for you with a backup.
- **Menus:** OpenMTM2's modern menus or the classic MTM2 skin, the Monster Manual, English and Spanish.
- **Controls:** keyboard, mouse, steering wheels and gamepads with rumble, every action rebindable.

### Why a desktop version

- **Made for modest PCs:** it targets players with integrated graphics and older processors, where the big maps and
  the enhanced graphics struggle in a browser.
- **Physics on its own thread:** large city maps do not hold up the picture.
- **Short loads:** tracks are built on several cores at once, and shadows are drawn live.
- **Nothing stored twice:** PODs are read where they are, with no copies and no track caches on disk.
- **One small download:** a single program, no installer, no runtimes to install.

Left out for now, being browser features: touch controls, the browser's file storage, the headset mode and the
offline copy. A WebAssembly build comes later.

## Requirements

| System | Needs |
|---|---|
| Windows | Windows 10 or 11, 64-bit. Direct3D 12 or Vulkan. One `.exe`, no installer, no Visual C++ runtime. |
| macOS | Apple silicon, macOS 11 or later. Metal. |
| Linux | x86_64 with glibc 2.17 or later (any distribution from about 2014 on) and SteamOS. A Vulkan driver, Wayland or X11, ALSA or PipeWire/PulseAudio. |
| Game data | Your own Monster Truck Madness 2 folder (retail, the 2.00.42 patch and the community patches up to Community Patch 4), or the free pack. |

## Getting started

Each [release](https://github.com/juanputrerasm/OpenMetalCrush/releases/latest) has two files per system:

| File | Holds |
|---|---|
| `OpenMetalCrush-<version>-<system>.zip` (`.tar.gz` on Linux) | the game alone, to play your own MTM2 |
| `OpenMetalCrush-<version>-<system>-freepack.zip` (`.tar.gz` on Linux) | the game with the free pack and its `POD.INI`: plays with no MTM2 installed |

### With your own Monster Truck Madness 2

1. Unpack the game and put `openmetalcrush.exe` (Windows), `OpenMetalCrush.app` (Mac) or `openmetalcrush` (Linux)
   in your MTM2 folder, the one that holds `POD.INI`.
2. Start it there. The folder is mounted with no setup, in `POD.INI`'s order, as the original game does.

Anywhere else, start it and pick the game folder in Options.

### With no game: the free pack

Unpack the `-freepack` file and start the game in that folder. The free pack is OpenMTM2's own content: seven
community tracks and eight trucks used with their authors' leave, plus open-licensed sounds, music and art (credits
below). Its files are also at [openmtm2.github.io/freepack](https://openmtm2.github.io/freepack/) to put beside any
build. More tracks and trucks come from the POD manager's mtm2.com tab.

### First start on each system

- **Windows:** the exe is not signed yet, so SmartScreen asks once: More info, Run anyway.
- **macOS:** until the app is signed with a Developer ID, Control-click it and choose Open (or allow it in System
  Settings, Privacy & Security). Move the app (or the free pack's folder) out of Downloads before the first start, or
  macOS runs it from a temporary copy that cannot see `POD.INI` beside it.
- **Linux and Steam Deck:** run `./openmetalcrush`. `./install-desktop-entry.sh` adds it to the application menu;
  on the Steam Deck, add it to Steam from there in Desktop Mode and start it from Game Mode, with no Proton.

Settings, profiles and saves use OpenMTM2's format and live in `%APPDATA%\OpenMetalCrush` (Windows),
`~/Library/Application Support/OpenMetalCrush` (macOS) and `~/.config/OpenMetalCrush` (Linux).

**Graphics API (Windows):** Options, Advanced, OMTM2, Graphics API picks Direct3D 12 (Auto) or Vulkan from the next
start; `--graphics-api vulkan` does it for one run.

## Command line

Development switches; `openmetalcrush --help` lists them all.

| Switch | Does |
|---|---|
| `--install <folder>` | mounts that MTM2 folder for this run |
| `--track <SIT> [--pod <file or folder>]` | starts a race at once |
| `--bench <seconds>` | measures the race and prints a JSON report (`--out <file>` writes it) |
| `--shot <file.bmp>` | saves a picture without showing a window |
| `--hidden` | never shows the window nor takes the focus: frames are drawn offscreen |
| `--menu <screen>` | opens the menus on a screen (`--menu manual:<topic>` opens the Monster Manual on a topic) |
| `--panel <name>` | opens a panel over it: `pod-manager`, `kpodman-lite`, `kpodman-lite:lists`, `kpodman-lite:prefs`, `kpodman-lite:about` |

## Building from source

OpenPhotex's Rust port is vendored in `vendor/openphotex` (refreshed from `../OpenPhotex` with
`tools/vendor-openphotex.sh`), so this repository builds on its own with a stable Rust toolchain (1.95 or later).

```sh
cargo run --release -p openmetalcrush
cargo test --workspace
```

On Linux, install ALSA's and udev's development files first (`libasound2-dev libudev-dev` on Debian and Ubuntu).

### Release builds

The scripts write to `dist/`, named with the version in `Cargo.toml`. The app icon is made from OpenMTM2's icon art
when `../OpenMTM2` is checked out next to this repository.

```sh
tools/release/package-macos.sh     # OpenMetalCrush.app for Apple silicon, macOS 11 or later
tools/release/package-windows.sh   # openmetalcrush.exe for Windows x64, cross built with cargo xwin
tools/release/package-linux.sh     # openmetalcrush for Linux x64 (glibc 2.17+, SteamOS), cross built with cargo zigbuild
tools/release/add-free-pack.sh macos|windows|linux   # the same build again with the free pack and its POD.INI
```

- **macOS:** ad-hoc signed by default. `OMC_SIGN_ID="Developer ID Application: ..."` signs with the hardened
  runtime; `OMC_NOTARY_PROFILE=<profile>` (made once with `xcrun notarytool store-credentials`) also notarises and
  staples the app.
- **Windows:** needs `cargo install cargo-xwin` and LLVM's `llvm-rc`, `llvm-readobj` and `lld` (Homebrew's `llvm`
  and `lld`). The C runtime is linked in, and the script fails if the exe imports a C runtime DLL.
- **Free pack:** `add-free-pack.sh` reads the pack from `../openmtm2.github.io/freepack` (or `OMC_FREE_PACK`),
  checks every archive against `pack.json`'s SHA-1, and adds the PODs and `POD.INI` beside the game.

Tags name the OpenMTM2 version and the build: `v0.7.5_b1` is the first build of OpenMetalCrush 0.7.5. The version in
`Cargo.toml` stays the OpenMTM2 one; the build number counts test builds of it. The release notes are in
`docs/RELEASE_NOTES.md`.

### Continuous integration

- **CI** (`.github/workflows/ci.yml`): every push and pull request runs the workspace's tests on Windows, macOS and
  Linux and builds the pure crates for wasm32. Tests that need a local game or the parity fixtures skip on the
  runners.
- **Release** (`.github/workflows/release.yml`): a `v*` tag builds all six files (each system with and without the
  free pack) and puts them on a draft GitHub release, published by hand. Run by hand from the Actions tab, it builds
  them as the run's artifacts only.

## Project layout

| Crate | Holds |
|---|---|
| `crates/openmetalcrush` | the program: window, frame loop, menus and race wiring, command line |
| `crates/omc-rules` | race rules and pure game logic, ported from OpenMTM2 `src/game` (no IO, builds for wasm32) |
| `crates/omc-sim` | the race session, ported from OpenMTM2's `sim-worker.js`, over `openphotex-sim` |
| `crates/omc-assets` | the install, `POD.INI` mounting and the track build, ported from `src/worker` and `src/install` |
| `crates/omc-render` | the wgpu renderer, ported from `src/render`; the only crate that uses the graphics API |
| `crates/omc-ui` | the screens: bitmap menus in the game skins and egui panels, ported from `src/ui` |
| `crates/omc-audio` | sound on kira, ported from `src/audio` |
| `crates/omc-net` | multiplayer transports and sessions: online rooms, DirectPlay, CP3 UDP |
| `crates/mtmnet` | the game's packets, the room protocol and the track checksum, shared with the OpenMTM2 server |
| `vendor/openphotex` | OpenPhotex's Rust port: Terminal Reality formats and the MTM2 simulation |
| `vendor/wgpu-hal` | wgpu's GPU layer with one crash fix for Direct3D 12 from a later wgpu (`OMC_PATCH.md` there) |

## Development

- **Parity with OpenMTM2:** the simulation is checked against OpenMTM2's own session on reference tracks. The
  fixtures are made locally from your game files and never committed:
  `OPENMTM2=../OpenMTM2 node tools/sim-traces.mjs` and `node tools/render-build.mjs`.
- **Game files in tests:** tests that read a game look in `$OPENMTM2_GAMES` (default `~/games`), for example
  `~/games/mtm2`, and skip when it is missing.
- **Bugs shared with OpenMTM2** are copied on purpose, to keep the two builds the same, and listed in
  `docs/OPENMTM2_BUGS.md` until both are fixed.

## Documentation

| Document | Covers |
|---|---|
| [docs/PHASES.md](docs/PHASES.md) | each phase of the port |
| [docs/PARITY.md](docs/PARITY.md) | each part against OpenMTM2 |
| [docs/CHANGELOG.md](docs/CHANGELOG.md) | what changed, version by version |
| [docs/RELEASE_NOTES.md](docs/RELEASE_NOTES.md) | the notes for players |
| [docs/OPENMTM2_BUGS.md](docs/OPENMTM2_BUGS.md) | OpenMTM2 bugs carried over |
| [docs/RENDER_HOOKS.md](docs/RENDER_HOOKS.md) | the renderer's extension points |

## Related projects

- [OpenMTM2](https://github.com/juanputrerasm/OpenMTM2): the browser version this one ports.
- [OpenPhotex](https://github.com/juanputrerasm/OpenPhotex): Terminal Reality file formats and the MTM2 simulation.
- [KPodman](https://github.com/juanputrerasm/KPodman): the POD manager Kpodman lite is based on.
- [openmtm2.github.io](https://github.com/openmtm2/openmtm2.github.io): the website and the free pack.

## Bugs and feedback

Tell us on the [MTM2.com forum](https://forum.mtm2.com/viewtopic.php?t=7576) or
[open an issue](https://github.com/juanputrerasm/OpenMetalCrush/issues), with your PC, the track, the graphics preset
and what happened.

## Credits and license

- **Lead dev:** JP Utreras (Kmaster).
- **Enhanced Graphics, XR, PBR:** Loren Burkholder.
- **And** the rest of the OpenMTM2 and OpenMetalCrush contributors.
- **Testing:** thanks to OG_RuDeE, KimikoFan2, Ford-chan and LegendOfWii.

The free pack credits its community authors and the open-licensed works it is made from on
[its page](https://openmtm2.github.io/freepack/) and in the game's About screen; among them the music by Kevin MacLeod
([incompetech.com](https://incompetech.com)), licensed under
[Creative Commons: By Attribution 4.0](https://creativecommons.org/licenses/by/4.0/).

The screen titles use League Spartan (Copyright 2020 The League Spartan Project Authors), built into the program
from `assets/fonts/league-spartan-latin*.ttf` as OpenMTM2 serves it, under the SIL Open Font License 1.1
(`assets/fonts/OFL.txt`). The rest of the menus' text uses the system's own Trebuchet MS and Arial, read at run time.

OpenMetalCrush is licensed under the [Apache License 2.0](LICENSE) (see also [NOTICE](NOTICE)). It contains no
Microsoft or Terminal Reality game data. *Monster Truck Madness* is a trademark of its owners; this project is not
affiliated with them.
