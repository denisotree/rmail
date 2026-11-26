"""Generate and check the app icon: Donchu's envelope on a plain tile.

The drawing is "Envelope Pixel" by Donchu from the Noun Project, used as it is:
its own path (resources/app-icon/source/envelope.svg), in one ink color, on a
tile of one color. GRID is the drawing's ink, one character per cell of the
path's own 6.1484-unit grid, read from the path cell by cell. The vector files
carry the path itself. The rasters are drawn from GRID using only the standard
library, with no blending: each cell is a whole number of pixels, and only the
tile's smooth edge is anti-aliased. Outputs:

- resources/app-icon: the icon as SVG and PNG, masked (the tile) and not
  masked (full bleed), the window PNG, the macOS .iconset, and the tray's
  black silhouette at 18 and 36 px, which only has alpha to tell;
- ui/icons/brand/rmail.svg: the logo;
- platform/ios/Assets.xcassets: the opaque app icon set;
- platform/android/.../res and platform/android/store-assets: the adaptive
  launcher icon (a color, and the path as a VectorDrawable) and the store icon.

--check regenerates everything in memory and compares it with the files, and
also checks that the Android manifest and the iOS project declare the icon.
"""

import argparse
import json
from functools import cache
from itertools import accumulate, chain
import math
from pathlib import Path
import re
import struct
import sys
import xml.etree.ElementTree as ET
import zlib


ROOT = Path(__file__).resolve().parent
PROJECT = ROOT.parents[1]
SOURCE = ROOT / "source/envelope.svg"
MACOS_ICONSET = ROOT / "rmail.iconset"
BRAND_SVG = PROJECT / "ui/icons/brand/rmail.svg"
IOS_ASSETS = PROJECT / "platform/ios/Assets.xcassets"
IOS_PROJECT = PROJECT / "platform/ios/project.yml"
ANDROID = PROJECT / "platform/android"
ANDROID_MAIN = ANDROID / "gradle/app/src/main"
ANDROID_RES = ANDROID_MAIN / "res"
# The only files in res/drawable that are not made here.
HAND_MADE_DRAWABLES = {"ic_stat_mail.xml"}
ANDROID_NS = "{http://schemas.android.com/apk/res/android}"
ANDROID_STORE_ICON = ANDROID / "store-assets/icon-512.png"

# Everforest: the tile is dark bg0, the envelope's ink its green. The source
# path has no fill of its own.
TILE_COLOR = "#2D353B"
INK_COLOR = "#A7C080"

# Where the drawing starts in the source's units, and the size of the cells
# the drawing lies on. test_generate.py checks both against the path.
SOURCE_ORIGIN = (0.8164, 12.3944)
SOURCE_CELL = 6.1484

# '#' where the path covers a cell, '.' where it does not: 16 x 12 cells.
GRID = [
    ".##############.",
    "##............##",
    "#.#..........#.#",
    "#..#........#..#",
    "#...#......#...#",
    "#....#....#....#",
    "#...#.#..#.#...#",
    "#.##...##...##.#",
    "##............##",
    "#..............#",
    "#..............#",
    ".##############.",
]
CELLS = (len(GRID[0]), len(GRID))

# The tile's corner radius, as a share of its size.
CORNER = 0.225
# The envelope is 5/8 of the tile's width, in whole pixels per cell.
FILL = (5, 8)

