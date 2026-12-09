#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Stinger truck body (TRUCK\\STINGER.TRK): sheets STINGER1 and STINGER2.

Every map is built from coordinates, procedural shapes and seeded noise (docs/PBR_MATERIALS.md). Nothing here reads a
game file: the region rectangles and polygons below are numbers measured by eye on the stock 256x256 sheets, in their
pixels with (0, 0) at the top left, and drawn here at 512x512.

How the two sheets wrap the model (seen in stock renders):
- STINGER1: upper strip (y 0..106) is the right side of the cab and front fender (nose toward +x), the strip below it
  (y 106..210) the left side (nose toward -x); along the bottom the rear lower side panel with the rear wheel well
  (both sides), a small recessed panel, the top of the tail, and the headlamp (both headlamps) over a black vent.
- STINGER2: the front bumper (turned on its side), the two sides of the tail, the roof, the windshield (turned), the
  lower side skirts, the rear panel under the tail, the rear face and tip of the tail, the hood picture, the panel
  under the bumpers and the grille.
The real truck of 1997-98: deep gloss purple under a deep clear coat, probably with a fine metallic flake; the fade
along the lower sides with its dark shards, the portraits and the name lettering airbrushed under the clear, and the
logos cut vinyl (all flat paint here, no relief and no regions that follow the artwork, so the stock art shows as it
is); the sticker clusters on the skirts and the plates on the front bumper are vinyl regions; the trim is painted, the
frame painted steel, and only the shocks are chrome. Its lamps were not working lamps, so their night glow is modest.

Run:  python3 assets/materials/stinger-pbr/generate.py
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
# STINGER1


def stinger1():
    s = body(seed=4101, rough=0.2, metal=0.11, flake=0.03)
    xx, yy = s.xx, s.yy

    # Artwork stays flat (done first, so the real parts painted over it keep their relief): lettering, portraits and
    # the flame pattern on both sides, and the top of the tail.
    flatten(s, pg.rect(xx, yy, 0, 40, 256, 106))
    flatten(s, pg.rect(xx, yy, 0, 0, 62, 46))
    flatten(s, pg.rect(xx, yy, 0, 144, 256, 210))
    flatten(s, pg.rect(xx, yy, 188, 106, 256, 162))
    flatten(s, pg.rect(xx, yy, 128, 210, 210, 256))

    # Upper strip: right side of the cab and front fender (nose toward +x).
    rail(s, 1.2, 0, 252)
    glass(s, [(72, 8), (75, 4), (114, 4), (127, 16), (128, 36), (124, 39), (74, 39), (71, 36)])
    wheel_well(s, 196, 64, 106, 54,
               shocks=[(178, 185, 72, 98, 92), (187, 195, 71, 104, 97),
                       (197, 205, 71, 104, 97), (206, 212, 72, 98, 92)],
               frame=(158, 82, 235, 104))

    # Lower strip: left side of the cab and front fender (nose toward -x).
    rail(s, 107.2, 0, 252)
    glass(s, [(141, 109), (182, 109), (186, 112), (186, 141), (183, 144), (130, 144), (128, 141), (128, 121)])
    wheel_well(s, 60, 166, 210, 56,
               shocks=[(44, 50, 176, 202, 195), (53, 60, 175, 208, 200),
                       (63, 70, 175, 208, 200), (72, 77, 176, 202, 195)],
               frame=(22, 185, 100, 208))

    # Rear lower side panel (y 210..256, both sides): the rear wheel well fills most of it.
    wheel_well(s, 55, 215, 256, 46,
               shocks=[(36, 42, 216, 242, 236), (46, 53, 214, 250, 242),
                       (56, 62, 214, 250, 242), (64, 70, 216, 242, 236)],
               frame=(18, 228, 92, 250),
               shape=[(10, 257), (14, 240), (28, 218), (40, 215), (92, 215), (100, 224), (100, 257)])
    recess = pg.rect(xx, yy, 101, 216, 124, 249)
    s.paint(soft(recess, 0.6), ao=0.75, height=-0.16)

    # Headlamp (both headlamps) in a painted silver bezel within its red surround, over a black louvered vent. Not a
    # working lamp on the real truck: a modest glow.
    housing = s.poly([(216, 236), (216, 220), (221, 214), (246, 214), (252, 221), (253, 236)])
    coat(s, housing, SILVER, ao=0.9, height=0.05, feather=0.5)
    lamp(s, s.poly([(218, 234), (218, 222), (222, 216), (244, 216), (250, 222), (251, 234)]), (0.55, 0.52, 0.44),
         rough=0.05, ribs=("x", 2.5), lens_h=0.14)
    vent = pg.rect(xx, yy, 216, 239, 252, 256)
    lv = pg.louvers(xx, 3.0, duty=0.5)
    s.paint(soft(vent, 0.5), rough=0.75, metal=0.1, cc=0.05, ao=0.4 + 0.3 * lv, height=-0.35 + 0.25 * lv)
    return s


