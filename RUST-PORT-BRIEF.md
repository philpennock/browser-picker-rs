# browser-picker: Rust port brief

Handoff from a design-and-prototype session to a Code session. The Python
script `browser-picker` and its `rules.toml` are the working reference
implementation; this brief records what it does, why, what was tried and
dropped, and how to check the port matches it.

**Where this brief and the Python disagree, the Python in the repo wins.**
The owner has edited it since this brief's author last saw it (notably
`--edit`), so read it before porting each part.

---

## 1. Goal and success criteria

`browser-picker` is registered as the desktop's http/https handler on Linux.
Each clicked link either goes straight to a chosen browser profile (by rule)
or a small window asks which profile to use.

The original problem: Chromium-family browsers (Vivaldi is the main one)
open a link with no profile given in the profile recorded as `last_used` in
`Local State`. That value can be stale: it was observed set to a profile that
had no open window (after a restart for an upgrade), so links opened a new
window in an unused profile. The picker always passes `--profile-directory`,
so `last_used` is never consulted.

The port's goals:

1. **Faster window.** Python + Tk takes ~100–115 ms to the first frame
   (measurements in §9). Target: **≤ 40 ms** from process start to first
   frame, on the owner's machine.
2. **Behaviour parity** with the Python: same CLI, same config file and
   semantics, same decisions for the same URLs (§10 has a parity test).
3. **One self-contained binary**, no background process.

Non-goals: new features (see §11 for things deliberately left out).

## 2. Environment

- Linux desktop. Vivaldi primary, with several profiles; Chrome and Firefox
  also installed with profiles. Check whether the session is X11 or Wayland:
  it changes window placement and focus behaviour (§7.6).
- The owner's real setup has several profiles in each of Vivaldi, Chrome
  and Firefox, some with styles and letter keys; the test fixture (§10.1)
  stands in for it.
- The owner uses vim (fold markers in the Python), ruff and ty for Python.
  Expect the same care for Rust: `cargo clippy` clean, `rustfmt`.

## 3. Recommended stack

Toolkit choice decides the latency; language barely does.

| Concern | Choice | Notes |
|---|---|---|
| GUI | `fltk` (fltk-rs) | Measured: minimal FLTK window with 10 rows, whole process 15–45 ms. FLTK 1.4 has a native Wayland backend as well as X11; check the fltk-rs feature flags and the `FLTK_BACKEND` environment variable. Bundled build needs cmake and a C++ compiler. |
| TOML | `toml` → `toml::Value`, validated by hand | Don't deserialise straight into structs with `deny_unknown_fields`: serde stops at the first error, and the Python collects **all** config errors and shows them (§5.1). |
| JSON | `serde_json` (`Value`) | `Local State` is large; only `profile.info_cache` is needed. |
| URL parsing | `url` crate | Normalises differently from Python's `urlsplit` (§6.4). Test it. |
| Globs | `globset` | Default (`literal_separator(false)`) gives fnmatch's "`*` crosses `/`", which the rules rely on. Use `case_insensitive(true)` unless the rule says otherwise. |
| Regex | `regex` | No look-around or backreferences, unlike Python `re`. Acceptable; document it. `fancy-regex` only if a real rule needs it. |
| INI | small hand parser or `rust-ini` | Only for Firefox `profiles.ini`. |
| CLI | `lexopt` or `clap` (derive) | Either is fine for start-up time. Modes are mutually exclusive (§4). |

Avoid GTK4 and GPU-drawn toolkits (egui, iced, anything on wgpu): renderer,
theme and GL set-up cost tens of milliseconds or more before the first frame.
This wasn't measured, so don't pick one without timing it first.

Suggested layout, keeping FLTK out of every non-GUI path:

```
src/main.rs       CLI, mode dispatch, exit codes
src/browsers.rs   the dispatch table (BROWSERS, HIDE, REDIRECTORS, constants)
src/discover.rs   targets from Local State / profiles.ini / PATH
src/config.rs     rules.toml loading and validation (collect all errors)
src/matching.rs   unwrap, normalise, rule matching, decide()
src/order.rs      picker order and hide resolution
src/picker.rs     FLTK window (only module that touches fltk)
src/launch.rs     spawn detached, log, clipboard, editor exec, install
```

