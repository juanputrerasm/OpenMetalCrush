#!/usr/bin/env python3
"""Clean-room PBR maps for the stock arena track WAR (its checkpoint arches, pump house, pipes, ramps, guard arches and
spike stakes; the textures live in SNAKE.POD).

Every map is built from coordinates, procedural shapes and seeded noise (docs/PBR_MATERIALS.md). No game file is read:
the rectangles and ellipses below were measured by eye on the stock sheets, in their own 256x256 pixels.

    python3 assets/materials/war-pbr/generate.py
"""

import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")


# ---------------------------------------------------------------------------------------------------------------------
# Material painters (each blends one material into a mask of a Surface)


def concrete(s, m, seed, rough=0.86, relief=0.07, grime=0.0):
    """Cast concrete: broad trowel undulation, fine grit, a few pores; `grime` darkens AO and roughens."""
    broad = s.noise(8, 3, seed)
    fine = s.noise(36, 2, seed + 5)
    pores = pg.smoothstep(0.78, 0.9, s.noise(64, 2, seed + 9))
    s.paint(m, rough=rough + 0.05 * (broad - 0.5) + 0.04 * grime, metal=0.0, cc=0.0, ao=0.97 - 0.10 * grime * broad)
    s.paint(m, add_height=relief * (0.65 * broad + 0.35 * fine) - 0.07 * pores)
    s.occlude(m * pores, 0.1)


def rust(s, m, seed, metal=0.32, relief=0.22):
    """Corroded steel: flaking scale plates over pitted metal."""
    plates = s.noise(14, 4, seed)
    fine = s.noise(44, 2, seed + 3)
    flake = pg.smoothstep(0.52, 0.66, plates)
    s.paint(m, rough=0.78 + 0.12 * fine, metal=metal - 0.14 * flake, cc=0.0, ao=0.92 - 0.10 * (1.0 - flake))
    s.paint(m, add_height=relief * (0.7 * flake + 0.3 * fine))


def steel(s, m, seed, rough=0.48, metal=0.62, relief=0.03):
    """Weathered painted or bare steel plate."""
    n = s.noise(10, 3, seed)
    s.paint(m, rough=rough + 0.10 * (n - 0.5), metal=metal, cc=0.05, ao=0.96)
    s.paint(m, add_height=relief * n)


def hseam(s, y, x0, x1, width=1.2, depth=0.28, ao=0.45):
    """A horizontal panel joint groove at stock row `y` between x0 and x1."""
    g = pg.seam(np.abs(s.yy - y), width) * s.rect(x0, y - 4, x1, y + 4)
    s.paint(g, add_height=-depth)
    s.occlude(g, ao)


def vseam(s, x, y0, y1, width=1.2, depth=0.28, ao=0.45):
    g = pg.seam(np.abs(s.xx - x), width) * s.rect(x - 4, y0, x + 4, y1)
    s.paint(g, add_height=-depth)
    s.occlude(g, ao)


def slot(s, x0, y0, x1, y1, depth=0.55, lip=0.16, ao=0.28):
    """A recessed vent or slot with a pressed lip around it."""
    inner = s.rect(x0, y0, x1, y1, feather=0.7)
    outer = s.rect(x0 - 2.0, y0 - 2.0, x1 + 2.0, y1 + 2.0, feather=0.9)
    s.paint(np.clip(outer - inner, 0, 1), add_height=lip, rough=0.5, metal=0.55)
    s.paint(inner, height=-depth, ao=ao, rough=0.9, metal=0.1)


def louvre(s, x0, y0, x1, y1, period=5.0):
    """A louvred vent: angled slats in a frame."""
    m = s.rect(x0, y0, x1, y1, feather=0.6)
    slats = pg.louvers(s.yy - y0, period, duty=0.6)
    s.paint(m, height=-0.35 + 0.45 * slats, rough=0.55, metal=0.55, ao=0.45 + 0.45 * slats)
    frame = np.clip(s.rect(x0 - 2, y0 - 2, x1 + 2, y1 + 2, feather=0.8) - m, 0, 1)
    s.paint(frame, add_height=0.18, rough=0.5, metal=0.55)


