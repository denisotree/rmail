#!/usr/bin/env python3
"""The verify-*.py scripts must also pass when TMPDIR is inside the checkout.

Local runs keep temp files in <repo>/.tmp. A patch applied there is silently
limited to the outer repository's subdirectory unless git is kept from finding
that repository, so the vendored tree then looks unpatched.
"""

import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = sorted((ROOT / "scripts").glob("verify-*.py"))

unguarded = [
    f"{path.name}:{number}"
    for path in SCRIPTS
    for number, line in enumerate(path.read_text().splitlines(), 1)
    if '"git", "apply"' in line and "GIT_CEILING_DIRECTORIES" not in line
]
assert not unguarded, f"git apply may find the outer repository: {unguarded}"

scratch = ROOT / ".tmp"
scratch.mkdir(exist_ok=True)
result = subprocess.run(
    [sys.executable, str(ROOT / "scripts/verify-fontique.py")],
    env={**os.environ, "TMPDIR": str(scratch)}, capture_output=True, text=True,
)
assert result.returncode == 0, result.stderr[-400:]
print("OK")