# Apple's macOS app icon template leaves a margin around the tile, with a drop
# shadow of black at 30% opacity in it. Each canvas size maps to the tile's
# size and the shadow's offset and blur. The Dock and the app switcher show the
# whole canvas, so an icon without the margin looks larger than other apps'
# icons. The 16 px canvas is the exception: a 14 px tile could not hold the
# envelope's 16 cells at a pixel each, so there the tile is the whole canvas.
MACOS_GRID = {
    16: (16, None),
    32: (28, (1, 1)),
    64: (52, (1.5, 1)),
    128: (104, (2, 1.5)),
    256: (206, (3, 3)),
    512: (412, (5, 5)),
    1024: (824, (10, 10)),
}
MACOS_SHADOW_OPACITY = 77 / 255
# The file names iconutil expects, with their canvas sizes.
ICONSET_FILES = {
    "icon_16x16.png": 16,
    "icon_16x16@2x.png": 32,
    "icon_32x32.png": 32,
    "icon_32x32@2x.png": 64,
    "icon_128x128.png": 128,
    "icon_128x128@2x.png": 256,
    "icon_256x256.png": 256,
    "icon_256x256@2x.png": 512,
    "icon_512x512.png": 512,
    "icon_512x512@2x.png": 1024,
}
# The pixel sizes of the master iOS icon set's files, which Contents.json lists.
IOS_MASTER_FILES = {
    "AppIcon-20@1x-ipad.png": 20,
    "AppIcon-20@2x-ipad.png": 40,
    "AppIcon-20@2x.png": 40,
    "AppIcon-20@3x.png": 60,
    "AppIcon-29@1x-ipad.png": 29,
    "AppIcon-29@2x-ipad.png": 58,
    "AppIcon-29@2x.png": 58,
    "AppIcon-29@3x.png": 87,
    "AppIcon-40@1x-ipad.png": 40,
    "AppIcon-40@2x-ipad.png": 80,
    "AppIcon-40@2x.png": 80,
    "AppIcon-40@3x.png": 120,
    "AppIcon-60@2x.png": 120,
    "AppIcon-60@3x.png": 180,
    "AppIcon-76@1x-ipad.png": 76,
    "AppIcon-76@2x-ipad.png": 152,
    "AppIcon-83.5@2x-ipad.png": 167,
    "AppIcon-1024.png": 1024,
}
# The menu bar's template image: 18 points high, at 1x and 2x. Only alpha
# counts for a template image, so it is black.
TRAY_SIZES = {"rmail-tray.png": 18, "rmail-tray@2x.png": 36}

# Android's adaptive icons are 108 dp with the middle 66 dp always visible; a
# cell is 3.25 dp, so the envelope is 52 x 39 dp.
ANDROID_CELL = 3.25
ANDROID_SIZE = 108


def hex_rgb(color):
    return bytes(int(color[index:index + 2], 16) for index in (1, 3, 5))


def source_path():
    """The d attribute of the source drawing's one path, as it is."""
    return re.search(r' d="([^"]+)"', SOURCE.read_text(encoding="utf-8")).group(1)


def number(value):
    return f"{value:.4f}".rstrip("0").rstrip(".")


# The envelope ------------------------------------------------------------------


def envelope_box(size):
    """(left, top, width, height) of the envelope on a `size` px tile: whole
    pixels per cell, as large as 5/8 of the width allows and at least one."""
    # Whole cells mean the share of the tile varies with its size: 20 px puts
    # 16 px of envelope on a 20 px tile (80%) where 1024 px gives 62.5%.
    if size < CELLS[0]:
        raise ValueError(f"a {size} px tile cannot show {CELLS[0]} cells")
    cell = max(1, size * FILL[0] // (FILL[1] * CELLS[0]))
    width, height = CELLS[0] * cell, CELLS[1] * cell
    return (size - width) // 2, (size - height) // 2, width, height


def envelope_rows(cell, ink, tile):
    """The envelope's pixel rows with `cell` x `cell` pixels to each cell, each
    pixel `ink` or `tile` (bytes)."""
    return [b"".join((ink if char == "#" else tile) * cell for char in line)
            for line in GRID for _ in range(cell)]


# SVG ------------------------------------------------------------------------


def svg(bleed=False):
    """The source path on the tile, as vectors; `bleed` has no rounded corners,
    for a full-bleed icon."""
    size = 1024
    left, top, width, _ = envelope_box(size)
    scale = width / CELLS[0] / SOURCE_CELL
    corners = "" if bleed else f' rx="{number(CORNER * size)}"'
    return (f'<svg width="{size}" height="{size}" viewBox="0 0 {size} {size}" xmlns="http://www.w3.org/2000/svg">\n'
            f'  <rect width="{size}" height="{size}"{corners} fill="{TILE_COLOR}"/>\n'
            f'  <path transform="translate({number(left - SOURCE_ORIGIN[0] * scale)} '
            f'{number(top - SOURCE_ORIGIN[1] * scale)}) scale({number(scale)})" '
            f'fill="{INK_COLOR}" d="{source_path()}"/>\n'
            '</svg>\n')


# PNG ------------------------------------------------------------------------


def write_png(rows, width, color):
    """An 8-bit PNG of `rows` of bytes, color type 6 (RGBA) or 2 (RGB)."""
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    raw = b"".join(b"\x00" + row for row in rows)
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", width, len(rows), 8, color, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9))
            + chunk(b"IEND", b""))


