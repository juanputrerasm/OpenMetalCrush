#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Bigfoot truck body (BIGFOOT.TRK: sheets BIGFOOT1 and BIGFOOT2).

Every map is built from coordinates, procedural shapes and seeded noise: this script reads no game file and no
extracted image. The regions below were measured by eye on the stock 256x256 sheets and are written as numbers in
the sheets' own pixels (origin top left), whatever the size of the map made (512x512).

How the sheets wrap the model:
- BIGFOOT1: tailgate across the top (y 0..62) with a tail lamp at each end; a rear cab window half and the roof
  lamp bar at the top right; the two bed sides turned on their side below it (x 0..64 and x 64..128, wheel wells
  opening toward x 0 and x 64); a chassis rail strip (x 128..160); the hood (x 160..256, y 65..200); a black vinyl
  bed cover (x 167..256, y 202..256) and a pair of X braced roll bar panels (x 128..167, y 222..256).
- BIGFOOT2: right cab side and front fender (y 0..102, front toward x 196) and left cab side and front fender
  (y 106..205, front toward x 0), each with its side window and painted wheel well; the front bumper turned on
  its side (x 196..222, y 0..165); the other chassis rail strip (x 222..256); a windshield half (x 199..253,
  y 168..256); the grille (x 10..124, y 211..238); a headlamp (x 139..172, y 207..230).

Materials follow photos of the real truck of 1996 to 1999: gloss blue paint under a deep clear coat, possibly pearl,
with the slash and fades airbrushed under the clear (the paint itself, flat); vinyl lettering and sponsor stickers on
top of the clear (no metal, a softer gloss, flat); real chrome only on the shocks; painted steel tubes and rails.
Chrome goes only where the stock art is neutral grey or white: the art paints the front bumper in the body colour and
the grille as dark mesh, so they are paint and dark moulded mesh. Relief tapers to zero over all art so the stock art
shows through.

