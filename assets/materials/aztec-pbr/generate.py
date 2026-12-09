#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track Aztec Valley (AZTEC.SIT, AZTEC.POD).

The carved sandstone checkpoint gates (two layouts of relief panels and glyph blocks) and the temple stone of the
serpent head and the standing statue, plus scalar materials for the jungle ferns and terrain rules for the valley's
grass, damp dirt, temple rock and plank bridges. The shared broadleaf trees and start gantry are in stock-track-shared-pbr.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the panel rectangles were measured by eye on the stock textures, in their own pixels, origin at the
top left. The carvings themselves are left to the stock art: the maps give weathered stone, panel edges and the joints
between blocks, never relief that follows a carved figure or face.

    python3 assets/materials/aztec-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "AZTEC"

# ---------------------------------------------------------------------------------------------------------------------
# Helpers (stock pixels throughout)


def plate(s, x0, y0, x1, y1, bevel=1.5):
    d = np.minimum(np.minimum(s.xx - x0, x1 - s.xx), np.minimum(s.yy - y0, y1 - s.yy))
    return pg.smoothstep(0.0, bevel, d)


def cavity(s, radius=2.0, amount=1.6, floor=0.4, wrap=False):
    r = max(1, int(round(radius * s.size / s.ref)))
    blur = pg.box_blur(s.height, r, wrap)
    s.ao *= np.clip(1.0 - np.maximum(blur - s.height, 0.0) * amount, floor, 1.0)


def grain(s, cells, amp, seed, octaves=3):
    return (s.noise(cells, octaves, seed) - 0.5) * amp


def stone(s, box, seed, amp=0.22, chamfer=3.0):
    """Weathered carved sandstone or limestone: soft erosion, pitting, a worn chamfer round the block."""
    m = s.rect(*box)
    n = s.noise(9, 4, seed)
    pits = s.noise(48, 2, seed + 1)
    h = amp * (n - 0.5) + 0.06 * (pits - 0.5) + (0.3 * plate(s, *box, chamfer) if chamfer else 0.0)
    s.paint(m, rough=0.86 + (n - 0.5) * 0.08, metal=0.0, cc=0.0, ao=1.0, height=h)


def joints(s, box, xs, ys, depth=0.3, width=1.0):
    """Sunk joints between carved blocks along the given lines inside `box`."""
    m = s.rect(*box)
    for x in xs:
        s.height -= m * depth * pg.seam(np.abs(s.xx - x), width)
    for y in ys:
        s.height -= m * depth * pg.seam(np.abs(s.yy - y), width)


def rule(name, stem, preset, maps=None, **layer):
    out = {"name": name, "target": {"scope": "track-model", "texture": stem}, "layer": {"preset": preset}}
    out["layer"].update(layer)
    if maps:
        out["layer"]["autoSynthesize"] = False
        out["layer"]["normalMap"] = f"maps/{maps}_N.png"
        out["layer"]["ormMap"] = f"maps/{maps}_ORM.png"
        if os.path.isfile(os.path.join(MAPS, f"{maps}_E.png")):
            out["layer"]["emissiveMap"] = f"maps/{maps}_E.png"
            out["layer"]["emissiveNightOnly"] = True
    return out


def terrain(kind, preset, **layer):
    out = {"name": f"{TRACK} terrain ({kind})", "target": {"scope": "terrain", "track": TRACK, "surfaceKind": kind},
           "layer": {"preset": preset}}
    out["layer"].update(layer)
    return out


# ---------------------------------------------------------------------------------------------------------------------


def gate(stem, panels, glyphs, seed, size=256):
    """A checkpoint gate sheet: carved panels (chamfered blocks) and a glyph-block panel with joints between glyphs."""
    s = pg.Surface(size, 256, rough=0.86)
    for i, box in enumerate(panels):
        stone(s, box, seed + i)
    box, xs, ys = glyphs
    stone(s, box, seed + 20)
    joints(s, box, xs, ys, depth=0.2, width=1.1)
    cavity(s, 2.5, 1.6)
    return s.save(MAPS, stem, strength=2.5)


