#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Bear Foot truck body (BEARFOOT.TRK: sheets BEARFOO1 and BEARFOO2).

Every map is built from coordinates, procedural shapes and seeded noise: this script reads no game file and no
extracted image. The regions below were measured by eye on the stock 256x256 sheets and are written as numbers in
the sheets' own pixels (origin top left), whatever the size of the map made (512x512).

How the sheets wrap the model (a full size pickup with a crosshair grille):
- BEARFOO1: left cab side and front fender (y 0..98, front toward x 0) with its side window; right bed side
  (y 98..160) and left bed side (y 160..222), each with a painted wheel well; the front bumper turned on its side
  (x 194..222, y 0..152) and the grille with headlamps and amber corner lamps (x 226..254, y 0..176); the rear cab
  window (x 179..217, y 152..222); the black bed cover (x 219..256, y 177..256); a grey skid plate with a V brace
  opening along the bottom (y 222..256).
- BEARFOO2: right cab side and front fender (y 0..98, front toward x 205); the tailgate (y 99..147) with its
  handle cup, a tail lamp at each end and the lower fascia with a plate pocket (y 147..175); the rear step bumper
  with a V opening (y 175..207); the windshield (y 211..252); the hood (x 163..256, y 130..256); a tube frame
  panel (x 205..256, y 0..130) and a pair of round bars (x 176..204, y 99..128).

Materials follow photos of the real truck of 1996 to 1999: solid gloss red paint under a deep clear coat, with the
bear and its claws airbrushed under the clear (the paint itself, flat); the name and the sponsor marks as vinyl on top
of the clear (no metal, a softer gloss, flat); real chrome on the shocks and the light grey edge strip of the front
bumper; the crosshair grille under its black cover, painted silver trim, and painted steel tubes and frames. Chrome goes
only where the stock art is neutral grey or white: the art draws the rest of the front bumper dark brown, so it is the
body's gloss paint. Relief tapers to zero over all art so the stock art shows through.

Run: python3 assets/materials/bearfoot-pbr/generate.py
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


def slat_grille(s, pts, period=2.6, axis="x", duty=0.5):
    """A black slatted grille: thin satin bars across `axis`, deep matte gaps between them."""
    hard = s.poly(pts)
    m = pg.box_blur(hard, 1)
    coord = s.xx if axis == "x" else s.yy
    bars = pg.louvers(coord, period, duty)
    s.paint(m, height=-0.35 + 0.30 * bars, rough=0.88 - 0.28 * bars, metal=0.05, cc=0.08 * bars,
            ao=0.35 + 0.35 * bars)
    protect(s, dilate(hard, 2))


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


def tube(s, x0, y0, x1, y1, axis, rough=0.36, metal=0.05, cc=0.6, height=0.5):
    """A round bar along `axis` filling the rectangle: painted steel by default."""
    m = s.rect(x0, y0, x1, y1, 0.5)
    u = (s.yy - 0.5 * (y0 + y1)) / (0.5 * (y1 - y0)) if axis == "x" else (s.xx - 0.5 * (x0 + x1)) / (0.5 * (x1 - x0))
    prof = pg.cylinder(np.clip(u, -1, 1))
    s.paint(m, height=-0.1 + height * prof, rough=rough, metal=metal, cc=cc, ao=0.75 + 0.25 * prof)
    protect(s, m)


def satin(s, mask, rough=0.36, metal=0.05, cc=0.6, ao=0.85, height=None):
    """Painted steel or trim (frames, brackets, bumpers): painted steel unless told otherwise, no relief of its own
    unless given."""
    s.paint(mask, rough=rough, metal=metal, cc=cc, ao=ao, height=height)
    protect(s, mask)


# ---------------------------------------------------------------------------------------------------------------------
# Lamp colours (sRGB, emissive maps glow only at dusk and night)

HEAD = (0.98, 0.94, 0.84)
AMBER = (1.0, 0.55, 0.10)
RED = (0.62, 0.04, 0.02)

# Materials (roughness, metallic, clearcoat) for the parts that are not paint.
PAINT = dict(rough=0.19, metal=0.03, cc=0.95)  # the body's solid gloss paint, at even values
CHROME = dict(rough=0.12, metal=0.96, cc=0.05)  # real chrome plate
SILVER = dict(rough=0.31, metal=0.50, cc=0.85)  # silver paint on trim, not mirror


