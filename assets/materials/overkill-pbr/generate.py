#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Overkill truck body (TRUCK\\OVERKILL.TRK, sheets OVERKIL1 and OVERKIL2).

Every map is built from coordinates, procedural shapes and seeded noise: this script reads no game file and no
image. Regions were measured by eye on the stock 256x256 sheets and are written below in their pixels (origin top
left); the maps are 512x512.

    python3 assets/materials/overkill-pbr/generate.py

Sheet layout (as the model wraps it):
- OVERKIL1: left cab side with two doors and the front fender (top band, front at the left), right bed side
  (middle band, rear at the left), left bed side (bottom band, cab at the left), bed cover, roof panel, cowl vent.
- OVERKIL2: right cab side and front fender (top band, front at the right), underbody frame, tailgate with lamps,
  front bumper, windshield, grille, rear cab window with the brake lamp, headlamp, roll bar lattice.
Lettering, the checkered graphics and the two small cartoon figures stay flat so the stock art reads as printed on
the panels. On the real truck (a 1997 pickup) the lettering, the swoosh, the white rear fade and the checkered flag
were airbrushed under the clear (flat paint), the small decals were vinyl on top (the two small figures here are flat
vinyl regions) and nothing on the body was 3D: its headlamps were decals. So the body keeps only faint moulded door
and tailgate lines; the molding, the tailgate stampings and handle, the bumper slots and the cowl vent are flat, and
the headlamps and corner signals are flat vinyl that still glows at night. The grille keeps black matte gaps sunk
between silver painted bars. Only the shocks are chrome.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import pbrgen as pg  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
MAPS = os.path.join(HERE, "maps")
SIZE = 512

# Paint: deep gloss blue, possibly metallic, so a lightly metallic paint with a gentle flake, under a deep clear coat.
# The white rear fade is airbrushed under the same clear.
PAINT = dict(rough=0.20, metal=0.11, cc=0.95, flake=0.03)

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
# OVERKIL1


def overkil1():
    b = Body(seed=5101)
    s = b.s

    # Decals: side lettering, the checkered graphics, both cartoon figures and the bed cover script stay flat.
    b.decal(b.rect(126, 44, 256, 97, 1.5))
    b.decal(b.rect(0, 119, 203, 186, 1.5))
    b.decal(b.rect(0, 188, 202, 256, 1.5))
    b.decal(b.rect(208, 136, 252, 162, 1.0))
    # The two small decals on the bed sides: flat vinyl regions.
    b.sticker(b.rect(14, 119, 37, 149, 0.5))
    b.sticker(b.rect(170, 190, 195, 223, 0.5))

    # Left cab side (front at x = 0): faint moulded lines of the front door, B pillar, rear door and rocker. The dark
    # molding stripe under the lettering is paint.
    b.seam(112, 3, 112, 76, depth=0.15)
    b.seam(206, 3, 206, 108, depth=0.15)
    b.seam(251, 3, 251, 108, depth=0.15)
    b.seam(130, 108, 251, 108, depth=0.10)
    # Bed sides: their tail ends.
    b.seam(3, 119, 3, 184, depth=0.12)
    b.seam(3, 189, 3, 255, depth=0.12)
    b.settle_relief()

    # Front and rear door windows, and the mirror.
    b.window([(161, 1), (199, 1), (202, 5), (202, 44), (135, 44), (135, 26)],
             [(163, 4), (197, 4), (199, 7), (199, 41), (138, 41), (138, 28)])
    b.window([(210, 1), (246, 1), (246, 44), (210, 44)], [(213, 4), (243, 4), (243, 41), (213, 41)])
    mir = b.poly([(136, 31), (125, 29), (115, 35), (117, 45), (135, 45)])
    b.trim(mir, rough=0.45, height=0.18 + 0.1 * mir, ao=0.85)

    b.wheel_well(68, 68, 113, 60, shocks=[(49.5, 2.6, 104), (59.5, 2.8, 112), (69.5, 2.8, 112), (79.5, 2.6, 104)],
                 shock_top=77, chrome_y=[97, 103, 103, 97], truss=(30, 92, 115, 110))
    b.wheel_well(88, 141, 186, 68, shocks=[(68.5, 2.6, 174), (77, 2.8, 183), (88, 2.8, 183), (98.5, 2.6, 174)],
                 shock_top=150, chrome_y=[167, 172, 172, 167], truss=(40, 160, 140, 183))
    b.wheel_well(128, 213, 257, 60, shocks=[(101.5, 2.6, 246), (110, 2.9, 256), (122, 2.9, 256), (131.5, 2.6, 246)],
                 shock_top=220, chrome_y=[239, 245, 245, 239], truss=(80, 230, 165, 254))

    # Bed cover: grained vinyl with a raised hem.
    ton = b.rect(204, 113, 256, 185, 0.6)
    b.vinyl(ton, seed=5111)
    s.paint(ton * (1 - b.rect(207, 116, 253, 182, 0.8)), height=0.16, ao=0.8)

    # Cowl vent at the roof panel's foot: a flat black decal, nothing on the body being 3D.
    vent = b.rect(202, 245, 244, 256, 0.5)
    s.paint(vent, rough=0.31, metal=0.0, cc=0.50)

    return b.save("OVERKIL1")


# ---------------------------------------------------------------------------------------------------------------------
# OVERKIL2


