#!/usr/bin/env python3
"""Keep operating-system names out of shared code.

Shared code selects behaviour through the capability aliases declared in
build.rs (`mobile`, `desktop`, `linux_desktop`, ...). Only the platform layer
may name a mobile operating system, so adding a platform changes the alias
definitions and its own module instead of every call site. See
platform/README.md.
"""

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

SCANNED = ["build.rs", "src", "tests", "examples", "crates/rmail-core", "crates/rmail-spell"]

# The platform layer is where operating systems are named on purpose.
PLATFORM_LAYER = [
    "build.rs",
    "src/platform",
    "crates/rmail-core/build.rs",
]

MOBILE_OS = re.compile(r'target_os\s*=\s*"(android|ios)"')
# Application code uses the `linux_desktop` (or `glibc`) alias, not the OS name.
LINUX = re.compile(r'target_os\s*=\s*"linux"')

# Apple platforms share behaviour by what they provide (`apple_keys`,
# `core_text`, `user_notifications`), not by vendor.
VENDOR = re.compile(r'target_vendor\s*=')

RULES = [
    (MOBILE_OS, None, "use the `mobile`/`desktop` aliases or move this into src/platform"),
    (LINUX, ["src", "tests", "examples"], "use the `linux_desktop` or `glibc` alias"),
    (VENDOR, ["src", "tests", "examples", "crates/rmail-core"], "use a capability alias such as `apple_keys`, `core_text` or `apple_resolver`"),
]


def within(path, prefixes):
    return any(path == prefix or path.startswith(prefix + "/") for prefix in prefixes)


def violations(relative, text):
    if within(relative, PLATFORM_LAYER):
        return
    for number, line in enumerate(text.splitlines(), 1):
        for pattern, scope, hint in RULES:
            if (scope is None or within(relative, scope)) and pattern.search(line):
                yield f"{relative}:{number}: {hint}\n    {line.strip()}"


# Aliases that stand for a Cargo.toml `[target.'cfg(...)'.dependencies]` table must
# be that table's cfg, so the dependency and the code that uses it never disagree.
TABLE_ALIASES = ("user_notifications", "apple_keys", "core_text")


def alias_drift(root):
    build = (root / "build.rs").read_text(encoding="utf-8")
    cargo = (root / "Cargo.toml").read_text(encoding="utf-8")
    for alias in TABLE_ALIASES:
        match = re.search(rf"^\s*{alias}: \{{ (.+) \}},$", build, re.M)
        if not match:
            yield f"build.rs: alias `{alias}` is missing"
        elif f"[target.'cfg({match[1]})'.dependencies]" not in cargo:
            yield f"build.rs: `{alias}` is `{match[1]}`, which is not a Cargo.toml target table"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, default=ROOT)
    root = parser.parse_args().root
    found = list(alias_drift(root))
    for entry in SCANNED:
        base = root / entry
        paths = [base] if base.is_file() else sorted(base.rglob("*.rs"))
        for path in paths:
            relative = path.relative_to(root).as_posix()
            found.extend(violations(relative, path.read_text(encoding="utf-8")))
    if found:
        print("Platform gate violations:", file=sys.stderr)
        print("\n".join(found), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
