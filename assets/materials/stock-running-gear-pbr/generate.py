#!/usr/bin/env python3
"""Clean-room PBR maps for the running gear every stock MTM2 truck shares (each TRK names axle3.bin, shock2.raw and
axlebar2.raw, and every truck draws DRVSHAFT.BIN): the axle housing NEWAXLE, the driveshaft BARDRV, the shock
absorbers SHOCK2 and the four-link bars AXLEBAR2.

Run from anywhere: `python3 assets/materials/stock-running-gear-pbr/generate.py` rewrites maps/ and pack.json.

Ported from the Snake Bite pack's running gear (assets/materials/snakebite-pbr/generate.py), which ships the same
four stems for Snake Bite alone, and refitted to the stock layouts. Every map is built from math and seeded noise;
nothing here reads a game file. Numbers are measured by eye on the stock 64x64 textures and on the models' texture
coordinates (stock pixels, origin top left):

- NEWAXLE (AXLE3.BIN): the box-section axle's front and back faces carry the whole picture: the tube faces at
  u 1..19.64 and 43.61..62.24 (v 16.31..46.93) show two tubes each, the differential's faceted front u 19.64..43.61
  carries the cover; the top and bottom faces sample single rows (v 16.31, 46.93, the cover's ends), which stay
  dark housing.
- BARDRV (DRVSHAFT.BIN): a hexagonal prism, each facet mapped to the whole texture with u along the shaft (later
  stretched to the shaft's length) and v across the facet, so the normals round each facet into a cylinder.
- SHOCK2, AXLEBAR2: camera-facing ribbons, u across and v along, so the normals round them into tubes.
"""

import json
import math
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")


def bump(x, c, w):
    return np.exp(-(((x - c) / w) ** 2))


def tilt_normal(base_ny, base_nx, height, strength):
    """A normal map from a base tilt (the rounding of a flat facet or ribbon, as unit-sphere x and y components) with
    the relief of `height` added on top. Returns RGBA8 in pbrgen's convention (+X right, +Y up)."""
    detail = pg.height_to_normal(height, strength, wrap=False).astype(np.float32) / 255.0 * 2.0 - 1.0
    dx = detail[..., 0] / np.maximum(detail[..., 2], 1e-3)
    dy = detail[..., 1] / np.maximum(detail[..., 2], 1e-3)
    bz = np.sqrt(np.clip(1.0 - base_nx ** 2 - base_ny ** 2, 0.0, 1.0))
    nx, ny, nz = base_nx + dx * bz, base_ny + dy * bz, bz
    inv = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz)
    out = np.empty(height.shape + (4,), np.uint8)
    out[..., 0] = np.clip((nx * inv * 0.5 + 0.5) * 255 + 0.5, 0, 255)
    out[..., 1] = np.clip((ny * inv * 0.5 + 0.5) * 255 + 0.5, 0, 255)
    out[..., 2] = np.clip((nz * inv * 0.5 + 0.5) * 255 + 0.5, 0, 255)
    out[..., 3] = 255
    return out


def save_orm(s, stem):
    pg.save_rgba(os.path.join(MAPS, f"{stem}_ORM.png"), pg.pack_orm(np.clip(s.ao, 0, 1), np.clip(s.rough, 0.04, 1), np.clip(s.metal, 0, 1), np.clip(s.cc, 0, 1)))


# ---------------------------------------------------------------------------------------------------------------------
# NEWAXLE

