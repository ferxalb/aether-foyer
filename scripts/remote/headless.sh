#!/bin/sh
# Run Foyer on a machine with no display or GPU (cloud VM, container, CI).
# Starts a virtual X display and software Vulkan when needed, then execs the app.
# Optional: FOYER_VNC=1 also serves the display over VNC (needs x11vnc) on 127.0.0.1:5900.
# Usage: sh scripts/remote/headless.sh [path/to/aether-foyer] [app args...]
set -eu

bin=${1:-aether-foyer}
[ $# -gt 0 ] && shift

command -v "$bin" >/dev/null 2>&1 || [ -x "$bin" ] || {
    echo "headless.sh: cannot find executable '$bin'" >&2
    exit 127
}

# Software Vulkan fallback: only when the machine exposes no GPU device node.
if [ ! -e /dev/dri/renderD128 ] && [ -z "${VK_ICD_FILENAMES:-}" ]; then
    for icd in /usr/share/vulkan/icd.d/lvp_icd*.json /etc/vulkan/icd.d/lvp_icd*.json; do
        [ -f "$icd" ] && { VK_ICD_FILENAMES=$icd; export VK_ICD_FILENAMES; break; }
    done
fi

xvfb_pid=
vnc_pid=
cleanup() {
    [ -n "$vnc_pid" ] && kill "$vnc_pid" 2>/dev/null || true
    [ -n "$xvfb_pid" ] && kill "$xvfb_pid" 2>/dev/null || true
}

if [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ]; then
    command -v Xvfb >/dev/null 2>&1 || {
        echo "headless.sh: no display and Xvfb is not installed" >&2
        exit 1
    }
    # Pick a free display number instead of assuming :99.
    n=99
    while [ -e "/tmp/.X11-unix/X$n" ] || [ -e "/tmp/.X$n-lock" ]; do n=$((n + 1)); done
    DISPLAY=":$n"; export DISPLAY
    Xvfb "$DISPLAY" -screen 0 "${FOYER_SCREEN:-1600x1000x24}" -nolisten tcp >/dev/null 2>&1 &
    xvfb_pid=$!
    i=0
    while [ ! -e "/tmp/.X11-unix/X$n" ]; do
        i=$((i + 1))
        [ "$i" -gt 50 ] && { echo "headless.sh: Xvfb did not start" >&2; cleanup; exit 1; }
        sleep 0.1
    done
fi

if [ "${FOYER_VNC:-0}" = 1 ]; then
    command -v x11vnc >/dev/null 2>&1 || { echo "headless.sh: FOYER_VNC=1 needs x11vnc" >&2; cleanup; exit 1; }
    # Loopback only; tunnel it (for example with ssh -L 5900:127.0.0.1:5900).
    x11vnc -display "$DISPLAY" -localhost -forever -shared -nopw -quiet >/dev/null 2>&1 &
    vnc_pid=$!
fi

trap cleanup EXIT INT TERM
"$bin" "$@"
