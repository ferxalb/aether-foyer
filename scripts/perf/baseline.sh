#!/bin/sh
# Linux CI release measurements. Run from the checkout root after cargo build --release.
set -eu
out=${1:?absolute output directory}
case $out in /*) ;; *) echo "use an absolute output directory" >&2; exit 2 ;; esac
mkdir -p "$out"
[ ! -e "$out/environment.txt" ] || { echo "use a fresh output directory" >&2; exit 2; }
# The Ubuntu CI image installs Mesa's CPU Vulkan driver.
set -- /usr/share/vulkan/icd.d/lvp_icd*.json
VK_DRIVER_FILES=$1
export VK_DRIVER_FILES
bin=target/release/aether-foyer
{
    printf "commit_sha=%s\n" "$(git rev-parse HEAD)"
    printf "vulkan_driver=%s\n" "$VK_DRIVER_FILES"
    git status --porcelain --untracked-files=no
    uname -srm
    lscpu
    awk '/MemTotal/ {print}' /proc/meminfo
    rustc -Vv
    sha256sum "$bin"
} > "$out/environment.txt"

status=0
"$bin" --agent-eval --perf-samples 30 --json "$out/eval.json" >"$out/eval.txt" || status=1
sh scripts/perf/compare.sh - "$bin" 20 >"$out/window.txt" || status=1
python3 - "$out" <<'PY' || status=1
import json
import sys
from collections import defaultdict
from pathlib import Path

out = Path(sys.argv[1])
samples = defaultdict(list)
lines = (out / "window.txt").read_text().splitlines()
if len(lines) != 20:
    raise SystemExit(f"Expected 20 launches, got {len(lines)}")
for line in lines:
    _, first, cpu, rss, _ = line.split()
    duration = first.split("=")[1]
    for unit, multiplier in [("ms", 1), ("µs", .001), ("ns", .000001), ("s", 1000)]:
        if duration.endswith(unit):
            samples["first_frame_ms"].append(float(duration[:-len(unit)]) * multiplier)
            break
    else:
        raise ValueError(duration)
    for field in (cpu, rss):
        name, value = field.split("=")
        samples[name].append(float(value))

summary = {}
for name, values in samples.items():
    values.sort()
    n = len(values)
    summary[name] = {"samples": n, "p50": values[(n * 50 + 99) // 100 - 1],
                     "p95": values[(n * 95 + 99) // 100 - 1]}
(out / "window.json").write_text(json.dumps(summary, indent=2) + "\n")
PY
AETHER_PERF_OUT="$out/frame-probes.txt" cargo test --release --locked perf_ -- --ignored --nocapture --test-threads 1 >"$out/frames.txt" 2>&1 || status=1
if [ -s "$out/frame-probes.txt" ]; then
    # Existing GPUI probes prefix their records for discovery in test output.
    sed -n 's/^PERF //p' "$out/frame-probes.txt" > "$out/frames.jsonl"
else
    status=1
fi
exit "$status"
