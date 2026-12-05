#!/bin/sh
# Same-runner retrieval comparison (cut 005.3.1; docs/ade/PERF-005.md). Builds the GPUI-free
# benchmark in benches/retrieval against this checkout and against a baseline tree (default
# origin/main), runs both on one shared fixture and writes baseline.json, candidate.json and
# comparison.json to the output directory. Runs on macOS, Windows (Git Bash) and Linux.
set -eu

output=${1:?output directory required}
baseline=${2:-origin/main}
samples=${RETRIEVAL_SAMPLES:-30}
mkdir -p "$output"
output=$(cd "$output" && pwd)
candidate=$(pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

base_rev=$(git rev-parse "$baseline^{commit}")
git archive "$base_rev" src/harness -o "$scratch/baseline.tar"
mkdir "$scratch/baseline"
tar -xf "$scratch/baseline.tar" -C "$scratch/baseline"
rm "$scratch/baseline.tar"
mkdir -p "$scratch/baseline/benches/retrieval"
cp -R benches/retrieval/Cargo.toml benches/retrieval/Cargo.lock benches/retrieval/src \
    "$scratch/baseline/benches/retrieval/"
tools="$scratch/baseline/src/harness/tools"
features=
if [ ! -f "$tools/search.rs" ]; then
    features="--features baseline"
    # The baseline keeps `bounded` in tools/mod.rs; bound.rs is the same function, moved.
    cp src/harness/tools/bound.rs "$tools/"
elif [ ! -f "$tools/context.rs" ]; then
    # Before cut 005.3.3: no contextual search, so no workflow comparison in that build.
    features="--features before_context"
fi

# The benchmark crate also compiles ordered.rs (cut 005.3.2); older baselines lack it.
if [ ! -f "$tools/ordered.rs" ]; then
    cp src/harness/tools/ordered.rs "$tools/"
fi

# And footprint.rs and eval/rss.rs (cut 005.3.4).
[ -f "$scratch/baseline/src/harness/footprint.rs" ] || cp src/harness/footprint.rs "$scratch/baseline/src/harness/"
mkdir -p "$scratch/baseline/src/harness/eval"
[ -f "$scratch/baseline/src/harness/eval/rss.rs" ] || cp src/harness/eval/rss.rs "$scratch/baseline/src/harness/eval/"

target="$candidate/target/retrieval-bench"
cargo build --locked --release --manifest-path benches/retrieval/Cargo.toml \
    --target-dir "$target/candidate"
# shellcheck disable=SC2086
cargo build --locked --release --manifest-path "$scratch/baseline/benches/retrieval/Cargo.toml" \
    $features --target-dir "$target/baseline"

bench=foyer-retrieval-bench
fixture="$scratch/fixture"
"$target/candidate/release/$bench" run --fixture "$fixture" --samples 1 --label warmup > /dev/null
"$target/baseline/release/$bench" run --fixture "$fixture" --samples "$samples" \
    --label baseline --revision "$base_rev" > "$output/baseline.json"
"$target/candidate/release/$bench" run --fixture "$fixture" --samples "$samples" \
    --label candidate --revision "$(git rev-parse HEAD)" > "$output/candidate.json"
"$target/candidate/release/$bench" compare "$output/baseline.json" "$output/candidate.json" \
    > "$output/comparison.json"
cat "$output/comparison.json"
