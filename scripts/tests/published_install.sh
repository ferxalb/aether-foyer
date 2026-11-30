#!/bin/sh
# Install a really published release into a throwaway HOME and run the native executable.
# Usage: published_install.sh [vX.Y.Z]   (empty selects the latest release)
set -eu
tag=${1:-}
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
export HOME=$home
installer=$(cd "$(dirname "$0")/../.." && pwd)/scripts/install.sh
sh "$installer" install ${tag:+"$tag"}
installed=$(sh "$installer" status)
[ -z "$tag" ] || [ "$installed" = "$tag" ] || { echo "Installed $installed, expected $tag" >&2; exit 1; }
app="$HOME/Applications/Foyer.app/Contents/MacOS/aether-foyer"
[ "$("$app" --version)" = "aether-foyer ${installed#v}" ] || { echo 'Executable reports the wrong version' >&2; exit 1; }
sh "$installer" update "$installed"
echo "Published installation and native executable verified: $installed"
