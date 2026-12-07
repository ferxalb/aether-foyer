#!/bin/sh
# Download a really published disk image, mount it and run the native executable.
# Usage: published_dmg.sh [vX.Y.Z]   (empty selects the latest release; needs GH_REPO and GH_TOKEN)
set -eu
: "${GH_REPO:?Set GH_REPO to owner/repository}"
tag=${1:-}
[ -n "$tag" ] || tag=$(gh release view --json tagName --jq .tagName)
work=$(mktemp -d)
mnt=$work/mnt
trap 'hdiutil detach -quiet "$mnt" 2>/dev/null; rm -rf "$work"' EXIT
gh release download "$tag" --pattern "foyer-$tag-macos-universal.dmg" --dir "$work"
mkdir "$mnt"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mnt" "$work/foyer-$tag-macos-universal.dmg"
app=$mnt/Foyer.app
codesign --verify --deep --strict "$app" || { echo 'The app in the image does not verify.' >&2; exit 1; }
[ "$("$app/Contents/MacOS/aether-foyer" --version)" = "aether-foyer ${tag#v}" ] || { echo 'Executable reports the wrong version.' >&2; exit 1; }
echo "Published disk image verified: $tag"
