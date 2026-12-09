#!/usr/bin/env python3
"""Clean-room PBR maps for the stock junkyard track JUNK (office shack, wrecked pickup, school bus, drive-in screen,
snack bar, corrugated fences, wrong-way banners, oil drums, crushed cars and tyre stacks; the textures live in
JUNK.POD), and its ground: the cracked yard dirt, the rubble heaps, the road, the grass, soft dirt and the railway.

Every map is built from coordinates, procedural shapes and seeded noise (docs/PBR_MATERIALS.md). No game file is read:
the rectangles and ellipses below were measured by eye on the stock sheets, in their own pixels (256 or 64 wide). The
ground's maps were judged by eye in renders at game distance; pack.json's terrain rules name the tiles and kinds they
go on.

    python3 assets/materials/junk-pbr/generate.py
"""

import os
import sys

import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")


# ---------------------------------------------------------------------------------------------------------------------
# Material painters


def concrete(s, m, seed, rough=0.86, relief=0.07):
    broad = s.noise(8, 3, seed)
    fine = s.noise(36, 2, seed + 5)
    s.paint(m, rough=rough + 0.05 * (broad - 0.5), metal=0.0, cc=0.0, ao=0.97 - 0.06 * broad)
    s.paint(m, add_height=relief * (0.65 * broad + 0.35 * fine))


def rust(s, m, seed, metal=0.32, relief=0.2, cells=14):
    plates = s.noise(cells, 4, seed)
    fine = s.noise(cells * 3, 2, seed + 3)
    flake = pg.smoothstep(0.52, 0.66, plates)
    s.paint(m, rough=0.78 + 0.12 * fine, metal=metal - 0.14 * flake, cc=0.0, ao=0.92 - 0.10 * (1.0 - flake))
    s.paint(m, add_height=relief * (0.7 * flake + 0.3 * fine))


def old_paint(s, m, seed, rough=0.62, metal=0.24, cc=0.12, rust_amount=0.35, dents=0.1):
    """Sun-faded automotive paint on steel, with rust breaking through and soft dents."""
    broad = s.noise(6, 3, seed)
    blotch = pg.smoothstep(1.0 - rust_amount - 0.08, 1.0 - rust_amount + 0.22, s.noise(12, 4, seed + 1))
    fine = s.noise(40, 2, seed + 2)
    s.paint(m, rough=rough + 0.08 * (broad - 0.5), metal=metal, cc=cc, ao=0.96)
    s.paint(m * blotch * 0.8, rough=0.8 + 0.06 * fine, metal=0.28, cc=0.0, ao=0.93)
    s.paint(m, add_height=dents * broad + 0.12 * blotch * fine)


def steel(s, m, seed, rough=0.48, metal=0.62, relief=0.03, cc=0.05):
    n = s.noise(10, 3, seed)
    s.paint(m, rough=rough + 0.10 * (n - 0.5), metal=metal, cc=cc, ao=0.96)
    s.paint(m, add_height=relief * n)


def wood(s, m, seed, rough=0.82, along="x", grain=0.14):
    """Weathered bare wood with fibre streaks running `along` x or y."""
    cx, cy = (3, 48) if along == "x" else (48, 3)
    streak = pg.fbm(s.size, s.h, cx, cy, 3, seed)
    knots = pg.smoothstep(0.8, 0.9, s.noise(10, 2, seed + 4))
    s.paint(m, rough=rough + 0.06 * (streak - 0.5), metal=0.0, cc=0.0, ao=0.95 - 0.08 * knots)
    s.paint(m, add_height=grain * streak - 0.08 * knots)


def rubber(s, m, seed, rough=0.88):
    n = s.noise(20, 2, seed)
    s.paint(m, rough=rough + 0.04 * (n - 0.5), metal=0.0, cc=0.0, ao=0.92)
    s.paint(m, add_height=0.03 * n)


def glass(s, m, rough=0.07, cc=0.95, depth=0.18, dirty=0.0, seed=0):
    s.paint(m, height=-depth, rough=rough, metal=0.04, cc=cc, ao=0.95)
    if dirty:
        d = s.noise(10, 3, seed)
        s.paint(m, rough=rough + dirty * d, cc=cc * (1.0 - 0.5 * dirty * d))


def frame_ring(s, outer, inner, rise=0.2, rough=0.86, metal=0.0, ao=0.7):
    ring = np.clip(outer - inner, 0.0, 1.0)
    s.paint(ring, add_height=rise, rough=rough, metal=metal, ao=ao)
    return ring


def hseam(s, y, x0, x1, width=1.0, depth=0.25, ao=0.45):
    g = pg.seam(np.abs(s.yy - y), width) * s.rect(x0, y - 4, x1, y + 4)
    s.paint(g, add_height=-depth)
    s.occlude(g, ao)


def vseam(s, x, y0, y1, width=1.0, depth=0.25, ao=0.45):
    g = pg.seam(np.abs(s.xx - x), width) * s.rect(x - 4, y0, x + 4, y1)
    s.paint(g, add_height=-depth)
    s.occlude(g, ao)


def rib(s, y, x0, x1, width=1.6, rise=0.25):
    g = pg.cylinder(np.clip((s.yy - y) / width, -1, 1)) * s.rect(x0, y - width, x1, y + width)
    s.paint(g, add_height=rise)


def bolt(s, cx, cy, r, rise=0.4, rough=0.45, metal=0.8):
    d = np.hypot(s.xx - cx, s.yy - cy)
    m = pg.smoothstep(r + 0.5, r - 0.3, d)
    s.paint(m, rough=rough, metal=metal)
    s.paint(m, add_height=rise * pg.cylinder(d / r))


def cavity(s, m, depth=0.45, ao=0.35, rough=0.9):
    s.paint(m, height=-depth, ao=ao, rough=rough, metal=0.05, cc=0.0)


def lamp_lens(s, m, rough=0.12, cc=0.85):
    s.paint(m, rough=rough, metal=0.05, cc=cc, ao=0.95, add_height=0.12)


def blocks(s, m, bw, bh, seed, rotate=False, ox=0.0, oy=0.0, mortar=0.9):
    """Cinder block courses (running bond); `rotate` swaps the course direction for side panels."""
    xx, yy = (s.yy - oy, s.xx - ox) if rotate else (s.xx - ox, s.yy - oy)
    face, bid, mor = pg.bricks(xx, yy, bw, bh, mortar=mortar)
    n = s.noise(24, 2, seed)
    s.paint(m, rough=0.88 + 0.04 * (n - 0.5), metal=0.0, cc=0.0, ao=0.97)
    s.paint(m, add_height=0.22 * face + 0.05 * n)
    s.occlude(m * mor, 0.35)
    s.paint(m * mor, rough=0.93)


# ---------------------------------------------------------------------------------------------------------------------
# 256x256 sheets (512 maps)