def plaque(s, x0, y0, x1, y1, bevel=9.0, rise=0.38):
    """A sunken concrete panel inside a raised bevelled frame; the middle (lettering) stays flat."""
    inside = s.rect(x0, y0, x1, y1)
    d = np.minimum(np.minimum(s.xx - x0, x1 - s.xx), np.minimum(s.yy - y0, y1 - s.yy))
    prof = rise * (1.0 - pg.smoothstep(bevel * 0.45, bevel, d)) * pg.smoothstep(0.0, 1.6, d)
    s.paint(inside, height=prof)
    s.occlude(inside * pg.smoothstep(bevel * 1.6, bevel * 0.9, d) * pg.smoothstep(bevel * 0.5, bevel * 0.95, d), 0.25)
    # Keep the face calm where the painted number sits.
    return s.rect(x0 + bevel * 1.5, y0 + bevel * 1.5, x1 - bevel * 1.5, y1 - bevel * 1.5, feather=4.0)


def bolt(s, cx, cy, r, rise=0.45, rough=0.55, metal=0.6):
    d = np.hypot(s.xx - cx, s.yy - cy)
    dome = pg.cylinder(d / r)
    m = pg.smoothstep(r + 0.6, r - 0.4, d)
    s.paint(m, rough=rough, metal=metal)
    s.paint(m, add_height=rise * dome)
    s.occlude(pg.smoothstep(r + 1.6, r + 0.4, d) * (1 - m), 0.35)


def hole(s, cx, cy, rx, ry, depth=0.7, lip=0.0, ao=0.12):
    """A dark through-hole (painted black in the stock art): deep, rough, unlit, with an optional rolled flange."""
    e = np.sqrt(((s.xx - cx) / rx) ** 2 + ((s.yy - cy) / ry) ** 2)
    inner = pg.smoothstep(1.03, 0.93, e)
    if lip:
        ring = pg.smoothstep(1.35, 1.08, e) * (1.0 - inner)
        s.paint(ring, add_height=lip)
    s.paint(inner, height=-depth, rough=0.95, metal=0.0, cc=0.0, ao=ao)


def gap(s, x0, y0, x1, y1):
    """A dark shadow gap between panels of the sheet."""
    m = s.rect(x0, y0, x1, y1, feather=0.8)
    s.paint(m, height=-0.4, ao=0.45, rough=0.9, metal=0.0)


# ---------------------------------------------------------------------------------------------------------------------
# Sheets


def concrete_wall(s, x0, y0, x1, y1, vents, seams, seed, grime_from=None):
    m = s.rect(x0, y0, x1, y1)
    concrete(s, m, seed, grime=0.0)
    if grime_from is not None:
        g = m * pg.smoothstep(grime_from, y1, s.yy)
        s.paint(g, rough=0.92)
        s.occlude(g, 0.18)
    for y in seams:
        hseam(s, y, x0, x1)
    for v in vents:
        slot(s, *v)


