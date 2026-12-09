#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track The Outback (AUSSIE.SIT, OUTBACK.POD).

The red sandstone arches of the start and the checkpoints (with their weathered plank signs and the start's steel lamp
beam), the scattered boulders, the cholla cactus and the oil pumpjack, plus scalar materials for the agave, the
barbed wire fence and terrain rules for the outback's red sand, dirt and rock. The shared rail cars and the cow are
in stock-track-shared-pbr.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the rectangles were measured by eye on the stock textures, in their own pixels, origin at the top
left. The painted numbers and arrows on the signs keep their boards nearly flat.

    python3 assets/materials/aussie-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "AUSSIE"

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


def sandstone(s, box, seed, amp=0.3):
    """Wind-worn red sandstone: soft lumps, bedding planes swept by the wind, fine sand pitting."""
    m = s.rect(*box)
    n = s.noise(7, 4, seed)
    wob = (s.noise(3, 2, seed + 1) - 0.5) * 12.0
    beds = np.abs(np.sin((s.yy + wob) * np.pi / 13.0)) ** 0.5
    pits = s.noise(64, 2, seed + 2)
    s.paint(m, rough=0.88 + (n - 0.5) * 0.06, metal=0.0, cc=0.0, ao=1.0,
            height=amp * (n - 0.5) + 0.1 * beds + 0.05 * (pits - 0.5))


def boards(s, box, n, vertical, seed, flat=None):
    """Weathered planks with gaps, grain along each board and worn edges; `flat` (0..1) calms the painted middle."""
    x0, y0, x1, y1 = box
    m = s.rect(*box)
    across = s.xx if vertical else s.yy
    w = ((x1 - x0) if vertical else (y1 - y0)) / n
    f = (across - (x0 if vertical else y0)) % w
    gap = pg.smoothstep(1.0, 0.25, np.minimum(f, w - f))
    if flat is not None:
        gap = gap * (1.0 - flat)
    if vertical:
        streak = pg.fbm(s.size, s.h, 40, 3, 3, seed)
    else:
        streak = pg.fbm(s.size, s.h, 3, 40, 3, seed)
    h = (1.0 - gap) * (0.22 + 0.16 * (streak - 0.5)) * plate(s, *box, 2.0) + grain(s, 10, 0.06, seed + 1)
    if flat is not None:
        h = h * (1.0 - 0.8 * flat) + 0.18 * flat
    s.paint(m, rough=0.82 + (streak - 0.5) * 0.12, metal=0.0, cc=0.0, ao=1.0 - 0.4 * gap, height=h)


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
# Arches and signs. Each sign: (box, number of boards, boards run vertically, centre and radii of its painted mark).


def arch_sheet(stem, rock_box, signs, seed, size=256):
    s = pg.Surface(size, 256, rough=0.85)
    sandstone(s, rock_box, seed)
    for i, (box, n, vertical, mark) in enumerate(signs):
        cx, cy, rx, ry = mark
        boards(s, box, n, vertical, seed + 10 + i, flat=s.ellipse(cx, cy, rx, ry, 0.35))
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, stem, strength=2.4)


def otstrt(size=256):
    s = pg.Surface(size, 256, rough=0.85)
    sandstone(s, (0, 0, 256, 112), 41)
    # The lamp beam: a painted steel channel, twisted cables at each end, a hexagonal plank plaque in the middle.
    beam = s.rect(0, 113, 209, 169)
    s.paint(beam, rough=0.48, metal=0.6, cc=0.06, ao=1.0, height=0.15 * plate(s, 0, 113, 209, 169, 1.5) + grain(s, 24, 0.03, 42))
    for y in (116.0, 165.5):
        mk, prof = rod(s, 0, y, 209, y, 3.0)
        lift(s, mk * beam, 0.3 * prof + 0.15)
    for xa, xb in ((0, 60), (156, 209)):
        cable = s.rect(xa, 141, xb, 151)
        twist = 0.5 + 0.5 * np.sin((s.xx * 1.4 + s.yy * 1.1))
        s.paint(cable, rough=0.4, metal=0.82, cc=0.0, height=0.25 + 0.15 * twist * pg.cylinder((s.yy - 146.0) / 5.0))
    hexagon = pg.box_blur(s.poly([(60, 141), (74, 119), (138, 119), (151, 141), (138, 165), (74, 165)]), 1)
    keep = {k: getattr(s, k).copy() for k in ("height", "ao", "rough", "metal", "cc")}
    boards(s, (60, 119, 152, 166), 3, False, 43)
    for k, v in keep.items():  # the plaque only inside its hexagon, raised off the beam
        setattr(s, k, v * (1.0 - hexagon) + getattr(s, k) * hexagon)
    s.height += 0.15 * hexagon
    strip = s.rect(0, 169, 64, 177)
    s.paint(strip, rough=0.42, metal=0.8, cc=0.0, height=0.15 * pg.cylinder((s.yy - 173.0) / 4.0))
    # Lamp lenses (the game lights the start lamps; no glow here).
    for x0, y0 in ((212, 117), (0, 178)):
        mk = s.rect(x0, y0, x0 + 15, y0 + 15)
        s.paint(mk, rough=0.08, metal=0.0, cc=0.95, ao=1.0, height=0.1 + 0.2 * pg.cylinder(np.hypot(s.xx - x0 - 7.5, s.yy - y0 - 7.5) / 9.0))
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "OTSTRT", strength=2.4)


