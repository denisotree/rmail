#!/usr/bin/env bash
# A relocatable tarball: rmail/{bin,lib/rmail,share}. The executable finds
# PDFium at <exe>/../lib/rmail/ (src/pdf_preview.rs), so the tree runs from
# wherever it is unpacked, and distribution packages (the AUR's rmail-bin)
# can copy it into /usr.
set -euo pipefail

project_dir="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
build_dir="$project_dir/target/tarball"
package_root="$build_dir/rmail"
executable="$project_dir/target/release/rmail"
version="$(sed -n '/^\[package\]$/,/^\[/s/^version = "\([^"]*\)"/\1/p' "$project_dir/Cargo.toml" | head -n 1)"

if [[ -z "$version" ]]; then
  printf 'Could not read the package version from Cargo.toml.\n' >&2
  exit 1
fi

# A release build takes the source commit's time from SOURCE_DATE_EPOCH, which
# the workflow sets; a local build without it uses the current time.
if [[ -z "${SOURCE_DATE_EPOCH:-}" && ( "${CI:-}" == true || -n "${GITHUB_ACTIONS:-}" ) ]]; then
  printf 'SOURCE_DATE_EPOCH must be set in CI, or the tarball is not reproducible.\n' >&2
  exit 1
fi
epoch="${SOURCE_DATE_EPOCH:-$(date +%s)}"

app_features="${RMAIL_APP_FEATURES:-}"
build_args=(--locked --bin rmail --manifest-path "$project_dir/Cargo.toml" --release --no-default-features --features remote-content,gpu-renderer)
if [[ -n "$app_features" ]]; then
  build_args+=(--features "$app_features")
fi
if [[ "${RMAIL_SKIP_BUILD:-0}" == "1" ]]; then
  if [[ ! -x "$executable" ]]; then
    printf 'RMAIL_SKIP_BUILD=1 requires an existing release executable.\n' >&2
    exit 1
  fi
else
  cargo build "${build_args[@]}"
fi
architecture="$(python3 "$project_dir/scripts/linux-elf.py" arch "$executable")"
read -r machine deb_architecture pdfium_target <<<"$architecture"
case "$machine" in
  x86_64) download_architecture=x64 ;;
  aarch64) download_architecture=arm64 ;;
  *)
    printf 'Unsupported architecture: %s\n' "$machine" >&2
    exit 1
    ;;
esac
output_path="$build_dir/rmail-${version}-linux-${download_architecture}.tar.gz"

rm -rf "$build_dir"
mkdir -p "$package_root/bin" "$package_root/lib/rmail" \
  "$package_root/share/applications" "$package_root/share/metainfo" \
  "$package_root/share/icons/hicolor/512x512/apps" \
  "$package_root/share/icons/hicolor/scalable/apps" \
  "$package_root/share/licenses/rmail/google-sans-flex"

install -m755 "$executable" "$package_root/bin/rmail"
python3 "$project_dir/scripts/stage-pdfium.py" "$pdfium_target" "$package_root/lib/rmail"
chmod 755 "$package_root/lib/rmail/libpdfium.so"
python3 "$project_dir/scripts/test-pdf-preview.py" "$package_root/bin/rmail"
python3 "$project_dir/scripts/linux-elf.py" verify "$package_root"

# Desktop keys for the AppImage have no place in an unpacked tree.
python3 "$project_dir/scripts/stage-linux-metadata.py" --flatpak "$build_dir/metadata" >/dev/null
install -m644 "$build_dir/metadata/usr/share/applications/io.github.denisotree.rmail.desktop" \
  "$package_root/share/applications/io.github.denisotree.rmail.desktop"
install -m644 "$build_dir/metadata/usr/share/metainfo/io.github.denisotree.rmail.metainfo.xml" \
  "$package_root/share/metainfo/io.github.denisotree.rmail.metainfo.xml"
install -m644 "$project_dir/resources/app-icon/rmail-masked-512.png" \
  "$package_root/share/icons/hicolor/512x512/apps/io.github.denisotree.rmail.png"
install -m644 "$project_dir/resources/app-icon/rmail-masked.svg" \
  "$package_root/share/icons/hicolor/scalable/apps/io.github.denisotree.rmail.svg"
install -m644 "$project_dir/LICENSE" "$package_root/share/licenses/rmail/LICENSE"
cp -R "$project_dir/LICENSES" "$package_root/share/licenses/rmail/LICENSES"
install -m644 "$project_dir/THIRD_PARTY_NOTICES.md" "$package_root/share/licenses/rmail/THIRD_PARTY_NOTICES.md"
install -m644 "$project_dir/resources/fonts/google-sans-flex/OFL.txt" \
  "$package_root/share/licenses/rmail/google-sans-flex/OFL.txt"
install -m644 "$project_dir/resources/fonts/google-sans-flex/README.md" \
  "$package_root/share/licenses/rmail/google-sans-flex/README.md"

# The same inputs give the same bytes: sorted names, root ownership, the source
# commit's timestamp, and no name or time in the gzip header. Python's tarfile
# does this without GNU tar's options, which macOS lacks.
python3 - "$build_dir" "$output_path" "$epoch" <<'PY'
import gzip
import os
import sys
import tarfile
from pathlib import Path

build_dir, output, epoch = Path(sys.argv[1]), Path(sys.argv[2]), int(sys.argv[3])


def normalize(info):
    info.uid = info.gid = 0
    info.uname = info.gname = ""
    info.mtime = epoch
    info.mode = 0o755 if info.isdir() or info.mode & 0o111 else 0o644
    return info


with output.open("wb") as raw, gzip.GzipFile(fileobj=raw, mode="wb", mtime=0, filename="") as zipped:
    with tarfile.open(fileobj=zipped, mode="w", format=tarfile.PAX_FORMAT) as archive:
        archive.add(build_dir / "rmail", arcname="rmail", recursive=False, filter=normalize)
        for directory, names, files in os.walk(build_dir / "rmail"):
            names.sort()
            for name in [*names, *sorted(files)]:
                path = Path(directory, name)
                archive.add(path, arcname=str(Path("rmail") / path.relative_to(build_dir / "rmail")),
                            recursive=False, filter=normalize)
PY
rm -rf "$package_root" "$build_dir/metadata"
printf 'Built %s\n' "$output_path"
