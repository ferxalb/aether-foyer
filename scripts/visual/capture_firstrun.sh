#!/bin/sh
# Clean-install and update checks of the real binary under a virtual display. Launch 1 has no
# configuration (a first launch): the welcome is captured and the saved configuration must say
# `onboarding=pending` with no project. Launch 2 starts from a configuration written before
# onboarding existed (an existing user after an update): it is captured and, once Foyer saves,
# must say `onboarding=done` and still list the same project. Frames are software-rendered;
# nothing here establishes macOS behavior.
#
# Needs what capture.sh needs. Usage: scripts/visual/capture_firstrun.sh <binary> <out-dir>
set -eu

bin=${1:?binary}
out=${2:?output directory}
mkdir -p "$out"
display=${CAPTURE_DISPLAY:-:96}
Xvfb "$display" -screen 0 1400x900x24 >/dev/null 2>&1 &
xvfb=$!
app=
home=$(mktemp -d)
cleanup() {
	[ -n "$app" ] && kill "$app" 2>/dev/null || true
	kill "$xvfb" 2>/dev/null || true
	rm -rf "$home"
}
trap cleanup EXIT INT TERM
export DISPLAY="$display"
sleep 2

# launch <config dir> <label>: starts the app and waits for its window ($win).
launch() {
	HOME="$home" AETHER_CONFIG_DIR="$1" "$bin" >"$out/$2.log" 2>&1 &
	app=$!
	win=
	tries=0
	while [ -z "$win" ]; do
		tries=$((tries + 1))
		[ "$tries" -gt 60 ] && { echo "$2: window never appeared" >&2; exit 1; }
		sleep 1
		win=$(xdotool search --name "AETHER" 2>/dev/null | tail -1 || true)
	done
	xdotool windowsize "$win" 1280 800
	sleep 3
	# A resize is a saved change; wait out the save's debounce.
	xdotool windowsize "$win" 1281 800
	sleep 3
}
stop() {
	kill "$app" 2>/dev/null || true
	wait "$app" 2>/dev/null || true
	app=
}

fresh="$home/fresh"
mkdir -p "$fresh"
launch "$fresh" first-run
import -window "$win" "$out/first-run.png"
stop
grep -q '^onboarding=pending$' "$fresh/config" || { echo "first launch: onboarding is not pending" >&2; cat "$fresh/config" >&2; exit 1; }
if grep -q '^project=' "$fresh/config"; then echo "first launch saved a project" >&2; exit 1; fi

existing="$home/existing"
mkdir -p "$existing"
printf 'appearance=dark\nwindow=0,0,1280,800\nproject=notes\t\nselected=0\n' >"$existing/config"
launch "$existing" existing-user
import -window "$win" "$out/existing-user.png"
stop
grep -q '^onboarding=done$' "$existing/config" || { echo "existing user: not marked done" >&2; cat "$existing/config" >&2; exit 1; }
grep -q '^project=notes' "$existing/config" || { echo "existing user: project lost" >&2; exit 1; }
echo "first-run and existing-user checks passed" | tee "$out/result.txt"
