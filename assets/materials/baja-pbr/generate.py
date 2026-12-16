#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track Baja (BAJA.SIT, BAJA.POD).

The adobe house (troweled plaster, painted plank door, terracotta tiles, window, gravel roof, viga log ends), the gas
station (brick, painted sign board, metal hip roof, multi-pane windows, stucco lintel) and the twelve checkpoint arches
(plaster, log end grain, bark, terracotta tiles and the numbered plank).

The ground (BAJA.TEX, 64x64 tiles on 32 ft cells, of which a cell shows the middle 60 texels):
  - open desert sand (BJ8CR00 and BJ8CR118, most of the world): wind ripples on shallow swells, a world-space map;
  - the driven course (the rest of the BJ8CR loop, its corner blocks): packed sand with old tire tracks, world space;
  - the straight course tiles (BJ8CR85/99, 86/100, 160/161, 174/175): worn rut lanes where the stock art paints
    them, tile space;
  - the scrub (the BJ8CL block, gravel, and BJ8DB): desert pavement, pebbles set in sand, world space;
  - the plank bridge (5BG ground boxes): weathered timbers with gaps where the stock art draws them, tile space.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the rectangles, rut lanes and plank seams were measured by eye on the stock textures, in their own
pixels, origin at the top left. Printed faces (the sign's lettering, posters, the carved checkpoint numbers) stay flat.

    python3 assets/materials/baja-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "BAJA"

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


def plaster(s, box, seed, amp=0.22):
    """Hand-troweled adobe plaster: broad lumps, softer swirls, fine sand."""
    m = s.rect(*box)
    n = s.noise(9, 3, seed)
    s.paint(m, rough=0.88 + (n - 0.5) * 0.08, metal=0.0, cc=0.0, ao=1.0,
            height=amp * (n - 0.5) + grain(s, 28, 0.08, seed + 1) + grain(s, 80, 0.025, seed + 2))


def tiles(s, x0, y0, x1, y1, xs, ys, seed, bevel=2.2):
    """Unglazed terracotta tiles: each a slightly domed slab with a rounded edge, sunk grout between."""
    m = s.rect(x0, y0, x1, y1)
    n = s.noise(12, 3, seed)
    s.paint(m, rough=0.8 + (n - 0.5) * 0.08, metal=0.0, cc=0.0, ao=1.0, height=-0.12)
    ex = [x0] + list(xs) + [x1]
    ey = [y0] + list(ys) + [y1]
    rng = np.random.default_rng(seed)
    for i in range(len(ex) - 1):
        for j in range(len(ey) - 1):
            p = plate(s, ex[i] + 0.8, ey[j] + 0.8, ex[i + 1] - 0.8, ey[j + 1] - 0.8, bevel)
            tilt = (rng.random() - 0.5) * 0.08
            s.paint(p, height=0.04 + 0.08 * p + tilt * 0.5 + grain(s, 40, 0.04, seed + i * 7 + j))
    grout = 1.0 - pg.smoothstep(0.3, 0.9, (s.height + 0.12) / 0.16)
    s.paint(m * grout, rough=0.92)


def end_grain(s, box, cx, cy, seed):
    """A sawn log end: growth rings around the pith, a few radial checks, a chamfered rim."""
    m = s.rect(*box)
    r = np.hypot(s.xx - cx, s.yy - cy)
    wob = (s.noise(6, 2, seed) - 0.5) * 6.0
    rings = 0.5 + 0.5 * np.sin((r + wob) * 2 * np.pi / 4.6)
    ang = np.arctan2(s.yy - cy, s.xx - cx)
    checks = sum(pg.smoothstep(0.05, 0.0, np.abs(np.sin((ang - a) * 0.5))) * pg.smoothstep(8.0, 20.0, r) for a in (0.7, 2.6, 4.4))
    s.paint(m, rough=0.84, metal=0.0, cc=0.0, ao=1.0,
            height=0.08 * rings - 0.25 * checks + 0.25 * plate(s, *box, 5.0) + grain(s, 30, 0.05, seed + 1))


def bark(s, box, seed):
    """Rough bark or thatch: fibres running down the face."""
    m = s.rect(*box)
    f = pg.fbm(s.size, s.h, 28, 3, 3, seed)
    s.paint(m, rough=0.9, metal=0.0, cc=0.0, ao=1.0, height=0.3 * f + grain(s, 12, 0.1, seed + 1))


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
    s.paint(bars, rough=0.55, metal=0.0, cc=0.12, ao=1.0, height=0.22)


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


# ---------------------------------------------------------------------------------------------------------------------


def adobe2(size=256):
    s = pg.Surface(size, 256, rough=0.85)
    plaster(s, (0, 0, 162, 162), 11)
    # Painted plank door: vertical boards.
    door = s.rect(163, 0, 248, 82)
    s.paint(door, rough=0.58, metal=0.0, cc=0.1, ao=1.0, height=0.2 + grain(s, 20, 0.04, 12))
    for x in (169.0, 184.5, 192.0, 211.0, 227.0, 240.0):
        s.height -= door * 0.22 * pg.seam(np.abs(s.xx - x), 0.9)
    tiles(s, 163, 83, 248, 166, (184.0, 205.5, 226.5), (103.5, 124.5, 145.5), 13)
    # Window: painted frame and six panes.
    window(s, 0, 163, 68, 256, (33.0,), (196.5, 223.5), frame=8.5, mull=3.5)
    # Gravel roof and the viga log ends.
    gm = s.rect(69, 166, 152, 251)
    pebbles = pg.fbm(size, size, 40, 40, 2, 14)
    s.paint(gm, rough=0.92, metal=0.0, cc=0.0, ao=1.0, height=0.3 * pebbles)
    end_grain(s, (153, 166, 237, 251), 195.0, 208.0, 15)
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "ADOBE2", strength=2.4)


