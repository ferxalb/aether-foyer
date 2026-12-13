#!/bin/sh
# Build the per-user Windows installer (NSIS) around a built executable. It never signs,
# uploads or publishes. Runs under Git Bash on a Windows runner with NSIS installed.
# Usage: sh scripts/release/package_windows_installer.sh <aether-foyer.exe> <out-dir>
set -eu

bin=${1:?usage: package_windows_installer.sh <exe> <out-dir>}
out=${2:?usage: package_windows_installer.sh <exe> <out-dir>}
root=$(cd "$(dirname "$0")/../.." && pwd)
. "$root/scripts/release/lib.sh"

[ -f "$bin" ] || fail "$bin does not exist"
# NSIS resolves `File` relative to the script's folder, so hand it an absolute path.
bin="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
version=$(cargo_version "$root/Cargo.toml")
[ "$("$bin" --version | tr -d '\r')" = "aether-foyer $version" ] || \
    fail "binary version does not match Cargo.toml ($version)"
case $(uname -m) in
    x86_64|amd64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    *) fail "unsupported architecture $(uname -m)" ;;
esac

makensis=$(command -v makensis 2>/dev/null || true)
for candidate in '/c/Program Files (x86)/NSIS/makensis.exe' '/c/Program Files/NSIS/makensis.exe'; do
    [ -n "$makensis" ] || { [ -x "$candidate" ] && makensis=$candidate; }
done
[ -n "$makensis" ] || fail 'makensis (NSIS) is not installed'

mkdir -p "$out"
installer="$(cd "$out" && pwd)/foyer-v$version-windows-$arch-setup.exe"
rm -f "$installer"
# NSIS wants Windows paths; Git Bash provides cygpath.
native() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else printf '%s' "$1"; fi; }
"$makensis" -V2 \
    "-DVERSION=$version" "-DEXE=$(native "$bin")" "-DREADME=$(native "$root/README.md")" \
    "-DROOT=$(native "$root")" \
    "-DOUT=$(native "$installer")" "$(native "$root/scripts/release/windows/foyer.nsi")"
[ -s "$installer" ] || fail 'the installer was not created'
echo "$installer"
