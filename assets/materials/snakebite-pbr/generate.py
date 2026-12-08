#!/usr/bin/env python3
"""Clean-room procedural PBR material map generator for the Snake Bite monster truck.

Generates 100% original tangent-space normal maps (_N.png, OpenGL +Y up), packed
linear ORM+Clearcoat maps (_ORM.png: R=AO, G=Roughness, B=Metallic, A=Clearcoat),
and night-only emissive maps (_E.png) from pure mathematical geometry and surface
procedural noise. Reads zero copyrighted game files or pixels.

Run from this directory:
    python3 generate.py
"""

import json
import math
import os
import numpy as np
from PIL import Image, ImageDraw

OUT_DIR = os.path.dirname(os.path.abspath(__file__))
MAPS_DIR = os.path.join(OUT_DIR, "maps")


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


def reptile_scales(xx, yy, cell_x=14.0, cell_y=11.0, tilt=0.0):
    """Sleek overlapping sculpted fiberglass reptile armor scales (flat plateau with crisp beveled edges)."""
    ux = xx + yy * tilt
    uy = yy
    row = np.floor(uy / cell_y)
    fx = ((ux / cell_x) + 0.5 * (row % 2)) % 1.0 - 0.5
    fy = (uy / cell_y) % 1.0 - 0.5
    # Pointed hexagonal/shield scale footprint with flat sculpted top and crisp edge bevel (not bubbly spheres).
    r = np.sqrt((fx * 2.0) ** 2 + (fy * 1.9 + np.abs(fx) * 0.35) ** 2)
    plateau = smoothstep(1.02, 0.62, r)
    slope = (0.5 - fy) * 0.16 * smoothstep(1.0, 0.75, r)
    height = plateau * 0.34 + slope
    crease = smoothstep(0.98, 0.72, r)
    return height, crease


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

    # Tubular steel chassis cross-frame inside lower arch.
    frame_y = 0.5 * (shock_y0 + shock_y1) + 6.0
    in_frame = in_arch & (np.abs(yy - frame_y) < 3.0) & (np.abs(dx) < 0.72)
    mf = box_blur(in_frame.astype(np.float32), 1)
    cyl_f = np.sqrt(np.clip(1.0 - ((yy - frame_y) / 3.0) ** 2, 0.0, 1.0))
    height += cyl_f * 0.30 * mf
    metal = metal * (1.0 - mf) + 0.72 * mf
    rough = rough * (1.0 - mf) + 0.42 * mf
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
    """Generates SNAKBIT1_N.png, SNAKBIT1_ORM.png, SNAKBIT1_E.png (left body, rear tailgate, rear cab window)."""
    coords = np.linspace(0.0, 256.0, size, endpoint=False, dtype=np.float32) + (128.0 / size)
    xx, yy = np.meshgrid(coords, coords)

    # Base automotive metallic emerald/gold clearcoat paint.
    flake = fbm(size, size, 64, 64, octaves=2, seed=101)
    height = (flake - 0.5) * 0.04
    ao = np.full((size, size), 0.96, dtype=np.float32)
    rough = 0.21 + (flake - 0.5) * 0.04
    metal = 0.34 + (flake - 0.5) * 0.06
    cc = np.full((size, size), 0.94, dtype=np.float32)
    emissive = np.zeros((size, size, 4), dtype=np.uint8)

    # 1. Left side cab/fender sculpted reptile scales (strongest on sculpted mid-body, subtle on hood/decal zones).
    scales_h, scales_c = reptile_scales(xx, yy, cell_x=17.0, cell_y=13.0, tilt=0.14)
    scale_zone = ((xx >= 92.0) & (xx < 233.0) & (yy >= 44.0) & (yy <= 92.0)).astype(np.float32)
    scale_zone += 0.35 * ((xx < 92.0) & (yy >= 34.0) & (yy <= 64.0)).astype(np.float32)
    scale_zone = np.clip(box_blur(scale_zone, 4), 0.0, 1.0)
    height += scales_h * 0.34 * scale_zone
    ao *= 1.0 - 0.16 * (1.0 - scales_c) * scale_zone
    rough += 0.04 * (1.0 - scales_c) * scale_zone

    # Lower gold belly scute vertical ribs (x: 0..233, y: 74..115).
    belly_zone = box_blur(((xx < 233.0) & (yy >= 76.0) & (yy <= 115.0)).astype(np.float32), 2)
    scute_phase = np.abs(((xx / 13.5) % 1.0) - 0.5) * 2.0
    scute_groove = 1.0 - smoothstep(0.75, 1.0, scute_phase)
    height += scute_groove * 0.22 * belly_zone
    metal = metal * (1.0 - belly_zone) + 0.42 * belly_zone
    ao *= 1.0 - 0.14 * (1.0 - scute_groove) * belly_zone

    # Door seam crease (x ~ 142 and x ~ 222).
    door_seam = (np.exp(-((xx - 144.0) / 1.1) ** 2) + np.exp(-((xx - 224.0) / 1.1) ** 2)) * ((yy >= 44.0) & (yy <= 112.0))
    height -= door_seam * 0.35
    ao *= 1.0 - 0.35 * door_seam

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

    # 2. Top-right metallic rollbar/truss bracket (x: 234..256, y: 0..80).
    in_truss = (xx >= 234.0) & (yy <= 80.0)
    mt = box_blur(in_truss.astype(np.float32), 1)
    brush = fbm(size, size, 12, 96, octaves=2, seed=202)
    rail = ((xx <= 237.5) | (xx >= 252.5)) & in_truss
    xbrace_box1 = (xx >= 237.5) & (xx <= 252.5) & (yy >= 7.0) & (yy <= 24.0)
    xbrace_box2 = (xx >= 237.5) & (xx <= 252.5) & (yy >= 55.0) & (yy <= 73.0)
    in_pocket = xbrace_box1 | xbrace_box2
    # X-diagonals inside pockets.
    u1 = (xx - 245.0) / 7.5
    v1 = (yy - 15.5) / 8.5
    v2 = (yy - 64.0) / 9.0
    xbar = (xbrace_box1 & (np.minimum(np.abs(u1 - v1), np.abs(u1 + v1)) < 0.22)) | (
        xbrace_box2 & (np.minimum(np.abs(u1 - v2), np.abs(u1 + v2)) < 0.22)
    )
    truss_h = 0.35 * rail.astype(np.float32) - 0.38 * in_pocket.astype(np.float32) + 0.55 * xbar.astype(np.float32) + (brush - 0.5) * 0.08
    height = height * (1.0 - mt) + truss_h * mt
    metal = metal * (1.0 - mt) + 0.88 * mt
    rough = rough * (1.0 - mt) + (0.26 + 0.14 * (brush - 0.5)) * mt
    cc = cc * (1.0 - mt) + 0.06 * mt
    ao = ao * (1.0 - mt) + (0.86 - 0.42 * in_pocket.astype(np.float32) + 0.32 * xbar.astype(np.float32)) * mt

    # 3. Left rear bed side (x: 0..202, y: 117..189).
    bed_rail = np.exp(-((yy - 120.5) / 1.4) ** 2) * (xx <= 202.0)
    beltline = np.exp(-((yy - 165.0) / 1.4) ** 2) * (xx <= 202.0)
    height += (bed_rail * 0.25 - beltline * 0.18)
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

    # 4. Middle-right sculpted hood/snout reptile plates (x: 203..256, y: 117..198).
    hood_zone = box_blur(((xx >= 203.0) & (yy >= 117.0) & (yy <= 198.0)).astype(np.float32), 2)
    h_sc, h_cr = reptile_scales(xx, yy, cell_x=15.0, cell_y=13.5, tilt=0.04)
    height = height * (1.0 - hood_zone) + (h_sc * 0.42) * hood_zone
    ao = ao * (1.0 - hood_zone) + (0.78 + 0.20 * h_cr) * hood_zone
    rough = rough * (1.0 - hood_zone) + (0.21 + 0.08 * (1.0 - h_cr)) * hood_zone
    metal = metal * (1.0 - hood_zone) + 0.34 * hood_zone
    cc = cc * (1.0 - hood_zone) + 0.94 * hood_zone

    # 5. Tailgate (x: 0..202, y: 190..256).
    tg_top = np.exp(-((yy - 199.5) / 1.5) ** 2) * (xx <= 202.0)
    tg_bot = np.exp(-((yy - 235.5) / 1.5) ** 2) * (xx <= 202.0)
    tg_seam = (np.exp(-((xx - 17.5) / 1.1) ** 2) + np.exp(-((xx - 185.0) / 1.1) ** 2)) * (yy >= 191.0)
    height += tg_top * 0.26 - tg_bot * 0.20 - tg_seam * 0.32
    ao *= 1.0 - 0.30 * tg_seam

    # Tailgate Ford oval badge (cx: 97, cy: 215, rx: 27, ry: 10).
    oval_r = np.sqrt(((xx - 97.0) / 27.0) ** 2 + ((yy - 215.0) / 10.0) ** 2)
    in_badge = smoothstep(1.04, 0.92, oval_r)
    badge_ring = smoothstep(1.05, 0.98, oval_r) * smoothstep(0.84, 0.92, oval_r)
    height += in_badge * (0.28 + 0.18 * np.sqrt(np.clip(1.0 - oval_r * oval_r, 0.0, 1.0)))
    rough = rough * (1.0 - in_badge) + 0.08 * in_badge
    cc = cc * (1.0 - in_badge) + 1.0 * in_badge
    metal = metal * (1.0 - badge_ring) + 0.95 * badge_ring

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

    # 6. Bottom-right rear cab window + red marker lamp (x: 203..256, y: 199..256).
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
    """Generates SNAKBIT2_N.png, SNAKBIT2_ORM.png, SNAKBIT2_E.png (right body, front nose, windshield, tonneau, KC lamps)."""
    coords = np.linspace(0.0, 256.0, size, endpoint=False, dtype=np.float32) + (128.0 / size)
    xx, yy = np.meshgrid(coords, coords)

    flake = fbm(size, size, 64, 64, octaves=2, seed=303)
    height = (flake - 0.5) * 0.04
    ao = np.full((size, size), 0.96, dtype=np.float32)
    rough = 0.21 + (flake - 0.5) * 0.04
    metal = 0.34 + (flake - 0.5) * 0.06
    cc = np.full((size, size), 0.94, dtype=np.float32)
    emissive = np.zeros((size, size, 4), dtype=np.uint8)

    # 1. Right side cab/fender sculpted reptile scales (mirror of left side).
    scales_h, scales_c = reptile_scales(xx, yy, cell_x=17.0, cell_y=13.0, tilt=-0.14)
    scale_zone = ((xx <= 140.0) & (yy >= 44.0) & (yy <= 92.0)).astype(np.float32)
    scale_zone += 0.35 * ((xx > 140.0) & (xx <= 230.0) & (yy >= 34.0) & (yy <= 64.0)).astype(np.float32)
    scale_zone = np.clip(box_blur(scale_zone, 4), 0.0, 1.0)
    height += scales_h * 0.34 * scale_zone
    ao *= 1.0 - 0.16 * (1.0 - scales_c) * scale_zone
    rough += 0.04 * (1.0 - scales_c) * scale_zone

    # Lower gold belly scutes (x: 0..230, y: 76..115).
    belly_zone = box_blur(((xx <= 230.0) & (yy >= 76.0) & (yy <= 115.0)).astype(np.float32), 2)
    scute_phase = np.abs(((xx / 13.5) % 1.0) - 0.5) * 2.0
    scute_groove = 1.0 - smoothstep(0.75, 1.0, scute_phase)
    height += scute_groove * 0.22 * belly_zone
    metal = metal * (1.0 - belly_zone) + 0.42 * belly_zone
    ao *= 1.0 - 0.14 * (1.0 - scute_groove) * belly_zone

    # Door seam crease (x ~ 112 and x ~ 14).
    door_seam = (np.exp(-((xx - 112.0) / 1.1) ** 2) + np.exp(-((xx - 14.0) / 1.1) ** 2)) * ((yy >= 44.0) & (yy <= 112.0))
    height -= door_seam * 0.35
    ao *= 1.0 - 0.35 * door_seam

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

    # 2. Top-right sculpted red reptile eye jewel (x: 231..256, y: 0..52).
    in_eye_box = (xx >= 231.0) & (yy <= 52.0)
    md = box_blur(in_eye_box.astype(np.float32), 1)
    dr = np.sqrt(((xx - 243.5) / 11.0) ** 2 + ((yy - 26.0) / 23.0) ** 2)
    eye_dome = np.sqrt(np.clip(1.0 - dr * dr, 0.0, 1.0)) * 0.45
    rim_bevel = np.exp(-((dr - 0.96) / 0.07) ** 2) * 0.28
    height = height * (1.0 - md) + (eye_dome + rim_bevel) * md
    metal = metal * (1.0 - md) + 0.15 * md
    rough = rough * (1.0 - md) + 0.05 * md
    cc = cc * (1.0 - md) + 1.00 * md
    # Subtle crimson glint on Snake Bite's eyes at Dusk/Night.
    eye_glow = smoothstep(0.95, 0.20, dr) * in_eye_box
    emissive[in_eye_box, 0] = np.clip(190.0 * eye_glow[in_eye_box], 0, 255).astype(np.uint8)
    emissive[in_eye_box, 1] = np.clip(18.0 * eye_glow[in_eye_box], 0, 255).astype(np.uint8)
    emissive[in_eye_box, 2] = np.clip(10.0 * eye_glow[in_eye_box], 0, 255).astype(np.uint8)
    emissive[in_eye_box, 3] = 255

    # Upper-right gill vents (x: 231..256, y: 53..90).
    in_gill = (xx >= 231.0) & (yy >= 53.0) & (yy <= 90.0)
    slits = np.zeros_like(height)
    for gy in [60.0, 67.0, 74.0, 81.0]:
        slits += np.exp(-((yy - gy) / 1.3) ** 2) * ((xx >= 236.0) & (xx <= 248.0))
    height -= slits * 0.40 * in_gill
    ao *= 1.0 - 0.45 * np.clip(slits, 0.0, 1.0) * in_gill

    # White snake fang (x: 231..244, y: 91..103).
    in_fang = (xx >= 231.0) & (xx <= 244.0) & (yy >= 91.0) & (yy <= 103.0)
    mf = box_blur(in_fang.astype(np.float32), 1)
    fu = (xx - 237.5) / 6.0
    fang_cyl = np.sqrt(np.clip(1.0 - fu * fu, 0.0, 1.0)) * 0.45
    height = height * (1.0 - mf) + fang_cyl * mf
    rough = rough * (1.0 - mf) + 0.14 * mf
    metal = metal * (1.0 - mf)
    cc = cc * (1.0 - mf) + 0.92 * mf

    # 3. Right rear bed side (x: 0..204, y: 117..189).
    bed_rail = np.exp(-((yy - 120.5) / 1.4) ** 2) * (xx <= 204.0)
    beltline = np.exp(-((yy - 165.0) / 1.4) ** 2) * (xx <= 204.0)
    height += (bed_rail * 0.25 - beltline * 0.18)
    shocks_rr = [
        (97.5, 3.8, 152.0, 184.0),
        (106.5, 4.5, 150.0, 188.0),
        (117.5, 4.5, 150.0, 188.0),
        (126.5, 3.8, 152.0, 184.0),
    ]
    height, ao, rough, metal, cc = paint_wheel_well_and_shocks(
        height, ao, rough, metal, cc, xx, yy, 118.0, 146.0, 189.0, 64.0, shocks_rr, 150.0, 188.0, 174.0
    )

    # 4. Chrome rollbar / truss strip (x: 205..214, y: 117..179).
    in_bar = (xx >= 205.0) & (xx <= 214.0) & (yy >= 117.0) & (yy <= 179.0)
    mb = box_blur(in_bar.astype(np.float32), 1)
    bu = (xx - 209.5) / 4.5
    bar_cyl = np.sqrt(np.clip(1.0 - bu * bu, 0.0, 1.0)) * 0.55
    height = height * (1.0 - mb) + bar_cyl * mb
    metal = metal * (1.0 - mb) + 0.94 * mb
    rough = rough * (1.0 - mb) + 0.16 * mb
    cc = cc * (1.0 - mb)

    # 5. Front windshield half (x: 215..256, y: 117..196).
    ws_outer = poly_mask(size, [(215, 117), (255, 130), (255, 196), (215, 196)])
    ws_inner = poly_mask(size, [(218, 123), (250, 136), (253, 196), (221, 196)])
    height, ao, rough, metal, cc = paint_window(height, ao, rough, metal, cc, ws_inner, ws_outer)

    # 6. Lower-left gunmetal tubular V-brace frame (x: 0..161, y: 189..218).
    in_fr = (xx <= 161.0) & (yy >= 189.0) & (yy <= 218.0)
    mfr = box_blur(in_fr.astype(np.float32), 1)
    tri_l = poly_mask(size, [(44, 196), (79, 196), (79, 211)])
    tri_r = poly_mask(size, [(85, 196), (120, 196), (85, 211)])
    cutout = np.clip(tri_l + tri_r, 0.0, 1.0)
    top_rail = np.exp(-((yy - 192.5) / 2.2) ** 2) * 0.35
    fr_h = top_rail - 0.55 * cutout
    height = height * (1.0 - mfr) + fr_h * mfr
    metal = metal * (1.0 - mfr) + (0.68 * (1.0 - cutout)) * mfr
    rough = rough * (1.0 - mfr) + (0.38 * (1.0 - cutout) + 0.92 * cutout) * mfr
    ao = ao * (1.0 - mfr) + (0.85 * (1.0 - cutout) + 0.28 * cutout) * mfr
    cc = cc * (1.0 - mfr) + 0.08 * (1.0 - cutout) * mfr

    # 7. Front nose & open black snake mouth (x: 0..123, y: 219..256).
    in_nose = (xx <= 123.0) & (yy >= 219.0)
    mn = box_blur(in_nose.astype(np.float32), 1)
    n_sc, n_cr = reptile_scales(xx, yy, cell_x=12.0, cell_y=10.0, tilt=0.0)
    mouth_hole = poly_mask(size, [(15, 246), (22, 229), (101, 229), (108, 246)])
    mh = box_blur(mouth_hole, 1)
    # Fine honeycomb grille texture inside the mouth cavity.
    mesh_pat = (np.sin(xx * 2.4) * np.sin(yy * 2.4)) * 0.14
    nose_h = (n_sc * 0.45) * (1.0 - mh) + (-0.50 + mesh_pat) * mh
    height = height * (1.0 - mn) + nose_h * mn
    ao = ao * (1.0 - mn) + ((0.76 + 0.22 * n_cr) * (1.0 - mh) + 0.26 * mh) * mn
    rough = rough * (1.0 - mn) + (0.24 * (1.0 - mh) + 0.92 * mh) * mn
    metal = metal * (1.0 - mn) + (0.38 * (1.0 - mh) + 0.04 * mh) * mn
    cc = cc * (1.0 - mn) + (0.94 * (1.0 - mh)) * mn

    # 8. KC HiLiTES auxiliary roof/bumper lamps (x: 124..161, y: 219..246).
    in_kc = (xx >= 124.0) & (xx <= 161.0) & (yy >= 219.0) & (yy <= 246.0)
    mkc = box_blur(in_kc.astype(np.float32), 1)
    kr = np.sqrt(((xx - 142.5) / 17.0) ** 2 + ((yy - 232.5) / 13.0) ** 2)
    kc_dome = np.sqrt(np.clip(1.0 - kr * kr, 0.0, 1.0)) * 0.30
    height = height * (1.0 - mkc) + kc_dome * mkc
    rough = rough * (1.0 - mkc) + 0.12 * mkc
    metal = metal * (1.0 - mkc) + 0.04 * mkc
    cc = cc * (1.0 - mkc) + 0.94 * mkc
    # Warm halogen glow at Dusk/Night.
    kc_glow = smoothstep(1.05, 0.15, kr) * in_kc
    emissive[in_kc, 0] = np.clip(245.0 * kc_glow[in_kc], 0, 255).astype(np.uint8)
    emissive[in_kc, 1] = np.clip(218.0 * kc_glow[in_kc], 0, 255).astype(np.uint8)
    emissive[in_kc, 2] = np.clip(155.0 * kc_glow[in_kc], 0, 255).astype(np.uint8)
    emissive[in_kc, 3] = 255

    # 9. Black grained vinyl tonneau bed cover with chrome perimeter snaps (x: 162..256, y: 197..256).
    in_ton = (xx >= 162.0) & (yy >= 197.0)
    mton = box_blur(in_ton.astype(np.float32), 1)
    leather = fbm(size, size, 96, 96, octaves=3, seed=404)
    # Corner fabric tension folds + leather pebble grain.
    ton_h = (leather - 0.5) * 0.24
    # Raised perimeter snap buttons every ~6.5px around all four edges.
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
    # Slightly glossier vinyl print zone for center Ford script (x: 205..223, y: 203..249).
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
    save_rgba(os.path.join(MAPS_DIR, "SNAKBIT2_E.png"), emissive)


