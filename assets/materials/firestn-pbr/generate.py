#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Firestone truck body (FIRESTN.TRK: sheets FIRESTN1 and FIRESTN2).

Every map is built from coordinates, procedural shapes and seeded noise: this script reads no game file and no
extracted image. The regions below were measured by eye on the stock 256x256 sheets and are written as numbers in
the sheets' own pixels (origin top left), whatever the size of the map made (512x512).

How the sheets wrap the model (a full size pickup):
- FIRESTN1: right cab side and front fender (y 0..104, front toward x 200) and left cab side and front fender
  (y 106..208, front toward x 0), each with its side window and painted wheel well; the windshield (x 5..128,
  y 212..243); the lower lip under the grille (x 0..133, y 243..256); a black vinyl bed cover (x 133..200,
  y 208..256); a chassis rail strip (x 200..229); a headlamp turned on its side (x 229..256, y 0..64); X braced
  roll bar panels (x 232..256, y 125..215).
- FIRESTN2: right bed side (y 0..62) and left bed side (y 64..128), each with a painted wheel well; the hood
  (x 0..144, y 130..230) and front bumper (y 232..256) with covered fog lamps and a plate; the tailgate turned on
  its side (x 192..256, y 0..176) with a tail lamp at each end; the other headlamp (x 150..172, y 136..176); the
  grille (x 152..250, y 184..213); the rear window with the third brake lamp (x 145..254, y 216..256).

Materials follow photos of the real truck (Firestone Wilderness, 1998): solid gloss red paint under a deep clear coat,
with the pine tree band and the fades airbrushed under the clear (the paint itself, flat); the "Firestone" script, the
name and the sponsor marks as vinyl on top of the clear (no metal, a softer gloss, flat); real chrome only on the
shocks; painted steel tubes and rails. Relief tapers to zero over all art so the stock art shows through.

Run: python3 assets/materials/firestn-pbr/generate.py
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