def checkpoint_sheet(s, seed, number_layout):
    """TCHEK1/2/3/5: concrete wall, porthole hatch, rust strips, riveted plate, number plaque."""
    concrete_wall(s, 0, 0, 110, 148, [(26, 14, 42, 19), (76, 14, 92, 19)], [35, 105, 113, 128, 134], seed, grime_from=70)
    gap(s, 110, 0, 117, 150)

    # Porthole: a bright steel ring around a recessed rusted hatch with eight spokes.
    cx, cy = 163.0, 79.0
    eo = np.sqrt(((s.xx - cx) / 47.0) ** 2 + ((s.yy - cy) / 66.0) ** 2)
    ei = np.sqrt(((s.xx - cx) / 27.0) ** 2 + ((s.yy - cy) / 46.0) ** 2)
    cell = s.rect(117, 0, 216, 150)
    s.paint(cell * pg.smoothstep(0.98, 1.04, eo), height=-0.35, ao=0.5, rough=0.88, metal=0.1)
    ring = pg.smoothstep(1.03, 0.97, eo) * pg.smoothstep(0.97, 1.03, ei)
    t = np.clip((1.0 - eo) / np.maximum((1.0 - eo) + (ei - 1.0), 1e-3), 0.0, 1.0)
    steel(s, ring, seed + 11, rough=0.4, metal=0.78)
    s.paint(ring, height=0.12 + 0.34 * np.clip(np.sin(np.pi * t), 0.0, 1.0) ** 0.6)
    disk = pg.smoothstep(1.02, 0.96, ei)
    rust(s, disk, seed + 13, metal=0.36, relief=0.12)
    s.paint(disk, add_height=-0.18)
    s.occlude(disk * pg.smoothstep(0.75, 1.0, ei), 0.35)
    for k in range(8):
        a = k * np.pi / 4.0
        ex, ey = cx + 27.0 * np.cos(a), cy + 46.0 * np.sin(a)
        sp = pg.line(s.xx, s.yy, cx, cy, ex, ey, 3.2) * disk
        s.paint(sp, add_height=0.32, rough=0.5, metal=0.6)
    bolt(s, cx, cy, 4.5, rise=0.4)

    # Rust strips on the right.
    rust(s, s.rect(217, 0, 256, 75), seed + 17)
    rust(s, s.rect(217, 77, 256, 150), seed + 19)
    gap(s, 214, 0, 218, 150)
    hseam(s, 76, 216, 256, width=1.0, depth=0.35)
    gap(s, 0, 148, 256, 152)

    # Riveted steel plate with a dark slot.
    plate = s.rect(0, 152, 129, 256)
    steel(s, plate, seed + 23, rough=0.52, metal=0.58)
    for y in (160, 166, 244, 250):
        hseam(s, y, 0, 129, width=0.9, depth=0.18, ao=0.3)
    for y0, y1 in ((177, 191), (221, 235)):
        strap = s.rect(0, y0, 129, y1, feather=1.0)
        s.paint(strap, add_height=0.14)
        for x in (3, 32, 64, 103, 127):
            bolt(s, x, (y0 + y1) * 0.5, 4.2, rise=0.42, rough=0.6, metal=0.55)
    sl = np.maximum(s.rect(0, 196, 59, 216, feather=0.7), s.ellipse(59, 206, 10, 10, feather=0.08))
    s.paint(sl, height=-0.45, ao=0.28, rough=0.9, metal=0.1)

    # Number plaque.
    x0, y0, x1, y1 = number_layout
    face = plaque(s, x0, y0, x1, y1)
    concrete(s, s.rect(x0, y0, x1, y1) * (1.0 - face * 0.85), seed + 29)
    s.paint(face, rough=0.84)


def tchek(stem, seed):
    s = pg.Surface(512, ref=256, rough=0.86)
    checkpoint_sheet(s, seed, (131, 152, 256, 256))
    return s.save(MAPS, stem, strength=2.4)


def tchek4a():
    s = pg.Surface(512, ref=256, rough=0.86)
    concrete_wall(s, 0, 0, 127, 191, [(28, 18, 48, 26), (84, 18, 104, 26)], [48, 72, 165], 401, grime_from=90)
    gap(s, 0, 190, 128, 193)
    rust(s, s.rect(0, 193, 128, 223), 403)
    for cx in (24.0, 70.0, 110.0):
        hole(s, cx, 203.0, 15.5, 9.5, lip=0.18)
    gap(s, 0, 222, 128, 225)
    rust(s, s.rect(0, 225, 128, 256), 405)
    gap(s, 126, 0, 129, 256)
    for y0, y1 in ((0, 126), (128, 256)):
        face = plaque(s, 129, y0, 256, y1, bevel=10.0)
        concrete(s, s.rect(129, y0, 256, y1) * (1.0 - face * 0.85), 407 + y0)
        s.paint(face, rough=0.84)
    return s.save(MAPS, "TCHEK4A", strength=2.4)