def office():
    """8BOFF: clapboard shack wall with two curtained windows, a painted door, and spare board swatches."""
    s = pg.Surface(512, ref=256, rough=0.9)
    wall = s.rect(0, 0, 256, 128)
    wood(s, wall, 11, rough=0.84, along="x")
    f = ((s.yy - 6.0) % 8.0) / 8.0
    clap = 0.4 * f * pg.smoothstep(1.0, 0.86, f)
    s.paint(wall, add_height=clap)
    s.occlude(wall * pg.smoothstep(0.82, 1.0, f), 0.4)
    for x0, x1 in ((0, 4), (252, 256)):
        trim = s.rect(x0, 0, x1, 128, feather=0.6)
        s.paint(trim, height=0.42, rough=0.82)
    # Windows: wooden frames, mullions and glass glowing warm behind the curtains at night.
    for x0, x1, mx in ((28, 78, 53), (160, 200, 180)):
        outer = s.rect(x0, 7, x1, 47, feather=0.6)
        inner = s.rect(x0 + 3, 10, x1 - 3, 44, feather=0.5)
        s.paint(outer, height=0.42, rough=0.8)
        pane = inner * (1.0 - s.rect(mx - 1.2, 10, mx + 1.2, 44, feather=0.4)) * (1.0 - s.rect(x0, 26, x1, 28.4, feather=0.4))
        glass(s, pane, rough=0.08, cc=0.9, depth=0.0, dirty=0.4, seed=x0)
        edge = np.minimum(np.minimum(s.xx - (x0 + 3), (x1 - 3) - s.xx), np.minimum(s.yy - 10.0, 44.0 - s.yy))
        s.occlude(pane * pg.smoothstep(2.0, 0.0, edge), 0.3)
        s.paint(pane, emissive=[0.34, 0.13, 0.05])
    # Painted door with a raised frame and panel, brass knob.
    door = s.rect(97, 12, 140, 62, feather=0.6)
    s.paint(door, height=0.3, rough=0.6, metal=0.0, cc=0.08)
    s.paint(s.rect(101, 30, 136, 58, feather=1.0), add_height=-0.12)
    s.occlude(np.clip(s.rect(96, 11, 141, 63, feather=0.8) - door, 0, 1), 0.4)
    bolt(s, 136.0, 40.0, 1.8, rise=0.4, rough=0.35, metal=0.85)
    # Swatches below.
    planks = s.rect(0, 130, 62, 158)
    wood(s, planks, 13, along="y")
    pl, gap = pg.planks(s.xx, s.yy, 10.0, seed=3)
    s.paint(planks, add_height=0.18 * pl)
    s.occlude(planks * gap, 0.4)
    wood(s, s.rect(62, 130, 88, 162), 15, along="x")
    s.paint(s.rect(89, 129, 115, 155), rough=0.8, height=0.05)
    wood(s, s.rect(0, 158, 42, 198), 17, along="y")
    steel(s, s.rect(42, 162, 68, 196), 19, rough=0.5, metal=0.62)
    wood(s, s.rect(0, 198, 25, 230), 21, along="y")
    return s.save(MAPS, "8BOFF", strength=2.4)


def pickup():
    """8BTRUK: rusted pickup (rear, top, side, wheel and front views)."""
    s = pg.Surface(512, ref=256, rough=0.85)
    body = np.maximum(s.rect(0, 0, 176, 122), np.maximum(s.rect(180, 0, 226, 122), s.rect(0, 128, 160, 172)))
    body = np.maximum(body, s.rect(205, 128, 256, 245))
    old_paint(s, body, 31, rust_amount=0.45)
    # Rear: cab back with window, tailgate rim, lamps, bumper and plate.
    rw_out = s.rect(50, 10, 124, 34, feather=0.8)
    rw_in = s.rect(53, 13, 121, 31, feather=0.6)
    frame_ring(s, rw_out, rw_in, rise=0.12, rough=0.88, ao=0.6)
    glass(s, rw_in, rough=0.12, cc=0.75, dirty=0.5, seed=33)
    hseam(s, 48.0, 0, 176, width=1.3, depth=0.35)
    tg = s.rect(14, 50, 162, 108)
    edge = np.clip(tg - s.rect(19, 55, 157, 103, feather=1.0), 0, 1)
    s.paint(edge, add_height=0.22)
    for x0 in (4, 156):
        lamp_lens(s, s.rect(x0, 82, x0 + 14, 96, feather=0.6))
    bumper = s.rect(0, 108, 176, 122, feather=0.6)
    steel(s, bumper, 35, rough=0.42, metal=0.78)
    s.paint(bumper, add_height=0.25 * pg.cylinder(np.clip((s.yy - 115.0) / 7.0, -1, 1)))
    s.paint(s.rect(26, 108, 58, 122, feather=0.5), rough=0.7, metal=0.3, height=0.1)
    # Top view: bed floor (dark ribbed), cab roof, hood.
    bed = s.rect(182, 0, 224, 52)
    s.paint(bed, rough=0.82, metal=0.3)
    s.paint(bed, add_height=0.18 * pg.corrugation(s.xx - 182.0, 6.0))
    hseam(s, 54.0, 180, 226)
    hseam(s, 80.0, 180, 226)
    # Side view: cab window, door seam, wheel arches.
    glass(s, s.rect(76, 131, 110, 150, feather=0.6), rough=0.12, cc=0.75, dirty=0.5, seed=37)
    vseam(s, 113.0, 132, 168)
    for cx in (35.0, 132.0):
        arch = s.ellipse(cx, 172.0, 15.0, 13.0, feather=0.06) * s.rect(0, 150, 160, 172)
        cavity(s, arch, depth=0.4, ao=0.3)
    # Wheel: tyre, steel rim, hub and lug nuts.
    d = np.hypot(s.xx - 31.0, s.yy - 208.0)
    tyre = pg.smoothstep(29.5, 28.5, d) * pg.smoothstep(15.0, 16.5, d)
    rubber(s, tyre, 39)
    s.paint(tyre, add_height=0.3 * pg.cylinder(np.clip((d - 22.5) / 7.5, -1, 1)))
    rim = pg.smoothstep(16.5, 15.5, d)
    steel(s, rim, 41, rough=0.45, metal=0.7)
    s.paint(rim, add_height=0.15 + 0.2 * pg.smoothstep(15.0, 6.0, d) - 0.15 * pg.seam(d - 10.0, 1.2))
    for k in range(5):
        a = k * 2 * np.pi / 5
        bolt(s, 31.0 + 8.0 * np.cos(a), 208.0 + 8.0 * np.sin(a), 1.5, rise=0.25)
    s.paint(s.rect(0, 176, 60, 240) * pg.smoothstep(29.0, 30.5, d), rough=0.9, ao=0.6, height=-0.2)
    # Front: chrome bumper, grille bars, twin headlights, hood.
    fb = s.rect(160, 132, 172, 244, feather=0.6)
    s.paint(fb, rough=0.22, metal=0.88, cc=0.05)
    s.paint(fb, add_height=0.35 * pg.cylinder(np.clip((s.xx - 166.0) / 6.0, -1, 1)))
    grille = s.rect(172, 150, 205, 228, feather=0.6)
    s.paint(grille, rough=0.26, metal=0.85, cc=0.05, height=0.0)
    bars = pg.louvers(s.yy - 150.0, 6.0, duty=0.5)
    s.paint(grille, add_height=0.25 * bars)
    s.occlude(grille * (1.0 - bars), 0.45)
    for cy in (141.0, 234.0):
        for cx in (190.0, 203.0):
            dd = np.hypot(s.xx - cx, s.yy - cy)
            bez = pg.smoothstep(6.6, 6.0, dd)
            s.paint(bez, rough=0.18, metal=0.9, add_height=0.15)
            lens = pg.smoothstep(4.8, 4.2, dd)
            s.paint(lens, rough=0.08, metal=0.05, cc=0.9, add_height=0.25 * pg.cylinder(dd / 4.8))
    return s.save(MAPS, "8BTRUK", strength=2.4)


