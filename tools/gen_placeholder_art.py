#!/usr/bin/env python3
"""Generate the placeholder block spritesheet.

Writes assets/textures/blocks.png (16 x 16 tiles of 32 x 32 px = 512 x 512)
and assets/textures/blocks.ron (tile name -> index).

These are placeholders: paint over blocks.png in any editor. Keep tile
positions the same, or update blocks.ron to match.
Run from the repo root:  python3 tools/gen_placeholder_art.py
The core ground, wood and leaf tiles are drawn in tools/drawn_tiles.py, with
extra versions listed in VARIANTS (named <tile>_2, <tile>_3, ...).
To add new tiles without touching painted ones:
    python3 tools/gen_placeholder_art.py --only tall_grass fern
paints just those tiles into the existing blocks.png (and rewrites blocks.ron).
"""
import os
import sys
import numpy as np
from PIL import Image

from drawn_tiles import (cobblestone as cobble, dirt, grass_side, grass_top, gravel, leaves, log_side,
                         log_top, moss, mud, peat, planks, sand, stone)

T = 32          # tile size in pixels
COLS = 16       # tiles per row
ROWS = 16
rng = np.random.default_rng(7)


def value_noise(scale, seed):
    """Tileable value noise in [0, 1] at the given cell scale."""
    r = np.random.default_rng(seed)
    n = T // scale
    grid = r.random((n, n))
    ys, xs = np.mgrid[0:T, 0:T] / scale
    x0, y0 = xs.astype(int) % n, ys.astype(int) % n
    x1, y1 = (x0 + 1) % n, (y0 + 1) % n
    fx, fy = xs - np.floor(xs), ys - np.floor(ys)
    fx, fy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
    a = grid[y0, x0] * (1 - fx) + grid[y0, x1] * fx
    b = grid[y1, x0] * (1 - fx) + grid[y1, x1] * fx
    return a * (1 - fy) + b * fy


def fbm(seed, scales=(16, 8, 4, 2)):
    out, w = np.zeros((T, T)), 0.0
    for i, s in enumerate(scales):
        amp = 0.5 ** i
        out += value_noise(s, seed + i * 31) * amp
        w += amp
    return out / w


def ramp(t, colors):
    """Map t in [0,1] onto a list of RGB colors."""
    colors = np.array(colors, dtype=float)
    t = np.clip(t, 0, 0.9999) * (len(colors) - 1)
    i = t.astype(int)
    f = (t - i)[..., None]
    return colors[i] * (1 - f) + colors[np.minimum(i + 1, len(colors) - 1)] * f


def rgba(rgb, alpha=255):
    a = np.full(rgb.shape[:2] + (1,), alpha, dtype=float) if np.isscalar(alpha) else alpha[..., None]
    return np.concatenate([rgb, a], axis=-1)


def speckle(img, seed, amount=0.08):
    r = np.random.default_rng(seed)
    img[..., :3] *= 1 + (r.random((T, T, 1)) - 0.5) * amount * 2
    return img


def noisy(seed, colors, scales=(16, 8, 4, 2)):
    return speckle(rgba(ramp(fbm(seed, scales), colors)), seed + 1)


# ---- tile painters -------------------------------------------------------

def water(s):
    img = noisy(s, [(30, 70, 130), (44, 96, 160), (70, 130, 190)], (8, 4))
    img[..., 3] = 170
    return img


def snow(s):
    return noisy(s, [(222, 228, 236), (240, 244, 250), (252, 252, 255)], (4, 2))


def ice(s):
    img = noisy(s, [(150, 190, 230), (180, 214, 244)], (16, 8))
    img[..., 3] = 210
    return img


def clay(s):
    return noisy(s, [(140, 146, 160), (160, 166, 180)], (8, 4))


def ore(s, base_fn, ore_color):
    img = base_fn(s)
    r = np.random.default_rng(s + 77)
    for _ in range(7):
        cx, cy = r.integers(3, T - 3, 2)
        for dx in range(-2, 2):
            for dy in range(-1, 2):
                if r.random() < 0.75:
                    img[(cy + dy) % T, (cx + dx) % T, :3] = np.array(ore_color) * (0.8 + r.random() * 0.4)
    return img


def reed(s):
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    for x in r.choice(T, 7, replace=False):
        h = r.integers(14, T)
        img[T - h:, x, :] = (*(np.array([90, 120, 56]) * (0.8 + r.random() * 0.4)), 255)
        img[T - h: T - h + 5, x, :3] = (110, 80, 50)  # seed head
    return img


def torch(s):
    img = np.zeros((T, T, 4))
    img[12:30, 14:18] = (110, 80, 50, 255)        # handle
    img[7:13, 13:19] = (255, 190, 60, 255)        # flame
    img[9:12, 15:17] = (255, 245, 180, 255)       # hot core
    return img


def skystone(s):
    img = noisy(s, [(150, 160, 186), (182, 192, 214), (214, 222, 240)], (8, 4, 2))
    vein = np.abs(value_noise(8, s + 4) - 0.5) < 0.04
    img[vein, :3] = (240, 220, 160)
    return img


def cloud_moss(s):
    return noisy(s, [(170, 196, 170), (206, 226, 200), (236, 246, 232)], (4, 2))


def deeprock(s):
    return noisy(s, [(40, 40, 48), (58, 58, 68), (76, 76, 88)], (4, 2))


def rootstone(s):
    """The unbreakable world floor: near-black rock with faint dull red veins."""
    img = noisy(s, [(18, 16, 20), (30, 26, 30), (44, 38, 40)], (8, 4, 2))
    veins = fbm(s + 5, (8, 4)) > 0.68
    img[veins] = (70, 30, 28, 255)
    return img


def vine(s):
    """Thin hanging vine strands with small leaves; transparent between them."""
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    for x0 in (3, 10, 17, 25):
        x = x0 + int(r.integers(-1, 2))
        bottom = int(r.integers(18, T))
        for y in range(bottom):
            xx = (x + int(round(np.sin(y * 0.4 + x0) * 1.2))) % T
            img[y, xx] = (52, 86, 34, 255)
            if r.random() < 0.3:
                lx = (xx + (1 if r.random() < 0.5 else -1)) % T
                img[y, lx] = (82, 124, 50, 255)
                if y + 1 < T:
                    img[y + 1, lx] = (66, 108, 42, 255)
    return img


def glowcap(s):
    img = np.zeros((T, T, 4))
    img[18:30, 15:17] = (200, 200, 180, 255)       # stem
    ys, xs = np.mgrid[0:T, 0:T]
    cap = ((xs - 15.5) ** 2 / 64 + (ys - 18) ** 2 / 36 < 1) & (ys < 19)
    img[cap] = (80, 200, 220, 255)
    return img


