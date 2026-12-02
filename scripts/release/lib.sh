# Shared helpers for the maintainer/CI release scripts. Source it; it sets no shell options.
# Only tools that ship with macOS or the GitHub runners are used: sh, git, ssh-keygen,
# shasum, lipo, otool, codesign, tar, awk and gh.

fail() { printf 'Foyer release: %s\n' "$*" >&2; exit 1; }

# Resolve the repository root from the calling script's directory (scripts/release).
repo_root() { (cd "$(dirname "$1")/../.." && pwd); }

valid_tag() {
    case "$1" in ''|*[!v0-9.rc-]*) return 1 ;; esac
    printf '%s\n' "$1" | grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-rc\.[1-9][0-9]*)?$'
}

# The release public key pinned in the end-user installer.
pinned_key() { sed -n "s/^key='\\(ssh-ed25519 [^']*\\)'\$/\\1/p" "$1/scripts/install.sh"; }

# Normalise a public key (file contents or env value) to "ssh-ed25519 <base64>".
normalise_key() {
    printf '%s\n' "$1" | awk 'NR==1 && $1=="ssh-ed25519" && $2 ~ /^[A-Za-z0-9+\/=]+$/ { print $1 " " $2 }'
}

# package version from the [package] table of a Cargo.toml.
cargo_version() {
    awk -F'"' '/^\[package\]/ {p=1; next} /^\[/ {p=0} p && /^version[ \t]*=/ {print $2; exit}' "$1"
}

# check_binary BINARY ARCH...: exact architecture set and only system libraries.
check_binary() {
    binary=$1; shift
    want=$(printf '%s\n' "$@" | sort | tr '\n' ' ')
    have=$(lipo -archs "$binary" | tr ' ' '\n' | sort | tr '\n' ' ')
    [ "$want" = "$have" ] || fail "Wrong architectures in $binary: $have"
    otool -L "$binary" | sed 1d | sed -n 's/^[[:space:]]*\(.*\) (compatibility version.*/\1/p' | while IFS= read -r lib; do
        case $lib in /usr/lib/*|/System/Library/*) ;; *) fail "Non-system runtime dependency: $lib" ;; esac
    done
}

# manifest_line ARCHIVE: the exact SHA256SUMS content for one archive.
manifest_line() {
    printf '%s  %s\n' "$(shasum -a 256 "$1" | cut -d' ' -f1)" "$(basename "$1")"
}

# verify_manifest_signature DIR KEY: DIR/SHA256SUMS.sig authenticates DIR/SHA256SUMS.
verify_manifest_signature() {
    signers=$(mktemp)
    printf 'foyer-release namespaces="foyer-artifact" %s\n' "$2" > "$signers"
    status=0
    ssh-keygen -Y verify -f "$signers" -I foyer-release -n foyer-artifact \
        -s "$1/SHA256SUMS.sig" < "$1/SHA256SUMS" >/dev/null 2>&1 || status=1
    rm -f "$signers"
    return $status
}