Add an environment variable such as `BROWSER_PICKER_TRACE=1` that prints
elapsed milliseconds at each phase (config loaded, targets found, window
built, first frame) to stderr, so start-up time can be measured on the real
desktop.

## 4. Command line

```
browser-picker [URL...]            normal use (what the desktop runs)
browser-picker --ask URL...        always show the picker
browser-picker --explain [URL...]  print the decision; open nothing
browser-picker --list              list targets, styles, skipped browsers
browser-picker --install           register as the default web browser
browser-picker -e | --edit         open an editor on the rules file
browser-picker --config PATH ...   use another rules file (any mode)
```

`--ask`, `--explain`, `--list`, `--install` and `--edit` are mutually
exclusive.

Exit codes:

| Code | When |
|---|---|
| 0 | browser launched; `--list`, `--explain`, `--install` done |
| 1 | picker cancelled (Esc, or Ctrl+C copy), or the browser failed to start |
| 2 | every argument was rejected as not a link (GUI error shown) |
| 69 | `--edit`: no editor found (EX_UNAVAILABLE) |
| 71 | `--edit`: exec failed (EX_OSERR) |

### 4.1 Accepting links

- An argument with no scheme that exists as a path becomes an absolute
  `file://` URI.
- Allowed schemes: `http`, `https`, `file`. Anything else is rejected and
  logged.
- No valid links but some rejected: show an error dialog listing them,
  exit 2.
- Some valid and some rejected: carry on with the valid ones, and add
  `ignored (not a web link): <arg>` to the picker's error banner (which
  forces the picker to show).

## 5. Configuration

Path: `$XDG_CONFIG_HOME/browser-picker/rules.toml`, default
`~/.config/browser-picker/rules.toml`. Treat empty XDG variables as unset
(XDG spec); the Python does `os.environ.get(var) or default`.

A missing file is not an error: every link goes to the picker.

### 5.1 Error policy

All problems are collected into a list, not raised. **If the list is
non-empty, the picker is always shown**, with each error in red at the top,
even when a rule matched. Bad rules are skipped; the rest still apply.
`--explain` and `--list` print the errors. This is deliberate: a typo must
never silently send links to the wrong profile.

Errors include: unknown top-level, rule or style keys; wrong value types;
unknown target ids in `fallback`, `order` (exact entries only), `hide`
(exact entries only), `style` (unless the key is a browser name), and in a
rule's `target`, `ask` or `suggest`; bad regexes; rules with no matcher;
rules without exactly one of `target`/`ask`; `ask` that is false or an
empty list; a style `key` that isn't a single letter.

### 5.2 Top-level keys

