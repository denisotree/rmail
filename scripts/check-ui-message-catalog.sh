#!/usr/bin/env bash
set -euo pipefail

repo_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
mkdir -p "$repo_root/.tmp"
work_dir=$(mktemp -d "$repo_root/.tmp/ui-message-catalog.XXXXXX")
trap 'rm -rf -- "$work_dir"' EXIT
raw_keys="$work_dir/raw"
source_keys="$work_dir/source"
catalog_keys="$work_dir/catalog"
missing_keys="$work_dir/missing"

find "$repo_root/src" -type f -name '*.rs' -print0 \
  | xargs -0 perl -0777 -ne '
      while (/UiMessage::(?:plain|detail|arguments|three_arguments)\(\s*"((?:\\.|[^"\\])*)"/g) {
          print "$1\n";
      }
    ' >"$raw_keys"

constructor_count=$(
  rg --no-filename -o \
    'UiMessage::(?:plain|detail|arguments|three_arguments)\(' \
    "$repo_root/src" --glob '*.rs' \
    | wc -l
)
literal_count=$(wc -l <"$raw_keys")
if [[ $constructor_count -ne $literal_count ]]; then
  echo "Every UiMessage constructor must receive a string-literal catalog key." >&2
  exit 1
fi

sort -u "$raw_keys" >"$source_keys"
perl -ne '
    while (/if \(key == "((?:\\.|[^"\\])*)"\)/g) {
        print "$1\n";
    }
  ' "$repo_root/ui/app.slint" \
  | sort -u >"$catalog_keys"

comm -23 "$source_keys" "$catalog_keys" >"$missing_keys"
if [[ -s $missing_keys ]]; then
  echo "UiMessage keys missing from the Slint translation dispatcher:" >&2
  sed 's/^/  /' "$missing_keys" >&2
  exit 1
fi
