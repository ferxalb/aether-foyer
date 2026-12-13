#!/bin/sh
# Drives the real Foyer binary under a virtual X display and saves screenshots of the work
# surface, the terminals view, both themes and a compact window. Input is real X11 keystrokes
# and clicks (xdotool); every command shown is really executed in the project folder.
#
# Needs: Xvfb, xdotool, ImageMagick (import), a Vulkan driver (Mesa lavapipe works without a
# GPU) and a debug or release build. Usage: scripts/visual/capture.sh <binary> <out-dir>
set -eu

bin=${1:?binary}
out=${2:?output directory}
repo=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$out"
cfg=$(mktemp -d)
display=${CAPTURE_DISPLAY:-:97}

Xvfb "$display" -screen 0 1400x900x24 >/dev/null 2>&1 &
xvfb=$!
app=
cleanup() {
	[ -n "$app" ] && kill "$app" 2>/dev/null || true
	kill "$xvfb" 2>/dev/null || true
	rm -rf "$cfg"
}
trap cleanup EXIT INT TERM
export DISPLAY="$display"
sleep 2

printf 'appearance=dark\nwindow=0,0,1280,800\nproject=aether-foyer\t%s\nproject=notes\t\nselected=0\n' \
	"$repo" >"$cfg/config"
AETHER_CONFIG_DIR=$cfg "$bin" >"$out/app.log" 2>&1 &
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
sleep 3

snap() { sleep "${2:-1}"; import -window "$win" "$out/$1.png"; }
run() { xdotool type --delay 15 "$1"; xdotool key Return; }

snap 01-work-empty 1
run 'git log --oneline -5'
run 'ls src/work'
run 'git checkout does-not-exist'
snap 02-success-and-failure 2
run 'echo "watching"; sleep 120'
snap 03-running 2
xdotool key ctrl+period
snap 04-cancelled 2
xdotool key ctrl+slash
run 'explain why checkout failed'
xdotool key ctrl+slash
snap 05-instruction-not-sent 1
xdotool key ctrl+shift+j
snap 06-terminals-launcher 1
xdotool key ctrl+shift+t
sleep 2
run 'git status --short | head -5'
xdotool key ctrl+shift+d
sleep 2
run 'echo second pane'
snap 07-terminals-split 2
xdotool key ctrl+shift+j
snap 08-back-to-work 1
xdotool key ctrl+k
sleep 0.5
xdotool type --delay 20 'Theme: Light'
sleep 0.3
xdotool key Return
snap 09-light 1
xdotool windowsize "$win" 700 480
snap 10-compact-light 2
echo "screenshots in $out"
