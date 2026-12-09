#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Samson truck body (TRUCK\\SAMSON.TRK): sheets SAMSON1 and SAMSON2.

Every map is built from coordinates, procedural shapes and seeded noise (docs/PBR_MATERIALS.md). Nothing here reads a
game file: the region rectangles and polygons below are numbers measured by eye on the stock 256x256 sheets, in their
pixels with (0, 0) at the top left, and drawn here at 512x512.

How the two sheets wrap the model (seen in stock renders):
- SAMSON1: the top block (y 0..124) is the cab and front fender side, used by both sides; below it the right bed side
  with its banner; the hard bed cover; the front bumper (turned on its side, right column); the grille band with its
  four headlamps and amber corner lamps; a frame skirt and the roof along the bottom.
- SAMSON2: the left bed side with its banner along the top; the fender arm graphic (right column); the hood graphic
  (left block); the rear bumper and the tailgate with its tail lamps (turned on their side); the windshield and the
  rear window (turned); underbody frame pieces.
The real truck of 1998: a solid gloss blue body under a deep clear coat, with the shading, the arms, the chains and
the key-pattern band airbrushed under the clear (flat paint here, no relief that follows the artwork, so the stock
art shows as it is); the name panels on the bed sides and the sticker cluster on the tailgate are vinyl; the
production grille with its four clear headlamps is real chrome, as are the shocks; the frame is painted steel.

Run:  python3 assets/materials/samson-pbr/generate.py
"""

import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
SIZE = 512
K = SIZE / 256.0  # map pixels per stock pixel


# ---------------------------------------------------------------------------------------------------------------------
# Painting helpers (this pack's own; coordinates in stock pixels)
#
# Materials of the real trucks of the late 1990s: a painted fibreglass body (solid gloss colour under a deep clear
# coat, murals airbrushed under the clear), vinyl decals and stickers on top of the clear, silver trim, bumpers and
# grilles mostly painted rather than plated, painted steel tube frames, and real chrome on the shocks.

VINYL = dict(rough=0.31, metal=0.0, cc=0.5)  # cut or printed vinyl decals and stickers
SILVER = dict(rough=0.31, metal=0.5, cc=0.85)  # painted or moulded silver trim
FRAME = dict(rough=0.36, metal=0.05, cc=0.6)  # painted steel tubes, frames and plates
CHROME = dict(rough=0.13, metal=0.96, cc=0.05)  # real chrome plating


def body(seed, rough=0.19, metal=0.03, cc=0.95, flake=0.0):
    """A sheet of gloss paint under a deep clear coat: smooth (its reflections stay clean), a faint roughness
    variation, and `flake`, the metallic variation of a metallic paint (0 for a solid colour)."""
    s = pg.Surface(SIZE, ref=256)
    grain = s.noise(40, 2, seed)
    s.rough[:] = rough + (grain - 0.5) * 0.04
    s.metal[:] = metal + (grain - 0.5) * 2.0 * flake
    s.cc[:] = cc
    s.ao[:] = 0.97
    s.tilt = np.zeros((SIZE, SIZE, 2), np.float32)  # extra normal slope (x, y), added on top of the height relief
    return s


def face_up(s, mask, slope, axis="y"):
    """Turns a band's normal toward the top of the texture (up on the model) by `slope` (tan of the angle): trim
    on a lower body panel that leans under, so it still catches the sky rather than mirroring the ground. For a part
    turned on its side in the sheet, `axis` "x" tilts along the texture's x instead (a negative slope toward x = 0)."""
    s.tilt[..., 0 if axis == "x" else 1] += soft(mask, 1.0) * slope


