#!/bin/sh
# Fails if a commit tracks generated build output: Cargo target directories (any name, e.g. a
# second CARGO_TARGET_DIR used for baseline benchmarks), compiled Rust artifacts, or any file
# larger than 5 MB that is not on the allowlist below.
# Usage: scripts/check_tracked_artifacts.sh [commit]   (default HEAD)
set -eu

rev=${1:-HEAD}
limit=5242880
# Large files that are tracked on purpose (none exceed the limit today).
allow='^$'

bad=$(git ls-tree -r -l "$rev" | awk -v limit="$limit" -v allow="$allow" '
	{
		size = $4
		path = $0; sub(/^[^\t]*\t/, "", path)
		if (path ~ /(^|\/)target(-[^\/]*)?\// ||
		    path ~ /(^|\/)(CACHEDIR\.TAG|\.rustc_info\.json|\.cargo-lock)$/ ||
		    path ~ /\/(\.fingerprint|incremental)\// ||
		    path ~ /\.(rlib|rmeta|o|obj|a|so|dylib|dll|pdb|exe)$/) {
			print "build artifact: " path
		} else if (size != "-" && size + 0 > limit && path !~ allow) {
			print "file over 5 MB: " path " (" size " bytes)"
		}
	}')

if [ -n "$bad" ]; then
	echo "$bad" | head -n 20
	echo "$(echo "$bad" | wc -l | tr -d ' ') generated or oversized file(s) tracked in $rev" >&2
	exit 1
fi
echo "no generated build artifacts tracked in $rev"