def bearfoo1():
    s = new_sheet(301)

    # Left cab side and front fender (y 0..98, front toward x 0).
    seam_line(s, 104, 40, 104, 96, 0.30, 1.6, 0.4)
    seam_line(s, 178.5, 4, 178.5, 96, 0.30, 1.6, 0.4)
    s.height += 0.12 * pg.box_blur(s.rect(0, 50, 190, 54), 2)  # fender and door crease
    window(s, [(105, 39.5), (116, 26), (129, 10), (141, 3.5), (176, 3.5), (178, 6), (178, 39.5)],
           [(114, 37), (124, 22), (134, 12), (144, 6.5), (174.5, 6.5), (175.5, 8), (175.5, 37)])
    s.paint(s.ellipse(113, 30, 8, 8, 0.4), add_height=0.24)  # mirror, body colour
    wheel_well(
        s,
        [(0, 98.5), (0, 71), (6, 66), (16, 62), (30, 60), (70, 60), (82, 63), (90, 70), (95, 80), (99, 90), (101, 98.5)],
        shocks=[("y", 36, 64, 92, 3.8, 82, 92), ("y", 45, 64, 96, 4.2, 86, 96), ("y", 54, 64, 96, 4.2, 86, 96),
                ("y", 63, 64, 92, 3.8, 82, 92)],
        tube=(8, 93.5, 96, 93.5, 2.4),
    )
    for r in ((84, 26, 140, 100), (140, 38, 192, 84), (8, 100, 68, 122)):
        keep_flat_rect(s, *r)  # the bear and its claws are airbrushed under the clear: flat paint
    vinyl_rect(s, 166, 44, 192, 86, 0.6)  # the name in outlined script

    # Right bed side (y 98..160) and left bed side (y 160..222): rail caps, character lines, wheel wells.
    for y0 in (98, 160):
        seam_line(s, 0, y0 + 0.5, 178, y0 + 0.5, 0.30, 1.8, 0.45)
        s.height += 0.14 * pg.smoothstep(4.0, 1.5, s.yy - y0) * s.rect(0, y0, 178, y0 + 6)
        s.height += 0.10 * pg.box_blur(s.rect(0, y0 + 21, 178, y0 + 24), 2)
    wheel_well(
        s,
        [(22, 160), (28, 148), (34, 136), (42, 128), (54, 124), (100, 124), (110, 128), (118, 138), (124, 148),
         (130, 160)],
        shocks=[("y", 65, 128, 156, 3.6, 146, 156), ("y", 73, 128, 159, 4.0, 150, 159), ("y", 83, 128, 159, 4.0, 150, 159),
                ("y", 91, 128, 156, 3.6, 146, 156)],
        tube=(32, 156.5, 122, 156.5, 2.4),
    )
    wheel_well(
        s,
        [(50, 222), (56, 206), (64, 195), (74, 188), (86, 186), (128, 186), (140, 190), (150, 199), (157, 210),
         (162, 222)],
        shocks=[("y", 87, 190, 218, 3.6, 208, 218), ("y", 95, 190, 221, 4.0, 212, 221), ("y", 103, 190, 221, 4.0, 212, 221),
                ("y", 113, 190, 218, 3.6, 208, 218)],
        tube=(60, 218.5, 156, 218.5, 2.4),
    )
    for r in ((10, 100, 72, 124), (6, 130, 42, 142), (118, 100, 178, 150), (0, 162, 62, 218), (114, 164, 178, 186),
              (140, 186, 178, 200)):
        keep_flat_rect(s, *r)
    for r in ((10, 101, 72, 124), (114, 163, 177, 187)):
        vinyl_rect(s, *r, amount=0.8)  # sponsor lettering
    for r in ((6, 128, 48, 142), (139, 187, 178, 201)):
        vinyl_rect(s, *r)  # sponsor stickers with their backing
    vinyl(s, s.poly([(110, 104), (176, 97), (176, 155), (148, 155), (110, 137)]), 0.6)  # the name in outlined script
    vinyl(s, s.poly([(0, 161), (24, 161), (63, 183), (63, 205), (22, 221), (0, 221)]), 0.6)

    # Front bumper, turned (x 194..222, y 0..152): the stock art draws it dark brown, so it is the body's gloss paint,
    # with two openings and a rolled edge strip; only the strip's light grey face (x 216..218) is chrome.
    bump = s.rect(195, 0, 216, 152, 0.6)
    e = np.minimum(s.xx - 195, 216 - s.xx)
    satin(s, bump, ao=0.9, height=0.16 * pg.smoothstep(0.5, 4.0, e), **PAINT)
    for y0, y1 in ((30, 65), (88, 125)):
        cavity(s, s.rect(201, y0, 212, y1, 0.8), 0.35, 0.40)
    tube(s, 215.5, 0, 219.5, 152, "y", **PAINT)
    s.paint(s.rect(216, 0, 218.2, 152, 0.3), **CHROME)
    cavity(s, s.rect(219.5, 0, 226, 176, 0.5), 0.4, 0.35)
    cavity(s, s.rect(192, 0, 195, 152, 0.4), 0.3, 0.4)

    # Grille (x 226..254): the crosshair grille under its black cover, kept dark, with a silver painted surround and
    # bar; headlamps and amber corner lamps.
    satin(s, s.rect(226, 0, 254, 176, 0.5), rough=0.50, metal=0.05, cc=0.2, ao=0.8, height=0.0)
    for x0, x1, y0, y1 in ((231, 240, 28, 150), (243, 251, 32, 146)):
        slat_grille(s, [(x0, y0), (x1, y0), (x1, y1), (x0, y1)], period=2.4, axis="x")
    surround = np.clip(s.rect(240, 28, 253.5, 150, 0.5) - s.rect(242.5, 31, 251, 147, 0.5), 0, 1)
    satin(s, surround, ao=0.95, height=0.32, **SILVER)
    tube(s, 240, 85, 253.5, 95, "x", height=0.45, **SILVER)
    tube(s, 228, 9, 231, 167, "y", height=0.35, **SILVER)
    for y0, y1 in ((9, 28), (150, 167)):
        lamp(s, [(231, y0), (240, y0), (240, y1), (231, y1)], HEAD, dome=0.10)
    for y0, y1 in ((0.5, 9), (167, 175.5)):
        lamp(s, [(227, y0), (240, y0), (240, y1), (227, y1)], AMBER, dome=0.04)

    # Rear cab window (x 179..217, y 152..222) and the filler around it.
    window(s, [(181, 165), (189, 158.5), (198, 159.5), (206, 166), (212, 175), (215, 183), (215.5, 222), (181, 222)],
           [(184, 166), (191, 161), (196, 162), (203, 168), (208, 175), (211, 183), (212, 222), (184, 222)])
    cavity(s, s.rect(176, 96, 192, 152, 0.4), 0.3, 0.4)
    seam_line(s, 178, 152, 178, 222, 0.3, 1.6, 0.5)
    seam_line(s, 217.5, 152, 217.5, 222, 0.3, 1.6, 0.5)

    # Black bed cover (x 219..256, y 177..256).
    vinyl_cover(s, 219, 177, 256, 256, 311)

    # Skid plate along the bottom (y 222..256): painted steel with a rolled top rail and a V braced opening.
    plate = s.rect(0, 222, 216, 256, 0.5)
    satin(s, plate, ao=0.88, height=0.0)
    tube(s, 0, 223, 216, 232, "x", height=0.35)
    v = np.clip(s.poly([(62, 234), (162, 234), (112, 252)]) - s.rect(107, 234, 114, 256), 0, 1)
    cavity(s, pg.box_blur(v, 1), 0.4, 0.3)
    for a, b in (((52, 233), (110, 254)), ((168, 233), (112, 254))):
        brace = pg.line(s.xx, s.yy, a[0], a[1], b[0], b[1], 3.0)
        s.paint(brace, height=0.25, rough=0.34, metal=0.05, cc=0.6, ao=0.9)
    s.paint(s.rect(107, 234, 114, 256, 0.5), height=0.25, rough=0.34, metal=0.05, cc=0.6, ao=0.9)

    return finish(s, "BEARFOO1")


