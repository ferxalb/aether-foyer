#!/bin/sh
# Captures agent turns on the work surface with the scripted fixture provider (demo mode):
# a finished read-only turn, and an edit waiting for approval, in both themes. No model,
# network or API key is involved; the screenshots show the provider labeled as a fixture.
#
# Needs what capture.sh needs. Usage: scripts/visual/capture_agent.sh <binary> <out-dir>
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

# One demo run: <mode> <dark|light> <screenshot name>.
shot() {
	cfg="$home/$1-$2"
	mkdir -p "$cfg"
	HOME="$home" TMPDIR="$home" AETHER_CONFIG_DIR="$cfg" AETHER_DEMO="$1" "$bin" >"$out/$3.log" 2>&1 &
	app=$!
	win=
	tries=0
	while [ -z "$win" ]; do
		tries=$((tries + 1))
		[ "$tries" -gt 60 ] && { echo "window never appeared" >&2; exit 1; }
		sleep 1
		win=$(xdotool search --name "AETHER" 2>/dev/null | tail -1 || true)
	done
	xdotool windowsize "$win" 1280 800
	sleep 4
	# Demo mode reads no configuration: the theme is switched through the command palette.
	if [ "$2" = light ]; then
		xdotool key ctrl+k
		sleep 0.5
		xdotool type --delay 20 'Theme: Light'
		sleep 0.3
		xdotool key Return
		sleep 1
	fi
	import -window "$win" "$out/$3.png"
	kill "$app" 2>/dev/null || true
	wait "$app" 2>/dev/null || true
	app=
}

shot agent dark 01-agent-turn-fixture
shot agentapproval dark 02-agent-approval-fixture
shot agentapproval light 03-agent-approval-light-fixture
echo "screenshots in $out"
