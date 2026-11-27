#!/usr/bin/env bash
set -euo pipefail

repo_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
command -v msgfmt >/dev/null || {
  echo "GNU gettext is required" >&2
  exit 1
}

mkdir -p "$repo_root/.tmp"
work_dir=$(mktemp -d "$repo_root/.tmp/translations.XXXXXX")
trap 'rm -rf -- "$work_dir"' EXIT
cd "$repo_root"

bash scripts/update-translation-template.sh "$work_dir/rmail.pot"
if ! diff -u lang/rmail.pot "$work_dir/rmail.pot"; then
  echo "lang/rmail.pot is out of date; run scripts/update-translation-template.sh." >&2
  exit 1
fi

# The catalogs may lag the template; check-translation-completeness.sh covers
# that for releases. Check only that each one compiles.
for catalog in lang/*/LC_MESSAGES/rmail.po; do
  msgfmt --check --check-header --check-format -o /dev/null "$catalog"
done

bash scripts/check-ui-message-catalog.sh
