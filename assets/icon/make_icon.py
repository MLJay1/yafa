"""Draws the app icon: yafa.svg, yafa.ico (Windows) and PNGs (window, Linux, settings).

Run `python assets/icon/make_icon.py` after changing it. Needs nothing but Python.
The letter is redrawn from https://www.flaticon.com/free-icon/letter-y_12440735.
It stands on a rounded cream square, which can be seen on any background. The other icons to
choose from in the settings are the same on a black square, and the letter alone. That one has
a cream outline, so that its black side stays visible on dark backgrounds.
"""

import math
import struct
import zlib
from pathlib import Path

LETTER = [(83, 32), (188, 32), (237, 132), (278, 32), (385, 32), (429, 125),
          (330, 332), (330, 480), (231, 480), (185, 389), (185, 254)]
FACES = [
    [(100, 43), (182, 43), (225, 153), (191, 237)],
    [(286, 43), (366, 43), (273, 237), (273, 378), (196, 378), (196, 260)],
]
INK = (14, 14, 14)
CREAM = (251, 248, 223)
OUTLINE = 20
HEIGHT = 448
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
# How many units of the letter a square is wide, and how round its corners are.
TILE = 592
TILE_RADIUS = 0.22
WHITE = (255, 255, 255)
# The square, the letter, its two faces and the line between letter and square.
TILES = {"tile": (CREAM, INK, WHITE, None), "dark-tile": (INK, INK, CREAM, CREAM)}


def distance(polygon, x, y):
    """How far a point is from the edge of a polygon. Negative inside."""
    nearest, sign = math.inf, 1
    for (ax, ay), (bx, by) in zip(polygon, polygon[1:] + polygon[:1]):
        ex, ey, wx, wy = bx - ax, by - ay, x - ax, y - ay
        t = max(0, min(1, (wx * ex + wy * ey) / (ex * ex + ey * ey)))
        nearest = min(nearest, math.hypot(wx - ex * t, wy - ey * t))
        if (ay > y) != (by > y) and x < ex * (y - ay) / ey + ax:
            sign = -sign
    return sign * nearest


def draw(size):
    """RGBA pixels. Small icons get lines that are thicker in relation."""
    outline = max(OUTLINE, HEIGHT / (size - 2))
    unit = (HEIGHT + 2 * outline) / size
    # Lines of the original are 11 units wide.
    thicker = max(0, 0.8 * unit - 11) if size < 40 else 0
    pixels = bytearray()
    for row in range(size):
        for column in range(size):
            x = 256 + (column + 0.5 - size / 2) * unit
            y = 256 + (row + 0.5 - size / 2) * unit
            letter = distance(LETTER, x, y)
            face = min(distance(f, x, y) for f in FACES) + thicker
            opacity, ink, cream = (
                max(0, min(1, 0.5 - d / unit)) for d in (letter - outline, letter, face))
            color = [c + (i - c) * ink * (1 - cream) for c, i in zip(CREAM, INK)]
            pixels += bytes(round(c) for c in color) + bytes([round(opacity * 255)])
    return bytes(pixels)


def draw_tile(size, square, letter_color, face_color, line_color):
    """RGBA pixels of the letter on a rounded square."""
    unit = TILE / size
    half = TILE / 2 - (0.02 * TILE if size >= 32 else 0)
    radius = 2 * half * TILE_RADIUS
    thicker = max(0, 0.8 * unit - 11) if size < 40 else 0
    line = max(9, 0.9 * unit)
    pixels = bytearray()
    for row in range(size):
        for column in range(size):
            x = 256 + (column + 0.5 - size / 2) * unit
            y = 256 + (row + 0.5 - size / 2) * unit
            dx, dy = abs(x - 256) - half + radius, abs(y - 256) - half + radius
            corner = math.hypot(max(dx, 0), max(dy, 0)) + min(max(dx, dy), 0) - radius
            letter = distance(LETTER, x, y)
            face = min(distance(f, x, y) for f in FACES) + thicker
            color = square
            layers = [(letter, letter_color), (face, face_color)]
            if line_color:
                layers.insert(0, (letter - line, line_color))
            for d, paint in layers:
                amount = max(0, min(1, 0.5 - d / unit))
                color = [c + (p - c) * amount for c, p in zip(color, paint)]
            opacity = max(0, min(1, 0.5 - corner / unit))
            pixels += bytes(round(c) for c in color) + bytes([round(opacity * 255)])
    return bytes(pixels)


def png(size, rgba):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    rows = b"".join(b"\0" + rgba[i:i + size * 4] for i in range(0, len(rgba), size * 4))
    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b""))


def bitmap(size, rgba):
    """The format of small images in .ico files, which older programs expect."""
    rows = [rgba[i:i + size * 4] for i in range(0, len(rgba), size * 4)]
    colors = b"".join(bytes([r[i + 2], r[i + 1], r[i], r[i + 3]])
                      for r in reversed(rows) for i in range(0, size * 4, 4))
    mask = bytes((size + 31) // 32 * 4 * size)
    return struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0) + colors + mask


def ico(images):
    offset = 6 + 16 * len(images)
    entries, data = b"", b""
    for size, content in images:
        entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32,
                               len(content), offset + len(data))
        data += content
    return struct.pack("<HHH", 0, 1, len(images)) + entries + data


def svg(square, letter_color, face_color, line_color):
    """The same as `draw_tile`, for tiles without a line around the letter."""
    assert line_color is None

    def path(polygon):
        return "M" + " ".join(f"{x},{y}" for x, y in polygon) + "Z"

    def paint(color):
        return "#%02x%02x%02x" % color

    start = 256 - TILE / 2
    side = TILE * 0.96
    corner = 256 - side / 2
    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="{start:g} {start:g} {TILE} {TILE}">
  <rect x="{corner:g}" y="{corner:g}" width="{side:g}" height="{side:g}" rx="{side * TILE_RADIUS:g}" fill="{paint(square)}"/>
  <path d="{path(LETTER)}" fill="{paint(letter_color)}"/>
  <path d="{" ".join(map(path, FACES))}" fill="{paint(face_color)}"/>
</svg>
"""


if __name__ == "__main__":
    folder = Path(__file__).parent
    drawn = {size: draw_tile(size, *TILES["tile"]) for size in ICO_SIZES}
    (folder / "yafa.svg").write_text(svg(*TILES["tile"]), encoding="utf-8", newline="\n")
    (folder / "yafa.png").write_bytes(png(256, drawn[256]))
    for size in (48, 128):
        (folder / f"letter-{size}.png").write_bytes(png(size, draw(size)))
        for name, colors in TILES.items():
            (folder / f"{name}-{size}.png").write_bytes(png(size, draw_tile(size, *colors)))
    (folder / "yafa.ico").write_bytes(ico(
        [(s, png(s, p) if s == 256 else bitmap(s, p)) for s, p in drawn.items()]))
