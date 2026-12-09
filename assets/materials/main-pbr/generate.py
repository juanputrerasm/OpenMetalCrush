#!/usr/bin/env python3
"""Clean-room PBR material maps for the stock MTM2 track Mayan Island (MAIN.SIT, MAIN.POD).

The shipwreck (rusted, mossy riveted hull plates with torn holes, its deck with hatch and skylights, barnacled
rock and flaking rust), and the five checkpoint banners (bamboo poles with nodes around a woven mat; the printed
number and lettering stay flat). The voodoo totem's carved faces stay flat (scalar rule with UV regions), the ferns
and palms get foliage rules, and terrain rules tune the jungle path, the cliffs and the grass.

Every map is built from coordinates, procedural shapes and seeded noise (assets/materials/pbrgen.py). Nothing here
reads a game file: the rectangles were measured by eye on the stock textures, in their own pixels, origin at the top
left.

    python3 assets/materials/main-pbr/generate.py
"""

import json
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")
TRACK = "MAIN"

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
# SHPWREK1 / SHPWREK2: the shipwreck (256 sheets, 512 maps)


def hull(s, mask, seed, seams_y=(), seams_x=(), y0=0.0, y1=256.0):
    """Rusted, mossy steel hull plating: dents, pitting, plate seams with rivet rows."""
    dents = s.noise(5, 3, seed=seed) - 0.5
    pits = s.noise(36, 2, seed=seed + 1) - 0.5
    s.paint(mask, height=0.3 + dents * 0.22 + pits * 0.07, rough=0.8, metal=0.3, cc=0.0)
    for y in seams_y:
        d = np.abs(s.yy - y)
        s.height -= mask * pg.seam(d, 0.7) * 0.18
        s.occlude(mask * pg.seam(d, 0.8), 0.3)
        for yy in (y - 2.2, y + 2.2):
            gx = periodic_dist(s.xx, 4.0)
            r = np.hypot(gx, s.yy - yy)
            s.height += mask * pg.cylinder(r / 0.9) * 0.16
    for x in seams_x:
        d = np.abs(s.xx - x)
        band = mask * s.rect(x - 4, y0, x + 4, y1)
        s.height -= band * pg.seam(d, 0.7) * 0.18
        s.occlude(band * pg.seam(d, 0.8), 0.3)
        for xx in (x - 2.2, x + 2.2):
            gy = periodic_dist(s.yy, 4.0)
            r = np.hypot(s.xx - xx, gy)
            s.height += band * pg.cylinder(r / 0.9) * 0.16
    # Moss and weed: non-metal, matte, a little raised.
    moss = pg.smoothstep(0.5, 0.66, s.noise(7, 3, seed=seed + 2)) * mask
    s.paint(moss, rough=0.95, metal=0.0)
    s.height += moss * (0.05 + (s.noise(40, 2, seed=seed + 3) - 0.5) * 0.06)
    s.rough += mask * pits * 0.08


def tear(s, cx, cy, rx, ry, seed, lip=0.28):
    """A torn hole in the plating: jagged outline, curled bright steel lip, dark hollow inside."""
    ang = np.arctan2((s.yy - cy) / ry, (s.xx - cx) / rx)
    rng = np.random.default_rng(seed)
    jag = np.zeros_like(ang)
    for k, a in ((3, 0.1), (5, 0.07), (11, 0.045), (19, 0.025)):
        jag += a * np.sin(k * ang + rng.uniform(0, 2 * np.pi))
    rr = np.hypot((s.xx - cx) / rx, (s.yy - cy) / ry) / (1.0 + jag)
    inside = pg.smoothstep(1.0, 0.94, rr)
    rim = pg.smoothstep(0.94, 1.0, rr) * pg.smoothstep(1.32, 1.08, rr)
    s.paint(inside, height=0.0, rough=0.92, metal=0.1, ao=0.3)
    s.height += rim * lip
    s.paint(rim, rough=0.55, metal=0.6)
    return inside


