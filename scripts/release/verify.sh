#!/bin/sh
# Gate run by CI before anything is built or signed: the tag must be a stable version that
# matches Cargo.toml, ship a lockfile, point at a commit on main and that commit must carry
# a signature GitHub reports as verified (web-flow commits and squash merges do).
# Usage: verify.sh vX.Y.Z   (checkout of the tag with full history; needs GH_TOKEN and GH_REPO)
set -eu
. "$(dirname "$0")/lib.sh"
[ "$#" -eq 1 ] || fail 'Usage: verify.sh TAG'
tag=$1
valid_tag "$tag" || fail 'Expected a stable version such as v0.0.1.'
root=$(repo_root "$0")
[ "v$(cargo_version "$root/Cargo.toml")" = "$tag" ] || fail "Tag $tag does not match the Cargo.toml version."
[ -f "$root/Cargo.lock" ] || fail 'Release has no Cargo.lock.'
git -C "$root" merge-base --is-ancestor HEAD origin/main || fail "The commit tagged $tag is not on main."
commit=$(git -C "$root" rev-parse HEAD)
verified=$(gh api "repos/${GH_REPO:?GH_REPO is required}/commits/$commit" --jq .commit.verification.verified) \
    || fail 'Could not read the commit signature from GitHub.'
[ "$verified" = true ] || fail "Commit $commit is not signed (GitHub does not report it as verified)."
printf 'Verified %s at %s\n' "$tag" "$commit"
