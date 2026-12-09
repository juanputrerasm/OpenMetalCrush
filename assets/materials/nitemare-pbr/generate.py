#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Nitemare truck body (TRUCK\\NITEMARE.TRK, sheets NITEMAR1 and NITEMAR2).

Every map is built from coordinates, procedural shapes and seeded noise: this script reads no game file and no
image. Regions were measured by eye on the stock 256x256 sheets and are written below in their pixels (origin top
left); the maps are 512x512.

    python3 assets/materials/nitemare-pbr/generate.py

Sheet layout (as the model wraps it):
- NITEMAR1: right cab side and front fender (top band, front at the right), left bed side (middle band, cab at
  the left), right bed side (lower band, rear at the left), underbody frame rails, frame and roll bar lattices,
  silver painted crosshair grille with its painted-on headlamps, bed cover.
- NITEMAR2: left cab side and front fender (top band, front at the left), hood, windshield, tailgate with its
  lamps and handle, silver painted front bumper, rear cab window.
Lettering and the drip graphics stay flat paint so the stock art reads as printed on the panels: on the real truck
the dripping lettering and the white flamed front and rear ends were airbrushed under the clear. Its headlamps were
painted on, so they are flat paint here, still glowing at night as the game lights its trucks. Only the shocks are
chrome.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import pbrgen as pg  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
MAPS = os.path.join(HERE, "maps")
SIZE = 512

# Paint: gloss red, possibly a candy, so a lightly metallic paint with a gentle flake, under a deep clear coat. The
# white ends are airbrushed under the same clear.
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


# ---------------------------------------------------------------------------------------------------------------------
# NITEMAR1