def generate_tires(size=256):
    """Generates clean-room PBR maps for 16GRYL1 (chevron tread), 16GRYL2 (alloy wheel + bead), 16GRYL3 (sidewall)."""
    u = np.linspace(0.0, 1.0, size, endpoint=False, dtype=np.float32) + (0.5 / size)
    uu, vv = np.meshgrid(u, u)
    grain = fbm(size, size, 48, 48, octaves=3, seed=505)

    # 16GRYL1: Deep V-chevron monster truck terra-tire tread (4 repeating chevrons along V).
    # Symmetric V pointing downward with alternating staggered lug tips at center.
    side_dist = np.abs(uu - 0.5)
    chevron_phase = (vv * 4.0 + side_dist * 2.2) % 1.0
    lug = smoothstep(0.14, 0.28, chevron_phase) * smoothstep(0.86, 0.72, chevron_phase)
    # Narrow center gap between left and right chevron halves.
    center_gap = smoothstep(0.015, 0.055, side_dist)
    lug *= 0.35 + 0.65 * center_gap
    tread_h = lug * 0.92 + (grain - 0.5) * 0.14
    tread_ao = 0.36 + 0.62 * lug
    tread_rough = 0.95 - 0.13 * lug + (grain - 0.5) * 0.06
    tread_metal = np.zeros_like(tread_h)
    tread_cc = np.zeros_like(tread_h)
    save_rgba(os.path.join(MAPS_DIR, "16GRYL1_N.png"), height_to_normal(tread_h, strength=5.0, wrap=True))
    save_rgba(os.path.join(MAPS_DIR, "16GRYL1_ORM.png"), pack_orm(tread_ao, tread_rough, tread_metal, tread_cc))

    # 16GRYL2: Sculpted 5-spoke turbine alloy wheel + chrome planetary hex hub + matte rubber outer bead.
    dx = uu - 0.5
    dy = vv - 0.5
    r = np.sqrt(dx * dx + dy * dy)
    ang = np.arctan2(dy, dx)

    in_rim = smoothstep(0.40, 0.37, r)
    in_hub = smoothstep(0.175, 0.155, r)
    # 5 curved turbine vent cutouts in r in [0.22, 0.35].
    swirl_ang = ang + (r - 0.22) * 3.8
    spoke_wave = np.cos(swirl_ang * 5.0)
    vent_radial = smoothstep(0.20, 0.23, r) * smoothstep(0.36, 0.33, r)
    vent = smoothstep(0.18, 0.45, -spoke_wave) * vent_radial

    # Dish curvature + raised outer rim flange + recessed vents + raised planetary hex ring + 6 lug bolts.
    flange = np.exp(-((r - 0.375) / 0.018) ** 2) * 0.38
    dish = (0.35 * smoothstep(0.17, 0.37, r)) * in_rim
    hex_r = r * np.cos((ang % (math.pi / 3.0)) - math.pi / 6.0)
    hex_ring = np.exp(-((hex_r - 0.105) / 0.014) ** 2) * 0.42
    center_cap = smoothstep(0.068, 0.052, r) * 0.32
    bolts = np.zeros_like(r)
    for k in range(6):
        ba = k * (math.pi / 3.0) + math.pi / 6.0
        bx = 0.5 + 0.088 * math.cos(ba)
        by = 0.5 + 0.088 * math.sin(ba)
        br2 = (uu - bx) ** 2 + (vv - by) ** 2
        bolts = np.maximum(bolts, np.clip(1.0 - br2 / (0.016 ** 2), 0.0, 1.0))

    wheel_h = (
        (grain - 0.5) * 0.10 * (1.0 - in_rim)
        + flange
        + dish * (1.0 - vent)
        - 0.65 * vent
        + hex_ring
        + center_cap
        + bolts * 0.40
    )
    # Rubber outer ring vs brushed satin alloy wheel vs chrome center hub (tuned to read cleanly inside wheel arches).
    wheel_metal = np.clip(0.76 * in_rim * (1.0 - vent) + 0.16 * in_hub, 0.0, 0.92)
    wheel_rough = (
        0.87 * (1.0 - in_rim)
        + (0.26 + 0.05 * (grain - 0.5)) * in_rim * (1.0 - in_hub) * (1.0 - vent)
        + 0.16 * in_hub
        + 0.88 * vent
    )
    wheel_ao = np.clip(0.95 * (1.0 - vent) + 0.32 * vent - 0.14 * np.exp(-((r - 0.168) / 0.015) ** 2), 0.28, 1.0)
    wheel_cc = 0.24 * in_rim * (1.0 - vent)
    save_rgba(os.path.join(MAPS_DIR, "16GRYL2_N.png"), height_to_normal(wheel_h, strength=4.2, wrap=False))
    save_rgba(os.path.join(MAPS_DIR, "16GRYL2_ORM.png"), pack_orm(wheel_ao, wheel_rough, wheel_metal, wheel_cc))

    # 16GRYL3: Molded rubber tire sidewall with raised shoulder ring + metallic rim barrel strip on right edge (u >= 0.91).
    in_strip = smoothstep(0.90, 0.92, uu)
    r_sw = np.sqrt((uu / 0.91 - 0.5) ** 2 + (vv - 0.5) ** 2)
    rib = np.exp(-((r_sw - 0.29) / 0.032) ** 2) * 0.38 + np.exp(-((r_sw - 0.44) / 0.035) ** 2) * 0.25
    radial_sipes = np.sin(np.arctan2(vv - 0.5, uu / 0.91 - 0.5) * 36.0) * 0.06 * smoothstep(0.32, 0.44, r_sw)
    sw_h = ((rib + radial_sipes + (grain - 0.5) * 0.14) * (1.0 - in_strip)) + (grain - 0.5) * 0.06 * in_strip
    sw_ao = (0.76 + 0.20 * smoothstep(0.22, 0.34, r_sw)) * (1.0 - in_strip) + 0.90 * in_strip
    sw_rough = (0.87 + (grain - 0.5) * 0.06) * (1.0 - in_strip) + 0.24 * in_strip
    sw_metal = 0.90 * in_strip
    sw_cc = np.zeros_like(sw_h)
    save_rgba(os.path.join(MAPS_DIR, "16GRYL3_N.png"), height_to_normal(sw_h, strength=3.4, wrap=False))
    save_rgba(os.path.join(MAPS_DIR, "16GRYL3_ORM.png"), pack_orm(sw_ao, sw_rough, sw_metal, sw_cc))


