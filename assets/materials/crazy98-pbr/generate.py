#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track Crazy '98 (CRAZY98.SIT, CRAZY98.POD).

The grandstand (painted concrete wall, standing-seam steel roof, crowd panel, steel truss underframe), the glazed
footbridge over the course (glass in aluminium frames, step treads, concrete beam, girder end frame, plank deck,
grass), both billboards' frames (vertical boards, lattice skirts, ribbed steel panels, dark stained wood; the printed
faces stay flat), the flag checkpoints (cloth flag on a galvanized pole), the striped barricade boards, the
concrete struts, and the giant robot dinosaur: blue scaled steel plates, ribbed chest, bolts, steel teeth, eye
slots, its crawler tracks and the red car in its jaws. Road signs get flat scalar rules, and terrain rules tune
the lawn, the racing dirt and the paved start.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the rectangles were measured by eye on the stock textures, in their own pixels, origin at the top
left. Printed faces (billboard artwork, flag numbers, sign lettering, the crowd) stay flat.

    python3 assets/materials/crazy98-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "CRAZY98"

# ---------------------------------------------------------------------------------------------------------------------
# Helpers (stock pixels throughout)


def streaks(s, across, along, seed, vertical=True, octaves=2):
    """Grain streaks in [-0.5, 0.5]: `across` noise cells across the grain over the map, `along` cells along it."""
    if vertical:
        n = pg.fbm(s.size, s.h, across, along, octaves, seed)
    else:
        n = pg.fbm(s.size, s.h, along, across, octaves, seed)
    return n - 0.5


def periodic_dist(coord, period, offset=0.0):
    """Distance to the nearest multiple of `period` (shifted by `offset`)."""
    f = (coord - offset) % period
    return np.minimum(f, period - f)


def plate(s, x0, y0, x1, y1, bevel=1.5):
    """0 at a rectangle's edge rising to 1 `bevel` stock pixels in (a bevelled plateau)."""
    d = np.minimum(np.minimum(s.xx - x0, x1 - s.xx), np.minimum(s.yy - y0, y1 - s.yy))
    return pg.smoothstep(0.0, bevel, d)