def gen_wreck1():
    s = pg.Surface(512, 256, rough=0.85, metal=0.2)
    top = s.rect(0, 0, 256, 40)
    hull(s, top, 101, seams_y=(2.0, 38.0), seams_x=(86.0, 171.0), y0=0, y1=40)
    for (cx, cy, rx, ry, sd) in ((57, 22, 22, 9, 1), (148, 21, 15, 6, 2), (225, 22, 22, 9, 3)):
        tear(s, cx, cy, rx, ry, sd)
    left = s.rect(0, 42, 78, 214)
    hull(s, left, 111, seams_y=(86.0, 130.0, 172.0))
    pillar = s.rect(62, 42, 74, 214)
    s.paint(pillar, height=0.5 * plate(s, 62, 30, 74, 226, 1.5) + 0.2, rough=0.78, metal=0.32)
    tear(s, 51, 140, 10, 58, 4, lip=0.22)
    big = s.rect(80, 42, 256, 118)
    hull(s, big, 121, seams_y=(80.0,), seams_x=(120.0, 200.0), y0=42, y1=118)
    tear(s, 140, 76, 46, 27, 5)
    tear(s, 222, 66, 13, 9, 6, lip=0.2)
    # Barnacled rock.
    rock = s.rect(80, 120, 174, 256)
    s.paint(rock, rough=0.9, metal=0.0)
    stones(s, rock, 7.0, seed=7, mortar=0.8, dome=0.3)
    s.height += rock * (s.noise(30, 2, seed=8) - 0.5) * 0.12
    # Flaking rust plates.
    for r, sd in (((176, 120, 256, 214), 131), ((0, 216, 78, 256), 141), ((176, 216, 256, 256), 151)):
        m = s.rect(*r)
        flake = pg.smoothstep(0.45, 0.6, s.noise(16, 3, seed=sd))
        s.paint(m, height=0.3 + flake * 0.1 + (s.noise(40, 2, seed=sd + 1) - 0.5) * 0.08, rough=0.86, metal=0.22,
                cc=0.0)
        s.occlude(m * pg.smoothstep(0.42, 0.48, s.noise(16, 3, seed=sd)) * (1.0 - flake), 0.2)
    return finish(s, MAPS, "SHPWREK1", strength=2.3)


def gen_wreck2():
    s = pg.Surface(512, 256, rough=0.85, metal=0.2)
    a = s.rect(0, 0, 256, 80)
    hull(s, a, 201, seams_y=(2.0, 40.0, 78.0), seams_x=(100.0, 190.0), y0=0, y1=80)
    tear(s, 38, 58, 40, 16, 11)
    b = s.rect(0, 82, 256, 166)
    hull(s, b, 211, seams_y=(84.0, 124.0, 164.0), seams_x=(60.0, 210.0), y0=82, y1=166)
    tear(s, 133, 145, 28, 11, 12)
    # Deck seen from above: gunwale rim, planking, hatch and skylights.
    deck = s.rect(0, 168, 256, 232)
    hull(s, deck, 221)
    cx, cy, hx, hy = 126.0, 201.0, 116.0, 25.0
    q = np.maximum(np.abs(s.xx - cx) / hx, 0.0) ** 4 + np.maximum(np.abs(s.yy - cy) / hy, 0.0) ** 4
    inner = pg.smoothstep(1.0, 0.9, q) * deck
    rim = pg.smoothstep(0.75, 0.9, q) * pg.smoothstep(1.15, 1.0, q) * deck
    s.paint(inner, height=0.25, rough=0.86, metal=0.0, cc=0.0)
    boards(s, inner, 5.0, vertical=False, offset=168.0, groove=0.5, depth=0.2, seed=13)
    s.height += rim * 0.35
    s.paint(rim, rough=0.8, metal=0.3)
    hatch = s.rect(22, 188, 72, 218)
    s.paint(hatch, height=0.05, rough=0.92, metal=0.1, ao=0.35)
    s.height += edge_band(s, hatch, 1.0) * 0.3
    for row in (188.0, 202.0):
        for k in range(5):
            x0 = 88.0 + k * 16.6
            sky = s.rect(x0, row, x0 + 13.0, row + 11.0)
            s.paint(sky, height=0.5 * plate(s, x0, row, x0 + 13.0, row + 11.0, 1.2) + 0.2, rough=0.5, metal=0.3)
            pane = s.rect(x0 + 2.0, row + 2.0, x0 + 11.0, row + 9.0, 0.3)
            s.paint(pane, height=0.3, rough=0.35, metal=0.05, cc=0.4)
    strip = s.rect(0, 234, 256, 256)
    hull(s, strip, 231, seams_y=(235.0,))
    for (x, sd) in ((45, 14), (105, 15), (150, 16), (190, 17)):
        tear(s, x, 245, 8, 4, sd, lip=0.18)
    return finish(s, MAPS, "SHPWREK2", strength=2.3)


