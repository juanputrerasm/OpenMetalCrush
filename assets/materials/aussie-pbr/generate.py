#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track The Outback (AUSSIE.SIT, OUTBACK.POD).

The red sandstone arches of the start and the checkpoints (with their weathered plank signs and the start's steel lamp
beam), the scattered boulders, the cholla cactus and the oil pumpjack, plus scalar materials for the agave and the
barbed wire fence. The shared rail cars and the cow are in stock-track-shared-pbr.

The ground (AUSSIE.TEX, 64x64 tiles on 32 ft cells, of which a cell shows the middle 60 texels):
  - the red sand that fills the world (8GBSD00 and the sand kind): wind ripples on low swells, a world-space map;
  - the orange gibber plain around the course (8GCLC143 and the dirt kind): a mosaic of small varnished stones set in
    red earth, world space;
  - the course loop (8GTRN tiles, the jumps): loose earth and gibber crossed by old tire tracks, world space, and on its
    straights (8GTRN07, 20, 76 to 79) the worn lane where the stock art paints it, with ruts along it, tile space;
  - the rock outcrops (8GDT100, 8GLDRT, 8GGGD and the rock kind): angular rubble and boulders, world space;
  - the railway (TRK8300): rails on sleepers in a ballast bed where the stock art draws them, tile space.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the rectangles, lane edges and rail lines were measured by eye on the stock textures, in their own
pixels, origin at the top left. The painted numbers and arrows on the signs keep their boards nearly flat.

    python3 assets/materials/aussie-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "AUSSIE"

# ---------------------------------------------------------------------------------------------------------------------
# Helpers (stock pixels throughout)


def seg_dist(s, x0, y0, x1, y1):
    dx, dy = x1 - x0, y1 - y0
    t = np.clip(((s.xx - x0) * dx + (s.yy - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0.0, 1.0)
    return np.hypot(s.xx - (x0 + t * dx), s.yy - (y0 + t * dy))


def rod(s, x0, y0, x1, y1, width):
    d = seg_dist(s, x0, y0, x1, y1)
    r = width * 0.5
    return pg.smoothstep(r + 0.5, r - 0.4, d), pg.cylinder(d / r)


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


def sandstone(s, box, seed, amp=0.3):
    """Wind-worn red sandstone: soft lumps, bedding planes swept by the wind, fine sand pitting."""
    m = s.rect(*box)
    n = s.noise(7, 4, seed)
    wob = (s.noise(3, 2, seed + 1) - 0.5) * 12.0
    beds = np.abs(np.sin((s.yy + wob) * np.pi / 13.0)) ** 0.5
    pits = s.noise(64, 2, seed + 2)
    s.paint(m, rough=0.88 + (n - 0.5) * 0.06, metal=0.0, cc=0.0, ao=1.0,
            height=amp * (n - 0.5) + 0.1 * beds + 0.05 * (pits - 0.5))


def boards(s, box, n, vertical, seed, flat=None):
    """Weathered planks with gaps, grain along each board and worn edges; `flat` (0..1) calms the painted middle."""
    x0, y0, x1, y1 = box
    m = s.rect(*box)
    across = s.xx if vertical else s.yy
    w = ((x1 - x0) if vertical else (y1 - y0)) / n
    f = (across - (x0 if vertical else y0)) % w
    gap = pg.smoothstep(1.0, 0.25, np.minimum(f, w - f))
    if flat is not None:
        gap = gap * (1.0 - flat)
    if vertical:
        streak = pg.fbm(s.size, s.h, 40, 3, 3, seed)
    else:
        streak = pg.fbm(s.size, s.h, 3, 40, 3, seed)
    h = (1.0 - gap) * (0.22 + 0.16 * (streak - 0.5)) * plate(s, *box, 2.0) + grain(s, 10, 0.06, seed + 1)
    if flat is not None:
        h = h * (1.0 - 0.8 * flat) + 0.18 * flat
    s.paint(m, rough=0.82 + (streak - 0.5) * 0.12, metal=0.0, cc=0.0, ao=1.0 - 0.4 * gap, height=h)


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
# Arches and signs. Each sign: (box, number of boards, boards run vertically, centre and radii of its painted mark).


def arch_sheet(stem, rock_box, signs, seed, size=256):
    s = pg.Surface(size, 256, rough=0.85)
    sandstone(s, rock_box, seed)
    for i, (box, n, vertical, mark) in enumerate(signs):
        cx, cy, rx, ry = mark
        boards(s, box, n, vertical, seed + 10 + i, flat=s.ellipse(cx, cy, rx, ry, 0.35))
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, stem, strength=2.4)


def otstrt(size=256):
    s = pg.Surface(size, 256, rough=0.85)
    sandstone(s, (0, 0, 256, 112), 41)
    # The lamp beam: a painted steel channel, twisted cables at each end, a hexagonal plank plaque in the middle.
    beam = s.rect(0, 113, 209, 169)
    s.paint(beam, rough=0.48, metal=0.6, cc=0.06, ao=1.0, height=0.15 * plate(s, 0, 113, 209, 169, 1.5) + grain(s, 24, 0.03, 42))
    for y in (116.0, 165.5):
        mk, prof = rod(s, 0, y, 209, y, 3.0)
        lift(s, mk * beam, 0.3 * prof + 0.15)
    for xa, xb in ((0, 60), (156, 209)):
        cable = s.rect(xa, 141, xb, 151)
        twist = 0.5 + 0.5 * np.sin((s.xx * 1.4 + s.yy * 1.1))
        s.paint(cable, rough=0.4, metal=0.82, cc=0.0, height=0.25 + 0.15 * twist * pg.cylinder((s.yy - 146.0) / 5.0))
    hexagon = pg.box_blur(s.poly([(60, 141), (74, 119), (138, 119), (151, 141), (138, 165), (74, 165)]), 1)
    keep = {k: getattr(s, k).copy() for k in ("height", "ao", "rough", "metal", "cc")}
    boards(s, (60, 119, 152, 166), 3, False, 43)
    for k, v in keep.items():  # the plaque only inside its hexagon, raised off the beam
        setattr(s, k, v * (1.0 - hexagon) + getattr(s, k) * hexagon)
    s.height += 0.15 * hexagon
    strip = s.rect(0, 169, 64, 177)
    s.paint(strip, rough=0.42, metal=0.8, cc=0.0, height=0.15 * pg.cylinder((s.yy - 173.0) / 4.0))
    # Lamp lenses (the game lights the start lamps; no glow here).
    for x0, y0 in ((212, 117), (0, 178)):
        mk = s.rect(x0, y0, x0 + 15, y0 + 15)
        s.paint(mk, rough=0.08, metal=0.0, cc=0.95, ao=1.0, height=0.1 + 0.2 * pg.cylinder(np.hypot(s.xx - x0 - 7.5, s.yy - y0 - 7.5) / 9.0))
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "OTSTRT", strength=2.4)


