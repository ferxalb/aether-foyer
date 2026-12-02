#!/bin/sh
# Compares two builds of Foyer on the same machine and virtual display: time to first frame,
# idle CPU after startup and resident memory, each over the same workload. Optionally (third
# argument "agent") also measures the CPU a scripted fixture agent turn costs the app,
# which is harness plus rendering with no provider latency (the provider answers instantly).
#
# Dev only. Needs Xvfb (software Vulkan on Linux, so absolute numbers are not GPU numbers).
# Usage: scripts/perf/compare.sh <baseline-binary> <candidate-binary> [runs]
set -eu

base=${1:?baseline binary}
cand=${2:?candidate binary}
runs=${3:-10}
display=${CAPTURE_DISPLAY:-:95}
repo=$(cd "$(dirname "$0")/../.." && pwd)
tick=$(getconf CLK_TCK)

Xvfb "$display" -screen 0 1400x900x24 >/dev/null 2>&1 &
xvfb=$!
work=$(mktemp -d)
app=
cleanup() {
	[ -n "$app" ] && kill "$app" 2>/dev/null || true
	kill "$xvfb" 2>/dev/null || true
	rm -rf "$work"
}
trap cleanup EXIT INT TERM
export DISPLAY="$display"
sleep 2

cpu() { awk '{print $14 + $15}' "/proc/$1/stat"; }
rss() { awk '/VmRSS/ {print $2}' "/proc/$1/status"; }

# One launch: <binary> <label> <demo mode or "-">. Prints label, first frame (ms), idle CPU (%)
# over 10 s starting 5 s after launch, RSS (KiB), and for a demo, CPU (ms) in its first 8 s.
launch() {
	cfg="$work/cfg"
	rm -rf "$cfg"
	mkdir -p "$cfg"
	printf 'appearance=dark\nwindow=0,0,1280,800\nproject=aether-foyer\t%s\nselected=0\n' \
		"$repo" >"$cfg/config"
	if [ "$3" = - ]; then
		HOME="$work" AETHER_CONFIG_DIR="$cfg" AETHER_TIMING=1 "$1" >"$work/log" 2>&1 &
	else
		HOME="$work" TMPDIR="$work" AETHER_DEMO="$3" AETHER_TIMING=1 "$1" >"$work/log" 2>&1 &
	fi
	app=$!
	if [ "$3" = - ]; then
		sleep 5
		c0=$(cpu "$app")
		sleep 10
		c1=$(cpu "$app")
		idle=$(awk -v a="$c0" -v b="$c1" -v t="$tick" 'BEGIN {printf "%.2f", (b - a) / t / 10 * 100}')
		extra=-
	else
		sleep 8
		extra=$(awk -v a="$(cpu "$app")" -v t="$tick" 'BEGIN {printf "%d", a / t * 1000}')
		idle=-
	fi
	mem=$(rss "$app")
	kill "$app" 2>/dev/null || true
	wait "$app" 2>/dev/null || true
	app=
	first=$(sed -n 's/^first frame: \(.*\)$/\1/p' "$work/log" | head -1)
	echo "$2 first_frame=$first idle_cpu_pct=$idle rss_kib=$mem demo_cpu_ms=$extra"
}

i=0
while [ "$i" -lt "$runs" ]; do
	i=$((i + 1))
	# Alternate the order so neither build always runs on a warmer cache.
	if [ $((i % 2)) -eq 0 ]; then
		launch "$base" baseline -
		launch "$cand" candidate -
	else
		launch "$cand" candidate -
		launch "$base" baseline -
	fi
done
if [ "${4:-}" = agent ]; then
	i=0
	while [ "$i" -lt "$runs" ]; do
		i=$((i + 1))
		launch "$base" baseline-demo-new new
		launch "$cand" candidate-demo-new new
		launch "$cand" candidate-demo-agent agent
	done
fi
