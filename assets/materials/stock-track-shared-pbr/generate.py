#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track models that several tracks share.

The start gantry (truss towers, footing and lamp housings), the rail cars (boxcars, covered hopper, lumber flatcar
and locomotive), the construction machines (backhoe and loader parts sheets), the arena interior (roof truss, walls,
ceiling dome, stands), chevron signs, traffic cones, the portable toilet, hay bales and the striped barricade.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the rectangles below were measured by eye on the stock textures, in their own pixels, origin at the
top left. Printed faces (sign faces, decals, the crowd) stay flat so the stock art shows through.

    python3 assets/materials/stock-track-shared-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")

# ---------------------------------------------------------------------------------------------------------------------
# Helpers (stock pixels throughout)


def seg_dist(s, x0, y0, x1, y1):
    dx, dy = x1 - x0, y1 - y0
    t = np.clip(((s.xx - x0) * dx + (s.yy - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0.0, 1.0)
    return np.hypot(s.xx - (x0 + t * dx), s.yy - (y0 + t * dy))


def rod(s, x0, y0, x1, y1, width):
    """A round bar between two points: (mask, unit cylinder profile)."""
    d = seg_dist(s, x0, y0, x1, y1)
    r = width * 0.5
    return pg.smoothstep(r + 0.5, r - 0.4, d), pg.cylinder(d / r)


def plate(s, x0, y0, x1, y1, bevel=1.5):
    """0 outside the rectangle rising to 1 a `bevel` inside its edges (a raised plate with a rounded edge)."""
    d = np.minimum(np.minimum(s.xx - x0, x1 - s.xx), np.minimum(s.yy - y0, y1 - s.yy))
    return pg.smoothstep(0.0, bevel, d)


def dome(s, cx, cy, r):
    return pg.cylinder(np.hypot(s.xx - cx, s.yy - cy) / r)


def lift(s, mask, h):
    """Raises the height to `h` where `mask` is set, never lowering what is already higher."""
    s.height = np.maximum(s.height, h * mask + s.height * (1.0 - mask))


def cavity(s, radius=2.0, amount=1.6, floor=0.4, wrap=False):
    """Darkens AO where the surface sits below its surroundings (seams, slots, corners), `radius` in stock pixels."""
    r = max(1, int(round(radius * s.size / s.ref)))
    blur = pg.box_blur(s.height, r, wrap)
    s.ao *= np.clip(1.0 - np.maximum(blur - s.height, 0.0) * amount, floor, 1.0)


def grain(s, cells, amp, seed, octaves=3):
    """Low-amplitude smooth surface undulation (cheap to compress: no per-pixel noise)."""
    return (s.noise(cells, octaves, seed) - 0.5) * amp


STEEL_PAINT = dict(rough=0.46, metal=0.62, cc=0.05)
GALV = dict(rough=0.42, metal=0.76, cc=0.04)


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


# ---------------------------------------------------------------------------------------------------------------------
# Start gantry: steel truss panels, ribbed cap sheet, concrete footing, red and green lamp lenses (no emissive: the
# game lights the start lamps itself).


def stlite(size=512):
    s = pg.Surface(size, 256, rough=0.75, metal=0.0, ao=0.55)
    # Ribbed cap sheet with a folded border and corner bolts.
    cap = s.rect(0, 0, 87, 31)
    s.paint(cap, ao=1.0, **GALV)
    ribs = pg.corrugation(s.yy - 4.0, 2.75)
    s.paint(cap, height=0.18 * plate(s, 0, 0, 87, 31, 1.2) + 0.16 * plate(s, 4, 4, 83, 27, 0.8) * ribs)
    for bx, by in ((3, 3), (84, 3), (3, 28), (84, 28)):
        m = s.ellipse(bx, by, 1.4, 1.4, 0.3)
        lift(s, m, 0.36 + 0.12 * dome(s, bx, by, 1.4))
    # Truss panels: (outer box, back bars as ('v', xs) or ('h', ys)).
    panels = [
        ((0, 35, 83, 118), [("v", 23.0), ("v", 42.5), ("v", 60.0)]),
        ((90, 0, 173, 83), [("h", 22.5), ("h", 40.0), ("h", 57.5), ("v", 110.5)]),
        ((86, 86, 169, 169), [("h", 107.5), ("h", 126.0), ("h", 144.0), ("vl", 110.0), ("vl", 127.5), ("vl", 146.0)]),
        ((0, 121, 83, 204), [("h", 145.0), ("h", 162.0), ("h", 179.0)]),
    ]
    for (x0, y0, x1, y1), bars in panels:
        wx0, wy0, wx1, wy1 = x0 + 8, y0 + 8, x1 - 8, y1 - 8
        window = s.rect(wx0, wy0, wx1, wy1)
        # Back bars (the far face of the tower seen through the window): thin, lower, shaded.
        for kind, c in bars:
            if kind == "v":
                m, prof = rod(s, c, wy0, c, wy1, 5.0)
            elif kind == "vl":  # only below the middle bar
                m, prof = rod(s, c, (wy0 + wy1) / 2, c, wy1, 5.0)
            else:
                m, prof = rod(s, wx0, c, wx1, c, 5.0)
            m = m * window
            s.paint(m, ao=0.62, **STEEL_PAINT)
            lift(s, m, 0.05 + 0.12 * prof)
        # Angle-iron frame: an outer flange and a raised inner leg.
        frame = s.rect(x0, y0, x1, y1) * (1.0 - window)
        s.paint(frame, ao=1.0, **STEEL_PAINT)
        fh = 0.22 * plate(s, x0, y0, x1, y1, 1.2) + 0.16 * plate(s, x0 + 3, y0 + 3, x1 - 3, y1 - 3, 0.8)
        fh *= 1.0 - plate(s, wx0, wy0, wx1, wy1, 0.6)
        lift(s, frame, fh)
        for bx, by in ((x0 + 4.5, y0 + 4.5), (x1 - 4.5, y0 + 4.5), (x0 + 4.5, y1 - 4.5), (x1 - 4.5, y1 - 4.5)):
            m = s.ellipse(bx, by, 1.3, 1.3, 0.3)
            lift(s, m, 0.4 + 0.1 * dome(s, bx, by, 1.3))
        # X braces, one crossing over the other.
        for (ax, ay, bx, by), top in (((wx0 + 1, wy0 + 1, wx1 - 1, wy1 - 1), 0.44), ((wx1 - 1, wy0 + 1, wx0 + 1, wy1 - 1), 0.36)):
            m, prof = rod(s, ax, ay, bx, by, 4.6)
            s.paint(m, ao=1.0, **STEEL_PAINT)
            lift(s, m, top - 0.18 + 0.18 * prof)
    # Concrete footing.
    foot = s.rect(86, 172, 169, 255)
    s.paint(foot, rough=0.86, metal=0.0, cc=0.0, ao=1.0)
    s.paint(foot, height=0.14 * plate(s, 86, 172, 169, 255, 2.0) + grain(s, 24, 0.10, 11) + grain(s, 64, 0.04, 12))
    # Lamp lenses (red and green) in their housings; small housing tabs at the top.
    for x0, y0 in ((0, 207), (172, 86)):
        m = s.rect(x0, y0, x0 + 12, y0 + 12)
        s.paint(m, rough=0.08, metal=0.0, cc=0.95, ao=1.0)
        s.paint(m, height=0.1 + 0.22 * dome(s, x0 + 6, y0 + 6, 7.5))
    for x0 in (176, 227):
        m = s.rect(x0, 0, x0 + 8, 10)
        s.paint(m, ao=1.0, rough=0.35, metal=0.1, cc=0.6)
        s.paint(m, height=0.2 * plate(s, x0, 0, x0 + 8, 10, 1.2))
    # Steel wear: roughness breakup and a faint undulation.
    steel = (s.metal > 0.5).astype(np.float32)
    s.rough += steel * (s.noise(20, 3, 13) - 0.5) * 0.14
    s.height += steel * grain(s, 40, 0.03, 14)
    cavity(s, 2.5, 1.8)
    return s.save(MAPS, "STLITE", strength=2.6)


# ---------------------------------------------------------------------------------------------------------------------
# Rail cars


def rust_steel(s, mask, seed, base=0.62):
    n = s.noise(14, 3, seed)
    s.paint(mask, rough=base + (n - 0.5) * 0.22, metal=0.32 + (0.5 - n) * 0.16, cc=0.03, ao=1.0)


def hat_ribs(s, mask, xs, y0, y1, width=3.0, h=0.32):
    for x in xs:
        m, prof = rod(s, x, y0, x, y1, width)
        m = m * mask
        lift(s, m, h * (0.55 + 0.45 * prof))


def car_side(s, y0, y1, under_y0, ribs, doors, seed):
    side = s.rect(0, y0, 256, y1)
    rust_steel(s, side, seed)
    s.paint(side, height=grain(s, 30, 0.05, seed + 1))
    hat_ribs(s, side * s.rect(0, y0, 256, under_y0), ribs, y0 + 1, under_y0 - 1)
    for dx0, dx1 in doors:
        d = s.rect(dx0, y0 + 1, dx1, under_y0 - 1)
        s.paint(d, height=0.08 + 0.14 * pg.corrugation(s.yy, 5.3) * plate(s, dx0, y0 + 1, dx1, under_y0 - 1, 1.5))
        for x in (dx0, dx1):
            m, prof = rod(s, x, y0 + 1, x, under_y0 - 1, 2.6)
            lift(s, m * side, 0.38 + 0.08 * prof)
    under = s.rect(0, under_y0, 256, y1)
    s.paint(under, rough=0.86, metal=0.22, cc=0.0, ao=0.62, height=-0.1 + grain(s, 48, 0.16, seed + 2))


def car_end(s, x0, y0, x1, y1, corr_y1, corr_period, seed):
    end = s.rect(x0, y0, x1, y1)
    rust_steel(s, end, seed)
    up = s.rect(x0, y0, x1, corr_y1)
    s.paint(up, height=0.32 * (0.5 - 0.5 * np.cos((s.yy - y0) * 2 * np.pi / corr_period)) * plate(s, x0, y0, x1, corr_y1, 2.0))
    low = s.rect(x0, corr_y1, x1, y1)
    s.paint(low, height=0.05 + grain(s, 24, 0.06, seed + 3))
    for x in (x0 + 8, x1 - 8):
        m, prof = rod(s, x, corr_y1, x, y1 - 3, 3.0)
        lift(s, m * low, 0.3 + 0.1 * prof)
    for y in np.arange(corr_y1 + 10, y1 - 4, 13.0):
        m, prof = rod(s, x0 + 8, y, x1 - 8, y, 2.4)
        s.paint(m * low, ao=0.9)
        lift(s, m * low, 0.22 + 0.1 * prof)


def car_roof(s, x0, y0, x1, y1, seams, seed):
    roof = s.rect(x0, y0, x1, y1)
    rust_steel(s, roof, seed, base=0.66)
    s.paint(roof, height=grain(s, 20, 0.06, seed + 4))
    for y in seams:
        m, prof = rod(s, x0, y, x1, y, 2.6)
        lift(s, m * roof, 0.25 * prof)


def car_truck(s, x0, y0, x1, y1, seed):
    t = s.rect(x0, y0, x1, y1)
    s.paint(t, rough=0.72, metal=0.48, cc=0.0, ao=0.6, height=grain(s, 40, 0.2, seed))


def tp8bx1(size=256):
    s = pg.Surface(size, 256, rough=0.7, metal=0.2)
    car_side(s, 0, 60, 50, list(np.arange(3.5, 86, 13.0)) + list(np.arange(168.5, 256, 13.0)), [(86, 125), (127, 165)], 21)
    car_end(s, 0, 62, 130, 200, 134, 16.0, 22)
    car_roof(s, 0, 202, 54, 255, (222.0, 238.0), 23)
    car_truck(s, 56, 202, 95, 216, 24)
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "TP8BX1", strength=2.4)


def tp8bx2(size=256):
    s = pg.Surface(size, 256, rough=0.7, metal=0.2)
    car_side(s, 0, 62, 50, list(np.arange(4.0, 100, 13.0)) + list(np.arange(152.5, 256, 13.0)), [(100, 148)], 31)
    car_end(s, 0, 64, 117, 187, 128, 12.0, 32)
    car_roof(s, 0, 189, 48, 236, (205.0, 221.0), 33)
    car_truck(s, 0, 238, 34, 251, 34)
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "TP8BX2", strength=2.4)


