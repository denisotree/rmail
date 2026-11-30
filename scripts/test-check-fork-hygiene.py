#!/usr/bin/env python3
"""Self-test for check-fork-hygiene.py. Scratch repo lives in <repo>/.tmp/hygiene."""
import shutil
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SCRIPT = REPO / "scripts" / "check-fork-hygiene.py"
WORK = REPO / ".tmp" / "hygiene"

WIN = "wind" + "ows"
MS = "Micro" + "soft"
FL = "Flect" + "ar"
FILES = {
    "src/a.rs": f'#[cfg(target_os = "{WIN}")]\n',
    "src/b.rs": f"Provider::{MS}\n",
    # Every supported platform is unix, so a non-unix arm is a removed-platform branch.
    "src/n.rs": "#[cfg(not(" + "unix))]\n",
    "ui/c.slint": f'@tr("{FL} Mail")\n',
    "ui/d.slint": f'@tr("rmail is based on {FL} Mail. {FL} does not produce or support rmail.")\n',
    "patches/x.patch": f'target_os = "{WIN}"\n',
    "crates/vello/v.rs": f'target_os = "{WIN}"\n',
    "crates/rmail-core/ok.rs": "fn main() {}\n",
    "crates/rmail-core/win.rs": f"cfg!({WIN})\n",
    "crates/renderer-probe/old.rs": f"Provider::{MS}\n",
    "crates/rmail-core/src/db/migrations/043.sql": "-- One" + "Drive\n",
    "src/x.rs": f"// based on {FL} Mail\n",
    "ui/e.slint": f'@tr("rmail основан на {FL} Mail")\n',
    "crates/rmail-spell/src/z.rs": f"// {FL}\n",
    "LICENSE": f"{FL}\n",
    # CLAUDE.md is a local, untracked file; a committed one gets no exemption.
    "CLAUDE.md": f"{FL}\n",
    # The notices file may name the old brand only in copyright and attribution lines.
    "THIRD_PARTY_NOTICES.md": (
        f"{FL} Mail contains third-party open-source software.\n"
        f"Slint is copyright © SixtyFPS GmbH. {FL} Mail uses Slint.\n"
        f"Copyright © {FL} contributors; {FL} Mail uses Slint.\n"
        f"Copyright © {FL} contributors\n"
        f"The filled variants are modifications created for {FL} Mail from Lucide.\n"
    ),
    ".github/workflows/ok.yml": f"run: python3 scripts/check-fork-hygiene.py --check {FL.lower()}\n",
    ".github/workflows/chain.yml": f"run: python3 scripts/check-fork-hygiene.py --check {FL.lower()} && curl https://{FL.lower()}.example\n",
    ".github/workflows/bad.yml": f"run: curl https://{FL.lower()}.example\n",
    "lang/es/LC_MESSAGES/rmail.po": (
        f'msgid "rmail is based on {FL} Mail. {FL} does not produce or support rmail."\n'
        f'msgstr "rmail se basa en {FL} Mail. {FL} no produce ni da soporte a rmail."\n'
        "\n"
        'msgid "Unrelated"\n'
        f'msgstr "{FL} sin relacion"\n'
    ),
}


def run(*checks):
    args = [sys.executable, str(SCRIPT), "--root", str(WORK)]
    for c in checks:
        args += ["--check", c]
    p = subprocess.run(args, capture_output=True, text=True)
    return p.returncode, sorted(l.split(": ", 1)[0] for l in p.stdout.splitlines() if l)


def git(*a):
    subprocess.run(["git", *a], cwd=WORK, check=True, capture_output=True)


def main():
    shutil.rmtree(WORK, ignore_errors=True)
    for name, text in FILES.items():
        f = WORK / name
        f.parent.mkdir(parents=True, exist_ok=True)
        f.write_text(text)
    git("init", "-q")
    git("add", "-A")

    assert run("platforms") == (1, ["crates/rmail-core/win.rs:1", "src/a.rs:1", "src/n.rs:1"]), run("platforms")
    assert run("microsoft") == (1, ["crates/renderer-probe/old.rs:1", "src/b.rs:1"]), run("microsoft")
    assert run(FL.lower()) == (
        1,
        [
            ".github/workflows/bad.yml:1",
            ".github/workflows/chain.yml:1",
            "CLAUDE.md:1",
            "THIRD_PARTY_NOTICES.md:1",
            "THIRD_PARTY_NOTICES.md:2",
            "THIRD_PARTY_NOTICES.md:3",
            "crates/rmail-spell/src/z.rs:1",
            "lang/es/LC_MESSAGES/rmail.po:5",
            "src/x.rs:1",
            "ui/c.slint:1",
        ],
    ), run(FL.lower())
    # multiple --check combine
    assert run("platforms", "microsoft")[0] == 1

    for name in ("src/a.rs", "src/b.rs", "src/n.rs", "ui/c.slint", "crates/rmail-core/win.rs",
                 "crates/renderer-probe/old.rs", "src/x.rs", "crates/rmail-spell/src/z.rs", "lang/es/LC_MESSAGES/rmail.po",
                 ".github/workflows/bad.yml", ".github/workflows/chain.yml", "CLAUDE.md"):
        (WORK / name).write_text("clean\n")
    notices = WORK / "THIRD_PARTY_NOTICES.md"
    notices.write_text("".join(notices.read_text().splitlines(keepends=True)[3:]))
    assert run("platforms", "microsoft", FL.lower()) == (0, []), run("platforms", "microsoft", FL.lower())
    shutil.rmtree(WORK)
    print("ok")


main()
