#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Carolina Crusher truck (TRUCK\\CRUSHER.TRK), body sheets CRUSHER1 and CRUSHER2.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py): this script
reads no game file. Regions were measured by eye on the stock 256x256 sheets and are written below in stock pixels
(origin top left). The body is solid gloss paint under a deep clear coat, red at the front and yellow on the bed
with an airbrushed orange fade between them (artwork under the clear: flat). The side logo is a printed decal and
the sponsor marks and emblems are vinyl, on top of the clear: flat and a touch less glossy, in loose regions
measured around each one (no shape that follows the artwork). The stock diffuse shows through untouched.

The grille trim is painted silver (bright, not a mirror) with clear headlamps; tube frames, valances, skirts and the
bumper are painted steel; only the shocks are chrome.

    python3 assets/materials/crusher-pbr/generate.py

CRUSHER1: one pickup side (cab window, bed-to-cab gap, both wheel arches with shocks and frame bars), the silver
grille with quad headlights, the lower side skirt with its open V frame, the rear of the cab with its window, the red
tube valances and the bed liner.
CRUSHER2: the other side (mirrored on the sheet), the windshield, a frame lattice, the yellow tailgate, the black
front bumper and two solid paint swatches (hood and roll bar).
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
PAINT = dict(rough=0.19, metal=0.03, cc=0.95)  # solid gloss paint under a deep clear coat
CHASSIS = dict(rough=0.36, metal=0.05, cc=0.6)  # painted steel tubes, frames, valances and skirts
SILVER = dict(rough=0.31, metal=0.50, cc=0.85)  # painted silver grille trim, not mirror chrome
DECAL = dict(rough=0.31, metal=0.0, cc=0.52)  # vinyl and printed decals on top of the clear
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


def decal(s, mask):
    """A decal or sticker region (a loose rectangle or polygon around it): flat, satin, never following the art."""
    s.paint(mask, ao=0.97, height=0.0, **DECAL)


def glass(s, outer, inner):
    """Tinted glass set in a raised rubber gasket (outer and inner outlines as polygons)."""
    mo = pg.box_blur(s.poly(outer), 1)
    mi = pg.box_blur(s.poly(inner), 1)
    gasket = np.clip(mo - mi, 0.0, 1.0)
    s.paint(gasket, rough=0.82, metal=0.0, cc=0.04, ao=0.70, height=0.14)
    s.paint(mi, rough=0.06, metal=0.04, cc=0.98, ao=0.96, height=-0.08)


def tube(s, x0, y0, x1, y1, r, rough, metal, cc=0.04, base=0.0, amp=0.40):
    """A round bar from (x0, y0) to (x1, y1) of radius r: frame tubes, shocks, valance tubes."""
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


def wheel_arch(s, outline, shocks, bars, chrome_y):
    """A wheel arch: a raised lip around it, a dark matte well, red painted frame bars and four shocks (polished
    bodies, chrome shafts below `chrome_y`)."""
    arch = pg.box_blur(s.poly(outline), 1)
    lip = np.clip(pg.box_blur(s.poly(outline), 4) * 1.6 - arch * 1.6, 0.0, 1.0) * (1.0 - arch)
    s.height += 0.12 * lip
    cavity(s, arch)
    for x0, y0, x1, y1 in bars:
        tube(s, x0, y0, x1, y1, 1.4, **CHASSIS)
    for x, y0, y1 in shocks:
        tube(s, x, y0, x, chrome_y, 1.8, amp=0.5, **SHOCK)
        tube(s, x, chrome_y, x, y1, 1.3, amp=0.45, **CHROME)


def mirror_pts(pts):
    return [(256.0 - x, y) for x, y in pts]


# ---------------------------------------------------------------------------------------------------------------------
# One pickup side (CRUSHER1 layout; CRUSHER2 carries the same side mirrored left to right)

WINDOW_OUT = [(127, 5), (159.5, 4.5), (177, 24.5), (177, 34.5), (127, 34.5)]
WINDOW_IN = [(129.5, 7.5), (158.5, 7.5), (174.5, 25.5), (174.5, 32), (129.5, 32)]
REAR_ARCH = [(9, 92), (12, 80), (17, 66), (24, 56), (33, 51), (45, 49.5), (57, 50), (67, 54), (75, 62), (81, 74),
             (85, 92)]
