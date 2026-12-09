#!/usr/bin/env python3
"""Clean-room procedural PBR material map generator for the Snake Bite monster truck's two body sheets.

Generates original tangent-space normal maps (_N.png, OpenGL +Y up), packed linear ORM+Clearcoat maps
(_ORM.png: R=AO, G=Roughness, B=Metallic, A=Clearcoat) and a night-only emissive map (SNAKBIT1_E.png) from
mathematical geometry and procedural noise. Reads no game file and no game pixel. Region coordinates are measured
by eye on the 256x256 stock sheets.

The materials follow the real truck as period photos show it (1996 green design, 1997 photos):
  - hand-sculpted fiberglass body under SOLID gloss paint (green fading from bright to dark, a yellow belly band)
    and a deep clear coat. The scales on the head, hood and cab and the belly segments are airbrushed under the
    clear, so that paint is flat: no scale relief. The snake head shape is the game model's, so no relief either.
  - sponsor marks are vinyl decals on top of the clear (a touch less glossy than the paint, flat);
  - the eye is a glossy red dome and the fang a moulded white part, both with gentle relief and no glow;
  - no headlights: the auxiliary lamp block is a dark housing and lens; only the red tail and marker lamps glow
    at night;
  - the roll bar, truss and frame are painted steel; the shocks are chrome; glass, gaskets, wheel wells and the
    grained black vinyl bed cover keep their own materials.

The tires and running gear are not in this pack: the shared stock-tires-pbr and stock-running-gear-pbr packs serve
Snake Bite like every other stock truck.

Run from this directory:
    python3 generate.py
"""

import json
import os
import numpy as np
from PIL import Image, ImageDraw

OUT_DIR = os.path.dirname(os.path.abspath(__file__))
MAPS_DIR = os.path.join(OUT_DIR, "maps")

# Finishes as (roughness, metallic, clearcoat), docs/PBR_MATERIALS.md and the era recipe.
PAINT = (0.18, 0.03, 0.95)  # solid gloss paint under a deep clear coat; only the roughness carries faint noise
VINYL = (0.31, 0.0, 0.5)  # vinyl decals and sponsor stickers on top of the clear
STEEL = (0.36, 0.05, 0.6)  # painted steel tubes: roll bar, truss and frame


