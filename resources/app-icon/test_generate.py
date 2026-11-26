#!/usr/bin/env python3
"""Tests for generate.py: python3 resources/app-icon/test_generate.py"""

import contextlib
import io
import math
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
# Everforest: the tile is dark bg0, the envelope's ink its green.
TILE = (0x2D, 0x35, 0x3B)
INK = (0xA7, 0xC0, 0x80)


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


def source_subpaths():
    """The source path's subpaths as lists of corner points. After a closepath
    the next relative move starts from the subpath's start."""
    path = re.search(r' d="([^"]+)"', SOURCE.read_text(encoding="utf-8")).group(1)
    subpaths, x, y, command = [], 0.0, 0.0, None
    tokens = re.findall(r"[a-zA-Z]|-?\d+\.?\d*", path)
    index = 0
    while index < len(tokens):
        if tokens[index].isalpha():
            command = tokens[index]
            index += 1
            if command == "z":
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
    return subpaths


def winding(subpaths, point_x, point_y):
    total = 0
    for sub in subpaths:
        for (x0, y0), (x1, y1) in zip(sub, sub[1:] + sub[:1]):
            if (y0 <= point_y) != (y1 <= point_y):
                t = (point_y - y0) / (y1 - y0)
                if x0 + t * (x1 - x0) > point_x:
                    total += 1 if y1 > y0 else -1
    return total


def envelope_pixels(rows, box):
    left, top, width, height = box
    return [rows[y][left:left + width] for y in range(top, top + height)]


class GridTests(unittest.TestCase):
    def test_grid_is_two_symbols_in_a_rectangle(self):
        self.assertEqual({len(row) for row in generate.GRID}, {16})
        self.assertEqual(len(generate.GRID), 12)
        self.assertEqual(set("".join(generate.GRID)), set("#."))

    def test_grid_is_the_source_drawing_cell_by_cell(self):
        """The ink in GRID is where the source path, filled as an SVG fills it
        (nonzero), covers the center of its own 6.1484-unit cells."""
        source = SOURCE.read_text(encoding="utf-8")
        self.assertNotIn("<text", source, "the credit lines are not part of the copy")
        subpaths = source_subpaths()
        self.assertEqual(len(subpaths), 3)
        points = [point for sub in subpaths for point in sub]
        left, top = min(x for x, _ in points), min(y for _, y in points)
        self.assertEqual((round(left, 4), round(top, 4)), generate.SOURCE_ORIGIN)
        self.assertAlmostEqual((max(x for x, _ in points) - left) / 16, generate.SOURCE_CELL, places=2)
        self.assertAlmostEqual((max(y for _, y in points) - top) / 12, generate.SOURCE_CELL, places=2)
        for row, line in enumerate(generate.GRID):
            for column, char in enumerate(line):
                inside = winding(subpaths, left + (column + .5) * generate.SOURCE_CELL,
                                 top + (row + .5) * generate.SOURCE_CELL) != 0
                self.assertEqual(char, "#" if inside else ".", f"cell {column},{row}")

    def test_one_tile_color_and_the_ink_of_the_source(self):
        self.assertEqual((generate.TILE_COLOR, generate.INK_COLOR), ("#2D353B", "#A7C080"))
        self.assertNotIn("fill=", SOURCE.read_text(encoding="utf-8"), "the source path has no fill, so the ink is ours to set")


