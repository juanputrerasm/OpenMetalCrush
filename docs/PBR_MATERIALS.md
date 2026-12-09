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
- `--dump-materials <file.json>`: export a clean-room starter `pack.json` manifest listing every truck texture, placed model texture, terrain surface kind and ground texture of the loaded track (zero copyrighted pixels or geometry)

## How layers compose

`crates/omc-rules/src/materials.rs` (`MaterialLayerStack`) resolves every surface through an ordered stack of
clean-room rules. Any omitted field in a higher layer preserves the value from lower layers:

1. **Scope and terrain baseline (Layer 0)**:
   - `truck-body`: solid gloss paint under a deep clear coat (low roughness, almost no metal, high clearcoat),
     as the trucks of the late 1990s were painted
   - `truck-tire`: matte vulcanized rubber (high roughness, zero metallic/clearcoat, strong tread relief)
   - `truck-axle`, `truck-driveshaft`, `truck-suspension`: brushed painted steel
   - `truck-cockpit`: matte vinyl/plastic interior
   - `terrain`, `ground-box`: physical defaults derived from the tile's `.TTY` surface kind (`cement`, `dirt`, `mud`, `sand`, `grass`, `gravel`, `ice`, `snow`, `metal`, `wood`, `rock`)
2. **Built-in semantic stem rules (Layer 1)**:
   - Clean-room pattern matching for common surface categories (`*CHROME*`, `*GLASS*`, `*TIRE*`, `*WOOD*`, `*BRICK*`, `*ROCK*`, `*ASPH*`, `*METAL*`, `*RUST*`, `*TREE*`, `*LITE*`, `*CAR*`, etc.), plus model flags (`foliage`, `blended`, `shiny`). They match the ground's textures by stem too, so a road or
     grate tile whose `.TTY` value says nothing (`0`) still reads as asphalt or metal.
3. **External Material Layer Packs (Layer 2+)**:
   - The packs built into OpenMetalCrush: every folder of `assets/materials/` with a `pack.json` (see "Built-in packs").
   - Discovered automatically from `<config>/materials/<pack>/`, `<exe>/materials/<pack>/`, `<install>/materials/<pack>/`, and any `--material-pack <dir>` paths.
   - Sorted by manifest `priority` (ascending, so higher priority wins).

## Authoring a separate Material Layer Pack

A pack is a plain directory containing `pack.json` (or `materials.json`) and an optional `maps/` subfolder of
original PNG or TGA material textures. `docs/examples/material-pack/pack.json` is a minimal starter manifest showing
scalar rules, wildcards, and UV-region overrides; the built-in packs below are complete examples.

### Built-in packs

Every folder of `assets/materials/` with a `pack.json` is built into the binary (`omc-assets` `build.rs`,
`BUILT_IN_PACKS`), so it is on whenever PBR material layers are, with no folder to install; a pack of the same name
found on disk takes its place, and `pbrPacks` filters them as any other. Each is clean-room: a `pack.json`, original
maps made by its own `generate.py` (with `pbrgen.py`) from measured regions, shapes and seeded noise, and zero game
pixels. Together they cover every stock truck and every stock track:

