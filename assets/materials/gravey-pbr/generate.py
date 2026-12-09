#!/usr/bin/env python3
"""Clean-room PBR maps for the stock graveyard track GRAVEY (brick gate columns, wrought iron gate and fence, stone
mausoleum, sandstone tomb, obelisk spire, granite headstones, lacquered coffins, checkpoint markers and dead trees; the
textures live in JUNK.POD).

Every map is built from coordinates, procedural shapes and seeded noise (docs/PBR_MATERIALS.md). No game file is read:
the rectangles, polygons and lines below were measured by eye on the stock sheets, in their own 256x256 pixels.
Inscriptions, numbers and carved ornaments stay flat so the stock art reads as painted.

    python3 assets/materials/gravey-pbr/generate.py
"""

import os
import sys

import numpy as np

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


def main():
    os.makedirs(MAPS, exist_ok=True)
    for f in os.listdir(MAPS):
        os.remove(os.path.join(MAPS, f))
    written = []
    for fn in (column, mausoleum, tomb, spire, coffin, marker, fence, gate, dead_tree, headstone):
        written += fn()
    print("\n".join(written))


if __name__ == "__main__":
    main()
