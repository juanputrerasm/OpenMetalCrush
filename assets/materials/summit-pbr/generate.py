#!/usr/bin/env python3
"""Clean-room PBR material maps for the three stock Summit Rumble arenas (SUMMIT1.SIT, SUMMIT2.SIT, SUMMIT3.SIT).

The arenas are nearly all terrain and ground boxes, so this pack is terrain rules, most with maps of their own:

- SUMMIT1, the indoor stadium: a floor of dark loose soil churned by the trucks (a world map), the show platform's
  printed vinyl mats (a tile map; the print stays flat) and its steel grate corners (a tile map), the cast concrete
  walls and the painted hazard stripes (values only).
- SUMMIT2, the open bowl: the sun-baked cracked mud keeps the relief drawn from its own art (a world map would
  replace the painted cracks' relief with cracks that do not follow them), so it has values only; the lawn outside
  the bowl (a world map); the steel walls of the box ramps, their drain holes, the plain steel of their tops and the
  cast steel panels (tile maps); the rusted printed deck plates (values only, printed face flat).
- SUMMIT3, the hill country: tundra grass and the rocky hillside soil (world maps), the show platform's vinyl mats
  (the same tile map as SUMMIT1's), its fabric skirt and the pen's concrete (values only).

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the tile features were measured by eye on the stock textures, in texels, origin at the top left.

    python3 assets/materials/summit-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")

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
# The arenas' ground (64x64 tiles on 32 ft cells, and the faces of the ground boxes, which take the tiles' maps).


def arena_dirt(n=512, feet=16.0):
    """SUMMIT1's floor: dark loose soil hauled in for the show and churned by the trucks: clods and crumbs, loose in
    patches, older tire tracks pressed across it every way (a world map cannot follow the trucks)."""
    ppf = n / feet
    rng = np.random.default_rng(1101)
    paths = []
    for d in ((1, 0), (0, 1), (1, 1), (1, -1), (2, 1), (1, -2)):
        paths.append((d, rng.random() * feet, 0.4 + rng.random() * 0.6, 3.3, 0.04 + rng.random() * 0.03,
                      0.62 + rng.random() * 0.1, rng.random() * 0.1))
    dig, berm, mask = tire_paths(n, feet, paths, 1102)
    form = 0.05 * wnoise(n, 3, 3, 1103) + dig + berm
    loose = np.clip(pg.smoothstep(-0.6, 1.2, wnoise(n, 5, 3, 1104)) + 0.6 * pg.smoothstep(0.0, 0.012, berm), 0, 1)
    clods, crough, cmask = ground_stones(n, ppf, 450, (0.2, 0.45), 1105, 0.2 + 0.8 * loose, flat=0.9, embed=0.4,
                                         rng_rough=(0.92, 0.97))
    heaps = (0.01 + 0.02 * loose) * lumps(n, ppf, 1200, 0.3, 1109)
    crumb = (0.003 + 0.009 * loose) * lumps(n, ppf, 9000, 0.05, 1106) + 0.003 * wnoise(n, 64, 2, 1107)
    h = form + heaps + clods + crumb
    ao = np.minimum(cavity_ao(form + heaps, 3, 0.02, 0.3), cavity_ao(clods + crumb, 2, 0.03, 0.25, floor=0.65))
    rough = 0.93 - 0.06 * mask + 0.02 * wnoise(n, 16, 2, 1108)
    rough = np.where(cmask > 0, crough, rough)
    return save_world("ARENADIRT", h, ao, rough, ppf, relief=3.5)


def lawn(n=256, feet=8.0):
    """SUMMIT2's lawn: short, close grass, no soil showing."""
    ppf = n / feet
    h, ao, rough = tussock_grass(n, ppf, 3201, spacing=0.35, height=0.09, bare=0.0)
    return save_world("LAWN", h, ao, rough, ppf, relief=1.8)


