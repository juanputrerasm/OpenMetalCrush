#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track Rock Quarry (ROCKQRY.SIT, ROCKQRY.POD).

The checkpoint pillars (stratified quarry stone with a steel-framed number plaque) and the site office trailer
(ribbed painted siding, windows, doors), plus scalar materials for the hockey goal and puck of the arena games. The
shared construction machines, cones and barricades are in stock-track-shared-pbr.

The ground (ROCKQRY.TEX, 64x64 tiles on 32 ft cells, of which a cell shows the middle 60 texels):
  - the quarry floor (gravel, RQ8TRN00 nearly everywhere): crushed rock, angular stones at three sizes packed in
    grit, a world-space map;
  - the course and the lake bed (dirt): dried mud crazed into small plates, broken rock plates and angular stones
    pressed into it, world space;
  - the quarry walls (rock, the RQ8LR block) and the outcrops in the gravel (RQ8SR): bedded rock weathered back into
    ledges, a few joints, pitted, a tile-space map, so it lies on the steep walls and turns with the tiles;
  - concrete, scalar.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the rectangles were measured by eye on the stock textures, in their own pixels, origin at the top
left. The painted plaque numbers and spray marks stay flat.

    python3 assets/materials/rockqry-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "ROCKQRY"

# ---------------------------------------------------------------------------------------------------------------------
# Helpers (stock pixels throughout)