def bus():
    """8BBUS: abandoned school bus, faded paint, window bands, rub rails, wheel arches, folding door, front and rear."""
    s = pg.Surface(512, ref=256, rough=0.85)
    body = np.maximum(s.rect(0, 0, 198, 80), s.rect(0, 82, 196, 158))
    body = np.maximum(body, np.maximum(s.rect(10, 158, 90, 256), s.rect(120, 160, 196, 256)))
    old_paint(s, body, 51, rough=0.55, metal=0.22, cc=0.18, rust_amount=0.3, dents=0.06)
    # Side one.
    for y0, y1 in ((1, 7), (84, 90)):
        rail = s.rect(0, y0, 198, y1, feather=0.6)
        s.paint(rail, rough=0.3, metal=0.82, cc=0.05)
        s.paint(rail, add_height=0.3 * pg.cylinder(np.clip((s.yy - (y0 + y1) * 0.5) / ((y1 - y0) * 0.5), -1, 1)))
    band1 = s.rect(28, 16, 182, 37, feather=0.5)
    pillars1 = sum(s.rect(x - 1.5, 16, x + 1.5, 37, feather=0.4) for x in (28, 58, 82, 108, 132, 156, 182))
    pane1 = np.clip(band1 - pillars1 - s.rect(28, 25.5, 182, 27.5, feather=0.4), 0, 1)
    glass(s, pane1, rough=0.1, cc=0.8, dirty=0.6, seed=53)
    s.paint(np.clip(band1 - pane1, 0, 1), height=0.08, rough=0.45, metal=0.5)
    for y in (42.0, 48.0, 54.0):
        rib(s, y, 0, 198, width=1.4, rise=0.22)
    for cx, cy, rx in ((38.0, 80.0, 24.0), (150.0, 80.0, 22.0), (44.0, 158.0, 22.0), (158.0, 158.0, 22.0)):
        arch = s.ellipse(cx, cy, rx, 18.0, feather=0.05) * s.rect(0, cy - 20, 198, cy)
        cavity(s, arch, depth=0.45, ao=0.28)
        lip = s.ellipse(cx, cy, rx + 2.5, 20.5, feather=0.05) * s.rect(0, cy - 23, 198, cy) * (1.0 - arch)
        s.paint(lip, add_height=0.18)
    # Side two: windows, folding door.
    band2 = s.rect(12, 96, 118, 118, feather=0.5)
    pillars2 = sum(s.rect(x - 1.5, 96, x + 1.5, 118, feather=0.4) for x in (12, 40, 62, 82, 118))
    pane2 = np.clip(band2 - pillars2 - s.rect(12, 106, 118, 108, feather=0.4), 0, 1)
    glass(s, pane2, rough=0.1, cc=0.8, dirty=0.6, seed=55)
    door = s.rect(115, 95, 160, 152, feather=0.6)
    s.paint(door, height=-0.1, rough=0.45, metal=0.5)
    for x0, x1 in ((118, 134), (138, 156)):
        glass(s, s.rect(x0, 98, x1, 150, feather=0.5), rough=0.1, cc=0.8, depth=0.22, dirty=0.6, seed=x0)
    for y in (128.0, 134.0, 140.0):
        rib(s, y, 0, 115, width=1.4, rise=0.22)
    # Rear: emergency door windows and tail lamps.
    for y0, y1 in ((167, 187), (197, 226), (236, 250)):
        glass(s, s.rect(53, y0, 78, y1, feather=0.5), rough=0.1, cc=0.8, dirty=0.6, seed=y0)
        frame_ring(s, s.rect(51, y0 - 2, 80, y1 + 2, feather=0.6), s.rect(53, y0, 78, y1, feather=0.5), rise=0.1, rough=0.85)
    for cx, cy in ((48.0, 178.0), (48.0, 243.0)):
        lamp_lens(s, s.ellipse(cx, cy, 3.5, 3.5, feather=0.1))
    # Front: grille, headlights, windscreen.
    grille = s.rect(126, 186, 142, 226, feather=0.5)
    bars = pg.louvers(s.xx - 126.0, 4.0, duty=0.5)
    s.paint(grille, rough=0.3, metal=0.8, height=0.1 + 0.2 * bars)
    s.occlude(grille * (1.0 - bars), 0.5)
    for cy in (172.0, 236.0):
        dd = np.hypot(s.xx - 134.0, s.yy - cy)
        s.paint(pg.smoothstep(7.0, 6.3, dd), rough=0.2, metal=0.88, add_height=0.15)
        s.paint(pg.smoothstep(5.0, 4.4, dd), rough=0.08, metal=0.05, cc=0.9, add_height=0.25 * pg.cylinder(dd / 5.0))
    glass(s, s.rect(152, 164, 190, 204, feather=0.5), rough=0.1, cc=0.8, depth=0.2, dirty=0.6, seed=57)
    glass(s, s.rect(152, 206, 190, 244, feather=0.5), rough=0.1, cc=0.8, depth=0.2, dirty=0.6, seed=59)
    # Dark strip between rear and front: tyre and chassis shadow.
    rubber(s, s.rect(88, 160, 120, 256), 61)
    return s.save(MAPS, "8BBUS", strength=2.4)


def screen():
    """SCREEN: drive-in screen face (kept flat and matte where the picture is), a rusted hatch, corrugated sheet."""
    s = pg.Surface(512, ref=256, rough=0.88)
    face = s.rect(0, 0, 256, 174)
    s.paint(face, rough=0.86, metal=0.0, cc=0.0, ao=1.0, height=0.0)
    s.paint(face, add_height=0.015 * s.noise(6, 2, 71))
    frame = s.rect(0, 176, 130, 256)
    steel(s, frame, 73, rough=0.6, metal=0.35)
    hatch = s.rect(12, 190, 112, 242, feather=1.0)
    rust(s, hatch, 75, relief=0.16)
    s.paint(hatch, add_height=-0.22)
    s.occlude(np.clip(s.rect(10, 188, 114, 244, feather=1.0) - s.rect(14, 192, 110, 240, feather=1.0), 0, 1), 0.4)
    s.paint(s.rect(130, 174, 136, 256, feather=0.5), height=-0.3, ao=0.5, rough=0.9)
    s.paint(s.rect(0, 173, 256, 177, feather=0.5), height=-0.3, ao=0.5, rough=0.9)
    corr = s.rect(136, 177, 256, 256)
    steel(s, corr, 77, rough=0.46, metal=0.7)
    stain = s.noise(8, 3, 79)
    s.paint(corr * pg.smoothstep(0.55, 0.75, stain), rough=0.72, metal=0.45)
    c = pg.corrugation(s.yy - 177.0, 8.0)
    s.paint(corr, add_height=0.38 * c)
    s.occlude(corr * (1.0 - c), 0.25)
    return s.save(MAPS, "SCREEN", strength=2.4)


