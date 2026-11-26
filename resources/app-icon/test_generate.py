#!/usr/bin/env python3
"""Tests for generate.py: python3 resources/app-icon/test_generate.py"""

import re
import struct
import sys
import unittest
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import generate  # noqa: E402

SOURCE = Path(__file__).resolve().parent / "source" / "envelope.svg"


def decode_png(data):
    """Returns (width, height, color type, rows of pixel tuples). Only the
    unfiltered 8-bit RGB and RGBA PNGs generate.py writes."""
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    position, idat = 8, b""
    while position < len(data):
        length, kind = struct.unpack(">I4s", data[position:position + 8])
        body = data[position + 8:position + 8 + length]
        if kind == b"IHDR":
            width, height, depth, color = struct.unpack(">IIBB", body[:10])
        elif kind == b"IDAT":
            idat += body
        position += 12 + length
    assert depth == 8 and color in (2, 6)
    step = 4 if color == 6 else 3
    raw = zlib.decompress(idat)
    stride = width * step + 1
    rows = []
    for y in range(height):
        line = raw[y * stride:(y + 1) * stride]
        assert line[0] == 0, "generate.py writes unfiltered rows"
        rows.append([tuple(line[1 + x * step:1 + (x + 1) * step]) for x in range(width)])
    return width, height, color, rows


def rgb(color):
    return tuple(int(color[index:index + 2], 16) for index in (1, 3, 5))


class GridTests(unittest.TestCase):
    def test_grid_is_rectangular_and_uses_known_cells(self):
        self.assertEqual(len({len(row) for row in generate.GRID}), 1)
        self.assertLessEqual(set("".join(generate.GRID)), set(" B#+."))

    def test_palettes_cover_every_icon(self):
        self.assertEqual(list(generate.PALETTES), ["orange", "blue", "graphite", "green", "light", "purple"])
        for palette in generate.PALETTES.values():
            self.assertEqual(set(palette), set("B#+."))

    def test_envelope_is_the_source_drawing_cell_by_cell(self):
        """The envelope in GRID is the source path rasterized on its own
        6.1484-unit cells, with no interpolation."""
        source = SOURCE.read_text(encoding="utf-8")
        self.assertNotIn("<text", source, "the credit lines are not part of the copy")
        path = re.search(r' d="([^"]+)"', source).group(1)
        subpaths, x, y, command = [], 0.0, 0.0, None
        tokens = re.findall(r"[a-zA-Z]|-?\d+\.?\d*", path)
        index = 0
        while index < len(tokens):
            if tokens[index].isalpha():
                command = tokens[index]
                index += 1
                if command == "z":
                    # The current point returns to the subpath's start.
                    x, y = subpaths[-1][0]
                continue
            if command == "m":
                x, y = x + float(tokens[index]), y + float(tokens[index + 1])
                subpaths.append([(x, y)])
                index += 2
                command = "l"
            elif command == "h":
                x += float(tokens[index]); index += 1; subpaths[-1].append((x, y))
            elif command == "v":
                y += float(tokens[index]); index += 1; subpaths[-1].append((x, y))
            else:
                x, y = x + float(tokens[index]), y + float(tokens[index + 1])
                index += 2
                subpaths[-1].append((x, y))
        left = min(p[0] for s in subpaths for p in s)
        top = min(p[1] for s in subpaths for p in s)
        cell = 6.1484

        def winding(point_x, point_y):
            total = 0
            for sub in subpaths:
                for (x0, y0), (x1, y1) in zip(sub, sub[1:] + sub[:1]):
                    if (y0 <= point_y) != (y1 <= point_y):
                        t = (point_y - y0) / (y1 - y0)
                        if x0 + t * (x1 - x0) > point_x:
                            total += 1 if y1 > y0 else -1
            return total

        envelope = generate.envelope()
        self.assertEqual((len(envelope), len(envelope[0])), (12, 16))
        for row, line in enumerate(envelope):
            for column, char in enumerate(line):
                ink = winding(left + (column + .5) * cell, top + (row + .5) * cell) != 0
                self.assertEqual(char in "#+", ink, f"cell {column},{row}")

    def test_envelope_sits_in_the_grid(self):
        envelope = generate.envelope()
        top = (len(generate.GRID) - len(envelope)) // 2
        left = (len(generate.GRID[0]) - len(envelope[0])) // 2
        for row, line in enumerate(envelope):
            for column, char in enumerate(line):
                if char in "#+.":
                    self.assertEqual(generate.GRID[top + row][left + column], char)


class OutputTests(unittest.TestCase):
    def test_png_has_no_blended_pixels(self):
        for name, palette in generate.PALETTES.items():
            allowed = {rgb(color) for color in palette.values()}
            for size in (64, 256, 512):
                width, height, color, rows = decode_png(generate.png(palette, size))
                self.assertEqual((width, height, color), (size, size, 6))
                for row in rows:
                    for r, g, b, a in row:
                        self.assertTrue(a == 0 or (a == 255 and (r, g, b) in allowed),
                                        f"{name} {size}: blended pixel {(r, g, b, a)}")

    def test_png_scales_whole_cells_where_it_can(self):
        palette = generate.PALETTES["orange"]
        width = len(generate.GRID[0])
        _, _, _, rows = decode_png(generate.png(palette, width * 4))
        for y, line in enumerate(generate.GRID):
            for x, char in enumerate(line):
                expected = (0, 0, 0, 0) if char == " " else (*rgb(palette[char]), 255)
                self.assertEqual({rows[y * 4 + j][x * 4 + i] for i in range(4) for j in range(4)}, {expected})

    def test_svg_is_crisp(self):
        for name, palette in generate.PALETTES.items():
            svg = generate.svg(palette)
            self.assertIn('shape-rendering="crispEdges"', svg, name)
            self.assertEqual(svg.count("<rect"), sum(char != " " for row in generate.GRID for char in row))

    def test_ios_icons_have_no_alpha(self):
        palette = generate.PALETTES["orange"]
        _, _, color, rows = decode_png(generate.png(palette, 64, opaque=True))
        self.assertEqual(color, 2)
        self.assertEqual(rows[0][0], rgb(palette["B"]), "the corners are tile color, not transparent")

    def test_macos_icon_leaves_the_grid_margin_and_shadow(self):
        palette = generate.PALETTES["orange"]
        _, _, _, rows = decode_png(generate.macos_png(palette, 256))
        self.assertEqual(rows[0][128][3], 0, "the margin above the shadow is clear")
        below = rows[256 - 20][128]
        self.assertTrue(0 < below[3] < 255 and below[:3] == (0, 0, 0), f"shadow under the tile: {below}")
        _, _, _, flat = decode_png(generate.macos_png(palette, 256, shadow=False))
        self.assertEqual(flat[256 - 20][128][3], 0)

    def test_all_outputs_declared(self):
        self.assertEqual(generate.main([]), 0)
        self.assertEqual(generate.main(["--check"]), 0)


if __name__ == "__main__":
    unittest.main()
