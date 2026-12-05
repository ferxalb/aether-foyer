#!/bin/sh
# Concurrency widths for parallel reads (cut 005.3.2; docs/ade/PERF-005.md). Builds the
# GPUI-free benchmark in benches/retrieval for this checkout and times batches of real
# retrieval calls through the harness's ordered window at widths 1, 2, 4 and 8, writing
# parallel.json to the output directory. Runs on macOS, Windows (Git Bash) and Linux.
set -eu

output=${1:?output directory required}
samples=${PARALLEL_SAMPLES:-30}
mkdir -p "$output"
output=$(cd "$output" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

target="$(pwd)/target/retrieval-bench/candidate"
cargo build --locked --release --manifest-path benches/retrieval/Cargo.toml \
    --target-dir "$target"
bench="$target/release/foyer-retrieval-bench"
"$bench" parallel --fixture "$scratch/fixture" --samples "$samples" \
    --revision "$(git rev-parse HEAD)" > "$output/parallel.json"
cat "$output/parallel.json"
