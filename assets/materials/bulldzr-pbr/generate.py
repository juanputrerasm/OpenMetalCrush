#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Bulldozer truck (TRUCK\\BULLDZR.TRK), body sheets BULLDZR1 and BULLDZR2.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py): this script
reads no game file. Regions were measured by eye on the stock 256x256 sheets and are written below in stock pixels
(origin top left). The body is one painted hide-coloured shell in solid gloss paint under a deep clear coat: the
airbrushed fur shading, the face on the hood, the mouth on the front fenders and the horn bases on the roof are
artwork under the clear, so they stay plain flat paint and the stock diffuse shows through untouched. The name
lettering on the bed sides and tailgate is a vinyl decal on top of the clear: flat, a touch less glossy, in loose
regions measured around each block (no shape that follows the letters).

The real front was sculpted (the model carries the shape) and had no headlamps, so nothing on the front glows; only
the tail lamps do. Tube frames and the bumper bar are painted steel; only the shocks are chrome.

    python3 assets/materials/bulldzr-pbr/generate.py

BULLDZR1: cab and front fender side (side window), the roof, the hood, the lower side skirt with its open V frame,
the horns, a lower front plate and a spare frame box with polished shock bodies.
BULLDZR2: both bed sides (rear wheel arches with shocks, body crease, stake post), the rear cab window, the
windshield, the front lip, valance and bumper bar, the front wheel-arch lining, the tailgate with its tail lamps and
handle recess, and the vinyl tonneau cover.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import pbrgen as pg  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
MAPS = os.path.join(HERE, "maps")
SIZE = 512

TAIL_RED = (0.95, 0.10, 0.05)
HIDE = dict(rough=0.19, metal=0.03, cc=0.95)  # solid gloss paint under a deep clear coat
CHASSIS = dict(rough=0.36, metal=0.05, cc=0.6)  # painted steel tubes, frames, skirts and bumper bar
DECAL = dict(rough=0.31, metal=0.0, cc=0.52)  # vinyl lettering on top of the clear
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


def decal(s, pts):
    """A vinyl decal region (a loose polygon around a lettering block): flat, satin, never following the letters."""
    s.paint(pg.box_blur(s.poly(pts), 1), ao=0.97, height=0.0, **DECAL)


def glass(s, outer, inner):
    """Tinted glass set in a raised rubber gasket (outer and inner outlines as polygons)."""
    mo = pg.box_blur(s.poly(outer), 1)
    mi = pg.box_blur(s.poly(inner), 1)
    gasket = np.clip(mo - mi, 0.0, 1.0)
    s.paint(gasket, rough=0.82, metal=0.0, cc=0.04, ao=0.70, height=0.14)
    s.paint(mi, rough=0.06, metal=0.04, cc=0.98, ao=0.96, height=-0.08)


def tube(s, x0, y0, x1, y1, r, rough, metal, cc=0.04, base=0.0, amp=0.40):
    """A round bar from (x0, y0) to (x1, y1) of radius r: frame tubes, shocks, posts."""
    d = seg_dist(s, x0, y0, x1, y1)
    m = pg.smoothstep(r + 0.6, r - 0.2, d)
    prof = pg.cylinder(d / r)
    s.paint(m, rough=rough, metal=metal, cc=cc, ao=0.62 + 0.36 * prof, height=base + amp * prof)


def cavity(s, mask, ao=0.36, rough=0.88, metal=0.05):
    """Wheel wells and open frame seen into: dark, matte, no clearcoat."""
    s.paint(mask, rough=rough, metal=metal, cc=0.0, ao=ao, height=0.0)


def seam(s, x0, y0, x1, y1, depth=0.24, width=0.75, ao=0.30):
    """A panel seam or body crease groove that also darkens occlusion."""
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


def wheel_arch(s, outline, shocks, cross_y, cross_x0, cross_x1, chrome_y):
    """A rear wheel arch cut in the bed side: a lip around it, a dark matte well, a frame cross tube and shocks
    (polished bodies, chrome shafts below `chrome_y`)."""
    arch = pg.box_blur(s.poly(outline), 1)
    lip = np.clip(pg.box_blur(s.poly(outline), 4) * 1.6 - arch * 1.6, 0.0, 1.0) * (1.0 - arch)
    s.height += 0.12 * lip
    cavity(s, arch)
    tube(s, cross_x0, cross_y, cross_x1, cross_y, 1.8, **CHASSIS)
    for x, y0, y1 in shocks:
        tube(s, x, y0, x, chrome_y, 2.2, amp=0.5, **SHOCK)
        tube(s, x, chrome_y, x, y1, 1.6, amp=0.45, **CHROME)
    return arch


