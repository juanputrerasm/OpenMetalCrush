#!/usr/bin/env python3
"""Clean-room PBR maps for the stock graveyard track GRAVEY (brick gate columns, wrought iron gate and fence, stone
mausoleum, sandstone tomb, obelisk spire, granite headstones, lacquered coffins, checkpoint markers and dead trees; the
textures live in JUNK.POD), and its ground: dead turf, the gravelled lanes and the turned soil of the trench banks.

Every map is built from coordinates, procedural shapes and seeded noise (docs/PBR_MATERIALS.md). No game file is read:
the rectangles, polygons and lines below were measured by eye on the stock sheets, in their own 256x256 pixels.
Inscriptions, numbers and carved ornaments stay flat so the stock art reads as painted. The ground's maps were judged
by eye in renders at game distance; pack.json's terrain rules name the tiles and kinds they go on.

    python3 assets/materials/gravey-pbr/generate.py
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


def stone(s, m, seed, rough=0.86, relief=0.09, pits=0.06, ao=0.96):
    """Weathered dressed stone: broad erosion, fine grain and a few pits."""
    broad = s.noise(7, 3, seed)
    fine = s.noise(30, 2, seed + 5)
    pit = pg.smoothstep(0.76, 0.88, s.noise(40, 2, seed + 9))
    s.paint(m, rough=rough + 0.05 * (broad - 0.5), metal=0.0, cc=0.0, ao=ao - 0.06 * broad)
    s.paint(m, add_height=relief * (0.6 * broad + 0.4 * fine) - pits * pit)
    s.occlude(m * pit, 0.12)


def iron(s, m, seed, rough=0.6, metal=0.55):
    """Wrought iron with a skin of rust."""
    n = s.noise(16, 3, seed)
    s.paint(m, rough=rough + 0.12 * (n - 0.5), metal=metal - 0.12 * n, cc=0.0, ao=0.95)


def hjoint(s, y, x0, x1, width=1.0, depth=0.3, ao=0.45):
    g = pg.seam(np.abs(s.yy - y), width) * s.rect(x0, y - 4, x1, y + 4)
    s.paint(g, add_height=-depth)
    s.occlude(g, ao)


def vjoint(s, x, y0, y1, width=1.0, depth=0.3, ao=0.45):
    g = pg.seam(np.abs(s.xx - x), width) * s.rect(x - 4, y0, x + 4, y1)
    s.paint(g, add_height=-depth)
    s.occlude(g, ao)


def ledge(s, y0, y1, x0, x1, rise=0.35, round_=True):
    """A horizontal moulding projecting from the face (rounded or square), with a shadow under it."""
    m = s.rect(x0, y0, x1, y1, feather=0.6)
    if round_:
        prof = pg.cylinder(np.clip((s.yy - (y0 + y1) * 0.5) / ((y1 - y0) * 0.5 + 0.5), -1, 1))
    else:
        prof = 1.0
    s.paint(m, add_height=rise * prof)
    under = s.rect(x0, y1, x1, y1 + 2.5, feather=0.8)
    s.occlude(under, 0.35)


def recess(s, x0, y0, x1, y1, depth=0.3, bevel=2.0, ao=0.5):
    m = s.rect(x0, y0, x1, y1)
    d = np.minimum(np.minimum(s.xx - x0, x1 - s.xx), np.minimum(s.yy - y0, y1 - s.yy))
    s.paint(m, add_height=-depth * pg.smoothstep(0.0, bevel, d))
    s.occlude(m * pg.smoothstep(bevel * 2.5, 0.0, d), 1.0 - ao)


def bar(s, x0, y0, x1, y1, r, rise=0.4):
    """A round bar from (x0, y0) to (x1, y1), `r` stock pixels thick: a cylinder in the height field."""
    dx, dy = x1 - x0, y1 - y0
    t = np.clip(((s.xx - x0) * dx + (s.yy - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0.0, 1.0)
    d = np.hypot(s.xx - (x0 + t * dx), s.yy - (y0 + t * dy))
    prof = pg.cylinder(np.clip(d / (r + 0.4), 0.0, 1.0))
    s.height = np.maximum(s.height, rise * prof)
    return pg.smoothstep(r + 0.6, r - 0.2, d)


def dome(s, cx, cy, rx, ry, rise=0.45):
    e = np.sqrt(((s.xx - cx) / rx) ** 2 + ((s.yy - cy) / ry) ** 2)
    s.height = np.maximum(s.height, rise * pg.cylinder(np.clip(e, 0, 1)))
    return pg.smoothstep(1.1, 0.9, e)


def inset_poly(pts, d):
    """A convex polygon (clockwise in image space) moved `d` stock pixels inward along every edge."""
    pts = np.asarray(pts, np.float64)
    n = len(pts)
    c = pts.mean(axis=0)
    lines = []
    for i in range(n):
        a, b = pts[i], pts[(i + 1) % n]
        e = b - a
        nrm = np.array([-e[1], e[0]]) / np.hypot(*e)
        if np.dot(c - a, nrm) < 0:
            nrm = -nrm
        lines.append((a + nrm * d, e))
    out = []
    for i in range(n):
        (p1, e1), (p2, e2) = lines[i - 1], lines[i]
        m = np.array([[e1[0], -e2[0]], [e1[1], -e2[1]]])
        t = np.linalg.solve(m, p2 - p1)
        out.append(tuple(p1 + e1 * t[0]))
    return out


# ---------------------------------------------------------------------------------------------------------------------
# Sheets


def column():
    """GYCOLM: dark old brick of the gate columns (course joints, chipped faces) and a limestone cap slab."""
    s = pg.Surface(512, ref=256, rough=0.9)
    brick = s.rect(0, 0, 256, 216)
    chips = s.noise(18, 3, 11)
    s.paint(brick, rough=0.88 + 0.05 * (chips - 0.5), metal=0.0, cc=0.0, ao=0.95)
    s.paint(brick, add_height=0.14 * chips + 0.05 * s.noise(48, 2, 13))
    for k in range(20):
        y = 10.6 + 11.2 * k
        if y < 214:
            hjoint(s, y, 0, 256, width=1.1, depth=0.24, ao=0.4)
    s.occlude(brick * pg.smoothstep(0.62, 0.8, chips), 0.15)
    cap = s.rect(0, 218, 88, 256)
    stone(s, cap, 15, rough=0.76, relief=0.07)
    s.paint(s.rect(0, 218, 88, 221, feather=0.6), add_height=0.2)
    s.occlude(s.rect(0, 215, 88, 218.5, feather=0.6), 0.5)
    return s.save(MAPS, "GYCOLM", strength=2.4)


def mausoleum():
    """GYMOS: dressed stone mausoleum: pediment, pilasters, coursed blocks, door frames and iron doors."""
    s = pg.Surface(512, ref=256, rough=0.88)
    allm = np.maximum(s.rect(0, 0, 165, 128), np.maximum(s.rect(165, 0, 256, 92), s.rect(0, 130, 196, 256)))
    allm = np.maximum(allm, s.rect(196, 94, 226, 212))
    stone(s, allm, 21, rough=0.86, relief=0.08)

    # Upper facade.
    ped = s.poly([(12, 18), (84, 3), (152, 18)])
    s.paint(ped, add_height=0.12)
    ledge(s, 18, 22, 10, 154, rise=0.3)
    for x0, x1 in ((0, 11), (152, 164)):
        s.paint(s.rect(x0, 12, x1, 128, feather=0.6), add_height=0.22)
        for y in (52, 76, 100):
            hjoint(s, y, x0, x1, width=0.9)
    for y in (44.0, 84.0, 101.0):
        hjoint(s, y, 11, 38)
        hjoint(s, y, 128, 152)
    hjoint(s, 44.0, 38, 128)
    door_frame(s, 38, 58, 128, 128, 44, 64, 122)

    # Right block field.
    for y in (16.0, 32.0, 47.0, 62.0, 78.0):
        hjoint(s, y, 166, 256)
    rows = [(0, 16, (190, 230)), (16, 32, (210, 250)), (32, 47, (190, 230)), (47, 62, (175, 215)), (62, 78, (205, 245)),
            (78, 92, (190, 230))]
    for y0, y1, xs in rows:
        for x in xs:
            vjoint(s, x, y0, y1)
    vjoint(s, 166.0, 0, 92, width=1.3, depth=0.4)

    # Side column.
    for y in (110.0, 134.0, 158.0, 182.0, 206.0):
        hjoint(s, y, 196, 226)

    # Lower facade.
    ledge(s, 130, 136, 0, 196, rise=0.3)
    for x0, x1 in ((0, 12), (184, 196)):
        s.paint(s.rect(x0, 144, x1, 256, feather=0.6), add_height=0.22)
        for y in (172, 200, 230):
            hjoint(s, y, x0, x1, width=0.9)
    for y in (148.0, 172.0):
        hjoint(s, y, 12, 184)
    for y in (200.0, 214.0, 230.0):
        hjoint(s, y, 12, 44)
        hjoint(s, y, 152, 184)
    door_frame(s, 44, 186, 152, 256, 52, 192, 144)

    slab = s.rect(196, 212, 256, 256)
    stone(s, slab, 23, rough=0.74, relief=0.05)
    return s.save(MAPS, "GYMOS", strength=2.4)


def door_frame(s, x0, y0, x1, y1, jx0, ly1, jx1):
    """Lintel and jambs standing proud of the wall around a recessed iron double door."""
    frame = s.rect(x0, y0, x1, y1, feather=0.6)
    s.paint(frame, add_height=0.3)
    door = s.rect(jx0, ly1, jx1, y1, feather=0.6)
    iron(s, door, x0 + 31, rough=0.62, metal=0.45)
    s.paint(door, height=-0.35)
    s.occlude(door * pg.smoothstep(ly1 + 10.0, ly1, s.yy), 0.4)
    mid = (jx0 + jx1) * 0.5
    vjoint(s, mid, ly1, y1, width=1.0, depth=0.25, ao=0.55)
    for cx0, cx1 in ((jx0 + 4, mid - 3), (mid + 3, jx1 - 4)):
        panel = np.clip(s.rect(cx0, ly1 + 5, cx1, y1 - 3, feather=0.6) - s.rect(cx0 + 2, ly1 + 7, cx1 - 2, y1 - 5, feather=0.6), 0, 1)
        s.paint(panel, add_height=0.12)


def tomb():
    """TOMB1: weathered sandstone tomb: carved crest, mouldings, inscription face (flat), sunken plaque, plinth."""
    s = pg.Surface(512, ref=256, rough=0.88)
    allm = s.rect(0, 0, 256, 256)
    stone(s, allm, 31, rough=0.88, relief=0.08)
    calm = np.maximum(s.rect(10, 78, 186, 156, feather=3.0), s.rect(40, 8, 170, 56, feather=3.0))
    s.height *= 1.0 - 0.75 * calm
    for x0, x1 in ((0, 196), (198, 256)):
        ledge(s, 57, 64, x0, x1, rise=0.35)
        recess(s, x0, 64, x1, 76, depth=0.12, bevel=1.5, ao=0.75)
        ledge(s, 157, 166, x0, x1, rise=0.4)
        ledge(s, 199, 210, x0, x1, rise=0.38, round_=False)
    recess(s, 14, 168, 180, 200, depth=0.28, bevel=2.0, ao=0.6)
    plinth = s.rect(0, 210, 256, 256)
    stone(s, plinth, 33, rough=0.92, relief=0.16, pits=0.12)
    s.paint(s.rect(196, 0, 198.5, 256, feather=0.4), height=-0.5, ao=0.4, rough=0.9)
    return s.save(MAPS, "TOMB1", strength=2.4)


def spire():
    """SPIRE: limestone obelisk base mouldings (ornament flat), marble shaft and slab."""
    s = pg.Surface(512, ref=256, rough=0.84)
    base = s.rect(0, 0, 205, 216)
    stone(s, base, 41, rough=0.8, relief=0.07)
    calm = s.rect(58, 14, 150, 38, feather=3.0)
    s.height *= 1.0 - 0.8 * calm
    ledge(s, 0, 10, 0, 205, rise=0.3, round_=False)
    recess(s, 0, 10, 205, 40, depth=0.1, bevel=1.5, ao=0.8)
    ledge(s, 40, 50, 0, 205, rise=0.45)
    s.occlude(s.rect(0, 50, 205, 58, feather=1.5), 0.25)
    ledge(s, 118, 124, 0, 205, rise=0.28, round_=False)
    hjoint(s, 131.0, 0, 205, width=2.0, depth=0.25)
    ledge(s, 134, 145, 0, 205, rise=0.4)
    ledge(s, 150, 160, 0, 205, rise=0.3, round_=False)
    s.paint(s.rect(0, 205, 205, 216), rough=0.9)
    marble = np.maximum(s.rect(206, 0, 256, 256), s.rect(0, 218, 88, 256))
    veins = s.noise(5, 4, 43)
    s.paint(marble, rough=0.42 + 0.1 * veins, metal=0.0, cc=0.12, ao=0.97, height=0.03 * veins)
    ledge(s, 0, 14, 206, 256, rise=0.3, round_=False)
    s.paint(s.rect(204, 0, 206.5, 256, feather=0.4), height=-0.4, ao=0.45)
    return s.save(MAPS, "SPIRE", strength=2.4)


def coffin():
    """COFFIN: lacquered dark wood coffin: hexagonal lid mouldings, brass handles, brass-ringed foot band."""
    s = pg.Surface(512, ref=256, rough=0.45)
    allm = s.rect(0, 0, 256, 256)
    grain = pg.fbm(512, 512, 4, 40, 3, 51)
    s.paint(allm, rough=0.36 + 0.06 * grain, metal=0.0, cc=0.55, ao=0.97, height=0.05 * grain)
    lid = [(70, 4), (128, 4), (150, 62), (124, 198), (74, 198), (54, 62)]
    p0 = s.poly(lid)
    p1 = s.poly(inset_poly(lid, 3.0))
    p2 = s.poly(inset_poly(lid, 6.0))
    p3 = s.poly(inset_poly(lid, 9.0))
    p4 = s.poly(inset_poly(lid, 12.0))
    s.paint(pg.box_blur(p0, 1), add_height=0.12)
    s.paint(pg.box_blur(np.clip(p0 - p1, 0, 1), 1), add_height=0.2)
    s.paint(pg.box_blur(np.clip(p2 - p3, 0, 1), 1), add_height=-0.12)
    s.paint(pg.box_blur(p4, 1), add_height=0.1)
    s.occlude(np.clip(p2 - p3, 0, 1), 0.3)
    s.occlude(np.clip(s.poly(inset_poly(lid, -2.0)) - p0, 0, 1), 0.35)
    for y0, y1 in ((12, 36), (150, 172)):
        h = s.rect(21, y0, 27, y1, feather=0.5)
        s.paint(h, rough=0.28, metal=0.92, cc=0.1)
        bar(s, 24.0, y0 + 2.0, 24.0, y1 - 2.0, 2.4, rise=0.55)
        s.occlude(s.rect(18, y0 - 1, 30, y1 + 1, feather=1.0) * (1 - h), 0.3)
    band = s.rect(0, 202, 150, 256)
    s.paint(band, add_height=0.12)
    for y in (208.0, 246.0):
        strip = s.rect(0, y - 1.2, 150, y + 1.2, feather=0.4)
        s.paint(strip, rough=0.3, metal=0.9, cc=0.1, add_height=0.18)
    for k in range(10):
        cx = 14.0 + 12.9 * k
        d = np.hypot((s.xx - cx) / 1.0, (s.yy - 226.0) / 0.8)
        ring = pg.smoothstep(6.4, 5.6, d) * pg.smoothstep(3.6, 4.4, d)
        s.paint(ring, rough=0.3, metal=0.9, cc=0.1, add_height=0.22)
    s.occlude(s.rect(0, 199, 150, 202.5, feather=0.6), 0.45)
    return s.save(MAPS, "COFFIN", strength=2.4)


def marker():
    """GYCHK1-5: checkpoint marker: iron coffin-shaped sign (number flat), sword guard, marble post, stone base."""
    s = pg.Surface(512, ref=256, rough=0.8)
    sign = [(62, 3), (140, 3), (153, 40), (132, 100), (70, 100), (48, 40)]
    p0 = s.poly(sign)
    iron(s, p0, 61, rough=0.5, metal=0.5)
    s.paint(pg.box_blur(p0, 1), add_height=0.25)
    rim = np.clip(p0 - s.poly(inset_poly(sign, 5.0)), 0, 1)
    s.paint(pg.box_blur(rim, 1), add_height=0.18)
    oval = s.ellipse(100.0, 31.0, 29.0, 21.0, feather=0.06)
    s.paint(oval, add_height=-0.15, rough=0.42)
    ring = s.ellipse(100.0, 31.0, 31.5, 23.5, feather=0.05) * (1 - oval)
    s.paint(ring, add_height=0.12, rough=0.4, metal=0.7)
    guard = s.poly([(0, 126), (40, 116), (70, 106), (100, 106), (132, 116), (172, 126), (132, 132), (100, 140), (70, 140), (40, 132)])
    iron(s, guard, 63, rough=0.45, metal=0.65)
    s.paint(pg.box_blur(guard, 1), add_height=0.22)
    bar(s, 2, 126, 86, 118, 2.2, rise=0.45)
    bar(s, 86, 118, 170, 126, 2.2, rise=0.45)
    lat = s.rect(72, 106, 100, 150)
    diag = np.minimum(np.abs(((s.xx - 86.0) + (s.yy - 106.0)) % 12.0 - 6.0), np.abs(((s.xx - 86.0) - (s.yy - 106.0)) % 12.0 - 6.0))
    s.paint(lat, add_height=0.3 * pg.smoothstep(2.0, 0.5, diag), rough=0.4, metal=0.7)
    post = s.rect(72, 140, 103, 222)
    veins = s.noise(6, 3, 65)
    s.paint(post, rough=0.4 + 0.08 * veins, metal=0.0, cc=0.15, ao=0.97)
    s.paint(post, height=0.3 * pg.cylinder(np.clip((s.xx - 87.5) / 15.5, -1, 1)))
    base = s.rect(40, 214, 132, 256)
    stone(s, base, 67, rough=0.82, relief=0.22, pits=0.1)
    return s.save(MAPS, "GYCHK", strength=2.4)


def fence():
    """GYFENC / GYMOGT: wrought iron railing: round bars with spear tips and finials, rails and posts."""
    s = pg.Surface(256, ref=256, rough=0.62)
    iron(s, s.rect(0, 0, 256, 256), 71)
    m = np.zeros_like(s.height)
    for k in range(23):
        x = 12.0 + 10.45 * k
        tall = k % 2 == 1
        top = 10.0 if tall else 18.0
        ball = 21.0 if tall else 33.0
        m = np.maximum(m, bar(s, x, top + 4.0, x, 250.0, 1.1, rise=0.35))
        tip = s.poly([(x - 2.2, top + 6.0), (x, top - 4.0), (x + 2.2, top + 6.0)])
        s.height = np.maximum(s.height, 0.3 * tip)
        m = np.maximum(m, dome(s, x, ball, 2.4, 2.8, rise=0.45))
    for y0, y1 in ((46.0, 51.0), (236.0, 242.0)):
        m = np.maximum(m, bar(s, 2.0, (y0 + y1) * 0.5, 254.0, (y0 + y1) * 0.5, (y1 - y0) * 0.5, rise=0.5))
    for x in (4.5, 250.5):
        m = np.maximum(m, bar(s, x, 44.0, x, 256.0, 2.6, rise=0.5))
    return s.save(MAPS, "GYFENC", strength=2.2)


def gate():
    """GYGATE: wrought iron gate leaf: round bars with tips, curved top rail, stiles, bottom rail, hinge blocks."""
    s = pg.Surface(256, ref=256, rough=0.62)
    iron(s, s.rect(0, 0, 256, 256), 81)
    curve = [(16, 121), (60, 118), (90, 108), (110, 96), (125, 84), (140, 70), (160, 62), (200, 56), (250, 54)]
    tops = {25: 92, 37: 86, 49: 92, 61: 84, 73: 92, 86: 74, 98: 82, 110: 62, 122: 70, 134: 44, 146: 44,
            158: 44, 171: 44, 183: 40, 195: 44, 207: 44, 219: 36, 232: 40}
    for x, top in tops.items():
        bar(s, float(x), float(top), float(x), 250.0, 1.1, rise=0.35)
        tip = s.poly([(x - 2.2, top + 2.0), (x, top - 8.0), (x + 2.2, top + 2.0)])
        s.height = np.maximum(s.height, 0.3 * tip)
        dome(s, float(x), top + 6.0, 2.4, 2.8, rise=0.45)
    for (x0, y0), (x1, y1) in zip(curve[:-1], curve[1:]):
        bar(s, x0, y0, x1, y1, 3.0, rise=0.55)
    bar(s, 14.0, 121.0, 70.0, 121.0, 3.0, rise=0.55)
    bar(s, 12.0, 237.0, 252.0, 237.0, 3.0, rise=0.55)
    bar(s, 14.0, 118.0, 14.0, 242.0, 2.4, rise=0.55)
    bar(s, 249.5, 50.0, 249.5, 242.0, 2.6, rise=0.55)
    for y0, y1 in ((133, 150), (208, 226)):
        blk = s.rect(2, y0, 14, y1, feather=0.6)
        s.height = np.maximum(s.height, 0.4 * blk)
    return s.save(MAPS, "GYGATE", strength=2.2)


def dead_tree():
    """DTREE, DTREE1-3: dry grey bark for the dead trees' trunks, limbs and twigs (the cut-out shapes are the art's)."""
    s = pg.Surface(256, ref=256, rough=0.88)
    fissure = pg.fbm(256, 256, 10, 3, 3, 91)
    knots = s.noise(24, 2, 93)
    s.paint(s.rect(0, 0, 256, 256), rough=0.86 + 0.06 * knots, metal=0.0, cc=0.0, ao=0.9 + 0.08 * fissure)
    s.paint(s.rect(0, 0, 256, 256), add_height=0.22 * fissure + 0.08 * knots)
    return s.save(MAPS, "DTREE", strength=2.0, wrap=True)


def headstone():
    """HSTONE: speckled granite of the headstones (tiling)."""
    s = pg.Surface(256, ref=256, rough=0.62)
    broad = s.noise(6, 3, 101)
    grain = s.noise(48, 2, 103)
    s.paint(s.rect(0, 0, 256, 256), rough=0.6 + 0.12 * broad + 0.06 * grain, metal=0.0, cc=0.06, ao=0.95)
    s.paint(s.rect(0, 0, 256, 256), add_height=0.1 * broad + 0.06 * grain)
    return s.save(MAPS, "HSTONE", strength=2.0, wrap=True)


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


def turf(n=512, feet=16.0):
    """Graveyard turf: dead grass in soft tussocks, combed one way in a patch and another in the next, over lumpy
    loam with bare earth between."""
    ppf = n / feet
    cover = pg.smoothstep(-0.6, 0.7, wnoise(n, 5, 3, 1101) + 0.5 * wnoise(n, 16, 2, 1109))
    f1, f2, idx = worley(n, 24, 1102, 0.9, warp=0.6, warp_cells=8, warp_seed=1110)
    lift = np.random.default_rng(1103).random(24 * 24).astype(np.float32)[idx]
    tuss = np.exp(-(f1 / 0.5) ** 2) * (0.5 + 0.5 * lift)
    blades = matted(n, 3.0, 12.0, 1104, field_cells=8, sigma=0.4)
    fine = wnoise(n, 96, 2, 1105)
    mat = cover * (0.03 * tuss + 0.008 * blades * (0.6 + 0.4 * tuss) + 0.003 * fine)
    hummock = pg.smoothstep(-0.4, 1.6, wnoise(n, 12, 2, 1112))
    base = 0.06 * hummock + 0.035 * wnoise(n, 4, 3, 1106) + 0.01 * wnoise(n, 14, 2, 1107)
    crumb = 0.004 * wnoise(n, 48, 2, 1111) * (1.0 - cover)
    h = base + mat + crumb
    ao = cavity_ao(h, 5, 0.03, 0.3, floor=0.7)
    rough = 0.94 - 0.05 * cover * tuss
    return save_ground("TURF", h, ao, rough, ppf, relief=2.0)


def path(n=512, feet=16.0):
    """The paths: earth packed hard by the trucks and gravel pressed into it, a few bigger stones."""
    ppf = n / feet
    base = 0.035 * wnoise(n, 6, 3, 1201) + 0.008 * wnoise(n, 20, 2, 1202)
    dens = np.clip(0.35 + 0.65 * pg.smoothstep(-1.0, 1.0, wnoise(n, 6, 3, 1203)), 0, 1)
    g, grough, gmask = stones(n, ppf, 900, (0.05, 0.3), 1204, dens, embed=0.4, rng_rough=(0.6, 0.72))
    m, mrough, mmask = stones(n, ppf, 300, (0.09, 0.3), 1207, dens, embed=0.35, rng_rough=(0.6, 0.72))
    g = np.maximum(g, m)
    grough = np.where(m >= g, mrough, grough)
    gmask = np.maximum(gmask, mmask)
    b, brough, bmask = stones(n, ppf, 120, (0.16, 0.3), 1205, None, embed=0.4, rng_rough=(0.62, 0.74))
    win = b > g
    top = np.maximum(g, b)
    srough = np.where(win, brough, grough)
    smask = np.maximum(gmask, bmask)
    h = base + 0.25 * top + 0.003 * wnoise(n, 64, 2, 1206)
    ao = cavity_ao(base, 6, 0.03, 0.3, floor=0.6)
    rough = 0.86 * (1 - smask) + srough * smask
    return save_ground("PATH", h, ao, rough, ppf, relief=3.0)


def soil(n=512):
    """Freshly turned grave soil on the trench's banks (a tile map, for they are steep): crumbly clods of loam of every
    size heaped loose, dark gaps between them."""
    p = shown(n)
    ppf = p / CELL_FT
    base = 0.05 * wnoise(p, 8, 3, 1305) - 0.04
    big, brough, bmask = stones(p, ppf, 900, (0.22, 0.35), 1301, None, flat=0.8, embed=0.55, rng_rough=(0.9, 0.96),
                                lobes=(0.18, 0.1), elong=(0.6, 0.35))
    mid, mrough, mmask = stones(p, ppf, 6000, (0.1, 0.45), 1302, None, flat=0.8, embed=0.6, rng_rough=(0.9, 0.96),
                                lobes=(0.2, 0.12), elong=(0.55, 0.4))
    top = np.maximum(big, mid)
    cl = np.maximum(bmask, mmask)
    crumb = 0.008 * wnoise(p, 80, 3, 1304) * (0.4 + 0.6 * cl)
    h = np.maximum(base, base * 0.3 + top) + crumb
    ao = cavity_ao(h, 4, 0.05, 0.6, floor=0.35)
    rough = 0.95 - 0.02 * cl
    h, ao, rough = (tile_wrap(f, n) for f in (h, ao, rough))
    return save_ground("SOIL", h, ao, rough, ppf, wrap=False, relief=2.0)


def main():
    os.makedirs(MAPS, exist_ok=True)
    for f in os.listdir(MAPS):
        os.remove(os.path.join(MAPS, f))
    written = []
    for fn in (column, mausoleum, tomb, spire, coffin, marker, fence, gate, dead_tree, headstone, turf, path, soil):
        written += fn()
    print("\n".join(written))


if __name__ == "__main__":
    main()