def tp8fc1(size=256):
    s = pg.Surface(size, 256, rough=0.7, metal=0.2)
    side = s.rect(0, 0, 256, 33)
    rust_steel(s, side, 41)
    s.paint(side, height=grain(s, 30, 0.05, 42))
    hat_ribs(s, side * s.rect(0, 4, 256, 33), list(np.arange(10.0, 256, 12.9)), 4, 32)
    s.paint(s.rect(0, 0, 256, 4), rough=0.7, ao=0.75)
    end = s.rect(0, 35, 103, 103)
    rust_steel(s, end, 43)
    s.paint(end, height=grain(s, 24, 0.06, 44))
    hat_ribs(s, end, (20.0, 51.0, 82.0), 37, 101, 3.4, 0.34)
    for y in (46.0, 84.0):
        m, prof = rod(s, 2, y, 101, y, 2.6)
        lift(s, m * end, 0.24 + 0.08 * prof)
    # Hand brake wheel: a ring with spokes on a hub.
    r = np.hypot(s.xx - 30.0, s.yy - 65.0)
    ring = pg.smoothstep(1.6, 0.4, np.abs(r - 10.5))
    ang = np.arctan2(s.yy - 65.0, s.xx - 30.0)
    spokes = pg.smoothstep(0.75, 0.5, np.abs(np.cos(ang * 3.0))) * (r < 10.5)
    wheel = np.maximum(ring, spokes * pg.smoothstep(1.2, 0.3, np.abs(np.sin(ang * 3.0)) * r))
    lift(s, wheel * end, 0.42)
    lift(s, s.ellipse(30, 65, 2.5, 2.5, 0.3), 0.5)
    car_roof(s, 0, 105, 50, 155, (118.0, 132.0, 146.0), 45)
    car_truck(s, 0, 158, 36, 170, 46)
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "TP8FC1", strength=2.4)