def temple_stone(size=256):
    """Shared by the serpent head and the statue: weathered stone over the whole sheet (no carving relief)."""
    s = pg.Surface(size, 256, rough=0.86)
    stone(s, (0, 0, 256, 256), 41, amp=0.3, chamfer=0.0)
    s.height += grain(s, 20, 0.1, 42)
    cavity(s, 2.5, 1.5)
    return s.save(MAPS, "AZSTONE", strength=2.4)


def manifest():
    gate_layer = dict(roughness=0.86, metallic=0.0, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.38, wetDarken=0.3)
    rules = []
    for i in range(1, 7):
        rules.append(rule(f"Checkpoint gate {i}: carved sandstone relief panels and glyph blocks (carvings flat to the art)",
                          f"AZ2CHK{i}", "rock", "AZGATEA" if i <= 4 else "AZGATEB", **gate_layer))
    rules += [
        rule("Serpent head: weathered temple stone", "AZ8HED", "rock", "AZSTONE", roughness=0.87, metallic=0.0,
             normalStrength=0.9, aoStrength=0.8, wetRoughness=0.38, wetDarken=0.3),
        rule("Standing statue: weathered temple stone", "AZNSTAT", "rock", "AZSTONE", roughness=0.87, metallic=0.0,
             normalStrength=0.9, aoStrength=0.8, wetRoughness=0.38, wetDarken=0.3),
    ]
    for i in (1, 2, 3):
        rules.append(rule(f"Jungle fern {i}: glossy fronds", f"AZ8FN{i}", "foliage", roughness=0.62, metallic=0.0,
                          clearcoat=0.08, normalStrength=0.55, aoStrength=0.55, wetRoughness=0.45, wetDarken=0.12))
    rules += [
        terrain("grass", "grass", roughness=0.88, normalStrength=0.85, wetRoughness=0.5, wetDarken=0.24),
        terrain("dirt", "dirt", roughness=0.86, normalStrength=1.0, wetRoughness=0.3, wetDarken=0.38),
        terrain("rock", "rock", roughness=0.86, normalStrength=1.2, wetRoughness=0.36, wetDarken=0.3),
        terrain("wood", "wood", roughness=0.78, normalStrength=1.0, wetRoughness=0.42, wetDarken=0.32),
        terrain("default", "dirt", roughness=0.88, normalStrength=0.95, wetRoughness=0.34, wetDarken=0.36),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Aztec Valley Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the stock track Aztec Valley: weathered sandstone "
        "checkpoint gates with chamfered relief panels and jointed glyph blocks, the temple stone of the serpent head and "
        "statue, glossy jungle ferns, and the valley's grass, damp dirt, rock and plank terrain. Maps are generated by "
        "generate.py from math and seeded noise; contains zero copyrighted game data.",
        "priority": 20,
        "rules": rules,
    }
    with open(os.path.join(HERE, "pack.json"), "w", encoding="utf-8") as f:
        json.dump(out, f, indent=2)
        f.write("\n")


def main():
    os.makedirs(MAPS, exist_ok=True)
    for f in os.listdir(MAPS):
        os.remove(os.path.join(MAPS, f))
    # Layout A (gates 1 to 4) and layout B (gates 5 and 6).
    gate("AZGATEA", [(0, 0, 106, 124), (107, 0, 219, 81), (0, 125, 99, 233), (100, 169, 193, 256), (194, 169, 250, 230)],
         ((107, 83, 211, 168), (141.0, 176.0), (111.0, 139.0)), 11)
    gate("AZGATEB", [(0, 0, 97, 138), (98, 0, 171, 138), (172, 0, 256, 86), (172, 88, 256, 149), (0, 140, 138, 253)],
         ((139, 150, 256, 251), (178.0, 217.0), (183.0, 217.0)), 21)
    temple_stone()
    manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
