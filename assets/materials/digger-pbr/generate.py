#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Grave Digger truck (TRUCK\\DIGGER.TRK), body sheets DIGGER1 and DIGGER2.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py): this script
reads no game file. Regions were measured by eye on the stock 256x256 sheets and are written below in stock pixels
(origin top left). The body is solid gloss black under a deep clear coat. The side murals, the fender and hood
flames, the name and the rear slogan are airbrushed under the clear as part of the scheme, so they stay plain flat
paint, the same material as the body around them. The stock diffuse shows through untouched.

The real truck's side windows were open holes (matte dark openings with a bar across, no glass); the windshield is
clear glazing. Its headlamps were red-lensed sealed beams in silver rims, so they glow red at night. Tube frames are
painted steel (there is no bumper: the green tubes are frame), the bright strips and grille bars are painted silver,
and only the shock shafts are chrome.

    python3 assets/materials/digger-pbr/generate.py

DIGGER1: one panel-van side (open window), a frame panel with an X brace and small silver blocks, the lower side
skirt with its open V frame, the front end (red round headlamps, grille opening with silver bars, green lower frame
tubes, silver strip) and the hood with its silver centre strip.
DIGGER2: the other side (open window), the curved windshield, the wheel-well view (diagonal shocks and green frame
bars) and the open rear with its roll cage and tube frame box.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import pbrgen as pg  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
MAPS = os.path.join(HERE, "maps")
SIZE = 512

RED_LAMP = (0.95, 0.12, 0.06)  # red-lensed sealed beams
PAINT = dict(rough=0.17, metal=0.03, cc=0.95)  # solid gloss black under a deep clear coat
GREEN_TUBE = dict(rough=0.36, metal=0.05, cc=0.6)  # painted steel tube frames
SILVER = dict(rough=0.31, metal=0.50, cc=0.85)  # painted silver strips, rims and bars, not mirror chrome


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


def window_hole(s, outline):
    """A window cut through the body with no glass: a matte dark hole behind a slightly rolled edge."""
    hole = pg.box_blur(s.poly(outline), 1)
    rim = np.clip(pg.box_blur(s.poly(outline), 3) * 1.6 - hole * 1.6, 0.0, 1.0) * (1.0 - hole)
    s.height += 0.08 * rim
    s.paint(hole, rough=0.90, metal=0.0, cc=0.0, ao=0.25, height=-0.15)



def glass(s, outer, inner):
    """Tinted glass set in a raised rubber gasket (outer and inner outlines as polygons)."""
    mo = pg.box_blur(s.poly(outer), 1)
    mi = pg.box_blur(s.poly(inner), 1)
    gasket = np.clip(mo - mi, 0.0, 1.0)
    s.paint(gasket, rough=0.82, metal=0.0, cc=0.04, ao=0.70, height=0.14)
    s.paint(mi, rough=0.06, metal=0.04, cc=0.98, ao=0.96, height=-0.08)


def tube(s, x0, y0, x1, y1, r, rough, metal, cc=0.04, base=0.0, amp=0.40):
    """A round bar from (x0, y0) to (x1, y1) of radius r: frame and cage tubes, shocks."""
    d = seg_dist(s, x0, y0, x1, y1)
    m = pg.smoothstep(r + 0.6, r - 0.2, d)
    prof = pg.cylinder(d / r)
    s.paint(m, rough=rough, metal=metal, cc=cc, ao=0.62 + 0.36 * prof, height=base + amp * prof)


def cavity(s, mask, ao=0.36, rough=0.88, metal=0.05):
    """Wheel wells, grille openings and open frame seen into: dark, matte, no clearcoat."""
    s.paint(mask, rough=rough, metal=metal, cc=0.0, ao=ao, height=0.0)


def silver(s, mask, height=None):
    """Painted silver trim: bright but not a mirror."""
    s.paint(mask, ao=0.93, height=height, **SILVER)


# ---------------------------------------------------------------------------------------------------------------------
# DIGGER1


