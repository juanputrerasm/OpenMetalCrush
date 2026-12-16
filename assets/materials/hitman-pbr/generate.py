#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Hitman truck body (TRUCK\\HITMAN.TRK, sheets BRETHAR1 and BRETHAR2).

Every map is built from coordinates, procedural shapes and seeded noise: this script reads no game file and no
image. Regions were measured by eye on the stock 256x256 sheets and are written below in their pixels (origin top
left); the maps are 512x512.

    python3 assets/materials/hitman-pbr/generate.py

Sheet layout (as the model wraps it):
- BRETHAR1: right cab side and front fender (top band, front at the right), right bed side (middle band, rear at
  the left), left bed side (bottom band, rear at the right), roof strip (right column), bed cover, headlamp.
- BRETHAR2: left cab side and front fender (top band, front at the left), rear cab window, tailgate with lamps,
  front bumper, underbody frame rails, grille, tow bar, hood.
The flame graphics and the name are airbrushed under the clear: flat paint. The three small cut-vinyl marks (two on
the sides, one on the roof) are flat vinyl regions, a touch less glossy than the paint.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import pbrgen as pg  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
MAPS = os.path.join(HERE, "maps")
SIZE = 512

# Paint: solid gloss purple under a deep clear coat. The game's Hitman was a concept that was never built, so there is
# no real truck to match: it follows the era's general recipe (solid paint, airbrushed graphics under the clear, vinyl
# marks on top, chrome only on the shocks).
PAINT = dict(rough=0.19, metal=0.03, cc=0.95)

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

    def wheel_well(self, cx, top, bottom, rx, p=2.4, shocks=(), shock_top=0, chrome_y=(), truss=None):
        """A dark recessed wheel well with a raised fender lip, a painted tube crossmember and polished shocks.
        `shocks` are (centre x, half width, bottom y) and `chrome_y` the y each shock's chrome shaft starts at."""
        r = self.superarch(cx, top, bottom, rx, p)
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


# ---------------------------------------------------------------------------------------------------------------------
# BRETHAR1