def nitemar1():
    b = Body(seed=4101)
    s = b.s

    # Decals: side lettering and the drip graphics on the three side bands stay flat.
    b.decal(b.rect(0, 38, 84, 95, 1.5))
    b.decal(b.rect(104, 30, 192, 58, 1.5))
    b.decal(b.rect(0, 97, 175, 126, 1.5))
    b.decal(b.rect(0, 99, 34, 158, 1.5))
    b.decal(b.rect(0, 161, 128, 190, 1.5))
    b.decal(b.rect(146, 164, 176, 222, 1.5))
    b.decal(b.rect(242, 80, 256, 98, 1.0))

    # Right cab side (front at the right): door gaps and rocker line.
    b.seam(8, 3, 8, 93)
    b.seam(100, 3, 100, 72)
    b.seam(8, 93, 94, 93, depth=0.18)
    # Bed sides: tail ends.
    b.seam(172, 99, 172, 158, depth=0.22)
    b.seam(3, 162, 3, 222, depth=0.22)
    b.settle_relief()

    # Right side window and round mirror.
    b.window([(15, 2), (56, 2), (91, 34), (92, 40), (15, 40)], [(18, 5), (55, 5), (86, 34), (86, 37), (18, 37)])
    mir = pg.ellipse(s.xx, s.yy, 81, 31, 6, 6, 0.25)
    b.trim(mir, rough=0.4, height=0.15 + 0.15 * pg.cylinder(np.hypot(s.xx - 81, s.yy - 31) / 6), ao=0.85)

    b.wheel_well(152, 61, 97, 62, shocks=[(133, 2.3, 88), (140.5, 2.6, 94), (149, 2.6, 94), (158, 2.3, 88)],
                 shock_top=66, chrome_y=[83, 88, 88, 83], truss=(110, 78, 185, 95), clip=(0, 191.5))
    b.wheel_well(106, 123, 161, 53, p=2.2, shocks=[(86, 2.3, 150), (93.5, 2.6, 156), (103, 2.6, 156), (111, 2.3, 150)],
                 shock_top=127, chrome_y=[145, 150, 150, 145], truss=(65, 138, 145, 158))
    b.wheel_well(72, 184, 225, 54, shocks=[(62, 2.3, 213), (69.5, 2.6, 219), (79, 2.6, 219), (88, 2.3, 213)],
                 shock_top=190, chrome_y=[208, 213, 213, 208], truss=(40, 200, 115, 222))

    # Underbody frame strip beside the grille (a V-braced rail, turned on the sheet).
    fr = b.rect(192, 0, 216, 145, 0.5)
    b.cavity(fr, depth=-0.25, ao=0.45)
    b.tubes(fr, [(195, 0, 195, 145, 2.0), (214, 28, 199, 70, 1.3), (199, 70, 214, 112, 1.3), (199, 62, 199, 80, 1.0)],
            seed=4111)
    b.trim(b.rect(216, 0, 222, 172, 0.4), rough=0.6, height=-0.1, ao=0.6)

    # Crosshair grille: four dark mesh openings in a silver painted surround, flat badge plate.
    surround = b.rect(222, 24, 253, 153, 0.6)
    b.silver(surround, height=0.18)
    holes = np.zeros_like(s.height)
    for x0, x1 in ((226, 236), (239, 249)):
        for y0, y1 in ((30, 87), (93, 148)):
            holes = np.maximum(holes, b.poly([(x0 + 2, y0), (x1 - 2, y0), (x1, y0 + 3), (x1, y1 - 3), (x1 - 2, y1),
                                              (x0 + 2, y1), (x0, y1 - 3), (x0, y0 + 3)]))
    b.mesh(holes, pitch=3.0, wire=0.3)
    b.silver(b.rect(244, 82, 256, 97, 0.5), height=0.12, rough=0.28)
    # Headlamps above and below the grille: painted on (flat paint, no lens), with the night glow kept.
    for y0, y1 in ((1, 24), (153, 171)):
        lens = b.rect(222.5, y0, 238, y1, 0.6)
        bowl = pg.ellipse(s.xx, s.yy, 230, (y0 + y1) / 2, 6, (y1 - y0) / 2.4, 0.3)
        s.paint(lens * (0.5 + 0.5 * bowl), emissive=np.asarray(HEAD, np.float32))

    # (The small red square at x 176..186, y 98..108 is the roof's colour swatch, stretched over the whole roof:
    # it stays plain paint.)

    # Frame rails under the body: top rail, a V-braced crossmember over a dark cavity.
    fr2 = b.rect(0, 224, 175, 256, 0.5)
    b.cavity(fr2 * b.rect(0, 232, 175, 256, 0.5), depth=-0.30, ao=0.42)
    b.tubes(fr2, [(0, 227.5, 175, 227.5, 2.4), (0, 231, 175, 231, 0.8), (45, 233, 90, 253, 1.4), (90, 253, 135, 233, 1.4),
                  (75, 245, 90, 234, 1.0), (90, 234, 105, 245, 1.0), (90, 234, 90, 252, 1.0)], seed=4112)

    # Roll bar lattice: two uprights, rungs and X braces over a dark strip.
    lat = b.rect(176, 145, 216, 256, 0.5)
    b.cavity(lat, depth=-0.22, ao=0.45)
    segs = [(183, 147, 183, 254, 1.3), (208, 147, 208, 254, 1.3)]
    rungs = [150, 176, 201, 226, 250]
    for y in rungs:
        segs.append((180, y, 211, y, 1.1))
    for y0, y1 in zip(rungs[:-1], rungs[1:]):
        segs += [(183, y0, 208, y1, 0.9), (208, y0, 183, y1, 0.9)]
    b.tubes(lat, segs, seed=4113)

    # Bed cover: grained vinyl with a raised hem.
    ton = b.rect(222, 172, 256, 256, 0.6)
    b.vinyl(ton, seed=4114)
    s.paint(ton * (1 - b.rect(225, 175, 253, 253, 0.8)), height=0.16, ao=0.8)

    return b.save("NITEMAR1")


# ---------------------------------------------------------------------------------------------------------------------
# NITEMAR2


