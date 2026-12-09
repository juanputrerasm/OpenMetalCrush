#!/usr/bin/env python3
"""Clean-room PBR maps for the stock Hogan truck body (TRUCK\\HOGAN.TRK, sheets HOGAN1 and HOGAN2).

Every map is built from coordinates, procedural shapes and seeded noise: this script reads no game file and no
image. Regions were measured by eye on the stock 256x256 sheets and are written below in their pixels (origin top
left); the maps are 512x512.

    python3 assets/materials/hogan-pbr/generate.py

Sheet layout (as the model wraps it):
- HOGAN1: rear panel with its tail lamps (top band), front fascia (second band), the two sculpted arms (lower left),
  a vent grille, a wheel well turned on the sheet, roll bar lattice, rear glass, polished stack and silver plates.
- HOGAN2: both body sides with their wheel wells (top two bands), two side panels, the creased hood and deck,
  side window.
The arms and the two side panels carry artwork of a person: they stay plain flat paint, as do all lettering, logos
and the belt artwork, so the stock art reads as printed and nothing follows a likeness. The real truck's arms were
sculpted fiberglass, but the model already carries their shape, so the paint over them stays flat. The cluster of
small sponsor stickers on each side panel (the rocker and bed side) is one flat vinyl region per panel. The real
truck showed no lamps: the tail lamp glows are kept faint.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import pbrgen as pg  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
MAPS = os.path.join(HERE, "maps")
SIZE = 512

# Paint: solid gloss black under a deep clear coat (the 1996-98 truck). The lightning and the arm shading were
# airbrushed under the clear: the same flat paint.
PAINT = dict(rough=0.18, metal=0.03, cc=0.95)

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


def side_well(b, base, cy, depth, ry, shocks, chrome_x, x_end, p=2.4):
    """A wheel well turned on the sheet: it stands on the line x = base and opens toward +x. Its shocks lie along x
    from the base to `x_end`, each (centre y, half width), chrome from the base to `chrome_x`."""
    s = b.s
    dy = np.abs(s.yy - cy) / ry
    dx = np.clip((s.xx - base) / depth, 0.0, None)
    r = np.where(s.xx >= base - 0.5, (dx ** p + dy ** p) ** (1.0 / p), 9.0)
    inside = pg.smoothstep(1.0, 0.96, r)
    s.height += np.exp(-((r - 1.05) / 0.035) ** 2) * (s.xx >= base) * 0.22
    s.occlude(np.exp(-((r - 1.0) / 0.03) ** 2), 0.25)
    b.cavity(inside, depth=-0.42, ao=0.34)
    for sy, hw in shocks:
        body = b.rect(base, sy - hw, x_end, sy + hw, 0.5) * inside
        cyl = pg.cylinder((s.yy - sy) / hw)
        is_chrome = pg.smoothstep(chrome_x + 1.0, chrome_x - 1.0, s.xx)
        s.paint(body, height=cyl * 0.55 - 0.1, ao=0.80 + 0.18 * cyl)
        s.paint(body * (1 - is_chrome), rough=0.16, metal=0.94, cc=0.05)
        s.paint(body * is_chrome, rough=0.12, metal=0.96, cc=0.0)
    return inside


# ---------------------------------------------------------------------------------------------------------------------
# HOGAN1


def hogan1():
    b = Body(seed=2101)
    s = b.s

    # Decals: rear lettering and its bar, the belt artwork on the front fascia, the arms (artwork of a person:
    # plain flat paint, nothing follows it), the white symbol and the small flag stay flat.
    b.decal(b.rect(36, 2, 156, 58, 1.5))
    b.decal(b.rect(4, 62, 154, 112, 1.5))
    b.decal(b.rect(0, 112, 146, 256, 1.0))
    b.decal(b.rect(234, 16, 252, 58, 1.0))

    # Rear panel: a rolled top edge and the lamp pockets' gaps.
    b.ridge(16, 4, 174, 4, amp=0.14, width=1.4)
    b.seam(16, 6, 16, 58, depth=0.2)
    b.seam(174, 6, 174, 58, depth=0.2)
    b.settle_relief()

    # Tail lamps: fluted red lenses with clear reverse lenses at their feet. The real truck showed no lamps, so the
    # tails glow only faintly at night and the reverse lenses not at all.
    for x0, x1 in ((2, 14), (176, 187)):
        b.lamp(b.rect(x0, 13, x1, 43, 0.5), TAIL, flutes=(np.sin(s.yy * 2.4) * 0.5 + 0.5) * 0.06, glow=0.3)
        b.lamp(b.rect(x0, 43.5, x1, 49.5, 0.5), None, height=0.12)

    # Vent grille strip.
    b.mesh(b.rect(188, 0, 200, 43, 0.5), pitch=3.0, wire=0.3)

    # Wheel well turned on the sheet, with its shocks lying along x.
    inside = side_well(b, 199, 46, 40, 36, [(33, 2.4), (41.5, 2.6), (50, 2.6), (58, 2.4)], chrome_x=212, x_end=231)
    b.tubes(inside, [(214, 64, 214, 96, 1.0), (226, 64, 226, 96, 1.0), (214, 64, 226, 96, 0.9),
                     (226, 64, 214, 96, 0.9)], seed=2111)

    # Roll bar lattice strip.
    lat = b.rect(143, 112, 155, 216, 0.5)
    b.cavity(lat, depth=-0.2, ao=0.45)
    segs = [(144.5, 113, 144.5, 215, 1.0), (153.5, 113, 153.5, 215, 1.0)]
    rungs = [114, 140, 165, 190, 214]
    for y in rungs:
        segs.append((144, y, 154, y, 0.9))
    for y0, y1 in zip(rungs[:-1], rungs[1:]):
        segs += [(144.5, y0, 153.5, y1, 0.8), (153.5, y0, 144.5, y1, 0.8)]
    b.tubes(lat, segs, seed=2112)

    # Rear glass in its gasket.
    b.window([(145, 215), (202, 215), (213, 233), (215, 255), (145, 255)],
             [(148, 218), (200, 218), (210, 235), (212, 252), (148, 252)])

    # Polished exhaust stack (real chrome) with its small flag sticker, a silver painted fairing, silver painted plates,
    # a bolted cap and a small lattice.
    stack = b.rect(221, 113, 233, 212, 0.5)
    b.chrome(stack, height=pg.cylinder((s.xx - 227) / 6) * 0.35)
    flag = b.rect(222, 141, 231, 164, 0.4)
    b.sticker(flag)
    b.silver(b.poly([(203, 128), (213, 128), (218, 140), (217, 165), (207, 165), (202, 140)]), height=0.18)
    for r in (b.rect(235, 115, 256, 165, 0.5), b.rect(235, 195, 256, 256, 0.5)):
        b.silver(r, height=0.05, rough=0.32, ao=0.92)
    cap = b.rect(201, 168, 222, 192, 0.5)
    b.silver(cap, height=0.04, rough=0.34, ao=0.85)
    bolts = sum(pg.ellipse(s.xx, s.yy, 211.5 + 7 * np.cos(a), 180 + 7 * np.sin(a), 1.3, 1.3, 0.4)
                for a in np.linspace(0, 2 * np.pi, 8, endpoint=False))
    b.silver(np.clip(bolts, 0, 1) * cap, height=0.25, rough=0.26)
    xl = b.rect(235, 165, 256, 195, 0.4)
    b.cavity(xl, depth=-0.2, ao=0.45)
    b.tubes(xl, [(236, 166, 255, 194, 1.0), (255, 166, 236, 194, 1.0), (236, 180, 255, 180, 0.8)], seed=2114)

    return b.save("HOGAN1")


# ---------------------------------------------------------------------------------------------------------------------
# HOGAN2


def hogan2():
    b = Body(seed=2201)
    s = b.s

    # Decals: side lettering and lightning, the two side panels (artwork of a person: plain flat paint), the hood
    # lettering and lightning, the window's lightning.
    b.decal(b.rect(14, 0, 170, 32, 1.5))
    b.decal(b.rect(14, 32, 64, 62, 1.5))
    b.decal(b.rect(126, 32, 170, 62, 1.5))
    b.decal(b.rect(4, 64, 152, 96, 1.5))
    b.decal(b.rect(4, 96, 50, 128, 1.5))
    b.decal(b.rect(108, 96, 152, 128, 1.5))
    b.decal(b.rect(192, 0, 256, 136, 1.0))
    b.decal(b.rect(4, 132, 92, 256, 1.5))
    b.decal(b.rect(183, 162, 212, 248, 1.0))
    b.decal(b.rect(218, 238, 248, 256, 1.0))
    # The sponsor sticker cluster on each side panel: one flat vinyl region each, following the cluster's diagonal.
    b.sticker(b.poly([(206, 32), (223, 32), (223, 98), (214, 100), (205, 98), (198, 82), (198, 58), (206, 44)]))
    b.sticker(b.poly([(236, 40), (246, 29), (255, 29), (255, 112), (246, 112), (238, 100), (230, 82), (230, 62)]))

    # Side trim strip: two raised beads along the pillar.
    b.ridge(176.5, 2, 176.5, 138, amp=0.12, width=1.0)
    b.ridge(186.5, 2, 186.5, 138, amp=0.12, width=1.0)
    # Hood and deck creases converging to the nose, and the nose panel's outline.
    for (x0, y0, x1, y1) in ((93, 133, 120, 228), (167, 133, 140, 228), (108, 140, 122, 215), (150, 140, 137, 215)):
        b.ridge(x0, y0, x1, y1, amp=0.12, width=1.3)
    b.seam(100, 228, 160, 228, depth=0.18)
    b.seam(100, 228, 105, 256, depth=0.18)
    b.seam(160, 228, 155, 256, depth=0.18)
    b.settle_relief()

    # Body sides: the wheel wells.
    b.wheel_well(85, 25, 65, 48, p=3.0, shocks=[(77.5, 2.4, 60), (84.5, 2.6, 63), (92.5, 2.6, 63), (99.5, 2.4, 60)],
                 shock_top=34, chrome_y=[50, 53, 53, 50], truss=(58, 42, 120, 62), clip=(0, 171))
    b.wheel_well(82, 90, 129, 48, p=3.0, shocks=[(72.5, 2.4, 124), (80, 2.6, 127), (87.5, 2.6, 127), (95, 2.4, 124)],
                 shock_top=98, chrome_y=[114, 117, 117, 114], truss=(56, 106, 118, 126), clip=(0, 171))

    # Side window in its gasket, the small mirror at its corner.
    b.window([(210, 172), (217, 163), (225, 164), (243, 192), (248, 214), (248, 243), (210, 243)],
             [(213, 176), (219, 168), (224, 168), (240, 195), (245, 215), (245, 240), (213, 240)])
    mir = pg.ellipse(s.xx, s.yy, 222, 171, 4, 5, 0.3)
    b.trim(mir, rough=0.42, height=0.2, ao=0.85)

    return b.save("HOGAN2")


def main():
    os.makedirs(MAPS, exist_ok=True)
    written = hogan1() + hogan2()
    total = sum(os.path.getsize(os.path.join(MAPS, f)) for f in os.listdir(MAPS))
    print(f"wrote {len(written)} maps ({total / 1048576:.2f} MiB) in {MAPS}")


if __name__ == "__main__":
    main()


