#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track Baja (BAJA.SIT, BAJA.POD).

The adobe house (troweled plaster, painted plank door, terracotta tiles, window, gravel roof, viga log ends), the gas
station (brick, painted sign board, metal hip roof, multi-pane windows, stucco lintel) and the twelve checkpoint arches
(plaster, log end grain, bark, terracotta tiles and the numbered plank). Terrain rules tune Baja's desert sand, gravel
and plank bridges.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the rectangles were measured by eye on the stock textures, in their own pixels, origin at the top
left. Printed faces (the sign's lettering, posters, the carved checkpoint numbers) stay flat.

    python3 assets/materials/baja-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "BAJA"

# ---------------------------------------------------------------------------------------------------------------------
# Helpers (stock pixels throughout)


def seg_dist(s, x0, y0, x1, y1):
    dx, dy = x1 - x0, y1 - y0
    t = np.clip(((s.xx - x0) * dx + (s.yy - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0.0, 1.0)
    return np.hypot(s.xx - (x0 + t * dx), s.yy - (y0 + t * dy))


def rod(s, x0, y0, x1, y1, width):
    d = seg_dist(s, x0, y0, x1, y1)
    r = width * 0.5
    return pg.smoothstep(r + 0.5, r - 0.4, d), pg.cylinder(d / r)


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


def plaster(s, box, seed, amp=0.22):
    """Hand-troweled adobe plaster: broad lumps, softer swirls, fine sand."""
    m = s.rect(*box)
    n = s.noise(9, 3, seed)
    s.paint(m, rough=0.88 + (n - 0.5) * 0.08, metal=0.0, cc=0.0, ao=1.0,
            height=amp * (n - 0.5) + grain(s, 28, 0.08, seed + 1) + grain(s, 80, 0.025, seed + 2))


def tiles(s, x0, y0, x1, y1, xs, ys, seed, bevel=2.2):
    """Unglazed terracotta tiles: each a slightly domed slab with a rounded edge, sunk grout between."""
    m = s.rect(x0, y0, x1, y1)
    n = s.noise(12, 3, seed)
    s.paint(m, rough=0.8 + (n - 0.5) * 0.08, metal=0.0, cc=0.0, ao=1.0, height=-0.12)
    ex = [x0] + list(xs) + [x1]
    ey = [y0] + list(ys) + [y1]
    rng = np.random.default_rng(seed)
    for i in range(len(ex) - 1):
        for j in range(len(ey) - 1):
            p = plate(s, ex[i] + 0.8, ey[j] + 0.8, ex[i + 1] - 0.8, ey[j + 1] - 0.8, bevel)
            tilt = (rng.random() - 0.5) * 0.08
            s.paint(p, height=0.04 + 0.08 * p + tilt * 0.5 + grain(s, 40, 0.04, seed + i * 7 + j))
    grout = 1.0 - pg.smoothstep(0.3, 0.9, (s.height + 0.12) / 0.16)
    s.paint(m * grout, rough=0.92)


def end_grain(s, box, cx, cy, seed):
    """A sawn log end: growth rings around the pith, a few radial checks, a chamfered rim."""
    m = s.rect(*box)
    r = np.hypot(s.xx - cx, s.yy - cy)
    wob = (s.noise(6, 2, seed) - 0.5) * 6.0
    rings = 0.5 + 0.5 * np.sin((r + wob) * 2 * np.pi / 4.6)
    ang = np.arctan2(s.yy - cy, s.xx - cx)
    checks = sum(pg.smoothstep(0.05, 0.0, np.abs(np.sin((ang - a) * 0.5))) * pg.smoothstep(8.0, 20.0, r) for a in (0.7, 2.6, 4.4))
    s.paint(m, rough=0.84, metal=0.0, cc=0.0, ao=1.0,
            height=0.08 * rings - 0.25 * checks + 0.25 * plate(s, *box, 5.0) + grain(s, 30, 0.05, seed + 1))


def bark(s, box, seed):
    """Rough bark or thatch: fibres running down the face."""
    m = s.rect(*box)
    f = pg.fbm(s.size, s.h, 28, 3, 3, seed)
    s.paint(m, rough=0.9, metal=0.0, cc=0.0, ao=1.0, height=0.3 * f + grain(s, 12, 0.1, seed + 1))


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
    s.paint(bars, rough=0.55, metal=0.0, cc=0.12, ao=1.0, height=0.22)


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


def adobe2(size=256):
    s = pg.Surface(size, 256, rough=0.85)
    plaster(s, (0, 0, 162, 162), 11)
    # Painted plank door: vertical boards.
    door = s.rect(163, 0, 248, 82)
    s.paint(door, rough=0.58, metal=0.0, cc=0.1, ao=1.0, height=0.2 + grain(s, 20, 0.04, 12))
    for x in (169.0, 184.5, 192.0, 211.0, 227.0, 240.0):
        s.height -= door * 0.22 * pg.seam(np.abs(s.xx - x), 0.9)
    tiles(s, 163, 83, 248, 166, (184.0, 205.5, 226.5), (103.5, 124.5, 145.5), 13)
    # Window: painted frame and six panes.
    window(s, 0, 163, 68, 256, (33.0,), (196.5, 223.5), frame=8.5, mull=3.5)
    # Gravel roof and the viga log ends.
    gm = s.rect(69, 166, 152, 251)
    pebbles = pg.fbm(size, size, 40, 40, 2, 14)
    s.paint(gm, rough=0.92, metal=0.0, cc=0.0, ao=1.0, height=0.3 * pebbles)
    end_grain(s, (153, 166, 237, 251), 195.0, 208.0, 15)
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "ADOBE2", strength=2.4)


def gas(size=512):
    s = pg.Surface(size, 256, rough=0.85)
    # Brick walls: fine courses, slightly irregular faces.
    for box in ((0, 0, 198, 132), (222, 75, 241, 143), (124, 133, 206, 201)):
        m = s.rect(*box)
        f = (s.yy - 1.0) % 2.67
        mortar = pg.smoothstep(0.55, 0.15, np.minimum(f, 2.67 - f))
        s.paint(m, rough=0.86, metal=0.0, cc=0.0, ao=1.0, height=0.12 * (1.0 - mortar) + grain(s, 60, 0.05, 21 + box[0]))
        s.paint(m * mortar, rough=0.92)
    # Painted sign board (lettering flat): a framed panel.
    sign = s.rect(198, 0, 223, 131)
    s.paint(sign, rough=0.5, metal=0.15, cc=0.15, ao=1.0, height=0.08 + 0.12 * plate(s, 198, 0, 223, 131, 1.5))
    # Stucco wall pieces and a dark wood panel.
    for box in ((224, 60, 253, 76), (177, 200, 236, 226)):
        plaster(s, box, 22 + box[1], 0.12)
    wd = s.rect(236, 200, 256, 230)
    s.paint(wd, rough=0.8, metal=0.0, cc=0.0, ao=1.0, height=0.15 * pg.fbm(size, size, 30, 3, 2, 23))
    # Metal hip roof: ridge and hips raised, standing seams across the slopes.
    roof = s.rect(0, 133, 124, 193)
    n = s.noise(14, 3, 24)
    s.paint(roof, rough=0.5 + (n - 0.5) * 0.14, metal=0.6, cc=0.02, ao=1.0,
            height=0.06 * pg.corrugation(s.xx, 7.5, sharp=True) + grain(s, 24, 0.04, 25))
    for ax, ay, bx, by in ((19, 163, 105, 163), (1, 135, 19, 163), (1, 191, 19, 163), (123, 135, 105, 163), (123, 191, 105, 163)):
        mk, prof = rod(s, ax, ay, bx, by, 3.0)
        lift(s, mk * roof, 0.3 * prof)
    # Windows.
    window(s, 224, 0, 253, 60, (238.5,), (15.5, 30.5, 45.5), frame=4.0)
    window(s, 240, 76, 256, 126, (248.0,), (89.0, 101.0, 113.0), frame=2.0)
    window(s, 205, 143, 256, 200, (218.0, 230.0, 242.0), (158.0, 171.0, 184.0), frame=2.0)
    plaster(s, (0, 193, 63, 256), 26, 0.1)
    window(s, 11, 198, 53, 251, (21.0, 33.0, 45.0), tuple(204.5 + 7.4 * k for k in range(6)), frame=1.5, mull=1.2)
    window(s, 63, 194, 120, 244, (72.5, 82.0, 91.5, 101.0, 110.0), (205.5, 218.5, 231.5), frame=1.6)
    window(s, 121, 200, 177, 251, (131.0, 144.0, 157.0, 170.0), (213.0, 226.0, 239.0), frame=1.6)
    window(s, 177, 226, 236, 251, (186.5, 198.0, 210.0, 222.0), (233.0, 240.5), frame=1.6)
    window(s, 236, 230, 256, 256, (245.5,), (242.0,), frame=1.6)
    # Poster and the OPEN card: flat paper and painted board.
    for box in ((150, 205, 167, 233), (121, 236, 141, 249)):
        s.paint(s.rect(*box), rough=0.82, metal=0.0, cc=0.0, height=0.04)
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "5GAS03", strength=2.4)


def bachek(size=256):
    """Shared by BACHEK1 to BACHEK12 (one layout, a different carved number on the plank)."""
    s = pg.Surface(size, 256, rough=0.85)
    plaster(s, (0, 0, 129, 109), 31)
    end_grain(s, (129, 0, 256, 128), 192.0, 54.0, 32)
    bark(s, (0, 110, 129, 219), 33)
    plank = s.rect(0, 219, 129, 256)
    s.paint(plank, rough=0.8, metal=0.0, cc=0.0, ao=1.0,
            height=0.12 * plate(s, -4, 219, 133, 256, 1.5) + 0.06 * pg.fbm(size, size, 3, 40, 2, 34))
    tiles(s, 129, 129, 256, 256, (160.0, 191.0, 222.0), (160.0, 191.0, 222.0), 35)
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "BACHEK", strength=2.4)