def seg_dist(s, x0, y0, x1, y1):
    dx, dy = x1 - x0, y1 - y0
    t = np.clip(((s.xx - x0) * dx + (s.yy - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0.0, 1.0)
    return np.hypot(s.xx - (x0 + t * dx), s.yy - (y0 + t * dy))


def plate(s, x0, y0, x1, y1, bevel=1.5):
    d = np.minimum(np.minimum(s.xx - x0, x1 - s.xx), np.minimum(s.yy - y0, y1 - s.yy))
    return pg.smoothstep(0.0, bevel, d)


def lift(s, mask, h):
    s.height = np.maximum(s.height, h * mask + s.height * (1.0 - mask))


def cavity(s, radius=2.0, amount=1.6, floor=0.4, wrap=False):
    r = max(1, int(round(radius * s.size / s.ref)))
    blur = pg.box_blur(s.height, r, wrap)
    s.ao *= np.clip(1.0 - np.maximum(blur - s.height, 0.0) * amount, floor, 1.0)


def grain(s, cells, amp, seed, octaves=3):
    return (s.noise(cells, octaves, seed) - 0.5) * amp


def rock(s, box, seed, amp=0.3, strata=0.0, period=9.0, fractures=0, flat=None):
    """Weathered stone: broad lumps, finer pitting, optional bedding planes and horizontal fracture lines."""
    m = s.rect(*box)
    n = s.noise(8, 4, seed)
    h = amp * (n - 0.5) + grain(s, 30, 0.1, seed + 1)
    if strata:
        wob = (s.noise(4, 2, seed + 2) - 0.5) * 10.0
        h += strata * np.abs(np.sin((s.yy + wob) * np.pi / period))
    rng = np.random.default_rng(seed)
    x0, y0, x1, y1 = box
    for _ in range(fractures):
        # A short wavy crack: centre, half length and depth drawn at random.
        yk = y0 + rng.random() * (y1 - y0)
        xc = x0 + rng.random() * (x1 - x0)
        half = 8.0 + rng.random() * 22.0
        wob = (s.noise(6, 2, int(rng.integers(1 << 20))) - 0.5) * 6.0
        reach = pg.smoothstep(half, half * 0.4, np.abs(s.xx - xc))
        h -= (0.15 + 0.15 * rng.random()) * pg.seam(np.abs(s.yy - yk - wob), 0.7) * reach
    if flat is not None:
        h *= 1.0 - 0.7 * flat
    s.paint(m, rough=0.86 + (n - 0.5) * 0.08, metal=0.0, cc=0.0, ao=1.0, height=h)


def window(s, x0, y0, x1, y1, xs, ys, frame=1.6, mull=1.4):
    """Glass panes in a painted frame with mullions at the given x and y lines."""
    m = s.rect(x0, y0, x1, y1)
    s.paint(m, rough=0.06, metal=0.04, cc=0.95, ao=0.92, height=0.0)
    bars = 1.0 - plate(s, x0, y0, x1, y1, frame)
    for x in xs:
        bars = np.maximum(bars, pg.smoothstep(mull * 0.5 + 0.4, mull * 0.5 - 0.3, np.abs(s.xx - x)))
    for y in ys:
        bars = np.maximum(bars, pg.smoothstep(mull * 0.5 + 0.4, mull * 0.5 - 0.3, np.abs(s.yy - y)))
    bars *= m
    s.paint(bars, rough=0.5, metal=0.3, cc=0.12, ao=1.0, height=0.2)


def siding(s, box, vertical, period, seed):
    """Painted ribbed siding, ribs running across (`vertical` False) or up the panel."""
    m = s.rect(*box)
    c = s.xx if vertical else s.yy
    n = s.noise(12, 3, seed)
    s.paint(m, rough=0.42 + (n - 0.5) * 0.1, metal=0.4, cc=0.15, ao=1.0,
            height=0.12 * pg.corrugation(c, period, sharp=True) + 0.08 * plate(s, *box, 1.2) + grain(s, 20, 0.03, seed + 1))


def door(s, box):
    m = s.rect(*box)
    s.paint(m, rough=0.45, metal=0.3, cc=0.18, ao=1.0, height=0.05 + 0.12 * plate(s, *box, 1.0))


def rule(name, stem, preset, maps=None, **layer):
    out = {"name": name, "target": {"scope": "track-model", "texture": stem}, "layer": {"preset": preset}}
    out["layer"].update(layer)
    if maps:
        out["layer"]["autoSynthesize"] = False
        out["layer"]["normalMap"] = f"maps/{maps}_N.png"
        out["layer"]["ormMap"] = f"maps/{maps}_ORM.png"
        if os.path.isfile(os.path.join(MAPS, f"{maps}_E.png")):
            out["layer"]["emissiveMap"] = f"maps/{maps}_E.png"
            out["layer"]["emissiveNightOnly"] = True
    return out


# ---------------------------------------------------------------------------------------------------------------------


def qurok(size=256):
    """Shared by QUROK1 to QUROK4 (one layout, a different number on the plaque)."""
    s = pg.Surface(size, 256, rough=0.85)
    rock(s, (0, 0, 79, 173), 11, amp=0.28, strata=0.1, period=11.0, fractures=26)
    mark = s.ellipse(95, 215, 34, 26, 0.3)
    rock(s, (0, 176, 174, 256), 12, amp=0.28, strata=0.08, period=11.0, fractures=22, flat=mark)
    s.paint(mark * s.rect(0, 176, 174, 256), rough=0.7)
    # Steel-framed plaque with a board (its number stays flat).
    frame = s.rect(20, 36, 59, 91) * (1.0 - s.rect(23.5, 39.5, 55.5, 87.5))
    s.paint(frame, rough=0.45, metal=0.72, cc=0.04, ao=1.0, height=0.3 + 0.12 * plate(s, 20, 36, 59, 91, 1.2))
    board = s.rect(23.5, 39.5, 55.5, 87.5)
    s.paint(board, rough=0.72, metal=0.0, cc=0.05, ao=1.0, height=0.18 + 0.03 * pg.fbm(size, size, 3, 30, 2, 13))
    for bx, by in ((22, 38), (57, 38), (22, 89), (57, 89)):
        lift(s, s.ellipse(bx, by, 1.2, 1.2, 0.3), 0.5)
    cavity(s, 2.5, 1.6)
    return s.save(MAPS, "QUROK", strength=2.5)


def ctrailr(size=256):
    s = pg.Surface(size, 256, rough=0.6)
    # Front end: flat painted sheet with a seam, a louvered vent and a hatch.
    end = (0, 0, 114, 99)
    s.paint(s.rect(*end), rough=0.44, metal=0.38, cc=0.15, ao=1.0, height=0.06 * plate(s, *end, 1.2) + grain(s, 16, 0.03, 21))
    s.height -= s.rect(*end) * 0.15 * pg.seam(np.abs(s.xx - 60.0), 0.8)
    vent = s.rect(65, 48, 106, 63)
    s.paint(vent, height=0.1 * pg.louvers(s.yy, 2.5), ao=0.85, rough=0.5)
    door(s, (65, 64, 113, 98))
    for box, vertical, period in (((115, 0, 176, 113), True, 3.6), ((177, 0, 256, 66), False, 4.0), ((177, 66, 198, 113), True, 3.6),
                                  ((198, 66, 256, 129), False, 4.0), ((0, 99, 99, 159), False, 4.0), ((100, 115, 184, 186), False, 4.0),
                                  ((185, 130, 256, 193), False, 4.0), ((0, 160, 64, 256), False, 4.0), ((64, 186, 128, 256), True, 3.6),
                                  ((129, 186, 191, 256), True, 3.6), ((192, 194, 256, 256), True, 3.6)):
        siding(s, box, vertical, period, 22 + box[0] + box[1])
    for box in ((115, 0, 176, 12), (0, 160, 64, 172)):  # rounded roof edges
        m = s.rect(*box)
        s.paint(m, rough=0.38, metal=0.42, cc=0.18, height=0.1 + 0.1 * plate(s, *box, 4.0))
    s.paint(s.rect(177, 66, 198, 113), rough=0.6, metal=0.5, cc=0.0)  # dark skirting
    door(s, (205, 106, 251, 129))
    door(s, (90, 192, 113, 251))
    for x0, y0, x1, y1 in ((213, 33, 241, 49), (224, 83, 245, 97), (40, 135, 65, 158), (0, 192, 28, 216), (66, 198, 81, 223),
                           (130, 198, 146, 223), (210, 206, 226, 229)):
        window(s, x0, y0, x1, y1, (), ((y0 + y1) / 2.0,), frame=1.6)
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "CTRAILR", strength=2.3)


CHROME = {"preset": "chrome", "roughness": 0.12, "metallic": 0.96, "clearcoat": 0.0}


# ---------------------------------------------------------------------------------------------------------------------
# The ground. Heights are in feet, so `save_ground` turns them into normals at their true slope times a relief factor
# (each map's own, set by eye in renders at game distance). A world map lies with its +X along game +X and its top
# toward game +Z, and repeats every `feet`; a tile map covers the 64x64 tile as its diffuse does (texel 0 at its left
# edge), of which a cell shows texels 2 to 62 (60 texels over 32 ft), so its fields repeat over those 60 texels and a
# tile meets its neighbours and its own copies seamlessly whichever way they turn.

CELL_FT = 32.0
SHOWN = 60  # texels of a tile a cell shows


def unit(f):
    f = f - f.mean()
    return f / (f.std() + 1e-9)


def wnoise(n, cells, octaves, seed):
    """Tileable fbm on an n x n map, zero mean and unit deviation."""
    return unit(pg.fbm(n, n, cells, cells, octaves, seed))


def wrap_d(a, period=1.0):
    """The nearest copy of an offset on a map repeating every `period`."""
    return (a + 0.5 * period) % period - 0.5 * period


def cavity_ao(height, radius, depth, amount, wrap=True, floor=0.3):
    """Occlusion where the ground lies below its surroundings (`radius` map pixels): `amount` at `depth` feet down."""
    blur = pg.box_blur(height, radius, wrap)
    return np.clip(1.0 - amount * np.clip((blur - height) / depth, 0.0, 1.0), floor, 1.0)


def save_ground(stem, height, ao, rough, ppf, wrap=True, relief=1.0):
    """`<stem>_N.png` at `relief` times the true slope (`ppf` map pixels a foot; pbrgen's Scharr step spans two
    pixels) and `<stem>_ORM.png` (no metal, no clear coat). Ground relief of an inch or two would barely shade at game
    distance under the painted art, so the maps lean their slopes up. Occlusion and roughness go in 1/127 steps, finer
    than shows under the art, which keeps the maps small."""
    os.makedirs(MAPS, exist_ok=True)
    pg.save_rgba(os.path.join(MAPS, f"{stem}_N.png"), pg.height_to_normal(height, 0.5 * ppf * relief, wrap))
    zero = np.zeros_like(ao)
    step = lambda v: np.round(np.clip(v, 0.0, 1.0) * 127.0) / 127.0  # noqa: E731
    pg.save_rgba(os.path.join(MAPS, f"{stem}_ORM.png"), pg.pack_orm(step(ao), step(rough), zero, zero))
    return [f"{stem}_N.png", f"{stem}_ORM.png"]


def world_xy(n, feet):
    u = (np.arange(n, dtype=np.float32) + 0.5) * (feet / n)
    return np.meshgrid(u, u)


def to_tile(field, n):
    """A field repeating over the 60 texels a cell shows (n * 60 / 64 pixels) laid on an n x n tile map, its texel 2 at
    the field's origin."""
    tpx = n // 64
    p = SHOWN * tpx
    idx = (np.arange(n) - 2 * tpx) % p
    return field[np.ix_(idx, idx)]


def domes(n, ppf, count, radius_ft, seed, density=None, flat=0.45, embed=0.5, rng_rough=(0.72, 0.82)):
    """Rounded lumps on the ground (stones, tussocks) on a map repeating at its edges: returns (height above the
    ground, roughness, mask). Each is a flattish dome with an irregular outline (`radius_ft` (median, spread)
    lognormal), placed where `density` (0..1) lets it."""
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
        p1, p2 = rng.random(2) * 2 * np.pi
        edge = 1.0 + 0.12 * np.sin(3 * ang + p1) + 0.07 * np.sin(5 * ang + p2)
        q = (lx / a) ** 2 + (ly / b) ** 2
        q = q / (edge * edge)
        rho = np.sqrt(q)
        dome = pg.smoothstep(1.0, 1.0 - flat, rho) * (1.0 - 0.3 * q)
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


def voronoi(n, count, seed, jitter=1.0):
    """A Voronoi partition of an n x n map repeating at its edges, one seed in each cell of a `count` grid, jittered:
    (nearest seed's distance, second nearest's, the nearest seed's index, its offsets dx and dy from the pixel), in
    pixels."""
    rng = np.random.default_rng(seed)
    g = max(2, int(round(np.sqrt(count))))
    cell = n / g
    sx = (np.arange(g)[None, :] + 0.5 + jitter * (rng.random((g, g)) - 0.5)) * cell
    sy = (np.arange(g)[:, None] + 0.5 + jitter * (rng.random((g, g)) - 0.5)) * cell
    u = np.arange(n, dtype=np.float32) + 0.5
    xx, yy = np.meshgrid(u, u)
    cx = np.floor(xx / cell).astype(np.int32)
    cy = np.floor(yy / cell).astype(np.int32)
    f1 = np.full((n, n), 1e9, np.float32)
    f2 = np.full((n, n), 1e9, np.float32)
    idx = np.zeros((n, n), np.int32)
    ox = np.zeros((n, n), np.float32)
    oy = np.zeros((n, n), np.float32)
    for dy in range(-2, 3):
        for dx in range(-2, 3):
            kx, ky = cx + dx, cy + dy
            gx, gy = kx % g, ky % g
            ddx = sx[gy, gx] + (kx - gx) * cell - xx
            ddy = sy[gy, gx] + (ky - gy) * cell - yy
            d = np.hypot(ddx, ddy)
            nearer = d < f1
            f2 = np.where(nearer, f1, np.minimum(f2, d))
            f1 = np.where(nearer, d, f1)
            idx = np.where(nearer, gy * g + gx, idx)
            ox = np.where(nearer, ddx, ox)
            oy = np.where(nearer, ddy, oy)
    return f1, f2, idx, ox, oy


def facets(n, ppf, count, seed, slope, rise, crack_ft, crack_depth, jitter=1.0):
    """Broken stone: each Voronoi cell a tilted face (`slope` the deviation of its gradient, `rise` of its height, in
    feet), parted by cracks `crack_ft` wide and `crack_depth` deep. Returns (height, crack mask)."""
    f1, f2, idx, ox, oy = voronoi(n, count, seed, jitter)
    rng = np.random.default_rng(seed + 1)
    k = idx.max() + 1
    gx = rng.normal(0.0, slope, k).astype(np.float32)[idx]
    gy = rng.normal(0.0, slope, k).astype(np.float32)[idx]
    z = rng.normal(0.0, rise, k).astype(np.float32)[idx]
    face = z - (gx * ox + gy * oy) / ppf
    gap = (f2 - f1) * 0.5 / ppf  # feet to the cell's edge
    # The crack's floor follows the ground about it, so the faces either side meet it without a step.
    r = max(1, int(round(1.5 * crack_ft * ppf)))
    floor = pg.box_blur(face, r, True) - crack_depth
    crack = pg.smoothstep(crack_ft, 0.0, gap)
    # Edges eased over a few cracks' widths, so the blocks read as worn stone, not cut tiles.
    ease = pg.smoothstep(3.0 * crack_ft, crack_ft, gap)
    h = face - 0.3 * crack_depth * ease
    h = h * (1.0 - crack) + floor * crack
    return h, crack


def warp(p, field_cells, warp_cells, amount, seed, octaves=4):
    """Domain-warped tileable fbm on a p x p map, zero mean and unit deviation: `amount` the warp in pixels."""
    u = np.arange(p, dtype=np.float32)
    xx, yy = np.meshgrid(u, u)
    wx = unit(pg.fbm(p, p, warp_cells, warp_cells, 3, seed + 1)) * amount
    wy = unit(pg.fbm(p, p, warp_cells, warp_cells, 3, seed + 2)) * amount
    f = pg.fbm(p, p, field_cells, field_cells, octaves, seed)
    return unit(sample(f, xx + wx, yy + wy))


def sample(f, x, y):
    """`f` (repeating at its edges) read bilinearly at pixel coordinates x, y."""
    h, w = f.shape
    x0, y0 = np.floor(x), np.floor(y)
    tx, ty = x - x0, y - y0
    x0 = x0.astype(np.int32) % w
    y0 = y0.astype(np.int32) % h
    x1, y1 = (x0 + 1) % w, (y0 + 1) % h
    a = f[y0, x0] * (1 - tx) + f[y0, x1] * tx
    b = f[y1, x0] * (1 - tx) + f[y1, x1] * tx
    return a * (1 - ty) + b * ty


def ground(name, preset, maps=None, kind=None, texture=None, feet=None, **layer):
    """A terrain rule by surface kind or texture stem pattern. With `maps`, `feet` makes them world space (repeating
    every `feet` along X and Z), else tile space. Every mapped rule names its space, so a later tile rule never
    inherits an earlier world rule's."""
    target = {"scope": "terrain", "track": TRACK}
    if kind:
        target["surfaceKind"] = kind
    if texture:
        target["texture"] = texture
    out = {"name": f"{TRACK} ground: {name}", "target": target, "layer": {"preset": preset}}
    out["layer"].update(layer)
    if maps:
        out["layer"]["autoSynthesize"] = False
        out["layer"]["normalMap"] = f"maps/{maps}_N.png"
        out["layer"]["ormMap"] = f"maps/{maps}_ORM.png"
        out["layer"]["mapSpace"] = "world" if feet else "tile"
        if feet:
            out["layer"]["mapFeet"] = feet
    return out


def crushed(n=512, feet=16.0):
    """The quarry floor (gravel): crushed rock, angular stones from a quarter inch to a few inches packed in fines,
    the larger stones close in some places and sparse in others, each a few broken faces."""
    ppf = n / feet
    dens = pg.smoothstep(-1.2, 1.0, wnoise(n, 4, 3, 401))
    base = 0.04 * wnoise(n, 3, 3, 402) + 0.008 * wnoise(n, 16, 2, 403)
    h = base.copy()
    stone = np.zeros((n, n), np.float32)
    rough = np.full((n, n), 0.9, np.float32)
    # Each Voronoi cell may hold a stone: a broken, tilted face standing above the fines, narrowing to its edges.
    for count, size_ft, keep, seed in ((900, 0.5, 0.55, 404), (5000, 0.22, 0.6, 405), (16000, 0.12, 0.5, 406)):
        f1, f2, idx, ox, oy = voronoi(n, count, seed)
        rng = np.random.default_rng(seed + 1)
        k = idx.max() + 1
        on = (rng.random(k) < keep).astype(np.float32)[idx]
        if count == 900:
            on *= (rng.random(k) < 0.25 + 0.75 * dens.ravel()[rng.integers(0, n * n, k)]).astype(np.float32)[idx]
        gx = rng.normal(0.0, 0.35, k).astype(np.float32)[idx]
        gy = rng.normal(0.0, 0.35, k).astype(np.float32)[idx]
        top = (0.35 + 0.25 * rng.random(k)).astype(np.float32)[idx] * size_ft
        gap = (f2 - f1) * 0.5 / ppf
        body = pg.smoothstep(0.02, 0.02 + 0.25 * size_ft, gap) * on
        face = top - (gx * ox + gy * oy) / ppf * 0.5 + 0.004 * wnoise(n, 96, 1, seed + 2)
        lifted = base + np.maximum(face, 0.0) * body
        win = lifted > h
        h = np.where(win, lifted, h)
        stone = np.maximum(stone, body)
        rough = np.where(win & (body > 0.5), (0.74 + 0.1 * rng.random(k)).astype(np.float32)[idx], rough)
    ao = cavity_ao(h, 4, 0.06, 0.45, floor=0.5)
    return save_ground("CRUSH", h, ao, rough, ppf, relief=1.0)


def plates(n=512, feet=16.0):
    """The quarry's dried mud and broken rock plates (dirt): the crust split into small plates a foot or so across
    by fine cracks, open in places and closed in others, the plates' rims curled up a little, a few angular stones
    set in it. The broader cracks the art paints are left to the art."""
    ppf = n / feet
    f1, f2, idx, ox, oy = voronoi(n, 196, 501, jitter=1.0)
    gap = (f2 - f1) * 0.5 / ppf
    rng = np.random.default_rng(502)
    k = idx.max() + 1
    tilt_x = rng.normal(0.0, 0.025, k).astype(np.float32)[idx]
    tilt_y = rng.normal(0.0, 0.025, k).astype(np.float32)[idx]
    z = rng.normal(0.0, 0.008, k).astype(np.float32)[idx]
    plate_h = z - (tilt_x * ox + tilt_y * oy) / ppf
    open_ = pg.smoothstep(-0.6, 0.8, wnoise(n, 6, 2, 503))
    curl = 0.012 * pg.smoothstep(0.35, 0.04, gap) * open_
    crack = pg.smoothstep(0.035, 0.0, gap) * open_
    floor = pg.box_blur(plate_h, 2, True) - 0.035
    h = plate_h + curl
    h = h * (1.0 - crack) + floor * crack
    h += 0.004 * wnoise(n, 64, 2, 505) + 0.025 * wnoise(n, 3, 3, 506)
    # A few angular stones worked up through the crust.
    g1, g2, gi, gx_, gy_ = voronoi(n, 3000, 507)
    rs = np.random.default_rng(508)
    kk = gi.max() + 1
    on = (rs.random(kk) < 0.12).astype(np.float32)[gi] * pg.smoothstep(-0.3, 1.2, wnoise(n, 5, 2, 509))
    body = pg.smoothstep(0.01, 0.06, (g2 - g1) * 0.5 / ppf) * on
    top = (0.03 + 0.03 * rs.random(kk)).astype(np.float32)[gi]
    tilt = (rs.normal(0, 0.3, kk).astype(np.float32)[gi] * gx_ + rs.normal(0, 0.3, kk).astype(np.float32)[gi] * gy_) / ppf
    h = np.maximum(h, h + np.maximum(top - 0.5 * tilt, 0.0) * body)
    ao = np.minimum(cavity_ao(h, 3, 0.04, 0.35, floor=0.5), 1.0 - 0.2 * crack)
    rough = 0.82 + 0.03 * wnoise(n, 6, 2, 510) + 0.1 * crack - 0.06 * body
    return save_ground("PLATES", h, ao, rough, ppf, relief=1.5)


def quarry_face(n=512):
    """The quarry walls (rock, a tile map): layered rock weathered back into ledges along its beds, which run across
    the tile as the art's do, broken by a few long joints, the faces lumpy and pitted, grit and fines on the ledges."""
    tpx = n // 64
    p = SHOWN * tpx
    ppf = p / CELL_FT
    # Beds: lumps stretched along x, a few to ten feet long and a couple of feet deep, warped so they waver.
    u = np.arange(p, dtype=np.float32)
    xx, yy = np.meshgrid(u, u)
    wx = unit(pg.fbm(p, p, 3, 3, 3, 601)) * 14.0
    wy = unit(pg.fbm(p, p, 3, 3, 3, 602)) * 20.0
    beds = unit(sample(pg.fbm(p, p, 3, 10, 4, 603), xx + wx, yy + wy))
    body = 0.3 * beds + 0.12 * warp(p, 6, 4, 14.0, 604, 3)
    # Ledges: the rock steps back along its beds, each step a short steep face.
    t = body / 0.14
    ledge = (np.floor(t) + pg.smoothstep(0.6, 1.0, t - np.floor(t))) * 0.14
    h = 0.5 * body + 0.5 * ledge
    # A few long joints across the beds, open where the rock has weathered.
    blk, jcrack = facets(p, ppf, 16, 605, slope=0.08, rise=0.06, crack_ft=0.12, crack_depth=0.12)
    open_ = pg.smoothstep(-0.3, 0.9, unit(pg.fbm(p, p, 4, 4, 2, 606)))
    h += blk * open_ * 0.7
    crack = jcrack * open_
    # Pitted faces and grit.
    h += 0.02 * unit(pg.fbm(p, p, 24, 40, 3, 607)) + 0.006 * unit(pg.fbm(p, p, 120, 120, 2, 608))
    lowness = pg.box_blur(h, 6, True) - h
    fines = pg.smoothstep(0.03, 0.1, lowness)
    grit, _, _ = domes(p, ppf, 900, (0.08, 0.4), 609, np.clip(fines + 0.1, 0, 1), flat=0.6, embed=0.5)
    h = h + 0.8 * grit
    ao = np.minimum(cavity_ao(h, 5, 0.15, 0.4, floor=0.5), 1.0 - 0.15 * crack)
    rough = 0.82 + 0.03 * unit(pg.fbm(p, p, 6, 6, 2, 610)) + 0.08 * np.maximum(fines, crack)
    return save_ground("QFACE", to_tile(h, n), to_tile(ao, n), to_tile(rough, n), ppf, wrap=False, relief=1.2)


def manifest():
    rules = []
    for i in range(1, 5):
        rules.append(rule(f"Checkpoint pillar {i}: stratified quarry stone, steel-framed number plaque, spray mark",
                          f"QUROK{i}", "rock", "QUROK", roughness=0.86, metallic=0.0, normalStrength=1.1, aoStrength=0.85,
                          wetRoughness=0.4, wetDarken=0.28))
    rules += [
        rule("Site office trailer: ribbed painted siding, windows, doors, louvered vent", "CTRAILR", "painted-metal", "CTRAILR",
             roughness=0.42, metallic=0.4, clearcoat=0.15, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.35, wetDarken=0.08),
        rule("Hockey goal: enamel tubes with chrome bands, nylon net", "HPOST3", "painted-metal", roughness=0.3, metallic=0.25,
             clearcoat=0.6, clearcoatRoughness=0.08, normalStrength=0.0, aoStrength=0.4, wetRoughness=0.4, wetDarken=0.04,
             autoSynthesize=False, regions=[
                 dict(rect=[0.219, 0.0, 0.25, 0.125], **CHROME), dict(rect=[0.742, 0.0, 0.773, 0.125], **CHROME),
                 dict(rect=[0.0, 0.434, 0.121, 0.469], **CHROME), dict(rect=[0.875, 0.434, 1.0, 0.469], **CHROME),
                 {"rect": [0.121, 0.125, 0.875, 1.0], "preset": "fabric", "roughness": 0.88, "metallic": 0.0, "clearcoat": 0.0}]),
        rule("Hockey puck: vulcanized rubber, the printed face flat", "HPUCK", "rubber", roughness=0.72, metallic=0.0, clearcoat=0.0,
             normalStrength=0.0, aoStrength=0.4, wetRoughness=0.45, wetDarken=0.12, autoSynthesize=False,
             regions=[{"rect": [0.0, 0.75, 1.0, 1.0], "roughness": 0.84}]),
    ]
    # The ground. Later rules win: surface kinds first, then texture patterns.
    gravel = dict(roughness=0.88, normalStrength=0.65, aoStrength=0.85, wetRoughness=0.34, wetDarken=0.28)
    mud = dict(roughness=0.84, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.26, wetDarken=0.34)
    rock = dict(roughness=0.84, normalStrength=1.0, aoStrength=0.9, wetRoughness=0.3, wetDarken=0.28)
    rules += [
        ground("gravel (the quarry floor's crushed rock)", "rock", "CRUSH", kind="gravel", feet=16, **gravel),
        ground("dirt (dried mud and broken rock plates)", "dirt", "PLATES", kind="dirt", feet=16, **mud),
        ground("rock (the quarry walls)", "rock", "QFACE", kind="rock", **rock),
        ground("cement", "concrete", kind="cement", roughness=0.82, normalStrength=0.85, wetRoughness=0.32,
               wetDarken=0.24),
        ground("rock outcrops in the gravel (RQ8SR)", "rock", "QFACE", texture="RQ8SR*", **rock),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Rock Quarry Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the stock track Rock Quarry: stratified stone checkpoint "
        "pillars with steel-framed plaques, the ribbed site office trailer with its windows and doors, the hockey goal and "
        "puck, and the ground: crushed rock on the quarry floor, dried mud and broken rock plates on the course, bedded "
        "quarry rock on the walls and outcrops, and concrete. Maps are generated by generate.py from math and seeded "
        "noise; contains zero copyrighted game data.",
        "priority": 20,
        "rules": rules,
    }
    with open(os.path.join(HERE, "pack.json"), "w", encoding="utf-8") as f:
        json.dump(out, f, indent=2)
        f.write("\n")


def main():
    os.makedirs(MAPS, exist_ok=True)
    for f in os.listdir(MAPS):
        os.remove(os.path.join(MAPS, f))
    qurok()
    ctrailr()
    crushed()
    plates()
    quarry_face()
    manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
