#!/bin/sh
# Package a built Windows executable as a portable zip. It never signs, uploads or publishes.
# Runs under Git Bash on a Windows runner (needs 7z or zip).
# Usage: sh scripts/release/package_windows.sh <aether-foyer.exe> <out-dir>
set -eu

bin=${1:?usage: package_windows.sh <exe> <out-dir>}
out=${2:?usage: package_windows.sh <exe> <out-dir>}
root=$(cd "$(dirname "$0")/../.." && pwd)
. "$root/scripts/release/lib.sh"

[ -f "$bin" ] || fail "$bin does not exist"
version=$(cargo_version "$root/Cargo.toml")
[ "$("$bin" --version | tr -d '\r')" = "aether-foyer $version" ] || \
    fail "binary version does not match Cargo.toml ($version)"
case $(uname -m) in
    x86_64|amd64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    *) fail "unsupported architecture $(uname -m)" ;;
esac

name="foyer-v$version-windows-$arch"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name/licenses" "$out"
cp "$bin" "$stage/$name/aether-foyer.exe"
cp "$root/README.md" "$root/LICENSE" "$root/NOTICE" "$root/THIRD_PARTY_NOTICES.md" "$stage/$name/"
cp "$root/assets/fonts/OFL.txt" "$stage/$name/licenses/Geist-OFL.txt"
cp "$root/assets/fonts/OpenMono-OFL.txt" "$stage/$name/licenses/OpenMono-OFL.txt"
cp "$root/assets/icons/hugeicons/LICENSE.md" "$stage/$name/licenses/Hugeicons-LICENSE.md"
archive="$(cd "$out" && pwd)/$name.zip"
rm -f "$archive"
if command -v 7z >/dev/null 2>&1; then
    (cd "$stage" && 7z a -tzip -bso0 -bsp0 "$archive" "$name")
elif command -v zip >/dev/null 2>&1; then
    (cd "$stage" && zip -qr "$archive" "$name")
else
    fail 'neither 7z nor zip is available'
fi
[ -s "$archive" ] || fail 'the archive was not created'
echo "$archive"
