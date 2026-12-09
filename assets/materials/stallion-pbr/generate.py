#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Black Stallion truck body (TRUCK\\STALLION.TRK): sheets STALLIO1 and STALLIO2.

Every map is built from coordinates, procedural shapes and seeded noise (docs/PBR_MATERIALS.md). Nothing here reads a
game file: the region rectangles and polygons below are numbers measured by eye on the stock 256x256 sheets, in their
pixels with (0, 0) at the top left, and drawn here at 512x512.

How the two sheets wrap the model (seen in stock renders):
- STALLIO1: upper strip (y 0..120) is the left side of the cab and front fender (nose toward -x), the strip below it
  (y 122..186) the left bed side; under them the frame rail skirt (shared by both sides); along the bottom the
  headlamp (both headlamps) and frame pieces; on the right the grille (turned on its side), the windshield (turned)
  and the hard bed cover.
- STALLIO2: upper strip is the right side of the cab and front fender (nose toward +x), then the right bed side; the
  tailgate with its tail lamps along the bottom; on the right a frame box, the front bumper (turned on its side), a
  small vent, the rear cab window (turned) and the high-mounted stop lamp beside it.
The real truck: gloss black under a deep clear coat, probably with a fine metallic flake; the grid lines (tape or
airbrush) and the cut vinyl lettering stay flat paint here (no relief and no regions that follow the letters) so the
stock art reads as it is. It carried more real chrome than most trucks of its day: the grille, the front bumper and
headlamp surrounds, and the shocks. The frame is painted steel.

Run:  python3 assets/materials/stallion-pbr/generate.py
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
# STALLIO1