def png_pixels(data):
    """(width, height, color type, decompressed rows) of a PNG made by write_png."""
    if data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        raise ValueError("not a PNG file")
    width, height, depth, color = struct.unpack(">IIBB", data[16:26])
    position, idat = 8, []
    while position < len(data):
        length, kind = struct.unpack(">I4s", data[position:position + 8])
        if kind == b"IDAT":
            idat.append(data[position + 8:position + 8 + length])
        position += 12 + length
    return width, height, (depth, color), zlib.decompress(b"".join(idat))


@cache
def tile_alpha(size):
    """The coverage, 0 to 255, of each pixel of a rounded square tile, by its
    distance from the corner's circle: the one anti-aliased edge of the icon."""
    radius = CORNER * size
    reach = math.ceil(radius)
    rows = []
    for y in range(size):
        if reach <= y < size - reach:
            rows.append(bytes([255]) * size)
            continue
        dy = max(0.0, radius - (min(y, size - 1 - y) + 0.5))
        left = bytes(round(255 * min(1.0, max(0.0, radius - math.hypot(max(0.0, radius - (x + 0.5)), dy) + 0.5)))
                     for x in range(reach))
        rows.append(left + bytes([255]) * (size - 2 * reach) + left[::-1])
    return tuple(rows)


@cache
def tile_rows(size, opaque=False):
    """The icon's pixel rows at `size`, as RGBA bytes (RGB for a full-bleed
    square when `opaque`)."""
    tile, ink = hex_rgb(TILE_COLOR), hex_rgb(INK_COLOR)
    left, top, width, height = envelope_box(size)
    cell = width // CELLS[0]
    if opaque:
        background = tile * size
        pixels = envelope_rows(cell, ink, tile)
        channels = 3
    else:
        pixels = envelope_rows(cell, ink + b"\xff", tile + b"\xff")
        channels = 4
    rows = []
    for y in range(size):
        if opaque:
            row = bytearray(background)
        else:
            row = bytearray(size * 4)
            row[0::4], row[1::4], row[2::4] = (bytes([tile[0]]) * size, bytes([tile[1]]) * size,
                                               bytes([tile[2]]) * size)
        if top <= y < top + height:
            row[left * channels:(left + width) * channels] = pixels[y - top]
        if not opaque:
            # The envelope is only as opaque as the tile under it, as at the
            # 16 px tile's rounded corners.
            row[3::4] = tile_alpha(size)[y]
        rows.append(bytes(row))
    return tuple(rows)


def png(size, opaque=False):
    """The icon at `size` px: the envelope's pixels are exactly the ink or the
    tile's color, in whole cells where `size` allows. Rounded and RGBA, or a
    full-bleed RGB square when `opaque`."""
    return write_png(tile_rows(size, opaque), size, 2 if opaque else 6)