def wood_boards(s, x0, y0, x1, y1, n, seed, painted=False):
    m = s.rect(x0, y0, x1, y1)
    h = (y1 - y0) / n
    f = (s.yy - y0) % h
    gap = pg.smoothstep(0.9, 0.2, np.minimum(f, h - f))
    streak = pg.fbm(s.size, s.h, 3, 48, 2, seed)  # grain runs along the boards
    s.paint(m, rough=(0.62 if painted else 0.84) + (streak - 0.5) * 0.12, metal=0.0, cc=0.0, ao=1.0 - 0.45 * gap)
    s.paint(m, height=(1.0 - gap) * (0.18 + (streak - 0.5) * 0.12) * plate(s, x0, y0, x1, y1, 1.0))


def tp8tnk(size=256):
    s = pg.Surface(size, 256, rough=0.8, metal=0.0)
    wood_boards(s, 0, 0, 256, 64, 6, 51)
    sill = s.rect(0, 66, 192, 81)
    s.paint(sill, rough=0.56, metal=0.3, cc=0.08, ao=1.0, height=0.12 * plate(s, 0, 66, 192, 81, 1.2))
    m, prof = rod(s, 0, 68, 192, 68, 2.4)
    lift(s, m * sill, 0.2 + 0.08 * prof)
    car_truck(s, 192, 66, 253, 81, 52)
    for (x0, y0, x1, y1), n, painted in (((0, 83, 98, 111), 2, False), ((100, 83, 198, 111), 2, True),
                                          ((0, 112, 98, 125), 1, False), ((0, 125, 98, 141), 1, True)):
        wood_boards(s, x0, y0, x1, y1, n, 53 + x0 + y0, painted)
    cavity(s, 2.0, 1.4)
    return s.save(MAPS, "TP8TNK", strength=2.4)


