#!/usr/bin/env python3
"""Generate and check the app icons: the pixel envelope on a pixel tile.

GRID is the whole icon, one character per pixel of the tile: the envelope is
the "Envelope Pixel" drawing by Donchu (resources/app-icon/source/envelope.svg),
copied cell by cell from its path onto a tile with stepped corners. Every
other file is drawn from GRID and PALETTES with nearest-neighbor scaling and
no blending, using only the standard library. Outputs:

- resources/app-icon: the orange master as SVG and PNG, masked (the tile) and
  not masked (full bleed), the window and tray PNGs, and the macOS .iconset;
- resources/app-icon/variants: the same for the alternate icons offered in
  Settings, and their Dock renderings for macOS;
- ui/icons/brand/rmail.svg: the logo;
- platform/ios/Assets.xcassets: the opaque app icon sets;
- platform/android/.../res and platform/android/store-assets: adaptive
  launcher icons for the launcher aliases, and the store icon.

--check regenerates everything in memory and compares it with the files, and
also checks that the Android manifest and the iOS project declare every icon.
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
import zlib


ROOT = Path(__file__).resolve().parent
PROJECT = ROOT.parents[1]
VARIANTS_DIR = ROOT / "variants"
MACOS_ICONSET = ROOT / "rmail.iconset"
BRAND_SVG = PROJECT / "ui/icons/brand/rmail.svg"
IOS_ASSETS = PROJECT / "platform/ios/Assets.xcassets"
IOS_PROJECT = PROJECT / "platform/ios/project.yml"
ANDROID = PROJECT / "platform/android"
ANDROID_MAIN = ANDROID / "gradle/app/src/main"
ANDROID_RES = ANDROID_MAIN / "res"
# The only files in res/drawable that are not made here.
HAND_MADE_DRAWABLES = {"ic_stat_mail.xml"}
ANDROID_STORE_ICON = ANDROID / "store-assets/icon-512.png"

# ' ' transparent, 'B' the tile, '#' the envelope's outline, '+' its flap and
# folds, '.' its body. The envelope is 16 x 12 pixels at the middle of the tile.
GRID = [
    "    BBBBBBBBBBBBBBBB    ",
    "  BBBBBBBBBBBBBBBBBBBB  ",
    " BBBBBBBBBBBBBBBBBBBBBB ",
    " BBBBBBBBBBBBBBBBBBBBBB ",
    "BBBBBBBBBBBBBBBBBBBBBBBB",
    "BBBBBBBBBBBBBBBBBBBBBBBB",
    "BBBBB##############BBBBB",
    "BBBB##............##BBBB",
    "BBBB#.+..........+.#BBBB",
    "BBBB#..+........+..#BBBB",
    "BBBB#...+......+...#BBBB",
    "BBBB#....+....+....#BBBB",
    "BBBB#...+.+..+.+...#BBBB",
    "BBBB#.++...++...++.#BBBB",
    "BBBB##............##BBBB",
    "BBBB#..............#BBBB",
    "BBBB#..............#BBBB",
    "BBBBB##############BBBBB",
    "BBBBBBBBBBBBBBBBBBBBBBBB",
    "BBBBBBBBBBBBBBBBBBBBBBBB",
    " BBBBBBBBBBBBBBBBBBBBBB ",
    " BBBBBBBBBBBBBBBBBBBBBB ",
    "  BBBBBBBBBBBBBBBBBBBB  ",
    "    BBBBBBBBBBBBBBBB    ",
]
ENVELOPE_SIZE = (16, 12)

# Colors of B, #, + and . The first is the default icon; the others are the
# alternates offered in Settings.
PALETTES = {
    "orange": {"B": "#F26A1B", "#": "#5A1F0A", "+": "#B8470F", ".": "#FFF1DC"},
    "blue": {"B": "#1F6FEB", "#": "#0B2A6B", "+": "#2B58B8", ".": "#EAF3FF"},
    "graphite": {"B": "#3A3D44", "#": "#121214", "+": "#6C6F76", ".": "#E8E9EC"},
    "green": {"B": "#1FA85F", "#": "#0A4A2A", "+": "#1E7F49", ".": "#E9FBEF"},
    "light": {"B": "#F3F3F7", "#": "#C2410C", "+": "#FF7A1A", ".": "#FFFFFF"},
    "purple": {"B": "#7C3AED", "#": "#2E1065", "+": "#5B2BB5", ".": "#F3EAFF"},
}
VARIANTS = [name for name in PALETTES if name != "orange"]
ICONS = list(PALETTES)

# Logical name, pixel size. 512 px feeds the Linux icon theme, the window and
# tray sizes are what the app shows.
RASTERS = (("512", 512), ("window", 256), ("tray", 64))

# Apple's macOS app icon template leaves a margin around the tile at every
# size of the .icns, with a black drop shadow at 30% opacity in it. Each
# canvas size maps to the tile's size and the shadow's offset and blur. The
# Dock and the app switcher show the whole canvas, so an icon without the
# margin looks larger than other apps' icons.
MACOS_GRID = {
    16: (14, None),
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
# The size of the icons the app shows in the Dock at run time. macOS 26 shows
# an icon set at run time as it is, so its rendering has the tile without a
# shadow.
MACOS_DOCK = 512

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
IOS_CONTENTS = """{
  "images" : [
    { "filename" : "AppIcon-1024.png", "idiom" : "universal", "platform" : "ios", "size" : "1024x1024" }
  ],
  "info" : {
    "author" : "xcode",
    "version" : 1
  }
}
"""

# Android's adaptive icons are 108 dp with the middle 66 dp always visible;
# the envelope is 3 dp per pixel, 48 x 36 dp, and fits a round mask.
ANDROID_PIXEL = 3
ANDROID_SIZE = 108


def title(name):
    return name[0].upper() + name[1:]


def envelope():
    """The envelope's rows, cut from GRID."""
    width, height = ENVELOPE_SIZE
    top = (len(GRID) - height) // 2
    left = (len(GRID[0]) - width) // 2
    return [row[left:left + width] for row in GRID[top:top + height]]