def gas(size=512):
    s = pg.Surface(size, 256, rough=0.85)
    # Brick walls: fine courses, slightly irregular faces.
    for box in ((0, 0, 198, 132), (222, 75, 241, 143), (124, 133, 206, 201)):
        m = s.rect(*box)
        f = (s.yy - 1.0) % 2.67
        mortar = pg.smoothstep(0.55, 0.15, np.minimum(f, 2.67 - f))
        s.paint(m, rough=0.86, metal=0.0, cc=0.0, ao=1.0, height=0.12 * (1.0 - mortar) + grain(s, 60, 0.05, 21 + box[0]))
        s.paint(m * mortar, rough=0.92)
    # Painted sign board (lettering flat): a framed panel.
    sign = s.rect(198, 0, 223, 131)
    s.paint(sign, rough=0.5, metal=0.15, cc=0.15, ao=1.0, height=0.08 + 0.12 * plate(s, 198, 0, 223, 131, 1.5))
    # Stucco wall pieces and a dark wood panel.
    for box in ((224, 60, 253, 76), (177, 200, 236, 226)):
        plaster(s, box, 22 + box[1], 0.12)
    wd = s.rect(236, 200, 256, 230)
    s.paint(wd, rough=0.8, metal=0.0, cc=0.0, ao=1.0, height=0.15 * pg.fbm(size, size, 30, 3, 2, 23))
    # Metal hip roof: ridge and hips raised, standing seams across the slopes.
    roof = s.rect(0, 133, 124, 193)
    n = s.noise(14, 3, 24)
    s.paint(roof, rough=0.5 + (n - 0.5) * 0.14, metal=0.6, cc=0.02, ao=1.0,
            height=0.06 * pg.corrugation(s.xx, 7.5, sharp=True) + grain(s, 24, 0.04, 25))
    for ax, ay, bx, by in ((19, 163, 105, 163), (1, 135, 19, 163), (1, 191, 19, 163), (123, 135, 105, 163), (123, 191, 105, 163)):
        mk, prof = rod(s, ax, ay, bx, by, 3.0)
        lift(s, mk * roof, 0.3 * prof)
    # Windows.
    window(s, 224, 0, 253, 60, (238.5,), (15.5, 30.5, 45.5), frame=4.0)
    window(s, 240, 76, 256, 126, (248.0,), (89.0, 101.0, 113.0), frame=2.0)
    window(s, 205, 143, 256, 200, (218.0, 230.0, 242.0), (158.0, 171.0, 184.0), frame=2.0)
    plaster(s, (0, 193, 63, 256), 26, 0.1)
    window(s, 11, 198, 53, 251, (21.0, 33.0, 45.0), tuple(204.5 + 7.4 * k for k in range(6)), frame=1.5, mull=1.2)
    window(s, 63, 194, 120, 244, (72.5, 82.0, 91.5, 101.0, 110.0), (205.5, 218.5, 231.5), frame=1.6)
    window(s, 121, 200, 177, 251, (131.0, 144.0, 157.0, 170.0), (213.0, 226.0, 239.0), frame=1.6)
    window(s, 177, 226, 236, 251, (186.5, 198.0, 210.0, 222.0), (233.0, 240.5), frame=1.6)
    window(s, 236, 230, 256, 256, (245.5,), (242.0,), frame=1.6)
    # Poster and the OPEN card: flat paper and painted board.
    for box in ((150, 205, 167, 233), (121, 236, 141, 249)):
        s.paint(s.rect(*box), rough=0.82, metal=0.0, cc=0.0, height=0.04)
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "5GAS03", strength=2.4)


