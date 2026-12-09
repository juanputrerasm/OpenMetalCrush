#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Boogey Van truck (TRUCK\\BOOGEY.TRK), body sheets BOOGEY1 and BOOGEY2.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py): this script
reads no game file. Regions were measured by eye on the stock 256x256 sheets and are written below in stock pixels
(origin top left). Artwork areas (the side logo panels and the hood eyes, airbrushed under the clear) stay plain
flat paint, so the stock diffuse shows through untouched.

Materials follow the real truck of the era: a painted fiberglass body in solid gloss colour under a deep clear coat
(no metallic flake), painted steel tube frames and push bar, a black grille in a painted silver surround, clear
headlamps, tinted glazing, and real chrome only on the shocks.

    python3 assets/materials/boogey-pbr/generate.py

BOOGEY1: one van side (windows, door seams, lettering panel), the rear wheel-well frame, the front wheel-well
shocks, the hood, the rear doors with their window, tail lamps and a painted silver handle.
BOOGEY2: the other van side, the lower skirt with its open frame, the grille strip (headlights, amber markers,
black grille in a silver surround), the windshield, the push bar, the rear frame cross-member, the ribbed roof and
spare frame parts.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import pbrgen as pg  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
MAPS = os.path.join(HERE, "maps")
SIZE = 512

HEADLAMP = (1.0, 0.93, 0.78)
AMBER = (1.0, 0.55, 0.10)
TAIL_RED = (0.95, 0.10, 0.05)

PAINT = dict(rough=0.19, metal=0.03, cc=0.95)  # solid gloss colour under a deep clear coat
CHASSIS = dict(rough=0.36, metal=0.05, cc=0.6)  # painted steel tubes, frames and push bar
SILVER = dict(rough=0.31, metal=0.50, cc=0.85)  # painted silver trim, not mirror chrome


# ---------------------------------------------------------------------------------------------------------------------
# Painting helpers (stock pixel coordinates)