# ---------------------------------------------------------------------------------------------------------------------
# STINGER2


def stinger2():
    s = body(seed=4202, rough=0.2, metal=0.11, flake=0.03)
    xx, yy = s.xx, s.yy

    # Artwork stays flat (done first): the tail sides, the roof picture, the stickers on the skirts, the rear face of
    # the tail and the hood picture.
    flatten(s, pg.rect(xx, yy, 26, 0, 160, 100))
    flatten(s, pg.rect(xx, yy, 0, 140, 170, 225))
    flatten(s, pg.rect(xx, yy, 160, 0, 210, 92))
    flatten(s, pg.rect(xx, yy, 105, 100, 170, 145))
    flatten(s, pg.rect(xx, yy, 210, 90, 256, 160))
    flatten(s, pg.rect(xx, yy, 168, 158, 226, 216))
    # The two vinyl sticker clusters on the skirts.
    vinyl(s, s.poly([(42, 106), (126, 106), (106, 130), (60, 130)]))
    vinyl(s, pg.rect(xx, yy, 145, 147, 163, 213))

    # Front bumper (turned on its side, x 0..26, y 0..148): painted like the body, rounded face, three vinyl plates.
    bumper = pg.rect(xx, yy, 0, 0, 26.5, 149)
    s.height += soft(bumper, 0.6) * 0.12 * pg.cylinder((xx - 13) / 13.0)
    for y0, y1 in ((9, 28), (48, 98), (119, 138)):
        coat(s, pg.rect(xx, yy, 9, y0, 16, y1), VINYL, ao=0.9, feather=0.5)

    # Windshield (turned on its side).
    glass(s, [(212, 90), (211, 10), (214, 7), (222, 8), (236, 15), (246, 22), (248, 28), (250, 90)], gasket=1.8)

    # Rear panel under the tail (x 170..210, y 100..160): painted steel with a cross-braced box.
    panel = pg.rect(xx, yy, 170, 100, 210, 160)
    steel(s, panel, ao=0.85, height=0.0)
    box_out = pg.rect(xx, yy, 173, 104, 207, 156)
    box_in = pg.rect(xx, yy, 176, 107, 204, 153)
    s.height += np.clip(soft(box_out, 0.6) - soft(box_in, 0.6), 0, 1) * 0.15
    cavity(s, box_in, depth=0.12, ao=0.75, rough=0.55, metal=0.05)

    # Panel under the bumpers (x 225..256, y 195..215): painted black steel.
    steel(s, pg.rect(xx, yy, 225, 195, 256, 215), ao=0.7, height=-0.05)

    # Grille (x 148..248, y 226..249): black mesh in the painted red surround; the badge stays flat paint.
    surround = pg.rect(xx, yy, 148, 226, 248, 249.5)
    s.paint(soft(surround, 0.6), ao=0.85, height=0.1)
    inner = s.poly([(156, 229), (242, 229), (246, 234), (246, 242), (242, 247), (156, 247), (152, 242), (152, 234)])
    mesh = pg.mesh_grille(xx + 0.5 * (np.floor(yy / 2.5) % 2), yy, 2.5, wire=0.45)
    s.paint(soft(inner, 0.4), rough=0.7, metal=0.2, cc=0.05, ao=0.36 + 0.3 * mesh, height=-0.4 + 0.2 * mesh)
    badge = s.ellipse(198, 236.5, 9.5, 4.8)
    s.paint(soft(badge, 0.5), rough=0.2, metal=0.11, cc=0.95, ao=0.97, height=0.0)
    return s


def main():
    os.makedirs(MAPS, exist_ok=True)
    for stem, build in (("STINGER1", stinger1), ("STINGER2", stinger2)):
        written = save(build(), stem)
        print(stem, written)


if __name__ == "__main__":
    main()
