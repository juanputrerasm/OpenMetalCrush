#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Monster Patrol truck body (TRUCK\\MONSTER.TRK, sheets MONSTER1 and MONSTER2).

Every map is built from coordinates, procedural shapes and seeded noise: this script reads no game file and no
image. Regions were measured by eye on the stock 256x256 sheets and are written below in their pixels (origin top
left); the maps are 512x512.

    python3 assets/materials/monster-pbr/generate.py

Sheet layout (as the model wraps it):
- MONSTER1: rack side rail (top strip), blue light bar lens, windshield and rear window, left cab side and front
  fender (front at the left), right cab side and front fender (front at the right), green front bumper, the two
  rear wing end plates.
- MONSTER2: tailgate with its lamps (turned on the sheet), both bed sides (turned, the wells opening to the left),
  green rack lattice, the panel stretched over hood and bed floor, silver painted grille with four lamps,
  aluminium rear wing, red light bar lens.
Lettering, sponsor marks, stars and the two cartoon figures stay flat so the stock art reads as printed. The figures,
stripes and the name are airbrushed under the clear (flat paint); the green stars, the "911" lettering, the sponsor
marks and the wing's decals are cut vinyl on top (flat vinyl regions, a touch less glossy). The rear wing and its end
plates are bare aluminium; the grille and trim are silver paint; only the shocks are chrome.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import pbrgen as pg  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
MAPS = os.path.join(HERE, "maps")
SIZE = 512

# Paint: solid gloss black, with the roof, pillars and trim in solid green, under a deep clear coat.
PAINT = dict(rough=0.18, metal=0.03, cc=0.95)
# Bare aluminium sheet (the rear wing and its end plates).
ALUMINIUM = dict(rough=0.32, metal=0.88, cc=0.10)

# Lamp colours (linear-ish sRGB, before the engine's night scale).
HEAD = (1.0, 0.93, 0.78)
TAIL = (0.95, 0.10, 0.05)
AMBER = (1.0, 0.55, 0.10)
REVERSE = (0.55, 0.52, 0.48)


# ---------------------------------------------------------------------------------------------------------------------
# Body helpers (shared design across the stock truck packs; each pack keeps its own copy)


