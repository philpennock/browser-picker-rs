# Maintaining browser-picker

What a maintainer, human or agent, needs to know before changing the
program: the constraints it is built around, why they exist, and how the
tests hold them in place. For using the program see the
[README](../README.md); for contribution basics see
[CONTRIBUTING.md](../CONTRIBUTING.md); for releases see
[release.md](release.md).

## Design constraints

### Fast to the first frame

The picker stands between a click and a browser, so every millisecond of
start-up is felt. Choices made for speed:

- The `x11-only` build draws text with Xft instead of Pango/Cairo: about
  5 ms faster, 23 fewer shared libraries to load. The default build needs
  Pango/Cairo for FLTK's Wayland backend, and pays that cost on X11 too.
- The desktop's appearance (dark mode, high contrast, from the
  `org.freedesktop.portal.Settings` portal) is read on a separate thread
  while the display is being set up. That overlap is where most of the
  saving comes from; serialising them costs several milliseconds.
- No D-Bus library: `src/dbus.rs` speaks just enough of the protocol.
- Release builds use LTO, one codegen unit and `panic = "abort"`.

Any change on the start-up path should come with before/after numbers,
taken on release builds in alternating rounds (single runs are noisy at
the ±1 ms level). `tools/bench.sh` times whole runs from outside (with
`--ask`, so not the cost of detaching);
`BROWSER_PICKER_TRACE=1` prints the program's own breakdown, and
`BROWSER_PICKER_TRACE=exit` closes the picker as soon as it has drawn.
Agents have a step-by-step procedure in
`.claude/skills/benchmark-startup/`.

### Everything acquired before "ready"

Start-up finds and opens everything the program will need (the log file,
the session-bus socket, the browsers on `$PATH`)
before the window is drawn, and then marks `ready` (`trace::mark("ready")`
in `src/picker.rs`; `src/main.rs` marks it too on the path that opens a
browser without asking). After that point the program uses only
descriptors it holds and starts programs it has already found.

That is the point where OpenBSD-style `pledge`/`unveil`, or Landlock and
seccomp on Linux, could remove everything else. None is applied yet, but
the ordering is kept so that adding one is a small change. The window
tests run the picker under `strace` and fail if any file, socket or
program lookup happens after `ready` (`acquired_after_ready` in
`tests/common/mod.rs`).

When working on security-sensitive code, the order that has worked is:
get the ordering right first, then pin it with a test, then harden.

### A small attack surface

- No network access and no telemetry.
- No new shared libraries without a strong reason; compare `ldd` output
  before and after any dependency or feature change.
- The Wayland build must not link libdbus. FLTK's own D-Bus use is
  switched off in `cmake/fltk-options.cmake`, which `.cargo/config.toml`
  hands to the FLTK build. That config is read from the current
  directory, so `cargo install` from crates.io needs `CFLTK_TOOLCHAIN` set
  by the user (the README says how).
- The session bus is treated as hostile: answers are accepted only from
  the portal's current owner, and every read is bounded in size and time.
  The unit tests include a fake bus peer that lies, trickles and stalls.
- Links are parsed the way browsers parse them; only http, https and
  file are accepted, and none may start with `-`. The desktop entry
  passes links after `--`.

### Links are secrets

Links carry sign-in tokens, password-reset codes and the like. So:

- Nothing written to stderr contains a link. `--explain` escapes control
  characters.
- `src/argv.rs` runs as a glibc `.preinit_array` function, before any
  library's initialisers and before `main`:
  it copies argv, zeroes arguments 1 onwards so `/proc/<pid>/cmdline`
  shows only the program name, and sets `PR_SET_DUMPABLE` to 0 so the
  process can't be ptraced by the user's other programs or dump core
  (with `panic = "abort"`, a panic would otherwise hand links to
  systemd-coredump or apport). It is dumpable again only while the
  desktop portal answers (`dbus::Dumpable`, a few milliseconds):
  xdg-desktop-portal identifies callers through `/proc/<pid>/root`,
  and refuses every call from a process it can't read, so dark mode,
  high contrast and text size went unread for anyone not running as
  root. The cost, accepted by the maintainer: during that window a
  same-user process allowed to ptrace could read the picker's memory,
  link included (argv is already blanked). Tests run as root can't see
  the portal's refusal; check as another user. `cli.rs` parses `argv::args()`, not
  `std::env::args()`.
- The picker window shows links without their query string, fragment or
  password (`hide_secrets` in `src/picker/text.rs`), so a screen share or
  screenshot doesn't catch a token. Ctrl+L toggles the whole link. Copying and
  launching use the whole link.
