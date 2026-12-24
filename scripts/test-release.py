#!/usr/bin/env python3
"""Exercise release validation and publishing without contacting GitHub."""

import base64
import hashlib
import importlib.util
import json
import os
import plistlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import textwrap
import tomllib
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
# Temporary files stay in the checkout's ignored .tmp, for these tests and
# for the scripts they run. The packaging tests run scripts by a relative
# path from `cwd=root`, so the scripts' `cd ... && pwd` reports the kernel's
# resolved working directory. Resolve the temporary root too (.tmp may be a
# link), or the expected and the logged paths spell the same files
# differently.
TEMPORARY = SCRIPTS.parent / ".tmp/test-release"
TEMPORARY.mkdir(parents=True, exist_ok=True)
tempfile.tempdir = os.environ["TMPDIR"] = os.path.realpath(TEMPORARY)


def load_script(name):
    spec = importlib.util.spec_from_file_location(name, SCRIPTS / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


release_metadata = load_script("release-metadata")
metadata = release_metadata.metadata
on_main = release_metadata.on_main
release_assets = load_script("prepare-release")
prepare = release_assets.prepare
android_signing = load_script("verify-android-signing")
verify_android_signing = android_signing.verify
android_version_code = load_script("android-version-code").version_code
linux_metadata = load_script("stage-linux-metadata")
stage_linux_metadata = linux_metadata.stage


def workspace_keys(manifest):
    """Keys of a parsed Cargo manifest still taken from a workspace."""
    found = []

    def walk(path, value):
        if isinstance(value, dict):
            if value.get("workspace") is True:
                found.append(".".join(path))
            for key, item in value.items():
                walk([*path, key], item)

    walk([], manifest)
    return found


def git(root, *args):
    """Run git in a test repository, away from the user's git configuration."""
    environment = {
        **os.environ,
        "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_AUTHOR_NAME": "Test", "GIT_AUTHOR_EMAIL": "test@example.com",
        "GIT_COMMITTER_NAME": "Test", "GIT_COMMITTER_EMAIL": "test@example.com",
    }
    result = subprocess.run(
        ["git", "-C", str(root), *args], env=environment, capture_output=True, text=True, check=True,
    )
    return result.stdout.strip()


class ReleaseTests(unittest.TestCase):
    def test_android_ci_never_generates_a_release_key(self):
        for ci_variable in ("CI", "GITHUB_ACTIONS"):
            with self.subTest(ci_variable=ci_variable), tempfile.TemporaryDirectory() as directory:
                environment = {
                    **os.environ,
                    "CI": "", "GITHUB_ACTIONS": "", ci_variable: "true",
                    "RMAIL_ANDROID_KEYSTORE": "",
                    "RMAIL_ANDROID_VERSION_NAME": "0.1.0-alpha.8",
                    "XDG_DATA_HOME": directory,
                }
                result = subprocess.run(
                    ["bash", str(SCRIPTS / "build-android-test-apk.sh")],
                    env=environment, capture_output=True, text=True,
                )
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("requires RMAIL_ANDROID_KEYSTORE", result.stderr)
                self.assertEqual(list(Path(directory).rglob("*")), [])

    def test_android_persistent_key_restore_and_pin(self):
        # Exercise the workflow's actual restore command and its verifier.
        # Stand in for keytool's public DER export; no private keys in fixtures.
        certificate = b"original public certificate"
        digest = hashlib.sha256(certificate).hexdigest()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "scripts").mkdir()
            (root / "platform/android").mkdir(parents=True)
            pin = root / "platform/android/app-signing-certificate.sha256"
            pin.write_text(digest + "\n")
            for name in ("verify-android-keystore.sh", "restore-android-keystore.sh"):
                shutil.copyfile(SCRIPTS / name, root / "scripts" / name)
            keytool = root / "keytool"
            keytool.write_text(
                "#!/usr/bin/env python3\n"
                "import os, pathlib, sys\n"
                "if sys.argv[1] == '-list':\n"
                "    print('Keystore type: JKS')\n"
                "    sys.exit(0)\n"
                "assert sys.argv[1] in ('-exportcert', '-certreq')\n"
                "assert sys.argv[2] == '-keystore'\n"
                "assert sys.argv[4:8] == ['-alias', 'release-key', '-storepass:env', 'RMAIL_ANDROID_KEYSTORE_PASSWORD']\n"
                "if os.environ['RMAIL_ANDROID_KEYSTORE_PASSWORD'] != 'fixture store password': sys.exit(1)\n"
                "if sys.argv[1] == '-certreq':\n"
                "    assert sys.argv[8:] == ['-keypass:env', 'RMAIL_ANDROID_KEY_PASSWORD']\n"
                "    sys.exit(0 if os.environ['RMAIL_ANDROID_KEY_PASSWORD'] == 'fixture key password' else 1)\n"
                "data = pathlib.Path(sys.argv[3]).read_bytes()\n"
                "if data == b'unreadable keystore': sys.exit(1)\n"
                "sys.stdout.buffer.write(data)\n"
            )
            keytool.chmod(0o755)
            output = root / "github-env"
            environment = {
                **os.environ, "PATH": f"{root}{os.pathsep}{os.environ['PATH']}",
                "RUNNER_TEMP": str(root), "GITHUB_ENV": str(output),
                "RMAIL_ANDROID_KEY_ALIAS": "release-key",
                "RMAIL_ANDROID_KEYSTORE_PASSWORD": "fixture store password",
                "RMAIL_ANDROID_KEY_PASSWORD": "fixture key password",
            }
            for encoded, success, message in (
                ("", False, "RMAIL_ANDROID_KEYSTORE_BASE64 is required"),
                ("not base64!", False, ""),
                (base64.b64encode(b"unreadable keystore").decode(), False, ""),
                (base64.b64encode(b"replacement public certificate").decode(), False, "differs from the pinned"),
                (base64.b64encode(certificate).decode(), True, digest),
            ):
                with self.subTest(encoded=encoded):
                    output.unlink(missing_ok=True)
                    result = subprocess.run(
                        ["bash", str(root / "scripts/restore-android-keystore.sh")], cwd=root,
                        env={**environment, "RMAIL_ANDROID_KEYSTORE_BASE64": encoded},
                        capture_output=True, text=True,
                    )
                    self.assertEqual(result.returncode == 0, success, result.stderr)
                    self.assertIn(message, result.stdout + result.stderr)
                    if success:
                        keystore = Path(output.read_text().strip().split("=", 1)[1])
                        self.assertEqual(keystore.stat().st_mode & 0o777, 0o600)
                    else:
                        self.assertFalse(output.exists())
                        self.assertFalse(list(root.glob("rmail-app-signing.*.keystore")))
            output.unlink()
            result = subprocess.run(
                ["bash", str(root / "scripts/restore-android-keystore.sh")],
                env={**environment, "RMAIL_ANDROID_KEYSTORE_BASE64": base64.b64encode(certificate).decode(),
                     "RMAIL_ANDROID_KEY_PASSWORD": "wrong password"},
                capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(output.exists())
            self.assertEqual(list(root.glob("rmail-app-signing.*.keystore")), [keystore])
            for missing in ("RMAIL_ANDROID_KEYSTORE_PASSWORD", "RMAIL_ANDROID_KEY_ALIAS", "RMAIL_ANDROID_KEY_PASSWORD"):
                with self.subTest(missing=missing):
                    result = subprocess.run(
                        ["bash", str(root / "scripts/restore-android-keystore.sh")],
                        env={**environment, "RMAIL_ANDROID_KEYSTORE_BASE64": base64.b64encode(certificate).decode(),
                             missing: ""},
                        capture_output=True, text=True,
                    )
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(f"requires {missing}", result.stderr)
                    self.assertFalse(output.exists())
                    self.assertEqual(list(root.glob("rmail-app-signing.*.keystore")), [keystore])
            for value in ("", "not-a-digest"):
                pin.write_text(value)
                result = subprocess.run(
                    ["bash", str(root / "scripts/verify-android-keystore.sh")],
                    env={**environment, "RMAIL_ANDROID_KEYSTORE": str(keystore)},
                    capture_output=True, text=True,
                )
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("pinned Android app signing certificate SHA-256 is invalid", result.stderr)

    def test_android_version_codes_order_all_release_channels(self):
        versions = (
            "0.1.0-alpha.8", "0.1.0-alpha.999", "0.1.0-beta.1", "0.1.0-beta.999",
            "0.1.0-rc.1", "0.1.0-rc.999", "0.1.0", "0.1.1-alpha.1", "0.1.1",
            "0.2.0-alpha.1", "0.99.99", "1.0.0-alpha.1", "20.99.99",
        )
        codes = [android_version_code(version) for version in versions]
        self.assertEqual(codes, sorted(set(codes)))
        self.assertEqual(android_version_code("0.1.0-alpha.8"), 1_000_008)
        self.assertEqual(android_version_code("0.1.0"), 1_009_999)
        self.assertLessEqual(max(codes), 2_100_000_000)
        for version in ("21.0.0", "0.100.0", "0.0.100", "0.1.0-alpha.1000", "0.1.0-alpha.0",
                        "01.1.0", "0.1.0-dev.1", "0.1.0+build", "0.1.0-alpha.01"):
            with self.subTest(version=version), self.assertRaises(ValueError):
                android_version_code(version)

    def test_flatpak_pdfium_builds_the_pinned_release(self):
        module = (SCRIPTS.parent / "packaging/flatpak/pdfium.yml").read_text()
        # The Flatpaks build from source the PDFium branch that the other
        # packages download, so every package previews PDFs the same way.
        pinned = load_script("stage-pdfium")
        self.assertIn(
            "  - type: git\n    url: https://pdfium.googlesource.com/pdfium\n"
            f"    # branch {pinned.RELEASE}\n    commit: ",
            module,
        )
        self.assertIn(f"DEPS file of\n# the {pinned.RELEASE} branch", module)
        self.assertIn("install -Dm0755 out/Release/libpdfium.so /app/lib/rmail/libpdfium.so", module)
        text = (SCRIPTS.parent / "packaging/flatpak/io.github.denisotree.rmail.yml").read_text()
        self.assertIn("\nmodules:\n  # PDFium built from source; the app checks the PDF preview against it below.\n  - pdfium.yml\n", text)
        self.assertIn("      - python3 scripts/test-pdf-preview.py /app/bin/rmail\n", text)

    def test_flatpak_cargo_sources_match_lockfile(self):
        project = SCRIPTS.parent
        packages = tomllib.loads((project / "Cargo.lock").read_text())["package"]
        expected = {
            f"cargo/vendor/{package['name']}-{package['version']}": package
            for package in packages
            if package.get("source", "").startswith("registry+")
        }
        # Git dependencies: one checkout per repository and commit, each of
        # its crates copied into the vendor directory under its name.
        git_packages = {
            f"cargo/vendor/{package['name']}": package
            for package in packages
            if package.get("source", "").startswith("git+")
        }
        repositories = {}
        for package in git_packages.values():
            source = package["source"].removeprefix("git+")
            url, _, commit = source.partition("#")
            repository, _, query = url.partition("?")
            repositories[(repository, commit)] = query
        sources = json.loads(
            (project / "packaging/flatpak/cargo-sources.json").read_text()
        )
        self.assertEqual(
            len(sources),
            len(expected) * 2 + len(repositories) + len(git_packages) * 3 + 1,
        )

        archives = {source["dest"]: source for source in sources if source["type"] == "archive"}
        checksums = {
            source["dest"]: json.loads(source["contents"])["package"]
            for source in sources
            if source["type"] == "inline" and source.get("dest-filename") == ".cargo-checksum.json"
        }
        self.assertEqual(set(archives), set(expected))
        self.assertEqual(
            checksums,
            {destination: package["checksum"] for destination, package in expected.items()}
            | {destination: None for destination in git_packages},
        )
        for destination, package in expected.items():
            name = package["name"]
            version = package["version"]
            source = archives[destination]
            self.assertEqual(source["archive-type"], "tar-gzip")
            self.assertEqual(source["sha256"], package["checksum"])
            self.assertEqual(
                source["url"],
                f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
            )

        checkouts = {
            (source["url"], source["commit"]): source["dest"]
            for source in sources
            if source["type"] == "git"
        }
        self.assertEqual(set(checkouts), set(repositories))
        for (repository, commit), destination in checkouts.items():
            name = repository.rstrip("/").rsplit("/", 1)[-1]
            self.assertEqual(destination, f"flatpak-cargo/git/{name}-{commit[:7]}")
        copies = [
            command
            for source in sources
            if source["type"] == "shell"
            for command in source["commands"]
        ]
        self.assertEqual(
            sorted(command.rsplit(" ", 1)[-1].strip('"') for command in copies),
            sorted(git_packages),
        )
        manifests = {
            source["dest"]: tomllib.loads(source["contents"])
            for source in sources
            if source["type"] == "inline" and source.get("dest-filename") == "Cargo.toml"
        }
        self.assertEqual(set(manifests), set(git_packages))
        for destination, package in git_packages.items():
            # Written out without workspace settings, which the copied crate
            # can no longer reach.
            self.assertEqual(manifests[destination]["package"]["name"], package["name"])
            self.assertEqual(manifests[destination]["package"]["version"], package["version"])
            self.assertEqual(workspace_keys(manifests[destination]), [])

        config = (
            '[source.vendored-sources]\n'
            'directory = "cargo/vendor"\n\n'
            '[source.crates-io]\n'
            'replace-with = "vendored-sources"\n'
        )
        for (repository, commit), query in sorted(repositories.items()):
            key, _, value = query.partition("=")
            config += (
                f'\n[source."{repository}"]\n'
                f'git = "{repository}"\n'
                'replace-with = "vendored-sources"\n'
                f'{key} = "{value}"\n'
            )
        self.assertEqual(
            sources[-1],
            {
                "type": "inline",
                "contents": config,
                "dest": "cargo",
                "dest-filename": "config",
            },
        )

    def test_android_ci_output_and_oauth_fingerprints(self):
        signing = (SCRIPTS / "fixtures/apksigner-v2.txt").read_text()
        expected = "6f269ab047ca5d5eae7317758a265251e3d5645c5307633a5b92d192b8646280"
        for output in (signing, signing.replace("V2 Signer:", "Signer #1")):
            verify_android_signing(output, "test", expected)
            verify_android_signing(output, "production", expected)
            with self.assertRaises(ValueError):
                verify_android_signing(output, "test", "00" * 32)
            with self.assertRaises(ValueError):
                verify_android_signing(output, "production")
            self.assertEqual(android_signing.certificate_digest(output, "SHA-1"), "ce48c46e4aa046ef007c1f965f8797691ba40e9f")
        with self.assertRaisesRegex(ValueError, "unsupported output format"):
            verify_android_signing(signing.replace("V2 Signer:", "Unknown Signer:"), "test", expected)

        # The subsequent OAuth identity-export step must support the same SDK
        # format as APK verification, or a valid package would still fail CI.
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            build_tools = root / "build-tools/36.0.0"
            build_tools.mkdir(parents=True)
            signer = build_tools / "apksigner"
            signer.write_text(f"#!/usr/bin/env python3\nprint({signing!r})\n")
            signer.chmod(0o755)
            apk = root / "app.apk"
            apk.write_bytes(b"fixture")
            output = subprocess.check_output(
                ["bash", str(SCRIPTS / "android-signing-identities.sh"), str(apk)],
                env={**os.environ, "ANDROID_HOME": str(root)}, text=True,
            )
            self.assertIn("Google Android OAuth SHA-1: CE:48:C4:6E:4A:A0:46:EF:00:7C:1F:96:5F:87:97:69:1B:A4:0E:9F", output)

    def test_android_signing_uses_certificate_not_display_name(self):
        digest = "ab" * 32
        for subject in ("CN=rmail Test, O=Android, C=US", "C=US,O=Android,CN=rmail Test"):
            signing = (
                "Verified using v2 scheme (APK Signature Scheme v2): true\n"
                "Number of signers: 1\n"
                f"Signer #1 certificate DN: {subject}\n"
                f"Signer #1 certificate SHA-256 digest: {digest}\n"
            )
            for mode in ("test", "production"):
                with self.subTest(subject=subject, mode=mode):
                    verify_android_signing(signing, mode, digest.upper())
                    for expected in (None, "", "invalid", "cd" * 32):
                        with self.assertRaises(ValueError):
                            verify_android_signing(signing, mode, expected)
                    with self.assertRaises(ValueError):
                        verify_android_signing(signing.replace("signers: 1", "signers: 2"), mode, digest)
                    with self.assertRaises(ValueError):
                        verify_android_signing(signing.replace(": true", ": false"), mode, digest)
        # A plausible release subject cannot make a replacement key trusted.
        production = signing.replace("CN=rmail Test", "CN=Example Production").replace(digest, "cd" * 32)
        with self.assertRaises(ValueError):
            verify_android_signing(production, "production", digest)

    def test_linux_metadata_versions(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "resources").mkdir()
            for name in ("io.github.denisotree.rmail.desktop", "io.github.denisotree.rmail.metainfo.xml"):
                shutil.copyfile(SCRIPTS.parent / "resources" / name, root / "resources" / name)
            for version in ("0.2.0-alpha.1", "0.2.0-beta.2", "0.2.0-rc.3", "0.2.0"):
                with self.subTest(version=version):
                    (root / "Cargo.toml").write_text(f'[package]\nversion = "{version}"\n')
                    destination = root / version
                    with patch.dict(os.environ, {"SOURCE_DATE_EPOCH": "1767225600"}):
                        stage_linux_metadata(root, destination, arch="aarch64")
                    desktop = (destination / "usr/share/applications/io.github.denisotree.rmail.desktop").read_text()
                    self.assertIn(f"X-AppImage-Version={version}\n", desktop)
                    self.assertIn("X-AppImage-Arch=aarch64\n", desktop)
                    release = ET.parse(destination / "usr/share/metainfo/io.github.denisotree.rmail.metainfo.xml").find("./releases/release")
                    self.assertEqual(release.get("version"), version)
                    self.assertEqual(release.get("date"), "2026-01-01")
                    self.assertEqual(release.get("type"), "development" if "-" in version else "stable")
                    # Repackaging the same source must produce identical metadata
                    # without consulting the current date.
                    repeated = root / f"{version}-repeated"
                    with patch.dict(os.environ, {"SOURCE_DATE_EPOCH": "1767225600"}):
                        with patch.object(linux_metadata, "datetime", wraps=linux_metadata.datetime) as clock:
                            clock.now.side_effect = AssertionError("Metadata must use the source date")
                            stage_linux_metadata(root, repeated, arch="aarch64")
                    for path in destination.rglob("*"):
                        if path.is_file():
                            self.assertEqual(path.read_bytes(), (repeated / path.relative_to(destination)).read_bytes())
                    # A rebuild of the current release keeps its listed date,
                    # and the history keeps every published release.
                    releases = ET.parse(destination / "usr/share/metainfo/io.github.denisotree.rmail.metainfo.xml").findall("./releases/release")
                    self.assertEqual(
                        [r.get("version") for r in releases[1:]],
                        [r.get("version") for r in ET.parse(SCRIPTS.parent / "resources/io.github.denisotree.rmail.metainfo.xml").findall("./releases/release")],
                    )
                flatpak = root / f"{version}-flatpak"
                with patch.dict(os.environ, {"SOURCE_DATE_EPOCH": "1767225600"}):
                    stage_linux_metadata(root, flatpak, flatpak=True)
                desktop = (flatpak / "usr/share/applications/io.github.denisotree.rmail.desktop").read_text()
                self.assertNotIn("X-AppImage-", desktop)
            listed = ET.parse(root / "resources/io.github.denisotree.rmail.metainfo.xml").find("./releases/release")
            (root / "Cargo.toml").write_text(f'[package]\nversion = "{listed.get("version")}"\n')
            with patch.dict(os.environ, {"SOURCE_DATE_EPOCH": "1767225600"}):
                stage_linux_metadata(root, root / "listed", arch="x86_64")
            releases = ET.parse(root / "listed/usr/share/metainfo/io.github.denisotree.rmail.metainfo.xml").findall("./releases/release")
            self.assertEqual(releases[0].get("version"), listed.get("version"))
            self.assertEqual(releases[0].get("date"), listed.get("date"))
            self.assertEqual(len([r for r in releases if r.get("version") == listed.get("version")]), 1)
            # Every other package names the architecture it was built for.
            for arch in (None, "amd64", "arm64"):
                with self.subTest(arch=arch), self.assertRaisesRegex(ValueError, "architecture"):
                    stage_linux_metadata(root, root / "unnamed", arch=arch)
            for name in ("io.github.denisotree.rmail.desktop", "io.github.denisotree.rmail.metainfo.xml"):
                self.assertEqual((root / "resources" / name).read_bytes(), (SCRIPTS.parent / "resources" / name).read_bytes())

    @unittest.skipUnless(
        sys.platform.startswith("linux"),
        "AppRun runs inside a Linux AppImage and uses GNU readlink -m and install -D",
    )
    def test_appimage_integration_keeps_mail_link_arguments(self):
        # The desktop entry receives mail links through %U and its New email
        # action passes an empty one; integration only replaces the program.
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            appdir = root / "rmail.AppDir"
            stage_linux_metadata(SCRIPTS.parent, appdir, arch="x86_64")
            for icon in (
                "usr/share/icons/hicolor/512x512/apps/io.github.denisotree.rmail.png",
                "usr/share/icons/hicolor/scalable/apps/io.github.denisotree.rmail.svg",
            ):
                (appdir / icon).parent.mkdir(parents=True, exist_ok=True)
                (appdir / icon).write_text("icon")
            shutil.copyfile(SCRIPTS.parent / "resources/AppRun", appdir / "AppRun")
            appimage = root / "downloads/rmail.AppImage"
            appimage.parent.mkdir()
            appimage.write_text("appimage")
            home = root / "home"
            result = subprocess.run(
                ["bash", str(appdir / "AppRun"), "--integrate"],
                env={"PATH": os.environ["PATH"], "HOME": str(home), "APPIMAGE": str(appimage)},
                capture_output=True, text=True,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            installed = home / "Applications/rmail.AppImage"
            desktop = (home / ".local/share/applications/io.github.denisotree.rmail.desktop").read_text()
            exec_lines = [line for line in desktop.splitlines() if line.startswith("Exec=")]
            self.assertEqual(exec_lines, [f'Exec="{installed}" %U', f'Exec="{installed}" mailto:'])
            self.assertIn("MimeType=x-scheme-handler/mailto;\n", desktop)

    @unittest.skipUnless(
        sys.platform.startswith("linux") or shutil.which("dpkg-deb"),
        "packages for Linux; elsewhere it needs dpkg-deb, which is not installed",
    )
    def test_linux_package_metadata(self):
        # Exercise the actual shell packagers and dpkg, so shell expansion bugs
        # cannot hide behind Python-only asset tests. The host's `true` stands
        # in for every executable and library: an ELF on Linux, a Mach-O file
        # elsewhere, which only the stubbed linux-elf.py below looks at.
        self.assertIsNotNone(shutil.which("dpkg-deb"), "Linux packaging needs dpkg-deb")
        true = shutil.which("true")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            paths = (
                "scripts/build-deb.sh", "scripts/build-appimage.sh",
                "scripts/stage-linux-metadata.py", "resources/AppRun",
                "LICENSE", "THIRD_PARTY_NOTICES.md",
                "resources/io.github.denisotree.rmail.desktop", "resources/io.github.denisotree.rmail.metainfo.xml",
                "resources/app-icon/rmail-masked-512.png",
                "resources/app-icon/rmail-masked.svg",
                "resources/fonts/google-sans-flex/OFL.txt",
                "resources/fonts/google-sans-flex/README.md",
                "resources/debian/source-control.in", "resources/debian/control.in",
            )
            for name in paths:
                destination = root / name
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(SCRIPTS.parent / name, destination)
            shutil.copytree(SCRIPTS.parent / "LICENSES", root / "LICENSES")
            (root / "Cargo.toml").write_text('[package]\nversion = "0.1.0-alpha.1"\n')
            (root / "target/release").mkdir(parents=True)
            shutil.copyfile(true, root / "target/release/rmail")
            # This test checks package metadata using fixture ELFs. Stub only
            # the download/renderer helpers in the disposable checkout; actual
            # native PDF rendering is exercised by the dedicated smoke tests.
            (root / "scripts/stage-pdfium.py").write_text(
                "import pathlib, shutil, sys\n"
                "with open('pdfium-targets.txt', 'a') as output:\n"
                "    output.write(sys.argv[1] + '\\n')\n"
                "destination = pathlib.Path(sys.argv[2])\n"
                "destination.mkdir(parents=True, exist_ok=True)\n"
                f"shutil.copyfile({true!r}, destination / 'libpdfium.so')\n"
            )
            (root / "scripts/test-pdf-preview.py").write_text(
                "import pathlib, sys\n"
                "assert pathlib.Path(sys.argv[1]).is_file()\n"
            )
            # The host's true stands in for each architecture's executable;
            # test-pdf-packaging.py covers the real ELF helper.
            (root / "scripts/linux-elf.py").write_text(
                "import json, pathlib, sys\n"
                "with open('linux-elf-calls.jsonl', 'a') as output:\n"
                "    output.write(json.dumps(sys.argv[1:]) + '\\n')\n"
                "if sys.argv[1] == 'arch':\n"
                "    print(pathlib.Path('fixture-architecture').read_text())\n"
            )
            (root / "bin").mkdir()
            cargo = root / "bin/cargo"
            cargo.write_text(
                "#!/usr/bin/env python3\n"
                "import json, pathlib, sys\n"
                "with pathlib.Path('cargo-args.jsonl').open('a') as output:\n"
                "    output.write(json.dumps(sys.argv[1:]) + '\\n')\n"
            )
            cargo.chmod(0o755)
            # Model the explicitly bundled X11 libraries without depending on
            # the host's development packages or invoking real deployment tools.
            libraries = root / "fixture-libs"
            libraries.mkdir()
            for name in ("libxkbcommon-x11.so.0", "libxkbcommon.so.0"):
                shutil.copyfile(true, libraries / name)
            pkg_config = root / "bin/pkg-config"
            pkg_config.write_text(
                "#!/usr/bin/env python3\n"
                "import sys\n"
                "assert sys.argv[1:] == ['--variable=libdir', 'xkbcommon-x11']\n"
                f"print({str(libraries)!r})\n"
            )
            pkg_config.chmod(0o755)
            # The fixture ELFs carry no RUNPATH; report the one linuxdeploy sets.
            readelf = root / "bin/readelf"
            readelf.write_text(
                "#!/usr/bin/env python3\n"
                "import sys\n"
                "assert sys.argv[1] == '-d'\n"
                "runpath = '$ORIGIN/../lib' if sys.argv[2].endswith('/usr/bin/rmail') else '$ORIGIN'\n"
                "print(f' 0x000000000000001d (RUNPATH)            Library runpath: [{runpath}]')\n"
            )
            readelf.chmod(0o755)
            environment = {
                **os.environ, "PATH": f"{root / 'bin'}:{os.environ['PATH']}", "VERSION": "stale",
                "RMAIL_SKIP_BUILD": "0", "RMAIL_APP_FEATURES": "",
            }
            # These name local AppImage tools; the test sets them itself.
            for name in ("LINUXDEPLOY", "PATCHELF", "APPIMAGETOOL", "APPIMAGE_RUNTIME"):
                environment.pop(name, None)
            # A stand-in patchelf release, which a stand-in curl serves, and
            # which this copy of the packager pins instead of the real one.
            patchelf_release = root / "patchelf-release.tar.gz"
            patchelf_binary = root / "patchelf-binary"
            patchelf_binary.write_text("#!/bin/sh\necho patchelf stand-in\n")
            patchelf_binary.chmod(0o755)
            with tarfile.open(patchelf_release, "w:gz") as archive:
                archive.add(patchelf_binary, arcname="./bin/patchelf")
            packager = root / "scripts/build-appimage.sh"
            pinned, count = re.subn(
                r"(?m)^(\s*patchelf_sha256=)[0-9a-f]{64}$",
                rf"\g<1>{hashlib.sha256(patchelf_release.read_bytes()).hexdigest()}",
                packager.read_text(),
            )
            self.assertEqual(count, 2)
            packager.write_text(pinned)
            urls = root / "curl-urls.txt"
            curl = root / "bin/curl"
            curl.write_text(
                "#!/usr/bin/env python3\n"
                "import os, pathlib, shutil, sys\n"
                "arguments = sys.argv[1:]\n"
                "url = next(a for a in arguments if a.startswith('https://'))\n"
                f"with open({str(urls)!r}, 'a') as log:\n"
                "    log.write(url + '\\n')\n"
                "output = pathlib.Path(arguments[arguments.index('--output') + 1])\n"
                "if '/NixOS/patchelf/' in url and not os.environ.get('CURL_SERVES_JUNK'):\n"
                f"    shutil.copyfile({str(patchelf_release)!r}, output)\n"
                "else:\n"
                "    output.write_bytes(b'not the pinned file')\n"
            )
            curl.chmod(0o755)
            for machine, debian, pdfium in (
                ("x86_64", "amd64", "linux-x64"), ("aarch64", "arm64", "linux-arm64"),
            ):
                with self.subTest(machine=machine):
                    (root / "fixture-architecture").write_text(f"{machine} {debian} {pdfium}")
                    for name in ("pdfium-targets.txt", "linux-elf-calls.jsonl"):
                        (root / name).unlink(missing_ok=True)
                    result = subprocess.run(
                        ["bash", str(root / "scripts/build-deb.sh")], cwd=root,
                        env=environment, capture_output=True, text=True,
                    )
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    package = root / f"target/deb/rmail-client_0.1.0~alpha.1_{debian}.deb"
                    self.assertTrue(package.is_file())
                    for field, expected in (("Package", "rmail-client"), ("Version", "0.1.0~alpha.1"), ("Architecture", debian)):
                        value = subprocess.check_output(["dpkg-deb", "--field", str(package), field], text=True)
                        self.assertEqual(value.strip(), expected)
                    extracted = root / f"extracted-{machine}"
                    subprocess.run(["dpkg-deb", "--extract", str(package), str(extracted)], check=True)
                    desktop_path = "usr/share/applications/io.github.denisotree.rmail.desktop"
                    metainfo_path = "usr/share/metainfo/io.github.denisotree.rmail.metainfo.xml"
                    desktop = (extracted / desktop_path).read_text()
                    self.assertIn("X-AppImage-Version=0.1.0-alpha.1\n", desktop)
                    self.assertIn(f"X-AppImage-Arch={machine}\n", desktop)
                    release = ET.parse(extracted / metainfo_path).find("./releases/release")
                    self.assertEqual(release.get("version"), "0.1.0-alpha.1")
                    self.assertEqual(release.get("type"), "development")

                    # Exercise the AppImage shell packager up to its tool boundary,
                    # without downloading deployment tools or compiling the
                    # application. Stand-ins for the tools and the runtime sit
                    # where the packager caches the downloads for this
                    # architecture, and the variables that name local tools
                    # point at them. Only the stand-in patchelf release goes
                    # through the pinned download.
                    tools = root / "target/appimage/tools"
                    tools.mkdir(parents=True, exist_ok=True)
                    deploy = tools / f"linuxdeploy-{machine}.AppImage"
                    deploy.write_text('''#!/usr/bin/env python3
import json, os, pathlib, shutil, subprocess, sys
patchelf = os.environ.get("PATCHELF")
version = subprocess.run([patchelf], capture_output=True, text=True, check=True).stdout.strip() if patchelf else None
with open(pathlib.Path(__file__).parent / "tool-runs.txt", "a") as runs:
    runs.write(json.dumps(["linuxdeploy", patchelf, os.environ.get("NO_STRIP"), version]) + "\\n")
appdir = pathlib.Path(sys.argv[sys.argv.index("--appdir") + 1])
library = pathlib.Path(sys.argv[sys.argv.index("--library") + 1])
assert library.name == "libxkbcommon-x11.so.0"
for name in ("libxkbcommon-x11.so.0", "libxkbcommon.so.0"):
    shutil.copyfile(library.parent / name, appdir / "usr/lib" / name)
(appdir / "io.github.denisotree.rmail.desktop").symlink_to("usr/share/applications/io.github.denisotree.rmail.desktop")
''')
                    pack = tools / f"appimagetool-{machine}.AppImage"
                    pack.write_text('''#!/usr/bin/env python3
import json, os, pathlib, sys
with open(pathlib.Path(__file__).parent / "tool-runs.txt", "a") as runs:
    runs.write(json.dumps(["appimagetool"]) + "\\n")
arguments = sys.argv[1:]
runtime = pathlib.Path(arguments.pop(arguments.index("--runtime-file") + 1))
arguments.remove("--runtime-file")
appdir, output = map(pathlib.Path, arguments)
output.write_text(json.dumps({
    "version": os.environ.get("VERSION"),
    "runtime": runtime.read_text(),
    "desktop": (appdir / "io.github.denisotree.rmail.desktop").read_text(),
    "metainfo": (appdir / "usr/share/metainfo/io.github.denisotree.rmail.metainfo.xml").read_text(),
}))
''')
                    deploy.chmod(0o755)
                    pack.chmod(0o755)
                    runtime = tools / f"runtime-{machine}"
                    runtime.write_text(f"{machine} runtime")
                    stand_ins = {"LINUXDEPLOY": str(deploy), "APPIMAGETOOL": str(pack), "APPIMAGE_RUNTIME": str(runtime)}
                    result = subprocess.run(
                        ["bash", str(root / "scripts/build-appimage.sh")], cwd=root,
                        env={**environment, **stand_ins}, capture_output=True, text=True,
                    )
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    self.assertRegex(
                        urls.read_text(),
                        rf"^https://github\.com/NixOS/patchelf/releases/download/([^/]+)/patchelf-\1-{machine}\.tar\.gz\n$",
                    )
                    urls.unlink()
                    # linuxdeploy runs the patchelf unpacked from the pinned
                    # release, never the old one it bundles, and strips nothing.
                    unpacked = tools / f"patchelf-{machine}/bin/patchelf"
                    runs = [json.loads(line) for line in (tools / "tool-runs.txt").read_text().splitlines()]
                    self.assertEqual(runs, [
                        ["linuxdeploy", str(unpacked), "1", "patchelf stand-in"], ["appimagetool"],
                    ])
                    packaged = json.loads((root / "target/appimage/rmail.AppImage").read_text())
                    # The runtime is always given, never left to appimagetool.
                    self.assertEqual(packaged["runtime"], f"{machine} runtime")
                    self.assertEqual(packaged["version"], "0.1.0-alpha.1")
                    self.assertIn("X-AppImage-Version=0.1.0-alpha.1\n", packaged["desktop"])
                    self.assertIn(f"X-AppImage-Arch={machine}\n", packaged["desktop"])
                    release = ET.fromstring(packaged["metainfo"]).find("./releases/release")
                    self.assertEqual(release.get("version"), "0.1.0-alpha.1")
                    self.assertEqual(release.get("type"), "development")

                    # Both packages carry this architecture's PDFium, and every
                    # staged ELF file is checked for the machine's page sizes.
                    self.assertEqual((root / "pdfium-targets.txt").read_text().split(), [pdfium, pdfium])
                    calls = [
                        json.loads(line)
                        for line in (root / "linux-elf-calls.jsonl").read_text().splitlines()
                    ]
                    executable = str(root / "target/release/rmail")
                    self.assertEqual(calls, [
                        ["arch", executable],
                        ["verify", str(root / "target/deb/debian/rmail-client")],
                        ["arch", executable],
                        ["verify", str(root / "target/appimage/rmail.AppDir")],
                        ["verify", str(root / "target/appimage/.rmail.AppImage.new")],
                    ])

                    # Without stand-ins the packager downloads each tool from its
                    # pinned release. A file that misses its checksum is never
                    # run or embedded, whether downloaded or already cached.
                    # Each round names the tools before one, so that one is
                    # the download that fails.
                    (tools / "tool-runs.txt").unlink()
                    (tools / f"patchelf-{machine}.tar.gz").write_bytes(b"damaged")
                    stand_ins["PATCHELF"] = str(unpacked)
                    # Reuse the executable rather than count another build.
                    (root / "target/release/rmail").chmod(0o755)
                    downloads = (
                        ("LINUXDEPLOY", rf"linuxdeploy/linuxdeploy/releases/download/[^/]+/linuxdeploy-{machine}\.AppImage"),
                        ("PATCHELF", rf"NixOS/patchelf/releases/download/([^/]+)/patchelf-\1-{machine}\.tar\.gz"),
                        ("APPIMAGETOOL", rf"AppImage/appimagetool/releases/download/[^/]+/appimagetool-{machine}\.AppImage"),
                        ("APPIMAGE_RUNTIME", rf"AppImage/type2-runtime/releases/download/[^/]+/runtime-{machine}"),
                    )
                    for index, (name, url) in enumerate(downloads):
                        earlier = {key: stand_ins[key] for key, _ in downloads[:index]}
                        result = subprocess.run(
                            ["bash", str(root / "scripts/build-appimage.sh")], cwd=root,
                            env={**environment, **earlier, "RMAIL_SKIP_BUILD": "1", "CURL_SERVES_JUNK": "1"},
                            capture_output=True, text=True,
                        )
                        self.assertNotEqual(result.returncode, 0, name)
                        self.assertIn("does not match its pinned SHA-256 checksum", result.stderr, name)
                        self.assertRegex(urls.read_text(), rf"^https://github\.com/{url}\n$")
                        urls.unlink()
                        self.assertFalse((tools / "tool-runs.txt").exists(), name)
                    self.assertNotIn("/continuous/", (root / "scripts/build-appimage.sh").read_text())
                    self.assertEqual([path.name for path in tools.glob("*.new")], [])

            # Both normal package commands must include the optional runtime
            # choice, even though their builds disable Cargo's default features.
            invocations = [
                json.loads(line)
                for line in (root / "cargo-args.jsonl").read_text().splitlines()
            ]
            self.assertEqual(len(invocations), 4)
            for args in invocations:
                enabled = {
                    feature
                    for index, arg in enumerate(args)
                    if arg == "--features"
                    for feature in args[index + 1].split(",")
                }
                self.assertTrue({"remote-content", "gpu-renderer"} <= enabled)

    def test_versions_and_tags(self):
        for version in ("0.1.0", "1.2.3-alpha.1", "1.2.3-beta.2", "1.2.3-rc.3"):
            with self.subTest(version=version):
                result = metadata(version, f"v{version}")
                self.assertEqual(result["prerelease"], str("-" in version).lower())
                self.assertEqual(result["native_version"], version.split("-")[0])
        for version, tag in (
            ("0.1.0", "v0.2.0"), ("0.1.0-beta.1", "v0.1.0"),
            ("0.1.0-beta.01", None), ("0.1.0-beta.0", None),
            ("01.2.3", None), ("1.2.3-nightly", None), ("1.2.3+build", None),
        ):
            with self.subTest(version=version, tag=tag), self.assertRaises(ValueError):
                metadata(version, tag)

    def test_release_tags_must_be_on_main(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory, "repository")
            root.mkdir()
            git(root, "init", "--quiet", "--initial-branch=main")
            git(root, "commit", "--quiet", "--allow-empty", "--message=base")
            base = git(root, "rev-parse", "HEAD")
            with self.assertRaisesRegex(ValueError, "Fetch main"):
                on_main(cwd=root)
            git(root, "update-ref", "refs/remotes/origin/main", base)
            on_main(cwd=root)
            # Main may move on after the tag.
            git(root, "commit", "--quiet", "--allow-empty", "--message=later")
            git(root, "update-ref", "refs/remotes/origin/main", "HEAD")
            on_main(base, cwd=root)

            git(root, "checkout", "--quiet", "-b", "side", base)
            git(root, "commit", "--quiet", "--allow-empty", "--message=side")
            with self.assertRaisesRegex(ValueError, "not on main"):
                on_main(cwd=root)
            # A tag named like main's remote-tracking branch wins over it for
            # git's short names, so the check must not use one.
            git(root, "tag", "origin/main")
            self.assertEqual(git(root, "rev-parse", "origin/main"), git(root, "rev-parse", "HEAD"))
            with self.assertRaisesRegex(ValueError, "not on main"):
                on_main(cwd=root)

            # A shallow checkout cannot tell, so it refuses rather than guess.
            shallow = Path(directory, "shallow")
            git(directory, "clone", "--quiet", "--depth=1", "--branch=main", root.as_uri(), str(shallow))
            with self.assertRaisesRegex(ValueError, "whole history"):
                on_main(cwd=shallow)

    def ios_fixture(self, directory):
        """The packaging script with stand-ins for the Xcode tools, which only exist on macOS."""
        root = Path(directory)
        (root / "scripts").mkdir()
        for name in ("package-ios.sh", "android-version-code.py"):
            shutil.copyfile(SCRIPTS / name, root / "scripts" / name)
        (root / "platform/ios").mkdir(parents=True)
        shutil.copyfile(SCRIPTS.parent / "platform/ios/ExportOptions.plist", root / "platform/ios/ExportOptions.plist")
        (root / "Cargo.toml").write_text('[package]\nname = "rmail"\nversion = "0.1.0-alpha.7"\n')
        tools = root / "bin"
        tools.mkdir()
        calls = root / "calls.log"
        (tools / "xcodegen").write_text(f'#!/bin/sh\necho "xcodegen $*" >> "{calls}"\n')
        # Records its arguments and, for an archive, builds the app the way Xcode would.
        (tools / "xcodebuild").write_text(f"""#!/usr/bin/env python3
import json, plistlib, sys
from pathlib import Path
arguments = sys.argv[1:]
with open({str(calls)!r}, "a") as log:
    log.write("xcodebuild " + " ".join(arguments) + "\\n")
if "-exportArchive" in arguments:
    options = plistlib.loads(Path(arguments[arguments.index("-exportOptionsPlist") + 1]).read_bytes())
    with open({str(calls)!r}, "a") as log:
        log.write("export-options " + json.dumps(options) + "\\n")
    # A local export leaves the signed IPA in the export path.
    if options.get("destination") == "export":
        export = Path(arguments[arguments.index("-exportPath") + 1])
        export.mkdir(parents=True, exist_ok=True)
        (export / "Rmail.ipa").write_bytes(b"ipa")
    sys.exit(0)
settings = dict(argument.split("=", 1) for argument in arguments if "=" in argument)
app = Path(arguments[arguments.index("-archivePath") + 1], "Products/Applications/Rmail.app")
(app / "Frameworks/PDFium.framework").mkdir(parents=True)
for name in ("Rmail", "Frameworks/PDFium.framework/PDFium"):
    (app / name).write_bytes(b"binary")
    (app / name).chmod(0o755)
(app / "Info.plist").write_bytes(plistlib.dumps({{
    "CFBundleIdentifier": "io.github.denisotree.rmail",
    "CFBundleShortVersionString": settings["MARKETING_VERSION"],
    "CFBundleVersion": settings["CURRENT_PROJECT_VERSION"],
}}, fmt=plistlib.FMT_BINARY))
""")
        # The real tool edits a plist in place: `plutil -replace|-insert key -string value file`.
        (tools / "plutil").write_text(
            "#!/usr/bin/env python3\n"
            "import plistlib, sys\n"
            "assert sys.argv[1] in ('-replace', '-insert') and sys.argv[3] == '-string', sys.argv\n"
            "path = sys.argv[5]\n"
            "with open(path, 'rb') as stream:\n"
            "    document = plistlib.load(stream)\n"
            "document[sys.argv[2]] = sys.argv[4]\n"
            "with open(path, 'wb') as stream:\n"
            "    plistlib.dump(document, stream)\n"
        )
        # altool finds the API key by its id under ./private_keys of its working directory.
        (tools / "xcrun").write_text(
            "#!/usr/bin/env python3\n"
            "import os, sys\n"
            "arguments = sys.argv[1:]\n"
            "key = arguments[arguments.index('--apiKey') + 1] if '--apiKey' in arguments else ''\n"
            "staged = os.path.isfile(os.path.join('private_keys', f'AuthKey_{key}.p8'))\n"
            f"with open({str(calls)!r}, 'a') as log:\n"
            "    log.write('xcrun ' + ' '.join(arguments) + f' staged={staged} cwd={os.getcwd()}\\n')\n"
        )
        # `codesign --display` fails for unsigned code.
        (tools / "codesign").write_text('#!/bin/sh\n[ "${FAKE_SIGNED:-}" = 1 ]\n')
        for tool in tools.iterdir():
            tool.chmod(0o755)
        environment = {**os.environ, "PATH": f"{tools}:{os.environ['PATH']}"}
        for name in ("RMAIL_APPLE_TEAM_ID", "RMAIL_ASC_KEY_PATH", "RMAIL_ASC_KEY_ID", "RMAIL_ASC_ISSUER", "FAKE_SIGNED"):
            environment.pop(name, None)
        return root, calls, environment

    def test_ios_packaging_stamps_the_release_version(self):
        # Without --testflight the script builds what pull requests check: an
        # unsigned archive, and nothing to publish.
        with tempfile.TemporaryDirectory() as directory:
            root, calls, environment = self.ios_fixture(directory)
            result = subprocess.run(
                ["bash", "scripts/package-ios.sh", "out"], cwd=root, env=environment,
                capture_output=True, text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            app = root / "out/Rmail.xcarchive/Products/Applications/Rmail.app"
            info = plistlib.loads((app / "Info.plist").read_bytes())
            # Prereleases share the numeric version; the build number orders them.
            self.assertEqual(info["CFBundleShortVersionString"], "0.1.0")
            self.assertEqual(info["CFBundleVersion"], str(android_version_code("0.1.0-alpha.7")))
            log = calls.read_text()
            self.assertIn(f"xcodegen generate --spec {root}/platform/ios/project.yml", log)
            self.assertIn("CODE_SIGNING_ALLOWED=NO", log)
            self.assertIn(f"-archivePath {root}/out/Rmail.xcarchive", log)
            self.assertNotIn("-exportArchive", log)
            self.assertNotIn("-allowProvisioningUpdates", log)
            self.assertEqual(list((root / "out").glob("*.ipa")), [])

            result = subprocess.run(
                ["bash", "scripts/package-ios.sh", "signed"], cwd=root,
                env={**environment, "FAKE_SIGNED": "1"}, capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("must be unsigned", result.stderr)

            result = subprocess.run(
                ["bash", "scripts/package-ios.sh", "out", "--unknown"], cwd=root, env=environment,
                capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("--unknown", result.stderr)

    def test_ios_testflight_upload(self):
        with tempfile.TemporaryDirectory() as directory:
            root, calls, environment = self.ios_fixture(directory)
            key = root / "AuthKey_TESTKEY123.p8"
            key.write_text("key")
            settings = {
                "RMAIL_APPLE_TEAM_ID": "TEAM123",
                "RMAIL_ASC_KEY_PATH": str(key),
                "RMAIL_ASC_KEY_ID": "TESTKEY123",
                "RMAIL_ASC_ISSUER": "00000000-0000-0000-0000-000000000000",
            }
            command = ["bash", "scripts/package-ios.sh", "out", "--testflight"]
            result = subprocess.run(command, cwd=root, env={**environment, **settings}, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            archive, export = [line for line in calls.read_text().splitlines() if line.startswith("xcodebuild")]
            uploads = [line for line in calls.read_text().splitlines() if line.startswith("xcrun ")]
            signing = [
                "-allowProvisioningUpdates", "CODE_SIGN_STYLE=Automatic", "DEVELOPMENT_TEAM=TEAM123",
                "-authenticationKeyPath " + str(key), "-authenticationKeyID TESTKEY123",
                "-authenticationKeyIssuerID 00000000-0000-0000-0000-000000000000",
            ]
            for argument in (*signing, "MARKETING_VERSION=0.1.0", "CURRENT_PROJECT_VERSION=1000007", "archive"):
                self.assertIn(argument, archive)
            self.assertNotIn("CODE_SIGNING_ALLOWED=NO", archive)
            # The export signs with the same key and leaves an IPA; xcodebuild's own
            # upload fails on Xcode 26 ("Account credentials have expired"), so
            # altool uploads the IPA with the API key instead.
            self.assertIn("-exportArchive", export)
            self.assertIn(f"-exportPath {root}/out/export", export)
            self.assertEqual(len(uploads), 1, uploads)
            upload = uploads[0]
            for argument in (
                f"altool --upload-app -f {root}/out/export/Rmail.ipa -t ios",
                "--apiKey TESTKEY123", "--apiIssuer 00000000-0000-0000-0000-000000000000", "staged=True",
            ):
                self.assertIn(argument, upload)
            # The staged copy of the key is gone once the upload is done.
            staging = Path(upload.split(" cwd=")[1])
            self.assertFalse(staging.exists())
            self.assertFalse(list(root.rglob("private_keys")))
            self.assertIn(f"-archivePath {root}/out/Rmail.xcarchive", export)
            self.assertRegex(export, r"-exportOptionsPlist \S*ExportOptions\.plist")
            for argument in ("-allowProvisioningUpdates", *signing[3:]):
                self.assertIn(argument, export)
            # The team comes from the environment, not from the committed file.
            options = json.loads(calls.read_text().split("export-options ")[1].splitlines()[0])
            self.assertEqual(options["method"], "app-store-connect")
            self.assertEqual(options["destination"], "export")
            self.assertEqual(options["signingStyle"], "automatic")
            self.assertEqual(options["teamID"], "TEAM123")
            self.assertNotIn("teamID", plistlib.loads((root / "platform/ios/ExportOptions.plist").read_bytes()))
            self.assertEqual(list((root / "out").glob("*.ipa")), [])

            # A missing setting stops the build before any Xcode tool runs, and names itself.
            for missing in settings:
                with self.subTest(missing=missing):
                    calls.unlink(missing_ok=True)
                    present = {name: value for name, value in settings.items() if name != missing}
                    result = subprocess.run(command, cwd=root, env={**environment, **present}, capture_output=True, text=True)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(missing, result.stderr)
                    self.assertFalse(calls.exists())
            result = subprocess.run(
                command, cwd=root, env={**environment, **settings, "RMAIL_ASC_KEY_PATH": str(root / "missing.p8")},
                capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("RMAIL_ASC_KEY_PATH", result.stderr)

            # A signed archive is expected here, so the unsigned check does not apply.
            result = subprocess.run(
                command, cwd=root, env={**environment, **settings, "FAKE_SIGNED": "1"}, capture_output=True, text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)

    def test_ios_export_options_and_plists(self):
        root = SCRIPTS.parent / "platform/ios"
        options = plistlib.loads((root / "ExportOptions.plist").read_bytes())
        self.assertEqual(
            options, {"method": "app-store-connect", "destination": "export", "signingStyle": "automatic"},
        )
        # Only standard TLS: App Store Connect asks no export-compliance question.
        info = plistlib.loads((root / "Info.plist").read_bytes())
        self.assertIs(info["ITSAppUsesNonExemptEncryption"], False)
        # App Store validation rejects an iPad-multitasking app (no
        # UIRequiresFullScreen) that does not list all four orientations.
        self.assertIs(info["UIRequiresFullScreen"], False)
        self.assertEqual(set(info["UISupportedInterfaceOrientations"]), {
            "UIInterfaceOrientationPortrait", "UIInterfaceOrientationPortraitUpsideDown",
            "UIInterfaceOrientationLandscapeLeft", "UIInterfaceOrientationLandscapeRight",
        })
        # App Store Connect accepts only uploads built with the current iOS SDK,
        # so the upload job runs on the newest macOS image, not a pinned older one.
        workflow = (SCRIPTS.parent / ".github/workflows/native-platforms.yml").read_text()
        ios_job = workflow[workflow.index("\n  ios:\n"):]
        self.assertRegex(ios_job, r"\n    runs-on: macos-26\n")
        project = (root / "project.yml").read_text()
        self.assertIn("ITSAppUsesNonExemptEncryption: false", project)
        # Defaults for builds started from Xcode; the script overrides both.
        self.assertRegex(project, r'(?m)^\s*MARKETING_VERSION: "0\.1\.0"$')
        self.assertRegex(project, r'(?m)^\s*CURRENT_PROJECT_VERSION: "1"$')
        self.assertIn("package-ios.sh overrides both", project)
        script = (SCRIPTS / "package-ios.sh").read_text()
        self.assertEqual(script.count('MARKETING_VERSION="$short_version"'), 2)
        self.assertEqual(script.count('CURRENT_PROJECT_VERSION="$build_version"'), 2)

    def test_ios_host_uses_no_deprecated_picker_or_window_api(self):
        source = (SCRIPTS.parent / "platform/ios/Documents.m").read_text()
        for deprecated in ("UIApplication.sharedApplication.keyWindow", "UIDocumentPickerModeExportToService",
                           "initWithURL:", "initWithDocumentTypes:"):
            self.assertNotIn(deprecated, source)
        self.assertIn("initForExportingURLs:", source)
        self.assertIn("initForOpeningContentTypes:", source)
        # The picker also opens from a scene that is visible but not active
        # (a system sheet over the app), using the scene's own key window.
        self.assertIn("UISceneActivationStateForegroundInactive", source)
        self.assertRegex(source, r"[sS]cene\.keyWindow")
        # UTType needs its framework, linked in the iOS block of build.rs.
        build = (SCRIPTS.parent / "build.rs").read_text()
        ios_block = build[build.index('== Ok("ios")'):]
        self.assertIn("framework=UniformTypeIdentifiers", ios_block[:ios_block.index("rerun-if-changed=platform/ios/Documents.m")])

    def macos_fixture(self, directory):
        """A copy of the packaging script and stand-ins for the macOS tools."""
        root = Path(directory)
        for name in (
            "scripts/package-macos.sh", "scripts/android-version-code.py", "platform/macos/Info.plist.in",
            "platform/macos/io.github.denisotree.rmail.login.plist", "platform/macos/rmail.entitlements",
            "LICENSE", "THIRD_PARTY_NOTICES.md",
            "resources/fonts/google-sans-flex/OFL.txt", "resources/fonts/google-sans-flex/README.md",
            "resources/fonts/noto-emoji/OFL.txt", "resources/fonts/noto-emoji/README.md",
        ):
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(SCRIPTS.parent / name, root / name)
        shutil.copytree(SCRIPTS.parent / "LICENSES", root / "LICENSES")
        (root / "Cargo.toml").write_text('[package]\nname = "rmail"\nversion = "0.1.0-beta.1"\n')
        binary = root / "rmail"
        binary.write_bytes(b"binary")
        binary.chmod(0o755)
        calls = root / "calls.jsonl"
        (root / "scripts/stage-pdfium.py").write_text(
            "import pathlib, sys\n"
            "destination = pathlib.Path(sys.argv[2])\n"
            "destination.mkdir(parents=True, exist_ok=True)\n"
            "(destination / 'libpdfium.dylib').write_bytes(b'library')\n"
        )
        (root / "scripts/test-pdf-preview.py").write_text(
            "import json, sys\n"
            f"with open({str(calls)!r}, 'a') as log:\n"
            "    log.write(json.dumps(['test-pdf-preview', *sys.argv[1:]]) + '\\n')\n"
        )
        tools = root / "bin"
        tools.mkdir()
        (tools / "plutil").write_text(
            "#!/usr/bin/env python3\n"
            "import plistlib, sys\n"
            "assert sys.argv[1] == '-lint'\n"
            "with open(sys.argv[2], 'rb') as stream:\n"
            "    plistlib.load(stream)\n"
        )
        (tools / "iconutil").write_text(
            "#!/usr/bin/env python3\n"
            "import pathlib, sys\n"
            "pathlib.Path(sys.argv[sys.argv.index('-o') + 1]).write_bytes(b'icons')\n"
        )
        (tools / "ditto").write_text(
            "#!/usr/bin/env python3\n"
            "import json, pathlib, shutil, sys\n"
            f"with open({str(calls)!r}, 'a') as stream:\n"
            "    stream.write(json.dumps(['ditto', *sys.argv[1:]]) + '\\n')\n"
            "if '-c' in sys.argv:\n"
            "    pathlib.Path(sys.argv[-1]).write_bytes(b'archive')\n"
            "else:\n"
            "    shutil.copytree(sys.argv[-2], sys.argv[-1], symlinks=True)\n"
        )
        (tools / "hdiutil").write_text(
            "#!/usr/bin/env python3\n"
            "import pathlib, sys\n"
            "if sys.argv[1] == 'create':\n"
            "    pathlib.Path(sys.argv[-1]).write_bytes(b'disk image')\n"
        )
        # Describes a signature as `codesign --display` does, with the
        # runtime flag when the last signing of that path asked for it.
        (tools / "codesign").write_text(
            "#!/usr/bin/env python3\n"
            "import json, os, sys\n"
            "arguments = sys.argv[1:]\n"
            f"log = {str(calls)!r}\n"
            "with open(log, 'a') as stream:\n"
            "    stream.write(json.dumps(['codesign', *arguments]) + '\\n')\n"
            "if '--display' in arguments:\n"
            "    with open(log) as stream:\n"
            "        signings = [c for c in map(json.loads, stream) if '--sign' in c and c[-1] == arguments[-1]]\n"
            "    runtime = 'runtime' in signings[-1] and not os.environ.get('FAKE_NO_RUNTIME')\n"
            "    flags = '0x10002(adhoc,runtime)' if runtime else '0x2(adhoc)'\n"
            "    print(f'CodeDirectory v=20500 size=99 flags={flags} hashes=1+7', file=sys.stderr)\n"
        )
        # `xcrun notarytool` waits and reports a status; `stapler` just logs.
        (tools / "xcrun").write_text(
            "#!/usr/bin/env python3\n"
            "import json, os, sys\n"
            f"with open({str(calls)!r}, 'a') as stream:\n"
            "    stream.write(json.dumps(['xcrun', *sys.argv[1:]]) + '\\n')\n"
            "if sys.argv[1] == 'notarytool' and sys.argv[2] == 'log':\n"
            "    print('{\"issues\": []}')\n"
            "elif sys.argv[1] == 'notarytool':\n"
            "    if os.environ.get('FAKE_NOTARY_FAIL'):\n"
            "        print('Error: network unreachable', file=sys.stderr)\n"
            "        sys.exit(1)\n"
            "    status = os.environ.get('FAKE_NOTARY_STATUS', 'Accepted')\n"
            "    # FAKE_NOTARY_REJECT_ONLY limits the rejection to one kind of archive.\n"
            "    only = os.environ.get('FAKE_NOTARY_REJECT_ONLY')\n"
            "    if only and not sys.argv[3].endswith(only):\n"
            "        status = 'Accepted'\n"
            "    print('  id: 11111111-2222-3333-4444-555555555555')\n"
            "    print('  status: ' + status)\n"
        )
        (tools / "spctl").write_text(
            "#!/usr/bin/env python3\n"
            "import json, sys\n"
            f"with open({str(calls)!r}, 'a') as stream:\n"
            "    stream.write(json.dumps(['spctl', *sys.argv[1:]]) + '\\n')\n"
        )
        for tool in tools.iterdir():
            tool.chmod(0o755)
        environment = {**os.environ, "PATH": f"{tools}:{os.environ['PATH']}"}
        for name in ("RMAIL_MACOS_SIGN_IDENTITY", "RMAIL_ASC_KEY_PATH", "RMAIL_ASC_KEY_ID", "RMAIL_ASC_ISSUER"):
            environment.pop(name, None)
        command = ["bash", "scripts/package-macos.sh", str(binary), str(root / "out"), "arm64"]
        return root, calls, command, environment

    def test_macos_app_signs_with_the_hardened_runtime(self):
        with tempfile.TemporaryDirectory() as directory:
            root, calls, command, environment = self.macos_fixture(directory)
            result = subprocess.run(command, cwd=root, env=environment, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            app = str(root / "out/rmail.app")
            entitlements = str(root / "platform/macos/rmail.entitlements")
            log = [json.loads(line) for line in calls.read_text().splitlines()]
            self.assertEqual(log, [
                ["codesign", "--force", "--sign", "-", f"{app}/Contents/Frameworks/libpdfium.dylib"],
                ["codesign", "--force", "--options", "runtime", "--entitlements", entitlements, "--sign", "-", app],
                ["codesign", "--display", "--verbose=2", app],
                # The PDF worker must still load PDFium under the hardened runtime.
                ["test-pdf-preview", f"{app}/Contents/MacOS/rmail"],
                ["ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", app, str(root / "out/rmail-macos-arm64.zip")],
                ["ditto", app, str(root / "out/dmg-staging/rmail.app")],
                ["codesign", "--verify", "--deep", "--strict", app],
            ])
            # The only exception lets the worker load the ad-hoc signed PDFium.
            # Dynamic linker variables, JIT and unsigned memory stay off.
            with open(entitlements, "rb") as stream:
                self.assertEqual(plistlib.load(stream), {"com.apple.security.cs.disable-library-validation": True})
            # The short version takes only numbers; the build number follows the
            # Android sequence, so every prerelease is newer than the last.
            with open(root / "out/rmail.app/Contents/Info.plist", "rb") as stream:
                info = plistlib.load(stream)
            self.assertEqual(info["CFBundleShortVersionString"], "0.1.0")
            self.assertEqual(info["CFBundleVersion"], str(android_version_code("0.1.0-beta.1")))
            self.assertNotEqual(android_version_code("0.1.0-beta.1"), android_version_code("0.1.0-beta.2"))

            calls.unlink()
            result = subprocess.run(
                command, cwd=root, env={**environment, "FAKE_NO_RUNTIME": "1"}, capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("not signed with the hardened runtime", result.stderr)
            self.assertNotIn("test-pdf-preview", calls.read_text())

    def test_macos_app_notarizes_with_developer_id(self):
        identity = "Developer ID Application: Example (TEAMID1234)"
        with tempfile.TemporaryDirectory() as directory:
            root, calls, command, environment = self.macos_fixture(directory)
            key = root / "AuthKey_TESTKEY123.p8"
            key.write_text("key")
            environment = {
                **environment,
                "RMAIL_MACOS_SIGN_IDENTITY": identity,
                "RMAIL_ASC_KEY_PATH": str(key),
                "RMAIL_ASC_KEY_ID": "TESTKEY123",
                "RMAIL_ASC_ISSUER": "00000000-0000-0000-0000-000000000000",
            }
            result = subprocess.run(command, cwd=root, env=environment, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            out = root / "out"
            app, zip_path, dmg = str(out / "rmail.app"), str(out / "rmail-macos-arm64.zip"), str(out / "rmail-macos-arm64.dmg")
            notary = ["--key", str(key), "--key-id", "TESTKEY123", "--issuer", "00000000-0000-0000-0000-000000000000"]
            zip_app = ["ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", app, zip_path]
            log = [json.loads(line) for line in calls.read_text().splitlines()]
            self.assertEqual(log, [
                ["codesign", "--force", "--timestamp", "--options", "runtime", "--sign", identity,
                 f"{app}/Contents/Frameworks/libpdfium.dylib"],
                # One Developer ID signs the app and PDFium, so library validation
                # stays on: no entitlements.
                ["codesign", "--force", "--timestamp", "--options", "runtime", "--sign", identity, app],
                ["codesign", "--display", "--verbose=2", app],
                ["test-pdf-preview", f"{app}/Contents/MacOS/rmail"],
                zip_app,
                ["xcrun", "notarytool", "submit", zip_path, *notary, "--wait"],
                ["xcrun", "stapler", "staple", app],
                # The download carries the stapled ticket.
                zip_app,
                ["ditto", app, str(out / "dmg-staging/rmail.app")],
                ["codesign", "--verify", "--deep", "--strict", app],
                ["codesign", "--timestamp", "--sign", identity, dmg],
                ["xcrun", "notarytool", "submit", dmg, *notary, "--wait"],
                ["xcrun", "stapler", "staple", dmg],
                ["xcrun", "stapler", "validate", dmg],
                ["xcrun", "stapler", "validate", app],
                ["spctl", "--assess", "--type", "open", "--context", "context:primary-signature", "-v", dmg],
                ["spctl", "--assess", "--type", "execute", "-v", app],
            ])
            # Every signature names the identity, never the ad-hoc "-", and carries a timestamp.
            signings = [call for call in log if call[0] == "codesign" and "--sign" in call]
            self.assertEqual(len(signings), 3)
            for call in signings:
                self.assertEqual(call[call.index("--sign") + 1], identity)
                self.assertIn("--timestamp", call)

            # A rejected submission stops the build before it publishes anything,
            # and the notary log says why.
            submit_log = ["xcrun", "notarytool", "log", "11111111-2222-3333-4444-555555555555", *notary]
            for kind, suffix, last_submission in (
                ("app", None, ["xcrun", "notarytool", "submit", zip_path, *notary, "--wait"]),
                ("dmg", ".dmg", ["xcrun", "notarytool", "submit", dmg, *notary, "--wait"]),
            ):
                with self.subTest(rejected=kind):
                    calls.unlink()
                    rejection = {**environment, "FAKE_NOTARY_STATUS": "Invalid"}
                    if suffix:
                        rejection["FAKE_NOTARY_REJECT_ONLY"] = suffix
                    result = subprocess.run(command, cwd=root, env=rejection, capture_output=True, text=True)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn("Notarization was not accepted", result.stderr)
                    rejected = [json.loads(line) for line in calls.read_text().splitlines()]
                    # Nothing happens after the log: no stapling, no DMG, no Gatekeeper check.
                    self.assertEqual(rejected[-2:], [last_submission, submit_log])
                    self.assertFalse(any(call[:3] == ["xcrun", "stapler", "validate"] or call[0] == "spctl" for call in rejected))
                    stapled = [call[-1] for call in rejected if call[:3] == ["xcrun", "stapler", "staple"]]
                    self.assertEqual(stapled, [app] if suffix else [])
                    if not suffix:
                        self.assertFalse(any(call[0] == "ditto" and "dmg-staging" in call[-1] for call in rejected))

            # notarytool failing on its own, with no submission to look up, also stops the build.
            calls.unlink()
            result = subprocess.run(
                command, cwd=root, env={**environment, "FAKE_NOTARY_FAIL": "1"}, capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("network unreachable", result.stderr)
            failed = [json.loads(line) for line in calls.read_text().splitlines()]
            self.assertEqual(failed[-1][:3], ["xcrun", "notarytool", "submit"])
            self.assertFalse(any(call[:2] == ["xcrun", "stapler"] for call in failed))

    def test_macos_notarization_needs_all_settings(self):
        identity = "Developer ID Application: Example (TEAMID1234)"
        with tempfile.TemporaryDirectory() as directory:
            root, calls, command, environment = self.macos_fixture(directory)
            key = root / "AuthKey_TESTKEY123.p8"
            key.write_text("key")
            notary = {
                "RMAIL_ASC_KEY_PATH": str(key),
                "RMAIL_ASC_KEY_ID": "TESTKEY123",
                "RMAIL_ASC_ISSUER": "00000000-0000-0000-0000-000000000000",
            }
            partial = [{name: notary[name]} for name in notary]
            partial += [{name: value for name, value in notary.items() if name != missing} for missing in notary]
            for settings in partial:
                with self.subTest(settings=sorted(settings)):
                    result = subprocess.run(
                        command, cwd=root, env={**environment, "RMAIL_MACOS_SIGN_IDENTITY": identity, **settings},
                        capture_output=True, text=True,
                    )
                    self.assertNotEqual(result.returncode, 0)
                    for name in notary.keys() - settings.keys():
                        self.assertIn(name, result.stderr)
                    self.assertFalse(calls.exists(), "Nothing is signed before the settings are checked.")
            # Empty values, as unset secrets expand to, count as unset.
            result = subprocess.run(
                command, cwd=root, env={**environment, "RMAIL_MACOS_SIGN_IDENTITY": identity, "RMAIL_ASC_KEY_ID": ""},
                capture_output=True, text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("Skipping notarization", result.stdout)
            self.assertNotIn("xcrun", calls.read_text())
            calls.unlink()
            # Notarizing an ad-hoc signature can only fail at Apple, so refuse it here.
            result = subprocess.run(command, cwd=root, env={**environment, **notary}, capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("RMAIL_MACOS_SIGN_IDENTITY", result.stderr)
            self.assertFalse(calls.exists())
            result = subprocess.run(
                command, cwd=root,
                env={**environment, "RMAIL_MACOS_SIGN_IDENTITY": identity, **notary, "RMAIL_ASC_KEY_PATH": str(root / "missing.p8")},
                capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("missing.p8", result.stderr)

    @staticmethod
    def job_steps(name, workflow="native-platforms.yml"):
        """Steps of job `name` in a workflow as {name, shell, run, if}.

        A small line parser, because PyYAML is not a dependency of these scripts.
        """
        lines = (SCRIPTS.parent / ".github/workflows" / workflow).read_text().splitlines()
        start = lines.index(f"  {name}:")
        end = next((i for i in range(start + 1, len(lines)) if re.match(r"  \S", lines[i])), len(lines))
        job = lines[start:end]
        steps, current = [], None
        for line in job[job.index("    steps:") + 1:]:
            if line.startswith("      - "):
                current = []
                steps.append(current)
                line = "        " + line[8:]
            if current is not None:
                current.append(line)
        parsed = []
        for step in steps:
            fields = {"name": None, "shell": None, "run": None, "if": None}
            for i, line in enumerate(step):
                match = re.match(r"        (name|shell|run|if): (.*)$", line)
                if not match:
                    continue
                key, value = match.groups()
                if key == "run" and value.strip() not in ("|", ">"):
                    value = value + "\n"
                elif key == "run":
                    body = []
                    for follow in step[i + 1:]:
                        if follow.strip() and not follow.startswith("          "):
                            break
                        body.append(follow)
                    value = textwrap.dedent("\n".join(body)).strip("\n") + "\n"
                fields[key] = value
            parsed.append(fields)
        return parsed

    @unittest.skipUnless(shutil.which("rustfmt"), "rustfmt is not installed")
    def test_quality_formats_the_modules_cargo_fmt_does_not_reach(self):
        # src/lib.rs is include!("main.rs"), and platform/android is a workspace
        # of its own, so `cargo fmt --all` formats neither. The quality job
        # checks those files with rustfmt itself; run its actual step.
        step = next(
            step for step in self.job_steps("quality", "quality.yml")
            if step["name"] == "Check formatting of modules cargo fmt does not reach"
        )
        shell = ["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", step["run"]]
        clean = "pub fn clean() -> u32 {\n    1\n}\n"
        messy = "pub fn messy( )->u32{1}\n"
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("src/a.rs", "src/nested/b.rs", "platform/android/src/c.rs"):
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text(clean)
            run = lambda cwd: subprocess.run(shell, cwd=cwd, capture_output=True, text=True)
            result = run(root)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            # Any one badly formatted file fails the step, a nested module and
            # the Android crate included, and the step names it.
            for name in ("src/a.rs", "src/nested/b.rs", "platform/android/src/c.rs"):
                with self.subTest(name=name):
                    (root / name).write_text(messy)
                    result = run(root)
                    self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
                    self.assertIn(name, result.stdout + result.stderr)
                    (root / name).write_text(clean)
        # And the committed tree passes it.
        result = run(SCRIPTS.parent)
        self.assertEqual(result.returncode, 0, result.stdout[-2000:] + result.stderr[-2000:])

    def test_apple_job_scripts_stop_on_a_failing_pipe(self):
        # Without `shell: bash`, GitHub runs `bash -e {0}`: no pipefail, so
        # `package-macos.sh | tee` would hide a failed notarization.
        pipe = re.compile(r"(?<!\|)\|(?!\|)")
        for job, minimum in (("macos", 4), ("ios", 3)):
            steps = [step for step in self.job_steps(job) if step["run"]]
            self.assertGreaterEqual(len(steps), minimum)
            for step in steps:
                if pipe.search(step["run"]):
                    with self.subTest(job=job, step=step["name"]):
                        self.assertTrue(
                            step["shell"] == "bash" or "pipefail" in step["run"],
                            "A pipe in this step can hide a failure.",
                        )

    def test_macos_packaging_step_fails_when_the_script_fails(self):
        # Run the real step text the way GitHub runs its shell.
        step = next(step for step in self.job_steps("macos") if step["name"] == "Create macOS app bundle")
        shell = ["bash", "--noprofile", "--norc", "-eo", "pipefail"] if step["shell"] == "bash" else ["bash", "-e"]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "scripts").mkdir()
            (root / "scripts/package-macos.sh").write_text("#!/usr/bin/env bash\necho notarization failed >&2\nexit 3\n")
            (root / "scripts/package-macos.sh").chmod(0o755)
            body = step["run"].replace("${{ matrix.architecture }}", "arm64")
            (root / "step.sh").write_text(body)
            result = subprocess.run([*shell, "step.sh"], cwd=root, capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0, result.stdout)
            self.assertIn("::error title=macOS packaging failed", result.stdout)
            self.assertIn("notarization failed", result.stdout)
            (root / "scripts/package-macos.sh").write_text("#!/usr/bin/env bash\necho fine\n")
            result = subprocess.run([*shell, "step.sh"], cwd=root, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)

    def test_macos_signing_uses_the_release_environment_and_restores_keychains(self):
        workflow = (SCRIPTS.parent / ".github/workflows/native-platforms.yml").read_text()
        job = workflow[workflow.index("\n  macos:"):workflow.index("\n  android:")]
        # Pull requests run without the environment, so they never see its secrets.
        # Only a v* tag ref may use it: the environment refuses branch refs, so a
        # manual run from a branch must go without it and build ad hoc.
        self.assertIn(
            "    environment: ${{ github.event_name != 'pull_request' && startsWith(github.ref, 'refs/tags/v')"
            " && 'apple-release' || '' }}\n", job,
        )
        steps = {step["name"]: step["run"] for step in self.job_steps("macos") if step["run"]}
        importing = steps["Import Developer ID certificate and notarization key"]
        # The certificate is readable by its owner only, like the notary key.
        self.assertRegex(importing, r'\(umask 077; printf .* > "\$certificate"\)')
        self.assertRegex(importing, r'\(umask 077; printf .* > "\$key_path"\)')
        # An empty array breaks "${originals[@]}" under `set -u` on bash 3.2.
        for body in (importing, steps["Remove signing material"]):
            self.assertNotIn('"${originals[@]}"', body.replace('${originals[@]+"${originals[@]}"}', ""))
        saved = 'original-keychains.txt'
        self.assertIn(saved, steps["Import Developer ID certificate and notarization key"])
        cleanup = steps["Remove signing material"]
        self.assertIn(saved, cleanup)
        self.assertLess(cleanup.index("list-keychains"), cleanup.index("delete-keychain"))
        self.assertNotIn("$(security list-keychains", steps["Import Developer ID certificate and notarization key"])

    def test_ios_job_uploads_to_testflight_from_the_release_environment(self):
        workflow = (SCRIPTS.parent / ".github/workflows/native-platforms.yml").read_text()
        job = workflow[workflow.index("\n  ios:"):workflow.index("\n  release:")]
        # The same environment as macOS, and only for v* tags, never for pull requests.
        self.assertIn(
            "    environment: ${{ github.event_name != 'pull_request' && startsWith(github.ref, 'refs/tags/v')"
            " && 'apple-release' || '' }}\n", job,
        )
        steps = {step["name"]: step for step in self.job_steps("ios") if step["run"]}
        importing = steps["Import the App Store Connect key"]["run"]
        # The key is readable by its owner only, and removed even when the build fails.
        self.assertRegex(importing, r'\(umask 077; printf .* > "\$key_path"\)')
        for name in ("RMAIL_APPLE_TEAM_ID", "RMAIL_ASC_KEY_PATH", "RMAIL_ASC_KEY_ID", "RMAIL_ASC_ISSUER"):
            self.assertIn(name, importing)
        self.assertIn('echo "::error', importing)
        self.assertIn("always()", job[job.index("Remove the App Store Connect key"):])
        self.assertIn("AuthKey_*.p8", steps["Remove the App Store Connect key"]["run"])
        # A tag uploads to TestFlight; everything else builds the unsigned archive.
        self.assertIn("package-ios.sh target/ios --testflight", steps["Build and upload to TestFlight"]["run"])
        self.assertNotIn("--testflight", steps["Build the unsigned archive"]["run"])
        # Pull requests build the unsigned archive; only a v* tag signs.
        header = job[:job.index("    steps:")]
        self.assertIn("github.event_name == 'pull_request'", header[header.index("    if:"):header.index("    name:")])
        tag = "github.event_name != 'pull_request' && startsWith(github.ref, 'refs/tags/v')"
        # An upload also needs a quality gate that ran and passed: a skipped one never uploads.
        upload = f"{tag} && needs.quality.result == 'success'"
        self.assertEqual(steps["Import the App Store Connect key"]["if"], upload)
        self.assertEqual(steps["Build and upload to TestFlight"]["if"], upload)
        # Everything else, including a tag whose gate was skipped, builds unsigned.
        self.assertEqual(
            steps["Build the unsigned archive"]["if"],
            "github.event_name == 'pull_request' || !startsWith(github.ref, 'refs/tags/v')"
            " || needs.quality.result != 'success'",
        )
        # A tag does not upload when the quality gate fails; the job still runs
        # for pull requests, where the gate is skipped.
        self.assertRegex(header, r"needs: \[metadata, quality\]")
        condition = " ".join(header[header.index("    if:"):header.index("    name:")].split())
        self.assertEqual(
            condition,
            "if: >- !cancelled() && needs.metadata.result == 'success' &&"
            " (needs.quality.result == 'success' || needs.quality.result == 'skipped') &&"
            " (github.event_name == 'push' || github.event_name == 'pull_request' || inputs.include_ios)",
        )
        # A tag run that skipped the gate builds unsigned and says so; PRs and branch runs stay silent.
        warning = steps["Warn that the TestFlight upload was skipped"]
        self.assertEqual(warning["if"], f"{tag} && needs.quality.result != 'success'")
        self.assertIn("::warning title=iOS TestFlight::TestFlight upload skipped: the quality gate did not run", warning["run"])
        # Host changes (platform/ios) start the workflow on pull requests.
        paths = workflow[workflow.index("  pull_request:"):workflow.index("  push:")]
        self.assertIn('      - "platform/**"\n', paths)
        # No IPA is published any more.
        self.assertNotIn(".ipa", job)
        self.assertNotIn("upload-artifact", job)

    def test_no_notary_variable_names_remain(self):
        # One App Store Connect key has one set of names: RMAIL_ASC_*.
        old = "RMAIL_" + "NOTARY_"
        root = SCRIPTS.parent
        files = [*(root / "scripts").rglob("*"), *(root / ".github/workflows").rglob("*"), *(root / "docs").rglob("*")]
        found = [
            str(path.relative_to(root)) for path in files
            if path.is_file() and path.suffix in (".py", ".sh", ".yml", ".md")
            and old in path.read_text(errors="replace")
        ]
        self.assertEqual(found, [])

    def test_install_guide_describes_ios_through_testflight(self):
        text = " ".join((SCRIPTS.parent / "docs/install.md").read_text().split())
        ios = text[text.index("## iOS"):text.index("## Building from source")]
        self.assertIn("TestFlight", ios)
        self.assertIn("ask the owner for an invite", ios.lower())
        self.assertIn("https://github.com/denisotree/rmail/issues", ios)
        self.assertNotRegex(ios, r"(?i)altstore|sidestore|sideloadly|\.ipa")
        # Nothing that ships mentions the old route.
        root = SCRIPTS.parent
        for path in ("docs/install.md", "platform/ios/README.md", "scripts/package-ios.sh", "scripts/prepare-release.py",
                     "scripts/publish-release.sh", ".github/workflows/native-platforms.yml"):
            self.assertNotRegex((root / path).read_text(), r"(?i)altstore|sidestore", path)
        self.assertFalse((root / "scripts/ios-release.py").exists())

    def test_install_guide_describes_notarized_macos_releases(self):
        text = " ".join((SCRIPTS.parent / "docs/install.md").read_text().split())
        self.assertNotIn("macOS previews are ad-hoc", text)
        self.assertIn("Developer ID certificate and notarized by Apple", text)
        # One environment holds the Apple secrets for the macOS and iOS jobs.
        for job in ("macos", "ios"):
            self.assertIn("&& 'apple-release' ||", self.job_block(job), job)
        self.assertNotIn("macos-release", (SCRIPTS.parent / ".github/workflows/native-platforms.yml").read_text())

    def test_privacy_policy_lists_every_google_scope(self):
        # Google's verification compares the policy with the scopes requested.
        root = SCRIPTS.parent
        providers = (root / "crates/rmail-core/src/oauth/providers.rs").read_text()
        scopes = set(re.findall(r'"(https://(?:www\.googleapis\.com/auth/[\w.]+|mail\.google\.com/))"', providers))
        self.assertGreaterEqual(len(scopes), 4)
        policy = (root / "site/privacy.html").read_text()
        listed = set(re.findall(r"<code>(https://[^<]+)</code>", policy))
        self.assertEqual(listed, scopes)
        self.assertIn("https://rmail.denxvd.com/privacy.html", (root / "PRIVACY.md").read_text())
        self.assertIn('href="privacy.html"', (root / "site/index.html").read_text())

    def test_only_missing_macs_let_a_release_be_finished_by_hand(self):
        checker = load_script("check-release-run")
        run = {
            "event": "push", "head_branch": "v1.0.0", "head_sha": "abc", "status": "completed",
            "path": ".github/workflows/native-platforms.yml",
        }
        jobs = [{"name": name, "conclusion": "success", "steps": [{}]} for name in sorted(checker.REQUIRED)]
        jobs += [{"name": name, "conclusion": "cancelled", "steps": []} for name in sorted(checker.MAC_JOBS)]
        jobs += [{"name": name, "conclusion": "skipped", "steps": []} for name in sorted(checker.AFTER_THEM)]
        self.assertEqual(checker.problems(run, jobs, "v1.0.0", "abc"), [])
        # A Mac job that ran and failed is a real failure.
        failed = [{**job, "conclusion": "failure", "steps": [{}]} if job["name"] == "macOS application (Intel)" else job for job in jobs]
        self.assertEqual(checker.problems(run, failed, "v1.0.0", "abc"), ["macOS application (Intel): failure"])
        # So is any other job, whether it failed or never started.
        for conclusion, steps in (("failure", [{}]), ("cancelled", []), ("skipped", []), (None, [])):
            other = [*jobs, {"name": "Android APK", "conclusion": conclusion, "steps": steps}]
            self.assertEqual(checker.problems(run, other, "v1.0.0", "abc"), [f"Android APK: {conclusion}"])
        self.assertEqual(len(checker.problems(run, [], "v1.0.0", "abc")), len(checker.REQUIRED))
        self.assertTrue(checker.problems({**run, "status": "in_progress"}, jobs, "v1.0.0", "abc"))
        self.assertTrue(checker.problems(run, jobs, "v1.0.0", "other"))
        self.assertTrue(checker.problems(run, jobs, "v1.0.1", "abc"))
        published = [{**job, "conclusion": "success"} if job["name"] == "Publish GitHub Release" else job for job in jobs]
        self.assertTrue(checker.problems(run, published, "v1.0.0", "abc"))
        # The names are the workflows' own, so a renamed job can't slip by.
        workflows = SCRIPTS.parent / ".github/workflows"
        text = (workflows / "native-platforms.yml").read_text() + (workflows / "quality.yml").read_text()
        for name in checker.MAC_JOBS | checker.AFTER_THEM | checker.REQUIRED:
            job, _, matrix = name.removeprefix("Release quality gate / ").partition(" (")
            if job.startswith("Lint "):
                self.assertIn(f"- name: {job.removeprefix('Lint ')}\n", text)
            else:
                self.assertIn(f"name: {job}", text)
            if matrix and matrix != "TestFlight)":
                self.assertIn(f"- name: {matrix.removesuffix(')')}\n", text)

    def test_the_mac_builds_a_release_as_github_does(self):
        script = (SCRIPTS / "release-macos.sh").read_text()
        job = self.job_block("macos")
        for shared in ('RMAIL_UPDATE_CHECKS', "--no-default-features", "remote-content,gpu-renderer", "--bin rmail", "scripts/package-macos.sh"):
            self.assertIn(shared, script)
            self.assertIn(shared, job)
        target = re.search(r'MACOSX_DEPLOYMENT_TARGET: "([\d.]+)"', job)[1]
        self.assertIn(f"MACOSX_DEPLOYMENT_TARGET={target} ", script)

    def test_pull_request_runs_receive_no_secrets(self):
        # In a workflow that pull requests trigger, every secret reaches a job
        # only through the pull_request gate. Every job is checked, reachable
        # on pull_request or not, so a later change to an `if:` exposes none.
        gated = re.compile(r"\$\{\{ github\.event_name != 'pull_request' && secrets\.\w+ \|\| '' \}\}")
        found = []
        for path in sorted((SCRIPTS.parent / ".github/workflows").glob("*.yml")):
            text = path.read_text()
            if "pull_request" not in text[text.index("\non:"):text.index("\njobs:")]:
                continue
            for number, line in enumerate(text.splitlines(), 1):
                if re.search(r"(?<![\w.])secrets\.\w+|secrets:\s*inherit", gated.sub("", line)):
                    found.append(f"{path.name}:{number}: {line.strip()}")
        self.assertEqual(found, [])

    def test_linux_tarball_layout(self):
        # Run the real packager with a stand-in executable and stand-in helpers.
        # test_linux_package_metadata does the same for the other packagers.
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in (
                "scripts/build-linux-tarball.sh", "scripts/stage-linux-metadata.py",
                "LICENSE", "THIRD_PARTY_NOTICES.md",
                "resources/io.github.denisotree.rmail.desktop", "resources/io.github.denisotree.rmail.metainfo.xml",
                "resources/app-icon/rmail-masked-512.png", "resources/app-icon/rmail-masked.svg",
                "resources/fonts/google-sans-flex/OFL.txt", "resources/fonts/google-sans-flex/README.md",
            ):
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(SCRIPTS.parent / name, root / name)
            shutil.copytree(SCRIPTS.parent / "LICENSES", root / "LICENSES")
            (root / "Cargo.toml").write_text('[package]\nversion = "0.1.0-alpha.1"\n')
            (root / "target/release").mkdir(parents=True)
            binary = root / "target/release/rmail"
            binary.write_text("#!/bin/sh\nexit 0\n")
            binary.chmod(0o755)
            (root / "scripts/stage-pdfium.py").write_text(
                "import pathlib, sys\n"
                "with open('pdfium-targets.txt', 'a') as output:\n"
                "    output.write(sys.argv[1] + '\\n')\n"
                "destination = pathlib.Path(sys.argv[2])\n"
                "(destination / 'pdfium-licenses').mkdir(parents=True)\n"
                "(destination / 'libpdfium.so').write_text('pdfium')\n"
                "(destination / 'pdfium-licenses/LICENSE').write_text('BSD')\n"
            )
            (root / "scripts/test-pdf-preview.py").write_text("import pathlib, sys\nassert pathlib.Path(sys.argv[1]).is_file()\n")
            (root / "scripts/linux-elf.py").write_text(
                "import pathlib, sys\n"
                "if sys.argv[1] == 'arch':\n"
                "    print(pathlib.Path('fixture-architecture').read_text())\n"
            )
            environment = {**os.environ, "RMAIL_SKIP_BUILD": "1", "SOURCE_DATE_EPOCH": "1700000000"}
            first = None
            for machine, short, pdfium in (("x86_64", "x64", "linux-x64"), ("aarch64", "arm64", "linux-arm64")):
                with self.subTest(machine=machine):
                    (root / "fixture-architecture").write_text(f"{machine} {short if short == 'arm64' else 'amd64'} {pdfium}")
                    (root / "pdfium-targets.txt").unlink(missing_ok=True)
                    result = subprocess.run(
                        ["bash", str(root / "scripts/build-linux-tarball.sh")], cwd=root,
                        env=environment, capture_output=True, text=True,
                    )
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    self.assertEqual((root / "pdfium-targets.txt").read_text(), pdfium + "\n")
                    archive = root / f"target/tarball/rmail-0.1.0-alpha.1-linux-{short}.tar.gz"
                    self.assertEqual([p.name for p in archive.parent.glob("*.tar.gz")], [archive.name])
                    with tarfile.open(archive) as tar:
                        files = {m.name: m for m in tar.getmembers() if m.isfile()}
                        names = {m.name for m in tar.getmembers()}
                        desktop = tar.extractfile("rmail/share/applications/io.github.denisotree.rmail.desktop").read().decode()
                    expected = {
                        "rmail/bin/rmail",
                        "rmail/lib/rmail/libpdfium.so",
                        "rmail/lib/rmail/pdfium-licenses/LICENSE",
                        "rmail/share/applications/io.github.denisotree.rmail.desktop",
                        "rmail/share/metainfo/io.github.denisotree.rmail.metainfo.xml",
                        "rmail/share/icons/hicolor/512x512/apps/io.github.denisotree.rmail.png",
                        "rmail/share/icons/hicolor/scalable/apps/io.github.denisotree.rmail.svg",
                        "rmail/share/licenses/rmail/LICENSE",
                        "rmail/share/licenses/rmail/THIRD_PARTY_NOTICES.md",
                        # The bundled font's license, as the deb, RPM and Flatpak carry it.
                        "rmail/share/licenses/rmail/google-sans-flex/OFL.txt",
                        "rmail/share/licenses/rmail/google-sans-flex/README.md",
                        *(f"rmail/share/licenses/rmail/LICENSES/{p.relative_to(SCRIPTS.parent / 'LICENSES')}"
                          for p in (SCRIPTS.parent / "LICENSES").rglob("*") if p.is_file()),
                    }
                    self.assertEqual(set(files), expected)
                    # Everything sits under one rmail/ root, never ./ or an absolute path.
                    self.assertTrue(all(n == "rmail" or n.startswith("rmail/") for n in names), names)
                    self.assertEqual(files["rmail/bin/rmail"].mode & 0o777, 0o755)
                    self.assertEqual(files["rmail/lib/rmail/libpdfium.so"].mode & 0o777, 0o755)
                    self.assertEqual(files["rmail/share/licenses/rmail/LICENSE"].mode & 0o777, 0o644)
                    for member in files.values():
                        self.assertEqual((member.uid, member.gid, member.uname, member.gname), (0, 0, "", ""))
                        self.assertEqual(member.mtime, 1700000000)
                    # A desktop entry that runs from PATH, without the AppImage keys.
                    self.assertIn("\nExec=rmail %U\n", desktop)
                    self.assertIn("\nIcon=io.github.denisotree.rmail\n", desktop)
                    self.assertNotIn("X-AppImage", desktop)
                    # The same inputs give the same bytes.
                    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
                    shutil.rmtree(root / "target/tarball")
                    subprocess.run(["bash", str(root / "scripts/build-linux-tarball.sh")], cwd=root,
                                   env=environment, check=True, capture_output=True)
                    self.assertEqual(hashlib.sha256(archive.read_bytes()).hexdigest(), digest)
            # A CI build must take its timestamp from the source commit: without
            # SOURCE_DATE_EPOCH it fails before building, where a local one falls back to now.
            without_epoch = {k: v for k, v in environment.items() if k != "SOURCE_DATE_EPOCH"}
            for ci, actions in (("true", ""), ("", "true"), ("", ""), ("false", ""), ("0", "")):
                with self.subTest(ci=ci, actions=actions):
                    result = subprocess.run(
                        ["bash", str(root / "scripts/build-linux-tarball.sh")], cwd=root,
                        env={**without_epoch, "CI": ci, "GITHUB_ACTIONS": actions}, capture_output=True, text=True,
                    )
                    if ci == "true" or actions:
                        self.assertNotEqual(result.returncode, 0)
                        self.assertIn("SOURCE_DATE_EPOCH must be set in CI", result.stderr)
                    else:
                        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            # Without an executable the packager says so instead of building.
            binary.unlink()
            result = subprocess.run(["bash", str(root / "scripts/build-linux-tarball.sh")], cwd=root,
                                    env=environment, capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("RMAIL_SKIP_BUILD=1 requires an existing release executable", result.stderr)

    @staticmethod
    def job_block(name, workflow="native-platforms.yml"):
        """The text of job `name` in a workflow, from its key to the next job's."""
        lines = (SCRIPTS.parent / ".github/workflows" / workflow).read_text().splitlines()
        start = lines.index(f"  {name}:")
        end = next((i for i in range(start + 1, len(lines)) if re.match(r"  [\w-]+:", lines[i])), len(lines))
        return "\n".join(lines[start:end]) + "\n"

    @staticmethod
    def job_names(workflow="native-platforms.yml"):
        text = (SCRIPTS.parent / ".github/workflows" / workflow).read_text()
        return re.findall(r"(?m)^  ([\w-]+):\n(?:    (?:needs|if|name|uses|runs-on):)", text)

    def test_rpm_repository_and_flathub_submission_are_gone(self):
        root = SCRIPTS.parent
        jobs = self.job_names()
        for job in ("rpm-repo", "rpm-release", "rpm-pages", "flathub"):
            self.assertNotIn(job, jobs)
        self.assertFalse((root / "scripts/build-rpm-repo.sh").exists())
        # Nothing that ships names the repository, its signing key, its Pages
        # site, or the Flathub submission. The Flatpak bundle itself still
        # ships, and builds against runtimes that Flathub serves.
        gone = re.compile(
            r"RPM_SIGNING|rpm[- ]repo|rpm-pages|rpm-release|rmail\.repo|build-rpm-repo|denisotree\.github\.io|"
            r"(?i:flathub (?:package|submission|updates|review))|(?i:not (?:yet )?a flathub)"
        )
        found = []
        for base in ("docs", "scripts", ".github", "resources", "packaging", "platform"):
            for path in (root / base).rglob("*"):
                if (
                    path.is_file() and path.suffix in (".md", ".py", ".sh", ".yml", ".in", ".spec")
                    and path.name != "test-release.py"
                    and "/node_modules/" not in path.as_posix() and "/target/" not in path.as_posix()
                    and gone.search(path.read_text(errors="replace"))
                ):
                    found.append(str(path.relative_to(root)))
        for path in root.glob("README*.md"):
            if gone.search(path.read_text()):
                found.append(path.name)
        self.assertEqual(found, [])
        # Every remaining mention of Flathub in the workflows is the runtime remote.
        for workflow in ("native-platforms.yml", "quality.yml"):
            for line in (root / ".github/workflows" / workflow).read_text().splitlines():
                if re.search("(?i)flathub", line) and not line.strip().startswith("#"):
                    self.assertRegex(line, r"flatpak (remote-add|install)|^\s+(org\.freedesktop|flathub)|-y flathub", line)

    def test_sources_do_not_mention_flathub(self):
        root = SCRIPTS.parent
        found = [
            str(path.relative_to(root)) for path in (root / "src").rglob("*.rs")
            if "flathub" in path.read_text(errors="replace").lower()
        ]
        self.assertEqual(found, [])

    def test_rpm_test_installs_the_unsigned_rpm_artifact(self):
        root = SCRIPTS.parent
        job = self.job_block("rpm-test")
        # It waits for the RPM build alone and installs what that built.
        self.assertRegex(job, r"(?m)^    needs: rpm$")
        self.assertIn("name: rmail-rpm-${{ matrix.arch }}", job)
        self.assertNotIn("rpm-repository", job)
        self.assertNotRegex(job, r"!cancelled\(\)")
        self.assertIn("bash /work/scripts/test-rpm.sh /work/target/rpm-package/rmail.rpm /results", job)
        script = (root / "scripts/test-rpm.sh").read_text()
        self.assertNotRegex(script, r"gpgcheck|gpgkey|\.repo\b|RSAHEADER|pgpsig")
        self.assertIn('rpm -qip "$package"', script)
        # The RPM job's artifacts are the unsigned package, and nothing replaces them.
        rpm = self.job_block("rpm")
        self.assertIn("name: rmail-rpm-${{ matrix.arch }}", rpm)
        self.assertNotIn("overwrite", (root / ".github/workflows/native-platforms.yml").read_text())

    def test_release_waits_for_the_remaining_jobs_and_no_ios_package(self):
        job = self.job_block("release")
        needs = re.search(r"(?m)^    needs: \[(.*)\]$", job).group(1).split(", ")
        self.assertEqual(needs, ["metadata", "quality", "linux", "rpm", "rpm-test", "flatpak", "macos", "android"])
        condition = job[job.index("    if: >-"):job.index("    needs:")]
        for name in needs:
            self.assertIn(f"needs.{name}.result == 'success'", condition)
        self.assertEqual(sorted(set(re.findall(r"needs\.([\w-]+)\.result", condition))), sorted(needs))

    def test_linux_job_ships_the_tarball(self):
        job = self.job_block("linux")
        # The tarball's timestamps come from the source commit, like the other packages'.
        self.assertRegex(
            job[:job.index("    steps:")],
            r"(?m)^      SOURCE_DATE_EPOCH: \$\{\{ needs\.metadata\.outputs\.source_date_epoch \}\}$",
        )
        self.assertIn("source_date_epoch: ${{ steps.source.outputs.source_date_epoch }}", self.job_block("metadata"))
        steps = self.job_steps("linux")
        names = [step["name"] for step in steps]
        build = next(step for step in steps if step["run"] and "build-linux-tarball.sh" in step["run"])
        self.assertLess(names.index("Build release executable"), names.index(build["name"]))
        self.assertIn('RMAIL_SKIP_BUILD: "1"', job[job.index(f"name: {build['name']}"):])
        artifact = job[job.index("name: rmail-linux-${{ matrix.arch }}"):]
        self.assertIn("target/tarball/*.tar.gz", artifact)

    def test_android_signing_follows_the_release_environment_pattern(self):
        root = SCRIPTS.parent
        for workflow, job in (("native-platforms.yml", "android"), ("android-production.yml", "build")):
            with self.subTest(workflow=workflow):
                block = self.job_block(job, workflow)
                # The protected environment holds the key; pull requests never reach it.
                self.assertIn("    environment: android-release\n", block)
                if workflow == "native-platforms.yml":
                    self.assertNotIn("pull_request", block[block.index("    if:"):block.index("    name:")])
                steps = self.job_steps(job, workflow)
                text = (root / ".github/workflows" / workflow).read_text()
                for step in steps:
                    # Secrets reach scripts through env only, never through a script body.
                    self.assertNotIn("secrets.", step["run"] or "", step["name"])
                restore = block[block.index("      - name: Restore shared app signing key"):]
                restore = restore[:restore.index("      - uses:")]
                for key in ("RMAIL_ANDROID_KEYSTORE_BASE64", "RMAIL_ANDROID_KEYSTORE_PASSWORD",
                            "RMAIL_ANDROID_KEY_ALIAS", "RMAIL_ANDROID_KEY_PASSWORD"):
                    # The workflow that pull requests trigger withholds every secret from them.
                    value = (f"secrets.{key}" if workflow == "android-production.yml"
                             else f"github.event_name != 'pull_request' && secrets.{key} || ''")
                    self.assertIn(f"{key}: ${{{{ {value} }}}}\n", restore)
                self.assertIn("run: bash scripts/restore-android-keystore.sh\n", restore)
                # The restored key is deleted even when the build fails, before any emulator test.
                cleanup = next(step for step in steps if step["name"] == "Remove restored signing key")
                self.assertEqual(cleanup["if"], "always()")
                self.assertLess(
                    [step["name"] for step in steps].index("Remove restored signing key"),
                    [step["name"] for step in steps].index("Exercise packaged JNI callbacks"),
                )
                self.assertNotRegex(text, r"(?m)^\s+run:.*\bset -x\b|echo .*secrets\.")
        restore_script = (root / "scripts/restore-android-keystore.sh").read_text()
        self.assertIn("umask 077", restore_script)
        self.assertIn("$RUNNER_TEMP", restore_script)
        self.assertIn("trap 'rm -f \"$keystore\"' EXIT", restore_script)
        self.assertIn("denisotree/rmail", (root / "scripts/configure-android-signing.py").read_text())

    def test_linux_packages_are_named_rmail_client(self):
        # Debian, Ubuntu and openSUSE already ship a package called rmail
        # (sendmail's UUCP handler, at version 8.x), so the deb and rpm are
        # rmail-client. The command stays rmail.
        root = SCRIPTS.parent
        for name in ("resources/debian/control.in", "resources/debian/source-control.in"):
            control = (root / name).read_text()
            self.assertRegex(control, r"(?m)^Package: rmail-client$")
            # Debian's rmail installs /usr/sbin/rmail, which Ubuntu's PATH
            # finds before /usr/bin/rmail, so it would shadow the client for
            # `Exec=rmail`. No shared file, but the packages can't coexist.
            self.assertRegex(control, r"(?m)^Conflicts: rmail$")
        spec = (root / "resources/rpm/rmail.spec.in").read_text()
        self.assertRegex(spec, r"(?m)^Name: +rmail-client$")
        self.assertIn("%{_bindir}/rmail\n", spec)
        # Fedora's sendmail and openSUSE's rmail both install /usr/bin/rmail.
        self.assertRegex(spec, r"(?m)^Conflicts: +%\{_bindir\}/rmail$")
        deb = (root / "scripts/build-deb.sh").read_text()
        self.assertNotRegex(deb, r"doc/rmail/|debian/rmail\b(?!-client)")
        self.assertIn('output_path="$build_dir/rmail-client_${version}_${deb_architecture}.deb"', deb)
        rpm_test = (root / "scripts/test-rpm.sh").read_text()
        self.assertNotRegex(rpm_test, r"rpm -q rmail\b(?!-client)|rpm -V rmail\b(?!-client)|remove_packages rmail\b(?!-client)")
        self.assertIn("rpm -V rmail-client", rpm_test)

    def test_install_guide_matches_the_release_downloads(self):
        root = SCRIPTS.parent
        text = " ".join((root / "docs/install.md").read_text().split())
        linux = text[text.index("## Linux"):text.index("## Verifying a download")]
        # Every Linux download the release ships, by its real name.
        for download in (
            "rmail-<version>-linux-x64.AppImage", "rmail-client_<version>_amd64.deb", "rmail-client-<version>-linux-x64.rpm",
            "rmail-<version>-linux-x64.flatpak", "rmail-<version>-linux-x64.tar.gz",
        ):
            self.assertIn(download, linux)
        self.assertIn("rmail-bin", text)
        # The RPM is unsigned: zypper needs --no-gpg-checks, dnf does not, and the
        # checksums come first.
        self.assertIn("sudo zypper --no-gpg-checks install ./rmail-client-<version>-linux-x64.rpm", linux)
        self.assertNotIn("sudo zypper install ./", linux)
        self.assertIn("`SHA256SUMS` and the attestations vouch for the file", linux)
        self.assertIn("Check the download against `SHA256SUMS` first", linux)
        self.assertIn("`dnf` does not check the signature of a local file by default", linux)
        self.assertNotRegex(text, r"(?i)flathub|rpm repository|rmail\.repo|dnf install rmail\b|zypper addrepo")
        self.assertNotRegex(text, r"(?i)alpha 6|alpha 7|beta 1")

    def test_staging_and_checksums(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "assets"
            source.mkdir()
            # Workflow artifacts unpack into folders named after the artifact.
            names = (
                "rmail-linux-x64/appimage/rmail.AppImage",
                "rmail-linux-x64/deb/rmail-client_0.1.0~beta.1_amd64.deb",
                "rmail-linux-arm64/appimage/rmail.AppImage",
                "rmail-linux-arm64/deb/rmail-client_0.1.0~beta.1_arm64.deb",
                "rmail-linux-x64/tarball/rmail-0.1.0-beta.1-linux-x64.tar.gz",
                "rmail-linux-arm64/tarball/rmail-0.1.0-beta.1-linux-arm64.tar.gz",
                "rmail-rpm-x64/rmail.rpm",
                "rmail-rpm-arm64/rmail.rpm",
                "rmail-flatpak-x64/rmail.flatpak",
                "rmail-flatpak-arm64/rmail.flatpak",
                "rmail-macos-arm64/rmail-macos-arm64.zip",
                "rmail-macos-arm64/rmail-macos-arm64.dmg",
                "rmail-macos-x64/rmail-macos-x64.zip",
                "rmail-macos-x64/rmail-macos-x64.dmg",
                "rmail-android-signed-arm64/rmail.apk",
            )
            for name in names:
                path = source / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(name.encode())
            (source / "rmail-linux-x64/startup-benchmark/benchmark.json").parent.mkdir()
            (source / "rmail-linux-x64/startup-benchmark/benchmark.json").write_text("{}")
            dist = root / "dist"
            prepare(source, dist, "0.1.0-beta.1")
            self.assertEqual(len(list(dist.iterdir())), 16)
            self.assertTrue((dist / "rmail-0.1.0-beta.1-android-arm64.apk").is_file())
            # iOS ships through TestFlight: no IPA and no AltStore source.
            self.assertEqual([n for n in os.listdir(dist) if n.endswith(".ipa") or "altstore" in n], [])
            # Each download comes from its own architecture's artifact.
            for download, name in (
                ("rmail-0.1.0-beta.1-linux-x64.AppImage", names[0]),
                ("rmail-0.1.0-beta.1-linux-arm64.AppImage", names[2]),
                ("rmail-0.1.0-beta.1-linux-x64.tar.gz", names[4]),
                ("rmail-0.1.0-beta.1-linux-arm64.tar.gz", names[5]),
                ("rmail-client-0.1.0-beta.1-linux-x64.rpm", names[6]),
                ("rmail-client-0.1.0-beta.1-linux-arm64.rpm", names[7]),
                ("rmail-0.1.0-beta.1-linux-x64.flatpak", names[8]),
                ("rmail-0.1.0-beta.1-linux-arm64.flatpak", names[9]),
                # GitHub must not rewrite a download name after we checksum it.
                ("rmail-client_0.1.0.beta.1_amd64.deb", names[1]),
                ("rmail-client_0.1.0.beta.1_arm64.deb", names[3]),
            ):
                self.assertEqual((dist / download).read_bytes(), name.encode())
            for path in dist.iterdir():
                self.assertRegex(path.name, r"^[A-Za-z0-9][A-Za-z0-9._-]*$")
            result = subprocess.run(
                ["sha256sum", "--check", "SHA256SUMS"], cwd=dist,
                capture_output=True, text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            missing = source / names[-1]
            missing.unlink()
            with self.assertRaises(ValueError):
                prepare(source, root / "missing", "0.1.0-beta.1")
            self.assertFalse((root / "missing").exists())
            missing.write_bytes(b"")
            with self.assertRaises(ValueError):
                prepare(source, root / "empty", "0.1.0-beta.1")
            missing.write_bytes(b"apk")
            (missing.parent / "copy").mkdir()
            (missing.parent / "copy" / missing.name).write_bytes(b"duplicate")
            with self.assertRaises(ValueError):
                prepare(source, root / "duplicate", "0.1.0-beta.1")
            shutil.rmtree(missing.parent / "copy")

            # The tarball is one of the downloads: without it nothing is staged.
            tarball = source / names[4]
            tarball.rename(tarball.with_name("elsewhere.tar.gz"))
            with self.assertRaisesRegex(ValueError, "rmail-linux-x64/rmail-0.1.0-beta.1-linux-x64.tar.gz"):
                prepare(source, root / "no-tarball", "0.1.0-beta.1")
            self.assertFalse((root / "no-tarball").exists())
            tarball.with_name("elsewhere.tar.gz").rename(tarball)

            # A package in another architecture's artifact does not count.
            arm_rpm = source / "rmail-rpm-arm64/rmail.rpm"
            arm_rpm.rename(source / "rmail-rpm-x64/arm64.rpm")
            with self.assertRaisesRegex(ValueError, "rmail-rpm-arm64/rmail.rpm"):
                prepare(source, root / "wrong-artifact", "0.1.0-beta.1")
            (source / "rmail-rpm-x64/arm64.rpm").rename(arm_rpm)

            # Stable releases also require exactly one signed Android APK.
            for artifact, arch in (("rmail-linux-x64", "amd64"), ("rmail-linux-arm64", "arm64")):
                folder = source / artifact / "deb"
                (folder / f"rmail-client_0.1.0~beta.1_{arch}.deb").rename(folder / f"rmail-client_0.1.0_{arch}.deb")
                short = "x64" if arch == "amd64" else "arm64"
                tarballs = source / artifact / "tarball"
                (tarballs / f"rmail-0.1.0-beta.1-linux-{short}.tar.gz").rename(tarballs / f"rmail-0.1.0-linux-{short}.tar.gz")
            stable_dist = root / "stable"
            prepare(source, stable_dist, "0.1.0")
            self.assertEqual(len(list(stable_dist.iterdir())), 16)
            self.assertTrue((stable_dist / "rmail-client_0.1.0_amd64.deb").is_file())
            self.assertTrue((stable_dist / "rmail-client_0.1.0_arm64.deb").is_file())
            self.assertTrue((stable_dist / "rmail-0.1.0-android-arm64.apk").is_file())
            missing.unlink()
            with self.assertRaises(ValueError):
                prepare(source, root / "missing-stable", "0.1.0")

    def test_notes_distinguish_android_preview(self):
        for version in ("0.1.0-beta.1", "0.1.0"):
            self.assertIn("previews and stable releases share one signing", release_assets.release_notes(version))
        self.assertIn("build-provenance attestations", release_assets.release_notes("0.1.0-beta.1"))
        self.assertIn("Apple silicon and Intel", release_assets.release_notes("0.1.0-beta.1"))
        # Tag builds fail without the Apple secrets, so every release's macOS downloads are notarized.
        self.assertIn("macOS downloads are signed and notarized", release_assets.release_notes("0.1.0-beta.1"))
        self.assertNotIn("ad-hoc", release_assets.release_notes("0.1.0-beta.1"))
        self.assertIn("Linux on x64 and arm64", release_assets.release_notes("0.1.0-beta.1"))
        self.assertIn("-linux-arm64.rpm", release_assets.release_notes("0.1.0-beta.1"))
        notes = release_assets.release_notes("0.1.0-beta.1")
        self.assertIn("TestFlight", notes)
        self.assertIn("docs/install.md#ios", notes)
        self.assertNotRegex(notes, r"(?i)altstore|sidestore|sideloadly|\.ipa")

    def test_release_notes_describe_rmail(self):
        for version in ("0.1.0-beta.1", "0.1.0"):
            notes = release_assets.release_notes(version)
            for word in ("notarized", "TestFlight", "AUR", "rmail", "tar.gz", f"rmail-client-{version}-linux-x64.rpm"):
                self.assertIn(word, notes)
            # Releases ship no Flathub package, Windows build, AltStore source or
            # RPM repository, and say nothing of the inherited alpha identities.
            self.assertNotRegex(notes, r"(?i)flathub|windows|altstore|alpha 6|alpha 7|github\.io|rpm repository")
            # The RPM is unsigned: zypper needs to be told, and the checksums come first.
            flat = " ".join(notes.split())
            self.assertIn(f"`sudo zypper --no-gpg-checks install ./rmail-client-{version}-linux-x64.rpm`", flat)
            self.assertIn("SHA256SUMS and the build attestations vouch for the file", flat)
            self.assertIn("Verify it against SHA256SUMS first", flat)
            self.assertNotIn("`sudo zypper install", flat)
            # The Flatpak has no tray icon, but can keep running in the background
            # (docs/install.md#flatpak).
            self.assertIn(
                "The Flatpak is a sideloaded bundle with no tray icon; Keep running in "
                "the background works once the desktop's Background portal allows it.",
                flat,
            )
            self.assertNotIn("close-to-tray is disabled", flat)

    def test_metadata_rejects_stale_android_lockfile(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "platform/android").mkdir(parents=True)
            (root / "Cargo.toml").write_text('[package]\nversion = "0.2.0-beta.1"\n')
            lock = '[[package]]\nname = "rmail"\nversion = "0.2.0-beta.1"\n'
            (root / "Cargo.lock").write_text(lock)
            android_lock = root / "platform/android/Cargo.lock"
            android_lock.write_text(lock.replace("0.2.0-beta.1", "0.1.0"))
            command = [sys.executable, str(SCRIPTS / "release-metadata.py"), "--tag", "v0.2.0-beta.1"]
            result = subprocess.run(command, cwd=root, capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("platform/android/Cargo.lock", result.stderr)
            android_lock.write_text(lock)
            # A tag must head the AppStream release history, which keeps its date.
            metainfo = root / "resources/io.github.denisotree.rmail.metainfo.xml"
            metainfo.parent.mkdir()
            listing = '<component><releases>{}<release version="0.1.0" date="2026-01-01"/></releases></component>'
            for releases in ("", '<release version="0.2.0-alpha.1" date="2026-02-01"/>'):
                metainfo.write_text(listing.format(releases))
                result = subprocess.run(command, cwd=root, capture_output=True, text=True)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("Add a 0.2.0-beta.1 release", result.stderr)
            metainfo.write_text(listing.format('<release version="0.2.0-beta.1" date="2026-03-01"/>'))
            # The tagged commit must also be on main.
            git(root, "init", "--quiet", "--initial-branch=main")
            git(root, "add", ".")
            git(root, "commit", "--quiet", "--message=release")
            git(root, "update-ref", "refs/remotes/origin/main", "HEAD")
            result = subprocess.run(command, cwd=root, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("prerelease=true", result.stdout)
            git(root, "commit", "--quiet", "--allow-empty", "--message=off main")
            result = subprocess.run(command, cwd=root, capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("not on main", result.stderr)

    def publish(self, *, tag="v0.1.0-beta.1", existing="missing", fail_upload=False):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "dist").mkdir()
            (root / "dist" / "package.zip").write_bytes(b"package")
            (root / "release-notes.md").write_text("Notes")
            gh = root / "gh"
            gh.write_text('''#!/usr/bin/env python3
import json, os, sys
with open("calls.jsonl", "a") as stream:
    stream.write(json.dumps(sys.argv[1:]) + "\\n")
command = sys.argv[2]
if command == "view":
    existing = os.environ["EXISTING"]
    if existing == "missing":
        sys.exit(1)
    print(existing)
if command == "upload" and os.environ["FAIL_UPLOAD"] == "true":
    sys.exit(1)
''')
            gh.chmod(0o755)
            result = subprocess.run(
                ["bash", str(SCRIPTS / "publish-release.sh")], cwd=root,
                env={**os.environ, "PATH": f"{root}:{os.environ['PATH']}",
                     "GITHUB_REF_NAME": tag, "EXISTING": existing,
                     "FAIL_UPLOAD": str(fail_upload).lower()},
                capture_output=True, text=True,
            )
            calls = [json.loads(line) for line in (root / "calls.jsonl").read_text().splitlines()]
            return result, calls

    def test_previews_and_stable_releases_publish_as_the_latest(self):
        # The latest-download links must reach every new release.
        for tag in ("v0.1.0-beta.1", "v0.1.0"):
            with self.subTest(tag=tag):
                result, calls = self.publish(tag=tag)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual([c[1] for c in calls], ["view", "create", "upload", "edit"])
                self.assertIn("--draft", calls[1])
                self.assertFalse(any(argument.startswith("--prerelease") for argument in calls[1]))
                self.assertIn("--prerelease=false", calls[-1])
                self.assertIn("--latest=true", calls[-1])
                self.assertIn("--draft=false", calls[-1])

    def test_failed_upload_does_not_publish(self):
        result, calls = self.publish(fail_upload=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("edit", [c[1] for c in calls])

    def test_resume_draft_and_reject_published_replacement(self):
        result, calls = self.publish(existing="true")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual([c[1] for c in calls], ["view", "upload", "edit"])
        result, calls = self.publish(existing="false")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual([c[1] for c in calls], ["view"])


if __name__ == "__main__":
    unittest.main()