# ---------------------------------------------------------------------------------------------------------------------
# ISBAN1..5: checkpoint banners (256 sheets, one shared 256 map). Bamboo poles with nodes frame a woven mat that
# carries the printed number and lettering, kept flat.

NODES = (6.0, 36.0, 76.0, 116.0, 152.0, 192.0, 232.0)


def bamboo(s, x0, y0, x1, y1, nodes, horizontal=True):
    m = s.rect(x0, y0, x1, y1)
    if horizontal:
        c, half, along = (y0 + y1) * 0.5, (y1 - y0) * 0.5, s.xx
    else:
        c, half, along = (x0 + x1) * 0.5, (x1 - x0) * 0.5, s.yy
    across = (s.yy if horizontal else s.xx) - c
    h = 0.15 + pg.cylinder(across / (half + 0.3)) * 0.42
    ring = np.zeros_like(h)
    for n in nodes:
        d = np.abs(along - n)
        ring = np.maximum(ring, pg.seam(d, 0.8))
    h += ring * 0.12 - pg.seam(np.abs(np.abs(along[..., None] - np.array(nodes)).min(axis=-1) - 1.8), 0.6) * 0.05
    s.paint(m, height=h, rough=0.42, metal=0.0, cc=0.3)
    s.occlude(m * pg.smoothstep(half * 0.6, half, np.abs(across)), 0.35)
    s.rough += m * streaks(s, 3.0, 30.0, 61, vertical=not horizontal) * 0.08
    return m


def gen_banner():
    s = pg.Surface(256, 256, rough=0.85, ao=1.0)
    for (y0, y1, ym0, ym1) in ((0, 44, 6, 38), (48, 93, 55, 87)):
        mat = s.rect(6, ym0, 248, ym1)
        s.paint(mat, height=0.1, rough=0.8, metal=0.0, cc=0.0)
        bamboo(s, 0, y0, 256, ym0, NODES)
        bamboo(s, 0, ym1, 256, y1, NODES)
        bamboo(s, 0, y0, 6, y1, (y0 + 2.0, y1 - 2.0), horizontal=False)
        bamboo(s, 248, y0, 256, y1, (y0 + 2.0, y1 - 2.0), horizontal=False)
        s.occlude(edge_band(s, mat, 1.2) * mat, 0.35)
    bamboo(s, 0, 96, 104, 105, (8.0, 34.0, 64.0, 90.0))
    return finish(s, MAPS, "ISBAN", strength=2.2, cavity_r=1.0)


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


def uv(x0, y0, x1, y1, ref=256.0):
    return [round(x0 / ref, 4), round(y0 / ref, 4), round(x1 / ref, 4), round(y1 / ref, 4)]


FOLIAGE = dict(roughness=0.7, normalStrength=0.5, aoStrength=0.5, wetRoughness=0.4, wetDarken=0.12)


