#!/usr/bin/env python3
"""Clean-room PBR maps for the stock canyon track SNAKE (Sidewinder Canyon; the textures live in SNAKE.POD).

The parked motorhome, the pit wall blocks, the arrow signs' plank backs and the checkpoint mounds, with scalar rules
for the printed sign faces, the tents and the skeleton.

The ground (SNAKE.TEX, 64x64 tiles on 32 ft cells, of which a cell shows the middle 60 texels):
  - the canyon floor (SN4DRC00, most of the world, and the mixed tiles of no surface kind): desert hardpan, a thin
    crust with pebbles and grit and the faint tracks of old runs, a world-space map;
  - the course's churned lanes (the dirt tiles of the SN4DE sheet): loose dirt dug over by the tires, clods and fresh
    tread marks, world space;
  - the dry washes (SN4DRE00 and the SN4MA block): mud dried and split into small curled plates, world space;
  - the banks of the trenches (the SN4DE rock tiles): soft sandstone and packed dirt in crumbling lumps, a tile-space
    map, so it lies on the steep banks and turns with the tiles; the banks of the long north-south trenches, whose
    tiles draw their slope falling along the tile's x, are cut by rills down the fall line;
  - the plank bridges (SN4BRD00 and SN4BRD01 on the ground boxes): weathered timbers with gaps where the stock art draws
    them, tile space.

Every map is built from coordinates, procedural shapes and seeded noise (docs/PBR_MATERIALS.md). No game file is read:
the rectangles, circles and plank gaps below were measured by eye on the stock sheets, in their own pixels (256 or 64
wide), and the trench bank tiles picked out by eye on the SN4DE sheet.

    python3 assets/materials/snake-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "SNAKE"


def concrete(s, m, seed, rough=0.86, relief=0.08, cells=8):
    broad = s.noise(cells, 3, seed)
    fine = s.noise(cells * 4, 2, seed + 5)
    s.paint(m, rough=rough + 0.05 * (broad - 0.5), metal=0.0, cc=0.0, ao=0.97 - 0.06 * broad)
    s.paint(m, add_height=relief * (0.65 * broad + 0.35 * fine))


def rust(s, m, seed, metal=0.32, relief=0.22, cells=8):
    plates = s.noise(cells, 4, seed)
    fine = s.noise(cells * 3, 2, seed + 3)
    flake = pg.smoothstep(0.52, 0.66, plates)
    s.paint(m, rough=0.78 + 0.12 * fine, metal=metal - 0.14 * flake, cc=0.0, ao=0.92 - 0.10 * (1.0 - flake))
    s.paint(m, add_height=relief * (0.7 * flake + 0.3 * fine))


def glass(s, m, rough=0.06, cc=0.96, depth=0.15):
    s.paint(m, height=-depth, rough=rough, metal=0.04, cc=cc, ao=0.95)


def gasket(s, x0, y0, x1, y1, w=1.6):
    outer = s.rect(x0 - w, y0 - w, x1 + w, y1 + w, feather=0.5)
    inner = s.rect(x0, y0, x1, y1, feather=0.5)
    ring = np.clip(outer - inner, 0, 1)
    s.paint(ring, rough=0.88, metal=0.0, cc=0.02, ao=0.7, add_height=0.12)
    glass(s, inner)


def wheel(s, cx, cy, r_tyre, r_cap):
    d = np.hypot(s.xx - cx, s.yy - cy)
    tyre = pg.smoothstep(r_tyre + 0.6, r_tyre - 0.4, d) * pg.smoothstep(r_cap - 0.2, r_cap + 0.6, d)
    s.paint(tyre, rough=0.88, metal=0.0, cc=0.0, ao=0.85)
    s.paint(tyre, add_height=0.3 * pg.cylinder(np.clip((d - (r_tyre + r_cap) * 0.5) / ((r_tyre - r_cap) * 0.5), -1, 1)))
    cap = pg.smoothstep(r_cap + 0.5, r_cap - 0.5, d)
    s.paint(cap, rough=0.14, metal=0.95, cc=0.0, ao=0.95)
    s.paint(cap, add_height=0.35 * pg.cylinder(d / r_cap) + 0.08 * np.cos(np.arctan2(s.yy - cy, s.xx - cx) * 10.0) * cap)


def motorhome():
    """SRV: the parked motorhome's atlas: gelcoat body paint (decals flat), tinted glass in gaskets, tyres and chrome
    hubcaps, ribbed aluminium siding, glossy lamp lenses."""
    s = pg.Surface(512, ref=256, rough=0.32, metal=0.05, cc=0.7, ao=0.97)
    orange = s.noise(5, 2, 1)
    s.paint(s.rect(0, 0, 256, 256), rough=0.3 + 0.06 * orange, height=0.02 * orange)
    for x0, y0, x1, y1 in ((1, 17, 25, 37), (58, 67, 72, 95), (1, 114, 31, 146), (37, 116, 58, 144), (85, 1, 100, 20),
                           (82, 34, 100, 62), (133, 2, 170, 64), (227, 64, 255, 112), (149, 147, 196, 196),
                           (227, 171, 255, 221), (57, 229, 98, 254)):
        gasket(s, x0, y0, x1, y1)
    for cx, cy, r in ((20.0, 183.0, 14.0), (55.0, 183.0, 14.0), (85.0, 110.0, 14.0)):
        wheel(s, cx, cy, r, 7.0)
        well = s.ellipse(cx, cy, r + 3.0, r + 3.0, feather=0.04) * (1.0 - s.ellipse(cx, cy, r + 0.5, r + 0.5, feather=0.04))
        s.paint(well, rough=0.9, metal=0.0, cc=0.0, ao=0.45, add_height=-0.2)
    siding = s.rect(151, 73, 224, 143)
    s.paint(siding, rough=0.38, metal=0.2, cc=0.45)
    s.paint(siding, add_height=0.32 * pg.corrugation(s.xx - 151.0, 8.0, sharp=True))
    s.occlude(siding * (1.0 - pg.corrugation(s.xx - 151.0, 8.0, sharp=True)), 0.2)
    for x0, y0, x1, y1 in ((196, 175, 207, 183), (164, 199, 171, 207), (121, 244, 126, 251), (174, 238, 181, 249),
                           (88, 64, 93, 70)):
        s.paint(s.rect(x0, y0, x1, y1, feather=0.4), rough=0.1, metal=0.05, cc=0.9, add_height=0.15)
    # The atlas's black gutters between tiles: matte, so no stray highlights bleed along tile edges.
    for x0, y0, x1, y1 in ((72, 0, 74, 256), (0, 48, 72, 50), (0, 97, 72, 100), (0, 148, 72, 150), (0, 196, 72, 198),
                           (148, 72, 151, 145), (224, 0, 226, 256)):
        s.paint(s.rect(x0, y0, x1, y1), rough=0.9, cc=0.0, metal=0.0)
    return s.save(MAPS, "SRV", strength=2.4)


def pit_block_lettered():
    """PITSIGN1: concrete pit block face (painted lettering flat), a light top arris and a grimy foot."""
    s = pg.Surface(128, ref=64, rough=0.86)
    m = s.rect(0, 0, 64, 64)
    concrete(s, m, 11, relief=0.06)
    s.paint(s.rect(0, 0, 64, 3.5, feather=0.6), add_height=0.25, rough=0.8)
    s.paint(s.rect(0, 56, 64, 64), rough=0.92)
    s.occlude(s.rect(0, 56, 64, 64) * pg.smoothstep(56.0, 64.0, s.yy), 0.25)
    return s.save(MAPS, "PITSIGN1", strength=2.0)


def pit_block_framed():
    """PITSIGN3: concrete block with a bevelled frame around a flat painted mark."""
    s = pg.Surface(128, ref=64, rough=0.86)
    m = s.rect(0, 0, 64, 64)
    concrete(s, m, 13, relief=0.06)
    d = np.minimum(np.minimum(s.xx, 64.0 - s.xx), np.minimum(s.yy, 64.0 - s.yy))
    s.paint(m, add_height=0.4 * (1.0 - pg.smoothstep(3.0, 7.0, d)) * pg.smoothstep(0.0, 1.2, d))
    s.occlude(m * pg.smoothstep(9.0, 6.5, d) * pg.smoothstep(4.0, 6.5, d), 0.3)
    return s.save(MAPS, "PITSIGN3", strength=2.0)


def pit_rust():
    """PITSIGN2: rusted steel cladding (tiling)."""
    s = pg.Surface(128, ref=64, rough=0.82)
    rust(s, s.rect(0, 0, 64, 64), 21, cells=6)
    return s.save(MAPS, "PITSIGN2", strength=2.0, wrap=True)


def pit_concrete():
    """PITSIGN4: grimy concrete (tiling)."""
    s = pg.Surface(128, ref=64, rough=0.86)
    concrete(s, s.rect(0, 0, 64, 64), 23, relief=0.1, cells=6)
    return s.save(MAPS, "PITSIGN4", strength=2.0, wrap=True)


def sign_back():
    """SN4ARW2 / SN4ARW22: the arrow signs' backs: weathered plywood with a painted steel edge strip."""
    s = pg.Surface(128, ref=64, rough=0.82)
    m = s.rect(0, 0, 64, 64)
    streak = pg.fbm(128, 128, 3, 40, 3, 31)
    s.paint(m, rough=0.8 + 0.06 * (streak - 0.5), metal=0.0, cc=0.0, ao=0.96, height=0.14 * streak)
    edge = s.rect(0, 0, 64, 5.5, feather=0.5)
    s.paint(edge, height=0.25, rough=0.55, metal=0.3, cc=0.1)
    s.occlude(s.rect(0, 5.5, 64, 7.5, feather=0.6), 0.3)
    s.paint(s.rect(0, 0, 6.5, 6.5, feather=0.4), rough=0.5, metal=0.0, cc=0.2)
    return s.save(MAPS, "SN4ARW2", strength=2.0)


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