def tall_grass(s):
    """Blades of grass for a crossed-quad plant; transparent around them."""
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    for _ in range(18):
        x = int(r.integers(2, T - 2))
        h = int(r.integers(12, T - 2))
        lean = r.uniform(-0.25, 0.25)
        shade = 0.75 + r.random() * 0.45
        for i in range(h):
            xx = int(round(x + lean * i)) % T
            g = np.array([70, 128, 48]) * shade * (0.8 + 0.35 * i / h)
            img[T - 1 - i, xx] = (*g, 255)
    return img


def fern(s):
    """A fern: a few arching fronds with leaflets."""
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    for side in (-1, 1, -0.4, 0.4):
        shade = 0.8 + r.random() * 0.3
        for i in range(24):
            t = i / 24
            x = int(round(15.5 + side * (t * 12)))
            y = int(round(T - 1 - t * 22 + (t ** 2) * 10 * abs(side)))
            if not (0 <= x < T and 0 <= y < T):
                continue
            img[y, x] = (*(np.array([40, 96, 44]) * shade), 255)
            if i % 3 == 0 and i > 2:
                for d in (-2, -1, 1, 2):
                    yy = y + abs(d) // 2 + 1
                    if 0 <= yy < T and 0 <= x + d < T:
                        img[yy, x + d] = (*(np.array([58, 124, 54]) * shade), 255)
    return img


def bog_bloom(s):
    """Tall stems with small pale flower heads."""
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    for x in (9, 15, 22):
        h = int(r.integers(14, 24))
        img[T - h:, x] = (66, 112, 46, 255)
        img[T - h - 3:T - h + 1, x - 1:x + 2] = (226, 214, 236, 255)
        img[T - h - 2, x] = (246, 220, 120, 255)
        for _ in range(3):
            y = int(r.integers(T - h + 2, T - 2))
            img[y, x + r.choice([-1, 1])] = (80, 132, 54, 255)
    return img


def spore_soil(s):
    """Fungal ground: dark violet-brown soil dusted with pale spores."""
    img = noisy(s, [(58, 40, 56), (86, 60, 80), (128, 98, 120)], (4, 2))
    dots = np.random.default_rng(s).random((T, T)) < 0.06
    img[dots, :3] = (214, 200, 222)
    return img


def spore_soil_side(s):
    img = dirt(s)
    top = spore_soil(s + 1)
    r = np.random.default_rng(s)
    for x in range(T):
        d = int(r.integers(4, 9))
        img[:d, x] = top[:d, x]
    return img


def shrub(s, colors=((40, 86, 36), (58, 112, 44), (84, 140, 58))):
    """A round leafy bush filling most of the tile (crossed-quad plant)."""
    ys, xs = np.mgrid[0:T, 0:T]
    r = np.random.default_rng(s)
    img = np.zeros((T, T, 4))
    shape = ((xs - 15.5) ** 2 / 225 + (ys - 18) ** 2 / 196) < 1
    shape &= r.random((T, T)) > 0.1
    leaf = noisy(s, list(colors), (4, 2))
    img[shape] = leaf[shape]
    img[shape, 3] = 255
    img[T - 3:, 14:17] = (70, 50, 32, 255)   # stem
    return img


def dry_brush(s):
    """Twiggy brown brush: branching stems with a few dry leaves."""
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    for _ in range(9):
        x, y = 15.5 + r.uniform(-3, 3), T - 1
        dx = r.uniform(-0.7, 0.7)
        for i in range(int(r.integers(12, 26))):
            xi, yi = int(round(x)), int(round(y))
            if 0 <= xi < T and 0 <= yi < T:
                img[yi, xi] = (*(np.array([116, 88, 56]) * (0.8 + 0.3 * r.random())), 255)
                if r.random() < 0.18 and xi + 1 < T:
                    img[yi, xi + 1] = (150, 140, 70, 255)
            x += dx
            y -= 1
            dx += r.uniform(-0.15, 0.15)
    return img


