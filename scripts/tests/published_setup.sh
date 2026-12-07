#!/bin/sh
# Download a really published Windows installer and run the installer test on it.
# Runs under Git Bash on a Windows runner.
# Usage: published_setup.sh [vX.Y.Z]   (empty selects the latest release; needs GH_REPO and GH_TOKEN)
set -eu
: "${GH_REPO:?Set GH_REPO to owner/repository}"
tag=${1:-}
[ -n "$tag" ] || tag=$(gh release view --json tagName --jq .tagName)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
gh release download "$tag" --pattern "foyer-$tag-windows-*-setup.exe" --dir "$work"
set -- "$work"/foyer-"$tag"-windows-*-setup.exe
[ -f "$1" ] || { echo 'The release has no Windows installer.' >&2; exit 1; }
sh "$(dirname "$0")/windows_installer_test.sh" "$1" "${tag#v}"
