# Physically based material layers (PBR)

OpenMetalCrush's own desktop graphics addition, not in OpenMTM2. With PBR material layers on, stock models
(trucks, tires, suspension, cockpits, buildings, bridges, scenery) and terrain tiles are shaded with a
physically based Cook-Torrance microfacet BRDF, automotive clearcoat, roughness-blurred sky image-based
lighting (IBL), PBR headlight pools, weather wetness, and optional hardware ray-traced reflections.

Crucially, material layers are **100% separate from copyrighted game data**. Nothing in the game's POD archives
is modified, copied, or redistributed. External material layer packs ship only JSON rule manifests and original
author-created material maps (`_N`, `_ORM`, `_R`, `_M`, `_AO`, `_E`, `_C`, `_H`), and when no external map is
present the engine can synthesize tangent-space normal, cavity occlusion, roughness, metallic, and clearcoat
maps in memory at load time (never cached on disk).

Off by default so OpenMTM2 parity is preserved; takes effect from the next race (and live in the Garage and
Drivers 3D truck previews).

| Setting (settings JSON) | Options (Display, Advanced, Material layers) | What it does |
|---|---|---|
| `pbrMaterials` (bool) | PBR material layers | enables physically based shading and material layer composition in the Enhanced look |
| `pbrAutoMaps` (bool) | Synthesize maps for stock art | generates normal, cavity AO, roughness, metallic and clearcoat maps in memory from stock textures when no external map exists |
| `pbrMaterialStrength` (0 to 200) | Surface relief strength | scales surface normal relief across trucks, track models and terrain (100% default) |
| `pbrPacks` (string list) | (settings JSON) | optional list of pack directory or manifest names to enable from the `materials/` folders (empty loads all valid packs) |

For a run only (not stored):

- `--pbr`: enable PBR material layers for this run
- `--material-pack <dir>`: mount an external material layer pack directory on top of stock assets (repeatable; implies `--pbr`)
- `--pbr-strength <0-200>`: surface relief strength percent for this run (implies `--pbr`)
- `--no-pbr-auto`: disable procedural in-memory map synthesis (use external pack maps and scalar PBR rules only)
- `--dump-materials <file.json>`: export a clean-room starter `pack.json` manifest listing every truck texture, placed model texture, and terrain surface kind of the loaded track (zero copyrighted pixels or geometry)

## How layers compose

`crates/omc-rules/src/materials.rs` (`MaterialLayerStack`) resolves every surface through an ordered stack of
clean-room rules. Any omitted field in a higher layer preserves the value from lower layers:

1. **Scope and terrain baseline (Layer 0)**:
   - `truck-body`: automotive clearcoat paint (low base roughness, metallic flake, high clearcoat)
   - `truck-tire`: matte vulcanized rubber (high roughness, zero metallic/clearcoat, strong tread relief)
   - `truck-axle`, `truck-driveshaft`, `truck-suspension`: brushed painted steel
   - `truck-cockpit`: matte vinyl/plastic interior
   - `terrain`, `ground-box`: physical defaults derived from the tile's `.TTY` surface kind (`cement`, `dirt`, `mud`, `sand`, `grass`, `gravel`, `ice`, `snow`, `metal`, `wood`, `rock`)
2. **Built-in semantic stem rules (Layer 1)**:
   - Clean-room pattern matching for common surface categories (`*CHROME*`, `*GLASS*`, `*TIRE*`, `*WOOD*`, `*BRICK*`, `*ROCK*`, `*ASPH*`, `*METAL*`, `*RUST*`, `*TREE*`, `*LITE*`, `*CAR*`, etc.), plus model flags (`foliage`, `blended`, `shiny`).
3. **External Material Layer Packs (Layer 2+)**:
   - Discovered automatically from `<config>/materials/<pack>/`, `<exe>/materials/<pack>/`, `<install>/materials/<pack>/`, and any `--material-pack <dir>` paths.
   - Sorted by manifest `priority` (ascending, so higher priority wins).

## Authoring a separate Material Layer Pack