| Packs | Priority | Covers |
|---|---|---|
| `stock-running-gear-pbr`, `stock-tires-pbr` | 15 | every truck's axle housing, driveshaft, shocks and 4-link bars; all 72 tire textures (tread, wheel and sidewall of the 8, 10 and 16 sizes of every tire set) |
| `stock-track-shared-pbr` | 15 | the 23 textures several stock tracks share: start gantry, trailers and tanks, machinery, cones, portable toilets, hay, the cow, the Summit arena walls |
| one per truck: `bearfoot-pbr`, `bigfoot-pbr`, `boogey-pbr`, `bulldzr-pbr`, `crusher-pbr`, `digger-pbr`, `execute-pbr`, `firestn-pbr`, `hitman-pbr`, `hogan-pbr`, `monster-pbr`, `nitemare-pbr`, `outsdr-pbr`, `overkill-pbr`, `rampage-pbr`, `samson-pbr`, `snakebite-pbr`, `stallion-pbr`, `stinger-pbr`, `wildfoot-pbr` | 25 | the truck's two body sheets: paint, glass in gaskets, trim, grilles, wheel wells, and night-only lamps; lettering, logos and murals stay flat |
| one per track: `alaska-pbr`, `aussie-pbr`, `aztec-pbr`, `baja-pbr`, `crazy98-pbr`, `gravey-pbr`, `junk-pbr`, `main-pbr`, `rockqry-pbr`, `snake-pbr`, `summit-pbr` (Summit Rumble 1 to 3), `tpark-pbr`, `war-pbr` | 20 | the track's model textures (maps for the large and prominent ones, scalar rules for the rest; printed faces stay flat) and terrain rules for each of its ground kinds: scalar, except `baja-pbr`, whose ground (sand ripples, the driven course and its ruts, desert pavement, the plank bridge) has terrain maps |

Try one with:

```
openmetalcrush --track TPARK --truck SNAKEBIT.TRK --pbr
```

### Target filters (`target`)

All specified fields must match (case-insensitive `*` and `?` wildcards):

- `scope`: `any`, `truck-body`, `truck-tire`, `truck-axle`, `truck-driveshaft`, `truck-suspension`, `truck-cockpit`, `track-model`, `terrain`, `ground-box` (not consulted at present: the ground boxes' faces resolve as
  `terrain`)
- `track`: track SIT stem (e.g. `"TPARK*"`, `"CRAZY98*"`)
- `truck`: truck TRK stem (e.g. `"BIGFOOT*"`)
- `model`: model BIN/SMF stem (e.g. `"BARN*"`, `"BLEACH*"`)
- `texture`: texture stem (e.g. `"*CHROME*"`, `"BFBODY"`); for `terrain`, the stem of the ground texture a tile
  draws (`ART\<name>` in the track's level, e.g. `"BJ8CL00"`)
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

A map a rule names explicitly is looked up in that rule's pack first. A map named by the stem alone serves the
texture from any pack, highest priority first, except a pack whose rules name that texture but only for other
scopes, tracks, trucks or models (`omc-rules` `ResolvedMaps::sidecar_packs`): a truck's own pack does not lend its
tire or running gear maps to the other trucks on the same tires, while a pack of maps with no rules serves them all.

Legacy Community Patch 3 `_N` (green-down, shine mask in alpha) and `_AO` maps already present in add-on PODs
are automatically bridged into the PBR pipeline when no external pack overrides them.

### UV-region overrides (`regions`)

Stock 1998 truck skins and building facades frequently pack painted metal, glass windows, chrome bumpers,
grilles, and lamps onto a single texture sheet. A rule's `regions` array lets a pack assign distinct presets,
roughness, metallic, clearcoat, AO, or night-only emissive colors to normalized UV rectangles
`[u0, v0, u1, v1]` without storing a single pixel of copyrighted art.

### Terrain maps

A `terrain` rule may give the ground's textures maps of their own, drawn by the ground shader: `normalMap` (or
`heightMap`) and `ormMap` (or `aoMap`, `roughnessMap`, `metallicMap`, `clearcoatMap`), named in its `layer` or found
as sidecars of the ground texture's stem (`maps/<STEM>_N.png`). Target a whole surface kind (`surfaceKind`), one
ground texture (`texture`), or both, usually with `track`. Emissive maps do not reach the ground. The ground boxes'
faces (bridges, ramps and walls built of boxes) draw from the same tiles and are resolved exactly as the terrain's
cells, so the same `terrain` rules reach them; a rule of scope `ground-box` is not consulted. Two more layer fields
say how a map lies on the ground:

| Field | Values | What it does |
|---|---|---|
| `mapSpace` | `"tile"` (default), `"world"` | `tile`: the map covers one tile, the ground texture of one 32-foot cell or box face, and turns and mirrors with it as its texture does (the map's top is the texture's top). `world`: the map is laid over the world in fixed axes, unbroken across cells and whatever way their tiles turn |
| `mapFeet` | 0.25 to 1024 (default 32) | for `world`: the feet one repeat of the map covers, along each axis (32 = one cell). A `tile` map ignores it |