def newaxle(size=256):
    """Two round tubes either side of a cast differential with a domed, bolted cover; the dark housing between and
    around them is rough cast steel with a little metal, so it reads as a part under the truck and not a flat hole."""
    s = pg.Surface(size, ref=64, rough=0.62, metal=0.30, cc=0.05, ao=0.8)
    x, y = s.xx, s.yy
    cast = s.noise(14, octaves=3, seed=606)
    h = np.zeros_like(x)
    tube = np.zeros_like(x)
    # (x0, x1, centre y at x0, centre y at x1, half height at x0, half height at x1), measured on the stock picture.
    tubes = [
        (2.0, 22.5, 22.6, 22.6, 2.9, 2.9),
        (37.5, 60.5, 22.0, 22.0, 2.9, 2.9),
        (2.0, 21.5, 38.4, 40.2, 3.4, 2.6),
        (42.0, 60.5, 40.6, 38.2, 2.4, 3.6),
    ]
    for x0, x1, c0, c1, h0, h1 in tubes:
        t = np.clip((x - x0) / (x1 - x0), 0.0, 1.0)
        cy, hh = c0 + (c1 - c0) * t, h0 + (h1 - h0) * t
        across = pg.cylinder((y - cy) / hh)
        span = pg.smoothstep(x0 - 0.3, x0 + 0.6, x) * pg.smoothstep(x1 + 0.3, x1 - 0.6, x)
        m = across * span
        tube = np.maximum(tube, np.clip(m * 3.0, 0.0, 1.0))
        h = np.maximum(h, 0.42 * m)
    # Tube ends: a welded flange ring at the outer ends.
    flange = (bump(x, 3.0, 0.7) + bump(x, 59.6, 0.7)) * tube
    h += 0.08 * flange
    # Collars where the tubes enter the centre section.
    collar = np.zeros_like(x)
    for x0, x1, y0, y1 in ((20.0, 23.6, 17.0, 47.5), (37.4, 41.6, 18.0, 46.5)):
        cx, hw = (x0 + x1) / 2, (x1 - x0) / 2
        m = pg.cylinder((x - cx) / hw) * pg.smoothstep(y0 - 0.5, y0 + 1.0, y) * pg.smoothstep(y1 + 0.5, y1 - 1.0, y)
        collar = np.maximum(collar, np.clip(m * 3.0, 0.0, 1.0))
        h = np.maximum(h, 0.30 * m)
    # Differential cover: an ellipse about (30.5, 33), radii 7.6 x 24.2, domed, with a bolted flange.
    er = np.hypot((x - 30.5) / 7.6, (y - 33.0) / 24.2)
    cover = pg.smoothstep(1.03, 0.97, er)
    dome = pg.cylinder(er / 0.86) * 0.30
    flange_ring = pg.smoothstep(0.80, 0.86, er) * pg.smoothstep(1.0, 0.95, er)
    bolts = np.zeros_like(x)
    for k in range(10):
        a = k * 2 * math.pi / 10 + math.pi / 10
        bx, by = 30.5 + 7.6 * 0.93 * math.cos(a), 33.0 + 24.2 * 0.93 * math.sin(a)
        bolts = np.maximum(bolts, pg.cylinder(np.hypot(x - bx, (y - by) * 0.6) / 0.9))
    hc = 0.34 + dome * pg.smoothstep(0.86, 0.80, er) + 0.10 * flange_ring + 0.12 * bolts
    h = h * (1.0 - cover) + hc * cover + (cast - 0.5) * 0.05
    s.height = h.astype(np.float32)
    steel = np.maximum(tube, collar)
    s.paint(steel, rough=0.34, metal=0.62, cc=0.10, ao=1.0)
    s.paint(cover, rough=0.50, metal=0.50, cc=0.05, ao=1.0)
    s.paint(bolts * cover, rough=0.30, metal=0.75)
    s.rough = (s.rough + (cast - 0.5) * 0.12).astype(np.float32)
    s.ao *= (1.0 - 0.35 * pg.smoothstep(0.86, 0.80, er) * (1.0 - flange_ring) * 0.3 - 0.25 * bump(er, 1.0, 0.04)).astype(np.float32)
    return s


# ---------------------------------------------------------------------------------------------------------------------
# BARDRV

def bardrv(size=128):
    """Each hexagon facet rounded into a sixth of a tube (normals swing 30 degrees either way across v), with welded
    yokes near both ends, faint lathe rings and oily grime patches."""
    s = pg.Surface(size, ref=64, rough=0.44, metal=0.68, cc=0.06, ao=0.92)
    x, y = s.xx, s.yy
    yc, hw = (1.0 + 62.75) / 2, (62.75 - 1.0) / 2
    theta = np.radians(30.0) * np.clip((yc - y) / hw, -1.0, 1.0)
    weld = bump(x, 4.0, 0.9) + bump(x, 59.8, 0.9)
    yoke = pg.smoothstep(3.0, 1.5, x) + pg.smoothstep(60.8, 62.2, x)
    lathe = np.sin(x * 2.1) * 0.012
    grime = s.noise(5, octaves=3, seed=707)
    h = 0.18 * weld + 0.10 * yoke + lathe + (s.noise(9, octaves=2, seed=708) - 0.5) * 0.03
    s.height = h.astype(np.float32)
    s.rough = (0.36 + 0.30 * grime).astype(np.float32)
    s.metal = (0.74 - 0.30 * grime).astype(np.float32)
    s.ao = np.clip(0.95 - 0.18 * grime - 0.25 * bump(x, 2.9, 0.5) - 0.25 * bump(x, 60.9, 0.5), 0.5, 1.0).astype(np.float32)
    s.paint(np.clip(weld, 0, 1), rough=0.55, metal=0.55)
    normal = tilt_normal(np.sin(theta), np.zeros_like(theta), s.height, 2.4)
    return s, normal


# ---------------------------------------------------------------------------------------------------------------------
# Ribbons (u across, v along)

def tube_tilt(x, half_angle_deg=65.0):
    """The across-the-ribbon normal swing of a round tube filling the ribbon's width: toward -x on the left edge
    and +x on the right, as a convex height field would give."""
    t = np.clip((x - 32.0) / 32.0, -1.0, 1.0)
    return np.sin(np.radians(half_angle_deg) * t)


