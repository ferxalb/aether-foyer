#!/bin/sh
# Milestone 004 captures of the real app (demo mode, fixture data, software rendering): the
# empty session, the component gallery (with an activity group opened and closed) in both themes and a compact window, a 10,000-item history and rapid
# scrolling through it, a paced fixture stream (recorded), typing and scrolling away while it
# streams, a diff approval through the real harness, the inspector opening and closing, and
# OpenMono in a terminal. Every fixture is labeled in the app. Frames are software-rendered
# under Xvfb: nothing here measures or establishes macOS or GPU behavior.
#
# Needs what capture.sh needs, plus ffmpeg for the recordings.
# Usage: scripts/visual/capture_ui.sh <binary> <out-dir>
set -eu

bin=${1:?binary}
out=${2:?output directory}
mkdir -p "$out"
display=${CAPTURE_DISPLAY:-:95}
Xvfb "$display" -screen 0 1400x1000x24 >/dev/null 2>&1 &
xvfb=$!
app=
rec=
home=$(mktemp -d)
cleanup() {
	[ -n "$rec" ] && kill -INT "$rec" 2>/dev/null || true
	[ -n "$app" ] && kill "$app" 2>/dev/null || true
	kill "$xvfb" 2>/dev/null || true
	rm -rf "$home"
}
trap cleanup EXIT INT TERM
export DISPLAY="$display"
sleep 2

# start <mode> <width> <height>: launches a demo and waits for its window ($win).
start() {
	cfg="$home/$1-$$-$(date +%s%N)"
	mkdir -p "$cfg"
	HOME="$home" TMPDIR="$home" AETHER_CONFIG_DIR="$cfg" AETHER_UI_TIMING=1 AETHER_DEMO="$1" \
		"$bin" >"$out/$1-$2x$3.log" 2>&1 &
	app=$!
	win=
	tries=0
	while [ -z "$win" ]; do
		tries=$((tries + 1))
		[ "$tries" -gt 90 ] && { echo "window never appeared" >&2; exit 1; }
		sleep 1
		win=$(xdotool search --name "AETHER" 2>/dev/null | tail -1 || true)
	done
	xdotool windowmove "$win" 0 0
	xdotool windowsize "$win" "$2" "$3"
	# GPUI can miss the first resize of a new X window; a second one is always delivered.
	sleep 2
	xdotool windowsize "$win" $(($2 + 1)) "$3"
	sleep 0.5
	xdotool windowsize "$win" "$2" "$3"
}
stop() {
	kill "$app" 2>/dev/null || true
	wait "$app" 2>/dev/null || true
	app=
}
shot() { import -window "$win" "$out/$1.png"; }
light() {
	xdotool key ctrl+k
	sleep 0.5
	xdotool type --delay 20 'Theme: Light'
	sleep 0.3
	xdotool key Return
	sleep 1.5
}
record() {
	command -v ffmpeg >/dev/null 2>&1 || return 0
	ffmpeg -loglevel error -y -f x11grab -framerate 10 -video_size "$2" -i "$display+0,0" \
		-pix_fmt yuv420p "$out/$1.mp4" &
	rec=$!
}
endrecord() {
	[ -n "$rec" ] || return 0
	kill -INT "$rec" 2>/dev/null || true
	wait "$rec" 2>/dev/null || true
	rec=
}
wheel() { # wheel <button 4=up 5=down> <clicks> at the log's middle
	xdotool mousemove 760 400
	xdotool click --repeat "$2" --delay 8 "$1"
}

start workempty 1280 800
sleep 5
shot 00-empty-session-fixture
stop

# The same page with the ambient dither on (the fixture turns it on; nothing is saved).
start workdither 1280 800
sleep 6
shot 00b-empty-session-dither-fixture
stop

# First-run welcome: dark, light, and a compact window (demo mode; agent presence is real).
start welcome 1280 800
sleep 4
shot 00a-welcome-dark
light
shot 00b-welcome-light
stop

start welcome 640 420
sleep 4
shot 00c-welcome-compact-dark
stop

start gallery 1280 900
sleep 6
shot 01-gallery-dark-fixture
# Activate the window on an empty part of the header first, so the next clicks are handled.
xdotool mousemove 700 59 click 1
sleep 0.5
# The activity group's Show, then Hide, at its place in this fixture and window size.
xdotool mousemove 1207 334 click 1
sleep 1.5
shot 01b-gallery-group-expanded-fixture
# The rows below keep their place, so the group (and its Hide) moved up as it opened.
xdotool mousemove 1209 206 click 1
sleep 1.5
shot 01c-gallery-group-collapsed-fixture
# The edit call's Inspect button.
xdotool mousemove 1201 539 click 1
sleep 1.5
shot 02-gallery-inspector-open-fixture
xdotool key Escape
sleep 1
shot 03-gallery-inspector-closed-fixture
light
shot 04-gallery-light-fixture
stop

start gallery 760 560
sleep 6
shot 05-gallery-compact-dark-fixture
light
shot 06-gallery-compact-light-fixture
stop

start history 1280 800
sleep 8
shot 07-history-10000-fixture
record 08-history-rapid-scroll 1280x800
wheel 4 200
sleep 0.5
wheel 5 80
sleep 0.5
wheel 4 400
sleep 1
endrecord
shot 09-history-scrolled-fixture
stop

start stream 1280 800
record 10-stream-paced-fixture 1280x800
sleep 4
shot 11-stream-early-fixture
# Typing while the answer streams (the composer keeps the keyboard).
xdotool type --delay 60 'typing while it streams'
sleep 1
shot 12-stream-typing-fixture
# Scrolling away while text arrives: the view stays, "Latest" appears.
wheel 4 30
sleep 2
shot 13-stream-scrolled-away-fixture
wheel 5 400
sleep 14
shot 14-stream-finished-fixture
endrecord
stop

start agentapproval 1280 800
sleep 7
shot 15-agent-diff-approval-fixture
stop

start terminal 1280 800
sleep 4
# Non-ASCII is typed as printf escapes: wide CJK, a combining accent and box drawing.
xdotool type --delay 15 "printf 'ascii -- => != === <= >= |> www\\nwide \\344\\275\\240\\345\\245\\275 combining e\\314\\201\\nbox \\342\\224\\214\\342\\224\\200\\342\\224\\220\\n'"
xdotool key Return
sleep 1.5
shot 16-terminal-openmono
stop

grep -h "ui-frame" "$out"/stream-*.log | tail -n 400 >"$out/stream-ui-frames.txt" || true
echo "captures in $out"
