#!/usr/bin/env python3
"""Shared helpers for the clean-room PBR material packs in this folder (docs/PBR_MATERIALS.md).

Every map is built from math and seeded noise alone: nothing here reads a game file. A pack's own `generate.py`
imports this module:

    import os, sys
    sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    import pbrgen as pg

Conventions (the same as assets/materials/snakebite-pbr/generate.py):
- Coordinates are given in the stock texture's own pixels (`ref`, 256 for a 256x256 sheet, 64 for a 64x64 tile)
  with (0, 0) at the top left, whatever the size of the map being made.
- `_N.png`: OpenGL tangent-space normal, RGBA8, +X right, +Y up, +Z out. Image rows grow downward, so a height
  rising downward (dH/dy > 0) gives ny = +dH/dy, and a height rising rightward gives nx = -dH/dx.
- `_ORM.png`: linear RGBA8, R = ambient occlusion, G = roughness, B = metallic, A = clearcoat.
- `_E.png`: sRGB RGB emissive, black where nothing glows.

Check a pack folder (the checks of omc-assets `every_built_in_pack_is_sound`, plus the size budget; a terrain rule's
maps are square, and every map a rule names as its `normalMap` is checked as a normal whatever its name):

    python3 assets/materials/pbrgen.py check assets/materials/<pack>
"""

import json
import os
import sys

import numpy as np
from PIL import Image, ImageDraw

# ---------------------------------------------------------------------------------------------------------------------
# Fields and masks


def grid(size, ref=256, height=None, ref_h=None):
    """Pixel-centre coordinates (xx, yy) of a `size` map, in the stock texture's pixels (`ref` wide)."""
    h = height or size
    rh = ref_h or ref * h / size
    xs = (np.arange(size, dtype=np.float32) + 0.5) * (ref / size)
    ys = (np.arange(h, dtype=np.float32) + 0.5) * (rh / h)
    return np.meshgrid(xs, ys)


