#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Executioner truck (TRUCK\\EXECUTE.TRK), body sheets EXECUTE1 and EXECUTE2.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py): this script
reads no game file. Regions were measured by eye on the stock 256x256 sheets and are written below in stock pixels
(origin top left). The body is solid gloss paint under a deep clear coat, white at the front and red at the rear;
the checkers are masked paint (flat). The truck's name and the many sponsor marks are vinyl decals on top of the
clear: flat and a touch less glossy, in loose rectangles measured around each one (no shape that follows the
artwork). The stock diffuse shows through untouched.

The grille and headlamps were painted or moulded (no chrome on the front); the bumper is white paint; tube frames
and skirts are painted steel; only the shocks are chrome.

    python3 assets/materials/execute-pbr/generate.py

EXECUTE1: the tailgate (tail lamps, top crease, handle recess), a bed frame lattice, one cab side (window, front
wheel arch), one bed side (rear wheel arch), the windshield, the rear cab window, the front grille panel (quad
headlights and grille), the cab's rear corner panel and the roof lamp lenses.
EXECUTE2: the lower side skirt with its open V frame, the roof lamp housings, the other cab side, the white front
bumper, the other bed side (laid sideways on the sheet), the tonneau cover and the hood.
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
AUX_LAMP = (1.0, 0.82, 0.45)
TAIL_RED = (0.95, 0.10, 0.05)
PAINT = dict(rough=0.19, metal=0.03, cc=0.95)  # solid gloss paint under a deep clear coat
CHASSIS = dict(rough=0.36, metal=0.05, cc=0.6)  # painted steel tubes, frames and skirts
DECAL = dict(rough=0.31, metal=0.0, cc=0.52)  # vinyl decals and lettering on top of the clear
SHOCK = dict(rough=0.15, metal=0.94, cc=0.05)  # polished shock bodies
CHROME = dict(rough=0.12, metal=0.97, cc=0.04)  # chrome shock shafts


# ---------------------------------------------------------------------------------------------------------------------
# Painting helpers (stock pixel coordinates)