def bearfoo2():
    s = new_sheet(402)

    # Right cab side and front fender (y 0..98, front toward x 205).
    seam_line(s, 17.5, 3, 17.5, 96, 0.30, 1.6, 0.4)
    seam_line(s, 94, 40, 94, 96, 0.30, 1.6, 0.4)
    s.height += 0.12 * pg.box_blur(s.rect(0, 50, 205, 54), 2)
    window(s, [(19, 3), (62, 3), (80, 17), (94, 38.5), (19, 38.5)], [(21.5, 5.5), (61, 5.5), (78, 19), (90, 36), (21.5, 36)])
    s.paint(s.ellipse(85, 30, 8, 8, 0.4), add_height=0.24)  # mirror, body colour
    recess(s, 16, 41, 32, 47, 0.14, 1.0)
    wheel_well(
        s,
        [(95, 98.5), (100, 84), (106, 72), (114, 65), (128, 62), (165, 62), (180, 65), (192, 70), (200, 77), (204, 82),
         (205, 98.5)],
        shocks=[("y", 141, 66, 94, 3.8, 84, 94), ("y", 150, 66, 98, 4.2, 89, 98), ("y", 160, 66, 98, 4.2, 89, 98),
                ("y", 169, 66, 94, 3.8, 84, 94)],
        tube=(104, 95.5, 200, 95.5, 2.4),
    )
    for r in ((30, 38, 112, 100), (0, 52, 40, 88)):
        keep_flat_rect(s, *r)  # the bear and its claws are airbrushed under the clear: flat paint
    vinyl_rect(s, 0, 55, 42, 87, 0.6)  # the name in outlined script
    seam_line(s, 0, 98, 162, 98, 0.30, 2.0, 0.5)

    # Tailgate (y 99..147): top cap, handle cup, tail lamps; lower fascia (y 147..175) with a plate pocket.
    tg = s.rect(0, 99, 160, 147)
    s.height += tg * (0.16 * pg.smoothstep(104.0, 100.0, s.yy))
    s.height -= 0.06 * pg.box_blur(s.rect(16, 108, 146, 142), 4)
    recess(s, 71, 105.5, 89, 113.5, 0.18, 1.0)
    for x0, x1 in ((1, 10), (150, 159)):
        lamp(s, [(x0, 113), (x1, 113), (x1, 143), (x0, 143)], RED, rough=0.08, dome=0.04, ribs=0.05, rib_period=2.5)
    vinyl_rect(s, 13, 113, 75, 127, 0.8)  # maker's name in block letters
    seam_line(s, 0, 147.5, 160, 147.5, 0.30, 1.8, 0.45)
    recess(s, 58, 150, 102, 166, 0.12, 2.0)
    seam_line(s, 160.5, 99, 160.5, 256, 0.30, 2.0, 0.5)

    # Rear step bumper (y 175..207): silver painted, with a rolled top rail and a V braced step opening.
    satin(s, s.rect(0, 175, 160, 207, 0.5), ao=0.9, height=0.0, **SILVER)
    tube(s, 0, 176, 160, 183.5, "x", height=0.4, **SILVER)
    v = np.clip(s.poly([(40, 184), (120, 184), (79, 201)]) - s.rect(76, 184, 81, 207), 0, 1)
    cavity(s, pg.box_blur(v, 1), 0.4, 0.3)
    for a, b in (((32, 184), (79, 203)), ((126, 184), (79, 203))):
        brace = pg.line(s.xx, s.yy, a[0], a[1], b[0], b[1], 2.6)
        s.paint(brace, height=0.22, ao=0.9, **SILVER)
    s.paint(s.rect(76, 184, 81, 203, 0.5), height=0.22, ao=0.9, **SILVER)
    seam_line(s, 0, 207.5, 160, 207.5, 0.30, 2.0, 0.5)

    # Windshield (y 211..252).
    window(s, [(4, 254), (6, 244), (10, 233), (16, 223), (23, 216), (33, 212), (60, 210), (110, 210), (129, 211),
               (140, 215), (147, 223), (152, 233), (155, 244), (158, 254)],
           [(7, 251.5), (9, 243), (13, 234), (19, 225), (25, 219), (35, 214.5), (60, 213), (110, 213), (128, 214),
            (138, 218), (145, 225), (149.5, 234), (152.5, 244), (155, 251.5)])

    # Hood (x 163..256, y 130..256): beveled edges and a soft centre swell; the artwork stays flat.
    hood = s.rect(163, 130, 256, 256)
    s.height += hood * 0.15 * pg.box_blur(s.rect(178, 150, 248, 246), 10)
    seam_line(s, 163, 130, 256, 130, 0.30, 2.0, 0.5)
    keep_flat(s, s.poly([(180, 150), (232, 148), (236, 190), (224, 238), (196, 240), (178, 196)]))  # airbrushed

    # Painted steel: round bars (x 176..204, y 99..128), filler beside them, and the tube frame panel
    # (x 205..256, y 0..130).
    tube(s, 176, 99, 204, 112, "x")
    tube(s, 176, 112, 204, 128, "x")
    cavity(s, s.rect(170, 99, 176, 128, 0.4), 0.3, 0.4)
    cavity(s, s.rect(160, 112, 170, 128, 0.4), 0.3, 0.4)
    satin(s, s.rect(205, 0, 256, 130, 0.5), ao=0.75, height=-0.1)

    return finish(s, "BEARFOO2")


if __name__ == "__main__":
    os.makedirs(MAPS, exist_ok=True)
    for f in (bearfoo1, bearfoo2):
        print(" ".join(f()))