| Key | Type | Default | Meaning |
|---|---|---|---|
| `fallback` | string | `"ask"` | When no rule matches: `"ask"`, or a target id to open without asking. Unknown id → error, treated as `"ask"`. |
| `unwrap` | `"off"`/`"match"`/`"open"` | `"match"` | Redirect wrappers (§6.2): `off` matches the link as clicked; `match` matches the real destination but opens the link as clicked (keeps Outlook SafeLinks' click-time scanning); `open` matches and opens the destination. |
| `order` | list of ids/patterns | `[]` | Picker order (§7.1). |
| `hide` | list of ids/patterns | `[]` | Left out of the full picker (§7.2). |
| `log` | bool | `true` | Write the decision log (§8.3). |
| `style` | table of tables | `{}` | Button styles, keyed by target id or browser name. |
| `rules` | array of tables | `[]` | `[[rules]]`, first match wins. |

String-or-list fields accept either a single string or a list of strings.

### 5.3 Styles

`[style.<browser>]` applies to every profile of that browser;
`[style."<browser>/<profile>"]` overrides it key by key.

| Key | Meaning |
|---|---|
| `bg` | Background colour: a Tk colour name or `#rrggbb`. Invalid → default `#e6e6e6`. The port can drop Tk colour names if FLTK can't parse them, but must report it as a config error. |
| `fg` | Text colour. Default: black or white, whichever has more contrast with `bg` (relative luminance > 0.179 → black). |
| `label` | Replaces `"<Browser label> — <profile>"`. |
| `key` | Single letter that chooses this target. |
| `icon` | Second icon after the browser's: icon-theme name or path to an image. |
| `browser_icon` | `false` hides the browser's own icon. |

### 5.4 Rules

```toml
[[rules]]
note = "free text, shown as the reason"
url = "https://github.com/ExampleCorp/*"     # string or list
host = [".example-corp.com", "linear.app"]   # string or list
regex = '^https://docs\.google\.com/'        # string or list
case_sensitive = false                       # url and regex only
target = "vivaldi/Work"                      # open without asking
# or: ask = true | ["id", ...], with optional suggest = "id"
```

A rule needs at least one matcher. Every matcher kind present must match;
within a kind, any one entry is enough. Exactly one of `target` or `ask`.

## 6. Matching

### 6.1 Order of operations

For each link:

1. If `unwrap != "off"`, unwrap redirectors (§6.2) to get the **match URL**.
2. Normalise the match URL (§6.3), giving the **normalised URL** and **host**.
3. The first rule that matches decides. `target` → open there. `ask` → picker
   limited to that list (or all targets for `ask = true`), with `suggest`
   preselected.
4. No rule matched: `fallback` target, or the full picker.
5. The URL to **open** is the match URL if `unwrap = "open"`, otherwise the
   link as clicked.

Special cases:

- **No link given** (browser opened with no URL): always the picker, reason
  `no URL given`, even if `fallback` names a target.
- **Several links** with different decisions (different target, choice list
  or suggestion): the full picker, reason `these links match different
  rules`, suggestion from the first link.
- **Opening directly** requires: a decided target, no `--ask`, and no config
  errors or rejected arguments.

### 6.2 Unwrapping redirectors

Table in the dispatch section (host glob, path glob, query parameters):

```
google.com                          /url       q, url
www.google.com                      /url       q, url
*.safelinks.protection.outlook.com  *          url
slack-redir.net                     /link      url
l.facebook.com                      /l.php     u
www.youtube.com                     /redirect  q
```

Repeat up to 3 times. A match only counts if the parameter's value is an
`http`/`https` URL. Host compared lowercased; globs case-sensitive.

### 6.3 Normalising

- Scheme and host lowercased; host converted to ASCII (IDNA).
- `user:password@` dropped. **The host comes from a real parse**, so
  `https://github.com@evil.example/ExampleCorp/x` has host
  `evil.example` and must not match the GitHub rule. Keep a test for this.
- Default ports (`http:80`, `https:443`) dropped; others kept. IPv6 hosts in
  brackets.
- Empty path becomes `/` when there is a host.
- Query and fragment kept.

### 6.4 Port risk: the `url` crate normalises more

The `url` crate follows the WHATWG URL standard and also: resolves `.` and
`..` path segments, normalises percent-encoding, and rejects some strings
Python accepts. Mostly harmless or safer, but decisions can differ. Decide
per difference whether to accept it, and record it in the parity test's
expected differences. A string the `url` crate refuses to parse should be
treated as "not a link".

### 6.5 Matchers

- **`url`**: glob over the whole normalised URL, fnmatch style: `*` crosses
  `/`, `?` is one character, `[...]` classes. Case-insensitive unless
  `case_sensitive`. A pattern ending `/*` **also matches without that
  ending**, so `https://github.com/ExampleCorp/*` matches
  `https://github.com/ExampleCorp` (normalised to `.../ExampleCorp`)
  but `.../ExampleCorpElse` does not.
- **`host`**: always case-insensitive. A leading dot means the domain and
  every subdomain (`.example-corp.com` → `example-corp.com`, `www.example-corp.com`).
  Otherwise a glob (`*.example.com` matches subdomains only).
- **`regex`**: searched anywhere in the normalised URL (unanchored; users
  write `^`). Case-insensitive unless `case_sensitive`.

## 7. Targets, ordering and the picker window

### 7.1 Discovering targets

The dispatch table lives at the top of the source as data. Current entries
(the owner's version uses typed structs; copy the values from the Python):

| Key | kind | label | cmd | Profiles from | icon | new_tab_url |
|---|---|---|---|---|---|---|
| vivaldi | chromium | Vivaldi | `vivaldi` | `~/.config/vivaldi/Local State` | vivaldi | `vivaldi://startpage` |
| chrome | chromium | Chrome | `google-chrome` | `~/.config/google-chrome/Local State` | google-chrome | — |
| firefox | firefox | Firefox | `firefox` | first of `~/.mozilla/firefox/profiles.ini`, `~/.config/mozilla/firefox/profiles.ini` | firefox | (commented out: `about:newtab`) |

Kinds:

- **chromium**: `profile.info_cache` in `Local State`. Order: `Default`
  first, then by trailing number (`Profile 2` before `Profile 10`), then
  name. Display name = entry's `name`, or the directory. Duplicate display
  names become `"<name> (<dir>)"`. Target id `"<key>/<display name>"`.
  Command: `cmd --profile-directory=<dir> -- <urls>`.
- **firefox**: sections named `Profile*` with a `Name`. Command:
  `cmd -P <name> --new-tab <urls>`. (Untested against real Firefox.)
- **plain**: one target, id = key, command `cmd <urls>`.

`new_tab_url` is used as the URL when there are no links, so a running
browser opens a tab rather than a window. Vivaldi with
`--profile-directory=X -- vivaldi://startpage` is enabled in the owner's
copy.

Skipped browsers (shown by `--list`): `cmd[0]` not on `$PATH`; no profiles
found; or `cmd[0]` is a handler that would loop back to the picker
(`xdg-open`, `sensible-browser`, `x-www-browser`, `gio`, `kde-open`,
`kde-open5`) or resolves to the picker binary itself.

### 7.2 Hiding

`hide` entries from the config plus the compiled-in `HIDE` set, read the
same way:

- **Exact id**: always hidden, even if mentioned elsewhere. Unknown id →
  error.
- **Pattern** (contains `*`, `?` or `[`): hides matching targets that the
  config does not **mention**. Mentioned means: exact (non-pattern) entries
  in `order`, per-target `style` tables (not browser-wide ones), `fallback`,
  and any rule's `target`, `ask` or `suggest`. Patterns in `order` do
  **not** count, or `vivaldi/*` in `order` would cancel `vivaldi/*` in
  `hide`.

Hidden targets are left out of the full picker only. Rules can still send
links to them, an `ask = [...]` list still shows them, and `--list` marks
them `[hidden]`.

### 7.3 Picker order

Pool: all non-hidden targets, or the rule's `ask` list.

1. Exact ids go where they are listed.
2. A pattern places each pool target it matches that is not listed
   **exactly anywhere** in `order` and not already placed, in discovery
   order. Earlier patterns win.
3. Remaining pool targets follow, in discovery order.

Example: `["vivaldi/Work", "vivaldi/*", "vivaldi/Social"]` puts
Work first, other Vivaldi profiles next, Social last.

### 7.4 Window contents

Top to bottom:

1. The link (monospace, truncated to 300 characters with `…`, wrapped);
   with several links, `"   (+N more)"`. With no link:
   `(no link: just open the browser)`.
2. If the match URL differs from the link: `→ <match URL>` in grey.
3. The reason in grey (`rule 3: Work GitHub orgs`, `no rule matched`, …).
4. Each error in red, prefixed `⚠`.
5. One row per target, as a coloured bar:
   - number `1`–`9` (blank from the tenth row), bold;
   - the browser icon, then the style icon if set;
   - the label, filling the row;
   - the style's letter key on the right, bold.
6. If no targets: `No browsers found. Check BROWSERS at the top of the
   script.`
7. Footer hint in grey:
   `1–9 / letter: open  ·  ↑↓ Enter  ·  Ctrl+C: copy link  ·  Esc`.

Rows are about the same height as now; icons 24 px square. Icon lookup for
theme names: `hicolor/<size>x<size>/apps/<name>.png` under
`~/.local/share/icons`, `~/.icons`, `/usr/local/share/icons`,
`/usr/share/icons`, and both Flatpak export directories, trying sizes 24,
32, 48, 64, 128, 256, 22, 16, then `/usr/share/pixmaps/<name>.png`. FLTK can
also load SVG, so `scalable/apps/<name>.svg` is a reasonable addition.
Load icons only when the window is shown.

The selected row has a 3 px border in `#202020`; others have a border in the
window background colour (so rows don't shift).

### 7.5 Input

| Input | Action |
|---|---|
| Esc | cancel (exit 1, nothing opened, logged) |
| Enter, keypad Enter | open the selected row |
| Down, Tab | select next (wraps) |
| Up, Shift+Tab | select previous (wraps) |
| `1`–`9` | open that row, if it exists |
| a style letter | open that target (case-insensitive); not when Ctrl is held |
| Ctrl+C | copy the link(s), newline-joined, then exit without opening |
| click a row | open it |
| mouse **movement** over a row | select it |

- **Initial selection:** the suggested target if it's in the list,
  otherwise the first row.
- **Hover only on motion:** select on pointer *motion*, not on the pointer
  entering a row. The window opens near a pointer that isn't moving, and
  selecting on enter would replace the suggested target with whatever row
  appears under it, so Enter would open the wrong profile. This was a real
  bug in the first version.
- **Copying:** pipe to `wl-copy` (only if `WAYLAND_DISPLAY` is set), then
  `xclip -selection clipboard`, then `xsel --clipboard --input`. If none
  works, put the text on the toolkit's clipboard, stay open, and show:
  "Copied, but the clipboard only keeps it while this window is open
  (install wl-copy, xclip or xsel to fix)."

### 7.6 Window placement, focus and Wayland

Python/Tk runs through XWayland and does this:

- title `Open link with…`, not resizable, always on top;
- placed with the pointer near the top centre (x = pointer − width/2,
  y = pointer − 20), clamped to the screen; if the pointer position is
  unavailable, centred horizontally and a third of the way down;
- lifts itself and forces focus 30 ms after showing.

With a **native Wayland** backend, clients cannot read the global pointer
position, place their own windows, or stay on top, and focus depends on
the compositor. GNOME, for example, may show a "… is ready" notification
instead of focusing a window opened without an activation token. Points to
investigate:

- The launching app may pass `XDG_ACTIVATION_TOKEN` (Wayland) or
  `DESKTOP_STARTUP_ID` (X11). Using it may be what gets the picker focused
  on Wayland.
- Whether to pass a fresh activation token on to the browser so its window
  raises.
- If native Wayland behaves worse, fall back to X11 (`FLTK_BACKEND=x11`) and
  keep the current placement behaviour.

Decide by testing on the real desktop. Don't assume.

### 7.7 If the window can't be shown

If the GUI can't start (no display, toolkit failure), open the suggested
target, or else the first target in picker order; print the reason to
stderr and log it. If there are no targets at all, exit 1.

## 8. Side effects

### 8.1 Launching

- argv = target argv + (URL prefix + URLs), or + (URL prefix +
  `new_tab_url`) when there are no links and it's set, or nothing.
- **Detached**: new session (`setsid` in `pre_exec`, or
  `CommandExt::process_group(0)` as the minimum), stdin/stdout/stderr to
  `/dev/null`, no inherited descriptors. The picker exits straight away;
  the calling app must not stay tied to the browser.
- Never use a shell.
- On spawn failure: error dialog `Could not start <argv>: <error>`, exit 1.

### 8.2 `--edit`

Read the Python's `cmd_edit` for the exact current behaviour. As last seen:

- Editor: first non-empty of `BROWSER_PICKER_EDITOR`, `VISUAL`, `EDITOR`,
  split like a shell (`shlex.split`; the `shell-words` crate), so
  `"code --wait"` works. Otherwise the first of these found on `$PATH`:
  `sensible-editor`, `editor`, `hx`, `helix`, `nvim`, `vim`, `vi`, `emacs`,
  `mg`, `jove`, `joe`, `nano`. None → message on stderr, exit 69.
- Path: the `--config` path (not always the default), made absolute so it
  can't look like an option. No `--` before it. Parent directory created
  if missing.
- If the editor's base name is `vi`, `vim` or `nvim`, add
  `+/\[\[rules\]\]` **before** the path so it opens at the first rule.
  Best effort; no other editors get a jump (owner's decision).
- Flush output, then **exec** the editor (`CommandExt::exec`) so it owns
  the terminal, signals and exit status. Exec failure → stderr message,
  exit 71.

### 8.3 Log

`$XDG_STATE_HOME/browser-picker/log` (default `~/.local/state/…`), unless
`log = false`. One line per event, local time, `YYYY-MM-DDTHH:MM:SS`:

```
2026-12-18T14:03:11 'vivaldi/Work' (rule 1: Work GitHub orgs) ['https://…']
2026-12-18T14:05:40 'vivaldi/Personal' (picked) ['https://…']
2026-12-18T14:06:02 cancelled ['https://…']
2026-12-18T14:06:30 rejected 'ftp://…'
```

Exact formatting can change; the content can't. When the file passes
1,000,000 bytes, rename it to `log.1` first. Logging failures are ignored.

### 8.4 `--install`

- Writes `$XDG_DATA_HOME/applications/browser-picker.desktop` (copy the
  template from the Python: `Exec=<absolute path> %U`, `NoDisplay=true`,
  `Categories=Network;WebBrowser;`, MIME types `x-scheme-handler/http`,
  `x-scheme-handler/https`, `text/html`, `application/xhtml+xml`). Quote
  the path if it contains whitespace.
- Then runs, if installed, reporting each:
  `update-desktop-database <dir>`;
  `xdg-settings set default-web-browser browser-picker.desktop`;
  `xdg-mime default browser-picker.desktop <the four MIME types>`.
- Notes: warn if the binary isn't executable; mention `$BROWSER` if set;
  say where to put `rules.toml` if it doesn't exist.

### 8.5 `--list` and `--explain`

Same information as the Python's output; the format can be tidied.

- `--list`: the config path (and whether it exists), config errors, each
  target in picker order then hidden ones (id, base command, `[hidden]`,
  resolved style), then skipped browsers with reasons.
- `--explain`: config errors and rejected arguments, then per link: the
  link, the unwrapped URL if different, the normalised URL, the reason,
  and either `open in '<id>'` with the exact command (shell-quoted), or
  `ask` with the limit and suggestion. If config errors exist, note that
  the picker would be shown instead. With no links: one block for
  "(none)".

Neither mode may initialise FLTK.

## 9. Performance

Measured in a 2-core VM under Xvfb (so absolute numbers are pessimistic;
the proportions matter):

| Phase (Python 3.12 + Tk) | ms |
|---|---|
| interpreter start | ~13 |
| stdlib imports (dataclasses/inspect ~10, argparse ~10, re, tomllib, pathlib) | ~34 |
| import tkinter | ~7 |
| `Tk()` (Tcl/Tk load, display connection, fonts) | ~35 |
| build and draw 10 rows | ~13 |
| **total to first frame** | **~100–115** |

Minimal C++ FLTK program, 10 coloured rows, whole process: **15–45 ms**,
usually 25–35. Most of that is the display connection and font set-up,
which any toolkit pays.

Outside the picker's control, and the same for any implementation: the
clicking app running `xdg-open` (a shell script that detects the desktop),
the window manager placing the window, and any open animation. Measure the
whole click-to-window time on the real desktop before and after; if the
difference isn't noticeable, the port isn't worth finishing.

## 10. Testing

### 10.1 Fixture

All tests run with a temporary `HOME`, empty `XDG_*`, and `PATH` starting
with a directory holding a fake `vivaldi`:

```sh
#!/bin/sh
printf '%s\n' "$*" >> "$TESTDIR/launched"
```

and a fake `~/.config/vivaldi/Local State`:

```json
{"profile":{"info_cache":{
 "Default":{"name":"Personal"},
 "Profile 2":{"name":"Consulting"},
 "Profile 1":{"name":"Work"},
 "Profile 10":{"name":"Social"},
 "Profile 3":{"name":"Old Test"},
 "Profile 4":{"name":"Banking"}}}}
```

Discovery order must be Personal, Work, Consulting, Old Test, Banking,
Social (`Profile 10` after `Profile 4`). Use the sample
`rules.toml` from the repo as the base config.

### 10.2 Parity test (most valuable)

Run Python `--explain` and Rust `--explain` over the same list of URLs and
configs, and diff normalised output. Record any accepted difference (for
example from §6.4) explicitly in the test. Suggested URL corpus, with the
Python's decisions under the sample config:

| URL | Expected |
|---|---|
| `https://github.com/examplecorp/widget-server/pull/12` | rule 1 → vivaldi/Work (case-insensitive) |
| `https://github.com/ExampleCorp` | rule 1 → vivaldi/Work (`/*` also matches bare) |
| `https://github.com/ExampleCorpElse/x` | no rule matched → ask |
| `https://github.com@evil.example/ExampleCorp/x` | no rule matched → ask (host is evil.example) |
| `https://www.google.com/url?q=https%3A%2F%2Fold.reddit.com%2Fr%2Frust&sa=D` | unwrapped to old.reddit.com → Social rule; opens the **original** link (`unwrap = "match"`) |
| `https://docs.google.com/document/d/1` | ask limited to Work + Personal, Work suggested |
| `https://example.org/` | no rule matched → ask |
| `ftp://x/` | rejected |
| `https://WWW.Example-Corp.COM:443/` | host rule → Work; normalised without `:443` |
| `https://example-corp.com.evil.example/` | must **not** match `.example-corp.com` |
| `https://bücher.example/` | host compared as `xn--bcher-kva.example` |
| (no URL), with `fallback = "vivaldi/Work"` | ask (no URL always asks) |

### 10.3 Config error cases

- `fallback = "vivaldi/Nope"` → error, behaves as `ask`.
- Rule with `target = "vivaldi/work"` (wrong case) → error, rule skipped.
- Rule with matchers but neither `target` nor `ask` → error.
- Rule with `ask = []` or `ask = false` → error.
- Unknown key at any level → error.
- Any error present + a matching rule → picker shown, not a direct open.

### 10.4 Hide and order cases

Using the six-profile fixture:

- `hide = []`, sample `order` → all six shown; order: Work, Consulting,
  Personal, Old Test, Banking, Social (`vivaldi/*` placement).
- `hide = ["vivaldi/*"]` → Old Test and Banking hidden (not mentioned);
  `order`'s own `vivaldi/*` does not un-hide them.
- Add a rule targeting `vivaldi/Banking` → Banking shown again.
- `hide = ["vivaldi/*", "vivaldi/Personal", "vivaldi/Nope"]` → Personal
  hidden despite being in `order`; error for Nope.
- `order = ["*/Old*", "vivaldi/Work", "vivaldi/*", "firefox/*",
  "vivaldi/Nope"]` → Old Test first (earlier pattern wins), Work, then
  the rest; no error for the unmatched `firefox/*`; error for Nope.

### 10.5 Launch cases

- Rule match → fake `vivaldi` receives
  `--profile-directory=Profile 1 -- <url>`; picker process has exited.
- No URL with `new_tab_url` set and a target chosen →
  `--profile-directory=Default -- vivaldi://startpage`.
- Link with `new_tab_url` set → the link, not the start page.

### 10.6 GUI cases (Xvfb + xdotool, optional in CI)

These were run against the Python and all passed:

- docs.google.com link → limited picker, Enter opens the suggested
  Work.
- unmatched link, press `x` → Social.
- unmatched link, press `2` → the second row.
- Esc → nothing launched, exit 1.
- config with errors → red banner visible, picker shown.
- pointer resting over the rows when the window opens → the suggested
  target stays selected.

## 11. Decided against or shelved (don't re-propose without new information)

- **Profile pictures as a second icon.** Built and tested, then dropped:
  +50–75 ms to the window (reading every profile's `Preferences` and
  loading Pillow); Vivaldi didn't record its pictures anywhere the script
  could find; the owner doesn't want Google account pictures.
- **"Any of these profiles, whichever is open."** Shelved. Chromium has no
  reliable record of which profiles have open windows:
  `profile.last_used` was observed stale (pointing at a profile with no
  window after a restart); `profile.last_active_profiles` matched reality
  in one sample but is mainly for session restore, and `Local State` is
  written with a delay. `ask` + `suggest` covers the need with one
  keypress.
- **Jump-to-rules for editors other than vi/vim/nvim** (helix, nano, …):
  not worth the complexity.
- **A resident background picker** for faster windows: rejected in favour
  of this port (no process to manage).
- **"Remember this" button** that writes a rule, and an **auto-open
  timeout**: ideas only, never requested.

## 12. Suggested order of work

1. Data and non-GUI code: dispatch table, discovery, config validation,
   matching, ordering, `--list`, `--explain`. Get the parity test passing.
2. Launching, logging, `--install`, `--edit`.
3. The FLTK window: rows, colours, icons, keyboard, mouse, copy.
4. Start-up tracing; measure on the real desktop (X11 and Wayland backends
   if relevant); compare with the Python end to end.
5. Only then retire the Python.