def mound(n=128, feet=8.0):
    """SN4CHK12 to SN4CHK52, the checkpoint mounds (tiling): packed sandy earth in soft lumps, grit and a few pebbles
    standing proud of it."""
    ppf = n / feet
    earth = 0.05 * wnoise(n, 3, 3, 41) + 0.015 * wnoise(n, 12, 2, 42) + 0.004 * wnoise(n, 48, 2, 43)
    peb, prough, pmask = domes(n, ppf, 40, (0.13, 0.4), 44, None, flat=0.5, embed=0.45, rng_rough=(0.7, 0.8))
    h = earth + peb
    ao = np.minimum(cavity_ao(earth, 3, 0.03, 0.3), cavity_ao(peb, 2, 0.04, 0.35, floor=0.5))
    rough = 0.92 + 0.02 * wnoise(n, 6, 2, 45)
    rough = rough * (1.0 - pmask) + prough * pmask
    return save_ground("SN4CHK2", h, ao, rough, ppf, relief=1.4)


def hardpan(n=512, feet=32.0):
    """The canyon floor: desert hardpan, a thin crust over packed silt on shallow swells, flaking where it has dried,
    pebbles and grit scattered over it, close in places, and the faint, slumped tracks of old runs."""
    ppf = n / feet
    rng = np.random.default_rng(701)
    paths = []
    for i, d in enumerate(((1, 0), (0, 1), (1, 1), (1, -1))):
        paths.append((d, rng.random() * feet, 0.8 + rng.random() * 1.0, 3.3 + rng.random() * 0.4,
                      0.025 + rng.random() * 0.015, 0.68, 0.15 + 0.06 * i))
    dig, berm, mask = tire_paths(n, feet, paths, 702, lug_depth=0.3)
    swell = 0.06 * wnoise(n, 5, 3, 703) + 0.012 * wnoise(n, 20, 2, 704)
    # The crust: shallow scales where it has dried, each sunk a little at its edges.
    f1, f2, _, _, _ = voronoi(n, 1024, 705, jitter=1.0)
    flake = pg.smoothstep(0.03, 0.0, (f2 - f1) * 0.5 / ppf) * pg.smoothstep(0.2, 1.0, wnoise(n, 6, 2, 706))
    crust = 0.004 * wnoise(n, 128, 2, 707) - 0.008 * flake
    dens = np.clip(0.15 + 0.85 * pg.smoothstep(-0.8, 1.2, wnoise(n, 6, 3, 708)), 0.0, 1.0)
    peb, prough, pmask = domes(n, ppf, 1600, (0.08, 0.45), 709, dens, flat=0.55, embed=0.45, rng_rough=(0.66, 0.78))
    big, brough, bmask = domes(n, ppf, 80, (0.22, 0.35), 710, dens, flat=0.5, embed=0.4, rng_rough=(0.66, 0.76))
    win = big > peb
    top = np.maximum(peb, big)
    srough = np.where(win, brough, prough)
    smask = np.maximum(pmask, bmask)
    form = swell + dig + berm
    h = form + crust + top
    ao = np.minimum(cavity_ao(form, 4, 0.03, 0.3), cavity_ao(top, 3, 0.04, 0.4, floor=0.5))
    ao = np.minimum(ao, 1.0 - 0.15 * flake)
    rough = 0.9 + 0.03 * wnoise(n, 8, 2, 711) - 0.04 * mask
    rough = rough * (1.0 - smask) + srough * smask
    return save_ground("HARDPAN", h, ao, rough, ppf, relief=1.6)


