#!/bin/sh
# Context projection at growing history sizes (cut 005.3.4; docs/ade/PERF-005.md). Builds the
# GPUI-free benchmark in benches/retrieval for this checkout and writes accounting.json to the
# output directory: window-selection latency, projection bytes and the opaque payload's
# estimate contribution for 10 to 800 turns, plus the benchmark process's peak RSS. Linux and
# Windows report the peak from inside the process; on macOS a process cannot read its own, so
# the run is wrapped in `/usr/bin/time -l` and accounting-rss.json holds that. Runs on macOS,
# Windows (Git Bash) and Linux.
set -eu

output=${1:?output directory required}
samples=${ACCOUNTING_SAMPLES:-30}
mkdir -p "$output"
output=$(cd "$output" && pwd)

target="$(pwd)/target/retrieval-bench/candidate"
cargo build --locked --release --manifest-path benches/retrieval/Cargo.toml \
    --target-dir "$target"
bench="$target/release/foyer-retrieval-bench"
revision=$(git rev-parse HEAD)
if [ "$(uname -s)" = Darwin ] && [ -x /usr/bin/time ]; then
    /usr/bin/time -l -o "$output/time.txt" "$bench" accounting --samples "$samples" \
        --revision "$revision" > "$output/accounting.json"
    # macOS reports "maximum resident set size" in bytes.
    awk '/maximum resident set size/ { printf "{\"peak_rss_bytes\": %s, \"source\": \"/usr/bin/time -l\"}\n", $1 }' \
        "$output/time.txt" > "$output/accounting-rss.json"
    cat "$output/accounting-rss.json"
else
    "$bench" accounting --samples "$samples" --revision "$revision" > "$output/accounting.json"
fi
cat "$output/accounting.json"