def bachek(size=256):
    """Shared by BACHEK1 to BACHEK12 (one layout, a different carved number on the plank)."""
    s = pg.Surface(size, 256, rough=0.85)
    plaster(s, (0, 0, 129, 109), 31)
    end_grain(s, (129, 0, 256, 128), 192.0, 54.0, 32)
    bark(s, (0, 110, 129, 219), 33)
    plank = s.rect(0, 219, 129, 256)
    s.paint(plank, rough=0.8, metal=0.0, cc=0.0, ao=1.0,
            height=0.12 * plate(s, -4, 219, 133, 256, 1.5) + 0.06 * pg.fbm(size, size, 3, 40, 2, 34))
    tiles(s, 129, 129, 256, 256, (160.0, 191.0, 222.0), (160.0, 191.0, 222.0), 35)
    cavity(s, 2.0, 1.5)
    return s.save(MAPS, "BACHEK", strength=2.4)


# ---------------------------------------------------------------------------------------------------------------------
# The ground. Heights are in feet, so `save_ground` turns them into normals at their true slope times a relief factor
# (each map's own, set by eye in renders at game distance). A world map lies with its +X along game +X and its top
# toward game +Z, and repeats every `feet`; a tile map covers the 64x64 tile as its diffuse does (texel 0 at its left
# edge), of which a cell shows texels 2 to 62 (60 texels over 32 ft).

CELL_FT = 32.0
SHOWN = 60  # texels of a tile a cell shows
TPX = 4  # tile map pixels a texel in the 256 bridge maps
TILE_PPF = TPX * SHOWN / CELL_FT  # their pixels a foot (7.5)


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


def save_ground(stem, height, ao, rough, ppf, wrap=True, relief=1.0):
    """`<stem>_N.png` at `relief` times the true slope (`ppf` map pixels a foot; pbrgen's Scharr step spans two
    pixels) and `<stem>_ORM.png` (no metal, no clear coat). Ripples half an inch high and tracks an inch deep would
    barely shade at game distance under the painted art, so the ground's maps lean their slopes up. Occlusion and
    roughness go in 1/127 steps, finer than shows under the art, which keeps the maps small."""
    os.makedirs(MAPS, exist_ok=True)
    pg.save_rgba(os.path.join(MAPS, f"{stem}_N.png"), pg.height_to_normal(height, 0.5 * ppf * relief, wrap))
    zero = np.zeros_like(ao)
    step = lambda v: np.round(np.clip(v, 0.0, 1.0) * 127.0) / 127.0  # noqa: E731
    pg.save_rgba(os.path.join(MAPS, f"{stem}_ORM.png"), pg.pack_orm(step(ao), step(rough), zero, zero))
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
        # The angle the defect pair spans as seen from each point: one crest more on one side of the pair, none
        # beyond it, faded to nothing well inside the repeat.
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
        # A soft shoulder where the sand meets the stone (`flat` of its radius), a low crown on top, a little tilt.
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


def sand_open(n=512, feet=32.0):
    """Open desert sand: wind ripples three quarters of a foot apart and half an inch high, strong in patches and
    faint between, over shallow swells. A long repeat, so the patches do not line up across the open sand."""
    ppf = n / feet
    prof = ripples(n, (13, 40), 101, defects=22)
    patch = 0.25 + 0.75 * pg.smoothstep(-0.8, 0.9, wnoise(n, 5, 3, 102))
    form = 0.045 * prof * patch + 0.04 * wnoise(n, 6, 3, 103)  # ripples on swells over several feet
    h = form + 0.004 * wnoise(n, 24, 2, 104)  # lumps of a foot or so
    ao = cavity_ao(form, 4, 0.02, 0.15)
    rough = 0.92 + 0.03 * (prof - 0.5) * patch
    return save_ground("SAND", h, ao, rough, ppf, relief=3.0)


def periodic1(samples, cells, seed):
    """1D noise repeating over `samples`, zero mean and unit deviation."""
    return unit(pg.fbm(samples, 2, cells, 2, 3, seed)[0])


