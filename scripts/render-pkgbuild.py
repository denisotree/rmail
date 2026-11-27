#!/usr/bin/env python3
"""Render the AUR rmail-bin package files, or check a version against the sources.

`--version V (--sha256 HEX | --sha256sums FILE) --out DIR` writes DIR/PKGBUILD and
DIR/.SRCINFO. The .SRCINFO is written here because there is no makepkg on macOS;
CI compares it with `makepkg --printsrcinfo`.

`--check-release V` fails unless Cargo.toml and the AppStream metainfo both name V.
"""

import argparse
import re
import sys
import tomllib
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TEMPLATE = ROOT / "packaging/aur/rmail-bin/PKGBUILD.in"
METAINFO = ROOT / "resources/io.github.denisotree.rmail.metainfo.xml"
VERSION = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta|rc)\.[1-9][0-9]*)?")

# The libraries the executable loads, as the RPM spec and test-rpm.sh list them
# (test-render-pkgbuild.py keeps this equal to the spec), and the Arch package
# that ships each one.
SONAME_PACKAGES = {
    "libfontconfig.so.1": "fontconfig",
    "libX11.so.6": "libx11",
    "libX11-xcb.so.1": "libx11",
    "libXcursor.so.1": "libxcursor",
    "libXi.so.6": "libxi",
    "libwayland-client.so.0": "wayland",
    "libxkbcommon.so.0": "libxkbcommon",
    "libxkbcommon-x11.so.0": "libxkbcommon-x11",
}
# Packages for the non-library requirements of the RPM spec, plus the C runtime
# of every Rust executable.
DEPENDS = sorted({*SONAME_PACKAGES.values(), "hicolor-icon-theme", "xdg-utils", "glibc", "gcc-libs"})

DESCRIPTION = "Native, offline-first email, calendar and contacts client (pre-built binary)"
URL = "https://github.com/denisotree/rmail"


def pkgver(version):
    return version.replace("-", "_")


def source(version):
    asset = f"rmail-{version}-linux-x64.tar.gz"
    return asset, f"{asset}::{URL}/releases/download/v{version}/{asset}"


def sha_from_sums(text, version):
    asset = source(version)[0]
    for line in text.splitlines():
        parts = line.split()
        if len(parts) == 2 and parts[1].lstrip("*") == asset:
            return parts[0]
    raise ValueError(f"{asset} is not listed in SHA256SUMS")


def pkgbuild(version, sha256):
    text = TEMPLATE.read_text(encoding="utf-8")
    values = {
        "@VERSION@": version,
        "@PKGVER@": pkgver(version),
        "@DEPENDS@": " ".join(f"'{name}'" for name in DEPENDS),
        "@SHA256@": sha256,
    }
    for key, value in values.items():
        text = text.replace(key, value)
    return text


def srcinfo(version, sha256):
    # makepkg --printsrcinfo: one tab, `key = value`, keys in its fixed order.
    fields = [
        ("pkgdesc", DESCRIPTION), ("pkgver", pkgver(version)), ("pkgrel", "1"), ("url", URL),
        ("arch", "x86_64"), ("license", "AGPL-3.0-only"),
        *(("depends", name) for name in DEPENDS),
        ("provides", "rmail"), ("conflicts", "rmail"),
        ("source", source(version)[1]), ("sha256sums", sha256),
    ]
    body = "".join(f"\t{key} = {value}\n" for key, value in fields)
    return f"pkgbase = rmail-bin\n{body}\npkgname = rmail-bin\n"


def check_release(version):
    """Cargo.toml and the metainfo's newest release must both be the published version."""
    cargo = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    if cargo != version:
        raise ValueError(f"Cargo.toml is at {cargo}, not {version}")
    release = ET.parse(ROOT / "resources/io.github.denisotree.rmail.metainfo.xml").find("./releases/release")
    listed = None if release is None else release.get("version")
    if listed != version:
        raise ValueError(f"The metainfo release is {listed}, not {version}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--version")
    parser.add_argument("--sha256")
    parser.add_argument("--sha256sums", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--check-release", metavar="VERSION")
    args = parser.parse_args()
    try:
        if args.check_release is not None:
            if not VERSION.fullmatch(args.check_release):
                raise ValueError(f"{args.check_release!r} is not a version like 1.2.3 or 1.2.3-alpha.4")
            check_release(args.check_release)
            return
        if not args.version or not args.out or bool(args.sha256) == bool(args.sha256sums):
            parser.error("give --version, --out and one of --sha256 or --sha256sums")
        if not VERSION.fullmatch(args.version):
            raise ValueError(f"{args.version!r} is not a version like 1.2.3 or 1.2.3-alpha.4")
        sha256 = args.sha256 or sha_from_sums(args.sha256sums.read_text(encoding="utf-8"), args.version)
        if not re.fullmatch(r"[0-9a-f]{64}", sha256):
            raise ValueError(f"{sha256!r} is not a SHA-256 hash")
        args.out.mkdir(parents=True, exist_ok=True)
        (args.out / "PKGBUILD").write_text(pkgbuild(args.version, sha256), encoding="utf-8")
        (args.out / ".SRCINFO").write_text(srcinfo(args.version, sha256), encoding="utf-8")
    except (OSError, ValueError) as error:
        sys.exit(str(error))


if __name__ == "__main__":
    main()
