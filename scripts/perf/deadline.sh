#!/bin/sh
# Run from the candidate checkout on the Linux release-performance runner.
set -eu

baseline=ab3ccb03f204537b401bfc8368994d20dfb5a7ca
output=${1:?output directory required}
mkdir -p "$output"
output=$(cd "$output" && pwd)
candidate=$(pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
git archive "$baseline" -o "$scratch/baseline.tar"
mkdir "$scratch/baseline"
tar -xf "$scratch/baseline.tar" -C "$scratch/baseline"
rm "$scratch/baseline.tar"
cp src/harness/deadline_perf.rs "$scratch/baseline/src/harness/"
cat >> "$scratch/baseline/src/harness/mod.rs" <<'RUST'

#[cfg(test)]
mod deadline_perf;
RUST

collect() {
    tree=$1
    label=$2
    revision=$3
    (
        cd "$tree"
        AETHER_DEADLINE_REV="$label" CARGO_TARGET_DIR="$candidate/target" \
            cargo test --locked --release perf_deadline_overshoot -- \
            --ignored --nocapture --test-threads 1 > "$output/$label.txt" 2>&1
    ) || { cat "$output/$label.txt"; return 1; }
    python3 - "$revision" "$output/$label.txt" > "$output/$label.json" <<'PY'
import json
import sys

revision, logfile = sys.argv[1:]
with open(logfile) as log:
    probes = [
        json.loads(line.split("deadline-overshoot ", 1)[1])
        for line in log
        if "deadline-overshoot " in line
    ]
assert len(probes) == 3, probes
json.dump({"revision": revision, "probes": probes}, sys.stdout, indent=2)
PY
}

collect "$candidate" candidate "$(git rev-parse HEAD)"
collect "$scratch/baseline" ab3ccb0 "$baseline"
python3 - "$output" > "$output/comparison.json" <<'PY'
import json
import sys
from pathlib import Path

directory = Path(sys.argv[1])
baseline = json.loads((directory / "ab3ccb0.json").read_text())
candidate = json.loads((directory / "candidate.json").read_text())
rows = []
for base, changed in zip(baseline["probes"], candidate["probes"]):
    assert base["phase"] == changed["phase"]
    row = {"phase": base["phase"]}
    for percentile in ("p50_ms", "p95_ms"):
        row[percentile] = {
            "baseline": base[percentile],
            "candidate": changed[percentile],
            "delta": changed[percentile] - base[percentile],
        }
    rows.append(row)
json.dump({"baseline": baseline["revision"], "candidate": candidate["revision"], "results": rows},
          sys.stdout, indent=2)
PY
cat "$output/comparison.json"
