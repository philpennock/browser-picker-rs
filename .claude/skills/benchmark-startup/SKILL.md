---
name: benchmark-startup
description: Measure browser-picker's start-up latency before and after a change, in alternating rounds on release builds, and report it. Use for any change that touches start-up, launching, detaching, dependencies or FLTK build options.
---

# Benchmarking start-up

Any change on the start-up path needs before/after numbers in the report
or PR. Single runs are noisy at the ±1 ms level, so compare builds in
alternating rounds, never one batch after another.

`task bench:compare BASE=origin/main ROUNDS=6 RUNS=10` does steps 1 and 2
for the X11 build on an Xvfb of its own (`tools/bench-compare.sh`), and
prints where the results are. Do the Wayland build and detaching by hand.

## 1. Build both binaries (release)

Stamp each build (`BROWSER_PICKER_BUILD_STAMP`, as in CLAUDE.md) with
`before-` or `after-` and the epoch, and check both with `--version`
before timing anything.

Save each binary outside `target/` so later builds can't touch it, in a
directory of its own and still named `browser-picker`: tools and checks
such as `pgrep -x browser-picker` match the name, so a renamed copy
silently drops out of them.

```sh
S=${SCRATCH:-$(mktemp -d)}; mkdir -p "$S/bench"
BASE=origin/main   # or whatever the change is measured against
git worktree add --detach "$S/bench/base" "$BASE"
# Build from inside the worktree: cargo reads .cargo/config.toml (the FLTK
# options) from the current directory.
mkdir -p "$S/bench/before" "$S/bench/after"
(cd "$S/bench/base" && BROWSER_PICKER_BUILD_STAMP="before-$(date +%s)" \
  cargo build --release --locked --target-dir "$S/bench/base-target")
cp "$S/bench/base-target/release/browser-picker" "$S/bench/before/"
BROWSER_PICKER_BUILD_STAMP="after-$(date +%s)" cargo build --release --locked
cp target/release/browser-picker "$S/bench/after/"
git worktree remove "$S/bench/base"
"$S/bench/before/browser-picker" --version; "$S/bench/after/browser-picker" --version
```

A base from before `--version` existed won't answer it; check its
commit instead.

The first build of the base compiles FLTK from scratch, which takes a
few minutes.

That is the default build. For the X11-only build, add
`--no-default-features --features x11-only` to both. A change that
affects one build more than the other (FLTK options, text drawing)
needs numbers for both. `tools/bench.sh` needs an X11 display, so it
times the default build's X11 fallback; for native Wayland, time
`BROWSER_PICKER_TRACE=exit` runs inside a headless sway, still
alternating.

Make sure the machine is quiet: no other builds, test runs or agents.

## 2. Alternate

`tools/bench.sh RUNS COMMAND` times start to visible window from outside,
on the current `DISPLAY` (Xvfb with openbox is fine; see skill
`gui-tests`). Alternate short batches:

```sh
export DISPLAY=:99
for round in 1 2 3 4 5 6; do
  tools/bench.sh 10 "$S/bench/before/browser-picker"
  tools/bench.sh 10 "$S/bench/after/browser-picker"
done 2>&1 | tee "$S/bench/results.txt"
```

The script polls with `xdotool`, which adds a couple of milliseconds to
every run: compare the two builds, not the absolute figures.

It runs with `--ask`, which never detaches, so it **can't measure the
cost of detaching** (normal mode with a display forks and lets the
caller return). Measuring that needs its own harness: time how long the
caller waits for normal mode to return on a link that no rule matches,
with stderr sent to a file (a pipe would wait for the detached child),
still in alternating rounds.

## 3. Where the time goes

For a per-phase breakdown inside the program:

```sh
BROWSER_PICKER_TRACE=1 "$S/bench/after/browser-picker" --ask https://example.org/ 2>"$S/bench/trace.txt"
```

`BROWSER_PICKER_TRACE=exit` closes the picker as soon as it has drawn,
for scripted timing. Send stderr to a file: in normal mode the picker
detaches, and a detached child's stderr goes to `/dev/null` if it was a
pipe, so the trace would be lost (and the shell would wait). `--ask`
runs in the foreground.

For time before `main` (dynamic loading, the argv scrub), use
`strace -f --seccomp-bpf -r -e trace=execve,prctl,...`. Plain strace
stops on every syscall and inflates the numbers several times over.

Shared libraries are the main cost before `main`: `ldd` the binary and
compare counts before and after.

## 4. Report

Give, for each build: number of runs, min and median, and the
difference. Say which build (default or `x11-only`), on what display, and
anything odd (outliers, a noisy machine). If the change trades latency
for something else, say what. If it removes any concurrency, stop and
ask the maintainer before going further.