def write_manifest():
    rules = [
        maps_rule("Shipwreck hull: rusted mossy riveted plates, torn holes, pillar, barnacled rock, flaking rust",
                  "SHPWREK1", "rusted-metal", "SHPWREK1", roughness=0.82, metallic=0.28, normalStrength=1.1,
                  aoStrength=0.85, wetRoughness=0.4, wetDarken=0.24),
        maps_rule("Shipwreck hull and deck: torn plates, gunwale, planking, hatch, skylights, portholes",
                  "SHPWREK2", "rusted-metal", "SHPWREK2", roughness=0.82, metallic=0.28, normalStrength=1.1,
                  aoStrength=0.85, wetRoughness=0.4, wetDarken=0.24),
    ]
    for n in range(1, 6):
        rules.append(maps_rule(f"Checkpoint banner {n}: bamboo poles with nodes, woven mat (printed face flat)",
                               f"ISBAN{n}", "wood", "ISBAN", roughness=0.7, normalStrength=1.0, aoStrength=0.8,
                               reflectance=0.45, wetRoughness=0.45, wetDarken=0.25))
    rules.append(scalar_rule(
        "Voodoo totem: painted carved wood mask and bone skull kept flat, weathered plank, carved panel", "VUDUMASK",
        "wood", roughness=0.72, normalStrength=0.0, aoStrength=0.6, reflectance=0.45, wetRoughness=0.45,
        wetDarken=0.25, autoSynthesize=False,
        regions=[
            {"rect": uv(0, 0, 128, 256), "roughness": 0.66, "metallic": 0.0, "clearcoat": 0.12},
            {"rect": uv(130, 0, 256, 178), "roughness": 0.6, "metallic": 0.0, "clearcoat": 0.08},
            {"rect": uv(130, 180, 182, 256), "roughness": 0.86, "metallic": 0.0, "clearcoat": 0.0},
            {"rect": uv(184, 180, 256, 256), "roughness": 0.7, "metallic": 0.0, "clearcoat": 0.05},
        ]))
    rules.append(scalar_rule("Fern: waxy fronds", "IS8FRN", "foliage", **FOLIAGE))
    for n in (1, 2, 3, 4, 6):
        rules.append(scalar_rule(f"Palm {n}: waxy fronds and fibrous trunk", f"NISTR{n}", "foliage", **FOLIAGE))
    rules += [
        terrain_rule("Mayan Island path: rocky jungle dirt that turns to mud", "dirt", "dirt", roughness=0.92,
                     normalStrength=1.1, wetRoughness=0.5, wetDarken=0.38),
        terrain_rule("Mayan Island cliffs: weathered volcanic rock, steep enough to shed water", "rock", "rock",
                     roughness=0.88, normalStrength=1.25, wetRoughness=0.6, wetDarken=0.32),
        terrain_rule("Mayan Island grass: lush jungle grass", "grass", "grass", roughness=0.86, normalStrength=0.85,
                     wetRoughness=0.48, wetDarken=0.22),
        terrain_rule("Mayan Island default ground: dirt", "default", "dirt", roughness=0.9, normalStrength=1.0,
                     wetRoughness=0.4, wetDarken=0.34),
    ]
    manifest = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Mayan Island Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": (
            "Clean-room PBR material layer for the stock Mayan Island track (MAIN.SIT): the shipwreck's rusted, "
            "mossy riveted hull with torn holes, its deck, hatch and skylights, barnacled rock and flaking rust; "
            "bamboo-framed woven checkpoint banners (printed faces flat); the voodoo totem's carved faces kept "
            "flat; foliage rules for the ferns and palms; and terrain tuned for the jungle path, the cliffs and the "
            "grass. Every map is procedural; contains zero game data."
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
    gen_wreck1()
    gen_wreck2()
    gen_banner()
    write_manifest()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in os.listdir(MAPS))
    print(f"{len(os.listdir(MAPS))} maps, {total / 1048576:.2f} MiB")


if __name__ == "__main__":
    main()