def boulder(size=128):
    """Shared by ROCK1 to ROCK4 (one tiling sandstone texture)."""
    s = pg.Surface(size, 64, rough=0.86)
    n = pg.fbm(size, size, 4, 4, 4, 51)
    f = pg.fbm(size, size, 12, 12, 2, 52)
    wob = (pg.fbm(size, size, 2, 2, 2, 53) - 0.5) * 8.0
    beds = np.abs(np.sin((s.yy + wob) * 2 * np.pi / 16.0)) ** 0.6
    s.paint(np.ones_like(s.xx), rough=0.85 + (n - 0.5) * 0.08, height=0.4 * (n - 0.5) + 0.12 * beds + 0.08 * (f - 0.5))
    cavity(s, 2.0, 1.4, wrap=True)
    return s.save(MAPS, "ROCK", strength=2.4, wrap=True)


def cactus(size=256):
    """Cholla: knobbly jointed stems; the card's own silhouette gives the shape, the map the knobs and spine sheen."""
    s = pg.Surface(size, 256, rough=0.62)
    knobs = pg.fbm(size, size, 26, 26, 2, 61)
    lumps = pg.fbm(size, size, 7, 7, 3, 62)
    s.paint(np.ones_like(s.xx), rough=0.58 + (knobs - 0.5) * 0.3, metal=0.0, cc=0.08,
            height=0.3 * (knobs - 0.5) + 0.2 * (lumps - 0.5))
    trunk = s.rect(70, 170, 190, 256, 10.0)  # older woody base
    s.paint(trunk, rough=0.86, cc=0.0, height=s.height + 0.1 * pg.fbm(size, size, 40, 3, 2, 63))
    cavity(s, 3.0, 1.4)
    return s.save(MAPS, "02CACTUS", strength=2.2)


def pumpjack(size=128):
    s = pg.Surface(size, 64, rough=0.5, metal=0.4, cc=0.15)
    PAINT = dict(rough=0.48, metal=0.35, cc=0.18, ao=1.0)
    for box in ((0, 0, 34, 27), (34, 0, 43, 27), (44, 0, 63, 20), (0, 29, 35, 55), (36, 29, 63, 64), (0, 55, 26, 64)):
        m = s.rect(*box)
        s.paint(m, **PAINT)
        s.paint(m, height=0.15 * plate(s, *box, 1.0) + grain(s, 10, 0.04, 70 + box[0] + box[1]))
    # Walking beam: a flange and web running along the top block.
    s.height -= s.rect(0, 0, 34, 27) * 0.18 * pg.smoothstep(1.0, 0.0, np.abs(s.yy - 9.5) - 1.5)
    # Weathered counterweight and crank: rougher, a touch of rust.
    for box in ((0, 29, 35, 55), (36, 29, 63, 64)):
        m = s.rect(*box)
        n = s.noise(8, 3, 71 + box[0])
        s.paint(m, rough=0.62 + n * 0.2, metal=0.3)
    cavity(s, 1.5, 1.4)
    return s.save(MAPS, "PJ0", strength=2.2)


# ---------------------------------------------------------------------------------------------------------------------


