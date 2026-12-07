#!/bin/sh
# Real Mach-O slices, lipo, bundle signing and archive contents. Requires macOS.
set -u
. "$(dirname "$0")/harness.sh"
temp=$(mktemp -d); mnt=$temp/mnt; trap 'hdiutil detach -quiet "$mnt" 2>/dev/null; rm -rf "$temp"' EXIT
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
check 'bundle carries LICENSE' test -f "$app/Contents/Resources/LICENSE"
check 'bundle carries NOTICE' test -f "$app/Contents/Resources/NOTICE"
check 'bundle carries third-party notices' test -f "$app/Contents/Resources/THIRD_PARTY_NOTICES.md"
check 'bundle carries font and icon licenses' test -f "$app/Contents/Resources/licenses/Geist-OFL.txt" -a -f "$app/Contents/Resources/licenses/OpenMono-OFL.txt" -a -f "$app/Contents/Resources/licenses/Hugeicons-LICENSE.md"
check 'archive root carries LICENSE' test -f "$temp/unpacked/foyer-v0.5.0-macos-universal/LICENSE"
check 'no development scripts shipped' fails sh -c "tar -tzf '$archive' | grep -q scripts/"
check 'refuses to overwrite' fails env FOYER_ROOT="$temp" FOYER_ARM64="$temp/arm64" FOYER_X86_64="$temp/x86_64" sh "$repo/scripts/release/package.sh" v0.5.0
check 'rejects swapped slices' fails env FOYER_ROOT="$temp" FOYER_ARM64="$temp/x86_64" FOYER_X86_64="$temp/arm64" sh "$repo/scripts/release/package.sh" v0.5.1
check 'rejects invalid tag' fails env FOYER_ROOT="$temp" sh "$repo/scripts/release/package.sh" v0.5
mkdir "$temp/rc"
make_release "$temp/rc" v0.5.1-rc.1
mkdir "$temp/rc-unpacked"
tar -xzf "$temp/rc/dist/foyer-v0.5.1-rc.1-macos-universal.tar.gz" -C "$temp/rc-unpacked"
rc_app="$temp/rc-unpacked/foyer-v0.5.1-rc.1-macos-universal/Foyer.app"
check 'RC uses numeric bundle version' test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$rc_app/Contents/Info.plist")" = 0.5.1
check 'RC retains full release identity' test "$(/usr/libexec/PlistBuddy -c 'Print :FoyerReleaseVersion' "$rc_app/Contents/Info.plist")" = 0.5.1-rc.1
check 'RC executable reports full version' test "$("$rc_app/Contents/MacOS/aether-foyer" --version)" = 'aether-foyer 0.5.1-rc.1'
check 'RC bundle verifies' codesign --verify --deep --strict "$rc_app"
# The disk image: same signed app, drag-to-Applications layout.
check 'dmg requires the archive' fails env FOYER_ROOT="$temp/rc" sh "$repo/scripts/release/package_dmg.sh" v0.9.9
FOYER_ROOT=$temp sh "$repo/scripts/release/package_dmg.sh" v0.5.0 >/dev/null
image="$temp/dist/foyer-v0.5.0-macos-universal.dmg"
check 'disk image verifies' hdiutil verify -quiet "$image"
mkdir "$mnt" && hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mnt" "$image"
check 'image holds the app' test -d "$mnt/Foyer.app"
check 'image holds LICENSE and NOTICE' test -f "$mnt/LICENSE" -a -f "$mnt/NOTICE" -a -f "$mnt/THIRD_PARTY_NOTICES.md"
check 'image links Applications' test "$(readlink "$mnt/Applications")" = /Applications
check 'image app verifies' codesign --verify --deep --strict "$mnt/Foyer.app"
check 'image app runs' test "$("$mnt/Foyer.app/Contents/MacOS/aether-foyer")" = 'aether-foyer 0.5.0'
hdiutil detach -quiet "$mnt"
check 'dmg refuses to overwrite' fails env FOYER_ROOT="$temp" sh "$repo/scripts/release/package_dmg.sh" v0.5.0
finish
