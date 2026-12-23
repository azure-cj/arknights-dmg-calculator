#!/usr/bin/env bash
# Publishes an APK as the "android-latest" pre-release, with the page written
# in notes.md. usage: publish.sh <file.apk>     (publish.sh <file.apk> print: only prints the page)
set -euo pipefail
apk=$1
size="$(( ($(stat -c %s "$apk") + 524288) / 1048576 )) MB"
page=$(cat "$(dirname "$0")/notes.md")
page=${page//@REPO@/"$GITHUB_REPOSITORY"}
page=${page//@SHA@/"$GITHUB_SHA"}
page=${page//@SHORT@/"${GITHUB_SHA::7}"}
page=${page//@SIZE@/"$size"}
page=${page//@CHANGE@/"$(git log -1 --format=%s "$GITHUB_SHA")"}
if [ "${2:-}" = print ]; then
  printf '%s\n' "$page"
  exit
fi
gh release delete android-latest --cleanup-tag --yes || true
printf '%s\n' "$page" | gh release create android-latest "$apk" \
  --prerelease --target "$GITHUB_SHA" --title "Live DPS for Android (test build)" --notes-file -