A world map lies as an unturned tile: its +X (image right) along the game's +X and its +Y (image top) along the
game's +Z, seen from above. It is projected straight down, so on slopes steeper than about 40 degrees (fully at
about 63) and on box walls, where it would stretch, it gives way to the rule's values and the relief drawn from the
tile's colours.

A tile map is laid exactly as its texture: it covers the whole tile (all 64 texels of a stock tile), and a cell or box
face shows the same part of both. On MTM2 tracks that is texels 2 to 62 of the 64 (the game's overlap; MTM1 tracks
show the whole tile), so the outer 1/32 of the map on each side is never seen, and what meets at a cell's edge is the
map at 1/32 and 31/32 across. Relief meant to run on from cell to cell should match there, as the stock tiles' art
does.

`mapSpace` and `mapFeet` compose as every other field does: a rule that gives maps should state its space, or it takes
a lower rule's.

How they are drawn:

- One texture array holds every terrain map of the track, at one square size: the widest map's side, rounded up to a
  power of two, at most 1024, and halved while the maps would take more than 256 MiB. Smaller maps are resampled up
  (they repeat, so they are resampled as tiling). At most 128 distinct pairs of maps a track; a slot past them keeps
  its values without maps (a message says so). Unlike a model's maps (see "Known limits"), terrain maps keep their own
  resolution, not the stock tile's.
- The map normal takes the place of the micro relief the shader draws from the tile's colours, scaled by the rule's
  `normalStrength` and Surface relief strength. It fades out with distance: from about 6 to 32 repeats of the map
  away (one repeat is a cell for a `tile` map, `mapFeet` for a `world` map), and never nearer than 45 to 260 feet.
- The ORM's occlusion darkens the ground's ambient light, scaled by `aoStrength`; its roughness, metallic and
  clearcoat take the place of the rule's. An ORM with no alpha (or alpha 255 everywhere) leaves clearcoat at the
  rule's value. Rain, puddles and snow then work on them as on any ground.
- A slot no map reaches is shaded as before. A box face takes its slot's maps as a cell does: a tile map on every
  face, top, walls and underside, and a world map only where the face looks up enough (the tops).

Authoring advice:

- Make terrain maps tileable (`pbrgen.py` `height_to_normal(..., wrap=True)`, seeded tileable noise): a tile map
  repeats on every cell its texture covers, a world map every `mapFeet` feet.
- A world map suits ground that should run across many tiles (sand ripples, gravel, mud ruts, grass); a tile map
  suits features drawn in the texture itself (paving, grates, planks, kerbs) and the walls of ground boxes, which have
  to turn with it.
- A power of two for `mapFeet` (4, 8, 16, 32, 64 ...) keeps the repeat aligned with the cells and with the world's
  copies. A map that repeats over a few feet hides its repeat best when it has no strong single features.