def brethar1():
    b = Body(seed=1101)
    s = b.s

    # Decals: lettering and flame graphics on the three side bands stay flat.
    b.decal(b.rect(0, 44, 216, 113, 1.5))
    b.decal(b.rect(0, 116, 211, 186, 1.5))
    b.decal(b.rect(0, 194, 212, 256, 1.5))
    # Cut-vinyl marks: one on the right bed side (middle band), one on the left bed side (bottom band).
    b.sticker(b.rect(9, 136, 56, 153, 0.5))
    b.sticker(b.rect(148, 202, 197, 219, 0.5))

    # Right cab side (front at x ~ 215): door gaps behind the window and ahead of the mirror.
    b.seam(12, 3, 12, 109)
    b.seam(99, 3, 99, 109)
    b.seam(12, 109, 99, 109, depth=0.18)
    # Right bed side (rear at x = 0): tail end and the cab gap.
    b.seam(4, 116, 4, 190, depth=0.2)
    b.seam(207, 116, 207, 190, depth=0.25)
    # Left bed side (cab at x = 0, rear at the right).
    b.seam(4, 195, 4, 255, depth=0.25)
    b.seam(209, 195, 209, 255, depth=0.2)
    b.settle_relief()

    # Right side window and its mirror.
    b.window([(15, 2), (64, 2), (72, 8), (83, 28), (83, 43), (15, 43)],
             [(18, 6), (62, 5), (69, 10), (79, 29), (79, 39), (18, 39)])
    mir = b.poly([(82, 30), (93, 27), (101, 33), (99, 43), (84, 43)])
    b.trim(mir, rough=0.45, height=0.18 + 0.1 * mir, ao=0.85)

    # Wheel wells with shocks and the tube crossmember inside.
    b.wheel_well(157, 70, 113, 58, shocks=[(143, 2.6, 104), (150.5, 2.8, 110), (159, 2.8, 110), (170.5, 2.6, 104)],
                 shock_top=77, chrome_y=[98, 100, 100, 98], truss=(112, 88, 205, 110))
    b.wheel_well(85, 145, 193, 66, shocks=[(75.5, 2.6, 180), (83, 2.8, 186), (91.5, 2.8, 186), (101.5, 2.6, 180)],
                 shock_top=152, chrome_y=[172, 175, 175, 172], truss=(35, 162, 140, 190))
    b.wheel_well(140, 213, 257, 60, shocks=[(110.5, 2.6, 245), (119, 2.9, 253), (129, 2.9, 253), (140, 2.6, 245)],
                 shock_top=218, chrome_y=[238, 243, 243, 238], truss=(92, 229, 178, 253))

    # Bed cover: grained vinyl with a raised hem around its edge.
    ton = b.rect(212, 128, 256, 192, 0.6)
    b.vinyl(ton, seed=1111)
    hem = ton * (1 - b.rect(215, 131, 253, 189, 0.8))
    s.paint(hem, height=0.16, ao=0.8)
    # Black filler block beside the bed cover.
    b.trim(b.rect(210, 112, 222, 128, 0.5), rough=0.6, height=-0.05)

    # Headlamp: clear lens over a chrome bowl, amber signal across its foot.
    lens = b.poly([(221, 206), (240, 205), (248, 209), (251, 219), (251, 246), (247, 250), (223, 250), (220, 246)])
    bowl = pg.ellipse(s.xx, s.yy, 236, 221, 12, 12, 0.3)
    b.headlamp(lens, lens * b.rect(220, 205, 252, 238, 0.6) * (0.55 + 0.45 * bowl))
    s.height += lens * bowl * 0.06
    sig = lens * b.rect(220, 239, 252, 250, 0.5)
    b.lamp(sig, AMBER, glow=0.7, flutes=np.sin(s.xx * 2.2) * 0.04, height=0.12)
    s.paint(lens * np.exp(-((s.yy - 238.5) / 0.7) ** 2), height=0.0, emissive=(0, 0, 0))

    return b.save("BRETHAR1")


# ---------------------------------------------------------------------------------------------------------------------
# BRETHAR2