# ---------------------------------------------------------------------------------------------------------------------
# BULLDZR1


def bulldzr1():
    s = pg.Surface(SIZE, ref=256)
    paint(s, 1.0, seed=31, **HIDE)

    # Cab side window behind the fender mouth graphic (which stays flat paint).
    glass(s, [(109.5, 40), (142, 11), (171.5, 11), (177.5, 46), (123, 46)],
          [(115.5, 40), (143.5, 13.5), (169.5, 13.5), (174.5, 43.5), (124.5, 43.5)])

    # Lower side skirt: dark painted steel with an open V frame.
    s.paint(s.rect(0, 226, 196, 256), ao=0.92, height=0.0, **CHASSIS)
    seam(s, 0, 229, 196, 229, depth=0.18, width=0.9, ao=0.25)
    cavity(s, pg.box_blur(s.poly([(62, 234.5), (138, 234.5), (100, 250)]), 1), ao=0.40)
    frame = CHASSIS
    tube(s, 55, 233, 100, 252, 1.2, **frame)
    tube(s, 100, 252, 145, 233, 1.2, **frame)
    tube(s, 100, 234, 100, 251, 0.9, **frame)
    tube(s, 0, 232, 196, 232, 1.0, **frame)

    # Lower front plate (under the nose): matte dark painted steel, in shadow.
    s.paint(s.rect(196, 160, 216, 176), rough=0.62, metal=0.05, cc=0.0, ao=0.6, height=0.0)
    # Horns: separate cream-painted horns in the same gloss paint, lightly domed.
    horn = s.rect(196, 176, 210, 190)
    s.paint(horn, rough=0.20, metal=0.03, cc=0.95, ao=0.95,
            height=0.20 * pg.cylinder((s.yy - 183) / 7.0) * pg.cylinder((s.xx - 203) / 8.0))
    # Spare frame box with X braces and polished shock bodies.
    cavity(s, s.rect(210, 160, 256, 256))
    s.paint(s.rect(216, 176, 248, 256), ao=0.85, height=0.0, **CHASSIS)
    for y0, y1 in ((180, 200), (240, 255)):
        cavity(s, s.rect(219, y0, 245, y1, 0.5))
        tube(s, 219, y0, 245, y1, 0.9, **frame)
        tube(s, 219, y1, 245, y0, 0.9, **frame)
    for y0, y1 in ((202, 220), (222, 238)):
        cavity(s, s.rect(219, y0, 245, y1, 0.5), ao=0.45)
        tube(s, 232, y0 + 1, 232, y1 - 1, 2.6, amp=0.5, **SHOCK)
    cavity(s, s.rect(196, 190, 210, 256))
    return s.save(MAPS, "BULLDZR1", strength=2.6)


# ---------------------------------------------------------------------------------------------------------------------
# BULLDZR2