- Keep the maps square and a rule's normal and ORM one size; 512 or 1024 is plenty for a world map of 16 to 64 feet.
- `--dump-materials` lists the track's ground textures, one rule each (`Terrain texture <STEM> (<kind>, .TTY
  <value>, slot <n>)`), after the rule for each surface kind, ready to be given maps.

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

   For a track, the `terrain` rules come per surface kind, each followed by one rule per ground texture of that kind
   (by `texture` stem), to be given values or terrain maps (see "Terrain maps").

2. **Inspect UV layouts strictly outside the repository**:
   When a single texture sheet packs multiple materials (paint, glass, chrome, grille, lamps, wheel arches),
   inspect the local install's `.TRK`/`.BIN`/`.RAW`+`.ACT` files in a temporary scratch folder outside the git
   tree to measure normalized UV coordinates `[u0, v0, u1, v1]` (origin `(0, 0)` at top-left, matching PNG
   pixel coordinates). Never copy extracted game files, raw textures, or diffuse screenshots into the repo.

3. **Generate original maps procedurally (`generate.py`)**:
   Write a generator script (see `assets/materials/snakebite-pbr/generate.py`) that builds 100% original maps
   from pure math and procedural noise (reading zero game files). A model's maps are drawn at the stock texture's
   size (see "Known limits"), so a map larger than that only helps if that limit is lifted; terrain maps keep their
   own size (see "Terrain maps"). `assets/materials/pbrgen.py`
   holds the shared helpers the built-in packs use (a `Surface` painted region by region, masks in stock texture
   pixels, seeded tileable noise, profiles for seams, rivets, corrugation, bricks and planks, and the encodings
   below); a pack's `generate.py` imports it from the parent folder. Measured regions are numbers in the script,
   never pixels read from the stock art:
   - **Normal maps (`_N.png`)**: OpenGL tangent-space RGBA8 (`+X` right, `+Y` up, `+Z` outward). Because image
     row `y` increases downward, a positive vertical height gradient `gy = dH/dy` maps to `ny = +gy` (and
     `nx = -gx`). Use `wrap=True` for tiling textures (treads, shafts, bars) and `wrap=False` for UV atlases.
   - **ORM + Clearcoat (`_ORM.png`)**: linear RGBA8 (`R = AO`, `G = Roughness`, `B = Metallic`, `A = Clearcoat`).
   - **Emissive (`_E.png`)**: sRGB RGB for glowing lamps/markers only (pure black elsewhere), paired with
     `"emissiveNightOnly": true` and `"emissiveStrength"` in `pack.json`.

4. **Material calibration guidelines**:
   - **Paint and decals**: The trucks of the late 1990s were painted fiberglass: a solid gloss colour under a
     deep clear coat (`metallic 0.02-0.04`, `roughness 0.16-0.22`, `clearcoat 0.95`), with murals, fades, flames
     and scales airbrushed under the clear, so the art is the same material as the paint. Give a metallic paint
     (`metallic 0.10-0.12`, `roughness 0.18-0.22`) only to a truck known to have one. Names and sponsor marks
     were vinyl on top of the clear (`metallic 0`, `roughness 0.28-0.34`, `clearcoat 0.45-0.6`). Printed wraps
     came in the mid to late 2000s. Paint and decals are flat: raise only bodywork the model really has (panel
     seams, door lines, a sculpted head or fin), never relief that follows the artwork.
   - **Silver and tubes**: Most silver bumpers, grilles and trim were painted (`metallic 0.45-0.55`, `roughness
     0.28-0.34`, `clearcoat 0.85`), and the tube chassis and roll bars painted steel (`metallic 0.05`, `roughness
     0.32-0.40`, `clearcoat 0.6`). Real chrome was mostly the shocks and exhaust stacks.
   - **Glass and chrome**: Smooth tinted glass (`roughness 0.05-0.08`, `metallic 0.04`, `clearcoat 0.98`);
     real chrome shocks, stacks and trim (`roughness 0.10-0.16`, `metallic 0.94-0.98`, `clearcoat 0.0-0.10`).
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
     --pbr --material-pack assets/materials/<pack-dir> \
     --settle 0.1 --bench 0.1 --freeze --shot /tmp/side_pbr.bmp
   ```

   Useful camera views and weather checks:
   - `--view 6` (Chase Left), `--view 7` (Chase Right), `--view 5` (Chase Front), `--view 1` (Chase Near / Rear)
   - `--weather 0` (Clear daylight), `--weather 7` (Night, for emissives and headlight specular), `--weather 4` (Rain)
   - `--autopilot --settle 30` (or any number of seconds) drives the course before the shot, to see a track's
     models away from the start
   - Render the same views without `--pbr` as a stock baseline, and with `--pbr` alone (the in-memory synthesis
     the pack has to beat), before tuning relief, roughness, and glow strength.