def tp8trn(size=256):
    s = pg.Surface(size, 256, rough=0.7, metal=0.1)
    PAINT = dict(rough=0.4, metal=0.12, cc=0.32, ao=1.0)
    GRIME = dict(rough=0.76, metal=0.42, cc=0.0, ao=0.66)
    for box in ((0, 0, 256, 52), (0, 80, 101, 186), (118, 80, 173, 183), (175, 80, 256, 183), (118, 183, 177, 238),
                (178, 183, 236, 239), (0, 212, 118, 239)):
        m = s.rect(*box)
        s.paint(m, **PAINT)
        s.paint(m, height=0.1 * plate(s, *box, 1.2) + grain(s, 26, 0.05, 61 + box[0] + box[1]))
    s.rough += (s.noise(16, 3, 62) - 0.5) * 0.12
    # Long hood: door seams and the walkway hand rail.
    hood = s.rect(18, 14, 170, 52)
    for x in np.arange(24.0, 166.0, 12.6):
        s.height -= hood * 0.08 * pg.seam(np.abs(s.xx - x), 0.6)
    m, prof = rod(s, 14, 34.5, 168, 34.5, 1.6)
    lift(s, m, 0.32 + 0.06 * prof)
    # Running gear and fuel tank along the bottom of the side, the plow and couplers at the bottom of the nose.
    for box in ((0, 52, 256, 79), (0, 186, 101, 211)):
        m = s.rect(*box)
        s.paint(m, **GRIME)
        s.paint(m, height=grain(s, 44, 0.22, 63 + box[1]))
    # Radiator grille on the dark rear panel.
    g = s.rect(221, 195, 235, 207)
    s.paint(g, rough=0.6, metal=0.4, cc=0.0, height=0.12 * pg.louvers(s.yy, 2.4))
    cavity(s, 2.0, 1.4)
    return s.save(MAPS, "TP8TRN", strength=2.2)


# ---------------------------------------------------------------------------------------------------------------------
# Construction machines: both sheets are 4 x 4 grids of the same 64 px part tiles in different orders.

BACKHOE_TILES = [
    ["panel", "decal", "grille", "wheel"],
    ["cab", "panel", "box", "panel"],
    ["decal", "gloss", "diamond", "panel"],
    ["bucket", "dark", "none", "panel"],
]
LOADER_TILES = [
    ["wheel", "cab", "decal", "decal"],
    ["gloss", "panel", "bucket", "box"],
    ["panel", "dark", "diamond", "panel"],
    ["panel", "grille", "panel", "none"],
]
YELLOW = dict(rough=0.46, metal=0.18, cc=0.28)


def machine_tile(s, kind, tx, ty, seed):
    x0, y0, x1, y1 = tx, ty, tx + 64, ty + 64
    m = s.rect(x0, y0, x1, y1)
    lx, ly = s.xx - x0, s.yy - y0
    if kind == "none":
        return
    if kind in ("panel", "decal", "gloss", "box", "grille"):
        dirt = s.noise(10, 3, seed)
        s.paint(m, ao=1.0, rough=YELLOW["rough"] + (dirt - 0.5) * 0.24 - (0.08 if kind == "gloss" else 0.0),
                metal=YELLOW["metal"], cc=YELLOW["cc"] * (1.0 - dirt * 0.5))
        if kind != "decal":
            s.paint(m, height=grain(s, 18, 0.06, seed + 1))
    if kind == "box":
        s.paint(m, height=0.3 * plate(s, x0 + 4, y0 + 4, x1 - 4, y1 - 4, 4.0))
    if kind == "grille":
        slots = np.zeros_like(s.xx)
        for sy in (9.5, 20.5, 31.5, 42.5, 53.5):
            slots = np.maximum(slots, pg.smoothstep(3.2, 2.0, np.abs(ly - sy)) * pg.smoothstep(7.0, 9.0, lx) * pg.smoothstep(57.0, 55.0, lx))
        s.paint(m * slots, height=-0.45, ao=0.3, rough=0.92, metal=0.0, cc=0.0)
    if kind == "wheel":
        r = np.hypot(lx - 32.0, ly - 32.0)
        ang = np.arctan2(ly - 32.0, lx - 32.0)
        tire = pg.smoothstep(19.0, 20.5, r)
        lugs = pg.smoothstep(0.2, 0.5, np.cos(ang * 18.0)) * pg.smoothstep(23.0, 25.0, r)
        s.paint(m * tire, rough=0.9, metal=0.0, cc=0.0, ao=1.0, height=0.1 + 0.3 * lugs)
        rim = (1.0 - tire) * m
        s.paint(rim, rough=0.42, metal=0.35, cc=0.25, ao=1.0, height=0.1 + 0.18 * pg.smoothstep(18.0, 15.0, r))
        s.paint(m * pg.smoothstep(10.0, 8.5, r), height=0.05, ao=0.55, rough=0.6)
        lift(s, m * pg.smoothstep(4.5, 3.5, r), 0.38)
    if kind == "cab":
        s.paint(m, rough=0.12, metal=0.05, cc=0.7, ao=0.85, height=0.0)
    if kind == "bucket":
        n = s.noise(12, 3, seed + 2)
        s.paint(m, rough=0.66 + n * 0.24, metal=0.6 - n * 0.4, cc=0.0, ao=1.0, height=grain(s, 22, 0.2, seed + 3))
    if kind == "dark":
        s.paint(m, rough=0.86, metal=0.2, cc=0.0, ao=0.72, height=grain(s, 22, 0.12, seed + 4))
    if kind == "diamond":
        u = (lx + ly) / 7.0
        v = (lx - ly) / 7.0
        cu, cv = np.abs((u % 1.0) - 0.5), np.abs((v % 1.0) - 0.5)
        par = (np.floor(u) + np.floor(v)) % 2
        lug = np.where(par > 0, pg.smoothstep(0.32, 0.18, cu) * pg.smoothstep(0.45, 0.3, cv),
                       pg.smoothstep(0.45, 0.3, cu) * pg.smoothstep(0.32, 0.18, cv))
        n = s.noise(10, 2, seed + 5)
        s.paint(m, rough=0.5 + n * 0.16, metal=0.42, cc=0.08, ao=1.0, height=0.28 * lug)