def manifest():
    rules = [
        rule("Adobe house: troweled plaster, painted plank door, terracotta tiles, window, gravel roof, viga log ends",
             "ADOBE2", "concrete", "ADOBE2", roughness=0.88, metallic=0.0, normalStrength=1.0, aoStrength=0.85,
             wetRoughness=0.45, wetDarken=0.3),
        rule("Gas station: brick walls, painted sign board, metal hip roof, multi-pane windows, stucco lintel",
             "5GAS03", "brick", "5GAS03", roughness=0.86, metallic=0.0, normalStrength=1.0, aoStrength=0.85,
             wetRoughness=0.4, wetDarken=0.28),
    ]
    for i in range(1, 13):
        rules.append(rule(f"Checkpoint arch {i}: adobe plaster, log end grain, bark, terracotta tiles, numbered plank",
                          f"BACHEK{i}", "concrete", "BACHEK", roughness=0.86, metallic=0.0, normalStrength=1.0,
                          aoStrength=0.85, wetRoughness=0.45, wetDarken=0.3))
    rules += [
        terrain("sand", "sand", roughness=0.93, normalStrength=0.7, wetRoughness=0.36, wetDarken=0.3),
        terrain("gravel", "rock", roughness=0.9, normalStrength=1.05, wetRoughness=0.38, wetDarken=0.26),
        terrain("wood", "wood", roughness=0.8, normalStrength=1.0, wetRoughness=0.42, wetDarken=0.3),
        terrain("default", "sand", roughness=0.92, normalStrength=0.75, wetRoughness=0.36, wetDarken=0.3),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Baja Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the stock track Baja: the adobe house (troweled "
        "plaster, painted plank door, terracotta tiles, window glass, gravel roof, viga log ends), the gas station "
        "(brick, sign board, metal hip roof, multi-pane windows) and the checkpoint arches, plus desert sand, gravel and "
        "plank terrain. Maps are generated by generate.py from math and seeded noise; contains zero copyrighted game data.",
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
    adobe2()
    gas()
    bachek()
    manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