- In normal mode with a display, it forks once it has decided what to do
  and the parent exits at once
  (`launch::detach`). Whatever started it (`xdg-open`, which in its
  generic mode waits for the handler with the link on its own command
  line) returns straight away. The child moves stdin and stdout to
  `/dev/null`, and stderr too if it is a pipe.
  `BROWSER_PICKER_FOREGROUND=1` turns this off.
- The debug log (`log = true`) is the one place links are written, in
  full. It is off by default; every run that logs warns on stderr; the
  file is mode 0600, never written through a symlink, and rotated at
  1 MB to `log.1` (mode tightened before rotating).

Known limits, already documented for users in the README:

- The browser gets the link on its command line. A running browser's
  forwarding process exits quickly; a cold-started one keeps it for its
  lifetime.
- The scrub happens about 1.65 ms after `execve` (1.85 ms as an
  `.init_array` constructor), nearly all of it the dynamic loader mapping
  libraries; only static linking would shorten that.
- A process of ours keeps the link in its (unreadable) memory while it
  watches the browser start, for up to ten seconds.
- Detaching costs 0.5–1.2 ms of time to window (the fork and its
  copy-on-write faults); the launcher gets control back about 4.5 ms
  after start.
- Links the picker rejects (not web links) are still shown in full in its
  warning lines. The zeroed bytes still reveal argument lengths, which can't be
  hidden without `CAP_SYS_RESOURCE` (`PR_SET_MM`).
- Other users can't see processes at all if `/proc` is mounted with
  `hidepid=invisible`. That works on a multi-user server, but on a
  desktop it starves polkit and logind (they need a `gid=` exemption),
  and GNOME is reported not to work with it, so the README doesn't
  recommend it there.
- X11 sets no `WM_COMMAND`, and the window title is fixed text.

Ideas not yet taken up:

- `DBusActivatable=true` with `org.freedesktop.Application.Open` would
  keep the link off argv for GIO-based launchers. Not recommended: it
  removes only our own ~1.65 ms, since the launcher still has the link on
  its command line; it needs a resident D-Bus service; bus monitors can
  see it; and activation adds latency.
