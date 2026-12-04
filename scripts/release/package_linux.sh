#!/bin/sh
# Package a built Linux executable as a tarball with a SHA-256 file. It never signs,
# uploads or publishes. Usage: sh scripts/release/package_linux.sh <binary> <out-dir>
set -eu

bin=${1:?usage: package_linux.sh <binary> <out-dir>}
out=${2:?usage: package_linux.sh <binary> <out-dir>}
root=$(cd "$(dirname "$0")/../.." && pwd)
. "$root/scripts/release/lib.sh"

[ -x "$bin" ] || { echo "package_linux.sh: $bin is not executable" >&2; exit 1; }
version=$(cargo_version "$root/Cargo.toml")
[ "$("$bin" --version)" = "aether-foyer $version" ] || {
    echo "package_linux.sh: binary version does not match Cargo.toml ($version)" >&2
    exit 1
}
case $(uname -m) in
    x86_64|amd64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    *) echo "package_linux.sh: unsupported architecture $(uname -m)" >&2; exit 1 ;;
esac

name="aether-foyer-$version-linux-$arch"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name/bin" "$stage/$name/share" "$out"
cp "$bin" "$stage/$name/bin/aether-foyer"
cp "$root/scripts/remote/headless.sh" "$stage/$name/share/headless.sh"
cp "$root/README.md" "$root/docs/remote.md" "$stage/$name/share/"
tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
(cd "$out" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
echo "$out/$name.tar.gz"