def churned(n=512, feet=32.0):
    """The course's lanes: loose dirt dug over by the tires, fresh tread marks pressed into it every way, clods thrown
    up beside them, softer and rougher than the hardpan."""
    ppf = n / feet
    rng = np.random.default_rng(801)
    paths = []
    ages = (0.0, 0.06, 0.0, 0.1, 0.0, 0.05, 0.12, 0.0)
    for i, d in enumerate(((1, 0), (0, 1), (1, 0), (0, 1), (1, 1), (1, -1), (2, 1), (1, -2))):
        paths.append((d, rng.random() * feet, 0.6 + rng.random() * 1.0, 3.2 + rng.random() * 0.6,
                      0.06 + rng.random() * 0.04, 0.62 + rng.random() * 0.12, ages[i]))
    dig, berm, mask = tire_paths(n, feet, paths, 802, lug_depth=0.35)
    swell = 0.06 * wnoise(n, 5, 3, 803)
    loose = 0.02 * wnoise(n, 24, 3, 804) + 0.007 * wnoise(n, 96, 2, 805)
    clods, _, cmask = domes(n, ppf, 800, (0.13, 0.4), 806, pg.smoothstep(-0.8, 1.2, wnoise(n, 8, 2, 807)), flat=0.65,
                            embed=0.45)
    form = swell + dig + berm
    h = form + loose + clods
    ao = np.minimum(cavity_ao(form + loose, 4, 0.04, 0.3), cavity_ao(clods, 2, 0.03, 0.15))
    rough = 0.93 + 0.03 * cmask - 0.04 * mask
    return save_ground("CHURN", h, ao, rough, ppf, relief=1.6)


