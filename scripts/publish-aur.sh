#!/usr/bin/env bash
# Publish rmail-bin to the AUR from the author's machine, with the SSH key
# already registered there. The key never goes into GitHub, and CI only
# verifies the package (the `aur` job of native-platforms.yml).
#
#   scripts/publish-aur.sh <version>     e.g. 0.1.0-alpha.7, after the release exists
set -euo pipefail

project_dir="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
version="${1:?usage: scripts/publish-aur.sh <version>}"
repo=denisotree/rmail
asset="rmail-${version}-linux-x64.tar.gz"
work="$project_dir/.tmp/aur-rmail-bin"
download="$project_dir/.tmp/aur-download"
staged="$project_dir/.tmp/aur-render"

# Refuse a version Cargo.toml or the metainfo does not name, and a malformed one.
python3 "$project_dir/scripts/render-pkgbuild.py" --check-release "$version"

# Hash the published asset, and render before touching the AUR clone: a version
# whose tarball is not in SHA256SUMS stops here.
rm -rf "$download" "$staged"
mkdir -p "$download"
gh release download "v${version}" --repo "$repo" --pattern SHA256SUMS --dir "$download" --clobber
python3 "$project_dir/scripts/render-pkgbuild.py" --version "$version" \
  --sha256sums "$download/SHA256SUMS" --out "$staged"

if [[ -d "$work/.git" ]]; then
  if [[ -n "$(git -C "$work" status --porcelain)" ]]; then
    printf 'The AUR clone %s has uncommitted changes; commit or discard them first.\n' "$work" >&2
    exit 1
  fi
  git -C "$work" pull --ff-only origin master
elif [[ -e "$work" ]]; then
  printf '%s exists but is not a git clone of rmail-bin.\n' "$work" >&2
  exit 1
else
  git clone ssh://aur@aur.archlinux.org/rmail-bin.git "$work"
fi

cp "$staged/PKGBUILD" "$staged/.SRCINFO" "$work/"
cd "$work"
git add PKGBUILD .SRCINFO
if git diff --cached --quiet; then
  printf 'rmail-bin %s is already in the AUR clone; nothing to publish.\n' "$version"
  exit 0
fi
git commit -m "Update to ${version}"
# The AUR accepts only master.
git push origin HEAD:master
printf 'Published rmail-bin %s: https://aur.archlinux.org/packages/rmail-bin\n' "$version"