def seg_dist(s, x0, y0, x1, y1):
    dx, dy = x1 - x0, y1 - y0
    t = np.clip(((s.xx - x0) * dx + (s.yy - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0.0, 1.0)
    return np.hypot(s.xx - (x0 + t * dx), s.yy - (y0 + t * dy))


def paint(s, mask, rough, metal, cc, seed, ao=0.97):
    """Solid gloss paint under clear: a faint roughness variation (+-0.02), no metallic flake, no relief."""
    n = s.noise(40, octaves=2, seed=seed) - 0.5
    s.paint(mask, rough=rough + 0.04 * n, metal=metal, cc=cc, ao=ao, height=0.0)


def decals(s, rects=(), polys=()):
    """Vinyl decal regions (loose rectangles or polygons around each mark): flat, satin, never following the art."""
    for r in rects:
        s.paint(s.rect(*r, 0.5), ao=0.97, height=0.0, **DECAL)
    for p in polys:
        s.paint(pg.box_blur(s.poly(p), 1), ao=0.97, height=0.0, **DECAL)


def glass(s, outer, inner):
    """Tinted glass set in a raised rubber gasket (outer and inner outlines as polygons)."""
    mo = pg.box_blur(s.poly(outer), 1)
    mi = pg.box_blur(s.poly(inner), 1)
    gasket = np.clip(mo - mi, 0.0, 1.0)
    s.paint(gasket, rough=0.82, metal=0.0, cc=0.04, ao=0.70, height=0.14)
    s.paint(mi, rough=0.06, metal=0.04, cc=0.98, ao=0.96, height=-0.08)


def tube(s, x0, y0, x1, y1, r, rough, metal, cc=0.04, base=0.0, amp=0.40):
    """A round bar from (x0, y0) to (x1, y1) of radius r: frame tubes, shocks."""
    d = seg_dist(s, x0, y0, x1, y1)
    m = pg.smoothstep(r + 0.6, r - 0.2, d)
    prof = pg.cylinder(d / r)
    s.paint(m, rough=rough, metal=metal, cc=cc, ao=0.62 + 0.36 * prof, height=base + amp * prof)


def cavity(s, mask, ao=0.36, rough=0.88, metal=0.05):
    """Wheel wells, grille openings and open frame seen into: dark, matte, no clearcoat."""
    s.paint(mask, rough=rough, metal=metal, cc=0.0, ao=ao, height=0.0)


def seam(s, x0, y0, x1, y1, depth=0.24, width=0.75, ao=0.30):
    """A panel seam groove that also darkens occlusion."""
    g = pg.seam(seg_dist(s, x0, y0, x1, y1), width)
    s.height -= depth * g
    s.occlude(g, ao)


def lamp(s, mask, color, glow=0.85, axis="y", period=2.2, base=0.08):
    """A fluted plastic lamp lens, glowing at night."""
    coord = s.yy if axis == "y" else s.xx
    flutes = 0.5 + 0.5 * np.sin(coord * (2.0 * np.pi / period))
    s.paint(mask, rough=0.07, metal=0.02, cc=1.0, ao=0.95, height=base + 0.06 * flutes)
    e = np.asarray(color, np.float32)[None, None, :] * (glow * (0.82 + 0.18 * flutes))[..., None]
    s.paint(mask, emissive=e)


def wheel_arch(s, outline, shocks, chrome_from, vertical=True):
    """A wheel arch: a raised lip around it, a dark matte well and four shocks (polished bodies, chrome shafts past
    `chrome_from`). Shocks are (along0, along1, across) runs, vertical on the sheet unless `vertical` is False."""
    arch = pg.box_blur(s.poly(outline), 1)
    lip = np.clip(pg.box_blur(s.poly(outline), 4) * 1.6 - arch * 1.6, 0.0, 1.0) * (1.0 - arch)
    s.height += 0.12 * lip
    cavity(s, arch)
    for a0, a1, c in shocks:
        if vertical:
            tube(s, c, a0, c, chrome_from, 2.0, amp=0.5, **SHOCK)
            tube(s, c, chrome_from, c, a1, 1.4, amp=0.45, **CHROME)
        else:
            tube(s, a0, c, chrome_from, c, 1.4, amp=0.45, **CHROME)
            tube(s, chrome_from, c, a1, c, 2.0, amp=0.5, **SHOCK)


# ---------------------------------------------------------------------------------------------------------------------
# EXECUTE1


def execute1():
    s = pg.Surface(SIZE, ref=256)
    paint(s, 1.0, seed=91, **PAINT)
    # Vinyl decals, painted first so the wheel arches cut through them: the tailgate's name and sponsor marks, the
    # cab side's sticker cluster, and the bed side's name lettering and sticker cluster.
    decals(s, rects=((49, 8.5, 155, 26.5), (30.5, 31, 172, 55.5), (14.5, 65.5, 34, 85.5), (154.5, 66.5, 188, 81.5),
                     (64.5, 130.5, 78, 143), (79.5, 133.5, 134.5, 144.5), (114.5, 159.5, 135.5, 168),
                     (138.5, 155.5, 150.5, 169.5), (153.5, 159.5, 168, 168), (102, 173.5, 128, 183),
                     (135.5, 174.5, 171.5, 181.5), (113, 208, 134.5, 221.5), (149.5, 209, 174.5, 220.5),
                     (113, 223, 132, 231.5), (133, 223, 174.5, 231.5), (117, 234, 174.5, 245), (122, 245, 172, 251.5)),
           polys=([(8, 191), (167, 191), (164, 206.5), (5, 206.5)],))

    # Tailgate: fluted tail lamps at both ends, a top crease, edge seams (stopping above the small decals) and a
    # handle recess.
    for x0, x1 in ((1, 15), (187.5, 201)):
        lamp(s, s.rect(x0, 10, x1, 45, 0.5), TAIL_RED, glow=0.9)
    seam(s, 16, 28, 186, 28, depth=0.16, width=1.0, ao=0.2)
    seam(s, 16.5, 8, 16.5, 64, depth=0.20, width=0.8, ao=0.3)
    seam(s, 185.5, 8, 185.5, 64, depth=0.20, width=0.8, ao=0.3)
    s.paint(s.rect(79, 71, 121, 82.5, 0.8), rough=0.30, metal=0.05, cc=0.6, ao=0.65, height=-0.20)

    # Bed frame lattice: painted steel tubes over a dark gap.
    cavity(s, s.rect(202, 0, 256, 116))
    frame = CHASSIS
    for x in (204.5, 251):
        tube(s, x, 0, x, 112, 1.4, **frame)
    rows = (3, 32, 61, 90, 111)
    for y in rows:
        tube(s, 204.5, y, 251, y, 1.2, **frame)
    for y0, y1 in zip(rows[:-1], rows[1:]):
        tube(s, 205, y0, 250, y1, 0.9, **frame)
        tube(s, 205, y1, 250, y0, 0.9, **frame)

    # Cab side: window, front wheel arch with four shocks (the checks stay flat).
    glass(s, [(93, 127.5), (94, 122), (126, 96), (162, 96), (164.5, 99), (164.5, 127.5)],
          [(99, 124.5), (128.5, 99), (161, 99), (161.5, 124.5)])
    wheel_arch(s, [(2, 190), (5, 176), (11, 163), (20, 153), (32, 147), (48, 145.5), (62, 147), (74, 153), (83, 163),
                   (89, 176), (92, 190)],
               [(155, 190, 34), (151, 190, 43.5), (151, 190, 51.5), (155, 190, 61.5)], 176)
    # Bed side: rear wheel arch with four shocks.
    wheel_arch(s, [(11, 256), (16, 242), (25, 228), (35, 217), (46, 211), (60, 208), (80, 208), (94, 212), (104, 220),
                   (111, 231), (116, 244), (119, 256)],
               [(218, 256, 56.5), (214, 256, 66.5), (214, 256, 73.5), (218, 256, 82.5)], 242)

    # Windshield and rear cab window.
    glass(s, [(178, 184.5), (178, 122), (181, 118.5), (186, 119), (209, 130.5), (212.5, 135), (213, 184.5)],
          [(181.5, 182), (181.5, 124), (184, 122), (207, 133), (209.5, 137), (209.5, 182)])
    glass(s, [(219.5, 184.5), (219.5, 125), (222.5, 121.5), (227, 121.5), (244.5, 129.5), (247.5, 134),
              (247.5, 184.5)],
          [(222.5, 182), (222.5, 127), (225, 124.5), (243, 132), (244.5, 136), (244.5, 182)])

    # Front grille panel (painted and moulded, no chrome): quad headlights in the outer slots, a black moulded grille,
    # white painted bars between.
    for y0, y1 in ((192, 199), (204, 211)):
        m = s.rect(178, y0, 212.5, y1, 0.5)
        r = np.hypot((s.xx - 195.2) / 17.2, (s.yy - (y0 + y1) / 2) / 3.5)
        s.paint(m, rough=0.05, metal=0.04, cc=1.0, ao=0.92, height=-0.04 + 0.10 * pg.cylinder(r))
        core = 0.35 + 0.65 * pg.smoothstep(1.0, 0.5, r)
        s.paint(m, emissive=np.asarray(HEADLAMP, np.float32)[None, None, :] * (0.55 * core)[..., None])
    slats = pg.louvers(s.yy, 3.0, 0.45)
    s.paint(s.rect(217, 191, 255.5, 211, 0.5), rough=0.55 - 0.15 * slats, metal=0.0, cc=0.2,
            ao=0.36 + 0.30 * slats, height=-0.08 + 0.14 * slats)

    # Roof lamp lenses (covers): smooth plastic, a warm glow at night.
    face = s.rect(229, 215, 255.5, 255.5, 0.5)
    s.paint(face, rough=0.10, metal=0.0, cc=0.95, ao=0.95,
            height=0.10 + 0.12 * pg.cylinder(np.hypot((s.xx - 242) / 13.5, (s.yy - 235) / 20.5)))
    s.paint(face, emissive=np.asarray(AUX_LAMP, np.float32) * 0.45)
    cavity(s, s.rect(224, 215, 229, 256), ao=0.5)
    return s.save(MAPS, "EXECUTE1", strength=2.6)


# ---------------------------------------------------------------------------------------------------------------------
# EXECUTE2


def execute2():
    s = pg.Surface(SIZE, ref=256)
    paint(s, 1.0, seed=101, **PAINT)
    # Vinyl decals, painted first so the wheel arches cut through them: the cab side's sticker cluster, the hood's
    # sponsor marks, and the bed side's sticker cluster and name lettering.
    decals(s, rects=((44.5, 84.5, 99.5, 95.5), (101.5, 84.5, 112.5, 92.5), (3.5, 111.5, 17.5, 121.5),
                     (22.5, 109.5, 32.5, 122.5), (40.5, 112.5, 61.5, 123.5), (0, 128.5, 37.5, 140),
                     (41.5, 127.5, 68.5, 140), (28.5, 168.5, 145, 191.5), (59.5, 209.5, 110.5, 240.5),
                     (194.5, 1.5, 236, 61), (238.5, 13.5, 255.5, 168)))

    # Lower side skirt: dark grey painted steel with an open V frame.
    s.paint(s.rect(0, 0, 190, 43), ao=0.92, height=0.0, **CHASSIS)
    seam(s, 0, 3, 190, 3, depth=0.16, width=0.9, ao=0.25)
    cavity(s, pg.box_blur(s.poly([(50, 12), (118, 12), (81, 34)]), 1), ao=0.40)
    frame = CHASSIS
    tube(s, 41, 8, 81, 37.5, 1.2, **frame)
    tube(s, 81, 37.5, 124, 8, 1.2, **frame)
    tube(s, 81, 12, 81, 37, 0.9, **frame)
    tube(s, 0, 7, 190, 7, 1.1, **frame)

    # Roof lamp housings (backs): moulded plastic.
    s.paint(s.rect(177, 42.5, 187.5, 54, 0.5), rough=0.40, metal=0.0, cc=0.30, ao=0.9,
            height=0.12 * pg.cylinder(np.hypot((s.xx - 182.2) / 5.5, (s.yy - 48.2) / 6.0)))

    # Cab side: window and front wheel arch (the checks stay flat).
    glass(s, [(11, 79.5), (11, 53), (14, 49.5), (55, 49.5), (80, 72), (82.5, 76), (82.5, 79.5)],
          [(14, 77), (14, 54), (16.5, 52.5), (53.5, 52.5), (77.5, 73), (79, 77)])
    wheel_arch(s, [(89, 140), (93, 124), (100, 111), (110, 100), (122, 93), (133, 90.5), (145, 92), (157, 99),
                   (166, 110), (172, 124), (174, 140)],
               [(103, 140, 115), (99, 140, 124.5), (99, 140, 132), (103, 140, 141.5)], 127)

    # White front bumper: gloss white paint, rounded across its height (which runs across the sheet here).
    s.paint(s.rect(177, 90, 189.5, 152.5), rough=0.20, metal=0.03, cc=0.92, ao=0.92,
            height=0.24 * pg.cylinder((s.xx - 183.2) / 6.3))
    cavity(s, s.rect(172, 56, 190, 90))
    cavity(s, s.rect(172, 152.5, 190, 170))

    # Bed side (laid sideways: its lower edge is at the left of the strip): rear wheel arch with four shocks.
    wheel_arch(s, [(191, 50), (205, 53), (217, 60), (228, 70), (235, 83), (239.5, 101), (235, 119), (228, 132),
                   (217, 142), (205, 149), (191, 152)],
               [(193, 224, 91), (193, 228, 97.5), (193, 228, 104.5), (193, 224, 111)], 206, vertical=False)

    # Tonneau cover: grained vinyl.
    ton = s.rect(172, 170, 256, 256)
    grain = s.noise(56, octaves=3, seed=102)
    s.paint(ton, rough=0.80 + 0.08 * (grain - 0.5), metal=0.0, cc=0.06, ao=0.88, height=0.10 * (grain - 0.5))

    # Hood: plain gloss paint with its two sponsor decals (painted above), kept free of relief.
    s.paint(s.rect(0, 144, 172, 256), height=0.0)
    return s.save(MAPS, "EXECUTE2", strength=2.6)


def main():
    os.makedirs(MAPS, exist_ok=True)
    written = execute1() + execute2()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in written)
    print(f"wrote {len(written)} maps ({total / 1048576:.2f} MiB) to {MAPS}")


if __name__ == "__main__":
    main()
