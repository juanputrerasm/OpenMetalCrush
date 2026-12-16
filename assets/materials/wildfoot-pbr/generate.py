#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Wildfoot truck body (WILDFOOT.TRK: sheets WILDFOO1 and WILDFOO2).

Every map is built from coordinates, procedural shapes and seeded noise: this script reads no game file and no
extracted image. The regions below were measured by eye on the stock 256x256 sheets and are written as numbers in
the sheets' own pixels (origin top left), whatever the size of the map made (512x512).

How the sheets wrap the model (a full size pickup):
- WILDFOO1: the front bumper across the top (y 0..44) with two covered fog lamps and a plate; the left cab side
  and front fender (y 45..150, front toward x 0) with its side window and painted wheel well; the left bed side
  (y 156..215); the grille (x 10..118, y 222..252); a windshield half (x 118..186, y 218..256); a chassis rail
  strip (x 202..235, y 45..170); a black vinyl bed cover (x 200..256, y 170..256).
- WILDFOO2: the right cab side and front fender (y 0..104, front toward x 196); the right bed side (y 110..170);
  the tailgate (y 176..225) with a tail lamp at each end; two headlamps (x 8..76, y 232..254 and x 233..254,
  y 56..110); the hood centre strip (x 186..222, y 148..256); a rear window half with the cab marker lamp
  (x 222..252, y 168..256); the other chassis rail strip (x 200..232, y 0..140); X braced tube panels.

Materials follow photos of the real truck of 1996 to 1999: solid gloss teal, white and yellow paint under a deep clear
coat, with the name and the pinstripes airbrushed under the clear (the paint itself, flat); sponsor marks as vinyl on
top of the clear (no metal, a softer gloss, flat); a white painted front bumper; real chrome only on the shocks;
painted steel tubes and rails. Relief tapers to zero over all art so the stock art shows through.

Run: python3 assets/materials/wildfoot-pbr/generate.py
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