def wash(n=256, feet=16.0):
    """The dry washes: silt left by the last flood, dried and split into plates a foot or so across, their rims curled
    up, the cracks open in places and closed in others; finer and smoother than the hardpan."""
    ppf = n / feet
    f1, f2, idx, ox, oy = voronoi(n, 196, 901, jitter=1.0)
    gap = (f2 - f1) * 0.5 / ppf
    rng = np.random.default_rng(902)
    k = idx.max() + 1
    tilt_x = rng.normal(0.0, 0.02, k).astype(np.float32)[idx]
    tilt_y = rng.normal(0.0, 0.02, k).astype(np.float32)[idx]
    z = rng.normal(0.0, 0.006, k).astype(np.float32)[idx]
    plate = z - (tilt_x * ox + tilt_y * oy) / ppf
    open_ = pg.smoothstep(-0.8, 0.6, wnoise(n, 5, 2, 903))
    curl = 0.02 * pg.smoothstep(0.35, 0.03, gap) * open_
    crack = pg.smoothstep(0.06, 0.0, gap) * open_
    floor = pg.box_blur(plate, 2, True) - 0.05
    h = plate + curl
    h = h * (1.0 - crack) + floor * crack
    # Younger, finer cracks across the bigger plates.
    g1, g2, _, _, _ = voronoi(n, 900, 904, jitter=0.9)
    young = pg.smoothstep(0.035, 0.0, (g2 - g1) * 0.5 / ppf) * pg.smoothstep(0.12, 0.3, gap) * open_
    h = h - 0.012 * young + 0.003 * wnoise(n, 80, 2, 905) + 0.02 * wnoise(n, 3, 3, 906)
    ao = np.minimum(cavity_ao(h, 3, 0.04, 0.4, floor=0.5), 1.0 - 0.25 * crack)
    rough = 0.8 + 0.03 * wnoise(n, 6, 2, 907) + 0.12 * crack
    return save_ground("WASH", h, ao, rough, ppf, relief=1.5)


