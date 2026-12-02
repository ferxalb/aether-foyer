#!/bin/sh
# macOS binary distribution. Uses only macOS-provided tools, never Python/Cargo/Git.
set -eu
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
key='ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMd8b3rT2UE3Yq/xt2jUQOD2l/dgGvzd4baCumQw/zDO'
repo='https://github.com/ferxalb/aether-foyer'
fail() { printf '%s\n' "Foyer: $*" >&2; exit 1; }
[ "$(uname -s)" = Darwin ] || fail 'This installer supports macOS only.'
major=$(sw_vers -productVersion | cut -d. -f1)
[ "$major" -ge 12 ] || fail 'macOS 12 or later is required.'
command=${1:-install}
case "$command" in install|update|rollback|status) ;; *) fail 'Use install, update, rollback or status.' ;; esac
[ "$#" -le 2 ] || fail 'Too many arguments.'
root="$HOME/Library/Application Support/AETHER Foyer/distribution"
apps="$HOME/Applications"
link="$apps/Foyer.app"
mkdir -p "$root/releases" "$apps"
# mkdir is atomic and available on every supported Mac. Never steal a stale lock.
mkdir "$root/lock" 2>/dev/null || fail "Another operation is active, or an interrupted operation left $root/lock."
work=$(mktemp -d "$root/.stage.XXXXXX")
activation="$apps/.foyer-activate-$$"
cleanup() { rm -f "$activation"; rm -rf "$work"; rmdir "$root/lock"; }
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP
printf 'foyer-release namespaces="foyer-artifact" %s\n' "$key" > "$work/signers"
valid_tag() {
    case "$1" in ''|*[!v0-9.rc-]*) return 1 ;; esac
    printf '%s\n' "$1" | /usr/bin/grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-rc\.[1-9][0-9]*)?$'
}
verify() {
    dir=$1
    tag=$2
    valid_tag "$tag" || fail 'Invalid release version.'
    ssh-keygen -Y verify -f "$work/signers" -I foyer-release -n foyer-artifact \
        -s "$dir/SHA256SUMS.sig" < "$dir/SHA256SUMS" >/dev/null 2>&1 || fail 'Invalid artifact signature.'
    name="foyer-$tag-macos-universal.tar.gz"
    [ "$(wc -l < "$dir/SHA256SUMS" | tr -d ' ')" = 1 ] || fail 'Invalid manifest.'
    /usr/bin/grep -Eq "^[0-9a-f]{64}  foyer-$tag-macos-universal[.]tar[.]gz$" "$dir/SHA256SUMS" || fail 'Manifest/version mismatch.'
    # Literal comparison also prevents regex metacharacters in a version matching another name.
    [ "$(cut -c67- "$dir/SHA256SUMS")" = "$name" ] || fail 'Wrong archive name.'
    (cd "$dir" && shasum -a 256 -c SHA256SUMS >/dev/null) || fail 'Archive checksum mismatch.'
}
check_app() {
    app=$1
    tag=$2
    codesign --verify --deep --strict "$app" 2>/dev/null || fail 'App integrity check failed.'
    # file is shipped with macOS; lipo requires developer tools, so never use it here.
    file "$app/Contents/MacOS/aether-foyer" | /usr/bin/grep -q 'arm64' || fail 'Missing ARM64 slice.'
    file "$app/Contents/MacOS/aether-foyer" | /usr/bin/grep -q 'x86_64' || fail 'Missing Intel slice.'
    reported=$(/usr/libexec/PlistBuddy -c 'Print :FoyerReleaseVersion' "$app/Contents/Info.plist" 2>/dev/null || /usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")
    [ "v$reported" = "$tag" ] || fail 'App version mismatch.'
}
verify_installed() {
    dir=$1
    tag=$2
    verify "$dir" "$tag"
    # Compare the entire installed bundle with the retained authenticated archive.
    rm -rf "$work/comparison"
    mkdir "$work/comparison"
    tar -xzf "$dir/foyer-$tag-macos-universal.tar.gz" -C "$work/comparison"
    diff -rq "$work/comparison/foyer-$tag-macos-universal/Foyer.app" "$dir/Foyer.app" >/dev/null || fail 'Installed app was modified.'
    check_app "$dir/Foyer.app" "$tag"
}
current=''
if [ -L "$link" ]; then
    target=$(readlink "$link")
    current=${target#"$root/releases/"}
    current=${current%/Foyer.app}
    valid_tag "$current" || fail 'Existing app is not managed by this installer.'
    [ "$target" = "$root/releases/$current/Foyer.app" ] || fail 'Unmanaged application link.'
    verify_installed "$root/releases/$current" "$current"
elif [ -e "$link" ]; then
    fail "An unmanaged app exists at $link; move it aside before installing."
fi
if [ "$command" = status ]; then
    [ "$#" -le 1 ] || fail 'status takes no version.'
    printf '%s\n' "${current:-Not installed}"
    exit 0
fi
activate() {
    ln -s "$root/releases/$1/Foyer.app" "$activation"
    # -h prevents BSD mv from following a destination symlink to a directory.
    mv -fh "$activation" "$link"
}
if [ "$command" = rollback ]; then
    [ "$#" -le 1 ] || fail 'rollback takes no version.'
    [ -n "$current" ] || fail 'Foyer is not installed.'
    previous=$(cat "$root/releases/$current/previous")
    valid_tag "$previous" || fail 'No previous installation.'
    verify_installed "$root/releases/$previous" "$previous"
    activate "$previous"
    printf 'Restored %s. Restart Foyer.\n' "$previous"
    exit 0
fi
[ "$command" != update ] || [ -n "$current" ] || fail 'Use install first.'
fetch() { curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' "$1" -o "$2"; }
tag=${2:-}
if [ -z "$tag" ]; then
    latest=$(curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' -o /dev/null -w '%{url_effective}' "$repo/releases/latest")
    case "$latest" in "$repo/releases/tag/"*) tag=${latest##*/} ;; *) fail 'No published stable release.' ;; esac
    case "$tag" in *-*) fail 'Automatic updates select stable releases only; choose an RC version explicitly.' ;; esac
fi
valid_tag "$tag" || fail 'Expected a version such as v0.0.2 or v0.0.2-rc.1.'
if [ -n "$current" ]; then
    # SemVer ordering for our stable/rc.N channels. Stable outranks an RC of the same base.
    awk -v new="${tag#v}" -v old="${current#v}" 'BEGIN {
        nn=split(new,n,/[-.]/); on=split(old,o,/[-.]/);
        for(i=1;i<=3;i++) { if(n[i]+0>o[i]+0) exit 0; if(n[i]+0<o[i]+0) exit 1 }
        if(nn==3 && on>3) exit 0;
        if(nn>3 && on==3) exit 1;
        if(nn>3 && n[5]+0<o[5]+0) exit 1;
        exit 0;
    }' || fail 'Downgrades are refused; use rollback.'
    if [ "$tag" = "$current" ]; then printf 'Already installed: %s\n' "$tag"; exit 0; fi
fi
release="$work/release"
mkdir "$release"
base="$repo/releases/download/$tag"
name="foyer-$tag-macos-universal.tar.gz"
# A published release whose maintainer has not uploaded the signature yet is the
# usual cause of a failure here; say so instead of showing only a bare HTTP error.
fetch "$base/SHA256SUMS" "$release/SHA256SUMS" || fail "Could not download SHA256SUMS for $tag. Nothing was installed."
fetch "$base/SHA256SUMS.sig" "$release/SHA256SUMS.sig" || fail "Could not download SHA256SUMS.sig for $tag. If $tag was just published, its signature may not be uploaded yet; nothing was installed and unsigned archives are never used. Try again later or install an earlier version."
# Authenticate the manifest before downloading or extracting executable content.
ssh-keygen -Y verify -f "$work/signers" -I foyer-release -n foyer-artifact \
    -s "$release/SHA256SUMS.sig" < "$release/SHA256SUMS" >/dev/null 2>&1 || fail 'Invalid artifact signature.'
fetch "$base/$name" "$release/$name"
verify "$release" "$tag"
tar -xzf "$release/$name" -C "$work"
mv "$work/foyer-$tag-macos-universal/Foyer.app" "$release/Foyer.app"
check_app "$release/Foyer.app" "$tag"
printf '%s\n' "$current" > "$release/previous"
# Never overwrite retained versions. Verify and reuse an existing one after rollback.
if [ -e "$root/releases/$tag" ]; then
    verify_installed "$root/releases/$tag" "$tag"
else
    mv "$release" "$root/releases/$tag"
fi
activate "$tag"
if [ -n "$current" ]; then
    printf 'Updated %s to %s. Restart Foyer to use it.\n' "$current" "$tag"
else
    printf 'Installed %s at %s. Restart Foyer to use it.\n' "$tag" "$link"
fi