def shock2(size=128):
    """Polished chrome shock body filling the ribbon, a machined steel collar at the bottom end (y 55..60) and the
    dark rubber bushing beyond it."""
    s = pg.Surface(size, ref=64, rough=0.12, metal=0.96, cc=0.0, ao=1.0)
    x, y = s.xx, s.yy
    collar = pg.smoothstep(54.0, 55.5, y) * pg.smoothstep(60.5, 59.5, y)
    bush = pg.smoothstep(60.0, 61.2, y)
    polish = s.noise(4, octaves=2, seed=808, cells_y=24)
    h = 0.20 * collar + 0.06 * bump(y, 55.0, 0.5) - 0.10 * bush + (polish - 0.5) * 0.01
    s.height = h.astype(np.float32)
    s.rough = (0.11 + 0.03 * polish).astype(np.float32)
    s.paint(collar, rough=0.30, metal=0.82, cc=0.05)
    s.paint(bush, rough=0.82, metal=0.0, cc=0.0, ao=0.6)
    s.ao *= (1.0 - 0.3 * bump(y, 54.0, 0.6)).astype(np.float32)
    normal = tilt_normal(np.zeros_like(x), tube_tilt(x), s.height, 2.0)
    return s, normal


def axlebar2(size=128):
    """A brushed steel tube: lengthwise brushing streaks and light wear, rounded across the ribbon."""
    s = pg.Surface(size, ref=64, rough=0.30, metal=0.78, cc=0.08, ao=1.0)
    x, y = s.xx, s.yy
    streak = s.noise(16, octaves=2, seed=909, cells_y=3)
    wear = s.noise(3, octaves=3, seed=910)
    s.height = ((streak - 0.5) * 0.03).astype(np.float32)
    s.rough = (0.27 + 0.06 * streak + 0.08 * wear).astype(np.float32)
    s.metal = (0.80 - 0.10 * wear).astype(np.float32)
    s.ao = (0.96 - 0.06 * wear).astype(np.float32)
    normal = tilt_normal(np.zeros_like(x), tube_tilt(x, 60.0), s.height, 2.0)
    return s, normal


# ---------------------------------------------------------------------------------------------------------------------

def generate():
    os.makedirs(MAPS, exist_ok=True)
    for f in os.listdir(MAPS):
        if f.lower().endswith(".png"):
            os.remove(os.path.join(MAPS, f))
    ax = newaxle(256)
    pg.save_rgba(os.path.join(MAPS, "NEWAXLE_N.png"), pg.height_to_normal(ax.height, 3.0, wrap=False))
    save_orm(ax, "NEWAXLE")
    for stem, fn in (("BARDRV", bardrv), ("SHOCK2", shock2), ("AXLEBAR2", axlebar2)):
        s, normal = fn(128)
        pg.save_rgba(os.path.join(MAPS, f"{stem}_N.png"), normal)
        save_orm(s, stem)


RULES = [
    ("Axle housing: steel tubes, cast differential with a bolted cover", "truck-axle", "NEWAXLE",
     dict(preset="brushed-metal", roughness=0.4, metallic=0.6, clearcoat=0.08, normalStrength=1.1, aoStrength=0.85, wetRoughness=0.45, wetDarken=0.08)),
    ("Driveshaft: rounded steel tube with welded yokes and grime", "truck-driveshaft", "BARDRV",
     dict(preset="brushed-metal", roughness=0.44, metallic=0.68, clearcoat=0.06, normalStrength=1.0, aoStrength=0.8, wetRoughness=0.45, wetDarken=0.08)),
    ("Shock absorbers: polished chrome bodies", "truck-suspension", "SHOCK2",
     dict(preset="chrome", roughness=0.12, metallic=0.96, clearcoat=0.0, normalStrength=1.0, aoStrength=0.75, wetRoughness=0.6, wetDarken=0.0)),
    ("Four-link bars: brushed steel tubes", "truck-suspension", "AXLEBAR2",
     dict(preset="brushed-metal", roughness=0.3, metallic=0.78, clearcoat=0.08, normalStrength=1.0, aoStrength=0.75, wetRoughness=0.5, wetDarken=0.05)),
]


def write_manifest():
    rules = []
    for name, scope, stem, layer in RULES:
        lay = dict(layer)
        lay.update(autoSynthesize=False, normalMap=f"maps/{stem}_N.png", ormMap=f"maps/{stem}_ORM.png")
        rules.append({"name": name, "target": {"scope": scope, "texture": stem}, "layer": lay})
    manifest = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Stock Running Gear Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": (
            "Original clean-room PBR maps for the running gear all stock trucks share: the axle housing with round "
            "steel tubes and a cast differential under a bolted cover, a driveshaft whose hexagon facets shade as a "
            "round tube, polished chrome shock absorbers and brushed steel four-link bars. Built from math alone; "
            "contains no game data."
        ),
        "priority": 15,
        "rules": rules,
    }
    with open(os.path.join(HERE, "pack.json"), "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=2)
        f.write("\n")


def main():
    generate()
    write_manifest()
    files = sorted(os.listdir(MAPS))
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in files)
    print(f"{len(files)} maps, {total / 1048576:.2f} MiB, and pack.json in {HERE}")


if __name__ == "__main__":
    main()
