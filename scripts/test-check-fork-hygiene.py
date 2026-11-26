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
FILES = {
    "src/a.rs": f'#[cfg(target_os = "{WIN}")]\n',
    "src/b.rs": "Provider::Microsoft\n",
    "ui/c.slint": '@tr("Flectar Mail")\n',
    "ui/d.slint": '@tr("rmail is based on Flectar Mail. Flectar does not produce or support rmail.")\n',
    "patches/x.patch": f'target_os = "{WIN}"\n',
    "crates/vello/v.rs": f'target_os = "{WIN}"\n',
    "crates/rmail-core/ok.rs": "fn main() {}\n",
    "crates/rmail-core/win.rs": f"cfg!({WIN})\n",
    "crates/flectar-mail-core/old.rs": "Provider::Microsoft\n",
    "crates/rmail-core/src/db/migrations/043.sql": "-- OneDrive\n",
    "scripts/check-fork-hygiene.py": "Provider::Microsoft\n",
    "src/x.rs": "// based on Flectar Mail\n",
    "ui/e.slint": '@tr("rmail основан на Flectar Mail")\n',
    "crates/flectar-mail-core/src/z.rs": "// Flectar\n",
    "LICENSE": "Flectar\n",
    "lang/es/LC_MESSAGES/rmail.po": (
        'msgid "rmail is based on Flectar Mail. Flectar does not produce or support rmail."\n'
        'msgstr "rmail se basa en Flectar Mail. Flectar no produce ni da soporte a rmail."\n'
        "\n"
        'msgid "Unrelated"\n'
        'msgstr "Flectar sin relacion"\n'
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

    assert run("platforms") == (1, ["crates/rmail-core/win.rs:1", "src/a.rs:1"]), run("platforms")
    assert run("microsoft") == (1, ["crates/flectar-mail-core/old.rs:1", "src/b.rs:1"]), run("microsoft")
    assert run("flectar") == (
        1,
        ["crates/flectar-mail-core/src/z.rs:1", "lang/es/LC_MESSAGES/rmail.po:5", "src/x.rs:1", "ui/c.slint:1"],
    ), run("flectar")
    # multiple --check combine
    assert run("platforms", "microsoft")[0] == 1

    for name in ("src/a.rs", "src/b.rs", "ui/c.slint", "crates/rmail-core/win.rs",
                 "crates/flectar-mail-core/old.rs", "src/x.rs", "crates/flectar-mail-core/src/z.rs", "lang/es/LC_MESSAGES/rmail.po"):
        (WORK / name).write_text("clean\n")
    assert run("platforms", "microsoft", "flectar") == (0, []), run("platforms", "microsoft", "flectar")
    shutil.rmtree(WORK)
    print("ok")


main()
