#!/bin/sh
# Write the GitHub release notes for a tag: an optional hand-written intro from
# docs/releases/<tag>.md, the commits since the previous release (like GitHub's "What's
# Changed", but from commits because work lands on main without pull requests) and a
# comparison link. Run from a checkout with full history and tags.
# Usage: notes.sh vX.Y.Z   (FOYER_NOTES_REV overrides the revision to read, for dry runs)
set -eu
. "$(dirname "$0")/lib.sh"
[ "$#" -eq 1 ] || fail 'Usage: notes.sh TAG'
tag=$1
valid_tag "$tag" || fail 'Expected a version such as v0.0.2 or v0.0.2-rc.1.'
root=$(repo_root "$0")
rev=${FOYER_NOTES_REV:-$tag}
case $tag in
    *-rc.*) previous=$(git -C "$root" describe --tags --abbrev=0 "$rev^" 2>/dev/null || true) ;;
    *) previous=$(git -C "$root" describe --tags --abbrev=0 --exclude '*-rc.*' "$rev^" 2>/dev/null || true) ;;
esac
repo_url=https://github.com/${GH_REPO:-ferxalb/aether-foyer}
intro="$root/docs/releases/$tag.md"
[ ! -f "$intro" ] || { cat "$intro"; printf '\n'; }
if [ -n "$previous" ]; then
    printf '## What'\''s Changed\n'
    git -C "$root" log --no-merges --pretty='* %s (%h)' "$previous..$rev"
    printf '\n**Full Changelog**: %s/compare/%s...%s\n' "$repo_url" "$previous" "$tag"
else
    printf '## What'\''s Changed\n* First release.\n'
fi

printf '\n## Verify your download\n'
printf 'Download the matching `.minisig` file and [verify the package](%s/blob/%s/docs/installation.md#verify-a-download) before opening it. The signed `SHA256SUMS` covers all five packages and `latest.json`.\n' "$repo_url" "$tag"
printf 'macOS builds lack Apple Developer ID signing and notarization. Windows builds lack Authenticode signing.\n'