class OutputTests(unittest.TestCase):
    def test_envelope_area_has_only_ink_and_tile_colors(self):
        """No blending inside the envelope's box, at any size of any output
        that carries the tile: each pixel is the ink or the tile's color, and
        as opaque as the tile is there (the tile's own edge may be
        anti-aliased, and nothing is drawn outside it)."""
        for size in (16, 20, 29, 32, 40, 64, 120, 167, 256, 512, 1024):
            for opaque in (False, True):
                width, height, color, rows = decode_png(generate.png(size, opaque=opaque))
                self.assertEqual((width, height, color), (size, size, 2 if opaque else 6))
                left, top, box_width, box_height = generate.envelope_box(size)
                coverage = generate.tile_alpha(size)
                for y in range(top, top + box_height):
                    for x in range(left, left + box_width):
                        pixel = rows[y][x]
                        self.assertIn(pixel[:3], (TILE, INK), f"{size}: {pixel}")
                        if not opaque:
                            self.assertEqual(pixel[3], coverage[y][x], f"{size}: {x},{y}")
        for canvas in generate.MACOS_GRID:
            _, _, _, rows = decode_png(generate.macos_png(canvas))
            body = generate.MACOS_GRID[canvas][0]
            margin = (canvas - body) // 2
            left, top, width, height = generate.envelope_box(body)
            coverage = generate.tile_alpha(body)
            for y in range(top, top + height):
                for x in range(left, left + width):
                    pixel = rows[margin + y][margin + x]
                    self.assertIn(pixel[:3], (TILE, INK), f"{canvas}: {pixel}")
                    self.assertEqual(pixel[3], coverage[y][x], f"{canvas}: {x},{y}")

    def test_the_envelope_never_pokes_out_of_the_tile(self):
        """On the 16 px tile the envelope reaches the rounded corners; the
        pixels of its box there are as transparent as the tile, not drawn over
        the clear corner."""
        _, _, _, rows = decode_png(generate.png(16))
        left, top, width, height = generate.envelope_box(16)
        clipped = [(x, y) for y in range(top, top + height) for x in range(left, left + width)
                   if generate.tile_alpha(16)[y][x] < 255]
        self.assertTrue(clipped, "the envelope's box meets the rounded corner at 16 px")
        for x, y in clipped:
            self.assertLess(rows[y][x][3], 255, (x, y))
        for y in range(16):
            for x in range(16):
                self.assertLessEqual(rows[y][x][3], generate.tile_alpha(16)[y][x])
        self.assertEqual(rows[0][0][3], 0)

    def test_cells_are_whole_pixels_where_the_size_allows(self):
        """Every source cell is a block of c x c pixels, the same c across the
        envelope, at the sizes the app and the stores use."""
        for size in (64, 120, 256, 512, 1024):
            left, top, width, height = generate.envelope_box(size)
            cell = width // 16
            self.assertGreaterEqual(cell, 1, size)
            self.assertEqual((width, height), (16 * cell, 12 * cell), size)
            _, _, _, rows = decode_png(generate.png(size))
            for y, line in enumerate(generate.GRID):
                for x, char in enumerate(line):
                    expected = INK if char == "#" else TILE
                    block = {rows[top + y * cell + j][left + x * cell + i][:3]
                             for i in range(cell) for j in range(cell)}
                    self.assertEqual(block, {expected}, f"{size}: cell {x},{y}")

    def test_no_size_samples_fewer_pixels_than_cells(self):
        """Every tile that carries the envelope draws a cell in one pixel or
        more, whole; the smallest macOS canvas has no margin to make room."""
        sizes = {1024, 512, 256, *generate.IOS_MASTER_FILES.values(), *(body for body, _ in generate.MACOS_GRID.values())}
        for size in sorted(sizes):
            left, top, width, height = generate.envelope_box(size)
            self.assertGreaterEqual(width, 16, size)
            self.assertEqual((width % 16, height % 12, width // 16 == height // 12), (0, 0, True), size)
            self.assertLessEqual(left + width, size, size)
        self.assertEqual(generate.MACOS_GRID[16][0], 16)
        with self.assertRaises(ValueError):
            generate.envelope_box(15)

    def test_envelope_is_centered(self):
        for size in (64, 256, 1024):
            left, top, width, height = generate.envelope_box(size)
            self.assertLessEqual(abs(left - (size - left - width)), 1)
            self.assertLessEqual(abs(top - (size - top - height)), 1)

    def test_tile_is_a_smooth_rounded_square(self):
        _, _, _, rows = decode_png(generate.png(256))
        self.assertEqual(rows[0][0][3], 0, "the corner is clear")
        self.assertEqual((rows[0][128][3], rows[128][0][3], rows[255][128][3]), (255, 255, 255))
        edge = [pixel for line in rows[:60] for pixel in line[:60] if 0 < pixel[3] < 255]
        self.assertGreater(len(edge), 20, "the corner is anti-aliased, not stepped")
        for line in rows:
            for pixel in line:
                if pixel[3] == 255:
                    self.assertIn(pixel[:3], (TILE, INK))
                elif pixel[3]:
                    self.assertEqual(pixel[:3], TILE, "only the edge blends, and with nothing but transparency")

    def test_tray_is_a_black_silhouette_of_alpha_0_or_255(self):
        for size in generate.TRAY_SIZES.values():
            width, height, color, rows = decode_png(generate.tray_png(size))
            self.assertEqual((width, height, color), (size, size, 6))
            cell = size // 18
            left, top = (size - 16 * cell) // 2, (size - 12 * cell) // 2
            for y, line in enumerate(rows):
                for x, pixel in enumerate(line):
                    column, row = (x - left) // cell, (y - top) // cell
                    ink = x >= left and y >= top and column < 16 and row < 12 and generate.GRID[row][column] == "#"
                    self.assertEqual(pixel, (0, 0, 0, 255 if ink else 0), f"{size}: {x},{y}")

    def test_tray_sizes_are_the_menu_bar_sizes(self):
        self.assertEqual(generate.TRAY_SIZES, {"rmail-tray.png": 18, "rmail-tray@2x.png": 36})

    def test_ios_icons_have_no_alpha(self):
        _, _, color, rows = decode_png(generate.png(64, opaque=True))
        self.assertEqual(color, 2)
        self.assertEqual(rows[0][0], TILE, "iOS masks a full-bleed square")

    def test_macos_icon_leaves_the_grid_margin_and_shadow(self):
        _, _, _, rows = decode_png(generate.macos_png(256))
        self.assertEqual(rows[0][128][3], 0, "the margin above the shadow is clear")
        below = rows[256 - 20][128]
        self.assertTrue(0 < below[3] < 255 and below[:3] == (0, 0, 0), f"shadow under the tile: {below}")
        self.assertEqual(rows[128][128][3], 255)

    def test_svg_is_the_source_path_on_the_tile(self):
        source = re.search(r' d="([^"]+)"', SOURCE.read_text(encoding="utf-8")).group(1)
        masked = generate.svg()
        self.assertIn(f'd="{source}"', masked)
        self.assertEqual(set(re.findall(r'fill="([^"]+)"', masked)), {"#2D353B", "#A7C080"})
        self.assertRegex(masked, r'<rect[^>]* rx="[\d.]+"')
        self.assertLess(masked.count("<"), 12, "a tile and a path, not a rect for each pixel")
        bleed = generate.svg(bleed=True)
        self.assertNotIn(" rx=", bleed)
        self.assertIn(f'd="{source}"', bleed)

    def test_all_outputs_declared(self):
        """The committed outputs are what generate.py makes: --check reads
        them and writes nothing."""
        self.assertEqual(generate.main(["--check"]), 0)

    def test_check_fails_on_a_stale_text_output(self):
        with mock.patch.object(generate, "svg", lambda bleed=False: "<svg/>\n"), \
                contextlib.redirect_stderr(io.StringIO()) as errors:
            self.assertEqual(generate.main(["--check"]), 1)
        self.assertIn("rmail-masked.svg", errors.getvalue())

    def test_check_fails_on_a_stale_raster(self):
        real = generate.tray_png

        def stale(size):
            return real(size) if size != 36 else generate.png(36)

        with mock.patch.object(generate, "tray_png", stale), \
                contextlib.redirect_stderr(io.StringIO()) as errors:
            self.assertEqual(generate.main(["--check"]), 1)
        self.assertIn("rmail-tray@2x.png", errors.getvalue())


class OneIconTests(unittest.TestCase):
    def test_there_are_no_variants(self):
        self.assertFalse((generate.ROOT / "variants").exists())
        sets = sorted(path.name for path in generate.IOS_ASSETS.glob("*.appiconset"))
        self.assertEqual(sets, ["AppIcon.appiconset"])
        manifest = (generate.ANDROID_MAIN / "AndroidManifest.xml").read_text(encoding="utf-8")
        self.assertNotIn("activity-alias", manifest)
        self.assertEqual(manifest.count("android.intent.category.LAUNCHER"), 1)
        self.assertNotIn("ALTERNATE_APPICON_NAMES", generate.IOS_PROJECT.read_text(encoding="utf-8"))
        names = [path.name for path in generate.ANDROID_RES.glob("*/ic_launcher*")]
        self.assertFalse([name for name in names if re.search(r"_(blue|graphite|green|light|purple)", name)])
        for module in ("PALETTES", "VARIANTS"):
            self.assertFalse(hasattr(generate, module), module)

    def test_the_icon_picker_is_gone(self):
        """A source scan, since a compiled UI cannot show what it lacks: no
        picker component, variant enum, choose callback or availability flag
        in the UI, and no General search keyword for the app icon."""
        ui = generate.PROJECT / "ui"
        self.assertFalse((ui / "components/app-icon-picker.slint").exists())
        text = "\n".join(path.read_text(encoding="utf-8") for path in ui.rglob("*.slint"))
        for name in ("AppIconPicker", "AppIconVariant", "AppIconOption", "app-icon-picker",
                     "AppIcon.available", "AppIcon.choose", "AppIcon.options", "AppIcon.variant"):
            self.assertNotIn(name, text, name)
        self.assertNotIn("palette app icon dock taskbar launcher", text)
        self.assertNotIn("callback choose", (ui / "app-icon.slint").read_text(encoding="utf-8"))

    def test_no_icon_setting_is_left_in_the_rust_sources(self):
        """A source scan: no app icon setter, Settings field, enum, or
        import/export key. It would catch the picker's plumbing coming back:
        `Mail::set_app_icon`, `Settings.app_icon`, `models::AppIcon` and the
        data export or import reading `settings.app_icon`. The old `appIcon`
        key in stored settings is still read by nothing, and tested in core."""
        sources = [*(generate.PROJECT / "src").rglob("*.rs"),
                   *(generate.PROJECT / "crates/rmail-core/src").rglob("*.rs")]
        pattern = re.compile(r'\bset_app_icon\b|\bpub app_icon\b|\.app_icon\b|models::AppIcon\b'
                             r'|\benum AppIcon\b|\bshow_app_icon\b')
        found = [f"{path.relative_to(generate.PROJECT)}: {match.group(0)}" for path in sources
                 for match in pattern.finditer(path.read_text(encoding="utf-8"))]
        self.assertEqual(found, [])

    def test_android_icon_is_a_colour_background_and_the_source_vector(self):
        files = generate.android_files()
        self.assertEqual(files["values/ic_launcher_background.xml"].count("#2D353B"), 1)
        self.assertIn('<color name="ic_launcher_background">', files["values/ic_launcher_background.xml"])
        for directory in ("mipmap-anydpi-v26", "mipmap-anydpi-v33"):
            for shape in ("ic_launcher", "ic_launcher_round"):
                text = files[f"{directory}/{shape}.xml"]
                self.assertIn('<background android:drawable="@color/ic_launcher_background"', text)
                self.assertIn('<foreground android:drawable="@drawable/ic_launcher_foreground"', text)
                self.assertEqual("monochrome" in text, directory.endswith("v33"))
        source = re.search(r' d="([^"]+)"', SOURCE.read_text(encoding="utf-8")).group(1)
        foreground = files["drawable/ic_launcher_foreground.xml"]
        self.assertIn(f'android:pathData="{source}"', foreground)
        self.assertIn('android:fillColor="#FFA7C080"', foreground)
        self.assertIn('android:fillColor="#FF000000"', files["drawable/ic_launcher_monochrome.xml"])
        self.assertIn(f'android:pathData="{source}"', files["drawable/ic_launcher_monochrome.xml"])
        # The drawing stays inside the 66 dp that every launcher mask shows.
        number = lambda name: float(re.search(rf'android:{name}="([-\d.]+)"', foreground).group(1))
        scale = number("scaleX")
        self.assertEqual(scale, number("scaleY"))
        left = number("translateX") + generate.SOURCE_ORIGIN[0] * scale
        top = number("translateY") + generate.SOURCE_ORIGIN[1] * scale
        right, bottom = left + 16 * generate.SOURCE_CELL * scale, top + 12 * generate.SOURCE_CELL * scale
        for edge, low, high in ((left, 21, 87), (right, 21, 87), (top, 21, 87), (bottom, 21, 87)):
            self.assertGreaterEqual(edge, low)
            self.assertLessEqual(edge, high)
        # Every corner is inside the circle that the roundest launcher mask
        # shows: 33 dp around the middle.
        for corner_x in (left, right):
            for corner_y in (top, bottom):
                self.assertLessEqual(math.hypot(corner_x - 54, corner_y - 54), 33, (corner_x, corner_y))
        self.assertAlmostEqual(left + right, 108, places=1)
        self.assertAlmostEqual(top + bottom, 108, places=1)


class ManifestTests(unittest.TestCase):
    def check_with_manifest(self, manifest):
        project = Path(generate.PROJECT)
        (project / ".tmp").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=project / ".tmp") as root:
            (Path(root) / "AndroidManifest.xml").write_text(manifest, encoding="utf-8")
            with mock.patch.object(generate, "ANDROID_MAIN", Path(root)):
                generate.check_declarations()

    def test_the_launcher_filter_is_on_rmail_activity(self):
        real = (generate.ANDROID_MAIN / "AndroidManifest.xml").read_text(encoding="utf-8")
        self.check_with_manifest(real)
        # The same filter on another component launches nothing of ours.
        filter_ = re.search(r"\n *<intent-filter>.*?</intent-filter>", real, re.S).group(0)
        moved = real.replace(filter_, "", 1).replace('android:name=".NotificationActionReceiver"\n',
                                                     'android:name=".NotificationActionReceiver"\n', 1)
        moved = re.sub(r"(<receiver\b[^>]*?)\s*/>", lambda match: match.group(1) + ">" + filter_ + "</receiver>", moved, 1)
        self.assertEqual(moved.count("android.intent.category.LAUNCHER"), 1)
        with self.assertRaisesRegex(ValueError, "RmailActivity"):
            self.check_with_manifest(moved)
        project = Path(generate.PROJECT)
        with tempfile.TemporaryDirectory(dir=project / ".tmp") as root, \
                mock.patch.object(generate, "ANDROID_MAIN", Path(root)), \
                contextlib.redirect_stderr(io.StringIO()) as errors:
            (Path(root) / "AndroidManifest.xml").write_text(moved, encoding="utf-8")
            self.assertEqual(generate.main(["--check"]), 1)
        self.assertIn("RmailActivity", errors.getvalue())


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
                             "res/mipmap-anydpi-v26/old.xml", "res/mipmap-hdpi/ic_launcher.png",
                             "Assets.xcassets/AppIconBlue.appiconset/old.png",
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

    def test_finder_droppings_are_ignored(self):
        """macOS writes .DS_Store into any folder the user opens in Finder;
        it is not an icon, in the folders the script owns or in res/values."""
        project = Path(generate.PROJECT)
        (project / ".tmp").mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=project / ".tmp") as root:
            root = Path(root)
            res, assets = root / "res", root / "Assets.xcassets"
            for relative in ("res/drawable", "res/mipmap-anydpi-v26", "res/mipmap-hdpi", "res/values",
                             "Assets.xcassets/AppIcon.appiconset", "Assets.xcassets"):
                (root / relative).mkdir(parents=True, exist_ok=True)
                (root / relative / ".DS_Store").write_bytes(b"")
            iconset = root / "rmail.iconset"
            iconset.mkdir()
            (iconset / ".DS_Store").write_bytes(b"")
            with mock.patch.object(generate, "ANDROID_RES", res), mock.patch.object(generate, "IOS_ASSETS", assets), \
                    mock.patch.object(generate, "MACOS_ICONSET", iconset):
                stray = [path for path in generate.unexpected_files([]) if root in path.parents]
        self.assertEqual(stray, [])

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
        self.assertEqual(tint.upper(), generate.TILE_COLOR.upper())


if __name__ == "__main__":
    unittest.main()