def tire_paths(n, feet, paths, seed):
    """Old tire tracks on a world map, each a wandering path right across the repeat: `(p, q)` its direction in
    whole repeats (so it closes on itself and tiles), offset, wander (feet), width, depth, lug pitch, age (feet).
    Pressed into the sand with the staggered chevron lugs of a monster truck tread, the sand heaped along both edges,
    older tracks slumped, and stretches worn away by later passes and the wind. Returns (dig, berm, mask)."""
    xx, yy = world_xy(n, feet)
    ppf = n / feet
    dig = np.zeros((n, n), np.float32)
    berm = np.zeros((n, n), np.float32)
    mask = np.zeros((n, n), np.float32)
    for k, ((p, q), off, amp, width, depth, pitch, age) in enumerate(paths):
        ln = np.hypot(p, q)
        per = feet / ln  # along and across, the path's pattern repeats over this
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


def course(n=512, feet=32.0):
    """The driven course: sand packed by the trucks, no ripples left, finer and a little smoother, crossed by old
    tire tracks every way (along both axes, both diagonals and between: they cannot follow a course they do not
    know), worn away in stretches, and a few small stones. A long repeat, so the tracks do not line up."""
    ppf = n / feet
    rng = np.random.default_rng(201)
    paths = []
    ages = (0.12, 0.05, 0.1, 0.0, 0.15, 0.04, 0.08, 0.0, 0.06, 0.1)
    for i, d in enumerate(((1, 0), (0, 1), (1, 0), (0, 1), (1, 0), (0, 1), (1, 1), (1, -1), (2, 1), (1, -2))):
        paths.append((d, rng.random() * feet, 0.5 + rng.random() * 0.8, 3.2 + rng.random() * 0.5,
                      0.025 + rng.random() * 0.025, 0.62 + rng.random() * 0.12, ages[i]))
    dig, berm, mask = tire_paths(n, feet, paths, 202)
    form = 0.025 * wnoise(n, 7, 3, 203) + dig + berm
    h = form + 0.004 * wnoise(n, 32, 2, 204)
    dens = 0.25 + 0.75 * pg.smoothstep(0.0, 1.5, wnoise(n, 4, 2, 206))
    top, srough, smask = stones(n, ppf, 260, (0.08, 0.35), 207, dens, embed=0.35)
    h = h + top
    ao = np.minimum(cavity_ao(form, 3, 0.02, 0.3), cavity_ao(top, 2, 0.02, 0.35))
    rough = 0.87 + 0.04 * berm / 0.02 - 0.04 * mask
    rough = rough * (1.0 - smask) + srough * smask
    return save_ground("COURSE", h, ao, rough, ppf, relief=3.0)


def pavement(n=512, feet=20.0):
    """The scrub ground (gravel, 2 in deep): desert pavement, stones of an inch to a few inches set half into packed
    sand, close in some places and scattered in others, with occluded sand between them. Desert varnish makes the
    stones a little smoother than the sand."""
    ppf = n / feet
    dens = np.clip(0.3 + 0.7 * pg.smoothstep(-1.0, 1.0, wnoise(n, 5, 3, 301)), 0.0, 1.0)
    base = 0.02 * wnoise(n, 5, 3, 302) + 0.005 * wnoise(n, 20, 2, 303)
    top, srough, smask = stones(n, ppf, 2700, (0.1, 0.4), 305, dens, embed=0.5, rng_rough=(0.62, 0.76))
    big, brough, bmask = stones(n, ppf, 60, (0.22, 0.3), 306, dens, embed=0.45, rng_rough=(0.62, 0.74))
    win = big > top
    top = np.maximum(top, big)
    srough = np.where(win, brough, srough)
    smask = np.maximum(smask, bmask)
    h = base + top + smask * 0.003 * wnoise(n, 48, 2, 307)  # rough faces on the stones
    ao = cavity_ao(base + top, 3, 0.04, 0.3, floor=0.6)
    sand_rough = 0.88
    rough = sand_rough * (1.0 - smask) + srough * smask
    return save_ground("PAVE", h, ao, rough, ppf, relief=1.3)


# Tile maps: an n x n map over the 64x64 tile (512 for the course straights, 256 for the bridge). Their noise repeats
# over the 60 texels a cell shows, so a tile meets its own copies and its neighbours on the course seamlessly.