def bulldzr2():
    s = pg.Surface(SIZE, ref=256)
    paint(s, 1.0, seed=41, **HIDE)

    # Bed side A (top): body crease outside the arch, stake post, rear wheel arch with shocks.
    seam(s, 0, 38, 11, 38, depth=0.16, width=0.9, ao=0.2)
    seam(s, 151, 38, 196, 38, depth=0.16, width=0.9, ao=0.2)
    wheel_arch(s, [(11, 59), (14, 50), (20, 40), (28, 32), (38, 26), (50, 23), (80, 22), (110, 23), (122, 26),
                   (132, 32), (140, 40), (146, 50), (151, 59)],
               [(70, 30, 56), (81.5, 30, 56), (91.5, 30, 56)], 47, 50, 122, 50)
    tube(s, 183, 35, 183, 58, 1.1, **CHASSIS)
    cavity(s, s.rect(0, 59, 196, 61.5), ao=0.5)
    # Name lettering above the arch: a vinyl decal.
    decal(s, [(5.5, 8), (12, 6), (40, 5.5), (70, 5.5), (96, 6.5), (102, 8.5), (102, 15), (90, 17.5), (70, 20),
              (50, 22.5), (35, 26), (22, 31), (12, 35.5), (6, 36)])

    # Bed side B (middle): the same, mirrored on the sheet (the crease stops short of the lettering).
    seam(s, 0, 99, 45, 99, depth=0.16, width=0.9, ao=0.2)
    wheel_arch(s, [(45, 120), (48, 111), (54, 101), (62, 93), (72, 87), (84, 83), (115, 82), (146, 83), (158, 87),
                   (168, 93), (176, 101), (182, 111), (185, 120)],
               [(104.5, 88, 117), (115.5, 88, 117), (126.5, 88, 117)], 107, 84, 158, 110)
    tube(s, 13, 96, 13, 118, 1.1, **CHASSIS)
    cavity(s, s.rect(0, 120, 196, 122.5), ao=0.5)
    decal(s, [(97.5, 70), (110, 66), (130, 64.5), (150, 64), (166, 65), (178, 67.5), (186, 72), (189.5, 82),
              (189.5, 92), (186, 100.5), (178, 101), (168, 95), (158, 88), (145, 82.5), (130, 79.5), (112, 79),
              (99, 79)])

    # Rear cab window.
    glass(s, [(7, 164.5), (15, 134), (25, 127.5), (167, 127.5), (179, 134), (188, 164.5)],
          [(11, 162), (18.5, 135.5), (27, 130.5), (165, 130.5), (176, 135.5), (184, 162)])

    # Windshield with its double-arched top edge.
    glass(s, [(5, 208.5), (6, 195), (12, 182), (22, 174), (40, 170), (62, 170), (79, 176), (96, 170), (118, 170),
              (136, 174), (146, 182), (152, 195), (153, 208.5)],
          [(9, 206), (10, 195), (15, 184), (24, 177), (41, 173.5), (62, 173.5), (79, 179.5), (96, 173.5),
           (117, 173.5), (134, 177), (143, 184), (148, 195), (149, 206)])

    # Front lip under the hood: a groove where the hood meets the front panel.
    d = np.abs(s.yy - (217.5 + 1.6 * np.cos((s.xx - 77) * (2 * np.pi / 150))))
    lipm = s.rect(4, 211, 152, 224)
    s.height -= 0.24 * pg.seam(d, 1.4) * lipm
    s.occlude(pg.seam(d, 1.6) * lipm, 0.45)
    # Front bumper bar along the bottom: dark painted steel, rounded.
    s.paint(s.rect(0, 246, 155, 256), ao=0.9, height=0.20 * pg.cylinder((s.yy - 251) / 5.0), **CHASSIS)

    # Front wheel-arch lining with the shock ends catching the light.
    cavity(s, s.rect(155, 166, 196, 256))
    for y in (208, 213.5, 220):
        tube(s, 160, y, 172, y, 1.4, amp=0.4, **CHROME)

    # Tailgate (its width runs down the sheet): top edge crease, handle recess, the name decal, tail lamps at both
    # ends (the only lamps on the truck).
    seam(s, 213, 13, 213, 160, depth=0.16, width=0.9, ao=0.2)
    rec = s.rect(204, 72, 212, 102, 0.8)
    s.paint(rec, rough=0.30, metal=0.05, cc=0.6, ao=0.6, height=-0.18)
    decal(s, [(223.5, 34.5), (233, 34), (238, 40), (242, 52), (245, 64), (247.5, 78), (249.5, 92), (249.5, 106),
              (248, 118), (243, 128), (236, 134), (220, 136), (218, 133), (222, 124), (224, 112), (224, 95),
              (223.5, 70), (223, 50)])
    for y0, y1 in ((1, 12.5), (161.5, 172)):
        lamp(s, s.rect(226, y0, 251.5, y1, 0.5), TAIL_RED, glow=0.9, axis="x", period=2.4)

    # Vinyl tonneau cover over the bed.
    ton = s.rect(196, 172.5, 256, 236)
    grain = s.noise(56, octaves=3, seed=42)
    s.paint(ton, rough=0.80 + 0.08 * (grain - 0.5), metal=0.0, cc=0.06, ao=0.88, height=0.10 * (grain - 0.5))
    cavity(s, s.rect(196, 236, 256, 256))
    return s.save(MAPS, "BULLDZR2", strength=2.6)


def main():
    os.makedirs(MAPS, exist_ok=True)
    written = bulldzr1() + bulldzr2()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in written)
    print(f"wrote {len(written)} maps ({total / 1048576:.2f} MiB) to {MAPS}")


if __name__ == "__main__":
    main()
