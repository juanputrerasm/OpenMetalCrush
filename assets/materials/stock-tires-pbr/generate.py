#!/usr/bin/env python3
"""Clean-room PBR maps for every stock tire texture of MTM2's truck archive, shared by all stock trucks.

Run from anywhere: `python3 assets/materials/stock-tires-pbr/generate.py` rewrites maps/ and pack.json.

Every map is built from math and seeded noise; nothing here reads a game file. The numbers below are measured by
eye on the stock 64x64 textures and on the tire models' texture coordinates (stock pixels, origin top left).

The stock tire sets (a TRK's `tireModelBaseName`; the 16 model is the one drawn, 10 and 08 are its lower levels of
detail, which are covered cheaply):

  bfc  16GRYL*  turbine alloy wheel            red  16REL*   red steel wheel, polished lip
  grn  16GREL*  green steel wheel, painted lip  wht  16WHL*   black steel wheel, polished lip
  sil  16SILVL* silver steel wheel              yel  16YEL*   orange steel wheel, painted yellow lip
  tire 16TREL*, 16TRER* four-window alloy wheel (no stock truck uses it)

Parts of the 16 model: 1 the tread (three chevron lugs a side repeat over v 1..61.24, two of the 16 tread
facets), 2 the wheel face (a disc of radius 30.12 about (31.12, 31.12), sunk about a foot into the tire),
3 the outer sidewall ring (r 16.2..28.1 about (29.11, 31.12)), the inner sidewall disc on the same centre, and
the rim barrel as a strip at u 60.2..62.2 whose v runs from the lip (v 1) down to the wheel face (v 61.24). The
tire set's sidewall maps its barrel inside the bead circle instead, on a centred layout (see `sidewall_centred`).

The 10 model draws parts 1 tread, 2 a shallower wheel at 0.79 scale with flat lip colour around it, 3 the centred
sidewall; the 08 model draws 1 the inner sidewall disc, 2 the whole outer face (a small wheel in sidewall rubber)
and 3 the tread across the full width. The tire set's parts are numbered differently at each size (see RULES).

Values follow docs/PBR_MATERIALS.md: matte rubber (roughness 0.84..0.95, no metal, no clearcoat), tread troughs
dark and rough, rims in their sunk wheel wells as brushed or polished alloy rather than dark mirror chrome, and
painted steel wheels with low metal and a glossy clearcoat so their stock colour shows through.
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

# ---------------------------------------------------------------------------------------------------------------------
# Finishes (roughness, metallic, clearcoat)

RUBBER = (0.88, 0.0, 0.0)
PAINT = (0.30, 0.10, 0.62)  # glossy painted steel: the stock colour shows through
SILVER = (0.32, 0.52, 0.50)  # silver metallic paint
POLISHED = (0.20, 0.90, 0.10)  # polished lips, rings and nuts: their stock pixels are near white, so they stay bright
ALLOY = (0.28, 0.74, 0.22)  # brushed alloy on light grey stock pixels (lips)
CAST = (0.36, 0.38, 0.30)  # lacquered cast alloy on mid-grey stock pixels: more metal would read as a dark mirror
#                             in the sunk wheel well (docs/PBR_MATERIALS.md, shadowed wheels)
SATIN = (0.45, 0.22, 0.25)  # satin grey powder coat
BLACK_NUT = (0.42, 0.55, 0.10)  # black oxide lug nuts
CHROME_NUT = (0.17, 0.92, 0.08)
VOID = (0.86, 0.20, 0.0)  # a window into the dark wheel interior
BARREL = (0.40, 0.32, 0.20)  # bare rim barrels: the barrel faces the axle, so a polished one only mirrors the
#                              wheel face and the tire's dark inside; satin, its lit stock colour shows


def polar(s, cx, cy):
    dx, dy = s.xx - cx, s.yy - cy
    return np.hypot(dx, dy), np.arctan2(dy, dx)


def bump(x, c, w):
    """A smooth ridge (or, subtracted, a groove) centred on `c`, `w` wide."""
    return np.exp(-(((x - c) / w) ** 2))


def band(x, a, b, f=0.3):
    """1 between `a` and `b`, softened over `f` either side."""
    return pg.smoothstep(a - f, a + f, x) * pg.smoothstep(b + f, b - f, x)


def finish(s, mask, fin, ao=None):
    s.paint(mask, rough=fin[0], metal=fin[1], cc=fin[2], ao=ao)


def hex_nuts(s, cx, cy, ring_r, count, nut_r, start=-math.pi / 2):
    """Hex lug nuts with domed caps on a bolt circle: returns (mask, height)."""
    mask = np.zeros_like(s.xx)
    height = np.zeros_like(s.xx)
    for k in range(count):
        a = start + k * 2 * math.pi / count
        dx = s.xx - (cx + ring_r * math.cos(a))
        dy = s.yy - (cy + ring_r * math.sin(a))
        # Rotate into the nut's frame so each hex sits square to the bolt circle.
        ux = dx * math.cos(a) + dy * math.sin(a)
        uy = -dx * math.sin(a) + dy * math.cos(a)
        hexd = np.maximum(np.abs(uy), np.abs(ux) * 0.866 + np.abs(uy) * 0.5)
        m = pg.smoothstep(nut_r + 0.18, nut_r - 0.18, hexd)
        dome = np.clip(1.0 - (np.hypot(dx, dy) / (nut_r * 0.8)) ** 2, 0.0, 1.0)
        mask = np.maximum(mask, m)
        height = np.maximum(height, m * (0.22 + 0.18 * dome))
    return mask, height


def grain(s, seed, amp=0.035, cells=24):
    """Fine moulded-rubber grain: smooth fbm, never white noise (it would not compress)."""
    return (s.noise(cells, octaves=3, seed=seed) - 0.5) * amp


# ---------------------------------------------------------------------------------------------------------------------
# Tread (part 1 of the 16 and 10 models, part 3 of the 08; the tire set's 1, 3 and 2)

TREAD_PERIOD = 60.24 / 3.0  # three lugs a side over the facet pair's v 1..61.24
TREAD_SLOPE = 1.12  # the lug edges climb 1.12 px in v for each px out from the centre line
TREAD_CENTRE = 31.39  # middle of the flat tread band u 8.91..53.87
LUG_DUTY = 0.60  # share of a period that is lug; the rest is trough


def tread(size=256):
    """Staggered chevron lugs: V pointing down the texture, left and right halves offset by half a period.

    The pattern repeats over the UVs' v 1..61.24, not the texture's edges (never sampled), so it is laid out with
    that period and saved without wrapping. On the shoulders (u < 8.91, u > 53.87) the stock UVs taper toward the
    smaller radius (v 6.04..56.2 at the outer edge); v is stretched back to arc length there so the lugs stay
    continuous across facet seams."""
    s = pg.Surface(size, ref=64, rough=0.86, metal=0.0, cc=0.0)
    x, y = s.xx, s.yy
    xc = np.clip(x, 1.0, 61.24)
    taper = np.where(xc < 8.91, 5.04 * (8.91 - xc) / 7.91, np.where(xc > 53.87, 5.04 * (xc - 53.87) / 7.37, 0.0))
    v = 31.12 + (y - 31.12) * 30.12 / (30.12 - taper)
    side = x - TREAD_CENTRE
    sd = np.abs(side)
    v0 = np.where(side < 0.0, 1.0, 1.0 + TREAD_PERIOD * 0.5)
    f = ((v - v0 + TREAD_SLOPE * sd) / TREAD_PERIOD) % 1.0
    bevel = 0.07
    lug = pg.smoothstep(0.0, bevel, f) * pg.smoothstep(LUG_DUTY, LUG_DUTY - bevel, f)
    crown = 1.0 - 0.18 * ((f - LUG_DUTY * 0.5) / (LUG_DUTY * 0.5)) ** 2
    # Lug ends meet staggered on the centre line, parted by a shallow slot.
    centre_slot = bump(side, 0.0, 0.45)
    # Toward the shoulder edge the lug tops round off.
    shoulder_roll = 1.0 - 0.25 * pg.smoothstep(6.0, 1.0, x) - 0.25 * pg.smoothstep(56.0, 61.0, x)
    wear = s.noise(10, octaves=3, seed=101)
    trough_dirt = s.noise(18, octaves=3, seed=102)
    h = 0.58 * lug * crown * shoulder_roll * (1.0 - 0.35 * centre_slot)
    h += (1.0 - lug) * (trough_dirt - 0.5) * 0.08
    h += lug * (wear - 0.5) * 0.05 + grain(s, 103, 0.03, 32)
    s.height = h.astype(np.float32)
    soft = pg.box_blur(lug, radius=max(1, size // 96))
    s.ao = np.clip(0.42 + 0.56 * soft - 0.15 * centre_slot * lug, 0.3, 1.0).astype(np.float32)
    s.rough = np.clip(0.93 - 0.09 * lug + (wear - 0.5) * 0.05, 0.84, 0.95).astype(np.float32)
    return s


# ---------------------------------------------------------------------------------------------------------------------
# Sidewalls

def sidewall_rubber(s, r, a, lip_r, shoulder_r, seed):
    """Moulded sidewall between a rim lip at `lip_r` and the tread shoulder at `shoulder_r` (stock pixels): a raised
    bead ring by the rim, a parting groove, a gently bulging wall and short radial grip ribs at the shoulder.
    Inside `lip_r` is the dark hollow of the wheel, seen only on the inner disc. Returns the height."""
    hole = pg.smoothstep(lip_r - 0.4, lip_r - 1.2, r)
    bead_c = lip_r + 1.7
    bead = bump(r, bead_c, 1.3)
    parting = bump(r, bead_c + 2.1, 0.45)
    wall = pg.smoothstep(bead_c + 1.5, bead_c + 5.5, r) * pg.smoothstep(shoulder_r + 1.0, shoulder_r - 3.0, r)
    rib_zone = pg.smoothstep(shoulder_r - 3.2, shoulder_r - 1.8, r)
    rib_wave = 0.5 + 0.5 * np.cos(a * SHOULDER_BLOCKS)
    ribs = pg.smoothstep(0.35, 0.8, rib_wave) * rib_zone
    line = bump(r, shoulder_r - 3.6, 0.35)
    h = 0.30 * bead - 0.12 * parting + 0.10 * wall + 0.08 * ribs - 0.06 * line
    h = h * (1.0 - hole) - 0.05 * hole
    h += grain(s, seed, 0.03, 28) * (1.0 - hole)
    s.height += h.astype(np.float32)
    s.ao *= (1.0 - 0.45 * hole - 0.22 * parting - 0.18 * line - 0.10 * pg.smoothstep(0.65, 0.2, rib_wave) * rib_zone).astype(np.float32)
    s.paint(hole, rough=0.84)
    s.paint(bead, rough=0.82)
    return h


SHOULDER_BLOCKS = 24  # one moulded block per tread lug around the tire (3 a tile, 8 tiles)
STRIP_X = 58.6  # the rim barrel strip of the 16 model's part 3 (UVs u 60.24..62.24); x 57.3..58.6 is never drawn


def sidewall16(size=256):
    """Part 3 of the 16 model: sidewall ring about (29.11, 31.12) from the lip (r 16.2) to the shoulder (r 28.1),
    and the rim barrel strip. Returns the surface and the strip mask (its finish is the tire set's)."""
    s = pg.Surface(size, ref=64, rough=RUBBER[0], metal=0.0, cc=0.0)
    r, a = polar(s, 29.11, 31.12)
    sidewall_rubber(s, r, a, 16.2, 28.1, 201)
    strip = pg.smoothstep(STRIP_X - 0.5, STRIP_X, s.xx)
    y = s.yy
    # Down the barrel: the rolled lip, a flat, the raised bead seat, then the plain barrel to the wheel face.
    lip_roll = bump(y, 6.0, 2.4)
    seat = pg.smoothstep(15.0, 17.5, y) * pg.smoothstep(29.0, 26.5, y)
    crease = bump(y, 1.6, 0.9)
    barrel = 0.42 * lip_roll + 0.22 * seat - 0.10 * crease
    s.height = (s.height * (1.0 - strip) + barrel * strip).astype(np.float32)
    deep = pg.smoothstep(8.0, 61.0, y)
    s.ao = (s.ao * (1.0 - strip) + np.clip(0.98 - 0.08 * deep - 0.20 * crease, 0.75, 1.0) * strip).astype(np.float32)
    return s, strip


def sidewall_centred(size=256):
    """The centred sidewall layout (about (31.12, 31.12)): the 10 model's part 3, the 08 model's inner disc
    (part 1) and every size of the tire set's sidewall, whose barrel maps inside the bead circle (r 12.5..17.4)."""
    s = pg.Surface(size, ref=64, rough=RUBBER[0], metal=0.0, cc=0.0)
    r, a = polar(s, 31.12, 31.12)
    sidewall_rubber(s, r, a, 15.0, 30.12, 301)
    return s


# ---------------------------------------------------------------------------------------------------------------------
# Wheels. Radii are those of the 16 model's wheel face; `sc` shrinks the wheel for the lower levels of detail.

def outside(s, r, a, kind, r0, fin, seed):
    """What lies beyond the wheel's outer edge `r0`: nothing drawn ('none'), the flat lip colour of the 10 model
    ('flat'), or the 08 model's sidewall rubber with a dark crease ('sidewall')."""
    out = pg.smoothstep(r0 - 0.2, r0 + 0.2, r)
    if kind == "none":
        finish(s, out, fin)
        return out
    if kind == "flat":
        s.height = (s.height * (1.0 - out) + 0.30 * out).astype(np.float32)
        finish(s, out, fin)
        return out
    s.height = (s.height * (1.0 - out)).astype(np.float32)
    finish(s, out, RUBBER, ao=1.0)
    crease = band(r, r0, r0 + 2.2, 0.5)
    s.height -= (0.12 * crease).astype(np.float32)
    s.ao *= (1.0 - 0.5 * crease).astype(np.float32)
    rr = np.where(out > 0, r, 99.0)
    sidewall_rubber(s, rr, a, r0 + 2.4, 30.12, seed)
    return out


def steel_wheel(size, cx, cy, sc, lip_in, lip_out, fins, beyond="none", seed=400):
    """A pressed steel monster-truck wheel: rolled outer lip, a dished face with two pressed step rings, a flat
    mounting face with twelve lug nuts on a 14.1 px circle, a grooved hub plate and a centre cap.

    `fins`: finishes of 'dish', 'lip', 'nut' and 'hub'. `lip_in`, `lip_out`: the lip ring (stock pixels)."""
    s = pg.Surface(size, ref=64, rough=fins["dish"][0], metal=fins["dish"][1], cc=fins["dish"][2])
    r, a = polar(s, cx, cy)
    rr = r / sc
    dish_out = lip_in / sc
    h = np.zeros_like(r)
    hub = pg.smoothstep(11.6, 11.0, rr)
    hub_groove = bump(rr, 11.8, 0.55)
    mount = band(rr, 12.3, 15.8, 0.4)
    dish = pg.smoothstep(15.0, 16.5, rr) * pg.smoothstep(dish_out + 0.3, dish_out - 0.3, rr)
    ramp = np.clip((rr - 15.8) / max(dish_out - 15.8, 1.0), 0.0, 1.0)
    steps = 0.05 * bump(rr, 19.6, 0.55) + 0.05 * bump(rr, 23.0, 0.55)
    cap_ring = bump(rr, 7.0, 0.5)
    cap = pg.smoothstep(6.6, 6.0, rr) * np.clip(1.0 - (rr / 6.3) ** 2, 0.0, 1.0)
    h += hub * (0.30 + 0.08 * cap_ring + 0.10 * cap) - 0.12 * hub_groove
    h += mount * 0.12
    h += dish * (0.12 + 0.26 * ramp ** 1.3 + steps)
    lip = band(r, lip_in, lip_out + 0.6, 0.25)
    t = np.clip((r - lip_in) / max(lip_out - lip_in, 0.5), 0.0, 1.0)
    lip_h = 0.40 + 0.24 * np.sin(np.pi * np.clip(t * 0.85 + 0.1, 0.0, 1.0))
    lip_crease = bump(r, lip_in, 0.45 * max(sc, 0.5))
    h = h * (1.0 - lip) + lip_h * lip - 0.12 * lip_crease
    nut_mask, nut_h = hex_nuts(s, cx, cy, 14.1 * sc, 12, max(1.3 * sc, 0.55))
    h = np.maximum(h, (0.12 + nut_h) * nut_mask + h * (1.0 - nut_mask))
    s.height = (h + grain(s, seed, 0.012, 20)).astype(np.float32)
    finish(s, hub, fins["hub"])
    finish(s, lip, fins["lip"])
    finish(s, nut_mask, fins["nut"])
    s.ao = np.clip(1.0 - 0.45 * hub_groove - 0.45 * lip_crease - 0.18 * dish * (1.0 - ramp) - 0.12 * steps * 4.0, 0.3, 1.0).astype(np.float32)
    s.ao *= (1.0 - 0.25 * pg.box_blur(nut_mask, max(1, size // 128)) * (1.0 - nut_mask)).astype(np.float32)
    outside(s, r, a, beyond, lip_out + 0.6, fins["lip"], seed + 1)
    return s


def turbine_wheel(size, cx, cy, sc, ring_in, ring_out, beyond="none", seed=500):
    """The bfc set's cast turbine wheel: a satin outer ring, a machined bowl with six swirled vents, a polished
    inner ring, a hexagonal hub boss with six bolts and a domed centre cap."""
    s = pg.Surface(size, ref=64, rough=CAST[0], metal=CAST[1], cc=CAST[2])
    r, a = polar(s, cx, cy)
    rr = r / sc
    bowl_out = ring_in / sc
    ring = band(r, ring_in, ring_out + 0.6, 0.45)
    t = np.clip((r - ring_in) / max(ring_out - ring_in, 0.5), 0.0, 1.0)
    ring_h = 0.33 + 0.06 * t + 0.08 * bump(t, 0.92, 0.12)
    bowl = pg.smoothstep(bowl_out + 0.3, bowl_out - 0.3, rr)
    swirl = a - 0.11 * (rr - 14.5)
    lobe = 0.5 + 0.5 * np.cos(6.0 * swirl)
    span = np.clip((rr - 14.6) / (21.6 - 14.6), 0.0, 1.0)
    width = np.clip(np.sin(np.pi * span), 0.0, 1.0) ** 0.7
    e0, e1 = 1.0 - 0.32 * width, 1.0 - 0.14 * width
    tv = np.clip((lobe - e0) / np.maximum(e1 - e0, 1e-3), 0.0, 1.0)
    vent = tv * tv * (3.0 - 2.0 * tv) * band(rr, 14.6, 21.6, 0.6)
    vane = bowl * (1.0 - vent) * band(rr, 13.2, bowl_out, 0.3)
    inner_ring = bump(rr, 12.4, 0.7)
    hexr = rr * np.cos(((a + math.pi / 6) % (math.pi / 3)) - math.pi / 6)
    boss = pg.smoothstep(10.9, 10.3, hexr)
    boss_edge = bump(hexr, 10.6, 0.45)
    cap = pg.smoothstep(4.8, 4.2, rr)
    dome = np.clip(1.0 - (rr / 4.6) ** 2, 0.0, 1.0)
    bolts, bolt_h = hex_nuts(s, cx, cy, 7.6 * sc, 6, max(1.0 * sc, 0.5), start=-math.pi / 2 + math.pi / 6)
    h = vane * (0.10 + 0.22 * pg.smoothstep(13.0, bowl_out, rr)) - 0.22 * vent
    h += 0.16 * inner_ring + boss * 0.26 + 0.06 * boss_edge + cap * (0.10 * dome)
    h = h * (1.0 - ring) + ring_h * ring
    h = np.maximum(h, (0.26 + bolt_h * 0.6) * bolts + h * (1.0 - bolts))
    brushed = (s.noise(6, octaves=2, seed=seed) - 0.5)
    s.height = (h + 0.008 * brushed).astype(np.float32)
    s.rough = (s.rough + 0.04 * brushed).astype(np.float32)
    finish(s, ring, SATIN)
    finish(s, vent, VOID)
    finish(s, np.maximum(inner_ring * bowl, np.maximum(cap, bolts)), POLISHED)
    s.ao = np.clip(1.0 - 0.62 * vent - 0.20 * pg.box_blur(vent, max(1, size // 96)) - 0.15 * bump(rr, bowl_out, 0.8), 0.28, 1.0).astype(np.float32)
    outside(s, r, a, beyond, ring_out + 0.6, SATIN, seed + 1)
    return s


def window_wheel(size, cx, cy, sc, beyond="none", seed=600):
    """The tire set's four-window alloy wheel: polished rolled lip, four wide spokes on the axes with flared fillets
    around four diagonal windows, eight lug nuts and a ringed centre cap."""
    s = pg.Surface(size, ref=64, rough=0.32, metal=0.50, cc=0.30)
    r, a = polar(s, cx, cy)
    rr = r / sc
    lip = band(rr, 26.0, 30.8, 0.3)
    t = np.clip((rr - 26.0) / 4.12, 0.0, 1.0)
    lip_h = 0.40 + 0.22 * np.sin(np.pi * np.clip(t * 0.85 + 0.1, 0.0, 1.0))
    groove = bump(rr, 25.4, 0.5)
    face = pg.smoothstep(25.2, 24.6, rr)
    win = np.zeros_like(r)
    for k in range(4):
        wa = math.pi / 4 + k * math.pi / 2
        qx, qy = 30.6 * sc * math.cos(wa), 30.6 * sc * math.sin(wa)
        d = np.hypot(s.xx - cx - qx, s.yy - cy - qy) / sc
        win = np.maximum(win, pg.smoothstep(13.67 + 0.25, 13.67 - 0.25, d))
    win *= pg.smoothstep(24.6, 24.0, rr)
    edge = np.clip(win * (1.0 - win) * 4.0, 0.0, 1.0)
    hub_ring = bump(rr, 7.5, 0.5)
    cap = pg.smoothstep(7.0, 6.4, rr)
    nuts, nut_h = hex_nuts(s, cx, cy, 11.5 * sc, 8, max(1.4 * sc, 0.55))
    h = face * (0.30 + 0.06 * pg.smoothstep(24.0, 9.0, rr)) * (1.0 - win) - 0.32 * win
    h += 0.12 * hub_ring + 0.05 * cap
    h = h * (1.0 - lip) + lip_h * lip - 0.12 * groove
    h = np.maximum(h, (0.36 + nut_h) * nuts + h * (1.0 - nuts))
    s.height = (h + grain(s, seed, 0.01, 20)).astype(np.float32)
    finish(s, lip, POLISHED)
    finish(s, win, VOID)
    finish(s, np.maximum(edge, np.maximum(hub_ring, nuts)), POLISHED)
    s.ao = np.clip(1.0 - 0.62 * win - 0.4 * groove - 0.2 * pg.box_blur(win, max(1, size // 96)) * (1.0 - win), 0.28, 1.0).astype(np.float32)
    outside(s, r, a, beyond, 30.12 * sc + 0.3, POLISHED, seed + 1)
    return s


# ---------------------------------------------------------------------------------------------------------------------
# The steel wheel sets: lip ring inner radius (measured on each stock wheel face) and finishes

STEEL = {
    "GREL": dict(lip_in=27.4, fins=dict(dish=PAINT, lip=PAINT, nut=BLACK_NUT, hub=PAINT)),
    "REL": dict(lip_in=26.6, fins=dict(dish=PAINT, lip=POLISHED, nut=CHROME_NUT, hub=PAINT)),
    "SILVL": dict(lip_in=27.0, fins=dict(dish=SILVER, lip=ALLOY, nut=CHROME_NUT, hub=SILVER)),
    "WHL": dict(lip_in=26.6, fins=dict(dish=PAINT, lip=POLISHED, nut=CHROME_NUT, hub=PAINT)),
    "YEL": dict(lip_in=26.2, fins=dict(dish=PAINT, lip=PAINT, nut=BLACK_NUT, hub=PAINT)),
}
# The rim barrel strip of each set's 16 sidewall: painted where the lip is painted, else satin bare metal.
STRIP_FINISH = {"BARREL": BARREL, "PAINT": PAINT}

# Stem names per set and size: (tread, wheel, sidewall) parts of each model.
SETS = {
    #       16 stems                                   10 stems                                   08 stems
    "GRYL": (("16GRYL1", "16GRYL2", "16GRYL3"), ("10GRYL1", "10GRYL2", "10GRYL3"), ("8GRYL3", "8GRYL2", "8GRYL1")),
    "GREL": (("16GREL1", "16GREL2", "16GREL3"), ("10GREL1", "10GREL2", "10GREL3"), ("8GRNL3", "8GRNL2", "8GRNL1")),
    "REL": (("16REL1", "16REL2", "16REL3"), ("10REL1", "10REL2", "10REL3"), ("8REDL3", "8REDL2", "8REDL1")),
    "SILVL": (("16SILVL1", "16SILVL2", "16SILVL3"), ("10SILVL1", "10SILVL2", "10SILVL3"), ("8SILL3", "8SILL2", "8SILL1")),
    "WHL": (("16WHL1", "16WHL2", "16WHL3"), ("10WHTL1", "10WHTL2", "10WHTL3"), ("8WHTL3", "8WHTL2", "8WHTL1")),
    "YEL": (("16YEL1", "16YEL2", "16YEL3"), ("10YEL1", "10YEL2", "10YEL3"), ("8YEL3", "8YEL2", "8YEL1")),
}
SET_NAMES = {
    "GRYL": "bfc set, turbine alloy wheel",
    "GREL": "grn set, green steel wheel",
    "REL": "red set, red steel wheel with polished lip",
    "SILVL": "sil set, silver steel wheel",
    "WHL": "wht set, black steel wheel with polished lip",
    "YEL": "yel set, orange steel wheel with yellow lip",
}
SIDEWALL_STRIP = {"GRYL": "BARREL", "GREL": "PAINT", "REL": "BARREL", "SILVL": "BARREL", "WHL": "BARREL", "YEL": "PAINT"}
# Sets whose wheel maps would come out identical share one file: the wht wheel differs from the red one only in
# its paint colour, which is the stock art's.
WHEEL_MAPS = {"GRYL": "GRYL", "GREL": "GREL", "REL": "REL", "SILVL": "SILVL", "WHL": "REL", "YEL": "YEL"}


def save(s, stem, strength, wrap=False):
    pg.save_rgba(os.path.join(MAPS, f"{stem}_N.png"), pg.height_to_normal(s.height, strength, wrap))
    save_orm(s, stem)


def save_wheel(s, stem, strength):
    """A wheel face: its relief softened by a map pixel, and its roughness raised where the relief is steep (bevels,
    vent and window edges), so small glossy edges do not break up into sparkling dots when the wheel is far away."""
    s.height = pg.box_blur(s.height, 1)
    gy, gx = np.gradient(s.height)
    slope = np.hypot(gx, gy) * strength
    s.rough = np.maximum(s.rough, np.minimum(s.rough + 2.0 * slope, 0.62)).astype(np.float32)
    save(s, stem, strength)


def save_orm(s, stem):
    pg.save_rgba(os.path.join(MAPS, f"{stem}_ORM.png"), pg.pack_orm(np.clip(s.ao, 0, 1), np.clip(s.rough, 0.04, 1), np.clip(s.metal, 0, 1), np.clip(s.cc, 0, 1)))


def generate():
    os.makedirs(MAPS, exist_ok=True)
    for f in os.listdir(MAPS):
        if f.lower().endswith(".png"):
            os.remove(os.path.join(MAPS, f))

    save(tread(256), "TREAD", 4.0)

    sw, strip = sidewall16(256)
    pg.save_rgba(os.path.join(MAPS, "SIDEWALL16_N.png"), pg.height_to_normal(sw.height, 3.2, False))
    base = (sw.rough.copy(), sw.metal.copy(), sw.cc.copy())
    for kind in sorted(set(SIDEWALL_STRIP.values())):
        sw.rough, sw.metal, sw.cc = (c.copy() for c in base)
        finish(sw, strip, STRIP_FINISH[kind])
        save_orm(sw, f"SIDEWALL16_{kind}")

    save(sidewall_centred(256), "SIDEWALL", 3.2)

    c = 31.12
    save_wheel(turbine_wheel(256, c, c, 1.0, 23.6, 30.12), "WHEEL16_GRYL", 2.6)
    save_wheel(turbine_wheel(128, c, c, 0.79, 18.6, 23.8, "flat"), "WHEEL10_GRYL", 2.4)
    save_wheel(turbine_wheel(128, c, c, 9.0 / 23.6, 9.0, 13.0, "sidewall"), "WHEEL8_GRYL", 2.4)
    for name, p in STEEL.items():
        if WHEEL_MAPS[name] != name:
            continue
        save_wheel(steel_wheel(256, c, c, 1.0, p["lip_in"], 30.12, p["fins"]), f"WHEEL16_{name}", 2.6)
        save_wheel(steel_wheel(128, c, c, 0.79, p["lip_in"] * 0.79, 23.8, p["fins"], "flat"), f"WHEEL10_{name}", 2.4)
        save_wheel(steel_wheel(128, c, c, 9.0 / p["lip_in"], 9.0, 13.0, p["fins"], "sidewall"), f"WHEEL8_{name}", 2.4)
    save_wheel(window_wheel(256, c, c, 1.0), "WHEEL16_TRE", 2.6)
    save_wheel(window_wheel(128, c, c, 0.365, "sidewall"), "WHEEL8_TRE", 2.4)


# ---------------------------------------------------------------------------------------------------------------------
# Manifest

TREAD_LAYER = dict(preset="rubber", roughness=0.88, metallic=0.0, clearcoat=0.0, normalStrength=1.3, aoStrength=0.9, wetRoughness=0.42, wetDarken=0.18)
SIDEWALL_LAYER = dict(preset="rubber", roughness=0.87, metallic=0.0, clearcoat=0.0, normalStrength=1.15, aoStrength=0.8, wetRoughness=0.46, wetDarken=0.16)
TURBINE_LAYER = dict(preset="brushed-metal", roughness=0.36, metallic=0.38, clearcoat=0.3, clearcoatRoughness=0.12, normalStrength=1.2, aoStrength=0.88, wetRoughness=0.5, wetDarken=0.05)
STEEL_LAYER = dict(preset="painted-metal", roughness=0.3, metallic=0.1, clearcoat=0.62, clearcoatRoughness=0.08, normalStrength=1.2, aoStrength=0.88, wetRoughness=0.45, wetDarken=0.06)
WINDOW_LAYER = dict(preset="brushed-metal", roughness=0.32, metallic=0.5, clearcoat=0.3, clearcoatRoughness=0.1, normalStrength=1.2, aoStrength=0.88, wetRoughness=0.5, wetDarken=0.05)


def rule(name, stem, layer, normal, orm):
    lay = dict(layer)
    lay.update(autoSynthesize=False, normalMap=f"maps/{normal}_N.png", ormMap=f"maps/{orm}_ORM.png")
    return {"name": name, "target": {"scope": "truck-tire", "texture": stem}, "layer": lay}


def rules():
    out = []
    for key, (s16, s10, s08) in SETS.items():
        label = SET_NAMES[key]
        wheel_layer = TURBINE_LAYER if key == "GRYL" else STEEL_LAYER
        out.append(rule(f"{label}: chevron tread", s16[0], TREAD_LAYER, "TREAD", "TREAD"))
        wm = WHEEL_MAPS[key]
        out.append(rule(f"{label}: wheel face", s16[1], wheel_layer, f"WHEEL16_{wm}", f"WHEEL16_{wm}"))
        out.append(rule(f"{label}: sidewall and rim barrel", s16[2], SIDEWALL_LAYER, "SIDEWALL16", f"SIDEWALL16_{SIDEWALL_STRIP[key]}"))
        out.append(rule(f"{label}: chevron tread (10 level of detail)", s10[0], TREAD_LAYER, "TREAD", "TREAD"))
        out.append(rule(f"{label}: wheel face (10 level of detail)", s10[1], wheel_layer, f"WHEEL10_{wm}", f"WHEEL10_{wm}"))
        out.append(rule(f"{label}: sidewall (10 level of detail)", s10[2], SIDEWALL_LAYER, "SIDEWALL", "SIDEWALL"))
        out.append(rule(f"{label}: chevron tread (08 level of detail)", s08[0], TREAD_LAYER, "TREAD", "TREAD"))
        out.append(rule(f"{label}: wheel in sidewall (08 level of detail)", s08[1], wheel_layer, f"WHEEL8_{wm}", f"WHEEL8_{wm}"))
        out.append(rule(f"{label}: inner sidewall (08 level of detail)", s08[2], SIDEWALL_LAYER, "SIDEWALL", "SIDEWALL"))
    # The tire set (TIRE16L/R and its levels of detail): left and right share their art, and its parts are numbered
    # 1 tread, 2 wheel, 3 sidewall at 16; 1 wheel, 2 sidewall, 3 tread at 10; 1 sidewall, 2 tread, 3 wheel at 08.
    label = "tire set, four-window alloy wheel"
    for side in ("TREL", "TRER"):
        out.append(rule(f"{label}: chevron tread", f"16{side}1", TREAD_LAYER, "TREAD", "TREAD"))
        out.append(rule(f"{label}: wheel face", f"16{side}2", WINDOW_LAYER, "WHEEL16_TRE", "WHEEL16_TRE"))
        out.append(rule(f"{label}: sidewall and rim barrel", f"16{side}3", SIDEWALL_LAYER, "SIDEWALL", "SIDEWALL"))
        out.append(rule(f"{label}: wheel face (10 level of detail)", f"10{side}1", WINDOW_LAYER, "WHEEL16_TRE", "WHEEL16_TRE"))
        out.append(rule(f"{label}: sidewall (10 level of detail)", f"10{side}2", SIDEWALL_LAYER, "SIDEWALL", "SIDEWALL"))
        out.append(rule(f"{label}: chevron tread (10 level of detail)", f"10{side}3", TREAD_LAYER, "TREAD", "TREAD"))
        out.append(rule(f"{label}: inner sidewall (08 level of detail)", f"8{side}1", SIDEWALL_LAYER, "SIDEWALL", "SIDEWALL"))
        out.append(rule(f"{label}: chevron tread (08 level of detail)", f"8{side}2", TREAD_LAYER, "TREAD", "TREAD"))
        out.append(rule(f"{label}: wheel in sidewall (08 level of detail)", f"8{side}3", WINDOW_LAYER, "WHEEL8_TRE", "WHEEL8_TRE"))
    return out


def write_manifest():
    manifest = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Stock Tires Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": (
            "Original clean-room PBR maps for every stock tire texture, serving all stock trucks: staggered chevron "
            "rubber treads that repeat seamlessly around the tire, moulded sidewalls with bead rings and shoulder "
            "grip ribs, satin metal or painted rim barrels, and the six stock wheels (turbine alloy, pressed steel "
            "with painted or polished lips, four-window alloy) with their lug nuts, vents and windows. Covers the "
            "lower levels of detail too. Built from math alone; contains no game data."
        ),
        "priority": 15,
        "rules": rules(),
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
