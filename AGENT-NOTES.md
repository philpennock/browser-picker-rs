# Notes for agents working on browser-picker

Raw notes from a long session: the traps that cost time and what helped.
Expect a later pass to condense this before it reaches main.

## State when these notes were written

- Branch `claude/youthful-dijkstra-s30cdt`. Already pushed: the hardening
  commit, the public-release commit (README, RELEASING.md, workflows,
  crate metadata) and the licence commit.
- Committed alongside these notes, after all suites passed on both builds:
  - `src/argv.rs`: a glibc `.init_array` constructor that copies argv and
    zeroes args 1.. so `/proc/<pid>/cmdline` shows only the program name,
    then `prctl(PR_SET_DUMPABLE, 0)`. `main.rs` parses with
    `lexopt::Parser::from_iter(argv::args())`.
  - `launch::detach()`: in normal mode, with `DISPLAY` or
    `WAYLAND_DISPLAY` set and `BROWSER_PICKER_FOREGROUND` unset, fork just
    before `run_picker`. The parent `_exit(0)`s. The child puts
    stdin/stdout on `/dev/null`, and stderr too if it's a FIFO.
  - Log: tighten mode before rotating (so `log.1` is 0600), `O_NOFOLLOW`,
    and `LOG_WARNING` on stderr on every run that logs. `--help` mentions
    it. README has "The debug log" and "What it can't hide" sections.
  - Tests: GUI `the_link_is_off_the_process_list_while_the_picker_waits`.
    CLI logging test covers `log.1` mode, symlinks and no warning when
    off. `LOG_WARNING` is expected on stderr where the fixture logs.
- Not done: the latency measurement of detached mode (fork) against
  `--ask`, interrupted mid-run. Expected cost is a fork, ~0.1–0.3 ms, and
  the caller should see us return in a few ms. Measure it, interleaved,
  release build. Note that trace output from a detached child is lost if
  stderr is a pipe (it's redirected to `/dev/null`), so send stderr to a
  file when timing.
- Not done: the final report to the user on the URL-exposure review. Key
  points:
  - The privacy reviewer missed our own argv during the human wait, the
    waiting launcher's argv (`xdg-open` generic mode runs the handler in
    the foreground and waits), and core dumps (`panic = "abort"` means
    SIGABRT, and systemd-coredump or apport would capture links).
  - The browser's own argv is outside our control. A running browser's
    forwarding process exits fast; a cold-started browser keeps the URL
    in its cmdline for its lifetime.
  - `hidepid=invisible` on `/proc` is the real system-level fix.
  - X11 sets no `WM_COMMAND`; the title is fixed text.
  - The zeroed bytes still reveal argument lengths; that's minor and
    can't be fixed without CAP_SYS_RESOURCE (`PR_SET_MM`).
  - Scrubbing happens ~1.6–1.7 ms after `execve` (strace
    `--seccomp-bpf`), all of it the dynamic loader mapping 25 libraries.
    Only static linking would shorten it.
  - Possible future step: `DBusActivatable=true` plus
    `org.freedesktop.Application.Open` keeps the URL off argv for GIO
    launchers. Trade-offs: bus monitors can see it, not every launcher
    supports it, and it adds activation latency.
  - Not yet discussed: eliding query strings in the picker's displayed URL.
- `README.md` "Privacy and security" was rewritten in that last step:
  re-read it rather than trusting memory.

## Cargo traps (the expensive ones)

### `cargo package` / `cargo publish --dry-run` clobbers your binary

The verification build compiles the packaged copy in
`target/package/browser-picker-X.Y.Z/` but shares `target/`. It writes its
binary to `target/debug/browser-picker`, the same uplifted path as the
real build. The real crate's unit in `target/debug/deps/` is still
"fresh", so later `cargo build` and `cargo test` say `Finished` and
**don't re-link the uplifted binary**. Every test using
`env!("CARGO_BIN_EXE_browser-picker")` then runs the packaged build from
whenever you last packaged, without your new code. Touching sources
didn't help.

Symptoms seen: a new feature "didn't work" by hand (URL still in
`/proc/.../cmdline`, no fork) while earlier checks seemed to pass. I
reasoned about kernel behaviour for a long time before checking the
binary.

How to detect:
- `head -c 300 target/debug/browser-picker.d`: if the paths point into
  `target/package/...`, the binary is the packaged one.
