#!/usr/bin/env python3
"""Exercise the AUR package files and their publication without contacting the AUR or GitHub."""

import importlib.util
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = ROOT / "scripts"
sys.dont_write_bytecode = True

SHA = "ab" * 32
VERSION = "0.1.0-alpha.7"
ASSET = f"rmail-{VERSION}-linux-x64.tar.gz"
SOURCE = f"{ASSET}::https://github.com/denisotree/rmail/releases/download/v{VERSION}/{ASSET}"


def load_script(name):
    spec = importlib.util.spec_from_file_location(name, SCRIPTS / f"{name}.py")
    assert spec and spec.loader, f"cannot load {name}.py"
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def rpmvercmp(a, b):
    """pacman's rpmvercmp (lib/libalpm/version.c), for versions without epoch or release."""
    if a == b:
        return 0
    i = j = 0
    while i < len(a) and j < len(b):
        si, sj = i, j
        while i < len(a) and not a[i].isalnum():
            i += 1
        while j < len(b) and not b[j].isalnum():
            j += 1
        if i >= len(a) or j >= len(b):
            break
        if i - si != j - sj:
            return -1 if i - si < j - sj else 1
        isnum = a[i].isdigit()
        test = str.isdigit if isnum else str.isalpha
        ei, ej = i, j
        while ei < len(a) and test(a[ei]):
            ei += 1
        while ej < len(b) and test(b[ej]):
            ej += 1
        one, two = a[i:ei], b[j:ej]
        if not one:
            return -1
        if not two:
            return 1 if isnum else -1
        if isnum:
            one, two = one.lstrip("0"), two.lstrip("0")
            if len(one) != len(two):
                return 1 if len(one) > len(two) else -1
        if one != two:
            return -1 if one < two else 1
        i, j = ei, ej
    if i >= len(a) and j >= len(b):
        return 0
    # A remaining alphabetic tail never beats nothing; any other tail does.
    if (i >= len(a) and not b[j].isalpha()) or (i < len(a) and a[i].isalpha()):
        return -1
    return 1


def dict_search(pattern, text, what, flags=re.M):
    match = re.search(pattern, text, flags)
    assert match is not None, f"no {what} line in the text"
    return match.group(1)


def scratch(prefix):
    """Temporary directories live under the project, never in the system temp
    folder, and go when the tests finish."""
    base = ROOT / ".tmp"
    base.mkdir(exist_ok=True)
    path = Path(tempfile.mkdtemp(prefix=prefix, dir=base))
    unittest.addModuleCleanup(shutil.rmtree, path, ignore_errors=True)
    return path


def setUpModule():
    # The suite leaves nothing behind in .tmp. Module cleanups run last in,
    # first out, so this check runs after every scratch directory is removed.
    base = ROOT / ".tmp"
    before = set(base.iterdir()) if base.is_dir() else set()

    def nothing_left():
        left = sorted(str(p.relative_to(ROOT)) for p in set(base.iterdir()) - before) if base.is_dir() else []
        assert not left, f"the tests left scratch directories behind: {left}"

    unittest.addModuleCleanup(nothing_left)


class RenderTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.render = load_script("render-pkgbuild")

    def rendered(self, version=VERSION, sha=SHA):
        out = scratch("render-")
        subprocess.run(
            [sys.executable, str(SCRIPTS / "render-pkgbuild.py"), "--version", version, "--sha256", sha, "--out", str(out)],
            check=True, capture_output=True, text=True,
        )
        return (out / "PKGBUILD").read_text(), (out / ".SRCINFO").read_text()

    def test_prerelease_pkgver_drops_the_dash(self):
        pkgbuild, _ = self.rendered()
        self.assertIn("pkgver=0.1.0alpha.7\n", pkgbuild)
        self.assertIn("pkgrel=1\n", pkgbuild)
        self.assertIn(f"sha256sums=('{SHA}')\n", pkgbuild)
        self.assertIn("arch=('x86_64')\n", pkgbuild)
        self.assertIn("provides=('rmail')\n", pkgbuild)
        self.assertIn("conflicts=('rmail')\n", pkgbuild)
        self.assertIn("license=('AGPL-3.0-only')\n", pkgbuild)
        self.assertIn(
            'source=("rmail-${_version}-linux-x64.tar.gz::https://github.com/denisotree/rmail/'
            'releases/download/v${_version}/rmail-${_version}-linux-x64.tar.gz")\n',
            pkgbuild,
        )
        self.assertIn(f"_version={VERSION}\n", pkgbuild)
        self.assertNotRegex(pkgbuild, r"@[A-Z0-9]+@")

    def test_source_uses_the_cargo_version_and_package_the_extracted_tree(self):
        pkgbuild, srcinfo = self.rendered()
        # pkgver has no dash, but the download is named after the Cargo version.
        self.assertNotIn("${pkgver}", pkgbuild)
        self.assertIn("v${_version}/rmail-${_version}-linux-x64.tar.gz", pkgbuild)
        self.assertIn('cd "$srcdir/rmail"', pkgbuild)
        self.assertNotIn("0.1.0alpha.7-linux", srcinfo)

    def test_stable_version_is_unchanged(self):
        pkgbuild, srcinfo = self.rendered("1.2.3")
        self.assertIn("pkgver=1.2.3\n", pkgbuild)
        self.assertIn("_version=1.2.3\n", pkgbuild)
        self.assertIn("\tpkgver = 1.2.3\n", srcinfo)

    def test_package_installs_the_tarball_tree_under_usr(self):
        pkgbuild, _ = self.rendered()
        package = pkgbuild[pkgbuild.index("package()"):]
        self.assertIn('install -Dm755 bin/rmail "$pkgdir/usr/bin/rmail"', package)
        self.assertIn('install -Dm755 lib/rmail/libpdfium.so "$pkgdir/usr/lib/rmail/libpdfium.so"', package)
        self.assertIn('"$pkgdir/usr/lib/rmail/"', package)  # pdfium-licenses
        self.assertIn('cp -a share "$pkgdir/usr/share"', package)
        self.assertIn('"$pkgdir/usr/share/licenses/$pkgname"', package)

    def test_srcinfo_has_the_exact_makepkg_layout(self):
        pkgbuild, srcinfo = self.rendered()
        lines = srcinfo.splitlines()
        self.assertEqual(lines[0], "pkgbase = rmail-bin")
        self.assertEqual(lines[-1], "pkgname = rmail-bin")
        self.assertEqual(lines[-2], "")
        self.assertTrue(srcinfo.endswith("\n"))
        for line in lines[1:-2]:
            self.assertRegex(line, r"^\t[a-z0-9_]+ = \S.*$")
        for expected in (
            "\tpkgver = 0.1.0alpha.7",
            "\tpkgrel = 1",
            "\tarch = x86_64",
            "\tlicense = AGPL-3.0-only",
            "\tprovides = rmail",
            "\tconflicts = rmail",
            f"\tsource = {SOURCE}",
            f"\tsha256sums = {SHA}",
        ):
            self.assertIn(expected, lines)
        # makepkg lists keys in a fixed order, and a dependency per line.
        keys = [line.split(" = ")[0].strip() for line in lines[1:-2]]
        # makepkg --printsrcinfo (scripts/libmakepkg/srcinfo.sh.in): single-valued keys,
        # then arch, license, depends, optdepends, provides, conflicts, options, source, checksums.
        order = ["pkgdesc", "pkgver", "pkgrel", "url", "arch", "license", "depends", "optdepends",
                 "provides", "conflicts", "options", "source", "sha256sums"]
        self.assertEqual(sorted(set(keys), key=keys.index), order)
        self.assertEqual(
            [line.split(" = ")[1] for line in lines if line.startswith("\tdepends = ")],
            dict_search(r"^depends=\((.*)\)$", pkgbuild, "depends=(...)").replace("'", "").split(),
        )
        self.assertIn("\toptions = !debug", lines)
        self.assertIn("\toptions = !strip", lines)
        self.assertIn("options=('!debug' '!strip')\n", pkgbuild)
        optional = [line.split(" = ", 1)[1].split(":")[0] for line in lines if line.startswith("\toptdepends = ")]
        self.assertEqual(optional, sorted(self.render.OPTDEPENDS))
        self.assertTrue(all(": " in line for line in lines if line.startswith("\toptdepends = ")))
        for name in optional:
            self.assertIn(f"    '{name}: ", pkgbuild)

    def test_optdepends_are_the_specs_recommends(self):
        spec = (ROOT / "resources/rpm/rmail.spec.in").read_text()
        recommended = {"gnome-keyring", "gnupg", "pinentry", "xdg-desktop-portal"}
        lines = "\n".join(re.findall(r"(?m)^Recommends:.*$", spec))
        for name in recommended:
            self.assertIn(name, lines)  # gnupg appears as gnupg2 in the spec
        self.assertEqual(set(self.render.OPTDEPENDS), recommended)

    def test_depends_cover_the_runtime_libraries_and_the_linked_ones(self):
        # The RPM spec lists only the libraries loaded at run time; rpmbuild (and
        # dpkg-shlibdeps for the deb) add the directly linked ones from the ELF
        # file, which cannot be read on a machine without a Linux binary.
        spec = (ROOT / "resources/rpm/rmail.spec.in").read_text()
        sonames = set(re.findall(r"^Requires:\s+(lib\S+\.so\.\d+)\(\)\(64bit\)$", spec, re.M))
        plain = set(re.findall(r"^Requires:\s+([a-z][\w.-]*)$", spec, re.M))
        self.assertGreaterEqual(len(sonames), 8)
        self.assertEqual(set(self.render.SONAME_PACKAGES), sonames)
        runtime = {self.render.SONAME_PACKAGES[s] for s in sonames} | plain
        self.assertLessEqual(runtime, set(self.render.DEPENDS))
        # Directly linked system libraries, each with its evidence:
        #  - libdbus-1.so.3: Cargo.lock has libdbus-sys (keyring -> dbus-secret-service),
        #    whose build script finds dbus-1 with pkg-config and links it dynamically (its
        #    `vendored` feature is off); CI installs libdbus-1-dev for it.
        #  - glibc, gcc-libs: the C runtime of every Rust executable.
        # Not linked, loaded with dlopen (so only the spec list above covers them):
        # fontconfig (fontique `fontconfig-dlopen`), wayland (wayland-sys `dlopen`), X11 and
        # xcb (x11-dl, tiny-xlib `dlopen`, x11rb `dl-libxcb`), xkbcommon (xkbcommon-dl),
        # Vulkan and EGL (ash `loaded`, khronos-egl `dynamic`). SQLite is `bundled`.
        self.assertEqual(self.render.LINKED_PACKAGES, {"libdbus-1.so.3": "dbus", "libc.so.6": "glibc", "libgcc_s.so.1": "gcc-libs"})
        self.assertEqual(set(self.render.DEPENDS), runtime | {"dbus", "glibc", "gcc-libs"})
        self.assertEqual(len(self.render.DEPENDS), len(set(self.render.DEPENDS)))
        pkgbuild, _ = self.rendered()
        listed = dict_search(r"^depends=\((.*)\)$", pkgbuild, "depends=(...)").replace("'", "").split()
        self.assertEqual(listed, sorted(set(self.render.DEPENDS)))

    def test_the_evidence_for_the_linked_libraries_is_still_true(self):
        lock = (ROOT / "Cargo.lock").read_text()
        self.assertIn('name = "libdbus-sys"', lock)
        for workflow in ("native-platforms.yml", "quality.yml"):
            self.assertIn("libdbus-1-dev", (ROOT / ".github/workflows" / workflow).read_text())
        # Cargo.toml turns fontconfig's dlopen on, so it is not linked.
        self.assertIn('features = ["fontconfig-dlopen"]', (ROOT / "Cargo.toml").read_text())
        self.assertIn('features = ["backup", "bundled", "functions"]', (ROOT / "crates/rmail-core/Cargo.toml").read_text())
        # No other crate links a system library: the sys crates in the lock file
        # are either the ones above, bundled/dlopened, or not built for Linux.
        sys_crates = set(re.findall(r'^name = "([\w-]+-sys)"$', lock, re.M))
        known = {
            "libdbus-sys", "libsqlite3-sys", "aws-lc-sys", "wayland-sys", "yeslogic-fontconfig-sys",
            "clang-sys", "core-foundation-sys", "dirs-sys", "drm-sys", "gbm-sys", "input-sys", "jni-sys",
            "js-sys", "libseat-sys", "libudev-sys", "linux-raw-sys", "ndk-sys", "objc-sys",
            "renderdoc-sys", "security-framework-sys", "system-configuration-sys", "web-sys", "windows-sys",
        }
        self.assertEqual(sys_crates - known, set(), "a new -sys crate: check whether it links a system library")

    def test_pkgver_orders_like_pacman_expects(self):
        # The old underscore form ranks a preview above its own final release.
        self.assertGreater(rpmvercmp("0.1.0_alpha.7", "0.1.0"), 0)
        order = ["0.1.0alpha.7", "0.1.0alpha.8", "0.1.0alpha.10", "0.1.0beta.1", "0.1.0rc.1", "0.1.0", "0.1.1", "0.2.0alpha.1", "1.0.0"]
        for older, newer in zip(order, order[1:]):
            self.assertEqual(rpmvercmp(older, newer), -1, (older, newer))
            self.assertEqual(rpmvercmp(newer, older), 1, (older, newer))
        for version in ("0.1.0-alpha.7", "0.1.0-alpha.8", "0.1.0-beta.1", "0.1.0-rc.2", "0.1.0", "0.1.1"):
            self.assertEqual(self.render.pkgver(version), version.replace("-", ""))
        self.assertEqual(self.render.pkgver("0.1.0"), "0.1.0")

    def test_rejects_malformed_input(self):
        for args in (["--version", "0.1", "--sha256", SHA], ["--version", VERSION, "--sha256", "ab"], ["--version", "1.0.0_x", "--sha256", SHA]):
            result = subprocess.run(
                [sys.executable, str(SCRIPTS / "render-pkgbuild.py"), *args, "--out", str(scratch("bad-"))],
                capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0, args)

    def test_sha256sums_file_supplies_the_hash_or_names_the_missing_asset(self):
        out = scratch("sums-")
        sums = out / "SHA256SUMS"
        sums.write_text(f"{'cd' * 32}  rmail-{VERSION}-linux-arm64.tar.gz\n{SHA}  {ASSET}\n")
        subprocess.run(
            [sys.executable, str(SCRIPTS / "render-pkgbuild.py"), "--version", VERSION, "--sha256sums", str(sums), "--out", str(out / "x")],
            check=True,
        )
        self.assertIn(f"sha256sums=('{SHA}')", (out / "x/PKGBUILD").read_text())
        sums.write_text(f"{'cd' * 32}  rmail-{VERSION}-linux-arm64.tar.gz\n")
        result = subprocess.run(
            [sys.executable, str(SCRIPTS / "render-pkgbuild.py"), "--version", VERSION, "--sha256sums", str(sums), "--out", str(out / "y")],
            capture_output=True, text=True,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(ASSET, result.stderr)
        self.assertFalse((out / "y").exists())


def fake_project(version="0.1.0-alpha.7", metainfo_version="0.1.0-alpha.7"):
    """A copy of the files the publish script reads, with a version of our choosing."""
    root = scratch("project-")
    for path in ("scripts/publish-aur.sh", "scripts/render-pkgbuild.py", "packaging/aur/rmail-bin/PKGBUILD.in"):
        (root / path).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(ROOT / path, root / path)
    (root / "Cargo.toml").write_text(f'[package]\nname = "rmail"\nversion = "{version}"\n')
    (root / "resources").mkdir()
    (root / "resources/io.github.denisotree.rmail.metainfo.xml").write_text(
        f'<component><releases><release version="{metainfo_version}" date="2026-11-26"/></releases></component>\n'
    )
    return root


class PublishTests(unittest.TestCase):
    def publish(self, version=VERSION, cargo=VERSION, metainfo=VERSION, sums=None, dirty=False, cloned=False, gh_fail=False):
        root = fake_project(cargo, metainfo)
        stubs = root / "stubs"
        stubs.mkdir()
        log = root / "calls.log"
        # Each stub logs its arguments and the directory it ran in.
        (stubs / "git").write_text(textwrap.dedent("""\
            #!/usr/bin/env bash
            echo "git $* (in ${PWD##*/})" >> "$STUB_LOG"
            [[ "$1" == -C ]] && shift 2
            case "$1" in
              clone) mkdir -p "${@: -1}/.git" ;;
              # A clone made from an empty AUR repository has no upstream branch.
              pull) [[ "$*" == "pull --ff-only origin master" ]] || { echo "fatal: no tracking information" >&2; exit 1; } ;;
              status) [[ "$STUB_DIRTY" == 1 ]] && echo ' M PKGBUILD' || true ;;
              diff) exit 1 ;;
            esac
            exit 0
            """))
        (stubs / "gh").write_text(textwrap.dedent("""\
            #!/usr/bin/env bash
            echo "gh $*" >> "$STUB_LOG"
            [[ "$STUB_GH_FAIL" == 1 ]] && { echo "gh: HTTP 404" >&2; exit 1; }
            while [[ $# -gt 0 ]]; do [[ "$1" == --dir ]] && dir="$2"; shift; done
            mkdir -p "$dir"
            printf '%s' "$STUB_SUMS" > "$dir/SHA256SUMS"
            """))
        for stub in stubs.iterdir():
            stub.chmod(stub.stat().st_mode | stat.S_IXUSR)
        if cloned:
            (root / ".tmp/aur-rmail-bin/.git").mkdir(parents=True)
        sums = f"{SHA}  {ASSET}\n{'cd' * 32}  rmail-{VERSION}-linux-arm64.tar.gz\n" if sums is None else sums
        result = subprocess.run(
            ["bash", str(root / "scripts/publish-aur.sh"), version],
            cwd=root, capture_output=True, text=True,
            env={**os.environ, "PATH": f"{stubs}:{os.environ['PATH']}", "STUB_LOG": str(log),
                 "STUB_SUMS": sums, "STUB_DIRTY": "1" if dirty else "0", "STUB_GH_FAIL": "1" if gh_fail else "0"},
        )
        calls = log.read_text().splitlines() if log.exists() else []
        return result, calls, root

    def verbs(self, calls):
        return [re.sub(r"^git (-C \S+ )?", "", c).split()[0] if c.startswith("git ") else "gh" for c in calls]

    def test_commit_then_push_with_the_rendered_files(self):
        result, calls, root = self.publish()
        self.assertEqual(result.returncode, 0, result.stderr)
        work = root / ".tmp/aur-rmail-bin"
        self.assertIn("pkgver=0.1.0alpha.7", (work / "PKGBUILD").read_text())
        self.assertIn(f"sha256sums=('{SHA}')", (work / "PKGBUILD").read_text())
        self.assertIn("\tpkgbase", "\t" + (work / ".SRCINFO").read_text().splitlines()[0])
        self.assertTrue(any("release download v0.1.0-alpha.7" in c and "denisotree/rmail" in c and "SHA256SUMS" in c for c in calls), calls)
        self.assertIn('git commit -m Update to 0.1.0-alpha.7 (in aur-rmail-bin)', calls)
        verbs = self.verbs(calls)
        self.assertEqual(verbs.count("push"), 1)
        self.assertLess(verbs.index("commit"), verbs.index("push"))
        self.assertLess(verbs.index("clone"), verbs.index("add"))
        self.assertIn("git clone ssh://aur@aur.archlinux.org/rmail-bin.git " + str(work) + " (in " + root.name + ")", calls)
        # Everything stays inside the project's .tmp, and nothing is left in the system temp folder.
        self.assertFalse([c for c in calls if "/tmp" in c or "/var/folders" in c])

    def test_existing_clone_is_pulled_not_cloned(self):
        result, calls, _ = self.publish(cloned=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        verbs = self.verbs(calls)
        self.assertNotIn("clone", verbs)
        self.assertIn("pull", verbs)
        # The pull names its remote and branch, so a clone without an upstream works too.
        self.assertTrue(any(re.match(r"git -C \S+ pull --ff-only origin master \(in ", c) for c in calls), calls)
        self.assertLess(verbs.index("status"), verbs.index("pull"))
        self.assertLess(verbs.index("pull"), verbs.index("commit"))

    def assertNothingPublished(self, result, calls, message):
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(message, result.stderr)
        verbs = self.verbs(calls)
        for forbidden in ("add", "commit", "push"):
            self.assertNotIn(forbidden, verbs)

    def test_asset_missing_from_sha256sums_fails_before_any_push(self):
        result, calls, _ = self.publish(sums=f"{SHA}  rmail-{VERSION}-linux-arm64.tar.gz\n")
        self.assertNothingPublished(result, calls, ASSET)
        self.assertNotIn("clone", self.verbs(calls))

    def test_failing_gh_stops_before_the_aur_is_touched(self):
        result, calls, root = self.publish(gh_fail=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(len(calls), 1, calls)
        self.assertTrue(calls[0].startswith("gh release download"), calls)
        self.assertFalse((root / ".tmp/aur-rmail-bin").exists())

    def test_version_must_match_cargo(self):
        result, calls, _ = self.publish(cargo="0.1.0-alpha.8")
        self.assertNothingPublished(result, calls, "Cargo.toml")
        self.assertEqual(calls, [])

    def test_version_must_match_the_metainfo_release(self):
        result, calls, _ = self.publish(metainfo="0.1.0-alpha.6")
        self.assertNothingPublished(result, calls, "metainfo")
        self.assertEqual(calls, [])

    def test_uncommitted_changes_in_the_aur_clone_fail_before_any_push(self):
        result, calls, _ = self.publish(cloned=True, dirty=True)
        self.assertNothingPublished(result, calls, "uncommitted")
        self.assertNotIn("pull", self.verbs(calls))

    def test_malformed_version_is_refused(self):
        result, calls, _ = self.publish(version="v0.1.0")
        self.assertNothingPublished(result, calls, "version")


class ReleaseCheckTests(unittest.TestCase):
    def check(self, cargo, metainfo, version=VERSION):
        root = fake_project(cargo, metainfo)
        return subprocess.run(
            [sys.executable, str(root / "scripts/render-pkgbuild.py"), "--check-release", version],
            capture_output=True, text=True,
        )

    def test_matching_versions_pass(self):
        self.assertEqual(self.check(VERSION, VERSION).returncode, 0)

    def test_cargo_and_metainfo_must_both_equal_the_version(self):
        for cargo, metainfo, word in ((VERSION, "0.1.0-alpha.6", "metainfo"), ("0.1.0-alpha.6", VERSION, "Cargo.toml")):
            result = self.check(cargo, metainfo)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(word, result.stderr)


class WorkflowTests(unittest.TestCase):
    @staticmethod
    def job():
        lines = (ROOT / ".github/workflows/native-platforms.yml").read_text().splitlines()
        start = lines.index("  aur:")
        end = next((i for i in range(start + 1, len(lines)) if re.match(r"  \S", lines[i])), len(lines))
        return "\n".join(lines[start:end]) + "\n"

    def run_blocks(self):
        """(piped?, text) of every `run:` block of the job."""
        text, blocks = self.job(), []
        for match in re.finditer(r"(?m)^(\s+)run: \|\n((?:\1  .*\n|\n)+)", text):
            indent = len(match.group(1)) + 2
            blocks.append("\n".join(line[indent:] for line in match.group(2).splitlines()))
        return blocks

    def test_job_runs_only_on_tags_after_the_release_exists(self):
        job = self.job()
        condition = dict_search(r"\n    if: >-\n(.*?)\n    \w", job, "`if: >-` condition of the aur job", re.S)
        self.assertIn("github.event_name == 'push'", condition)
        self.assertIn("github.ref_type == 'tag'", condition)
        self.assertIn("needs.release.result == 'success'", condition)
        self.assertRegex(job, r"needs: \[[^\]]*\brelease\b")
        # Pinned by digest like every other container; the tag only names it.
        self.assertRegex(job, r"\n      image: archlinux:base-devel@sha256:[0-9a-f]{64}\n")

    def test_job_only_verifies(self):
        job = self.job()
        self.assertNotRegex(job, r"secrets\.")
        for forbidden in ("gh release", "git push", "publish-aur", "aur@aur", "ssh-", "GH_TOKEN", "GITHUB_TOKEN", "attest", "upload-artifact"):
            self.assertNotIn(forbidden, job)
        self.assertRegex(job, r"(?m)^    permissions:\n      contents: read$")

    def test_job_checks_srcinfo_build_namcap_and_version_order(self):
        job = self.job()
        for needle in (
            "render-pkgbuild.py --check-release",
            "--sha256sums",
            "makepkg --printsrcinfo | diff - .SRCINFO",
            "makepkg -s --noconfirm",
            "namcap PKGBUILD ./*.pkg.tar.zst",
            "vercmp",
            "detected and not included",
        ):
            self.assertIn(needle, job)
        self.assertIn("useradd", job)
        self.assertRegex(job, r"install -m440 /dev/stdin /etc/sudoers\.d/builder")
        self.assertIn('previous="${previous//-/}"', job)
        self.assertNotIn("//-/_", job)
        self.assertIn("runuser -u builder", job)

    def test_piped_run_blocks_name_bash_and_all_blocks_parse(self):
        job = self.job()
        steps = re.split(r"(?m)^      - ", job)[1:]
        for step in steps:
            if re.search(r"(?m)^\s+run: \|", step) and "|" in step.split("run: |", 1)[1]:
                self.assertIn("shell: bash", step, step.splitlines()[0])
        blocks = self.run_blocks()
        self.assertGreaterEqual(len(blocks), 4)
        for block in blocks:
            subprocess.run(["bash", "-n"], input=block, text=True, check=True)

    def test_quality_workflow_runs_this_test(self):
        self.assertIn("python3 scripts/test-render-pkgbuild.py", (ROOT / ".github/workflows/quality.yml").read_text())


class ScriptTests(unittest.TestCase):
    def test_shell_script_parses_and_stays_under_the_project(self):
        script = SCRIPTS / "publish-aur.sh"
        subprocess.run(["bash", "-n", str(script)], check=True)
        text = script.read_text()
        self.assertNotRegex(text, r"/tmp|mktemp|/var/folders")
        self.assertIn(".tmp/aur-rmail-bin", text)


if __name__ == "__main__":
    unittest.main()
