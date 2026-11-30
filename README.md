# OpenMetalCrush

A desktop port of [OpenMTM2](https://github.com/juanputrerasm/OpenMTM2), the open reimplementation of Monster
Truck Madness 2, written in Rust. It reads the player's own install through its `POD.INI`.

- **Platforms:** Windows x64 and Apple silicon macOS. Linux and a WebAssembly build come later.
- **Stack:** Rust, wgpu (Direct3D 12 / Metal / Vulkan), WGSL, winit, egui. No game engine.
- **Formats and simulation:** the Rust port of [OpenPhotex](https://github.com/juanputrerasm/OpenPhotex), kept in
  step with the TypeScript library by its fixtures.
- **Version:** the same as the OpenMTM2 release it matches, feature for feature (`docs/PARITY.md`).

Not in this version, being browser features: touch controls, the browser's file storage, the headset mode and
the offline copy.

## Building

The OpenPhotex repository must be checked out next to this one (`../OpenPhotex`).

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
```

- **macOS:** ad-hoc signed by default. `OMC_SIGN_ID="Developer ID Application: ..."` signs with the hardened
  runtime; `OMC_NOTARY_PROFILE=<profile>` (made once with `xcrun notarytool store-credentials`) also notarises and
  staples the app.
- **Windows:** needs `cargo install cargo-xwin` and LLVM's `llvm-rc`, `llvm-readobj` and `lld` (Homebrew's `llvm`
  and `lld`). The C runtime is linked in, and the script fails if the exe imports a C runtime DLL.
- **CI:** `.github/workflows/release.yml` builds both on a `v*` tag and keeps the zips as the run's artifacts.

The release notes are in `docs/RELEASE_NOTES.md`.

## Running

Copy `openmetalcrush.exe` on Windows, or `OpenMetalCrush.app` (or the bare `openmetalcrush`) on the Mac, into the
Monster Truck Madness 2 folder, the one holding `POD.INI`, and start it there: that folder is mounted with no setup. Elsewhere, Options picks the folder, or
`--install <folder>` names it for a test run.

## Status

Scaffold. See `docs/PARITY.md`.

## License

Apache 2.0.

The screen titles use League Spartan (Copyright 2020 The League Spartan Project Authors), built into the program
from `assets/fonts/league-spartan-latin*.ttf` as OpenMTM2 serves it, under the SIL Open Font License 1.1
(`assets/fonts/OFL.txt`). The rest of the menus' text uses the system's own Trebuchet MS and Arial, read at run time.
