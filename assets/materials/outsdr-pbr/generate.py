#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Outsiders truck body (OUTSDR.TRK, model outsdr2: sheets OUTSDR21 and
OUTSDR22).

Every map is built from coordinates, procedural shapes and seeded noise: this script reads no game file and no
extracted image. The regions below were measured by eye on the stock 256x256 sheets and are written as numbers in
the sheets' own pixels (origin top left), whatever the size of the map made (512x512).

How the sheets wrap the model (a custom show body with a fanged nose and bone fangs along the bed):
- OUTSDR21: the right body side (y 0..112, front toward x 222) with its side window, an airbrushed band of teeth
  and a black lower edge; a tube frame panel (x 222..256, y 0..112); the split windshield (y 128..158); the hood
  (x 0..85, y 160..256); a panel of bone slats (x 85..168, y 165..256); the rear panel (x 168..256, y 116..256).
- OUTSDR22: the left body side (y 0..112, front toward x 0); a tube frame panel (x 208..256, y 0..170); the bed
  rail cap (y 112..135); dark chassis tubes (y 135..192); five bone fangs (x 0..142, y 192..256); the big front
  fangs (x 140..218, y 135..256); two small white trim pieces (x 222..256, y 168..256).

Materials follow photos of the real truck (The Outsiders, 1998): solid gloss ivory paint under a deep clear coat, with
the tan and brown shading, the teeth and the blood spatter airbrushed under the clear (the paint itself, flat); the
names as vinyl lettering on top of the clear (no metal, a softer gloss, flat); painted steel tubes and frames. The
truck has no lamps of its own on these sheets, so the pack has no emissive maps. Relief tapers to zero over all art
so the stock art shows through.

Run: python3 assets/materials/outsdr-pbr/generate.py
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


def finish(s, stem, strength=2.4):
    flat = pg.box_blur(np.clip(s.flat, 0, 1), 2) * (1.0 - np.clip(s.keep, 0, 1))
    smooth = pg.box_blur(s.height, 6)
    s.height = smooth + (s.height - smooth) * (1.0 - flat)
    return s.save(MAPS, stem, strength=strength)


def cavity(s, mask, depth=0.45, ao=0.32):
    """An opening seen into (bumper slots, gaps): deep, matte and dark."""
    s.paint(mask, height=-depth, rough=0.90, metal=0.0, cc=0.0, ao=ao)
    protect(s, mask)


def satin(s, mask, rough=0.36, metal=0.05, cc=0.6, ao=0.85, height=None):
    """Painted steel or trim (frames, brackets, panels): painted steel unless told otherwise, no relief of its own
    unless given."""
    s.paint(mask, rough=rough, metal=metal, cc=cc, ao=ao, height=height)
    protect(s, mask)


def enamel(s, mask):
    """Painted fibreglass under airbrushed art (teeth, fangs): the body's own gloss paint, flat under the artwork."""
    s.paint(mask, ao=0.95)
    keep_flat(s, mask)


def outsdr21():
    s = new_sheet(901)

    # Right body side (y 0..112, front toward x 222): side window, teeth band, black lower edge.
    window(s, [(32, 8), (81, 8), (85.5, 14), (89.5, 38.5), (27, 39.5), (29, 15)],
           [(34.5, 11), (79, 11), (83, 17), (86.5, 36), (30, 37), (31.5, 18)])
    s.height += 0.10 * pg.box_blur(s.rect(20, 41, 100, 44), 2)  # sill under the window
    enamel(s, s.poly([(84, 66), (120, 56), (170, 58), (214, 62), (216, 100), (84, 104)]))
    jaw = s.rect(0, 98, 222, 112, 1.0)
    s.paint(jaw, add_height=-0.12)  # airbrushed dark lower edge: the same paint
    seam_line(s, 0, 112.5, 222, 112.5, 0.30, 2.0, 0.5)
    keep_flat_rect(s, 0, 42, 100, 98)
    keep_flat_rect(s, 0, 0, 30, 42)
    vinyl_rect(s, 39, 47, 93, 63, 0.8)  # names in vinyl lettering
    vinyl_rect(s, 25, 66, 114, 84, 0.8)

    # Tube frame panel (x 222..256, y 0..112): painted steel.
    satin(s, s.rect(222, 0, 256, 112, 0.5), ao=0.8, height=0.0)
    s.height += 0.25 * pg.box_blur(np.maximum(pg.line(s.xx, s.yy, 239, 0, 239, 112, 4.0),
                                                np.maximum(s.rect(224, 2, 254, 6), s.rect(224, 106, 254, 110))), 1)

    # Split windshield (y 128..158) with the bone pillar between the panes.
    window(s, [(21, 128), (73.5, 128), (76, 150), (70, 157.5), (12, 158), (8.5, 155.5)],
           [(23.5, 131), (71, 131), (73, 149), (68, 155), (15, 155.5), (12, 153.5)])
    window(s, [(86, 128), (140.5, 128), (148.5, 142), (152, 156.5), (100, 157.5), (85.5, 155)],
           [(90, 131), (138.5, 131), (145.5, 142), (148.5, 153.5), (101.5, 154.5), (88.5, 151.5)])
    seam_line(s, 0, 113.5, 168, 113.5, 0.25, 1.6, 0.4)

    # Hood (x 0..85, y 160..256): a soft crown, flat under the airbrush.
    s.height += 0.14 * pg.box_blur(s.rect(6, 168, 80, 252), 10)
    keep_flat_rect(s, 4, 166, 82, 250)

    # Bone slat panel (x 85..168, y 165..256): the body's gloss paint, slats flat.
    s.paint(s.rect(86, 165, 168, 256, 0.6), ao=0.9, height=0.0)
    keep_flat_rect(s, 86, 165, 168, 256)
    seam_line(s, 85, 160, 85, 256, 0.30, 1.8, 0.5)

    # Rear panel (x 168..256, y 116..256): beveled border, lettering panel and spatter flat.
    rp = s.rect(168, 116, 256, 256)
    e = np.minimum(np.minimum(s.xx - 168, 256 - s.xx), np.minimum(s.yy - 116, 256 - s.yy))
    s.height += rp * 0.14 * pg.smoothstep(1.0, 6.0, e)
    keep_flat_rect(s, 172, 120, 252, 252)
    vinyl_rect(s, 194, 138, 216, 252, 0.8)  # names in vinyl lettering
    vinyl_rect(s, 216, 154, 236, 244, 0.8)
    seam_line(s, 168, 116, 168, 256, 0.30, 2.0, 0.5)

    return finish(s, "OUTSDR21")