def stallio1():
    s = body(seed=2101, rough=0.2, metal=0.11, flake=0.03)
    xx, yy = s.xx, s.yy

    # Upper strip: left side of the cab and front fender (nose toward -x).
    rail(s, 1.2, 0, 214)
    seam(s, 203.5, 3, 203.5, 117, depth=0.22)          # door rear edge, behind the B-pillar
    seam(s, 112.0, 40, 109.0, 117, depth=0.22)         # door front edge, from the mirror down
    glass(s, [(162, 4), (196, 3), (200, 7), (200, 38), (197, 40), (140, 40), (138, 36), (138, 26), (145, 18), (156, 7)])
    mirror = s.poly([(118, 42), (126, 30), (138, 28), (138, 44), (122, 46)])
    s.paint(soft(mirror, 0.6), rough=0.24, metal=0.03, cc=0.85, ao=0.9, height=0.2)  # black moulded mirror
    wheel_well(s, 62, 68, 118, 52,
               shocks=[(45, 52, 78, 104, 96), (55, 63, 76, 110, 101), (65, 73, 76, 110, 101), (75, 81, 78, 104, 96)],
               frame=(25, 86, 100, 108))

    # Left bed side (y 122..186, cab toward +x).
    rail(s, 123.0, 0, 214)
    wheel_well(s, 120, 138, 187, 50,
               shocks=[(102, 110, 147, 174, 168), (112, 120, 146, 180, 174), (125, 133, 146, 180, 174),
                       (135, 141, 147, 174, 168)],
               frame=(80, 158, 160, 182))

    # Frame rail skirt under the body (y 186..226): a painted steel side plate with two rounded chords along the top
    # and a welded tube truss in a V below them, open between the tubes.
    skirt = pg.rect(xx, yy, 0, 186, 206, 226)
    steel(s, skirt, ao=0.62, height=-0.12)
    bar(s, pg.rect(xx, yy, 0, 186, 206, 191.5), "y", 186, 191.5, FRAME, lift=0.2)
    bar(s, pg.rect(xx, yy, 10, 192, 198, 195.5), "y", 192, 195.5, FRAME, lift=0.14)
    cavity(s, s.poly([(42, 195.5), (166, 195.5), (104, 220)]), depth=0.45, ao=0.3, rough=0.9, metal=0.1)
    for (x0, y0), (x1, y1), w in (((36, 192), (104, 222), 3.5), ((172, 192), (104, 222), 3.5),
                                  ((88, 195), (75, 207), 2.5), ((104, 195), (104, 209), 2.5),
                                  ((104, 209), (96, 217), 2.5), ((104, 209), (112, 217), 2.5),
                                  ((117, 195), (132, 209), 2.5)):
        tube(s, x0, y0, x1, y1, w)

    # Headlamp (x 0..62, y 226..256; both headlamps): chrome housing, clear lens, amber corner lamp.
    coat(s, pg.rect(xx, yy, 0, 227, 62, 256), CHROME, ao=0.92, height=0.05, feather=0.5)
    lamp(s, s.poly([(14, 233), (36, 231), (42, 233), (42, 250), (12, 250), (10, 244)]), (0.95, 0.9, 0.75), rough=0.05,
         ribs=("x", 2.5), lens_h=0.14)
    lamp(s, pg.rect(xx, yy, 42.5, 232, 52, 250), (0.9, 0.45, 0.05), rough=0.06, ribs=("y", 2.0), lens_h=0.14)

    # Frame pieces along the bottom (x 64..206, y 224..256): painted steel with dark gaps and a silver rail.
    steel(s, pg.rect(xx, yy, 64, 224, 206, 256), ao=0.7, height=-0.05)
    bar(s, pg.rect(xx, yy, 145, 245, 206, 250), "y", 245, 250, SILVER, lift=0.15)

    # Grille (turned on its side, x 216..256, y 0..122): black mesh in a chrome surround, chrome lip.
    s.paint(soft(pg.rect(xx, yy, 214, 0, 226, 122), 0.5), rough=0.35, metal=0.03, cc=0.5, ao=0.85)
    frame_out = pg.rect(xx, yy, 225, 6, 249, 114)
    frame_in = pg.rect(xx, yy, 227.5, 8.5, 246.5, 111.5)
    coat(s, np.clip(frame_out - frame_in, 0, 1), CHROME, ao=0.9, height=0.2, feather=0.4)
    mesh = pg.mesh_grille(xx + 0.5 * (np.floor(yy / 3.0) % 2), yy, 3.0, wire=0.45)
    s.paint(soft(frame_in, 0.4), rough=0.7, metal=0.45, cc=0.05, ao=0.38 + 0.3 * mesh, height=-0.4 + 0.22 * mesh)
    bar(s, pg.rect(xx, yy, 248, 0, 256, 122), "x", 248, 256, CHROME, lift=0.25)

    # Windshield (turned on its side).
    glass(s, [(215, 195), (215, 131), (218, 128), (230, 129), (240, 135), (247, 142), (249, 150), (251, 195)],
          gasket=1.8)

    # Hard bed cover (x 207..256, y 196..256): satin painted fibreglass with a raised rim.
    cover = pg.rect(xx, yy, 207, 196, 256, 256)
    s.paint(soft(cover, 0.6), rough=0.42, metal=0.06, cc=0.32, ao=0.93, height=0.0)
    inner = pg.rect(xx, yy, 210, 199, 253, 253)
    s.height += np.clip(soft(cover, 0.6) - soft(inner, 1.2), 0, 1) * 0.16
    s.height += soft(inner, 3.0) * 0.05 * pg.cylinder((xx - 231.5) / 24.5)

    # Lettering stays flat; the grid graphics are paint already.
    flatten(s, pg.rect(xx, yy, 106, 50, 216, 76))
    flatten(s, pg.rect(xx, yy, 0, 124, 66, 163))
    flatten(s, pg.rect(xx, yy, 234, 50, 244, 72))  # grille badge
    return s


# ---------------------------------------------------------------------------------------------------------------------
# STALLIO2


