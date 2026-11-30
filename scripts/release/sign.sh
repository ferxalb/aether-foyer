#!/bin/sh
# Sign dist/SHA256SUMS after re-checking the archive. Runs in CI with the release signing key
# from an Actions secret; it never uploads or publishes anything.
# Usage: sign.sh vX.Y.Z --key PRIVATE_KEY_FILE [--directory dist]
set -eu
. "$(dirname "$0")/lib.sh"
tag=${1:-}; shift || true
keyfile=''; dir=dist
while [ "$#" -gt 0 ]; do
    case $1 in
        --key) keyfile=${2:-}; shift 2 ;;
        --directory) dir=${2:-}; shift 2 ;;
        *) fail "Unknown argument: $1" ;;
    esac
done
valid_tag "$tag" || fail 'Usage: sign.sh TAG --key KEYFILE [--directory DIR]'
[ -s "$keyfile" ] || fail '--key must name a private key file.'
root=${FOYER_ROOT:-$(repo_root "$0")}
# The signing key must be the one pinned in the end-user installer; otherwise nobody could install.
key=$(normalise_key "$(ssh-keygen -y -f "$keyfile")")
[ -n "$key" ] || fail 'The release key must be an ssh-ed25519 key.'
[ "$key" = "$(pinned_key "$root")" ] || fail 'Signing key does not match the key pinned in install.sh.'
name="foyer-$tag-macos-universal"
archive="$dir/$name.tar.gz"
manifest="$dir/SHA256SUMS"
# Command substitution strips trailing newlines, so also require exactly one line.
[ "$(wc -l < "$manifest" | tr -d ' ')" = 1 ] || fail 'SHA256SUMS must contain exactly one line.'
[ "$(cat "$manifest")" = "$(manifest_line "$archive")" ] || fail 'Artifact does not match the release manifest.'
[ ! -e "$manifest.sig" ] || fail 'Artifact signature already exists; refusing to overwrite.'
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
tar -xzf "$archive" -C "$temp"
app="$temp/$name/Foyer.app"
check_binary "$app/Contents/MacOS/aether-foyer" arm64 x86_64
[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")" = "${tag#v}" ] || fail 'Bundle/tag version mismatch.'
codesign --verify --deep --strict "$app"
ssh-keygen -Y sign -f "$keyfile" -n foyer-artifact "$manifest" >/dev/null
verify_manifest_signature "$dir" "$key" || fail 'The new signature does not verify.'
printf 'Signed and verified %s\n' "$manifest"