def digger1():
    s = pg.Surface(SIZE, ref=256)
    paint(s, 1.0, seed=71, **PAINT)

    # Side window: an open hole with a painted bar across it (the mural around it stays flat).
    window_hole(s, [(90.5, 47.5), (103.5, 17.5), (131, 17.5), (132.5, 20), (132.5, 47.5)])
    tube(s, 105, 19.5, 118.5, 47.5, 1.2, **GREEN_TUBE)

    # Frame panel: green tubes with X braces over a dark gap, four small silver blocks in the middle.
    cavity(s, s.rect(0, 118, 136, 146))
    for x0, y0, x1, y1 in ((0, 120, 136, 120), (0, 143, 136, 143), (1, 120, 1, 143), (134, 120, 134, 143),
                           (38, 120, 38, 143), (98, 120, 98, 143), (4, 122, 36, 141), (4, 141, 36, 122),
                           (100, 122, 132, 141), (100, 141, 132, 122), (66, 120, 66, 143)):
        tube(s, x0, y0, x1, y1, 1.6, **GREEN_TUBE)
    for x0, y0, x1, y1 in ((42, 126, 47, 136), (49, 129, 59, 134), (76, 129, 86, 134), (89, 126, 94, 136)):
        silver(s, s.rect(x0, y0, x1, y1, 0.5), height=0.25)

    # Lower side skirt: green painted steel, a rounded top rail and an open V frame.
    s.paint(s.rect(0, 146, 138, 188), ao=0.92, height=0.0, **GREEN_TUBE)
    s.height += 0.25 * pg.cylinder((s.yy - 152) / 4.5) * s.rect(0, 146, 138, 188)
    cavity(s, pg.box_blur(s.poly([(47, 158), (83, 158), (65, 180)]), 1), ao=0.40)
    tube(s, 43, 157, 65, 184, 1.4, **GREEN_TUBE)
    tube(s, 65, 184, 87, 157, 1.4, **GREEN_TUBE)
    tube(s, 65, 158, 65, 183, 1.2, **GREEN_TUBE)

    # Front end: red-lensed sealed-beam headlamps in silver rims, the grille opening, silver bars and the green
    # lower frame tubes (the truck had no bumper).
    for cx in (10, 128):
        r = np.hypot(s.xx - cx, s.yy - 208.5) / 7.5
        ring = pg.smoothstep(1.05, 0.95, r) * pg.smoothstep(0.70, 0.80, r)
        lens = pg.smoothstep(0.80, 0.70, r)
        silver(s, ring, height=0.20)
        # Red glass lens (its colour is the stock red), glowing red at night.
        s.paint(lens, rough=0.05, metal=0.04, cc=1.0, ao=0.95, height=0.12 + 0.18 * pg.cylinder(r / 0.75))
        core = 0.35 + 0.65 * pg.smoothstep(0.75, 0.30, r)
        s.paint(lens, emissive=np.asarray(RED_LAMP, np.float32)[None, None, :] * (0.65 * core)[..., None])
    opening = pg.box_blur(s.poly([(22, 206), (117, 206), (121, 210), (121, 232), (126, 236), (126, 256), (13, 256),
                                  (13, 236), (18, 232), (18, 210)]), 1)
    slats = pg.louvers(s.yy, 8.0, 0.25)
    s.paint(opening, rough=0.80 - 0.3 * slats, metal=0.05, cc=0.0, ao=0.36 + 0.25 * slats,
            height=-0.05 + 0.12 * slats)
    for x0, x1 in ((29, 54), (56, 81), (82.5, 107.5)):
        silver(s, s.rect(x0, 239.5, x1, 243, 0.5), height=0.15 + 0.15 * pg.cylinder((s.yy - 241.2) / 1.8))
    for x0, y0, x1, y1 in ((24, 246, 115, 246), (24, 254.5, 115, 254.5), (24, 246, 24, 256), (115, 246, 115, 256)):
        tube(s, x0, y0, x1, y1, 1.6, **GREEN_TUBE)
    silver(s, s.rect(65, 188, 74, 206, 0.5), height=0.25 * pg.cylinder((s.xx - 69.5) / 4.5))

    # Hood: flat paint under the flames, a rounded silver centre strip.
    silver(s, s.rect(189, 146, 204, 256, 0.5), height=0.30 * pg.cylinder((s.xx - 196.5) / 7.5))
    return s.save(MAPS, "DIGGER1", strength=2.6)