- `ls -l --time-style=+%T target/debug/browser-picker` against source
  mtimes.
- `nm -C target/debug/browser-picker | grep 'browser_picker::newmodule'`
  to check a new symbol is present.

Fix: `cargo clean -p browser-picker && cargo build`.

Prevention: run `cargo package` or `cargo publish --dry-run` with
`--target-dir /tmp/.../pkg-target`, or run them last. After any packaging
step, assume `target/debug/browser-picker` is stale. The CI workflow runs
`cargo package` as its last step, which is fine there.

### The Wayland build has its own target dirs

`target-wayland/` and `target-wl-nodbus/` exist from earlier
experiments and are gitignored. `cargo package --list` includes ignored
build dirs if there's no `include` list; `Cargo.toml` now has one, so keep
it.

### FLTK options don't apply to `cargo install` from crates.io

`.cargo/config.toml` sets `CFLTK_TOOLCHAIN` to `cmake/fltk-options.cmake`
(FLTK_USE_DBUS OFF). Cargo reads config from the current directory, not
from the package, so `cargo install browser-picker --features wayland`
links libdbus unless the user sets `CFLTK_TOOLCHAIN` themselves. This was
verified by building the unpacked `.crate` outside the repo:
- with the env var: `ldd | grep -c dbus` gives 0;
- without it: 1.

CMake reads the toolchain file only when FLTK's build dir is first
configured: after changing it, run `cargo clean -p fltk-sys`.

### `cargo test --lib` does nothing here

This is a binary crate. Unit tests run with plain `cargo test` (or
`--bins`). The grep for "test result" printing nothing is the hint.

## Test-harness traps

- **GUI tests need `--test-threads=1`.** They share one X display. Run in
  parallel they fail all over with timeouts and "window never appeared".
- **Stuck keys on Xvfb.** `xdotool key --window <id>` with a bad or empty
  id (BadWindow) can leave a key, such as Escape, logically held down.
  After that every picker cancels itself at once (exit 1, no input), and
  so does the pre-change baseline binary: a big clue that it's the
  environment. Fix with `DISPLAY=:99 xdotool keyup Escape` (or whichever
  key), or restart Xvfb and openbox. Prefer plain `xdotool key` after the
  window has focus over `--window`.
- **strace pads pids.** `strace -f -o` writes `"%-5d "` style: a 4-digit
  pid is followed by two spaces. Parsing with `split_once(' ')` then left
  a leading space, so no call ever matched and the `ready` mark was never
  found. It passed earlier only because pids had 5 digits. The fix
  (`trim_start`) is in `tests/common/mod.rs`. Watch for anything that
  passes or fails depending on pid width or container uptime.
- **`strace -f` waits for every traced descendant.** Real `xclip` forks a
  child that stays to serve the selection, so `strace` never exited and the
  test timed out ("picker didn't exit"). The tests use a stub clipboard
  tool written into the fixture's bin directory
  (`common::fake_clipboard_tool`). The stub also records its fds, which
  caught FLTK's wake pipe leaking into the clipboard tool.
- **Timing under strace.** Without `--seccomp-bpf`, strace stops on every
  syscall: exec-to-main looked like 12 ms instead of 1.7 ms. Use
  `strace -f --seccomp-bpf -e trace=...` for timing, and give GUI keys
  more settle time (600 ms) under strace.
- **`Command::env_clear()` clears vars you set earlier too.** `open_via`
  calls `env_clear()` and then sets the test env. A test that set
  `BROWSER_PICKER_FOREGROUND=""` before passing the Command in had it
  overridden to "1", and blocked forever in `child.wait()`. `open_via` now
  reads the caller's value from `get_envs()` before clearing. Also: never
  use a blocking `wait()` in tests; poll `try_wait()` with a deadline so a
  regression fails fast instead of hanging until the tool timeout.
- **Detached children and pipes.** A test or shell capturing the
  program's stderr through a pipe waits for EOF, which a detached child
  holds. That's why the child moves FIFO stderr to `/dev/null`. When doing
  manual checks in the Bash tool, redirect stderr to a file or `| cat`
  deliberately, or the tool call hangs and goes to the background.
- **The fixture has `log = true`.** Anything that runs the picker path in
  `tests/cli.rs` gets `LOG_WARNING` on stderr; assert equality with it
  rather than `is_empty()`.
