#!/bin/sh
set -eu

root=$(cd "$(dirname "$0")/../.." && pwd)
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
mkdir -p "$fixture/scripts/release" "$fixture/src/update" "$fixture/dist"
cp "$root/scripts/release/lib.sh" "$root/scripts/release/sign_update.sh" "$fixture/scripts/release/"
minisign -G -W -p "$fixture/test.pub" -s "$fixture/test.key" >/dev/null
minisign -G -W -p "$fixture/wrong.pub" -s "$fixture/wrong.key" >/dev/null
printf 'pub const PUBLIC_KEY: &str = "%s";\n' "$(base64 < "$fixture/test.pub" | tr -d '\r\n')" > "$fixture/src/update/mod.rs"
archive="$fixture/dist/foyer-v0.0.2-macos-universal.tar.gz"
printf 'update fixture\n' > "$archive"

export GH_REPO=example/foyer
if sh "$fixture/scripts/release/sign_update.sh" v0.0.2 "$fixture/wrong.key" "$fixture/dist"; then
    echo 'Signing accepted a key that does not match the app.' >&2
    exit 1
fi
test ! -e "$fixture/dist/latest.json"
mv "$archive.minisig" "$fixture/wrong.minisig"
sh "$fixture/scripts/release/sign_update.sh" v0.0.2 "$fixture/test.key" "$fixture/dist"
jq -er '.platforms["darwin-universal"].signature' "$fixture/dist/latest.json" | base64 -d > "$fixture/manifest.minisig"
cmp "$archive.minisig" "$fixture/manifest.minisig"
jq -e '.version == "0.0.2" and
    .platforms["darwin-universal"].url == "https://github.com/example/foyer/releases/download/v0.0.2/foyer-v0.0.2-macos-universal.tar.gz"' \
    "$fixture/dist/latest.json" >/dev/null
printf 'changed\n' >> "$archive"
if minisign -V -H -p "$fixture/test.pub" -m "$archive" -x "$fixture/manifest.minisig"; then
    echo 'Verification accepted a modified archive.' >&2
    exit 1
fi

# A Windows zip beside the macOS archive gets its own signed manifest entry.
mkdir "$fixture/dist2"
printf 'mac\n' > "$fixture/dist2/foyer-v0.0.2-macos-universal.tar.gz"
printf 'win\n' > "$fixture/dist2/foyer-v0.0.2-windows-x86_64.zip"
sh "$fixture/scripts/release/sign_update.sh" v0.0.2 "$fixture/test.key" "$fixture/dist2"
jq -e '(.platforms | keys) == ["darwin-universal", "windows-x86_64"] and
    .platforms["windows-x86_64"].url == "https://github.com/example/foyer/releases/download/v0.0.2/foyer-v0.0.2-windows-x86_64.zip"' \
    "$fixture/dist2/latest.json" >/dev/null
jq -er '.platforms["windows-x86_64"].signature' "$fixture/dist2/latest.json" | base64 -d > "$fixture/win.minisig"
minisign -V -H -p "$fixture/test.pub" -m "$fixture/dist2/foyer-v0.0.2-windows-x86_64.zip" -x "$fixture/win.minisig"