- Handing links to a running browser over its own channel (Chromium's
  singleton socket, Firefox's D-Bus remote) would skip the browser's
  forwarding process. Both are private protocols, and a browser that
  isn't running still needs argv.

To read `xdg-open`'s source without installing it:
`apt-get download xdg-utils && dpkg-deb -x xdg-utils_*.deb DIR`.

### Links pass through untouched

The browser gets each link byte for byte as we did. A mixed-case host, an
explicit `:443` or an odd path may be exactly what someone is showing, and
tidying it would break that. `matching::Received` keeps the link as given
beside the text we parse; `main::open_url` picks what's opened, and Ctrl+C
copies the same. `tests/cli.rs` and `tests/gui.rs` pin it.

Changing a link takes the user's say-so. `unwrap = "open"` opens the
address inside a known wrapper, in its parsed form. The picker's clean-ups
are the other way (next section). An argument that is a file's path, not a link, becomes a
`file://` link.

### Cleaning up takes a key press

`src/cleanup.rs` finds what's wrong with a link and mends it;
`src/picker/state.rs` offers that. The choices behind it:

- **Nothing is remembered.** A clean-up is for the links on screen. A
  setting would be a standing exception to the rule above.
- **A malformed link needs Ctrl+Enter** to open untouched, a different key
  from the usual ones, so that habit can't do it. A rule doesn't open one
  either: `main::run` asks instead, with the rule's browser suggested,
  unless the rule has `safety_bypass = "malformed"`.
- **Whitespace isn't malformed**, except spaces beside a line break inside
  the link: the maintainer's decision, as it's common in copied links.
  Tested 2026-12 by command line with Vivaldi 8.3, Chromium, Brave 1.101,
  Opera 142 and Firefox 162: all trim the ends and drop tabs and line
  breaks inside, but turn the spaces beside a line break into `%20`, which
  is the wrong address. (Chromium's address bar drops those as well, but
  that's for pasted text only.)
- **Bad bytes become `%XX`**, which keeps their value: a server that uses
  Latin-1 paths gets what it expects. Chromium replaces such bytes with
  U+FFFD itself (checked 2026-12), so untouched they never arrive.
  Replacing them here, as v0.1.1 did, is offered but not recommended.
- **Tracking tags are never part of the one-key clean-up.** They aren't
  damage, and some sites may use them. `browsers::TRACKING` is short and
  keeps to names with no other use, so that it needs little upkeep.
- **A clean-up can't change where a link leads.** A unit test tries every
  combination, with awkward bytes at every position, and compares the
  scheme, host and port.
- **The zero-width joiners aren't "invisible characters"**: Persian,
  several Indic scripts and emoji need them.
- What the picker says about a problem names bytes, characters and tag
  names, and never quotes the link, whose query may be hidden.

### Deceptive links are under a cover

`src/deception.rs` finds links that look as if they go somewhere else;
`src/picker/state.rs` puts them under a safety cover. The choices behind it
(the maintainer agreed them in December 2026):

- **Only what can be seen in the link itself**, with no list of known sites
  to keep up: any user name or password, and lookalikes in the host. So
  `examp1e.com` and `example-corp.com.evil.example` aren't found. If that is
  ever wanted, the hosts in the user's own rules would be a list that keeps
  itself up.
- **Accents and whole names in another alphabet are fine**: most are honest.
  A name counts if it mixes alphabets that aren't written together, or
  if every letter in it is Cyrillic or Greek and looks Latin and the domain's
  ending doesn't suit that alphabet. That's close to what Chromium does.
- **A punycode host is shown decoded too, never instead**: a fake looks
  perfect decoded. So the text says only what the name looks like, and one that
  fails the lookalike check is decoded only beside the warning. If a rule
  bypasses that check, the picker leaves the name in its `xn--` form.
  Not every fake fails it: Latin has lookalikes of its own, such as "ɡ"
  (U+0261) for "g".
- **Two different keys, and neither is an everyday one.** The first only
  lifts the cover. Everything a hand does from habit, Ctrl+Enter
  included, does nothing until then, and says why. A second click of a double
  click doesn't count either.
- **No holding down and no time limits**, which some assistive input can't
  do. Selecting works with the cover shut or lifted, and never shuts it, so
  the order doesn't matter. A clean-up does shut it: the link is another one.
- **The pointer doesn't select by moving** while there's a cover, or it
  would change the browser on its way to the button.
- **Stripes are a picture of the state, not the only sign of it**: the text
  says it too. They don't move, and nothing is written on them.
- **`safety_bypass` is on a rule, never for all links**, and named so
  that a reader of the config sees that a check is off. It speaks for the
  address the rule matched, so not for a wrapper around it.
- **Without a display, such links are refused**, malformed ones too, unless a
  rule bypasses the check. Opening the suggested browser, as for other links,
  would open just what we stop for.

### Keys can be changed, within limits

`[keys]` in the config, read by `src/keys.rs`. The choices behind it (the
maintainer agreed them in December 2026):

- **By action, not by key** (`copy = "ctrl+y"`), so moving one is one line.
- **Enter, Escape, Tab, Space, the arrows and the digits are fixed**: no
  config can lock its user out, and it keeps the picker usable by someone
  who hasn't read it. Settings for `open`, `cancel`, `up` and `down` only add.
- **A key that's set beats a default.** So a later version can add a default
  key without breaking a config that uses it already.
- **`open_as_is` and `lift_cover` need Ctrl or Alt, or a function key**, as
  a malformed or deceptive link mustn't open by habit (see the sections
  before this).
- **What the picker says is made from the keys** (`Says` in
  `src/picker/state.rs`). Anything that names a key has to read well without
  one. Names in the config stay English; `Chord::name` makes the ones shown,
  apart from them, in the user's language.
- **Left out**: sequences such as `g g`, ready-made sets, and the Super key,
  which desktops keep. Any could be added without breaking a config.

A key that types no ASCII goes by its place on a US keyboard, when what it
types means nothing to the picker. FLTK only says what a key types. X11's own
event has its place; under Wayland `src/activation.rs` hears each press
as well and keeps them in order, as FLTK keeps no event we could look at.

Only keys that move the selection repeat. X11 repeats a held key as a
release and a press with the same time, and FLTK doesn't always hide the
release, so `HeldKeys` in `src/picker/keyboard.rs` compares the times.
Otherwise a C held longer than its Ctrl opens the browser with that letter.

### What people see is translated, what they paste isn't

`src/lang.rs` picks the language and `src/lang/` has one file for each. The
choices behind it (the maintainer agreed them in December 2026):

- **The window, its dialogs and the desktop entries are translated.** The
  command line, mistakes in the config, stderr and the log aren't: scripts,
  searches and bug reports depend on them. A mistake in the config shows in
  English in the window too, as it quotes the config.
- **Compiled in**, as `cargo install` can't install message files, and reading
  one would take time at start-up. It's a struct of messages for each
  language, so the compiler refuses one that's missing.
- **Whole messages, not pieces.** Whatever depends on a number or a key is a
  function, so each language has its own word order and plurals. The one
  list that's put together, of a link's problems, is of phrases that can
  also stand alone, so that they needn't be inflected.
- **The locale comes from the environment** as GNU gettext reads it
  (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`), without `setlocale`.
  Its encoding is ignored: the window is always drawn in UTF-8, and a link's
  bytes aren't converted. `LANG=zh_CN.GB18030` was checked on X11 (December
  2026): Chinese text, and a link with GBK bytes in it was opened and copied
  unchanged.
- **Chinese has a file for each way of writing it**: simplified (`zh_CN`, also
  used for Singapore) and traditional (`zh_TW`, also used for Hong Kong and
  Macau). Computing words differ as well, so neither is made from the other.
- **Pango is told the language** (`tell_pango`). Both kinds of Chinese and
  Japanese share characters that each draws its own way. FLTK calls
  `setlocale` under X11 but not under Wayland, where all three came out
  alike. `PANGO_LANGUAGE` is for when the config's language isn't the
  desktop's; the browser doesn't get it. The shapes can still be wrong when the
  config and the desktop have different ones of the three, or the locale isn't
  installed. To check, give a profile the label 直骨角返, with Noto Sans CJK.
- **Russian and Ukrainian go together**: a release has both or neither. A test
  says so.
- **Portuguese is one text for everyone** (`pt`), Brazilian where the two
  differ. For readers in Portugal that beats English; a `pt_PT` file would
  be welcome.
- **Style is described at the top of each file**: how formal it is, and which
  spelling, letters or punctuation it uses.
- **Chinese and Japanese have no spaces to wrap at**, so a line may break
  between any two of their letters, but not before closing punctuation.
- **The X11-only build has only languages that common fonts can show**
  (those with no `letters`), and is in English instead of the others.
- **A language lists the letters that need other fonts** (`letters`). Pango
  opens fonts as it looks for a letter, so the picker measures them all
  after the first frame and before `ready`. It shows only where no font has
  them, as on CI, where Pango tries every font there is. That's why
  `nothing_is_acquired_after_start_up` runs in several languages.

A new message goes into every language at once. Translations by an agent are
unchecked until someone who speaks the language has read them; the README
says so and asks for corrections.

#### Which languages we take on

For now, only those written left to right in a script that needs no complex
shaping: each letter is drawn by itself, one after another. So no Arabic,
Hebrew or Urdu (right to left, so the window would have to be mirrored too),
and no Hindi, Bengali, Marathi or Thai (letters that join, stack or change
places).

That's about what we can stand behind, not about which languages matter. The
human maintainer's first language is English. For the scripts we have,
someone who can't read one can still see that the letters are all there, in
order and not cut off. With complex shaping or right-to-left text, a window
can look fine to us and be wrong or unreadable to those it's meant for, and
we don't want to ship what we can't judge.

We'd gladly change this with someone who reads such a language, uses it on a
Linux desktop, and will work with us on doing it properly:

- **Drawing**: shaping, wrapping and cutting text short, on X11 and Wayland.
  The widths in `src/picker/text.rs` are added up letter by letter, which is
  wrong for letters that join.
- **Direction**: a mirrored layout, and text that mixes directions, as links
  are always left to right. A link mustn't look like another one.
- **Encodings**: whether UTF-8 is enough where the language is used, or
  whether locales, clipboards and the programs links come from still use
  others.
- **Staying right**: tests that fail when it breaks, run by people who can't
  read it, and someone to ask when the text changes.

Open an issue first, before writing much code. A language that needs none of
this is just a file in `src/lang/`.

### Ctrl+C leaves a process behind

On X11 and Wayland the program that copied something hands it over at each
paste, so somebody has to stay. The picker does it itself (`src/holder.rs`)
instead of starting `wl-copy`, `xclip` or `xsel`: no optional dependency,
and the same behaviour for everyone. The maintainer's conditions:

- **It lingers only after Ctrl+C**, never because a browser was opened.
- **It ends** when something else is copied, when the display goes away, and
  after five minutes whatever happens. That limit is the kernel's
  `alarm`, not a timeout in the event loop, so a message we don't
  understand, or a paste that hangs, can't leave processes piling up.
- **No lock or pid file.** The clipboard has one owner per display, so it is
  the lock. A lock of our own would get several displays, or one display
  used from several hosts, wrong.
- **`ps` says why it's there**, and never shows the link.

It holds only the connection to the display, and nothing the caller passed
down: a script reading the picker's output would wait for the end of it.
Being a fresh fork that touches little, it takes about 3 MB.

We don't use FLTK's own copying. It takes only valid UTF-8, where links
are copied byte for byte, and doesn't say whether we still own the
clipboard. Under Wayland the claim has to happen while the window still has the
focus, for a key press or focus event the compositor remembers, so the
process that stays can't be a fresh program that claims it later. When the
five minutes are up GNOME keeps the text (Mutter takes a copy); on sway and
plain X11 the clipboard is then empty.

### The clipboard holds anything

`--from-clipboard` (`src/clipboard.rs`) reads text nobody meant for us, so:

- **It never opens a link by itself**, even one a rule matches: the
  maintainer's decision, as the clipboard often holds the wrong thing.
- **Nothing but a link is shown.** Other text may be a password, so the
  picker only says what kind of thing it is, and a selection offered with
  `x-kde-passwordManagerHint` isn't even read. (GNOME passes that type on:
  checked in GNOME Shell 46, 2026-12.) For the same reason
  `is_bare_address` is strict about what counts as a link without its
  `https://`.
- **It never goes from one clipboard to the other by itself**: that could
  open a link nobody was thinking of.
- **`https://` goes in front from the start**, the one clean-up that isn't
  asked for: without it there's no link. It's only for clipboard text; an
  argument without a scheme is refused, or is a file.
- **We read it ourselves**, not through FLTK, which can't read PRIMARY
  under Wayland, sets no limit on size or time, and changes line ends. The
  limits are 128 KiB (more than can be opened, see below, so that a
  long link can be cleaned up) and two seconds.
- **Under Wayland the window must come first.** A client is only told what's
  on offer once it has the focus; GNOME turned down the protocols that
  don't need it. The reader's device has to exist before the window has
  the focus, or Mutter doesn't tell it.
- **`--explain` needs a window too, under Wayland** (`src/picker/reading.rs`):
  a small one, gone as soon as both clipboards are read. It waits for the
  focus for as long as it's open, and asks for a click if that's slow. Run
  from a terminal in GNOME Shell 46 it got the focus unasked, and was done
  within 100 ms (checked 2026-12). On X11 there's no window. Through XWayland,
  sway tells a program without the focus that the clipboards are empty; GNOME
  doesn't. It prints a link whole, as `--explain` always does: what the rules
  matched can be in the query.
- **The launcher is a second desktop entry**, as docks won't pin a hidden
  one. Its window is named after it (`launch::CLIPBOARD_APP_ID`), so a dock
  shows them as one thing, and clicking again brings the window forward.
  `--install` never pins it or sets a hotkey: those are the user's.
- **Both entries give the icon by path**: by name, a desktop may not find a
  new icon until its icon cache is rebuilt.
- **"Edit Rules" is `xdg-open`, not `--edit`**: an entry's action can't ask
  for a terminal, which `--edit`'s editor often needs.
- The text comes through a pipe (Wayland) or a connection opened beforehand
  (X11), so nothing is opened after `ready`. Icons for every target are
  loaded first, as the link may call for any. One gap: a link in a
  script whose font isn't loaded yet makes Pango open the font.

### Links have a length limit

The browser is given at most 24 KiB of links at a time (`launch::LONGEST`),
however they arrived and whichever browser it is. The maintainer wants a
limit of our own, well clear of anyone else's, as bugs live near those.

The nearest one is Chromium's. A new process hands its command line to the
one already running through a 32 KiB buffer (`kMaxMessageLength` in its
`process_singleton_posix.cc`), which also holds the working directory (up to
4 KiB), the program's path and its options. When it doesn't fit, the new
process takes the running one for hung and kills it, windows and all.
Checked with Chrome for Testing 159, 2026-12: from a short directory, a link
of 32,560 bytes was cut short and one of 32,700 killed the browser; from a
directory of 3,896 bytes, 27,000 arrived whole and 32,000 killed it.

So 32 KiB itself, the most Chromium's address bar shows, is too much. 24 KiB
leaves 8 KiB for the rest, and is three times the 8,000 bytes that RFC 9110
(section 4.1) wants supported. Linux's own limit, 131,071 bytes for one
argument, is far off.

Links that are too long always open the picker, whatever the rules say: a link
that vanishes looks like a bug. It shows no browsers, so there's no way past
the limit, but it offers a way on:

- If a clean-up brings the links under the limit, that. `Ctrl+K` then does what
  it always recommends and, only if that isn't enough, also drops the tracking
  tags. (Replacing bad bytes would lose something, so it's left to the list of
  clean-ups.) The browsers appear once the links fit.
- Otherwise, a copy, exactly as received.

A clean-up can also make a link longer, so what counts is always what would be
opened. `launch` checks once more, for when the picker couldn't open.

To do: limits for each browser, as others may take more.

### A link can't borrow another site's rule

A rule can open a link without asking, so a page must not be able to
choose which rule its links match. Links are compared by their parsed
parts, never as one string:

- `url` patterns are split into scheme, host, port and path when the
  config loads (`src/urlpattern.rs`), and each is matched alone. The query
  and fragment count as path: whoever writes one writes the others, and
  `?` was already a wildcard.
- The host comes from a real parse, after dropping `user:password@`. A
  pattern with a user name is an error, since it could never match.
- A pattern without a port means the default port. Another port on the
  same host can be another service, so it has to be asked for (`:8443`,
  `:*`).
- A pattern that can't be split is a config error, so the picker says so
  and asks, instead of guessing.
- A `host` pattern that no host can match (one with a scheme, path or
  port) is a config error too: left alone, its links would go to `fallback`.

`regex` still sees the whole link; that is what it's for. The example
config says how to anchor one.

### The window outlasts the pick

After a pick on Wayland the browser is started at once, but the picker's
window stays until it loses the focus (`Handover` in `src/picker.rs`).
Mutter checks an activation token when the browser presents it, not when
it's made, and wants the window it was made for to be there still, with
the focus (`token_can_activate` in its `meta-wayland-activation.c`; read in
versions 46 and 51). A picker that closes at once leaves the browser on its
own workspace. sway checks when the token is made, so the sway tests can
only check that the window stays.

- In headless GNOME Shell 46 with a running Chromium, the window stayed
  65-80 ms after the browser was started (2026-12).
- A compositor may not give the browser the focus at all. So the window
  also closes half a second after the program we started ends, and after
  two seconds whatever happens.
- X11 has no such check, so there the window closes at once.

### A browser that doesn't start

A link mustn't vanish here either, so after starting a browser we watch it
for ten seconds (`launch::failed_start`). If it ends badly by then, or
couldn't be started at all, the picker opens with a warning and the same
links, whether a rule or the user chose that browser.

- **Ending quickly isn't failing.** A browser that's already running gets the
  link from the new process, which then ends with status 0 (checked 2026-12
  with Chromium and Firefox 162). Any other status, or a signal, is a
  failure. It may be a false alarm, so the warning says "may not have
  opened".
- **A browser that says it's fine but isn't** can't be told apart.
- **Only its parent can learn how a process ended**, so we have to stay.
  That's why normal mode detaches for links that rules open too. `--ask` and
  `--from-clipboard` don't detach, so whatever started those waits as well.
- **Without a display nothing is watched**: there'd be no window to say it in.
- **The browser that failed is the one selected**, so that Enter from habit
  can't open the link in a profile it wasn't meant for. For the same reason
  the picker always offers the browser that a link's rule names, even one in
  `hide` (`Asked::offered`).
- **After a pick, the second window needs nothing new**: `picker::Kept` has
  what the first one loaded. After a rule there was no first window, so the
  picker connects to the display then, after `ready`. That is the one
  exception to the rule at the top. Connecting on every click, in case the
  browser fails, would cost far more than it's worth. A sandbox would have to
  allow for it, for instance by starting the picker as a fresh program.

### Tools are targets too

A browser needs code, in `src/browsers.rs`, because its profiles have to be
found. Any other program only needs the link, so it's defined in the config
(`src/tools.rs`) and we have no list of them. We don't download anything
ourselves, and make no network requests. Once a tool has the link it's the tool's
to look after, so one that passes it to its running copy over D-Bus is fine.
We never do that ourselves.

- **A tool never turns up uninvited**: it's hidden unless `order` names it.
  A style doesn't count, and nor does a pattern such as `*`.
- **What isn't installed is skipped, and only that.** A config may serve several
  machines, so a tool that's defined but absent is no mistake in a list or a
  style. A misspelt name is, and so is an absent tool as a rule's one `target`.
- **A tool's section has its colours and letter**, as a second section only for
  those would be ceremony. A style still overrides them. Reading the config
  turns them into a style, so nothing else knows where they came from, except
  messages about a letter. `browser_icon` isn't there, as a tool has no
  browser, and `icon` isn't a style's: that one is shown as well as the tool's.
- **`{url}` and `{urls}` differ** as `%u` and `%U` do in desktop entries. A tool
  that takes one link might ignore a second without a word, so we don't try: the
  picker says it can't have both (`Target::unfit`).
- **On standard input, a link must be one line.** One with a control character
  or a space at an end is refused in the same way: a line break would make two
  links of it, aria2 takes a tab as the start of another address, and a line
  that starts with a space as options. The links are written to a pipe before
  the tool starts, so a tool that never reads can't hold us up.
- **No shell runs a `cmdline`**, and a link that has `{url}` in it isn't
  expanded again.
- **`unhide` asks, even when a later rule has a `target`.** Otherwise a rule
  for PDFs would do nothing on every site that has a rule of its own. That
  target is still the one selected, so Enter does what its rule says.
- **`continue` only goes with `unhide`.** `target` and `ask` already settle
  what happens. Without `continue`, the first match still wins.
- **An `ask` with nothing installed offers everything**: an empty picker would
  lose the link.
- **Before adding a tool to the example**, try it both fresh and already
  running. The link must arrive byte for byte, and the tool must end with status
  0 once it has handed over, or the picker takes that for a failure. uGet 2.2.3
  and KGet 23.08 were tried on X11 only (2026-12). uGet's `--input-file=/dev/stdin`
  loses the first three bytes of a link, and all of it when uGet is running.

### Accessibility

Accessibility is important to this project. What the picker already
does:

- Everything works from the keyboard: number keys, a letter per target,
  arrows and Enter, Page Up/Down and Home/End, Escape, Ctrl+C, Ctrl+L,
  Ctrl+V, and Ctrl+P, Ctrl+K, Ctrl+I, F8 and Ctrl+Enter, each of which
  also has a button that names its key.
  A list taller than the screen's work area scrolls, by keyboard or
  wheel, and keeps the selected row in view.
- Text the picker draws keeps to glyphs that common desktop fonts all
  have (a unit test checks): the X11 build draws with one font and no
  fallback, so an arrow or a warning sign showed as a box.
- Every text colour keeps at least 4.5:1 contrast with its background
  (WCAG AA), including colours set in the config; under the desktop's
  high-contrast setting that rises to 7:1 (AAA), with rows outlined.
- Nothing rests on colour alone. A warning is bold, framed and starts with
  "Warning:"; a recommended clean-up says so beside its gold rim. Both
  colours were also checked as people with red or green colour blindness
  see them (simulated): the warning keeps 4.5:1, the rim 3:1.
- It follows the desktop's dark-mode and high-contrast settings.

The biggest gap: screen readers can't read the picker, as FLTK doesn't tell
them what's in its windows. So someone who relies on one can't hear why a
link stopped. `safety_bypass` on a rule avoids that for sites they trust.

A trial in December 2026 closed that gap, and the maintainer chose to leave it
out for now. It's commit 70e42c3, on the branch `claude/project-thread-6n3otf`:

- **How**: [AccessKit](https://accesskit.dev/) (`accesskit_unix` 0.24.2)
  described the window beside FLTK, which went on drawing it. It started only
  if the desktop said that accessibility was in use, which a thread asked while
  the display was being set up.
- **What worked**: Orca 46 read and worked the picker, safety cover and
  clean-ups included, on X11 and on GNOME 46 under native Wayland, as an
  ordinary user. That's from Orca's log of what it said. KDE wasn't tried, nor
  did anyone who relies on a screen reader try it.
- **What it cost**: 78 more crates in `Cargo.lock` (79 to 157) and a binary of
  7.7 MB, not 5.0. No new shared libraries, and nothing opened after `ready`.
  With no screen reader running, the median start-up differed by between
  nothing and 1.2 ms, which is close to the noise.
- **What crossed D-Bus**, which is how Linux screen readers get everything: a
  link's host, the names of browsers and profiles, rules' notes, and the
  picker's own words. Never a link's path, query, fragment or password, and
  its user name only if that looked like a site's. While accessibility is on,
  other programs of the same user can read all that, and press the picker's
  buttons too, the safety cover's among them.

We'd still like an economical way to do better: one that doesn't add
start-up time or shared libraries, and brings in less than that did. If you find
a sane option, for example in a newer FLTK or a desktop setting that can be
read at no start-up cost, raise it in an issue or PR with what it would
cost.

## Hygiene

The repository is public, and so is its history. Examples, fixtures,
tests, docs and commit messages use invented names only:

- profiles: **Work**, **Personal**, **Social**, **Guest** (tests also use
  letters such as **Alpha**);
- organisations: **ExampleCorp**, **example-oss**, **ConsultCo**, **myname**;
- domains: **example-corp.com**, **example-corp.io**, and the reserved
  `example.com`, `example.org`, `example.net`.

Never add real people, organisations, email addresses, hostnames, or any
hint about what a particular browser or profile is used for.

`tools/hygiene-scan.sh` checks the tree and the history against a list of
terms kept outside the repository, in `.git/info/hygiene-terms` or the
file named by `HYGIENE_TERMS`. Run it before every push. Without a list
it checks nothing and says so loudly, but exits 0 (so `task hygiene` and
`task release:preflight` carry on), and contributors who don't have the
list aren't blocked. `HYGIENE_STRICT=1` makes that an
error; agents always set it, since their sessions write the list first.
Agents: `.claude/skills/hygiene-scan/`.

## Testing

| Suite | Command | Needs |
|---|---|---|
| CLI, golden, unit | `cargo test` | nothing |
| X11 window tests | `BROWSER_PICKER_GUI_DISPLAY=:99 cargo test --test gui -- --test-threads=1`, on both builds | Xvfb + openbox, xdotool, x11-utils, xclip, ImageMagick, strace |
| Wayland window tests | `BROWSER_PICKER_SWAY_TESTS=1 cargo test` | sway, wtype, wl-clipboard, strace |

The window suites skip, and report success, when their variable isn't
set. Their strace checks need strace to read the picker's memory, which
it makes non-dumpable: run them as root, or give strace the capability
once with `sudo setcap cap_sys_ptrace+ep "$(command -v strace)"`. CI (`.github/workflows/ci.yml`) runs all three. Agents have setup and
recovery steps in `.claude/skills/gui-tests/`.

Practices:

- **Prove each new test can fail.** Break the code it covers, watch the
  test fail with a useful message, then restore. Tests here have passed
  for the wrong reason before (an strace parser that never matched, a
  wait that could never time out).
- **Never block.** Poll `try_wait()` against a deadline, so a regression
  fails quickly instead of hanging CI.
- **Golden transcripts** in `tests/golden/` pin `--explain`, `--list` and
  config-error output. After an intended change, re-record with
  `BROWSER_PICKER_BLESS=1 cargo test --test golden` and review the diff
  like code.
- **Check claims by running them**, including README examples and
  `--help` output.

## Build notes

- Stamp development builds: `BROWSER_PICKER_BUILD_STAMP=keyword-$(date +%s)`
  at build time is appended to `--version`. Use a new one for each build
  and check `--version` first: a wrong keyword or an old epoch exposes a
  stale binary at once. Cargo rebuilds when the stamp changes, and
  `tests/cli.rs` fails if binary and tests were built with different
  stamps. Release builds leave it unset.

- Binary crate: `cargo test --lib` finds nothing; use `cargo test`.
- Features `wayland` (default) and `x11-only` are mutually exclusive, and
  a build with neither is refused at compile time (it would be X11 with
  Pango: slower, for nothing). The X11-only build is
  `--no-default-features --features x11-only`; give it its own
  `--target-dir` to keep both builds warm. Clippy runs with `-D warnings`
  on both.
- `fltk-sys` always passes `-ldbus-1` to the linker in a Wayland build,
  so `libdbus-1-dev` must be installed to link it; with D-Bus off in the
  FLTK options, `--as-needed` drops it and `ldd` shows no libdbus. Check
  `ldd` rather than the link line.
- After changing `cmake/fltk-options.cmake`, run `cargo clean -p fltk-sys`:
  CMake reads it only on first configure.
- `cargo package` and `cargo publish --dry-run` overwrite
  `target/debug/browser-picker` with the packaged build, and later builds
  don't re-link it. Use `--target-dir` elsewhere; details and recovery are
  in `.claude/skills/package-check/`.
- `Cargo.toml`'s `include` list decides what reaches crates.io. Keep it
  explicit.

## Workflow

Changes arrive on branches and are merged to `main` by the maintainer,
with merge commits. Branches are rebased onto `main` before merging.
Tags and crates.io publishing are done only by the maintainer, as
described in [release.md](release.md).

### GitHub Actions workflows

Each action is pinned to a commit hash with its version in a comment
(`pinact run --update --min-age 5` keeps them current, as in
[release.md](release.md)). Check the workflows with zizmor's pedantic
persona, not the default one:

```sh
zizmor --offline --persona=pedantic .github/workflows/
```

It should report nothing. Do this when setting up a repository and for
any larger change to the workflows (new jobs, triggers, permissions or
actions); the default persona hides findings the maintainer wants fixed.
Fix a finding where that's sane. Otherwise silence it with an inline
`# zizmor: ignore[audit-name]` comment on the line, followed by the reason.
`--offline` skips the audits that need the GitHub API, which cloud agent
sessions can't reach.
