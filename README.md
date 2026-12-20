# browser-picker

Registered as the desktop's http/https handler on Linux, `browser-picker`
sends each clicked link straight to the right browser profile by rule, or
shows a small window asking which profile to use. It always passes the
profile explicitly, so Chromium's stale `last_used` profile is never
consulted.

This is a Rust port of the Python script in
[`reference/browser-picker`](reference/browser-picker), which stays in the
repository as the reference implementation and for the parity tests. The
handoff brief is [`RUST-PORT-BRIEF.md`](RUST-PORT-BRIEF.md). The
configuration file, its rules and the command line are the same.

```
browser-picker [URL...]            normal use (what the desktop runs)
browser-picker --ask URL...        always show the picker
browser-picker --explain [URL...]  print the decision; open nothing
browser-picker --list              list targets, styles, skipped browsers
browser-picker --install           register as the default web browser
browser-picker -e | --edit         open an editor on the rules file
browser-picker --config PATH ...   use another rules file (any mode)
```

Rules live in `~/.config/browser-picker/rules.toml`;
[`reference/rules.toml`](reference/rules.toml) is a commented example. The
browsers on offer are compiled in: edit the table in
[`src/browsers.rs`](src/browsers.rs) and rebuild.

## Building and installing

FLTK is built from source as part of the build, so you need CMake, a C++
compiler and the X11 development headers. On Debian or Ubuntu:

```bash
sudo apt install cmake g++ libx11-dev libxext-dev libxft-dev libxinerama-dev libxcursor-dev libxrender-dev libxfixes-dev libfontconfig-dev
```

```bash
cargo build --release
```

```bash
install -m 755 target/release/browser-picker ~/.local/bin/
```

```bash
~/.local/bin/browser-picker --install
```

`--install` writes the desktop entry pointing at the binary it was run as,
so run it from where the binary will live.

### Features

| Feature | Default | What it does |
|---|---|---|
| `xft` | on | Text drawn with Xft. Pango is the FLTK default, but it brings ~30 more shared libraries and costs about 5 ms before the first frame. Xft doesn't shape complex scripts or lay out right-to-left text; Pango does. |
| `wayland` | off | FLTK's native Wayland backend as well as X11. Needs Pango, so: `cargo build --release --no-default-features --features wayland` (plus `libpango1.0-dev libwayland-dev wayland-protocols libxkbcommon-dev libgl1-mesa-dev`). |

With `wayland` built in, the picker uses native Wayland whenever
`WAYLAND_DISPLAY` is set, and falls back to X11 (XWayland) if it can't
connect. Set `FLTK_BACKEND=x11` to use XWayland anyway, which keeps the
Python's behaviour: always on top, focus forced, placed at the pointer
(where the X server knows it). Under native Wayland the compositor decides
placement and focus, and the picker can't stay on top.

FLTK's own build options are in
[`cmake/fltk-options.cmake`](cmake/fltk-options.cmake), which
[`.cargo/config.toml`](.cargo/config.toml) hands to `fltk-sys` as
`CFLTK_TOOLCHAIN`. It turns off FLTK's D-Bus support, which the Wayland
backend only uses to read the cursor theme. That leaves out libdbus (48
shared libraries instead of 56) and two blocking calls at start-up; the
pointer over the picker uses `$XCURSOR_THEME` and `$XCURSOR_SIZE` if both
are set, else the default theme at size 24. CMake reads the file only
when FLTK's build directory is first configured, so in a checkout built
before it existed run `cargo clean -p fltk-sys` once; a test fails until
you do.

### Activation tokens (native Wayland)

A Wayland compositor only lets a window take focus, or brings it forward
from another workspace, for a token tied to something the user just did
(`xdg-activation-v1`). The picker uses them both ways:

- **Picker:** if whatever opened the link passed `XDG_ACTIVATION_TOKEN`,
  the picker presents it, so it gets the focus where the compositor would
  otherwise only flag it (GNOME's "is ready" notification).
- **Browser:** when you pick a target, the picker asks the compositor for a
  token for that key press or click and starts the browser with it in
  `XDG_ACTIVATION_TOKEN` and `DESKTOP_STARTUP_ID`. The browser presents it
  for its window, so the compositor raises it, switching workspace if it's
  on another one. When no picker shows (a rule matched), the browser gets
  the token we were given, untouched.

Whether the compositor switches workspace is its decision: sway, for one,
only marks the window urgent unless `focus_on_window_activation focus` is
set. Getting the token takes well under a millisecond, after you pick.

### Dark mode and high contrast

`appearance = "dark"` or `"light"` in rules.toml fixes the picker's look;
the default, `"auto"`, follows the desktop's light/dark preference (GNOME,
KDE and others publish it through the `xdg-desktop-portal` Settings
interface). High contrast always follows the desktop: the portal's
`contrast` setting, or GNOME's own high-contrast switch on older portals.
It makes every text colour at least 7:1 against its background and
outlines the rows, in light or dark.

The questions go over the session bus on a thread of their own, started
before the display connection, so a running portal's answer (a
millisecond or two) costs nothing. With no answer within 20 ms of start,
or no session bus at all, the picker is light, normal contrast. The D-Bus
client is a couple of hundred lines in [`src/dbus.rs`](src/dbus.rs): a few
method calls, no library. The picker reads the desktop once, as it opens.

A style's `bg` is that target's colour in every appearance. Its `fg` is
used where it reads on that `bg` (4.5:1, or 7:1 in high contrast);
otherwise the row gets black or white text, whichever reads better. So one
`fg` serves every appearance: `fg = "black"` without a `bg`, say, reads
on the light row and gives way to white on the dark one.

## Start-up time

Measured in a 2-core VM under Xvfb + openbox, from starting the process to
the window being visible (`tools/bench.sh`, 20 runs each, same config):

| | median | min |
|---|---|---|
| Python 3.12 + Tk | 124 ms | 111 ms |
| Rust + FLTK (Xft) | 30 ms | 24 ms |

Inside the process (`BROWSER_PICKER_TRACE=1`), the first frame is drawn
about 12 ms after `main` starts: ~3.5 ms connecting to the display, ~4 ms
loading fonts, ~4 ms to map and draw the window. Rule-matched links never
open a display connection: the browser is started under 1 ms after `main`,
and a whole run takes about 4 ms.

To measure on the real desktop:

```bash
BROWSER_PICKER_TRACE=1 browser-picker --ask https://example.org/
```

```bash
tools/bench.sh 20 target/release/browser-picker
```

```bash
tools/bench.sh 20 python3 reference/browser-picker
```

`BROWSER_PICKER_TRACE=exit` closes the picker as soon as it has drawn, for
timing whole runs.

## Differences from the Python

Deliberate, and covered by tests (`KNOWN_DIFFERENCES` in
[`tests/parity.rs`](tests/parity.rs) and the tests in
[`tests/cli.rs`](tests/cli.rs)):

- **Links are parsed the way browsers parse them** (the `url` crate, which
  follows the WHATWG URL standard) instead of with `urlsplit`. So `.` and
  `..` path segments are resolved, spaces and non-ASCII in the path and
  query are percent-encoded before rules see them, and a backslash counts
  as a slash in http(s) links (`https://evil.example\@github.com/` goes to
  evil.example, and now matches as evil.example). IDNA uses UTS #46 rather
  than IDNA 2003, which only matters for a few characters such as `ß`.
- **A string that isn't a valid URL is not a link**: rejected like `ftp:`,
  with `(not a valid link)` in `--explain`.
- **Regexes** use the `regex` crate: no look-around or backreferences. Such
  a pattern is reported as a bad regex, not silently dropped.
- **Style values are checked**: a `bg` or `fg` that isn't a colour, or a
  `label`, `icon` or `browser_icon` of the wrong type, is a config error
  (so the picker shows it), where the Python fell back to defaults
  silently. Colours are `#rgb`, `#rrggbb` (and the 12- and 16-bit forms) or
  an X11 colour name, as Tk accepts on X11.