def overkil2():
    b = Body(seed=5201)
    s = b.s

    # Decals: side lettering and the tailgate graphics stay flat.
    b.decal(b.rect(0, 44, 142, 97, 1.5))
    b.decal(b.rect(16, 169, 174, 214, 1.5))

    # Right cab side (cab rear at x = 0, front at the right): faint moulded door and rocker lines. The molding stripe
    # is paint.
    b.seam(4, 3, 4, 108, depth=0.15)
    b.seam(49, 3, 49, 108, depth=0.15)
    b.seam(138, 3, 138, 86, depth=0.15)
    b.seam(4, 108, 132, 108, depth=0.10)
    # Tailgate: faint side and top lines. Its stampings and handle are airbrushed shading: flat.
    b.seam(15.5, 152, 15.5, 213, depth=0.15)
    b.seam(174.5, 152, 174.5, 213, depth=0.15)
    b.seam(16, 153, 174, 153, depth=0.10)
    b.settle_relief()

    # Rear and front door windows, mirror.
    b.window([(10, 1), (45, 1), (45, 44), (10, 44)], [(13, 4), (42, 4), (42, 41), (13, 41)])
    b.window([(52, 1), (93, 1), (117, 22), (121, 30), (121, 43), (52, 43)],
             [(55, 4), (92, 4), (114, 24), (118, 31), (118, 40), (55, 40)])
    mir = b.poly([(119, 31), (130, 29), (138, 35), (136, 45), (120, 45)])
    b.trim(mir, rough=0.45, height=0.18 + 0.1 * mir, ao=0.85)

    b.wheel_well(191, 68, 113, 59, shocks=[(174.5, 2.6, 104), (182.5, 2.8, 112), (193, 2.8, 112), (202.5, 2.6, 104)],
                 shock_top=77, chrome_y=[98, 103, 103, 98], truss=(150, 92, 235, 110))

    # Underbody frame: top rail and V-braced crossmember over a dark cavity.
    fr = b.rect(0, 112, 188, 150, 0.5)
    b.cavity(fr * b.rect(0, 119, 188, 150, 0.5), depth=-0.30, ao=0.42)
    b.tubes(fr, [(0, 116, 188, 116, 2.2), (40, 121, 98, 146, 1.4), (98, 146, 156, 121, 1.4), (80, 138, 98, 125, 1.0),
                 (98, 125, 116, 138, 1.0), (98, 125, 98, 145, 1.0)], seed=5211)

    # Tail lamps: fluted red lenses with clear reverse lamps below.
    for x0, x1 in ((2, 14), (176, 189)):
        red = b.poly([(x0 + 2, 157), (x1 - 2, 157), (x1, 160), (x1, 190), (x0, 190), (x0, 160)])
        rev = b.rect(x0, 190.5, x1, 200, 0.5)
        b.lamp(red, TAIL, flutes=(np.sin(s.yy * 2.4) * 0.5 + 0.5) * 0.06)
        b.lamp(rev, REVERSE, glow=0.6, height=0.12)
    # (The front bumper's dark slots are painted on: flat paint.)

    # Windshield in its gasket.
    b.window([(214, 113), (233, 113), (248, 120), (255, 130), (255, 187), (214, 187)],
             [(217, 116), (232, 116), (246, 122), (252, 131), (252, 185), (217, 185)])

    # Roll bar lattice (steel tubes in a dark strip).
    lat = np.clip(b.rect(248, 184, 256, 256, 0.4) + b.rect(236, 218, 256, 256, 0.4), 0, 1)
    b.cavity(lat, depth=-0.2, ao=0.45)
    b.tubes(lat, [(249, 186, 255, 216, 0.9), (255, 186, 249, 216, 0.9), (237, 220, 255, 254, 1.0),
                  (255, 220, 237, 254, 1.0), (237, 237, 255, 237, 0.9)], seed=5212)

    # Grille: moulded, its gaps black, matte and sunk in (they never reflected like a mirror), the bars and the
    # badge silver paint.
    gr = b.poly([(12, 225), (106, 225), (110, 229), (110, 247), (106, 251), (12, 251), (8, 247), (8, 229)])
    badge = pg.ellipse(s.xx, s.yy, 58.5, 234.5, 8.5, 3.8, 0.2)
    w = pg.mesh_grille(s.xx, s.yy, 2.6, 0.38)
    s.paint(gr * (1 - badge), rough=0.84 - 0.53 * w, metal=0.02 + 0.48 * w, cc=0.85 * w, ao=0.42 + 0.50 * w,
            height=-0.25 + 0.25 * w)
    b.silver(badge, height=0.05, rough=0.28)

    # Rear cab window and the third brake lamp above it.
    b.window([(124, 222), (180, 222), (180, 255), (124, 255)],
             [(133, 226), (179, 226), (179, 252), (128, 252), (129, 232)])
    b.lamp(b.rect(164, 218.5, 179, 222, 0.4), TAIL, glow=0.9, height=0.10)
    b.trim(b.rect(180, 216, 192, 256, 0.5), rough=0.6, height=-0.08)

    # Headlamp and amber corner signal: a flat vinyl decal on the real truck, glowing at night as the game lights its
    # trucks.
    lens = b.poly([(196, 226), (226, 226), (232, 231), (234, 246), (230, 253), (194, 253), (192, 247), (192, 231)])
    bowl = pg.ellipse(s.xx, s.yy, 206, 239, 11, 11, 0.3)
    clear = lens * b.rect(191, 225, 221.5, 254, 0.5)
    signal = lens * b.rect(222.5, 225, 236, 254, 0.5)
    s.paint(lens, rough=0.31, metal=0.0, cc=0.50)
    s.paint(clear * (0.55 + 0.45 * bowl), emissive=np.asarray(HEAD, np.float32))
    s.paint(signal, emissive=np.asarray(AMBER, np.float32) * 0.7)

    return b.save("OVERKIL2")


def main():
    os.makedirs(MAPS, exist_ok=True)
    written = overkil1() + overkil2()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in os.listdir(MAPS))
    print(f"wrote {len(written)} maps ({total / 1048576:.2f} MiB) in {MAPS}")


if __name__ == "__main__":
    main()


