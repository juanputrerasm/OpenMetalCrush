#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track Alaska (ALASKA.SIT, ALASKA.POD).

The five checkpoint totem poles (weathered cedar, a stone number slab, a stone cap and a painted wing tip) and the
pine tree card, plus terrain rules for Alaska's damp dirt, gravel, rock and tundra grass. The start gantry is in
stock-track-shared-pbr.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the rectangles were measured by eye on the stock textures, in their own pixels, origin at the top
left. The carved and painted totem figures keep only a gentle wood grain (no relief that follows the carving), and the
painted number stays flat.

    python3 assets/materials/alaska-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "ALASKA"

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


def cedar(s, box, seed, vertical=True, amp=0.3, calm=None):
    """Weathered cedar: deep checks and fibres along the grain, a silvery dry sheen."""
    m = s.rect(*box)
    if vertical:
        fib = pg.fbm(s.size, s.h, 36, 3, 3, seed)
        checks = pg.fbm(s.size, s.h, 14, 2, 2, seed + 1)
    else:
        fib = pg.fbm(s.size, s.h, 3, 36, 3, seed)
        checks = pg.fbm(s.size, s.h, 2, 14, 2, seed + 1)
    cut = pg.smoothstep(0.62, 0.72, checks)
    h = amp * (fib - 0.5) - 0.25 * cut + grain(s, 8, 0.08, seed + 2)
    if calm is not None:
        h *= 1.0 - 0.75 * calm
        cut = cut * (1.0 - calm)
    s.paint(m, rough=0.82 + (fib - 0.5) * 0.1 + 0.06 * cut, metal=0.0, cc=0.0, ao=1.0 - 0.3 * cut, height=h)


def slab(s, box, seed, calm=None):
    """A dressed stone slab: chamfered edges, fine pitting, a calm middle where the number is painted."""
    m = s.rect(*box)
    n = s.noise(10, 3, seed)
    h = 0.3 * plate(s, *box, 2.5) + 0.12 * (n - 0.5) + 0.05 * (s.noise(40, 2, seed + 1) - 0.5)
    if calm is not None:
        h = h * (1.0 - 0.7 * calm) + 0.3 * 0.7 * calm
    s.paint(m, rough=0.84 + (n - 0.5) * 0.06, metal=0.0, cc=0.0, ao=1.0, height=h)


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


def totem(size=256):
    """Shared by AK8BAN1 to AK8BAN5 (one layout, a different number on the slab)."""
    s = pg.Surface(size, 256, rough=0.85)
    figures = s.rect(44, 0, 84, 128, 3.0)  # the carved and painted column: grain only, gently
    wings = s.rect(2, 8, 124, 34, 2.0)
    cedar(s, (0, 0, 127, 128), 11, calm=np.maximum(figures, wings))
    cedar(s, (128, 0, 256, 128), 12)
    slab(s, (0, 133, 42, 176), 13, calm=s.ellipse(21, 154, 13, 15, 0.3))
    slab(s, (45, 133, 68, 156), 14)
    cedar(s, (0, 177, 40, 217), 15, vertical=False, amp=0.16, calm=s.rect(0, 186, 40, 207, 2.0))
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "AK8BAN", strength=2.4)


def pine(size=256):
    """The pine card: needle clumps catching light, a darker interior toward the trunk, ridged bark below."""
    s = pg.Surface(size, 256, rough=0.8)
    crown = s.rect(6, 10, 82, 224, 3.0)
    clumps = pg.fbm(size, size, 34, 34, 2, 21)
    tiers = 0.5 + 0.5 * np.sin(s.yy * 2 * np.pi / 9.0 + clumps * 3.0)
    inner = pg.smoothstep(26.0, 4.0, np.abs(s.xx - 37.0))
    s.paint(crown, rough=0.78 + (clumps - 0.5) * 0.1, metal=0.0, cc=0.0, ao=1.0 - 0.22 * inner,
            height=0.3 * (clumps - 0.5) + 0.06 * tiers)
    trunk = s.rect(31, 218, 43, 254, 1.0)
    bark = pg.fbm(size, size, 40, 3, 2, 22)
    s.paint(trunk, rough=0.9, ao=0.9, height=0.2 * pg.cylinder((s.xx - 37.0) / 6.0) + 0.2 * (bark - 0.5))
    cavity(s, 2.0, 1.2)
    return s.save(MAPS, "AK8PINE", strength=2.0)


def manifest():
    rules = []
    for i in range(1, 6):
        rules.append(rule(f"Checkpoint totem pole {i}: weathered cedar, stone number slab and cap, painted wing tip",
                          f"AK8BAN{i}", "wood", "AK8BAN", roughness=0.84, metallic=0.0, normalStrength=1.0, aoStrength=0.85,
                          wetRoughness=0.45, wetDarken=0.32))
    rules += [
        rule("Pine tree card: needle clumps, ridged bark", "AK8PINE", "foliage", "AK8PINE", roughness=0.8, metallic=0.0,
             normalStrength=0.85, aoStrength=0.6, wetRoughness=0.5, wetDarken=0.15),
        terrain("dirt", "dirt", roughness=0.88, normalStrength=1.0, wetRoughness=0.32, wetDarken=0.36),
        terrain("gravel", "rock", roughness=0.87, normalStrength=1.15, wetRoughness=0.36, wetDarken=0.28),
        terrain("rock", "rock", roughness=0.83, normalStrength=1.25, wetRoughness=0.34, wetDarken=0.28),
        terrain("grass", "grass", roughness=0.9, normalStrength=0.85, wetRoughness=0.52, wetDarken=0.22),
        terrain("default", "dirt", roughness=0.88, normalStrength=1.0, wetRoughness=0.32, wetDarken=0.36),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Alaska Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the stock track Alaska: the checkpoint totem poles in "
        "weathered cedar with dressed stone number slabs, the pine tree card, and the track's damp dirt, gravel, rock and "
        "tundra grass. Maps are generated by generate.py from math and seeded noise; contains zero copyrighted game data.",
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
    totem()
    pine()
    manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