def stallio2():
    s = body(seed=2202, rough=0.2, metal=0.11, flake=0.03)
    xx, yy = s.xx, s.yy

    # Upper strip: right side of the cab and front fender (nose toward +x).
    rail(s, 1.2, 0, 222)
    seam(s, 13.0, 3, 13.0, 117, depth=0.22)
    seam(s, 106.0, 40, 109.0, 117, depth=0.22)
    glass(s, [(20, 4), (54, 4), (62, 10), (72, 20), (80, 28), (81, 37), (79, 40), (19, 40), (16, 37), (16, 7)])
    mirror = s.poly([(82, 30), (92, 28), (103, 44), (96, 46), (82, 44)])
    s.paint(soft(mirror, 0.6), rough=0.24, metal=0.03, cc=0.85, ao=0.9, height=0.2)  # black moulded mirror
    wheel_well(s, 158, 68, 118, 52,
               shocks=[(140, 147, 78, 104, 98), (149, 157, 76, 110, 103),
                       (159, 167, 76, 110, 103), (169, 176, 78, 104, 98)],
               frame=(118, 92, 200, 110))

    # Right bed side (y 122..188, rear at x = 0).
    rail(s, 123.0, 0, 222)
    wheel_well(s, 94, 138, 189, 50,
               shocks=[(75, 82, 150, 176, 170), (84, 92, 148, 184, 176),
                       (95, 103, 148, 184, 176), (106, 113, 150, 176, 170)],
               frame=(52, 162, 136, 186))

    # Tailgate (x 0..195, y 188..256): lamp-to-lamp seams, a crease above the bumper, red lamps with reverse lenses.
    seam(s, 15.5, 190, 15.5, 220, depth=0.22)
    seam(s, 180.5, 190, 180.5, 220, depth=0.22)
    seam(s, 15.5, 220.5, 180.5, 220.5, depth=0.2)
    seam(s, 0, 189.0, 195, 189.0, depth=0.14, width=1.2)
    s.height += soft(pg.rect(xx, yy, 0, 222, 195, 256), 1.5) * 0.08 * pg.cylinder((yy - 239) / 17.0)
    for x0, x1 in ((1.5, 14.5), (181.5, 194.5)):
        coat(s, pg.rect(xx, yy, x0 - 0.5, 201, x1 + 0.5, 239), SILVER, ao=0.9, height=0.08, feather=0.5)
        lamp(s, pg.rect(xx, yy, x0 + 1, 203, x1 - 1, 228), (0.92, 0.06, 0.03), ribs=("y", 2.5))
        lamp(s, pg.rect(xx, yy, x0 + 1, 229, x1 - 1, 237.5), (0.55, 0.52, 0.48), rough=0.05, ribs=("x", 2.0))

    # Frame box (x 224..250, y 0..28) and the small vent beside the rear window (x 196..210, y 190..230).
    steel(s, pg.rect(xx, yy, 224, 0, 250, 28), ao=0.7)
    vent = pg.rect(xx, yy, 196, 190, 210, 230)
    s.paint(soft(vent, 0.5), rough=0.5, metal=0.1, cc=0.1, ao=0.6 + 0.3 * pg.louvers(yy, 3.0),
            height=-0.2 + 0.2 * pg.louvers(yy, 3.0))

    # Front bumper (turned on its side, x 226..256, y 28..176): real chrome with three dark slots.
    bumper = pg.rect(xx, yy, 226, 28, 256, 177)
    coat(s, bumper, CHROME, ao=0.94, height=0.1 + 0.12 * pg.cylinder((xx - 241) / 15))
    face_up(s, bumper, 0.45, axis="x")  # catches the sky, not the ground
    for y0, y1 in ((38, 61), (78, 123), (147, 169)):
        slot = s.poly([(238, y0), (243, y0), (245.5, y0 + 4), (245.5, y1 - 4), (243, y1), (238, y1), (235.5, y1 - 4),
                       (235.5, y0 + 4)])
        cavity(s, slot, depth=0.4, ao=0.35, rough=0.85, metal=0.1)

    # Rear cab window (turned) and the high-mounted stop lamp beside it.
    glass(s, [(215, 256), (215, 196), (219, 192), (238, 192), (244, 197), (247, 205), (248, 256)], gasket=1.8)
    lamp(s, pg.rect(xx, yy, 248, 238, 252.5, 255), (0.92, 0.06, 0.03), ribs=("y", 2.0))

    # Lettering stays flat; the grid graphics are paint already.
    flatten(s, pg.rect(xx, yy, 0, 52, 106, 93))
    flatten(s, pg.rect(xx, yy, 144, 126, 224, 150))
    return s


def main():
    os.makedirs(MAPS, exist_ok=True)
    for stem, build in (("STALLIO1", stallio1), ("STALLIO2", stallio2)):
        written = save(build(), stem)
        print(stem, written)


if __name__ == "__main__":
    main()