def soft_rock(p, ppf, seed):
    """The banks' soft sandstone and packed dirt on a p x p field (`ppf` pixels a foot): rounded crumbling lumps,
    shallow hollows where pieces have dropped out, crumbs over all of it. Returns (height, hollow mask)."""
    lumps = 0.08 * warp(p, 5, 3, 20.0, seed, 4)
    f1, _, idx, _, _ = voronoi(p, 400, seed + 5)
    rng = np.random.default_rng(seed + 6)
    k = idx.max() + 1
    on = (rng.random(k) < 0.25).astype(np.float32)[idx]
    rad = (0.25 + 0.3 * rng.random(k)).astype(np.float32)[idx]
    patchy = pg.smoothstep(-0.2, 0.8, unit(pg.fbm(p, p, 5, 5, 2, seed + 7)))
    hollow = on * np.clip(1.0 - (f1 / ppf / rad) ** 2, 0.0, 1.0) * patchy
    crumbs = 0.012 * unit(pg.fbm(p, p, 30, 30, 3, seed + 8)) + 0.004 * unit(pg.fbm(p, p, 120, 120, 2, seed + 9))
    return lumps - 0.05 * hollow + crumbs, hollow


def bank_maps(stem, h, ppf, n, seed):
    """Grit lodged in the bank's low places, then the tile maps."""
    lowness = pg.box_blur(h, 6, True) - h
    grit, _, _ = domes(h.shape[0], ppf, 700, (0.07, 0.4), seed, np.clip(pg.smoothstep(0.01, 0.05, lowness) + 0.1, 0, 1),
                       flat=0.6, embed=0.5)
    h = h + 0.7 * grit
    ao = cavity_ao(h, 5, 0.08, 0.3, floor=0.6)
    p = h.shape[0]
    rough = 0.88 + 0.03 * unit(pg.fbm(p, p, 6, 6, 2, seed + 1)) + 0.04 * pg.smoothstep(0.01, 0.05, lowness)
    return save_ground(stem, to_tile(h, n), to_tile(ao, n), to_tile(rough, n), ppf, wrap=False, relief=1.2)


