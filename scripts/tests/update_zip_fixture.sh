#!/bin/sh
# Builds the fixtures for the Rust fixture test `update::fixture_tests`: a fake Windows update
# zip signed with a temporary minisign key, the matching public key and a second, unrelated one.
# Temporary keys only; nothing here touches the release key. Needs minisign and 7z or zip.
# Usage: sh scripts/tests/update_zip_fixture.sh <out-dir>
set -eu

out=${1:?usage: update_zip_fixture.sh <out-dir>}
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

minisign -G -W -p "$out/key.pub" -s "$work/key.key" >/dev/null
minisign -G -W -p "$out/other.pub" -s "$work/other.key" >/dev/null

mkdir -p "$work/pkg"
printf 'MZ fake executable\n' > "$work/pkg/aether-foyer.exe"
printf 'readme\n' > "$work/pkg/README.md"
rm -f "$out/good.zip"
if command -v 7z >/dev/null 2>&1; then
    (cd "$work" && 7z a -tzip -bso0 -bsp0 "$out/good.zip" pkg)
elif command -v zip >/dev/null 2>&1; then
    (cd "$work" && zip -qr "$out/good.zip" pkg)
else
    echo 'neither 7z nor zip is available' >&2
    exit 1
fi
minisign -S -s "$work/key.key" -m "$out/good.zip" -x "$out/good.zip.minisig" </dev/null >/dev/null
minisign -V -H -p "$out/key.pub" -m "$out/good.zip" -x "$out/good.zip.minisig" >/dev/null
echo "$out"