def save(s, stem, strength=2.5):
    """Writes the normal (height relief plus tilt), ORM and, when anything glows, emissive maps."""
    n = pg.height_to_normal(s.height, strength).astype(np.float32)[..., :3] / 255.0 * 2.0 - 1.0
    sx = n[..., 0] / n[..., 2] + s.tilt[..., 0]
    sy = n[..., 1] / n[..., 2] + s.tilt[..., 1]
    inv = 1.0 / np.sqrt(sx * sx + sy * sy + 1.0)
    out = np.empty((SIZE, SIZE, 4), np.uint8)
    out[..., 0] = np.clip((sx * inv * 0.5 + 0.5) * 255.0 + 0.5, 0, 255)
    out[..., 1] = np.clip((sy * inv * 0.5 + 0.5) * 255.0 + 0.5, 0, 255)
    out[..., 2] = np.clip((inv * 0.5 + 0.5) * 255.0 + 0.5, 0, 255)
    out[..., 3] = 255
    pg.save_rgba(os.path.join(MAPS, f"{stem}_N.png"), out)
    pg.save_rgba(os.path.join(MAPS, f"{stem}_ORM.png"), pg.pack_orm(s.ao, s.rough, s.metal, s.cc))
    written = [f"{stem}_N.png", f"{stem}_ORM.png"]
    if (s.emissive > 1e-3).any():
        e = np.clip(s.emissive * 255.0 + 0.5, 0, 255).astype(np.uint8)
        alpha = np.full((SIZE, SIZE, 1), 255, np.uint8)
        pg.save_rgba(os.path.join(MAPS, f"{stem}_E.png"), np.concatenate([e, alpha], 2))
        written.append(f"{stem}_E.png")
    return written


def soft(mask, px=1.0):
    """Feathers a mask over about `px` stock pixels."""
    return pg.box_blur(mask, max(1, int(round(px * K * 0.5))))


def grow(mask, px):
    """A mask widened by about `px` stock pixels (soft edge)."""
    return pg.smoothstep(0.02, 0.3, pg.box_blur(mask, max(1, int(round(px * K)))))


def shrink(mask, px):
    """A mask narrowed by about `px` stock pixels (soft edge)."""
    return pg.smoothstep(0.7, 0.98, pg.box_blur(mask, max(1, int(round(px * K)))))


def coat(s, mask, mat, ao=None, height=None, feather=0.6):
    """Paints one of the materials above (VINYL, SILVER, FRAME, CHROME) into a region."""
    s.paint(soft(mask, feather), ao=ao, height=height, **mat)


def vinyl(s, mask):
    """A flat vinyl decal or sticker region on top of the clear coat: a touch less glossy than the paint."""
    flatten(s, mask)
    coat(s, mask, VINYL, feather=0.5)


def glass(s, pts, gasket=1.6):
    """Tinted glass recessed in a matte rubber gasket that follows the pane's outline."""
    core = s.poly(pts)
    outer = grow(core, gasket)
    inner = shrink(core, gasket * 0.5)
    ring = np.clip(outer - inner, 0.0, 1.0)
    s.paint(ring, rough=0.84, metal=0.0, cc=0.03, ao=0.6, height=0.1)
    s.paint(inner, rough=0.06, metal=0.04, cc=0.98, ao=0.96, height=-0.14)


def seam(s, x0, y0, x1, y1, depth=0.2, width=1.0, ao=0.3):
    """A panel or door line: a narrow groove with a little occlusion."""
    m = pg.line(s.xx, s.yy, x0, y0, x1, y1, width)
    s.height -= m * depth
    s.occlude(m, ao)


def bar(s, mask, axis, c0, c1, mat, lift=0.28):
    """A trim bar of material `mat` with a rounded profile across `axis` ('y': a bar running along x, between
    y = c0 and c1)."""
    coord = s.yy if axis == "y" else s.xx
    u = (coord - 0.5 * (c0 + c1)) / max(0.5 * (c1 - c0), 1e-3)
    coat(s, mask, mat, ao=0.95, height=0.05 + lift * pg.cylinder(u), feather=0.8)


