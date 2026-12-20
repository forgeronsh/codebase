#!/usr/bin/env python3
"""Draw the README banner: the Forgeron lockup, the anvil / the project's name, on a quiet dither field.

Standard library only, so it runs on any machine and in CI. The lockup follows the header of the
Forgeron sites: the anvil of the logo, exactly as tall as the capitals of the name, a slash, the name
in capitals in Forgeron Pixel Bold. The field around it is seeded by the name, so each project gets
its own grain and the same name always gives the same banner; it gathers on the edges and leaves the
middle black.

    python3 scripts/banner.py "my-project"            # writes assets/banner.svg and assets/banner.png
    python3 scripts/banner.py "my-project" --out docs/assets
"""
import argparse
import hashlib
import math
import os
import struct
import zlib

# Forgeron tokens (dark theme): bg, line-strong, a lighter grain, the type, the slash.
BG, DIM, LIT, INK, SLASH = (14, 14, 14), (46, 46, 44), (94, 94, 90), (238, 238, 234), (134, 134, 127)
W, H = 1500, 500             # GitHub's 3:1 social-preview shape
PITCH, DOT = 5, 4            # the field's grid pitch and square size, in px
COLS, ROWS = W // PITCH, H // PITCH

# Forgeron Pixel capitals, figures and the few signs a repository name holds: (top row, rows), on
# rows 0 to 6. Copied from FORGERON_SANS of @forgeron/font (forgeronsh/font); change it there first.
FONT = {
    'A': (0, '##### #...# #...# ##### #...# #...# #...#'),
    'B': (0, '####. #...# #...# ##### #...# #...# #####'),
    'C': (0, '##### #.... #.... #.... #.... #.... #####'),
    'D': (0, '####. #...# #...# #...# #...# #...# ####.'),
    'E': (0, '##### #.... #.... ####. #.... #.... #####'),
    'F': (0, '##### #.... #.... ####. #.... #.... #....'),
    'G': (0, '##### #.... #.... #.### #...# #...# #####'),
    'H': (0, '#...# #...# #...# ##### #...# #...# #...#'),
    'I': (0, '### .#. .#. .#. .#. .#. ###'),
    'J': (0, '....# ....# ....# ....# ....# #...# #####'),
    'K': (0, '#...# #..#. #.#.. ##... #.#.. #..#. #...#'),
    'L': (0, '#.... #.... #.... #.... #.... #.... #####'),
    'M': (0, '#...# ##.## #.#.# #.#.# #...# #...# #...#'),
    'N': (0, '#...# ##..# #.#.# #.#.# #..## #...# #...#'),
    'O': (0, '##### #...# #...# #...# #...# #...# #####'),
    'P': (0, '####. #...# #...# ####. #.... #.... #....'),
    'Q': (0, '##### #...# #...# #...# #.#.# #..## #####'),
    'R': (0, '####. #...# #...# ####. #.#.. #..#. #...#'),
    'S': (0, '##### #.... #.... ##### ....# ....# #####'),
    'T': (0, '##### ..#.. ..#.. ..#.. ..#.. ..#.. ..#..'),
    'U': (0, '#...# #...# #...# #...# #...# #...# #####'),
    'V': (0, '#...# #...# #...# #...# #...# .#.#. ..#..'),
    'W': (0, '#...# #...# #...# #.#.# #.#.# ##.## #...#'),
    'X': (0, '#...# #...# .#.#. ..#.. .#.#. #...# #...#'),
    'Y': (0, '#...# #...# .#.#. ..#.. ..#.. ..#.. ..#..'),
    'Z': (0, '##### ....# ...#. ..#.. .#... #.... #####'),
    '0': (0, '.###. #...# #..## #.#.# ##..# #...# .###.'),
    '1': (0, '..#.. .##.. ..#.. ..#.. ..#.. ..#.. .###.'),
    '2': (0, '.###. #...# ....# ...#. ..#.. .#... #####'),
    '3': (0, '####. ....# ....# .###. ....# ....# ####.'),
    '4': (0, '...#. ..##. .#.#. #..#. ##### ...#. ...#.'),
    '5': (0, '##### #.... ####. ....# ....# #...# .###.'),
    '6': (0, '.###. #.... #.... ####. #...# #...# .###.'),
    '7': (0, '##### ....# ...#. ..#.. .#... .#... .#...'),
    '8': (0, '.###. #...# #...# .###. #...# #...# .###.'),
    '9': (0, '.###. #...# #...# .#### ....# ....# .###.'),
    '-': (3, '###'),
    '_': (6, '#####'),
    '.': (5, '.#. .#.'),
    ' ': (0, '... ... ... ... ... ... ...'),
}