A pack is a plain directory containing `pack.json` (or `materials.json`) and an optional `maps/` subfolder of
original PNG or TGA material textures. Two clean-room examples ship in the repository:

- `docs/examples/material-pack/pack.json`: minimal starter manifest showing scalar rules, wildcards, and UV-region overrides.
- `assets/materials/snakebite-pbr/`: complete clean-room PBR layer pack for the stock Snake Bite truck
  (`TRUCK\SNAKEBIT.TRK`), covering all 9 truck textures (body sheets, chevron tires, alloy turbine wheels, axle housing,
  driveshaft, chrome shocks, and 4-link bars) with 20 procedurally generated `_N`, `_ORM`, and Dusk/Night `_E` maps and
  the reproducible `generate.py` generator script (zero copyrighted pixels). It is built into the binary
  (`omc-assets` `materials.rs` `BUILT_IN_PACKS`), so it is on whenever PBR material layers are, with no folder to
  install; a pack of the same name found on disk takes its place, and `pbrPacks` filters it as any other. Try it with:

  ```
  openmetalcrush --track TPARK --truck SNAKEBIT.TRK --pbr
  ```

### Target filters (`target`)

All specified fields must match (case-insensitive `*` and `?` wildcards):

- `scope`: `any`, `truck-body`, `truck-tire`, `truck-axle`, `truck-driveshaft`, `truck-suspension`, `truck-cockpit`, `track-model`, `terrain`, `ground-box`
- `track`: track SIT stem (e.g. `"TPARK*"`, `"CRAZY98*"`)
- `truck`: truck TRK stem (e.g. `"BIGFOOT*"`)
- `model`: model BIN/SMF stem (e.g. `"BARN*"`, `"BLEACH*"`)
- `texture`: texture stem (e.g. `"*CHROME*"`, `"BFBODY"`)
- `surfaceKind`: terrain `.TTY` kind (`cement`, `dirt`, `mud`, `sand`, `grass`, `gravel`, `ice`, `snow`, `metal`, `wood`, `rock`, `water`)

### Sidecar texture maps (`maps/` or `art/`)

Packs never distribute stock diffuse textures. Instead, drop original maps named by the stock texture stem or
referenced explicitly in a rule's `layer`:

| Suffix | Manifest key | Channels / encoding |
|---|---|---|
| `<STEM>_N.png` | `normalMap` | Tangent-space normal map (OpenGL +X right, +Y up, +Z out) |
| `<STEM>_H.png` | `heightMap` | Grayscale height map (converted to a tangent-space normal map on load if `_N` is absent) |
| `<STEM>_ORM.png` | `ormMap` | Packed linear map: R = Occlusion, G = Roughness, B = Metallic, A = Clearcoat (optional) |
| `<STEM>_AO.png` | `aoMap` | Grayscale ambient occlusion (overrides ORM R) |
| `<STEM>_R.png` | `roughnessMap` | Grayscale roughness (overrides ORM G) |
| `<STEM>_M.png` | `metallicMap` | Grayscale metallic (overrides ORM B) |
| `<STEM>_C.png` | `clearcoatMap` | Grayscale clearcoat mask (overrides ORM A) |
| `<STEM>_E.png` | `emissiveMap` | sRGB emissive RGB (optionally modulated by Dusk/Night when `emissiveNightOnly: true`) |

Legacy Community Patch 3 `_N` (green-down, shine mask in alpha) and `_AO` maps already present in add-on PODs
are automatically bridged into the PBR pipeline when no external pack overrides them.

### UV-region overrides (`regions`)

Stock 1998 truck skins and building facades frequently pack painted metal, glass windows, chrome bumpers,
grilles, and lamps onto a single texture sheet. A rule's `regions` array lets a pack assign distinct presets,
roughness, metallic, clearcoat, AO, or night-only emissive colors to normalized UV rectangles
`[u0, v0, u1, v1]` without storing a single pixel of copyrighted art.

## Authoring workflow (step-by-step playbook)

Follow this repeatable clean-room workflow when building a dedicated PBR layer pack for a stock truck, track
object, or full track (modeled on `assets/materials/snakebite-pbr/`):