def boulder(size=128):
    """Shared by ROCK1 to ROCK4 (one tiling sandstone texture)."""
    s = pg.Surface(size, 64, rough=0.86)
    n = pg.fbm(size, size, 4, 4, 4, 51)
    f = pg.fbm(size, size, 12, 12, 2, 52)
    wob = (pg.fbm(size, size, 2, 2, 2, 53) - 0.5) * 8.0
    beds = np.abs(np.sin((s.yy + wob) * 2 * np.pi / 16.0)) ** 0.6
    s.paint(np.ones_like(s.xx), rough=0.85 + (n - 0.5) * 0.08, height=0.4 * (n - 0.5) + 0.12 * beds + 0.08 * (f - 0.5))
    cavity(s, 2.0, 1.4, wrap=True)
    return s.save(MAPS, "ROCK", strength=2.4, wrap=True)


def cactus(size=256):
    """Cholla: knobbly jointed stems; the card's own silhouette gives the shape, the map the knobs and spine sheen."""
    s = pg.Surface(size, 256, rough=0.62)
    knobs = pg.fbm(size, size, 26, 26, 2, 61)
    lumps = pg.fbm(size, size, 7, 7, 3, 62)
    s.paint(np.ones_like(s.xx), rough=0.58 + (knobs - 0.5) * 0.3, metal=0.0, cc=0.08,
            height=0.3 * (knobs - 0.5) + 0.2 * (lumps - 0.5))
    trunk = s.rect(70, 170, 190, 256, 10.0)  # older woody base
    s.paint(trunk, rough=0.86, cc=0.0, height=s.height + 0.1 * pg.fbm(size, size, 40, 3, 2, 63))
    cavity(s, 3.0, 1.4)
    return s.save(MAPS, "02CACTUS", strength=2.2)


def pumpjack(size=128):
    s = pg.Surface(size, 64, rough=0.5, metal=0.4, cc=0.15)
    PAINT = dict(rough=0.48, metal=0.35, cc=0.18, ao=1.0)
    for box in ((0, 0, 34, 27), (34, 0, 43, 27), (44, 0, 63, 20), (0, 29, 35, 55), (36, 29, 63, 64), (0, 55, 26, 64)):
        m = s.rect(*box)
        s.paint(m, **PAINT)
        s.paint(m, height=0.15 * plate(s, *box, 1.0) + grain(s, 10, 0.04, 70 + box[0] + box[1]))
    # Walking beam: a flange and web running along the top block.
    s.height -= s.rect(0, 0, 34, 27) * 0.18 * pg.smoothstep(1.0, 0.0, np.abs(s.yy - 9.5) - 1.5)
    # Weathered counterweight and crank: rougher, a touch of rust.
    for box in ((0, 29, 35, 55), (36, 29, 63, 64)):
        m = s.rect(*box)
        n = s.noise(8, 3, 71 + box[0])
        s.paint(m, rough=0.62 + n * 0.2, metal=0.3)
    cavity(s, 1.5, 1.4)
    return s.save(MAPS, "PJ0", strength=2.2)


