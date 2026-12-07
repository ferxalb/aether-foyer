#!/bin/sh
# Combine two checked macOS slices into one self-contained universal app archive in dist/.
# Usage: package.sh vX.Y.Z   (FOYER_ROOT, FOYER_ARM64, FOYER_X86_64 override the defaults)
set -eu
. "$(dirname "$0")/lib.sh"
[ "$#" -eq 1 ] || fail 'Usage: package.sh TAG'
tag=$1
valid_tag "$tag" || fail 'Expected a version such as v0.0.2 or v0.0.2-rc.1.'
root=${FOYER_ROOT:-$(repo_root "$0")}
arm64=${FOYER_ARM64:-$root/target/aarch64-apple-darwin/release/aether-foyer}
x86=${FOYER_X86_64:-$root/target/x86_64-apple-darwin/release/aether-foyer}
check_binary "$arm64" arm64
check_binary "$x86" x86_64
name="foyer-$tag-macos-universal"
mkdir -p "$root/dist"
archive="$root/dist/$name.tar.gz"
[ ! -e "$archive" ] || fail 'Refusing to overwrite an existing release archive.'
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
app="$temp/$name/Foyer.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
lipo -create "$arm64" "$x86" -output "$contents/MacOS/aether-foyer"
chmod 755 "$contents/MacOS/aether-foyer"
check_binary "$contents/MacOS/aether-foyer" arm64 x86_64
[ "$("$contents/MacOS/aether-foyer" --version)" = "aether-foyer ${tag#v}" ] || fail 'Release binary reports the wrong version.'
cp "$root/assets/brand/Foyer.icns" "$contents/Resources/Foyer.icns"
mkdir -p "$contents/Resources/licenses"
cp "$root/LICENSE" "$root/NOTICE" "$root/THIRD_PARTY_NOTICES.md" "$contents/Resources/"
cp "$root/assets/fonts/OFL.txt" "$contents/Resources/licenses/Geist-OFL.txt"
cp "$root/assets/fonts/OpenMono-OFL.txt" "$contents/Resources/licenses/OpenMono-OFL.txt"
cp "$root/assets/icons/hugeicons/LICENSE.md" "$contents/Resources/licenses/Hugeicons-LICENSE.md"
cp "$root/LICENSE" "$root/NOTICE" "$root/THIRD_PARTY_NOTICES.md" "$temp/$name/"
bundle_version=${tag#v}
bundle_version=${bundle_version%%-*}
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Foyer</string>
    <key>CFBundleDisplayName</key><string>Foyer</string>
    <key>CFBundleIdentifier</key><string>dev.aether.foyer</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleExecutable</key><string>aether-foyer</string>
    <key>CFBundleIconFile</key><string>Foyer.icns</string>
    <key>CFBundleShortVersionString</key><string>$bundle_version</string>
    <key>FoyerReleaseVersion</key><string>${tag#v}</string>
    <key>CFBundleVersion</key><string>$bundle_version</string>
    <key>LSMinimumSystemVersion</key><string>12.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
# lipo changes the executable; re-sign the final bundle, including resources.
# Ad-hoc signing is structural integrity, NOT Developer ID / notarization.
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
COPYFILE_DISABLE=1 tar -czf "$archive" -C "$temp" "$name"
printf '%s\n' "$archive"
