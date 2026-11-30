#!/bin/sh
# Real Mach-O slices, lipo, bundle signing and archive contents. Requires macOS.
set -u
. "$(dirname "$0")/harness.sh"
temp=$(mktemp -d); trap 'rm -rf "$temp"' EXIT
make_release "$temp" v0.5.0
archive="$temp/dist/foyer-v0.5.0-macos-universal.tar.gz"
mkdir "$temp/unpacked" && tar -xzf "$archive" -C "$temp/unpacked"
app="$temp/unpacked/foyer-v0.5.0-macos-universal/Foyer.app"
bin="$app/Contents/MacOS/aether-foyer"
check 'plist version' test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")" = 0.5.0
check 'minimum system' test "$(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "$app/Contents/Info.plist")" = 12.0
check 'code signature present' test -f "$app/Contents/_CodeSignature/CodeResources"
check 'bundle verifies' codesign --verify --deep --strict "$app"
check 'universal slices' test "$(lipo -archs "$bin" | tr ' ' '\n' | sort | tr '\n' ' ')" = 'arm64 x86_64 '
check 'native version' test "$("$bin")" = 'aether-foyer 0.5.0'
check 'no development scripts shipped' fails sh -c "tar -tzf '$archive' | grep -q scripts/"
check 'manifest matches' test "$(cat "$temp/dist/SHA256SUMS")" = "$(printf '%s  %s' "$(shasum -a 256 "$archive" | cut -d' ' -f1)" "$(basename "$archive")")"
check 'refuses to overwrite' fails env FOYER_ROOT="$temp" FOYER_ARM64="$temp/arm64" FOYER_X86_64="$temp/x86_64" sh "$repo/scripts/release/package.sh" v0.5.0
check 'rejects swapped slices' fails env FOYER_ROOT="$temp" FOYER_ARM64="$temp/x86_64" FOYER_X86_64="$temp/arm64" sh "$repo/scripts/release/package.sh" v0.5.1
check 'rejects invalid tag' fails env FOYER_ROOT="$temp" sh "$repo/scripts/release/package.sh" v0.5
finish
