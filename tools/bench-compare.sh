#!/bin/bash
# Compare start-up time of a base revision against the working tree, in
# alternating rounds on release builds (skill benchmark-startup).
#
#   tools/bench-compare.sh [BASE] [ROUNDS] [RUNS]     defaults: origin/main 6 10
#
# Needs DISPLAY (run it under tools/with-xvfb.sh). Extra cargo flags for
# both builds come from BENCH_CARGO_FLAGS. Builds and results go in
# BENCH_DIR (default: a new temporary directory), outside target/.
set -euo pipefail

base=${1:-origin/main}
rounds=${2:-6}
runs=${3:-10}
read -r -a flags <<<"${BENCH_CARGO_FLAGS:-}"
top=$(git rev-parse --show-toplevel)
cd "$top"
S=${BENCH_DIR:-$(mktemp -d)}
mkdir -p "$S/before" "$S/after"
: "${DISPLAY:?no DISPLAY: run this under tools/with-xvfb.sh}"

git worktree add --detach "$S/base" "$base" >/dev/null
trap 'git worktree remove --force "$S/base" 2>/dev/null || true' EXIT

# Build from inside the worktree: cargo reads .cargo/config.toml (the FLTK
# options) from the current directory.
echo "== building $base" >&2
(cd "$S/base" && BROWSER_PICKER_BUILD_STAMP="before-$(date +%s)" \
	cargo build --release --locked "${flags[@]}" --target-dir "$S/base-target")
cp "$S/base-target/release/browser-picker" "$S/before/"
echo "== building the working tree" >&2
BROWSER_PICKER_BUILD_STAMP="after-$(date +%s)" \
	cargo build --release --locked "${flags[@]}" --target-dir "$S/after-target"
cp "$S/after-target/release/browser-picker" "$S/after/"

echo "before: $("$S/before/browser-picker" --version 2>&1 || echo "(no --version: $base)")"
echo "after:  $("$S/after/browser-picker" --version)"

for round in $(seq "$rounds"); do
	echo "== round $round"
	tools/bench.sh "$runs" "$S/before/browser-picker"
	tools/bench.sh "$runs" "$S/after/browser-picker"
done 2>&1 | tee "$S/results.txt"
echo "results: $S/results.txt" >&2