def tundra(n=256, feet=8.0):
    """SUMMIT3's tundra grass: tussocks with bare soil between them here and there."""
    ppf = n / feet
    h, ao, rough = tussock_grass(n, ppf, 3301, spacing=0.5, height=0.13, bare=0.3)
    return save_world("TUNDRA", h, ao, rough, ppf, relief=2.2)


def rock_soil(n=512, feet=16.0):
    """SUMMIT3's rocky hillsides: thin stony soil, broken angular stones of every size half buried in it, thicker in
    patches, a few boulders."""
    ppf = n / feet
    form = 0.08 * wnoise(n, 3, 3, 3401) + 0.02 * wnoise(n, 12, 2, 3402)
    dens = np.clip(0.3 + 0.7 * pg.smoothstep(-1.0, 1.0, wnoise(n, 4, 3, 3403)), 0.0, 1.0)
    layers = (ground_stones(n, ppf, 30, (0.4, 0.3), 3404, dens, flat=0.7, embed=0.55, angular=0.9,
                            rng_rough=(0.82, 0.9)),
              ground_stones(n, ppf, 450, (0.16, 0.35), 3405, dens, flat=0.7, embed=0.5, angular=0.5,
                            rng_rough=(0.8, 0.88)),
              ground_stones(n, ppf, 1200, (0.08, 0.3), 3406, flat=0.7, embed=0.45, angular=0.4,
                            rng_rough=(0.78, 0.86)))
    top = np.maximum(np.maximum(layers[0][0], layers[1][0]), layers[2][0])
    rough = np.full((n, n), 0.92, np.float32)
    mask = np.zeros((n, n), np.float32)
    for st, sr, sm in reversed(layers):
        on = (sm > 0) & (st >= top - 1e-6)
        rough = np.where(on, sr, rough)
        mask = np.maximum(mask, sm)
    crumb = 0.003 * lumps(n, ppf, 6000, 0.05, 3407)
    h = form + top + crumb + mask * 0.004 * wnoise(n, 96, 1, 3408)
    ao = np.minimum(cavity_ao(form, 3, 0.03, 0.3), cavity_ao(top, 0.15 * ppf, 0.05, 0.2, floor=0.8))
    return save_world("ROCKSOIL", h, ao, rough, ppf, relief=1.2)


TPX = 4  # canvas pixels a texel for the tile maps (256 pixel maps)


def tube(d, r):
    """A round bar's height across it: `d` from its axis, radius `r` (same units); -1 off the bar."""
    return np.where(d < r, np.sqrt(np.clip(1.0 - (d / r) ** 2, 0.0, 1.0)) * r, -1.0)


def vinyl_tile():
    """The show mats (RMAT, ZZ8MT): printed vinyl-coated tarp laid over the platform: the woven scrim under the
    coating (threads two texels apart, as the stock art draws them), soft billows and a few creases where it lies
    loose. The print stays flat."""
    x, y = tile_canvas(TPX)
    p = SHOWN * TPX
    weave = np.cos(np.pi * x) * np.cos(np.pi * y)
    crease = (1.0 - np.abs(2.0 * pg.fbm(p, p, 3, 3, 3, 4101) - 1.0)) ** 6
    h = 0.05 * wnoise(p, 3, 2, 4102) + 0.03 * crease + 0.004 * weave
    ao = cavity_ao(h, 3 * TPX, 0.02, 0.25, floor=0.8)
    rough = 0.5 + 0.04 * weave + 0.03 * wnoise(p, 6, 2, 4103)
    return save_tile("VINYL", h, ao, rough, TPX, relief=1.5)


# 8GRATE (texels): a frame bar along the top (2.5 to 7) and the bottom (57 to 62), which meet across the tile's edge;
# vertical bars between them, the outer pair on the tile's edges, where they meet the next tile's; three rows of
# horizontal bars.
GRATE_V = ((2.0, 1.4), (15.5, 1.5), (32.5, 1.5), (48.2, 1.3))  # (centre, half width)
GRATE_H = ((19.5, 1.0), (32.5, 1.0), (45.0, 1.0))
GRATE_FRAME = (62.0, 5.0)  # centre (= 2, across the edge) and half height of the frame band