def hex_rgb(color):
    return bytes(int(color[index:index + 2], 16) for index in (1, 3, 5))


def runs(row):
    """(start, length, char) of each run of one character in `row`."""
    return [(match.start(), match.end() - match.start(), match.group(1))
            for match in re.finditer(r"(.)\1*", row)]


# SVG ------------------------------------------------------------------------


def svg(palette, bleed=False):
    """The icon as SVG, a <rect> for each pixel; `bleed` fills the corners with
    the tile for a full-bleed icon."""
    size = len(GRID)
    rects = []
    for y, row in enumerate(GRID):
        for x, char in enumerate(row.replace(" ", "B") if bleed else row):
            if char != " ":
                rects.append(f'  <rect x="{x}" y="{y}" width="1" height="1" fill="{palette[char]}"/>')
    return (f'<svg width="1024" height="1024" viewBox="0 0 {size} {size}" fill="none" '
            'shape-rendering="crispEdges" xmlns="http://www.w3.org/2000/svg">\n'
            + "\n".join(rects) + "\n</svg>\n")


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


def nearest(cells, size):
    """The cell each of `size` pixels takes its color from, by its center."""
    return [(2 * pixel + 1) * cells // (2 * size) for pixel in range(size)]


@cache
def tile_rows(palette_key, size, opaque=False):
    """The icon's pixel rows at `size`, as RGBA bytes (RGB when `opaque`, with
    the corners in the tile's color)."""
    palette = dict(palette_key)
    channels = 3 if opaque else 4
    colors = {char: hex_rgb(color) + (b"" if opaque else b"\xff") for char, color in palette.items()}
    colors[" "] = colors["B"] if opaque else bytes(4)
    columns = nearest(len(GRID[0]), size)
    rows = {}
    result = []
    for source in nearest(len(GRID), size):
        if source not in rows:
            rows[source] = b"".join(colors[GRID[source][column]] for column in columns)
        result.append(rows[source])
    assert all(len(row) == size * channels for row in result)
    return tuple(result)


def png(palette, size, opaque=False):
    """The icon at `size` px: each pixel is exactly one of the palette's colors
    (or transparent), whole cells where `size` is a multiple of the grid's."""
    return write_png(tile_rows(tuple(palette.items()), size, opaque), size, 2 if opaque else 6)


@cache
def shadow_rows(canvas):
    """The shadow of the tile on a `canvas` px macOS icon, as RGBA rows."""
    body, spec = MACOS_GRID[canvas]
    if spec is None:
        return tuple(bytes(canvas * 4) for _ in range(canvas))
    offset, deviation = spec
    margin = (canvas - body) // 2
    alpha = [[0.0] * canvas for _ in range(canvas)]
    for y, row in enumerate(tile_rows(tuple(PALETTES["orange"].items()), body)):
        line = alpha[margin + y + round(offset)]
        for x, covered in enumerate(row[3::4]):
            if covered:
                line[margin + x] = 1.0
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


def macos_png(palette, canvas, shadow=True):
    """The icon on Apple's macOS icon grid at `canvas` px: the tile with its
    margin and, unless `shadow` is off, its drop shadow."""
    body = MACOS_GRID[canvas][0]
    margin = (canvas - body) // 2
    tile = tile_rows(tuple(palette.items()), body)
    clear = bytes(canvas * 4)
    rows = list(shadow_rows(canvas)) if shadow else [clear] * canvas
    for y, row in enumerate(tile):
        covered = row[3::4]
        first, last = covered.find(255), covered.rfind(255)
        line = bytearray(rows[margin + y])
        line[(margin + first) * 4:(margin + last + 1) * 4] = row[first * 4:(last + 1) * 4]
        rows[margin + y] = bytes(line)
    return write_png(rows, canvas, 6)


# Android --------------------------------------------------------------------


def android_color(color):
    return "#FF" + color[1:]


def android_vector(paths):
    body = "".join(f'    <path\n        android:fillColor="{color}"\n        android:pathData="{data}" />\n'
                   for color, data in paths)
    return ('<?xml version="1.0" encoding="utf-8"?>\n'
            '<vector xmlns:android="http://schemas.android.com/apk/res/android"\n'
            f'    android:width="{ANDROID_SIZE}dp"\n    android:height="{ANDROID_SIZE}dp"\n'
            f'    android:viewportWidth="{ANDROID_SIZE}"\n    android:viewportHeight="{ANDROID_SIZE}">\n'
            f'{body}</vector>\n')


def android_envelope(colors):
    """Path data per envelope character in `colors`: a rect for each run, on
    the adaptive icon's 108-unit canvas."""
    width, height = ENVELOPE_SIZE
    left = (ANDROID_SIZE - width * ANDROID_PIXEL) / 2
    top = (ANDROID_SIZE - height * ANDROID_PIXEL) / 2
    paths = []
    for char, color in colors.items():
        data = []
        for y, row in enumerate(envelope()):
            for x, length, found in runs(row):
                if found == char:
                    data.append(f"M{left + x * ANDROID_PIXEL:g},{top + y * ANDROID_PIXEL:g}"
                                f"h{length * ANDROID_PIXEL:g}v{ANDROID_PIXEL:g}h-{length * ANDROID_PIXEL:g}z")
        paths.append((color, "".join(data)))
    return paths


def adaptive_icon(background, foreground, monochrome):
    layers = (f'    <background android:drawable="@drawable/{background}" />\n'
              f'    <foreground android:drawable="@drawable/{foreground}" />\n')
    if monochrome:
        layers += '    <monochrome android:drawable="@drawable/ic_launcher_monochrome" />\n'
    return ('<?xml version="1.0" encoding="utf-8"?>\n'
            '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
            f'{layers}</adaptive-icon>\n')


def android_files():
    """Resource files by their path in res/. The orange icon's files have no
    suffix; Android 13's themed icons draw the monochrome layer, the outline and
    folds without the body."""
    files = {"drawable/ic_launcher_monochrome.xml": android_vector(
        android_envelope({"#": "#FF000000", "+": "#FF000000"}))}
    for name, palette in PALETTES.items():
        suffix = "" if name == "orange" else f"_{name}"
        files[f"drawable/ic_launcher_background{suffix}.xml"] = android_vector(
            [(android_color(palette["B"]), f"M0,0h{ANDROID_SIZE}v{ANDROID_SIZE}h-{ANDROID_SIZE}z")])
        files[f"drawable/ic_launcher_foreground{suffix}.xml"] = android_vector(android_envelope(
            {char: android_color(palette[char]) for char in "#+."}))
        for directory in ("mipmap-anydpi-v26", "mipmap-anydpi-v33"):
            for shape in ("ic_launcher", "ic_launcher_round"):
                files[f"{directory}/{shape}{suffix}.xml"] = adaptive_icon(
                    f"ic_launcher_background{suffix}", f"ic_launcher_foreground{suffix}",
                    directory.endswith("v33"))
    return files


# Everything ------------------------------------------------------------------


def expected_text():
    files = {ROOT / "rmail-masked.svg": svg(PALETTES["orange"]),
             ROOT / "rmail-nonmasked.svg": svg(PALETTES["orange"], bleed=True),
             BRAND_SVG: svg(PALETTES["orange"])}
    for name in VARIANTS:
        files[VARIANTS_DIR / f"{name}.svg"] = svg(PALETTES[name])
        files[IOS_ASSETS / f"AppIcon{title(name)}.appiconset/Contents.json"] = IOS_CONTENTS
    files.update({ANDROID_RES / relative: text for relative, text in android_files().items()})
    return files


def expected_rasters():
    """Every PNG: path -> function making its bytes, and the color type it has.
    The Dock renderings and the iconset share the tile's pixels with the
    others, so the shadows are made once per canvas size."""
    orange = PALETTES["orange"]
    rasters = {
        ROOT / "rmail-masked.png": (lambda: png(orange, 1024), 6),
        ROOT / "rmail-masked-512.png": (lambda: png(orange, 512), 6),
        ROOT / "rmail-window.png": (lambda: png(orange, 256), 6),
        ROOT / "rmail-tray.png": (lambda: png(orange, 64), 6),
        ROOT / "rmail-nonmasked.png": (lambda: png(orange, 1024, opaque=True), 2),
        ANDROID_STORE_ICON: (lambda: png(orange, 512, opaque=True), 2),
    }
    for file, canvas in ICONSET_FILES.items():
        rasters[MACOS_ICONSET / file] = (lambda canvas=canvas: macos_png(orange, canvas), 6)
    for file, size in IOS_MASTER_FILES.items():
        rasters[IOS_ASSETS / "AppIcon.appiconset" / file] = (
            lambda size=size: png(orange, size, opaque=True), 2)
    for name in VARIANTS:
        palette = PALETTES[name]
        for label, size in RASTERS:
            rasters[VARIANTS_DIR / f"{name}-{label}.png"] = (lambda palette=palette, size=size: png(palette, size), 6)
        rasters[VARIANTS_DIR / f"{name}-macos.png"] = (lambda palette=palette: macos_png(palette, MACOS_DOCK), 6)
        rasters[VARIANTS_DIR / f"{name}-macos-26.png"] = (
            lambda palette=palette: macos_png(palette, MACOS_DOCK, shadow=False), 6)
        rasters[IOS_ASSETS / f"AppIcon{title(name)}.appiconset/AppIcon-1024.png"] = (
            lambda palette=palette: png(palette, 1024, opaque=True), 2)
    return rasters


def check_declarations():
    manifest = (ANDROID_MAIN / "AndroidManifest.xml").read_text(encoding="utf-8")
    aliases = re.findall(r'<activity-alias\s+android:name="\.Icon(\w+)"', manifest)
    if sorted(aliases) != sorted(title(name) for name in ICONS):
        raise ValueError(f"AndroidManifest.xml declares launcher icons {aliases}, expected {ICONS}")
    project = IOS_PROJECT.read_text(encoding="utf-8")
    declared = re.search(r"ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES: \"([^\"]*)\"", project)
    expected = [f"AppIcon{title(name)}" for name in VARIANTS]
    if not declared or sorted(declared.group(1).split()) != sorted(expected):
        raise ValueError(f"project.yml must list the alternate icons as \"{' '.join(expected)}\"")


def unexpected_files(known):
    """Files in the directories this script owns that it does not make: the
    variants, the iconset, the drawables (but for the hand-made ones), the
    mipmaps and the iOS icon sets. `known` lists the files it makes."""
    known = set(known) | {IOS_ASSETS / "AppIcon.appiconset/Contents.json"}
    owned = [VARIANTS_DIR.glob("*"), MACOS_ICONSET.glob("*"),
             (path for path in (ANDROID_RES / "drawable").glob("*") if path.name not in HAND_MADE_DRAWABLES),
             ANDROID_RES.glob("mipmap-*/*"),
             IOS_ASSETS.glob("AppIcon*.appiconset/*")]
    return sorted({path for found in owned for path in found} - known)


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
        print(f"{'Checked' if args.check else 'Generated'} {len(ICONS)} icons: "
              f"{len(texts)} text files and {len(rasters)} rasters")
        return 0
    except (OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