# ---------------------------------------------------------------------------------------------------------------------
# The ground. Heights are in feet, so `save_ground` turns them into normals at their true slope times a relief factor
# (each map's own, set by eye in renders at game distance). A world map lies with its +X along game +X and its top
# toward game +Z, and repeats every `feet`; a tile map covers the 64x64 tile as its diffuse does (texel 0 at its left
# edge), of which a cell shows texels 2 to 62 (60 texels over 32 ft). The recipes for ripples, set stones and tire
# tracks follow assets/materials/baja-pbr/generate.py, with the outback's own sizes.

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


def ripples(n, k, seed, crest=0.68, meander=0.9, wiggle=0.12, defects=14):
    """Wind ripple profile in 0..1 on a world map: crests across the whole-number wave vector `k` (cycles along x and
    y a repeat, so it tiles), meandering, with crest ends and forks (pairs of phase defects), a long windward slope
    and a short steep lee."""
    u = (np.arange(n, dtype=np.float32) + 0.5) / n
    xx, yy = np.meshgrid(u, u)
    phase = 2 * np.pi * (k[0] * xx + k[1] * yy)
    phase += 2 * np.pi * meander * wnoise(n, 3, 3, seed)
    phase += 2 * np.pi * wiggle * wnoise(n, 14, 2, seed + 1)
    lam = 1.0 / np.hypot(*k)
    rng = np.random.default_rng(seed + 2)
    for _ in range(defects):
        cx, cy = rng.random(2)
        ang = rng.random() * 2 * np.pi
        half = lam * (0.6 + rng.random() * 1.2)
        ox, oy = np.cos(ang) * half, np.sin(ang) * half
        dx, dy = wrap_d(xx - cx), wrap_d(yy - cy)
        sub = (np.arctan2(dy - oy, dx - ox) - np.arctan2(dy + oy, dx + ox) + np.pi) % (2 * np.pi) - np.pi
        reach = lam * 8.0
        phase += np.sign(rng.random() - 0.5) * sub * pg.smoothstep(reach, reach * 0.5, np.hypot(dx, dy))
    t = (phase / (2 * np.pi)) % 1.0
    s = np.where(t < crest, t / crest, (1.0 - t) / (1.0 - crest))
    return s * s * (3.0 - 2.0 * s)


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


def voronoi(n, cells, seed, jitter=0.85):
    """Tileable jittered-grid Voronoi over an n x n map with `cells` x `cells` sites: the distances to the nearest and
    second nearest site (in cells), the nearest site's index and the offset from it (cells)."""
    rng = np.random.default_rng(seed)
    pts = (rng.random((cells, cells, 2)) * jitter + (1.0 - jitter) * 0.5).astype(np.float32)
    u = (np.arange(n, dtype=np.float32) + 0.5) / n * cells
    gx, gy = np.meshgrid(u, u)
    bx, by = np.floor(gx).astype(np.int32), np.floor(gy).astype(np.int32)
    f1 = np.full((n, n), 1e9, np.float32)
    f2 = np.full((n, n), 1e9, np.float32)
    idx = np.zeros((n, n), np.int32)
    ox = np.zeros((n, n), np.float32)
    oy = np.zeros((n, n), np.float32)
    for dj in (-1, 0, 1):
        for di in (-1, 0, 1):
            cx, cy = bx + di, by + dj
            mx, my = cx % cells, cy % cells
            dx = gx - (cx + pts[my, mx, 0])
            dy = gy - (cy + pts[my, mx, 1])
            d = np.sqrt(dx * dx + dy * dy)
            closer = d < f1
            f2 = np.where(closer, f1, np.minimum(f2, d))
            idx = np.where(closer, my * cells + mx, idx)
            ox = np.where(closer, dx, ox)
            oy = np.where(closer, dy, oy)
            f1 = np.where(closer, d, f1)
    return f1, f2, idx, ox, oy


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