Run: python3 assets/materials/bigfoot-pbr/generate.py
"""

import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
SIZE = 512

# ---------------------------------------------------------------------------------------------------------------------
# Painters (kept in this file so the pack stands alone)


def dilate(mask, r):
    return pg.smoothstep(0.04, 0.4, pg.box_blur(mask, r))


def new_sheet(seed, rough=0.20, metal=0.11, cc=0.95):
    """Gloss blue paint under a deep clear coat, possibly pearl: a gentle flake (+-0.03) and a faint orange peel."""
    s = pg.Surface(SIZE, 256, rough=rough, metal=metal, cc=cc, ao=0.97)
    flake = s.noise(40, 2, seed)
    s.rough += (flake - 0.5) * 0.04
    s.metal += (flake - 0.5) * 0.06
    s.height += (s.noise(12, 3, seed + 7) - 0.5) * 0.03
    s.flat = np.zeros_like(s.height)
    s.keep = np.zeros_like(s.height)
    return s


def protect(s, mask):
    """Marks a modelled part (glass, well, lamp, grille): decal flattening leaves its relief alone."""
    s.keep = np.maximum(s.keep, mask)


def keep_flat(s, mask):
    """Marks lettering, logos and stickers: their relief goes to zero at the end."""
    s.flat = np.maximum(s.flat, mask)


def keep_flat_rect(s, x0, y0, x1, y1):
    keep_flat(s, s.rect(x0, y0, x1, y1))


def vinyl(s, mask, amount=1.0):
    """Vinyl lettering or a sponsor sticker on top of the clear: no metal, a softer gloss, flat. `amount` below 1
    stands for thin script lettering, where the measured box is mostly paint between the strokes."""
    s.paint(mask * amount, rough=0.31, metal=0.0, cc=0.52)
    keep_flat(s, mask)


def vinyl_rect(s, x0, y0, x1, y1, amount=1.0):
    vinyl(s, s.rect(x0, y0, x1, y1, 0.5), amount)


def seam_line(s, x0, y0, x1, y1, depth=0.30, width=1.6, ao=0.35):
    """A panel shut line: a narrow groove with a little occlusion."""
    m = pg.line(s.xx, s.yy, x0, y0, x1, y1, width)
    s.height -= depth * m
    s.occlude(m, ao)


def window(s, outer, inner):
    """Tinted glass set in a black rubber gasket, slightly recessed."""
    o = pg.box_blur(s.poly(outer), 1)
    g = pg.box_blur(s.poly(inner), 1)
    gasket = np.clip(o - g, 0.0, 1.0)
    s.paint(o, height=0.0)
    protect(s, o)
    s.paint(gasket, rough=0.80, metal=0.0, cc=0.05, ao=0.70, height=0.14)
    s.paint(g, rough=0.06, metal=0.04, cc=0.98, ao=0.96, height=-0.12)


def wheel_well(s, pts, shocks=(), tube=None, lip=0.26):
    """A painted wheel well: a raised fender lip around a deep matte cavity, with coilover shocks and a frame tube.

    `shocks`: (axis, centre, a0, a1, half_width, chrome0, chrome1): a cylinder along `axis` ('x' or 'y') from a0 to
    a1 at `centre` across it, mirror chrome shaft between chrome0 and chrome1 along the axis, polished body elsewhere.
    `tube`: (x0, y0, x1, y1, width) of a painted chassis cross tube seen through the well."""
    hard = s.poly(pts)
    m = pg.box_blur(hard, 2)
    ring = np.clip(dilate(hard, 5) - m, 0.0, 1.0)
    s.height += lip * ring * pg.box_blur(ring, 2)
    s.paint(m, height=-0.45, ao=0.34, rough=0.90, metal=0.05, cc=0.0)
    protect(s, dilate(hard, 5))
    inside = pg.box_blur(hard, 1)
    if tube is not None:
        x0, y0, x1, y1, w = tube
        t = pg.line(s.xx, s.yy, x0, y0, x1, y1, w) * inside
        s.paint(t, height=-0.25, rough=0.36, metal=0.05, cc=0.6, ao=0.55)
    for axis, c, a0, a1, hw, c0, c1 in shocks:
        along, across = (s.xx, s.yy) if axis == "x" else (s.yy, s.xx)
        u = (across - c) / hw
        body = pg.smoothstep(1.0, 0.75, np.abs(u)) * pg.smoothstep(a0 - 0.5, a0 + 0.5, along) * pg.smoothstep(
            a1 + 0.5, a1 - 0.5, along) * inside
        chrome = pg.smoothstep(min(c0, c1) - 1.0, min(c0, c1) + 1.0, along) * pg.smoothstep(
            max(c0, c1) + 1.0, max(c0, c1) - 1.0, along)
        prof = pg.cylinder(u)
        s.paint(body, height=-0.30 + 0.55 * prof, rough=0.16 - 0.04 * chrome, metal=0.94 + 0.02 * chrome,
                cc=0.05, ao=0.80 + 0.20 * prof)


def honeycomb_grille(s, pts, px=6.0, py=4.0, hole=0.62):
    """Black egg crate grille: staggered rounded slots, deep and matte, between dark moulded webs."""
    hard = s.poly(pts)
    m = pg.box_blur(hard, 1)
    row = np.floor(s.yy / py)
    x = s.xx + (row % 2) * px * 0.5
    fx = np.abs((x % px) / px - 0.5) * 2.0
    fy = np.abs((s.yy % py) / py - 0.5) * 2.0
    d = np.maximum(fx, fy * 0.9)
    holes = pg.smoothstep(hole + 0.18, hole - 0.05, d)
    rim = np.clip(dilate(hard, 3) - m, 0.0, 1.0)
    s.height += 0.22 * rim
    protect(s, dilate(hard, 3))
    s.paint(m, height=-0.25 - 0.35 * holes, rough=0.45 + 0.43 * holes, metal=0.05, cc=0.25 * (1.0 - holes),
            ao=0.62 - 0.30 * holes)


def lamp(s, pts, emissive, rough=0.05, dome=0.10, ribs=0.0, rib_axis="y", rib_period=3.0):
    """A lamp lens: smooth clear glass or acrylic in a raised housing, glowing at night with `emissive`."""
    hard = s.poly(pts)
    m = pg.box_blur(hard, 1)
    rim = np.clip(dilate(hard, 2) - m, 0.0, 1.0)
    s.height += 0.16 * rim
    protect(s, dilate(hard, 2))
    s.occlude(rim, 0.15)
    inner = pg.box_blur(hard, 4)
    h = 0.06 + dome * inner
    if ribs:
        coord = s.yy if rib_axis == "y" else s.xx
        h = h + ribs * (0.5 + 0.5 * np.sin(coord * 2 * np.pi / rib_period))
    s.paint(m, height=h, rough=rough, metal=0.06, cc=1.0, ao=0.96, emissive=emissive)


def tube_x_panel(s, x0, y0, x1, y1, r=1.6):
    """An X braced tube panel (roll bar or light bar frame): gloss painted steel tubes on a dark gap."""
    box = s.rect(x0, y0, x1, y1, 0.5)
    tubes = np.maximum.reduce([
        pg.line(s.xx, s.yy, x0 + r, y0, x0 + r, y1, 2 * r),
        pg.line(s.xx, s.yy, x1 - r, y0, x1 - r, y1, 2 * r),
        pg.line(s.xx, s.yy, x0, y0 + r, x1, y0 + r, 2 * r),
        pg.line(s.xx, s.yy, x0, y1 - r, x1, y1 - r, 2 * r),
        pg.line(s.xx, s.yy, x0 + r, y0 + r, x1 - r, y1 - r, 1.6 * r),
        pg.line(s.xx, s.yy, x1 - r, y0 + r, x0 + r, y1 - r, 1.6 * r),
    ])
    t = pg.box_blur(tubes, 1)
    s.paint(box, height=-0.35 + 0.65 * t, rough=0.80 - 0.44 * t, metal=0.05, cc=0.6 * t, ao=0.45 + 0.45 * t)


def chassis_rail(s, x0, y0, x1, y1, axis):
    """A chassis rail or rocker strip: painted steel with rolled flanges; its stickers stay flat."""
    m = s.rect(x0, y0, x1, y1, 0.6)
    along_edges = (s.xx - x0, x1 - s.xx) if axis == "y" else (s.yy - y0, y1 - s.yy)
    e = np.minimum(*along_edges)
    flange = pg.smoothstep(3.0, 0.8, e)
    s.paint(m, height=0.08 * flange, rough=0.36, metal=0.05, cc=0.6, ao=0.92 - 0.12 * flange)
    keep_flat(s, s.rect(x0 + 3, y0 + 3, x1 - 3, y1 - 3))


def vinyl_cover(s, x0, y0, x1, y1, seed):
    """A black vinyl bed cover with a fine grain and a satin aluminium rail around it."""
    m = s.rect(x0, y0, x1, y1, 0.6)
    grain = s.noise(56, 3, seed)
    e = np.minimum(np.minimum(s.xx - x0, x1 - s.xx), np.minimum(s.yy - y0, y1 - s.yy))
    rail = pg.smoothstep(3.2, 2.2, e)
    sag = pg.smoothstep(2.0, 14.0, e)
    s.paint(m, height=-0.10 * sag + (grain - 0.5) * 0.12 * (1 - rail) + 0.14 * rail,
            rough=0.78 + (grain - 0.5) * 0.08 - 0.47 * rail, metal=0.50 * rail, cc=0.04 + 0.10 * rail,
            ao=0.86 + 0.08 * rail)


def finish(s, stem, strength=2.4):
    flat = pg.box_blur(np.clip(s.flat, 0, 1), 2) * (1.0 - np.clip(s.keep, 0, 1))
    smooth = pg.box_blur(s.height, 6)
    s.height = smooth + (s.height - smooth) * (1.0 - flat)
    return s.save(MAPS, stem, strength=strength)


# ---------------------------------------------------------------------------------------------------------------------
# Lamp colours (sRGB, emissive maps glow only at dusk and night)

HEAD = (0.98, 0.94, 0.84)
AMBER = (1.0, 0.55, 0.10)
RED = (0.62, 0.04, 0.02)


def bigfoot1():
    s = new_sheet(101)

    # Tailgate (x 0..198, y 0..62): top cap, stamped recess, bottom edge, tail lamps at both ends.
    s.height += 0.18 * pg.smoothstep(4.0, 1.0, s.yy) * s.rect(0, 0, 198, 64)
    recess = pg.box_blur(s.rect(20, 7, 178, 57), 4)
    s.height -= 0.10 * recess
    seam_line(s, 0, 62.5, 198, 62.5, 0.28, 1.8, 0.4)
    seam_line(s, 198.5, 0, 198.5, 64, 0.28, 1.6, 0.4)
    for x0, x1 in ((3, 13), (185, 196)):
        lamp(s, [(x0, 15), (x1, 15), (x1, 43), (x0, 43)], RED, rough=0.08, dome=0.04, ribs=0.05, rib_period=2.5)
        lamp(s, [(x0, 43), (x1, 43), (x1, 50), (x0, 50)], (0.0, 0.0, 0.0), rough=0.06, dome=0.03)  # reverse lamp, unlit
    keep_flat_rect(s, 40, 6, 166, 60)
    vinyl_rect(s, 54, 6, 152, 16, 0.6)  # owners' script
    vinyl_rect(s, 47, 18, 153, 42)  # name in block letters
    vinyl_rect(s, 56, 43, 144, 59, 0.6)  # team script

    # Rear cab window half (x 200..234, y 0..64) and the red cab marker lamp beside it.
    window(s, [(200, 0), (222, 0), (231, 8), (233, 64), (200, 64)], [(203, 2), (220, 2), (228, 10), (229, 64), (203, 64)])
    lamp(s, [(232, 50), (235.5, 50), (235.5, 64), (232, 64)], RED, rough=0.08, dome=0.02)

    # Roof lamps and their bar (x 236..256, y 0..64): lamp backs (y 0..14), tube frame, mounts; the cab roof trim
    # around the rear window (x 246..256, y 27..38). The lamps' faces are the covered fronts on BIGFOOT2: unlit.
    tube_x_panel(s, 236, 40, 256, 64)
    bar = s.rect(236, 0, 256, 40, 0.5)
    tubes = np.maximum(pg.line(s.xx, s.yy, 240, 0, 240, 40, 3.2), pg.line(s.xx, s.yy, 244, 0, 244, 40, 2.4))
    s.paint(bar, height=-0.25 + 0.55 * tubes, rough=0.70 - 0.34 * tubes, metal=0.05, cc=0.1 + 0.5 * tubes,
            ao=0.6 + 0.3 * tubes)
    s.paint(s.rect(236, 0, 256, 14, 0.5), height=0.05, rough=0.36, metal=0.05, cc=0.6, ao=0.85)
    s.paint(s.rect(246, 14, 250, 26, 0.5), height=0.08, rough=0.30, metal=0.03, cc=0.6, ao=0.9)
    s.paint(s.rect(246, 27, 256, 38, 0.5), height=0.1, rough=0.30, metal=0.03, cc=0.6, ao=0.85)

    # Bed sides, turned: bottom edge at x 0 and x 64, rear toward y 256. Sponsor stickers first, so the wells
    # painted after them win where a sticker edge meets a well.
    for r in ((1, 68, 10, 99), (3, 102, 16, 118), (47, 67, 59, 87), (48, 87, 57, 97), (29, 126, 37, 144),
              (37, 184, 43, 209), (27, 214, 45, 243), (17, 217, 24, 241),
              (79, 73, 87, 99), (91, 71, 109, 101), (103, 104, 110, 131), (94, 177, 102, 193), (70, 200, 84, 216),
              (69, 219, 78, 253), (110, 237, 121, 253)):
        vinyl_rect(s, *r)
    for x0 in (0, 64):
        s.height += 0.16 * pg.smoothstep(60.0, 63.0, s.xx - x0) * s.rect(x0, 65, x0 + 64, 256)  # bed rail cap
        seam_line(s, x0 + 0.5, 65, x0 + 0.5, 256, 0.22, 1.5, 0.3)
    seam_line(s, 0, 65, 128, 65, 0.28, 1.8, 0.4)
    seam_line(s, 64, 65, 64, 256, 0.30, 1.6, 0.4)
    wheel_well(
        s,
        [(0, 108), (14, 114), (24, 121), (31, 130), (36, 145), (38, 165), (37, 185), (28, 200), (18, 215), (8, 232), (0, 248)],
        shocks=[("x", 157, 0, 30, 4.0, 0, 12), ("x", 167, 0, 32, 4.0, 0, 12), ("x", 177, 0, 32, 4.0, 0, 12),
                ("x", 186, 0, 28, 3.6, 0, 12)],
    )
    wheel_well(
        s,
        [(64, 78), (72, 90), (82, 102), (92, 114), (100, 126), (104, 140), (104, 160), (100, 178), (88, 190), (76, 198), (64, 204)],
        shocks=[("x", 136, 64, 96, 3.6, 64, 80), ("x", 144, 64, 98, 4.0, 64, 80), ("x", 152, 64, 98, 4.0, 64, 80),
                ("x", 160, 64, 95, 3.6, 64, 80)],
    )
    keep_flat(s, s.poly([(10, 64), (34, 64), (64, 120), (64, 230), (40, 222), (14, 140)]))  # slash graphic
    keep_flat(s, s.poly([(64, 190), (128, 150), (128, 256), (64, 256)]))
    keep_flat_rect(s, 0, 64, 14, 100)
    keep_flat_rect(s, 0, 200, 50, 256)
    keep_flat_rect(s, 82, 70, 128, 135)

    # Chassis rail strip (x 128..160, y 65..222).
    chassis_rail(s, 128, 65, 160, 222, "y")
    vinyl_rect(s, 137, 106, 158, 184)  # contingency sticker patch, one region

    # Hood (x 160..256, y 65..200): front edge toward x 256, a soft centre swell, beveled edges.
    hood = s.rect(160, 65, 256, 200)
    swell = pg.box_blur(s.rect(176, 92, 252, 172), 10)
    s.height += hood * (0.16 * swell)
    seam_line(s, 160.5, 65, 160.5, 200, 0.30, 1.8, 0.4)
    seam_line(s, 160, 200.5, 256, 200.5, 0.30, 1.8, 0.4)
    vinyl(s, s.ellipse(201, 137, 15, 33))  # oval decal

    # Black vinyl bed cover (x 167..256, y 202..256) and the X braced roll bar panels beside it.
    vinyl_cover(s, 167, 202, 256, 256, 111)
    keep_flat_rect(s, 203, 205, 225, 252)
    s.paint(s.rect(160, 200, 167, 222, 0.5), height=-0.3, rough=0.85, metal=0.0, cc=0.0, ao=0.4)
    tube_x_panel(s, 129, 223, 148, 255)
    tube_x_panel(s, 148, 223, 166, 255)

    return finish(s, "BIGFOOT1")


def bigfoot2():
    s = new_sheet(202)

    # Right cab side (y 0..102, front toward x 196): door shut lines, side window, mirror, wheel well.
    seam_line(s, 9, 37, 9, 100, 0.30, 1.6, 0.4)
    seam_line(s, 86, 30, 86, 92, 0.30, 1.6, 0.4)
    s.height += 0.12 * pg.box_blur(s.rect(0, 84, 196, 88), 2)  # body side crease
    window(s, [(13, 3), (52, 3), (73, 25), (73, 37), (13, 37)], [(16, 5), (51, 5), (71, 25.5), (71, 35), (16, 35)])
    s.paint(s.ellipse(83, 33, 9, 7, 0.4), add_height=0.22)  # mirror, body colour
    wheel_well(
        s,
        [(84, 103), (95, 90), (106, 78), (116, 68), (126, 63), (140, 61), (156, 62), (168, 66), (178, 74), (186, 84),
         (192, 94), (195, 103)],
        shocks=[("y", 133.5, 64, 99, 3.8, 87, 99), ("y", 142, 64, 101, 4.0, 92, 101), ("y", 152, 64, 101, 4.0, 92, 101),
                ("y", 162, 64, 99, 3.8, 87, 99)],
        tube=(110, 99.5, 182, 99.5, 2.6),
    )
    for r in ((6, 42, 102, 62), (100, 46, 196, 64), (0, 55, 118, 88), (0, 88, 75, 101)):
        keep_flat_rect(s, *r)  # the slash (0, 55, 118, 88) is airbrushed under the clear: flat paint
    vinyl_rect(s, 15, 42, 101, 63)  # name in block letters
    vinyl_rect(s, 99, 46, 185, 57)  # sticker with its backing
    vinyl_rect(s, 99, 56, 131, 65)
    vinyl_rect(s, 0, 89, 75, 101, 0.8)  # sponsor lettering
    seam_line(s, 0, 103.5, 196, 103.5, 0.3, 2.0, 0.5)

    # Left cab side (y 106..205, front toward x 0).
    seam_line(s, 186, 142, 186, 204, 0.30, 1.6, 0.4)
    seam_line(s, 110, 136, 110, 198, 0.30, 1.6, 0.4)
    s.height += 0.12 * pg.box_blur(s.rect(0, 187, 196, 191), 2)
    window(s, [(123, 127), (148, 107), (178, 107), (181.5, 110), (181.5, 137), (178, 140.5), (124, 140.5)],
           [(126, 128), (149, 109.5), (177, 109.5), (179.5, 112), (179.5, 136), (177, 138.5), (126, 138.5)])
    s.paint(s.ellipse(115, 136, 9, 7, 0.4), add_height=0.22)
    wheel_well(
        s,
        [(0, 205), (0, 192), (8, 182), (18, 175), (30, 169), (42, 166), (56, 167), (70, 172), (82, 180), (94, 188),
         (104, 196), (114, 205)],
        shocks=[("y", 37, 170, 199, 3.6, 189, 199), ("y", 46, 170, 201, 4.0, 194, 201), ("y", 56, 170, 201, 4.0, 194, 201),
                ("y", 65, 170, 199, 3.6, 189, 199)],
        tube=(14, 200.5, 92, 200.5, 2.6),
    )
    for r in ((22, 147, 92, 164), (92, 145, 196, 166), (80, 164, 196, 196), (116, 190, 196, 204)):
        keep_flat_rect(s, *r)
    vinyl_rect(s, 11, 148, 91, 159)  # sticker with its backing
    vinyl_rect(s, 47, 157, 91, 167)
    vinyl_rect(s, 94, 145, 178, 166)  # name in block letters
    vinyl_rect(s, 116, 192, 196, 204, 0.8)  # sponsor lettering

    # Front bumper, turned (x 196..222, y 0..165): the stock art paints it in the body colour, so it is the body's
    # paint at even values, with rolled top and bottom edges, covered fog lamps and the plate.
    bump = s.rect(196, 0, 222, 165)
    e = np.minimum(s.xx - 196, 222 - s.xx)
    s.height += bump * (0.20 * pg.smoothstep(0.5, 4.0, e) - 0.04)
    s.paint(s.rect(196, 0, 222, 165, 0.6), rough=0.20, metal=0.11, cc=0.95)
    seam_line(s, 196.0, 0, 196.0, 165, 0.30, 2.0, 0.5)
    seam_line(s, 222.0, 0, 222.0, 165, 0.30, 2.0, 0.5)
    for y0, y1 in ((10, 33), (132, 155)):
        hous = s.rect(205.5, y0, 213.5, y1, 0.8)
        s.paint(hous, add_height=0.12, rough=0.35, metal=0.0, cc=0.6)  # black lamp housing, plastic cover
        s.occlude(np.clip(dilate(hous, 2) - hous, 0, 1), 0.3)
        keep_flat_rect(s, 206, y0 + 3, 213, y1 - 3)
    s.paint(s.rect(205.5, 55, 213.5, 110, 0.6), add_height=-0.05)
    vinyl_rect(s, 205.5, 55, 213.5, 110)  # plate

    # Chassis rail strip (x 222..256, y 0..165).
    chassis_rail(s, 222, 0, 256, 165, "y")
    vinyl_rect(s, 230, 45, 252, 117)  # contingency sticker patch behind the front wheel, one region

    # Windshield half (x 199..253, y 168..256).
    window(s, [(203, 170), (212, 167), (226, 175), (242, 186), (250, 194), (253, 256), (203, 256)],
           [(206, 173), (212, 170.5), (225, 178), (240, 188.5), (247, 195), (250, 256), (206, 256)])
    s.paint(s.rect(196, 165, 205, 200, 0.5), height=-0.2, rough=0.85, metal=0.0, cc=0.0, ao=0.5)

    # Grille (x 10..124, y 211..238): a dark egg crate, as the stock art draws it, in its frame; the badge stays
    # flat.
    honeycomb_grille(s, [(14, 211), (120, 211), (125, 216), (125, 233), (120, 238.5), (14, 238.5), (9, 233), (9, 216)])
    s.paint(s.ellipse(67, 222, 10, 4, 0.4), height=-0.15, rough=0.20, metal=0.03, cc=0.9, ao=0.8)
    keep_flat(s, s.ellipse(67, 222, 11, 5))
    seam_line(s, 0, 206, 196, 206, 0.25, 1.8, 0.4)

    # Headlamp (x 139..172, y 207..230), amber corner lamp at its outer end.
    lamp(s, [(141.5, 212), (148, 207.5), (165, 207.5), (171.5, 214), (172, 230), (141.5, 230)], HEAD, dome=0.12)
    lamp(s, [(139, 214), (141.5, 212), (141.5, 230), (139, 230)], AMBER, dome=0.02)

    # Back wall of the cab (x 177..196, y 207..235): plain paint, a soft edge bevel.
    s.height += 0.10 * pg.box_blur(s.rect(179, 209, 194, 233), 3)

    # Covered roof lamp faces (x 139..176, y 238..256): white plastic covers, artwork flat; unlit.
    s.paint(s.rect(139, 238, 176, 256, 0.5), height=0.0, rough=0.32, metal=0.0, cc=0.6, ao=0.95)
    keep_flat_rect(s, 139, 238, 176, 256)

    # Lower lip under the grille (x 0..139, y 240..256): satin black trim and a dark gap.
    s.paint(s.rect(0, 243, 65, 256, 0.5), height=0.0, rough=0.45, metal=0.05, cc=0.2, ao=0.8)
    s.paint(s.rect(65, 240, 139, 256, 0.5), height=-0.2, rough=0.85, metal=0.0, cc=0.0, ao=0.45)
    s.paint(s.rect(176, 236, 199, 256, 0.5), height=-0.2, rough=0.85, metal=0.0, cc=0.0, ao=0.45)

    return finish(s, "BIGFOOT2")


if __name__ == "__main__":
    os.makedirs(MAPS, exist_ok=True)
    for f in (bigfoot1, bigfoot2):
        print(" ".join(f()))