# ---------------------------------------------------------------------------------------------------------------------
# DIGGER2


def digger2():
    s = pg.Surface(SIZE, ref=256)
    paint(s, 1.0, seed=81, **PAINT)

    # Side window: an open hole with a painted bar across it.
    window_hole(s, [(122.5, 22), (125, 19.5), (152, 19.5), (165, 50), (165, 51), (122.5, 51)])
    tube(s, 150.5, 22, 136, 51.5, 1.2, **GREEN_TUBE)

    # Curved windshield, clear glazing (its height runs across the sheet).
    glass(s, [(8, 133), (53, 133), (58, 140), (61.5, 158), (63, 185), (62.5, 218), (58, 248), (53, 250), (10, 250),
              (10, 245), (18, 211), (20, 185), (15, 158), (8, 137)],
          [(11.5, 136), (51.5, 136), (55.5, 141.5), (59, 158), (60.5, 185), (60, 218), (55.5, 245.5), (51.5, 247.5),
           (13, 247.5), (13, 244.5), (20.5, 211), (22.5, 185), (17.5, 158), (11, 138)])

    # Wheel-well view: dark well, green frame bars, four diagonal shocks (red gloss bodies, chrome shafts).
    cavity(s, s.rect(68, 128, 118, 236))
    for x0, y0, x1, y1 in ((79, 134, 94, 230), (108, 141, 96, 172), (72, 222, 108, 190)):
        tube(s, x0, y0, x1, y1, 1.6, **GREEN_TUBE)
    for y in (170.5, 181, 189.5, 199.5):
        tube(s, 71, y, 92, y + 5, 2.0, rough=0.20, metal=0.05, cc=0.9, amp=0.5)
        tube(s, 92, y + 5, 101.5, y + 7.5, 1.3, rough=0.12, metal=0.97, amp=0.45)

    # Open rear: dark interior with the roll cage, the painted slogan above it kept flat, a tube frame box.
    cavity(s, s.rect(122, 141, 250, 214, 1.0), ao=0.22, rough=0.95, metal=0.0)
    cage = ((132, 139, 186, 137), (186, 137, 240, 139), (134, 141, 223, 170), (237, 141, 147, 170),
            (147, 170, 223, 170), (134, 141, 147, 170), (237, 141, 223, 170), (147, 170, 152, 184),
            (223, 170, 219, 184), (152, 184, 219, 184), (152, 184, 136, 213), (219, 184, 234, 213),
            (123, 185, 154, 214), (123, 192, 136, 212), (247, 185, 217, 214), (247, 192, 234, 212))
    for x0, y0, x1, y1 in cage:
        tube(s, x0, y0, x1, y1, 1.2, **GREEN_TUBE)
    tube(s, 129, 214, 240, 214, 1.8, **GREEN_TUBE)
    cavity(s, s.rect(141, 218, 231, 240, 0.5), ao=0.25, rough=0.95, metal=0.0)
    for x in (137.5, 233):
        tube(s, x, 215, x, 252, 2.2, **GREEN_TUBE)
    s.paint(s.rect(136, 240, 235, 252.5), ao=0.92, height=0.30 * pg.cylinder((s.yy - 246.2) / 6.3), **GREEN_TUBE)
    return s.save(MAPS, "DIGGER2", strength=2.6)


def main():
    os.makedirs(MAPS, exist_ok=True)
    written = digger1() + digger2()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in written)
    print(f"wrote {len(written)} maps ({total / 1048576:.2f} MiB) to {MAPS}")


if __name__ == "__main__":
    main()
