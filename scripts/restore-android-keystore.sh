#!/usr/bin/env bash
# Materialize the shared release secret on an ephemeral Actions runner.
set -euo pipefail
project_dir="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"

if [[ -z "${RMAIL_ANDROID_KEYSTORE_BASE64:-}" ]]; then
  printf 'RMAIL_ANDROID_KEYSTORE_BASE64 is required in the android-release environment. Restore the original app signing key.\n' >&2
  exit 1
fi
: "${RUNNER_TEMP:?RUNNER_TEMP is required}"
: "${GITHUB_ENV:?GITHUB_ENV is required}"
umask 077
# BSD mktemp needs the X's last, so the suffix is added afterwards.
# system-temp-ok: a signing key stays out of the checkout, in the runner's own directory.
keystore="$(mktemp "$RUNNER_TEMP/rmail-app-signing.XXXXXX")"
mv "$keystore" "$keystore.keystore"
keystore="$keystore.keystore"
trap 'rm -f "$keystore"' EXIT
printf '%s' "$RMAIL_ANDROID_KEYSTORE_BASE64" | base64 --decode > "$keystore"
export RMAIL_ANDROID_KEYSTORE="$keystore"
bash "$project_dir/scripts/verify-android-keystore.sh"
printf 'RMAIL_ANDROID_KEYSTORE=%s\n' "$keystore" >> "$GITHUB_ENV"
trap - EXIT