1. **List exact target stems and scopes (clean-room)**:
   Run OpenMetalCrush once with `--dump-materials` against a local install to export a starter JSON listing
   every texture stem and scope for the truck or track (no game pixels are written):

   ```
   openmetalcrush --install "<MTM2_DIR>" --track TPARK --truck <TRUCK>.TRK --dump-materials /tmp/starter.json
   ```

   For a truck, expect four scopes across its parts:
   - `truck-body`: main body `.BIN` texture sheets (typically 1 or 2 256x256 textures)
   - `truck-tire`: tire `.BIN` textures (often 3 sheets: tread, wheel/hub face, and sidewall with a rim lip edge)
   - `truck-axle` and `truck-driveshaft`: running gear `.BIN` textures
   - `truck-suspension`: shock and 4-link bar ribbon textures named in the `.TRK` (`shockTextureName`, `axleBarTextureName`)

2. **Inspect UV layouts strictly outside the repository**:
   When a single texture sheet packs multiple materials (paint, glass, chrome, grille, lamps, wheel arches),
   inspect the local install's `.TRK`/`.BIN`/`.RAW`+`.ACT` files in a temporary scratch folder outside the git
   tree to measure normalized UV coordinates `[u0, v0, u1, v1]` (origin `(0, 0)` at top-left, matching PNG
   pixel coordinates). Never copy extracted game files, raw textures, or diffuse screenshots into the repo.

3. **Generate original maps procedurally (`generate.py`)**:
   Write a self-contained generator script (see `assets/materials/snakebite-pbr/generate.py`) that builds 100%
   original maps from pure math and procedural noise (reading zero game files) at 2x to 4x stock resolution
   (e.g. 512x512 for body sheets, 256x256 for tires and running gear):
   - **Normal maps (`_N.png`)**: OpenGL tangent-space RGBA8 (`+X` right, `+Y` up, `+Z` outward). Because image
     row `y` increases downward, a positive vertical height gradient `gy = dH/dy` maps to `ny = +gy` (and
     `nx = -gx`). Use `wrap=True` for tiling textures (treads, shafts, bars) and `wrap=False` for UV atlases.
   - **ORM + Clearcoat (`_ORM.png`)**: linear RGBA8 (`R = AO`, `G = Roughness`, `B = Metallic`, `A = Clearcoat`).
   - **Emissive (`_E.png`)**: sRGB RGB for glowing lamps/markers only (pure black elsewhere), paired with
     `"emissiveNightOnly": true` and `"emissiveStrength"` in `pack.json`.

4. **Material calibration guidelines**:
   - **Paint and decals**: Automotive clearcoat (`0.85` to `0.98`) with moderate metallic flake (`0.18` to `0.38`)
     gives strong sky reflections. Keep sculpted body relief subtle (beveled plateau profiles rather than steep
     spheres) and taper relief smoothly over text and sponsor logos so decals remain legible.
   - **Glass and chrome**: Smooth tinted glass (`roughness 0.05-0.08`, `metallic 0.04`, `clearcoat 0.98`);
     chrome rollbars, bumpers, shocks, and trim (`roughness 0.10-0.16`, `metallic 0.94-0.98`, `clearcoat 0.0-0.10`).
   - **Tires and shadowed alloy wheels**: Keep rubber strictly matte (`roughness 0.84-0.95`, `metallic 0.0`,
     `clearcoat 0.0`). For wheel rims tucked inside dark wheel wells, avoid overly dark mirror-metal values;
     brushed alloy (`roughness 0.24-0.30`, `metallic 0.72-0.82`, `clearcoat 0.20-0.25`) reads clearly in shadow.
   - **Cavities and vents**: Darken AO (`0.25-0.55`) and raise roughness (`0.78-0.92`) inside wheel wells,
     intake cavities, louver slots, and tire tread troughs so indirect sky light does not wash them out.