def tray_png(size):
    """The envelope alone, black where it has ink and transparent elsewhere,
    centered in a `size` px square with a whole number of pixels per cell."""
    cell = size // 18
    left, top = (size - CELLS[0] * cell) // 2, (size - CELLS[1] * cell) // 2
    clear = bytes(4)
    inked = envelope_rows(cell, b"\x00\x00\x00\xff", clear)
    rows = []
    for y in range(size):
        row = clear * size
        if top <= y < top + len(inked):
            row = clear * left + inked[y - top] + clear * (size - left - CELLS[0] * cell)
        rows.append(row)
    return write_png(rows, size, 6)


@cache
def shadow_rows(canvas):
    """The shadow of the tile on a `canvas` px macOS icon, as RGBA rows."""
    body, spec = MACOS_GRID[canvas]
    if spec is None:
        return tuple(bytes(canvas * 4) for _ in range(canvas))
    offset, deviation = spec
    margin = (canvas - body) // 2
    alpha = [[0.0] * canvas for _ in range(canvas)]
    for y, covered in enumerate(tile_alpha(body)):
        line = alpha[margin + y + round(offset)]
        for x, value in enumerate(covered):
            line[margin + x] = value / 255
    # Three box blurs of this radius approximate a Gaussian of `deviation`.
    radius = max(1, round((math.sqrt(4 * deviation ** 2 + 1) - 1) / 2))

    def blur(line):
        total = [0.0, *accumulate(line)]
        count = len(line)
        scale = 1 / (2 * radius + 1)
        return [(total[min(count, index + radius + 1)] - total[max(0, index - radius)]) * scale
                for index in range(count)]

    for _ in range(3):
        alpha = [blur(line) for line in alpha]
        alpha = [blur(list(line)) for line in zip(*alpha)]
        alpha = list(zip(*alpha))
    peak = MACOS_SHADOW_OPACITY * 255
    return tuple(bytes(chain.from_iterable((0, 0, 0, round(value * peak)) for value in line))
                 for line in alpha)


def macos_png(canvas):
    """The icon on Apple's macOS icon grid at `canvas` px: the tile with its
    margin and drop shadow."""
    body = MACOS_GRID[canvas][0]
    margin = (canvas - body) // 2
    rows = list(shadow_rows(canvas))
    for y, row in enumerate(tile_rows(body)):
        line = bytearray(rows[margin + y])
        for x in range(body):
            alpha = row[x * 4 + 3]
            if alpha == 255:
                line[(margin + x) * 4:(margin + x + 1) * 4] = row[x * 4:x * 4 + 4]
            elif alpha:
                # The tile's edge over the shadow, which is black.
                under = line[(margin + x) * 4 + 3]
                out = alpha + under * (255 - alpha) / 255
                line[(margin + x) * 4:(margin + x + 1) * 4] = bytes(
                    [round(row[x * 4 + channel] * alpha / out) for channel in range(3)] + [round(out)])
        rows[margin + y] = bytes(line)
    return write_png(rows, canvas, 6)


# Android --------------------------------------------------------------------


def android_vector(body):
    return ('<?xml version="1.0" encoding="utf-8"?>\n'
            '<vector xmlns:android="http://schemas.android.com/apk/res/android"\n'
            f'    android:width="{ANDROID_SIZE}dp"\n    android:height="{ANDROID_SIZE}dp"\n'
            f'    android:viewportWidth="{ANDROID_SIZE}"\n    android:viewportHeight="{ANDROID_SIZE}">\n'
            f'{body}</vector>\n')


def android_envelope(color):
    """The source path itself, scaled and moved to the middle of the adaptive
    icon's 108-unit canvas."""
    scale = ANDROID_CELL / SOURCE_CELL
    shift_x = (ANDROID_SIZE - CELLS[0] * ANDROID_CELL) / 2 - SOURCE_ORIGIN[0] * scale
    shift_y = (ANDROID_SIZE - CELLS[1] * ANDROID_CELL) / 2 - SOURCE_ORIGIN[1] * scale
    return android_vector(
        f'    <group\n        android:scaleX="{number(scale)}"\n        android:scaleY="{number(scale)}"\n'
        f'        android:translateX="{number(shift_x)}"\n        android:translateY="{number(shift_y)}">\n'
        f'        <path\n            android:fillColor="{color}"\n            android:pathData="{source_path()}" />\n'
        '    </group>\n')


