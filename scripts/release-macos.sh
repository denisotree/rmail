#!/usr/bin/env bash
# Build the macOS downloads of a release on this Mac, for when GitHub has no
# macOS machine to give ("The job was not acquired by Runner").
#
#   scripts/release-macos.sh <arm64|x64> <tag or commit> [--upload]
#
# Apple silicon (arm64) and Intel (x64) are built apart, as on GitHub, so one
# that fails doesn't hold back the other. It builds the sources of that commit,
# whatever is checked out, signs and notarizes them as the `macos` job of
# native-platforms.yml does, and leaves them in .tmp/release-macos/<version>/files.
# With --upload it also puts them in a draft release of the tag, where
# finish-release.yml takes them from. See docs/release-macos.md.
set -euo pipefail

repo=denisotree/rmail
cd "$(dirname -- "$0")/.."
usage='usage: scripts/release-macos.sh <arm64|x64> <tag or commit> [--upload]'
architecture="${1:?$usage}"
ref="${2:?$usage}"
case "$architecture" in
  arm64) target=aarch64-apple-darwin ;;
  x64) target=x86_64-apple-darwin ;;
  *) printf '%s\n' "$usage" >&2; exit 2 ;;
esac
upload=0
case "$#:${3:-}" in
  2:) ;;
  3:--upload) upload=1 ;;
  *) printf '%s\n' "$usage" >&2; exit 2 ;;
esac
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

[[ "$(uname -sm)" == "Darwin arm64" ]] || die "this needs an Apple silicon Mac"
[[ "$architecture" == arm64 ]] || arch -x86_64 /usr/bin/true 2>/dev/null \
  || die "Rosetta is missing: the Intel app is started to check it"
# Never an unsigned or unnotarized release.
for name in RMAIL_MACOS_SIGN_IDENTITY RMAIL_ASC_KEY_PATH RMAIL_ASC_KEY_ID RMAIL_ASC_ISSUER; do
  [[ -n "$(printenv "$name")" ]] || die "$name is not set"
done
commit="$(git rev-parse -q --verify "$ref^{commit}")" || die "there is no $ref here"

# The same app keys as on GitHub, from the environment or .env.
for name in RMAIL_GOOGLE_DESKTOP_CLIENT_ID RMAIL_GOOGLE_DESKTOP_CLIENT_SECRET; do
  if [[ -z "$(printenv "$name")" && -f .env ]]; then
    value="$(sed -n "s/^$name=//p" .env | tail -1)"
    value="${value#[\"\']}"
    export "$name=${value%[\"\']}"
  fi
  [[ -n "$(printenv "$name")" ]] || die "$name is in neither the environment nor .env"
done

require_open_release() {
  local draft
  if draft="$(gh release view "$tag" -R "$repo" --json isDraft --jq .isDraft 2>/dev/null)"; then
    [[ "$draft" == true ]] || die "$tag is already published: its files stay as they are"
  fi
}

version="$(git show "$commit:Cargo.toml" | sed -n 's/^version = "\([^"]*\)"/\1/p' | head -1)"
tag="v$version"
if ((upload)); then
  [[ "$ref" == "$tag" ]] || die "$ref is not the tag of version $version"
  pushed="$(gh api "repos/$repo/commits/$tag" --jq .sha)" || die "GitHub has no tag $tag"
  [[ "$pushed" == "$commit" ]] || die "$tag is $commit here and $pushed on GitHub"
  require_open_release
fi

mkdir -p ./.tmp/release-macos
root="$PWD"
cd ./.tmp/release-macos
scratch="$PWD"
work="$scratch/$version/$architecture"
files="$scratch/$version/files"
name="rmail-macos-$architecture"
# A build that stopped goes on where it was, as long as the commit is the same.
if [[ "$(cat "$work/commit" 2>/dev/null)" != "$commit" ]]; then
  rm -rf "$work"
  mkdir -p "$work/src" "$work/out"
  git -C "$root" archive "$commit" | tar -xm -C "$work/src"
  printf '%s\n' "$commit" > "$work/commit"
fi

if [[ ! -f "$work/done" ]]; then
  # As in native-platforms.yml.
  export MACOSX_DEPLOYMENT_TARGET=14.0 RMAIL_UPDATE_CHECKS=github CARGO_INCREMENTAL=0
  export TMPDIR="$scratch"
  cd "$work/src"
  rustup target add --toolchain stable "$target"
  cargo +stable build --locked --release --no-default-features \
    --features remote-content,gpu-renderer --bin rmail \
    --target "$target" --target-dir "$work/target" -j "${RMAIL_RELEASE_JOBS:-5}"
  package=(bash scripts/package-macos.sh "$work/target/$target/release/rmail" "$work/out" "$architecture")
  if ! "${package[@]}"; then
    # Rosetta translates the whole Intel app at its first start, which can
    # outlast the time the PDF check gives it. The second start is quick.
    [[ "$architecture" == x64 ]] || die "packaging failed"
    printf 'Packaging again, now that Rosetta has translated the app.\n'
    "${package[@]}"
  fi
  mkdir -p "$files"
  cp "$work/out/$name.zip" "$work/out/$name.dmg" "$files/"
  touch "$work/done"
fi
cd "$root"
printf 'Built %s for %s from %s:\n' "$version" "$architecture" "$commit"
(cd "$files" && shasum -a 256 -- "$name".*)

if ((!upload)); then
  printf 'Nothing was sent. The files are in %s\n' "$files"
  exit 0
fi
require_open_release
gh release view "$tag" -R "$repo" >/dev/null 2>&1 \
  || gh release create "$tag" -R "$repo" --verify-tag --draft --title "rmail $version" \
    --notes "The macOS files wait here for finish-release.yml."
gh release upload "$tag" -R "$repo" --clobber "$files/$name.zip" "$files/$name.dmg"
printf 'The draft of %s holds %s. With both architectures there, finish-release.yml is next.\n' "$tag" "$name"
