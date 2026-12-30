#!/bin/bash
# Run a command on a private X display: Xvfb plus openbox, on the first
# free display number from :99 up, stopped again when the command exits.
#
#   tools/with-xvfb.sh COMMAND...
#
# The command gets DISPLAY and BROWSER_PICKER_GUI_DISPLAY. If
# BROWSER_PICKER_GUI_DISPLAY is already set, that display is used as it is
# and nothing is started. Only the processes started here are stopped.
set -euo pipefail

[ $# -gt 0 ] || { echo "usage: $0 COMMAND..." >&2; exit 2; }

if [ -n "${BROWSER_PICKER_GUI_DISPLAY:-}" ]; then
	export DISPLAY=$BROWSER_PICKER_GUI_DISPLAY
	exec "$@"
fi

missing=""
for t in Xvfb openbox xdotool xprop; do
	command -v "$t" >/dev/null || missing="$missing $t"
done
if [ -n "$missing" ]; then
	echo "with-xvfb: missing:$missing (see skill gui-tests for the package list)" >&2
	exit 69
fi

n=99
while [ -e "/tmp/.X$n-lock" ] || [ -e "/tmp/.X11-unix/X$n" ]; do
	n=$((n + 1))
done
d=":$n"

pids=()
# shellcheck disable=SC2329 # run by the trap
cleanup() {
	[ ${#pids[@]} -eq 0 ] || kill "${pids[@]}" 2>/dev/null || true
	wait 2>/dev/null || true
}
trap cleanup EXIT INT TERM

# -noreset, or it starts afresh when its last client leaves, which may be one
# of the checks below, just as openbox connects.
Xvfb "$d" -screen 0 1280x800x24 -nolisten tcp -noreset >/dev/null 2>&1 &
pids+=($!)
for _ in $(seq 300); do
	[ -e "/tmp/.X11-unix/X$n" ] && break
	sleep 0.1
done
[ -e "/tmp/.X11-unix/X$n" ] || { echo "with-xvfb: Xvfb $d didn't start" >&2; exit 1; }
DISPLAY=$d openbox >/dev/null 2>&1 &
pids+=($!)
# The socket appears before the server answers, and on a busy machine that
# can take seconds. A window mapped while openbox is still starting may
# never show, so wait until openbox has announced itself.
ready=""
for _ in $(seq 300); do
	case "$(timeout 5 xprop -display "$d" -root _NET_SUPPORTING_WM_CHECK 2>/dev/null)" in
	*"window id # 0x"*) ready=1; break ;;
	esac
	sleep 0.1
done
[ -n "$ready" ] || { echo "with-xvfb: openbox didn't start on $d" >&2; exit 1; }

echo "with-xvfb: running on $d" >&2
export DISPLAY=$d BROWSER_PICKER_GUI_DISPLAY=$d
set +e
"$@"
status=$?
set -e
exit "$status"