class Body:
    """A body sheet: a pbrgen Surface plus a separate paint relief layer and a flat (decal) mask."""

    def __init__(self, seed, paint=PAINT):
        self.paint = paint
        self.s = pg.Surface(SIZE, ref=256, rough=paint["rough"], metal=paint["metal"], cc=paint["cc"], ao=0.97)
        s = self.s
        # Solid paint under the clear has no metallic variation, only a faint roughness drift (+-0.02); paint
        # that may be metallic gets a gentle flake (paint["flake"], +-0.03).
        drift = s.noise(48, octaves=2, seed=seed)
        s.rough += (drift - 0.5) * 0.04
        s.metal += (drift - 0.5) * 2.0 * paint.get("flake", 0.0)
        # No height noise on the paint: hood and roof stretch a few texels over a whole panel, where any noise
        # would swell into waves.
        self.relief = np.zeros_like(s.height)
        self.flat = np.zeros_like(s.height)

    # -- masks
    def rect(self, x0, y0, x1, y1, f=0.6):
        return self.s.rect(x0, y0, x1, y1, f)

    def poly(self, pts, blur=1):
        return pg.box_blur(self.s.poly(pts), blur)

    def seg(self, x0, y0, x1, y1):
        """Distance (stock pixels) from every pixel to a segment."""
        xx, yy = self.s.xx, self.s.yy
        dx, dy = x1 - x0, y1 - y0
        t = np.clip(((xx - x0) * dx + (yy - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0.0, 1.0)
        return np.hypot(xx - (x0 + t * dx), yy - (y0 + t * dy))

    def superarch(self, cx, top, bottom, rx, p=2.4):
        """Normalized radius of a wheel arch (half superellipse standing on y = bottom): < 1 inside."""
        dx = np.abs(self.s.xx - cx) / rx
        dy = np.clip((bottom - self.s.yy) / (bottom - top), 0.0, None)
        r = (dx ** p + dy ** p) ** (1.0 / p)
        return np.where(self.s.yy <= bottom + 0.5, r, 9.0)

    # -- paint relief (tapered to zero over decals at the end)
    def seam(self, x0, y0, x1, y1, depth=0.30, width=0.8):
        g = pg.seam(self.seg(x0, y0, x1, y1), width)
        self.relief -= g * depth
        self.s.occlude(g, 0.30)

    def ridge(self, x0, y0, x1, y1, amp=0.18, width=1.4):
        self.relief += np.exp(-(self.seg(x0, y0, x1, y1) / width) ** 2) * amp

    def decal(self, mask):
        self.flat = np.maximum(self.flat, np.clip(mask, 0, 1))

    def settle_relief(self):
        keep = 1.0 - pg.box_blur(self.flat, 3)
        self.s.height += self.relief * keep
        self.relief[:] = 0.0

    # -- parts
    def window(self, outer, inner):
        mg = self.poly(inner)
        mb = np.clip(self.poly(outer) - mg, 0.0, 1.0)
        self.s.paint(mb, rough=0.84, metal=0.0, cc=0.04, ao=0.62, height=0.10)
        self.s.paint(mg, rough=0.06, metal=0.04, cc=0.98, ao=0.97, height=-0.10)

    def glass(self, mask):
        self.s.paint(mask, rough=0.06, metal=0.04, cc=0.98, ao=0.97, height=-0.06)

    def trim(self, mask, rough=0.55, height=None, ao=0.8):
        """Black textured plastic trim (mirrors, cowl, bumper inserts)."""
        self.s.paint(mask, rough=rough, metal=0.0, cc=0.08, ao=ao, height=height)

    def chrome(self, mask, height=None, rough=0.12):
        """Real chrome: only the shocks, polished stacks and parts the truck's facts call chrome."""
        self.s.paint(mask, rough=rough, metal=0.96, cc=0.05, ao=0.95, height=height)

    def silver(self, mask, height=None, rough=0.31, ao=0.95):
        """Silver paint on fiberglass or steel (bumpers, grilles, trim): bright, but not a mirror."""
        self.s.paint(mask, rough=rough, metal=0.50, cc=0.85, ao=ao, height=height)

    def sticker(self, mask):
        """Vinyl decals on top of the clear (cut lettering, sponsor stickers): flat and a touch less glossy."""
        self.decal(mask)
        self.s.paint(mask, rough=0.31, metal=0.0, cc=0.50)

    def cavity(self, mask, depth=-0.35, ao=0.38):
        self.s.paint(mask, rough=0.88, metal=0.02, cc=0.0, ao=ao, height=depth)

    def wheel_well(self, cx, top, bottom, rx, p=2.4, shocks=(), shock_top=0, chrome_y=(), truss=None, clip=None):
        """A dark recessed wheel well with a raised fender lip, a painted tube crossmember and polished shocks.
        `shocks` are (centre x, half width, bottom y) and `chrome_y` the y each shock's chrome shaft starts at;
        `clip` (x0, x1) cuts a well that runs off its band's end."""
        r = self.superarch(cx, top, bottom, rx, p)
        if clip is not None:
            r = np.where((self.s.xx >= clip[0]) & (self.s.xx <= clip[1]), r, 9.0)
        inside = pg.smoothstep(1.0, 0.96, r)
        lip = np.exp(-((r - 1.05) / 0.035) ** 2) * (self.s.yy <= bottom)
        self.s.height += lip * 0.22
        self.s.occlude(np.exp(-((r - 1.0) / 0.03) ** 2), 0.25)
        self.cavity(inside, depth=-0.42, ao=0.34)
        if truss is not None:
            x0, y0, x1, y1 = truss
            tubes = np.zeros_like(r)
            for yy in (y0 + 1.5, y1 - 1.5):
                tubes = np.maximum(tubes, pg.cylinder((self.s.yy - yy) / 1.6) * self.rect(x0, y0, x1, y1, 0.5))
            n = max(2, int(round((x1 - x0) / 14.0)))
            step = (x1 - x0) / n
            for i in range(n):
                a, b = x0 + i * step, x0 + (i + 1) * step
                for (p0, p1) in (((a, y0 + 1.5), (b, y1 - 1.5)), ((a, y1 - 1.5), (b, y0 + 1.5))):
                    d = self.seg(p0[0], p0[1], p1[0], p1[1])
                    tubes = np.maximum(tubes, pg.cylinder(d / 1.2))
            m = tubes * inside
            self.s.paint(np.clip(m * 3.0, 0, 1), rough=0.36, metal=0.05, cc=0.60, ao=0.55)
            self.s.height += m * 0.25
        for (sx, hw, sy1), cy in zip(shocks, chrome_y):
            u = (self.s.xx - sx) / hw
            body = self.rect(sx - hw, shock_top, sx + hw, sy1, 0.5) * inside
            cyl = pg.cylinder(u)
            is_chrome = pg.smoothstep(cy - 1.0, cy + 1.0, self.s.yy)
            collar = np.exp(-((self.s.yy - cy) / 1.2) ** 2) * 0.2
            self.s.paint(body, height=cyl * 0.55 + collar - 0.1, ao=0.80 + 0.18 * cyl)
            self.s.paint(body * (1 - is_chrome), rough=0.16, metal=0.94, cc=0.05)
            self.s.paint(body * is_chrome, rough=0.12, metal=0.96, cc=0.0)

    def lamp(self, mask, color, rough=0.07, flutes=None, glow=1.0, height=0.14):
        """A lamp lens: smooth clear or tinted plastic, a slight dome, optional optic flutes, night-only glow."""
        h = height + (flutes if flutes is not None else 0.0)
        self.s.paint(mask, rough=rough, metal=0.05, cc=1.0, ao=0.96, height=h)
        if color is not None:
            self.s.paint(mask, emissive=np.asarray(color, np.float32) * glow)

    def headlamp(self, mask, inner, color=HEAD, glow=1.0):
        """Clear headlamp lens over a chrome reflector bowl; `inner` is the lit reflector area."""
        self.s.paint(mask, rough=0.06, metal=0.55, cc=1.0, ao=0.95, height=0.12)
        self.s.paint(inner, emissive=np.asarray(color, np.float32) * glow)

    def mesh(self, mask, pitch=3.0, wire=0.38, silver=False):
        """A mesh grille: black plastic or silver painted wires over a deep dark cavity."""
        w = pg.mesh_grille(self.s.xx, self.s.yy, pitch, wire)
        self.s.paint(mask, height=-0.32 + 0.4 * w, ao=0.32 + 0.5 * w,
                     rough=(0.86 - 0.3 * w) if not silver else (0.88 - 0.57 * w),
                     metal=(0.0 if not silver else 0.50 * w), cc=(0.05 if not silver else 0.85) * w)

    def vinyl(self, mask, seed):
        """Grained vinyl bed cover."""
        grain = self.s.noise(96, octaves=2, seed=seed)
        self.s.paint(mask, rough=0.80 + (grain - 0.5) * 0.08, metal=0.0, cc=0.05, ao=0.9 - 0.08 * (1 - grain),
                     height=(grain - 0.5) * 0.10)

    def steel(self, mask, seed, rough=0.36, metal=0.05, cc=0.60):
        """Painted steel (tube chassis, roll bars, frame rails, brackets), satin with a little grime."""
        g = self.s.noise(24, octaves=2, seed=seed)
        self.s.paint(mask, rough=rough + (g - 0.5) * 0.08, metal=metal, cc=cc, ao=0.82)

    def tubes(self, mask, segments, seed):
        """Round painted steel tubes along (x0, y0, x1, y1, radius) segments, clipped to `mask`."""
        t = np.zeros_like(self.s.height)
        for (x0, y0, x1, y1, r) in segments:
            t = np.maximum(t, pg.cylinder(self.seg(x0, y0, x1, y1) / r))
        m = np.clip(t * 2.5, 0, 1) * mask
        self.steel(m, seed)
        self.s.paint(m, height=t * 0.22, ao=0.6 + 0.3 * t)
        return m

    def save(self, stem, strength=2.6):
        self.settle_relief()
        return self.s.save(MAPS, stem, strength=strength)


GREEN_TUBE = dict(rough=0.36, metal=0.05, cc=0.60)
BLUE = (0.15, 0.32, 1.0)


def green_tubes(b, mask, segments, seed):
    """Tubes painted in the body's green (frame, rack, shock towers)."""
    m = b.tubes(mask, segments, seed)
    b.s.paint(m, **GREEN_TUBE)
    return m


def side_well(b, base, cy, depth, ry, shocks, cap_x, p=2.4):
    """A wheel well turned on the sheet: it stands on the line x = base and opens toward +x. Its shocks lie along x
    from the base to `cap_x`, each (centre y, half width), polished bodies under green spring caps."""
    s = b.s
    dy = np.abs(s.yy - cy) / ry
    dx = np.clip((s.xx - base) / depth, 0.0, None)
    r = np.where(s.xx >= base - 0.5, (dx ** p + dy ** p) ** (1.0 / p), 9.0)
    inside = pg.smoothstep(1.0, 0.96, r)
    s.height += np.exp(-((r - 1.05) / 0.035) ** 2) * (s.xx >= base) * 0.22
    s.occlude(np.exp(-((r - 1.0) / 0.03) ** 2), 0.25)
    b.cavity(inside, depth=-0.42, ao=0.34)
    for sy, hw in shocks:
        body = b.rect(base, sy - hw, cap_x, sy + hw, 0.5) * inside
        cyl = pg.cylinder((s.yy - sy) / hw)
        s.paint(body, height=cyl * 0.55 - 0.1, ao=0.80 + 0.18 * cyl, rough=0.16, metal=0.94, cc=0.05)
        cap = b.rect(cap_x - 3, sy - hw - 0.8, cap_x + 2, sy + hw + 0.8, 0.5) * inside
        s.paint(cap, height=cyl * 0.6 - 0.05, ao=0.9, **GREEN_TUBE)
    return inside


# ---------------------------------------------------------------------------------------------------------------------
# MONSTER1


def monster1():
    b = Body(seed=3101)
    s = b.s

    # Decals: side lettering and stars, the bumper's small lettering, the wing panels' marks stay flat.
    b.decal(b.rect(72, 84, 197, 139, 1.5))
    b.decal(b.rect(0, 192, 131, 241, 1.5))
    b.decal(b.rect(199, 98, 213, 138, 1.0))
    b.decal(b.rect(218, 155, 246, 186, 1.0))
    b.decal(b.rect(222, 206, 250, 232, 1.0))
    # Cut vinyl: the two green stars by the side lettering, the bumper's small lettering, the end plates' decals.
    b.sticker(pg.ellipse(s.xx, s.yy, 83, 89, 11, 7, 0.3))
    b.sticker(pg.ellipse(s.xx, s.yy, 113, 198, 11, 7, 0.3))
    b.sticker(b.rect(200, 104, 212, 136, 0.5))
    b.sticker(b.rect(224, 160, 238, 179, 0.5))
    b.sticker(b.rect(210, 212, 232, 224, 0.5))

    # Left cab side (front at x = 0): door gaps.
    b.seam(104, 44, 104, 134)
    b.seam(193, 44, 193, 134)
    # Right cab side (front at the right): door gaps.
    b.seam(4, 150, 4, 236)
    b.seam(99, 150, 99, 200)
    # The rocker step's upper edge on both sides, the bumper's rolled face.
    b.seam(95, 134.5, 196, 134.5, depth=0.2)
    b.seam(0, 236.5, 100, 236.5, depth=0.2)
    bump = b.rect(196, 42, 214, 196, 0.5)
    b.relief += bump * pg.cylinder((s.xx - 205) / 10.0) * 0.30
    b.settle_relief()

    # Rack side rail: two green tubes and a triangle truss over a dark green panel.
    green_tubes(b, b.rect(0, 0, 200, 40, 0.5), [(0, 6.5, 200, 6.5, 2.6), (0, 11.5, 200, 11.5, 1.6),
                                                (40, 13, 88, 37, 1.4), (88, 37, 140, 13, 1.4), (50, 20, 135, 20, 1.0),
                                                (88, 13, 88, 37, 1.0)], seed=3111)

    # Blue light bar lens: four lamp units behind a fluted lens.
    lb = b.rect(200, 0, 214, 44, 0.5)
    units = np.zeros_like(s.height)
    for cy in (5, 15, 25, 35):
        units = np.maximum(units, pg.ellipse(s.xx, s.yy, 207, cy, 5, 4.5, 0.4))
    b.lamp(lb, None, flutes=(np.sin(s.yy * 2.0) * 0.5 + 0.5) * 0.05)
    s.paint(lb, emissive=np.asarray(BLUE, np.float32)[None, None, :] * (0.45 + 0.55 * units)[..., None])

    # Windshield and rear window in their gaskets.
    b.window([(214, 1), (230, 1), (253, 16), (255, 75), (214, 75)], [(217, 4), (229, 4), (250, 18), (252, 72), (217, 72)])
    b.window([(219, 78), (233, 78), (251, 92), (254, 146), (219, 146)],
             [(222, 81), (232, 81), (248, 95), (251, 146), (222, 146)])

    # Side windows.
    b.window([(109, 82), (139, 47), (180, 47), (185, 53), (185, 83), (109, 83)],
             [(113, 79), (141, 50), (178, 50), (182, 55), (182, 80), (113, 80)])
    b.window([(10, 149), (56, 149), (88, 179), (88, 190), (10, 190)], [(13, 152), (54, 152), (85, 181), (85, 187), (13, 187)])

    # Wheel wells: polished shocks under green spring caps, green tube towers.
    for cx, top, bottom, rx, xs, caps, tower in (
        (66, 96, 147, 52, (37.5, 47.5, 57.5, 66.5), (113, 104, 104, 113), (26, 117, 95, 133)),
        (140, 202, 257, 52, (128, 138, 147, 156.5), (219, 211, 211, 219), (106, 222, 168, 237)),
    ):
        b.wheel_well(cx, top, bottom, rx, shocks=[(x, 3.2, bottom) for x in xs], shock_top=min(caps),
                     chrome_y=[bottom + 9] * 4)
        inside = pg.smoothstep(1.0, 0.96, b.superarch(cx, top, bottom, rx))
        x0, y0, x1, y1 = tower
        green_tubes(b, inside, [(x0, y0, x1, y0, 1.3), (x0, y1, x1, y1, 1.3), (x0, y0, x0, y1, 1.2),
                                (x1, y0, x1, y1, 1.2)], seed=3112)
        for x, cy in zip(xs, caps):
            cap = pg.ellipse(s.xx, s.yy, x, cy + 2, 3.8, 3.0, 0.3) * inside
            s.paint(cap, height=0.4, ao=0.9, **GREEN_TUBE)

    # Rocker steps under the cab doors: satin black textured plastic.
    b.trim(b.rect(95, 135, 196, 146, 0.5), rough=0.62, height=-0.04)
    b.trim(b.rect(0, 237, 100, 256, 0.5), rough=0.62, height=-0.04)

    # Rear wing end plates: bare aluminium sheet with a beaded edge (their vinyl decals painted back on top), painted
    # steel around them and silver painted posts below.
    panels = np.clip(b.poly([(220, 158), (232, 148), (258, 182), (240, 197)])
                     + b.poly([(197, 224), (216, 203), (256, 226), (238, 244)]), 0, 1)
    b.steel(b.rect(197, 146, 256, 240, 0.5) * (1 - panels), seed=3113)
    s.paint(panels, ao=0.95, height=0.08, **ALUMINIUM)
    s.paint(b.rect(224, 160, 238, 179, 0.5) + b.rect(210, 212, 232, 224, 0.5), rough=0.31, metal=0.0, cc=0.50)
    b.silver(b.rect(197, 242, 200, 256, 0.4) + b.rect(225, 242, 228, 256, 0.4), height=0.2, rough=0.28)

    return b.save("MONSTER1")


# ---------------------------------------------------------------------------------------------------------------------
# MONSTER2


def monster2():
    b = Body(seed=3201)
    s = b.s

    # Decals: tailgate lettering and sponsor marks, stripes, the bed sides' figures, stars and lettering, the roof
    # sign's lettering.
    b.decal(b.rect(12, 18, 76, 172, 1.5))
    b.decal(b.rect(86, 112, 146, 186, 1.5))
    b.decal(b.rect(112, 6, 145, 36, 1.5))
    b.decal(b.rect(132, 8, 145, 145, 1.0))
    b.decal(b.rect(150, 0, 206, 75, 1.5))
    b.decal(b.rect(170, 148, 206, 186, 1.5))
    b.decal(b.rect(124, 186, 200, 200, 1.0))
    b.decal(b.rect(238, 188, 254, 256, 1.0))
    # Cut vinyl: the tailgate's emblems, sponsor marks and "911" lettering, the bed sides' stars and "911" lettering.
    b.sticker(b.rect(4, 48, 18, 150, 0.5))
    b.sticker(b.rect(32, 20, 58, 178, 0.5))
    b.sticker(b.rect(64, 50, 76, 142, 0.5))
    b.sticker(b.rect(135.5, 14, 143, 141, 0.5))
    b.sticker(b.rect(196.5, 118, 204, 186, 0.5))
    b.sticker(pg.ellipse(s.xx, s.yy, 116, 22, 9, 10, 0.3))
    b.sticker(pg.ellipse(s.xx, s.yy, 180, 163, 9, 10, 0.3))

    # Tailgate (turned): top cap and bottom edge gaps along its length.
    b.seam(3, 1, 3, 189, depth=0.22)
    b.ridge(81, 1, 81, 189, amp=0.14, width=1.2)
    # Bed sides (turned): the rail caps along their outer edges.
    b.ridge(143, 1, 143, 184, amp=0.14, width=1.2)
    b.ridge(203, 1, 203, 184, amp=0.14, width=1.2)
    b.settle_relief()

    # Tail lamps at both ends of the tailgate: slatted red lenses in green bezels.
    for y0, y1 in ((2, 14), (176, 190)):
        lens = b.rect(42, y0 + 1, 77, y1 - 1, 0.5)
        b.lamp(lens, TAIL, flutes=(np.sin(s.xx * 2.2) * 0.5 + 0.5) * 0.06)

    # Bed sides' wheel wells (turned).
    in1 = side_well(b, 85, 74, 55, 56, [(59.5, 2.6), (68.5, 2.6), (77.5, 2.6), (87.5, 2.6)], cap_x=121)
    in2 = side_well(b, 147, 109, 52, 56, [(95.5, 2.6), (104.5, 2.6), (113.5, 2.6), (122.5, 2.6)], cap_x=191)
    green_tubes(b, in1, [(100, 22, 100, 125, 1.2), (100, 50, 117, 50, 1.0), (100, 96, 117, 96, 1.0)], seed=3211)
    green_tubes(b, in2, [(164.5, 60, 164.5, 172, 1.2), (164.5, 86, 182, 86, 1.0), (164.5, 132, 182, 132, 1.0)],
                seed=3212)

    # Silver painted trim piece, and the rear wing's two faces: bare aluminium, brushed along their length, under a
    # green painted edge, with vinyl sponsor decals on top.
    b.silver(b.rect(85, 185, 118, 198, 0.5), height=pg.cylinder((s.yy - 191.5) / 6.5) * 0.25)
    brush = s.noise(10, octaves=2, seed=3213, cells_y=80)
    for r in (b.rect(120, 190, 200, 245, 0.5), b.rect(200, 186, 256, 256, 0.5)):
        s.paint(r, rough=ALUMINIUM["rough"] + (brush - 0.5) * 0.08, metal=ALUMINIUM["metal"], cc=ALUMINIUM["cc"],
                ao=0.95, height=0.04)
    s.paint(b.rect(122, 190, 197, 200, 0.5) + b.rect(238, 190, 254, 255, 0.5), rough=0.31, metal=0.0, cc=0.50)

    # Red light bar lens.
    b.lamp(b.rect(120, 245, 175, 256, 0.5), TAIL, flutes=(np.sin(s.xx * 1.6) * 0.5 + 0.5) * 0.05)

    # Green rack lattice over a dark panel.
    rack = b.rect(205, 0, 256, 95, 0.5)
    b.cavity(rack, depth=-0.22, ao=0.45)
    green_tubes(b, rack, [(208, 2, 254, 2, 1.4), (208, 46, 254, 46, 1.4), (208, 92, 254, 92, 1.4),
                          (209, 2, 209, 92, 1.4), (253, 2, 253, 92, 1.4), (209, 2, 253, 46, 1.1),
                          (253, 2, 209, 46, 1.1), (209, 46, 253, 92, 1.1), (253, 46, 209, 92, 1.1)], seed=3214)

    # The dark panel at x 205..256, y 95..160 is stretched over the whole hood and bed floor: it stays plain smooth
    # paint. Beyond it, the green rails and a steel brace.
    s.paint(b.rect(205, 160, 256, 175, 0.5), **GREEN_TUBE)
    brace = b.rect(205, 175, 256, 186, 0.4)
    b.cavity(brace, depth=-0.15, ao=0.5)
    b.tubes(brace, [(206, 176, 254, 185, 1.0), (206, 185, 254, 176, 1.0)], seed=3216)

    # Silver painted grille: four lamps, two dark openings with silver bars, amber side markers.
    gr = b.rect(0, 198, 120, 250, 0.5)
    b.silver(gr, height=0.10)
    for y0, y1, amber in ((202, 217, False), (228, 242, True)):
        lens = b.rect(10, y0, 55, y1, 0.5)
        bowl = pg.ellipse(s.xx, s.yy, 32, (y0 + y1) / 2, 20, 6, 0.4)
        if amber:
            b.lamp(lens, AMBER, glow=0.55, flutes=(np.sin(s.xx * 1.8) * 0.5 + 0.5) * 0.04)
        else:
            b.headlamp(lens, lens * (0.55 + 0.45 * bowl))
        b.lamp(b.rect(0.5, y0, 8, y1, 0.5), AMBER, glow=0.6, height=0.12)
        hole = b.rect(60, y0 + 1, 118, y1 + 2, 0.5)
        b.mesh(hole, pitch=4.0, wire=0.2)
        bars = sum(pg.cylinder((s.xx - x) / 1.4) for x in (75, 90, 103))
        b.silver(np.clip(bars, 0, 1) * hole, height=0.25 * np.clip(bars, 0, 1), rough=0.28)
    b.silver(b.rect(60, 236, 118, 238.5, 0.4), height=0.25, rough=0.28)

    return b.save("MONSTER2")


def main():
    os.makedirs(MAPS, exist_ok=True)
    written = monster1() + monster2()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in os.listdir(MAPS))
    print(f"wrote {len(written)} maps ({total / 1048576:.2f} MiB) in {MAPS}")


if __name__ == "__main__":
    main()