def seg_dist(s, x0, y0, x1, y1):
    dx, dy = x1 - x0, y1 - y0
    t = np.clip(((s.xx - x0) * dx + (s.yy - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0.0, 1.0)
    return np.hypot(s.xx - (x0 + t * dx), s.yy - (y0 + t * dy))


def paint(s, mask, seed, rough=PAINT["rough"], metal=PAINT["metal"], cc=PAINT["cc"], ao=0.97):
    """Solid gloss paint under clear: a faint roughness variation (+-0.02), no metallic flake, no relief."""
    n = s.noise(40, octaves=2, seed=seed) - 0.5
    s.paint(mask, rough=rough + 0.04 * n, metal=metal, cc=cc, ao=ao, height=0.0)


def glass(s, outer, inner):
    """Tinted glass set in a raised rubber gasket (outer and inner outlines as polygons)."""
    mo = pg.box_blur(s.poly(outer), 1)
    mi = pg.box_blur(s.poly(inner), 1)
    gasket = np.clip(mo - mi, 0.0, 1.0)
    s.paint(gasket, rough=0.82, metal=0.0, cc=0.04, ao=0.70, height=0.14)
    s.paint(mi, rough=0.06, metal=0.04, cc=0.98, ao=0.96, height=-0.08)


def trim_line(s, x0, y0, x1, y1, width, rough=0.55, metal=0.0, cc=0.25, height=-0.02):
    """A narrow black pillar or divider strip across glass."""
    m = pg.smoothstep(width * 0.5 + 0.4, width * 0.5 - 0.3, seg_dist(s, x0, y0, x1, y1))
    s.paint(m, rough=rough, metal=metal, cc=cc, ao=0.80, height=height)


def tube(s, x0, y0, x1, y1, r, rough, metal, cc=0.04, base=0.0, amp=0.40):
    """A round bar from (x0, y0) to (x1, y1) of radius r: frame tubes, shocks, roll bars."""
    d = seg_dist(s, x0, y0, x1, y1)
    m = pg.smoothstep(r + 0.6, r - 0.2, d)
    prof = pg.cylinder(d / r)
    s.paint(m, rough=rough, metal=metal, cc=cc, ao=0.62 + 0.36 * prof, height=base + amp * prof)


def cavity(s, mask, ao=0.36, rough=0.88, metal=0.05):
    """Wheel wells and open frame seen into: dark, matte, no clearcoat."""
    s.paint(mask, rough=rough, metal=metal, cc=0.0, ao=ao, height=0.0)


def seam(s, x0, y0, x1, y1, depth=0.24, width=0.75, ao=0.30):
    """A panel or door seam: a narrow groove that also darkens occlusion."""
    g = pg.seam(seg_dist(s, x0, y0, x1, y1), width)
    s.height -= depth * g
    s.occlude(g, ao)


def crease(s, pts, amp=0.10, width=1.6):
    """A soft raised character line along a polyline."""
    d = np.full_like(s.xx, 1e9)
    for (x0, y0), (x1, y1) in zip(pts[:-1], pts[1:]):
        d = np.minimum(d, seg_dist(s, x0, y0, x1, y1))
    s.height += amp * np.exp(-((d / width) ** 2))


def lamp(s, mask, color, glow=0.85, axis="y", period=2.2, base=0.08):
    """A fluted plastic lamp lens, glowing at night."""
    coord = s.yy if axis == "y" else s.xx
    flutes = 0.5 + 0.5 * np.sin(coord * (2.0 * np.pi / period))
    s.paint(mask, rough=0.07, metal=0.02, cc=1.0, ao=0.95, height=base + 0.06 * flutes)
    e = np.asarray(color, np.float32)[None, None, :] * (glow * (0.82 + 0.18 * flutes))[..., None]
    s.paint(mask, emissive=e)


def silver(s, mask, height=None):
    """Painted silver trim: bright but not a mirror."""
    s.paint(mask, ao=0.93, height=height, **SILVER)


# ---------------------------------------------------------------------------------------------------------------------
# BOOGEY1


def boogey1():
    s = pg.Surface(SIZE, ref=256)
    paint(s, 1.0, seed=11)
    # The logo panel along the side is airbrushed under the clear: the same paint, no relief over the artwork.

    # Side windows: long rear glass with a black pillar and a slider line, the front door glass, the vent window.
    glass(s, [(12, 29.5), (24.5, 4.5), (143, 4.5), (136, 29.5)], [(16.5, 27), (27, 7), (139.5, 7), (133.5, 27)])
    trim_line(s, 102, 6.5, 98, 28, 4.0)
    trim_line(s, 125, 6.5, 120.5, 28, 0.9)
    glass(s, [(151, 29.5), (151, 3.5), (171, 3.5), (186, 12.5), (186, 29.5)],
          [(153.5, 27.5), (153.5, 6), (170, 6), (183.5, 13.5), (183.5, 27.5)])
    glass(s, [(189, 16), (192.5, 16), (209, 29.5), (189, 29.5)], [(192.5, 20), (205, 28), (192.5, 28)])
    # Front door seams either side of the door glass, stopping above the belt line.
    seam(s, 147, 1, 147, 31)
    seam(s, 211, 1, 211, 31)
    # Belt-line character crease just above the pinstripe, following it down the front slope.
    crease(s, [(0, 30.5), (150, 30.5), (180, 33.5), (210, 40.5), (236, 49.5), (256, 56.5)])

    # Rear wheel well (open frame seen into): matte cavity with painted frame tubes and a chrome shock.
    cavity(s, s.rect(0, 88, 256, 144))
    steel = CHASSIS
    tube(s, 3.5, 89, 3.5, 140, 1.6, **steel)
    tube(s, 26.5, 89, 26.5, 130, 1.5, **steel)
    for y, x1 in ((92, 27), (98.5, 40), (118, 38), (127, 28)):
        tube(s, 2, y, x1, y, 1.0, **steel)
    tube(s, 0, 106, 50, 106, 2.3, rough=0.13, metal=0.96, amp=0.5)

    # Hood: plain clearcoat paint under the graphic (no relief).
    paint(s, s.rect(0, 144, 176, 200), seed=13)

    # Front wheel well: cavity, twin chrome shocks, painted frame tubes.
    cavity(s, s.rect(176, 144, 256, 200))
    for x0, y0, x1, y1 in ((208, 158, 208, 196), (236, 155, 236, 196), (193, 170, 193, 196), (247, 170, 247, 196),
                           (192, 172, 252, 172)):
        tube(s, x0, y0, x1, y1, 1.1, **steel)
    tube(s, 178, 195.5, 256, 195.5, 1.6, **steel)
    for x in (221.5, 227.5):
        tube(s, x, 146, x, 196, 1.9, rough=0.12, metal=0.97, amp=0.55)

    # Rear doors: paint, the rear window, then the pinstripe and the white lower band.
    glass(s, [(12, 228.5), (21, 212), (31, 203.5), (198, 203.5), (207, 212), (213.5, 228.5)],
          [(18, 225.5), (26, 211), (35, 206.5), (195, 206.5), (203, 212), (208.5, 225.5)])
    paint(s, s.rect(0, 240, 226, 256), seed=14)
    seam(s, 0, 240.2, 226, 240.2, depth=0.12, width=0.6, ao=0.2)
    # Tail lamps (red stop lamp over an amber signal) with silver edges.
    for x0, x1, cx0, cx1 in ((3, 15, 15, 18), (210, 222, 207, 210)):
        lamp(s, s.rect(x0, 241, x1, 248.5, 0.5), TAIL_RED, glow=0.9)
        lamp(s, s.rect(x0, 248.5, x1, 256, 0.5), AMBER, glow=0.55)
        silver(s, s.rect(cx0, 240.5, cx1, 256, 0.4), height=0.10)
    # Painted silver rear door handle bar.
    tube(s, 84, 245.5, 144, 245.5, 2.4, amp=0.45, **SILVER)
    tube(s, 84, 245, 84, 255, 1.8, amp=0.40, **SILVER)
    tube(s, 144, 245, 144, 255, 1.8, amp=0.40, **SILVER)

    # Unused black corner.
    cavity(s, s.rect(226, 196, 256, 256))
    return s.save(MAPS, "BOOGEY1", strength=2.6)


# ---------------------------------------------------------------------------------------------------------------------
# BOOGEY2


def boogey2():
    s = pg.Surface(SIZE, ref=256)
    paint(s, 1.0, seed=21)

    # Side windows (mirror of BOOGEY1): vent window, front door glass, long rear glass with pillar and slider line.
    glass(s, [(47, 29.5), (63, 16), (66, 16), (66, 29.5)], [(52, 28), (63, 19.5), (63, 28)])
    glass(s, [(69.5, 29.5), (69.5, 12.5), (84, 4.5), (105, 4.5), (105, 29.5)],
          [(72, 27.5), (72, 13.5), (85, 7), (102.5, 7), (102.5, 27.5)])
    glass(s, [(112.5, 5), (231.5, 5), (244, 28.5), (120, 30)], [(116, 7.5), (229.5, 7.5), (240, 26.5), (122.5, 27.5)])
    trim_line(s, 153.5, 7, 158, 28, 4.0)
    trim_line(s, 129, 7, 133, 28, 0.9)
    seam(s, 45, 1, 45, 31)
    seam(s, 108.5, 1, 108.5, 31)
    crease(s, [(256, 30.5), (106, 30.5), (76, 33.5), (46, 40.5), (20, 49.5), (0, 56.5)])

    # Lower skirt: dark painted steel with an open V frame showing through.
    s.paint(s.rect(0, 87, 186, 111.5), ao=0.92, height=0.0, **CHASSIS)
    seam(s, 0, 90, 186, 90, depth=0.18, width=0.9, ao=0.25)
    cavity(s, pg.box_blur(s.poly([(50, 93.5), (140, 93.5), (95, 107.5)]), 1), ao=0.40)
    frame = CHASSIS
    tube(s, 46, 93, 95, 108, 1.1, **frame)
    tube(s, 95, 108, 143, 93, 1.1, **frame)
    tube(s, 95, 94, 95, 107, 0.9, **frame)
    tube(s, 0, 92.5, 186, 92.5, 1.0, **frame)

    # Grille strip: amber markers, clear headlamps, a painted silver surround and a black grille.
    silver(s, s.rect(0, 117, 186, 136), height=0.12)
    for x0, x1 in ((0, 11.5), (174.5, 186)):
        lamp(s, s.rect(x0, 118, x1, 134.5, 0.5), AMBER, glow=0.7, axis="x", period=2.0)
    for x0, x1 in ((15, 36), (151, 171)):
        m = s.rect(x0, 119, x1, 133, 0.6)
        r = np.hypot((s.xx - (x0 + x1) / 2) / ((x1 - x0) / 2), (s.yy - 126) / 7)
        s.paint(m, rough=0.05, metal=0.04, cc=1.0, ao=0.96, height=0.10 + 0.10 * pg.cylinder(r))
        core = 0.35 + 0.65 * pg.smoothstep(1.0, 0.5, r)
        s.paint(m, emissive=np.asarray(HEADLAMP, np.float32)[None, None, :] * (0.6 * core)[..., None])
    grille = s.rect(41, 120, 145, 133, 0.5)
    slats = pg.louvers(s.yy, 3.2, 0.5)
    s.paint(grille, rough=0.55 - 0.15 * slats, metal=0.0, cc=0.2, ao=0.40 + 0.40 * slats,
            height=-0.10 + 0.18 * slats)
    # Badge in the grille's centre: flat silver, no relief over it.
    s.paint(s.rect(86, 123, 104, 130, 0.5), ao=0.9, height=0.0, **SILVER)

    # Windshield in its purple surround.
    glass(s, [(2.5, 166.5), (18, 138.5), (28, 137), (158, 137), (170, 139.5), (184, 166.5)],
          [(7.5, 163.5), (21.5, 140.5), (30, 139.5), (156, 139.5), (167, 141.5), (179, 163.5)])

    # Tube push bar (its long axis runs down the sheet): painted steel with a black rubber impact strip.
    bumper = s.rect(186, 87, 207, 157)
    s.paint(bumper, ao=0.92, height=0.22 * pg.cylinder((s.xx - 196.5) / 10.5), **CHASSIS)
    s.paint(s.rect(193, 95, 200, 150, 0.6), rough=0.80, metal=0.0, cc=0.04, ao=0.75,
            height=0.26 + 0.06 * pg.cylinder((s.xx - 196.5) / 3.5))

    # Rear frame cross-member box with an X brace.
    s.paint(s.rect(0, 168, 60, 190), ao=0.85, height=0.0, **CHASSIS)
    cavity(s, s.rect(3, 171, 57, 187, 0.5))
    tube(s, 3, 171, 57, 187, 1.0, **frame)
    tube(s, 3, 187, 57, 171, 1.0, **frame)

    # Roof with stamped ribs (body colour).
    roof = s.rect(0, 184, 176, 216)
    paint(s, roof, seed=23)
    for x0, x1 in ((10.5, 18), (37, 44), (62, 69), (89, 96), (113, 121), (140, 148), (166, 174)):
        rib = pg.box_blur(s.rect(x0, 191, x1, 214.5), 3)
        s.height += 0.28 * rib * roof
        s.occlude(s.rect(x0 - 1.5, 190, x1 + 1.5, 215.5, 1.0) * (1.0 - rib), 0.15)

    # Spare frame parts: two painted steel tubes, a small painted plate, frame boxes with chrome shock bodies.
    cavity(s, s.rect(0, 216, 182, 256))
    for x in (4.5, 12.5):
        tube(s, x, 216, x, 256, 2.6, amp=0.45, **CHASSIS)
    s.paint(s.rect(120, 222, 136, 232), ao=0.9, height=0.05, **CHASSIS)
    cavity(s, s.rect(207, 87, 256, 160))
    s.paint(s.rect(182, 160, 232, 256), ao=0.85, height=0.0, **CHASSIS)
    for y0, y1 in ((163, 174), (178, 210), (214, 242), (246, 254)):
        cavity(s, s.rect(186, y0, 228, y1, 0.5))
    tube(s, 186, 163, 228, 174, 0.9, **frame)
    tube(s, 186, 174, 228, 163, 0.9, **frame)
    tube(s, 186, 246, 228, 254, 0.9, **frame)
    tube(s, 186, 254, 228, 246, 0.9, **frame)
    for y0, y1 in ((182, 204), (216, 238)):
        tube(s, 207, y0, 207, y1, 3.0, rough=0.12, metal=0.97, amp=0.5)
    cavity(s, s.rect(232, 160, 256, 256))
    return s.save(MAPS, "BOOGEY2", strength=2.6)


def main():
    os.makedirs(MAPS, exist_ok=True)
    written = boogey1() + boogey2()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in written)
    print(f"wrote {len(written)} maps ({total / 1048576:.2f} MiB) to {MAPS}")


if __name__ == "__main__":
    main()