def wildfoo1():
    s = new_sheet(501)

    # Front bumper (y 0..44): white painted, not chrome: rolled top edge, teal lower valance, covered fog lamps and
    # the plate.
    e = np.minimum(s.yy, 44 - s.yy)
    s.height += s.rect(0, 0, 256, 44) * (0.16 * pg.smoothstep(0.5, 5.0, e) - 0.04)
    s.height -= 0.08 * pg.box_blur(s.rect(0, 29, 256, 31), 1)
    seam_line(s, 0, 44.5, 256, 44.5, 0.30, 2.0, 0.5)
    for x0, x1 in ((15, 50), (200, 241)):
        hous = s.rect(x0, 15, x1, 29, 0.8)
        s.paint(hous, add_height=0.12, rough=0.35, metal=0.0, cc=0.6)  # plastic lamp cover
        s.occlude(np.clip(dilate(hous, 2) - hous, 0, 1), 0.3)
        keep_flat_rect(s, x0 + 6, 17, x1 - 6, 27)
    recess(s, 84, 15.5, 176, 28.5, 0.08, 1.0)
    vinyl_rect(s, 86, 16.5, 174, 27.5)  # plate
    keep_flat_rect(s, 0, 30, 256, 43)  # airbrushed swirls

    # Left cab side and front fender (y 45..150, front toward x 0).
    seam_line(s, 104, 88, 104, 128, 0.30, 1.6, 0.4)
    seam_line(s, 198.5, 46, 198.5, 148, 0.30, 1.6, 0.4)
    window(s, [(130.5, 72), (151, 50.5), (187, 50.5), (190.5, 54), (190.5, 86), (187, 89), (130.5, 89)],
           [(133, 73), (152, 53), (186, 53), (188, 56), (188, 85), (185, 87), (133, 87)])
    s.paint(s.ellipse(119, 82, 10, 8, 0.4), add_height=0.22)  # mirror, body colour
    wheel_well(
        s,
        [(8, 150), (12, 138), (18, 128), (26, 120), (38, 114), (52, 112), (68, 112), (82, 115), (94, 121), (104, 130),
         (112, 140), (118, 150)],
        shocks=[("y", 47, 115, 143, 3.6, 133, 143), ("y", 55, 115, 147, 4.0, 138, 147), ("y", 65, 115, 147, 4.0, 138, 147),
                ("y", 73, 115, 143, 3.6, 133, 143)],
        tube=(16, 146.5, 112, 146.5, 2.4),
    )
    for r in ((0, 94, 200, 118), (100, 116, 200, 150)):
        keep_flat_rect(s, *r)  # the name and stripes are airbrushed under the clear: flat paint
    vinyl_rect(s, 9, 97, 65, 113, 0.8)  # team logo
    vinyl_rect(s, 65, 103, 97, 113, 0.8)
    vinyl_rect(s, 145, 145, 181, 155, 0.8)  # sponsor lettering on the rocker
    s.paint(s.rect(0, 150, 200, 156, 0.6), add_height=0.06, rough=0.30)  # rocker
    seam_line(s, 0, 150.5, 200, 150.5, 0.25, 1.6, 0.4)

    # Left bed side (y 156..215): rail cap, wheel well.
    s.height += 0.14 * pg.smoothstep(4.0, 1.5, s.yy - 156) * s.rect(0, 156, 200, 162)
    seam_line(s, 0, 156.5, 200, 156.5, 0.30, 1.8, 0.45)
    wheel_well(
        s,
        [(55, 215), (60, 202), (68, 192), (78, 185), (90, 181), (128, 181), (140, 186), (150, 192), (160, 200),
         (168, 207), (175, 215)],
        shocks=[("y", 99, 184, 211, 3.6, 201, 211), ("y", 107, 184, 214, 4.0, 206, 214), ("y", 117, 184, 214, 4.0, 206, 214),
                ("y", 125, 184, 211, 3.6, 201, 211)],
        tube=(64, 212.5, 170, 212.5, 2.4),
    )
    for r in ((0, 158, 200, 208), (0, 208, 60, 216)):
        keep_flat_rect(s, *r)
    vinyl(s, s.ellipse(30, 170, 15, 7, 0.5))  # oval decal
    vinyl_rect(s, 147, 165, 171, 184)  # sponsor stickers with their backing
    vinyl_rect(s, 149, 184, 169, 191)
    vinyl_rect(s, 13, 207, 57, 217, 0.8)  # sponsor lettering on the rocker
    seam_line(s, 0, 215.5, 200, 215.5, 0.30, 2.0, 0.5)

    # Grille (x 10..118, y 222..252) and its badge.
    honeycomb_grille(s, [(15, 222.5), (113, 222.5), (118, 228), (118, 247), (113, 252), (15, 252), (10, 247), (10, 228)])
    s.paint(s.ellipse(56, 233.5, 9, 4, 0.4), height=-0.15, rough=0.20, metal=0.03, cc=0.9, ao=0.8)
    keep_flat(s, s.ellipse(56, 233.5, 10, 5))
    cavity(s, s.rect(113.5, 216, 116.5, 256, 0.3), 0.3, 0.4)

    # Windshield half (x 118..186, y 218..256); its straight right edge is the windshield's centre.
    window(s, [(117, 254), (119, 244), (123, 235), (128, 227), (134, 221.5), (186, 221.5), (186, 254)],
           [(120, 252), (122, 244), (126, 236), (131, 228.5), (137, 224), (186, 224), (186, 252)])
    cavity(s, s.rect(186, 216, 190, 256, 0.3), 0.3, 0.4)
    tube_x_panel(s, 187, 220, 201, 239)
    cavity(s, s.rect(187, 239, 201, 256, 0.3), 0.3, 0.4)

    # Chassis rail strip (x 202..235, y 45..170), filler beside it, white block (x 190..200, y 152..170).
    chassis_rail(s, 202, 45, 235, 170, "y")
    vinyl_rect(s, 209, 78, 233, 142)  # contingency sticker cluster, one region
    cavity(s, s.rect(236, 96, 256, 170, 0.4), 0.3, 0.4)
    satin(s, s.rect(190, 152, 200, 170, 0.5), rough=0.30, metal=0.03, cc=0.6, ao=0.95, height=0.05)

    # Black vinyl bed cover (x 200..256, y 170..256); its script stays flat.
    vinyl_cover(s, 201, 171, 256, 256, 511)
    keep_flat_rect(s, 208, 196, 252, 222)

    return finish(s, "WILDFOO1")


