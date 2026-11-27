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
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def scratch(prefix):
    """Temporary directories live under the project, never in the system temp folder."""
    base = ROOT / ".tmp"
    base.mkdir(exist_ok=True)
    return Path(tempfile.mkdtemp(prefix=prefix, dir=base))


class RenderTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.render = load_script("render-pkgbuild")

    def rendered(self, version=VERSION, sha=SHA):
        out = scratch("render-")
        self.addCleanup(shutil.rmtree, out)
        subprocess.run(
            [sys.executable, str(SCRIPTS / "render-pkgbuild.py"), "--version", version, "--sha256", sha, "--out", str(out)],
            check=True, capture_output=True, text=True,
        )
        return (out / "PKGBUILD").read_text(), (out / ".SRCINFO").read_text()

    def test_prerelease_pkgver_swaps_dashes_for_underscores(self):
        pkgbuild, _ = self.rendered()
        self.assertIn("pkgver=0.1.0_alpha.7\n", pkgbuild)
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

    def test_stable_version_is_unchanged(self):
        pkgbuild, srcinfo = self.rendered("1.2.3")
        self.assertIn("pkgver=1.2.3\n", pkgbuild)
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
            "\tpkgver = 0.1.0_alpha.7",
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
        order = ["pkgdesc", "pkgver", "pkgrel", "url", "arch", "license", "depends", "provides", "conflicts", "source", "sha256sums"]
        self.assertEqual(sorted(set(keys), key=keys.index), order)
        self.assertEqual(
            [line.split(" = ")[1] for line in lines if line.startswith("\tdepends = ")],
            re.search(r"depends=\((.*)\)", pkgbuild).group(1).replace("'", "").split(),
        )

    def test_depends_come_from_the_runtime_libraries_the_packages_already_require(self):
        # The RPM and deb requirements are the checked list of libraries the
        # executable loads. Every one needs an Arch package, and the other way round.
        spec = (ROOT / "resources/rpm/rmail.spec.in").read_text()
        sonames = set(re.findall(r"^Requires:\s+(lib\S+\.so\.\d+)\(\)\(64bit\)$", spec, re.M))
        plain = set(re.findall(r"^Requires:\s+([a-z][\w.-]*)$", spec, re.M))
        self.assertGreaterEqual(len(sonames), 8)
        self.assertEqual(set(self.render.SONAME_PACKAGES), sonames)
        expected = {self.render.SONAME_PACKAGES[s] for s in sonames} | plain | {"glibc", "gcc-libs"}
        self.assertEqual(set(self.render.DEPENDS), expected)
        self.assertEqual(len(self.render.DEPENDS), len(set(self.render.DEPENDS)))
        pkgbuild, _ = self.rendered()
        listed = re.search(r"depends=\((.*)\)", pkgbuild).group(1).replace("'", "").split()
        self.assertEqual(listed, sorted(expected))

    def test_rejects_malformed_input(self):
        for args in (["--version", "0.1", "--sha256", SHA], ["--version", VERSION, "--sha256", "ab"], ["--version", "1.0.0_x", "--sha256", SHA]):
            result = subprocess.run(
                [sys.executable, str(SCRIPTS / "render-pkgbuild.py"), *args, "--out", str(scratch("bad-"))],
                capture_output=True, text=True,
            )
            self.assertNotEqual(result.returncode, 0, args)

    def test_sha256sums_file_supplies_the_hash_or_names_the_missing_asset(self):
        out = scratch("sums-")
        self.addCleanup(shutil.rmtree, out)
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
    def publish(self, version=VERSION, cargo=VERSION, metainfo=VERSION, sums=None, dirty=False, cloned=False):
        root = fake_project(cargo, metainfo)
        self.addCleanup(shutil.rmtree, root)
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
              status) [[ "$STUB_DIRTY" == 1 ]] && echo ' M PKGBUILD' || true ;;
              diff) exit 1 ;;
            esac
            exit 0
            """))
        (stubs / "gh").write_text(textwrap.dedent("""\
            #!/usr/bin/env bash
            echo "gh $*" >> "$STUB_LOG"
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
                 "STUB_SUMS": sums, "STUB_DIRTY": "1" if dirty else "0"},
        )
        calls = log.read_text().splitlines() if log.exists() else []
        return result, calls, root

    def verbs(self, calls):
        return [re.sub(r"^git (-C \S+ )?", "", c).split()[0] if c.startswith("git ") else "gh" for c in calls]

    def test_commit_then_push_with_the_rendered_files(self):
        result, calls, root = self.publish()
        self.assertEqual(result.returncode, 0, result.stderr)
        work = root / ".tmp/aur-rmail-bin"
        self.assertIn(f"pkgver=0.1.0_alpha.7", (work / "PKGBUILD").read_text())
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
        self.addCleanup(shutil.rmtree, root)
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
        condition = re.search(r"(?s)\n    if: >-\n(.*?)\n    \w", job).group(1)
        self.assertIn("github.event_name == 'push'", condition)
        self.assertIn("github.ref_type == 'tag'", condition)
        self.assertIn("needs.release.result == 'success'", condition)
        self.assertRegex(job, r"needs: \[[^\]]*\brelease\b")
        self.assertIn("image: archlinux:latest", job)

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
            "namcap PKGBUILD *.pkg.tar.zst",
            "vercmp",
            "detected and not included",
        ):
            self.assertIn(needle, job)
        self.assertIn("useradd", job)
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