def machine(stem, grid, size=256, seed=70):
    s = pg.Surface(size, 256, rough=0.8, metal=0.0)
    for r, row in enumerate(grid):
        for c, kind in enumerate(row):
            machine_tile(s, kind, c * 64, r * 64, seed + r * 7 + c)
    # Each tile is a separate face: a fine dark border between them.
    f = np.minimum(np.abs(((s.xx + 32) % 64) - 32), np.abs(((s.yy + 32) % 64) - 32))
    s.ao *= 1.0 - 0.3 * pg.smoothstep(1.2, 0.0, f)
    cavity(s, 2.0, 1.4)
    return s.save(MAPS, stem, strength=2.4)


# ---------------------------------------------------------------------------------------------------------------------
# Arena interior


def arenahi1(size=256):
    s = pg.Surface(size, 256, rough=0.94, metal=0.0, ao=0.45)
    TRUSS = dict(rough=0.5, metal=0.64, cc=0.04, ao=1.0)
    lat = s.rect(0, 0, 256, 145)
    pitch = 31.25
    for ya, yb in ((3.0, 72.0), (72.0, 141.0)):
        for k in range(-1, 10):
            xk = 3.0 + pitch * k
            for xa, xb in ((xk, xk + pitch), (xk, xk - pitch)):
                m, prof = rod(s, xa, yb, xb, ya, 3.4)
                m *= lat
                s.paint(m, **TRUSS)
                lift(s, m, 0.12 + 0.2 * prof)
    for y in (3.0, 72.0, 141.0):
        m, prof = rod(s, -2, y, 258, y, 5.2)
        m *= lat
        s.paint(m, **TRUSS)
        lift(s, m, 0.3 + 0.18 * prof)
        for k in range(10):
            g = s.ellipse(3.0 + pitch * k, y, 4.2, 4.2, 0.3) * lat
            s.paint(g, **TRUSS)
            lift(s, g, 0.5)
    for x in (2.5, 253.5):
        m, prof = rod(s, x, 0, x, 145, 4.4)
        m *= lat
        s.paint(m, **TRUSS)
        lift(s, m, 0.3 + 0.15 * prof)
    # Hanging arena lamp: a round lens, lit at night.
    r = np.hypot(s.xx - 48.5, s.yy - 200.5)
    lens = pg.smoothstep(47.0, 44.0, r)
    s.paint(lens, rough=0.1, metal=0.0, cc=0.9, ao=1.0, height=0.25 * pg.cylinder(r / 47.0))
    glow = lens * (0.35 + 0.65 * np.exp(-(r / 26.0) ** 2))
    s.paint(glow, emissive=(0.95, 0.86, 0.62))
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "ARENAHI1", strength=2.4)


def arenahi2(size=256):
    s = pg.Surface(size, 256, rough=0.9, metal=0.0)
    wall = s.rect(0, 0, 206, 140)
    n = s.noise(12, 3, 81)
    s.paint(wall, rough=0.82 + (n - 0.5) * 0.12, ao=1.0,
            height=0.08 * plate(s, 0, 0, 206, 140, 2.0) + grain(s, 10, 0.12, 82) + grain(s, 48, 0.04, 83))
    s.height -= wall * 0.16 * pg.seam(np.abs(s.yy - 67.0), 1.1)
    vent = s.rect(0, 143, 134, 256)
    s.paint(vent, rough=0.84 + (n - 0.5) * 0.1, ao=1.0, height=0.12 * plate(s, 0, 143, 134, 256, 2.0) + grain(s, 14, 0.08, 84))
    slots = np.zeros_like(s.xx)
    for x in (19.0, 43.0, 67.0, 91.0, 115.0):
        d = seg_dist(s, x, 151.0, x, 247.0)
        slots = np.maximum(slots, pg.smoothstep(3.4, 2.4, d))
    s.paint(slots * vent, height=-0.6, ao=0.22, rough=0.95)
    cavity(s, 2.5, 1.6)
    return s.save(MAPS, "ARENAHI2", strength=2.4)


