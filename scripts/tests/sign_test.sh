#!/bin/sh
# Signing checks against a throwaway key and a temporary root; never the production key.
set -u
. "$(dirname "$0")/harness.sh"
temp=$(mktemp -d); trap 'rm -rf "$temp"' EXIT
ssh-keygen -q -t ed25519 -N '' -f "$temp/key"
ssh-keygen -q -t ed25519 -N '' -f "$temp/other"
mkdir -p "$temp/root/scripts"
printf "key='%s'\n" "$(cut -d' ' -f1,2 "$temp/key.pub")" > "$temp/root/scripts/install.sh"
mkdir "$temp/build"; make_release "$temp/build" v0.5.0
sign() { FOYER_ROOT=$temp/root sh "$repo/scripts/release/sign.sh" v0.5.0 --key "$1" --directory "$2"; }
fresh() { rm -rf "$temp/d"; cp -R "$temp/build/dist" "$temp/d"; }

fresh
check 'signs with the pinned key' sign "$temp/key" "$temp/d"
check 'signature verifies' sh -c ". '$repo/scripts/release/lib.sh'; verify_manifest_signature '$temp/d' \"\$(cut -d' ' -f1,2 '$temp/key.pub')\""
check 'refuses to overwrite a signature' fails sign "$temp/key" "$temp/d"
fresh
check 'refuses a key that is not pinned' fails sign "$temp/other" "$temp/d"
check 'no signature written for wrong key' test ! -e "$temp/d/SHA256SUMS.sig"
fresh; printf 'tampered' >> "$temp/d/foyer-v0.5.0-macos-universal.tar.gz"
check 'refuses an archive that differs from the manifest' fails sign "$temp/key" "$temp/d"
fresh
fresh; printf '\n' >> "$temp/d/SHA256SUMS"
check 'refuses a manifest with an extra blank line' fails sign "$temp/key" "$temp/d"
check 'refuses a tag that differs from the bundle' fails env FOYER_ROOT="$temp/root" sh "$repo/scripts/release/sign.sh" v0.5.1 --key "$temp/key" --directory "$temp/d"
mkdir "$temp/rc"
make_release "$temp/rc" v0.5.1-rc.1
check 'RC signs with the same pinned key' env FOYER_ROOT="$temp/root" sh "$repo/scripts/release/sign.sh" v0.5.1-rc.1 --key "$temp/key" --directory "$temp/rc/dist"
check 'RC signature created' test -s "$temp/rc/dist/SHA256SUMS.sig"
finish