def adaptive_icon(monochrome):
    layers = ('    <background android:drawable="@color/ic_launcher_background" />\n'
              '    <foreground android:drawable="@drawable/ic_launcher_foreground" />\n')
    if monochrome:
        layers += '    <monochrome android:drawable="@drawable/ic_launcher_monochrome" />\n'
    return ('<?xml version="1.0" encoding="utf-8"?>\n'
            '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
            f'{layers}</adaptive-icon>\n')


def android_files():
    """Resource files by their path in res/. Android 13's themed icons draw
    the monochrome layer in the user's colors, from its alpha."""
    files = {
        "values/ic_launcher_background.xml": (
            '<?xml version="1.0" encoding="utf-8"?>\n<resources>\n'
            f'    <color name="ic_launcher_background">{TILE_COLOR}</color>\n</resources>\n'),
        "drawable/ic_launcher_foreground.xml": android_envelope("#FF" + INK_COLOR[1:]),
        "drawable/ic_launcher_monochrome.xml": android_envelope("#FF000000"),
    }
    for directory in ("mipmap-anydpi-v26", "mipmap-anydpi-v33"):
        for shape in ("ic_launcher", "ic_launcher_round"):
            files[f"{directory}/{shape}.xml"] = adaptive_icon(directory.endswith("v33"))
    return files


# Everything ------------------------------------------------------------------


def expected_text():
    files = {ROOT / "rmail-masked.svg": svg(),
             ROOT / "rmail-nonmasked.svg": svg(bleed=True),
             BRAND_SVG: svg()}
    files.update({ANDROID_RES / relative: text for relative, text in android_files().items()})
    return files


def expected_rasters():
    """Every PNG: path -> function making its bytes, and the color type it has.
    The iconset shares the tile's pixels with the others, so the shadows are
    made once per canvas size."""
    rasters = {
        ROOT / "rmail-masked.png": (lambda: png(1024), 6),
        ROOT / "rmail-masked-512.png": (lambda: png(512), 6),
        ROOT / "rmail-window.png": (lambda: png(256), 6),
        ROOT / "rmail-nonmasked.png": (lambda: png(1024, opaque=True), 2),
        ANDROID_STORE_ICON: (lambda: png(512, opaque=True), 2),
    }
    for file, size in TRAY_SIZES.items():
        rasters[ROOT / file] = (lambda size=size: tray_png(size), 6)
    for file, canvas in ICONSET_FILES.items():
        rasters[MACOS_ICONSET / file] = (lambda canvas=canvas: macos_png(canvas), 6)
    for file, size in IOS_MASTER_FILES.items():
        rasters[IOS_ASSETS / "AppIcon.appiconset" / file] = (lambda size=size: png(size, opaque=True), 2)
    return rasters


def check_declarations():
    manifest = ET.fromstring((ANDROID_MAIN / "AndroidManifest.xml").read_text(encoding="utf-8"))
    if next(manifest.iter("activity-alias"), None) is not None:
        raise ValueError("AndroidManifest.xml has launcher aliases, but there is one icon")
    activities = [element for element in manifest.iter("activity")
                  if element.get(ANDROID_NS + "name") == ".RmailActivity"]
    launchers = [element for activity in activities for element in activity.iter("intent-filter")
                 if any(category.get(ANDROID_NS + "name") == "android.intent.category.LAUNCHER"
                        for category in element.iter("category"))]
    every_launcher = [category for category in manifest.iter("category")
                      if category.get(ANDROID_NS + "name") == "android.intent.category.LAUNCHER"]
    if len(launchers) != 1 or len(every_launcher) != 1:
        raise ValueError("AndroidManifest.xml must have one launcher entry, in RmailActivity")
    application = manifest.find("application")
    if application.get(ANDROID_NS + "icon") != "@mipmap/ic_launcher" \
            or application.get(ANDROID_NS + "roundIcon") != "@mipmap/ic_launcher_round":
        raise ValueError("AndroidManifest.xml must use @mipmap/ic_launcher and its round icon")
    project = IOS_PROJECT.read_text(encoding="utf-8")
    if "ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES" in project:
        raise ValueError("project.yml lists alternate icons, but there is one icon")
    if "ASSETCATALOG_COMPILER_APPICON_NAME: AppIcon\n" not in project:
        raise ValueError("project.yml must name the AppIcon set")