def smoothstep(e0, e1, x):
    if e0 == e1:
        return (x >= e0).astype(np.float32)
    t = np.clip((x - e0) / (e1 - e0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def value_noise(w, h, scale_x, scale_y, seed=0):
    """Smooth tileable 2D value noise in [0, 1]."""
    rng = np.random.default_rng(seed)
    gw = max(2, int(round(scale_x)))
    gh = max(2, int(round(scale_y)))
    grid = rng.random((gh, gw), dtype=np.float32)
    y = np.linspace(0.0, gh, h, endpoint=False, dtype=np.float32)
    x = np.linspace(0.0, gw, w, endpoint=False, dtype=np.float32)
    xx, yy = np.meshgrid(x, y)
    x0 = np.floor(xx).astype(np.int32) % gw
    y0 = np.floor(yy).astype(np.int32) % gh
    x1 = (x0 + 1) % gw
    y1 = (y0 + 1) % gh
    tx = xx - np.floor(xx)
    ty = yy - np.floor(yy)
    tx = tx * tx * (3.0 - 2.0 * tx)
    ty = ty * ty * (3.0 - 2.0 * ty)
    a = grid[y0, x0] * (1.0 - tx) + grid[y0, x1] * tx
    b = grid[y1, x0] * (1.0 - tx) + grid[y1, x1] * tx
    return a * (1.0 - ty) + b * ty


def fbm(w, h, base_x, base_y, octaves=3, seed=0):
    acc = np.zeros((h, w), dtype=np.float32)
    amp = 1.0
    norm = 0.0
    for o in range(octaves):
        acc += amp * value_noise(w, h, base_x * (2 ** o), base_y * (2 ** o), seed + o * 31)
        norm += amp
        amp *= 0.5
    return acc / norm


def height_to_normal(height, strength=4.0, wrap=False):
    """Converts a 2D float height field to an OpenGL tangent-space RGBA8 normal map (+X right, +Y up, +Z out)."""
    h, w = height.shape
    if wrap:
        l = np.roll(height, 1, axis=1)
        r = np.roll(height, -1, axis=1)
        u = np.roll(height, 1, axis=0)
        d = np.roll(height, -1, axis=0)
        tl = np.roll(u, 1, axis=1)
        tr = np.roll(u, -1, axis=1)
        bl = np.roll(d, 1, axis=1)
        br = np.roll(d, -1, axis=1)
    else:
        p = np.pad(height, 1, mode="edge")
        tl, u, tr = p[:-2, :-2], p[:-2, 1:-1], p[:-2, 2:]
        l, r = p[1:-1, :-2], p[1:-1, 2:]
        bl, d, br = p[2:, :-2], p[2:, 1:-1], p[2:, 2:]
    gx = (3.0 * (tr - tl) + 10.0 * (r - l) + 3.0 * (br - bl)) / 16.0
    gy = (3.0 * (bl - tl) + 10.0 * (d - u) + 3.0 * (br - tr)) / 16.0
    nx = -gx * strength
    ny = gy * strength
    nz = np.ones_like(nx)
    inv = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz + 1e-8)
    rgba = np.empty((h, w, 4), dtype=np.uint8)
    rgba[..., 0] = np.clip((nx * inv * 0.5 + 0.5) * 255.0, 0, 255).astype(np.uint8)
    rgba[..., 1] = np.clip((ny * inv * 0.5 + 0.5) * 255.0, 0, 255).astype(np.uint8)
    rgba[..., 2] = np.clip((nz * inv * 0.5 + 0.5) * 255.0, 0, 255).astype(np.uint8)
    rgba[..., 3] = 255
    return rgba


def save_rgba(path, arr):
    Image.fromarray(arr, mode="RGBA").save(path, optimize=True)


def pack_orm(ao, rough, metal, cc):
    h, w = ao.shape
    out = np.empty((h, w, 4), dtype=np.uint8)
    out[..., 0] = np.clip(ao * 255.0, 0, 255).astype(np.uint8)
    out[..., 1] = np.clip(rough * 255.0, 0, 255).astype(np.uint8)
    out[..., 2] = np.clip(metal * 255.0, 0, 255).astype(np.uint8)
    out[..., 3] = np.clip(cc * 255.0, 0, 255).astype(np.uint8)
    return out


def poly_mask(size, pts_256):
    """Rasterizes a polygon specified in 256x256 coordinates into a float mask [0, 1] at `size`."""
    scale = size / 256.0
    img = Image.new("L", (size, size), 0)
    d = ImageDraw.Draw(img)
    d.polygon([(x * scale, y * scale) for x, y in pts_256], fill=255)
    return np.asarray(img, dtype=np.float32) / 255.0


def box_blur(arr, radius=2):
    """Fast separable box blur for soft mask feathering and bevels."""
    out = arr.copy()
    for _ in range(2):
        p = np.pad(out, ((0, 0), (radius, radius)), mode="edge")
        cs = np.cumsum(np.pad(p, ((0, 0), (1, 0))), axis=1)
        out = (cs[:, 2 * radius + 1 :] - cs[:, : -2 * radius - 1]) / (2 * radius + 1)
        p = np.pad(out, ((radius, radius), (0, 0)), mode="edge")
        cs = np.cumsum(np.pad(p, ((1, 0), (0, 0))), axis=0)
        out = (cs[2 * radius + 1 :, :] - cs[: -2 * radius - 1, :]) / (2 * radius + 1)
    return out


def paint_base(size, seed):
    """Solid gloss paint over the whole sheet: flat, one metallic value, faint roughness noise only."""
    flake = fbm(size, size, 64, 64, octaves=2, seed=seed)
    height = np.zeros((size, size), dtype=np.float32)
    ao = np.full((size, size), 0.96, dtype=np.float32)
    rough = PAINT[0] + (flake - 0.5) * 0.04
    metal = np.full((size, size), PAINT[1], dtype=np.float32)
    cc = np.full((size, size), PAINT[2], dtype=np.float32)
    emissive = np.zeros((size, size, 4), dtype=np.uint8)
    return height, ao, rough, metal, cc, emissive


def decal_mask(size, boxes=(), ovals=(), polys=()):
    """Vinyl decal areas (256x256 coordinates): boxes and ovals as (x0, y0, x1, y1), polygons as point lists."""
    scale = size / 256.0
    img = Image.new("L", (size, size), 0)
    d = ImageDraw.Draw(img)
    for x0, y0, x1, y1 in boxes:
        d.rectangle([x0 * scale, y0 * scale, x1 * scale, y1 * scale], fill=255)
    for x0, y0, x1, y1 in ovals:
        d.ellipse([x0 * scale, y0 * scale, x1 * scale, y1 * scale], fill=255)
    for pts in polys:
        d.polygon([(x * scale, y * scale) for x, y in pts], fill=255)
    return box_blur(np.asarray(img, dtype=np.float32) / 255.0, 1)


def apply_vinyl(height, rough, metal, cc, mask):
    """Flat vinyl on top of the clear coat."""
    height = height * (1.0 - mask)
    rough = rough * (1.0 - mask) + VINYL[0] * mask
    metal = metal * (1.0 - mask) + VINYL[1] * mask
    cc = cc * (1.0 - mask) + VINYL[2] * mask
    return height, rough, metal, cc


def door_seams(height, ao, xx, yy, xs):
    """Panel gaps of the doors (x positions), down from the window line to the rocker."""
    seam = sum(np.exp(-((xx - x) / 1.1) ** 2) for x in xs) * ((yy >= 44.0) & (yy <= 112.0))
    return height - seam * 0.35, ao * (1.0 - 0.35 * seam)


def paint_wheel_well_and_shocks(
    height, ao, rough, metal, cc, xx, yy, arch_cx, arch_y0, arch_y1, arch_rx, shocks_x, shock_y0, shock_y1, chrome_y0
):
    """Sculpts a dark matte monster-truck wheel well arch with 4 vertical coilover shock cylinders."""
    # Parabolic/elliptical wheel arch mask.
    dx = (xx - arch_cx) / arch_rx
    arch_top = arch_y0 + (arch_y1 - arch_y0) * np.clip(dx * dx, 0.0, 1.5)
    in_arch = (yy >= arch_top) & (yy <= arch_y1) & (np.abs(dx) <= 1.02)
    m_arch = box_blur(in_arch.astype(np.float32), 2)

    # Raised fender flare lip right outside the arch.
    lip_dist = np.abs(yy - (arch_top - 2.5))
    in_lip = (lip_dist < 4.0) & (np.abs(dx) <= 1.08) & (~in_arch)
    lip_h = smoothstep(4.0, 0.0, lip_dist) * in_lip.astype(np.float32) * 0.42
    height += lip_h

    # Deep matte recessed wheel well cavity.
    height = height * (1.0 - m_arch) - 0.55 * m_arch
    ao = ao * (1.0 - m_arch) + 0.30 * m_arch
    rough = rough * (1.0 - m_arch) + 0.92 * m_arch
    metal = metal * (1.0 - m_arch) + 0.06 * m_arch
    cc = cc * (1.0 - m_arch)

    # Painted tubular steel chassis cross-frame inside the lower arch.
    frame_y = 0.5 * (shock_y0 + shock_y1) + 6.0
    in_frame = in_arch & (np.abs(yy - frame_y) < 3.0) & (np.abs(dx) < 0.72)
    mf = box_blur(in_frame.astype(np.float32), 1)
    cyl_f = np.sqrt(np.clip(1.0 - ((yy - frame_y) / 3.0) ** 2, 0.0, 1.0))
    height += cyl_f * 0.30 * mf
    rough = rough * (1.0 - mf) + STEEL[0] * mf
    metal = metal * (1.0 - mf) + STEEL[1] * mf
    cc = cc * (1.0 - mf) + STEEL[2] * mf
    ao = ao * (1.0 - mf) + 0.62 * mf

    # Four vertical coilover shock cylinders (satin upper bodies, mirror chrome lower shafts).
    for sx, half_w, sy0, sy1 in shocks_x:
        u = (xx - sx) / half_w
        in_s = (np.abs(u) <= 1.0) & (yy >= sy0) & (yy <= sy1) & in_arch
        ms = box_blur(in_s.astype(np.float32), 1)
        cyl = np.sqrt(np.clip(1.0 - u * u, 0.0, 1.0))
        is_chrome = smoothstep(chrome_y0 - 1.5, chrome_y0 + 1.5, yy)
        # Subtle shock collar ring at the chrome transition.
        collar = np.exp(-((yy - chrome_y0) / 1.4) ** 2) * 0.25
        height = height * (1.0 - ms) + (cyl * 0.85 + collar) * ms
        s_metal = 0.65 * (1.0 - is_chrome) + 0.97 * is_chrome
        s_rough = 0.36 * (1.0 - is_chrome) + 0.11 * is_chrome
        s_ao = 0.78 + 0.20 * cyl
        metal = metal * (1.0 - ms) + s_metal * ms
        rough = rough * (1.0 - ms) + s_rough * ms
        ao = ao * (1.0 - ms) + s_ao * ms
        cc = cc * (1.0 - ms) + 0.10 * (1.0 - is_chrome) * ms

    return height, ao, rough, metal, cc


def paint_window(height, ao, rough, metal, cc, mask_glass, mask_gasket):
    """Applies glossy tinted automotive glass surrounded by a matte rubber window gasket."""
    mg = box_blur(mask_glass, 1)
    mb = np.clip(box_blur(mask_gasket, 1) - mg, 0.0, 1.0)
    # Recessed glass plane with raised rubber weatherstrip seal around it.
    height = height * (1.0 - mg) - 0.22 * mg + 0.18 * mb
    ao = ao * (1.0 - mg - mb) + 0.96 * mg + 0.60 * mb
    rough = rough * (1.0 - mg - mb) + 0.05 * mg + 0.86 * mb
    metal = metal * (1.0 - mg - mb) + 0.04 * mg + 0.00 * mb
    cc = cc * (1.0 - mg - mb) + 1.00 * mg + 0.02 * mb
    return height, ao, rough, metal, cc


def generate_snakbit1(size=512):
    """Generates SNAKBIT1_N.png, SNAKBIT1_ORM.png, SNAKBIT1_E.png (left body, hood, tailgate, rear cab window)."""
    coords = np.linspace(0.0, 256.0, size, endpoint=False, dtype=np.float32) + (128.0 / size)
    xx, yy = np.meshgrid(coords, coords)

    # Solid gloss paint everywhere: the green fade, the yellow belly band and the airbrushed scales on the cab,
    # fender and hood (x 203..256, y 117..198) are all the same flat paint.
    height, ao, rough, metal, cc, emissive = paint_base(size, 101)

    # Vinyl sponsor decals: Deflecta-Shield strip, small oval badge by the window, the small white logo on the
    # fender, Firestone on the belly band; on the bed side TrailMaster, the contingency patch, Microsoft, Smittybilt,
    # Amoco, MAC Tools and the oval badge; the tailgate's oval emblem (flat, no relief).
    decals = decal_mask(
        size,
        boxes=[
            (150, 73, 171, 82),
            (149, 98, 226, 113),
            (8, 158, 45, 167),
            (127, 149, 160, 159),
            (136, 159, 164, 167),
            (147, 171, 183, 179),
            (184, 166, 201, 182),
            (180, 144, 198, 158),
        ],
        ovals=[(220, 16, 233, 24), (181, 131, 197, 139), (70, 205, 124, 225)],
        polys=[[(4, 57), (85, 50), (86, 59), (4, 66)]],
    )
    height, rough, metal, cc = apply_vinyl(height, rough, metal, cc, decals)

    # Door panel gaps, ahead of and behind the driver side window.
    height, ao = door_seams(height, ao, xx, yy, (144.0, 224.0))

    # Driver side window (x: 151..219, y: 7..45).
    win_outer = poly_mask(size, [(147, 31), (176, 4), (221, 5), (222, 48), (150, 48)])
    win_inner = poly_mask(size, [(153, 33), (179, 9), (216, 9), (217, 43), (155, 43)])
    height, ao, rough, metal, cc = paint_window(height, ao, rough, metal, cc, win_inner, win_outer)

    # Front left wheel well and 4 shocks.
    shocks_fl = [
        (61.5, 4.2, 74.0, 108.0),
        (72.5, 4.6, 72.0, 113.0),
        (83.5, 4.6, 72.0, 113.0),
        (92.5, 3.8, 75.0, 107.0),
    ]
    height, ao, rough, metal, cc = paint_wheel_well_and_shocks(
        height, ao, rough, metal, cc, xx, yy, 82.0, 67.0, 115.0, 60.0, shocks_fl, 72.0, 113.0, 99.0
    )

    # Painted steel roll bar truss (x: 234..256, y: 0..80): two rails and X braces in recessed pockets.
    in_truss = (xx >= 234.0) & (yy <= 80.0)
    mt = box_blur(in_truss.astype(np.float32), 1)
    brush = fbm(size, size, 12, 96, octaves=2, seed=202)
    rail = ((xx <= 237.5) | (xx >= 252.5)) & in_truss
    xbrace_box1 = (xx >= 237.5) & (xx <= 252.5) & (yy >= 7.0) & (yy <= 24.0)
    xbrace_box2 = (xx >= 237.5) & (xx <= 252.5) & (yy >= 55.0) & (yy <= 73.0)
    in_pocket = xbrace_box1 | xbrace_box2
    u1 = (xx - 245.0) / 7.5
    v1 = (yy - 15.5) / 8.5
    v2 = (yy - 64.0) / 9.0
    xbar = (xbrace_box1 & (np.minimum(np.abs(u1 - v1), np.abs(u1 + v1)) < 0.22)) | (
        xbrace_box2 & (np.minimum(np.abs(u1 - v2), np.abs(u1 + v2)) < 0.22)
    )
    truss_h = 0.35 * rail.astype(np.float32) - 0.38 * in_pocket.astype(np.float32) + 0.55 * xbar.astype(np.float32)
    height = height * (1.0 - mt) + truss_h * mt
    rough = rough * (1.0 - mt) + (STEEL[0] + 0.06 * (brush - 0.5)) * mt
    metal = metal * (1.0 - mt) + STEEL[1] * mt
    cc = cc * (1.0 - mt) + STEEL[2] * mt
    ao = ao * (1.0 - mt) + (0.86 - 0.42 * in_pocket.astype(np.float32) + 0.32 * xbar.astype(np.float32)) * mt

    # Left rear bed side (x: 0..202, y: 117..189): the bed rail and the beltline crease.
    bed_rail = np.exp(-((yy - 120.5) / 1.4) ** 2) * (xx <= 202.0)
    beltline = np.exp(-((yy - 165.0) / 1.4) ** 2) * (xx <= 202.0)
    height += bed_rail * 0.25 - beltline * 0.18
    # Rear left wheel well and 4 shocks.
    shocks_rl = [
        (77.5, 3.8, 152.0, 184.0),
        (86.5, 4.5, 150.0, 188.0),
        (97.5, 4.5, 150.0, 188.0),
        (106.5, 3.8, 152.0, 184.0),
    ]
    height, ao, rough, metal, cc = paint_wheel_well_and_shocks(
        height, ao, rough, metal, cc, xx, yy, 88.0, 146.0, 189.0, 64.0, shocks_rl, 150.0, 188.0, 174.0
    )

    # Tailgate (x: 0..202, y: 190..256): top and bottom edges and the side gaps.
    tg_top = np.exp(-((yy - 199.5) / 1.5) ** 2) * (xx <= 202.0)
    tg_bot = np.exp(-((yy - 235.5) / 1.5) ** 2) * (xx <= 202.0)
    tg_seam = (np.exp(-((xx - 17.5) / 1.1) ** 2) + np.exp(-((xx - 185.0) / 1.1) ** 2)) * (yy >= 191.0)
    height += tg_top * 0.26 - tg_bot * 0.20 - tg_seam * 0.32
    ao *= 1.0 - 0.30 * tg_seam

    # Left & Right slatted red taillights (x: 2..15 & 187..201, y: 204..242).
    for tx0, tx1 in [(2.0, 15.0), (187.5, 200.5)]:
        in_tl = (xx >= tx0) & (xx <= tx1) & (yy >= 204.0) & (yy <= 242.0)
        mtl = box_blur(in_tl.astype(np.float32), 1)
        flutes = np.sin(yy * 2.1) * 0.25 + np.sin(xx * 1.4) * 0.12
        height = height * (1.0 - mtl) + (0.24 + flutes) * mtl
        rough = rough * (1.0 - mtl) + 0.08 * mtl
        metal = metal * (1.0 - mtl) + 0.06 * mtl
        cc = cc * (1.0 - mtl) + 1.00 * mtl
        ao = ao * (1.0 - mtl) + 0.95 * mtl
        # Night-only glowing red taillight lenses.
        red_lens = (xx >= tx0 + 1.0) & (xx <= tx1 - 1.0) & (yy >= 205.5) & (yy <= 234.0)
        rev_lens = (xx >= tx0 + 1.0) & (xx <= tx1 - 1.0) & (yy > 234.0) & (yy <= 240.5)
        slat = 0.65 + 0.35 * np.clip(np.sin(yy * 2.1), 0.0, 1.0)
        emissive[red_lens, 0] = np.clip(235.0 * slat[red_lens], 0, 255).astype(np.uint8)
        emissive[red_lens, 1] = np.clip(22.0 * slat[red_lens], 0, 255).astype(np.uint8)
        emissive[red_lens, 2] = np.clip(12.0 * slat[red_lens], 0, 255).astype(np.uint8)
        emissive[red_lens, 3] = 255
        emissive[rev_lens, 0] = 95
        emissive[rev_lens, 1] = 88
        emissive[rev_lens, 2] = 75
        emissive[rev_lens, 3] = 255

    # Bottom-right rear cab window + red marker lamp (x: 203..256, y: 199..256).
    rw_outer = poly_mask(size, [(203, 199), (255, 199), (255, 255), (203, 255)])
    rw_inner = poly_mask(size, [(209, 206), (235, 211), (244, 219), (247, 255), (209, 255)])
    height, ao, rough, metal, cc = paint_window(height, ao, rough, metal, cc, rw_inner, rw_outer)

    # Red side marker lamp (x: 248.5..253, y: 240..254).
    in_mk = (xx >= 248.5) & (xx <= 253.0) & (yy >= 240.0) & (yy <= 254.0)
    emissive[in_mk] = [235, 35, 18, 255]
    rough[in_mk] = 0.08
    cc[in_mk] = 1.0

    save_rgba(os.path.join(MAPS_DIR, "SNAKBIT1_N.png"), height_to_normal(height, strength=2.6, wrap=False))
    save_rgba(os.path.join(MAPS_DIR, "SNAKBIT1_ORM.png"), pack_orm(ao, rough, metal, cc))
    save_rgba(os.path.join(MAPS_DIR, "SNAKBIT1_E.png"), emissive)


def generate_snakbit2(size=512):
    """Generates SNAKBIT2_N.png and SNAKBIT2_ORM.png (right body, eye, nose, windshield, bed cover, lamp block).
    Nothing on this sheet glows: the eye is a red dome and the truck had no headlights."""
    coords = np.linspace(0.0, 256.0, size, endpoint=False, dtype=np.float32) + (128.0 / size)
    xx, yy = np.meshgrid(coords, coords)

    # Solid gloss paint, flat, as on sheet 1: also the painted gill vents (x 231..256, y 53..90) and the nose.
    height, ao, rough, metal, cc, _ = paint_base(size, 303)

    # Vinyl sponsor decals, the mirror of sheet 1's: small oval badge, the small white logo, Firestone,
    # Deflecta-Shield; on the bed side the oval badge, MAC Tools, the contingency patch, Microsoft, Amoco,
    # Smittybilt and TrailMaster.
    decals = decal_mask(
        size,
        boxes=[
            (61, 71, 78, 81),
            (6, 97, 75, 112),
            (5, 143, 25, 156),
            (50, 150, 76, 159),
            (37, 158, 65, 165),
            (2, 166, 19, 182),
            (19, 171, 58, 179),
            (165, 155, 197, 164),
        ],
        ovals=[(1, 16, 13, 23), (6, 130, 23, 138)],
        polys=[[(146, 50), (227, 57), (227, 66), (146, 58)]],
    )
    height, rough, metal, cc = apply_vinyl(height, rough, metal, cc, decals)

    # Door panel gaps, behind and ahead of the passenger side window (the front is to the right on this sheet:
    # the front gap sits just ahead of the front wheel arch, as on sheet 1).
    height, ao = door_seams(height, ao, xx, yy, (10.0, 89.0))

    # Passenger side window (x: 15..80, y: 7..45).
    win_outer = poly_mask(size, [(12, 5), (56, 5), (84, 31), (82, 48), (12, 47)])
    win_inner = poly_mask(size, [(17, 9), (53, 9), (78, 33), (77, 43), (17, 43)])
    height, ao, rough, metal, cc = paint_window(height, ao, rough, metal, cc, win_inner, win_outer)

    # Front right wheel well and 4 shocks.
    shocks_fr = [
        (140.5, 3.8, 75.0, 107.0),
        (149.5, 4.6, 72.0, 113.0),
        (160.5, 4.6, 72.0, 113.0),
        (171.5, 4.2, 74.0, 108.0),
    ]
    height, ao, rough, metal, cc = paint_wheel_well_and_shocks(
        height, ao, rough, metal, cc, xx, yy, 152.0, 67.0, 115.0, 60.0, shocks_fr, 72.0, 113.0, 99.0
    )

    # The eye (x: 231..256, y: 0..52): a glossy red dome, a lens or a painted moulding, with a gentle rim.
    in_eye_box = (xx >= 231.0) & (yy <= 52.0)
    md = box_blur(in_eye_box.astype(np.float32), 1)
    dr = np.sqrt(((xx - 243.5) / 11.0) ** 2 + ((yy - 26.0) / 23.0) ** 2)
    eye_dome = np.sqrt(np.clip(1.0 - dr * dr, 0.0, 1.0)) * 0.22
    rim_bevel = np.exp(-((dr - 0.96) / 0.07) ** 2) * 0.10
    height = height * (1.0 - md) + (eye_dome + rim_bevel) * md
    rough = rough * (1.0 - md) + 0.06 * md
    metal = metal * (1.0 - md) + 0.03 * md
    cc = cc * (1.0 - md) + 1.00 * md

    # The white fang (x: 231..244, y: 91..103): a moulded part in the same gloss paint, gently rounded.
    in_fang = (xx >= 231.0) & (xx <= 244.0) & (yy >= 91.0) & (yy <= 103.0)
    mf = box_blur(in_fang.astype(np.float32), 1)
    fu = (xx - 237.5) / 6.0
    fang_cyl = np.sqrt(np.clip(1.0 - fu * fu, 0.0, 1.0)) * 0.22
    height = height * (1.0 - mf) + fang_cyl * mf

    # Right rear bed side (x: 0..204, y: 117..189).
    bed_rail = np.exp(-((yy - 120.5) / 1.4) ** 2) * (xx <= 204.0)
    beltline = np.exp(-((yy - 165.0) / 1.4) ** 2) * (xx <= 204.0)
    height += bed_rail * 0.25 - beltline * 0.18
    shocks_rr = [
        (97.5, 3.8, 152.0, 184.0),
        (106.5, 4.5, 150.0, 188.0),
        (117.5, 4.5, 150.0, 188.0),
        (126.5, 3.8, 152.0, 184.0),
    ]
    height, ao, rough, metal, cc = paint_wheel_well_and_shocks(
        height, ao, rough, metal, cc, xx, yy, 118.0, 146.0, 189.0, 64.0, shocks_rr, 150.0, 188.0, 174.0
    )

    # Painted steel roll bar strip (x: 205..214, y: 117..179), a round tube.
    in_bar = (xx >= 205.0) & (xx <= 214.0) & (yy >= 117.0) & (yy <= 179.0)
    mb = box_blur(in_bar.astype(np.float32), 1)
    bu = (xx - 209.5) / 4.5
    bar_cyl = np.sqrt(np.clip(1.0 - bu * bu, 0.0, 1.0)) * 0.55
    height = height * (1.0 - mb) + bar_cyl * mb
    rough = rough * (1.0 - mb) + STEEL[0] * mb
    metal = metal * (1.0 - mb) + STEEL[1] * mb
    cc = cc * (1.0 - mb) + STEEL[2] * mb

    # Front windshield half (x: 215..256, y: 117..196).
    ws_outer = poly_mask(size, [(215, 117), (255, 130), (255, 196), (215, 196)])
    ws_inner = poly_mask(size, [(218, 123), (250, 136), (253, 196), (221, 196)])
    height, ao, rough, metal, cc = paint_window(height, ao, rough, metal, cc, ws_inner, ws_outer)

    # Lower-left painted steel tubular V-brace frame (x: 0..161, y: 189..218) with open triangles.
    in_fr = (xx <= 161.0) & (yy >= 189.0) & (yy <= 218.0)
    mfr = box_blur(in_fr.astype(np.float32), 1)
    tri_l = poly_mask(size, [(44, 196), (79, 196), (79, 211)])
    tri_r = poly_mask(size, [(85, 196), (120, 196), (85, 211)])
    cutout = np.clip(tri_l + tri_r, 0.0, 1.0)
    top_rail = np.exp(-((yy - 192.5) / 2.2) ** 2) * 0.35
    fr_h = top_rail - 0.55 * cutout
    height = height * (1.0 - mfr) + fr_h * mfr
    rough = rough * (1.0 - mfr) + (STEEL[0] * (1.0 - cutout) + 0.92 * cutout) * mfr
    metal = metal * (1.0 - mfr) + (STEEL[1] * (1.0 - cutout)) * mfr
    cc = cc * (1.0 - mfr) + STEEL[2] * (1.0 - cutout) * mfr
    ao = ao * (1.0 - mfr) + (0.85 * (1.0 - cutout) + 0.28 * cutout) * mfr

    # Front nose (x: 0..123, y: 219..256): gloss paint around the open mouth, whose dark inside is matte. The
    # mouth's shape is the model's, so it takes no relief.
    mouth_hole = poly_mask(size, [(15, 246), (22, 229), (101, 229), (108, 246)])
    mh = box_blur(mouth_hole, 1)
    ao = ao * (1.0 - mh) + 0.26 * mh
    rough = rough * (1.0 - mh) + 0.92 * mh
    metal = metal * (1.0 - mh) + 0.04 * mh
    cc = cc * (1.0 - mh)

    # Auxiliary lamp block (x: 124..161, y: 219..246): a lamp housing with a glossy lens cover. It does not glow:
    # the real truck had no working headlights.
    in_kc = (xx >= 124.0) & (xx <= 161.0) & (yy >= 219.0) & (yy <= 246.0)
    mkc = box_blur(in_kc.astype(np.float32), 1)
    kr = np.sqrt(((xx - 142.5) / 17.0) ** 2 + ((yy - 232.5) / 13.0) ** 2)
    kc_dome = np.sqrt(np.clip(1.0 - kr * kr, 0.0, 1.0)) * 0.30
    height = height * (1.0 - mkc) + kc_dome * mkc
    rough = rough * (1.0 - mkc) + 0.12 * mkc
    metal = metal * (1.0 - mkc) + 0.04 * mkc
    cc = cc * (1.0 - mkc) + 0.94 * mkc

    # Black grained vinyl tonneau bed cover with chrome perimeter snaps (x: 162..256, y: 197..256).
    in_ton = (xx >= 162.0) & (yy >= 197.0)
    mton = box_blur(in_ton.astype(np.float32), 1)
    leather = fbm(size, size, 96, 96, octaves=3, seed=404)
    ton_h = (leather - 0.5) * 0.24
    # Raised perimeter snap buttons every ~6.2px around all four edges.
    snaps = np.zeros_like(height)
    for sx in np.arange(166.0, 254.0, 6.2):
        for sy in [199.5, 253.5]:
            r2 = (xx - sx) ** 2 + (yy - sy) ** 2
            snaps = np.maximum(snaps, np.clip(1.0 - r2 / 2.6, 0.0, 1.0))
    for sy in np.arange(205.0, 250.0, 6.2):
        for sx in [164.5, 253.5]:
            r2 = (xx - sx) ** 2 + (yy - sy) ** 2
            snaps = np.maximum(snaps, np.clip(1.0 - r2 / 2.6, 0.0, 1.0))
    ton_h += snaps * 0.42
    # Slightly glossier printed zone for the centre script (x: 205..223, y: 203..249).
    in_print = box_blur(((xx >= 204.0) & (xx <= 223.0) & (yy >= 202.0) & (yy <= 250.0)).astype(np.float32), 2)
    ton_rough = 0.82 + (leather - 0.5) * 0.10 - 0.34 * in_print
    ton_rough = ton_rough * (1.0 - snaps) + 0.16 * snaps
    ton_metal = snaps * 0.94
    ton_cc = (0.05 + 0.25 * in_print) * (1.0 - snaps)
    ton_ao = 0.88 - 0.10 * (1.0 - leather)
    height = height * (1.0 - mton) + ton_h * mton
    rough = rough * (1.0 - mton) + ton_rough * mton
    metal = metal * (1.0 - mton) + ton_metal * mton
    cc = cc * (1.0 - mton) + ton_cc * mton
    ao = ao * (1.0 - mton) + ton_ao * mton

    save_rgba(os.path.join(MAPS_DIR, "SNAKBIT2_N.png"), height_to_normal(height, strength=2.6, wrap=False))
    save_rgba(os.path.join(MAPS_DIR, "SNAKBIT2_ORM.png"), pack_orm(ao, rough, metal, cc))


def body_layer(stem, emissive):
    layer = {
        "preset": "automotive-paint",
        "roughness": PAINT[0],
        "metallic": PAINT[1],
        "clearcoat": PAINT[2],
        "clearcoatRoughness": 0.05,
        "normalStrength": 0.92,
        "aoStrength": 0.80,
        "wetRoughness": 0.25,
        "wetDarken": 0.04,
    }
    if emissive:
        layer["emissiveNightOnly"] = True
    layer["autoSynthesize"] = False
    layer["normalMap"] = f"maps/{stem}_N.png"
    layer["ormMap"] = f"maps/{stem}_ORM.png"
    if emissive:
        layer["emissiveMap"] = f"maps/{stem}_E.png"
    return layer


def write_manifest():
    manifest = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Snake Bite Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": (
            "Original clean-room PBR material layer for the stock Snake Bite truck (SNAKEBIT.TRK), as the real 1997 "
            "truck was: solid gloss green and yellow paint under a deep clear coat, its airbrushed scales flat, "
            "vinyl sponsor decals, a glossy red eye dome and a moulded white fang, glossy tinted glass in rubber "
            "gaskets, a painted steel roll bar and frame, matte wheel wells with chrome shocks, a grained black vinyl "
            "bed cover, and night-only tail and marker lamps (no headlights). Its tires and running gear come from "
            "the shared stock packs. Built from math alone; contains no game data."
        ),
        "priority": 25,
        "rules": [
            {
                "name": "Snake Bite body sheet 1 (left side, hood, tailgate, rear cab window)",
                "target": {"scope": "truck-body", "truck": "SNAKEBIT", "texture": "SNAKBIT1"},
                "layer": body_layer("SNAKBIT1", True),
            },
            {
                "name": "Snake Bite body sheet 2 (right side, eye, nose, windshield, bed cover, lamp block)",
                "target": {"scope": "truck-body", "truck": "SNAKEBIT", "texture": "SNAKBIT2"},
                "layer": body_layer("SNAKBIT2", False),
            },
        ],
    }
    with open(os.path.join(OUT_DIR, "pack.json"), "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=2)
        f.write("\n")


def main():
    os.makedirs(MAPS_DIR, exist_ok=True)
    for fn in os.listdir(MAPS_DIR):
        if fn.lower().endswith(".png"):
            os.remove(os.path.join(MAPS_DIR, fn))
    generate_snakbit1(512)
    generate_snakbit2(512)
    write_manifest()
    files = sorted(os.listdir(MAPS_DIR))
    total = sum(os.path.getsize(os.path.join(MAPS_DIR, fn)) for fn in files)
    print(f"Generated {len(files)} clean-room PBR maps ({total / 1024:.1f} KB) + pack.json in {OUT_DIR}")


if __name__ == "__main__":
    main()
