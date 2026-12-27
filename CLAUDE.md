# browser-picker: notes for coding agents

A small, fast Linux program that sends each clicked link to the right
browser profile by rule, or asks with an FLTK picker window. Rust, binary
crate. The default build is native Wayland with an X11 fallback; the
`x11-only` feature gives a lighter Xft build. Users read
[README.md](README.md); maintainers read
[docs/MAINTAINING.md](docs/MAINTAINING.md), which explains the reasons
behind the rules below. Read it before changing start-up, launching,
logging or anything that handles a link.

**You own this code's long-term quality**: leave each area simpler than you
found it, and raise needed cleanup unasked.

## Rules that are easy to break

- **Start-up latency is the product.** Any change on the start-up path
  needs before/after numbers measured in alternating rounds (skill
  `benchmark-startup`). The D-Bus appearance lookup runs on its own thread
  alongside display setup; don't serialise them, or trade away any other
  concurrency, without asking the maintainer first.
- **Everything is acquired before "ready".** Files, sockets, programs on
  `$PATH`: all found and opened before the `ready` trace mark
  (`trace::mark("ready")` in `src/picker.rs`, and in `src/main.rs` for the
  no-picker path). After it, the program uses only what it holds. (One
  exception: the picker that opens when a rule's browser fails.) The
  strace tests in `tests/gui.rs` and `tests/wayland.rs` enforce this; keep
  them passing, and don't loosen them.
- **Small attack surface.** No new shared libraries (check `ldd` before and
  after a dependency change). The Wayland build must not link libdbus.
  The D-Bus client in `src/dbus.rs` is hand-written on purpose.
- **Links are secrets.** Never write a link to stderr, into a panic message,
  or into argv where avoidable. The log (`log = true`) is the one place
  links are recorded; it stays off by default and is for debugging.
- **Links reach the browser exactly as received**, byte for byte. Parse,
  unwrap and tidy copies for rules and display; never open the copy. The
  only exceptions are ones the user asked for: `unwrap = "open"`, and
  the clean-ups they choose in the picker (`src/cleanup.rs`). A malformed
  link is never opened without asking, even by a rule.
- **Never silently discard a link.** Whatever we're asked to open, and
  whatever is wrong with it, the user must see what became of it: if it
  can't be opened, open a window that says so, even if all it does is
  refuse. An error on stderr doesn't count.
- **What people see goes in `src/lang/`**, in every language at once, as whole
  messages. The command line, config mistakes, stderr and the log stay in
  English. Why: docs/MAINTAINING.md.
- **Public-release hygiene.** Examples, fixtures, tests and commit messages
  use only the neutral names in [docs/MAINTAINING.md](docs/MAINTAINING.md#hygiene).
  Never add real people, organisations, email addresses, or hints about
  what a particular browser or profile is used for. Run skill
  `hygiene-scan` before every push, always with `HYGIENE_STRICT=1`:
  without it, a missing terms list only warns and the scan passes.
- **Releases are the maintainer's.** Don't create or push tags (so don't
  run `task release:commits-and-tag`), and don't run `cargo publish` (the
  dry run is fine, see below). Work on a branch; the maintainer merges.
- **The Rust program is the reference.** Output is pinned by
  `tests/golden/`. Don't mention or compare against the retired Python
  original.
- **Accessibility matters.** The picker is keyboard-first and keeps text
  at WCAG AA contrast (AAA under the desktop's high contrast). Ways to go
  further were looked for and none was economical (without start-up cost
  or new libraries). Raise any sane option you find, with its cost, rather
  than building it unasked; don't call accessibility out of scope.

## Traps that cost hours before

- `cargo package` and `cargo publish --dry-run` overwrite
  `target/debug/browser-picker` with the packaged build, and later
  `cargo build`/`cargo test` don't re-link it. Always give them
  `--target-dir` outside `target/`. A stamped `--version` (above) shows
  it at once; skill `package-check` has the fix.
- The GUI and Wayland tests **skip silently** (and so "pass") unless
  `BROWSER_PICKER_GUI_DISPLAY` or `BROWSER_PICKER_SWAY_TESTS=1` is set.
  GUI tests need `--test-threads=1`. Skill `gui-tests` covers Xvfb,
  openbox, sway, stuck keys and strace quirks.
- `cargo test --lib` runs nothing: this is a binary crate. Use plain
  `cargo test`.
- The `wayland` (default) and `x11-only` features are mutually exclusive,
  and a build needs one: the X11-only build is
  `--no-default-features --features x11-only`.
- After editing `cmake/fltk-options.cmake`, run `cargo clean -p fltk-sys`;
  CMake reads it only on first configure.
- In normal mode the picker forks and the parent exits. If you capture its
  stderr through a pipe, you wait for the detached child. Redirect stderr
  to a file, or set `BROWSER_PICKER_FOREGROUND=1`.

## Checks

**Stamp every build, then check the stamp first.** Stale binaries have
cost hours here (see the packaging trap below). Give each build a fresh
stamp naming what you're building, and make `--version` your first check:

```sh
export BROWSER_PICKER_BUILD_STAMP="fix-detach-$(date +%s)"  # a keyword for the work, then epoch seconds
cargo build --locked && target/debug/browser-picker --version
```

`--version` prints `browser-picker X.Y.Z (fix-detach-1766275200)`: a
different keyword or an old timestamp means you're not running what you
just built, and the epoch says how old the binary is. Cargo rebuilds
when the stamp changes. `tests/cli.rs` also fails if the binary's stamp
differs from the tests'. In an agent shell where variables don't persist
between commands, set it in the same command as the build.

Quick, no display needed:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo clippy --locked --no-default-features --features x11-only --all-targets -- -D warnings
```

`task check` runs these (on both builds, in `target-x11/` and
`target-wayland/`), and `task test:all` adds both window suites, starting
its own Xvfb, openbox and sway. Every `task` build is stamped and checked;
`task -l` lists the rest (Taskfile.yaml).

Before saying a change is done, also run the window suites (skill
`gui-tests`). After an intended output change, re-record golden files with
`BROWSER_PICKER_BLESS=1 cargo test --test golden` and read the diff.

**Break every new test on purpose once** and confirm it fails with a useful
message, then restore the code from a backup copy (not `git checkout -p`).
Tests here have passed for the wrong reason before.

## Style

- British or American spelling, either is fine; don't respell existing text.
- `rustfmt.toml` sets `max_width = 110`; run `cargo fmt` after scripted edits.
- Comments and docs: short, plain, and say why.
- Tests never block: poll `try_wait()` with a deadline instead of `wait()`.

## Where things are

| Need | Look at |
|---|---|
| Module map, building and testing by hand | docs/developing.md |
| Shortcuts for building, testing, timing, releasing | `Taskfile.yaml` (`task -l`) |
| Why the rules above exist, design limits, open questions | docs/MAINTAINING.md |
| Running X11/Wayland window tests | `.claude/skills/gui-tests` |
| Timing start-up | `.claude/skills/benchmark-startup`, `tools/bench.sh` |
| Banned-term scan before pushing | `.claude/skills/hygiene-scan`, `tools/hygiene-scan.sh` |
| `cargo package`, crate contents, FLTK options for `cargo install` | `.claude/skills/package-check` |
| Checking GitHub workflows (zizmor `--persona=pedantic`, pinact) | docs/MAINTAINING.md |
| README images: whether they're stale, retaking them | docs/release.md, `tools/readme-images.sh` |
| Releasing (maintainer only) | docs/release.md |
| Contribution basics | CONTRIBUTING.md |