def snack():
    """8BSNK: cinder block snack bar: stucco fascia, block walls, door and windows, shingles, gravel roof."""
    s = pg.Surface(512, ref=256, rough=0.9)
    fascia = s.rect(0, 0, 188, 24)
    concrete(s, fascia, 81, rough=0.88, relief=0.05)
    blocks(s, s.rect(64, 0, 124, 24), 16.0, 6.0, 83)
    blocks(s, s.rect(0, 24, 188, 62), 16.0, 6.0, 85, oy=24.0)
    s.paint(s.rect(0, 26.5, 188, 30, feather=0.5), height=0.15, rough=0.7)
    door = s.rect(82, 33, 98, 62, feather=0.5)
    wood(s, door, 87, rough=0.7, along="y")
    s.paint(door, add_height=-0.2)
    s.occlude(np.clip(s.rect(80.5, 31.5, 99.5, 62, feather=0.6) - door, 0, 1), 0.45)
    bolt(s, 95.5, 49.0, 1.0, rise=0.3)
    blocks(s, s.rect(205, 0, 231, 64), 16.0, 6.0, 89)
    # Left side wall (courses run down the sheet), windows, stucco strip with a window.
    blocks(s, s.rect(0, 64, 38, 256), 16.0, 6.0, 91, rotate=True)
    for y0, y1 in ((74, 90), (224, 240)):
        glass(s, s.rect(0, y0, 24, y1, feather=0.5), rough=0.1, cc=0.8, depth=0.3, dirty=0.5, seed=y0)
    concrete(s, s.rect(38, 64, 64, 256), 93, rough=0.88, relief=0.05)
    frame_ring(s, s.rect(40, 140, 58, 172, feather=0.6), s.rect(43, 144, 56, 169, feather=0.5), rise=0.2, rough=0.6, metal=0.5)
    glass(s, s.rect(43, 144, 56, 169, feather=0.5), rough=0.1, cc=0.8, depth=0.2, dirty=0.5, seed=95)
    # Shingles: staggered tabs in 8-pixel rows.
    sh = s.rect(64, 64, 203, 100)
    row = np.floor((s.yy - 64.0) / 8.0)
    fy = ((s.yy - 64.0) % 8.0) / 8.0
    tab = ((s.xx - 64.0 + 6.0 * (row % 2)) % 12.0)
    slit = pg.smoothstep(1.0, 0.3, np.minimum(tab, 12.0 - tab)) * pg.smoothstep(0.35, 0.5, fy)
    n = s.noise(20, 2, 97)
    s.paint(sh, rough=0.86 + 0.05 * (n - 0.5), metal=0.0, cc=0.0, ao=0.95)
    s.paint(sh, add_height=0.32 * fy * pg.smoothstep(1.0, 0.85, fy) - 0.15 * slit + 0.04 * n)
    s.occlude(sh * (pg.smoothstep(0.8, 1.0, fy) * 0.8 + slit * 0.5), 0.5)
    # Gravel roof inside a concrete parapet cap.
    cap = s.rect(64, 100, 203, 246)
    concrete(s, cap, 99, rough=0.8, relief=0.04)
    s.paint(cap, add_height=0.35)
    grav = s.rect(70, 106, 197, 240, feather=1.0)
    stones = s.noise(56, 2, 101)
    s.paint(grav, height=0.05 + 0.22 * stones, rough=0.93, metal=0.0, ao=0.75 + 0.2 * stones)
    blocks(s, s.rect(202, 100, 246, 168), 16.0, 6.0, 103, rotate=True)
    return s.save(MAPS, "8BSNK", strength=2.4)


# ---------------------------------------------------------------------------------------------------------------------
# Smaller sheets


def fence_strip():
    """8BDIFEN: long corrugated fence sheet with lapped seams, and a concrete fence post."""
    s = pg.Surface(256, ref=256, rough=0.9)
    sheet = s.rect(0, 0, 256, 64)
    steel(s, sheet, 111, rough=0.5, metal=0.62)
    stain = s.noise(10, 3, 113)
    s.paint(sheet * pg.smoothstep(0.5, 0.8, stain), rough=0.7, metal=0.45)
    c = pg.corrugation(s.yy, 64.0 / 12.0)
    s.paint(sheet, add_height=0.4 * c)
    s.occlude(sheet * (1.0 - c), 0.3)
    for x in (22.0, 140.0, 238.0):
        lap = pg.smoothstep(2.5, 0.5, np.abs(s.xx - x)) * sheet
        s.paint(lap, add_height=0.25)
        s.occlude(pg.smoothstep(1.0, 0.0, np.abs(s.xx - x - 2.5)) * sheet, 0.4)
    concrete(s, s.rect(0, 66, 40, 170), 115, rough=0.88, relief=0.1)
    return s.save(MAPS, "8BDIFEN", strength=2.4)


def banners():
    """8BBAN1-5: wrong-way cloth banners (lettering kept flat) with hems and brass grommets, and a dirt patch."""
    s = pg.Surface(256, ref=256, rough=0.9)
    for (x0, y0, x1, y1), gr in (((22, 2, 212, 48), ((28, 6), (206, 6), (28, 40), (206, 40))),
                                 ((4, 58, 50, 242), ((8, 64), (46, 64), (8, 236), (46, 236)))):
        m = s.rect(x0, y0, x1, y1)
        d = np.minimum(np.minimum(s.xx - x0, x1 - s.xx), np.minimum(s.yy - y0, y1 - s.yy))
        sag = s.noise(4, 2, x0 + 120)
        s.paint(m, rough=0.92, metal=0.0, cc=0.0, ao=0.96, height=0.08 * sag)
        s.paint(m * pg.smoothstep(3.0, 1.5, d), add_height=0.12)
        for gx, gy in gr:
            dd = np.hypot(s.xx - gx, s.yy - gy)
            ring = pg.smoothstep(3.4, 2.8, dd) * pg.smoothstep(1.0, 1.6, dd)
            s.paint(ring, rough=0.35, metal=0.85, add_height=0.25)
            s.paint(pg.smoothstep(1.4, 0.8, dd), height=-0.2, ao=0.4)
    dirt = s.rect(56, 50, 158, 152)
    clods = s.noise(14, 4, 121)
    s.paint(dirt, rough=0.95, metal=0.0, cc=0.0, height=0.3 * clods, ao=0.8 + 0.18 * clods)
    return s.save(MAPS, "8BBAN", strength=2.2)


def fence1():
    s = pg.Surface(128, ref=64, rough=0.6)
    steel(s, s.rect(0, 0, 64, 64), 131, rough=0.62, metal=0.3)
    sheet = s.rect(0, 0, 41, 56, feather=0.5)
    rust(s, sheet, 133, metal=0.34, relief=0.25, cells=8)
    pits = pg.smoothstep(0.7, 0.8, s.noise(24, 2, 135))
    s.paint(sheet * pits, add_height=-0.2, rough=0.92)
    s.occlude(sheet * pits, 0.3)
    s.occlude(np.clip(s.rect(0, 0, 42.5, 57.5, feather=0.5) - sheet, 0, 1), 0.45)
    return s.save(MAPS, "8BFENCE1", strength=2.2)


