#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track Rock Quarry (ROCKQRY.SIT, ROCKQRY.POD).

The checkpoint pillars (stratified quarry stone with a steel-framed number plaque) and the site office trailer
(ribbed painted siding, windows, doors), plus scalar materials for the hockey goal and puck of the arena games, and
terrain rules for the quarry's rock, gravel, dirt and concrete pads. The shared construction machines, cones and
barricades are in stock-track-shared-pbr.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the rectangles were measured by eye on the stock textures, in their own pixels, origin at the top
left. The painted plaque numbers and spray marks stay flat.

    python3 assets/materials/rockqry-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "ROCKQRY"

# ---------------------------------------------------------------------------------------------------------------------
# Helpers (stock pixels throughout)


def seg_dist(s, x0, y0, x1, y1):
    dx, dy = x1 - x0, y1 - y0
    t = np.clip(((s.xx - x0) * dx + (s.yy - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0.0, 1.0)
    return np.hypot(s.xx - (x0 + t * dx), s.yy - (y0 + t * dy))


def plate(s, x0, y0, x1, y1, bevel=1.5):
    d = np.minimum(np.minimum(s.xx - x0, x1 - s.xx), np.minimum(s.yy - y0, y1 - s.yy))
    return pg.smoothstep(0.0, bevel, d)


def lift(s, mask, h):
    s.height = np.maximum(s.height, h * mask + s.height * (1.0 - mask))


def cavity(s, radius=2.0, amount=1.6, floor=0.4, wrap=False):
    r = max(1, int(round(radius * s.size / s.ref)))
    blur = pg.box_blur(s.height, r, wrap)
    s.ao *= np.clip(1.0 - np.maximum(blur - s.height, 0.0) * amount, floor, 1.0)


def grain(s, cells, amp, seed, octaves=3):
    return (s.noise(cells, octaves, seed) - 0.5) * amp


def rock(s, box, seed, amp=0.3, strata=0.0, period=9.0, fractures=0, flat=None):
    """Weathered stone: broad lumps, finer pitting, optional bedding planes and horizontal fracture lines."""
    m = s.rect(*box)
    n = s.noise(8, 4, seed)
    h = amp * (n - 0.5) + grain(s, 30, 0.1, seed + 1)
    if strata:
        wob = (s.noise(4, 2, seed + 2) - 0.5) * 10.0
        h += strata * np.abs(np.sin((s.yy + wob) * np.pi / period))
    rng = np.random.default_rng(seed)
    x0, y0, x1, y1 = box
    for _ in range(fractures):
        # A short wavy crack: centre, half length and depth drawn at random.
        yk = y0 + rng.random() * (y1 - y0)
        xc = x0 + rng.random() * (x1 - x0)
        half = 8.0 + rng.random() * 22.0
        wob = (s.noise(6, 2, int(rng.integers(1 << 20))) - 0.5) * 6.0
        reach = pg.smoothstep(half, half * 0.4, np.abs(s.xx - xc))
        h -= (0.15 + 0.15 * rng.random()) * pg.seam(np.abs(s.yy - yk - wob), 0.7) * reach
    if flat is not None:
        h *= 1.0 - 0.7 * flat
    s.paint(m, rough=0.86 + (n - 0.5) * 0.08, metal=0.0, cc=0.0, ao=1.0, height=h)


def window(s, x0, y0, x1, y1, xs, ys, frame=1.6, mull=1.4):
    """Glass panes in a painted frame with mullions at the given x and y lines."""
    m = s.rect(x0, y0, x1, y1)
    s.paint(m, rough=0.06, metal=0.04, cc=0.95, ao=0.92, height=0.0)
    bars = 1.0 - plate(s, x0, y0, x1, y1, frame)
    for x in xs:
        bars = np.maximum(bars, pg.smoothstep(mull * 0.5 + 0.4, mull * 0.5 - 0.3, np.abs(s.xx - x)))
    for y in ys:
        bars = np.maximum(bars, pg.smoothstep(mull * 0.5 + 0.4, mull * 0.5 - 0.3, np.abs(s.yy - y)))
    bars *= m
    s.paint(bars, rough=0.5, metal=0.3, cc=0.12, ao=1.0, height=0.2)


def siding(s, box, vertical, period, seed):
    """Painted ribbed siding, ribs running across (`vertical` False) or up the panel."""
    m = s.rect(*box)
    c = s.xx if vertical else s.yy
    n = s.noise(12, 3, seed)
    s.paint(m, rough=0.42 + (n - 0.5) * 0.1, metal=0.4, cc=0.15, ao=1.0,
            height=0.12 * pg.corrugation(c, period, sharp=True) + 0.08 * plate(s, *box, 1.2) + grain(s, 20, 0.03, seed + 1))


def door(s, box):
    m = s.rect(*box)
    s.paint(m, rough=0.45, metal=0.3, cc=0.18, ao=1.0, height=0.05 + 0.12 * plate(s, *box, 1.0))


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


def qurok(size=256):
    """Shared by QUROK1 to QUROK4 (one layout, a different number on the plaque)."""
    s = pg.Surface(size, 256, rough=0.85)
    rock(s, (0, 0, 79, 173), 11, amp=0.28, strata=0.1, period=11.0, fractures=26)
    mark = s.ellipse(95, 215, 34, 26, 0.3)
    rock(s, (0, 176, 174, 256), 12, amp=0.28, strata=0.08, period=11.0, fractures=22, flat=mark)
    s.paint(mark * s.rect(0, 176, 174, 256), rough=0.7)
    # Steel-framed plaque with a board (its number stays flat).
    frame = s.rect(20, 36, 59, 91) * (1.0 - s.rect(23.5, 39.5, 55.5, 87.5))
    s.paint(frame, rough=0.45, metal=0.72, cc=0.04, ao=1.0, height=0.3 + 0.12 * plate(s, 20, 36, 59, 91, 1.2))
    board = s.rect(23.5, 39.5, 55.5, 87.5)
    s.paint(board, rough=0.72, metal=0.0, cc=0.05, ao=1.0, height=0.18 + 0.03 * pg.fbm(size, size, 3, 30, 2, 13))
    for bx, by in ((22, 38), (57, 38), (22, 89), (57, 89)):
        lift(s, s.ellipse(bx, by, 1.2, 1.2, 0.3), 0.5)
    cavity(s, 2.5, 1.6)
    return s.save(MAPS, "QUROK", strength=2.5)


def ctrailr(size=256):
    s = pg.Surface(size, 256, rough=0.6)
    # Front end: flat painted sheet with a seam, a louvered vent and a hatch.
    end = (0, 0, 114, 99)
    s.paint(s.rect(*end), rough=0.44, metal=0.38, cc=0.15, ao=1.0, height=0.06 * plate(s, *end, 1.2) + grain(s, 16, 0.03, 21))
    s.height -= s.rect(*end) * 0.15 * pg.seam(np.abs(s.xx - 60.0), 0.8)
    vent = s.rect(65, 48, 106, 63)
    s.paint(vent, height=0.1 * pg.louvers(s.yy, 2.5), ao=0.85, rough=0.5)
    door(s, (65, 64, 113, 98))
    for box, vertical, period in (((115, 0, 176, 113), True, 3.6), ((177, 0, 256, 66), False, 4.0), ((177, 66, 198, 113), True, 3.6),
                                  ((198, 66, 256, 129), False, 4.0), ((0, 99, 99, 159), False, 4.0), ((100, 115, 184, 186), False, 4.0),
                                  ((185, 130, 256, 193), False, 4.0), ((0, 160, 64, 256), False, 4.0), ((64, 186, 128, 256), True, 3.6),
                                  ((129, 186, 191, 256), True, 3.6), ((192, 194, 256, 256), True, 3.6)):
        siding(s, box, vertical, period, 22 + box[0] + box[1])
    for box in ((115, 0, 176, 12), (0, 160, 64, 172)):  # rounded roof edges
        m = s.rect(*box)
        s.paint(m, rough=0.38, metal=0.42, cc=0.18, height=0.1 + 0.1 * plate(s, *box, 4.0))
    s.paint(s.rect(177, 66, 198, 113), rough=0.6, metal=0.5, cc=0.0)  # dark skirting
    door(s, (205, 106, 251, 129))
    door(s, (90, 192, 113, 251))
    for x0, y0, x1, y1 in ((213, 33, 241, 49), (224, 83, 245, 97), (40, 135, 65, 158), (0, 192, 28, 216), (66, 198, 81, 223),
                           (130, 198, 146, 223), (210, 206, 226, 229)):
        window(s, x0, y0, x1, y1, (), ((y0 + y1) / 2.0,), frame=1.6)
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "CTRAILR", strength=2.3)


CHROME = {"preset": "chrome", "roughness": 0.12, "metallic": 0.96, "clearcoat": 0.0}


def manifest():
    rules = []
    for i in range(1, 5):
        rules.append(rule(f"Checkpoint pillar {i}: stratified quarry stone, steel-framed number plaque, spray mark",
                          f"QUROK{i}", "rock", "QUROK", roughness=0.86, metallic=0.0, normalStrength=1.1, aoStrength=0.85,
                          wetRoughness=0.4, wetDarken=0.28))
    rules += [
        rule("Site office trailer: ribbed painted siding, windows, doors, louvered vent", "CTRAILR", "painted-metal", "CTRAILR",
             roughness=0.42, metallic=0.4, clearcoat=0.15, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.35, wetDarken=0.08),
        rule("Hockey goal: enamel tubes with chrome bands, nylon net", "HPOST3", "painted-metal", roughness=0.3, metallic=0.25,
             clearcoat=0.6, clearcoatRoughness=0.08, normalStrength=0.0, aoStrength=0.4, wetRoughness=0.4, wetDarken=0.04,
             autoSynthesize=False, regions=[
                 dict(rect=[0.219, 0.0, 0.25, 0.125], **CHROME), dict(rect=[0.742, 0.0, 0.773, 0.125], **CHROME),
                 dict(rect=[0.0, 0.434, 0.121, 0.469], **CHROME), dict(rect=[0.875, 0.434, 1.0, 0.469], **CHROME),
                 {"rect": [0.121, 0.125, 0.875, 1.0], "preset": "fabric", "roughness": 0.88, "metallic": 0.0, "clearcoat": 0.0}]),
        rule("Hockey puck: vulcanized rubber, the printed face flat", "HPUCK", "rubber", roughness=0.72, metallic=0.0, clearcoat=0.0,
             normalStrength=0.0, aoStrength=0.4, wetRoughness=0.45, wetDarken=0.12, autoSynthesize=False,
             regions=[{"rect": [0.0, 0.75, 1.0, 1.0], "roughness": 0.84}]),
        terrain("rock", "rock", roughness=0.86, normalStrength=1.25, wetRoughness=0.36, wetDarken=0.28),
        terrain("gravel", "rock", roughness=0.9, normalStrength=1.1, wetRoughness=0.4, wetDarken=0.26),
        terrain("dirt", "dirt", roughness=0.92, normalStrength=1.0, wetRoughness=0.36, wetDarken=0.34),
        terrain("cement", "concrete", roughness=0.82, normalStrength=0.85, wetRoughness=0.32, wetDarken=0.24),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Rock Quarry Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the stock track Rock Quarry: stratified stone checkpoint "
        "pillars with steel-framed plaques, the ribbed site office trailer with its windows and doors, the hockey goal and "
        "puck, and the quarry's rock, gravel, dirt and concrete terrain. Maps are generated by generate.py from math and "
        "seeded noise; contains zero copyrighted game data.",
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
    qurok()
    ctrailr()
    manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