BAYER = [[0, 32, 8, 40, 2, 34, 10, 42], [48, 16, 56, 24, 50, 18, 58, 26],
         [12, 44, 4, 36, 14, 46, 6, 38], [60, 28, 52, 20, 62, 30, 54, 22],
         [3, 35, 11, 43, 1, 33, 9, 41], [51, 19, 59, 27, 49, 17, 57, 25],
         [15, 47, 7, 39, 13, 45, 5, 37], [63, 31, 55, 23, 61, 29, 53, 21]]

# The lockup is drawn on a grid of half text pixels: a pixel of the name is 2x2 cells, the anvil is
# 14 cells tall (as tall as the 7-pixel capitals), Bold widens each glyph by one text pixel.
LOCKUP_H, BOLD, LETTER_GAP, GAP, SLASH_W = 14, 2, 2, 6, 2


def inside_anvil(x, y):
    """The anvil of the logo (viewBox 132), as the Logo component of @forgeron/ui draws it."""
    if x < 0 or y < 0 or x > 132 or y > 132:
        return False
    if x * x + (y - 67) ** 2 < 33 * 33:
        return False
    if y < 100:
        edge = 132 - y if y <= 50.494 else 102 - math.sqrt(max(0, 29 * 29 - (y - 71) ** 2))
        if x > edge:
            return False
    return True


def anvil(n):
    cell = 132 / n
    return [[sum(inside_anvil(x * cell + (i + 0.5) * cell / 4, y * cell + (j + 0.5) * cell / 4)
                 for i in range(4) for j in range(4)) >= 8 for x in range(n)] for y in range(n)]


def name_cells(name):
    text = "".join(ch for ch in name.upper() if ch in FONT).strip() or "PROJECT"
    out = [[] for _ in range(LOCKUP_H)]
    for k, ch in enumerate(text):
        top, rows = FONT[ch]
        rows = rows.split()
        w = len(rows[0])
        glyph = [[False] * (w * 2 + BOLD) for _ in range(LOCKUP_H)]
        for i, row in enumerate(rows):
            for x, px in enumerate(row):
                if px == "#":
                    for dy in range(2):
                        for dx in range(2 + BOLD):
                            glyph[(top + i) * 2 + dy][x * 2 + dx] = True
        for y in range(LOCKUP_H):
            out[y] += ([False] * LETTER_GAP if k else []) + glyph[y]
    return out