def red_sand(n=512, feet=32.0):
    """The red sand that fills the world: wind ripples two thirds of a foot apart and half an inch high, crests running
    across the prevailing wind, strong in patches and faint between, over low swells a few feet across, and a few
    gibber stones the wind has bared."""
    ppf = n / feet
    prof = ripples(n, (29, -33), 111, crest=0.7, defects=26)
    patch = 0.3 + 0.7 * pg.smoothstep(-0.9, 0.9, wnoise(n, 5, 3, 112))
    form = 0.04 * prof * patch + 0.05 * wnoise(n, 5, 3, 113)
    h = form + 0.004 * wnoise(n, 24, 2, 114)
    dens = 0.15 * pg.smoothstep(0.6, 1.8, wnoise(n, 4, 2, 115))
    top, srough, smask = stones(n, ppf, 60, (0.1, 0.3), 116, dens, embed=0.35, rng_rough=(0.6, 0.72))
    h = h + top
    ao = np.minimum(cavity_ao(form, 4, 0.02, 0.15), cavity_ao(top, 2, 0.02, 0.3))
    rough = 0.93 + 0.03 * (prof - 0.5) * patch
    rough = rough * (1.0 - smask) + srough * smask
    return save_ground("SAND", h, ao, rough, ppf, relief=3.0)


def gibber(n=512, feet=16.0):
    """The gibber plain: a close mosaic of rounded stones an inch to a few inches across, polished dark by desert
    varnish, set half into packed red earth, thicker in some places than others, with a few larger cobbles."""
    ppf = n / feet
    dens = np.clip(0.45 + 0.55 * pg.smoothstep(-1.0, 1.0, wnoise(n, 4, 3, 121)), 0.0, 1.0)
    base = 0.02 * wnoise(n, 4, 3, 122) + 0.004 * wnoise(n, 24, 2, 123)
    top, srough, smask = stones(n, ppf, 7500, (0.1, 0.35), 124, dens, flat=0.5, embed=0.45, rng_rough=(0.5, 0.66))
    big, brough, bmask = stones(n, ppf, 70, (0.26, 0.25), 125, dens, flat=0.5, embed=0.4, rng_rough=(0.5, 0.62))
    win = big > top
    top = np.maximum(top, big)
    srough = np.where(win, brough, srough)
    smask = np.maximum(smask, bmask)
    h = base + top + smask * 0.002 * wnoise(n, 64, 2, 126)
    ao = cavity_ao(base + top, 3, 0.04, 0.35, floor=0.55)
    rough = 0.9 * (1.0 - smask) + srough * smask
    return save_ground("GIBBER", h, ao, rough, ppf, relief=1.3)


def course(n=512, feet=32.0):
    """The course on its corners and wherever the trucks leave the lanes: earth loosened by the trucks over the gibber,
    crossed by old tire tracks every way, stretches worn away, clods thrown up, and the larger stones left behind."""
    ppf = n / feet
    rng = np.random.default_rng(131)
    paths = []
    ages = (0.1, 0.05, 0.12, 0.0, 0.14, 0.04, 0.08, 0.0, 0.06, 0.1, 0.03)
    dirs = ((1, 0), (0, 1), (1, 0), (0, 1), (1, 0), (0, 1), (1, 1), (1, -1), (2, 1), (1, -2), (1, 2))
    for i, d in enumerate(dirs):
        paths.append((d, rng.random() * feet, 0.5 + rng.random() * 0.8, 3.3 + rng.random() * 0.5,
                      0.035 + rng.random() * 0.03, 0.62 + rng.random() * 0.12, ages[i]))
    dig, berm, mask = tire_paths(n, feet, paths, 132)
    clods = 0.03 * pg.smoothstep(0.55, 1.6, wnoise(n, 40, 2, 133)) * (1.0 - 0.7 * mask)
    form = 0.03 * wnoise(n, 6, 3, 134) + dig + berm + clods
    h = form + 0.005 * wnoise(n, 32, 2, 135)
    dens = 0.3 + 0.7 * pg.smoothstep(-0.5, 1.5, wnoise(n, 4, 2, 136))
    top, srough, smask = stones(n, ppf, 520, (0.13, 0.35), 137, dens * (1.0 - 0.6 * mask), embed=0.4,
                                rng_rough=(0.52, 0.68))
    h = h + top
    ao = np.minimum(cavity_ao(form, 3, 0.03, 0.35), cavity_ao(top, 2, 0.02, 0.35))
    rough = 0.9 + 0.04 * np.clip(berm / 0.02, 0, 1) - 0.03 * mask
    rough = rough * (1.0 - smask) + srough * smask
    return save_ground("COURSE", h, ao, rough, ppf, relief=2.6)