def new_sheet(seed, rough=0.19, metal=0.03, cc=0.95):
    """Solid gloss paint under a deep clear coat: no metallic flake, a faint ripple in roughness and orange peel."""
    s = pg.Surface(SIZE, 256, rough=rough, metal=metal, cc=cc, ao=0.97)
    s.rough += (s.noise(40, 2, seed) - 0.5) * 0.04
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
    stands for script lettering, where the measured area is partly paint between the strokes."""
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
    """Black egg crate grille: staggered rounded slots, deep and matte, between satin black webs."""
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
    s.paint(m, height=-0.25 - 0.35 * holes, rough=0.55 + 0.33 * holes, metal=0.05, cc=0.25 * (1.0 - holes),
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


def cavity(s, mask, depth=0.45, ao=0.32):
    """An opening seen into (bumper slots, gaps): deep, matte and dark."""
    s.paint(mask, height=-depth, rough=0.90, metal=0.0, cc=0.0, ao=ao)
    protect(s, mask)


def recess(s, x0, y0, x1, y1, depth=0.16, feather=1.2):
    """A shallow pressed recess in the paint (handle cups, plate pockets)."""
    m = s.rect(x0, y0, x1, y1, feather)
    s.height -= depth * m
    s.occlude(m * (1.0 - pg.box_blur(s.rect(x0 + 2, y0 + 2, x1 - 2, y1 - 2), 1)), 0.25)
    protect(s, m)


def satin(s, mask, rough=0.36, metal=0.05, cc=0.6, ao=0.85, height=None):
    """Painted steel or trim (frames, brackets, panels): painted steel unless told otherwise, no relief of its own
    unless given."""
    s.paint(mask, rough=rough, metal=metal, cc=cc, ao=ao, height=height)
    protect(s, mask)


# ---------------------------------------------------------------------------------------------------------------------
# Lamp colours (sRGB, emissive maps glow only at dusk and night)

HEAD = (0.98, 0.94, 0.84)
AMBER = (1.0, 0.55, 0.10)
RED = (0.62, 0.04, 0.02)


def firestn1():
    s = new_sheet(701)

    # Right cab side (y 0..104, front toward x 200).
    seam_line(s, 9, 38, 9, 102, 0.30, 1.6, 0.4)
    seam_line(s, 86, 32, 86, 46, 0.30, 1.6, 0.4)
    window(s, [(14, 3), (52, 3), (73.5, 25), (73.5, 37.5), (14, 37.5)], [(17, 5.5), (51, 5.5), (71.5, 26), (71.5, 35), (17, 35)])
    s.paint(s.ellipse(84, 34, 10, 8, 0.4), add_height=0.22)  # mirror, body colour
    wheel_well(
        s,
        [(84, 103), (95, 90), (106, 78), (116, 68), (126, 63), (140, 61), (156, 62), (168, 66), (178, 75), (186, 85),
         (193, 96), (197, 103)],
        shocks=[("y", 133.5, 64, 96, 3.8, 87, 96), ("y", 142, 64, 101, 4.0, 92, 101), ("y", 151.5, 64, 101, 4.0, 92, 101),
                ("y", 161.5, 64, 96, 3.8, 87, 96)],
        tube=(104, 99.5, 190, 99.5, 2.4),
    )
    for r in ((0, 44, 200, 104), ):
        keep_flat_rect(s, *r)  # the pine tree band and fades are airbrushed under the clear: flat paint
    vinyl_rect(s, 0, 45, 113, 65, 0.8)  # sponsor script
    vinyl_rect(s, 0, 65, 93, 81, 0.8)  # the name
    vinyl(s, s.ellipse(123, 59, 10, 5, 0.5))  # oval decal
    vinyl_rect(s, 134, 49, 192, 67, 0.8)  # team logo
    vinyl_rect(s, 0, 91, 97, 104)  # contingency decals ahead of the rear wheel, one region
    seam_line(s, 0, 104.5, 200, 104.5, 0.30, 2.0, 0.5)

    # Left cab side (y 106..208, front toward x 0).
    seam_line(s, 189, 146, 189, 206, 0.30, 1.6, 0.4)
    seam_line(s, 110, 142, 110, 156, 0.30, 1.6, 0.4)
    window(s, [(126, 131), (150, 110), (181, 110), (184, 113), (184, 143.5), (127, 144)],
           [(128.5, 132), (151, 112.5), (180, 112.5), (182, 115), (182, 141.5), (129.5, 142)])
    s.paint(s.ellipse(118, 139, 10, 7, 0.4), add_height=0.22)  # mirror, body colour
    wheel_well(
        s,
        [(2, 208), (8, 200), (14, 192), (20, 186), (28, 180), (36, 174), (46, 171), (58, 171), (68, 174), (78, 180),
         (88, 188), (98, 196), (106, 203), (113, 208)],
        shocks=[("y", 41, 174, 202, 3.6, 193, 202), ("y", 50.5, 174, 207, 4.0, 199, 207), ("y", 61, 174, 207, 4.0, 199, 207),
                ("y", 69, 174, 202, 3.6, 193, 202)],
        tube=(12, 205.5, 108, 205.5, 2.4),
    )
    for r in ((14, 148, 200, 208), ):
        keep_flat_rect(s, *r)
    vinyl_rect(s, 98, 149, 200, 173, 0.8)  # sponsor script
    vinyl_rect(s, 112, 173, 200, 191, 0.8)  # the name
    vinyl_rect(s, 20, 151, 78, 169, 0.8)  # team logo
    vinyl(s, s.ellipse(85, 167, 10, 5, 0.5))  # oval decal
    vinyl_rect(s, 112, 195, 200, 207)  # contingency decals ahead of the rear wheel, one region
    seam_line(s, 0, 208.5, 200, 208.5, 0.30, 2.0, 0.5)

    # Windshield (x 5..128, y 212..243).
    window(s, [(5, 242.5), (9, 229), (15, 218.5), (21, 213), (119, 213), (125, 218.5), (128, 230), (130, 242.5)],
           [(9, 240.5), (12.5, 229), (18, 220), (23.5, 215.5), (117, 215.5), (122, 220), (125, 230), (126.5, 240.5)])

    # Lower lip under the grille (x 0..133, y 243..256): black trim and a dark gap.
    satin(s, s.rect(0, 243, 65, 256, 0.5), rough=0.45, metal=0.05, cc=0.2, ao=0.8, height=0.0)
    cavity(s, s.rect(65, 243, 133, 256, 0.5), 0.2, 0.45)

    # Black vinyl bed cover (x 133..200, y 208..256); script flat.
    vinyl_cover(s, 134, 209, 200, 256, 711)
    keep_flat_rect(s, 162, 220, 180, 254)

    # Chassis rail strip (x 200..229, full height).
    chassis_rail(s, 200, 0, 229, 256, "y")
    vinyl_rect(s, 204, 40, 229, 112)  # sticker clusters, one region each
    vinyl_rect(s, 204, 150, 229, 232)

    # Headlamp turned on its side (x 229..256, y 0..64), on an orange painted mount.
    lamp(s, [(236, 8), (240, 4), (248, 4), (252, 8), (253, 20), (253, 56), (250, 62), (238, 62), (235, 56), (235, 14)],
         HEAD, dome=0.12)
    seam_line(s, 229, 64.5, 256, 64.5, 0.25, 1.6, 0.4)
    seam_line(s, 229, 124.5, 256, 124.5, 0.25, 1.6, 0.4)

    # X braced roll bar panels (x 232..256, y 125..215), filler beside them.
    tube_x_panel(s, 233, 126, 255, 170)
    tube_x_panel(s, 233, 170, 255, 214)
    cavity(s, s.rect(229, 125, 233, 256, 0.3), 0.3, 0.4)
    cavity(s, s.rect(233, 240, 256, 256, 0.3), 0.3, 0.4)

    return finish(s, "FIRESTN1")


def firestn2():
    s = new_sheet(802)

    # Right bed side (y 0..62) and left bed side (y 64..128): rail caps and wheel wells.
    for y0, y1 in ((0, 62), (64, 128)):
        s.height += 0.14 * pg.smoothstep(4.0, 1.5, s.yy - y0) * s.rect(0, y0, 192, y0 + 6)
        seam_line(s, 0, y1 + 1, 192, y1 + 1, 0.30, 2.0, 0.5)
    wheel_well(
        s,
        [(18, 62), (22, 54), (28, 46), (36, 38), (46, 32), (58, 28), (100, 27), (112, 30), (122, 38), (130, 48),
         (134, 55), (137, 62)],
        shocks=[("y", 71, 30, 56, 3.6, 47, 56), ("y", 78.5, 30, 61, 4.0, 53, 61), ("y", 88, 30, 61, 4.0, 53, 61),
                ("y", 97, 30, 56, 3.6, 47, 56)],
        tube=(26, 59.5, 132, 59.5, 2.4),
    )
    wheel_well(
        s,
        [(58, 128), (62, 118), (70, 108), (80, 100), (90, 94), (100, 92), (128, 92), (136, 96), (144, 104), (152, 112),
         (160, 120), (166, 128)],
        shocks=[("y", 95, 95, 124, 3.6, 115, 124), ("y", 104, 95, 127, 4.0, 120, 127), ("y", 114, 95, 127, 4.0, 120, 127),
                ("y", 123, 95, 124, 3.6, 115, 124)],
        tube=(66, 125.5, 160, 125.5, 2.4),
    )
    for r in ((0, 0, 192, 30), (0, 30, 40, 62), (120, 30, 192, 62), (0, 64, 192, 92), (0, 92, 64, 128),
              (140, 92, 192, 120)):
        keep_flat_rect(s, *r)  # the pine tree band and fades are airbrushed under the clear: flat paint
    vinyl_rect(s, 108, 5, 188, 31, 0.8)  # sponsor script
    vinyl_rect(s, 146, 25, 192, 43, 0.8)  # the name
    vinyl_rect(s, 6, 32, 30, 51)  # sponsor sticker
    vinyl_rect(s, 138, 49, 192, 62)  # sponsor stickers, one region
    vinyl_rect(s, 0, 73, 81, 93, 0.8)  # sponsor script
    vinyl_rect(s, 0, 93, 47, 107, 0.8)  # the name
    vinyl_rect(s, 160, 98, 188, 119)  # sponsor sticker
    vinyl_rect(s, 0, 115, 57, 128)  # sponsor stickers, one region

    # Hood (x 0..144, y 130..230): soft centre swell, beveled edges; the lettering stays flat.
    hood = s.rect(0, 130, 144, 230)
    s.height += hood * 0.15 * pg.box_blur(s.rect(12, 144, 132, 218), 10)
    seam_line(s, 0, 130, 144, 130, 0.30, 2.0, 0.5)
    seam_line(s, 0, 231, 144, 231, 0.30, 2.0, 0.5)
    vinyl_rect(s, 32, 158, 116, 173, 0.8)  # sponsor script
    vinyl_rect(s, 33, 173, 117, 181)  # its slogan on a backing strip

    # Front bumper (y 232..256, x 0..144): rolled edges, covered fog lamps and the plate.
    e = np.minimum(s.yy - 232, 256 - s.yy)
    s.height += s.rect(0, 232, 144, 256) * (0.16 * pg.smoothstep(0.5, 4.0, e) - 0.04)
    for x0, x1 in ((8, 28), (117, 138)):
        hous = s.rect(x0, 239, x1, 249, 0.8)
        s.paint(hous, add_height=0.12, rough=0.35, metal=0.0, cc=0.6)  # plastic lamp cover
        s.occlude(np.clip(dilate(hous, 2) - hous, 0, 1), 0.3)
        keep_flat_rect(s, x0 + 3, 240, x1 - 3, 248)
    recess(s, 48, 239.5, 97, 248.5, 0.08, 1.0)
    vinyl_rect(s, 48, 239.5, 97, 248.5)  # plate
    keep_flat_rect(s, 0, 232, 144, 256)

    # Tailgate turned on its side (x 192..256, y 0..176): top cap at x 256, tail lamps at both ends.
    tg = s.rect(192, 0, 256, 176)
    s.height += tg * 0.16 * pg.smoothstep(250.0, 254.0, s.xx)
    s.height -= 0.08 * pg.box_blur(s.rect(198, 18, 246, 158), 4)
    for y0, y1 in ((0.5, 12.5), (163, 175)):
        lamp(s, [(207, y0), (237, y0), (237, y1), (207, y1)], RED, rough=0.08, dome=0.04, ribs=0.05, rib_axis="x",
             rib_period=2.5)
    keep_flat_rect(s, 196, 14, 252, 162)
    vinyl_rect(s, 208, 28, 238, 142)  # name in block letters
    vinyl_rect(s, 195, 38, 209, 142, 0.6)  # team script
    vinyl_rect(s, 239, 42, 251, 138, 0.6)  # owners' script
    vinyl_rect(s, 194, 17, 207, 41)  # sticker
    seam_line(s, 191, 0, 191, 180, 0.30, 2.0, 0.5)
    seam_line(s, 192, 177.5, 256, 177.5, 0.30, 2.0, 0.5)

    # Headlamp (x 150..172, y 136..176), amber corner at its lower end; tube panel, lamp covers beside it.
    lamp(s, [(152, 141), (159, 136.5), (168, 138), (172, 146), (172, 165), (151.5, 165)], HEAD, dome=0.12)
    lamp(s, [(151.5, 165), (172, 165), (172, 176), (151.5, 176)], AMBER, dome=0.04)
    tube_x_panel(s, 172.5, 131, 183, 165)
    satin(s, s.rect(183, 131, 192, 150, 0.5), rough=0.30, metal=0.03, cc=0.6, ao=0.95, height=0.05)
    satin(s, s.rect(172, 165, 192, 180, 0.5), rough=0.32, metal=0.0, cc=0.6, ao=0.95, height=0.0)
    keep_flat_rect(s, 172, 165, 192, 180)
    seam_line(s, 144.5, 130, 144.5, 216, 0.30, 2.0, 0.5)

    # Grille (x 152..250, y 184..213) on an orange painted surround; badge flat.
    honeycomb_grille(s, [(156, 184.5), (246, 184.5), (250.5, 189), (250.5, 208), (246, 212.5), (156, 212.5),
                         (151.5, 208), (151.5, 189)])
    s.paint(s.ellipse(200, 196.5, 8, 3.5, 0.4), height=-0.15, rough=0.20, metal=0.03, cc=0.9, ao=0.8)
    keep_flat(s, s.ellipse(200, 196.5, 9, 4.5))
    seam_line(s, 144, 216, 256, 216, 0.30, 2.0, 0.5)

    # Rear window (x 145..254, y 216..256) in a black frame, the third brake lamp above it.
    satin(s, s.rect(145, 216.5, 256, 256, 0.5), rough=0.70, metal=0.0, cc=0.2, ao=0.75, height=0.0)
    window(s, [(155, 256), (158, 242), (164, 231), (171, 224), (236, 224), (243, 231), (248, 242), (251, 256)],
           [(158, 255), (161, 243), (166.5, 233), (173, 226.5), (234, 226.5), (240.5, 233), (245.5, 243), (248, 255)])
    lamp(s, [(188, 218.5), (213, 218.5), (213, 223), (188, 223)], RED, rough=0.08, dome=0.02)

    return finish(s, "FIRESTN2")


if __name__ == "__main__":
    os.makedirs(MAPS, exist_ok=True)
    for f in (firestn1, firestn2):
        print(" ".join(f()))