def slash():
    w = LOCKUP_H // 2 + SLASH_W - 1
    return [[0 <= x - (LOCKUP_H - 1 - y) // 2 < SLASH_W for x in range(w)] for y in range(LOCKUP_H)]


def lockup(name):
    """The lockup as rows of cells: None (empty), INK or SLASH."""
    parts = [(anvil(LOCKUP_H), INK), (None, GAP), (slash(), SLASH), (None, GAP), (name_cells(name), INK)]
    rows = [[] for _ in range(LOCKUP_H)]
    for cells, col in parts:
        for y in range(LOCKUP_H):
            rows[y] += [None] * col if cells is None else [col if c else None for c in cells[y]]
    return rows


def lattice(seed):
    def at(ix, iy):
        h = hashlib.blake2b(f"{seed}:{ix}:{iy}".encode(), digest_size=4).digest()
        return int.from_bytes(h, "big") / 0xFFFFFFFF
    return at


def value_noise(at, x, y):
    ix, iy = math.floor(x), math.floor(y)
    fx, fy = x - ix, y - iy
    sx, sy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
    top = at(ix, iy) + (at(ix + 1, iy) - at(ix, iy)) * sx
    bottom = at(ix, iy + 1) + (at(ix + 1, iy + 1) - at(ix, iy + 1)) * sx
    return top + (bottom - top) * sy


def field(name, box):
    """Colour of each field cell, or None: grainy, gathered on the edges, a touch more in two corners."""
    grain, voids = lattice(name + "/grain"), lattice(name + "/voids")
    x0, y0, x1, y1 = box
    pad = 40
    k = COLS / 250
    grid = []
    for r in range(ROWS):
        row = []
        for c in range(COLS):
            u, v = c / COLS, r / ROWS
            edge = max(1 - u / 0.35, (u - 0.72) / 0.28, (v - 0.55) / 0.45 * 0.8, 0)
            fbm = sum(value_noise(grain, c / (s * k), r / (s * k)) / (2 ** i) for i, s in enumerate((28, 12, 5)))
            hole = value_noise(voids, c / (22 * k), r / (22 * k))
            val = 0.10 + 0.42 * min(edge, 1) + 0.30 * (fbm / 1.75) - 0.35 * max(hole - 0.62, 0) / 0.38
            val = max(0.0, min(1.0, val))
            # Quiet zone around the lockup.
            px, py = c * PITCH, r * PITCH
            dx = max(x0 - pad - px, px - (x1 + pad), 0) / (pad * 2.2)
            dy = max(y0 - pad - py, py - (y1 + pad), 0) / (pad * 2.2)
            val *= 0.12 + 0.88 * min(1.0, math.hypot(dx, dy))
            # Calm: the grain stays on the sides, the top and the bottom, a little more in the
            # top-left and bottom-right corners, and the middle is left black.
            side = min(max(1 - u / 0.22, (u - 0.78) / 0.22, 0), 1)
            band = min(max(1 - v / 0.16, (v - 0.84) / 0.16, 0), 1) * 0.75
            corner = (max(0, 1 - math.hypot(u, v * 0.6) / 0.42)
                      + max(0, 1 - math.hypot(1 - u, (1 - v) * 0.6) / 0.42))
            val = max(val * (0.25 + 0.75 * (max(side, band) + 0.25 * corner)) - 0.14, 0)
            t = (BAYER[r % 8][c % 8] + 0.5) / 64
            row.append(LIT if val > 0.72 + t * 0.38 else DIM if val > t else None)
        grid.append(row)
    return grid


def layout(name):
    cells = lockup(name)
    cw = len(cells[0])
    unit = 6 if cw * 6 <= W * 0.78 else 5 if cw * 5 <= W * 0.86 else max(1, int(W * 0.86) // cw)
    lw, lh = cw * unit, LOCKUP_H * unit
    x0, y0 = (W - lw) // 2 // PITCH * PITCH, (H - lh) // 2 // PITCH * PITCH
    return cells, unit, (x0, y0, x0 + lw, y0 + lh)


def rects(name):
    """Every square of the banner as (x, y, size, colour), field first."""
    cells, unit, box = layout(name)
    out = []
    for r, row in enumerate(field(name, box)):
        for c, col in enumerate(row):
            if col:
                out.append((c * PITCH, r * PITCH, DOT, col))
    x0, y0 = box[0], box[1]
    for y, row in enumerate(cells):
        for x, col in enumerate(row):
            if col:
                out.append((x0 + x * unit, y0 + y * unit, unit, col))
    return out


def write_svg(squares, path, title):
    paths = {}
    for x, y, s, col in squares:
        paths.setdefault(col, []).append(f"M{x} {y}h{s}v{s}h-{s}z")
    hexa = lambda rgb: "#%02x%02x%02x" % rgb
    body = "".join(f'<path fill="{hexa(k)}" d="{"".join(v)}"/>' for k, v in paths.items())
    with open(path, "w", encoding="utf-8") as fh:
        fh.write(f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}" '
                 f'shape-rendering="crispEdges" role="img" aria-label="{title}"><title>{title}</title>'
                 f'<rect width="{W}" height="{H}" fill="{hexa(BG)}"/>{body}</svg>\n')


def write_png(squares, path):
    pixels = [bytearray(bytes(BG) * W) for _ in range(H)]
    for x, y, s, col in squares:
        run = bytes(col) * s
        for yy in range(y, min(y + s, H)):
            pixels[yy][x * 3:(x + s) * 3] = run
    raw = b"".join(b"\x00" + bytes(row) for row in pixels)
    chunk = lambda tag, data: (struct.pack(">I", len(data)) + tag + data
                               + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF))
    with open(path, "wb") as fh:
        fh.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, 8, 2, 0, 0, 0))
                 + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("name", help="the project's name, written in capitals after the anvil")
    ap.add_argument("--out", default="assets", help="output folder (default: assets)")
    args = ap.parse_args()
    os.makedirs(args.out, exist_ok=True)
    squares = rects(args.name)
    write_svg(squares, os.path.join(args.out, "banner.svg"), args.name)
    write_png(squares, os.path.join(args.out, "banner.png"))
    print(f"{args.out}/banner.svg, {args.out}/banner.png")


if __name__ == "__main__":
    main()
