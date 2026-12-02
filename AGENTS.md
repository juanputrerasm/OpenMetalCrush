# OpenMetalCrush: rules for contributors and agents

OpenMetalCrush (OMC) is the Rust port of OpenMTM2 (`~/dev/OpenMTM2`). OpenMTM2 is the reference for what the
game does; this repository only ports it.

## Parity

- Feature for feature with the OpenMTM2 release named in `docs/PARITY.md`. No feature OpenMTM2 lacks, no
  behaviour that differs. Browser-only features are the listed exceptions.
- The version in `Cargo.toml` is always the version of that OpenMTM2 release. It is never picked here.
- Every module names the OpenMTM2 file it ports. A port that departs from it says why.
- The source of truth is retail MTM2 as OpenMTM2's docs record it, plus OpenMTM2's documented additions. Matching
  JavaScript's numbers bit for bit is not a goal: natural Rust math, behaviour within tolerances.
- The game's facts are in OpenMTM2's docs (`MONSTER_EXE_ANALYSIS.md`, `MTM2_PHYSICS.md`, `VISUALS.md`, ...). They
  are not copied here.

## Clean room

- No game data in the repository. Tests that need the game read it from a local install and skip when it is absent.
- Nothing from OpenMTM2's `re/` folder, ever.

## Code

- File formats and the simulation belong in OpenPhotex's Rust port (`../OpenPhotex/rust`), never here. The
  TypeScript OpenPhotex is canonical; change it first, regenerate the fixtures, then port. OMC builds from the copy
  in `vendor/openphotex`: never edit it there, run `tools/vendor-openphotex.sh` after changing OpenPhotex.
- `omc-rules`, `mtmnet` and OpenPhotex's crates do no IO and start no threads, so they build for wasm32.
- Only `omc-render` uses wgpu.
- Units are the game's: feet, seconds, radians. Only the renderer converts to scene units.
- The product name and version come only from `crates/openmetalcrush/src/product.rs`.
- No em dashes in docs or comments.