6. **Validate and audit clean-room compliance**:
   - `python3 assets/materials/pbrgen.py check assets/materials/<pack>` runs the checks of
     `every_built_in_pack_is_sound` (below) without a build.
   - A folder of `assets/materials/` with a `pack.json` is built in by `omc-assets` `build.rs`, and
     `every_built_in_pack_is_sound` checks it: its name is no other pack's, every file of its `maps/` is built in,
     decodes and is used (named by a rule, or the sidecar of a texture a rule names), every map a rule names is in
     the pack, a rule's normal, ORM and emissive maps are one size, a terrain rule's maps are square and its
     `mapFeet` a positive number, every normal map (named by a rule or a sidecar) points outward with unit length,
     and its maps take 4 MiB at most (every built-in pack is in the binary).
   - Run `cargo check --workspace --tests`, `cargo test -p omc-assets --lib materials`, and verify `git status`
     contains only `pack.json`, `generate.py`, and original material maps (zero game files).

## In-memory PBR map synthesis

`crates/omc-assets/src/materials.rs` (`build_pbr_maps_batch`) runs in parallel with `rayon` at track load:

- **Denoised multi-scale normal extraction**: edge-preserving 3x3 bilateral luminance smoothing suppresses
  8-bit palette dithering before multi-scale Scharr gradients and material-specific micro-normal grain
  (brushed metal streaks, wood striations, rubber/asphalt/rock grit) build outward unit normals.
- **Cavity ambient occlusion**: compares local luminance against a broad neighborhood to darken panel seams,
  grilles, wheel arches, tire grooves, and mortar joints (not on painted bodies, below).
- **Painted bodies stay flat**: on truck bodies and scenery vehicles (`automotive-paint`) the colours of the sheet
  are art, not shape. The paint, the murals and lettering on it, white and black included, are one even gloss
  layer at the rule's values, with no relief and no cavity AO. Only near-black slots at most about three pixels wide
  between grey, silver or white pixels (grille and vent slots) sink in, turn matte and take AO, and dark smooth
  neutral panes become glossy tinted glass. A pixel cannot show whether silver is chrome or paint, so nothing is
  made chrome: a pack's region or map does that.
- **Semantic pixel segmentation** elsewhere: on tires, bright neutral centers become metallic wheel rims while
  sidewalls and treads remain matte rubber; building facades find glossy windows; metals turn rougher where
  grimy.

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
  ground tile `place` table and, in row 3, which pair of terrain maps a slot has and how it lies (the maps in one
  texture array at group 1 binding 17, bound only with PBR on). It applies the slot's map normal, or else
  distance-faded micro-relief normals from the tile's colours, and blends cleanly with Smooth terrain, Ground
  detail, Rain puddles, Snow cover, and Reflective water beds.

## Known limits

- A model's pack map is drawn at the size of the stock texture it serves: `track_scene.rs` (`pbr_image_layer`)
  resamples it into the stock texture's array layer. A 512x512 map on a 256x256 truck sheet is drawn at 256, and a
  256x256 map on a 64x64 tire texture at 64; a map larger than its texture costs bytes in the binary but adds no
  detail. Terrain maps are the exception (see "Terrain maps").
- A world terrain map is projected straight down, so it gives way on steep slopes, cliffs and box walls instead of
  stretching: those need a tile map.
- Placed models the SIT marks as not colliding (box types 6 and 7, or a priority above the detail level) are drawn
  by `omc-render` `forest.rs`, which has no PBR variant: no pack reaches them (the start gantry's `STLITE` on every
  track, WAR's checkpoint arches and spike stakes, GRAVEY's mausoleum, JUNK's banners, and others).
- An emissive map glows at night only when its alpha is over one half, whatever the rule's `emissiveNightOnly`, and
  `emissiveStrength` scales only the rule's `emissiveColor`, not the map.
- With no pack for a truck, the in-memory synthesis gives its body flat paint, glass and grille slots only: no
  chrome, no lamp glow, no sculpted bodywork. A thin near-black line between grey or white pixels reads as a slot
  even when it is painted.
