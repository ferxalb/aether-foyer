#!/bin/sh
# Strict public release gate. The updater-only script also supports partial builds.
set -eu
. "$(dirname "$0")/lib.sh"
[ "$#" -eq 3 ] || fail 'Usage: sign_release.sh TAG KEYFILE DIST'
tag=$1
key=$2
dist=$3
valid_tag "$tag" || fail 'Invalid release tag.'
root=$(repo_root "$0")
pub="$root/foyer.pub"
mac="foyer-$tag-macos-universal"
linux_archive="foyer-$tag-linux-x86_64.tar.gz"
win="foyer-$tag-windows-x86_64"
[ -d "$dist" ] && [ ! -L "$dist" ] || fail 'Missing or linked release directory.'
for file in "$mac.dmg" "$mac.tar.gz" "$win-setup.exe" "$win.zip" "$linux_archive"; do
    [ -f "$dist/$file" ] && [ -s "$dist/$file" ] && [ ! -L "$dist/$file" ] ||
        fail "Missing, empty or linked release file: $file"
done
# gh release create uploads dist/*, so reject stale or unexpected inputs.
set -- "$dist"/*
[ "$#" -eq 5 ] || fail 'Unexpected files in release directory.'
pin=$(sed -n 's/^pub const PUBLIC_KEY: &str = "\([^"]*\)";$/\1/p' "$root/src/update/mod.rs")
[ -n "$pin" ] && [ "$pin" = "$(base64 < "$pub" | tr -d '\r\n')" ] ||
    fail 'foyer.pub does not match the updater key.'

sh "$root/scripts/release/sign_update.sh" "$tag" "$key" "$dist"
# Hash relative file names so the checksum list works in the download directory.
(
    cd "$dist"
    shasum -a 256 "$mac.dmg" "$mac.tar.gz" "$win-setup.exe" "$win.zip" "$linux_archive" latest.json > SHA256SUMS
)
for file in "$mac.dmg" "$win-setup.exe" "$linux_archive" SHA256SUMS; do
    minisign -S -s "$key" -m "$dist/$file" -x "$dist/$file.minisig" -t "Foyer $tag $file" </dev/null
    minisign -V -H -p "$pub" -m "$dist/$file" -x "$dist/$file.minisig"
done
(cd "$dist" && shasum -a 256 -c SHA256SUMS)