def manifest():
    arch = dict(roughness=0.88, metallic=0.0, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.42, wetDarken=0.3)
    rules = [
        rule("Checkpoint arch 1: red sandstone, weathered plank number and arrow signs", "OTCHK1", "rock", "OTCHK1", **arch),
        rule("Checkpoint arch 2: red sandstone, weathered plank signs", "OTCHK2", "rock", "OTCHK", **arch),
        rule("Checkpoint arch 3: red sandstone, weathered plank signs", "OTCHK3", "rock", "OTCHK", **arch),
        rule("Checkpoint arch 4: red sandstone, weathered plank signs", "OTCHK4", "rock", "OTCHK", **arch),
        rule("Checkpoint arch 5: red sandstone, weathered plank signs", "OTCHK5", "rock", "OTCHK5", **arch),
        rule("Start arch: red sandstone, steel lamp beam with cables, plank plaque, lamp lenses (lit by the game)", "OTSTRT",
             "rock", "OTSTRT", emissiveStrength=0.0, **arch),
    ]
    for i in range(1, 5):
        rules.append(rule(f"Boulder {i}: wind-worn sandstone", f"ROCK{i}", "rock", "ROCK", roughness=0.86, metallic=0.0,
                          normalStrength=1.1, aoStrength=0.85, wetRoughness=0.4, wetDarken=0.3))
    rules += [
        rule("Cholla cactus: knobbly stems with a waxy sheen, woody base", "02CACTUS", "foliage", "02CACTUS",
             roughness=0.62, metallic=0.0, normalStrength=0.9, aoStrength=0.6, wetRoughness=0.5, wetDarken=0.12),
        rule("Oil pumpjack: painted steel walking beam, crank and counterweight", "PJ0", "painted-metal", "PJ0",
             roughness=0.5, metallic=0.35, clearcoat=0.18, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.35, wetDarken=0.08),
        rule("Agave: thick waxy leaves", "O2ALOE", "foliage", roughness=0.5, metallic=0.0, clearcoat=0.15,
             normalStrength=0.5, aoStrength=0.55, wetRoughness=0.6, wetDarken=0.1),
        rule("Barbed wire fence: weathered timber post, galvanized wire", "BOBWIR2", "wood", roughness=0.85, metallic=0.0,
             normalStrength=0.8, aoStrength=0.6, wetRoughness=0.45, wetDarken=0.3,
             regions=[{"rect": [0.31, 0.0, 1.0, 1.0], "preset": "brushed-metal", "roughness": 0.42, "metallic": 0.82, "clearcoat": 0.0}]),
        terrain("sand", "sand", roughness=0.93, normalStrength=0.75, wetRoughness=0.36, wetDarken=0.32),
        terrain("dirt", "dirt", roughness=0.92, normalStrength=0.95, wetRoughness=0.36, wetDarken=0.34),
        terrain("rock", "rock", roughness=0.87, normalStrength=1.2, wetRoughness=0.38, wetDarken=0.28),
        terrain("default", "sand", roughness=0.92, normalStrength=0.8, wetRoughness=0.36, wetDarken=0.32),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Outback Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the stock track The Outback: wind-worn red sandstone "
        "arches with weathered plank signs, the start arch's steel lamp beam, sandstone boulders, the cholla cactus, the "
        "pumpjack, the agave and the barbed wire fence, plus red sand, dirt and rock terrain. Maps are generated by "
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
    arch_sheet("OTCHK1", (0, 0, 256, 112), [((0, 114, 123, 199), 4, False, (60, 156, 26, 38)),
                                             ((128, 114, 209, 237), 4, True, (165, 172, 34, 48))], 11)
    arch_sheet("OTCHK", (0, 0, 246, 108), [((4, 111, 82, 228), 4, True, (42, 172, 34, 30)),
                                            ((85, 111, 166, 228), 4, True, (125, 168, 32, 50)),
                                            ((168, 111, 249, 228), 4, True, (210, 168, 34, 46))], 21)
    arch_sheet("OTCHK5", (0, 0, 191, 83), [((193, 2, 254, 91), 3, True, (223, 47, 24, 18)),
                                            ((0, 86, 178, 208), 5, False, (85, 145, 40, 50)),
                                            ((180, 93, 251, 186), 3, True, (215, 140, 28, 34))], 31)
    otstrt()
    boulder()
    cactus()
    pumpjack()
    manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
