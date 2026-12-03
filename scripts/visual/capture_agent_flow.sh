#!/bin/sh
# Records one agent interaction end to end in the real app, with the scripted fixture provider
# (demo mode; no model, network or key): the turn streams and stops at an edit waiting for
# approval, Allow once is clicked with the pointer, the tool result and the answer appear, a
# follow-up question is typed into the composer and answered from the same session, and the
# window is narrowed to a compact width. Screenshots at each stage plus flow.mp4 (with ffmpeg).
#
# Graded objectively: the fixture file must be unchanged before the click and fixed after it.
# Pointer positions are for the 1280x800 window this script sets at the screen's origin (Allow
# once, then the composer); ALLOW_X/ALLOW_Y and COMPOSER_X/COMPOSER_Y override them.
# Needs what capture.sh needs. Usage: scripts/visual/capture_agent_flow.sh <binary> <out-dir>
set -eu

bin=${1:?binary}
out=${2:?output directory}
mkdir -p "$out"
display=${CAPTURE_DISPLAY:-:94}
Xvfb "$display" -screen 0 1400x900x24 >/dev/null 2>&1 &
xvfb=$!
app=
rec=
home=$(mktemp -d)
cleanup() {
	[ -n "$rec" ] && kill -INT "$rec" 2>/dev/null && wait "$rec" 2>/dev/null || true
	[ -n "$app" ] && kill "$app" 2>/dev/null || true
	kill "$xvfb" 2>/dev/null || true
	rm -rf "$home"
}
trap cleanup EXIT INT TERM
export DISPLAY="$display"
sleep 2

if command -v ffmpeg >/dev/null 2>&1; then
	ffmpeg -loglevel error -y -f x11grab -framerate 10 -video_size 1400x900 -i "$display" \
		-pix_fmt yuv420p "$out/flow.mp4" &
	rec=$!
fi

mkdir -p "$home/cfg"
HOME="$home" TMPDIR="$home" AETHER_CONFIG_DIR="$home/cfg" AETHER_DEMO=agentapproval "$bin" \
	>"$out/flow.log" 2>&1 &
app=$!
win=
tries=0
while [ -z "$win" ]; do
	tries=$((tries + 1))
	[ "$tries" -gt 60 ] && { echo "window never appeared" >&2; exit 1; }
	sleep 1
	win=$(xdotool search --name "AETHER" 2>/dev/null | tail -1 || true)
done
xdotool windowmove "$win" 0 0
xdotool windowsize "$win" 1280 800
sleep 5

file=$(find "$home" -path '*foyer-fixture-demo-*/project/lib/math.sh' | head -1)
[ -n "$file" ] || { echo "fixture project not found" >&2; exit 1; }
grep -q '\$1 - \$2' "$file" || { echo "FAIL: the file changed before approval" >&2; exit 1; }
import -window "$win" "$out/04-flow-awaiting-approval.png"

xdotool mousemove "${ALLOW_X:-401}" "${ALLOW_Y:-649}" click 1
sleep 3
grep -q '\$1 + \$2' "$file" || { echo "FAIL: Allow once did not apply the edit" >&2; exit 1; }
echo "PASS: edit applied only after Allow once"
import -window "$win" "$out/05-flow-applied.png"

xdotool mousemove "${COMPOSER_X:-800}" "${COMPOSER_Y:-715}" click 1
sleep 0.5
xdotool type --delay 30 'What did you change in the previous turn?'
sleep 0.5
import -window "$win" "$out/06-flow-composer-typed.png"
xdotool key Return
sleep 3
import -window "$win" "$out/07-flow-follow-up.png"

xdotool windowsize "$win" 760 720
sleep 2
import -window "$win" "$out/08-flow-compact.png"
sleep 1
echo "screenshots in $out"