def rubble(n=512, feet=32.0):
    """The rock outcrops: weathered blocks of dark ironstone a foot to three across, broken angular rock between them
    and gritty fines in the gaps, the blocks rounded a little by the weather."""
    ppf = n / feet
    dens = pg.smoothstep(-1.2, 1.2, wnoise(n, 3, 2, 140))
    fines = 0.05 * wnoise(n, 5, 3, 143) + 0.012 * wnoise(n, 40, 2, 144) - 0.04 * dens
    grit, grough, gmask = rocks(n, ppf, 2600, (0.12, 0.3), 145, rise=0.45, rng_rough=(0.8, 0.9),
                                into=(fines, np.full((n, n), 0.93, np.float32)))
    mid, mrough, mmask = rocks(n, ppf, 900, (0.36, 0.35), 142, rise=0.5, into=(grit, grough))
    h, rough, bmask = rocks(n, ppf, 150, (0.85, 0.35), 141, rise=0.5, rng_rough=(0.72, 0.84), into=(mid, mrough))
    face = np.maximum(np.maximum(gmask, mmask), bmask)
    # Weathered faces: pitting and the fine grain of the stone.
    h = pg.box_blur(h, 1, True) + face * (0.01 * wnoise(n, 40, 2, 146) + 0.005 * wnoise(n, 96, 1, 147))
    ao = np.minimum(cavity_ao(h, 4, 0.12, 0.55, floor=0.35), cavity_ao(h, 12, 0.3, 0.3, floor=0.5))
    return save_ground("RUBBLE", h, ao, rough, ppf, relief=1.0)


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


