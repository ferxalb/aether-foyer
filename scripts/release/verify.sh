#!/bin/sh
# Gate run by CI before anything is built or signed: the tag must be a stable or RC version that
# matches Cargo.toml, ship a lockfile and point at a commit that is on main.
# Usage: verify.sh vX.Y.Z   (run from a checkout of the tag with full history)
set -eu
. "$(dirname "$0")/lib.sh"
[ "$#" -eq 1 ] || fail 'Usage: verify.sh TAG'
tag=$1
valid_tag "$tag" || fail 'Expected a version such as v0.0.2 or v0.0.2-rc.1.'
root=$(repo_root "$0")
[ "v$(cargo_version "$root/Cargo.toml")" = "$tag" ] || fail "Tag $tag does not match the Cargo.toml version."
[ -f "$root/Cargo.lock" ] || fail 'Release has no Cargo.lock.'
git -C "$root" merge-base --is-ancestor HEAD origin/main || fail "The commit tagged $tag is not on main."
printf 'Verified %s at %s\n' "$tag" "$(git -C "$root" rev-parse HEAD)"