def corrugated_fence(stem, seed, galvanized):
    s = pg.Surface(128, ref=64, rough=0.88)
    sheet = s.rect(0, 0, 41, 53)
    if galvanized:
        steel(s, sheet, seed, rough=0.46, metal=0.7)
        stain = s.noise(6, 3, seed + 1)
        s.paint(sheet * pg.smoothstep(0.5, 0.8, stain), rough=0.64, metal=0.52)
    else:
        rust(s, sheet, seed, metal=0.38, relief=0.1, cells=6)
    c = pg.corrugation(s.xx, 4.0)
    s.paint(sheet, add_height=0.42 * c)
    s.occlude(sheet * (1.0 - c), 0.25)
    wood(s, s.rect(0, 54, 6, 60), seed + 2)
    return s.save(MAPS, stem, strength=2.0, wrap=False)


def fence8():
    s = pg.Surface(128, ref=64, rough=0.9)
    left = s.rect(0, 0, 27, 35)
    wood(s, left, 141, along="y")
    pl, gp = pg.planks(s.xx, s.yy, 6.75, seed=5)
    s.paint(left, add_height=0.2 * pl)
    s.occlude(left * gp, 0.4)
    rust(s, s.rect(27, 0, 53, 35), 143, cells=6, relief=0.18)
    plate = s.rect(0, 35, 33, 64)
    steel(s, plate, 145, rough=0.45, metal=0.65)
    s.paint(plate, add_height=0.04 * pg.fbm(128, 128, 2, 40, 2, 147))
    hseam(s, 35.0, 0, 53, width=0.8, depth=0.3)
    rust(s, s.rect(53, 0, 58, 4), 149, cells=6)
    return s.save(MAPS, "8BFENCE8", strength=2.0)


def barrel():
    """8BBARRL: steel drum side with rolling hoops, and its lid with a chime rim and bung."""
    s = pg.Surface(128, ref=64, rough=0.9)
    side = s.rect(0, 0, 32, 40)
    old_paint(s, side, 151, rough=0.55, metal=0.35, cc=0.1, rust_amount=0.4, dents=0.08)
    for y in (3.0, 13.0, 22.0):
        rib(s, y, 0, 32, width=1.5, rise=0.35)
    rib(s, 0.8, 0, 32, width=1.0, rise=0.3)
    d = np.hypot(s.xx - 16.0, s.yy - 46.0)
    lid = pg.smoothstep(14.5, 13.8, d)
    old_paint(s, lid, 153, rough=0.55, metal=0.35, cc=0.1, rust_amount=0.4, dents=0.05)
    s.paint(lid, add_height=0.35 * pg.smoothstep(11.5, 13.0, d) * pg.smoothstep(14.5, 13.2, d) - 0.1)
    bolt(s, 23.5, 49.5, 1.6, rise=0.35, rough=0.5, metal=0.7)
    return s.save(MAPS, "8BBARRL", strength=2.0)


def crushed():
    """8BCRSHED: a stack of flattened cars: crumpled painted sheet in layers with dark gaps, and a flattened roof."""
    s = pg.Surface(128, ref=64, rough=0.9)
    stack = s.rect(0, 0, 40, 64)
    crumple = pg.fbm(128, 128, 6, 18, 4, 161)
    layer = ((s.yy % 8.0) / 8.0)
    gaps = pg.smoothstep(0.82, 0.95, layer) + pg.smoothstep(0.1, 0.0, layer)
    old_paint(s, stack, 163, rough=0.5, metal=0.4, cc=0.25, rust_amount=0.45, dents=0.05)
    s.paint(stack, add_height=0.35 * crumple - 0.3 * gaps)
    s.occlude(stack * gaps, 0.55)
    top = s.rect(40, 0, 56, 56)
    old_paint(s, top, 165, rough=0.45, metal=0.35, cc=0.3, rust_amount=0.35, dents=0.1)
    s.paint(top, add_height=0.25 * pg.fbm(128, 128, 10, 6, 3, 167))
    return s.save(MAPS, "8BCRSHED", strength=2.0)


def tyre_stack():
    """SCTIRE: scrap tyre sidewall with moulded rings and a strip of tread."""
    s = pg.Surface(128, ref=64, rough=0.9)
    e = np.sqrt(((s.xx - 32.0) / 26.0) ** 2 + ((s.yy - 24.0) / 22.0) ** 2)
    wall = pg.smoothstep(1.02, 0.96, e) * pg.smoothstep(0.38, 0.44, e)
    rubber(s, s.rect(0, 0, 64, 64), 171)
    s.paint(wall, add_height=0.3 * pg.cylinder(np.clip((e - 0.7) / 0.32, -1, 1)) + 0.06 * np.sin(e * 60.0))
    s.paint(pg.smoothstep(0.42, 0.36, e), height=-0.4, ao=0.35)
    tread = s.rect(0, 50, 64, 58)
    blocks_ = pg.louvers(s.xx, 5.0, duty=0.6) * pg.louvers(s.yy - 50.0, 4.0, duty=0.7)
    s.paint(tread, height=0.3 * blocks_, ao=0.6 + 0.35 * blocks_)
    return s.save(MAPS, "SCTIRE", strength=2.0)


# ---------------------------------------------------------------------------------------------------------------------
# The ground. Heights are in feet, so `save_ground` turns them into normals at their true slope times a relief factor
# (each map's own, set by eye in renders at game distance). A world map lies with its +X along game +X and its top
# toward game +Z, and repeats every `feet`; a tile map covers the 64x64 tile as its diffuse does (texel 0 at its left
# edge), of which a cell shows texels 2 to 62 (60 texels over 32 ft).

CELL_FT = 32.0
SHOWN = 60  # texels of a tile a cell shows


def unit(f):
    f = f - f.mean()
    return f / (f.std() + 1e-9)


def wnoise(n, cells, octaves, seed, cells_y=None):
    """Tileable fbm on an n x n map, zero mean and unit deviation."""
    return unit(pg.fbm(n, n, cells, cells_y or cells, octaves, seed))


def cavity_ao(height, radius, depth, amount, wrap=True, floor=0.3):
    """Occlusion where the ground lies below its surroundings (`radius` map pixels): `amount` at `depth` feet down."""
    blur = pg.box_blur(height, radius, wrap)
    return np.clip(1.0 - amount * np.clip((blur - height) / depth, 0.0, 1.0), floor, 1.0)


def save_rgb(path, rgba):
    """An RGB PNG (the alpha a ground map does not need costs bytes; the engine reads it as opaque)."""
    Image.fromarray(np.ascontiguousarray(rgba[..., :3]), mode="RGB").save(path, optimize=True)


def save_ground(stem, height, ao, rough, ppf, wrap=True, relief=1.0, metal=None):
    """`<stem>_N.png` at `relief` times the true slope (`ppf` map pixels a foot; pbrgen's Scharr step spans two
    pixels) and `<stem>_ORM.png`, both RGB: with no alpha the ORM leaves the clear coat at the rule's value. Relief of
    an inch or two would barely shade at game distance under the painted art, so the ground's maps lean their slopes
    up. Occlusion, roughness and metal go in 1/127 steps, finer than shows under the art, which keeps the maps small."""
    os.makedirs(MAPS, exist_ok=True)
    save_rgb(os.path.join(MAPS, f"{stem}_N.png"), pg.height_to_normal(height, 0.5 * ppf * relief, wrap))
    zero = np.zeros_like(ao)
    step = lambda v: np.round(np.clip(v, 0.0, 1.0) * 127.0) / 127.0  # noqa: E731
    save_rgb(os.path.join(MAPS, f"{stem}_ORM.png"),
             pg.pack_orm(step(ao), step(rough), zero if metal is None else step(metal), zero))
    return [f"{stem}_N.png", f"{stem}_ORM.png"]