def brown_mushroom(s):
    """A few small brown mushrooms."""
    img = np.zeros((T, T, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    for cx, h, w in ((9, 8, 5), (18, 12, 6), (25, 6, 4)):
        img[T - h:, cx - 1:cx + 1] = (214, 202, 178, 255)
        cap = ((xs - cx + 0.5) ** 2 / (w * w) + (ys - (T - h)) ** 2 / 9 < 1) & (ys <= T - h)
        img[cap] = (128, 82, 50, 255)
        img[cap & (ys == T - h)] = (100, 62, 38, 255)
    return img


def redwood_leaves(s):
    return leaves(s, ((24, 58, 34), (36, 78, 42), (58, 104, 56)))


def floorboards(s):
    # Long narrow boards running one way, with peg holes at their ends.
    img = noisy(s, [(138, 100, 60), (170, 128, 78)], (16, 2))
    ys, xs = np.mgrid[0:T, 0:T]
    img[(xs % 6) == 5, :3] *= 0.55
    ends = ((ys + (xs // 6) * 13) % 32) == 0
    img[ends & ((xs % 6) != 5), :3] *= 0.6
    img[((ys + (xs // 6) * 13) % 32 == 3) & ((xs % 6) == 2), :3] = (70, 50, 30)
    return img


def timber_wall(s):
    # Pale plank infill inside a dark beam frame with a cross brace.
    img = noisy(s, [(170, 140, 96), (196, 166, 118)], (16, 2))
    ys, xs = np.mgrid[0:T, 0:T]
    img[(ys % 8) == 7, :3] *= 0.75
    beam = noisy(s + 1, [(66, 46, 28), (88, 62, 38)], (8, 2))
    frame = (xs < 4) | (xs > 27) | (ys < 4) | (ys > 27) | (np.abs(xs - ys) < 3)
    img[frame] = beam[frame]
    return img


def wattle_wall(s):
    # Sticks woven over and under upright stakes, mud packed between.
    img = noisy(s, [(84, 64, 44), (106, 82, 56)], (8, 2))
    ys, xs = np.mgrid[0:T, 0:T]
    stick = noisy(s + 2, [(120, 92, 58), (150, 116, 74)], (8, 2))
    row = ys // 4
    weave = ((ys % 4) != 3) & (((xs // 8 + row) % 2 == 0) | ((ys % 4) == 1))
    img[weave] = stick[weave]
    stakes = (xs % 8) == 0
    img[stakes, :3] = (70, 52, 34)
    return img


def thatch(s):
    # Bundles of dry reed laid in overlapping rows, tips hanging down.
    img = noisy(s, [(150, 128, 70), (190, 164, 92)], (2, 1))
    ys, xs = np.mgrid[0:T, 0:T]
    streak = (np.sin(xs * 2.1 + value_noise(4, s) * 6) + 1) / 2
    img[..., :3] *= (0.8 + 0.2 * streak)[..., None]
    img[(ys % 8) == 0, :3] *= 0.6
    img[(ys % 8) == 1, :3] *= 0.8
    return img


def chair(s):
    # A chair seen from the side: seat, back and legs over a dark gap.
    img = noisy(s, [(40, 30, 20), (52, 38, 26)], (8, 2))
    wood = noisy(s + 1, [(132, 96, 56), (164, 122, 74)], (16, 2))
    ys, xs = np.mgrid[0:T, 0:T]
    part = ((ys >= 16) & (ys < 20)) | ((xs >= 4) & (xs < 8)) | ((xs >= 24) & (xs < 28) & (ys >= 16)) | ((xs < 8) & (ys < 16) & (xs >= 4))
    img[part] = wood[part]
    img[(ys < 16) & (xs >= 4) & (xs < 28) & (ys % 5 == 0)] = wood[(ys < 16) & (xs >= 4) & (xs < 28) & (ys % 5 == 0)]
    return img


def table(s):
    # A thick table top over four legs.
    img = noisy(s, [(40, 30, 20), (52, 38, 26)], (8, 2))
    wood = noisy(s + 1, [(138, 100, 60), (170, 128, 78)], (16, 2))
    ys, xs = np.mgrid[0:T, 0:T]
    part = (ys < 7) | (((xs < 5) | (xs > 26)) & (ys >= 7))
    img[part] = wood[part]
    img[ys == 6, :3] *= 0.6
    return img


def wooden_door(s):
    # Upright planks with two cross boards and an iron latch.
    img = noisy(s, [(120, 86, 50), (150, 110, 66)], (16, 2))
    ys, xs = np.mgrid[0:T, 0:T]
    img[(xs % 8) == 7, :3] *= 0.6
    brace = ((ys >= 6) & (ys < 10)) | ((ys >= 22) & (ys < 26))
    img[brace, :3] *= 0.75
    img[(xs >= 24) & (xs < 27) & (ys >= 14) & (ys < 18), :3] = (60, 60, 64)
    return img


def glass(s):
    # Pale see-through glass with a bright rim and a glint.
    img = noisy(s, [(190, 220, 230), (210, 236, 244)], (16, 8))
    img[..., 3] = 90
    ys, xs = np.mgrid[0:T, 0:T]
    rim = (xs < 1) | (xs > 30) | (ys < 1) | (ys > 30)
    img[rim, 3] = 220
    glint = (np.abs((xs - ys) - 6) < 2) & (xs > 6) & (xs < 16)
    img[glint] = (250, 254, 255, 200)
    return img


def window(s):
    # Four glass panes in a wooden frame.
    img = glass(s)
    wood = noisy(s + 1, [(108, 76, 44), (136, 98, 58)], (8, 2))
    ys, xs = np.mgrid[0:T, 0:T]
    frame = (xs < 3) | (xs > 28) | (ys < 3) | (ys > 28) | ((xs >= 15) & (xs < 17)) | ((ys >= 15) & (ys < 17))
    img[frame] = wood[frame]
    return img


def mushroom_stem(s):
    img = noisy(s, [(206, 196, 170), (226, 218, 196)], (8, 2))
    xs = np.mgrid[0:T, 0:T][1]
    img[(xs % 7) == 3, :3] *= 0.9
    return img


def mushroom_cap(s):
    img = noisy(s, [(150, 44, 34), (178, 60, 44)], (8, 2))
    rng = np.random.default_rng(s)
    for _ in range(5):
        cx, cy, r = rng.integers(3, T - 3), rng.integers(3, T - 3), rng.integers(2, 4)
        ys, xs = np.mgrid[0:T, 0:T]
        img[(xs - cx) ** 2 + (ys - cy) ** 2 <= r * r, :3] = (236, 226, 204)
    return img


def mushroom_gills(s):
    img = noisy(s, [(196, 170, 140), (222, 200, 170)], (4, 2))
    xs = np.mgrid[0:T, 0:T][1]
    img[(xs % 3) == 0, :3] *= 0.8
    return img


def burnt_stem(s):
    img = noisy(s, [(40, 34, 30), (66, 56, 48)], (8, 2))
    xs = np.mgrid[0:T, 0:T][1]
    img[(xs % 7) == 3, :3] *= 0.7
    return img


def burnt_cap(s):
    img = noisy(s, [(28, 22, 20), (58, 40, 34)], (8, 2))
    rng = np.random.default_rng(s)
    for _ in range(4):
        cx, cy = rng.integers(2, T - 2), rng.integers(2, T - 2)
        img[cy, cx, :3] = (196, 84, 30)
    return img


def grave(s):
    # A rough stone marker with a carved line.
    img = noisy(s, [(96, 96, 100), (128, 128, 132)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    img[(ys >= 8) & (ys < 10) & (xs >= 8) & (xs < 24), :3] = (60, 60, 64)
    img[(xs >= 15) & (xs < 17) & (ys >= 4) & (ys < 20), :3] = (60, 60, 64)
    return img


def barley(s, stage):
    """Bog barley: short green shoots, then tall stalks, then golden heads."""
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    tall = (10, 20, 27)[stage]
    for _ in range(10 + stage * 4):
        x = int(r.integers(3, T - 3))
        h = int(tall * (0.7 + 0.3 * r.random()))
        lean = r.uniform(-0.15, 0.15)
        for i in range(h):
            xx = int(round(x + lean * i)) % T
            if stage == 2:
                g = np.array([176, 150, 70]) * (0.8 + 0.3 * i / h)
            else:
                g = np.array([84, 140, 52]) * (0.8 + 0.3 * i / h)
            img[T - 1 - i, xx] = (*g, 255)
        if stage == 2:
            top = T - h
            for dy in range(5):
                for dx in (-1, 0, 1):
                    yy, xx = top + dy, int(round(x + lean * h)) + dx
                    if 0 <= yy < T and 0 <= xx < T and (dx == 0 or dy % 2 == 0):
                        img[yy, xx] = (220, 186, 84, 255)
    return img


def tuber(s, stage):
    """Mire tuber: a leafy rosette that grows; when ripe the tuber shows at the soil."""
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    reach = (6, 10, 13)[stage]
    for k in range(5 + stage * 2):
        ang = np.pi * (0.15 + 0.7 * k / (4 + stage * 2)) + r.uniform(-0.1, 0.1)
        for i in range(reach):
            x = int(round(15.5 + np.cos(ang) * i * 1.1))
            y = int(round(T - 2 - np.sin(ang) * i))
            for w in (-1, 0, 1):
                if 0 <= y < T and 0 <= x + w < T:
                    img[y, x + w] = (*(np.array([52, 112, 58]) * (0.8 + 0.3 * r.random())), 255)
    if stage == 2:
        ys, xs = np.mgrid[0:T, 0:T]
        body = ((xs - 15.5) ** 2 / 30 + (ys - (T - 3)) ** 2 / 9) < 1
        img[body] = (150, 96, 70, 255)
    return img


TILES = [
    ("grass_top", grass_top), ("grass_side", grass_side), ("dirt", dirt), ("stone", stone),
    ("cobblestone", cobble), ("sand", sand), ("mud", mud), ("moss", moss),
    ("peat", peat), ("log_side", log_side), ("log_top", log_top), ("leaves", leaves),
    ("planks", planks), ("water", water), ("snow", snow), ("ice", ice),
    ("gravel", gravel), ("clay", clay),
    ("coal_ore", lambda s: ore(s, stone, (30, 30, 30))),
    ("iron_ore", lambda s: ore(s, stone, (196, 150, 120))),
    ("reed", reed), ("torch", torch), ("skystone", skystone), ("cloud_moss", cloud_moss),
    ("deeprock", deeprock),
    ("swamp_log_side", lambda s: log_side(s, (46, 44, 30), (76, 72, 48))),
    ("swamp_log_top", lambda s: log_top(s, (46, 44, 30), (120, 110, 72))),
    ("swamp_leaves", lambda s: leaves(s, ((40, 60, 30), (58, 84, 36), (84, 104, 44)))),
    ("glowcap", glowcap),
    ("tall_grass", tall_grass), ("fern", fern), ("bog_bloom", bog_bloom),
    ("rootstone", rootstone),
    ("vine", vine),
    ("floorboards", floorboards), ("timber_wall", timber_wall), ("wattle_wall", wattle_wall), ("thatch", thatch),
    ("chair", chair), ("table", table), ("wooden_door", wooden_door), ("glass", glass), ("window", window),
    ("mushroom_stem", mushroom_stem), ("mushroom_cap", mushroom_cap), ("mushroom_gills", mushroom_gills),
    ("burnt_stem", burnt_stem), ("burnt_cap", burnt_cap), ("grave", grave),
    ("spore_soil", spore_soil), ("spore_soil_side", spore_soil_side), ("shrub", shrub), ("dry_brush", dry_brush),
    ("brown_mushroom", brown_mushroom),
    ("redwood_log_side", lambda s: log_side(s, (92, 40, 26), (150, 70, 44))),
    ("redwood_log_top", lambda s: log_top(s, (92, 40, 26), (184, 104, 70))),
    ("redwood_leaves", redwood_leaves),
    ("barley_0", lambda s: barley(s, 0)), ("barley_1", lambda s: barley(s, 1)), ("barley_2", lambda s: barley(s, 2)),
    ("tuber_0", lambda s: tuber(s, 0)), ("tuber_1", lambda s: tuber(s, 1)), ("tuber_2", lambda s: tuber(s, 2)),
]

# Other versions of a tile, picked per block by the terrain shader so the
# ground doesn't show a repeating grid. turn = also give each block a random
# quarter turn (only for tiles with no light direction that matters).
VARIANTS = {
    "grass_top": (3, True), "grass_side": (2, False), "dirt": (3, True), "stone": (3, False),
    "cobblestone": (2, False), "sand": (2, True), "gravel": (2, False), "mud": (2, True),
    "moss": (2, True), "peat": (2, False), "planks": (2, False), "log_side": (1, False),
}
for _base, (_n, _turn) in VARIANTS.items():
    _fn = dict(TILES)[_base]
    TILES += [(f"{_base}_{k + 2}", _fn) for k in range(_n)]

# Added after the variants so no earlier tile moves.


def sky_shrine(s):
    # Pale carved stone with a glowing blue rune down the middle.
    img = noisy(s, [(176, 184, 206), (204, 212, 232), (228, 234, 248)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    img[(ys < 3) | (ys >= T - 3), :3] = (150, 158, 184)
    rune = ((xs >= 15) & (xs < 17) & (ys >= 6) & (ys < 26)) | ((ys >= 10) & (ys < 12) & (xs >= 10) & (xs < 22)) \
        | ((ys >= 20) & (ys < 22) & (xs >= 12) & (xs < 20))
    img[rune, :3] = (120, 210, 255)
    return img


def sky_shrine_top(s):
    img = noisy(s, [(176, 184, 206), (204, 212, 232)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    d = np.sqrt((xs - 15.5) ** 2 + (ys - 15.5) ** 2)
    img[(d > 8) & (d < 10), :3] = (120, 210, 255)
    img[d < 3, :3] = (220, 245, 255)
    return img


TILES += [("sky_shrine", sky_shrine), ("sky_shrine_top", sky_shrine_top)]


# Dungeon blocks (worldgen::delve), appended so nothing moves.


def cracked_stone(s):
    # Grey stone with dark cracks running through it: a wall you can break.
    img = noisy(s, [(92, 92, 98), (112, 112, 118), (128, 128, 134)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    crack = (np.abs(xs - 6 - ys * 0.6) < 1.0) | (np.abs(ys - 18 + (xs - 14) * 0.5) < 1.0) & (xs > 12) \
        | (np.abs(xs - 24 + (ys - 20) * 0.4) < 0.9) & (ys > 16)
    img[crack, :3] = (34, 32, 36)
    return img


def cracked_floor(s):
    img = noisy(s, [(96, 92, 88), (116, 112, 104), (132, 126, 118)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    d = np.sqrt((xs - 15.5) ** 2 + (ys - 15.5) ** 2)
    a = np.arctan2(ys - 15.5, xs - 15.5)
    star = (np.abs(np.sin(a * 3)) < 0.12) & (d > 2) & (d < 15)
    img[star, :3] = (40, 36, 34)
    return img


def dungeon_slab(s):
    # A heavy dressed slab with a faint blue line round its edge (a shut door).
    img = noisy(s, [(70, 72, 84), (86, 88, 100), (98, 100, 112)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    edge = (xs < 2) | (xs >= T - 2) | (ys < 2) | (ys >= T - 2)
    img[edge, :3] = (46, 48, 58)
    line = ((xs == 4) | (xs == T - 5) | (ys == 4) | (ys == T - 5)) & (xs >= 4) & (xs <= T - 5) & (ys >= 4) & (ys <= T - 5)
    img[line, :3] = (110, 170, 230)
    return img


def vault_door(s):
    # Iron-banded dark wood with a keyhole.
    img = noisy(s, [(74, 52, 34), (92, 66, 42), (106, 78, 50)], (8, 2))
    ys, xs = np.mgrid[0:T, 0:T]
    img[(ys % 10) < 2, :3] = (70, 72, 78)
    hole = ((xs - 15.5) ** 2 + (ys - 13) ** 2 < 6) | ((np.abs(xs - 15.5) < 1.2) & (ys >= 13) & (ys < 20))
    img[(np.abs(xs - 15.5) < 4) & (ys >= 9) & (ys < 23), :3] = (196, 164, 70)
    img[hole, :3] = (16, 12, 10)
    return img


def oil(s):
    # A black slick with an oily sheen.
    img = noisy(s, [(16, 14, 18), (26, 22, 30), (38, 32, 44)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    sheen = np.abs(np.sin(xs * 0.4 + ys * 0.25)) > 0.94
    img[sheen, :3] = (70, 60, 96)
    return img


def pressure_plate(s):
    img = noisy(s, [(110, 104, 92), (124, 118, 104)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    edge = (xs < 3) | (xs >= T - 3) | (ys < 3) | (ys >= T - 3)
    img[edge, :3] = (70, 66, 58)
    img[(xs - 15.5) ** 2 + (ys - 15.5) ** 2 < 16, :3] = (150, 120, 60)
    return img


TILES += [("cracked_stone", cracked_stone), ("cracked_floor", cracked_floor), ("dungeon_slab", dungeon_slab),
          ("vault_door", vault_door), ("oil", oil), ("pressure_plate", pressure_plate)]


def wood_slats(s):
    # Rough split slats, bark-edged and uneven, laid side by side with dark gaps.
    img = noisy(s, [(150, 112, 70), (178, 136, 86)], (16, 2))
    ys, xs = np.mgrid[0:T, 0:T]
    row = ys // 8
    shift = (row * 5) % 8
    img[(ys % 8) == 7, :3] = (60, 42, 26)
    img[(ys % 8) == 0, :3] *= 0.8
    img[((xs + shift * 3) % 16 == 0) & ((ys % 8) != 7), :3] *= 0.6
    img[(row % 2 == 1) & ((ys % 8) < 7), :3] *= 0.9
    return img


TILES += [("wood_slats", wood_slats)]


def iron_chain(s):
    # Dark wrought iron, oval links (a chain hanging in a dungeon; also the sconce's iron).
    img = noisy(s, [(46, 46, 50), (70, 70, 76)], (8, 2))
    ys, xs = np.mgrid[0:T, 0:T]
    for cy in range(4, T, 8):
        ring = ((xs - 15.5) / 6.0) ** 2 + ((ys - cy) / 4.5) ** 2
        img[(ring < 1.0) & (ring > 0.45), :3] = (104, 104, 112)
        img[(ring < 1.0) & (ring > 0.45) & (xs > 16), :3] = (64, 64, 70)
    return img


TILES += [("iron_chain", iron_chain)]


# Crystal Grove (a magical biome on the main island), appended so nothing moves.
# The three glowing tiles (star_crystal, crystal_shard, moonpetal) must stay next to
# each other and in this order: the voxel material glows that range of layers.


def glimmer_moss(s):
    """Deep blue-violet moss with tiny bright sparkles."""
    img = noisy(s, [(58, 52, 112), (78, 72, 142), (104, 96, 170)], (4, 2))
    r = np.random.default_rng(s)
    dots = r.random((T, T)) < 0.04
    img[dots, :3] = (150, 214, 236)
    star = r.random((T, T)) < 0.012
    img[star, :3] = (250, 214, 255)
    return img


def glimmer_moss_side(s):
    img = dirt(s)
    top = glimmer_moss(s + 1)
    r = np.random.default_rng(s)
    for x in range(T):
        d = int(r.integers(4, 9))
        img[:d, x] = top[:d, x]
    return img


def star_crystal(s):
    """A block of pale violet crystal: long facets with bright edges."""
    img = noisy(s, [(120, 90, 190), (156, 126, 222), (196, 172, 244)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    for k, x0 in enumerate((3, 11, 19, 27)):
        facet = np.abs(xs - x0 - (ys - 16) * 0.18 * (1 if k % 2 else -1)) < 0.7
        img[facet, :3] = (236, 226, 255)
    img[(ys % 11 == 0) & (xs % 3 == 0), :3] = (250, 244, 255)
    return img


def crystal_shard(s):
    """A small cluster of crystal points growing out of the ground (plant shape)."""
    img = np.zeros((T, T, 4))
    for cx, h, w, col in ((10, 14, 3, (150, 120, 230)), (17, 24, 4, (176, 150, 246)), (24, 11, 3, (130, 176, 240))):
        for i in range(h):
            half = max(0.5, w * (1 - i / h))
            y = T - 1 - i
            for x in range(int(cx - half), int(cx + half) + 1):
                if 0 <= x < T:
                    lit = 1.25 if x < cx else 0.85
                    img[y, x] = (*np.minimum(np.array(col) * lit, 255), 255)
        img[T - h, cx] = (250, 246, 255, 255)
    return img


def moonpetal(s):
    """Thin stems with pale, star-shaped flowers that glow at night."""
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    for x in (8, 16, 23):
        h = int(r.integers(12, 22))
        img[T - h:, x] = (84, 122, 120, 255)
        y = T - h
        for dx, dy in ((0, 0), (-1, 0), (1, 0), (0, -1), (0, 1), (-2, 0), (2, 0), (0, -2)):
            if 0 <= y + dy < T and 0 <= x + dx < T:
                img[y + dy, x + dx] = (210, 236, 255, 255)
        img[y, x] = (255, 250, 190, 255)
    return img


TILES += [("glimmer_moss", glimmer_moss), ("glimmer_moss_side", glimmer_moss_side),
          ("silverwood_log_side", lambda s: log_side(s, (150, 150, 168), (226, 228, 238))),
          ("silverwood_log_top", lambda s: log_top(s, (150, 150, 168), (214, 206, 220))),
          ("silverwood_leaves", lambda s: leaves(s, ((30, 110, 128), (60, 170, 176), (150, 236, 226)))),
          ("star_crystal", star_crystal), ("crystal_shard", crystal_shard), ("moonpetal", moonpetal)]
def waystone(s):
    # Dark dressed stone with a violet rune ring: a teleport stone (`game::waystone`).
    img = noisy(s, [(58, 54, 72), (74, 70, 90), (88, 84, 104)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    img[(ys < 2) | (ys >= T - 2), :3] = (44, 40, 56)
    d = np.sqrt((xs - 15.5) ** 2 + (ys - 15.5) ** 2)
    img[(d > 7) & (d < 9), :3] = (196, 120, 255)
    img[(np.abs(xs - 15.5) < 1.2) & (ys >= 4) & (ys < 28) & ((d < 5) | (d > 11)), :3] = (196, 120, 255)
    img[d < 2.5, :3] = (240, 214, 255)
    return img


def waystone_top(s):
    img = noisy(s, [(58, 54, 72), (74, 70, 90)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    d = np.sqrt((xs - 15.5) ** 2 + (ys - 15.5) ** 2)
    a = np.arctan2(ys - 15.5, xs - 15.5)
    img[(d > 9) & (d < 11), :3] = (196, 120, 255)
    img[(np.abs(np.sin(a * 2)) < 0.15) & (d > 3) & (d < 9), :3] = (150, 90, 210)
    img[d < 3, :3] = (240, 214, 255)
    return img


TILES += [("waystone", waystone), ("waystone_top", waystone_top)]


def skyheart(s):
    # The Shardfall Isle's heart: deep rose crystal with a bright core and white facet lines.
    img = noisy(s, [(150, 40, 96), (190, 70, 130), (226, 120, 170)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    d = np.sqrt((xs - 15.5) ** 2 + (ys - 15.5) ** 2)
    img[d < 6, :3] = (250, 190, 220)
    img[d < 3, :3] = (255, 240, 250)
    for k in (-1, 1):
        img[np.abs(ys - 15.5 - k * (xs - 15.5)) < 0.7, :3] = (255, 224, 240)
    return img


TILES += [("skyheart", skyheart)]


def garnet_ore(s):
    """Deep red crystals set in deeprock."""
    img = deeprock(s)
    r = np.random.default_rng(s + 91)
    for _ in range(5):
        cx, cy = r.integers(4, T - 4, 2)
        for dx in range(-2, 3):
            for dy in range(-2, 3):
                if abs(dx) + abs(dy) <= 2:
                    light = 1.25 if dx + dy < 0 else (0.7 if dx + dy > 1 else 1.0)
                    img[(cy + dy) % T, (cx + dx) % T, :3] = np.clip(np.array((150, 30, 46)) * light, 0, 255)
        img[(cy - 1) % T, (cx - 1) % T, :3] = (255, 170, 180)
    return img


# Ores added in the mining update (appended so nothing else moves).
TILES += [("copper_ore", lambda s: ore(s, stone, (196, 110, 60))),
          ("silver_ore", lambda s: ore(s, stone, (214, 222, 232))),
          ("gold_ore", lambda s: ore(s, deeprock, (240, 196, 60))),
          ("garnet_ore", garnet_ore)]



# The Far Reach (four biomes, one per quarter of the island), appended so nothing moves.

def _topped(s, top_fn, base_fn, lo=4, hi=9):
    """A side tile: the base with the top's colour hanging a few pixels down."""
    img = base_fn(s)
    top = top_fn(s + 1)
    r = np.random.default_rng(s)
    for x in range(T):
        d = int(r.integers(lo, hi))
        img[:d, x] = top[:d, x]
    return img


def _stalks(s, colors, count, tall=(10, 26), lean=0.25, tip=None):
    """Thin stalks for a crossed-quad plant, optionally with a coloured tip."""
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    for _ in range(count):
        x = int(r.integers(3, T - 3))
        h = int(r.integers(*tall))
        ln = r.uniform(-lean, lean)
        shade = 0.75 + r.random() * 0.4
        for i in range(h):
            xx = int(round(x + ln * i)) % T
            img[T - 1 - i, xx] = (*np.minimum(np.array(colors[i * len(colors) // h]) * shade, 255), 255)
        if tip is not None:
            xx = int(round(x + ln * (h - 1))) % T
            for dx, dy in ((0, 0), (-1, 0), (1, 0), (0, -1)):
                if 0 <= xx + dx < T and 0 <= T - h + dy < T:
                    img[T - h + dy, xx + dx] = (*tip, 255)
    return img


# Lanternwood (north): deep teal moss, dark leaning trees with violet crowns, glowing pods.
def duskmoss(s):
    img = noisy(s, [(24, 58, 66), (34, 82, 88), (52, 108, 110)], (4, 2))
    dots = np.random.default_rng(s).random((T, T)) < 0.03
    img[dots, :3] = (120, 200, 190)
    return img


def duskmoss_side(s):
    return _topped(s, duskmoss, dirt)


def lantern_pod(s):
    """A hanging seed pod lit from inside: warm amber with darker ribs."""
    img = noisy(s, [(220, 140, 40), (250, 190, 80), (255, 232, 150)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    img[(xs % 8 == 0), :3] = (150, 80, 30)
    d = np.sqrt((xs - 15.5) ** 2 + (ys - 15.5) ** 2)
    img[d < 5, :3] = (255, 246, 200)
    return img


def lantern_fern(s):
    """Curled violet fronds."""
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    for side in (-1, 1, -0.5, 0.5):
        shade = 0.8 + r.random() * 0.3
        for i in range(22):
            t = i / 22
            x = int(round(15.5 + side * t * 11 - side * (t ** 3) * 6))
            y = int(round(T - 1 - t * 22))
            if 0 <= x < T and 0 <= y < T:
                img[y, x] = (*(np.array([96, 64, 150]) * shade), 255)
                if i % 3 == 0 and i > 2:
                    for d in (-2, -1, 1, 2):
                        if 0 <= x + d < T and y + 1 < T:
                            img[y + 1, x + d] = (*(np.array([130, 96, 188]) * shade), 255)
    return img


def duskbell(s):
    """Nodding bell flowers, pale blue, on thin stems."""
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    for x in (8, 15, 23):
        h = int(r.integers(12, 22))
        img[T - h:, x] = (52, 90, 84, 255)
        y = T - h
        img[y:y + 4, x + 1:x + 4] = (150, 200, 236, 255)
        img[y + 3, x + 1:x + 4] = (210, 236, 255, 255)
    return img


# Bone Steppe (east): pale chalk, straw grass, old white bone.
def chalk(s):
    return noisy(s, [(196, 190, 172), (216, 210, 192), (232, 228, 214)], (8, 4))


def chalk_soil(s):
    img = noisy(s, [(170, 150, 92), (196, 176, 110), (222, 204, 140)], (4, 2))
    dots = np.random.default_rng(s).random((T, T)) < 0.05
    img[dots, :3] = (236, 228, 200)
    return img


def chalk_soil_side(s):
    return _topped(s, chalk_soil, chalk)


def bone_block(s):
    img = noisy(s, [(206, 198, 176), (226, 220, 200), (242, 238, 224)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    img[(ys % 16 == 0), :3] = (176, 166, 140)
    r = np.random.default_rng(s)
    for _ in range(14):
        img[int(r.integers(0, T)), int(r.integers(0, T)), :3] = (168, 156, 130)
    return img


def bone_block_top(s):
    """The cut end of a bone: a ring of hard bone round a spongy middle."""
    img = noisy(s, [(206, 198, 176), (232, 226, 208)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    d = np.sqrt((xs - 15.5) ** 2 + (ys - 15.5) ** 2)
    inner = d < 9
    img[inner, :3] = (190, 164, 140)
    holes = inner & (np.random.default_rng(s).random((T, T)) < 0.25)
    img[holes, :3] = (150, 120, 100)
    return img


def pale_grass(s):
    return _stalks(s, [(150, 128, 70), (184, 164, 96), (214, 198, 136)], 18)


def saltbloom(s):
    return _stalks(s, [(110, 120, 80), (130, 140, 96)], 5, tall=(10, 20), lean=0.15, tip=(246, 244, 236))


# Ember Wastes (south): grey ash, black cinder, basalt, glowing vents.
def ash_soil(s):
    img = noisy(s, [(70, 66, 64), (92, 88, 84), (118, 112, 106)], (4, 2))
    dots = np.random.default_rng(s).random((T, T)) < 0.02
    img[dots, :3] = (200, 96, 40)
    return img


def cinder(s):
    img = noisy(s, [(30, 26, 26), (48, 40, 38), (70, 58, 52)], (4, 2))
    dots = np.random.default_rng(s).random((T, T)) < 0.03
    img[dots, :3] = (150, 60, 30)
    return img


def basalt(s):
    """Dark grey-black column faces, with vertical joints."""
    img = noisy(s, [(36, 36, 42), (52, 52, 58), (66, 66, 72)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    img[(xs % 11 == 0), :3] = (22, 22, 26)
    img[(xs % 11 == 1), :3] = (78, 78, 86)
    return img


def basalt_top(s):
    """Hexagonal column ends."""
    img = noisy(s, [(44, 44, 50), (60, 60, 66)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T].astype(float)
    for cx, cy in ((8, 8), (24, 8), (16, 22), (0, 22), (32, 22), (8, 36), (24, 36), (8, -6), (24, -6)):
        dx, dy = np.abs(xs - cx), np.abs(ys - cy)
        hexd = np.maximum(dx * 0.866 + dy * 0.5, dy)
        img[(hexd > 6.2) & (hexd < 7.4), :3] = (24, 24, 28)
    return img


def ember_vent(s):
    """Cracked dark rock with molten light in the cracks."""
    img = basalt_top(s)
    ys, xs = np.mgrid[0:T, 0:T].astype(float)
    for k, (a, b) in enumerate(((0.9, 3.0), (-1.3, 20.0), (0.2, 12.0))):
        crack = np.abs(ys - (a * (xs - 15.5) + 15.5 + np.sin(xs * 0.5 + b) * 2)) < 1.1
        img[crack, :3] = (255, 150, 40)
    d = np.sqrt((xs - 15.5) ** 2 + (ys - 15.5) ** 2)
    img[d < 4, :3] = (255, 220, 120)
    return img


def cinderbloom(s):
    """Black stems with red-orange glowing petals."""
    return _stalks(s, [(40, 30, 28), (60, 40, 34)], 4, tall=(12, 22), lean=0.12, tip=(255, 110, 40))


def ashen_stalk(s):
    return _stalks(s, [(84, 80, 76), (120, 114, 106), (150, 142, 130)], 12, tall=(8, 22), lean=0.35)


# Sky Reef (west): a dried coral reef raised into the sky.
def shell_sand(s):
    img = noisy(s, [(214, 190, 170), (232, 210, 190), (244, 228, 212)], (4, 2))
    r = np.random.default_rng(s)
    for _ in range(10):
        x, y = int(r.integers(1, T - 2)), int(r.integers(1, T - 2))
        img[y, x:x + 2, :3] = (250, 170, 160)
    return img


def reefstone(s):
    """Pink porous stone."""
    img = noisy(s, [(170, 104, 120), (196, 130, 142), (222, 166, 172)], (8, 4))
    holes = np.random.default_rng(s).random((T, T)) < 0.08
    img[holes, :3] = (120, 70, 86)
    return img


def coral_branch(s):
    img = noisy(s, [(200, 96, 80), (226, 124, 100), (246, 160, 130)], (4, 2))
    dots = np.random.default_rng(s).random((T, T)) < 0.12
    img[dots, :3] = (160, 64, 60)
    return img


def coral_tip(s):
    img = noisy(s, [(120, 230, 220), (170, 246, 236), (220, 255, 250)], (8, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    d = np.sqrt((xs - 15.5) ** 2 + (ys - 15.5) ** 2)
    img[d < 6, :3] = (240, 255, 252)
    return img


def reef_fan(s):
    """A sea fan: a flat lattice spreading up from one stem."""
    img = np.zeros((T, T, 4))
    ys, xs = np.mgrid[0:T, 0:T]
    fan = ((xs - 15.5) ** 2 / 169 + (ys - 28) ** 2 / 484 < 1) & (ys < 28)
    lattice = fan & (((xs + ys) % 4 == 0) | ((xs - ys) % 4 == 0))
    img[lattice] = (180, 90, 200, 255)
    img[26:, 15:17] = (120, 60, 140, 255)
    return img


def tube_coral(s):
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    for x in (7, 12, 17, 22, 26):
        h = int(r.integers(8, 20))
        img[T - h:, x:x + 3] = (240, 170, 60, 255)
        img[T - h:, x] = (200, 130, 40, 255)
        img[T - h, x:x + 3] = (130, 70, 20, 255)
    return img


TILES += [("duskmoss", duskmoss), ("duskmoss_side", duskmoss_side),
          ("lanternwood_log_side", lambda s: log_side(s, (34, 26, 36), (62, 48, 64))),
          ("lanternwood_log_top", lambda s: log_top(s, (34, 26, 36), (120, 92, 110))),
          ("lanternwood_leaves", lambda s: leaves(s, ((60, 36, 100), (92, 60, 140), (140, 100, 190)))),
          ("lantern_pod", lantern_pod), ("lantern_fern", lantern_fern), ("duskbell", duskbell),
          ("chalk_soil", chalk_soil), ("chalk_soil_side", chalk_soil_side), ("chalk", chalk),
          ("bone_block", bone_block), ("bone_block_top", bone_block_top),
          ("pale_grass", pale_grass), ("saltbloom", saltbloom),
          ("ash_soil", ash_soil), ("cinder", cinder), ("basalt", basalt), ("basalt_top", basalt_top),
          ("ember_vent", ember_vent), ("cinderbloom", cinderbloom), ("ashen_stalk", ashen_stalk),
          ("shell_sand", shell_sand), ("reefstone", reefstone), ("coral_branch", coral_branch),
          ("coral_tip", coral_tip), ("reef_fan", reef_fan), ("tube_coral", tube_coral)]

def barrel_side(s):
    """An astral barrel's side: weathered upright staves, iron hoops lit from the top left."""
    from drawn_tiles import noise as dnoise, paint, shifted_ramp
    wood = shifted_ramp((40, 30, 34), (132, 100, 74), 6)
    iron = shifted_ramp((22, 22, 30), (112, 116, 132), 5)
    ys, xs = np.mgrid[0:T, 0:T]
    r = np.random.default_rng(s)
    idx = np.zeros((T, T))
    for k in range(4):
        x0 = k * 8
        tone = r.choice([2, 3, 3, 4])
        grain = dnoise((2, 12), s + k * 3)
        cols = slice(x0, x0 + 8)
        idx[:, cols] = tone + np.where(grain[:, cols] > 0.8, 1, np.where(grain[:, cols] < 0.3, -1, 0))
        idx[:, x0] = tone + 1            # lit left edge
        idx[:, x0 + 7] = 0               # dark seam between staves
        idx[:, x0 + 6] = np.minimum(idx[:, x0 + 6], tone - 1)
    img = paint(np.clip(idx, 0, 5), wood)
    # Two iron hoops, rivets on each stave.
    for y0 in (4, 24):
        band = (ys >= y0) & (ys < y0 + 4)
        hidx = np.where(ys == y0, 4, np.where(ys == y0 + 3, 0, 2))
        hidx = np.where((ys == y0 + 1) & (xs % 8 == 3), 4, hidx)
        hidx = np.where((ys == y0 + 2) & (xs % 8 == 3), 1, hidx)
        img[band, :3] = iron[hidx[band]]
        # Shadow the wood just under each hoop.
        img[ys == y0 + 4, :3] *= 0.7
    return img


def barrel_top(s):
    """An astral barrel's lid: boards across, an iron rim and a bung."""
    from drawn_tiles import noise as dnoise, paint, shifted_ramp
    wood = shifted_ramp((44, 32, 34), (146, 112, 80), 6)
    iron = shifted_ramp((22, 22, 30), (112, 116, 132), 5)
    ys, xs = np.mgrid[0:T, 0:T]
    r = np.random.default_rng(s)
    idx = np.zeros((T, T))
    for b in range(4):
        y0 = b * 8
        tone = r.choice([2, 3, 3, 4])
        grain = dnoise((12, 2), s + b * 7)
        rows = slice(y0, y0 + 8)
        idx[rows] = tone + np.where(grain[rows] > 0.8, 1, np.where(grain[rows] < 0.3, -1, 0))
        idx[y0] = tone + 1
        idx[y0 + 7] = 0
    img = paint(np.clip(idx, 0, 5), wood)
    edge = np.minimum.reduce([xs, ys, T - 1 - xs, T - 1 - ys])
    rim = edge < 3
    ridx = np.where(edge == 0, 0, np.where(edge == 1, 3, 1))
    ridx = np.where((edge == 1) & ((xs == 2) | (ys == 2)), 4, ridx)
    img[rim, :3] = iron[ridx[rim]]
    # The bung: a dark plug with a lit top-left.
    plug = (np.abs(xs - 21.5) < 2.5) & (np.abs(ys - 11.5) < 2.5)
    img[plug, :3] = wood[0]
    img[plug & ((xs == 19) | (ys == 9)), :3] = wood[2]
    return img


TILES += [("barrel_side", barrel_side), ("barrel_top", barrel_top)]

# The Hanging Wilds (astral jungle): giant trees with pale mossy bark and deep, glossy leaves.
TILES += [
    ("jungle_log_side", lambda s: log_side(s, (58, 62, 40), (104, 110, 72))),
    ("jungle_log_top", lambda s: log_top(s, (58, 62, 40), (176, 150, 96))),
    ("jungle_leaves", lambda s: leaves(s, ((16, 70, 36), (30, 104, 46), (70, 150, 60)))),
]

def rope(s):
    """A twisted hemp rope down the middle; see-through either side (game::rope)."""
    img = np.zeros((T, T, 4))
    shades = [(96, 70, 40), (140, 106, 62), (176, 140, 88)]
    for y in range(T):
        for x in range(13, 19):
            # Diagonal twists: light on the upper left of each strand.
            k = (x + y) % 6
            c = shades[2] if k == 0 else shades[1] if k < 4 else shades[0]
            if x == 13 or x == 18:
                c = tuple(v * 0.7 for v in shades[0])
            img[y, x] = (*c, 255)
    return img


def hanging_vine(s):
    """One hanging vine strand with leaves (the rope's look for jungle vines)."""
    img = np.zeros((T, T, 4))
    r = np.random.default_rng(s)
    for y in range(T):
        x = 15 + int(round(np.sin(y * 0.35) * 1.0))
        img[y, x] = (46, 78, 30, 255)
        img[y, x + 1] = (62, 98, 38, 255)
        if r.random() < 0.28:
            side = 1 if r.random() < 0.5 else -1
            for k in range(1, 4 + int(r.integers(0, 3))):
                lx = x + (k + 1 if side > 0 else -k)
                if 0 <= lx < T:
                    img[y, lx] = (82, 128, 48, 255) if k < 3 else (66, 108, 40, 255)
                    if y + 1 < T and k > 1:
                        img[y + 1, lx] = (60, 100, 38, 255)
    return img


TILES += [("rope", rope), ("hanging_vine", hanging_vine)]


def foul_water(s):
    """The Flooded Crypt's poisonous water: murky green, a sickly sheen."""
    img = noisy(s, [(34, 70, 40), (52, 100, 48), (96, 140, 60)], (8, 4))
    img[..., 3] = 185
    return img


TILES += [("foul_water", foul_water)]

def main():
    root = os.path.join(os.path.dirname(__file__), "..", "assets", "textures")
    os.makedirs(root, exist_ok=True)
    path = os.path.join(root, "blocks.png")
    only = sys.argv[sys.argv.index("--only") + 1:] if "--only" in sys.argv else None
    if only:
        unknown = [n for n in only if n not in dict(TILES)]
        if unknown:
            sys.exit(f"no tile called {unknown}")
        sheet = np.array(Image.open(path).convert("RGBA"), dtype=float)
    else:
        sheet = np.zeros((ROWS * T, COLS * T, 4))
    for i, (name, fn) in enumerate(TILES):
        if only and name not in only:
            continue
        tile = np.clip(fn(1000 + i * 17), 0, 255)
        r, c = divmod(i, COLS)
        sheet[r * T:(r + 1) * T, c * T:(c + 1) * T] = tile
    Image.fromarray(sheet.astype(np.uint8), "RGBA").save(path)
    with open(os.path.join(root, "blocks.ron"), "w") as f:
        f.write("// Tile name -> index into blocks.png (row-major, 16 tiles per row, 32x32 px each).\n")
        f.write("// Generated by tools/gen_placeholder_art.py. Safe to edit by hand.\n(\n    tile_size: 32,\n    columns: 16,\n    tiles: {\n")
        for i, (name, _) in enumerate(TILES):
            f.write(f'        "{name}": {i},\n')
        f.write("    },\n    variants: {\n")
        for base, (n, turn) in VARIANTS.items():
            names = ", ".join(f'"{base}_{k + 2}"' for k in range(n))
            f.write(f'        "{base}": (tiles: [{names}], turn: {"true" if turn else "false"}),\n')
        f.write("    },\n)\n")
    print(f"wrote {len(only) if only else len(TILES)} tiles")


if __name__ == "__main__":
    main()