- **A row's `fg` must read on its `bg`** (4.5:1, 7:1 in high contrast), or
  black or white is used instead; the Python used it regardless.
- **`target = ""`** (and an empty `suggest` or `ask` entry) is an unknown
  target. The Python quietly treated it as "ask everything".
- **Messages from libraries** (TOML syntax errors, regex errors, file
  errors) are worded differently; the other config errors are identical.
  TOML 1.1 syntax is accepted.
- **The window** uses FLTK's fonts and looks a little different. It's
  clamped to the monitor under the pointer rather than to the whole X
  screen, and long URLs wrap mid-word instead of leaving a lone `→`.
- Empty entries in `$PATH` aren't searched (`shutil.which` treats them as
  the current directory).
- `--list` and `--explain` exit quietly when their output pipe closes.
- **New in rules.toml:** `appearance` (see [Dark mode](#dark-mode-and-high-contrast)). The
  Python rejects it as an unknown key.

Everything else, including `--list` and `--explain` output and every
config error message, is checked against the Python by the parity tests.

## Tests

```bash
cargo test
```

- [`tests/parity.rs`](tests/parity.rs) runs the Python reference and the
  Rust binary over the same links and configs and compares `--explain` and
  `--list` output exactly. It needs Python 3.11+ (`BROWSER_PICKER_PYTHON`
  to choose one); without it, it's skipped with a note.
- [`tests/cli.rs`](tests/cli.rs): config errors, hiding and ordering,
  launching (with a fake `vivaldi`), logging, `--edit`, `--install`, the
  command line, and that the binary doesn't link libdbus.
- [`tests/gui.rs`](tests/gui.rs) drives the window with xdotool. It's
  opt-in, since it types into whatever display it's given:

```bash
Xvfb :99 -screen 0 1280x800x24 &
DISPLAY=:99 openbox &
BROWSER_PICKER_GUI_DISPLAY=:99 cargo test --test gui -- --test-threads=1
```

It covers Enter on the suggestion, letter and number keys, arrows and Tab,
Escape, the error banner, Ctrl+C copying, clicks, motion selecting a row,
the dark and light palettes (sampling the window with ImageMagick's
`import`),
the browser starting in its own session with no inherited descriptors, and
the bug the brief warns about: a window that opens with a row under a
resting pointer keeps the suggested target selected. It also fails on any X
error the picker prints, and runs one picker under its own Xvfb with a
window manager that maps windows late, to check focus still arrives.

- [`tests/wayland.rs`](tests/wayland.rs) runs the picker under native
  Wayland, each test in a headless sway of its own, typing with `wtype`.
  It's opt-in and needs a build with the `wayland` feature:

```bash
BROWSER_PICKER_SWAY_TESTS=1 cargo test --no-default-features --features wayland --test wayland
```

It checks that a picked browser presenting the picker's token is brought
forward from another workspace, that a token we were given is used for the
picker and not passed on, and that Escape cancels.

## Source layout

```
src/main.rs       command line, --list, --explain, the main flow
src/browsers.rs   the dispatch table: browsers, HIDE, redirectors, constants
src/discover.rs   targets from Local State, profiles.ini and $PATH
src/config.rs     rules.toml loading and checking (collects every error)
src/matching.rs   unwrapping, normalising, rule matching, decide()
src/order.rs      picker order, hiding, styles
src/picker.rs     the FLTK window (the only module that uses FLTK)
src/activation.rs Wayland activation tokens, on FLTK's connection
src/dbus.rs       just enough D-Bus to ask the portal for light or dark
src/launch.rs     launching, the log, clipboard, --install, --edit
src/fnmatch.rs    Python's fnmatchcase
src/pyfmt.rs      Python-compatible repr() and shlex quoting for output
src/colour.rs     colour parsing; src/x11_colours.rs is the name table
src/trace.rs      BROWSER_PICKER_TRACE timings
```
