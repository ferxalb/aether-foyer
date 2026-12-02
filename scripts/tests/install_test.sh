#!/bin/sh
# Runs the real install.sh against signed fixtures with a stand-in curl. Requires macOS.
set -u
. "$(dirname "$0")/harness.sh"
base=$(mktemp -d); trap 'rm -rf "$base"' EXIT
ssh-keygen -q -t ed25519 -N '' -f "$base/key"
public=$(cut -d' ' -f1,2 "$base/key.pub")
mkdir "$base/assets"
for v in 0.5.0 0.5.1-rc.1 0.5.1-rc.2 0.5.1-rc.10 0.5.1; do
    mkdir "$base/$v"; make_release "$base/$v" "v$v"
    if [ "$v" = 0.5.0 ]; then
        # Old installations have only CFBundleShortVersionString (no RC identity key).
        legacy="$base/legacy"; mkdir "$legacy"
        tar -xzf "$base/$v/dist/foyer-v$v-macos-universal.tar.gz" -C "$legacy"
        app="$legacy/foyer-v$v-macos-universal/Foyer.app"
        /usr/libexec/PlistBuddy -c 'Delete :FoyerReleaseVersion' "$app/Contents/Info.plist"
        codesign --force --sign - "$app"
        (cd "$legacy" && tar -czf "$base/$v/dist/foyer-v$v-macos-universal.tar.gz" "foyer-v$v-macos-universal")
        (cd "$base/$v/dist" && shasum -a 256 "foyer-v$v-macos-universal.tar.gz" > SHA256SUMS)
    fi
    ssh-keygen -q -Y sign -f "$base/key" -n foyer-artifact "$base/$v/dist/SHA256SUMS"
    cp -R "$base/$v/dist" "$base/assets/v$v"
done

new_case() { # fresh HOME, assets copy, stand-in curl and a pinned-key copy of install.sh
    work=$(mktemp -d "$base/case.XXXXXX"); home=$work/home; mkdir -p "$home" "$work/bin"
    cp -R "$base/assets" "$work/assets"
    root="$home/Library/Application Support/AETHER Foyer/distribution"; link="$home/Applications/Foyer.app"
    sed -e "s|^PATH=/usr/bin:|PATH=$work/bin:/usr/bin:|" \
        -e "s|ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMd8b3rT2UE3Yq/xt2jUQOD2l/dgGvzd4baCumQw/zDO|$public|" \
        "$repo/scripts/install.sh" > "$work/install.sh"
    cat > "$work/bin/curl" <<'CURL'
#!/bin/sh
url=''; out=''
while [ "$#" -gt 0 ]; do
    case $1 in https://*) url=$1 ;; -o) out=$2; shift ;; esac
    shift
done
case $url in
    */latest) printf '%s' 'https://github.com/ferxalb/aether-foyer/releases/tag/v0.5.1' ;;
    *) cp "$FIXTURE_ASSETS/${url#*/download/}" "$out" ;;
esac
CURL
    chmod +x "$work/bin/curl"
}
run() { # run ARGS...: sets $out and $rc
    out=$(HOME=$home FIXTURE_ASSETS=$work/assets /bin/sh "$work/install.sh" "$@" 2>&1); rc=$?
}
ok() { run "$@"; [ "$rc" -eq 0 ]; }
no() { run "$@"; [ "$rc" -ne 0 ]; }
points_to() { contains "$(readlink "$link")" "$1"; }

new_case
check 'install' ok install v0.5.0
check 'status reports version' sh -c "[ \"\$(HOME='$home' sh '$work/install.sh' status)\" = v0.5.0 ]"
check 'update to latest' ok update
check 'now on 0.5.1' points_to v0.5.1
check 'rollback' ok rollback
check 'back on 0.5.0' points_to v0.5.0
check 'update reuses retained release' ok update
check 'on 0.5.1 again' points_to v0.5.1

new_case; ok install v0.5.0
check 'install again updates to latest' ok install
check 'update message' contains "$out" 'Updated v0.5.0 to v0.5.1'
check 'now on 0.5.1 via install' points_to v0.5.1
check 'install again when current is a no-op' ok install
check 'no-op message' contains "$out" 'Already installed'

new_case; ok install v0.5.0
manifest=$work/assets/v0.5.1/SHA256SUMS; original=$(cat "$manifest")
sed 's/foyer/other/' "$manifest" > "$manifest.new" && mv "$manifest.new" "$manifest"
check 'tampered manifest rejected' no update
printf '%s\n' "$original" > "$manifest"; printf broken > "$work/assets/v0.5.1/foyer-v0.5.1-macos-universal.tar.gz"
check 'broken archive rejected' no update
check 'active app kept after bad updates' points_to v0.5.0

new_case; ok install v0.5.0
rm "$work/assets/v0.5.1/SHA256SUMS.sig"
check 'missing signature rejected' no update
check 'message names the signature' contains "$out" 'SHA256SUMS.sig'
check 'message says nothing installed' contains "$out" 'nothing was installed'
check 'active app kept' points_to v0.5.0
check 'lock released' test ! -e "$root/lock"
check 'no partial release retained' test ! -e "$root/releases/v0.5.1"

new_case; ok install v0.5.0; ok update
check 'downgrade refused' no update v0.5.0
printf tampered > "$root/releases/v0.5.0/Foyer.app/Contents/Resources/Foyer.icns"
check 'tampered rollback refused' no rollback
check 'stays on 0.5.1' points_to v0.5.1

new_case; mkdir -p "$link"
check 'unmanaged app refused' no install v0.5.0
check 'unmanaged app preserved' test -d "$link"
rmdir "$link"; mkdir -p "$root/lock"
check 'concurrent operation refused' no install v0.5.0
check 'nothing activated' test ! -e "$link"

new_case; ok install v0.5.0
printf '#!/bin/sh\nif [ "$1" = -fh ]; then exit 1; fi\nexec /bin/mv "$@"\n' > "$work/bin/mv"; chmod +x "$work/bin/mv"
check 'failed activation reported' no update
check 'previous app preserved' points_to v0.5.0
check 'lock released after failure' test ! -e "$root/lock"
rm "$work/bin/mv"
check 'update works afterwards' ok update

new_case; ok install v0.5.0
check 'RC requires an explicit version' ok update v0.5.1-rc.1
check 'RC activated' points_to v0.5.1-rc.1
check 'RC rollback restores stable' ok rollback
check 'RC rollback target' points_to v0.5.0
check 'RC can be reactivated' ok update v0.5.1-rc.1
check 'next RC accepted' ok update v0.5.1-rc.2
check 'RC ordering is numeric' ok update v0.5.1-rc.10
check 'older RC refused' no update v0.5.1-rc.2
check 'stable older than RC base refused' no update v0.5.0
check 'stable upgrade from RC' ok update
check 'stable supersedes RC' points_to v0.5.1
check 'same-base RC is a downgrade from stable' no update v0.5.1-rc.10

new_case; ok install v0.5.0
rm "$work/assets/v0.5.1-rc.1/SHA256SUMS.sig"
check 'unsigned RC refused' no update v0.5.1-rc.1
check 'unsigned RC keeps stable active' points_to v0.5.0

new_case
for tag in ../v0.5.0 v0.5.0-rc1 v0.5.1-rc.0 v0.5.1-rc.01 v0.5.1-beta.1 v00.5.0 main; do check "rejects $tag" no install "$tag"; done
finish