def arenahi3(size=256):
    s = pg.Surface(size, 256, rough=0.5, metal=0.45, cc=0.08)
    n = s.noise(10, 3, 91)
    s.paint(s.rect(0, 0, 256, 256), rough=0.46 + (n - 0.5) * 0.16, ao=1.0,
            height=grain(s, 16, 0.08, 92) - 0.12 * pg.smoothstep(118.0, 0.0, np.hypot(s.xx - 128, s.yy - 128)))
    ribs = np.zeros_like(s.xx)
    prof = np.zeros_like(s.xx)
    for (ax, ay, bx, by) in ((6, 6, 250, 250), (250, 6, 6, 250), (128, 6, 128, 250), (6, 128, 250, 128)):
        m, p = rod(s, ax, ay, bx, by, 3.2)
        ribs, prof = np.maximum(ribs, m), np.maximum(prof, p * m)
    r = np.hypot(s.xx - 128.0, s.yy - 128.0)
    for rr in (43.0, 79.0, 111.0):
        d = np.abs(r - rr)
        m = pg.smoothstep(2.1, 1.2, d)
        ribs, prof = np.maximum(ribs, m), np.maximum(prof, pg.cylinder(d / 1.6) * m)
    ribs *= plate(s, 6, 6, 250, 250, 0.5)
    s.paint(ribs, rough=0.38, metal=0.7, cc=0.05)
    lift(s, ribs, 0.12 + 0.3 * prof)
    border = 1.0 - s.rect(7, 7, 249, 249)
    s.paint(border, rough=0.55, metal=0.55, cc=0.0, height=0.35 * plate(s, 0, 0, 256, 256, 2.5))
    cavity(s, 2.5, 1.6)
    return s.save(MAPS, "ARENAHI3", strength=2.2)


def arenahi4(size=256):
    s = pg.Surface(size, 256, rough=0.92, metal=0.0)  # the crowd itself stays flat
    for y0, y1 in ((0, 8), (123, 131)):
        m = s.rect(8, y0, 248, y1)
        s.paint(m, rough=0.84, height=0.15 * plate(s, -10, y0, 266, y1, 1.5) + grain(s, 40, 0.05, 101 + y0))
    for y in (118.5, 250.5):
        m, prof = rod(s, 0, y, 256, y, 6.0)
        s.paint(m, rough=0.3, metal=0.85, cc=0.05)
        lift(s, m, 0.4 * prof)
        m2, prof2 = rod(s, 0, y - 6.5, 256, y - 6.5, 2.4)
        s.paint(m2, rough=0.3, metal=0.85, cc=0.05)
        lift(s, m2, 0.25 * prof2)
    for x in (4.0, 251.5):
        m, prof = rod(s, x, 0, x, 256, 7.0)
        s.paint(m, rough=0.34, metal=0.8, cc=0.05)
        rings = 1.0 - 0.25 * pg.smoothstep(0.8, 0.0, np.abs(((s.yy + 8) % 16) - 8))
        lift(s, m, 0.45 * prof * rings)
    cavity(s, 2.0, 1.4)
    return s.save(MAPS, "ARENAHI4", strength=2.2)


# ---------------------------------------------------------------------------------------------------------------------
# Small props (64 px stock textures)


def chev(size=128):
    """Shared by CHEV1 and CHEV2 (the same sheet with the chevron mirrored): a sign plate and its post."""
    s = pg.Surface(size, 64, rough=0.6, metal=0.0)
    face = s.rect(0, 0, 44, 63)
    s.paint(face, rough=0.32, metal=0.0, cc=0.45, ao=1.0, height=0.22 * plate(s, 0, 0, 44, 63, 0.9))
    for by in (12.5, 49.5):
        m = s.ellipse(21.5, by, 1.7, 1.7, 0.3)
        s.paint(m, rough=0.3, metal=0.86, cc=0.0)
        lift(s, m, 0.22 + 0.25 * dome(s, 21.5, by, 1.7))
    post = s.rect(45, 0, 63, 35)
    s.paint(post, ao=1.0, **GALV)
    s.paint(post, height=0.2 * plate(s, 45, -5, 63, 40, 1.2) - 0.14 * pg.seam(np.abs(s.xx - 49.5), 0.8)
            - 0.14 * pg.seam(np.abs(s.xx - 58.5), 0.8) + grain(s, 16, 0.05, 111))
    cavity(s, 1.2, 1.4)
    return s.save(MAPS, "CHEV", strength=2.2)


def cone(size=128):
    s = pg.Surface(size, 64, rough=0.5, metal=0.0, cc=0.15)
    s.paint(s.rect(0, 0, 64, 64), height=grain(s, 8, 0.05, 121))
    for y0, y1 in ((11, 19.5), (24, 33.5)):
        m = s.rect(32, y0, 64, y1)
        s.paint(m, rough=0.3, cc=0.35, height=0.1 * plate(s, 20, y0, 76, y1, 0.8))
    base = s.rect(0, 59, 64, 64)
    s.paint(base, rough=0.86, cc=0.0, ao=0.8, height=-0.05)
    cavity(s, 1.2, 1.2)
    return s.save(MAPS, "CONE", strength=2.0, wrap=False)