def grate_tile():
    """The show platform's corner grates (8GRATE): round painted steel bars welded in a frame over a dark hollow."""
    x, y = tile_canvas(TPX)
    p = SHOWN * TPX
    ft = CELL_FT / SHOWN
    back = np.full((p, p), -0.6, np.float32)
    bars = np.full((p, p), -1.0, np.float32)
    for c, w in GRATE_V:
        bars = np.maximum(bars, tube(np.abs(wrap_d(x - c, SHOWN)) * ft, w * ft))
    for c, w in GRATE_H:
        bars = np.maximum(bars, tube(np.abs(y - c) * ft, w * ft) - 0.05)
    fy = np.abs(wrap_d(y - GRATE_FRAME[0], SHOWN))
    # The frame is a flat bar standing proud of the round ones, its edges rounded.
    frame = np.where(fy < GRATE_FRAME[1], 0.75 + 0.15 * pg.smoothstep(GRATE_FRAME[1], GRATE_FRAME[1] - 1.0, fy), -1.0)
    steel = np.maximum(bars, frame)
    on = steel > -0.5
    grain = 0.004 * wnoise(p, 30, 2, 4201)
    h = np.where(on, steel + grain, back)
    ao = np.where(on, cavity_ao(h, 3 * TPX, 0.2, 0.25, floor=0.7), 0.25)
    rough = np.where(on, 0.5 + 0.08 * wnoise(p, 10, 2, 4202), 0.9)
    return save_tile("GRATE", h, ao, rough, TPX, relief=1.0)


S2_HOLE = (29.0, 49.0, 2.6)  # S2CB100, S2CB300, S2CB400: a drain hole (centre x, y and radius, texels)


def steel_tile(stem, seed, hole=None):
    """The box ramps' steel (S2CB walls, S2CT tops): plate gone patchy with rust, a little oil-canned, pitted where the
    rust has eaten in, rougher and duller in the rusty patches; `hole`, a drain hole with a rolled lip."""
    x, y = tile_canvas(TPX)
    p = SHOWN * TPX
    ft = CELL_FT / SHOWN
    rust = pg.smoothstep(-0.4, 1.2, wnoise(p, 5, 3, seed))
    pits = pg.smoothstep(1.0, 2.2, wnoise(p, 40, 2, seed + 1)) * (0.3 + 0.7 * rust)
    h = 0.03 * wnoise(p, 2, 2, seed + 2) - 0.006 * pits + 0.0015 * rust * wnoise(p, 60, 1, seed + 3)
    if hole:
        hx, hy, hr = hole
        d = np.hypot(x - hx, y - hy) * ft
        r = hr * ft
        lip = 0.04 * pg.smoothstep(r + 0.5, r, d) * pg.smoothstep(r - 0.25, r, d)
        h = np.where(d < r - 0.25, -0.6, h + lip)
    ao = cavity_ao(h, 2 * TPX, 0.05, 0.5, floor=0.25)
    rough = 0.45 + 0.35 * rust + 0.05 * pits
    metal = 0.75 - 0.5 * rust
    if hole:
        rough = np.where(d < r - 0.25, 0.9, rough)
        metal = np.where(d < r - 0.25, 0.0, metal)
    return save_tile(stem, h, ao, rough, TPX, relief=1.2, metal=metal)


# AZ8BB00 (texels): four cast panels, seams between them at 2 (= 62, across the tile's edge) and 32 each way.
PANEL_SEAMS = (2.0, 32.0)


