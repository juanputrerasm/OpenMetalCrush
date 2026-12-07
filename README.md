# OpenMetalCrush

A desktop port of [OpenMTM2](https://github.com/juanputrerasm/OpenMTM2), the open reimplementation of Monster
Truck Madness 2, written in Rust. It reads the player's own install through its `POD.INI`.

- **Platforms:** Windows x64, Apple silicon macOS and Linux x64 (SteamOS included). A WebAssembly build comes later.
- **Stack:** Rust, wgpu (Direct3D 12 / Metal / Vulkan), WGSL, winit, egui. No game engine.
- **Formats and simulation:** the Rust port of [OpenPhotex](https://github.com/juanputrerasm/OpenPhotex), kept in
  step with the TypeScript library by its fixtures, vendored in `vendor/openphotex`.
- **Version:** the same as the OpenMTM2 release it matches, feature for feature (`docs/PARITY.md`).

Not in this version, being browser features: touch controls, the browser's file storage, the headset mode and
the offline copy.

## Building

OpenPhotex's Rust port is vendored in `vendor/openphotex` (refresh it from `../OpenPhotex` with
`tools/vendor-openphotex.sh`), so this repository builds on its own.

```sh
cargo run --release -p openmetalcrush
cargo test --workspace
```

## Release builds

Both scripts write their zip to `dist/`, named with the version from `Cargo.toml`. The app icon is made from
OpenMTM2's icon art when `../OpenMTM2` is checked out next to this repository.

```sh
tools/release/package-macos.sh     # OpenMetalCrush.app for Apple silicon, macOS 11 or later
tools/release/package-windows.sh   # openmetalcrush.exe for Windows x64, cross built with cargo xwin
tools/release/package-linux.sh     # openmetalcrush for Linux x64 (glibc 2.17+, SteamOS), cross built with cargo zigbuild
```

- **macOS:** ad-hoc signed by default. `OMC_SIGN_ID="Developer ID Application: ..."` signs with the hardened
  runtime; `OMC_NOTARY_PROFILE=<profile>` (made once with `xcrun notarytool store-credentials`) also notarises and
  staples the app.
- **Windows:** needs `cargo install cargo-xwin` and LLVM's `llvm-rc`, `llvm-readobj` and `lld` (Homebrew's `llvm`
  and `lld`). The C runtime is linked in, and the script fails if the exe imports a C runtime DLL.
- **CI:** `.github/workflows/release.yml` builds both on a `v*` tag and keeps the zips as the run's artifacts.

Tags name the OpenMTM2 version and the build: `v0.7.5_b1` is the first build of OpenMetalCrush 0.7.5. The version
in `Cargo.toml` stays the OpenMTM2 one; the build number counts test builds of it.

The release notes are in `docs/RELEASE_NOTES.md`.

## Running

Copy `openmetalcrush.exe` on Windows, or `OpenMetalCrush.app` (or the bare `openmetalcrush`) on the Mac, into the
Monster Truck Madness 2 folder, the one holding `POD.INI`, and start it there: that folder is mounted with no setup.
Elsewhere, Options picks the folder, or `--install <folder>` names it for a test run.

- **macOS:** until the app is signed with a Developer ID, macOS refuses to open it the first time. Control-click it
  and choose Open, or allow it in System Settings, Privacy & Security. Move the app out of the Downloads folder
  before the first start, or macOS runs it from a temporary copy that cannot see `POD.INI` beside it.
- **Windows:** the exe is not signed. SmartScreen asks once: More info, Run anyway.
- **Graphics API (Windows):** Options, Advanced, OMTM2, Graphics API picks Direct3D 12 (Auto) or Vulkan from the
  next start; `--graphics-api vulkan` does it for one run.

Some development switches: `--track <SIT> [--pod <file or folder>]` starts a race at once, `--bench <seconds>` measures
it, `--shot <file.bmp>` saves a picture without showing a window, `--menu <screen>` opens the menus on a screen (`--menu manual:<topic>`, the Monster Manual on a topic such as `damage` or `combat`), `--panel <name>` opens a panel over it (`pod-manager`, `kpodman-lite`, `kpodman-lite:lists`, `kpodman-lite:prefs`, `kpodman-lite:about`; with `--shot`, its hidden picture).

## Status

Every phase of the port is coded and being play tested: the game file formats and physics, the race, the game shell
and menus in both skins, the enhanced graphics, multiplayer (online rooms, classic DirectPlay, Community Patch 3's UDP
games), the extension modes and other games' content, and the release packaging. `docs/PHASES.md` describes each
phase and `docs/PARITY.md` tracks each part against OpenMTM2. Bugs found in OpenMTM2 while porting are copied, to keep
the two builds the same, and listed in `docs/OPENMTM2_BUGS.md`.

## License

Apache 2.0.

The screen titles use League Spartan (Copyright 2020 The League Spartan Project Authors), built into the program
from `assets/fonts/league-spartan-latin*.ttf` as OpenMTM2 serves it, under the SIL Open Font License 1.1
(`assets/fonts/OFL.txt`). The rest of the menus' text uses the system's own Trebuchet MS and Arial, read at run time.