def portapot(size=128):
    s = pg.Surface(size, 64, rough=0.55, metal=0.0, cc=0.1)
    s.paint(s.rect(0, 0, 64, 64), height=grain(s, 8, 0.04, 131))
    door = s.rect(0, 0, 30, 64)
    for x0 in (0.0, 27.5):
        lift(s, door * s.rect(x0, 0, x0 + 2.5, 64), 0.3)
    for x in (9.5, 14.0, 18.5, 23.0):
        m, prof = rod(s, x, 2, x, 24, 2.8)
        lift(s, m * door, 0.3 * prof)
    for ax, ay, bx, by in ((8, 33, 26, 58), (26, 33, 8, 58)):
        m, prof = rod(s, ax, ay, bx, by, 2.6)
        lift(s, m * door, 0.24 + 0.08 * prof)
    side = s.rect(32, 0, 64, 31)
    for x in (38.5, 46.5, 55.5):
        m, prof = rod(s, x, 5, x, 26, 3.6)
        lift(s, m * side, 0.32 * prof)
    low = s.rect(32, 32, 64, 64)
    for x0, x1 in ((37, 46), (49, 58)):
        s.paint(low * s.rect(x0, 36, x1, 40.5, 0.4), height=-0.3, ao=0.4, rough=0.8)
    s.paint(low * s.rect(37, 42, 59, 53), height=0.0)  # label: flat
    for x in np.arange(34.0, 64.0, 4.0):
        m, prof = rod(s, x, 55, x, 64, 2.0)
        lift(s, m * low, 0.16 * prof)
    cavity(s, 1.5, 1.4)
    return s.save(MAPS, "PORTAPOT", strength=2.2)


def c8nulsin(size=128):
    s = pg.Surface(size, 64, rough=0.6, metal=0.0)
    board = s.rect(0, 0, 64, 44)
    s.paint(board, rough=0.42, cc=0.22, ao=1.0, height=0.2 * plate(s, -4, 0, 68, 44, 1.0) + grain(s, 8, 0.04, 141))
    for bx, by in ((3.5, 7.5), (3.5, 39.5), (59.5, 7.5), (59.5, 39.5)):
        m = s.ellipse(bx, by, 1.2, 1.2, 0.3)
        s.paint(m, rough=0.35, metal=0.8, cc=0.0)
        lift(s, m, 0.24 + 0.1 * dome(s, bx, by, 1.2))
    end = s.rect(0, 46, 15, 61)
    s.paint(end, rough=0.5, cc=0.15, ao=1.0, height=0.15 * plate(s, 0, 46, 15, 61, 1.0))
    cavity(s, 1.2, 1.2)
    return s.save(MAPS, "C8NULSIN", strength=2.0)


def c8nuhay(size=128):
    s = pg.Surface(size, 64, rough=0.94, metal=0.0)
    straws = pg.fbm(size, size, 4, 26, 3, 151) * 0.6 + pg.fbm(size, size, 9, 52, 2, 152) * 0.4
    s.paint(s.rect(0, 0, 64, 64), height=0.3 * straws, rough=0.9 + (straws - 0.5) * 0.08)
    for y in (20.0, 44.0):
        g = pg.seam(np.abs(s.yy - y), 1.3)
        s.height -= g * 0.3
        s.ao *= 1.0 - 0.4 * g
    cavity(s, 1.5, 1.2, wrap=True)
    return s.save(MAPS, "C8NUHAY", strength=2.2, wrap=True)


# ---------------------------------------------------------------------------------------------------------------------


