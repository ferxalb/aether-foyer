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

name="foyer-v$version-linux-$arch"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name/bin" "$stage/$name/share/licenses" "$out"
cp "$bin" "$stage/$name/bin/aether-foyer"
cp "$root/scripts/remote/headless.sh" "$stage/$name/share/headless.sh"
cp "$root/foyer.pub" "$root/docs/installation.md" "$root/README.md" "$root/docs/remote.md" "$root/LICENSE" "$root/NOTICE" "$root/THIRD_PARTY_NOTICES.md" "$stage/$name/share/"
cp "$root/assets/fonts/OFL.txt" "$stage/$name/share/licenses/Geist-OFL.txt"
cp "$root/assets/fonts/OpenMono-OFL.txt" "$stage/$name/share/licenses/OpenMono-OFL.txt"
cp "$root/assets/icons/hugeicons/LICENSE.md" "$stage/$name/share/licenses/Hugeicons-LICENSE.md"
tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
(cd "$out" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
echo "$out/$name.tar.gz"
