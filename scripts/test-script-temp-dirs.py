#!/usr/bin/env python3
"""Fail when a shell script makes temporary files outside the checkout's .tmp.

Our scripts keep scratch space under <repo>/.tmp, never in the system temp
directory. A line that needs the system one anyway (a CI runner's own
directory, a disposable container) says why with a `system-temp-ok` comment on
that line or the one before it.
"""
import re
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
MAKES_TEMP = re.compile(r"\bmktemp\b")
UNDER_REPO_TMP = re.compile(r"/\.tmp/")
SYSTEM_FALLBACK = re.compile(r":-/tmp|/var/folders|\$\{?TMPDIR")


def violations(path: Path):
    lines = path.read_text(encoding="utf-8").splitlines()
    for number, line in enumerate(lines, 1):
        code = line.strip()
        if code.startswith("#"):
            continue
        previous = lines[number - 2] if number > 1 else ""
        if "system-temp-ok" in line or "system-temp-ok" in previous:
            continue
        if MAKES_TEMP.search(code) and not UNDER_REPO_TMP.search(code):
            yield number, "mktemp without a template under .tmp", code
        elif SYSTEM_FALLBACK.search(code):
            yield number, "falls back to the system temp directory", code


class ScriptTempDirTests(unittest.TestCase):
    def test_scripts_keep_scratch_space_in_the_checkout(self):
        found = [
            f"{path.name}:{number}: {why}: {code}"
            for path in sorted(SCRIPTS.glob("*.sh"))
            for number, why, code in violations(path)
        ]
        self.assertEqual([], found)


if __name__ == "__main__":
    unittest.main()
