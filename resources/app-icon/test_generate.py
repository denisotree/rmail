#!/usr/bin/env python3
"""Tests for generate.py: python3 resources/app-icon/test_generate.py"""

import contextlib
import io
import re
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib
from pathlib import Path
from unittest import mock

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

        def winding_of(paths, point_x, point_y):
            total = 0
            for sub in paths:
                for (x0, y0), (x1, y1) in zip(sub, sub[1:] + sub[:1]):
                    if (y0 <= point_y) != (y1 <= point_y):
                        t = (point_y - y0) / (y1 - y0)
                        if x0 + t * (x1 - x0) > point_x:
                            total += 1 if y1 > y0 else -1
            return total

        def inside(sub, point_x, point_y):
            return winding_of([sub], point_x, point_y) != 0

        # The path is the outline, the opening in it and the flap with its
        # folds, in that order: the outline's ring is '#', the flap and
        # folds are '+', the rest of the opening is the body '.', and cells
        # the outline does not reach are the tile 'B'.
        self.assertEqual(len(subpaths), 3)
        outline, opening, flap = subpaths
        envelope = generate.envelope()
        self.assertEqual((len(envelope), len(envelope[0])), (12, 16))
        for row, line in enumerate(envelope):
            for column, char in enumerate(line):
                point = (left + (column + .5) * cell, top + (row + .5) * cell)
                if inside(flap, *point):
                    expected = "+"
                elif inside(outline, *point) and not inside(opening, *point):
                    expected = "#"
                elif inside(opening, *point):
                    expected = "."
                else:
                    expected = "B"
                self.assertEqual(char, expected, f"cell {column},{row}")

    def test_tile_is_symmetric_and_the_envelope_centred(self):
        """The tile's shape mirrors left to right and top to bottom, and the
        envelope's outline has the same margin on every opposite side."""
        shape = [row.replace("#", "B").replace("+", "B").replace(".", "B") for row in generate.GRID]
        self.assertEqual(shape, shape[::-1])
        self.assertEqual(shape, [row[::-1] for row in shape])
        ink = [(x, y) for y, row in enumerate(generate.GRID) for x, char in enumerate(row) if char in "#+."]
        size = len(generate.GRID)
        self.assertEqual(min(x for x, _ in ink), size - 1 - max(x for x, _ in ink))
        self.assertEqual(min(y for _, y in ink), size - 1 - max(y for _, y in ink))
        self.assertEqual((max(x for x, _ in ink) - min(x for x, _ in ink) + 1,
                          max(y for _, y in ink) - min(y for _, y in ink) + 1), generate.ENVELOPE_SIZE)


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
        """The committed outputs are what generate.py makes: --check reads
        them and writes nothing."""
        self.assertEqual(generate.main(["--check"]), 0)

    def test_check_fails_on_a_stale_text_output(self):
        with mock.patch.object(generate, "svg", lambda palette, bleed=False: "<svg/>\n"), \
                contextlib.redirect_stderr(io.StringIO()) as errors:
            self.assertEqual(generate.main(["--check"]), 1)
        self.assertIn("rmail-masked.svg", errors.getvalue())

    def test_check_fails_on_a_stale_raster(self):
        palette = generate.PALETTES["orange"]
        other = generate.png(generate.PALETTES["blue"], 64)
        real = generate.png

        def stale(given, size, opaque=False):
            return other if (given is palette and size == 64 and not opaque) else real(given, size, opaque)

        with mock.patch.object(generate, "png", stale), \
                contextlib.redirect_stderr(io.StringIO()) as errors:
            self.assertEqual(generate.main(["--check"]), 1)
        self.assertIn("rmail-tray.png", errors.getvalue())


class ScreenshotScriptTests(unittest.TestCase):
    def test_empty_sender_list_survives_set_u_on_bash_3(self):
        """macOS's /bin/bash 3.2 treats an empty array as unset under `set -u`,
        so the favicon arguments need the ${array[@]+...} guard."""
        script = (generate.PROJECT / "scripts/generate-screenshots.sh").read_text(encoding="utf-8")
        arguments = re.search(r'^\s*"\$favicon_dir" (.*)$', script, re.MULTILINE).group(1)
        snippet = f'set -eu; sender_addresses=(); favicon_dir=out; set -- "$favicon_dir" {arguments}; echo $#'
        result = subprocess.run(["/bin/bash", "-c", snippet], capture_output=True, text=True)
        self.assertEqual((result.returncode, result.stdout.strip()), (0, "1"), result.stderr)


