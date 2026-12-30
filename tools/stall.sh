#!/bin/bash
# Run a command, and keep freezing one of the programs it runs for a moment,
# as a busy machine does. Shows up tests that count on something being quick,
# which plain repeats and a merely busy processor hardly ever do.
#
#   tools/stall.sh NAMES COMMAND...
#
#   tools/stall.sh openbox,browser-picker tools/with-xvfb.sh \
#       cargo test --locked --test gui -- --test-threads=1
#   BROWSER_PICKER_SWAY_TESTS=1 tools/stall.sh sway cargo test --locked --test wayland
#
# NAMES are as in /proc/PID/comm, with commas between. One name at a time finds
# more, as the rest then run ahead. Each freeze is 0.5 to 2 s, with up to
# 0.2 s between. Only processes that descend from the command are touched.
set -euo pipefail

[ $# -gt 1 ] || { echo "usage: $0 NAMES COMMAND..." >&2; exit 2; }
names=,$1,
shift

# candidates PID: the processes to choose from, below this one
candidates() {
	local child comm
	# shellcheck disable=SC2013 # they are words, all on one line
	for child in $(cat "/proc/$1/task/"*/children 2>/dev/null); do
		comm=$(cat "/proc/$child/comm" 2>/dev/null) || continue
		case $names in *",$comm,"*) echo "$child" ;; esac
		candidates "$child"
	done
}

frozen=""
"$@" &
command=$!
trap '[ -z "$frozen" ] || kill -CONT "$frozen" 2>/dev/null; kill "$command" 2>/dev/null' INT TERM
while kill -0 "$command" 2>/dev/null; do
	frozen=$(candidates "$command" | shuf -n 1)
	if [ -n "$frozen" ] && kill -STOP "$frozen" 2>/dev/null; then
		sleep "$((RANDOM % 2)).$((RANDOM % 5 + 5))"
		kill -CONT "$frozen" 2>/dev/null || true
	fi
	frozen=""
	sleep "0.$((RANDOM % 2))$((RANDOM % 10))"
done
status=0
wait "$command" || status=$?
exit "$status"