def pmphaus2():
    s = pg.Surface(512, ref=256, rough=0.86)
    concrete_wall(s, 0, 0, 112, 172, [(26, 16, 42, 24), (76, 16, 92, 24)], [155, 165], 501)
    gap(s, 111, 0, 116, 172)
    strip = s.rect(116, 0, 128, 172)
    steel(s, strip, 503, rough=0.55, metal=0.55)
    s.paint(s.rect(116, 36, 128, 158, feather=0.8), add_height=0.22)
    for y in (42, 64, 82, 104, 126, 148):
        bolt(s, 120.0, y, 2.4, rise=0.35)
    concrete_wall(s, 128, 0, 224, 172, [], [155, 165], 505)
    louvre(s, 158, 28, 174, 55)
    louvre(s, 158, 100, 174, 126)
    pipe = pg.smoothstep(2.4, 1.2, np.abs(s.xx - 207.0)) * s.rect(200, 10, 214, 158)
    steel(s, pipe, 507, rough=0.5, metal=0.65)
    s.paint(pipe, add_height=0.4 * pg.cylinder((s.xx - 207.0) / 2.4))
    gap(s, 223, 0, 226, 172)
    rust(s, s.rect(226, 0, 256, 172), 509)
    gap(s, 0, 171, 256, 175)

    # Framed rusty hatch (bottom left).
    frame = s.rect(0, 175, 149, 256)
    steel(s, frame, 511, rough=0.6, metal=0.35)
    hatch = s.rect(10, 190, 130, 240, feather=1.0)
    rust(s, hatch, 513, relief=0.16)
    s.paint(hatch, add_height=-0.22)
    border = np.clip(s.rect(18, 196, 124, 234, feather=0.8) - s.rect(21, 199, 121, 231, feather=0.8), 0, 1)
    s.paint(border, add_height=0.16)
    s.occlude(np.clip(s.rect(8, 188, 132, 242, feather=1.0) - s.rect(12, 192, 128, 238, feather=1.0), 0, 1), 0.4)

    # Rusted corrugated sheet (bottom right).
    corr = s.rect(150, 175, 256, 256)
    rust(s, corr, 515, metal=0.35, relief=0.12)
    s.paint(corr, add_height=0.35 * pg.corrugation(s.xx - 152.0, 15.0))
    s.occlude(corr * (1.0 - pg.corrugation(s.xx - 152.0, 15.0)), 0.25)
    gap(s, 148, 175, 151, 256)
    return s.save(MAPS, "PMPHAUS2", strength=2.4)


def pipe():
    s = pg.Surface(512, ref=256, rough=0.86)
    concrete_wall(s, 0, 0, 126, 208, [(28, 18, 48, 26), (84, 18, 104, 26)], [48, 56, 104, 136, 184], 601, grime_from=80)
    rust(s, s.rect(0, 209, 126, 256), 603)
    hseam(s, 240, 0, 126, width=1.0, depth=0.3)
    gap(s, 0, 206, 127, 210)
    gap(s, 125, 0, 129, 256)
    concrete_wall(s, 129, 0, 256, 256, [(152, 20, 176, 30), (208, 20, 232, 30)], [228, 233], 605)
    s.paint(s.rect(129, 229, 256, 256), add_height=0.12)
    return s.save(MAPS, "PIPE", strength=2.4)