def brethar2():
    b = Body(seed=1201)
    s = b.s

    # Decals: side lettering, roof lettering, tailgate lettering and the hood graphic stay flat.
    b.decal(b.rect(26, 44, 212, 113, 1.5))
    b.decal(b.rect(212, 0, 256, 90, 1.0))
    b.decal(b.rect(16, 120, 136, 157, 1.5))
    b.decal(b.rect(156, 121, 242, 254, 2.0))
    # Cut-vinyl mark along the roof strip.
    b.sticker(b.rect(221, 9, 243, 80, 0.5))

    # Left cab side (front at x = 0): door gaps ahead of the mirror and behind the window.
    b.seam(114, 3, 114, 109)
    b.seam(207, 3, 207, 109)
    b.seam(114, 109, 207, 109, depth=0.18)
    # Tailgate gaps, a rolled top cap and the bumper's upper edge and lower lip.
    b.seam(14, 114, 14, 159)
    b.seam(138, 114, 138, 159)
    b.seam(14, 118, 138, 118, depth=0.22)
    b.seam(0, 159, 150, 159, depth=0.25)
    b.seam(0, 163, 150, 163, depth=0.30)
    b.ridge(2, 187, 148, 187, amp=0.14, width=1.2)
    b.settle_relief()

    # Left side window and mirror.
    b.window([(135, 43), (148, 9), (156, 2), (200, 1), (205, 7), (205, 43)],
             [(140, 40), (151, 12), (158, 5), (198, 4), (201, 10), (201, 40)])
    mir = b.poly([(136, 30), (125, 27), (116, 33), (118, 43), (134, 43)])
    b.trim(mir, rough=0.45, height=0.18 + 0.1 * mir, ao=0.85)

    b.wheel_well(72, 70, 113, 62, shocks=[(46.5, 2.6, 104), (55.5, 2.8, 110), (66.5, 2.8, 110), (75.5, 2.6, 104)],
                 shock_top=77, chrome_y=[98, 100, 100, 98], truss=(25, 88, 120, 110))

    # Rear cab window with its gasket, and the third brake lamp above it.
    b.window([(217, 93), (256, 93), (256, 121), (217, 121)], [(223, 99), (256, 99), (256, 118), (222, 118)])
    b.lamp(b.rect(244, 94.5, 251, 97.5, 0.4), TAIL, glow=0.9, height=0.10)

    # Cowl: black plastic strip between hood and windshield.
    b.trim(b.rect(150, 112, 256, 120, 0.5), rough=0.6, height=-0.12, ao=0.7)

    # Tail lamps: fluted red lenses with a clear reverse lamp at the foot.
    for x0, x1 in ((2, 12), (139, 150)):
        red = b.rect(x0, 124, x1, 145, 0.5)
        rev = b.rect(x0, 145.5, x1, 151, 0.5)
        flutes = (np.sin(s.yy * 2.4) * 0.5 + 0.5) * 0.06
        b.lamp(red, TAIL, flutes=flutes, glow=1.0)
        b.lamp(rev, REVERSE, glow=0.6, height=0.12)

    # Front bumper slots (dark openings).
    for x0, x1 in ((8, 25), (40, 86), (98, 116)):
        b.cavity(b.poly([(x0 + 2, 173), (x1 - 2, 173), (x1, 177), (x1 - 2, 181), (x0 + 2, 181), (x0, 177)]),
                 depth=-0.32, ao=0.35)

    # Underbody frame: a top rail and a V-braced crossmember over a dark cavity.
    fr = b.rect(0, 192, 150, 224, 0.5)
    b.cavity(fr * b.rect(0, 202, 150, 224, 0.5), depth=-0.30, ao=0.42)
    b.tubes(fr, [(0, 197.5, 150, 197.5, 2.4), (0, 201.5, 150, 201.5, 0.8), (37, 203, 77, 222, 1.4),
                 (77, 222, 118, 203, 1.4), (63, 214, 78, 204, 1.0), (78, 204, 92, 214, 1.0), (78, 204, 78, 220, 1.0)],
            seed=1211)
    b.silver(b.rect(2, 190, 6, 197, 0.4) + b.rect(10, 190, 16, 197, 0.4), height=0.18)

    # Grille: black plastic mesh in a rounded opening, a flat badge plate in the middle.
    gr = b.poly([(10, 233), (85, 233), (89, 237), (89, 247), (85, 251), (10, 251), (6, 247), (6, 237)])
    badge = pg.ellipse(s.xx, s.yy, 48, 240.5, 7.5, 3.5, 0.2)
    b.mesh(gr * (1 - badge), pitch=2.6)
    b.silver(badge, height=0.05, rough=0.28)

    # Tow bar plate: painted steel box, dark recesses and a silver painted bar through the middle.
    box = b.rect(95, 227, 150, 256, 0.5)
    b.steel(box, seed=1212)
    s.paint(box, height=0.06)
    rec = b.poly([(101, 229), (120, 237), (120, 246), (101, 253)]) + b.poly([(145, 229), (126, 237), (126, 246), (145, 253)])
    b.cavity(np.clip(rec, 0, 1) * box, depth=-0.28, ao=0.4)
    bar = b.rect(102, 238.5, 142, 243.5, 0.5)
    b.silver(bar, height=pg.cylinder((s.yy - 241) / 2.5) * 0.35, rough=0.28)

    # Small black trim plates at the hood's foot.
    b.trim(b.rect(150, 244, 175, 256, 0.5), rough=0.6, height=-0.06)

    return b.save("BRETHAR2")


def main():
    os.makedirs(MAPS, exist_ok=True)
    written = brethar1() + brethar2()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in os.listdir(MAPS))
    print(f"wrote {len(written)} maps ({total / 1048576:.2f} MiB) in {MAPS}")


if __name__ == "__main__":
    main()
