#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track Alaska (ALASKA.SIT, ALASKA.POD).

The five checkpoint totem poles (weathered cedar, a stone number slab, a stone cap and a painted wing tip) and the
pine tree card. The start gantry is in stock-track-shared-pbr.

The ground (ALASKA.TEX, 64x64 tiles on 32 ft cells, of which a cell shows the middle 60 texels):
  - the tundra (AK8TRN00 and the other grass tiles, most of the world, and the grass of no ground kind): tussocks of
    sedge over damp moss, a world-space map;
  - the course (the dirt tiles: the AK8TRN and AK8TR~ loop, its corners and verges): churned mud with tire tracks
    pressed in every way, clods, damp smoother hollows and a few stones, world space;
  - the rock (the 8TRRRR mosaic, rock all over): weathered bedrock, lumpy and broken into ledges by uneven joints,
    rubble in the hollows, a tile-space map, so it lies on the steep mounds too and turns with the tiles. The rock
    tiles that draw grass over part of them (8TNNGC, 8TRWA, AK8STN, AK8VRT) keep the relief drawn from their colours,
    which follows the painted grass and rock, as one map a tile cannot.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the rectangles were measured by eye on the stock textures, in their own pixels, origin at the top
left. The carved and painted totem figures keep only a gentle wood grain (no relief that follows the carving), and the
painted number stays flat.

    python3 assets/materials/alaska-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "ALASKA"

# ---------------------------------------------------------------------------------------------------------------------
# Helpers (stock pixels throughout)


def plate(s, x0, y0, x1, y1, bevel=1.5):
    d = np.minimum(np.minimum(s.xx - x0, x1 - s.xx), np.minimum(s.yy - y0, y1 - s.yy))
    return pg.smoothstep(0.0, bevel, d)


def cavity(s, radius=2.0, amount=1.6, floor=0.4, wrap=False):
    r = max(1, int(round(radius * s.size / s.ref)))
    blur = pg.box_blur(s.height, r, wrap)
    s.ao *= np.clip(1.0 - np.maximum(blur - s.height, 0.0) * amount, floor, 1.0)


def grain(s, cells, amp, seed, octaves=3):
    return (s.noise(cells, octaves, seed) - 0.5) * amp


def cedar(s, box, seed, vertical=True, amp=0.3, calm=None):
    """Weathered cedar: deep checks and fibres along the grain, a silvery dry sheen."""
    m = s.rect(*box)
    if vertical:
        fib = pg.fbm(s.size, s.h, 36, 3, 3, seed)
        checks = pg.fbm(s.size, s.h, 14, 2, 2, seed + 1)
    else:
        fib = pg.fbm(s.size, s.h, 3, 36, 3, seed)
        checks = pg.fbm(s.size, s.h, 2, 14, 2, seed + 1)
    cut = pg.smoothstep(0.62, 0.72, checks)
    h = amp * (fib - 0.5) - 0.25 * cut + grain(s, 8, 0.08, seed + 2)
    if calm is not None:
        h *= 1.0 - 0.75 * calm
        cut = cut * (1.0 - calm)
    s.paint(m, rough=0.82 + (fib - 0.5) * 0.1 + 0.06 * cut, metal=0.0, cc=0.0, ao=1.0 - 0.3 * cut, height=h)


def slab(s, box, seed, calm=None):
    """A dressed stone slab: chamfered edges, fine pitting, a calm middle where the number is painted."""
    m = s.rect(*box)
    n = s.noise(10, 3, seed)
    h = 0.3 * plate(s, *box, 2.5) + 0.12 * (n - 0.5) + 0.05 * (s.noise(40, 2, seed + 1) - 0.5)
    if calm is not None:
        h = h * (1.0 - 0.7 * calm) + 0.3 * 0.7 * calm
    s.paint(m, rough=0.84 + (n - 0.5) * 0.06, metal=0.0, cc=0.0, ao=1.0, height=h)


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


def totem(size=256):
    """Shared by AK8BAN1 to AK8BAN5 (one layout, a different number on the slab)."""
    s = pg.Surface(size, 256, rough=0.85)
    figures = s.rect(44, 0, 84, 128, 3.0)  # the carved and painted column: grain only, gently
    wings = s.rect(2, 8, 124, 34, 2.0)
    cedar(s, (0, 0, 127, 128), 11, calm=np.maximum(figures, wings))
    cedar(s, (128, 0, 256, 128), 12)
    slab(s, (0, 133, 42, 176), 13, calm=s.ellipse(21, 154, 13, 15, 0.3))
    slab(s, (45, 133, 68, 156), 14)
    cedar(s, (0, 177, 40, 217), 15, vertical=False, amp=0.16, calm=s.rect(0, 186, 40, 207, 2.0))
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "AK8BAN", strength=2.4)