- **Headless sway tests** (`BROWSER_PICKER_SWAY_TESTS=1`) start their own
  sway per test; they are fast (~1 s). `activation_probe` is an ignored
  helper, not a failure.
- **GUI tests with ImageMagick `import`.** Pick the window with
  `xdotool search --onlyvisible --name '^Open link with' | tail -1`; an
  empty result passed to `import`/`xdotool` produces confusing errors.

## Environment traps (cloud container)

- Processes you start persist across tool calls; stop only your own by
  pid. Keep pid files (`xvfb.pid`, `openbox.pid`) in the scratchpad.
  Another agent's Xvfb (`:77`) was left alone.
- Running as root hides permission effects. For example, `/proc/<pid>`
  ownership turns root when non-dumpable, but as root you can't tell; use
  strace (`prctl(PR_SET_DUMPABLE, SUID_DUMP_DISABLE) = 0`) or a
  `setpriv --reuid` run to verify.
- `xdg-open` isn't installed. `apt-get download xdg-utils` plus
  `dpkg-deb -x` into the scratchpad gets the script to read without
  installing.
- No reading other GitHub repos from this session, so actions can't be
  SHA-pinned here: the user runs `pinact run`. `zizmor --offline` is
  installed and reports only `unpinned-uses` for our workflows.
- crates.io docs pages need JavaScript; WebFetch gets little. Facts about
  Trusted Publishing that weren't verified were flagged as from memory.
- The Bash tool's own wrapper appears as the parent shell's cmdline. When
  reading `/proc/$PPID/cmdline` from a helper, check whose pid it is.
  `--edit` execs the editor (replacing us), so it's useless as a probe of
  our own cmdline.

## Working practices that paid off

- **Mutation-check every new test.** Break the code on purpose, confirm
  the test fails with a useful message, then restore from a scratchpad
  copy (`cp file $S/file.bak` first). This caught a test that couldn't
  fail (the strace parser) and a blocking wait. Don't use
  `git checkout -p` with stdin from `/dev/null` to restore files: it's
  easy to lose hunks. Use the backup copy and `diff` to confirm.
- **Benchmark before and after interleaved**, on a quiet machine (no
  agents running), with the "before" binary saved in the scratchpad
  (`bench/before`). Single runs are noisy at the ±1 ms level.
- **Verify README claims by running them.** The crates.io install path,
  the toolchain-file workaround, `--help` output, the `file:` scheme being
  allowed (the README had said http/https only), and activation
  behaviour per compositor (the user saw a "ready" notification on their
  desktop, so don't claim GNOME switches workspace).
- **Check banned terms** in the tree and in history before pushing:
  `git log -p origin/main HEAD | grep -ciE '...'`. The user's list is in
  the session history; it covers personal and employer names and hints
  about which profile holds finance.
- **Order of work for security changes:** ordering (acquire everything
  before "ready") first, then tests that pin it (strace), then hardening.
  Keep the D-Bus round trips on their own thread: concurrency with
  display setup is where the speed comes from.

## Project conventions worth knowing

- Commit trailers: `Co-Authored-By` and `Claude-Session` lines, from the
  session's instructions. No model IDs in commits.
- Develop on the assigned `claude/...` branch; don't open PRs unless asked.
- British spelling in prose and identifiers (`colour`, `licence`), terse
  explanations, no Python references (the Rust program is the reference
  now; `tests/golden/` pins output; re-record with
  `BROWSER_PICKER_BLESS=1 cargo test --test golden`).
- `rustfmt.toml` sets `max_width = 110`. Run `cargo fmt` after scripted
  edits; clippy with `-D warnings` on both builds (`--no-default-features
  --features wayland` for Wayland; the `xft` and `wayland` features are
  mutually exclusive).
- Full local check:

  ```bash
  cargo fmt --check
  cargo clippy --locked --all-targets -- -D warnings
  cargo test --locked
  BROWSER_PICKER_GUI_DISPLAY=:99 cargo test --locked --test gui -- --test-threads=1
  cargo clippy --locked --no-default-features --features wayland --all-targets -- -D warnings
  BROWSER_PICKER_SWAY_TESTS=1 cargo test --locked --no-default-features --features wayland
  ```

  Needs Xvfb :99 with openbox, xdotool, x11-utils, xclip, ImageMagick,
  strace, sway, wtype.