def generate_running_gear(size=256):
    """Generates clean-room PBR maps for NEWAXLE, BARDRV, SHOCK2, and AXLEBAR2."""
    u = np.linspace(0.0, 1.0, size, endpoint=False, dtype=np.float32) + (0.5 / size)
    uu, vv = np.meshgrid(u, u)
    cast = fbm(size, size, 40, 40, octaves=3, seed=606)

    # NEWAXLE: Cast-iron differential pumpkin + twin horizontal axle tubes + differential cover bolts.
    dr = np.sqrt(((uu - 0.5) / 0.13) ** 2 + ((vv - 0.5) / 0.36) ** 2)
    pumpkin = np.sqrt(np.clip(1.0 - dr * dr, 0.0, 1.0)) * 0.85
    tube_u = np.sqrt(np.clip(1.0 - ((vv - 0.36) / 0.08) ** 2, 0.0, 1.0)) * 0.45
    tube_l = np.sqrt(np.clip(1.0 - ((vv - 0.64) / 0.08) ** 2, 0.0, 1.0)) * 0.45
    bolts = np.zeros_like(dr)
    for k in range(10):
        a = k * (2.0 * math.pi / 10.0)
        bx = 0.5 + 0.105 * math.cos(a)
        by = 0.5 + 0.29 * math.sin(a)
        bolts = np.maximum(bolts, np.clip(1.0 - ((uu - bx) ** 2 + (vv - by) ** 2) / (0.014 ** 2), 0.0, 1.0))
    axle_h = np.maximum(pumpkin, np.maximum(tube_u, tube_l)) + bolts * 0.25 + (cast - 0.5) * 0.12
    axle_ao = 0.55 + 0.42 * np.clip(axle_h, 0.0, 1.0)
    axle_rough = 0.38 + (cast - 0.5) * 0.16
    axle_metal = np.full((size, size), 0.82, dtype=np.float32)
    axle_cc = np.full((size, size), 0.12, dtype=np.float32)
    save_rgba(os.path.join(MAPS_DIR, "NEWAXLE_N.png"), height_to_normal(axle_h, strength=3.2, wrap=False))
    save_rgba(os.path.join(MAPS_DIR, "NEWAXLE_ORM.png"), pack_orm(axle_ao, axle_rough, axle_metal, axle_cc))

    # BARDRV: Heavy steel driveshaft with lathe-turned micro-grooves and oil/grime roughness variation.
    grime = fbm(size, size, 10, 10, octaves=3, seed=707)
    lathe = np.sin(vv * 180.0) * 0.05
    drv_h = lathe + (cast - 0.5) * 0.12
    drv_ao = 0.72 + 0.24 * (1.0 - grime)
    drv_rough = 0.28 + 0.42 * grime
    drv_metal = 0.86 - 0.32 * grime
    drv_cc = np.full((size, size), 0.06, dtype=np.float32)
    save_rgba(os.path.join(MAPS_DIR, "BARDRV_N.png"), height_to_normal(drv_h, strength=2.6, wrap=True))
    save_rgba(os.path.join(MAPS_DIR, "BARDRV_ORM.png"), pack_orm(drv_ao, drv_rough, drv_metal, drv_cc))

    # SHOCK2: Mirror-polished chrome hydraulic shock cylinder with bottom collar rings.
    cyl = np.sqrt(np.clip(1.0 - ((uu - 0.5) * 1.9) ** 2, 0.0, 1.0)) * 0.65
    collar = np.exp(-((vv - 0.90) / 0.025) ** 2) * 0.30
    sh_h = cyl + collar + (fbm(size, size, 8, 64, octaves=2, seed=808) - 0.5) * 0.02
    sh_ao = 0.75 + 0.25 * cyl
    sh_rough = np.where(vv > 0.92, 0.48, 0.11).astype(np.float32)
    sh_metal = np.where(vv > 0.92, 0.60, 0.97).astype(np.float32)
    sh_cc = np.zeros_like(sh_h)
    save_rgba(os.path.join(MAPS_DIR, "SHOCK2_N.png"), height_to_normal(sh_h, strength=2.4, wrap=False))
    save_rgba(os.path.join(MAPS_DIR, "SHOCK2_ORM.png"), pack_orm(sh_ao, sh_rough, sh_metal, sh_cc))

    # AXLEBAR2: Brushed tubular steel 4-link suspension bar.
    streak = fbm(size, size, 12, 72, octaves=2, seed=909)
    bar_cyl = np.sqrt(np.clip(1.0 - ((uu - 0.5) * 1.85) ** 2, 0.0, 1.0)) * 0.55
    bar_h = bar_cyl + (streak - 0.5) * 0.06
    bar_ao = 0.72 + 0.26 * bar_cyl
    bar_rough = 0.25 + (streak - 0.5) * 0.08
    bar_metal = np.full((size, size), 0.90, dtype=np.float32)
    bar_cc = np.full((size, size), 0.08, dtype=np.float32)
    save_rgba(os.path.join(MAPS_DIR, "AXLEBAR2_N.png"), height_to_normal(bar_h, strength=2.4, wrap=False))
    save_rgba(os.path.join(MAPS_DIR, "AXLEBAR2_ORM.png"), pack_orm(bar_ao, bar_rough, bar_metal, bar_cc))