class DeclarationTests(unittest.TestCase):
    def test_a_stray_file_is_flagged(self):
        project = Path(generate.PROJECT)
        (project / ".tmp").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=project / ".tmp") as root:
            root = Path(root)
            res, assets = root / "res", root / "Assets.xcassets"
            for relative in ("res/drawable/ic_launcher_stray.xml", "res/drawable/ic_notification.xml",
                             "res/mipmap-anydpi-v26/old.xml", "res/mipmap-hdpi/ic_launcher.png", "Assets.xcassets/AppIconBlue.appiconset/old.png",
                             "Assets.xcassets/AppIcon.appiconset/old.png"):
                (root / relative).parent.mkdir(parents=True, exist_ok=True)
                (root / relative).write_bytes(b"")
            (res / "drawable/ic_stat_mail.xml").write_bytes(b"")
            with mock.patch.object(generate, "ANDROID_RES", res), mock.patch.object(generate, "IOS_ASSETS", assets):
                stray = {path.relative_to(root).as_posix() for path in generate.unexpected_files([])
                         if root in path.parents}
        self.assertEqual(stray, {
            "res/drawable/ic_launcher_stray.xml", "res/drawable/ic_notification.xml",
            "res/mipmap-anydpi-v26/old.xml",
            "res/mipmap-hdpi/ic_launcher.png", "Assets.xcassets/AppIconBlue.appiconset/old.png",
            "Assets.xcassets/AppIcon.appiconset/old.png"})

    def test_any_stray_drawable_fails_the_check(self):
        """Not only ic_launcher* names: the hand-made drawables are the only
        files in res/drawable that generate.py does not make."""
        project = Path(generate.PROJECT)
        (project / ".tmp").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=project / ".tmp") as root:
            res = Path(root) / "res"
            (res / "drawable").mkdir(parents=True)
            (res / "drawable/ic_notification.xml").write_bytes(b"")
            (res / "drawable/ic_stat_mail.xml").write_bytes(b"")
            known = [*generate.expected_text(), *generate.expected_rasters()]
            with mock.patch.object(generate, "ANDROID_RES", res):
                with self.assertRaisesRegex(ValueError, r"^Unexpected icon files: [^,]*ic_notification\.xml$"):
                    generate.check_unexpected(known)
        self.assertEqual(generate.HAND_MADE_DRAWABLES, {"ic_stat_mail.xml"})
        self.assertTrue((generate.ANDROID_RES / "drawable/ic_stat_mail.xml").is_file())

    def test_expected_files_are_not_flagged(self):
        known = [*generate.expected_text(), *generate.expected_rasters()]
        self.assertEqual(generate.unexpected_files(known), [])

    def test_ios_master_contents_must_match_the_files_it_lists(self):
        generate.check_ios_master()
        wrong = {**generate.IOS_MASTER_FILES, "AppIcon-60@3x.png": 181}
        with mock.patch.object(generate, "IOS_MASTER_FILES", wrong):
            with self.assertRaisesRegex(ValueError, "AppIcon-60@3x.png"):
                generate.check_ios_master()
        missing = {name: size for name, size in generate.IOS_MASTER_FILES.items() if name != "AppIcon-76@2x-ipad.png"}
        with mock.patch.object(generate, "IOS_MASTER_FILES", missing):
            with self.assertRaisesRegex(ValueError, "AppIcon-76@2x-ipad.png"):
                generate.check_ios_master()

    def test_ios_release_tints_with_the_tile_color(self):
        script = (generate.PROJECT / "scripts/ios-release.py").read_text(encoding="utf-8")
        tint = re.search(r'TINT_COLOR = "(#[0-9A-Fa-f]{6})"', script).group(1)
        self.assertEqual(tint.upper(), generate.PALETTES["orange"]["B"].upper())


if __name__ == "__main__":
    unittest.main()
