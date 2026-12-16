#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track Thunder Park (TPARK.SIT, TPARK.POD).

The red plank barn (board and batten walls, cedar shake roof, braced door, loft window), the old tower (iron-banded
vertical staves, lap siding, rubble stone, wood shingles), the weathered split-rail fence and its posts, the
wooden checkpoint signs and the creosoted utility poles. Small or plain stems (the railroad crossing signs and their
galvanized pole, the start pole) get scalar rules. The ground has maps of its own: tussocky pasture, farm dirt
crossed by old tire tracks and the crushed stone of the gravel lane in world space, and the railroad (ballast, ties,
tie plates and rails) and the bridge's concrete deck, its kerb and the dirt spilled over its ends in tile space.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the rectangles were measured by eye on the stock textures, in their own pixels, origin at the top
left. Printed faces (the sign numbers and the crossing signs' lettering) stay flat.

    python3 assets/materials/tpark-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "TPARK"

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


# ---------------------------------------------------------------------------------------------------------------------
# TP8BRN: the red barn (256 sheet, 512 maps)

BARN_BOARDS = [
    ("rect", (0, 0, 122, 16)),
    ("poly", [(0, 34), (33, 18), (122, 18), (122, 86), (114, 86), (114, 140), (0, 140)]),
    ("rect", (124, 26, 155, 140)),
    ("rect", (118, 144, 148, 256)),
    ("poly", [(4, 186), (52, 144), (112, 181), (112, 186)]),
    ("poly", [(0, 224), (48, 192), (95, 224), (95, 256), (0, 256)]),
]
BARN_SHAKES = [(156, 26, 256, 92), (160, 92, 252, 148), (152, 152, 216, 256), (218, 152, 252, 242)]


def gen_barn():
    s = pg.Surface(512, 256, rough=0.85)
    wall = np.zeros_like(s.height)
    for kind, g in BARN_BOARDS:
        wall = np.maximum(wall, s.rect(*g) if kind == "rect" else s.poly(g))
    # Weathered barn-red paint on rough sawn boards, board and batten.
    s.paint(wall, rough=0.86, metal=0.0, cc=0.0)
    boards(s, wall, 8.0, vertical=True, offset=2.0, groove=0.7, depth=0.3, seed=11)
    # Horizontal girts and trim boards across the long wall.
    for y0, y1 in ((58, 62), (82, 86)):
        trim = s.rect(0, y0, 122, y1) * wall
        s.paint(trim, height=0.5 * plate(s, -10, y0, 140, y1, 0.8) + 0.2, rough=0.84)
        s.occlude(s.rect(0, y1, 122, y1 + 1.5) * wall, 0.35)
    # Peeling paint: smooth fbm patches a touch rougher.
    peel = pg.smoothstep(0.55, 0.7, s.noise(10, 3, seed=41))
    s.rough += wall * peel * 0.1
    s.height -= wall * peel * 0.04

    # Hay door: frame boards and X brace standing proud of the boards.
    door = s.rect(30, 216, 62, 256)
    frame = door * (1.0 - s.rect(32.5, 218.5, 59.5, 256))
    s.paint(frame, height=0.55 * plate(s, 30, 216, 62, 262, 1.0) + 0.1, rough=0.84)
    for (x0, y0, x1, y1) in ((32, 218, 60, 256), (60, 218, 32, 256)):
        d = seg_dist(s, x0, y0, x1, y1)
        brace = pg.smoothstep(1.6, 1.0, d) * s.rect(32, 218, 60, 256)
        s.paint(brace, height=0.5 + 0.25 * pg.cylinder(d / 1.6) * 0.3, rough=0.84)
    mid = s.rect(32, 236, 60, 238.5)
    s.paint(mid, height=0.5, rough=0.84)
    s.occlude(door * (1.0 - frame) * 0.4, 0.3)

    # Small dusty window with a painted frame.
    win = s.rect(99, 191, 113, 205)
    pane = s.rect(100.5, 192.5, 111.5, 203.5, 0.4)
    s.paint(win, height=0.42, rough=0.6)
    s.paint(pane, height=0.2, rough=0.32, cc=0.45, metal=0.02)
    # Loft vent with two small panes in a painted trim frame.
    loft = s.rect(146, 2, 186, 24)
    s.paint(loft, height=0.45 * plate(s, 146, 2, 186, 24, 1.2) + 0.1, rough=0.55, cc=0.1)
    for x0, x1 in ((149, 161), (168, 180)):
        p = s.rect(x0, 5.5, x1, 12.5, 0.4)
        s.paint(p, height=0.12, rough=0.22, cc=0.6, metal=0.03)
        s.occlude(s.rect(x0 - 1, 4.5, x1 + 1, 13.5) - p, 0.35)

    # Cedar shake roof: rows about 6 px, shakes about 9 px wide, weathered grey wood.
    roof = np.zeros_like(s.height)
    for r in BARN_SHAKES:
        roof = np.maximum(roof, s.rect(*r))
    s.paint(roof, rough=0.88, metal=0.0, cc=0.0)
    shingles(s, roof, 6.0, 9.0, seed=3, offset=26.0, gap=0.6, rise=0.32)
    moss = pg.smoothstep(0.58, 0.72, s.noise(8, 3, seed=77))
    s.rough += roof * moss * 0.06
    return finish(s, MAPS, "TP8BRN", strength=2.4)


# ---------------------------------------------------------------------------------------------------------------------
# OWTOWER: the old tower (256 sheet, 512 maps)


def gen_tower():
    s = pg.Surface(512, 256, rough=0.85)
    # Left column: vertical staves held by iron bands.
    staves = s.rect(0, 0, 80, 256)
    s.paint(staves, rough=0.86)
    boards(s, staves, 13.0, vertical=True, offset=-1.0, groove=0.8, depth=0.34, seed=21, grain_amp=0.07)
    for y0, y1 in ((32, 36), (127, 131), (217, 221)):
        band = s.rect(0, y0, 80, y1)
        prof = plate(s, -10, y0, 90, y1, 0.9)
        s.paint(band, height=0.42 + 0.12 * prof, rough=0.62, metal=0.55, cc=0.0)
        s.occlude(s.rect(0, y1, 80, y1 + 1.5), 0.4)
        s.occlude(s.rect(0, y0 - 1.0, 80, y0), 0.25)
        # Bolts along each band, one per stave.
        for x in np.arange(6.5, 80, 13.0):
            m = bolt(s, x, (y0 + y1) * 0.5, 1.1, 0.3)
            s.paint(m, rough=0.55, metal=0.6)
    # Top middle: weathered lap siding, boards about 16.4 px.
    siding = s.rect(81, 0, 180, 128)
    s.paint(siding, rough=0.84)
    wedge_rows(s, siding, 16.4, offset=0.5, rise=0.3, lip=1.2)
    s.height += siding * streaks(s, 3.0, 90.0, 23, vertical=False) * 0.08
    # Top right: rubble stone.
    rubble = s.rect(181, 0, 256, 128)
    s.paint(rubble, rough=0.9, metal=0.0)
    stones(s, rubble, 9.0, seed=5, mortar=1.0, dome=0.34)
    s.height += rubble * (s.noise(40, 2, seed=8) - 0.5) * 0.08
    # Bottom right: wood shingles, rows of 16 px.
    roof = s.rect(81, 128, 256, 256)
    s.paint(roof, rough=0.86)
    shingles(s, roof, 16.0, 15.0, seed=9, offset=128.0, gap=0.8, rise=0.34)
    s.height += roof * streaks(s, 90.0, 6.0, 31, vertical=True) * 0.06
    return finish(s, MAPS, "OWTOWER", strength=2.3)


# ---------------------------------------------------------------------------------------------------------------------
# TP8RF / TP8RFP: split-rail fence and post (one weathered board, 256 maps shared)


def gen_rail():
    s = pg.Surface(256, 256, rough=0.86)
    wood = s.rect(0, 0, 256, 232)
    # Long horizontal grain, a few deep checks (drying cracks) of varying length.
    g = streaks(s, 70.0, 3.0, 51, vertical=False) + streaks(s, 28.0, 2.0, 52, vertical=False) * 0.6
    s.height = 0.3 + g * 0.18
    rng = np.random.default_rng(7)
    for _ in range(14):
        y = rng.uniform(4, 228)
        x0 = rng.uniform(-60, 200)
        ln = rng.uniform(40, 160)
        w = rng.uniform(0.6, 1.1)
        t = np.clip((s.xx - x0) / ln, 0.0, 1.0)
        taper = np.sin(np.pi * t) * ((s.xx >= x0) & (s.xx <= x0 + ln))
        d = np.abs(s.yy - y - np.sin(s.xx * 0.05 + y) * 0.8)
        crack = pg.smoothstep(w, 0.0, d) * taper
        s.height -= crack * 0.3
        s.occlude(crack, 0.45)
        s.rough += crack * 0.05
    s.rough += g * 0.08
    s.paint(1.0 - wood, height=0.3, rough=0.85)
    return finish(s, MAPS, "TP8RF", strength=2.2)


# ---------------------------------------------------------------------------------------------------------------------
# FRCHK: wooden checkpoint signs (64 sheets, 128 maps). Four layouts: a whole sign face (FRCHK11), a face with a
# grain strip (FRCHK21/31/41/51), a face on top (FRCHK22/32/42/52) and the post wood (FRCHK12).


def sign_face(s, x0, y0, x1, y1, bolts=True):
    """A painted sign board: flat printed face, a bevelled rim, two mounting bolts. The printed border and the
    number stay flat."""
    face = s.rect(x0, y0, x1, y1)
    s.paint(face, height=0.32 * plate(s, x0, y0, x1, y1, 1.3) + 0.05, rough=0.48, metal=0.0, cc=0.18)
    if bolts:
        cx = (x0 + x1) * 0.5 - 1.5
        for cy in (y0 + 5.5, y1 - 7.5):
            m = bolt(s, cx, cy, 1.2, 0.3)
            s.paint(m, rough=0.5, metal=0.7, cc=0.0)
    return face


def wood_patch(s, x0, y0, x1, y1, seed, vertical=True):
    m = s.rect(x0, y0, x1, y1)
    g = streaks(s, 40.0, 3.0, seed, vertical)
    s.paint(m, height=0.25 * plate(s, x0, y0, x1, y1, 1.0) + g * 0.14, rough=0.82, metal=0.0, cc=0.0)
    s.rough += m * g * 0.08
    return m


def gen_checkpoints():
    out = []
    a = pg.Surface(128, 64, rough=0.8)
    sign_face(a, 0, 0, 62.5, 61)
    out += finish(a, MAPS, "FRCHK11", strength=2.0, cavity_r=1.0)

    b = pg.Surface(128, 64, rough=0.8)
    wood_patch(b, 15, 0, 46, 30.5, 61, vertical=False)
    wood_patch(b, 15, 31.5, 46, 63, 62, vertical=True)
    wood_patch(b, 0, 0, 3.5, 3.5, 63)
    out += finish(b, MAPS, "FRCHK12", strength=2.0, cavity_r=1.0)

    c = pg.Surface(128, 64, rough=0.8)
    sign_face(c, 0, 0, 40.5, 61)
    wood_patch(c, 41, 0, 63, 63, 64, vertical=True)
    out += finish(c, MAPS, "FRCHK21", strength=2.0, cavity_r=1.0)

    d = pg.Surface(128, 64, rough=0.8)
    sign_face(d, 0, 0, 62.5, 51)
    wood_patch(d, 0, 51, 3.5, 55.5, 65)
    out += finish(d, MAPS, "FRCHK22", strength=2.0, cavity_r=1.0)
    return out


# ---------------------------------------------------------------------------------------------------------------------
# TP4POLE: creosoted utility pole (64 sheet, 128 maps)


def gen_pole():
    s = pg.Surface(128, 64, rough=0.8)
    for (x0, y0, x1, y1, seed) in ((0, 0, 15, 63, 71), (17, 0, 29, 51, 72)):
        m = s.rect(x0, y0, x1, y1)
        g = streaks(s, 36.0, 2.0, seed, vertical=True)
        s.paint(m, height=0.3 + g * 0.16, rough=0.78, metal=0.0, cc=0.0)
        s.rough += m * g * 0.08
        # A couple of long vertical checks.
        for k, x in enumerate(np.linspace(x0 + 3, x1 - 3, 2)):
            d = np.abs(s.xx - x - np.sin(s.yy * 0.15 + k) * 0.6)
            ends = pg.smoothstep(y0 + 4, y0 + 14, s.yy) * pg.smoothstep(y1 - 2, y1 - 12, s.yy)
            crack = pg.smoothstep(0.7, 0.0, d) * m * ends
            s.height -= crack * 0.28
            s.occlude(crack, 0.45)
    return finish(s, MAPS, "TP4POLE", strength=2.0, cavity_r=1.0)


# ---------------------------------------------------------------------------------------------------------------------
# The ground. Heights are in feet, so `save_world` and `save_tile` turn them into normals at their true slope times a
# relief factor (set by eye in renders at game distance). A world map lies with its +X along game +X and its top
# toward game +Z, and repeats every `feet`. A tile map covers the 64x64 tile as its diffuse does, of which a cell shows
# texels 2 to 62 (60 texels over 32 ft): it is drawn on a canvas that repeats over those 60 texels, so a tile meets its
# own copies seamlessly, and then laid over the whole tile.

CELL_FT = 32.0
SHOWN = 60


def unit(f):
    f = f - f.mean()
    return f / (f.std() + 1e-9)


def wnoise(n, cells, octaves, seed):
    """Tileable fbm on an n x n canvas, zero mean and unit deviation."""
    return unit(pg.fbm(n, n, cells, cells, octaves, seed))


def wrap_d(a, period=1.0):
    """The nearest copy of an offset on a canvas repeating every `period`."""
    return (a + 0.5 * period) % period - 0.5 * period


def cavity_ao(height, radius, depth, amount, floor=0.3, wrap_x=True):
    """Occlusion where the ground lies below its surroundings (`radius` canvas pixels): `amount` at `depth` feet
    down. `wrap_x` False for a tile whose left and right edges meet other tiles, not each other."""
    r = max(1, int(round(radius)))
    if wrap_x:
        blur = pg.box_blur(height, r, True)
    else:
        pad = 2 * r + 2
        blur = pg.box_blur(np.pad(height, ((0, 0), (pad, pad)), mode="edge"), r, True)[:, pad:-pad]
    return np.clip(1.0 - amount * np.clip((blur - height) / depth, 0.0, 1.0), floor, 1.0)


def step127(v):
    """Occlusion and roughness in 1/127 steps, finer than shows under the art, which keeps the maps small."""
    return np.round(np.clip(v, 0.0, 1.0) * 127.0) / 127.0


def encode(height, ao, rough, metal, ppf, relief, wrap_x=True):
    """The normal (at `relief` times the true slope; `ppf` canvas pixels a foot, pbrgen's Scharr step spans two
    pixels) and the ORM of a repeating canvas (repeating down it only, with `wrap_x` False)."""
    if wrap_x:
        nrm = pg.height_to_normal(height, 0.5 * ppf * relief, True)
    else:
        nrm = pg.height_to_normal(np.pad(height, ((0, 0), (1, 1)), mode="edge"), 0.5 * ppf * relief, True)[:, 1:-1]
    metal = np.zeros_like(ao) if metal is None else metal
    orm = pg.pack_orm(step127(ao), step127(rough), step127(metal), np.zeros_like(ao))
    return nrm, orm


def save_world(stem, height, ao, rough, ppf, relief=1.0, metal=None):
    """A world map: `<stem>_N.png` and `<stem>_ORM.png` from a canvas that repeats over the map."""
    nrm, orm = encode(height, ao, rough, metal, ppf, relief)
    pg.save_rgba(os.path.join(MAPS, f"{stem}_N.png"), nrm)
    pg.save_rgba(os.path.join(MAPS, f"{stem}_ORM.png"), orm)
    return [f"{stem}_N.png", f"{stem}_ORM.png"]


def save_tile(stem, height, ao, rough, tpx, relief=1.0, metal=None, wrap_x=True):
    """A tile map from a canvas of the 60 texels shown (`tpx` canvas pixels a texel), laid over the whole 64 texel
    tile: its texel 2 is the canvas's first column. `wrap_x` False for a tile that does not meet itself side to
    side."""
    nrm, orm = encode(height, ao, rough, metal, tpx * SHOWN / CELL_FT, relief, wrap_x)
    p = height.shape[0]
    idx = (np.arange(64 * tpx) - 2 * tpx) % p
    pg.save_rgba(os.path.join(MAPS, f"{stem}_N.png"), np.ascontiguousarray(nrm[np.ix_(idx, idx)]))
    pg.save_rgba(os.path.join(MAPS, f"{stem}_ORM.png"), np.ascontiguousarray(orm[np.ix_(idx, idx)]))
    return [f"{stem}_N.png", f"{stem}_ORM.png"]


def tile_canvas(tpx):
    """Texel coordinates (x, y) of a tile canvas's pixel centres: 2 to 62 across the 60 texels shown."""
    t = 2.0 + (np.arange(SHOWN * tpx, dtype=np.float32) + 0.5) / tpx
    return np.meshgrid(t, t)


def smear(field, dx, dy, length, steps=8):
    """`field` smeared along the unit direction (dx, dy) over `length` canvas pixels, wrapping: a line integral
    convolution that draws a noise out into strokes (grass blades, grain)."""
    n = field.shape[0]
    yy, xx = np.mgrid[0:n, 0:n].astype(np.float32)
    acc = np.zeros_like(field)
    for k in range(steps):
        t = (k / max(steps - 1, 1) - 0.5) * length
        sx = np.round(xx + dx * t).astype(np.int32) % n
        sy = np.round(yy + dy * t).astype(np.int32) % n
        acc += field[sy, sx]
    return acc / steps


def ground_stones(n, ppf, count, radius_ft, seed, density=None, flat=0.45, embed=0.5, rng_rough=(0.72, 0.82),
                  angular=0.0):
    """Stones set in the ground on a repeating canvas: (height above the ground, roughness, mask). Each is a flattish
    dome with an irregular outline (`radius_ft` (median, spread) lognormal), placed where `density` (0..1) lets it;
    `angular` adds facets (crushed rock)."""
    rng = np.random.default_rng(seed)
    top = np.full((n, n), -1.0, np.float32)
    rough = np.zeros((n, n), np.float32)
    placed = 0
    tries = 0
    while placed < count and tries < count * 20:
        tries += 1
        cx, cy = rng.random(2) * n
        if density is not None and rng.random() > density[int(cy) % n, int(cx) % n]:
            continue
        r_ft = float(np.clip(radius_ft[0] * np.exp(rng.normal(0.0, radius_ft[1])), max(radius_ft[0] * 0.5, 1.8 / ppf),
                             radius_ft[0] * 3.5))
        r = r_ft * ppf
        a = r * (0.75 + 0.25 * rng.random())
        b = a * (0.55 + 0.4 * rng.random())
        th = rng.random() * np.pi
        ext = int(np.ceil(a * 1.3)) + 2
        icx, icy = int(np.floor(cx)), int(np.floor(cy))
        ys = np.arange(icy - ext, icy + ext + 1)
        xs = np.arange(icx - ext, icx + ext + 1)
        gx, gy = np.meshgrid(xs + 0.5 - cx, ys + 0.5 - cy)
        lx = gx * np.cos(th) + gy * np.sin(th)
        ly = -gx * np.sin(th) + gy * np.cos(th)
        ang = np.arctan2(ly, lx)
        p1, p2, p3 = rng.random(3) * 2 * np.pi
        edge = 1.0 + 0.12 * np.sin(3 * ang + p1) + 0.07 * np.sin(5 * ang + p2)
        q = (lx / a) ** 2 + (ly / b) ** 2
        q = q / (edge * edge)
        rho = np.sqrt(q)
        dome = pg.smoothstep(1.0, 1.0 - flat, rho) * (1.0 - 0.3 * q)
        if angular > 0.0:
            # Facets: the dome cut by a few planes, so it reads as broken rock, not a pebble.
            facet = np.zeros_like(dome)
            for j in range(3):
                fa = p3 + j * 2.1 + rng.random() * 0.6
                facet = np.maximum(facet, (np.cos(fa) * lx + np.sin(fa) * ly) / a)
            dome = dome * (1.0 - angular * 0.5 * np.clip(facet, 0.0, 1.0))
        tilt = (rng.random() - 0.5) * 0.3 * (lx / a)
        h = np.where(q < 1.0, r_ft * embed * (dome + tilt * dome), -1.0).astype(np.float32)
        iy, ix = np.ix_(ys % n, xs % n)
        cur = top[iy, ix]
        win = h > cur
        top[iy, ix] = np.where(win, h, cur)
        rough[iy, ix] = np.where(win, rng_rough[0] + (rng_rough[1] - rng_rough[0]) * rng.random(), rough[iy, ix])
        placed += 1
    mask = (top > 0.0).astype(np.float32)
    return np.maximum(top, 0.0), rough, mask


def periodic1(samples, count, seed):
    """1D noise repeating over `samples`, zero mean and unit deviation."""
    return unit(pg.fbm(samples, 2, count, 2, 3, seed)[0])


def tire_paths(n, feet, paths, seed):
    """Old tire tracks on a world map, each a wandering path right across the repeat: `(p, q)` its direction in
    whole repeats (so it closes on itself and tiles), offset, wander (feet), width, depth, lug pitch, age (feet).
    Pressed in with the staggered chevron lugs of a monster truck tread, the ground heaped along both edges, older
    tracks slumped, and stretches worn away by later passes. Returns (dig, berm, mask)."""
    u = (np.arange(n, dtype=np.float32) + 0.5) * (feet / n)
    xx, yy = np.meshgrid(u, u)
    ppf = n / feet
    dig = np.zeros((n, n), np.float32)
    berm = np.zeros((n, n), np.float32)
    mask = np.zeros((n, n), np.float32)
    for k, ((p, q), off, amp, width, depth, pitch, age) in enumerate(paths):
        ln = np.hypot(p, q)
        per = feet / ln
        a = (xx * p + yy * q) / ln
        c = (-xx * q + yy * p) / ln
        at = ((a % per) / per * 1024).astype(np.int32) % 1024
        wander = unit(pg.fbm(1024, 2, 2, 2, 1, seed + 7 * k + 3)[0])
        across = wrap_d(c - off - amp * wander[at], per)
        wear = pg.smoothstep(-0.8, 0.8, periodic1(1024, 3, seed + 7 * k)[at])
        half = width * 0.5
        bottom = pg.smoothstep(half + 0.25, half - 0.25, np.abs(across)) * wear
        pitch = per / max(1, round(per / pitch))
        stagger = 0.5 * pg.smoothstep(-0.15, 0.15, across)
        lug_phase = a / pitch + 0.35 * np.abs(across) / half + stagger
        lug = pg.smoothstep(0.3, 0.8, 0.5 + 0.5 * np.cos(2 * np.pi * lug_phase))
        lug *= pg.smoothstep(half, half - 0.3, np.abs(across)) * pg.smoothstep(0.05, 0.35, np.abs(across))
        crumble = pg.smoothstep(-1.4, 0.4, wnoise(n, 24, 2, seed + 7 * k + 1))
        d = -(depth + 0.35 * depth * lug * crumble) * bottom
        b = 0.3 * depth * np.exp(-(((np.abs(across) - half - 0.4) / 0.4) ** 2)) * wear
        blur = int(round(age * ppf))
        if blur > 0:
            d, b, bottom = (pg.box_blur(v, blur, True) for v in (d, b, bottom))
        dig = np.minimum(dig, d)
        berm = np.maximum(berm, b)
        mask = np.maximum(mask, bottom)
    return dig, berm * (1.0 - mask), mask


def lumps(n, ppf, count, radius_ft, seed, density=None):
    """Soft overlapping lumps on a repeating canvas: `count` impulses of random weight blurred to about `radius_ft`,
    scaled to unit deviation (tufts, clods: no network of edges, as cells would draw)."""
    rng = np.random.default_rng(seed)
    imp = np.zeros((n, n), np.float32)
    xs = rng.integers(0, n, count)
    ys = rng.integers(0, n, count)
    w = rng.random(count).astype(np.float32) ** 0.7
    if density is not None:
        w *= density[ys, xs]
    np.add.at(imp, (ys, xs), w)
    f = pg.box_blur(imp, max(1, int(round(radius_ft * ppf * 0.6))), True)
    return unit(f)


def tussock_grass(n, ppf, seed, spacing=0.5, height=0.14, bare=0.1):
    """Pasture grass on a repeating canvas: tussocks about `spacing` feet apart and `height` feet tall, smaller tufts
    between them, and blades fanning out from the tops as they lean (fine noise drawn out down each tuft's slope),
    thin in patches where the soil shows. Returns (height, occlusion, roughness)."""
    area = (n / ppf) ** 2
    big = lumps(n, ppf, int(area / spacing ** 2), spacing * 0.45, seed)
    small = lumps(n, ppf, int(area / (spacing * 0.4) ** 2), spacing * 0.16, seed + 1)
    # Thinner where the soil shows through.
    thin = 0.2 + 0.8 * pg.smoothstep(-2.2 + 2.0 * bare, -0.6 + 2.0 * bare, wnoise(n, 6, 3, seed + 3))
    body = np.maximum(big, -0.8) * 0.6 + np.maximum(small, -0.8) * 0.4
    # Blade strokes along the slope of the tufts, outward from their tops.
    gy, gx = np.gradient(pg.box_blur(body, 2, True))
    ln = np.maximum(np.hypot(gx, gy), 1e-6)
    swirl = 2.0 * np.pi * pg.fbm(n, n, 5, 5, 2, seed + 6)
    mix = pg.smoothstep(0.0, 0.03, ln)  # where the slope is faint, blades lie every which way
    dx = -gx / ln * mix + np.cos(swirl) * (1.0 - mix)
    dy = -gy / ln * mix + np.sin(swirl) * (1.0 - mix)
    dl = np.maximum(np.hypot(dx, dy), 1e-6)
    blades = unit(smear(wnoise(n, n // 3, 1, seed + 4), dx / dl, dy / dl, 0.2 * ppf, 9))
    soil = 0.01 * wnoise(n, 12, 3, seed + 5)
    grass = height * (0.22 * body + 0.1 * blades + 0.25)
    h = soil + grass * thin + 0.03 * wnoise(n, 4, 3, seed + 7)
    ao = cavity_ao(h, 0.2 * ppf, 0.05, 0.5, floor=0.45)
    rough = 0.9 + 0.03 * np.clip(blades, -1.5, 1.5) - 0.05 * (1.0 - thin)
    return h, ao, rough


# ---------------------------------------------------------------------------------------------------------------------
# TPARK's ground (TPARK.TEX, 64x64 tiles on 32 ft cells):
#   - the pasture (grass, most of the world): tussocky grass, a world map;
#   - the dirt track and the fields (dirt): farm soil packed by the trucks and crossed by old tire tracks, world space;
#   - the gravel lane (cement, the grey road tiles): crushed stone rolled into fines, world space;
#   - the railroad (TP8TK00): ballast, timber ties with steel tie plates and the rails, a tile map, and the ballast
#     shoulders either side (TP8AG08, TP8AG10), where the stone spills into the grass;
#   - the bridge (TP8BG, TP8ZG, TP8XG ground boxes): a concrete deck with a stone kerb along one side, the course's
#     dirt spilled over its ends.


def pasture(n=256, feet=8.0):
    """The pasture: tussocks a half foot apart and two inches tall with blades fanning out of them, thin in places."""
    ppf = n / feet
    h, ao, rough = tussock_grass(n, ppf, 1101)
    return save_world("PASTURE", h, ao, rough, ppf, relief=2.5)


def farm_dirt(n=512, feet=32.0):
    """The dirt track and the fields: farm soil packed by the trucks, crossed every way by old tire tracks (a world map
    cannot follow the course), clods broken off their edges, a few small stones and fine crumb between."""
    ppf = n / feet
    rng = np.random.default_rng(1201)
    paths = []
    ages = (0.1, 0.04, 0.12, 0.0, 0.15, 0.05, 0.08, 0.0, 0.06, 0.1)
    for i, d in enumerate(((1, 0), (0, 1), (1, 0), (0, 1), (1, 0), (0, 1), (1, 1), (1, -1), (2, 1), (1, -2))):
        paths.append((d, rng.random() * feet, 0.5 + rng.random() * 0.8, 3.2 + rng.random() * 0.5,
                      0.035 + rng.random() * 0.03, 0.62 + rng.random() * 0.12, ages[i]))
    dig, berm, mask = tire_paths(n, feet, paths, 1202)
    form = 0.035 * wnoise(n, 7, 3, 1203) + dig + berm
    near = pg.smoothstep(0.0, 0.01, berm) + 0.25
    clods, crough, cmask = ground_stones(n, ppf, 260, (0.16, 0.4), 1204, np.clip(near, 0, 1), flat=0.95,
                                         embed=0.35, rng_rough=(0.9, 0.96))
    peb, prough, pmask = ground_stones(n, ppf, 90, (0.06, 0.3), 1205, embed=0.4, rng_rough=(0.7, 0.8))
    # Crumb: the soil's own lumpy grain, finer than the clods.
    loose = pg.smoothstep(0.2, 1.4, wnoise(n, 5, 2, 1208)) + 0.6 * pg.smoothstep(0.0, 0.012, berm)
    crumb = (0.002 + 0.007 * np.clip(loose, 0, 1)) * lumps(n, ppf, 9000, 0.06, 1206) + 0.003 * wnoise(n, 64, 2, 1207)
    h = form + np.maximum(clods, peb) + crumb
    ao = np.minimum(cavity_ao(form, 3, 0.02, 0.3), cavity_ao(clods + peb + crumb, 2, 0.03, 0.2, floor=0.7))
    rough = 0.88 + 0.04 * np.clip(berm / 0.02, 0, 1) - 0.05 * mask
    rough = np.where(cmask > 0, crough, rough)
    rough = np.where(pmask > cmask, prough, rough)
    return save_world("FARMDIRT", h, ao, rough, ppf, relief=4.0)


def gravel_lane(n=512, feet=8.0):
    """The gravel lane: crushed stone of half an inch to an inch and a half rolled into a bed of fines, close packed
    where the wheels run and looser between, a few larger stones, and shallow dished potholes."""
    ppf = n / feet
    dens = np.clip(0.55 + 0.45 * pg.smoothstep(-1.0, 1.0, wnoise(n, 3, 3, 1301)), 0.0, 1.0)
    base = 0.012 * wnoise(n, 3, 3, 1302) + 0.003 * wnoise(n, 32, 2, 1303)
    small, srough, smask = ground_stones(n, ppf, 7000, (0.045, 0.35), 1305, dens, embed=0.4, angular=0.7,
                                         rng_rough=(0.66, 0.8))
    big, brough, bmask = ground_stones(n, ppf, 70, (0.1, 0.25), 1306, dens, embed=0.45, angular=0.7,
                                       rng_rough=(0.66, 0.76))
    top = np.maximum(small, big)
    srough = np.where(big > small, brough, srough)
    smask = np.maximum(smask, bmask)
    h = base + top + smask * 0.002 * wnoise(n, 96, 1, 1307)
    ao = cavity_ao(base + top, 0.06 * ppf, 0.03, 0.45, floor=0.5)
    rough = 0.86 * (1.0 - smask) + srough * smask
    return save_world("GRAVEL", h, ao, rough, ppf, relief=2.5)


# The railroad (TP8TK00), measured by eye in texels: the rails run down the tile at x 16.8 to 19.6 and 45.2 to 47.8,
# three ties across it at y 7 to 17.5, 27 to 37 and 46.5 to 56 (one every 20 texels, so they run on from cell to cell),
# from x 8.2 to 55; a steel tie plate under each rail, x 12 to 22.5 and 41 to 51.
RAILS = ((16.8, 19.6), (45.2, 47.8))
TIES = ((7.0, 17.5), (27.0, 37.0), (46.5, 56.0))
TIE_X = (8.2, 55.0)
PLATES = ((12.0, 22.5), (41.0, 51.0))
TPX = 8  # canvas pixels a texel in the tile maps (512 over the tile)
TILE_PPF = TPX * SHOWN / CELL_FT


def ballast(n, seed, dens=None):
    """Crushed-rock ballast on a tile canvas: angular stones packed in a heap. Returns (height, roughness, mask)."""
    top, rough, mask = ground_stones(n, TILE_PPF, 7000, (0.22, 0.3), seed, dens, flat=0.35, embed=0.6, angular=0.9,
                                     rng_rough=(0.7, 0.86))
    return top + 0.03 * wnoise(n, 8, 2, seed + 1), rough, mask


def box_ease(xx, yy, x0, x1, y0, y1, ease):
    d = np.minimum(np.minimum(xx - x0, x1 - xx), np.minimum(yy - y0, y1 - yy))
    return pg.smoothstep(-0.2, ease, d)


def rail_tile():
    xx, yy = tile_canvas(TPX)
    n = xx.shape[0]
    h, rough, smask = ballast(n, 1401)
    rough = np.where(smask > 0, rough, 0.9)
    metal = np.zeros_like(h)
    ao_extra = np.ones_like(h)
    for k, (y0, y1) in enumerate(TIES):
        tie = box_ease(xx, yy, TIE_X[0], TIE_X[1], y0, y1, 0.7)
        grain = 0.02 * np.tanh(1.5 * unit(pg.fbm(n, n, 4, 70, 3, 1410 + k)))
        checks = pg.smoothstep(0.35, 0.05, np.abs(yy - (y0 + y1) / 2 - 1.6 * np.sin(xx * 0.21 + k))) * \
            pg.smoothstep(TIE_X[0] + 3, TIE_X[0] + 9, xx) * pg.smoothstep(TIE_X[1] - 4, TIE_X[1] - 12, xx)
        th = 0.34 + grain - 0.06 * checks
        h = h * (1.0 - tie) + np.maximum(th, h * 0.6) * tie
        rough = rough * (1.0 - tie) + (0.86 + 0.04 * checks) * tie
        # Ballast heaped against the tie's sides: a dark line where the stone meets the timber.
        side = pg.smoothstep(1.4, 0.0, np.minimum(np.abs(yy - y0), np.abs(yy - y1))) * (xx > TIE_X[0]) * (xx < TIE_X[1])
        ao_extra *= 1.0 - 0.35 * side * (1.0 - tie)
        for (p0, p1), (r0, r1) in zip(PLATES, RAILS):
            plate = box_ease(xx, yy, p0, p1, y0 + 0.8, y1 - 0.8, 0.4) * tie
            h = h * (1.0 - plate) + (th.mean() + 0.06) * plate
            rough = rough * (1.0 - plate) + 0.66 * plate
            metal = metal * (1.0 - plate) + 0.55 * plate
            # Spike heads at the plate's ends, two a side.
            for sx in (p0 + 1.0, p1 - 1.0):
                for sy in ((y0 + y1) / 2 - 2.6, (y0 + y1) / 2 + 2.6):
                    d = np.hypot(xx - sx, yy - sy) / 0.75
                    h += 0.07 * pg.cylinder(d) * tie
    for r0, r1 in RAILS:
        c, w = (r0 + r1) / 2, (r1 - r0) / 2
        d = np.abs(xx - c)
        head = pg.smoothstep(w + 0.25, w - 0.35, d)
        foot = pg.smoothstep(w + 1.0, w + 0.5, d)
        rh = 0.5 + 0.34 + 0.06 * (1.0 - (d / w) ** 2)
        h = np.maximum(h, 0.42 * foot)
        h = h * (1.0 - head) + rh * head
        # The running band along the head's crown is worn bright; the web and foot are rust.
        band = pg.smoothstep(w * 0.7, w * 0.3, d)
        rough = rough * (1.0 - head) + (0.62 - 0.3 * band) * head
        metal = metal * (1.0 - head) + (0.5 + 0.42 * band) * head
        rough = rough * (1.0 - foot * (1 - head)) + 0.72 * foot * (1 - head)
        metal = metal * (1.0 - foot * (1 - head)) + 0.4 * foot * (1 - head)
    ao = np.minimum(cavity_ao(h, 1.2 * TPX, 0.15, 0.5, floor=0.35), ao_extra)
    return save_tile("RAILS", h, ao, rough, TPX, relief=1.6, metal=metal)


# The bridge deck (TP8BG00 with the kerb at the left, TP8BG01 at the right), measured by eye: the kerb from the
# tile's edge to x 7.5 (56.5 to 64 on BG01). The ends (TP8ZG and TP8XG) carry the course's dirt over the deck past an
# edge measured at x = 2, 8, 16 ... 62. A small structure seen mostly from the trucks' cabs: 256 maps.
DECK_KERB = 7.5
DECK_TPX = 4


def deck_tile(stem, kerb_left, seed, dirt=None, dirt_below=True):
    xx, yy = tile_canvas(DECK_TPX)
    n = xx.shape[0]
    ppf = DECK_TPX * SHOWN / CELL_FT
    # Weathered concrete: pitted and worn, a faint broom finish across, a few hairline cracks and shallow spalls.
    pits = 0.006 * np.minimum(wnoise(n, 70, 1, seed), 1.0)
    broom = 0.004 * unit(pg.fbm(n, n, 60, 3, 2, seed + 1))
    crack = np.zeros_like(xx)
    rng = np.random.default_rng(seed + 2)
    for k in range(3):
        x0, y0 = rng.random(2) * SHOWN + 2
        ang = rng.random() * np.pi
        path = np.abs((xx - x0) * np.sin(ang) - (yy - y0) * np.cos(ang) + 1.5 * wnoise(n, 6, 2, seed + 3 + k))
        along = np.abs((xx - x0) * np.cos(ang) + (yy - y0) * np.sin(ang))
        crack = np.maximum(crack, pg.smoothstep(0.45, 0.1, path) * pg.smoothstep(18.0, 8.0, along))
    spall = pg.smoothstep(1.6, 2.4, lumps(n, ppf, 12, 0.6, seed + 4))
    h = 0.012 * wnoise(n, 6, 3, seed + 5) + pits + broom - 0.03 * crack - 0.03 * spall
    rough = 0.8 + 0.03 * wnoise(n, 20, 2, seed + 10) + 0.08 * crack + 0.04 * spall
    # The kerb: dressed stone a half foot proud, its crown rounded, a chamfer down to the deck.
    kx = xx if kerb_left else (64.0 - xx)
    kerb = pg.smoothstep(DECK_KERB + 0.4, DECK_KERB - 0.6, kx)
    crown = 0.5 - 0.05 * ((kx - 3.75) / 3.75) ** 2
    kh = crown + 0.02 * wnoise(n, 12, 2, seed + 6) + 0.008 * wnoise(n, 48, 1, seed + 7)
    h = h * (1.0 - kerb) + kh * kerb
    rough = rough * (1.0 - kerb) + 0.84 * kerb
    if dirt is not None:
        xs = np.array([2, 8, 16, 24, 32, 40, 48, 56, 62], np.float32)
        e = np.interp(xx, xs, np.array(dirt, np.float32)) + 0.7 * wnoise(n, 10, 2, seed + 8)
        inside = (yy - e) if dirt_below else (e - yy)
        cover = pg.smoothstep(-0.8, 1.2, inside) * (1.0 - kerb)
        mound = 0.04 + 0.08 * pg.smoothstep(-0.5, 5.0, inside) + 0.012 * wnoise(n, 14, 2, seed + 9)
        h = h * (1.0 - cover) + np.maximum(h, mound) * cover
        rough = rough * (1.0 - cover) + 0.9 * cover
    ao = cavity_ao(h, 0.6 * DECK_TPX, 0.05, 0.45, floor=0.45, wrap_x=False)
    ao = np.minimum(ao, 1.0 - 0.3 * pg.smoothstep(1.2, 0.0, np.abs(kx - DECK_KERB - 0.6)) * (1.0 - kerb))
    # A deck tile meets the other side's tile, not itself, side to side (the kerb would wrap round).
    return save_tile(stem, h, ao, rough, DECK_TPX, relief=2.0, wrap_x=False)


def ground_maps():
    pasture()
    farm_dirt()
    gravel_lane()
    rail_tile()
    deck_tile("DECK_L", True, 1601)
    deck_tile("DECK_R", False, 1601)
    deck_tile("DECK_END_SL", True, 1611, (51, 46, 50, 52, 51, 52, 50, 52, 53), True)
    deck_tile("DECK_END_SR", False, 1621, (52, 51, 52, 50, 51, 49, 50, 51, 51), True)
    deck_tile("DECK_END_NL", True, 1631, (19, 20, 18, 16, 20, 17, 19, 21, 21), False)
    deck_tile("DECK_END_NR", False, 1641, (17, 18, 15, 17, 18, 21, 19, 18, 18), False)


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


def ground(name, preset, maps=None, kind=None, texture=None, feet=None, **layer):
    """A terrain rule by surface kind or texture stem. With `maps`, `feet` makes them world space (repeating every
    `feet` along X and Z), else tile space. Every mapped rule names its space, so a later tile rule never inherits an
    earlier world rule's."""
    target = {"scope": "terrain", "track": TRACK}
    if kind:
        target["surfaceKind"] = kind
    if texture:
        target["texture"] = texture
    out = {"name": f"Thunder Park ground: {name}", "target": target, "layer": {"preset": preset}}
    out["layer"].update(layer)
    if maps:
        out["layer"]["autoSynthesize"] = False
        out["layer"]["normalMap"] = f"maps/{maps}_N.png"
        out["layer"]["ormMap"] = f"maps/{maps}_ORM.png"
        out["layer"]["mapSpace"] = "world" if feet else "tile"
        if feet:
            out["layer"]["mapFeet"] = feet
    return out


GRASS = dict(roughness=0.9, normalStrength=0.75, aoStrength=0.8, wetRoughness=0.5, wetDarken=0.2)
DIRT = dict(roughness=0.88, normalStrength=1.6, aoStrength=0.8, wetRoughness=0.3, wetDarken=0.36)
GRAVEL = dict(roughness=0.82, normalStrength=0.65, aoStrength=0.85, wetRoughness=0.34, wetDarken=0.3)
CONCRETE = dict(roughness=0.8, metallic=0.0, normalStrength=1.4, aoStrength=0.85, wetRoughness=0.32, wetDarken=0.26)


def ground_rules():
    """Later rules win: surface kinds first, then single stems."""
    rules = [
        ground("pasture (grass): tussocky grass", "grass", "PASTURE", kind="grass", feet=8, **GRASS),
        ground("the dirt track and the fields (dirt): packed farm soil and old tire tracks, slick when wet", "dirt",
               "FARMDIRT", kind="dirt", feet=32, **DIRT),
        ground("the gravel lane (cement): crushed stone rolled into fines", "rock", "GRAVEL", kind="cement", feet=8,
               **GRAVEL),
        ground("default (the grass tiles of no kind)", "grass", "PASTURE", kind="default", feet=8, **GRASS),
    ]
    for stem, what in (("TP8RR*", "railroad crossing, dirt and ballast"), ("TP8BBQ*", "railroad crossing, dirt and "
                       "ballast"), ("TP8NN*", "dirt and grass"), ("TP8QT*", "dirt with gravel patches")):
        rules.append(ground(f"{what} ({stem})", "dirt", "FARMDIRT", texture=stem, feet=32, **DIRT))
    rules += [
        ground("railroad (TP8TK00): ballast, timber ties, steel tie plates and rails", "rock", "RAILS",
               texture="TP8TK00", roughness=0.84, metallic=0.0, normalStrength=0.65, aoStrength=0.9,
               wetRoughness=0.3, wetDarken=0.24),
        ground("bridge deck (TP8BG00): concrete, stone kerb at the left", "concrete", "DECK_L", texture="TP8BG00",
               **CONCRETE),
        ground("bridge deck (TP8BG01): concrete, stone kerb at the right", "concrete", "DECK_R", texture="TP8BG01",
               **CONCRETE),
        ground("bridge end (TP8ZG00): the course's dirt over the deck", "concrete", "DECK_END_SL", texture="TP8ZG00",
               **CONCRETE),
        ground("bridge end (TP8ZG01): the course's dirt over the deck", "concrete", "DECK_END_SR", texture="TP8ZG01",
               **CONCRETE),
        ground("bridge end (TP8XG00): the course's dirt over the deck", "concrete", "DECK_END_NL", texture="TP8XG00",
               **CONCRETE),
        ground("bridge end (TP8XG01): the course's dirt over the deck", "concrete", "DECK_END_NR", texture="TP8XG01",
               **CONCRETE),
        ground("bridge wall (TP8BR00): dry-laid stone, relief from its own art", "rock", texture="TP8BR00",
               roughness=0.88, metallic=0.0, normalStrength=1.1, aoStrength=0.8, wetRoughness=0.4, wetDarken=0.3),
        ground("ground box undersides (MARKMTLX)", "concrete", texture="MARKMTLX", roughness=0.86, metallic=0.0,
               normalStrength=0.8, wetRoughness=0.42, wetDarken=0.25),
    ]
    return rules


WOOD = dict(normalStrength=1.0, aoStrength=0.8, reflectance=0.4, wetRoughness=0.45, wetDarken=0.3)
SIGN_FACE = dict(roughness=0.4, metallic=0.12, clearcoat=0.3, clearcoatRoughness=0.2, normalStrength=0.0,
                 aoStrength=0.5, wetRoughness=0.4, wetDarken=0.04, autoSynthesize=False)


def write_manifest():
    rules = [
        maps_rule("Barn: barn-red board and batten walls, cedar shake roof, braced hay door, loft and side windows",
                  "TP8BRN", "wood", "TP8BRN", roughness=0.86, normalStrength=1.0, aoStrength=0.85, reflectance=0.4,
                  wetRoughness=0.45, wetDarken=0.28),
        maps_rule("Old tower: iron-banded staves, lap siding, rubble stone and wood shingles", "OWTOWER", "wood",
                  "OWTOWER", roughness=0.86, normalStrength=1.0, aoStrength=0.85, reflectance=0.4, wetRoughness=0.45,
                  wetDarken=0.3),
        maps_rule("Split-rail fence: weathered checked rails", "TP8RF", "wood", "TP8RF", roughness=0.86, **WOOD),
        maps_rule("Split-rail fence post: weathered checked wood", "TP8RFP", "wood", "TP8RF", roughness=0.86, **WOOD),
        maps_rule("Checkpoint sign 1: painted board, bevelled rim, bolts", "FRCHK11", "painted-metal", "FRCHK11",
                  metallic=0.0, roughness=0.5, clearcoat=0.18, normalStrength=0.9, aoStrength=0.7,
                  wetRoughness=0.4, wetDarken=0.12),
        maps_rule("Checkpoint 1 post wood", "FRCHK12", "wood", "FRCHK12", roughness=0.82, **WOOD),
    ]
    for n in (2, 3, 4, 5):
        rules.append(maps_rule(f"Checkpoint sign {n}: painted board and grain strip", f"FRCHK{n}1", "painted-metal",
                               "FRCHK21", metallic=0.0, roughness=0.5, clearcoat=0.18, normalStrength=0.9,
                               aoStrength=0.7, wetRoughness=0.4, wetDarken=0.12))
        rules.append(maps_rule(f"Checkpoint sign {n}: second painted face", f"FRCHK{n}2", "painted-metal", "FRCHK22",
                               metallic=0.0, roughness=0.5, clearcoat=0.18, normalStrength=0.9, aoStrength=0.7,
                               wetRoughness=0.4, wetDarken=0.12))
    rules += [
        maps_rule("Utility pole: creosoted wood with checks", "TP4POLE", "wood", "TP4POLE", roughness=0.78, **WOOD),
        scalar_rule("Crossing sign back: plain painted sheet", "RR5", "painted-metal", **SIGN_FACE),
        scalar_rule("Crossing sign edge: plain painted sheet", "RR6", "painted-metal", **SIGN_FACE),
        scalar_rule("Crossbuck face: reflective sheeting on metal, printed (flat)", "RR7", "painted-metal",
                    **SIGN_FACE),
        scalar_rule("Advance warning disc: reflective sheeting on metal, printed (flat)", "RR8", "painted-metal",
                    **SIGN_FACE),
        scalar_rule("Crossing sign pole: galvanized steel pipe", "RR9", "brushed-metal", roughness=0.4,
                    metallic=0.82, clearcoat=0.0, normalStrength=0.0, aoStrength=0.6, wetRoughness=0.5,
                    wetDarken=0.02, autoSynthesize=False),
        scalar_rule("Start pole: spangled galvanized steel", "TP4R1", "brushed-metal", roughness=0.46,
                    metallic=0.74, clearcoat=0.0, normalStrength=0.2, aoStrength=0.6, wetRoughness=0.5,
                    wetDarken=0.03),
        scalar_rule("Start pole (shaded side): spangled galvanized steel", "TP4R2", "brushed-metal", roughness=0.46,
                    metallic=0.74, clearcoat=0.0, normalStrength=0.2, aoStrength=0.6, wetRoughness=0.5,
                    wetDarken=0.03),
    ]
    rules += ground_rules()
    manifest = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Thunder Park Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": (
            "Clean-room PBR material layer for the stock Thunder Park track (TPARK.SIT): a barn-red plank barn "
            "with a cedar shake roof, the old tower's iron-banded staves, lap siding, rubble stone and shingles, "
            "weathered split-rail fences, painted checkpoint boards with bolts, creosoted utility poles, flat "
            "reflective crossing signs on galvanized pipe; world-space ground maps for the tussocky pasture, the "
            "farm dirt crossed by old tire tracks and the gravel lane's crushed stone, and tile maps for the "
            "railroad's ballast, ties, plates and rails and the bridge's concrete deck and kerb. Every map is "
            "procedural; contains zero game data."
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
    gen_barn()
    gen_tower()
    gen_rail()
    gen_checkpoints()
    gen_pole()
    ground_maps()
    write_manifest()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in os.listdir(MAPS))
    print(f"{len(os.listdir(MAPS))} maps, {total / 1048576:.2f} MiB")


if __name__ == "__main__":
    main()