def pine(size=256):
    """The pine card: needle clumps catching light, a darker interior toward the trunk, ridged bark below."""
    s = pg.Surface(size, 256, rough=0.8)
    crown = s.rect(6, 10, 82, 224, 3.0)
    clumps = pg.fbm(size, size, 34, 34, 2, 21)
    tiers = 0.5 + 0.5 * np.sin(s.yy * 2 * np.pi / 9.0 + clumps * 3.0)
    inner = pg.smoothstep(26.0, 4.0, np.abs(s.xx - 37.0))
    s.paint(crown, rough=0.78 + (clumps - 0.5) * 0.1, metal=0.0, cc=0.0, ao=1.0 - 0.22 * inner,
            height=0.3 * (clumps - 0.5) + 0.06 * tiers)
    trunk = s.rect(31, 218, 43, 254, 1.0)
    bark = pg.fbm(size, size, 40, 3, 2, 22)
    s.paint(trunk, rough=0.9, ao=0.9, height=0.2 * pg.cylinder((s.xx - 37.0) / 6.0) + 0.2 * (bark - 0.5))
    cavity(s, 2.0, 1.2)
    return s.save(MAPS, "AK8PINE", strength=2.0)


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


def tussocks(n, ppf, count, radius_ft, height_ft, seed, density=None, blade_ft=0.12):
    """Sedge tussocks on a map repeating at its edges: each a rounded clump (`radius_ft` (median, spread) lognormal,
    `height_ft` its height over its radius), its blades fanning out from the crown and splaying ragged at the edge.
    Returns (height, mask)."""
    rng = np.random.default_rng(seed)
    top = np.zeros((n, n), np.float32)
    jit = 2.5 * unit(pg.fbm(n, n, n // 6, n // 6, 2, seed + 1))  # blades bent and bunched
    placed = tries = 0
    while placed < count and tries < count * 20:
        tries += 1
        cx, cy = rng.random(2) * n
        if density is not None and rng.random() > density[int(cy) % n, int(cx) % n]:
            continue
        r_ft = float(np.clip(radius_ft[0] * np.exp(rng.normal(0.0, radius_ft[1])), radius_ft[0] * 0.4, radius_ft[0] * 2.5))
        r = r_ft * ppf
        ext = int(np.ceil(r * 1.35)) + 2
        icx, icy = int(np.floor(cx)), int(np.floor(cy))
        ys = np.arange(icy - ext, icy + ext + 1)
        xs = np.arange(icx - ext, icx + ext + 1)
        gx, gy = np.meshgrid(xs + 0.5 - cx, ys + 0.5 - cy)
        ang = np.arctan2(gy, gx)
        d = np.hypot(gx, gy) / r
        k = max(8, int(round(2 * np.pi * r_ft / blade_ft)))
        ph = rng.random(3) * 2 * np.pi
        iy, ix = np.ix_(ys % n, xs % n)
        blades = 0.5 + 0.5 * np.cos(k * ang + 1.5 * np.sin(3 * ang + ph[0]) + 4.0 * d + jit[iy, ix])
        ragged = 1.0 + 0.18 * (blades - 0.5) + 0.08 * np.sin(5 * ang + ph[1])
        rho = d / ragged
        crown = np.clip(1.0 - rho * rho, 0.0, 1.0) ** 0.6
        h = r_ft * height_ft * crown * (0.8 + 0.2 * blades + 0.1 * np.sin(2 * ang + ph[2]))
        top[iy, ix] = np.maximum(top[iy, ix], h.astype(np.float32))
        placed += 1
    return top, pg.smoothstep(0.0, 0.03, top)


def tundra(n=256, feet=8.0):
    """The tundra: sedge tussocks a foot or two across and several inches high, close in places and sparse in others,
    their blades fanning out over damp moss that lies lower between them."""
    ppf = n / feet
    dens = np.clip(0.2 + 0.8 * pg.smoothstep(-1.0, 1.0, wnoise(n, 2, 3, 101)), 0.0, 1.0)
    base = 0.04 * wnoise(n, 2, 3, 102) + 0.012 * wnoise(n, 6, 2, 103)
    big, bmask = tussocks(n, ppf, 65, (0.5, 0.3), 0.55, 104, dens)
    small, smask = tussocks(n, ppf, 175, (0.2, 0.3), 0.6, 105, dens, blade_ft=0.09)
    top = np.maximum(big, small)
    tmask = np.maximum(bmask, smask)
    moss = 0.006 * wnoise(n, 32, 2, 106) + 0.004 * wnoise(n, 80, 1, 107)
    form = base + top
    h = form + moss * (1.0 - tmask)
    ao = cavity_ao(form, 8, 0.12, 0.5, floor=0.45)
    rough = 0.92 + 0.03 * tmask - 0.08 * (1.0 - tmask) * pg.smoothstep(0.0, -0.08, base)
    return save_ground("TUNDRA", h, ao, rough, ppf, relief=1.3)


def periodic1(samples, cells, seed):
    """1D noise repeating over `samples`, zero mean and unit deviation."""
    return unit(pg.fbm(samples, 2, cells, 2, 3, seed)[0])


def tire_paths(n, feet, paths, seed, lug_depth=0.5):
    """Tire tracks on a world map, each a wandering path right across the repeat: `(p, q)` its direction in whole
    repeats (so it closes on itself and tiles), offset, wander (feet), width, depth, lug pitch, age (feet). Pressed into
    the mud with the staggered chevron lugs of a monster truck tread, the mud squeezed up along both edges, older
    tracks slumped, and stretches smoothed over by later passes. Returns (dig, berm, mask)."""
    xx, yy = world_xy(n, feet)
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
        wear = pg.smoothstep(-0.9, 0.6, periodic1(1024, 3, seed + 7 * k)[at])
        half = width * 0.5
        bottom = pg.smoothstep(half + 0.25, half - 0.25, np.abs(across)) * wear
        pitch = per / max(1, round(per / pitch))
        stagger = 0.5 * pg.smoothstep(-0.15, 0.15, across)
        lug_phase = a / pitch + 0.35 * np.abs(across) / half + stagger
        lug = pg.smoothstep(0.3, 0.8, 0.5 + 0.5 * np.cos(2 * np.pi * lug_phase))
        lug *= pg.smoothstep(half, half - 0.3, np.abs(across)) * pg.smoothstep(0.05, 0.35, np.abs(across))
        crumble = pg.smoothstep(-1.4, 0.4, wnoise(n, 24, 2, seed + 7 * k + 1))
        d = -(depth + lug_depth * depth * lug * crumble) * bottom
        b = 0.45 * depth * np.exp(-(((np.abs(across) - half - 0.35) / 0.35) ** 2)) * wear
        blur = int(round(age * ppf))
        if blur > 0:
            d, b, bottom = (pg.box_blur(v, blur, True) for v in (d, b, bottom))
        dig = np.minimum(dig, d)
        berm = np.maximum(berm, b)
        mask = np.maximum(mask, bottom)
    return dig, berm * (1.0 - mask), mask


def mud(n=512, feet=32.0):
    """The course: soft dark mud churned by the trucks, crossed by tire tracks every way (they cannot follow a course
    they do not know), the mud squeezed up beside them and thrown about in clods, the low places damp and smoother,
    a few stones worked up."""
    ppf = n / feet
    rng = np.random.default_rng(201)
    paths = []
    ages = (0.12, 0.0, 0.08, 0.2, 0.0, 0.15, 0.06, 0.1)
    dirs = ((1, 0), (0, 1), (1, 0), (0, 1), (1, 1), (1, -1), (2, 1), (1, -2))
    for i, d in enumerate(dirs):
        paths.append((d, rng.random() * feet, 0.6 + rng.random() * 1.0, 3.2 + rng.random() * 0.6,
                      0.08 + rng.random() * 0.06, 0.62 + rng.random() * 0.12, ages[i]))
    dig, berm, mask = tire_paths(n, feet, paths, 202, lug_depth=0.25)
    swell = 0.08 * wnoise(n, 5, 3, 203)
    churn = 0.03 * wnoise(n, 12, 3, 204) + 0.008 * wnoise(n, 48, 2, 205)
    clods, _, cmask = domes(n, ppf, 700, (0.14, 0.45), 206, pg.smoothstep(-0.5, 1.5, wnoise(n, 6, 2, 208)), flat=0.5,
                            embed=0.5)
    form = swell + dig + berm
    h = form + churn + clods
    top, srough, smask = domes(n, ppf, 90, (0.16, 0.4), 207, None, embed=0.35, rng_rough=(0.62, 0.74))
    h = h + top
    low = pg.smoothstep(-0.02, -0.08, swell + 0.6 * dig)
    ao = np.minimum(cavity_ao(form + churn, 4, 0.05, 0.35), cavity_ao(top + clods, 2, 0.03, 0.3))
    rough = 0.88 + 0.04 * pg.smoothstep(0.0, 0.03, berm) + 0.03 * cmask - 0.05 * mask - 0.1 * low
    rough = rough * (1.0 - smask) + srough * smask
    return save_ground("MUD", h, ao, rough, ppf, relief=2.2)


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


def talus(n=512):
    """The rock (a tile map): weathered bedrock and slabs, lumpy and broken into ledges by uneven joints, a few blocks
    tilted out of line, pitted faces, soil and rubble lodged in the low places."""
    tpx = n // 64
    p = SHOWN * tpx
    ppf = p / CELL_FT
    # Lumps of rock a few feet to ten across.
    body = 0.32 * warp(p, 4, 3, 30.0, 301) + 0.1 * warp(p, 10, 6, 12.0, 302, 3)
    # Ledges: the rock steps down where the joints run, softened so the steps are short steep faces.
    t = body / 0.16
    ledge = (np.floor(t) + pg.smoothstep(0.62, 1.0, t - np.floor(t))) * 0.16
    h = 0.55 * body + 0.45 * ledge
    # Blocks tilted out of line, their joints open only where the rock has weathered.
    blk, bcrack = facets(p, ppf, 30, 303, slope=0.12, rise=0.08, crack_ft=0.15, crack_depth=0.1, jitter=1.0)
    open_ = pg.smoothstep(-0.2, 0.9, unit(pg.fbm(p, p, 5, 5, 2, 304)))
    h += blk * open_ * 0.8
    crack = bcrack * open_
    # Pitting and grit on the faces.
    h += 0.02 * unit(pg.fbm(p, p, 30, 30, 3, 305)) + 0.006 * unit(pg.fbm(p, p, 120, 120, 2, 306))
    # Soil and rubble in the hollows.
    lowness = pg.box_blur(h, 6, True) - h
    soil = pg.smoothstep(0.03, 0.1, lowness)
    rubble, _, _ = domes(p, ppf, 900, (0.08, 0.4), 307, np.clip(soil + 0.15, 0, 1), flat=0.6, embed=0.5)
    h = h + rubble * 0.8
    ao = np.minimum(cavity_ao(h, 5, 0.15, 0.4, floor=0.5), 1.0 - 0.12 * crack)
    rough = 0.8 + 0.03 * unit(pg.fbm(p, p, 8, 8, 2, 308)) + 0.08 * np.maximum(soil, crack)
    return save_ground("TALUS", to_tile(h, n), to_tile(ao, n), to_tile(rough, n), ppf, wrap=False, relief=1.2)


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


def manifest():
    rules = []
    for i in range(1, 6):
        rules.append(rule(f"Checkpoint totem pole {i}: weathered cedar, stone number slab and cap, painted wing tip",
                          f"AK8BAN{i}", "wood", "AK8BAN", roughness=0.84, metallic=0.0, normalStrength=1.0, aoStrength=0.85,
                          wetRoughness=0.45, wetDarken=0.32))
    rules += [
        rule("Pine tree card: needle clumps, ridged bark", "AK8PINE", "foliage", "AK8PINE", roughness=0.8, metallic=0.0,
             normalStrength=0.85, aoStrength=0.6, wetRoughness=0.5, wetDarken=0.15),
    ]
    # The ground. Later rules win: surface kinds first, then texture patterns.
    mud = dict(roughness=0.84, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.22, wetDarken=0.36)
    grass = dict(roughness=0.92, normalStrength=0.55, aoStrength=0.8, wetRoughness=0.42, wetDarken=0.22)
    rock = dict(roughness=0.82, normalStrength=1.0, aoStrength=0.9, wetRoughness=0.3, wetDarken=0.3)
    rules += [
        ground("dirt (the course's churned mud)", "dirt", "MUD", kind="dirt", feet=32, **mud),
        ground("grass (sedge tussocks over moss)", "grass", "TUNDRA", kind="grass", feet=8, **grass),
        # Most rock tiles draw grass over part of them, so they keep the relief drawn from their colours, which follows
        # the painted grass and rock; only the 8TRRRR mosaic, rock all over, takes the talus map.
        ground("rock (the tiles of rock and grass)", "rock", kind="rock", roughness=0.86, normalStrength=1.0,
               aoStrength=0.85, wetRoughness=0.3, wetDarken=0.3),
        ground("gravel (the few gravel verges)", "rock", kind="gravel", roughness=0.88, normalStrength=1.0,
               aoStrength=0.85, wetRoughness=0.32, wetDarken=0.28),
        ground("default (the grass tiles of no ground kind)", "grass", "TUNDRA", kind="default", feet=8, **grass),
        ground("the rock mosaic (8TRRRR): broken talus", "rock", "TALUS", texture="8TRRRR*", **rock),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Alaska Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the stock track Alaska: the checkpoint totem poles in "
        "weathered cedar with dressed stone number slabs, the pine tree card, and the ground: sedge tussocks over moss on "
        "the tundra, the course's churned mud crossed by tire tracks, and broken talus on the rock. Maps are generated by "
        "generate.py from math and seeded noise; contains zero copyrighted game data.",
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
    totem()
    pine()
    tundra()
    mud()
    talus()
    manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
