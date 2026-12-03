#!/bin/sh
# Drives the real Foyer binary across restarts under a virtual X display and saves screenshots
# (and, when ffmpeg is present, a short recording) of saved work history: sessions before a
# quit, the same sessions restored, a command interrupted by quitting, one interrupted by a
# crash (SIGKILL), a temporary session, history navigation, command recall, truncated output,
# both themes and a compact window. Input is real X11 keystrokes (xdotool).
#
# Everything runs in a throwaway HOME with a small sample project, so no personal paths,
# history or credentials appear in the images.
#
# Needs: Xvfb, xdotool, ImageMagick (import), a Vulkan driver (Mesa lavapipe works) and a
# build. Usage: scripts/visual/capture_persistence.sh <binary> <out-dir>
set -eu

bin=$(cd "$(dirname "${1:?binary}")" && pwd)/$(basename "$1")
out=$(mkdir -p "${2:?output directory}" && cd "$2" && pwd)
base=$(mktemp -d)
display=${CAPTURE_DISPLAY:-:98}
export HOME="$base/home" SHELL=/bin/sh DISPLAY="$display"
project="$HOME/demo-project"
cfg="$base/settings"
mkdir -p "$project/src" "$cfg"
printf '# Demo project\n\nA sample folder for screenshots.\n' >"$project/README.md"
printf 'fn main() {\n    println!("hello");\n}\n' >"$project/src/main.rs"

setsid Xvfb "$display" -screen 0 1400x900x24 </dev/null >/dev/null 2>&1 &
xvfb=$!
app=
rec=
cleanup() {
	[ -n "$rec" ] && kill -INT "$rec" 2>/dev/null || true
	[ -n "$app" ] && kill -KILL "$app" 2>/dev/null || true
	kill "$xvfb" 2>/dev/null || true
	pkill -KILL -f "^sleep 600$" 2>/dev/null || true
	rm -rf "$base"
}
trap cleanup EXIT INT TERM
sleep 2

printf 'appearance=dark\nwindow=0,0,1280,800\nproject=demo-project\t%s\nproject=notes\t\nselected=0\n' \
	"$project" >"$cfg/config"

launch() {
	AETHER_CONFIG_DIR=$cfg setsid "$bin" </dev/null >>"$out/app.log" 2>&1 &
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
}
# Quit the way a user does; the app records running commands as interrupted. With a command
# running, Foyer asks first: the dialog is captured once and confirmed by clicking Quit. The
# dialog is centered; Quit sits 149 px right of and 52 px below the window's center.
quit_app() {
	xdotool windowfocus "$win" 2>/dev/null || true
	xdotool key ctrl+q
	sleep 1.5
	if kill -0 "$app" 2>/dev/null; then
		[ -f "$out/03b-quit-confirmation.png" ] || import -window "$win" "$out/03b-quit-confirmation.png"
		eval "$(xdotool getwindowgeometry --shell "$win")"
		xdotool mousemove --window "$win" $((WIDTH / 2 + 149)) $((HEIGHT / 2 + 52)) click 1
	fi
	n=0
	while kill -0 "$app" 2>/dev/null; do
		n=$((n + 1))
		[ "$n" -gt 40 ] && { import -window root "$out/quit-failed.png"; echo "app did not quit" >&2; exit 1; }
		sleep 0.25
	done
	app=
}
snap() { sleep "${2:-1}"; import -window "$win" "$out/$1.png"; }
run() { xdotool type --delay 12 "$1"; xdotool key Return; }
palette() { sleep 0.5; xdotool key ctrl+k; sleep 0.8; xdotool type --delay 15 "$1"; sleep 0.4; xdotool key Return; }

if command -v ffmpeg >/dev/null 2>&1; then
	setsid ffmpeg -loglevel error -y -f x11grab -framerate 8 -video_size 1280x800 -i "$display" \
		-pix_fmt yuv420p -vcodec libx264 -crf 30 "$out/restart.mp4" </dev/null >/dev/null 2>&1 &
	rec=$!
fi

# First run: history, a completed command, and one still running at quit.
launch
run 'ls -la src'
run 'cat README.md'
run 'test -f config.toml'
xdotool key ctrl+slash
run 'Summarize why the config check failed'
xdotool key ctrl+slash
snap 01-history-before-quit 2
xdotool key ctrl+shift+n
run 'printf "build ok\n"'
snap 02-completed-before-quit 2
run 'yes "$(printf %0120d 0)" | head -n 40000'
sleep 3
run 'echo started; sleep 600'
snap 03-running-before-quit 2
quit_app

# Second run: everything restored; the running command is interrupted, never re-run.
launch
snap 04-restored-interrupted 2
xdotool key ctrl+k
sleep 0.6
xdotool type --delay 15 'history'
snap 05-history-palette 1
xdotool key Down
sleep 0.3
xdotool key Return
snap 06-restored-first-session 2
xdotool key Escape
sleep 0.8
xdotool key Up
snap 07-recall 1
xdotool key Down
xdotool key ctrl+k
sleep 0.6
xdotool type --delay 15 'New temporary work session'
xdotool key Return
run 'echo "not saved"'
snap 08-temporary-session 2
palette 'printf'
sleep 1
run 'echo crash next; sleep 600'
sleep 2
kill -KILL "$app"
app=
pkill -KILL -f '^sleep 600$' || true
sleep 1

# Third run: after a crash, the command is restored as interrupted without a guessed result.
launch
snap 09-restored-after-crash 2
[ -n "$rec" ] && { kill -INT "$rec" 2>/dev/null || true; rec=; sleep 1; }
palette 'Theme: Light'
snap 10-light 1
xdotool windowsize "$win" 700 480
snap 11-compact-light 2
quit_app
echo "screenshots in $out"