def tooth():
    s = pg.Surface(512, ref=256, rough=0.84)
    m = s.rect(0, 0, 256, 256)
    concrete(s, m, 701, relief=0.09, grime=0.6)
    hseam(s, 113, 0, 256, width=1.4, depth=0.3)
    for cx, cy in ((18, 24), (145, 24), (241, 24), (16, 220), (143, 220), (245, 222)):
        hole(s, cx, cy, 3.6, 6.0, depth=0.55, lip=0.1)
    return s.save(MAPS, "TOOTH", strength=2.4)


def grdarc1():
    s = pg.Surface(512, ref=256, rough=0.84)
    rust(s, s.rect(0, 0, 112, 256), 801, metal=0.34)
    gap(s, 112, 0, 122, 256)
    rust(s, s.rect(122, 0, 256, 256), 803, metal=0.34)
    for cy in (45.0, 126.0, 207.0):
        hole(s, 178.0, cy, 42.0, 39.0, depth=0.6, lip=0.24, ao=0.1)
    return s.save(MAPS, "GRDARC1", strength=2.2)


def stake(s, x0, x1, bands, seed, painted_white=False):
    """A sharpened stake log: weathered bark with horizontal lenticel dashes and painted red bands."""
    m = s.rect(x0, 0, x1, 256)
    u = (s.xx - (x0 + x1) * 0.5) / ((x1 - x0) * 0.5)
    n = s.noise(12, 3, seed)
    dashes = pg.smoothstep(0.62, 0.78, pg.fbm(s.size, s.h, 6, 64, 2, seed + 1)) if not painted_white else 0.0
    s.paint(m, rough=0.74 + 0.08 * n, metal=0.0, cc=0.0, ao=0.95)
    s.paint(m, add_height=0.08 * n - 0.18 * dashes + 0.10 * pg.cylinder(np.clip(u, -1, 1)))
    s.occlude(m * dashes, 0.3)
    if painted_white:
        s.paint(m, rough=0.6)
    for y0, y1 in bands:
        b = s.rect(x0, y0, x1, y1, feather=0.8)
        s.paint(b, rough=0.5, cc=0.15, add_height=0.06)
    top = m * pg.smoothstep(44.0, 10.0, s.yy)
    s.paint(top, rough=0.88)
    s.occlude(top, 0.2)


def base_slab(s, x0, x1, holes, seed):
    m = s.rect(x0, 0, x1, 256)
    concrete(s, m, seed, relief=0.08, grime=0.7)
    for cx, cy in holes:
        hole(s, cx, cy, 4.0, 4.0, depth=0.5, lip=0.12)


def lenspik():
    s = pg.Surface(512, ref=256, rough=0.84)
    stake(s, 0, 88, [(168, 178), (190, 200)], 901)
    gap(s, 88, 0, 96, 256)
    base_slab(s, 96, 256, [(112, 14), (236, 18), (112, 138), (236, 140), (112, 240), (236, 242)], 903)
    return s.save(MAPS, "LENSPIK", strength=2.2)


def lenspik2():
    s = pg.Surface(512, ref=256, rough=0.84)
    stake(s, 0, 72, [(170, 180), (192, 202)], 911)
    gap(s, 72, 0, 78, 256)
    base_slab(s, 78, 198, [(92, 16), (190, 20), (92, 142), (190, 146), (92, 246), (190, 248)], 913)
    gap(s, 197, 0, 204, 256)
    stake(s, 204, 256, [(160, 176), (186, 196)], 915, painted_white=True)
    hole(s, 224.0, 220.0, 11.0, 7.0, depth=0.6, lip=0.15)
    return s.save(MAPS, "LENSPIK2", strength=2.2)


def main():
    os.makedirs(MAPS, exist_ok=True)
    for f in os.listdir(MAPS):
        os.remove(os.path.join(MAPS, f))
    written = []
    written += tchek("TCHEK", 101)
    written += tchek4a()
    written += pmphaus2()
    written += pipe()
    written += tooth()
    written += grdarc1()
    written += lenspik()
    written += lenspik2()
    print("\n".join(written))


if __name__ == "__main__":
    main()
