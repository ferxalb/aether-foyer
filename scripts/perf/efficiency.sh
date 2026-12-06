#!/bin/sh
# End-to-end efficiency of long evidence-gathering sessions (cut 005.3.9; docs/ade/PERF-005.md).
# Builds the GPUI-free benchmark in benches/retrieval for this checkout and runs the
# reconstructed-baseline, parallel and current tool-use profiles as 120-turn sessions under the real
# window selection, writing efficiency.json to the output directory: verified success, tool
# calls, result bytes, tool latency, estimated prompt tokens, reusable prefix, window moves
# and peak RSS. Linux and Windows report the peak from inside the process; on macOS a process
# cannot read its own, so the run is wrapped in `/usr/bin/time -l` and efficiency-rss.json
# holds that. Runs on macOS, Windows (Git Bash) and Linux.
set -eu

output=${1:?output directory required}
samples=${EFFICIENCY_SAMPLES:-30}
mkdir -p "$output"
output=$(cd "$output" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

target="$(pwd)/target/retrieval-bench/candidate"
cargo build --locked --release --manifest-path benches/retrieval/Cargo.toml \
    --target-dir "$target"
bench="$target/release/foyer-retrieval-bench"
revision=$(git rev-parse HEAD)
if [ "$(uname -s)" = Darwin ] && [ -x /usr/bin/time ]; then
    /usr/bin/time -l -o "$output/efficiency-time.txt" "$bench" efficiency \
        --fixture "$scratch/fixture" --samples "$samples" --revision "$revision" \
        > "$output/efficiency.json"
    # macOS reports "maximum resident set size" in bytes.
    awk '/maximum resident set size/ { printf "{\"peak_rss_bytes\": %s, \"source\": \"/usr/bin/time -l\"}\n", $1 }' \
        "$output/efficiency-time.txt" > "$output/efficiency-rss.json"
    cat "$output/efficiency-rss.json"
else
    "$bench" efficiency --fixture "$scratch/fixture" --samples "$samples" \
        --revision "$revision" > "$output/efficiency.json"
fi
cat "$output/efficiency.json"