def tube(s, x0, y0, x1, y1, width):
    """A welded frame tube along a segment: painted steel with a round profile."""
    dx, dy = x1 - x0, y1 - y0
    t = np.clip(((s.xx - x0) * dx + (s.yy - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0.0, 1.0)
    d = np.hypot(s.xx - (x0 + t * dx), s.yy - (y0 + t * dy))
    m = pg.line(s.xx, s.yy, x0, y0, x1, y1, width)
    s.paint(m, ao=0.86, height=-0.1 + 0.4 * pg.cylinder(d / (0.5 * width + 0.5)), **FRAME)


def rocker(s, pts, y0, y1):
    """Painted silver rocker trim along the bottom of a side: rounded, turned a little toward the sky."""
    m = s.poly(pts)
    bar(s, m, "y", y0, y1, SILVER, lift=0.22)
    face_up(s, m, 0.5)


def wheel_well(s, cx, top, base, rx, shocks, frame, lip=True, shape=None):
    """A dark matte wheel well under an elliptical arch (or the polygon `shape`), with a raised fender lip, the frame
    members drawn inside it (painted steel) and the four chrome shock absorbers."""
    if shape is None:
        dx = (s.xx - cx) / rx
        arch_y = base - (base - top) * np.sqrt(np.clip(1.0 - dx * dx, 0.0, 1.0))
        inside = ((s.yy >= arch_y) & (np.abs(dx) <= 1.0) & (s.yy <= base + 2)).astype(np.float32)
        d = arch_y - s.yy  # distance above the arch edge, stock pixels
        flare = pg.smoothstep(4.5, 1.0, d) * pg.smoothstep(-0.5, 1.0, d) * (np.abs(dx) <= 1.06)
        edge = pg.smoothstep(1.2, 0.0, np.abs(d)) * (np.abs(dx) <= 1.0)
    else:
        inside = s.poly(shape)
        above = (s.yy < base - 0.5).astype(np.float32)
        flare = np.clip(grow(inside, 4.0) - grow(inside, 0.6), 0.0, 1.0) * above
        edge = np.clip(grow(inside, 1.2) - shrink(inside, 1.2), 0.0, 1.0) * above
    well = soft(inside, 1.5)
    if lip:
        s.height += flare * 0.22
        s.occlude(edge, 0.35)
    s.paint(well, rough=0.9, metal=0.05, cc=0.02, ao=0.38, height=-0.42)
    fx0, fy0, fx1, fy1 = frame
    fm = soft(pg.rect(s.xx, s.yy, fx0, fy0, fx1, fy1), 1.0) * well
    member = pg.cylinder((s.yy - 0.5 * (fy0 + fy1)) / max(0.5 * (fy1 - fy0), 1.0))
    s.paint(fm, ao=0.55, height=-0.3 + 0.18 * member, **FRAME)
    for x0, x1, y0, y1, cy in shocks:
        u = (s.xx - 0.5 * (x0 + x1)) / (0.5 * (x1 - x0))
        m = soft(pg.rect(s.xx, s.yy, x0, y0, x1, y1), 0.6)
        shaft = pg.smoothstep(cy - 0.8, cy + 0.8, s.yy)
        cyl = pg.cylinder(u)
        collar = np.exp(-((s.yy - (y0 + 2.0)) / 1.0) ** 2) * 0.12
        s.paint(m, rough=0.15 - 0.04 * shaft, metal=0.95 + 0.02 * shaft, cc=0.05, ao=0.72 + 0.22 * cyl,
                height=-0.15 + 0.5 * cyl + collar)
        face_up(s, m, 0.3)


def lamp(s, mask, color, rough=0.07, ribs=None, lens_h=0.16):
    """A lamp lens: smooth clear plastic over a faceted reflector, glowing `color` at night."""
    m = soft(mask, 0.6)
    h = lens_h
    if ribs is not None:
        axis, period = ribs
        coord = s.yy if axis == "y" else s.xx
        h = lens_h + 0.06 * np.sin(coord * (2 * np.pi / period))
    s.paint(m, rough=rough, metal=0.05, cc=0.96, ao=0.95, height=h, emissive=color)


def cavity(s, mask, depth=0.4, ao=0.35, rough=0.88, metal=0.1):
    s.paint(soft(mask, 0.8), rough=rough, metal=metal, cc=0.02, ao=ao, height=-depth)


def steel(s, mask, ao=0.82, height=0.0):
    """Painted frame steel: plates, rails and brackets."""
    coat(s, mask, FRAME, ao=ao, height=height, feather=0.8)


def flatten(s, mask):
    """Tapers all relief to zero over decals and murals so the stock art stays legible."""
    m = soft(mask, 2.0)
    s.height *= 1.0 - m


def rail(s, y, x0, x1, lift=0.14, width=1.6):
    """A rounded body edge (bed rail cap, beltline) running along x."""
    m = np.exp(-((s.yy - y) / width) ** 2) * pg.rect(s.xx, s.yy, x0, y - 4, x1, y + 4)
    s.height += m * lift


# ---------------------------------------------------------------------------------------------------------------------
# SAMSON1


def samson1():
    s = body(seed=3101)
    xx, yy = s.xx, s.yy

    # Artwork stays flat (done first, so the real parts painted over it keep their relief): the bed banner, the cape
    # drape on the fender, the knuckles and the roof picture.
    flatten(s, pg.rect(xx, yy, 0, 125, 212, 197))
    flatten(s, s.poly([(96, 125), (110, 60), (232, 52), (232, 125)]))
    flatten(s, pg.rect(xx, yy, 146, 228, 256, 256))
    flatten(s, pg.rect(xx, yy, 175, 197, 256, 256))
    flatten(s, pg.rect(xx, yy, 78, 205, 104, 218))  # grille badge
    # The vinyl name panel on the right bed side (the wheel well is cut out of it below).
    vinyl(s, s.poly([(14, 126), (201, 126), (201, 177), (150, 177), (140, 170), (60, 160), (40, 168), (14, 170)]))

    # Cab and front fender side (both sides; nose toward -x).
    rail(s, 1.2, 0, 230)
    glass(s, [(133, 38), (150, 26), (168, 12), (176, 10), (216, 10), (219, 14), (220, 44), (214, 47), (196, 42),
              (178, 38), (160, 42), (140, 45), (134, 43)])
    wheel_well(s, 72, 68, 124, 58,
               shocks=[(58, 65, 87, 112, 106), (66, 74, 86, 118, 111), (77, 85, 86, 118, 111), (86, 92, 87, 112, 106)],
               frame=(35, 98, 112, 120),
               shape=[(16, 125), (18, 96), (26, 72), (34, 67), (50, 70), (70, 76), (90, 80), (108, 86), (122, 94),
                      (132, 104), (136, 125)])

    # Right bed side (y 125..197) under its banner.
    rail(s, 125.6, 0, 210)
    wheel_well(s, 100, 152, 197, 62,
               shocks=[(70, 77, 160, 186, 180), (79, 87, 159, 192, 185),
                       (90, 98, 159, 192, 185), (100, 106, 160, 186, 180)],
               frame=(50, 170, 140, 195))

    # Hard bed cover (x 212..256, y 132..197): satin painted fibreglass with a raised rim.
    cover = pg.rect(xx, yy, 212, 132, 256, 197)
    s.paint(soft(cover, 0.6), rough=0.42, metal=0.06, cc=0.32, ao=0.93, height=0.0)
    inner = pg.rect(xx, yy, 215, 135, 253, 194)
    s.height += np.clip(soft(cover, 0.6) - soft(inner, 1.2), 0, 1) * 0.16
    s.height += soft(inner, 3.0) * 0.05 * pg.cylinder((xx - 234) / 22.0)

    # Front bumper (turned on its side, x 232..256, y 0..130): painted like the body (its key band is airbrushed),
    # rounded face.
    bumper = pg.rect(xx, yy, 232, 0, 256, 130)
    s.height += soft(bumper, 0.6) * 0.1 * pg.cylinder((xx - 244) / 12.0)
    seam(s, 232.5, 0, 232.5, 130, depth=0.16, width=1.0)

    # Grille band (y 197..228): the production chrome grille with black slots, four headlamps, amber corner lamps.
    bar(s, pg.rect(xx, yy, 0, 197, 175, 228.5), "y", 197, 228.5, CHROME, lift=0.12)
    for y0, y1 in ((200, 207), (216, 224)):
        slot = pg.rect(xx, yy, 40, y0, 135, y1)
        mesh = pg.mesh_grille(xx, yy, 2.0, wire=0.4)
        s.paint(soft(slot, 0.5), rough=0.8, metal=0.1, cc=0.02, ao=0.34 + 0.25 * mesh, height=-0.4 + 0.18 * mesh)
    bar(s, pg.rect(xx, yy, 40, 208, 135, 215), "y", 208, 215, CHROME, lift=0.3)
    warm = (0.95, 0.9, 0.75)
    for x0, x1 in ((10, 38), (136, 164)):
        for y0, y1 in ((199, 208), (215, 225)):
            lens = pg.rect(xx, yy, x0 + 0.8, y0 + 0.8, x1 - 0.8, y1 - 0.8)
            lamp(s, lens, warm, rough=0.05, ribs=("x", 2.5), lens_h=0.1)
    for x0, x1 in ((0.5, 9), (166, 174.5)):
        lamp(s, pg.rect(xx, yy, x0, 199, x1, 226), (0.9, 0.42, 0.04), rough=0.06, ribs=("y", 2.0), lens_h=0.12)

    # Frame skirt (x 0..145, y 228..256): a painted steel side plate with a welded tube truss in a V, open between the
    # tubes.
    steel(s, pg.rect(xx, yy, 0, 228.5, 146, 256), ao=0.7, height=-0.08)
    cavity(s, s.poly([(40, 237.5), (104, 237.5), (72, 251)]), depth=0.45, ao=0.3, rough=0.9, metal=0.1)
    for (x0, y0), (x1, y1), w in (((30, 236), (114, 236), 2.0), ((32, 234.5), (72, 253), 2.5),
                                  ((112, 234.5), (72, 253), 2.5), ((72, 237), (72, 252), 2.0),
                                  ((57, 245), (67, 237.5), 2.0), ((77, 237.5), (87, 245), 2.0)):
        tube(s, x0, y0, x1, y1, w)

    return s


# ---------------------------------------------------------------------------------------------------------------------
# SAMSON2


def samson2():
    s = body(seed=3202)
    xx, yy = s.xx, s.yy

    # Artwork stays flat (done first, so the real parts painted over it keep their relief): the bed banner, the fender
    # arm, the hood and the tailgate stickers.
    flatten(s, pg.rect(xx, yy, 0, 0, 212, 66))
    flatten(s, pg.rect(xx, yy, 210, 0, 256, 156))
    flatten(s, pg.rect(xx, yy, 0, 68, 118, 256))
    flatten(s, pg.rect(xx, yy, 150, 88, 192, 210))
    flatten(s, pg.rect(xx, yy, 228, 156, 256, 222))
    # Vinyl: the name panel on the left bed side (the wheel well is cut out of it below) and the sticker cluster on
    # the tailgate between the tail lamps.
    vinyl(s, s.poly([(6, 2), (192, 2), (192, 58), (180, 52), (160, 45), (60, 38), (40, 50), (6, 52)]))
    vinyl(s, pg.rect(xx, yy, 146, 87, 193, 211))

    # Left bed side (y 0..66) under its banner.
    rail(s, 1.2, 0, 210)
    wheel_well(s, 121, 30, 66, 69,
               shocks=[(104, 111, 34, 60, 54), (113, 121, 33, 66, 59), (124, 132, 33, 66, 59), (134, 140, 34, 60, 54)],
               frame=(85, 45, 175, 66))

    # Rear bumper (turned on its side, x 118..148): painted like the body (its key band is airbrushed), rounded face.
    s.height += soft(pg.rect(xx, yy, 118, 70, 148, 225), 1.0) * 0.1 * pg.cylinder((xx - 133) / 15.0)
    seam(s, 148.5, 70, 148.5, 225, depth=0.18)

    # Tailgate (turned on its side, x 148..195, y 70..225): lamp seams, top edge, tail lamps in silver bezels.
    seam(s, 150, 86.5, 193, 86.5, depth=0.2)
    seam(s, 150, 211.5, 193, 211.5, depth=0.2)
    seam(s, 193.5, 70, 193.5, 225, depth=0.16, width=1.2)
    for y0, y1 in ((71.5, 85.5), (212.5, 226)):
        coat(s, pg.rect(xx, yy, 158, y0, 194, y1), SILVER, ao=0.9, height=0.08, feather=0.5)
        lamp(s, pg.rect(xx, yy, 160, y0 + 1.5, 192, y1 - 1.5), (0.92, 0.06, 0.03), ribs=("x", 3.0))

    # Windshield and rear window (turned on their side); the roof strip beside the windshield stays paint.
    glass(s, [(200, 221), (200, 163), (203, 159), (218, 159), (226, 163), (228, 170), (228, 221)], gasket=1.8)
    glass(s, [(203, 256), (210, 233), (213, 229), (256, 229), (256, 256)], gasket=1.8)

    # Underbody frame (x 112..195, y 225..256): painted steel with two silver rods.
    steel(s, pg.rect(xx, yy, 112, 226, 196, 256), ao=0.65, height=-0.08)
    for x0, x1 in ((124, 146), (153, 180)):
        bar(s, pg.rect(xx, yy, x0, 238, x1, 244), "y", 238, 244, SILVER, lift=0.3)

    return s


def main():
    os.makedirs(MAPS, exist_ok=True)
    for stem, build in (("SAMSON1", samson1), ("SAMSON2", samson2)):
        written = save(build(), stem)
        print(stem, written)


if __name__ == "__main__":
    main()
