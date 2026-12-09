#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track Thunder Park (TPARK.SIT, TPARK.POD).

The red plank barn (board and batten walls, cedar shake roof, braced door, loft window), the old tower (iron-banded
vertical staves, lap siding, rubble stone, wood shingles), the weathered split-rail fence and its posts, the
wooden checkpoint signs and the creosoted utility poles. Small or plain stems (the railroad crossing signs and their
galvanized pole, the start pole) get scalar rules, and the terrain rules tune the farm's pasture and dirt track.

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
        terrain_rule("Thunder Park pasture: dry grass", "grass", "grass", roughness=0.92, normalStrength=0.85,
                     wetRoughness=0.55, wetDarken=0.24),
        terrain_rule("Thunder Park dirt track: packed farm dirt that turns to slick mud", "dirt", "dirt",
                     roughness=0.9, normalStrength=1.05, wetRoughness=0.38, wetDarken=0.36),
        terrain_rule("Thunder Park default ground: dirt", "default", "dirt", roughness=0.9, normalStrength=1.0,
                     wetRoughness=0.4, wetDarken=0.34),
        terrain_rule("Thunder Park crossing: weathered concrete", "cement", "concrete", roughness=0.82,
                     normalStrength=0.9, wetRoughness=0.34, wetDarken=0.28),
    ]
    manifest = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Thunder Park Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": (
            "Clean-room PBR material layer for the stock Thunder Park track (TPARK.SIT): a barn-red plank barn "
            "with a cedar shake roof, the old tower's iron-banded staves, lap siding, rubble stone and shingles, "
            "weathered split-rail fences, painted checkpoint boards with bolts, creosoted utility poles, flat "
            "reflective crossing signs on galvanized pipe, and terrain tuned for dry pasture and a dirt track that "
            "turns to mud in the rain. Every map is procedural; contains zero game data."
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
    write_manifest()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in os.listdir(MAPS))
    print(f"{len(os.listdir(MAPS))} maps, {total / 1048576:.2f} MiB")


if __name__ == "__main__":
    main()
