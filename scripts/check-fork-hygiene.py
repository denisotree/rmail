#!/usr/bin/env python3
"""Fork hygiene guard: fail on leftovers of removed platforms/providers and the old name."""
import argparse
import re
import subprocess
import sys
from pathlib import Path

_MS = "Micro" + "soft"
BRAND = "Flect" + "ar"
CHECKS = {
    "platforms": re.compile(
        r'target_os\s*=\s*"windows"|cfg\(windows\)|cfg!\(windows\)|target_env\s*=\s*"ohos"'
        # Every supported platform is unix, so a non-unix arm only ever built for Windows.
        r"|not\(unix\)"
    ),
    # Built from fragments so this file does not match its own check.
    "microsoft": re.compile(
        "|".join(
            [
                f"Provider::{_MS}",
                f"CalendarConnectionKind::{_MS}",
                "LinkServiceKind::One" + "Drive",
                r"graph\." + _MS.lower(),
                r"login\." + _MS.lower() + "online",
                "ms" + "auth",
                _MS.upper() + "_",
                "ms_client" + "_id",
                "(?i:one" + "drive)",
                "graph" + "cal",
                r"\bmod gra" + r"ph\b",
            ]
        )
    ),
    BRAND.lower(): re.compile("(?i)" + BRAND),
}
SKIP_PREFIXES = ("patches/", ".git/")
# Applied migrations are history and never change.
SKIP_PARTS = ("/db/migrations/",)
# Every other crate is vendored.
SCANNED_CRATES = ("rmail-core", "rmail-spell", "renderer-probe")
ORIGIN_PATHS = {
    "LICENSE", "LICENSING.md", "README.md", "docs/readme/README.ru.md", "CLAUDE.md",
}
# The notices ship as rmail's own; the old brand may appear there only in a copyright
# statement or as the origin of a modified asset.
NOTICES = "THIRD_PARTY_NOTICES.md"
# Each mention is judged alone: these spans are removed and anything left that names
# the brand is flagged, so a product mention after a copyright on one line still is.
NOTICE_ALLOWED = re.compile(rf"(?i:copyright|©)[^.;]*?{BRAND}\b(?: contributors)?|created for {BRAND} Mail")
# CI names the check it runs; a workflow line that is exactly that command may say so.
INVOCATION = re.compile(r"\s*(- )?run: python3 scripts/check-fork-hygiene\.py --check " + BRAND.lower() + r"\s*")
ATTRIBUTION = (f"based on {BRAND} Mail", f"основан на {BRAND} Mail")


def excluded(path):
    if path.startswith(SKIP_PREFIXES):
        return True
    if any(part in path for part in SKIP_PARTS):
        return True
    if path.startswith("crates/"):
        return path.split("/")[1] not in SCANNED_CRATES
    return False


def origin_allowed_path(path):
    return path in ORIGIN_PATHS or path.startswith("LICENSES/")


def po_attribution_lines(lines):
    """Line indexes of .po/.pot blocks whose msgid carries the origin attribution."""
    ok, block = set(), []
    for i, line in enumerate(lines + [""]):
        if line.strip():
            block.append(i)
            continue
        msgid, in_str = [], False
        for j in block:
            in_str = in_str or lines[j].startswith("msgstr")
            if not in_str:
                msgid.append(lines[j])
        msgid = " ".join(msgid)
        if block and any(a in msgid for a in ATTRIBUTION):
            ok.update(block)
        block = []
    return ok


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--check", action="append", required=True, choices=sorted(CHECKS))
    ap.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    args = ap.parse_args()
    out = subprocess.run(
        ["git", "ls-files", "-z"], cwd=args.root, check=True, capture_output=True
    ).stdout.decode()
    found = 0
    for path in filter(None, out.split("\0")):
        if excluded(path):
            continue
        try:
            data = (args.root / path).read_bytes()
        except OSError:
            continue
        if b"\0" in data:
            continue
        lines = data.decode("utf-8", "replace").splitlines()
        is_po = path.endswith((".po", ".pot"))
        is_ui_text = is_po or path.endswith(".slint")
        po_ok = po_attribution_lines(lines) if is_po else set()
        for name in args.check:
            if name == BRAND.lower() and origin_allowed_path(path):
                continue
            for i, line in enumerate(lines):
                if not CHECKS[name].search(line):
                    continue
                if name == BRAND.lower() and (
                    i in po_ok
                    or path == NOTICES and not CHECKS[name].search(NOTICE_ALLOWED.sub("", line))
                    or is_ui_text and any(a in line for a in ATTRIBUTION)
                    or path.endswith(".yml") and INVOCATION.fullmatch(line)
                ):
                    continue
                print(f"{path}:{i + 1}: {line.strip()[:120]}")
                found += 1
    sys.exit(1 if found else 0)


if __name__ == "__main__":
    main()