def outsdr22():
    s = new_sheet(1002)

    # Left body side (y 0..112, front toward x 0).
    window(s, [(135, 8), (182, 8), (186, 14), (190, 38.5), (128, 40), (131, 20)],
           [(136.5, 11), (180.5, 11), (183.5, 16), (186.5, 36), (131.5, 37), (133.5, 22)])
    s.height += 0.10 * pg.box_blur(s.rect(120, 42, 200, 45), 2)
    enamel(s, s.poly([(0, 60), (40, 56), (90, 56), (140, 66), (142, 100), (0, 100)]))
    jaw = s.rect(0, 96, 208, 112, 1.0)
    s.paint(jaw, add_height=-0.12)  # airbrushed dark lower edge: the same paint
    keep_flat_rect(s, 100, 42, 208, 96)
    keep_flat_rect(s, 180, 0, 208, 42)
    vinyl_rect(s, 147, 47, 193, 63, 0.8)  # names in vinyl lettering
    vinyl_rect(s, 133, 66, 205, 84, 0.8)
    seam_line(s, 0, 112.5, 208, 112.5, 0.30, 2.0, 0.5)

    # Tube frame panel (x 208..256, y 0..170): dark gaps, painted steel tubes along its frame.
    satin(s, s.rect(208, 0, 256, 170, 0.5), rough=0.50, cc=0.3, ao=0.7, height=-0.1)
    frame = np.maximum.reduce([s.rect(209, 1, 213, 169), s.rect(251, 1, 255, 169), s.rect(209, 1, 255, 5),
                               s.rect(209, 165, 255, 169), s.rect(209, 68, 255, 72)])
    s.paint(pg.box_blur(frame, 1), height=0.2, rough=0.34, metal=0.05, cc=0.6, ao=0.9)

    # Bed rail cap (y 112..135): a rounded cap in the body's gloss paint, its bone artwork flat.
    cap = s.rect(0, 113, 182, 135, 0.6)
    u = (s.yy - 124.0) / 11.0
    s.paint(cap, height=0.30 * pg.cylinder(np.clip(u, -1, 1)), ao=0.92)
    protect(s, cap)
    cavity(s, s.rect(182, 113, 208, 135, 0.4), 0.3, 0.45)

    # Dark chassis tubes (y 135..168, x 0..142) above a grey frame panel (y 168..192): painted steel.
    chassis = s.rect(0, 135, 142, 168, 0.5)
    satin(s, chassis, rough=0.80, cc=0.0, ao=0.45, height=-0.25)
    for a, b, w in (((4, 140), (72, 160), 1.6), ((140, 140), (72, 160), 1.6), ((2, 138), (142, 138), 1.6)):
        t = pg.line(s.xx, s.yy, a[0], a[1], b[0], b[1], w) * chassis
        s.paint(t, height=0.05, rough=0.36, metal=0.05, cc=0.6, ao=0.75)
    satin(s, s.rect(0, 168, 142, 192, 0.5), ao=0.75, height=-0.05)
    cavity(s, s.poly([(6, 172), (96, 172), (110, 188), (6, 188)]), 0.25, 0.4)

    # Five bone fangs (x 0..142, y 192..256): each a softly rounded piece in the body's gloss paint, its artwork
    # flat.
    for x0, x1 in ((1, 20), (23, 46), (50, 79), (85, 116), (119, 142)):
        f = s.rect(x0, 193, x1, 256, 0.6)
        u = (s.xx - 0.5 * (x0 + x1)) / (0.5 * (x1 - x0))
        s.paint(f, height=0.28 * pg.cylinder(np.clip(u, -1, 1)), ao=0.95)
        protect(s, f)

    # Big front fangs (x 140..218, y 135..256): gloss paint, flat under the artwork.
    enamel(s, s.rect(142, 135, 218, 256, 0.6))

    # Small white trim pieces (x 222..256, y 168..256), in the body's gloss paint.
    s.paint(s.rect(222, 168, 256, 256, 0.5), ao=0.95, height=0.0)
    protect(s, s.rect(222, 168, 256, 256, 0.5))
    cavity(s, s.rect(218, 170, 224, 256, 0.3), 0.3, 0.45)

    return finish(s, "OUTSDR22")


if __name__ == "__main__":
    os.makedirs(MAPS, exist_ok=True)
    for f in (outsdr21, outsdr22):
        print(" ".join(f()))