def seg_dist(s, x0, y0, x1, y1):
    dx, dy = x1 - x0, y1 - y0
    t = np.clip(((s.xx - x0) * dx + (s.yy - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0.0, 1.0)
    return np.hypot(s.xx - (x0 + t * dx), s.yy - (y0 + t * dy))


def cavity(s, radius=2.0, amount=1.6, floor=0.4, wrap=False):
    """Darkens AO where the height sits below its blurred neighbourhood (grooves, gaps, recesses)."""
    r = max(1, int(round(radius * s.size / s.ref)))
    blur = pg.box_blur(s.height, r, wrap)
    s.ao *= np.clip(1.0 - np.maximum(blur - s.height, 0.0) * amount, floor, 1.0)


def hashed(ix, iy, seed):
    """A stable pseudo-random value in [0, 1) per integer cell."""
    v = np.sin(ix * 127.1 + iy * 311.7 + seed * 74.7) * 43758.5453
    return v - np.floor(v)


def boards(s, mask, pitch, vertical=True, offset=0.0, groove=0.8, depth=0.32, seed=0, grain_amp=0.05):
    """Plank boards with grooves every `pitch` stock pixels, per-board height jitter and grain, within `mask`."""
    across = s.xx if vertical else s.yy
    along = s.yy if vertical else s.xx
    idx = np.floor((across - offset) / pitch)
    d = periodic_dist(across, pitch, offset)
    g = pg.seam(d, groove)
    jitter = (hashed(idx, 0.0, seed) - 0.5) * 0.06
    cells = s.size / max(pitch * s.size / s.ref, 1.0)
    grain = streaks(s, cells * 3.0, 3.0, seed + 5, vertical)
    h = 0.32 + jitter + grain * grain_amp * 2.0 - g * depth
    s.paint(mask, height=h)
    s.occlude(mask * g, 0.45)
    # Rough board faces vary a little, grooves hold dirt.
    s.rough += mask * (grain * 0.06 + g * 0.06)
    return g * mask


def wedge_rows(s, mask, pitch, offset=0.0, rise=0.28, lip=0.9):
    """Overlapping rows (lap siding, shingles): each row thickens toward its lower edge and steps back at the
    next row's top, with a shadow line under each lip."""
    t = ((s.yy - offset) % pitch) / pitch
    h = 0.08 + rise * pg.smoothstep(0.0, 1.0, t)
    lipm = pg.smoothstep(lip / pitch, 0.0, t)
    s.paint(mask, height=h)
    s.occlude(mask * lipm, 0.5)
    return np.floor((s.yy - offset) / pitch)


def shingles(s, mask, pitch, width, seed=0, offset=0.0, gap=0.7, rise=0.3):
    """Wood shakes in staggered rows: wedge rows plus vertical gaps and per-shake tilt and height."""
    row = wedge_rows(s, mask, pitch, offset, rise)
    shift = hashed(row, 1.0, seed) * width
    xs = s.xx + shift
    idx = np.floor(xs / width)
    d = periodic_dist(xs, width)
    gm = pg.smoothstep(gap, gap * 0.3, d)
    tilt = (hashed(idx, row, seed + 3) - 0.5) * 0.08
    s.height += mask * (tilt - gm * 0.22)
    s.occlude(mask * gm, 0.4)
    s.rough += mask * (hashed(idx, row, seed + 9) - 0.5) * 0.08
    return mask


def worley(s, cell, seed=0, jitter=0.8):
    """Jittered-grid cell noise: (distance to the nearest point, distance to the second nearest), stock pixels."""
    gx, gy = s.xx / cell, s.yy / cell
    ix, iy = np.floor(gx), np.floor(gy)
    d1 = np.full(s.xx.shape, 1e9, np.float32)
    d2 = np.full(s.xx.shape, 1e9, np.float32)
    owner = np.zeros(s.xx.shape, np.float32)
    for oy in (-1, 0, 1):
        for ox in (-1, 0, 1):
            cx, cy = ix + ox, iy + oy
            px = cx + 0.5 + (hashed(cx, cy, seed) - 0.5) * jitter
            py = cy + 0.5 + (hashed(cx, cy, seed + 17) - 0.5) * jitter
            d = np.hypot(gx - px, gy - py)
            closer = d < d1
            d2 = np.where(closer, d1, np.minimum(d2, d))
            owner = np.where(closer, hashed(cx, cy, seed + 29), owner)
            d1 = np.where(closer, d, d1)
    return d1 * cell, d2 * cell, owner


def stones(s, mask, cell, seed=0, mortar=1.0, dome=0.3):
    """Rubble masonry: rounded stones in recessed mortar."""
    d1, d2, owner = worley(s, cell, seed)
    edge = d2 - d1
    m = pg.smoothstep(mortar, mortar * 0.3, edge)
    face = pg.smoothstep(mortar * 0.3, mortar * 3.0, edge)
    h = 0.1 + face * (dome + (owner - 0.5) * 0.12)
    s.paint(mask, height=h)
    s.paint(mask * m, rough=0.95)
    s.occlude(mask * m, 0.55)
    return m * mask


def bolt(s, cx, cy, r, h=0.35):
    """A round dome bolt or rivet head (stock pixels), returns its mask."""
    d = np.hypot(s.xx - cx, s.yy - cy)
    s.height += pg.cylinder(d / r) * h
    return pg.smoothstep(r + 0.4, r - 0.4, d)


def finish(s, maps_dir, stem, strength, wrap=False, cavity_r=1.5, cavity_amt=1.4):
    cavity(s, cavity_r, cavity_amt, 0.45, wrap)
    s.rough = np.clip(s.rough, 0.04, 1.0)
    s.ao = np.clip(s.ao, 0.0, 1.0)
    return s.save(maps_dir, stem, strength=strength, wrap=wrap)



def edge_band(s, mask, width=1.0):
    """A soft band along a mask's boundary (1 on the edge), `width` stock pixels: seams between plates."""
    r = max(1, int(round(width * s.size / s.ref)))
    b = pg.box_blur(mask, r)
    return np.clip(4.0 * b * (1.0 - b), 0.0, 1.0)


def rod(s, x0, y0, x1, y1, width, h=0.4):
    """A round bar between two points (stock pixels): adds its height, returns its mask."""
    d = seg_dist(s, x0, y0, x1, y1)
    r = width * 0.5
    m = pg.smoothstep(r + 0.5, r - 0.4, d)
    s.height = np.maximum(s.height, (0.15 + pg.cylinder(d / r) * h) * m)
    return m


# ---------------------------------------------------------------------------------------------------------------------
# MTMSTAND: grandstand (256 sheet, 512 maps)


def gen_stand():
    s = pg.Surface(512, 256, rough=0.9, ao=0.85)
    # Painted concrete wall with a cap ledge at the top.
    wall = s.rect(0, 0, 56, 252)
    s.paint(wall, rough=0.84, metal=0.0, cc=0.0, ao=1.0)
    pits = s.noise(48, 2, seed=3)
    s.height += wall * (0.25 + (pits - 0.5) * 0.08 + streaks(s, 40.0, 3.0, 4, vertical=True) * 0.05)
    cap = s.rect(0, 0, 56, 9)
    s.paint(cap, height=0.55 * plate(s, -4, -4, 60, 9, 1.2) + 0.1, rough=0.8)
    s.occlude(s.rect(0, 9, 56, 15), 0.4)
    s.rough += wall * (pits - 0.5) * 0.06
    # Standing-seam steel roof: trapezoid ribs every 42 px, flat pans between.
    roof = s.rect(57, 0, 192, 128)
    s.paint(roof, rough=0.4, metal=0.72, cc=0.0, ao=1.0, height=0.12)
    for cx in (61.0, 103.0, 145.0, 187.0):
        d = np.abs(s.xx - cx)
        rib = pg.smoothstep(5.5, 3.0, d)
        s.height += roof * rib * 0.42
        s.occlude(roof * pg.smoothstep(7.5, 5.5, d) * (1.0 - rib), 0.25)
    s.height += roof * (s.noise(6, 2, seed=5) - 0.5) * 0.05
    s.rough += roof * (s.noise(12, 2, seed=6) - 0.5) * 0.08
    # Crowd panel: printed, kept flat and matte; grey trim rails above and below it.
    crowd = s.rect(192, 8, 256, 120)
    s.paint(crowd, rough=0.88, metal=0.0, cc=0.0, height=0.1, ao=1.0)
    for y0, y1 in ((0, 8), (120, 128)):
        t = s.rect(192, y0, 256, y1)
        s.paint(t, rough=0.45, metal=0.65, height=0.35 * plate(s, 190, y0, 260, y1, 1.0) + 0.1, ao=1.0)
    # Steel truss underframe: posts, rails and X bracing in each bay.
    truss = s.rect(57, 128, 256, 256)
    s.paint(truss, rough=0.92, metal=0.0, height=0.0, ao=0.55)
    xs = [58.5, 106.5, 154.5, 202.5, 250.5]
    ys = [130.0, 161.0, 192.5, 224.0, 254.5]
    members = np.zeros_like(s.height)
    for x in xs:
        members = np.maximum(members, rod(s, x, 128, x, 256, 3.2, 0.4))
    for y in ys:
        members = np.maximum(members, rod(s, 57, y, 256, y, 3.0, 0.4))
    for x0, x1 in zip(xs, xs[1:]):
        for y0, y1 in zip(ys, ys[1:]):
            members = np.maximum(members, rod(s, x0, y0, x1, y1, 1.6, 0.25))
            members = np.maximum(members, rod(s, x1, y0, x0, y1, 1.6, 0.25))
    members *= truss
    s.paint(members, rough=0.55, metal=0.45, cc=0.08, ao=1.0)
    return finish(s, MAPS, "MTMSTAND", strength=2.4)


# ---------------------------------------------------------------------------------------------------------------------
# OVERP: glazed footbridge (256 sheet, 512 maps)

PANES = [
    (6, 4, 78, 48), (82, 4, 122, 48), (130, 4, 200, 48),
    (6, 82, 78, 98), (82, 82, 124, 98), (130, 82, 200, 98),
    (4, 108, 30, 132), (31, 108, 64, 132), (66, 108, 100, 132), (101, 108, 140, 132), (142, 108, 174, 132),
    (176, 108, 200, 132),
]


def gen_bridge():
    s = pg.Surface(512, 256, rough=0.55, metal=0.25, cc=0.15)
    # Dark painted steel cladding around the windows.
    clad = s.rect(0, 0, 204, 144)
    s.paint(clad, height=0.2, rough=0.5, metal=0.3, cc=0.2)
    for (x0, y0, x1, y1) in PANES:
        frame = s.rect(x0, y0, x1, y1)
        s.paint(frame, height=0.42 * plate(s, x0, y0, x1, y1, 1.0) + 0.15, rough=0.38, metal=0.75, cc=0.1)
        glass = s.rect(x0 + 2.0, y0 + 2.0, x1 - 2.0, y1 - 2.0, 0.3)
        s.paint(glass, height=0.3, rough=0.06, metal=0.04, cc=0.95)
        s.occlude(s.rect(x0 + 2.0, y0 + 2.0, x1 - 2.0, y0 + 3.5), 0.25)
    # Step treads on the stair stringer.
    stairs = s.rect(206, 0, 222, 144)
    s.paint(stairs, height=0.2 + 0.3 * pg.louvers(s.yy, 4.0, 0.55), rough=0.6, metal=0.5, cc=0.0)
    s.occlude(stairs * (1.0 - pg.louvers(s.yy, 4.0, 0.55)), 0.35)
    # Plain painted panel.
    panel = s.rect(224, 0, 256, 68)
    s.paint(panel, height=0.3 * plate(s, 224, 0, 256, 68, 1.0), rough=0.5, metal=0.2, cc=0.2)
    # Grass and hedge on the approaches.
    grass = s.rect(0, 144, 128, 256)
    s.paint(grass, height=0.2 + (s.noise(24, 3, seed=11) - 0.5) * 0.25, rough=0.95, metal=0.0, cc=0.0)
    turf = s.rect(190, 210, 256, 256)
    s.paint(turf, height=0.2 + (s.noise(40, 2, seed=12) - 0.5) * 0.18, rough=0.95, metal=0.0, cc=0.0)
    # Concrete beam with formwork lines.
    beam = s.rect(130, 146, 256, 178)
    s.paint(beam, height=0.3 * plate(s, 130, 146, 256, 178, 1.2) + (s.noise(40, 2, seed=13) - 0.5) * 0.06,
            rough=0.84, metal=0.0, cc=0.0)
    for y in (156.0, 167.0):
        s.height -= beam * pg.seam(np.abs(s.yy - y), 0.6) * 0.08
    # Girder end frame: painted steel bars.
    frame_area = s.rect(128, 178, 196, 256)
    s.paint(frame_area, rough=0.9, metal=0.0, cc=0.0, height=0.0, ao=0.6)
    bars = np.zeros_like(s.height)
    for seg in ((163, 181, 131, 199), (163, 181, 195, 199), (163, 181, 163, 208), (131, 178, 131, 208),
                (194, 178, 194, 208), (133, 210, 133, 256), (185, 210, 185, 256)):
        bars = np.maximum(bars, rod(s, *seg, 3.0, 0.4))
    s.paint(bars * frame_area, rough=0.45, metal=0.35, cc=0.25, ao=1.0)
    # Plank deck edge.
    deck = s.rect(196, 178, 256, 208)
    s.paint(deck, rough=0.85, metal=0.0, cc=0.0)
    boards(s, deck, 5.0, vertical=False, offset=178.0, groove=0.6, depth=0.3, seed=14)
    return finish(s, MAPS, "OVERP", strength=2.4)


# ---------------------------------------------------------------------------------------------------------------------
# WCWBILL / NWOBILL: billboards (256 sheets, 256 maps). The printed face stays flat; the 64 px frame tiles get
# their materials.


def lattice(s, x0, y0, x1, y1, pitch=8.5, slat=2.6):
    m = s.rect(x0, y0, x1, y1)
    u = (s.xx + s.yy) / np.sqrt(2.0)
    v = (s.xx - s.yy) / np.sqrt(2.0)
    a = pg.smoothstep(slat * 0.5 + 0.4, slat * 0.5 - 0.4, periodic_dist(u, pitch))
    b = pg.smoothstep(slat * 0.5 + 0.4, slat * 0.5 - 0.4, periodic_dist(v, pitch))
    h = np.maximum(a * 0.5, b * 0.32)
    hole = 1.0 - np.maximum(a, b)
    s.paint(m, height=h + streaks(s, 60.0, 4.0, 15) * 0.04, rough=0.84, metal=0.0, cc=0.0)
    s.occlude(m * hole, 0.6)
    frame = m * (1.0 - s.rect(x0 + 2.0, y0 + 2.0, x1 - 2.0, y1 - 2.0))
    s.paint(frame, height=0.55, rough=0.84)


def wood_tile(s, x0, y0, x1, y1, pitch, seed, dark=False):
    m = s.rect(x0, y0, x1, y1)
    s.paint(m, rough=0.82 if dark else 0.86, metal=0.0, cc=0.0)
    boards(s, m, pitch, vertical=True, offset=x0, groove=0.7, depth=0.3, seed=seed, grain_amp=0.07)


def ribbed_tile(s, x0, y0, x1, y1, pitch=10.0):
    m = s.rect(x0, y0, x1, y1)
    rib = pg.corrugation(s.xx - x0 - 2.0, pitch, sharp=True)
    s.paint(m, height=0.12 + rib * 0.3, rough=0.55, metal=0.5, cc=0.0)
    s.rough += m * (s.noise(16, 2, seed=17) - 0.5) * 0.1


def back_tile(s, x0, y0, x1, y1):
    """Grey painted plywood backing."""
    m = s.rect(x0, y0, x1, y1)
    s.paint(m, height=0.25 + (s.noise(20, 2, seed=19) - 0.5) * 0.06, rough=0.72, metal=0.0, cc=0.0)
    s.height -= m * pg.seam(periodic_dist(s.xx - x0, 31.0), 0.5) * 0.12


def gen_billboards():
    out = []
    w = pg.Surface(256, 256, rough=0.66, cc=0.04)
    w.height[:] = 0.2
    wood_tile(w, 0, 0, 62, 62, 10.0, 21)
    back_tile(w, 64, 0, 124, 62)
    lattice(w, 64, 86, 126, 148)
    ribbed_tile(w, 160, 124, 222, 186)
    wood_tile(w, 64, 168, 126, 230, 12.0, 22, dark=True)
    out += finish(w, MAPS, "WCWBILL", strength=2.2)

    n = pg.Surface(256, 256, rough=0.66, cc=0.04)
    n.height[:] = 0.2
    lattice(n, 0, 0, 62, 62)
    wood_tile(n, 64, 0, 126, 62, 12.0, 23, dark=True)
    back_tile(n, 64, 86, 126, 148)
    ribbed_tile(n, 160, 124, 222, 186)
    wood_tile(n, 64, 168, 126, 230, 10.0, 24)
    out += finish(n, MAPS, "NWOBILL", strength=2.2)
    return out


# ---------------------------------------------------------------------------------------------------------------------
# Small 64 px sheets (128 maps): flag checkpoints, barricade boards, concrete strut


def gen_small():
    out = []
    # C8CHEK*: printed cloth flag over a galvanized pole (all twelve share one layout).
    f = pg.Surface(128, 64, rough=0.9)
    flag = f.rect(0, 0, 63, 29.5)
    f.paint(flag, height=0.2 + 0.1 * plate(f, 0, 0, 63, 29.5, 1.0), rough=0.9, metal=0.0, cc=0.0)
    pole = f.rect(0, 30.5, 63, 63)
    f.paint(pole, height=0.3 + streaks(f, 4.0, 40.0, 31, vertical=False) * 0.04, rough=0.38, metal=0.82, cc=0.0)
    f.rough += pole * (f.noise(10, 2, seed=32) - 0.5) * 0.12
    out += finish(f, MAPS, "C8CHEK", strength=1.8, cavity_r=1.0)

    # C8ROCL*: painted barricade boards, bevelled edges, faint grain under the paint.
    b = pg.Surface(128, 64, rough=0.9, ao=0.7)
    for (x0, y0, x1, y1, sd) in ((0, 0, 63, 21.5, 33), (0, 23, 63, 41.5, 34), (0, 44, 30.5, 63, 35),
                                 (32, 44, 63, 63, 36)):
        m = b.rect(x0, y0, x1, y1)
        g = streaks(b, 3.0, 30.0, sd, vertical=False)
        b.paint(m, height=0.4 * plate(b, x0, y0, x1, y1, 1.2) + g * 0.05, rough=0.55, metal=0.0, cc=0.12, ao=1.0)
        b.rough += m * g * 0.06
    out += finish(b, MAPS, "C8ROCL", strength=2.0, cavity_r=1.0)

    # STRUT: board-formed concrete with a ledge.
    c = pg.Surface(128, 64, rough=0.86)
    body = c.rect(0, 0, 63, 48.5)
    c.paint(body, rough=0.86)
    boards(c, body, 5.3, vertical=True, offset=1.0, groove=0.5, depth=0.12, seed=37, grain_amp=0.02)
    c.height += body * (c.noise(20, 2, seed=38) - 0.5) * 0.1
    ledge = c.rect(0, 9.5, 63, 12.5)
    c.paint(ledge, height=0.55, rough=0.82)
    c.occlude(c.rect(0, 12.5, 63, 14.5), 0.35)
    foot = c.rect(0, 50.5, 63, 63)
    c.paint(foot, height=0.3 + (c.noise(24, 2, seed=39) - 0.5) * 0.1, rough=0.88)
    out += finish(c, MAPS, "STRUT", strength=2.0, cavity_r=1.0)
    return out


# ---------------------------------------------------------------------------------------------------------------------
# REX: the robot dinosaur (64 px sheets, 128 maps). Blue painted steel: scaled skin plates, smooth plates between,
# beaded seams; a ribbed chest; a big hex-head bolt; steel teeth; eye slots; crawler tracks; the red car in its jaws.

PAINT = dict(rough=0.36, metal=0.32, cc=0.5)


def scales(s, mask, cell=3.6, seed=0, amp=0.24):
    d1, d2, owner = worley(s, cell, seed, jitter=0.55)
    edge = d2 - d1
    dome = pg.smoothstep(0.0, cell * 0.5, edge)
    s.height += mask * (dome * amp + (owner - 0.5) * 0.05)
    s.occlude(mask * pg.smoothstep(cell * 0.18, 0.0, edge), 0.3)
    s.rough += mask * 0.05


def rex_plate(stem, scaled, smooth_extra=None, seed=0, amp=0.24, strength=2.0):
    s = pg.Surface(128, 64, ao=1.0, **PAINT)
    s.height[:] = 0.25
    scales(s, scaled, seed=seed, amp=amp)
    seam = edge_band(s, scaled, 0.8)
    s.height -= seam * 0.22
    s.occlude(seam, 0.3)
    if smooth_extra is not None:
        smooth_extra(s)
    return finish(s, MAPS, stem, strength=strength, cavity_r=1.0)


def full(s):
    return np.ones_like(s.height)


def minus(s, *polys):
    m = np.ones_like(s.height)
    for p in polys:
        m = m * (1.0 - s.poly(p))
    return m


def gen_rex():
    out = []
    S = lambda: pg.Surface(128, 64)  # noqa: E731 (a probe surface for masks)
    p = S()
    arm = p.poly([(0, 0), (64, 0), (64, 64), (58, 64), (40, 55), (20, 47), (0, 38)])
    out += rex_plate("SAURARM1", arm, seed=1)
    jaw = p.poly([(0, 0), (64, 0), (64, 64), (58, 64), (50, 56), (36, 48), (22, 40), (12, 32), (4, 24), (0, 20)])
    out += rex_plate("SAURJAW", jaw, seed=2)
    nose = p.poly([(10, 0), (56, 0), (52, 12), (48, 20), (46, 34), (52, 44), (54, 64), (10, 64), (12, 44), (14, 34),
                   (14, 20), (10, 8)])
    out += rex_plate("SAURNOSE", nose, seed=3)
    hull = p.ellipse(32, 28, 33, 36) * (1.0 - p.rect(14, 50, 36, 64))
    out += rex_plate("SAURHULL", hull, seed=4)
    back = minus(p, [(0, 36), (18, 64), (0, 64)], [(64, 34), (46, 64), (64, 64)])
    out += rex_plate("SAURBACK", back, seed=5)
    hedb = minus(p, [(0, 0), (6, 0), (4, 40), (2, 64), (0, 64)], [(58, 0), (64, 0), (64, 64), (62, 64), (60, 40)])
    out += rex_plate("SAURHEDB", hedb, seed=6)
    legs = minus(p, [(0, 44), (14, 64), (0, 64)], [(38, 64), (38, 40), (48, 34), (64, 30), (64, 64)],
                 [(56, 0), (64, 0), (64, 8)], [(0, 0), (4, 0), (0, 4)])
    out += rex_plate("SAURLEGS", legs, seed=7)
    claw = p.poly([(44, 0), (52, 0), (58, 30), (64, 58), (64, 64), (0, 64), (0, 56), (12, 30)])
    out += rex_plate("SAURCLAW", claw, seed=8)
    out += rex_plate("SAURGREN", full(p), seed=9)
    out += rex_plate("SAURTRAK", full(p), seed=10)
    out += rex_plate("SAURSIDE", full(p), seed=11)
    out += rex_plate("SAURSCAL", full(p), seed=12, amp=0.14)

    fins = p.poly([(32, 0), (64, 64), (0, 64)])

    def fin_edge(s):
        s.paint(1.0 - fins, height=0.25, rough=0.5)

    out += rex_plate("SAURFINS", fins, fin_edge, seed=13)

    def palate(inner):
        def f(s):
            s.paint(inner, height=0.12, rough=0.55, metal=0.15, cc=0.25)
            s.occlude(edge_band(s, inner, 1.0), 0.4)
        return f

    upper_out = p.poly([(0, 0), (64, 12), (64, 52), (0, 64)])
    upper_in = p.poly([(6, 8), (56, 14), (60, 20), (60, 46), (56, 50), (6, 56)])
    out += rex_plate("SAURUPPR", upper_out * (1.0 - upper_in), palate(upper_in), seed=14)
    lower_out = p.poly([(0, 16), (64, 0), (64, 64), (0, 48)])
    lower_in = p.poly([(4, 20), (58, 8), (60, 12), (60, 54), (56, 58), (4, 46)])
    out += rex_plate("SAURLOWR", lower_out * (1.0 - lower_in), palate(lower_in), seed=15)

    # Chest: horizontal ribs in a tapering panel, scaled plate either side.
    chest = p.poly([(26, 1), (38, 1), (54, 63), (10, 63)])
    side = minus(p, [(0, 0), (8, 0), (4, 30), (0, 32)], [(56, 0), (64, 0), (64, 32), (60, 30)]) * (1.0 - chest)

    def ribs(s):
        r = pg.louvers(s.yy - 1.0, 4.1, 0.6)
        s.paint(chest, height=0.22 + r * 0.32, rough=0.38, metal=0.4, cc=0.45)
        s.occlude(chest * (1.0 - r), 0.4)

    out += rex_plate("SAURCHST", side, ribs, seed=16)

    # Bolt: a five-sided nut with bevelled faces, on its threaded shank.
    s = pg.Surface(128, 64, rough=0.6, metal=0.5)
    nut = s.poly([(32, 2), (62, 20), (52, 56), (12, 56), (2, 20)])
    cx, cy = 32.0, 31.0
    r = np.hypot(s.xx - cx, s.yy - cy)
    s.paint(nut, height=0.5 - pg.smoothstep(18.0, 30.0, r) * 0.3, rough=0.32, metal=0.88, cc=0.0)
    s.height += nut * pg.seam(np.abs(r - 14.0), 0.8) * -0.08
    shank = s.rect(12, 50, 52, 64) * (1.0 - nut)
    s.paint(shank, height=0.25 + pg.louvers(s.yy, 2.5, 0.55) * 0.15, rough=0.4, metal=0.85)
    out += finish(s, MAPS, "SAURBOLT", strength=2.2, cavity_r=1.0)

    # Tooth: a steel spike with a centre ridge.
    s = pg.Surface(128, 64, rough=0.6, metal=0.5)
    tooth = s.poly([(32, 0), (62, 64), (2, 64)])
    half = np.maximum((s.yy / 64.0) * 30.0, 0.5)
    ridge = np.clip(1.0 - np.abs(s.xx - 32.0) / half, 0.0, 1.0)
    s.paint(tooth, height=0.15 + ridge * 0.45, rough=0.22, metal=0.9, cc=0.0)
    out += finish(s, MAPS, "SAURTOOH", strength=2.2, cavity_r=1.0)

    # Eyes: painted surround, recessed glass slot with a raised rim.
    s = pg.Surface(128, 64, ao=1.0, **PAINT)
    s.height[:] = 0.3
    rim = s.rect(11.5, 0.5, 20.5, 63.5)
    slot = s.rect(13, 2, 19, 62, 0.4)
    s.paint(rim, height=0.45 * plate(s, 11.5, 0.5, 20.5, 63.5, 1.0) + 0.3, rough=0.25, metal=0.85, cc=0.1)
    s.paint(slot, height=0.12, rough=0.05, metal=0.04, cc=0.98)
    s.occlude(edge_band(s, slot, 0.8), 0.35)
    out += finish(s, MAPS, "SAUREYES", strength=2.0, cavity_r=1.0)

    # Crawler tracks: worn steel shoes with grousers (tiling).
    for stem, pitch, bar in (("DOZRTRAK", 6.4, 1.6), ("DOZRTRK1", 64.0 / 6.0, 2.4)):
        s = pg.Surface(128, 64, rough=0.6, metal=0.65, ao=1.0)
        d = periodic_dist(s.xx, pitch, pitch * 0.5)
        gap = pg.smoothstep(0.7, 0.2, periodic_dist(s.xx, pitch))
        grouser = pg.smoothstep(bar * 0.5 + 0.4, bar * 0.5 - 0.3, d)
        s.height = 0.2 + grouser * 0.35 - gap * 0.2 + (s.noise(8, 2, seed=41) - 0.5) * 0.05
        s.paint(grouser, rough=0.42, metal=0.8)
        s.occlude(gap, 0.5)
        # Link pins along the edges.
        for y in (6.0, 58.0):
            pin = pg.smoothstep(2.2, 1.4, np.hypot(periodic_dist(s.xx, pitch), s.yy - y))
            s.height += pin * 0.12
        out += finish(s, MAPS, stem, strength=2.0, wrap=True, cavity_r=1.0)

    # The red car: glossy paint, glass, dark wheel wells, grille, lamps, chrome strips, chassis.
    car = dict(rough=0.26, metal=0.22, cc=0.88)
    glass = dict(rough=0.06, metal=0.04, cc=0.96)

    s = pg.Surface(128, 64, ao=1.0, **car)
    s.height[:] = 0.3
    win = s.poly([(20, 0), (42, 0), (53, 10), (44, 14), (42, 20), (22, 20)])
    s.paint(win, height=0.18, **glass)
    s.occlude(edge_band(s, win, 0.8), 0.4)
    for (ax, top, rx, x0, x1) in ((13, 38, 5.5, 7.5, 18.5), (50, 36, 6.5, 43.5, 56.5)):
        well = np.maximum(s.ellipse(ax, top, rx, 5.0), s.rect(x0, top, x1, 64))
        s.paint(well, height=0.0, rough=0.9, metal=0.0, cc=0.0, ao=0.4)
        lip = edge_band(s, well, 0.8)
        s.height += lip * 0.15
    for x in (20.5, 42.5):
        s.height -= s.rect(x - 0.4, 20, x + 0.4, 55) * 0.12
    s.height -= s.rect(19, 55, 44, 55.8) * 0.1
    s.paint(s.rect(36, 45, 42, 47.5), height=0.42, rough=0.15, metal=0.95, cc=0.0)
    out += finish(s, MAPS, "DAYSIDE", strength=2.0, cavity_r=1.0)

    s = pg.Surface(128, 64, ao=1.0, **car)
    s.height[:] = 0.3
    roofglass = s.rect(42, 6, 56, 60)
    s.paint(roofglass, height=0.2, **glass)
    gasket = edge_band(s, roofglass, 1.0)
    s.paint(gasket, rough=0.85, metal=0.0, cc=0.0)
    s.occlude(gasket, 0.3)
    out += finish(s, MAPS, "DAYTOP", strength=2.0, cavity_r=1.0)

    s = pg.Surface(128, 64, ao=1.0, **car)
    s.height[:] = 0.3
    grille = s.rect(26, 28, 38, 46)
    s.paint(grille, height=0.1 + pg.louvers(s.yy, 3.0, 0.5) * 0.18, rough=0.7, metal=0.3, cc=0.0)
    s.occlude(grille, 0.35)
    for r in ((0, 32, 8, 38), (54, 34, 64, 40)):
        lamp = s.rect(*r)
        s.paint(lamp, height=0.36 * plate(s, *r, 1.0) + 0.1, rough=0.08, metal=0.5, cc=0.9)
    for r in ((0, 54, 10, 60), (52, 54, 62, 60)):
        hole = s.rect(*r)
        s.paint(hole, height=0.08, rough=0.85, metal=0.0, cc=0.0, ao=0.5)
    s.height -= s.rect(0, 51.5, 64, 52.5) * 0.15
    out += finish(s, MAPS, "DAYGRILL", strength=2.0, cavity_r=1.0)

    s = pg.Surface(128, 64, ao=1.0, **car)
    s.height[:] = 0.3
    for r in ((0, 17, 22, 26), (40, 17, 64, 26)):
        lens = s.rect(*r)
        s.paint(lens, height=0.36 * plate(s, *r, 1.0) + 0.12, rough=0.12, metal=0.0, cc=0.9)
    plate_recess = s.rect(22, 17, 38, 32)
    s.paint(plate_recess, height=0.15, rough=0.5, metal=0.1, cc=0.2)
    s.occlude(edge_band(s, plate_recess, 0.8), 0.4)
    for y0, y1 in ((2, 4), (48, 50)):
        st = s.rect(0, y0, 64, y1)
        s.paint(st, height=0.42, rough=0.14, metal=0.95, cc=0.0)
    out += finish(s, MAPS, "DAYBACK", strength=2.0, cavity_r=1.0)

    s = pg.Surface(128, 64, rough=0.72, metal=0.35, cc=0.0)
    s.height[:] = 0.15 + (s.noise(10, 2, seed=43) - 0.5) * 0.06
    for seg in ((2, 0, 2, 64), (62, 0, 62, 64), (19, 0, 19, 64), (47, 0, 47, 64), (0, 24, 64, 24), (0, 42, 64, 42)):
        rod(s, *seg, 2.6, 0.35)
    s.occlude(1.0 - pg.smoothstep(0.2, 0.3, s.height), 0.3)
    out += finish(s, MAPS, "DAYBOT", strength=2.0, cavity_r=1.5)

    s = pg.Surface(128, 64, ao=1.0, **glass)
    s.height[:] = 0.2
    mirror = s.rect(26, 2, 38, 8)
    s.paint(mirror, height=0.4 * plate(s, 26, 2, 38, 8, 1.0) + 0.2, rough=0.45, metal=0.0, cc=0.3)
    out += finish(s, MAPS, "DAYWIND", strength=1.6, cavity_r=1.0)
    return out


# ---------------------------------------------------------------------------------------------------------------------
# Manifest


def maps_rule(name, stem, preset, maps_stem, **kw):
    layer = {"preset": preset}
    layer.update(kw)
    layer.update({
        "autoSynthesize": False,
        "normalMap": f"maps/{maps_stem}_N.png",
        "ormMap": f"maps/{maps_stem}_ORM.png",
    })
    return {"name": name, "target": {"scope": "track-model", "texture": stem}, "layer": layer}


def scalar_rule(name, stem, preset, **kw):
    layer = {"preset": preset}
    layer.update(kw)
    return {"name": name, "target": {"scope": "track-model", "texture": stem}, "layer": layer}


def terrain_rule(name, kind, preset, **kw):
    layer = {"preset": preset}
    layer.update(kw)
    return {"name": name, "target": {"scope": "terrain", "track": TRACK, "surfaceKind": kind}, "layer": layer}


REX_PAINT = dict(roughness=0.38, metallic=0.32, clearcoat=0.5, clearcoatRoughness=0.12, normalStrength=1.0,
                 aoStrength=0.8, wetRoughness=0.3, wetDarken=0.04)
CAR_PAINT = dict(roughness=0.26, metallic=0.22, clearcoat=0.88, clearcoatRoughness=0.07, normalStrength=0.9,
                 aoStrength=0.8, wetRoughness=0.28, wetDarken=0.04)
SIGN_FACE = dict(roughness=0.4, metallic=0.12, clearcoat=0.3, clearcoatRoughness=0.2, normalStrength=0.0,
                 aoStrength=0.5, wetRoughness=0.4, wetDarken=0.04, autoSynthesize=False)

REX_PARTS = [
    ("SAURARM1", "SAURARM1", "arm plates"), ("SAURARM2", "SAURARM1", "arm plates"),
    ("SAURJAW", "SAURJAW", "jaw"), ("SAURNOSE", "SAURNOSE", "snout"), ("SAURHULL", "SAURHULL", "body hull"),
    ("SAURBACK", "SAURBACK", "back"), ("SAURHEDB", "SAURHEDB", "head"), ("SAURLEGS", "SAURLEGS", "legs"),
    ("SAURCLAW", "SAURCLAW", "claws"), ("SAURGREN", "SAURGREN", "scaled skin"), ("SAURTRAK", "SAURTRAK", "tail"),
    ("SAURSIDE", "SAURSIDE", "side profile"), ("SAURSCAL", "SAURSCAL", "fine scales"),
    ("SAURFINS", "SAURFINS", "dorsal fins"), ("SAURUPPR", "SAURUPPR", "upper jaw and palate"),
    ("SAURLOWR", "SAURLOWR", "lower jaw and mouth"), ("SAURCHST", "SAURCHST", "ribbed chest"),
]


def write_manifest():
    rules = [
        maps_rule("Grandstand: painted concrete wall, standing-seam steel roof, flat crowd panel, steel truss",
                  "MTMSTAND", "concrete", "MTMSTAND", roughness=0.8, normalStrength=1.0, aoStrength=0.85,
                  reflectance=0.45, wetRoughness=0.4, wetDarken=0.2),
        maps_rule("Footbridge: glass in aluminium frames, steel cladding, stair treads, concrete beam, girders, "
                  "plank deck and grass", "OVERP", "painted-metal", "OVERP", roughness=0.5, metallic=0.3,
                  clearcoat=0.2, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.4, wetDarken=0.1),
        maps_rule("Billboard (red and yellow): flat printed face, board posts, lattice skirt, ribbed steel, dark "
                  "wood", "WCWBILL", "painted-metal", "WCWBILL", metallic=0.0, roughness=0.66, clearcoat=0.04,
                  reflectance=0.4, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.42, wetDarken=0.15),
        maps_rule("Billboard (black and white): flat printed face, board posts, lattice skirt, ribbed steel, dark "
                  "wood", "NWOBILL", "painted-metal", "NWOBILL", metallic=0.0, roughness=0.66, clearcoat=0.04,
                  reflectance=0.4, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.42, wetDarken=0.15),
    ]
    for n in range(1, 7):
        for side in "LR":
            rules.append(maps_rule(f"Checkpoint {n} flag ({side}): printed cloth on a galvanized pole",
                                   f"C8CHEK{n}{side}", "fabric", "C8CHEK", normalStrength=0.9, aoStrength=0.7,
                                   wetRoughness=0.6, wetDarken=0.3))
    for stem in ("C8ROCLD1", "C8ROCLD3", "C8ROCLON"):
        rules.append(maps_rule(f"Barricade boards ({stem}): painted striped planks", stem, "painted-metal", "C8ROCL",
                               metallic=0.0, roughness=0.55, clearcoat=0.12, normalStrength=1.0, aoStrength=0.8,
                               reflectance=0.45, wetRoughness=0.4, wetDarken=0.12))
    rules += [
        maps_rule("Concrete strut: board-formed concrete with a ledge", "STRUT", "concrete", "STRUT",
                  roughness=0.86, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.34, wetDarken=0.3),
        scalar_rule("Road construction sign: reflective sheeting on metal, printed (flat)", "C8NURCA",
                    "painted-metal", **SIGN_FACE),
        scalar_rule("Road closed sign: reflective sheeting on metal, printed (flat)", "C8ROCLOS", "painted-metal",
                    **SIGN_FACE),
    ]
    for stem, maps_stem, what in REX_PARTS:
        rules.append(maps_rule(f"Robot dinosaur {what}: blue painted steel plates, scaled skin, beaded seams", stem,
                               "painted-metal", maps_stem, **REX_PAINT))
    rules += [
        maps_rule("Robot dinosaur neck bolt: machined steel nut and shank", "SAURBOLT", "brushed-metal", "SAURBOLT",
                  roughness=0.32, metallic=0.88, clearcoat=0.0, normalStrength=1.0, aoStrength=0.8,
                  wetRoughness=0.45, wetDarken=0.03),
        maps_rule("Robot dinosaur teeth: polished steel spikes", "SAURTOOH", "chrome", "SAURTOOH", roughness=0.22,
                  metallic=0.9, normalStrength=1.0, aoStrength=0.7),
        maps_rule("Robot dinosaur eyes: glass slot in a steel rim", "SAUREYES", "painted-metal", "SAUREYES",
                  **REX_PAINT),
        maps_rule("Crawler track (fine): worn steel shoes", "DOZRTRAK", "brushed-metal", "DOZRTRAK", roughness=0.55,
                  metallic=0.7, clearcoat=0.0, normalStrength=1.1, aoStrength=0.85, wetRoughness=0.45,
                  wetDarken=0.08),
        maps_rule("Crawler track: worn steel shoes with grousers", "DOZRTRK1", "brushed-metal", "DOZRTRK1",
                  roughness=0.55, metallic=0.7, clearcoat=0.0, normalStrength=1.1, aoStrength=0.85,
                  wetRoughness=0.45, wetDarken=0.08),
        maps_rule("Crawler track (second side): worn steel shoes with grousers", "DOZRTRK2", "brushed-metal",
                  "DOZRTRK1", roughness=0.55, metallic=0.7, clearcoat=0.0, normalStrength=1.1, aoStrength=0.85,
                  wetRoughness=0.45, wetDarken=0.08),
        maps_rule("Car in the jaws, side: glossy paint, side glass, wheel wells, door seams", "DAYSIDE",
                  "automotive-paint", "DAYSIDE", **CAR_PAINT),
        maps_rule("Car in the jaws, roof: glossy paint and sunroof glass", "DAYTOP", "automotive-paint", "DAYTOP",
                  **CAR_PAINT),
        maps_rule("Car in the jaws, front: grille, headlamps, bumper openings", "DAYGRILL", "automotive-paint",
                  "DAYGRILL", **CAR_PAINT),
        maps_rule("Car in the jaws, rear: tail lamp lenses, plate recess, chrome strips", "DAYBACK",
                  "automotive-paint", "DAYBACK", **CAR_PAINT),
        maps_rule("Car in the jaws, underside: steel chassis rails", "DAYBOT", "brushed-metal", "DAYBOT",
                  roughness=0.72, metallic=0.35, clearcoat=0.0, normalStrength=1.0, aoStrength=0.85),
        maps_rule("Car in the jaws, windscreen: glass", "DAYWIND", "glass", "DAYWIND", normalStrength=0.6),
        terrain_rule("Crazy '98 paved start: asphalt", "cement", "asphalt", roughness=0.74, normalStrength=0.9,
                     wetRoughness=0.24, wetDarken=0.32),
        terrain_rule("Crazy '98 lawn: watered grass", "grass", "grass", roughness=0.88, normalStrength=0.8,
                     wetRoughness=0.5, wetDarken=0.2),
        terrain_rule("Crazy '98 racing dirt: loamy dirt that turns to mud", "dirt", "dirt", roughness=0.9,
                     normalStrength=1.05, wetRoughness=0.36, wetDarken=0.38),
        terrain_rule("Crazy '98 default ground: dirt", "default", "dirt", roughness=0.9, normalStrength=1.0,
                     wetRoughness=0.4, wetDarken=0.34),
    ]
    manifest = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Crazy 98 Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": (
            "Clean-room PBR material layer for the stock Crazy '98 track (CRAZY98.SIT): the grandstand's painted "
            "concrete, standing-seam steel roof and truss, the glazed footbridge, both billboards' board posts, "
            "lattice skirts and ribbed steel (printed faces flat), cloth flag checkpoints on galvanized poles, "
            "striped barricade boards, board-formed concrete struts, the robot dinosaur's scaled blue steel plates, "
            "ribbed chest, bolt, teeth, eyes and crawler tracks with the glossy red car in its jaws, flat road signs, "
            "and terrain tuned for the lawn, the racing dirt and the paved start. Every map is procedural; contains "
            "zero game data."
        ),
        "priority": 20,
        "rules": rules,
    }
    with open(os.path.join(HERE, "pack.json"), "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=2)
        f.write("\n")


def main():
    os.makedirs(MAPS, exist_ok=True)
    for f in os.listdir(MAPS):
        os.remove(os.path.join(MAPS, f))
    gen_stand()
    gen_bridge()
    gen_billboards()
    gen_small()
    gen_rex()
    write_manifest()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in os.listdir(MAPS))
    print(f"{len(os.listdir(MAPS))} maps, {total / 1048576:.2f} MiB")


if __name__ == "__main__":
    main()
