#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Rampage truck body (TRUCK\\RAMPAGE.TRK): sheets RAMPAGE1 and RAMPAGE2.

Every map is built from coordinates, procedural shapes and seeded noise (docs/PBR_MATERIALS.md). Nothing here reads a
game file: the region rectangles and polygons below are numbers measured by eye on the stock 256x256 sheets, in their
pixels with (0, 0) at the top left, and drawn here at 512x512.

How the two sheets wrap the model (seen in stock renders):
- RAMPAGE1: upper strip (y 0..100) is the right side of the cab and front fender (nose toward +x), lower strip
  (y 100..200) the left side (nose toward -x); the windshield along the bottom; on the right the frame gusset plate,
  the front bumper (turned on its side), the hood with its two stripes and the hard bed cover.
- RAMPAGE2: two strips of bed side (right side y 0..64, rear toward -x; left side y 64..128, rear toward +x), the
  tailgate with its tail lamps and rear bumper, the front fascia (grille and headlamps), a silver bumper strip, the
  frame plate and underbody ladder truss, and the rear cab window (turned on its side).
The real truck of 1997: a solid gloss black body under a deep clear coat, the script lettering airbrushed under the
clear (flat paint here, so the stock art reads as it is), twin white vinyl stripes over the hood, roof, grille and
tailgate, painted silver trim and front bumper, a painted steel frame, and chrome only on the shocks.

Run:  python3 assets/materials/rampage-pbr/generate.py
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
# RAMPAGE1


def rampage1():
    s = body(seed=1101)
    xx, yy = s.xx, s.yy

    # Upper strip: right side of the cab and front fender (rear at x = 0, nose toward +x).
    rail(s, 1.2, 0, 198)
    seam(s, 14.5, 3, 14.5, 82, depth=0.22)            # door rear edge (behind the B-pillar)
    seam(s, 86.0, 30, 89.0, 82, depth=0.22)           # door front edge (A-pillar base to rocker)
    glass(s, [(18, 5), (54, 5), (60, 9), (68, 16), (75, 22), (79, 27), (79, 37), (18, 37)])
    coat(s, s.ellipse(83, 28, 4.5, 3.2), SILVER, ao=0.9, height=0.25, feather=0.5)  # mirror
    rocker(s, [(0, 82), (100, 82), (95, 100), (0, 100)], 82, 100)
    wheel_well(s, 150, 54, 101, 47,
               shocks=[(133, 141, 66, 92, 85), (142, 151, 64, 98, 89), (153, 162, 64, 98, 89), (162, 170, 66, 92, 85)],
               frame=(112, 80, 190, 97))

    # Lower strip: left side of the cab and front fender (nose toward -x).
    rail(s, 101.5, 0, 198)
    seam(s, 184.5, 105, 184.5, 184, depth=0.22)
    seam(s, 113.0, 133, 110.0, 184, depth=0.22)
    glass(s, [(142, 107), (181, 107), (181, 139), (120, 139), (120, 129), (127, 121), (135, 113)])
    coat(s, s.ellipse(117, 130, 4.5, 3.2), SILVER, ao=0.9, height=0.25, feather=0.5)  # mirror
    rocker(s, [(96, 182), (200, 182), (200, 202), (102, 202)], 182, 202)
    wheel_well(s, 49, 156, 201, 47,
               shocks=[(33, 40, 168, 194, 186), (40, 48, 167, 199, 191),
                       (49, 57, 167, 199, 191), (58, 65, 168, 194, 186)],
               frame=(12, 180, 90, 199))

    # Frame gusset plate under the cab (x 200..222): painted steel, two triangular lightening holes.
    steel(s, pg.rect(xx, yy, 200, 0, 222, 148))
    cavity(s, s.poly([(222, 36), (222, 67), (209, 67)]), depth=0.35, ao=0.4)
    cavity(s, s.poly([(209, 76), (222, 76), (222, 107)]), depth=0.35, ao=0.4)
    coat(s, pg.rect(xx, yy, 221.5, 0, 226, 148), FRAME, height=0.12, feather=0.5)

    # Front bumper (turned on its side, x 226..256): painted silver, two recessed lamp pockets left unlit.
    bumper = pg.rect(xx, yy, 226, 0, 256, 148)
    coat(s, bumper, SILVER, ao=0.92, height=0.12 + 0.1 * pg.cylinder((xx - 241) / 15.0))
    for y0, y1 in ((26, 62), (86, 122)):
        pocket = pg.rect(xx, yy, 238, y0, 245, y1)
        cavity(s, grow(pocket, 0.6), depth=0.32, ao=0.5, rough=0.5, metal=0.1)
        s.paint(soft(pg.rect(xx, yy, 239, y0 + 1.5, 244, y1 - 1.5), 0.5), rough=0.1, metal=0.1, cc=0.9, ao=0.7)
    bar(s, pg.rect(xx, yy, 245.5, 0, 248.5, 148), "x", 245.5, 248.5, SILVER, lift=0.2)

    # Hood (x 200..256, y 148..220): a soft crown and edge creases, and the twin white vinyl stripes.
    hood = pg.rect(xx, yy, 200, 149, 256, 219)
    s.height += soft(hood, 2.0) * 0.08 * pg.cylinder((yy - 184) / 36.0)
    seam(s, 200, 149.5, 256, 149.5, depth=0.16, width=1.0)
    seam(s, 200, 218.5, 256, 218.5, depth=0.16, width=1.0)
    for y0, y1 in ((172, 181.5), (188, 198)):
        coat(s, pg.rect(xx, yy, 200, y0, 256, y1), VINYL, feather=0.5)
    # The same stripes over the roof edge above the windshield and the cowl below it.
    for x0, x1 in ((58, 87), (103, 132)):
        for y0, y1 in ((203, 207), (250.5, 256)):
            coat(s, pg.rect(xx, yy, x0, y0, x1, y1), VINYL, feather=0.5)

    # Hard bed cover (x 192..256, y 220..256): satin painted fibreglass with a raised perimeter rim.
    cover = pg.rect(xx, yy, 192, 220, 256, 256)
    s.paint(soft(cover, 0.6), rough=0.42, metal=0.06, cc=0.32, ao=0.93, height=0.0)
    inner = pg.rect(xx, yy, 195, 223, 253, 253)
    rim = np.clip(soft(cover, 0.6) - soft(inner, 1.2), 0, 1)
    s.height += rim * 0.16
    s.height += soft(inner, 3.0) * 0.05 * pg.cylinder((xx - 224) / 32.0)

    # Windshield along the bottom, between the stripe ends.
    glass(s, [(20, 211), (32, 209.5), (95, 208.5), (158, 209.5), (168, 213), (176, 229), (184, 246), (180, 250),
              (95, 250.5), (8, 250), (4, 246), (10, 232), (16, 217)], gasket=1.8)

    # Lettering stays flat (upper strip x 0..102, y 40..96; lower strip x 86..200, y 143..198).
    flatten(s, s.poly([(0, 40), (102, 40), (102, 80), (96, 96), (0, 96)]))
    flatten(s, pg.rect(xx, yy, 86, 143, 200, 198))
    return s


