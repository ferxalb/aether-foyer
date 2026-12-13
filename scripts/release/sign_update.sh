#!/bin/sh
# Publish metadata for the in-app updater after verifying the signature against the shipped key.
# Usage: sign_update.sh TAG KEYFILE DIST (requires GH_REPO=owner/repository).
set -eu
. "$(dirname "$0")/lib.sh"
[ "$#" -eq 3 ] || fail 'Usage: sign_update.sh TAG KEYFILE DIST'
tag=$1
valid_tag "$tag" || fail 'Invalid update tag.'
: "${GH_REPO:?Set GH_REPO to owner/repository}"
root=$(repo_root "$0")
name="foyer-$tag-macos-universal.tar.gz"
archive="$3/$name"
signature="$archive.minisig"
manifest="$3/latest.json"
[ -f "$archive" ] || fail 'Update archive is missing.'
[ ! -e "$signature" ] && [ ! -e "$manifest" ] || fail 'Update metadata already exists.'

encoded_key=$(sed -n 's/^pub const PUBLIC_KEY: &str = "\([^"]*\)";$/\1/p' "$root/src/update/mod.rs")
[ -n "$encoded_key" ] || fail 'The app has no pinned updater key.'
public_key=$(printf '%s' "$encoded_key" | base64 -d | sed -n '2p')
[ -n "$public_key" ] || fail 'The pinned updater key is unreadable.'
minisign -S -s "$2" -m "$archive" -x "$signature" </dev/null
minisign -V -H -P "$public_key" -m "$archive" -x "$signature"


# entry ARCHIVE_PATH: "<platform entry as JSON>" for a signed archive.
entry() {
    jq -n --arg url "https://github.com/$GH_REPO/releases/download/$tag/$(basename "$1")" \
        --arg signature "$(base64 < "$1.minisig" | tr -d '\r\n')" '{url: $url, signature: $signature}'
}
platforms=$(entry "$archive" | jq '{"darwin-universal": .}')

# The Windows portable zip is optional: a release without it keeps working as before.
winzip="$3/foyer-$tag-windows-x86_64.zip"
if [ -f "$winzip" ]; then
    [ ! -e "$winzip.minisig" ] || fail 'Windows update signature already exists.'
    minisign -S -s "$2" -m "$winzip" -x "$winzip.minisig" </dev/null
    minisign -V -H -P "$public_key" -m "$winzip" -x "$winzip.minisig"
    platforms=$(printf '%s' "$platforms" | jq --argjson w "$(entry "$winzip")" '. + {"windows-x86_64": $w}')
fi

jq -n --arg version "${tag#v}" \
    --arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
    --argjson platforms "$platforms" \
    '{version: $version, pub_date: $date, platforms: $platforms}' \
    > "$manifest"