FRONT_ARCH = [(184, 92), (187, 79), (192, 66), (199, 57), (208, 52), (220, 50), (232, 50.5), (241, 55), (247, 63),
              (250, 75), (256, 82), (256, 92)]


def side(s, mirrored):
    mx = (lambda x: 256.0 - x) if mirrored else (lambda x: x)
    mp = mirror_pts if mirrored else (lambda p: p)
    glass(s, mp(WINDOW_OUT), mp(WINDOW_IN))
    # Gap between cab and bed, and the bed rail's top edge.
    seam(s, mx(117.5), 33, mx(117.5), 92, depth=0.30, width=0.8, ao=0.4)
    seam(s, mx(0), 29.5, mx(116), 29.5, depth=0.12, width=1.0, ao=0.15)
    # Rear arch: four shocks with red frame bars behind them.
    wheel_arch(s, mp(REAR_ARCH),
               [(mx(37.5), 59, 90), (mx(44.5), 57, 90), (mx(51.5), 57, 90), (mx(58.5), 59, 90)],
               [(mx(18), 70.5, mx(80), 70.5), (mx(31), 63, mx(31), 78), (mx(64), 63, mx(64), 78)], 78)
    wheel_arch(s, mp(FRONT_ARCH),
               [(mx(206.5), 59, 90), (mx(213.5), 57, 90), (mx(220.5), 57, 90), (mx(227.5), 59, 90)],
               [(mx(196), 70.5, mx(250), 70.5), (mx(199), 63, mx(199), 78), (mx(241), 63, mx(241), 78)], 78)


# ---------------------------------------------------------------------------------------------------------------------
# CRUSHER1


def crusher1():
    s = pg.Surface(SIZE, ref=256)
    paint(s, 1.0, seed=51, **PAINT)
    side(s, mirrored=False)
    # Side decals: the logo, a small lettering sticker, a square sponsor sticker and the bowtie emblem.
    decal(s, pg.box_blur(s.poly([(130, 39.5), (174.5, 39.5), (174.5, 49), (178.5, 51), (179, 84), (160, 87),
                                 (140, 86), (125, 83), (125, 54), (129, 50), (130, 49)]), 1))
    decal(s, s.rect(74, 46, 110, 51.5, 0.5))
    decal(s, s.rect(100.5, 55, 112.5, 70, 0.5))
    decal(s, s.rect(101, 39, 111, 44.5, 0.5))

    # Grille: painted silver frame (three bars, four posts), quad headlights in the outer cells, black openings.
    g = s.rect(0, 92, 256, 132)
    s.paint(g, ao=0.93, height=0.0, **SILVER)
    for y in (94, 112, 130):
        s.height += 0.30 * pg.cylinder((s.yy - y) / 2.2) * g
    for x in (1, 42.5, 211, 255):
        s.height += 0.26 * pg.cylinder((s.xx - x) / 1.8) * g * s.rect(0, 94, 256, 130)
    for x0, x1 in ((3, 40.5), (213, 253)):
        for y0, y1 in ((96.5, 109.5), (114.5, 127.5)):
            m = s.rect(x0, y0, x1, y1, 0.5)
            r = np.hypot((s.xx - (x0 + x1) / 2) / ((x1 - x0) / 2), (s.yy - (y0 + y1) / 2) / ((y1 - y0) / 2))
            s.paint(m, rough=0.05, metal=0.04, cc=1.0, ao=0.92, height=-0.04 + 0.10 * pg.cylinder(r))
            core = 0.35 + 0.65 * pg.smoothstep(1.0, 0.55, r)
            s.paint(m, emissive=np.asarray(HEADLAMP, np.float32)[None, None, :] * (0.55 * core)[..., None])
    for y0, y1 in ((96.5, 109.5), (114.5, 127.5)):
        cavity(s, s.rect(45, y0, 209, y1, 0.5), ao=0.32)
    # The emblem on the centre bar: flat, no relief over it.
    decal(s, s.rect(118, 109, 134, 116, 0.5))

    # Lower side skirt: dark red painted steel with an open V frame.
    s.paint(s.rect(0, 132, 256, 172), ao=0.9, height=0.0, **CHASSIS)
    seam(s, 0, 137, 256, 137, depth=0.16, width=0.9, ao=0.25)
    cavity(s, pg.box_blur(s.poly([(64, 143), (166, 143), (113, 165)]), 1), ao=0.42)
    frame = CHASSIS
    tube(s, 57, 142.5, 113, 169, 1.3, **frame)
    tube(s, 113, 169, 172, 142.5, 1.3, **frame)
    tube(s, 113, 141, 113, 168, 1.0, **frame)
    tube(s, 0, 140, 256, 140, 1.1, **frame)

    # Rear of the cab: paint and the rear window.
    glass(s, [(7.5, 214.5), (10, 204), (17, 187), (22, 183), (156, 183), (161, 187), (168, 204), (171, 214.5)],
          [(12, 211.5), (14, 203), (20, 189), (24, 186.5), (154, 186.5), (158, 189), (164, 203), (166, 211.5)])
    seam(s, 0, 214.8, 176, 214.8, depth=0.10, width=0.7, ao=0.15)

    # Red tube valances (two round painted steel tubes along the sheet).
    for y in (231.5, 245.5):
        tube(s, 0, y, 96, y, 6.2, amp=0.45, **CHASSIS)
    # Ribbed plastic bed liner.
    liner = s.rect(176, 172, 256, 256)
    rib = pg.corrugation(s.xx, 8.0, sharp=True)
    s.paint(liner, rough=0.78, metal=0.0, cc=0.0, ao=0.80 + 0.12 * rib, height=0.10 * rib)
    cavity(s, s.rect(96, 224, 176, 256))
    return s.save(MAPS, "CRUSHER1", strength=2.6)


