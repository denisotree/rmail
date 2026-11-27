#!/usr/bin/env python3
"""Self-test for check-platform-gates.py. Scratch tree lives in <repo>/.tmp/gates."""
import shutil
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SCRIPT = REPO / "scripts" / "check-platform-gates.py"
WORK = REPO / ".tmp" / "gates"

TABLE = 'any(target_os = "macos", target_os = "ios")'
BUILD = f"""cfg_aliases! {{
    mobile: {{ any(target_os = "android", target_os = "ios") }},
    user_notifications: {{ {TABLE} }},
    apple_keys: {{ {TABLE} }},
    core_text: {{ {TABLE} }},
}}
"""
CARGO = f"[target.'cfg({TABLE})'.dependencies]\n"
OS = {"ios": '#[cfg(target_os = "ios")]\n', "linux": '#[cfg(target_os = "linux")]\n',
      "android": '#[cfg(target_os = "android")]\n', "apple": '#[cfg(not(target_vendor = "apple"))]\n'}
FILES = {
    "build.rs": BUILD,
    "Cargo.toml": CARGO,
    "src/ok.rs": "#[cfg(desktop)]\n",
    "src/ios.rs": OS["ios"],
    "src/linux.rs": OS["linux"],
    "src/apple.rs": OS["apple"],
    "tests/apple.rs": OS["apple"],
    "examples/linux.rs": OS["linux"],
    # The platform layer and the build scripts name operating systems on purpose.
    "src/platform/all.rs": "".join(OS.values()),
    "crates/rmail-core/build.rs": "".join(OS.values()),
    # The core is held to the vendor rule and the mobile rule, but may name Linux.
    "crates/rmail-core/src/apple.rs": OS["apple"],
    "crates/rmail-core/src/android.rs": OS["android"],
    "crates/rmail-core/src/linux.rs": OS["linux"],
    "crates/rmail-core/tests/apple.rs": OS["apple"],
    # rmail-spell is scanned for mobile names only.
    "crates/rmail-spell/src/apple.rs": OS["apple"],
    "crates/rmail-spell/src/ios.rs": OS["ios"],
}


def run():
    p = subprocess.run([sys.executable, str(SCRIPT), "--root", str(WORK)], capture_output=True, text=True)
    hits = sorted(l.split(": ", 1)[0] for l in p.stderr.splitlines() if l and not l.startswith((" ", "Platform")))
    return p.returncode, hits


def main():
    shutil.rmtree(WORK, ignore_errors=True)
    for name, text in FILES.items():
        f = WORK / name
        f.parent.mkdir(parents=True, exist_ok=True)
        f.write_text(text)

    expected = [
        "crates/rmail-core/src/android.rs:1",
        "crates/rmail-core/src/apple.rs:1",
        "crates/rmail-core/tests/apple.rs:1",
        "crates/rmail-spell/src/ios.rs:1",
        "examples/linux.rs:1",
        "src/apple.rs:1",
        "src/ios.rs:1",
        "src/linux.rs:1",
        "tests/apple.rs:1",
    ]
    assert run() == (1, expected), run()

    for name in expected:
        (WORK / name.rsplit(":", 1)[0]).write_text("clean\n")
    assert run() == (0, []), run()

    # An alias that stands for the macOS/iOS table must be that table.
    (WORK / "build.rs").write_text(BUILD.replace(f"core_text: {{ {TABLE} }}", 'core_text: { target_vendor = "apple" }'))
    assert run() == (1, ["build.rs"]), run()
    (WORK / "build.rs").write_text(BUILD.replace("    apple_keys", "    other"))
    assert run() == (1, ["build.rs"]), run()
    (WORK / "build.rs").write_text(BUILD)
    (WORK / "Cargo.toml").write_text(CARGO.replace("macos", "tvos"))
    assert run()[0] == 1 and len(run()[1]) == 3, run()

    shutil.rmtree(WORK)
    print("ok")


main()
