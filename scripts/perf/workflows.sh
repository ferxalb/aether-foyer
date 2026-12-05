#!/bin/sh
# Search-plus-read workflows against contextual search (cut 005.3.3; docs/ade/PERF-005.md).
# Builds the GPUI-free benchmark in benches/retrieval for this checkout and runs identical
# evidence-gathering tasks as four workflows, writing workflows.json to the output directory:
# evidence coverage, result bytes, tool calls and tool latency for each. Runs on macOS,
# Windows (Git Bash) and Linux.
set -eu

output=${1:?output directory required}
samples=${WORKFLOW_SAMPLES:-30}
mkdir -p "$output"
output=$(cd "$output" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

target="$(pwd)/target/retrieval-bench/candidate"
cargo build --locked --release --manifest-path benches/retrieval/Cargo.toml \
    --target-dir "$target"
bench="$target/release/foyer-retrieval-bench"
"$bench" workflows --fixture "$scratch/fixture" --samples "$samples" \
    --revision "$(git rev-parse HEAD)" > "$output/workflows.json"
cat "$output/workflows.json"