def bank(n=512):
    """The canyon's rock (a tile map), on the banks' corners and the cross trenches: soft sandstone and packed dirt in
    rounded, crumbling lumps, shallow hollows where it has dropped out, grit lodged low. No grain, so it lies the same
    whichever way a tile turns."""
    p = SHOWN * (n // 64)
    ppf = p / CELL_FT
    h, _ = soft_rock(p, ppf, 1001)
    return bank_maps("BANK", h, ppf, n, 1010)


def rills(n=512):
    """The long trenches' banks (a tile map for the tiles that draw them, whose slope falls along the tile's x): the
    same soft rock cut by rills running down the fall line, a big one every three feet or so, fading in and out, finer
    ones between, rounded ribs left standing."""
    p = SHOWN * (n // 64)
    ppf = p / CELL_FT
    body, _ = soft_rock(p, ppf, 1101)
    u = np.arange(p, dtype=np.float32)
    xx, yy = np.meshgrid(u, u)
    wx = unit(pg.fbm(p, p, 3, 3, 2, 1102)) * 10.0
    wy = unit(pg.fbm(p, p, 4, 4, 2, 1103)) * 8.0
    big = unit(sample(pg.fbm(p, p, 3, 10, 3, 1104), xx + wx, yy + wy))
    small = unit(sample(pg.fbm(p, p, 5, 26, 3, 1105), xx + wx, yy + wy))
    # Each rill is a V cut along a zero line of an elongated field, the ribs between it and the next rounded.
    runs = pg.smoothstep(-0.6, 0.8, unit(pg.fbm(p, p, 4, 3, 2, 1106)))
    cut = 0.1 * runs * (np.tanh(np.abs(big) / 0.6) - 1.0) + 0.03 * (np.tanh(np.abs(small) / 0.5) - 1.0)
    h = 0.6 * body + cut
    return bank_maps("RILLS", h, ppf, n, 1110)


# The tiles of the long north-south trenches' banks (rock and dusty dirt) in the SN4DE sheet, whose rills run along the
# tile's x: two sets of four rows, each two tiles either side of the lane.
RILL_TILES = (126, 127, 130, 131, 144, 145, 148, 149, 162, 163, 166, 167, 180, 181, 184, 185,
              138, 139, 142, 143, 156, 157, 160, 161, 174, 175, 178, 179, 192, 193, 196, 197)


# The plank bridges: ground boxes two cells wide, SN4BRD00 on the west cell and SN4BRD01 on the east. The planks run
# across the tile (along x); the gaps between them, measured by eye and alike on both tiles, lie at texel y 3, 23.5,
# 37.5 and 50.5, and run on from one tile into the other.

DECK_GAPS = (3.0, 23.5, 37.5, 50.5)
DECK_TPX = 4  # map pixels a texel in the 256 deck maps
DECK_PPF = DECK_TPX * SHOWN / CELL_FT


def deck_pair(seed):
    """Both deck tiles' heights (west, east) as one field two tiles wide: weathered timbers with the grain along x,
    gaps 0.2 ft deep, eased edges, each timber a little proud or low and cupped, long checks along the grain. Returns
    (height, gap and check mask); coordinates count texels of the 60 a cell shows."""
    p = SHOWN * DECK_TPX
    w = 2 * p
    gx = (np.arange(w, dtype=np.float32) + 0.5) / DECK_TPX
    gy = (np.arange(p, dtype=np.float32) + 0.5) / DECK_TPX
    xx, yy = np.meshgrid(gx, gy)
    gaps = np.array([g - 2.0 for g in DECK_GAPS], np.float32)
    dist = np.full(yy.shape, 1e9, np.float32)
    for g in gaps:
        dist = np.minimum(dist, np.abs(wrap_d(yy - g, SHOWN)))
    pid = (np.searchsorted(gaps, yy, side="right") - 1) % len(gaps)
    rng = np.random.default_rng(seed)
    proud = rng.normal(0.0, 0.03, len(gaps))
    cup = rng.normal(0.0, 0.05, len(gaps))
    lo = gaps[pid]
    hi = np.append(gaps[1:], gaps[0] + SHOWN)[pid]
    ss = np.where(yy < lo, yy + SHOWN, yy)
    across = (2.0 * (ss - lo) / (hi - lo) - 1.0).astype(np.float32)
    gap = pg.smoothstep(0.8, 0.45, dist)
    ease = pg.smoothstep(0.45, 1.5, dist)
    streak = unit(pg.fbm(w, p, 4, 45, 3, seed + 1))
    fine = unit(pg.fbm(w, p, 8, 110, 2, seed + 2))
    knotty = unit(pg.fbm(w, p, 10, 10, 2, seed + 3))
    checks = np.zeros(yy.shape, np.float32)
    for _ in range(30):
        c_s = rng.random() * SHOWN
        x0 = rng.random() * 2 * SHOWN
        ln = 6 + rng.random() * 30
        d_s = np.abs(wrap_d(yy - c_s, SHOWN))
        d_x = wrap_d(xx - x0, 2 * SHOWN)
        along = pg.smoothstep(0.0, 3.0, d_x + ln / 2) * pg.smoothstep(0.0, 3.0, ln / 2 - d_x)
        checks = np.maximum(checks, pg.smoothstep(0.35, 0.08, d_s) * along * pg.smoothstep(0.9, 1.6, dist))
    h = proud[pid] + cup[pid] * across * across - 0.04 * (1.0 - ease)
    h = h + 0.03 * np.tanh(1.5 * streak) + 0.008 * fine + 0.012 * knotty - 0.05 * checks
    h = h * (1.0 - gap) - 0.2 * gap
    return h, np.maximum(gap, 0.6 * checks)


def decks(seed=1101):
    n = 64 * DECK_TPX
    p = SHOWN * DECK_TPX
    h, gapm = deck_pair(seed)
    ao = np.minimum(cavity_ao(h, 3, 0.1, 0.5), 1.0 - 0.7 * gapm)
    rough = 0.84 + 0.02 * unit(pg.fbm(2 * p, p, 16, 8, 2, seed + 4)) + 0.08 * gapm
    written = []
    j = np.arange(n) - 2 * DECK_TPX
    for stem, x0 in (("DECK_W", 0), ("DECK_E", p)):
        rows, cols = np.ix_(j % p, (x0 + j) % (2 * p))
        written += save_ground(stem, h[rows, cols], ao[rows, cols], rough[rows, cols], DECK_PPF, wrap=False,
                               relief=2.2)
    return written


def model_rule(name, stem, preset, maps=None, **layer):
    out = {"name": name, "target": {"scope": "track-model", "texture": stem}, "layer": {"preset": preset}}
    out["layer"].update(layer)
    if maps:
        out["layer"]["autoSynthesize"] = False
        out["layer"]["normalMap"] = f"maps/{maps}_N.png"
        out["layer"]["ormMap"] = f"maps/{maps}_ORM.png"
    return out


def manifest():
    flat_print = dict(metallic=0.05, clearcoatRoughness=0.3, wetRoughness=0.45, wetDarken=0.1, autoSynthesize=False)
    rules = [
        model_rule("SNAKE motorhome (gelcoat body, tinted glass in gaskets, tyres and chrome hubcaps, ribbed siding)",
                   "SRV", "automotive-paint", "SRV", clearcoatRoughness=0.1, normalStrength=1.0, aoStrength=0.8,
                   wetRoughness=0.3, wetDarken=0.05),
        model_rule("SNAKE pit block with painted lettering (concrete, lettering flat)", "PITSIGN1", "concrete",
                   "PITSIGN1", normalStrength=1.0, aoStrength=0.75),
        model_rule("SNAKE pit block rusted cladding", "PITSIGN2", "rusted-metal", "PITSIGN2", normalStrength=1.0,
                   aoStrength=0.75),
        model_rule("SNAKE pit block with a bevelled frame (painted mark flat)", "PITSIGN3", "concrete", "PITSIGN3",
                   normalStrength=1.0, aoStrength=0.75),
        model_rule("SNAKE pit block grimy concrete", "PITSIGN4", "concrete", "PITSIGN4", normalStrength=1.0,
                   aoStrength=0.75),
        model_rule("SNAKE arrow sign back (weathered plywood, steel edge strip)", "SN4ARW2", "wood", "SN4ARW2",
                   normalStrength=1.0, aoStrength=0.75),
        model_rule("SNAKE arrow sign back, other hand (same plywood maps)", "SN4ARW22", "wood", "SN4ARW2",
                   normalStrength=1.0, aoStrength=0.75),
        model_rule("SNAKE arrow sign faces (printed paint on board, kept flat)", "SN4ARW1", "painted-metal",
                   roughness=0.5, clearcoat=0.2, **flat_print),
        model_rule("SNAKE arrow sign faces, other hand (printed paint on board, kept flat)", "SN4ARW21",
                   "painted-metal", roughness=0.5, clearcoat=0.2, **flat_print),
        model_rule("SNAKE checkpoint number discs 1 to 5 (printed paint, kept flat)", "SN4CHK?1", "painted-metal",
                   roughness=0.48, clearcoat=0.25, **flat_print),
        model_rule("SNAKE checkpoint mounds 1 to 5 (packed sandy earth, grit, pebbles)", "SN4CHK?2", "sand",
                   "SN4CHK2", roughness=0.92, metallic=0.0, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.4,
                   wetDarken=0.36),
        model_rule("SNAKE pit tents (canvas)", "STENT?", "fabric", roughness=0.9, normalStrength=0.8, aoStrength=0.7,
                   wetRoughness=0.7, wetDarken=0.32),
        model_rule("SNAKE cattle skeleton (bleached bone)", "SKELTN?", "generic", roughness=0.66, metallic=0.0,
                   clearcoat=0.05, normalStrength=0.8, aoStrength=0.75, wetRoughness=0.45, wetDarken=0.18),
    ]
    # The ground. Later rules win: surface kinds first, then texture patterns.
    pan = dict(roughness=0.9, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.36, wetDarken=0.38)
    churn = dict(roughness=0.93, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.34, wetDarken=0.4)
    silt = dict(roughness=0.82, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.26, wetDarken=0.36)
    rock = dict(roughness=0.88, normalStrength=1.0, aoStrength=0.9, wetRoughness=0.34, wetDarken=0.32)
    wood = dict(roughness=0.84, metallic=0.0, normalStrength=1.0, aoStrength=0.9, wetRoughness=0.42, wetDarken=0.32)
    rules += [
        ground("dirt (the course's churned lanes)", "dirt", "CHURN", kind="dirt", feet=32, **churn),
        ground("default (the canyon floor's mixed tiles: hardpan)", "dirt", "HARDPAN", kind="default", feet=32, **pan),
        ground("rock (the trench banks' eroded sandstone)", "rock", "BANK", kind="rock", **rock),
        ground("wood (the plank bridges)", "wood", kind="wood", **wood),
        ground("the canyon floor (SN4DRC tiles): hardpan", "dirt", "HARDPAN", texture="SN4DRC*", feet=32, **pan),
        ground("the dry washes (SN4DRE tiles): cracked silt", "dirt", "WASH", texture="SN4DRE*", feet=16, **silt),
        ground("the dry washes (the SN4MA block): cracked silt", "dirt", "WASH", texture="SN4MA*", feet=16, **silt),
    ]
    rules += [ground(f"the long trenches' banks (SN4DE{i}): rills down the fall line", "rock", "RILLS",
                     texture=f"SN4DE{i}", **rock) for i in RILL_TILES]
    rules += [
        ground("west bridge deck (SN4BRD00): weathered timbers", "wood", "DECK_W", texture="SN4BRD00", **wood),
        ground("east bridge deck (SN4BRD01): weathered timbers", "wood", "DECK_E", texture="SN4BRD01", **wood),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "SNAKE Canyon Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the stock canyon track SNAKE: a parked motorhome "
        "with gelcoat paint, tinted glass in rubber gaskets, tyres, chrome hubcaps and ribbed siding, concrete and "
        "rusted pit wall blocks with their painted marks kept flat, flat printed arrow and checkpoint sign faces on "
        "weathered plywood backs, sandy checkpoint mounds, canvas tents, bleached bone, and the ground: desert hardpan "
        "on the canyon floor, churned lanes, cracked silt in the dry washes, eroded sandstone banks and the plank "
        "bridges. Maps are built from math and seeded noise only and contain zero copyrighted game data.",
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
    for fn in (motorhome, pit_block_lettered, pit_block_framed, pit_rust, pit_concrete, sign_back, mound, hardpan,
               churned, wash, bank, rills, decks):
        fn()
    manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