def unexpected_files(known):
    """Files in the directories this script owns that it does not make: the
    iconset, the drawables (but for the hand-made ones), the mipmaps, the
    launcher's values, the iOS icon sets and an icon variants folder. `known`
    lists the files it makes. Dotfiles, such as Finder's .DS_Store, are not
    icons."""
    known = set(known) | {IOS_ASSETS / "AppIcon.appiconset/Contents.json"}
    owned = [ROOT.glob("variants/**/*"), MACOS_ICONSET.glob("*"),
             (path for path in (ANDROID_RES / "drawable").glob("*") if path.name not in HAND_MADE_DRAWABLES),
             ANDROID_RES.glob("mipmap-*/*"), ANDROID_RES.glob("values/ic_launcher*"),
             IOS_ASSETS.glob("AppIcon*.appiconset/*")]
    return sorted({path for found in owned for path in found if not path.name.startswith(".")} - known)


def check_unexpected(known):
    unexpected = unexpected_files(known)
    if unexpected:
        raise ValueError("Unexpected icon files: " + ", ".join(
            str(path.relative_to(PROJECT)) for path in unexpected))


def check_ios_master():
    """The master icon set's Contents.json lists the files IOS_MASTER_FILES makes,
    each at the pixel size its point size and scale give."""
    contents = json.loads((IOS_ASSETS / "AppIcon.appiconset/Contents.json").read_text(encoding="utf-8"))
    listed = {}
    for image in contents["images"]:
        points = float(image["size"].split("x")[0])
        listed[image["filename"]] = round(points * int(image["scale"].rstrip("x")))
    if listed != IOS_MASTER_FILES:
        differing = sorted(name for name in listed.keys() | IOS_MASTER_FILES.keys()
                           if listed.get(name) != IOS_MASTER_FILES.get(name))
        raise ValueError("AppIcon.appiconset/Contents.json and IOS_MASTER_FILES differ: " + ", ".join(differing))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", action="store_true", help="Read-only freshness, size and type checks")
    args = parser.parse_args(argv)
    try:
        texts = expected_text()
        rasters = expected_rasters()
        check_unexpected([*texts, *rasters])
        stale = []
        for path, text in texts.items():
            if args.check:
                if not path.is_file() or path.read_text(encoding="utf-8") != text:
                    stale.append(path)
            else:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
        for path, (make, color) in rasters.items():
            data = make()
            if args.check:
                if not path.is_file():
                    stale.append(path)
                    continue
                # Compare the pixels, which do not depend on the zlib build.
                width, height, kind, pixels = png_pixels(path.read_bytes())
                expected = png_pixels(data)
                if (width, height, kind) != expected[:3] or pixels != expected[3]:
                    stale.append(path)
                if kind != (8, color):
                    raise ValueError(f"{path.relative_to(PROJECT)} is color type {kind[1]}, expected {color}")
            else:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
        check_declarations()
        check_ios_master()
        if stale:
            raise ValueError("Stale or missing icon files: " + ", ".join(
                str(path.relative_to(PROJECT)) for path in stale))
        print(f"{'Checked' if args.check else 'Generated'} the icon: "
              f"{len(texts)} text files and {len(rasters)} rasters")
        return 0
    except (OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
