---
name: gui-tests
description: Run browser-picker's window test suites (X11 on Xvfb with openbox, Wayland in headless sway, the strace "nothing opened after ready" checks) and recover from their known failure modes. Use before calling a change done, or when a GUI or Wayland test fails or hangs.
---

# Window tests: X11, Wayland and strace

`cargo test` alone skips these suites **silently**: they print a `note:`
and pass. Only a run with the variables below proves anything.

## Tools needed

X11: `Xvfb`, `openbox`, `xdotool`, `xprop`/`xwininfo` (x11-utils), `xclip`,
ImageMagick `import`, `strace`.
Wayland: `sway`, `wl-copy` (wl-clipboard), `strace`, plus the Pango and Wayland dev
packages (see `.github/workflows/ci.yml` for the exact apt list).

Check first with `command -v`. If a tool is missing, say so in your
report rather than skipping the suite quietly, and say which suite didn't
run.

## First: stamp the build

Every time, before running anything:

```sh
export BROWSER_PICKER_BUILD_STAMP="gui-$(date +%s)"   # or a keyword for your change
cargo build --locked && target/debug/browser-picker --version
```

Check the stamp in the output is the one you just set. If it isn't, the
binary is stale: see skill `package-check`. That is the default build
(Wayland, with X11 as fallback). For the X11-only build, add
`--no-default-features --features x11-only --target-dir target-x11` to
the build and to every `cargo test` below.

## Shortcuts

`task test:gui:x11` does the X11 steps below on a free display from :99
up and stops what it started; `task test:gui:wayland` runs the Wayland
suite; `task test:gui` runs both, and `task report:tools` checks the tools
first. They build in `target-x11/` and `target-wayland/`, with a stamp
checked by `--version`. The manual steps below are for debugging.

## X11 suite

Use a display number nobody else is using, and keep pid files in a
scratch directory so you stop only your own processes:

```sh
S=${SCRATCH:-$(mktemp -d)}
Xvfb :99 -screen 0 1280x800x24 -noreset >/dev/null 2>&1 & echo $! > "$S/xvfb.pid"
sleep 1
DISPLAY=:99 openbox >/dev/null 2>&1 & echo $! > "$S/openbox.pid"
sleep 1
BROWSER_PICKER_GUI_DISPLAY=:99 cargo test --locked --test gui -- --test-threads=1
```

`--test-threads=1` is required: the tests share one display, and in
parallel they fail with timeouts and "window never appeared".

Run it on both builds: on the default build it tests the X11 fallback,
on the X11-only build the Xft one.

Stop them afterwards with `kill $(cat "$S/xvfb.pid" "$S/openbox.pid")`.
If another Xvfb is already running (an earlier session's, say), leave it
alone and pick another display number.

## Wayland suite

Each test starts its own headless sway, so there's no setup:

```sh
BROWSER_PICKER_SWAY_TESTS=1 cargo test --locked
```

It's fast (about a second a test). It runs on the default build only;
the X11-only build compiles it out. `activation_probe` is an ignored
helper that the other tests run; it isn't a failure.

## Tests that fail now and then

Repeating a test, even on a busy processor, seldom shows why. What a busy
machine does is stop one program for a second while the others carry on, so
do that on purpose, one name at a time:

```sh
tools/stall.sh browser-picker tools/with-xvfb.sh cargo test --locked --test gui -- --test-threads=1
BROWSER_PICKER_SWAY_TESTS=1 tools/stall.sh sway cargo test --locked --test wayland
```

Try `browser-picker`, `Xvfb`, `openbox`, `xdotool` and `xclip` on X11, and
`browser-picker`, `sway` and `wl-copy` on Wayland. Run every one after
changing a window test. So that tests survive it:

- Wait for the thing itself (a trace mark, a pixel, the focus, a window
  gone), never for a time. The helpers in `tests/common/mod.rs` allow 30 s,
  which only a failing test uses up.
- A bound on how quick something is measures the machine too: try again
  before failing, as `is_quick` in `tests/wayland.rs` does.
- Don't tell windows apart by id: X reuses them straight away.
- A failure may be the program's fault. This is how we found that a key
  pressed just after Ctrl+P could open the link just left behind.

## strace needs CAP_SYS_PTRACE unless you're root

The picker makes itself non-dumpable before `main`, so an unprivileged
strace can't read its memory: writes show as `write(2, 0x55..., 5)`,
and the "nothing acquired after ready" tests can't find the `ready` mark.
As root this is invisible. As a normal user (and in CI):

```sh
sudo setcap cap_sys_ptrace+ep "$(command -v strace)"
```

The tests say so when this is the cause.

## When things go wrong

**Every picker cancels itself at once (exit 1, no input), even a
known-good binary.** A key is stuck down on Xvfb, usually Escape, left by
`xdotool key --window <id>` with an empty or bad window id. Fix:

```sh
DISPLAY=:99 xdotool keyup Escape   # or whichever key
```

or restart your Xvfb and openbox. In new test code, focus the window and
use plain `xdotool key` rather than `--window`, and never pass an empty
id: find windows with
`xdotool search --onlyvisible --class '^browser-picker' | tail -1`
and check the result is non-empty.

**"picker didn't exit" under strace.** `strace -f` waits for every traced
descendant, and after Ctrl+C the picker stays to hold the clipboard, for up
to five minutes. Copy something else to end it, as `check_copied` in
`tests/gui.rs` does. Any new helper program a test runs under strace must
exit promptly.

**Strace parsing that passes or fails by chance.** `strace -f -o` pads
pids (`"%-5d "`), so a 4-digit pid is followed by two spaces. The parser
in `tests/common/mod.rs` trims for this. Be suspicious of anything that
depends on pid width or container uptime.

**Timings under strace look 5-10× too slow.** Plain strace stops on
every syscall. For timing use `strace -f --seccomp-bpf -e trace=...`,
and give GUI key presses longer to settle (about 600 ms) under strace.

**A test hangs forever.** Look for a blocking `child.wait()`; tests must
poll `try_wait()` against a deadline. Also check `Command::env_clear()`:
it discards variables set on the Command earlier (`open_via` in the tests
reads the caller's values from `get_envs()` before clearing).

**Your shell hangs after running the picker by hand.** In normal mode
the picker forks and the parent exits; a pipe on stderr waits for the
detached child. Redirect stderr to a file, or set
`BROWSER_PICKER_FOREGROUND=1`.

**Unexpected `LOG_WARNING` on stderr in `tests/cli.rs`.** The fixture
sets `log = true`, so every run through the picker path warns. Assert
equality with the warning, not `is_empty()`.

## Checking things the tests can't see as root

In a container you're usually root, which hides permission effects. For
example, a non-dumpable process's `/proc/<pid>` turns root-owned, which
root can't tell apart. Check with strace
(`prctl(PR_SET_DUMPABLE, SUID_DUMP_DISABLE) = 0`) or run as another user
with `setpriv --reuid=nobody --regid=nogroup --clear-groups`.

## Checking the process list by hand

To see what other users can see of a waiting picker, start it with
`--ask` (which stays in the foreground) and read
`/proc/<picker's pid>/cmdline`. Don't read `/proc/$PPID/cmdline` from a
helper: in an agent's shell that is often the tool's own wrapper. `--edit`
execs the editor, replacing the picker, so it's no use as a probe.

## After the run

Report which suites ran, on which build, and anything you couldn't run
and why. A new test isn't finished until you've broken the code once and
watched it fail.
