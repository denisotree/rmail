#!/usr/bin/env bash
set -euo pipefail

project_dir="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
apk="${1:-}"
android_sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"

if [[ -z "$apk" || ! -f "$apk" ]]; then
  printf 'Usage: %s /absolute/path/to/signed.apk\n' "$0" >&2
  exit 1
fi
if [[ -z "$android_sdk" || ! -d "$android_sdk/build-tools" ]]; then
  printf 'Android SDK build-tools not found. Set ANDROID_HOME.\n' >&2
  exit 1
fi

build_tools="$(find "$android_sdk/build-tools" -mindepth 1 -maxdepth 1 -type d -print | sort -V | tail -n 1)"
apksigner="$build_tools/apksigner"
if [[ ! -x "$apksigner" ]]; then
  printf 'apksigner not found under %s\n' "$build_tools" >&2
  exit 1
fi

signing="$($apksigner verify --print-certs "$apk")"
sha1_line="$(printf '%s\n' "$signing" | python3 "$project_dir/scripts/verify-android-signing.py" sha1)"

google_sha1="$(printf '%s' "$sha1_line" | sed 's/../&:/g; s/:$//' | tr '[:lower:]' '[:upper:]')"

printf 'Package name: io.github.denisotree.rmail\n'
printf 'Google Android OAuth SHA-1: %s\n' "$google_sha1"