def smoothstep(e0, e1, x):
    if e0 == e1:
        return (np.asarray(x) >= e0).astype(np.float32)
    t = np.clip((x - e0) / (e1 - e0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def value_noise(w, h, cells_x, cells_y, seed=0):
    """Smooth value noise in [0, 1] that tiles across the map's edges."""
    rng = np.random.default_rng(seed)
    gw, gh = max(2, int(round(cells_x))), max(2, int(round(cells_y)))
    g = rng.random((gh, gw), dtype=np.float32)
    x = np.linspace(0.0, gw, w, endpoint=False, dtype=np.float32)
    y = np.linspace(0.0, gh, h, endpoint=False, dtype=np.float32)
    xx, yy = np.meshgrid(x, y)
    x0, y0 = np.floor(xx).astype(np.int32), np.floor(yy).astype(np.int32)
    tx, ty = xx - x0, yy - y0
    tx, ty = tx * tx * (3 - 2 * tx), ty * ty * (3 - 2 * ty)
    x0, y0 = x0 % gw, y0 % gh
    x1, y1 = (x0 + 1) % gw, (y0 + 1) % gh
    a = g[y0, x0] * (1 - tx) + g[y0, x1] * tx
    b = g[y1, x0] * (1 - tx) + g[y1, x1] * tx
    return a * (1 - ty) + b * ty


def fbm(w, h, cells_x, cells_y, octaves=3, seed=0):
    """Fractal sum of `value_noise` octaves in [0, 1], tileable."""
    acc = np.zeros((h, w), dtype=np.float32)
    amp, norm = 1.0, 0.0
    for o in range(octaves):
        acc += amp * value_noise(w, h, cells_x * 2 ** o, cells_y * 2 ** o, seed + 31 * o)
        norm += amp
        amp *= 0.5
    return acc / norm


def box_blur(a, radius=2, wrap=False):
    """Two passes of a separable box blur (a soft feather); `radius` in map pixels."""
    if radius <= 0:
        return a.astype(np.float32)
    out = a.astype(np.float32)
    mode = "wrap" if wrap else "edge"
    k = 2 * radius + 1
    for _ in range(2):
        p = np.pad(out, ((0, 0), (radius, radius)), mode=mode)
        c = np.cumsum(np.pad(p, ((0, 0), (1, 0))), axis=1)
        out = (c[:, k:] - c[:, :-k]) / k
        p = np.pad(out, ((radius, radius), (0, 0)), mode=mode)
        c = np.cumsum(np.pad(p, ((1, 0), (0, 0))), axis=0)
        out = (c[k:, :] - c[:-k, :]) / k
    return out


def rect(xx, yy, x0, y0, x1, y1, feather=0.0):
    """1 inside the rectangle [x0, x1] x [y0, y1] (stock pixels), softened over `feather` stock pixels."""
    if feather <= 0:
        return ((xx >= x0) & (xx <= x1) & (yy >= y0) & (yy <= y1)).astype(np.float32)
    fx = smoothstep(x0 - feather, x0 + feather, xx) * smoothstep(x1 + feather, x1 - feather, xx)
    fy = smoothstep(y0 - feather, y0 + feather, yy) * smoothstep(y1 + feather, y1 - feather, yy)
    return fx * fy


def ellipse(xx, yy, cx, cy, rx, ry, feather=0.0):
    """1 inside the ellipse (stock pixels), softened over `feather` of its radius."""
    r = np.sqrt(((xx - cx) / rx) ** 2 + ((yy - cy) / ry) ** 2)
    if feather <= 0:
        return (r <= 1.0).astype(np.float32)
    return smoothstep(1.0 + feather, 1.0 - feather, r)


def poly(size, pts, ref=256, height=None):
    """A polygon given in stock pixels, rasterized as a [0, 1] mask on a `size` map."""
    h = height or size
    s = size / ref
    img = Image.new("L", (size, h), 0)
    ImageDraw.Draw(img).polygon([(x * s, y * s) for x, y in pts], fill=255)
    return np.asarray(img, dtype=np.float32) / 255.0


def line(xx, yy, x0, y0, x1, y1, width):
    """Distance-based mask of a segment `width` stock pixels wide (a soft stroke: seams, rods, cables)."""
    dx, dy = x1 - x0, y1 - y0
    t = np.clip(((xx - x0) * dx + (yy - y0) * dy) / max(dx * dx + dy * dy, 1e-6), 0.0, 1.0)
    d = np.hypot(xx - (x0 + t * dx), yy - (y0 + t * dy))
    return smoothstep(width * 0.5 + 0.5, width * 0.5 - 0.5, d)


# ---------------------------------------------------------------------------------------------------------------------
# Height profiles (each returns a height field, about 0..1, to add into a Surface)


def cylinder(u):
    """Round tube cross-section for u in [-1, 1] (0 outside)."""
    return np.sqrt(np.clip(1.0 - u * u, 0.0, 1.0))


def seam(dist, width=1.0):
    """A panel seam groove: 1 at the seam centre falling to 0 at `width` stock pixels (subtract it from height)."""
    return np.exp(-(dist / max(width, 1e-3)) ** 2)


def rivets(xx, yy, x0, y0, x1, y1, spacing, radius):
    """Dome rivet heads in a grid inside a rectangle."""
    gx = (xx - x0) % spacing - spacing * 0.5
    gy = (yy - y0) % spacing - spacing * 0.5
    dome = cylinder(np.hypot(gx, gy) / radius)
    return dome * rect(xx, yy, x0, y0, x1, y1)


def corrugation(coord, period, sharp=False):
    """Corrugated sheet ribs along a coordinate (sinusoidal, or trapezoidal box ribs when `sharp`)."""
    s = np.sin(coord * (2 * np.pi / period))
    return (np.clip(s * 2.5, -1, 1) if sharp else s) * 0.5 + 0.5


def bricks(xx, yy, bw, bh, mortar=1.0, offset=0.5):
    """Running-bond bricks: returns (height, brick id noise seed field, mortar mask)."""
    row = np.floor(yy / bh)
    x = xx + offset * bw * (row % 2)
    fx = (x % bw)
    fy = (yy % bh)
    d = np.minimum(np.minimum(fx, bw - fx), np.minimum(fy, bh - fy))
    m = smoothstep(mortar, mortar * 0.4, d)
    face = smoothstep(mortar * 0.4, mortar * 1.6, d)
    return face, np.floor(x / bw) * 7.0 + row * 13.0, m


def planks(coord_across, coord_along, width, seed=0, gap=0.8):
    """Wood planks: returns (height with gaps and grain, gap mask). `coord_across` steps from plank to plank."""
    idx = np.floor(coord_across / width)
    f = coord_across % width
    d = np.minimum(f, width - f)
    gapm = smoothstep(gap, gap * 0.3, d)
    rng = np.random.default_rng(seed)
    phase = rng.random(4096).astype(np.float32) * 50.0
    grain = np.sin(coord_along * 0.9 + phase[idx.astype(np.int64) % 4096] + np.sin(coord_along * 0.13 + idx) * 3.0)
    return (1.0 - gapm) * (0.85 + 0.05 * grain), gapm


def louvers(coord, period, duty=0.55):
    """Slotted vents: 1 on the slats, falling into the slots between them."""
    f = (coord % period) / period
    return smoothstep(duty, duty - 0.12, f) * smoothstep(0.0, 0.12, f)


def mesh_grille(xx, yy, pitch, wire=0.35):
    """Woven or punched grille: high on the wires, low in the holes."""
    gx = np.abs(((xx / pitch) % 1.0) - 0.5) * 2.0
    gy = np.abs(((yy / pitch) % 1.0) - 0.5) * 2.0
    return smoothstep(1.0 - wire, 1.0, np.maximum(gx, gy))


# ---------------------------------------------------------------------------------------------------------------------
# A surface being painted: height, AO, roughness, metallic, clearcoat and emissive layers at once


class Surface:
    """Height, occlusion, roughness, metallic, clearcoat and emissive fields of one map, painted region by region."""

    def __init__(self, size, ref=256, height=None, rough=0.5, metal=0.0, cc=0.0, ao=1.0, ref_h=None):
        self.size, self.ref = size, ref
        self.h = height or size
        self.ref_h = ref_h or ref * self.h / size
        self.xx, self.yy = grid(size, ref, self.h, self.ref_h)
        shape = (self.h, size)
        self.height = np.zeros(shape, np.float32)
        self.ao = np.full(shape, ao, np.float32)
        self.rough = np.full(shape, rough, np.float32)
        self.metal = np.full(shape, metal, np.float32)
        self.cc = np.full(shape, cc, np.float32)
        self.emissive = np.zeros(shape + (3,), np.float32)

    def noise(self, cells, octaves=3, seed=0, cells_y=None):
        return fbm(self.size, self.h, cells, cells_y or cells * self.h / self.size, octaves, seed)

    def poly(self, pts):
        return poly(self.size, pts, self.ref, self.h)

    def rect(self, x0, y0, x1, y1, feather=0.0):
        return rect(self.xx, self.yy, x0, y0, x1, y1, feather)

    def ellipse(self, cx, cy, rx, ry, feather=0.0):
        return ellipse(self.xx, self.yy, cx, cy, rx, ry, feather)

    def paint(self, mask, rough=None, metal=None, cc=None, ao=None, height=None, add_height=None, emissive=None):
        """Blends the given properties in where `mask` (0..1) is set: `height` replaces, `add_height` adds."""
        m = np.clip(mask, 0.0, 1.0).astype(np.float32)
        for name, v in (("rough", rough), ("metal", metal), ("cc", cc), ("ao", ao), ("height", height)):
            if v is not None:
                cur = getattr(self, name)
                setattr(self, name, cur * (1.0 - m) + np.asarray(v, np.float32) * m)
        if add_height is not None:
            self.height += np.asarray(add_height, np.float32) * m
        if emissive is not None:
            e = np.asarray(emissive, np.float32)
            if e.ndim == 1:
                e = e[None, None, :]
            self.emissive = self.emissive * (1.0 - m[..., None]) + e * m[..., None]
        return self

    def occlude(self, mask, amount):
        """Darkens AO by `amount` where `mask` is set (cavities, seams, under trim)."""
        self.ao *= 1.0 - np.clip(mask, 0, 1) * amount
        return self

    def save(self, maps_dir, stem, strength=2.5, wrap=False, emissive="auto"):
        """Writes `<stem>_N.png` and `<stem>_ORM.png` (and `<stem>_E.png` when anything glows, or when asked)."""
        os.makedirs(maps_dir, exist_ok=True)
        save_rgba(os.path.join(maps_dir, f"{stem}_N.png"), height_to_normal(self.height, strength, wrap))
        save_rgba(os.path.join(maps_dir, f"{stem}_ORM.png"), pack_orm(self.ao, self.rough, self.metal, self.cc))
        glows = bool((self.emissive > 1e-3).any())
        written = [f"{stem}_N.png", f"{stem}_ORM.png"]
        if emissive is True or (emissive == "auto" and glows):
            e = np.clip(self.emissive * 255.0 + 0.5, 0, 255).astype(np.uint8)
            rgba = np.concatenate([e, np.full(e.shape[:2] + (1,), 255, np.uint8)], axis=2)
            save_rgba(os.path.join(maps_dir, f"{stem}_E.png"), rgba)
            written.append(f"{stem}_E.png")
        return written


# ---------------------------------------------------------------------------------------------------------------------
# Encoding


def height_to_normal(height, strength=2.5, wrap=False):
    """Height field to an OpenGL tangent-space RGBA8 normal map (Scharr gradient). `strength` scales the slope per
    map pixel; `wrap` for tiling maps, off for UV atlases."""
    if wrap:
        r = lambda dy, dx: np.roll(np.roll(height, dy, axis=0), dx, axis=1)
        tl, u, tr = r(1, 1), r(1, 0), r(1, -1)
        l, rr = r(0, 1), r(0, -1)
        bl, d, br = r(-1, 1), r(-1, 0), r(-1, -1)
    else:
        p = np.pad(height, 1, mode="edge")
        tl, u, tr = p[:-2, :-2], p[:-2, 1:-1], p[:-2, 2:]
        l, rr = p[1:-1, :-2], p[1:-1, 2:]
        bl, d, br = p[2:, :-2], p[2:, 1:-1], p[2:, 2:]
    gx = (3.0 * (tr - tl) + 10.0 * (rr - l) + 3.0 * (br - bl)) / 16.0
    gy = (3.0 * (bl - tl) + 10.0 * (d - u) + 3.0 * (br - tr)) / 16.0
    nx, ny = -gx * strength, gy * strength
    inv = 1.0 / np.sqrt(nx * nx + ny * ny + 1.0)
    out = np.empty(height.shape + (4,), np.uint8)
    out[..., 0] = np.clip((nx * inv * 0.5 + 0.5) * 255.0 + 0.5, 0, 255)
    out[..., 1] = np.clip((ny * inv * 0.5 + 0.5) * 255.0 + 0.5, 0, 255)
    out[..., 2] = np.clip((inv * 0.5 + 0.5) * 255.0 + 0.5, 0, 255)
    out[..., 3] = 255
    return out


def pack_orm(ao, rough, metal, cc):
    out = np.empty(ao.shape + (4,), np.uint8)
    for i, ch in enumerate((ao, rough, metal, cc)):
        out[..., i] = np.clip(ch * 255.0 + 0.5, 0, 255)
    return out


def save_rgba(path, arr):
    Image.fromarray(arr, mode="RGBA").save(path, optimize=True)


# ---------------------------------------------------------------------------------------------------------------------
# Pack check (mirrors omc-assets `every_built_in_pack_is_sound`)

SUFFIXES = ("n", "h", "orm", "ao", "r", "m", "c", "e")
MAP_KEYS = ("normalMap", "ormMap", "emissiveMap", "roughnessMap", "metallicMap", "aoMap", "clearcoatMap", "heightMap")
BUDGET = 4 << 20


def glob_match(pattern, text):
    import fnmatch

    return fnmatch.fnmatchcase(text.upper(), pattern.upper().replace("[", "[[]"))


def check(pack_dir):
    """Returns a list of problems with the pack folder (empty when it is sound)."""
    problems = []
    with open(os.path.join(pack_dir, "pack.json"), encoding="utf-8") as f:
        manifest = json.load(f)
    if manifest.get("format") != "omc-material-layer":
        problems.append("format is not omc-material-layer")
    rules = manifest.get("rules") or []
    if not rules:
        problems.append("no rules")
    name = (manifest.get("name") or os.path.basename(pack_dir)).lower()
    root = os.path.dirname(os.path.abspath(pack_dir))
    for other in sorted(os.listdir(root)):
        o = os.path.join(root, other)
        if os.path.abspath(o) == os.path.abspath(pack_dir) or not os.path.isfile(os.path.join(o, "pack.json")):
            continue
        with open(os.path.join(o, "pack.json"), encoding="utf-8") as f:
            if (json.load(f).get("name") or other).lower() == name:
                problems.append(f"pack name {name!r} also used by {other}")
    maps_dir = os.path.join(pack_dir, "maps")
    files = sorted(os.listdir(maps_dir)) if os.path.isdir(maps_dir) else []
    lower = {f.lower(): f for f in files}
    total = sum(os.path.getsize(os.path.join(maps_dir, f)) for f in files)
    if total > BUDGET:
        problems.append(f"maps take {total} bytes, over {BUDGET}")
    images = {}
    for f in files:
        if not f.lower().endswith((".png", ".tga")):
            problems.append(f"maps/{f} is not a PNG or TGA")
            continue
        try:
            images[f.lower()] = np.asarray(Image.open(os.path.join(maps_dir, f)).convert("RGBA"))
        except Exception as e:  # noqa: BLE001
            problems.append(f"maps/{f} does not decode: {e}")
    used = set()
    normals = set()
    for rule in rules:
        layer = rule.get("layer") or {}
        sizes = []
        for key in MAP_KEYS:
            path = layer.get(key)
            if not path:
                continue
            rel = path.replace("\\", "/").lower()
            if not rel.startswith("maps/") or rel[5:] not in images:
                problems.append(f"rule {rule.get('name')!r} names {path}, not in the pack")
                continue
            used.add(rel[5:])
            if key == "normalMap":
                normals.add(rel[5:])
            if key in ("normalMap", "ormMap", "emissiveMap"):
                sizes.append(images[rel[5:]].shape[:2])
        if len(set(sizes)) > 1:
            problems.append(f"rule {rule.get('name')!r} maps differ in size: {sizes}")
        # A terrain map repeats over a square (the tile, or mapFeet each way): it is square too.
        if (rule.get("target") or {}).get("scope") == "terrain" and any(h != w for h, w in sizes):
            problems.append(f"terrain rule {rule.get('name')!r} maps are not square: {sizes}")
        if layer.get("mapSpace") not in (None, "tile", "world"):
            problems.append(f"rule {rule.get('name')!r} mapSpace {layer['mapSpace']!r} is neither tile nor world")
        feet = layer.get("mapFeet")
        if feet is not None and (isinstance(feet, bool) or not isinstance(feet, (int, float)) or not 0 < feet < float("inf")):
            problems.append(f"rule {rule.get('name')!r} mapFeet {feet!r} is not a length")
    for low, img in images.items():
        stem_suffix = os.path.splitext(low)[0].rsplit("_", 1)
        if low not in used:
            named = len(stem_suffix) == 2 and stem_suffix[1] in SUFFIXES and any(
                (r.get("target") or {}).get("texture") and glob_match(r["target"]["texture"], stem_suffix[0]) for r in rules
            )
            if not named:
                problems.append(f"maps/{lower[low]} is used by no rule")
        if (len(stem_suffix) == 2 and stem_suffix[1] == "n") or low in normals:
            n = img[..., :3].astype(np.float32) / 255.0 * 2.0 - 1.0
            if (n[..., 2] <= 0.05).any():
                problems.append(f"maps/{lower[low]}: a normal points inward")
            ln = np.sqrt((n * n).sum(axis=-1))
            if (np.abs(ln - 1.0) >= 0.08).any():
                problems.append(f"maps/{lower[low]}: a normal is not unit length ({ln.min():.3f}..{ln.max():.3f})")
    return problems


if __name__ == "__main__":
    if len(sys.argv) >= 3 and sys.argv[1] == "check":
        bad = False
        for d in sys.argv[2:]:
            if not os.path.isfile(os.path.join(d, "pack.json")):
                continue
            found = check(d)
            total = sum(os.path.getsize(os.path.join(d, "maps", f)) for f in os.listdir(os.path.join(d, "maps"))) if os.path.isdir(os.path.join(d, "maps")) else 0
            print(f"{d}: {'ok' if not found else 'PROBLEMS'} ({total / 1048576:.2f} MiB of maps)")
            for p in found:
                print("  -", p)
            bad |= bool(found)
        sys.exit(1 if bad else 0)
    print(__doc__)