def panel_tile():
    """Cast steel panels (AZ8BB00): four to a tile, the seams between them, the castings' pitted skin."""
    x, y = tile_canvas(TPX)
    p = SHOWN * TPX
    d = np.full((p, p), 1e9, np.float32)
    for s in PANEL_SEAMS:
        d = np.minimum(d, np.minimum(np.abs(wrap_d(x - s, SHOWN)), np.abs(wrap_d(y - s, SHOWN))))
    seam = pg.smoothstep(1.4, 0.4, d)
    bevel = pg.smoothstep(0.4, 2.2, d)
    pits = pg.smoothstep(0.6, 2.0, wnoise(p, 50, 2, 4401))
    h = 0.05 * bevel - 0.04 * seam - 0.008 * pits + 0.003 * wnoise(p, 25, 2, 4402)
    ao = np.minimum(cavity_ao(h, 2 * TPX, 0.05, 0.5, floor=0.35), 1.0 - 0.5 * seam)
    rough = 0.62 + 0.1 * pits + 0.05 * wnoise(p, 6, 2, 4403)
    metal = 0.55 - 0.15 * pits
    return save_tile("PANEL", h, ao, rough, TPX, relief=1.2, metal=metal)


def ground_maps():
    arena_dirt()
    lawn()
    tundra()
    rock_soil()
    vinyl_tile()
    grate_tile()
    steel_tile("STEELBOX_H", 4301, S2_HOLE)
    steel_tile("STEELBOX", 4311)
    panel_tile()


# ---------------------------------------------------------------------------------------------------------------------
# Manifest


def ground(track, name, preset, maps=None, kind=None, texture=None, feet=None, **layer):
    """A terrain rule by surface kind or texture stem. With `maps`, `feet` makes them world space (repeating every
    `feet` along X and Z), else tile space. Every mapped rule names its space. A later rule cannot take an earlier
    one's maps away, so no surface kind that a box wall's texture falls in is given maps here."""
    target = {"scope": "terrain", "track": track}
    if kind:
        target["surfaceKind"] = kind
    if texture:
        target["texture"] = texture
    out = {"name": f"{track} ground: {name}", "target": target, "layer": {"preset": preset}}
    out["layer"].update(layer)
    if maps:
        out["layer"]["autoSynthesize"] = False
        out["layer"]["normalMap"] = f"maps/{maps}_N.png"
        out["layer"]["ormMap"] = f"maps/{maps}_ORM.png"
        out["layer"]["mapSpace"] = "world" if feet else "tile"
        if feet:
            out["layer"]["mapFeet"] = feet
    return out


CONCRETE = dict(roughness=0.82, metallic=0.0, normalStrength=0.7, aoStrength=0.8, wetRoughness=0.36, wetDarken=0.25)
VINYL = dict(roughness=0.5, metallic=0.0, normalStrength=1.0, aoStrength=0.6, wetRoughness=0.12, wetDarken=0.06)
STEEL = dict(roughness=0.6, metallic=0.5, normalStrength=1.2, aoStrength=0.85, wetRoughness=0.2, wetDarken=0.14)