# ---------------------------------------------------------------------------------------------------------------------
# RAMPAGE2


def rampage2():
    s = body(seed=1202)
    xx, yy = s.xx, s.yy

    # Upper strip: right bed side (rear at x = 0, cab toward +x).
    rail(s, 1.2, 0, 180)
    rocker(s, [(3, 44), (30, 44), (24, 63), (3, 63)], 44, 63)
    rocker(s, [(124, 44), (180, 44), (180, 63), (132, 63)], 44, 63)
    wheel_well(s, 78, 19, 65, 47,
               shocks=[(62, 69, 30, 56, 49), (70, 79, 28, 62, 53), (80, 89, 28, 62, 53), (89, 96, 30, 56, 49)],
               frame=(40, 40, 120, 62))

    # Lower strip: left bed side (cab at x = 0, rear toward +x).
    rail(s, 65.2, 0, 180)
    rocker(s, [(3, 108), (56, 108), (48, 127), (3, 127)], 108, 127)
    rocker(s, [(152, 108), (180, 108), (180, 127), (158, 127)], 108, 127)
    wheel_well(s, 103, 84, 129, 47,
               shocks=[(86, 93, 94, 120, 113), (94, 103, 92, 127, 117),
                       (104, 113, 92, 127, 117), (113, 120, 94, 120, 113)],
               frame=(64, 104, 150, 126))

    # Tailgate (x 0..182, y 128..206): panel seams between the lamps, two face creases, recessed handle.
    seam(s, 12.5, 129, 12.5, 179, depth=0.22)
    seam(s, 169.5, 129, 169.5, 179, depth=0.22)
    seam(s, 12.5, 179.5, 169.5, 179.5, depth=0.2)
    seam(s, 0, 128.8, 182, 128.8, depth=0.14, width=1.2)
    s.height -= pg.smoothstep(2.0, 0.0, np.abs(yy - 158.5)) * pg.rect(xx, yy, 13, 150, 169, 166) * 0.06
    s.height += soft(pg.rect(xx, yy, 0, 181, 182, 205), 1.5) * 0.08 * pg.cylinder((yy - 193) / 12.0)
    handle = pg.rect(xx, yy, 81, 134, 101, 142)
    coat(s, np.clip(grow(handle, 1.0) - handle, 0, 1), SILVER, ao=0.85, height=0.12, feather=0.5)
    cavity(s, shrink(handle, 1.0), depth=0.3, ao=0.4, rough=0.6, metal=0.1)
    red = (0.92, 0.06, 0.03)
    for x0, x1 in ((0, 11), (171, 182)):
        coat(s, pg.rect(xx, yy, x0, 142, x1, 174), SILVER, ao=0.9, height=0.1, feather=0.5)
        lamp(s, pg.rect(xx, yy, x0 + 1.5, 144.5, x1 - 1.5, 160.5), red, ribs=("y", 3.0))
        lamp(s, pg.rect(xx, yy, x0 + 1.5, 162, x1 - 1.5, 171), red, ribs=("y", 3.0))
    # Twin white vinyl stripes down the tailgate and over the rear bumper.
    for x0, x1 in ((55, 83), (99, 127)):
        coat(s, pg.rect(xx, yy, x0, 129, x1, 208), VINYL, feather=0.5)

    # Front fascia (y 206..240): a moulded black grille with three rounded bars over black mesh, the stripes crossing
    # the bars, headlamps at both ends.
    s.paint(soft(pg.rect(xx, yy, 30, 209, 150, 239), 0.8), rough=0.3, metal=0.03, cc=0.8, ao=0.75, height=-0.12)
    for x0, x1 in ((34, 88), (96, 147)):
        for y0, y1 in ((217, 224), (228, 234)):
            slot = pg.rect(xx, yy, x0, y0, x1, y1)
            mesh = pg.mesh_grille(xx, yy, 2.0, wire=0.4)
            s.paint(soft(slot, 0.5), rough=0.82, metal=0.1, cc=0.02, ao=0.32 + 0.25 * mesh, height=-0.45 + 0.2 * mesh)
    for y0, y1 in ((208, 216), (224, 228), (235, 239)):
        bar(s, pg.rect(xx, yy, 32, y0, 148, y1), "y", y0, y1, dict(rough=0.22, metal=0.03, cc=0.9), lift=0.3)
        for x0, x1 in ((53, 83), (98, 128)):
            coat(s, pg.rect(xx, yy, x0, y0, x1, y1), VINYL, feather=0.5)
    warm = (0.95, 0.88, 0.7)
    for x0, x1 in ((2, 26), (155, 179)):
        coat(s, pg.rect(xx, yy, x0, 225.5, x1, 237.5), SILVER, ao=0.8, height=0.0, feather=0.5)
        lens = pg.rect(xx, yy, x0 + 1.5, 227, x1 - 1.5, 236)
        lamp(s, lens, warm, rough=0.05, ribs=("x", 2.5), lens_h=0.12)
    # The stripes carry on over the lower valance.
    for x0, x1 in ((96, 114), (125, 144)):
        coat(s, pg.rect(xx, yy, x0, 239, x1, 249), VINYL, feather=0.5)

    # Painted silver bumper strip (x 0..56, y 238..256).
    bar(s, pg.rect(xx, yy, 0, 239, 56, 256), "y", 239, 256, SILVER, lift=0.3)

    # Frame plate under the bed (x 184..212) with two lightening holes, and the underbody ladder truss: painted steel.
    steel(s, pg.rect(xx, yy, 184, 0, 212, 158))
    cavity(s, s.poly([(205, 44), (205, 79), (191, 79)]), depth=0.35, ao=0.4)
    cavity(s, s.poly([(191, 85), (205, 85), (205, 118)]), depth=0.35, ao=0.4)
    coat(s, pg.rect(xx, yy, 205.5, 0, 210.5, 158), FRAME, height=0.12, feather=0.5)
    steel(s, pg.rect(xx, yy, 213, 0, 256, 126), ao=0.6, height=-0.1)

    # Rear cab window (turned on its side), with the stripe ends over the roof beside it.
    for x0, x1 in ((183, 190.5), (246, 256)):
        coat(s, pg.rect(xx, yy, x0, 217.5, x1, 246.5), VINYL, feather=0.5)
    glass(s, [(191, 256), (191, 174), (195, 169), (220, 169), (230, 172), (238, 179), (243, 188), (246, 200),
              (246, 256)], gasket=1.8)

    # Lettering stays flat (right bed side x 118..182, y 4..62; left bed side x 0..52, y 70..120).
    flatten(s, pg.rect(xx, yy, 118, 4, 182, 62))
    flatten(s, pg.rect(xx, yy, 0, 70, 52, 120))
    flatten(s, pg.rect(xx, yy, 86, 208, 96, 220))  # grille badge
    return s


def main():
    os.makedirs(MAPS, exist_ok=True)
    for stem, build in (("RAMPAGE1", rampage1), ("RAMPAGE2", rampage2)):
        written = save(build(), stem)
        print(stem, written)


if __name__ == "__main__":
    main()
