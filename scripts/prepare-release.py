#!/usr/bin/env python3
"""Stage desktop and Android downloads with checksums."""

import hashlib
import os
import shutil
from pathlib import Path


def prepare(source: Path, destination: Path, version: str) -> None:
    deb_version = version.replace("-", "~", 1)
    # GitHub rewrites '~' in asset filenames. Normalize before checksumming;
    # the package's internal Debian version keeps '~' for prerelease ordering.
    deb_filename_version = deb_version.replace("~", ".")
    # Each workflow artifact unpacks into source/<artifact name>.
    packages = (
        # (workflow artifact, package file, download name)
        ("rmail-linux-x64", "rmail.AppImage", f"rmail-{version}-linux-x64.AppImage"),
        ("rmail-linux-x64", f"rmail-client_{deb_version}_amd64.deb", f"rmail-client_{deb_filename_version}_amd64.deb"),
        ("rmail-linux-arm64", "rmail.AppImage", f"rmail-{version}-linux-arm64.AppImage"),
        ("rmail-linux-arm64", f"rmail-client_{deb_version}_arm64.deb", f"rmail-client_{deb_filename_version}_arm64.deb"),
        ("rmail-linux-x64", f"rmail-{version}-linux-x64.tar.gz", f"rmail-{version}-linux-x64.tar.gz"),
        ("rmail-linux-arm64", f"rmail-{version}-linux-arm64.tar.gz", f"rmail-{version}-linux-arm64.tar.gz"),
        ("rmail-rpm-x64", "rmail.rpm", f"rmail-client-{version}-linux-x64.rpm"),
        ("rmail-rpm-arm64", "rmail.rpm", f"rmail-client-{version}-linux-arm64.rpm"),
        ("rmail-flatpak-x64", "rmail.flatpak", f"rmail-{version}-linux-x64.flatpak"),
        ("rmail-flatpak-arm64", "rmail.flatpak", f"rmail-{version}-linux-arm64.flatpak"),
        ("rmail-macos-arm64", "rmail-macos-arm64.zip", f"rmail-{version}-macos-arm64.zip"),
        ("rmail-macos-arm64", "rmail-macos-arm64.dmg", f"rmail-{version}-macos-arm64.dmg"),
        ("rmail-macos-x64", "rmail-macos-x64.zip", f"rmail-{version}-macos-x64.zip"),
        ("rmail-macos-x64", "rmail-macos-x64.dmg", f"rmail-{version}-macos-x64.dmg"),
        ("rmail-android-signed-arm64", "rmail.apk", f"rmail-{version}-android-arm64.apk"),
    )
    # Validate every input before copying anything; unrelated benchmark files
    # are intentionally excluded from the public downloads.
    selected = []
    for artifact, name, output_name in packages:
        matches = list((source / artifact).rglob(name))
        if len(matches) != 1 or not matches[0].is_file() or matches[0].stat().st_size == 0:
            raise ValueError(f"Expected exactly one nonempty {artifact}/{name}, found {len(matches)}")
        selected.append((matches[0], output_name))
    destination.mkdir()  # Refuse to mix new artifacts with a stale dist folder.
    for path, name in selected:
        shutil.copyfile(path, destination / name)
    checksums = []
    for output in sorted(destination.iterdir()):
        with output.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        checksums.append(f"{digest}  {output.name}\n")
    (destination / "SHA256SUMS").write_text("".join(checksums), encoding="utf-8")


def release_notes(version: str) -> str:
    android = (
        "An Android arm64 APK (Android 8.0+) is included. Every Android build "
        "is signed with one key, and previews and stable releases share one signing "
        "identity, so newer versions can update the app without uninstalling it. "
        "Android OAuth requires separate registrations tied to the APK signing "
        "identity; desktop keys alone do not enable it.\n"
    )
    return (
        "rmail is a native email, calendar and contacts client. This release has "
        "desktop builds for Linux on x64 and arm64, and macOS Apple "
        "silicon and Intel. Linux testers can choose AppImage, Debian, RPM, "
        "Flatpak or a tarball on either architecture, and Arch Linux users can "
        "install the `rmail-bin` package from the AUR.\n\n"
        "The RPMs support Fedora 43 and 44, openSUSE Tumbleweed and Leap 16.0, and "
        "Red Hat Enterprise Linux 10 and its rebuilds, on x86_64 and aarch64. Each "
        "package is built on Fedora 43 and tested in clean containers on all of "
        "them, including PDF rendering and startup. They are not signed; "
        "SHA256SUMS and the attestations cover them. Install a download with "
        f"`sudo dnf install ./rmail-client-{version}-linux-x64.rpm` "
        "(or `-linux-arm64.rpm`), or on openSUSE "
        f"`sudo zypper --no-gpg-checks install ./rmail-client-{version}-linux-x64.rpm`: zypper "
        "stops at the missing signature otherwise, and SHA256SUMS and the build "
        "attestations vouch for the file. Verify it against SHA256SUMS first. "
        "dnf does not check the signature of a local file by default. If a graphical "
        "installer reports a conflict, these commands show the dependency details.\n\n"
        f"`rmail-{version}-linux-x64.tar.gz` (and `-linux-arm64.tar.gz`) unpack to an "
        "`rmail/` folder that runs from wherever it is unpacked: start `bin/rmail`.\n\n"
        "Signing in with Google is turned off for new accounts. Gmail connects "
        "over IMAP and SMTP with an app password from your Google account.\n\n"
        "AI agents can work with your mail over the Model Context Protocol, once you "
        "turn that on in Settings, AI agents. You choose for each account whether they "
        "may read, draft, send, mark, move and label. rmail asks you before an agent "
        "saves an attachment or sends a message with files, and keeps answering agents "
        "in the background until you quit it completely. If you used agents before, "
        "sending is off until you allow it.\n\n"
        "macOS downloads are signed and notarized by Apple (Developer ID), so "
        "Gatekeeper opens them without extra steps. "
        "macOS requires version 14 or later. Updates are installed manually.\n\n"
        "Download the installer for your platform, or use a ZIP for manual "
        "installation. The Flatpak is a sideloaded bundle with no tray icon; "
        "Keep running in the background works once the desktop's Background "
        "portal allows it. "
        "SHA256SUMS covers every download, and GitHub "
        "records signed build-provenance attestations.\n\n"
        "The iOS app (iOS 17 or later) is not a download here: it ships through "
        "TestFlight. See "
        "https://github.com/denisotree/rmail/blob/main/docs/install.md#ios.\n\n"
        + android
    )


if __name__ == "__main__":
    version = os.environ["RELEASE_VERSION"]
    prepare(Path("release-assets"), Path("dist"), version)
    Path("release-notes.md").write_text(release_notes(version), encoding="utf-8")