def rut_tile(stem, axis, lane, tracks, seed, n=256):
    """A straight course tile: the worn lane where the stock art paints it (texels across, measured by eye; an edge
    off the tile where the lane runs on into the next cell), the trucks' ruts dug along it with churned earth inside,
    earth heaped along its edge, gibber beside it. `axis` "y": the lane runs down the tile; "x": across it. The noise
    that runs across the lane boundary between paired tiles is seeded alike in all of them, so it meets."""
    xx, yy = tile_xy(n)
    across, along_i = (xx, 0) if axis == "y" else (yy, 1)
    w0 = 0.8 * tnoise1(5, seed, n)
    w1 = 0.8 * tnoise1(5, seed + 1, n)
    wc = 0.6 * tnoise1(4, seed + 2, n)
    if along_i == 0:
        w0, w1, wc = w0[:, None], w1[:, None], wc[:, None]
    else:
        w0, w1, wc = w0[None, :], w1[None, :], wc[None, :]
    c0, c1 = lane[0] + w0, lane[1] + w1
    inner = sstep(c0 - 1.0, c0 + 2.5, across) * sstep(c1 + 1.0, c1 - 2.5, across)
    along = yy if axis == "y" else xx
    tpf = (n / 64.0) * SHOWN / CELL_FT  # map pixels a foot
    h = 0.025 * tnoise(10, 3, 701, n) + 0.004 * tnoise(40, 2, 702, n)
    # Gibber beside the lane: small stones, few where the lane's loose earth has spilled over.
    rng = np.random.default_rng(seed + 9)
    outside = 1.0 - inner
    gstone = np.zeros_like(h)
    for _ in range(int(420 * (n / 256.0) ** 2)):
        cx, cy = rng.random(2) * 64.0
        r = 0.42 * np.exp(rng.normal(0.0, 0.3)) * (n / 64.0)  # texels to map pixels
        ix, iy = int(cx * n / 64.0), int(cy * n / 64.0)
        if outside[iy % n, ix % n] < 0.5:
            continue
        e = int(np.ceil(r)) + 1
        ys, xs = np.arange(iy - e, iy + e + 1), np.arange(ix - e, ix + e + 1)
        gx, gy = np.meshgrid(xs + 0.5 - cx * n / 64.0, ys + 0.5 - cy * n / 64.0)
        dome = pg.smoothstep(1.0, 0.5, np.hypot(gx, gy) / r) * (r / tpf) * 0.45
        ys, xs = ys % n, xs % n
        gstone[np.ix_(ys, xs)] = np.maximum(gstone[np.ix_(ys, xs)], dome)
    h += gstone * outside
    h -= 0.15 * inner
    lug_fill = pg.smoothstep(-0.2, 1.0, tnoise(12, 2, seed + 8, n))
    for k, (tc, td) in enumerate(tracks):
        off = across - tc - wc
        d = np.abs(off)
        trough = np.where(d < 3.6, np.cos(np.pi * d / 7.2) ** 2, 0.0) * inner
        stagger = 0.5 * pg.smoothstep(-0.3, 0.3, off)
        ph = (along - 2.0) * 49.0 / SHOWN + 0.35 * d / 3.4 + stagger + 0.37 * k
        lug = pg.smoothstep(0.3, 0.8, 0.5 + 0.5 * np.cos(2 * np.pi * ph))
        lug *= pg.smoothstep(3.3, 2.5, d) * pg.smoothstep(0.1, 0.6, d)
        ridge = np.exp(-(((d - 4.3) / 0.9) ** 2)) * inner  # the earth pushed up beside each rut
        h += -td * trough - 0.035 * lug * lug_fill * inner + 0.4 * td * ridge
    churn = 0.016 * tnoise(14, 3, 703, n) + 0.005 * tnoise(40, 2, 704, n)
    clods = 0.025 * pg.smoothstep(0.7, 1.9, tnoise(30, 2, 705, n))
    h += (churn + clods) * inner
    heap = 0.08 * (1.0 + 0.5 * tnoise(6, 2, seed + 6, n))
    berm = np.exp(-(((across - (c0 - 1.4)) / 1.4) ** 2)) + np.exp(-(((across - (c1 + 1.4)) / 1.4) ** 2))
    h += heap * berm
    ao = np.minimum(cavity_ao(h, max(1, n // 64), 0.04, 0.35, wrap=False), cavity_ao(gstone, 1, 0.02, 0.3, wrap=False))
    rough = 0.9 + 0.04 * inner + 0.03 * np.clip(berm, 0, 1) - 0.3 * pg.smoothstep(0.01, 0.04, gstone) * outside
    return save_ground(stem, h, ao, rough, tpf, wrap=False, relief=3.0)


def rail(n=256):
    """The railway (TRK8300): two rails along the tile on three sleepers in a bed of dark ballast, red sand at its
    edges. Measured by eye, in texels: the ballast from about y 10 to 54, its shoulders reaching out a little past the
    sleepers' ends; sleepers at x 10.5 to 18, 28.5 to 36 and 46.5 to 55, from y 9.5 to 54.5; the rail heads along
    y 17.6 to 20 and 44 to 46.4; the tie plates under them on each sleeper."""
    xx, yy = tile_xy(n)
    tpf = (n / 64.0) * SHOWN / CELL_FT
    sleepers = ((10.5, 18.0), (28.5, 36.0), (46.5, 55.0))
    near = np.zeros_like(xx)
    for x0, x1 in sleepers:
        near = np.maximum(near, sstep(x0 - 3.0, x0 + 1.0, xx) * sstep(x1 + 3.0, x1 - 1.0, xx))
    top_e = 12.5 - 3.0 * near + 0.8 * tnoise1(6, 801, n)[None, :]
    bot_e = 53.0 + 2.0 * near + 0.8 * tnoise1(6, 802, n)[None, :]
    bed = sstep(top_e - 1.5, top_e + 2.0, yy) * sstep(bot_e + 1.5, bot_e - 2.0, yy)
    sand = 0.01 * tnoise(8, 3, 803, n) + 0.003 * tnoise(30, 2, 804, n)
    # Ballast: crushed stone, angular lumps two to four inches across.
    nb = 60  # lumps across the 60 texels shown
    f1, f2, idx, ox, oy = voronoi(SHOWN * (n // 64), nb, 805)
    pick = (np.arange(n) - 2 * (n // 64)) % (SHOWN * (n // 64))
    ix = np.ix_(pick, pick)
    f1, f2, idx, ox, oy = f1[ix], f2[ix], idx[ix], ox[ix], oy[ix]
    rng = np.random.default_rng(806)
    hh = rng.uniform(0.06, 0.12, nb * nb).astype(np.float32)
    tilt = rng.normal(0.0, 0.5, (2, nb * nb)).astype(np.float32)
    lump = hh[idx] * (0.5 + 0.5 * sstep(0.04, 0.2, (f2 - f1) * 0.5)) * (1.0 + tilt[0][idx] * ox + tilt[1][idx] * oy)
    ballast = 0.35 * bed + lump * bed
    h = sand * (1.0 - bed) + ballast
    rough = 0.92 * (1.0 - bed) + (0.8 + 0.06 * tnoise(20, 2, 807, n)) * bed
    metal = np.zeros_like(h)
    ao_extra = np.ones_like(h)
    # Sleepers: weathered hardwood, the grain across the track, checks along it, a little proud of the ballast.
    grain = tnoise(40, 3, 808, n, cells_y=3)
    for i, (x0, x1) in enumerate(sleepers):
        m = sstep(x0 - 0.3, x0 + 0.5, xx) * sstep(x1 + 0.3, x1 - 0.5, xx) * sstep(9.2, 10.0, yy) * sstep(54.8, 54.0, yy)
        ease = sstep(x0, x0 + 1.2, xx) * sstep(x1, x1 - 1.2, xx)
        checks = pg.smoothstep(0.25, 0.05, np.abs(xx - (x0 + x1) * 0.5 - 1.2 * (i - 1))) * sstep(14.0, 20.0, yy) \
            * sstep(50.0, 44.0, yy)
        sh = 0.5 + 0.06 * ease + 0.012 * np.tanh(1.5 * grain) - 0.05 * checks
        h = h * (1.0 - m) + sh * m
        rough = rough * (1.0 - m) + (0.82 + 0.04 * grain) * m
        ao_extra = np.minimum(ao_extra, 1.0 - 0.5 * checks * m)
    # Tie plates: rusty steel under each rail on each sleeper, with spike heads.
    for yc in (18.8, 45.2):
        for x0, x1 in sleepers:
            pm = sstep(x0 + 0.2, x0 + 1.0, xx) * sstep(x1 - 0.2, x1 - 1.0, xx) * sstep(yc - 4.0, yc - 3.4, yy) \
                * sstep(yc + 4.0, yc + 3.4, yy)
            h = np.maximum(h, (0.6 + 0.01 * tnoise(30, 1, 809, n)) * pm + h * (1.0 - pm))
            rough = rough * (1.0 - pm) + 0.74 * pm
            metal = metal * (1.0 - pm) + 0.45 * pm
            for sx in (x0 + 1.8, x1 - 1.8):
                for sy in (yc - 2.9, yc + 2.9):
                    sm = pg.smoothstep(0.75, 0.35, np.hypot(xx - sx, yy - sy))
                    h = np.maximum(h, 0.66 * sm)
    # Rails: a rounded head on a web, the running surface bright where the wheels polish it, the sides rusty.
    for yc in (18.8, 45.2):
        d = np.abs(yy - yc)
        head = sstep(1.55, 1.0, d)
        crown = np.sqrt(np.clip(1.0 - (d / 1.4) ** 2, 0.0, 1.0))
        rh = 0.95 + 0.06 * crown
        h = np.maximum(h, rh * head + h * (1.0 - head))
        shine = sstep(0.9, 0.4, d)
        rough = rough * (1.0 - head) + (0.68 - 0.36 * shine) * head
        metal = metal * (1.0 - head) + (0.5 + 0.4 * shine) * head
        foot = sstep(2.4, 1.6, d) * (1.0 - head)
        ao_extra = np.minimum(ao_extra, 1.0 - 0.45 * foot)
    ao = np.minimum(cavity_ao(h, n // 64, 0.15, 0.6, wrap=False, floor=0.3), ao_extra)
    return save_ground("RAIL", h, ao, rough, tpf, wrap=False, relief=1.2, metal=metal)


def manifest():
    arch = dict(roughness=0.88, metallic=0.0, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.42, wetDarken=0.3)
    rules = [
        rule("Checkpoint arch 1: red sandstone, weathered plank number and arrow signs", "OTCHK1", "rock", "OTCHK1", **arch),
        rule("Checkpoint arch 2: red sandstone, weathered plank signs", "OTCHK2", "rock", "OTCHK", **arch),
        rule("Checkpoint arch 3: red sandstone, weathered plank signs", "OTCHK3", "rock", "OTCHK", **arch),
        rule("Checkpoint arch 4: red sandstone, weathered plank signs", "OTCHK4", "rock", "OTCHK", **arch),
        rule("Checkpoint arch 5: red sandstone, weathered plank signs", "OTCHK5", "rock", "OTCHK5", **arch),
        rule("Start arch: red sandstone, steel lamp beam with cables, plank plaque, lamp lenses (lit by the game)", "OTSTRT",
             "rock", "OTSTRT", emissiveStrength=0.0, **arch),
    ]
    for i in range(1, 5):
        rules.append(rule(f"Boulder {i}: wind-worn sandstone", f"ROCK{i}", "rock", "ROCK", roughness=0.86, metallic=0.0,
                          normalStrength=1.1, aoStrength=0.85, wetRoughness=0.4, wetDarken=0.3))
    rules += [
        rule("Cholla cactus: knobbly stems with a waxy sheen, woody base", "02CACTUS", "foliage", "02CACTUS",
             roughness=0.62, metallic=0.0, normalStrength=0.9, aoStrength=0.6, wetRoughness=0.5, wetDarken=0.12),
        rule("Oil pumpjack: painted steel walking beam, crank and counterweight", "PJ0", "painted-metal", "PJ0",
             roughness=0.5, metallic=0.35, clearcoat=0.18, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.35, wetDarken=0.08),
        rule("Agave: thick waxy leaves", "O2ALOE", "foliage", roughness=0.5, metallic=0.0, clearcoat=0.15,
             normalStrength=0.5, aoStrength=0.55, wetRoughness=0.6, wetDarken=0.1),
        rule("Barbed wire fence: weathered timber post, galvanized wire", "BOBWIR2", "wood", roughness=0.85, metallic=0.0,
             normalStrength=0.8, aoStrength=0.6, wetRoughness=0.45, wetDarken=0.3,
             regions=[{"rect": [0.31, 0.0, 1.0, 1.0], "preset": "brushed-metal", "roughness": 0.42, "metallic": 0.82, "clearcoat": 0.0}]),
    ]
    # The ground. Later rules win: surface kinds first, then texture patterns, then single stems.
    sand = dict(roughness=0.93, normalStrength=1.0, aoStrength=0.7, wetRoughness=0.38, wetDarken=0.32)
    gib = dict(roughness=0.86, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.3, wetDarken=0.3)
    crs = dict(roughness=0.9, normalStrength=1.2, aoStrength=0.8, wetRoughness=0.34, wetDarken=0.34)
    rub = dict(roughness=0.86, normalStrength=1.0, aoStrength=0.9, wetRoughness=0.32, wetDarken=0.28)
    rut = dict(roughness=0.92, normalStrength=1.6, aoStrength=0.85, wetRoughness=0.34, wetDarken=0.34)
    rules += [
        ground("sand (the red sand that fills the world, and its edges)", "sand", "SAND", kind="sand", feet=32, **sand),
        ground("dirt (the gibber plain)", "dirt", "GIBBER", kind="dirt", feet=16, **gib),
        ground("rock (the outcrops' rubble)", "rock", "RUBBLE", kind="rock", feet=32, **rub),
        ground("default", "sand", kind="default", roughness=0.92, normalStrength=0.8, wetRoughness=0.36, wetDarken=0.32),
        ground("the course loop's tiles", "dirt", "COURSE", texture="8GTRN*", feet=32, **crs),
        ground("the jumps' run-ups", "dirt", "COURSE", texture="JUMP80*", feet=32, **crs),
        ground("the obstacle beds", "dirt", "COURSE", texture="OB8ED*", feet=32, **crs),
    ]
    for stems, maps, what in ((("8GTRN07",), "RUT_EW_A", "east-west straight, lane from texel y 17 down"),
                              (("8GTRN20",), "RUT_EW_B", "east-west straight, lane down to texel y 46"),
                              (("8GTRN76", "8GTRN78"), "RUT_NS_A", "north-south straight, lane from texel x 14 right"),
                              (("8GTRN77", "8GTRN79"), "RUT_NS_B", "north-south straight, lane up to texel x 46")):
        for stem in stems:
            rules.append(ground(f"course {what} ({stem}): ruts in the worn lane", "dirt", maps, texture=stem, **rut))
    rules.append(ground("the railway (TRK8300): rails on sleepers in a ballast bed", "rock", "RAIL", texture="TRK8300",
                        roughness=0.82, normalStrength=1.0, aoStrength=0.9, wetRoughness=0.3, wetDarken=0.26))
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Outback Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the stock track The Outback: wind-worn red sandstone "
        "arches with weathered plank signs, the start arch's steel lamp beam, sandstone boulders, the cholla cactus, the "
        "pumpjack, the agave and the barbed wire fence, and the ground: rippled red sand, the gibber plain, the course's "
        "loose earth with old tire tracks and rutted lanes on its straights, the outcrops' rubble and the railway. Maps "
        "are generated by generate.py from math and seeded noise; contains zero copyrighted game data.",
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
    arch_sheet("OTCHK1", (0, 0, 256, 112), [((0, 114, 123, 199), 4, False, (60, 156, 26, 38)),
                                             ((128, 114, 209, 237), 4, True, (165, 172, 34, 48))], 11)
    arch_sheet("OTCHK", (0, 0, 246, 108), [((4, 111, 82, 228), 4, True, (42, 172, 34, 30)),
                                            ((85, 111, 166, 228), 4, True, (125, 168, 32, 50)),
                                            ((168, 111, 249, 228), 4, True, (210, 168, 34, 46))], 21)
    arch_sheet("OTCHK5", (0, 0, 191, 83), [((193, 2, 254, 91), 3, True, (223, 47, 24, 18)),
                                            ((0, 86, 178, 208), 5, False, (85, 145, 40, 50)),
                                            ((180, 93, 251, 186), 3, True, (215, 140, 28, 34))], 31)
    otstrt()
    boulder()
    cactus()
    pumpjack()
    red_sand()
    gibber()
    course()
    rubble()
    rut_tile("RUT_EW_A", "x", (17.0, 90.0), [(28.0, 0.2), (47.0, 0.2)], 401)
    rut_tile("RUT_EW_B", "x", (-30.0, 45.5), [(14.0, 0.2), (33.0, 0.18)], 411)
    rut_tile("RUT_NS_A", "y", (14.0, 90.0), [(26.0, 0.2), (45.0, 0.2)], 421)
    rut_tile("RUT_NS_B", "y", (-30.0, 46.0), [(16.0, 0.2), (35.0, 0.18)], 431)
    rail()
    manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
