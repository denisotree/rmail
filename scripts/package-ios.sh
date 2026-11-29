#!/usr/bin/env bash
# Build the iOS app. Without a flag, build an unsigned archive to check pull
# requests; nothing is published. With --testflight, sign it with the App Store
# Connect key and upload it to TestFlight.
set -euo pipefail

output_dir=""
testflight=0
for argument in "$@"; do
  case "$argument" in
    --testflight) testflight=1 ;;
    -*) printf 'Unknown option: %s\nUsage: package-ios.sh <output_dir> [--testflight]\n' "$argument" >&2; exit 2 ;;
    *) output_dir="${output_dir:-$argument}" ;;
  esac
done
: "${output_dir:?output directory is required}"
project_dir="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
mkdir -p "$output_dir"
output_dir="$(CDPATH='' cd -- "$output_dir" && pwd)"

if ((testflight)); then
  for name in RMAIL_APPLE_TEAM_ID RMAIL_ASC_KEY_PATH RMAIL_ASC_KEY_ID RMAIL_ASC_ISSUER; do
    if [[ -z "${!name:-}" ]]; then
      printf '%s must be set for --testflight.\n' "$name" >&2
      exit 1
    fi
  done
  if [[ ! -f "$RMAIL_ASC_KEY_PATH" ]]; then
    printf 'RMAIL_ASC_KEY_PATH does not name a file: %s\n' "$RMAIL_ASC_KEY_PATH" >&2
    exit 1
  fi
fi

version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$project_dir/Cargo.toml" | head -1)"
# CFBundleShortVersionString takes only numbers, so prereleases share it.
# CFBundleVersion follows the Android version sequence (alpha < beta < rc <
# release), so TestFlight sees every build as newer than the last.
short_version="${version%%-*}"
build_version="$(python3 "$project_dir/scripts/android-version-code.py" "$version")"

xcodegen generate --spec "$project_dir/platform/ios/project.yml"
archive="$output_dir/Rmail.xcarchive"
rm -rf "$archive"

if ((testflight)); then
  # Xcode creates and downloads the certificate and profile with the API key.
  signing=(
    -allowProvisioningUpdates
    -authenticationKeyPath "$RMAIL_ASC_KEY_PATH"
    -authenticationKeyID "$RMAIL_ASC_KEY_ID"
    -authenticationKeyIssuerID "$RMAIL_ASC_ISSUER"
  )
  xcodebuild \
    -project "$project_dir/platform/ios/Rmail.xcodeproj" \
    -scheme Rmail \
    -configuration Release \
    -sdk iphoneos \
    -destination 'generic/platform=iOS' \
    -archivePath "$archive" \
    DEVELOPMENT_TEAM="$RMAIL_APPLE_TEAM_ID" \
    CODE_SIGN_STYLE=Automatic \
    MARKETING_VERSION="$short_version" \
    CURRENT_PROJECT_VERSION="$build_version" \
    "${signing[@]}" \
    archive

  # The team is not committed: add it to a copy of the export options.
  options="$output_dir/ExportOptions.plist"
  cp "$project_dir/platform/ios/ExportOptions.plist" "$options"
  plutil -insert teamID -string "$RMAIL_APPLE_TEAM_ID" "$options"
  # Sign a local IPA with the API key. xcodebuild's own upload
  # (destination=upload) fails on Xcode 26 with "Account credentials have
  # expired" although the same key signs, so altool uploads the IPA instead.
  export_dir="$output_dir/export"
  rm -rf "$export_dir"
  xcodebuild -exportArchive \
    -archivePath "$archive" \
    -exportOptionsPlist "$options" \
    -exportPath "$export_dir" \
    "${signing[@]}"
  ipa="$export_dir/Rmail.ipa"
  if [[ ! -f "$ipa" ]]; then
    printf 'The export left no %s.\n' "$ipa" >&2
    exit 1
  fi
  # altool reads the key as private_keys/AuthKey_<id>.p8 under its working
  # directory; stage a copy there only for the upload.
  staging="$output_dir/asc-key"
  rm -rf "$staging"
  trap 'rm -rf "$staging"' EXIT
  mkdir -m 700 "$staging" "$staging/private_keys"
  (umask 077; cp "$RMAIL_ASC_KEY_PATH" "$staging/private_keys/AuthKey_$RMAIL_ASC_KEY_ID.p8")
  (cd "$staging" && xcrun altool --upload-app -f "$ipa" -t ios \
    --apiKey "$RMAIL_ASC_KEY_ID" --apiIssuer "$RMAIL_ASC_ISSUER")
  printf 'Uploaded %s (build %s) to TestFlight.\n' "$version" "$build_version"
  exit 0
fi

xcodebuild \
  -project "$project_dir/platform/ios/Rmail.xcodeproj" \
  -scheme Rmail \
  -configuration Release \
  -sdk iphoneos \
  -destination 'generic/platform=iOS' \
  -archivePath "$archive" \
  CODE_SIGNING_ALLOWED=NO \
  MARKETING_VERSION="$short_version" \
  CURRENT_PROJECT_VERSION="$build_version" \
  archive

app="$archive/Products/Applications/Rmail.app"
for code in "$app" "$app"/Frameworks/*.framework; do
  if codesign --display "$code" 2>/dev/null; then
    printf '%s is signed; the check build must be unsigned.\n' "$code" >&2
    exit 1
  fi
done
printf 'Built unsigned %s (%s, build %s)\n' "$archive" "$version" "$build_version"
