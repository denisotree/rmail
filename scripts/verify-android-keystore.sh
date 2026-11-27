#!/usr/bin/env bash
# Check the single app signing identity used by every published Android APK.
set -euo pipefail

project_dir="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
for name in RMAIL_ANDROID_KEYSTORE RMAIL_ANDROID_KEYSTORE_PASSWORD RMAIL_ANDROID_KEY_ALIAS RMAIL_ANDROID_KEY_PASSWORD; do
  if [[ -z "${!name:-}" ]]; then
    printf 'Android signing requires %s. Restore the original app signing key and its credentials; never generate a replacement release key.\n' "$name" >&2
    exit 1
  fi
done
if [[ ! -f "$RMAIL_ANDROID_KEYSTORE" ]]; then
  printf 'The configured Android app signing keystore does not exist.\n' >&2
  exit 1
fi

# keytool silently ignores a different -keypass for PKCS12, while Gradle's
# KeyStore.getKey does not. Reject inconsistent credentials before compilation.
if [[ "$RMAIL_ANDROID_KEYSTORE_PASSWORD" != "$RMAIL_ANDROID_KEY_PASSWORD" ]]; then
  details="$(keytool -list -J-Duser.language=en -J-Duser.country=US \
    -keystore "$RMAIL_ANDROID_KEYSTORE" \
    -storepass:env RMAIL_ANDROID_KEYSTORE_PASSWORD)"
  if [[ "$details" == *"Keystore type: PKCS12"* ]]; then
    printf 'PKCS12 requires matching keystore and private-key passwords.\n' >&2
    exit 1
  fi
fi

expected="$(cat "$project_dir/platform/android/app-signing-certificate.sha256")"
if [[ ! "$expected" =~ ^[0-9a-f]{64}$ ]]; then
  printf 'The pinned Android app signing certificate SHA-256 is invalid.\n' >&2
  exit 1
fi
actual="$(keytool -exportcert -keystore "$RMAIL_ANDROID_KEYSTORE" \
  -alias "$RMAIL_ANDROID_KEY_ALIAS" \
  -storepass:env RMAIL_ANDROID_KEYSTORE_PASSWORD | sha256sum)"
if [[ "${actual%% *}" != "$expected" ]]; then
  printf 'Android signing key differs from the pinned app identity. Every release must use the same key. When setting up the key for the first time, write its fingerprint as docs/release-setup.md section 5 shows; otherwise never replace the fingerprint.\n' >&2
  exit 1
fi
# Exporting a certificate alone also succeeds for certificate-only entries.
# A discarded CSR proves that the private key and its password are usable.
keytool -certreq -keystore "$RMAIL_ANDROID_KEYSTORE" \
  -alias "$RMAIL_ANDROID_KEY_ALIAS" \
  -storepass:env RMAIL_ANDROID_KEYSTORE_PASSWORD \
  -keypass:env RMAIL_ANDROID_KEY_PASSWORD >/dev/null
printf '%s\n' "$expected"