5. **Render headless before/after views and refine**:
   Use `--shot` with `--freeze` to capture deterministic 1280x720 screenshots into a scratch folder outside
   the repo and visually inspect stock vs. PBR across angles and weather:

   ```
   openmetalcrush --install "<MTM2_DIR>" --track TPARK --truck <TRUCK>.TRK \
     --weather 0 --view 6 --size 1280x720 --graphics max --realistic-sky --rt all \
     --pbr --material-pack docs/examples/<pack-dir> \
     --settle 0.1 --bench 0.1 --freeze --shot /tmp/side_pbr.bmp
   ```

   Useful camera views and weather checks:
   - `--view 6` (Chase Left), `--view 7` (Chase Right), `--view 5` (Chase Front), `--view 1` (Chase Near / Rear)
   - `--weather 0` (Clear daylight), `--weather 7` (Night, for emissives and headlight specular), `--weather 4` (Rain)
   - Render the same views without `--pbr` as a stock baseline before tuning relief, roughness, and glow strength.

6. **Validate and audit clean-room compliance**:
   - Add a unit test in `crates/omc-assets/src/materials.rs` (following
     `shipped_snakebite_pbr_pack_resolves_and_decodes_all_maps`) that loads the pack directory, resolves every
     target texture stem, verifies `_N`/`_ORM`/`_E` dimensions, and asserts every normal pixel points outward
     (`nz > 0`) with unit length.
   - Run `cargo check --workspace --tests`, `cargo test -p omc-assets --lib materials`, and verify `git status`
     contains only `pack.json`, `generate.py`, and original material maps (zero game files).

## In-memory PBR map synthesis

`crates/omc-assets/src/materials.rs` (`build_pbr_maps_batch`) runs in parallel with `rayon` at track load:

- **Denoised multi-scale normal extraction**: edge-preserving 3x3 bilateral luminance smoothing suppresses
  8-bit palette dithering before multi-scale Scharr gradients and material-specific micro-normal grain
  (brushed metal streaks, wood striations, rubber/asphalt/rock grit) build outward unit normals.
- **Cavity ambient occlusion**: compares local luminance against a broad neighborhood to darken panel seams,
  grilles, wheel arches, tire grooves, and mortar joints.
- **Semantic pixel segmentation**: on stock truck bodies, saturated paint gets clearcoat automotive finish,
  bright neutral trim becomes metallic chrome, dark smooth neutral panes become glossy tinted glass, and deep
  dark grilles stay matte; on tires, bright neutral centers become metallic wheel rims while sidewalls and
  treads remain matte rubber.

## Shading and integration

`crates/omc-render/src/shaders/pbr.wgsl`, `world.wgsl`, `ground.wgsl`:

- **Direct light**: Trowbridge-Reitz GGX normal distribution, height-correlated Smith-GGX visibility, Schlick
  Fresnel, energy-conserving diffuse, and a glTF-style clearcoat specular lobe (attenuating the base layer).
- **Indirect IBL**: hemisphere ambient diffuse modulated by cavity AO plus Karis's analytical split-sum
  environment BRDF reading the mipmapped race sky (automatically using the live dynamic clouds when Realistic
  sky is enabled) blended with ground bounce below the horizon.
- **Hardware ray-traced reflections**: when `rtReflections` is enabled alongside PBR material layers, glossy
  paint, chrome, glass, and wet metallic surfaces trace live reflections of the surrounding track and trucks.
- **PBR spot lights**: truck headlights, start gantry bars, and Community Patch 3 track lights evaluate full
  Cook-Torrance specular and clearcoat highlights (with ray-traced lamp shadows when `rtLampShadows` is on).
- **Weather response**: Rain dynamically darkens porous materials, lowers surface roughness according to
  `wetRoughness`, and adds a thin water clearcoat film on upward-facing surfaces; Dusk and Night automatically
  bring up `emissiveNightOnly` lamps and signs.
- **Terrain PBR**: `ground.wgsl` (`GROUND_PBR`) reads per-slot PBR properties packed into rows 1 and 2 of the
  ground tile `place` table (zero extra bind group slots), applies distance-faded micro-relief normals, and
  blends cleanly with Smooth terrain, Ground detail, Rain puddles, Snow cover, and Reflective water beds.