def manifest():
    rules = [
        rule("Start gantry: steel truss towers, ribbed cap, concrete footing, red and green lamp lenses (no glow: the game lights the start lamps)",
             "STLITE", "painted-metal", "STLITE", roughness=0.46, metallic=0.62, clearcoat=0.05, normalStrength=1.0,
             aoStrength=0.85, wetRoughness=0.4, wetDarken=0.08, emissiveStrength=0.0),
        rule("Start lamp bar, red: lens glass in a gloss housing (lit by the game, not by this layer)", "STRTRED", "plastic",
             roughness=0.12, metallic=0.0, clearcoat=0.9, clearcoatRoughness=0.05, normalStrength=0.0, aoStrength=0.3,
             wetRoughness=0.5, wetDarken=0.0, emissiveStrength=0.0, autoSynthesize=False),
        rule("Start lamp bar, green: lens glass in a gloss housing (lit by the game, not by this layer)", "STRTGRN", "plastic",
             roughness=0.12, metallic=0.0, clearcoat=0.9, clearcoatRoughness=0.05, normalStrength=0.0, aoStrength=0.3,
             wetRoughness=0.5, wetDarken=0.0, emissiveStrength=0.0, autoSynthesize=False),
        rule("Boxcar (rust-brown): ribbed steel sides, sliding doors, corrugated end, seamed roof", "TP8BX1", "rusted-metal", "TP8BX1",
             roughness=0.64, metallic=0.32, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.42, wetDarken=0.2),
        rule("Boxcar (pale blue): ribbed steel sides, plug door, corrugated end, seamed roof", "TP8BX2", "rusted-metal", "TP8BX2",
             roughness=0.64, metallic=0.32, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.42, wetDarken=0.2),
        rule("Covered hopper: ribbed steel side and end, hand brake wheel, seamed roof", "TP8FC1", "rusted-metal", "TP8FC1",
             roughness=0.64, metallic=0.32, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.42, wetDarken=0.2),
        rule("Lumber flatcar: weathered timber load, painted steel side sill", "TP8TNK", "wood", "TP8TNK",
             roughness=0.82, metallic=0.0, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.45, wetDarken=0.3),
        rule("Locomotive: semi-gloss enamel body with hood door seams and hand rail, grimy running gear", "TP8TRN", "painted-metal", "TP8TRN",
             roughness=0.42, metallic=0.12, clearcoat=0.32, normalStrength=0.95, aoStrength=0.8, wetRoughness=0.35, wetDarken=0.08),
        rule("Backhoe parts: yellow enamel panels, louvered grille, lugged tire and rim, cab glass, tread plate, worn bucket steel",
             "BACKHOE", "painted-metal", "BACKHOE", roughness=0.46, metallic=0.18, clearcoat=0.28, normalStrength=1.0,
             aoStrength=0.8, wetRoughness=0.35, wetDarken=0.08),
        rule("Wheel loader parts: yellow enamel panels, louvered grille, lugged tire and rim, cab glass, tread plate, worn bucket steel",
             "LOADER", "painted-metal", "LOADER", roughness=0.46, metallic=0.18, clearcoat=0.28, normalStrength=1.0,
             aoStrength=0.8, wetRoughness=0.35, wetDarken=0.08),
        rule("Arena roof truss and hanging lamp (lamp lens lit at night)", "ARENAHI1", "brushed-metal", "ARENAHI1",
             roughness=0.5, metallic=0.64, normalStrength=1.0, aoStrength=0.85, emissiveStrength=1.0),
        rule("Arena concrete wall and slotted vent panel", "ARENAHI2", "concrete", "ARENAHI2",
             roughness=0.84, metallic=0.0, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.4, wetDarken=0.2),
        rule("Arena ceiling dome: steel ribs, rings and border over painted panels", "ARENAHI3", "painted-metal", "ARENAHI3",
             roughness=0.46, metallic=0.45, normalStrength=1.0, aoStrength=0.85),
        rule("Arena stands: steel hand rails and posts, concrete lips; the crowd stays flat", "ARENAHI4", "fabric", "ARENAHI4",
             roughness=0.92, metallic=0.0, normalStrength=1.0, aoStrength=0.8),
        rule("Chevron sign (left): reflective sheeting on a bolted plate, galvanized post", "CHEV1", "painted-metal", "CHEV",
             roughness=0.32, metallic=0.0, clearcoat=0.45, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.4, wetDarken=0.04),
        rule("Chevron sign (right): reflective sheeting on a bolted plate, galvanized post", "CHEV2", "painted-metal", "CHEV",
             roughness=0.32, metallic=0.0, clearcoat=0.45, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.4, wetDarken=0.04),
        rule("Traffic cone: PVC with reflective collars and a rubber base", "CONE", "plastic", "CONE",
             roughness=0.5, metallic=0.0, clearcoat=0.15, normalStrength=1.0, aoStrength=0.7, wetRoughness=0.45, wetDarken=0.04),
        rule("Portable toilet: molded polyethylene panels with ribs, X brace and vents", "PORTAPOT", "plastic", "PORTAPOT",
             roughness=0.55, metallic=0.0, clearcoat=0.1, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.45, wetDarken=0.04),
        rule("Striped barricade board with bolts", "C8NULSIN", "plastic", "C8NULSIN",
             roughness=0.42, metallic=0.0, clearcoat=0.22, normalStrength=1.0, aoStrength=0.7, wetRoughness=0.45, wetDarken=0.06),
        rule("Hay bale: packed straw with twine bands", "C8NUHAY", "fabric", "C8NUHAY",
             roughness=0.94, metallic=0.0, normalStrength=1.1, aoStrength=0.85, wetRoughness=0.7, wetDarken=0.32),
        {"name": "Cow: matte hide, smoother horn", "target": {"scope": "track-model", "texture": "COW"},
         "layer": {"preset": "fabric", "roughness": 0.88, "metallic": 0.0, "clearcoat": 0.0, "normalStrength": 0.35,
                   "aoStrength": 0.6, "wetRoughness": 0.6, "wetDarken": 0.25,
                   "regions": [{"rect": [0.0, 0.785, 0.215, 0.94], "roughness": 0.42, "metallic": 0.0, "clearcoat": 0.25}]}},
        rule("Broadleaf tree card (round crown)", "TP8TR1", "foliage", roughness=0.78, metallic=0.0, normalStrength=0.6,
             aoStrength=0.55, wetRoughness=0.5, wetDarken=0.15),
        rule("Broadleaf tree card (wide crown)", "TP8TR2", "foliage", roughness=0.78, metallic=0.0, normalStrength=0.6,
             aoStrength=0.55, wetRoughness=0.5, wetDarken=0.15),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Stock Track Shared Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the stock MTM2 track models several tracks share: the start "
        "gantry's steel truss towers, footing and lamp lenses (the game lights the start lamps itself), rail cars (ribbed and "
        "corrugated steel boxcars and hopper, lumber flatcar, enamel locomotive), backhoe and loader parts, the arena's roof "
        "truss, concrete walls, ceiling dome and stand rails, chevron signs, traffic cones, the portable toilet, the striped "
        "barricade, hay bales, the cow and the broadleaf tree cards. Maps are generated by generate.py from math and seeded "
        "noise; contains zero copyrighted game data.",
        "priority": 15,
        "rules": rules,
    }
    with open(os.path.join(HERE, "pack.json"), "w", encoding="utf-8") as f:
        json.dump(out, f, indent=2)
        f.write("\n")


def main():
    os.makedirs(MAPS, exist_ok=True)
    for f in os.listdir(MAPS):
        os.remove(os.path.join(MAPS, f))
    stlite()
    tp8bx1()
    tp8bx2()
    tp8fc1()
    tp8tnk()
    tp8trn()
    machine("BACKHOE", BACKHOE_TILES, seed=70)
    machine("LOADER", LOADER_TILES, seed=90)
    arenahi1()
    arenahi2()
    arenahi3()
    arenahi4()
    chev()
    cone()
    portapot()
    c8nulsin()
    c8nuhay()
    manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
