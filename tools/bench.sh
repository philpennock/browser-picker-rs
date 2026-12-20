#!/bin/sh
# Time from starting the picker to its window being visible, measured the
# same way for the Rust binary and the Python reference: start the process,
# poll with xdotool until the window shows, then stop the process.
#
#   tools/bench.sh [runs] [command...]
#   tools/bench.sh 20 target/release/browser-picker
#   tools/bench.sh 20 python3 reference/browser-picker
#
# Uses the current DISPLAY and the real config, with --ask so the picker
# always shows. Nothing is opened. The polling adds a
# couple of milliseconds to every run, so compare the two, not the absolute
# numbers. For the Rust binary's own breakdown, run it with
# BROWSER_PICKER_TRACE=1.
set -eu

runs=${1:-20}
shift || true
[ $# -gt 0 ] || set -- target/release/browser-picker
command -v xdotool >/dev/null || { echo "needs xdotool" >&2; exit 1; }

now() { date +%s%N; }

i=0
times=""
while [ "$i" -lt "$runs" ]; do
	i=$((i + 1))
	t0=$(now)
	"$@" --ask https://example.org/browser-picker-bench >/dev/null 2>&1 &
	pid=$!
	while :; do
		w=$(xdotool search --onlyvisible --name '^Open link with' 2>/dev/null | tail -1) || true
		[ -n "$w" ] && break
		kill -0 "$pid" 2>/dev/null || { echo "picker exited without a window" >&2; exit 1; }
	done
	t1=$(now)
	times="$times $(( (t1 - t0) / 100000 ))"
	kill "$pid" 2>/dev/null || true
	wait "$pid" 2>/dev/null || true
	sleep 0.2
done

echo "$times" | tr ' ' '\n' | grep . | sort -n | awk -v cmd="$*" '
	{ t[NR] = $1 / 10 }
	END { printf "%s: %d runs, min %.1f, median %.1f, max %.1f ms\n",
	      cmd, NR, t[1], t[int((NR + 1) / 2)], t[NR] }'
