#!/usr/bin/env bash
# Fast, offline release checks. Does not compile the app or contact GitHub.
set -euo pipefail
project_dir="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
cd "$project_dir"

for command in python3 desktop-file-validate dpkg-deb dpkg-shlibdeps; do
  command -v "$command" >/dev/null || { printf 'Required tool is missing: %s\n' "$command" >&2; exit 1; }
done
appstream="${APPSTREAMCLI:-appstreamcli}"
command -v "$appstream" >/dev/null || { printf 'AppStream validator is missing: %s\n' "$appstream" >&2; exit 1; }

# Python 3.11+ is required by the release scripts (tomllib, hashlib.file_digest).
python3 -c 'import sys; assert sys.version_info >= (3, 11), "Python 3.11+ is required"'
python3 scripts/release-metadata.py "$@"
GITHUB_OUTPUT= python3 scripts/test-release.py
desktop-file-validate resources/io.github.denisotree.rmail.desktop
"$appstream" --version
"$appstream" validate --no-net resources/io.github.denisotree.rmail.metainfo.xml

# Validate the metadata that packaging will embed, as well as its source files.
mkdir -p "$project_dir/.tmp"
metadata_dir="$(mktemp -d "$project_dir/.tmp/release-metadata.XXXXXX")"
trap 'rm -rf "$metadata_dir"' EXIT
for arch in x86_64 aarch64; do
  python3 scripts/stage-linux-metadata.py --arch "$arch" "$metadata_dir/$arch"
  desktop-file-validate "$metadata_dir/$arch/usr/share/applications/io.github.denisotree.rmail.desktop"
  "$appstream" validate --no-net "$metadata_dir/$arch/usr/share/metainfo/io.github.denisotree.rmail.metainfo.xml"
done

python3 - <<'PY'
import ast
import subprocess
from pathlib import Path

for path in Path("scripts").glob("*.sh"):
    subprocess.run(["bash", "-n", str(path)], check=True)
for path in Path("scripts").glob("*.py"):
    ast.parse(path.read_text(), filename=str(path))
print("Release preflight passed; no application build was needed.")
PY
