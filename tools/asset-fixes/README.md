# Crazy 2001 grandstand asset repair

The EVO2 retail `CZ2000.POD` contains a text SMF, not a BIN:
`MODELS\CZ3STAND.SMF`. The three roof panels have six triangles on each side
at identical positions and UVs, although the reverse sides use different
diagonals. OMC resolves the opacity plane for the seats as a cutout and draws
the whole group double-sided. Removing the six reverse-facing triangles from
the asset itself eliminates the redundant geometry while retaining the roof
from both sides in OMC. Positions, normals, UVs, material and all other face
records remain intact.

The patch is generated from an owned copy of the exact original file; no game
data is checked into this repository. The script refuses an unfamiliar SMF
revision and never overwrites its output or either input.

```sh
python3 tools/asset-fixes/crazy2001.py /path/to/EVO2/CZ2000.POD CZROOF.POD
# Or add the fix to an existing POD1 FIXMORE4.POD, preserving its other entries:
python3 tools/asset-fixes/crazy2001.py /path/to/EVO2/CZ2000.POD FIXMORE4-new.POD --fixmore /path/to/FIXMORE4.POD
```

The entry path is `EVO2\CZ2000\MODELS\CZ3STAND.SMF` (31 bytes, fits POD1).
The ordinary unqualified name would never win: OMC deliberately gives an
EVO track's home archive priority over all other mounts. The track model
loader therefore checks an explicit game/track-qualified replacement first,
then resolves the original unqualified name with the existing order. This is
generic asset lookup, not a renderer or geometry heuristic. Other tracks,
EVO1's Crazy 2000, and MTM model lookup are unaffected. The patched POD must
be mounted in POD.INI. No change to the original track archive is required.

Run the real track build regression with the original and generated patch
available locally:

```sh
OMC_CZ2000=/path/to/EVO2/CZ2000.POD OMC_CZROOF=/path/to/CZROOF.POD \
  cargo test -p omc-assets --test crazy_canopy_asset
cargo test -p omc-assets --lib model_override_tests
```

The optional fixture validates stock and corrected model geometry through the
actual track build (220 vs 214 faces, opacity, two-sidedness, bounds, and
unchanged other models). The unit test exercises scope and priority without
game assets. A corresponding qualified-name lookup is needed in OpenMTM2
for the asset patch to work there as well.
