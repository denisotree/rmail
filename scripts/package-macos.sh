#!/usr/bin/env bash
set -euo pipefail
trap 'status=$?; printf "macOS packaging failed at line %s: %s\n" "$LINENO" "$BASH_COMMAND" >&2; exit "$status"' ERR

project_dir="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
binary_path="${1:-$project_dir/target/release/rmail}"
output_dir="${2:-$project_dir/target/macos}"
architecture="${3:-$(uname -m)}"
case "$architecture" in
  arm64|aarch64)
    asset_architecture="arm64"
    pdfium_target="mac-arm64"
    ;;
  x64|x86_64|amd64)
    asset_architecture="x64"
    pdfium_target="mac-x64"
    ;;
  *)
    printf 'Unsupported macOS architecture: %s\n' "$architecture" >&2
    exit 1
    ;;
esac
# A Developer ID identity signs for distribution; without one the app is signed
# ad hoc (pull requests, local builds). Notarization needs all three App Store
# Connect API settings and a Developer ID identity, so a half-set group is an
# error rather than a silent downgrade to an unnotarized release.
sign_identity="${RMAIL_MACOS_SIGN_IDENTITY:-}"
notary_key_path="${RMAIL_ASC_KEY_PATH:-}"
notary_key_id="${RMAIL_ASC_KEY_ID:-}"
notary_issuer="${RMAIL_ASC_ISSUER:-}"
notary_set=0
notary_missing=""
for name in RMAIL_ASC_KEY_PATH RMAIL_ASC_KEY_ID RMAIL_ASC_ISSUER; do
  if [[ -n "$(printenv "$name")" ]]; then
    notary_set=$((notary_set + 1))
  else
    notary_missing="$notary_missing $name"
  fi
done
notarize=0
if ((notary_set == 3)); then
  if [[ -z "$sign_identity" ]]; then
    printf 'Notarization needs RMAIL_MACOS_SIGN_IDENTITY: an ad-hoc signature cannot be notarized.\n' >&2
    exit 1
  fi
  if [[ ! -f "$notary_key_path" ]]; then
    printf 'RMAIL_ASC_KEY_PATH does not name a file: %s\n' "$notary_key_path" >&2
    exit 1
  fi
  notarize=1
elif ((notary_set > 0)); then
  printf 'Notarization settings are incomplete; also set:%s\n' "$notary_missing" >&2
  exit 1
elif [[ -n "$sign_identity" ]]; then
  printf 'Skipping notarization: RMAIL_ASC_KEY_PATH, RMAIL_ASC_KEY_ID and RMAIL_ASC_ISSUER are not set.\n'
fi

# Submits an archive to Apple and waits. notarytool exits 0 for a rejected
# submission too, so the status decides. On a rejection the notary log says why.
notarize_and_wait() {
  local output status=0 id
  output="$(xcrun notarytool submit "$1" --key "$notary_key_path" \
    --key-id "$notary_key_id" --issuer "$notary_issuer" --wait 2>&1)" || status=$?
  if ((status == 0)) && grep -Eq '^[[:space:]]*status: Accepted' <<<"$output"; then
    printf '%s\n' "$output"
    return 0
  fi
  printf '%s\n' "$output" >&2
  id="$(sed -n 's/^[[:space:]]*id: \([0-9a-fA-F-]*\)$/\1/p' <<<"$output" | head -1)"
  if [[ -n "$id" ]]; then
    xcrun notarytool log "$id" --key "$notary_key_path" --key-id "$notary_key_id" \
      --issuer "$notary_issuer" >&2 || true
  fi
  if ((status != 0)); then
    printf 'notarytool failed (exit %s) for %s\n' "$status" "$1" >&2
  else
    printf 'Notarization was not accepted for %s\n' "$1" >&2
  fi
  return 1
}

app_dir="$output_dir/rmail.app"
archive_path="$output_dir/rmail-macos-$asset_architecture"

if [[ ! -x "$binary_path" ]]; then
  printf 'Missing release binary: %s\n' "$binary_path" >&2
  exit 1
fi

rm -rf "$app_dir"
mkdir -p \
  "$app_dir/Contents/MacOS" \
  "$app_dir/Contents/Frameworks" \
  "$app_dir/Contents/Library/LaunchAgents" \
  "$app_dir/Contents/Resources/Licenses/rmail" \
  "$app_dir/Contents/Resources/Licenses/Google Sans Flex" \
  "$app_dir/Contents/Resources/Licenses/Noto Emoji" \
  "$app_dir/Contents/Resources/Licenses/PDFium"
cp "$binary_path" "$app_dir/Contents/MacOS/rmail"
# Registered with Login Items through SMAppService for "Start automatically".
cp "$project_dir/platform/macos/io.github.denisotree.rmail.login.plist" \
  "$app_dir/Contents/Library/LaunchAgents/io.github.denisotree.rmail.login.plist"
plutil -lint "$app_dir/Contents/Library/LaunchAgents/io.github.denisotree.rmail.login.plist"

python3 "$project_dir/scripts/stage-pdfium.py" \
  "$pdfium_target" "$app_dir/Contents/Frameworks" \
  --licenses-destination "$app_dir/Contents/Resources/Licenses/PDFium"
chmod 0755 "$app_dir/Contents/Frameworks/libpdfium.dylib"