def wildfoo2():
    s = new_sheet(602)

    # Right cab side and front fender (y 0..104, front toward x 196).
    seam_line(s, 10, 38, 10, 102, 0.30, 1.6, 0.4)
    seam_line(s, 92, 40, 92, 82, 0.30, 1.6, 0.4)
    window(s, [(13, 3), (50.5, 3), (72.5, 25), (72.5, 38.5), (13, 38.5)],
           [(16, 5.5), (49.5, 5.5), (70.5, 26), (70.5, 36), (16, 36)])
    s.paint(s.ellipse(84, 34, 10, 8, 0.4), add_height=0.22)  # mirror, body colour
    wheel_well(
        s,
        [(85, 104), (88, 94), (94, 84), (102, 76), (112, 69), (124, 65), (150, 64), (162, 66), (172, 72), (180, 80),
         (187, 88), (192, 96), (196, 104)],
        shocks=[("y", 131, 67, 96, 3.6, 87, 96), ("y", 140, 67, 101, 4.0, 93, 101), ("y", 149, 67, 101, 4.0, 93, 101),
                ("y", 157, 67, 96, 3.6, 87, 96)],
        tube=(94, 100.5, 190, 100.5, 2.4),
    )
    for r in ((0, 44, 200, 72), (0, 72, 100, 104), (130, 46, 200, 64)):
        keep_flat_rect(s, *r)  # the name and stripes are airbrushed under the clear: flat paint
    vinyl_rect(s, 139, 49, 197, 65, 0.8)  # team logo
    vinyl_rect(s, 105, 57, 141, 67, 0.8)
    vinyl_rect(s, 23, 94, 61, 104, 0.8)  # sponsor lettering on the rocker
    seam_line(s, 0, 104.5, 200, 104.5, 0.30, 2.0, 0.5)
    s.paint(s.rect(0, 105, 186, 110, 0.6), add_height=0.06, rough=0.30)

    # Right bed side (y 110..170).
    s.height += 0.14 * pg.smoothstep(4.0, 1.5, s.yy - 110) * s.rect(0, 110, 186, 116)
    wheel_well(
        s,
        [(17, 170), (22, 160), (30, 150), (40, 142), (52, 136), (64, 134), (96, 134), (108, 137), (118, 145), (124, 152),
         (128, 160), (132, 170)],
        shocks=[("y", 67, 137, 164, 3.6, 154, 164), ("y", 74.5, 137, 168, 4.0, 160, 168), ("y", 84, 137, 168, 4.0, 160, 168),
                ("y", 93, 137, 164, 3.6, 154, 164)],
        tube=(26, 167.5, 128, 167.5, 2.4),
    )
    for r in ((0, 110, 186, 134), (0, 120, 40, 150), (120, 140, 186, 170), (130, 110, 186, 132)):
        keep_flat_rect(s, *r)
    vinyl(s, s.ellipse(152, 122.5, 18, 8, 0.5))  # oval decal
    vinyl_rect(s, 7, 122, 33, 141)  # sponsor stickers with their backing
    vinyl_rect(s, 9, 141, 31, 148)
    vinyl_rect(s, 147, 160, 177, 172, 0.8)  # sponsor lettering on the rocker
    seam_line(s, 0, 170.5, 186, 170.5, 0.25, 1.6, 0.4)
    keep_flat(s, s.rect(186, 104, 200, 148))

    # Tailgate (y 176..225): top cap, stamped recess, tail lamps, lower edge.
    tg = s.rect(0, 176, 186, 225)
    s.height += tg * (0.16 * pg.smoothstep(181.0, 177.0, s.yy))
    s.height -= 0.08 * pg.box_blur(s.rect(20, 182, 166, 220), 4)
    for x0, x1 in ((2, 14), (172, 184)):
        lamp(s, [(x0, 184), (x1, 184), (x1, 212), (x0, 212)], RED, rough=0.08, dome=0.04, ribs=0.05, rib_period=2.5)
        lamp(s, [(x0, 212), (x1, 212), (x1, 218), (x0, 218)], (0.0, 0.0, 0.0), rough=0.06, dome=0.03)  # reverse, unlit
    keep_flat_rect(s, 16, 178, 186, 224)
    vinyl_rect(s, 35, 179, 151, 191, 0.6)  # owners' script
    vinyl_rect(s, 45, 191, 149, 213)  # name in block letters
    vinyl_rect(s, 55, 211, 137, 223, 0.6)  # team script
    seam_line(s, 0, 225.5, 186, 225.5, 0.30, 1.8, 0.45)
    seam_line(s, 0, 175.5, 186, 175.5, 0.30, 1.8, 0.45)

    # Headlamps: one lying flat (x 8..76, y 232..254) and one turned (x 233..254, y 56..110), amber at the outer end.
    lamp(s, [(12, 250), (16, 241), (22, 235.5), (30, 233.5), (57, 233.5), (57, 253), (14, 253)], HEAD, dome=0.12)
    lamp(s, [(57, 233.5), (68, 235), (74, 240), (76, 246), (74, 252), (57, 253)], AMBER, dome=0.05)
    lamp(s, [(237, 60), (247, 60), (251, 66), (253, 80), (253, 108), (238, 108), (236, 96), (236, 66)], HEAD, dome=0.12)

    # X braced tube panels and vents (x 78..176, y 230..256; x 233..256, y 0..56 and 110..170).
    tube_x_panel(s, 79, 231, 106, 255)
    tube_x_panel(s, 106, 231, 133, 255)
    vent = s.rect(134, 231, 165, 255, 0.5)
    slots = pg.louvers(s.yy, 3.0, 0.5)
    s.paint(vent, height=-0.30 + 0.25 * slots, rough=0.85 - 0.3 * slots, metal=0.05, cc=0.0, ao=0.45 + 0.3 * slots)
    protect(s, vent)
    cavity(s, s.rect(165, 226, 186, 256, 0.3), 0.3, 0.4)
    tube_x_panel(s, 234, 1, 255, 28)
    tube_x_panel(s, 234, 28, 255, 55)
    tube_x_panel(s, 234, 111, 255, 140)
    tube_x_panel(s, 234, 140, 255, 168)

    # Chassis rail strip (x 200..232, y 0..140).
    chassis_rail(s, 200, 0, 232, 140, "y")
    vinyl_rect(s, 205, 38, 233, 112)  # contingency sticker cluster, one region

    # Hood centre strip (x 186..222, y 148..256), its oval decal flat.
    hood = s.rect(186, 148, 222, 256)
    s.height += hood * 0.12 * pg.box_blur(s.rect(192, 156, 216, 252), 6)
    vinyl(s, s.ellipse(204.5, 205, 12, 39))
    cavity(s, s.rect(222, 140, 234, 166, 0.4), 0.3, 0.4)

    # Rear window half (x 222..252, y 168..256) and the cab marker lamp at its edge; the straight left edge is
    # the window's centre.
    window(s, [(224, 256), (224, 172), (230, 168.5), (241, 170), (248, 177), (250.5, 190), (251, 256)],
           [(224, 256), (224, 176), (230, 171.5), (240, 173), (245.5, 179), (248, 191), (248, 256)])
    lamp(s, [(248.5, 233), (251.5, 233), (251.5, 256), (248.5, 256)], RED, rough=0.08, dome=0.02)

    return finish(s, "WILDFOO2")


if __name__ == "__main__":
    os.makedirs(MAPS, exist_ok=True)
    for f in (wildfoo1, wildfoo2):
        print(" ".join(f()))