def nitemar2():
    b = Body(seed=4201)
    s = b.s

    # Decals: side lettering and drips, the hood drips, the stamped tailgate name stay flat.
    b.decal(b.rect(112, 40, 189, 92, 1.5))
    b.decal(b.rect(0, 30, 90, 60, 1.5))
    b.decal(b.rect(10, 108, 32, 170, 1.5))
    b.decal(b.rect(132, 108, 158, 170, 1.5))
    b.decal(b.rect(236, 12, 250, 64, 1.0))

    # Left cab side (front at x = 0): door gaps and rocker line.
    b.seam(96, 3, 96, 76)
    b.seam(184, 3, 184, 92)
    b.seam(96, 92, 184, 92, depth=0.18)
    # Hood: a soft raised centre and its front lip.
    hood = b.rect(0, 97, 172, 214, 1.0)
    b.relief += hood * pg.box_blur(b.rect(30, 125, 142, 205), 14) * 0.18
    # Tailgate (turned: its foot at x ~ 192, its top at x ~ 256): the stamped lower lip and the recessed plate pocket
    # in the middle of its foot. Its rolled top cap follows the decal taper below.
    b.ridge(206, 12, 206, 134, amp=0.14, width=1.4)
    b.relief -= pg.box_blur(b.rect(193, 52, 204, 90), 2) * 0.14
    # Bumper: its raised edge.
    b.ridge(197.5, 144, 197.5, 256, amp=0.14, width=1.0)
    b.settle_relief()
    # The tailgate's rolled top cap runs its whole width at full height: it clears the stamped name, so the decal
    # taper (which would soften it over half the gate only) must not touch it.
    b.ridge(253, 10, 253, 133, amp=0.14, width=1.2)
    s.height += b.relief
    b.relief[:] = 0.0

    # Left side window and round mirror.
    b.window([(97, 39), (127, 3), (174, 3), (174, 39)], [(102, 36), (129, 6), (171, 6), (171, 36)])
    mir = pg.ellipse(s.xx, s.yy, 109, 28, 6, 6, 0.25)
    b.trim(mir, rough=0.4, height=0.15 + 0.15 * pg.cylinder(np.hypot(s.xx - 109, s.yy - 28) / 6), ao=0.85)

    b.wheel_well(45, 59, 96, 56, shocks=[(35, 2.3, 84), (41.5, 2.6, 91), (51, 2.6, 91), (60, 2.3, 84)],
                 shock_top=63, chrome_y=[79, 84, 84, 79], truss=(15, 72, 90, 92), clip=(0, 189))

    # Windshield in its gasket.
    b.window([(22, 214), (153, 214), (171, 256), (4, 256)], [(26, 218), (150, 218), (166, 253), (9, 253)])

    # Mirror arm and step bracket beside the hood: silver paint with a dark core.
    b.silver(b.rect(172, 96, 184, 122, 0.4), height=0.12)
    b.trim(b.rect(177, 97, 181, 121, 0.3), rough=0.5, height=0.05)

    # Tail lamps at both ends of the tailgate, and the handle recess.
    for y0, y1 in ((1, 9), (133, 141)):
        house = b.rect(215, y0, 241, y1, 0.4)
        b.trim(house, rough=0.4, height=0.06)
        lens = b.rect(217, y0 + 1.5, 223, y1 - 1.5, 0.4) + b.rect(226, y0 + 1.5, 238, y1 - 1.5, 0.4)
        b.lamp(np.clip(lens, 0, 1), TAIL, flutes=(np.sin(s.xx * 2.4) * 0.5 + 0.5) * 0.05)
    handle = b.poly([(245, 64), (249, 64), (251, 68), (251, 75), (249, 79), (245, 79), (243, 75), (243, 68)])
    b.trim(handle, rough=0.5, height=-0.25, ao=0.55)

    # Silver painted front bumper with two lamp recesses.
    bump = b.rect(172, 144, 208, 256, 0.5)
    b.silver(bump, ao=0.9)
    for y0, y1 in ((166, 191), (207, 234)):
        b.cavity(b.poly([(186, y0), (195, y0), (197, y0 + 3), (197, y1 - 3), (195, y1), (186, y1), (184, y1 - 3),
                         (184, y0 + 3)]), depth=-0.30, ao=0.38)

    # Rear cab window in its gasket.
    b.window([(211, 146), (222, 146), (243, 161), (250, 174), (250, 256), (210, 256), (210, 152)],
             [(214, 150), (221, 149), (240, 163), (247, 175), (247, 256), (213, 256), (213, 154)])

    return b.save("NITEMAR2")


def main():
    os.makedirs(MAPS, exist_ok=True)
    written = nitemar1() + nitemar2()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in os.listdir(MAPS))
    print(f"wrote {len(written)} maps ({total / 1048576:.2f} MiB) in {MAPS}")


if __name__ == "__main__":
    main()


