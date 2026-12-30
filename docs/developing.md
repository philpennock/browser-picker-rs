# Developing browser-picker

How to build, test and find your way around the source. Read
[CONTRIBUTING.md](../CONTRIBUTING.md) first; the design constraints and
the reasons for them are in [MAINTAINING.md](MAINTAINING.md).

## Task shortcuts

[`Taskfile.yaml`](../Taskfile.yaml) names the common jobs, for
[Task](https://taskfile.dev/). `task -l` lists them; `task --summary NAME`
says what one runs. The ones used most:

| Task                                       | Runs                                                                                        |
| ------------------------------------------ | ------------------------------------------------------------------------------------------- |
| `task check`                               | formatting, lints on both builds, the tests that need no display                            |
| `task test:gui:x11`                        | the X11 window tests, on an Xvfb and openbox it starts and stops                            |
| `task test:gui:wayland`                    | every test on the Wayland build, window tests in headless sway and its X11 fallback on Xvfb |
| `task test:all`                            | all of the above                                                                            |
| `task build:x11`, `task build:wayland`     | a debug build, in `target-x11/` or `target-wayland/`                                        |
| `task install:wayland`, `task install:x11` | an optimised build, installed to `~/.cargo/bin`                                             |
| `task bench:compare BASE=origin/main`      | start-up time against a base revision, alternating rounds                                   |
| `task report:tools`                        | which of the needed tools are installed                                                     |

Each build target uses its own target directory, so the two builds don't
replace each other, and is stamped and checked with `--version`.
The commands below are what they run.

## Builds

The default build has native Wayland and falls back to X11. The X11-only
build, with Xft text instead of Pango/Cairo, is
`--no-default-features --features x11-only`; give it its own
`--target-dir` so switching doesn't rebuild FLTK each time:

```bash
cargo build
cargo build --no-default-features --features x11-only --target-dir target-x11
```

The packages each needs are the `apt` lines in
[`.github/workflows/ci.yml`](../.github/workflows/ci.yml).

## Tests

```bash
cargo test
```

That runs everything that needs no display:

- [`tests/cli.rs`](../tests/cli.rs): config errors, ordering and hiding,
  launching (with a stand-in `vivaldi`), logging and its permissions,
  `--edit`, `--install`, the command line, hostile links.
- [`tests/golden.rs`](../tests/golden.rs) compares `--explain`, `--list` and
  config-error output for a corpus of links and configs with the
  transcripts in [`tests/golden/`](../tests/golden). After an intended
  change, re-record them with `BROWSER_PICKER_BLESS=1 cargo test --test
  golden` and review the diff.
- [`tests/schema.rs`](../tests/schema.rs) checks a corpus of configs with
  both the program and `--schema-json`, which must agree.
- Unit tests, including a fake D-Bus peer that lies, trickles and stalls.

The tests read the schema with a small checker of their own. After changing
`src/rules.schema.json`, try it in [tombi](https://tombi-toml.github.io/tombi/)
as well, which is what it's for: put `#:schema` and the schema's path at the
top of a copy of `examples/rules.toml`, then run

```bash
uvx tombi lint --offline rules.toml
```

## Window tests

The window tests are opt-in, since they type into the display they're
given. On X11, with `xdotool`, `xprop` (package
`x11-utils`), `xclip`, ImageMagick and `strace`:

```bash
Xvfb :99 -screen 0 1280x800x24 -noreset &
DISPLAY=:99 openbox &
BROWSER_PICKER_GUI_DISPLAY=:99 cargo test --test gui -- --test-threads=1
```

That tests the default build's X11 fallback; run it again with
`--no-default-features --features x11-only --target-dir target-x11` for
the X11-only build.

Some of them watch the picker with `strace`, which can't read a
non-dumpable process's memory unless you're root or strace has
`CAP_SYS_PTRACE` (`sudo setcap cap_sys_ptrace+ep "$(command -v strace)"`).

Under Wayland, each test in a headless sway of its own, typing on a
virtual keyboard (`tests/keyboard/`) and copying with `wl-copy` (package `wl-clipboard`):

```bash
BROWSER_PICKER_SWAY_TESTS=1 cargo test --test wayland
```

They cover keys, clicks, pointer motion, cleaning up a malformed link,
the safety cover on a deceptive one, copied links and explaining them, both palettes, activation tokens across workspaces,
descriptors not leaking into the browser, the process that holds the
clipboard and what ends it, nothing being opened after start-up, and the
link staying off the process list while the picker waits.

To find a window test that only passes when everything is quick, freeze the
programs it uses while it runs, one name at a time:

```bash
BROWSER_PICKER_SWAY_TESTS=1 tools/stall.sh sway cargo test --test wayland
```

## Timing start-up

`tools/bench.sh` times whole runs from outside; `BROWSER_PICKER_TRACE=exit`
closes the picker as soon as it has drawn, for timing.

## Source layout

```
src/main.rs        the main flow, from a link to a browser
src/cli.rs         the command line and --help
src/explain.rs     --list and --explain
src/install.rs     --install: the desktop entries, the default browser
src/edit.rs        --edit
src/launch.rs      starting the browser, and detaching from our caller
src/argv.rs        hiding our command line, which has links in it
src/log.rs         the decision log
src/paths.rs       home and XDG directories, programs on $PATH
src/browsers.rs    the browsers, link wrappers and other built-in tables
src/discover.rs    targets from Local State, profiles.ini and $PATH
src/config.rs      rules.toml loading and checking (collects every error)
src/rules.schema.json  what --schema-json prints; by hand, tests compare it
                   with config.rs and browsers.rs
src/files.rs       reading a file without hanging or filling memory
src/asked.rs       what to do about the links asked for, as a whole
src/matching.rs    unwrapping, normalising, rule matching
src/cleanup.rs     what's wrong with a link, and the clean-ups for it
src/deception.rs   what makes a link look as if it goes somewhere else
src/clipboard.rs   what the clipboards hold, and whether that is a link
src/clipboard/     reading them, under Wayland and on X11
src/holder.rs      keeping a copied link on the clipboard after the window
                   closes; src/holder/ claims it, under Wayland and on X11
src/keys.rs        the picker's keys, from the config
src/lang.rs        which language to use, and what each has to say;
                   src/lang/ has one file for each
src/groups.rs      names for several targets, from the config
src/tools.rs       other programs to give a link to, from the config
src/order.rs       picker order, hiding, styles
src/picker.rs      the window (with src/picker/, the only code that uses FLTK)
src/picker/        its parts: state (what's shown, keys and clicks), says
                   (words about the keys), column (what's above the list)
                   and rows (the list), look (palettes, desktop settings),
                   keyboard, display, icons, text, wl (activation tokens),
                   reading (the clipboards, for --explain)
src/activation.rs  Wayland activation tokens and input serials, on FLTK's
                   connection
src/wayland.rs     the libwayland calls that all of these use
src/x11.rs         the Xlib calls, likewise
src/dbus.rs        just enough D-Bus to read the desktop's appearance
src/schemes.rs     the link schemes: which are accepted, which registered
src/urlpattern.rs  url patterns, split into scheme, host, port and path
src/fnmatch.rs     shell-style globs, for each of those parts and more
src/quote.rs       quoting for output and error messages
src/colour.rs      colour parsing; src/x11_colours.rs is the name table
src/trace.rs       BROWSER_PICKER_TRACE timings
assets/            the icon, built into the program
cmake/             FLTK build options (see .cargo/config.toml)
```

FLTK's build options live in
[`cmake/fltk-options.cmake`](../cmake/fltk-options.cmake), handed to the build
by [`.cargo/config.toml`](../.cargo/config.toml). CMake reads it only when
FLTK's build directory is first configured: after changing it, run `cargo
clean -p fltk-sys`.

Releases are the maintainer's; the process is in [release.md](release.md).