def write_manifest():
    manifest = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Snake Bite Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": (
            "100% original clean-room PBR material layer for the stock Snake Bite truck "
            "(SNAKEBIT.TRK): sculpted 3D reptile scales, emerald/gold metallic clearcoat paint, "
            "glossy tinted glass with rubber gaskets, matte wheel wells with chrome coilover shocks, "
            "grained black vinyl tonneau cover with chrome snaps, glowing night-only taillights and KC lamps, "
            "deep chevron rubber tires, machined turbine alloy wheels, and chrome/steel running gear. "
            "Contains zero copyrighted game data."
        ),
        "priority": 25,
        "rules": [
            {
                "name": "Snake Bite body sheet 1 (left side, hood scales, tailgate, rear cab window)",
                "target": {"scope": "truck-body", "truck": "SNAKEBIT", "texture": "SNAKBIT1"},
                "layer": {
                    "preset": "automotive-paint",
                    "roughness": 0.22,
                    "metallic": 0.34,
                    "clearcoat": 0.94,
                    "clearcoatRoughness": 0.05,
                    "normalStrength": 0.92,
                    "aoStrength": 0.80,
                    "wetRoughness": 0.25,
                    "wetDarken": 0.04,
                    "emissiveNightOnly": True,
                    "autoSynthesize": False,
                    "normalMap": "maps/SNAKBIT1_N.png",
                    "ormMap": "maps/SNAKBIT1_ORM.png",
                    "emissiveMap": "maps/SNAKBIT1_E.png",
                },
            },
            {
                "name": "Snake Bite body sheet 2 (right side, nose, windshield, tonneau, KC lamps)",
                "target": {"scope": "truck-body", "truck": "SNAKEBIT", "texture": "SNAKBIT2"},
                "layer": {
                    "preset": "automotive-paint",
                    "roughness": 0.22,
                    "metallic": 0.34,
                    "clearcoat": 0.94,
                    "clearcoatRoughness": 0.05,
                    "normalStrength": 0.92,
                    "aoStrength": 0.80,
                    "wetRoughness": 0.25,
                    "wetDarken": 0.04,
                    "emissiveNightOnly": True,
                    "autoSynthesize": False,
                    "normalMap": "maps/SNAKBIT2_N.png",
                    "ormMap": "maps/SNAKBIT2_ORM.png",
                    "emissiveMap": "maps/SNAKBIT2_E.png",
                },
            },
            {
                "name": "Snake Bite chevron rubber tire tread",
                "target": {"scope": "truck-tire", "truck": "SNAKEBIT", "texture": "16GRYL1"},
                "layer": {
                    "preset": "rubber",
                    "roughness": 0.88,
                    "metallic": 0.0,
                    "clearcoat": 0.0,
                    "normalStrength": 1.35,
                    "aoStrength": 0.90,
                    "wetRoughness": 0.42,
                    "wetDarken": 0.18,
                    "autoSynthesize": False,
                    "normalMap": "maps/16GRYL1_N.png",
                    "ormMap": "maps/16GRYL1_ORM.png",
                },
            },
            {
                "name": "Snake Bite turbine alloy wheel rim and chrome planetary hub",
                "target": {"scope": "truck-tire", "truck": "SNAKEBIT", "texture": "16GRYL2"},
                "layer": {
                    "preset": "brushed-metal",
                    "roughness": 0.22,
                    "metallic": 0.92,
                    "clearcoat": 0.12,
                    "normalStrength": 1.25,
                    "aoStrength": 0.88,
                    "wetRoughness": 0.40,
                    "wetDarken": 0.05,
                    "autoSynthesize": False,
                    "normalMap": "maps/16GRYL2_N.png",
                    "ormMap": "maps/16GRYL2_ORM.png",
                },
            },
            {
                "name": "Snake Bite molded rubber tire sidewall",
                "target": {"scope": "truck-tire", "truck": "SNAKEBIT", "texture": "16GRYL3"},
                "layer": {
                    "preset": "rubber",
                    "roughness": 0.86,
                    "metallic": 0.0,
                    "clearcoat": 0.0,
                    "normalStrength": 1.15,
                    "aoStrength": 0.80,
                    "wetRoughness": 0.46,
                    "wetDarken": 0.16,
                    "autoSynthesize": False,
                    "normalMap": "maps/16GRYL3_N.png",
                    "ormMap": "maps/16GRYL3_ORM.png",
                },
            },
            {
                "name": "Snake Bite cast-iron and steel differential axle",
                "target": {"scope": "truck-axle", "truck": "SNAKEBIT", "texture": "NEWAXLE"},
                "layer": {
                    "preset": "brushed-metal",
                    "roughness": 0.38,
                    "metallic": 0.82,
                    "clearcoat": 0.12,
                    "normalStrength": 1.10,
                    "aoStrength": 0.85,
                    "autoSynthesize": False,
                    "normalMap": "maps/NEWAXLE_N.png",
                    "ormMap": "maps/NEWAXLE_ORM.png",
                },
            },
            {
                "name": "Snake Bite steel driveshaft",
                "target": {"scope": "truck-driveshaft", "truck": "SNAKEBIT", "texture": "BARDRV"},
                "layer": {
                    "preset": "brushed-metal",
                    "roughness": 0.42,
                    "metallic": 0.78,
                    "clearcoat": 0.06,
                    "normalStrength": 0.95,
                    "aoStrength": 0.80,
                    "autoSynthesize": False,
                    "normalMap": "maps/BARDRV_N.png",
                    "ormMap": "maps/BARDRV_ORM.png",
                },
            },
            {
                "name": "Snake Bite chrome hydraulic shock absorbers",
                "target": {"scope": "truck-suspension", "truck": "SNAKEBIT", "texture": "SHOCK2"},
                "layer": {
                    "preset": "chrome",
                    "roughness": 0.12,
                    "metallic": 0.97,
                    "clearcoat": 0.0,
                    "normalStrength": 1.0,
                    "aoStrength": 0.75,
                    "autoSynthesize": False,
                    "normalMap": "maps/SHOCK2_N.png",
                    "ormMap": "maps/SHOCK2_ORM.png",
                },
            },
            {
                "name": "Snake Bite brushed tubular steel 4-link axle bars",
                "target": {"scope": "truck-suspension", "truck": "SNAKEBIT", "texture": "AXLEBAR2"},
                "layer": {
                    "preset": "brushed-metal",
                    "roughness": 0.25,
                    "metallic": 0.90,
                    "clearcoat": 0.08,
                    "normalStrength": 1.0,
                    "aoStrength": 0.75,
                    "autoSynthesize": False,
                    "normalMap": "maps/AXLEBAR2_N.png",
                    "ormMap": "maps/AXLEBAR2_ORM.png",
                },
            },
        ],
    }
    with open(os.path.join(OUT_DIR, "pack.json"), "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=2)
        f.write("\n")


def main():
    os.makedirs(MAPS_DIR, exist_ok=True)
    generate_snakbit1(512)
    generate_snakbit2(512)
    generate_tires(256)
    generate_running_gear(256)
    write_manifest()
    files = sorted(os.listdir(MAPS_DIR))
    total = sum(os.path.getsize(os.path.join(MAPS_DIR, fn)) for fn in files)
    print(f"Generated {len(files)} clean-room PBR maps ({total / 1024:.1f} KB) + pack.json in {OUT_DIR}")


if __name__ == "__main__":
    main()
