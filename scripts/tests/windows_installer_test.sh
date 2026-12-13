#!/bin/sh
# Install, run, reinstall and uninstall the per-user Windows installer in a throwaway folder.
# Runs under Git Bash on a Windows runner; nothing outside the temp folder and Foyer's own
# per-user registry keys is touched, and the keys are removed again.
# Usage: windows_installer_test.sh <setup.exe> [version]   (default: the Cargo.toml version)
set -eu

setup=${1:?usage: windows_installer_test.sh <setup.exe> [version]}
here=$(cd "$(dirname "$0")" && pwd)
. "$here/../release/lib.sh"
version=${2:-$(cargo_version "$here/../../Cargo.toml")}
# Git Bash rewrites arguments that look like POSIX paths (`/S`); keep them as written.
export MSYS2_ARG_CONV_EXCL='*'

[ -f "$setup" ] || fail "$setup does not exist"
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
target="$dir/Foyer"
native=$(cygpath -w "$target")
key='HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Foyer'

"$setup" /S "/D=$native"
[ -f "$target/aether-foyer.exe" ] || fail 'the executable was not installed'
[ -f "$target/LICENSE" ] || fail 'LICENSE was not installed'
[ -f "$target/NOTICE" ] || fail 'NOTICE was not installed'
[ -f "$target/THIRD_PARTY_NOTICES.md" ] || fail 'THIRD_PARTY_NOTICES.md was not installed'
[ -f "$target/licenses/Geist-OFL.txt" ] || fail 'Geist-OFL.txt was not installed'
[ -f "$target/licenses/OpenMono-OFL.txt" ] || fail 'OpenMono-OFL.txt was not installed'
[ -f "$target/licenses/Hugeicons-LICENSE.md" ] || fail 'Hugeicons-LICENSE.md was not installed'
[ -f "$target/Uninstall.exe" ] || fail 'the uninstaller was not installed'
[ "$("$target/aether-foyer.exe" --version | tr -d '\r')" = "aether-foyer $version" ] || fail 'wrong version installed'
reg query "$key" /v DisplayVersion | grep -q "$version" || fail 'the uninstall entry has the wrong version'

# Installing over an existing copy (an update by hand) must work and keep one clean install.
"$setup" /S "/D=$native"
[ "$("$target/aether-foyer.exe" --version | tr -d '\r')" = "aether-foyer $version" ] || fail 'reinstall broke the executable'

# `_?=` runs the uninstaller in place and waits for it (it cannot delete itself then).
"$target/Uninstall.exe" /S "_?=$native"
[ ! -e "$target/aether-foyer.exe" ] || fail 'the executable survived uninstall'
[ ! -e "$target/README.md" ] || fail 'the readme survived uninstall'
[ ! -e "$target/LICENSE" ] || fail 'LICENSE survived uninstall'
[ ! -e "$target/NOTICE" ] || fail 'NOTICE survived uninstall'
[ ! -e "$target/THIRD_PARTY_NOTICES.md" ] || fail 'THIRD_PARTY_NOTICES.md survived uninstall'
[ ! -e "$target/licenses" ] || fail 'licenses directory survived uninstall'
if reg query "$key" >/dev/null 2>&1; then fail 'the uninstall entry survived uninstall'; fi
echo "Windows installer verified: $version"
