# Shared helpers for the maintainer/CI release scripts. Source it; it sets no shell options.
# Only tools that ship with macOS or the GitHub runners are used: sh, git, lipo, otool,
# codesign, hdiutil, tar, awk and gh.

fail() { printf 'Foyer release: %s\n' "$*" >&2; exit 1; }

# Resolve the repository root from the calling script's directory (scripts/release).
repo_root() { (cd "$(dirname "$1")/../.." && pwd); }

valid_tag() {
    case "$1" in ''|*[!v0-9.rc-]*) return 1 ;; esac
    printf '%s\n' "$1" | grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-rc\.[1-9][0-9]*)?$'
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

