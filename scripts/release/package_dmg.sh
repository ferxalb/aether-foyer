#!/bin/sh
# Wrap the app from the universal archive in a drag-to-Applications disk image in dist/.
# The image holds the same ad-hoc signed bundle as the archive; it is not Developer ID signed.
# Usage: package_dmg.sh vX.Y.Z   (FOYER_ROOT overrides the checkout; dist/ must hold the archive)
set -eu
. "$(dirname "$0")/lib.sh"
[ "$#" -eq 1 ] || fail 'Usage: package_dmg.sh TAG'
tag=$1
valid_tag "$tag" || fail 'Expected a version such as v0.0.2 or v0.0.2-rc.1.'
root=${FOYER_ROOT:-$(repo_root "$0")}
name="foyer-$tag-macos-universal"
archive="$root/dist/$name.tar.gz"
image="$root/dist/$name.dmg"
[ -f "$archive" ] || fail "Run package.sh first: $archive does not exist."
[ ! -e "$image" ] || fail 'Refusing to overwrite an existing disk image.'
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
mkdir "$temp/unpacked" "$temp/volume"
tar -xzf "$archive" -C "$temp/unpacked"
app="$temp/unpacked/$name/Foyer.app"
[ -d "$app" ] || fail 'The archive does not contain Foyer.app.'
codesign --verify --deep --strict "$app"
ditto "$app" "$temp/volume/Foyer.app"
cp "$app/Contents/Resources/LICENSE" "$app/Contents/Resources/NOTICE" "$app/Contents/Resources/THIRD_PARTY_NOTICES.md" "$temp/volume/"
ln -s /Applications "$temp/volume/Applications"
hdiutil create -quiet -volname "Foyer ${tag#v}" -srcfolder "$temp/volume" -fs HFS+ -format UDZO "$image"
hdiutil verify -quiet "$image"
printf '%s\n' "$image"