# ---------------------------------------------------------------------------------------------------------------------
# CRUSHER2


def crusher2():
    s = pg.Surface(SIZE, ref=256)
    paint(s, 1.0, seed=61, **PAINT)
    side(s, mirrored=True)
    decal(s, pg.box_blur(s.poly([(77.5, 40), (123, 40), (123, 50), (128.5, 52), (128.5, 84), (110, 87), (90, 86.5),
                                 (73, 83), (73, 53), (77.5, 50.5)]), 1))
    decal(s, s.rect(141, 57.5, 154.5, 73, 0.5))
    decal(s, s.rect(139, 40.5, 150, 46.5, 0.5))

    # Windshield in its red surround.
    glass(s, [(4, 141.5), (10, 128), (17, 108), (22, 100.5), (164, 100.5), (170, 108), (177, 128), (183, 141.5)],
          [(9, 138.5), (14, 127), (20, 109), (24.5, 103.5), (161.5, 103.5), (167, 109), (173, 127), (178, 138.5)])

    # Frame lattice (red painted steel over a dark gap).
    cavity(s, s.rect(184, 96, 256, 198), ao=0.45)
    lat = CHASSIS
    for x0, y0, x1, y1 in ((188, 98, 188, 195), (252, 98, 252, 195), (188, 98, 252, 98), (188, 195, 252, 195),
                           (192, 128, 248, 160), (192, 160, 248, 128), (192, 128, 248, 128), (192, 160, 248, 160),
                           (196, 104, 244, 104), (196, 186, 244, 186)):
        tube(s, x0, y0, x1, y1, 1.0, **lat)

    # Paint swatches used whole by the hood and the roll bar: plain clearcoat paint.
    paint(s, s.rect(0, 146, 12, 158), seed=62, **PAINT)
    paint(s, s.rect(0, 228, 12, 240), seed=63, **PAINT)

    # Tailgate: top cap and two horizontal pressings.
    seam(s, 0, 180.5, 142, 180.5, depth=0.20, width=0.9, ao=0.25)
    seam(s, 0, 210.5, 142, 210.5, depth=0.20, width=0.9, ao=0.25)
    s.height += 0.10 * pg.cylinder((s.yy - 172) / 6.0) * s.rect(0, 164, 142, 180)

    # Front bumper: black painted steel, rounded across its height.
    s.paint(s.rect(145, 199, 256, 220), ao=0.9, height=0.26 * pg.cylinder((s.yy - 209.5) / 10.5), **CHASSIS)
    cavity(s, s.rect(142, 148, 184, 198))
    cavity(s, s.rect(12, 226, 256, 256))
    return s.save(MAPS, "CRUSHER2", strength=2.6)


def main():
    os.makedirs(MAPS, exist_ok=True)
    written = crusher1() + crusher2()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in written)
    print(f"wrote {len(written)} maps ({total / 1048576:.2f} MiB) to {MAPS}")


if __name__ == "__main__":
    main()
