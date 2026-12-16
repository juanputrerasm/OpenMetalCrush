#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track Aztec Valley (AZTEC.SIT, AZTEC.POD).

The carved sandstone checkpoint gates (two layouts of relief panels and glyph blocks) and the temple stone of the
serpent head and the standing statue, plus scalar materials for the jungle ferns. The shared broadleaf trees and start
gantry are in stock-track-shared-pbr.

The ground: world maps for the valley's turf (A2GR100 and the course's grassy verges, 16 ft), the dry scrub patches
(A2TSRF, 16 ft) and the course's damp earth with its tire tracks (the AZ8CR tiles of kind dirt, 32 ft); tile maps for
the temple masonry the heightfield builds the pyramids from: the grey blocks (AZ8BB00), the stair flights (AZ8PY00)
and the dressed wall courses (AZ8NW00), their joints measured by eye on the stock tiles. The cobbles, the plaza's flags,
the stone and grass edges and the carved temple walls keep the relief drawn from their own art: a map would replace it,
and their stones are too irregular to trace.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the panel rectangles were measured by eye on the stock textures, in their own pixels, origin at the
top left. The carvings themselves are left to the stock art: the maps give weathered stone, panel edges and the joints
between blocks, never relief that follows a carved figure or face.

    python3 assets/materials/aztec-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "AZTEC"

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


def stone(s, box, seed, amp=0.22, chamfer=3.0):
    """Weathered carved sandstone or limestone: soft erosion, pitting, a worn chamfer round the block."""
    m = s.rect(*box)
    n = s.noise(9, 4, seed)
    pits = s.noise(48, 2, seed + 1)
    h = amp * (n - 0.5) + 0.06 * (pits - 0.5) + (0.3 * plate(s, *box, chamfer) if chamfer else 0.0)
    s.paint(m, rough=0.86 + (n - 0.5) * 0.08, metal=0.0, cc=0.0, ao=1.0, height=h)


def joints(s, box, xs, ys, depth=0.3, width=1.0):
    """Sunk joints between carved blocks along the given lines inside `box`."""
    m = s.rect(*box)
    for x in xs:
        s.height -= m * depth * pg.seam(np.abs(s.xx - x), width)
    for y in ys:
        s.height -= m * depth * pg.seam(np.abs(s.yy - y), width)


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


def terrain(kind, preset, **layer):
    out = {"name": f"{TRACK} terrain ({kind})", "target": {"scope": "terrain", "track": TRACK, "surfaceKind": kind},
           "layer": {"preset": preset}}
    out["layer"].update(layer)
    return out


# ---------------------------------------------------------------------------------------------------------------------


def gate(stem, panels, glyphs, seed, size=256):
    """A checkpoint gate sheet: carved panels (chamfered blocks) and a glyph-block panel with joints between glyphs."""
    s = pg.Surface(size, 256, rough=0.86)
    for i, box in enumerate(panels):
        stone(s, box, seed + i)
    box, xs, ys = glyphs
    stone(s, box, seed + 20)
    joints(s, box, xs, ys, depth=0.2, width=1.1)
    cavity(s, 2.5, 1.6)
    return s.save(MAPS, stem, strength=2.5)


def temple_stone(size=256):
    """Shared by the serpent head and the statue: weathered stone over the whole sheet (no carving relief)."""
    s = pg.Surface(size, 256, rough=0.86)
    stone(s, (0, 0, 256, 256), 41, amp=0.3, chamfer=0.0)
    s.height += grain(s, 20, 0.1, 42)
    cavity(s, 2.5, 1.5)
    return s.save(MAPS, "AZSTONE", strength=2.4)


# ---------------------------------------------------------------------------------------------------------------------
# The ground: world maps for the grass, the scrub and the course's mud, and tile maps for the temple masonry.

CELL_FT = 32.0
SHOWN = 60  # texels of a tile a cell shows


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


