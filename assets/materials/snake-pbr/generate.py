#!/usr/bin/env python3
"""Clean-room PBR maps for the stock canyon track SNAKE (Sidewinder Canyon: the parked motorhome, pit wall blocks and
the arrow signs' plank backs; the textures live in SNAKE.POD).

Every map is built from coordinates, procedural shapes and seeded noise (docs/PBR_MATERIALS.md). No game file is read:
the rectangles and circles below were measured by eye on the stock sheets, in their own pixels (256 or 64 wide).

    python3 assets/materials/snake-pbr/generate.py
"""

import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))
import pbrgen as pg  # noqa: E402

MAPS = os.path.join(HERE, "maps")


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


def main():
    os.makedirs(MAPS, exist_ok=True)
    for f in os.listdir(MAPS):
        os.remove(os.path.join(MAPS, f))
    written = []
    for fn in (motorhome, pit_block_lettered, pit_block_framed, pit_rust, pit_concrete, sign_back):
        written += fn()
    print("\n".join(written))


if __name__ == "__main__":
    main()
