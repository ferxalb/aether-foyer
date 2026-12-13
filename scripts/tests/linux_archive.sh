#!/bin/sh
# Exercise the extracted package, both before signing and after verifying a download.
set -eu
. "$(dirname "$0")/../release/lib.sh"
[ "$#" -eq 2 ] || fail 'Usage: linux_archive.sh TAG DIST'
valid_tag "$1" || fail 'Invalid Linux package tag.'
name="foyer-$1-linux-x86_64"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
tar -xzf "$2/$name.tar.gz" -C "$stage"
app="$stage/$name"
for file in LICENSE NOTICE THIRD_PARTY_NOTICES.md licenses/Geist-OFL.txt licenses/OpenMono-OFL.txt licenses/Hugeicons-LICENSE.md headless.sh installation.md; do
    [ -s "$app/share/$file" ] || fail "Linux package missing $file"
done
cmp "$app/share/foyer.pub" "$(repo_root "$0")/foyer.pub"
[ "$("$app/bin/aether-foyer" --version)" = "aether-foyer ${1#v}" ] || fail 'Unexpected Linux package version.'