def manifest():
    rules = [
        # SUMMIT1: indoor, so rain never falls on it; wet values matter only to a wet-weather override.
        ground("SUMMIT1", "concrete pads (cement)", "concrete", kind="cement", **CONCRETE),
        ground("SUMMIT1", "the floor (dirt): dark loose soil churned by the trucks", "dirt", "ARENADIRT", kind="dirt",
               feet=16, roughness=0.92, normalStrength=0.5, aoStrength=0.8, wetRoughness=0.34, wetDarken=0.36),
        ground("SUMMIT1", "arena walls (13CROAD): dark cast concrete", "concrete", texture="13CROAD", **CONCRETE),
        ground("SUMMIT1", "hazard stripes (8RKS00): painted steel, the paint kept flat", "painted-metal",
               texture="8RKS00", roughness=0.5, metallic=0.0, clearcoat=0.1, normalStrength=0.3, aoStrength=0.6,
               wetRoughness=0.2, wetDarken=0.08),
        ground("SUMMIT1", "show platform mats (RMAT*): printed vinyl over a woven scrim, the print flat", "plastic",
               "VINYL", texture="RMAT*", **VINYL),
        ground("SUMMIT1", "show platform corners (8GRATE): round painted steel bars in a frame over a dark hollow",
               "painted-metal", "GRATE", texture="8GRATE", roughness=0.5, metallic=0.0, normalStrength=1.4,
               aoStrength=0.9, wetRoughness=0.2, wetDarken=0.1),
        # SUMMIT2
        ground("SUMMIT2", "concrete pads (cement)", "concrete", kind="cement", **CONCRETE),
        ground("SUMMIT2", "sun-baked cracked mud (dirt): relief from its own painted cracks", "dirt", kind="dirt",
               roughness=0.93, normalStrength=1.4, wetRoughness=0.36, wetDarken=0.34),
        ground("SUMMIT2", "the few tiles of no kind: cracked mud", "dirt", kind="default", roughness=0.93,
               normalStrength=1.4, wetRoughness=0.36, wetDarken=0.34),
        ground("SUMMIT2", "lawn (grass): short close grass", "grass", "LAWN", kind="grass", feet=8, roughness=0.88,
               normalStrength=1.3, aoStrength=0.6, wetRoughness=0.48, wetDarken=0.2),
        ground("SUMMIT2", "rusted steel deck plates (metal): the printed face kept flat", "rusted-metal", kind="metal",
               roughness=0.7, metallic=0.45, normalStrength=0.4, wetRoughness=0.3, wetDarken=0.22),
    ]
    for stem in ("S2CB100", "S2CB300", "S2CB400"):
        rules.append(ground("SUMMIT2", f"box ramp walls ({stem}): rust-patched steel plate with a drain hole",
                            "rusted-metal", "STEELBOX_H", texture=stem, **STEEL))
    for stem in ("S2CB200", "S2CT*"):
        rules.append(ground("SUMMIT2", f"box ramp steel ({stem}): rust-patched steel plate", "rusted-metal",
                            "STEELBOX", texture=stem, **STEEL))
    rules += [
        ground("SUMMIT2", "cast steel panels (AZ8BB00): four to a tile, pitted", "painted-metal", "PANEL",
               texture="AZ8BB00", roughness=0.65, metallic=0.5, normalStrength=1.2, aoStrength=0.85,
               wetRoughness=0.22, wetDarken=0.14),
        # SUMMIT3
        ground("SUMMIT3", "pen walls and roof (the textures of no kind): cast concrete", "concrete", kind="default",
               **CONCRETE),
        ground("SUMMIT3", "tundra grass (grass)", "grass", "TUNDRA", kind="grass", feet=8, roughness=0.9,
               normalStrength=0.95, aoStrength=0.7, wetRoughness=0.5, wetDarken=0.22),
        ground("SUMMIT3", "rocky hillsides (rock): stony soil, broken stones half buried", "rock", "ROCKSOIL",
               kind="rock", feet=16, roughness=0.88, normalStrength=1.3, aoStrength=0.6, wetRoughness=0.36,
               wetDarken=0.3),
        ground("SUMMIT3", "show platform mats (ZZ8MT*): printed vinyl over a woven scrim, the print flat", "plastic",
               "VINYL", texture="ZZ8MT*", **VINYL),
        ground("SUMMIT3", "show platform skirt (ZZSKRT00): white woven fabric", "fabric", texture="ZZSKRT00",
               roughness=0.85, metallic=0.0, normalStrength=0.6, aoStrength=0.6, wetRoughness=0.6, wetDarken=0.2),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Summit Rumble Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": (
            "Clean-room PBR material layer for the three stock Summit Rumble arenas: world-space ground maps for "
            "the stadium's churned dark soil, the bowl's lawn, the hill arena's tundra grass and rocky soil; tile "
            "maps for the show platforms' printed vinyl mats (print flat) and steel grates, and the bowl's rusty "
            "steel box ramps and cast panels; the bowl's painted cracked mud keeps its own relief. Every map is "
            "procedural; contains zero game data."
        ),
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
    ground_maps()
    manifest()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in os.listdir(MAPS))
    print(f"{len(os.listdir(MAPS))} maps, {total / 1048576:.2f} MiB")


if __name__ == "__main__":
    main()