def sstep(e0, e1, x):
    """Smoothstep whose edges may be arrays."""
    t = np.clip((x - e0) / (e1 - e0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def unit(f):
    f = f - f.mean()
    return f / (f.std() + 1e-9)


def wnoise(n, cells, octaves, seed):
    """Tileable fbm on an n x n world map, zero mean and unit deviation."""
    return unit(pg.fbm(n, n, cells, cells, octaves, seed))


def wrap_d(a, period=1.0):
    """The nearest copy of an offset on a map repeating every `period`."""
    return (a + 0.5 * period) % period - 0.5 * period


def cavity_ao(height, radius, depth, amount, wrap=True, floor=0.3):
    """Occlusion where the ground lies below its surroundings (`radius` map pixels): `amount` at `depth` feet down."""
    blur = pg.box_blur(height, radius, wrap)
    return np.clip(1.0 - amount * np.clip((blur - height) / depth, 0.0, 1.0), floor, 1.0)


def save_ground(stem, height, ao, rough, ppf, wrap=True, relief=1.0, metal=None):
    """`<stem>_N.png` at `relief` times the true slope (`ppf` map pixels a foot; pbrgen's Scharr step spans two
    pixels) and `<stem>_ORM.png` (no clear coat). Stones an inch or two high and tracks an inch deep would barely shade
    at game distance under the painted art, so the ground's maps lean their slopes up. Occlusion, roughness and metal go
    in 1/127 steps, finer than shows under the art, which keeps the maps small."""
    os.makedirs(MAPS, exist_ok=True)
    pg.save_rgba(os.path.join(MAPS, f"{stem}_N.png"), pg.height_to_normal(height, 0.5 * ppf * relief, wrap))
    zero = np.zeros_like(ao)
    step = lambda v: np.round(np.clip(v, 0.0, 1.0) * 127.0) / 127.0  # noqa: E731
    pg.save_rgba(os.path.join(MAPS, f"{stem}_ORM.png"),
                 pg.pack_orm(step(ao), step(rough), zero if metal is None else step(metal), zero))
    return [f"{stem}_N.png", f"{stem}_ORM.png"]


def world_xy(n, feet):
    u = (np.arange(n, dtype=np.float32) + 0.5) * (feet / n)
    return np.meshgrid(u, u)


def stones(n, ppf, count, radius_ft, seed, density=None, flat=0.45, embed=0.5, wrap=True, rng_rough=(0.72, 0.82)):
    """Stones set in the ground: returns (height above the ground, roughness, mask). Each is a flattish dome with an
    irregular outline (`radius_ft` (median, spread) lognormal), placed where `density` (0..1) lets it."""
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
        if wrap:
            iy, ix = np.ix_(ys % n, xs % n)
        else:
            keep_y, keep_x = (ys >= 0) & (ys < n), (xs >= 0) & (xs < n)
            h = h[np.ix_(keep_y, keep_x)]
            iy, ix = np.ix_(ys[keep_y], xs[keep_x])
        cur = top[iy, ix]
        win = h > cur
        top[iy, ix] = np.where(win, h, cur)
        rough[iy, ix] = np.where(win, rng_rough[0] + (rng_rough[1] - rng_rough[0]) * rng.random(), rough[iy, ix])
        placed += 1
    mask = (top > 0.0).astype(np.float32)
    return np.maximum(top, 0.0), rough, mask


def rocks(n, ppf, count, radius_ft, seed, rise=0.5, rng_rough=(0.74, 0.86), into=None):
    """Angular rocks dropped on a world map one by one, each a convex block: a tilted top cut by five to eight
    faces sloping down to the ground, so it has sharp edges and facets, `radius_ft` (median, spread) lognormal and
    `rise` of its radius high. Laid over `into` (height, roughness) where they stand above it. Returns (height,
    roughness, mask of rock)."""
    rng = np.random.default_rng(seed)
    top, rough = (np.zeros((n, n), np.float32), np.full((n, n), 0.93, np.float32)) if into is None else into
    top, rough = top.copy(), rough.copy()
    mask = np.zeros((n, n), np.float32)
    for _ in range(count):
        cx, cy = rng.random(2) * n
        r_ft = float(np.clip(radius_ft[0] * np.exp(rng.normal(0.0, radius_ft[1])), max(radius_ft[0] * 0.4, 1.5 / ppf),
                             radius_ft[0] * 3.0))
        r = r_ft * ppf
        hgt = r_ft * rise * (0.7 + 0.6 * rng.random())
        ext = int(np.ceil(r * 1.25)) + 2
        icx, icy = int(np.floor(cx)), int(np.floor(cy))
        ys = np.arange(icy - ext, icy + ext + 1)
        xs = np.arange(icx - ext, icx + ext + 1)
        gx, gy = np.meshgrid(xs + 0.5 - cx, ys + 0.5 - cy)
        k = int(rng.integers(5, 9))
        ang = np.linspace(0.0, 2 * np.pi, k, endpoint=False) + rng.random() * 2 * np.pi + rng.normal(0.0, 0.25, k)
        h = np.full(gx.shape, hgt, np.float32) + hgt * 0.25 * (rng.normal() * gx + rng.normal() * gy) / r
        for a in ang:
            d = r * (0.75 + 0.35 * rng.random())
            run = r * (0.25 + 0.4 * rng.random())  # how far each face takes to fall the block's height
            h = np.minimum(h, hgt * (d - (gx * np.cos(a) + gy * np.sin(a))) / run)
        iy, ix = np.ix_(ys % n, xs % n)
        cur = top[iy, ix]
        win = h > cur
        top[iy, ix] = np.where(win, h, cur)
        rough[iy, ix] = np.where(win, rng_rough[0] + (rng_rough[1] - rng_rough[0]) * rng.random(), rough[iy, ix])
        mask[iy, ix] = np.maximum(mask[iy, ix], (h > 0.0).astype(np.float32))
    return top, rough, mask


def periodic1(samples, cells, seed):
    """1D noise repeating over `samples`, zero mean and unit deviation."""
    return unit(pg.fbm(samples, 2, cells, 2, 3, seed)[0])


def tire_paths(n, feet, paths, seed):
    """Old tire tracks on a world map, each a wandering path right across the repeat: `(p, q)` its direction in
    whole repeats (so it closes on itself and tiles), offset, wander (feet), width, depth, lug pitch, age (feet).
    Pressed into the ground with the staggered chevron lugs of a monster truck tread, the earth heaped along both
    edges, older tracks slumped, and stretches worn away by later passes and the wind. Returns (dig, berm, mask)."""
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


# Tile maps: an n x n map over the 64x64 tile. Their noise repeats over the 60 texels a cell shows, so a tile meets its
# own copies seamlessly.


def tile_xy(n=256):
    t = (np.arange(n, dtype=np.float32) + 0.5) / (n / 64.0)
    return np.meshgrid(t, t)


def tnoise(cells, octaves, seed, n=256, cells_y=None):
    tpx = n // 64
    p = SHOWN * tpx
    f = unit(pg.fbm(p, p, cells, cells_y or cells, octaves, seed))
    idx = (np.arange(n) - 2 * tpx) % p
    return f[np.ix_(idx, idx)]


def tnoise1(cells, seed, n=256):
    """1D noise along the tile, repeating over the 60 texels shown, zero mean and unit deviation."""
    tpx = n // 64
    p = SHOWN * tpx
    f = unit(pg.fbm(p, 2, cells, 2, 2, seed)[0])
    return f[(np.arange(n) - 2 * tpx) % p]


def tufts(n, ppf, count, radius_ft, seed, height_ft, density=None, blades=(7, 13), into=None):
    """Grass tufts on a world map: each a low clump with a ragged outline, its blades faint ridges fanning out from
    its root, `radius_ft` (median, spread) lognormal, `height_ft` of relief at the root, standing on the ground `into`
    where `density` (0..1) lets it. Returns (height, mask)."""
    rng = np.random.default_rng(seed)
    base = np.zeros((n, n), np.float32) if into is None else into
    top = base.copy()
    mask = np.zeros((n, n), np.float32)
    placed = tries = 0
    while placed < count and tries < count * 20:
        tries += 1
        cx, cy = rng.random(2) * n
        if density is not None and rng.random() > density[int(cy) % n, int(cx) % n]:
            continue
        r = float(radius_ft[0] * np.exp(rng.normal(0.0, radius_ft[1]))) * ppf
        r = max(r, 2.5)
        ext = int(np.ceil(r)) + 2
        icx, icy = int(np.floor(cx)), int(np.floor(cy))
        ys = np.arange(icy - ext, icy + ext + 1)
        xs = np.arange(icx - ext, icx + ext + 1)
        gx, gy = np.meshgrid(xs + 0.5 - cx, ys + 0.5 - cy)
        ang = np.arctan2(gy, gx)
        p1, p2 = rng.random(2) * 6.28
        d = np.hypot(gx, gy) / (r * (1.0 + 0.18 * np.sin(3 * ang + p1) + 0.1 * np.sin(5 * ang + p2)))
        k = int(rng.integers(*blades))
        fan = 0.5 + 0.5 * np.cos(k * ang + rng.random() * 6.28 + 2.5 * (rng.random() - 0.5) * d)
        dome = np.clip(1.0 - d * d, 0.0, 1.0) ** 0.8
        h = (height_ft * (0.7 + 0.6 * rng.random())) * dome * (0.8 + 0.2 * fan)
        iy, ix = np.ix_(ys % n, xs % n)
        top[iy, ix] = np.maximum(top[iy, ix], np.where(d < 1.0, base[iy, ix] + h, -1e9))
        mask[iy, ix] = np.maximum(mask[iy, ix], pg.smoothstep(1.0, 0.6, d))
        placed += 1
    return top, mask


def grass(n=512, feet=16.0):
    """The valley's grass: a close turf of tufts a few inches across, blades fanning from each root, thicker and
    taller in patches, the dark soil showing between them."""
    ppf = n / feet
    dens = np.clip(0.55 + 0.45 * pg.smoothstep(-1.0, 1.0, wnoise(n, 4, 3, 211)), 0.0, 1.0)
    soil = 0.02 * wnoise(n, 4, 3, 212) + 0.006 * wnoise(n, 24, 2, 213)
    h, m = tufts(n, ppf, 2600, (0.22, 0.35), 214, 0.09, dens, into=soil)
    h2, m2 = tufts(n, ppf, 500, (0.4, 0.3), 215, 0.12, dens, blades=(9, 17), into=soil)
    m = np.maximum(m, m2)
    h = np.maximum(h, h2) + 0.006 * m * wnoise(n, 96, 1, 216)
    ao = cavity_ao(h, 3, 0.05, 0.4, floor=0.5)
    rough = 0.9 - 0.12 * m + 0.03 * wnoise(n, 8, 2, 217) * m
    return save_ground("GRASS", h, ao, rough, ppf, relief=1.4)


def scrub(n=512, feet=16.0):
    """The dry scrub patches (A2TSRF): bare pale soil and leaf litter, low tussocks here and there, and flat chips of
    pale limestone lying in it."""
    ppf = n / feet
    dens = np.clip(pg.smoothstep(-0.6, 1.2, wnoise(n, 4, 3, 221)), 0.0, 1.0)
    soil = 0.025 * wnoise(n, 5, 3, 222) + 0.006 * wnoise(n, 30, 2, 223)
    h, m = tufts(n, ppf, 900, (0.25, 0.35), 224, 0.1, dens, into=soil)
    top, srough, smask = stones(n, ppf, 900, (0.12, 0.45), 225, 1.0 - 0.7 * dens, flat=0.65, embed=0.25,
                                rng_rough=(0.7, 0.82))
    h = np.maximum(h, soil + top)
    ao = np.minimum(cavity_ao(h, 3, 0.05, 0.4, floor=0.5), cavity_ao(top, 2, 0.02, 0.3))
    rough = 0.9 - 0.1 * m
    rough = rough * (1.0 - smask) + srough * smask
    return save_ground("SCRUB", h, ao, rough, ppf, relief=1.4)


def mud(n=512, feet=32.0):
    """The jungle course (AZ8CR, damp dirt): dark earth that holds a tread's shape, cut by tire tracks whose lugs
    still show, the older slumped further, smooth hollows where the rain stands, clods thrown up beside the tracks."""
    ppf = n / feet
    rng = np.random.default_rng(231)
    paths = []
    ages = (0.07, 0.1, 0.07, 0.14, 0.08, 0.18, 0.07, 0.12, 0.16, 0.07)  # the mud slumps: no wall stays sharp
    dirs = ((1, 0), (0, 1), (1, 0), (0, 1), (1, 1), (1, -1), (2, 1), (1, -2), (1, 0), (0, 1))
    for i, d in enumerate(dirs):
        paths.append((d, rng.random() * feet, 0.5 + rng.random() * 0.9, 3.3 + rng.random() * 0.5,
                      0.05 + rng.random() * 0.04, 0.62 + rng.random() * 0.12, ages[i]))
    dig, berm, mask = tire_paths(n, feet, paths, 232)
    hollow = pg.smoothstep(0.4, 1.6, wnoise(n, 3, 3, 233))
    clods = 0.035 * pg.smoothstep(0.6, 1.7, wnoise(n, 44, 2, 234)) * (1.0 - mask) * (1.0 - hollow)
    form = 0.04 * wnoise(n, 5, 3, 235) - 0.05 * hollow + dig + 1.4 * berm + clods
    h = form + 0.005 * wnoise(n, 32, 2, 236) * (1.0 - hollow)
    ao = cavity_ao(form, 3, 0.03, 0.35)
    rough = 0.84 + 0.05 * np.clip(berm / 0.02, 0, 1) - 0.06 * mask - 0.1 * hollow
    return save_ground("MUD", h, ao, rough, ppf, relief=2.0)


# Masonry tile maps (512 over the 64x64 tile, 8 map pixels a texel; a box face shows texels 2 to 62 as a cell does).

TILE_N = 512


def stone_face(seed, n=TILE_N, pits=260):
    """Weathered limestone: broad wear, fine grain and small pits. Returns (height, pit mask)."""
    h = 0.05 * tnoise(5, 3, seed, n) + 0.012 * tnoise(24, 2, seed + 1, n) + 0.004 * tnoise(80, 1, seed + 2, n)
    xx, yy = tile_xy(n)
    rng = np.random.default_rng(seed + 3)
    pm = np.zeros_like(h)
    for _ in range(pits):
        cx, cy = rng.random(2) * 60.0 + 2.0
        r = 0.2 + 0.4 * rng.random() ** 3
        pm = np.maximum(pm, pg.smoothstep(r, r * 0.4, np.hypot(xx - cx, yy - cy)))
    return h - 0.03 * pm, pm


def slab(n=TILE_N):
    """The grey temple blocks (AZ8BB00, the pyramids' faces): one dressed block a tile, its edges chamfered from the
    edge a cell shows (texel 2) in to about texel 4.5, chipped here and there, its face worn and pitted."""
    xx, yy = tile_xy(n)
    face, pm = stone_face(301, n, pits=160)
    edge = np.minimum(np.minimum(xx - 2.0, 62.0 - xx), np.minimum(yy - 2.0, 62.0 - yy))
    chip = 0.8 * pg.smoothstep(0.3, 1.5, tnoise(14, 2, 302, n))
    bevel = sstep(0.0, 2.5 + chip, edge)
    h = -0.35 + 0.35 * bevel + face * bevel
    ao = np.minimum(cavity_ao(h, 6, 0.15, 0.55, wrap=False, floor=0.35), 1.0 - 0.5 * pm)
    rough = 0.84 + 0.04 * tnoise(10, 2, 303, n) + 0.08 * pm + 0.04 * (1.0 - bevel)
    return save_ground("SLAB", h, ao, rough, (n / 64.0) * SHOWN / CELL_FT, wrap=False, relief=1.6)


def courses(stem, beds, heads, seed, n=TILE_N, relief=1.4):
    """Coursed stone: blocks between bed joints at texel rows `beds` (the first above the tile, the last below it) and
    head joints at `heads[i]` texels across course i, each block's face a little pillowed and set a little proud or
    back of its neighbours, its arrises worn, the joints sunk."""
    xx, yy = tile_xy(n)
    face, pm = stone_face(seed, n, pits=200)
    dist = np.full(xx.shape, 1e9, np.float32)
    bid = np.zeros(xx.shape, np.int32)
    for i in range(len(beds) - 1):
        y0, y1 = beds[i], beds[i + 1]
        inrow = (yy >= y0) & (yy < y1)
        d = np.minimum(yy - y0, y1 - yy)
        hs = (-64.0,) + tuple(heads[i]) + (128.0,)
        for j in range(len(hs) - 1):
            cell = inrow & (xx >= hs[j]) & (xx < hs[j + 1])
            dx = np.minimum(xx - hs[j], hs[j + 1] - xx)
            dist = np.where(cell, np.minimum(d, dx), dist)
            bid = np.where(cell, i * 16 + j, bid)
    rng = np.random.default_rng(seed + 10)
    proud = rng.normal(0.0, 0.035, 256).astype(np.float32)[bid % 256]
    chip = 0.5 * pg.smoothstep(0.4, 1.6, tnoise(16, 2, seed + 11, n))
    pillow = sstep(0.3, 1.9 + chip, dist)
    joint = sstep(0.8, 0.25, dist)
    h = (0.28 + proud) * pillow + face * pillow - 0.1 * joint
    ao = np.minimum(cavity_ao(h, 6, 0.15, 0.6, wrap=False, floor=0.35), 1.0 - 0.45 * joint)
    rough = 0.84 + 0.04 * tnoise(10, 2, seed + 12, n) + 0.08 * joint + 0.06 * pm
    return save_ground(stem, h, ao, rough, (n / 64.0) * SHOWN / CELL_FT, wrap=False, relief=relief)


def steps():
    """The pyramids' stair flights (AZ8PY00): eight courses a tile where the stock art shades a dark line with a
    bright one just below it, measured by eye at texel rows 7, 15, 22.5, 30, 37.5, 45.5, 53 and 60.5. The joints sit
    every 7.5 texels from row 7.5 (within half a texel of each), so eight courses fill the 60 texels a face shows and
    run on unbroken from face to face. Head joints fall at random along each course. Symmetric arrises: the art's
    shading, not the map, says which way the flight climbs."""
    rng = np.random.default_rng(312)
    beds = [7.5 * k for k in range(0, 10)]
    heads = []
    for _ in range(len(beds) - 1):
        x, row = rng.random() * 9.0, []
        while x < 64.0:
            row.append(x)
            x += 7.0 + rng.random() * 9.0
        heads.append(row)
    heads[-1] = heads[0]  # the course across the seam: its head joints the same on both faces
    return courses("STEPS", beds, heads, 311, relief=1.4)


def ashlar():
    """The dressed stone courses of the platforms' walls (AZ8NW00), measured by eye in texels: bed joints at rows
    12.5, 26.5, 42 and 57, and the head joints of each course."""
    beds = [-3.0, 12.5, 26.5, 42.0, 57.0, 72.5]  # the courses across the seam run on: -3 + 60 = 57
    heads = [(10.5, 18.5, 32.5, 38.5, 47.5), (8.0, 13.5, 19.5, 44.5), (17.0, 31.5, 39.0, 52.5), (16.5, 47.5, 59.5),
             (23.0,)]
    return courses("ASHLAR", beds, heads, 321, relief=1.4)


def manifest():
    gate_layer = dict(roughness=0.86, metallic=0.0, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.38, wetDarken=0.3)
    rules = []
    for i in range(1, 7):
        rules.append(rule(f"Checkpoint gate {i}: carved sandstone relief panels and glyph blocks (carvings flat to the art)",
                          f"AZ2CHK{i}", "rock", "AZGATEA" if i <= 4 else "AZGATEB", **gate_layer))
    rules += [
        rule("Serpent head: weathered temple stone", "AZ8HED", "rock", "AZSTONE", roughness=0.87, metallic=0.0,
             normalStrength=0.9, aoStrength=0.8, wetRoughness=0.38, wetDarken=0.3),
        rule("Standing statue: weathered temple stone", "AZNSTAT", "rock", "AZSTONE", roughness=0.87, metallic=0.0,
             normalStrength=0.9, aoStrength=0.8, wetRoughness=0.38, wetDarken=0.3),
    ]
    for i in (1, 2, 3):
        rules.append(rule(f"Jungle fern {i}: glossy fronds", f"AZ8FN{i}", "foliage", roughness=0.62, metallic=0.0,
                          clearcoat=0.08, normalStrength=0.55, aoStrength=0.55, wetRoughness=0.45, wetDarken=0.12))
    rules += [
        terrain("grass", "grass", roughness=0.88, normalStrength=0.85, wetRoughness=0.5, wetDarken=0.24),
        terrain("dirt", "dirt", roughness=0.86, normalStrength=1.0, wetRoughness=0.3, wetDarken=0.38),
        terrain("rock", "rock", roughness=0.86, normalStrength=1.2, wetRoughness=0.36, wetDarken=0.3),
        terrain("wood", "wood", roughness=0.78, normalStrength=1.0, wetRoughness=0.42, wetDarken=0.32),
        terrain("default", "dirt", roughness=0.88, normalStrength=0.95, wetRoughness=0.34, wetDarken=0.36),
    ]
    # Mapped ground by texture: the cobbles, the plaza's flags, the stone and grass edges (AZYR, AZYS) and the carved
    # temple walls keep the relief drawn from their own art, which a map would replace.
    grass_layer = dict(roughness=0.88, normalStrength=1.0, aoStrength=0.7, wetRoughness=0.5, wetDarken=0.24)
    stone_layer = dict(roughness=0.86, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.36, wetDarken=0.3)
    rules += [
        ground("valley turf (tufts a few inches across)", "grass", "GRASS", texture="A2GR100", feet=16.0, **grass_layer),
        ground("the course's grassy verges", "grass", "GRASS", kind="grass", texture="AZ8CR*", feet=16.0, **grass_layer),
        ground("dry scrub: pale soil, litter, tussocks, limestone chips", "grass", "SCRUB", texture="A2?SRF*",
               feet=16.0, roughness=0.88, normalStrength=1.0, aoStrength=0.7, wetRoughness=0.44, wetDarken=0.28),
        ground("the course's damp earth: fresh and slumped tire tracks, clods, hollows", "dirt", "MUD", kind="dirt",
               texture="AZ8CR*", feet=32.0, roughness=0.84, normalStrength=1.1, aoStrength=0.8, wetRoughness=0.26,
               wetDarken=0.38),
        ground("grey temple blocks: one chamfered block a tile", "rock", "SLAB", texture="AZ8BB00", **stone_layer),
        ground("pyramid stairs: eight courses a tile", "rock", "STEPS", texture="AZ8PY00", **stone_layer),
        ground("platform walls: dressed stone courses", "rock", "ASHLAR", texture="AZ8NW00", **stone_layer),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Aztec Valley Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the stock track Aztec Valley: weathered sandstone "
        "checkpoint gates with chamfered relief panels and jointed glyph blocks, the temple stone of the serpent head and "
        "statue, glossy jungle ferns, and mapped ground: tufted turf, dry scrub with limestone chips, the course's damp "
        "earth cut by tire tracks, and the pyramids' chamfered blocks, stair courses and dressed walls. Maps are "
        "generated by generate.py from math and seeded noise; contains zero copyrighted game data.",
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
    # Layout A (gates 1 to 4) and layout B (gates 5 and 6).
    gate("AZGATEA", [(0, 0, 106, 124), (107, 0, 219, 81), (0, 125, 99, 233), (100, 169, 193, 256), (194, 169, 250, 230)],
         ((107, 83, 211, 168), (141.0, 176.0), (111.0, 139.0)), 11)
    gate("AZGATEB", [(0, 0, 97, 138), (98, 0, 171, 138), (172, 0, 256, 86), (172, 88, 256, 149), (0, 140, 138, 253)],
         ((139, 150, 256, 251), (178.0, 217.0), (183.0, 217.0)), 21)
    temple_stone()
    grass()
    scrub()
    mud()
    slab()
    steps()
    ashlar()
    manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
