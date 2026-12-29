# browser-picker

If you keep work and personal life in separate browser profiles, every link
you click elsewhere (chat, mail, a terminal) lands in whichever profile the
browser last used. `browser-picker` fixes that on Linux: register it as
the default browser, and it sends each link to the right profile by your
rules, or asks with a small window that's there before you notice it
and answers to one key press.

![The picker, light](docs/picker-light.png) ![The picker, dark](docs/picker-dark.png)

- **Rules** by URL pattern, host or regex: open in a given profile, or ask
  with a short list and a suggested default.
- **Offers a [download tool](#download-tools)** too, if you like, for PDFs
  and other links you choose.
- **Fast:** the window is drawn under 20 ms after the program starts; a
  link that matches a rule is handed to the browser in about 5 ms, with no
  window at all.
- **Keyboard first:** number keys, a letter per profile, arrows and Enter,
  Page Up/Down and Home/End in a long list, Escape to cancel, Ctrl+C to
  copy the link instead, Ctrl+L to show the part of it that's hidden.
  Most of these [can be changed](#keys).
- **Opens a link you copied:** `browser-picker --from-clipboard`, on a
  hotkey, say. See [Links from the clipboard](#links-from-the-clipboard).
- **Spots a broken link** (bad characters, a line break from a wrapped
  copy), and [cleans it up](#cleaning-up-a-link) if you ask.
- **Sees through redirect wrappers** (Google, Outlook Safe Links, Slack,
  Facebook, YouTube), so rules match where the link really goes.
- **Fits the desktop:** native Wayland or X11, follows dark mode and high
  contrast, and hands the browser an activation token so its window comes
  forward, even from another workspace.
- **Careful with your links:** kept off the process list while you
  choose, never logged unless you ask, never turned into a browser
  option, and anything that isn't a web or file link is refused. See [Privacy and security](#privacy-and-security).

Supported browsers: Vivaldi, Chrome, Chromium, Brave, Opera and Firefox,
each with all its profiles. Others are a few lines in
[`src/browsers.rs`](src/browsers.rs) and
[`src/rules.schema.json`](src/rules.schema.json); issues and pull requests are welcome.
A few limits:

- Each browser is found by one command name (`chromium`, `brave-browser`,
  `opera`): Fedora's `chromium-browser`, the Brave snap's `brave` and
  Flatpak installs aren't found unless you add them there.
- Chromium's profiles are read from `~/.config/chromium`, or from the
  Ubuntu snap's `~/snap/chromium/common/chromium`.
- Opera keeps Chromium's profile layout, but not every Opera build offers
  a way to add a profile from its menus. A profile Opera hasn't named
  shows by its folder name (`Default`, `Profile 1`). An older install
  that keeps its one profile directly in `~/.config/opera` shows as
  `opera/Default`. Opera GX's "side profiles" aren't supported. The Opera
  snap works, icon included.

Other programs, such as a download manager, need no code: you
[define them in the config](#download-tools).

## Install

You need Rust 1.88 or later: if `cargo --version` doesn't work, install
it from [rustup.rs](https://rustup.rs). FLTK, the toolkit, is compiled as
part of the build, so you also need CMake, a C++ compiler, and the X11,
Wayland and Pango headers. libdbus's are needed too: the linker asks for
them even when the build ends up not using it. On Debian or Ubuntu:

```sh
sudo apt install cmake g++ libx11-dev libxext-dev libxft-dev \
  libxinerama-dev libxcursor-dev libxrender-dev libxfixes-dev \
  libfontconfig-dev libpango1.0-dev libwayland-dev wayland-protocols \
  libxkbcommon-dev libgl1-mesa-dev libdbus-1-dev
```

Then build and install, which puts the program in `~/.cargo/bin/`. From a
copy of this repository (recommended):

```sh
git clone https://github.com/philpennock/browser-picker-rs
cd browser-picker-rs
cargo install --locked --path .
```

This builds FLTK without its own D-Bus use, which it would only need for
the cursor theme under Wayland (see [Troubleshooting](#troubleshooting)):
8 fewer shared libraries and two fewer blocking calls at start-up.

Or from crates.io. Cargo doesn't read a crate's own build settings when
installing it from there, so that FLTK option has to be passed by hand.
Without it everything still works, just linked to libdbus:

```sh
printf 'set(FLTK_USE_DBUS OFF CACHE BOOL "" FORCE)\n' > "$HOME/fltk-no-dbus.cmake"
CFLTK_TOOLCHAIN="$HOME/fltk-no-dbus.cmake" cargo install --locked browser-picker
```

Then make it the default browser. This writes a desktop entry pointing at
the binary you run, so run the installed one:

```sh
~/.cargo/bin/browser-picker --install
```

It runs `xdg-settings`, `xdg-mime` and `update-desktop-database` for you,
naming each command before it runs and saying how it went and how long it
took. The first can take several seconds. It also adds an application,
[Open Copied Link](#a-launcher-and-a-hotkey), which you can ignore. If
you've saved the `--schema-json` output beside your rules file, as
`rules.schema.json`, it brings that copy up to date.

To undo the install, choose another default browser in your desktop's
settings, then delete what it wrote:

```bash
rm ~/.local/share/applications/browser-picker{,-clipboard}.desktop
rm ~/.local/share/icons/hicolor/scalable/apps/browser-picker.svg
```

To update later, run the same `cargo install` command again (after a
`git pull` in the copy of the repository), then
`~/.cargo/bin/browser-picker --install`, in case the desktop entries or
the schema have changed.

### Wayland and X11

The build uses native Wayland when `WAYLAND_DISPLAY` is set, and X11
otherwise. `FLTK_BACKEND=x11` forces X11 (through XWayland in a Wayland
session), which can keep the picker on top and place it at the pointer;
under Wayland the compositor decides those, and only native Wayland
hands the browser an activation token.

On a desktop that only ever runs X11, a lighter build draws text with Xft
instead of Pango/Cairo: about 5 ms faster to the window and 23 fewer
shared libraries. It needs only the first nine packages above. Add two
options to either `cargo install` command:

```sh
cargo install --locked --path . --no-default-features --features x11-only
```

To see which build you have installed (0 means X11-only):

```sh
ldd ~/.cargo/bin/browser-picker | grep -c wayland
```

## Configure

```sh
browser-picker --edit
```

opens `~/.config/browser-picker/rules.toml` in `$EDITOR`. Start from
[`examples/rules.toml`](examples/rules.toml), which explains every setting
in its comments. In short:

```toml
fallback = "ask"            # no rule matched: ask, or name a target

[[rules]]
url = "https://github.com/my-employer/*"
target = "vivaldi/Work"

[[rules]]
host = "docs.google.com"
ask = ["vivaldi/Work", "vivaldi/Personal"]
suggest = "vivaldi/Work"

[style."vivaldi/Work"]
bg = "#10B981"
key = "w"
```

Two buttons can't share a `key`: if a picker would show both, that's a
mistake, and until you fix it only one of them has the letter. A `key` for a
whole browser, under `[style.firefox]` say, goes to the first of its profiles
in the picker that has none of its own.

The first rule that matches decides, unless it says
[`continue`](#download-tools).

A `url` pattern is `scheme://host/path`, and `*` never crosses from one of
those parts into the next: `https://*.example.com/*` can't match
`https://evil.example/?u=https://www.example.com/`. A pattern without all
three parts is reported as a mistake; to match text anywhere in a link, use
`regex`. A `host` pattern is a host name alone, with no `https://`, path or
port; anything else there is reported too.

Targets are `browser/profile name`. To see what it found, and what it
would do with a link:

```sh
browser-picker --list
```

```sh
browser-picker --explain 'https://docs.google.com/document/d/x'
```

A mistake in the file never sends a link to the wrong place: every link
then shows the picker, with the error at the top. That includes
rules it won't read: over 1 MiB, or not in a regular file. (A symlink to one
is fine, and `--config` can name a pipe.)

### Command line

```
browser-picker [URL...]            what the desktop runs
browser-picker --ask URL...        always show the picker
browser-picker --from-clipboard    show the picker for the link you copied
browser-picker --explain [URL...]  print the decision; open nothing
browser-picker --from-clipboard --explain
                                   the same, for the link you copied
browser-picker --list              list targets, styles, skipped browsers
browser-picker --install           register as the default web browser
browser-picker --schema-json       print a JSON Schema for the rules file
browser-picker -e | --edit         edit the rules file
browser-picker --config PATH ...   use another rules file (any mode)
```

With no link, the chosen browser opens a new tab or window.

On a desktop, `browser-picker` returns at once (status 0) and carries on
by itself, so whatever started it isn't left waiting with the link on its
command line. `--ask` stays in the foreground and exits 1 if you cancel or
copy the link instead, as does normal use with
`BROWSER_PICKER_FOREGROUND=1`.

If the browser fails within ten seconds of being started, the picker
opens, even if a rule chose that browser. It says what happened, and you
can try again, choose another browser or copy the link. To notice that,
`browser-picker` keeps running for those ten seconds, or until the browser
has passed the link to its running copy, which usually takes a moment.

After Ctrl+C the window closes, and a small process stays to keep the link
on the clipboard: on Linux, copied text lives in the program that copied
it. It goes as soon as you copy something else, and after five minutes at
most; some desktops, GNOME among them, keep the link even then. `ps`
shows it as `browser-picker [holding clipboard until next copy, at most 5
minutes]`. (With `BROWSER_PICKER_FOREGROUND=1` it's the picker itself that
stays.)

### Links from the clipboard

```sh
browser-picker --from-clipboard
```

shows the picker for the link you last copied. It never opens anything by
itself: a rule that matches only has its browser selected, ready for Enter.

Linux desktops have two clipboards, and the picker shows what's in each:

- **Clipboard**: what you copied, with Ctrl+C or "Copy link".
- **Selected text**: what you last highlighted, also called the primary
  selection. `--from-clipboard=primary` starts with this one.

**Ctrl+P** goes from one to the other if both hold links, and **Ctrl+V**
reads them again. It's the link as it was when read, whatever is copied
after that.

It takes one link, or several with each on a line of its own. Text such as
`example.com/page` gets `https://` put in front, and the picker says so
(**Ctrl+K** takes it out again). Anything else is only called what it is:
"not a URL", "not text", or "marked secret, so not read" for what a
password manager has marked as a password. Not every password manager does,
but what isn't a link is never shown.

Ctrl+C is only of use here once the link is cleaned up, or if it came
from the selected text.

To see what the rules make of a copied link, without opening anything:

```sh
browser-picker --from-clipboard --explain
```

It first says what kind of thing is in each clipboard, then prints what
`--explain` would for the link (`--from-clipboard=primary` explains the one
in the selected text). The link is printed whole, tokens and all, so mind
where you paste that. Anything that isn't a link is never printed, and the exit status
is then 1. Under Wayland a small window opens for a moment, as only the
window with the focus may read the clipboard.

#### A launcher and a hotkey

`browser-picker --install` adds an application called **Open Copied Link**
that does this. To keep it in GNOME's dock, find it in the overview
(press Super and type "copied"), right-click it and choose "Pin to Dash".
Right-clicking it also offers "Open Selected Text", which starts with
that text, and "Edit Rules", which opens `rules.toml` in your desktop's text
editor once you have [one](#configure).

A hotkey needs the program's full path, which this prints:

```sh
echo ~/.cargo/bin/browser-picker --from-clipboard
```

In GNOME, go to Settings, Keyboard, "View and Customize Shortcuts",
"Custom Shortcuts", and add one with that line as its command. Other
desktops have something similar. Choose keys that nothing else uses, such
as Super+Shift+O.

### Look

`appearance = "auto"` (the default) follows the desktop's dark-mode
setting, read once from `xdg-desktop-portal` as the picker opens;
`"light"` or `"dark"` fix it. High contrast always follows the desktop,
and makes every text colour at least 7:1 against its background. The
picker's size follows the desktop's text size (GNOME's Large Text or font
scaling factor), under Wayland as under X11; `FLTK_SCALING_FACTOR=1.25`
in the environment scales it further.

A style's `bg` colours that row in every appearance. Its `fg` is used
where it reads on that `bg`; otherwise the row gets black or white text,
whichever reads better, so one `fg` serves light, dark and high contrast.

### Language

The picker speaks:

| Language               | `language` |
| ---------------------- | ---------- |
| Chinese (simplified)   | `"zh_CN"`  |
| Chinese (traditional)  | `"zh_TW"`  |
| Dutch                  | `"nl"`     |
| English                | `"en"`     |
| French                 | `"fr"`     |
| German                 | `"de"`     |
| Indonesian             | `"id"`     |
| Japanese               | `"ja"`     |
| Portuguese (Brazilian) | `"pt"`     |
| Russian                | `"ru"`     |
| Spanish                | `"es"`     |
| Ukrainian              | `"uk"`     |
| Vietnamese             | `"vi"`     |

It follows your desktop, unless you set `language` in the config. To try one
without changing anything:

```sh
LANG=nl_NL.UTF-8 browser-picker --ask https://example.org/
```

The command line, mistakes in the config and the log stay in English. So
does the X11-only build where it would be Chinese, Japanese or Vietnamese, as
it draws with one font, which may not have the letters.

An AI wrote the translations, and no native speaker has checked them yet.
Corrections are very welcome, in an issue or a
pull request: each language is one file in [`src/lang/`](src/lang/). For
scripts we don't have yet, such as Arabic or Hindi, see
[which languages we take on](docs/MAINTAINING.md#which-languages-we-take-on).

### Keys

The picker says what its keys are. To change them, list the ones you want
by what they do:

```toml
[keys]
copy = "ctrl+y"              # instead of Ctrl+C
clean_up = ["ctrl+k", "f2"]  # either; the picker shows the first
switch_clipboard = []        # no key; its button still works
down = "j"                   # as well as the Down arrow
up = "k"
```

| Action             | What it does                                    | Key             |
| ------------------ | ----------------------------------------------- | --------------- |
| `copy`             | copies the link                                 | Ctrl+C          |
| `show_link`        | shows the whole link, or hides part of it again | Ctrl+L          |
| `clean_up`         | cleans up the link, or undoes that              | Ctrl+K          |
| `look_closer`      | lists the clean-ups                             | Ctrl+I          |
| `lift_cover`       | lifts or shuts the [safety cover](#deceptive-links) | F8          |
| `open_as_is`       | opens a malformed link untouched, or a deceptive one once the cover is lifted | Ctrl+Enter |
| `read_clipboard`   | reads the clipboard again                       | Ctrl+V          |
| `switch_clipboard` | goes to the other clipboard                     | Ctrl+P          |
| `open`, `cancel`   | as Enter and Escape do                          | extra keys only |
| `up`, `down`       | as the arrows do                                | extra keys only |

A key is a letter from a to z, `f1` to `f12`, `enter`, `insert`, `delete`,
`backspace`, `left` or `right`, with any of `ctrl+`, `alt+` and `shift+` in
front. Enter (without Ctrl or Alt), Escape, Tab, Space, the arrows, Page
Up/Down, Home, End and 1 to 9 always do what they do now and can't be given
to anything else.

A key you set is taken from whatever has it by default. Setting one key for
two actions, or a letter that a profile has as its `key`, is a mistake, and
so is `open_as_is` or `lift_cover` on a key that's neither with `ctrl+` or
`alt+` nor a function key: habit shouldn't open a link that needs a second look.

If your keyboard types another alphabet, keys go by their place on a US
keyboard: on a Russian one, Ctrl and the C key copy. Number keys that need
Shift, as on a French keyboard, work without it too.

### Download tools

A browser can make heavy weather of a large PDF. The picker can offer a
download manager beside your browsers, for the links you choose. You say how
to run it:

```toml
order = ["downloaders", "vivaldi/Work", "vivaldi/*"]
hide = ["downloaders"]

[tools.uget]
cmdline = ["uget-gtk", "--", "{urls}"]
label = "uGet"
icon = "uget-icon"

[tools.kget]
cmdline = ["kget", "--", "{urls}"]
label = "KGet"
icon = "kget"

[groups]
downloaders = ["uget", "kget"]

[[rules]]
url = ["*://*/*.pdf", "*://*/*.pdf[?#]*"]
unhide = "downloaders"
continue = true

[[rules]]
host = ".example-corp.com"
target = "vivaldi/Work"
```

- **`[tools.NAME]`** defines a program that isn't a browser. Order, styles and
  rules use it by that name. It stays out of the picker unless a rule unhides
  it, or `order` names it and `hide` doesn't. If it isn't installed it's
  skipped, so the same file can serve several machines.
- **`unhide`**, on a rule, shows the picker with these as well as what it usually
  offers.
- **`continue = true`** goes on to the rules below, for what else they say
  about the link. Without it the search ends there, as for any other rule. It
  turns a later rule's `target`, or the `fallback`, into a `suggest`: here a PDF
  from `example-corp.com` doesn't open in `vivaldi/Work` unasked, but shows the
  picker with that selected and the tools at the top. The first `suggest` or
  `target` met going down the rules is the one selected.
- **`[groups]`** names several targets at once, for `order`, `hide`, `ask`
  and `unhide`. With none of its tools installed, the PDF rule changes
  nothing, and that PDF opens in `vivaldi/Work` without asking.

A tool's settings:

| Setting           | What it is                                                     |
| ----------------- | -------------------------------------------------------------- |
| `cmdline`         | the program and its arguments, as a list; no shell is involved |
| `urls_on_stdin`   | `true` sends the links to its standard input, one on each line |
| `label`, `icon`   | what the picker shows for it                                   |
| `bg`, `fg`, `key` | its colours and its letter, as in a style                      |

It needs no style of its own. But `[style.NAME]` works for a tool too, and
what's set there wins.

In `cmdline`, `"{urls}"` becomes an argument for each link. For a tool that
takes only one at a time, write `{url}`, which can be part of an argument
(`"--get={url}"`). Put `"--"` before either if the tool understands it, so that
nothing after it can be taken for an option. With `urls_on_stdin` there's no
placeholder. Prefer that where a tool can do it, as other users can see a command
line. We know of no download manager with a window that can: uGet's
`--input-file` spoils a link that comes that way. `aria2c --input-file=-` can,
but it has no window.

If a tool can't be given a link as it is (one with a line break, on standard
input) or takes one at a time and there are two, the picker says so, and you
can choose something else.

What to know before you use one:

- Tools at the top take the first number keys for those links, so the browsers'
  numbers move down. Letters stay the same.
- A tool isn't signed in as your browser is: for a link that needs that, it may
  save the sign-in page instead.
- What it does with the link is its own affair. uGet, for one, keeps every
  link in its history, in full.
- KGet asks a question about Konqueror the first time it runs.

### Cleaning up a link

Links reach the browser exactly as they arrived, unless you say otherwise.
The picker says when there's something to clean up:

- **Ctrl+K** switches the link between as received and cleaned up. The
  picker shows the result before anything is opened. It mends bytes that
  aren't UTF-8, joins the link up at line breaks, removes control and
  invisible characters, and trims the ends.
- **Ctrl+I** says what's wrong and where, and lists the clean-ups one by
  one. Those Ctrl+K would make have a gold rim and say "Recommended".
  Two more are only ever made if you tick them: removing tracking tags
  (`utm_source`, `fbclid` and so on; the list is in
  [`src/browsers.rs`](src/browsers.rs)), which Ctrl+K does too if the link
  is too long to open otherwise, and replacing broken characters with
  U+FFFD, the "unknown character" mark, as v0.1.1 did.

A malformed link (one with bytes that aren't UTF-8, control or invisible
characters, or a line break with spaces beside it) gets a red warning, and
the usual keys and clicks don't open it: clean it up, or press
**Ctrl+Enter** to open it as it is in the selected browser. Every key here has a button too. This goes for links that match a
rule as well: instead of opening one, `browser-picker` asks, with the
rule's browser selected, unless the rule has
[`safety_bypass = "malformed"`](#when-a-rule-should-open-one-anyway).

Other spaces, tabs and line breaks never cause a warning or stop a rule:
browsers trim them at the ends, and skip tabs and line breaks inside a link.
But they keep the spaces beside a line break (as `%20`), so a link that was
wrapped and indented would open the wrong address.

Nothing is remembered for the next link.

### Deceptive links

Some links are written to look as if they go somewhere else. The picker
stops for two sorts, even when a rule matches, and says where the link
really goes:

- **A name before an `@`.** `https://example-corp.com@evil.example/` goes to
  `evil.example`; the part before the `@` is only a user name. Any user name
  or password in a web link counts.
- **Lookalikes in the host.** A Cyrillic "а" among Latin letters, a whole
  name in Cyrillic or Greek letters that look Latin, or a mark that only
  looks like a slash, dot or other punctuation. Names in one
  alphabet that don't look like Latin ones, and accented letters, are fine.

Such a link is under a safety cover, framed in black and yellow stripes.
While it's shut, no key or click opens the link: they only select a browser.
**F8** lifts the cover and opens nothing; then **Ctrl+Enter** opens the link
in the selected browser. Both have a button. F8 again, or Escape, shuts the
cover.

A host in punycode, the `xn--` form that names in other alphabets have
inside a link, is checked in the same way. The picker and `--explain` show
how it looks decoded as well, below the form it came in. Go by the `xn--`
form if in doubt: a fake can look perfect once it's decoded.

It can't spot every trick. `examp1e.com`, or a familiar name at the front of
somebody else's (`example-corp.com.evil.example`), gets no warning: read the
host before you sign in anywhere.

#### When a rule should open one anyway

If a site you use needs links like that, say so on its rule:

```toml
[[rules]]
host = "files.example-corp.com"
target = "vivaldi/Work"
safety_bypass = "user-name"
```

| Value          | What the rule then opens without asking   |
| -------------- | ----------------------------------------- |
| `"user-name"`  | links with a user name or password        |
| `"lookalikes"` | links with lookalikes in the host         |
| `"malformed"`  | [malformed links](#cleaning-up-a-link)    |

Give a list for more than one. It covers the address that the rule matched:
if that was inside a redirect link, the redirect's own address is still
checked. `--explain` says when a link would stop, and what would allow it.

With no display to ask on, a deceptive or malformed link that no rule allows
is refused, with an error on stderr.

### Wayland focus and workspaces

Under Wayland a window only takes the focus, or comes forward from another
workspace, with an activation token from something you just did. The
picker uses one if whatever opened the link passed it, and asks for a
fresh one for your key press or click to pass on to the browser. After you
pick, its window stays, saying "Opening in…", until the browser takes the
focus: GNOME refuses the token of a window that has gone. That's usually a
fraction of a second and never more than two; Escape closes it. What the
compositor does with it is its own policy: sway switches to the browser's
workspace with `focus_on_window_activation focus` (otherwise it marks the
window urgent), and some desktops show a "ready" notification instead.
Only native Wayland does this: not the `x11-only` build, and not under
`FLTK_BACKEND=x11`.

## Privacy and security

Links can carry secrets (sign-in links, password resets, one-time tokens
in the query string) and they arrive from anywhere, so `browser-picker`
treats them carefully:

- **No network, no telemetry.** It talks to the display server, reads
  three appearance settings over the session bus, and starts the browser.
  Nothing else.
- **Off the process list.** Any user on the machine can read a running
  program's command line, and that's where desktops put the link.
  `browser-picker` blanks its own before any of its code runs (about 2 ms
  after it's started; only the loading of its libraries comes first). And
  when it's going to ask, it lets whatever started it return at once
  instead of waiting while you choose. Outside GNOME and KDE, `xdg-open`
  waits for the handler with the link on its own command line, so this
  matters. Nor can it dump core or be attached to by your other programs,
  so a crash report won't hold your links.
- **Tokens stay off the screen.** The window shows a link without its
  query string, fragment or password (`https://example.org/sign-in?…`),
  so a screen share or screenshot doesn't catch a token; Ctrl+L shows it
  whole. Copying and opening always use the whole link.
- **Links stay off the terminal.** Nothing it writes to stderr includes
  a link, and `--explain` escapes control characters, so a crafted link can't
  rewrite your terminal.
- **Your links aren't edited.** The browser gets each one exactly as it
  arrived, unless you [clean it up](#cleaning-up-a-link) in the picker or
  set `unwrap = "open"` in your rules.
- **Very long links are stopped.** The browser is given at most 24 KiB
  (24,576 bytes) of links at a time. Much beyond that, a Chromium-based
  browser that's already running can be killed by its own hand-over. The
  picker says so, and offers to clean the link up if that makes it short
  enough, or else to copy it.
- **A link is only ever a link.** Each is parsed the way browsers parse
  them; anything but http, https and file links is refused, and none can
  start with `-`, so a link can't turn into a browser option. The desktop
  entry passes links after `--` for the same reason.
- **The session bus isn't trusted.** The D-Bus client is a few hundred
  lines of its own, with no library. It accepts answers only from the
  portal's current owner, bounds every read in size and time, and can't
  be stalled: the worst a broken or hostile bus can do is leave the picker
  in light mode.
- **Ready for a sandbox.** Everything the picker needs (the log file, the
  bus socket, the browsers) is found and opened
  before the window is drawn. After that it uses only what it holds and
  starts programs it already found. That is the point where OpenBSD's
  `pledge` and `unveil`, or Landlock and seccomp on Linux, could take
  everything else away. None is applied today; the tests check with
  `strace` that nothing new is opened after that point.

### The debug log

`log = true` records every decision in
`~/.local/state/browser-picker/log`: the target, the rule, and each link
**in full, tokens and all**. It's for debugging rules, and shouldn't be
left on. It's off by default, and while it's on every run says so on
stderr (which ends up in the journal or `~/.xsession-errors`). The file
and its directory are readable only by you, it's never written through a
symlink, and at 1 MB it moves to `log.1`: delete both when you're done.
`browser-picker --explain URL` answers most "why did it go there?"
questions without a log.

### What it can't hide

- The browser gets the link on its command line, as it would from any
  launcher. A browser that's already running passes it to its open
  window and exits within a moment; one started fresh keeps it on its
  command line until you quit it.
- Whatever launched `browser-picker` (`xdg-open`, `gio`, a chat program)
  has the link on a command line for a moment too, as does
  `browser-picker` itself until it blanks it.
- Your own programs can always read these command lines; other users can
  too, unless `/proc` is mounted with `hidepid=invisible`. That option
  works on a multi-user server, but on a desktop it starves polkit and
  logind, which need a `gid=` exemption, and GNOME is reported not to
  work with it. Apps in a Flatpak sandbox see only their own
  processes either way.
- A link you copy with Ctrl+C can be read by whatever can read your
  clipboard, clipboard histories included.
- With `--from-clipboard`, a password that reads like a web address
  (`word.example/word`) is taken for one and shown, unless your password
  manager marked it.

## Troubleshooting

- **Why did it open there?** `browser-picker --explain URL` shows the rule
  that matched, the unwrapped link, and the target. Where it would ask, it
  shows what the picker would offer, and which of them Enter would open.
- **A profile is missing.** `browser-picker --list` shows what was found,
  and which browsers were skipped as not installed.
- **No display** (from a terminal over SSH, say): the picker can't open, so
  the suggested or first target is used and the reason is printed.
- **Start-up timings:** `BROWSER_PICKER_TRACE=1 browser-picker --ask URL`
  prints how long each step took.
- **Cursor theme under Wayland:** set both `XCURSOR_THEME` and
  `XCURSOR_SIZE`; otherwise it's the default theme at size 24.

### Environment variables

For testing, or for a desktop that answers wrongly or slowly:

| Variable                                            | Effect                                                                        |
| --------------------------------------------------- | ----------------------------------------------------------------------------- |
| `BROWSER_PICKER_APPEARANCE=light`, `dark` or `auto` | overrides the desktop and `appearance` in rules.toml                          |
| `BROWSER_PICKER_HIGH_CONTRAST=1` or `0`             | forces high contrast on or off                                                |
| `BROWSER_PICKER_TEXT_SCALE=1.25`                    | the text scale to use under Wayland in place of the desktop's; `1` for none   |
| `BROWSER_PICKER_PORTAL=off`                         | doesn't ask the desktop portal at all (no D-Bus); the three above still apply |
| `FLTK_BACKEND=x11`                                  | X11 (XWayland) even in a Wayland session                                      |
| `FLTK_SCALING_FACTOR=1.25`                          | scales the picker further, on any backend                                     |
| `BROWSER_PICKER_TRACE=1`                            | prints how long each start-up step took, and what the desktop said            |
| `BROWSER_PICKER_FOREGROUND=1`                       | stays in the foreground until the browser has started, instead of detaching   |
| `BROWSER_PICKER_EDITOR`                             | the editor for `--edit`, before `$VISUAL` and `$EDITOR`                       |

A value it doesn't understand is reported on stderr and ignored.

## Developed with AI coding agents

browser-picker is developed with heavy use of AI coding agents: much of
its code, tests and documentation is written by them. If you object to
that, this project isn't for you, and you'll be better served by another
one that suits your requirements.

## Development

Building, testing and the source layout are in
[docs/developing.md](docs/developing.md). Before contributing, read
[CONTRIBUTING.md](CONTRIBUTING.md); some of its steps are laborious, and
are written expecting an AI agent to follow them. The design constraints
and the reasons for them are in [docs/MAINTAINING.md](docs/MAINTAINING.md).

## Licence

Licensed under either of the [Apache License, Version 2.0](LICENSE-APACHE)
or the [MIT licence](LICENSE-MIT), at your option. Unless you say
otherwise, any contribution you submit for inclusion in this work, as
defined in the Apache-2.0 licence, is dual-licensed as above, without any
additional terms or conditions.
