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

# A first public release must contain exactly the five expected packages.
cp "$root/scripts/release/sign_release.sh" "$fixture/scripts/release/"
release="$fixture/public release"
mkdir "$release"
sign_release() {
    sh "$fixture/scripts/release/sign_release.sh" v0.1.0 "$fixture/test.key" "$release"
}
reject_release() {
    if sign_release; then
        echo "Accepted invalid release: $1" >&2
        exit 1
    fi
    test ! -e "$release/SHA256SUMS"
}
cp "$fixture/test.pub" "$fixture/foyer.pub"
mac=foyer-v0.1.0-macos-universal
linux_archive="foyer-v0.1.0-linux-x86_64.tar.gz"
win="foyer-v0.1.0-windows-x86_64"
for file in "$mac.dmg" "$mac.tar.gz" "$win.zip"; do
    printf '%s\n' "$file" > "$release/$file"
done
reject_release 'missing installer'
ln -s "$win.zip" "$release/$win-setup.exe"
reject_release 'linked installer'
rm "$release/$win-setup.exe"
printf 'installer\n' > "$release/$win-setup.exe"
reject_release 'missing Linux archive'
printf 'linux\n' > "$release/$linux_archive"
touch "$release/stale"
reject_release 'unexpected file'
rm "$release/stale"
cp "$fixture/wrong.pub" "$fixture/foyer.pub"
reject_release 'published key differs from pin'
cp "$fixture/test.pub" "$fixture/foyer.pub"
sign_release
cd "$release"
test "$(wc -l < SHA256SUMS)" -eq 6
for file in "$mac.dmg" "$mac.tar.gz" "$win.zip" "$win-setup.exe" "$linux_archive" latest.json; do
    shasum -a 256 "$file" | grep -Fxf - SHA256SUMS >/dev/null
done
for file in "$mac.dmg" "$win-setup.exe" "$linux_archive" SHA256SUMS; do
    minisign -V -H -p "$fixture/test.pub" -m "$file" -x "$file.minisig"
    cp "$file" original
    printf 'tampered\n' >> "$file"
    if minisign -V -H -p "$fixture/test.pub" -m "$file" -x "$file.minisig"; then
        echo "Accepted modified $file" >&2
        exit 1
    fi
    mv original "$file"
done
printf 'tampered\n' >> latest.json
if shasum -a 256 -c SHA256SUMS >/dev/null 2>&1; then
    echo 'Accepted modified update metadata' >&2
    exit 1
fi
echo 'Release signing tests passed.'