def lattice(seed, cells_x, cells_y):
    return np.random.default_rng(seed).random((cells_y, cells_x)).astype(np.float32)


def pnoise_at(u, v, cells_u, cells_v, seed, octaves=1):
    """Smooth value noise in [0, 1] at (u, v), periodic with period 1 in both, `cells_u` x `cells_v` lattice cells over
    a period (doubling with each octave)."""
    acc = np.zeros_like(u, dtype=np.float32)
    amp, norm = 1.0, 0.0
    for o in range(octaves):
        cu, cv = int(cells_u * 2 ** o), int(cells_v * 2 ** o)
        g = lattice(seed + 31 * o, cu, cv)
        x, y = (u % 1.0) * cu, (v % 1.0) * cv
        x0, y0 = np.floor(x).astype(np.int32), np.floor(y).astype(np.int32)
        tx, ty = x - x0, y - y0
        tx, ty = tx * tx * (3 - 2 * tx), ty * ty * (3 - 2 * ty)
        x0, y0 = x0 % cu, y0 % cv
        x1, y1 = (x0 + 1) % cu, (y0 + 1) % cv
        a = g[y0, x0] * (1 - tx) + g[y0, x1] * tx
        b = g[y1, x0] * (1 - tx) + g[y1, x1] * tx
        acc += amp * (a * (1 - ty) + b * ty)
        norm += amp
        amp *= 0.5
    return acc / norm


def map_uv(n):
    u = (np.arange(n, dtype=np.float32) + 0.5) / n
    return np.meshgrid(u, u)


def streaks(n, p, q, across_px, along_px, seed, octaves=2):
    """Tileable streaks along the whole-number direction (p, q) (image x right, y down), `across_px` map pixels from
    streak to streak and about `along_px` long: zero mean, unit deviation."""
    xx, yy = map_uv(n)
    ln = float(np.hypot(p, q))
    a = xx * p + yy * q
    c = -xx * q + yy * p
    cells_c = max(2, int(round(n / (across_px * ln))))
    cells_a = max(2, int(round(n / (along_px * ln))))
    return unit(pnoise_at(a, c, cells_a, cells_c, seed, octaves))


def worley_at(u, v, cells, seed, jitter=0.85):
    """Tileable cellular noise at (u, v) (period 1, `cells` x `cells` jittered sites): (F1, F2) in cell widths and the
    nearest site's index."""
    rng = np.random.default_rng(seed)
    px = np.arange(cells)[None, :] + 0.5 + (rng.random((cells, cells)) - 0.5) * jitter
    py = np.arange(cells)[:, None] + 0.5 + (rng.random((cells, cells)) - 0.5) * jitter
    xx, yy = (u % 1.0) * cells, (v % 1.0) * cells
    ci, cj = np.floor(xx).astype(np.int32), np.floor(yy).astype(np.int32)
    f1 = np.full(u.shape, 1e9, np.float32)
    f2 = np.full(u.shape, 1e9, np.float32)
    idx = np.zeros(u.shape, np.int32)
    for dj in (-1, 0, 1):
        for di in (-1, 0, 1):
            gi, gj = ci + di, cj + dj
            wi, wj = gi % cells, gj % cells
            dd = np.hypot(xx - (px[wj, wi] + (gi - wi)), yy - (py[wj, wi] + (gj - wj)))
            closer = dd < f1
            f2 = np.where(closer, f1, np.minimum(f2, dd))
            idx = np.where(closer, wj * cells + wi, idx)
            f1 = np.where(closer, dd, f1)
    return f1, f2, idx


def worley(n, cells, seed, jitter=0.85, warp=0.0, warp_cells=4, warp_seed=0):
    """`worley_at` over an n x n map, its coordinates pushed about by up to `warp` cells (irregular cells)."""
    u, v = map_uv(n)
    if warp:
        u = u + warp / cells * (pnoise_at(u, v, warp_cells, warp_cells, warp_seed, 3) - 0.5) * 2.0
        v = v + warp / cells * (pnoise_at(u, v, warp_cells, warp_cells, warp_seed + 7, 3) - 0.5) * 2.0
    return worley_at(u, v, cells, seed, jitter)


def stones(n, ppf, count, radius_ft, seed, density=None, flat=0.45, embed=0.5, wrap=True, rng_rough=(0.72, 0.82),
           lobes=(0.12, 0.07), elong=(0.55, 0.4)):
    """Stones set in the ground: returns (height above the ground, roughness, mask). Each is a flattish dome with an
    irregular outline (`radius_ft` (median, spread) lognormal), placed where `density` (0..1) lets it."""
    rng = np.random.default_rng(seed)
    top = np.full((n, n), -1.0, np.float32)
    rough = np.zeros((n, n), np.float32)
    placed = 0
    tries = 0
    while placed < count and tries < count * 20:
        tries += 1
        cx, cy = rng.random(2) * n
        if density is not None and rng.random() > density[int(cy) % n, int(cx) % n]:
            continue
        r_ft = float(np.clip(radius_ft[0] * np.exp(rng.normal(0.0, radius_ft[1])), max(radius_ft[0] * 0.5, 1.8 / ppf),
                             radius_ft[0] * 3.5))
        r = r_ft * ppf
        a = r * (0.75 + 0.25 * rng.random())
        b = a * (elong[0] + elong[1] * rng.random())
        th = rng.random() * np.pi
        ext = int(np.ceil(a * 1.3)) + 2
        icx, icy = int(np.floor(cx)), int(np.floor(cy))
        ys = np.arange(icy - ext, icy + ext + 1)
        xs = np.arange(icx - ext, icx + ext + 1)
        gx, gy = np.meshgrid(xs + 0.5 - cx, ys + 0.5 - cy)
        lx = gx * np.cos(th) + gy * np.sin(th)
        ly = -gx * np.sin(th) + gy * np.cos(th)
        ang = np.arctan2(ly, lx)
        p1, p2 = rng.random(2) * 2 * np.pi
        edge = 1.0 + lobes[0] * np.sin(3 * ang + p1) + lobes[1] * np.sin(5 * ang + p2)
        q = (lx / a) ** 2 + (ly / b) ** 2
        q = q / (edge * edge)
        rho = np.sqrt(q)
        dome = pg.smoothstep(1.0, 1.0 - flat, rho) * (1.0 - 0.3 * q)
        tilt = (rng.random() - 0.5) * 0.3 * (lx / a)
        h = np.where(q < 1.0, r_ft * embed * (dome + tilt * dome), -1.0).astype(np.float32)
        if wrap:
            iy, ix = np.ix_(ys % n, xs % n)
        else:
            keep_y, keep_x = (ys >= 0) & (ys < n), (xs >= 0) & (xs < n)
            h = h[np.ix_(keep_y, keep_x)]
            iy, ix = np.ix_(ys[keep_y], xs[keep_x])
        cur = top[iy, ix]
        win = h > cur
        top[iy, ix] = np.where(win, h, cur)
        rough[iy, ix] = np.where(win, rng_rough[0] + (rng_rough[1] - rng_rough[0]) * rng.random(), rough[iy, ix])
        placed += 1
    mask = (top > 0.0).astype(np.float32)
    return np.maximum(top, 0.0), rough, mask


