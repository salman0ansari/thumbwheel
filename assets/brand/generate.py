#!/usr/bin/env python3
"""Draws Thumbwheel's pixel-art icon and README headers.

Standard library only. Run from anywhere:

    python3 assets/brand/generate.py

Writes, next to this script:
    icon.png          512x512 app icon (also copied to assets/thumbwheel-icon.png)
    header-light.png  icon + wordmark for light backgrounds
    header-dark.png   icon + wordmark for dark backgrounds
"""

import os
import shutil
import struct
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))

# ---------------------------------------------------------------- palette

PALETTE = {
    ".": None,                       # transparent
    "O": (0x8B, 0x93, 0xA1, 255),    # outline
    "B": (0x1F, 0x24, 0x30, 255),    # body
    "H": (0x3A, 0x41, 0x50, 255),    # body highlight
    "A": (0x3B, 0x82, 0xF6, 255),    # accent (wheel, side buttons, arrows)
    "a": (0x9C, 0xC2, 0xFF, 255),    # accent highlight
    "D": (0x1D, 0x4E, 0xD8, 255),    # accent shade
}

# A mouse seen from above. The two side buttons on its left edge glow in the
# accent colour; the arrows show the direction each one scrolls.
ICON = [
    "......................",
    "..........OOOOOOOO....",
    "........OOBBBOOBBBOO..",
    "........OBBBOAAOBBBO..",
    "..a....OBHBBOaAOBBBBO.",
    ".AAA...OBHBBOAAOBBBBO.",
    "AAAAA..OBHBBOADOBBBBO.",
    ".AAA...OBBBBBOOBBBBBO.",
    ".AAA...OOOOOOOOOOOOOO.",
    ".......OBBBBBBBBBBBBO.",
    "......AABHBBBBBBBBBBO.",
    "......ADBHBBBBBBBBBBO.",
    ".......OBBBBBBBBBBBBO.",
    "......AABBBBBBBBBBBBO.",
    "......ADBBBBBBBBBBBBO.",
    ".......OBBBBBBBBBBBBO.",
    ".AAA...OBBBBBBBBBBBBO.",
    ".AAA....OBBBBBBBBBBO..",
    "AAAAA...OOBBBBBBBBOO..",
    ".ADA......OOOOOOOO....",
    "..D...................",
    "......................",
]

# ---------------------------------------------------------------- font

GLYPHS = {
    "t": [".#..", ".#..", "####", ".#..", ".#..", ".#..", "..##"],
    "h": ["#....", "#....", "####.", "#...#", "#...#", "#...#", "#...#"],
    "u": [".....", ".....", "#...#", "#...#", "#...#", "#...#", ".####"],
    "m": [".....", ".....", "####.", "#.#.#", "#.#.#", "#.#.#", "#.#.#"],
    "b": ["#....", "#....", "####.", "#...#", "#...#", "#...#", "####."],
    "w": [".....", ".....", "#...#", "#.#.#", "#.#.#", "#.#.#", ".#.#."],
    "e": [".....", ".....", ".###.", "#...#", "#####", "#....", ".####"],
    "l": ["##.", ".#.", ".#.", ".#.", ".#.", ".#.", ".##"],
}

WORDMARKS = {
    "light": {"fill": (0x2B, 0x30, 0x3B, 255), "shadow": (0xB4, 0xBA, 0xC5, 255)},
    "dark": {"fill": (0xE6, 0xE9, 0xEF, 255), "shadow": (0x4B, 0x52, 0x63, 255)},
}

# ---------------------------------------------------------------- canvas


class Canvas:
    def __init__(self, width, height):
        self.width, self.height = width, height
        self.pixels = [[(0, 0, 0, 0)] * width for _ in range(height)]

    def block(self, x, y, size, color):
        for yy in range(max(y, 0), min(y + size, self.height)):
            row = self.pixels[yy]
            for xx in range(max(x, 0), min(x + size, self.width)):
                row[xx] = color

    def save(self, path):
        raw = b"".join(
            b"\x00" + b"".join(struct.pack("4B", *px) for px in row) for row in self.pixels
        )

        def chunk(kind, data):
            body = kind + data
            return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

        png = b"\x89PNG\r\n\x1a\n"
        png += chunk(b"IHDR", struct.pack(">IIBBBBB", self.width, self.height, 8, 6, 0, 0, 0))
        png += chunk(b"IDAT", zlib.compress(raw, 9))
        png += chunk(b"IEND", b"")
        with open(path, "wb") as f:
            f.write(png)


def draw_icon(canvas, left, top, unit):
    for y, row in enumerate(ICON):
        for x, key in enumerate(row):
            color = PALETTE[key]
            if color:
                canvas.block(left + x * unit, top + y * unit, unit, color)


def text_width(text):
    return sum(len(GLYPHS[c][0]) for c in text) + len(text) - 1


def draw_text(canvas, text, left, top, unit, fill, shadow):
    """Each font pixel is 2x2 units, with a one-unit drop shadow."""
    for color, offset in ((shadow, 1), (fill, 0)):
        x = left
        for char in text:
            glyph = GLYPHS[char]
            for gy, row in enumerate(glyph):
                for gx, key in enumerate(row):
                    if key == "#":
                        for dy in range(2):
                            for dx in range(2):
                                canvas.block(
                                    x + (gx * 2 + dx + offset) * unit,
                                    top + (gy * 2 + dy + offset) * unit,
                                    unit,
                                    color,
                                )
            x += (len(glyph[0]) + 1) * 2 * unit


def main():
    assert all(len(row) == len(ICON) for row in ICON), "ICON must be square"
    # App icon: 22x22 grid at 22 px per cell, centred on 512x512.
    icon = Canvas(512, 512)
    draw_icon(icon, 14, 14, 22)
    icon_path = os.path.join(HERE, "icon.png")
    icon.save(icon_path)
    shutil.copyfile(icon_path, os.path.join(HERE, "..", "thumbwheel-icon.png"))

    # Headers: icon (22 units) beside a wordmark (15 units tall).
    unit, word = 6, "thumbwheel"
    icon_px = len(ICON) * unit
    text_w = (text_width(word) * 2 + 1) * unit
    text_h = (7 * 2 + 1) * unit
    gap = 5 * unit
    width = icon_px + gap + text_w
    for name, colors in WORDMARKS.items():
        header = Canvas(width, icon_px)
        draw_icon(header, 0, 0, unit)
        draw_text(header, word, icon_px + gap, (icon_px - text_h) // 2, unit, **colors)
        header.save(os.path.join(HERE, f"header-{name}.png"))


if __name__ == "__main__":
    main()