def tile_xy(n=256):
    t = (np.arange(n, dtype=np.float32) + 0.5) / (n // 64)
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


def packed_tile(seed, n=256):
    """Packed course sand on a tile map (the same recipe as `course` without the tracks)."""
    return 0.025 * tnoise(10, 3, seed, n) + 0.004 * tnoise(40, 2, seed + 1, n)


def rut_tile(stem, axis, lane, tracks, seed, wash=None, n=512):
    """A straight course tile: the worn lane where the stock art paints the ruts (texels across, measured by eye),
    tire paths dug along it and churned loose sand inside, sand heaped along its edges, packed sand beside it.
    `axis` "y": the lane runs down the tile (north-south course); "x": across it."""
    xx, yy = tile_xy(n)
    across, along_i = (xx, 0) if axis == "y" else (yy, 1)
    w0 = 0.7 * tnoise1(5, seed, n)
    w1 = 0.7 * tnoise1(5, seed + 1, n)
    wc = 0.5 * tnoise1(4, seed + 2, n)
    if along_i == 0:  # lane runs down the tile: its wobble varies with y
        w0, w1, wc = w0[:, None], w1[:, None], wc[:, None]
    else:
        w0, w1, wc = w0[None, :], w1[None, :], wc[None, :]
    c0, c1 = lane[0] + w0, lane[1] + w1
    inner = sstep(c0 - 1.0, c0 + 2.5, across) * sstep(c1 + 1.0, c1 - 2.5, across)
    along = yy if axis == "y" else xx
    h = packed_tile(seed + 3, n)
    h -= 0.1 * inner
    # Each tire path: a trough about 3.7 ft wide (7 texels) with the last truck's staggered chevron lugs pressed in,
    # 49 to the 60 texels shown (0.65 ft apart), filled in long stretches by the loose sand.
    lug_fill = pg.smoothstep(-0.2, 1.0, tnoise(12, 2, seed + 8, n))
    for k, (tc, td) in enumerate(tracks):
        off = across - tc - wc
        d = np.abs(off)
        trough = np.where(d < 3.6, np.cos(np.pi * d / 7.2) ** 2, 0.0) * inner
        stagger = 0.5 * pg.smoothstep(-0.3, 0.3, off)
        ph = (along - 2.0) * 49.0 / SHOWN + 0.35 * d / 3.4 + stagger + 0.37 * k
        lug = pg.smoothstep(0.3, 0.8, 0.5 + 0.5 * np.cos(2 * np.pi * ph))
        lug *= pg.smoothstep(3.3, 2.5, d) * pg.smoothstep(0.1, 0.6, d)
        h -= td * trough + 0.012 * lug * lug_fill * inner
    if wash:
        d = np.abs(across - wash[0] - wc)
        h -= wash[1] * np.where(d < wash[2] / 2, np.cos(np.pi * d / wash[2]) ** 2, 0.0)
    churn = 0.018 * tnoise(14, 3, seed + 4, n) + 0.005 * tnoise(40, 2, seed + 5, n)
    h += churn * inner
    heap = 0.04 * (1.0 + 0.5 * tnoise(6, 2, seed + 6, n))
    berm = np.exp(-(((across - (c0 - 1.4)) / 1.4) ** 2)) + np.exp(-(((across - (c1 + 1.4)) / 1.4) ** 2))
    h += heap * berm
    ao = cavity_ao(h, n // 64, 0.04, 0.3, wrap=False)
    rough = 0.87 + 0.07 * inner + 0.04 * np.clip(berm, 0, 1)
    return save_ground(stem, h, ao, rough, (n // 64) * SHOWN / CELL_FT, wrap=False, relief=2.5)


# The plank bridge: 20 ground boxes, 2 x 10 cells, decked with 5BG01xx (a 2x2 repeat: 0101 0100 over 0103 0102), the
# ends 5BG02xx (the same planks, sand blown over the outer end). Plank gaps measured by eye, in texels: 0100 and 0101
# at y 15.5, 37.5 and 53.5; 0102 and 0103 at 8.5, 31.5 and 51.5. Deck rows alternate, so the planks run on through
# both: `s` counts texels down the pair, 0100's shown rows first.

GAPS_A = (15.5, 37.5, 53.5)
GAPS_B = (8.5, 31.5, 51.5)
PAIR = 2 * SHOWN


def deck_s(yy, layout):
    return (yy - 2.0) % SHOWN + (0.0 if layout == "A" else SHOWN)


def planks_height(xx, yy, layout, seed):
    """Weathered timbers across the tile, grain along x: gaps 0.25 ft deep, eased edges, each plank a little proud,
    cupped or crowned, with long checks along the grain. Returns (height, gap mask, plank id)."""
    gaps = sorted([g - 2.0 for g in GAPS_A] + [g - 2.0 + SHOWN for g in GAPS_B])
    s = deck_s(yy, layout)
    # Distance to the nearest gap (repeating over the pair) and the plank a texel is on.
    dist = np.full(s.shape, 1e9, np.float32)
    for g in gaps:
        dist = np.minimum(dist, np.abs(wrap_d(s - g, PAIR)))
    pid = (np.searchsorted(np.array(gaps, np.float32), s, side="right") - 1) % len(gaps)
    rng = np.random.default_rng(seed)
    proud = rng.normal(0.0, 0.03, len(gaps))
    cup = rng.normal(0.0, 0.06, len(gaps))
    # Position across each plank, -1 at its top gap to 1 at its bottom one.
    lo = np.array(gaps, np.float32)[pid]
    hi = np.array(gaps[1:] + [gaps[0] + PAIR], np.float32)[pid]
    ss = np.where(s < lo, s + PAIR, s)
    across = (2.0 * (ss - lo) / (hi - lo) - 1.0).astype(np.float32)
    gap = pg.smoothstep(1.05, 0.7, dist)
    ease = pg.smoothstep(0.7, 1.9, dist)
    p = SHOWN * TPX
    # Grain: long streaks along x, repeating over the tile shown across and over the pair down.
    gy = ((s * TPX).astype(np.int32)) % (2 * p)
    gx = ((xx - 2.0) % SHOWN * TPX).astype(np.int32) % p
    # Weathering wears the soft wood between the growth rings away: ridges of grain along the plank.
    streak = unit(pg.fbm(p, 2 * p, 3, 60, 3, seed + 1))[gy, gx]
    fine = unit(pg.fbm(p, 2 * p, 6, 120, 2, seed + 3))[gy, gx]
    knotty = unit(pg.fbm(p, 2 * p, 6, 12, 2, seed + 2))[gy, gx]
    checks = np.zeros(s.shape, np.float32)
    for _ in range(26):
        c_s = rng.random() * PAIR
        x0 = rng.random() * SHOWN
        ln = 6 + rng.random() * 30
        d_s = np.abs(wrap_d(s - c_s, PAIR))
        d_x = wrap_d((xx - 2.0) - x0, SHOWN)
        along = pg.smoothstep(0.0, 3.0, d_x + ln / 2) * pg.smoothstep(0.0, 3.0, ln / 2 - d_x)
        checks = np.maximum(checks, pg.smoothstep(0.4, 0.08, d_s) * along)
    h = proud[pid] + cup[pid] * across * across - 0.05 * (1.0 - ease)
    h += 0.03 * np.tanh(1.5 * streak) + 0.008 * fine + 0.012 * knotty - 0.06 * checks
    h = h * (1.0 - gap) - 0.25 * gap
    return h, np.maximum(gap, 0.6 * checks), pid


def deck_tile(stem, layout, seed, drift=None, drift_side=None):
    """A deck tile; with `drift` (texel y of the sand's edge at x = 2, 8, 16 ... 62, measured by eye) the outer end
    of the bridge, sand blown over the planks above (`drift_side` "top") or below ("bottom") that edge."""
    xx, yy = tile_xy()
    h, gapm, _ = planks_height(xx, yy, layout, seed)
    ao = cavity_ao(h, 3, 0.1, 0.5, wrap=False)
    ao = np.minimum(ao, 1.0 - 0.75 * gapm)
    rough = 0.86 + 0.02 * tnoise(8, 2, seed + 3) + 0.08 * gapm
    if drift:
        xs = np.array([2, 8, 16, 24, 32, 40, 48, 56, 62], np.float32)
        edge = np.interp(xx[0], xs, np.array(drift, np.float32))[None, :] + 0.6 * tnoise(10, 2, seed + 4)
        inside = (edge - yy) if drift_side == "top" else (yy - edge)
        sand = pg.smoothstep(-0.8, 1.2, inside)
        # Thin at its edge, where the boards show through, and deep enough a few texels in to bury them.
        mound = 0.0 + 0.14 * pg.smoothstep(-0.5, 4.0, inside) + 0.01 * tnoise(10, 2, seed + 5) \
            + 0.004 * tnoise(40, 2, seed + 6)
        h = h * (1.0 - sand) + np.maximum(h, mound) * sand
        ao = ao * (1.0 - sand) + 1.0 * sand
        rough = rough * (1.0 - sand) + 0.92 * sand
    return save_ground(stem, h, ao, rough, TILE_PPF, wrap=False, relief=2.5)


def side_tile(stem, gaps, seed, post=None, breaks=(), joint=None, edges=()):
    """A side face of the bridge (texels, measured by eye): boards across the tile with `gaps` between them; `post`
    (x0, x1) an upright standing proud at the left, cut at `breaks`; `joint` (x, y0, y1) a board end; `edges` x
    ranges sunk in shadow at the face's ends."""
    xx, yy = tile_xy()
    dist = np.full(xx.shape, 1e9, np.float32)
    for g in gaps:
        dist = np.minimum(dist, np.abs(yy - g))
    pid = np.searchsorted(np.array(gaps, np.float32), yy, side="right")
    rng = np.random.default_rng(seed)
    proud = rng.normal(0.0, 0.03, len(gaps) + 1)
    gap = pg.smoothstep(1.05, 0.7, dist)
    ease = pg.smoothstep(0.7, 1.9, dist)
    grain = tnoise(3, 3, seed + 1, cells_y=30)
    h = proud[pid] - 0.05 * (1.0 - ease) + 0.025 * np.tanh(1.5 * grain) + 0.01 * tnoise(6, 2, seed + 2, cells_y=12)
    if joint:
        jx, j0, j1 = joint
        jm = pg.smoothstep(1.0, 0.6, np.abs(xx - jx)) * (yy > j0) * (yy < j1)
        gap = np.maximum(gap, jm)
    h = h * (1.0 - gap) - 0.2 * gap
    if post:
        x0, x1 = post
        pm = pg.smoothstep(x1 + 0.6, x1 - 0.6, xx) * (xx > x0 - 2.0)
        cut = np.zeros_like(xx)
        for b in breaks:
            cut = np.maximum(cut, pg.smoothstep(0.9, 0.5, np.abs(yy - b)))
        ph = 0.18 + 0.014 * np.tanh(1.5 * tnoise(60, 3, seed + 3, cells_y=3)) - 0.06 * pg.smoothstep(1.6, 0.0, x1 - xx)
        ph = ph * (1.0 - cut) + 0.02 * cut
        h = h * (1.0 - pm) + ph * pm
        gap = np.maximum(gap * (1.0 - pm), cut * pm)
    for e0, e1 in edges:
        em = pg.smoothstep(e0 - 0.6, e0 + 0.6, xx) * pg.smoothstep(e1 + 0.6, e1 - 0.6, xx)
        h = h * (1.0 - em) - 0.15 * em
        gap = np.maximum(gap, 0.7 * em)
    ao = np.minimum(cavity_ao(h, 3, 0.1, 0.5, wrap=False), 1.0 - 0.7 * gap)
    rough = 0.86 + 0.02 * tnoise(8, 2, seed + 4) + 0.08 * gap
    return save_ground(stem, h, ao, rough, TILE_PPF, wrap=False, relief=2.5)


def manifest():
    rules = [
        rule("Adobe house: troweled plaster, painted plank door, terracotta tiles, window, gravel roof, viga log ends",
             "ADOBE2", "concrete", "ADOBE2", roughness=0.88, metallic=0.0, normalStrength=1.0, aoStrength=0.85,
             wetRoughness=0.45, wetDarken=0.3),
        rule("Gas station: brick walls, painted sign board, metal hip roof, multi-pane windows, stucco lintel",
             "5GAS03", "brick", "5GAS03", roughness=0.86, metallic=0.0, normalStrength=1.0, aoStrength=0.85,
             wetRoughness=0.4, wetDarken=0.28),
    ]
    for i in range(1, 13):
        rules.append(rule(f"Checkpoint arch {i}: adobe plaster, log end grain, bark, terracotta tiles, numbered plank",
                          f"BACHEK{i}", "concrete", "BACHEK", roughness=0.86, metallic=0.0, normalStrength=1.0,
                          aoStrength=0.85, wetRoughness=0.45, wetDarken=0.3))
    # The ground. Later rules win: surface kinds first, then texture patterns, then single stems.
    course = dict(roughness=0.88, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.38, wetDarken=0.3)
    sand = dict(roughness=0.92, normalStrength=1.0, aoStrength=0.7, wetRoughness=0.4, wetDarken=0.32)
    pave = dict(roughness=0.84, normalStrength=1.0, aoStrength=0.9, wetRoughness=0.34, wetDarken=0.26)
    rut = dict(roughness=0.9, normalStrength=1.0, aoStrength=0.85, wetRoughness=0.38, wetDarken=0.3)
    wood = dict(roughness=0.86, metallic=0.0, normalStrength=1.0, aoStrength=0.9, wetRoughness=0.45, wetDarken=0.3)
    rules += [
        ground("sand (the course's packed sand)", "sand", "COURSE", kind="sand", feet=32, **course),
        ground("gravel (desert pavement in the scrub)", "rock", "PAVE", kind="gravel", feet=20, **pave),
        ground("wood (the bridge's timbers)", "wood", kind="wood", **wood),
        ground("default", "sand", kind="default", roughness=0.92, normalStrength=0.75, wetRoughness=0.36,
               wetDarken=0.3),
        ground("the course loop's tiles, its outer ring of no ground kind too", "sand", "COURSE", texture="BJ8CR*",
               feet=32, **course),
        ground("the scrub block, its bare sand tiles too", "rock", "PAVE", texture="BJ8CL*", feet=20, **pave),
        ground("scrub patches", "rock", "PAVE", texture="BJ8DB*", feet=20, **pave),
        ground("open desert sand", "sand", "SAND", texture="BJ8CR00", feet=32, **sand),
        ground("open desert sand (fill)", "sand", "SAND", texture="BJ8CR118", feet=32, **sand),
    ]
    for stems, maps, what in ((("BJ8CR85", "BJ8CR99"), "RUT_NS_A", "north-south straight, west lane"),
                              (("BJ8CR86", "BJ8CR100"), "RUT_NS_B", "north-south straight, east lane"),
                              (("BJ8CR160", "BJ8CR161"), "RUT_EW_A", "east-west straight, first lane"),
                              (("BJ8CR174", "BJ8CR175"), "RUT_EW_B", "east-west straight, second lane")):
        for stem in stems:
            rules.append(ground(f"course {what} ({stem}): worn ruts", "sand", maps, texture=stem, **rut))
    for stem, maps, what in (("5BG0100", "DECK_A", "deck"), ("5BG0101", "DECK_A", "deck"),
                             ("5BG0102", "DECK_B", "deck"), ("5BG0103", "DECK_B", "deck"),
                             ("5BG0200", "END_0200", "end, sand blown over"), ("5BG0201", "END_0201", "end, sand blown over"),
                             ("5BG0202", "END_0202", "end, sand blown over"), ("5BG0203", "END_0203", "end, sand blown over")):
        rules.append(ground(f"bridge {what} ({stem}): weathered timbers", "wood", maps, texture=stem, **wood))
    for stem, what in (("5BG0300", "side at the ends, post and timbers"), ("5BG0301", "side at the ends, post and timbers"),
                       ("5BG0400", "side, board faces"), ("5BG0401", "side, board faces")):
        rules.append(ground(f"bridge {what} ({stem})", "wood", f"SIDE_{stem[3:]}", texture=stem, **wood))
    rules += [
        ground("bridge underside", "concrete", texture="MARKMTLX", roughness=0.86, normalStrength=0.8,
               wetRoughness=0.42, wetDarken=0.25),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Baja Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the stock track Baja: the adobe house (troweled "
        "plaster, painted plank door, terracotta tiles, window glass, gravel roof, viga log ends), the gas station "
        "(brick, sign board, metal hip roof, multi-pane windows) and the checkpoint arches, and the ground: rippled open "
        "sand, the course's packed sand with old tire tracks and worn ruts on its straights, desert pavement in the "
        "scrub and the plank bridge. Maps are generated by generate.py from math and seeded noise; contains zero "
        "copyrighted game data.",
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
    adobe2()
    gas()
    bachek()
    sand_open()
    course()
    pavement()
    rut_tile("RUT_NS_A", "y", (43, 57), [(46.5, 0.05), (53.5, 0.05)], 401)
    rut_tile("RUT_NS_B", "y", (13, 27), [(16.5, 0.05), (23.5, 0.045)], 411, wash=(30.0, 0.015, 7.0))
    rut_tile("RUT_EW_A", "x", (38, 52), [(41.5, 0.05), (48.5, 0.05)], 421)
    rut_tile("RUT_EW_B", "x", (5, 20), [(8.8, 0.05), (16.2, 0.05)], 431)
    deck_tile("DECK_A", "A", 501)
    deck_tile("DECK_B", "B", 501)
    deck_tile("END_0201", "A", 501, (11, 12, 13.5, 13, 10, 8, 7, 6, 5), "top")
    deck_tile("END_0200", "A", 501, (5, 6, 9, 12, 13.5, 12, 10, 7, 6), "top")
    deck_tile("END_0203", "B", 501, (58, 57, 55.5, 54.5, 54, 55, 56.5, 58, 59), "bottom")
    deck_tile("END_0202", "B", 501, (59, 58, 56, 55, 54.5, 54, 55, 57, 58), "bottom")
    side_tile("SIDE_0300", (15.5, 37.5, 53.5), 601, post=(2.0, 14.5), breaks=(7.0, 27.0, 51.0), joint=(58.5, 37.5, 53.5))
    side_tile("SIDE_0301", (8.5, 30.5, 50.5), 611, post=(2.0, 12.5), breaks=(18.0, 40.5))
    side_tile("SIDE_0400", (20.5, 48.0), 621, edges=((0.0, 4.0), (59.0, 64.0)))
    side_tile("SIDE_0401", (14.5, 37.5), 631, edges=((59.5, 64.0),))
    manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