def shown(n):
    """The map pixels over the 60 texels a cell shows, on an n x n tile map."""
    return SHOWN * n // 64


def tile_wrap(f, n):
    """An n x n tile map from a field `f` drawn periodic over the 60 texels a cell shows (shown(n) pixels square), its
    origin at texel 2, so a tile meets its own copies and its turned neighbours where its art does."""
    idx = (np.arange(n) - 2 * (n // 64)) % f.shape[0]
    return f[np.ix_(idx, idx)]


DIRS = [(1, 0), (2, 1), (1, 1), (1, 2), (0, 1), (-1, 2), (-1, 1), (-2, 1)]


def matted(n, across_px, along_px, seed, field_cells=3, sigma=0.32):
    """Blades lying matted, combed one way in a patch and another way in the next: streaks along eight whole-number
    directions blended by a smooth field of angles. Zero mean, about unit deviation."""
    u, v = map_uv(n)
    theta = np.pi * (pnoise_at(u, v, field_cells, field_cells, seed, 3) * 2.0 % 1.0)
    acc = np.zeros((n, n), np.float32)
    wsum = np.zeros((n, n), np.float32)
    for k, (p, q) in enumerate(DIRS):
        phi = np.arctan2(q, p) % np.pi
        d = (theta - phi + 0.5 * np.pi) % np.pi - 0.5 * np.pi
        w = np.exp(-(d / sigma) ** 2)
        acc += w * streaks(n, p, q, across_px, along_px, seed + 10 + k)
        wsum += w
    return unit(acc / np.maximum(wsum, 1e-6))


def sstep(e0, e1, x):
    """Smoothstep with edges that may be arrays."""
    t = np.clip((x - e0) / (e1 - e0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def hardpan(n=512, feet=16.0):
    """The yard's floor: grey dirt baked hard and crazed into plates by cracks, big polygons split again by finer ones,
    plate edges curled up a little, grit and a few small stones."""
    ppf = n / feet
    big_f1, big_f2, _ = worley(n, 7, 2101, 0.9, warp=0.5, warp_cells=6, warp_seed=2102)
    sm_f1, sm_f2, _ = worley(n, 18, 2103, 0.9, warp=0.6, warp_cells=10, warp_seed=2104)
    gb = big_f2 - big_f1
    gs = sm_f2 - sm_f1
    crack_b = 1.0 - pg.smoothstep(0.0, 0.035, gb)
    crack_s = (1.0 - pg.smoothstep(0.0, 0.05, gs)) * pg.smoothstep(-0.3, 0.6, wnoise(n, 5, 2, 2105))
    curl = 0.012 * (1.0 - pg.smoothstep(0.0, 0.25, gb)) + 0.006 * (1.0 - pg.smoothstep(0.0, 0.3, gs))
    base = 0.03 * wnoise(n, 4, 3, 2106) + 0.008 * wnoise(n, 16, 2, 2107)
    grit = 0.0025 * wnoise(n, 96, 2, 2108)
    st, srough, smask = stones(n, ppf, 260, (0.04, 0.35), 2109, None, embed=0.35, rng_rough=(0.7, 0.8))
    h = base + curl + grit + 0.4 * st - 0.035 * crack_b - 0.02 * crack_s
    ao = np.clip(1.0 - 0.45 * crack_b - 0.3 * crack_s, 0.4, 1.0)
    rough = 0.9 + 0.05 * np.maximum(crack_b, crack_s)
    rough = rough * (1 - smask) + srough * smask
    return save_ground("HARDPAN", h, ao, rough, ppf, relief=2.5)


def rubble(n=512, feet=16.0):
    """The heaps: broken concrete and caked dirt in chunks of every size heaped loose, flat broken faces tilted every
    way, dark gaps between, grit in the gaps."""
    ppf = n / feet
    base = 0.06 * wnoise(n, 4, 3, 2201) - 0.08
    top = np.full((n, n), -1.0, np.float32)
    rough = np.full((n, n), 0.92, np.float32)
    for count, r, seed in ((420, 0.5, 2202), (2600, 0.22, 2203), (11000, 0.1, 2204)):
        st, sr, sm = stones(n, ppf, count, (r, 0.35), seed, None, flat=0.75, embed=0.45, rng_rough=(0.86, 0.94),
                            lobes=(0.14, 0.08), elong=(0.6, 0.35))
        st = np.where(sm > 0, st, -1.0)
        win = st > top
        top = np.where(win, st, top)
        rough = np.where(win, sr, rough)
    h = np.maximum(base, base * 0.3 + top) + 0.004 * wnoise(n, 64, 2, 2205)
    ao = cavity_ao(h, 6, 0.08, 0.6, floor=0.4)
    return save_ground("RUBBLE", h, ao, rough, ppf, relief=1.4)


def asphalt(n=256, feet=8.0):
    """The road: worn asphalt, its stone aggregate standing a little proud of the binder with their tops worn flat,
    a slow wave in it and a few hairline cracks."""
    ppf = n / feet
    agg = wnoise(n, 72, 2, 2301)
    tops = np.minimum(agg, 0.7)
    wave = 0.01 * wnoise(n, 3, 3, 2302)
    f1, f2, _ = worley(n, 3, 2303, 0.9, warp=0.8, warp_cells=6, warp_seed=2304)
    crack = (1.0 - pg.smoothstep(0.0, 0.02, f2 - f1)) * pg.smoothstep(0.0, 0.8, wnoise(n, 4, 2, 2305))
    h = wave + 0.006 * tops + 0.0015 * wnoise(n, 128, 1, 2306) - 0.01 * crack
    ao = np.clip(1.0 - 0.12 * pg.smoothstep(0.0, -1.5, agg) - 0.4 * crack, 0.5, 1.0)
    rough = 0.82 - 0.08 * pg.smoothstep(0.3, 0.7, agg) + 0.06 * crack
    return save_ground("ASPHALT", h, ao, rough, ppf, relief=2.0)


def grass(n=256, feet=16.0):
    """The hills round the yard: rough grass in soft tussocks, combed every way, little bare earth."""
    ppf = n / feet
    cover = pg.smoothstep(-1.2, 0.2, wnoise(n, 5, 3, 2401))
    f1, f2, idx = worley(n, 16, 2402, 0.9, warp=0.6, warp_cells=6, warp_seed=2403)
    lift = np.random.default_rng(2404).random(16 * 16).astype(np.float32)[idx]
    tuss = np.exp(-(f1 / 0.5) ** 2) * (0.5 + 0.5 * lift)
    blades = matted(n, 2.0, 8.0, 2405, field_cells=6, sigma=0.4)
    mat = cover * (0.035 * tuss + 0.01 * blades * (0.6 + 0.4 * tuss))
    base = 0.05 * wnoise(n, 4, 3, 2406) + 0.012 * wnoise(n, 12, 2, 2407)
    h = base + mat
    ao = cavity_ao(h, 3, 0.03, 0.3, floor=0.7)
    rough = 0.93 - 0.04 * cover * tuss
    return save_ground("GRASS", h, ao, rough, ppf, relief=2.0)


def dirt(n=256, feet=8.0):
    """Soft brown dirt: lumpy, loose crumbs and small clods, a pebble here and there."""
    ppf = n / feet
    base = 0.025 * wnoise(n, 4, 3, 2501) + 0.008 * wnoise(n, 14, 2, 2502)
    cl, crough, cmask = stones(n, ppf, 320, (0.05, 0.4), 2503, None, flat=0.7, embed=0.4, rng_rough=(0.9, 0.96),
                               lobes=(0.2, 0.1))
    crumb = 0.003 * wnoise(n, 64, 2, 2504)
    h = base + 0.35 * cl + crumb
    ao = cavity_ao(h, 4, 0.02, 0.3, floor=0.6)
    rough = 0.93 * (1 - cmask) + crough * cmask
    return save_ground("DIRT", h, ao, rough, ppf, relief=2.0)


RAILS = ((16.5, 19.0), (44.9, 47.2))
SLEEPERS = ((8.5, 16.7), (27.4, 36.0), (46.3, 54.9))


def rail(n=512):
    """A railway across the tile (JK8TK100, JK8RTR00/01): rounded steel rails, their heads polished by wheels, on tie
    plates on timber sleepers with the grain along them, in a bed of angular ballast, packed dirt either side. Measured
    by eye in the tiles' own 64 texels: the rails at rows 16.5-19 and 44.9-47.2 (RAILS), three sleepers at columns
    8.5-16.7, 27.4-36.0 and 46.3-54.9 (SLEEPERS) running rows 8 to 55, ballast from about row 6 to row 57."""
    p = shown(n)
    tpx = n // 64
    ppf = p / CELL_FT
    ft = CELL_FT / SHOWN  # a texel in feet
    # texel coordinates of the shown field (texel 2 at its origin)
    t = (np.arange(p, dtype=np.float32) + 0.5) / tpx + 2.0
    tx, ty = np.meshgrid(t, t)
    u = (np.arange(p, dtype=np.float32) + 0.5) / p
    uu, vv = np.meshgrid(u, u)
    edge_top = 6.0 + 1.5 * (pnoise_at(uu, vv * 0 + 0.1, 12, 1, 2601, 2) - 0.5) * 2
    edge_bot = 57.0 + 1.5 * (pnoise_at(uu, vv * 0 + 0.6, 12, 1, 2602, 2) - 0.5) * 2
    bed = sstep(edge_top - 1.0, edge_top + 1.0, ty) * sstep(edge_bot + 1.0, edge_bot - 1.0, ty)
    # dirt either side, a little below the ballast
    dirt_h = -0.08 + 0.02 * wnoise(p, 8, 3, 2603) + 0.004 * wnoise(p, 48, 2, 2604)
    # ballast
    bst, brough, bmask = stones(p, ppf, 7000, (0.22, 0.3), 2605, bed, flat=0.55, embed=0.6, rng_rough=(0.8, 0.9),
                                lobes=(0.2, 0.1), elong=(0.6, 0.35))
    ballast = -0.05 + bst + 0.01 * wnoise(p, 10, 2, 2606)
    h = dirt_h * (1 - bed) + np.maximum(ballast, dirt_h) * bed
    rough = 0.92 * (1 - bed) + (0.9 * (1 - bmask) + brough * bmask) * bed
    metal = np.zeros_like(h)
    ao = np.minimum(cavity_ao(h, 3 * tpx // 2, 0.08, 0.5, wrap=True, floor=0.45), 1.0)
    # sleepers: rounded edges, grain along them (rows), checks
    sl = np.zeros_like(h)
    for x0, x1 in SLEEPERS:
        inx = pg.smoothstep(x0, x0 + 0.6, tx) * pg.smoothstep(x1, x1 - 0.6, tx)
        iny = pg.smoothstep(8.0, 8.6, ty) * pg.smoothstep(55.0, 54.4, ty)
        sl = np.maximum(sl, inx * iny)
    grain = unit(pnoise_at(uu, vv, 40, 3, 2607, 2)) * 0.012 + unit(pnoise_at(uu, vv, 90, 6, 2608, 1)) * 0.006
    checks = (1.0 - pg.smoothstep(0.0, 0.25, np.abs(unit(pnoise_at(uu, vv, 14, 1, 2609, 2))))) * \
        pg.smoothstep(0.4, 1.2, unit(pnoise_at(uu, vv, 3, 4, 2610, 2)))
    sleeper_h = 0.22 + grain - 0.03 * checks
    h = np.where(sl > 0, h * (1 - sl) + np.maximum(sleeper_h, h) * sl, h)
    rough = rough * (1 - sl) + (0.84 + 0.06 * checks) * sl
    ao = ao * (1 - sl) + (1.0 - 0.35 * checks) * sl
    # tie plates under the rails, on the sleepers
    plate = np.zeros_like(h)
    for y0, y1 in RAILS:
        iny = pg.smoothstep(y0 - 2.2, y0 - 1.8, ty) * pg.smoothstep(y1 + 2.2, y1 + 1.8, ty)
        for x0, x1 in SLEEPERS:
            inx = pg.smoothstep(x0 + 0.6, x0 + 1.0, tx) * pg.smoothstep(x1 - 0.6, x1 - 1.0, tx)
            plate = np.maximum(plate, iny * inx)
    h = h + 0.05 * plate
    rough = rough * (1 - plate) + 0.6 * plate
    metal = np.maximum(metal, 0.5 * plate)
    # rails: a rounded head on a web, steel; the running band on top polished
    for y0, y1 in RAILS:
        c = 0.5 * (y0 + y1)
        hw = 0.5 * (y1 - y0) + 0.3
        d = np.abs(ty - c) / hw
        head = np.sqrt(np.clip(1.0 - d * d, 0.0, 1.0))
        rail_mask = pg.smoothstep(1.0, 0.85, d)
        rail_h = 0.62 + 0.12 * head
        h = np.where(rail_mask > 0, h * (1 - rail_mask) + np.maximum(rail_h, h) * rail_mask, h)
        band = pg.smoothstep(0.55, 0.3, d)
        rough = rough * (1 - rail_mask) + (0.62 * (1 - band) + 0.3 * band) * rail_mask
        metal = metal * (1 - rail_mask) + (0.45 * (1 - band) + 0.85 * band) * rail_mask
        ao = ao * (1 - rail_mask) + 1.0 * rail_mask
        # shadow along the foot of the rail
        foot = pg.smoothstep(2.4, 1.0, d) * (1 - rail_mask)
        ao = ao * (1.0 - 0.3 * foot)
    h, ao, rough, metal = (tile_wrap(f, n) for f in (h, ao, rough, metal))
    return save_ground("RAIL", h, ao, rough, ppf, wrap=False, relief=1.0, metal=metal)


def main():
    os.makedirs(MAPS, exist_ok=True)
    for f in os.listdir(MAPS):
        os.remove(os.path.join(MAPS, f))
    written = []
    for fn in (office, pickup, bus, screen, snack, fence_strip, banners, fence1, fence8, barrel, crushed, tyre_stack):
        written += fn()
    written += corrugated_fence("8BFENCE3", 181, galvanized=True)
    written += corrugated_fence("8BFENCE4", 183, galvanized=False)
    for fn in (hardpan, rubble, asphalt, grass, dirt, rail):
        written += fn()
    print("\n".join(written))


if __name__ == "__main__":
    main()
