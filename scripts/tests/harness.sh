# Tiny test harness and macOS fixtures. Source it. Fixtures are built with the system C
# compiler and tools only; nothing here touches a real installation or signing key.
failures=0
check() { # check DESCRIPTION COMMAND...
    desc=$1; shift
    if "$@"; then printf 'ok   %s\n' "$desc"; else printf 'FAIL %s\n' "$desc"; failures=$((failures + 1)); fi
}
finish() { [ "$failures" -eq 0 ] || { printf '%s failure(s)\n' "$failures"; exit 1; }; printf 'all passed\n'; }
contains() { case $1 in *"$2"*) return 0 ;; esac; return 1; }
fails() { ! "$@"; }

tests_dir=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$tests_dir/../.." && pwd)

# make_slices DIR VERSION: DIR/arm64 and DIR/x86_64 print "aether-foyer VERSION".
make_slices() {
    printf '#include <stdio.h>\nint main(void) { puts("aether-foyer %s"); return 0; }\n' "$2" > "$1/main.c"
    for arch in arm64 x86_64; do
        cc -arch "$arch" -mmacosx-version-min=12.0 "$1/main.c" -o "$1/$arch"
    done
}

# make_release ROOT TAG: package fixtures for TAG into ROOT/dist.
make_release() {
    mkdir -p "$1/assets/brand" "$1/assets/fonts" "$1/assets/icons/hugeicons"
    printf icon > "$1/assets/brand/Foyer.icns"
    cp "$repo/LICENSE" "$repo/NOTICE" "$repo/THIRD_PARTY_NOTICES.md" "$1/"
    cp "$repo/assets/fonts/OFL.txt" "$repo/assets/fonts/OpenMono-OFL.txt" "$1/assets/fonts/"
    cp "$repo/assets/icons/hugeicons/LICENSE.md" "$1/assets/icons/hugeicons/"
    make_slices "$1" "${2#v}"
    FOYER_ROOT=$1 FOYER_ARM64=$1/arm64 FOYER_X86_64=$1/x86_64 sh "$repo/scripts/release/package.sh" "$2" >/dev/null
}