# Every size follows Apple's macOS icon grid (resources/app-icon/generate.py),
# so the Dock shows the icon at the size of other apps' icons.
iconutil -c icns "$project_dir/resources/app-icon/rmail.iconset" \
  -o "$app_dir/Contents/Resources/Rmail.icns"

cp "$project_dir/LICENSE" "$app_dir/Contents/Resources/Licenses/rmail/LICENSE"
cp -R "$project_dir/LICENSES" "$app_dir/Contents/Resources/Licenses/rmail/LICENSES"
cp "$project_dir/THIRD_PARTY_NOTICES.md" \
  "$app_dir/Contents/Resources/Licenses/rmail/THIRD_PARTY_NOTICES.md"
cp "$project_dir/resources/fonts/google-sans-flex/OFL.txt" \
  "$app_dir/Contents/Resources/Licenses/Google Sans Flex/OFL.txt"
cp "$project_dir/resources/fonts/google-sans-flex/README.md" \
  "$app_dir/Contents/Resources/Licenses/Google Sans Flex/README.md"
cp "$project_dir/resources/fonts/noto-emoji/OFL.txt" \
  "$app_dir/Contents/Resources/Licenses/Noto Emoji/OFL.txt"
cp "$project_dir/resources/fonts/noto-emoji/README.md" \
  "$app_dir/Contents/Resources/Licenses/Noto Emoji/README.md"

version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$project_dir/Cargo.toml" | head -1)"
# CFBundleShortVersionString takes only numbers, so prereleases share it.
# CFBundleVersion follows the Android version sequence (alpha < beta < rc <
# release), as on iOS, so every build is newer than the last.
native_version="${version%%-*}"
build_version="$(python3 "$project_dir/scripts/android-version-code.py" "$version")"
sed \
  -e "s/@VERSION@/$native_version/g" \
  -e "s/@BUILD_VERSION@/$build_version/g" \
  "$project_dir/platform/macos/Info.plist.in" > "$app_dir/Contents/Info.plist"

# Sign nested code before the containing app. Without a Developer ID identity
# the signatures are ad hoc; with one they carry a secure timestamp, which
# notarization requires.
# The hardened runtime ignores DYLD_ variables, so other programs can't load
# code into the app to read its keychain items. Its library validation allows
# the PDFium library that the PDF worker loads with dlopen()
# (src/pdf_preview.rs) only when the same Team ID signs both. A Developer ID
# build signs both with one identity, so it keeps library validation. Ad-hoc
# signatures have no Team ID, so an ad-hoc build's entitlements turn that one
# check off; Gatekeeper then still rejects any library or rpath load command
# that points outside the app and the system.
entitlements="$project_dir/platform/macos/rmail.entitlements"
plutil -lint "$entitlements"
if [[ -n "$sign_identity" ]]; then
  codesign --force --timestamp --options runtime --sign "$sign_identity" \
    "$app_dir/Contents/Frameworks/libpdfium.dylib"
  codesign --force --timestamp --options runtime --sign "$sign_identity" "$app_dir"
else
  codesign --force --sign - "$app_dir/Contents/Frameworks/libpdfium.dylib"
  codesign --force --options runtime --entitlements "$entitlements" --sign - "$app_dir"
fi
signature="$(codesign --display --verbose=2 "$app_dir" 2>&1)"
runtime_flag='flags=0x[0-9a-f]+\([a-z,-]*runtime'
if [[ ! "$signature" =~ $runtime_flag ]]; then
  printf 'The app is not signed with the hardened runtime:\n%s\n' "$signature" >&2
  exit 1
fi
# The PDF preview test runs the signed app, so it also shows that the
# hardened runtime still lets the worker load PDFium.
python3 "$project_dir/scripts/test-pdf-preview.py" "$app_dir/Contents/MacOS/rmail"

mkdir -p "$output_dir"
ditto -c -k --sequesterRsrc --keepParent "$app_dir" "$archive_path.zip"
if ((notarize)); then
  notarize_and_wait "$archive_path.zip"
  xcrun stapler staple "$app_dir"
  # The download carries the stapled ticket, so it works offline.
  ditto -c -k --sequesterRsrc --keepParent "$app_dir" "$archive_path.zip"
fi
printf 'Built %s\n' "$archive_path.zip"

# Use a separate source folder so the disk image contains only the app and the
# usual Applications shortcut, not the ZIP or a previous disk image.
staging="$output_dir/dmg-staging"
rm -rf "$staging"
mkdir -p "$staging"
ditto "$app_dir" "$staging/rmail.app"
ln -s /Applications "$staging/Applications"
hdiutil create -volname "rmail" -srcfolder "$staging" -ov -format UDZO \
  "$archive_path.dmg"
hdiutil verify "$archive_path.dmg"
codesign --verify --deep --strict "$app_dir"
rm -rf "$staging"
if [[ -n "$sign_identity" ]]; then
  codesign --timestamp --sign "$sign_identity" "$archive_path.dmg"
fi
if ((notarize)); then
  notarize_and_wait "$archive_path.dmg"
  xcrun stapler staple "$archive_path.dmg"
  xcrun stapler validate "$archive_path.dmg"
  xcrun stapler validate "$app_dir"
  spctl --assess --type open --context context:primary-signature -v "$archive_path.dmg"
  spctl --assess --type execute -v "$app_dir"
fi
printf 'Built %s\n' "$archive_path.dmg"
