//! The picker window, driven with xdotool. Opt-in: set
//! `BROWSER_PICKER_GUI_DISPLAY` to an X display that's safe to type into,
//! such as an Xvfb with a window manager:
//!
//! ```sh
//! Xvfb :99 -screen 0 1280x800x24 & DISPLAY=:99 openbox &
//! BROWSER_PICKER_GUI_DISPLAY=:99 cargo test --test gui -- --test-threads=1
//! ```
//!
//! Needs `xdotool`; the clipboard tests also need `xclip`, and the slow
//! window manager test runs an `Xvfb` of its own.

mod common;
use common::{Fixture, TOOLS, link_of, wait_for, wait_until};

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

fn display() -> Option<String> {
    let d = std::env::var("BROWSER_PICKER_GUI_DISPLAY")
        .ok()
        .filter(|d| !d.is_empty());
    if d.is_none() {
        eprintln!("note: BROWSER_PICKER_GUI_DISPLAY not set; skipping GUI tests");
    }
    d
}

fn xdotool(display: &str, args: &[&str]) -> String {
    let out = Command::new("xdotool")
        .env("DISPLAY", display)
        .args(args)
        .output()
        .expect("xdotool");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// What xdotool finds the picker by, whatever its language.
const PICKER: [&str; 2] = ["--class", "^browser-picker"];

/// The window that this search finds, once there's one that isn't `last` and
/// it has the focus: keys pressed before that go nowhere.
fn await_window(display: &str, search: [&str; 2], last: &str) -> Option<String> {
    wait_for(|| {
        let found = xdotool(display, &["search", "--onlyvisible", search[0], search[1]]);
        let id = found.lines().last().filter(|l| !l.is_empty() && *l != last)?;
        (xdotool(display, &["getwindowfocus"]) == id).then(|| id.to_string())
    })
}

/// Waits until the window manager, if there is one, has noticed that the
/// windows of earlier tests are gone. The X server gives their ids to new
/// windows, and openbox then takes a new one for the old one, and puts it
/// where that was.
fn await_no_windows(display: &str) {
    let gone = wait_until(|| {
        let out = Command::new("xprop")
            .env("DISPLAY", display)
            .args(["-root", "_NET_CLIENT_LIST"])
            .output()
            .expect("xprop");
        !String::from_utf8_lossy(&out.stdout).contains("0x")
    });
    assert!(gone, "there's a window on the screen already");
}

struct Picker {
    child: Child,
    display: String,
    window: String,
    stderr: Stderr,
}

/// What a program has said on stderr so far, read as it comes.
struct Stderr {
    said: Arc<Mutex<Vec<u8>>>,
    reader: Option<JoinHandle<()>>,
}

impl Stderr {
    fn new(mut from: ChildStderr) -> Stderr {
        let said = Arc::new(Mutex::new(Vec::new()));
        let into = said.clone();
        let reader = std::thread::spawn(move || {
            let mut buf = [0; 4096];
            while let Ok(n @ 1..) = from.read(&mut buf) {
                into.lock().unwrap().extend_from_slice(&buf[..n]);
            }
        });
        Stderr {
            said,
            reader: Some(reader),
        }
    }

    fn so_far(&self) -> String {
        String::from_utf8_lossy(&self.said.lock().unwrap()).into_owned()
    }

    /// All of it. Waits until nobody has it open any more.
    fn finish(&mut self) -> String {
        if let Some(r) = self.reader.take() {
            r.join().unwrap();
        }
        self.so_far()
    }
}

impl Picker {
    fn open<S: AsRef<OsStr>>(f: &Fixture, display: &str, args: &[S]) -> Picker {
        Self::open_with_pointer(f, display, args, (640, 200))
    }

    fn open_with_pointer<S: AsRef<OsStr>>(
        f: &Fixture,
        display: &str,
        args: &[S],
        pointer: (i32, i32),
    ) -> Picker {
        Self::open_via(f, display, args, pointer, Command::new(common::BIN))
    }

    /// As `open`, but waits for a window whose title matches `title`.
    fn open_titled<S: AsRef<OsStr>>(f: &Fixture, display: &str, args: &[S], title: &str) -> Picker {
        let search = ["--name", title];
        Self::open_as(f, display, args, (640, 200), Command::new(common::BIN), search)
    }

    /// The picker started by `cmd` (the binary, or a wrapper that runs it
    /// with `args`).
    fn open_via<S: AsRef<OsStr>>(
        f: &Fixture,
        display: &str,
        args: &[S],
        pointer: (i32, i32),
        cmd: Command,
    ) -> Picker {
        // By its class, as the title depends on the language.
        Self::open_as(f, display, args, pointer, cmd, PICKER)
    }

    fn open_as<S: AsRef<OsStr>>(
        f: &Fixture,
        display: &str,
        args: &[S],
        pointer: (i32, i32),
        mut cmd: Command,
        search: [&str; 2],
    ) -> Picker {
        await_no_windows(display);
        xlib::key_repeat(display, false);
        xdotool(
            display,
            &["mousemove", &pointer.0.to_string(), &pointer.1.to_string()],
        );
        // Exit codes are checked, so the picker stays in the foreground
        // unless the caller set BROWSER_PICKER_FOREGROUND itself.
        let foreground = cmd
            .get_envs()
            .find(|(k, _)| *k == "BROWSER_PICKER_FOREGROUND")
            .and_then(|(_, v)| v.map(|v| v.to_os_string()))
            .unwrap_or_else(|| "1".into());
        let mut child = cmd
            .env_clear()
            .env("BROWSER_PICKER_FOREGROUND", foreground)
            .env("HOME", f.home())
            .env("PATH", format!("{}:/usr/bin:/bin", f.bin().display()))
            .env("TESTDIR", f.root())
            .env("DISPLAY", display)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            // So that `drop` can stop the one that goes on in the background.
            .process_group(0)
            .spawn()
            .unwrap();
        let stderr = Stderr::new(child.stderr.take().unwrap());
        // Made first, so that it's stopped if there's no window: one that
        // turns up late would cover the screen for every later test.
        let mut p = Picker {
            child,
            display: display.to_string(),
            window: String::new(),
            stderr,
        };
        p.window = await_window(display, search, "").unwrap_or_else(|| {
            let err = p.stderr.so_far();
            panic!("no picker window with the focus; its stderr: {err:?}")
        });
        p
    }

    /// Checks that the window has gone and that `want` is on the clipboard,
    /// and then that copying something else ends the picker.
    fn check_copied(self, want: &[u8]) {
        check_clipboard(&self.display, want);
        assert!(no_window(&self.display), "the window is still there");
        let _other = Owner::new(&self.display, "clipboard", &[], b"something else");
        assert_eq!(self.wait(), 1);
    }

    fn key(&self, k: &str) {
        xdotool(&self.display, &["key", "--clearmodifiers", k]);
    }

    /// Waits for the window it opens after the one it had, and for that to
    /// take the focus.
    fn comes_back(&mut self) {
        self.window = await_window(&self.display, PICKER, &self.window).expect("the picker didn't come back");
    }

    /// Waits until its trace says that it has read both clipboards
    /// `times` times. (Run it with `BROWSER_PICKER_TRACE=1`.)
    fn has_read_clipboards(&self, times: usize) {
        let done = wait_until(|| common::clipboards(&self.stderr.so_far()).len() == 2 * times);
        assert!(done, "it didn't read them: {}", self.stderr.so_far());
    }

    /// Goes to the other clipboard, and waits for its links. Until they're
    /// there, no key does anything. (Run it with `BROWSER_PICKER_TRACE=1`.)
    fn switch_clipboard(&self) {
        let switches = || self.stderr.so_far().matches("clipboard switched").count();
        let before = switches();
        self.key("ctrl+p");
        let done = wait_until(|| switches() > before);
        assert!(done, "it didn't switch: {}", self.stderr.so_far());
    }

    /// Waits until the client area is as `right` wants it, and returns that.
    fn geometry_when(
        &self,
        what: &str,
        right: impl Fn((i32, i32, i32, i32)) -> bool,
    ) -> (i32, i32, i32, i32) {
        wait_for(|| Some(self.geometry()).filter(|g| right(*g)))
            .unwrap_or_else(|| panic!("{what}: {:?}", self.geometry()))
    }

    /// Clicks at `x`, `y` in the client area, `times` times in quick
    /// succession. The window manager sees clicks first, and passes them on.
    /// So wait for what a click does before pressing a key, which may
    /// overtake it.
    fn click(&self, (x, y): (i32, i32), times: u32) {
        let g = self.geometry();
        let (x, y) = ((g.0 + x).to_string(), (g.1 + y).to_string());
        let times = times.to_string();
        let click = ["click", "--repeat", &times, "--delay", "20", "1"];
        xdotool(&self.display, &[&["mousemove", &x, &y][..], &click].concat());
    }

    /// Whether it's still waiting a while after a key or click.
    fn waiting(&mut self) -> bool {
        std::thread::sleep(Duration::from_millis(300));
        self.child.try_wait().unwrap().is_none()
    }

    /// The client area's root x, y, width and height. (xwininfo, because
    /// `xdotool getwindowgeometry` misplaces reparented windows.)
    fn geometry(&self) -> (i32, i32, i32, i32) {
        let out = Command::new("xwininfo")
            .env("DISPLAY", &self.display)
            .args(["-id", &self.window])
            .output()
            .expect("xwininfo");
        let out = String::from_utf8_lossy(&out.stdout);
        let get = |k: &str| {
            out.lines()
                .find_map(|l| l.trim().strip_prefix(k))
                .and_then(|v| v.trim().parse().ok())
                .unwrap()
        };
        (
            get("Absolute upper-left X:"),
            get("Absolute upper-left Y:"),
            get("Width:"),
            get("Height:"),
        )
    }

    /// Its exit code, once it has exited. Fails on any X error it printed.
    fn wait(mut self) -> i32 {
        let code = common::exit_code(&mut self.child);
        let err = self.stderr.finish();
        assert!(
            !err.lines().any(|l| l.starts_with("X_") || l.contains("BadMatch")),
            "X error on stderr:\n{err}"
        );
        code
    }
}

/// A failed assertion mustn't leave a window open to cover later tests. That
/// may be another process's than the one we started. (A browser is in a session
/// of its own, and so is a picker that holds the clipboard.)
impl Drop for Picker {
    fn drop(&mut self) {
        // SAFETY: a signal to processes this test started.
        unsafe { libc::kill(-(self.child.id() as i32), libc::SIGKILL) };
        let _ = self.child.wait();
    }
}

/// Waits until there's no picker window on the screen, and returns whether
/// that came to be.
fn no_window(display: &str) -> bool {
    wait_until(|| xdotool(display, &["search", "--onlyvisible", PICKER[0], PICKER[1]]).is_empty())
}

const UNMATCHED: &str = "https://example.org/page";

#[test]
fn enter_opens_the_suggestion_in_a_limited_picker() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let p = Picker::open(&f, &d, &[DOCS]);
    p.key("Return");
    assert_eq!(p.wait(), 0);
    assert_eq!(
        f.launched(1),
        [format!("--profile-directory=Profile 1 -- {DOCS}")]
    );
    assert!(f.log().contains("'vivaldi/Work' (picked)"));
}

/// Written oddly on purpose: what's opened and copied is the link as received.
const ODD: &str = r"https:\\Example.ORG:443/a/../b?x";

#[test]
fn a_picked_link_is_opened_exactly_as_received() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let p = Picker::open(&f, &d, &[ODD]);
    p.key("1");
    assert_eq!(p.wait(), 0);
    assert_eq!(f.launched(1), [format!("--profile-directory=Profile 1 -- {ODD}")]);
}

/// The picker says how a punycode host reads, which takes a line. A fake one
/// that a rule lets through gets none: nothing would say that it's fake.
#[test]
fn a_punycode_host_is_shown_decoded() {
    let Some(d) = display() else { return };
    let rules = format!(
        "{}\n[[rules]]\nhost = 'xn--xample-2of.com'\ntarget = 'vivaldi/Work'\nsafety_bypass = 'lookalikes'\n",
        common::FIXTURE_RULES
    );
    let height = |link: &str| {
        let f = Fixture::with_rules(&rules);
        // `--ask` gives each the same reason, so the same lines otherwise.
        let p = Picker::open(&f, &d, &["--ask", link]);
        let h = p.geometry().3;
        p.key("1");
        assert_eq!(p.wait(), 0);
        assert_eq!(
            f.launched(1),
            [format!("--profile-directory=Profile 1 -- {link}")]
        );
        h
    };
    let plain = height("https://example.org/");
    let decoded = height("https://xn--bcher-kva.example/");
    assert!((10..30).contains(&(decoded - plain)), "{plain}, then {decoded}");
    assert_eq!(height("https://b\u{fc}cher.example/"), plain);
    assert_eq!(height("https://xn--xample-2of.com/"), plain);

    // Under the cover it's beside the warning, and nowhere else.
    let covered = |link: &str| {
        let p = Picker::open(&Fixture::new(), &d, &["--ask", link]);
        p.geometry().3
    };
    let taller = covered("https://me@xn--bcher-kva.example/") - covered("https://me@example.org/");
    assert_eq!(taller, decoded - plain);
}

#[test]
fn letter_key_opens_its_target() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let p = Picker::open(&f, &d, &[UNMATCHED]);
    p.key("x");
    assert_eq!(p.wait(), 0);
    assert_eq!(
        f.launched(1),
        [format!("--profile-directory=Profile 10 -- {UNMATCHED}")]
    );

    let f = Fixture::new();
    let p = Picker::open(&f, &d, &[UNMATCHED]);
    p.key("shift+w");
    assert_eq!(p.wait(), 0);
    assert_eq!(
        f.launched(1),
        [format!("--profile-directory=Profile 1 -- {UNMATCHED}")]
    );
}

#[test]
fn a_letter_that_several_buttons_have_opens_one_of_them() {
    let Some(d) = display() else { return };
    let style = |id: &str, key: &str| format!("[style.\"{id}\"]\nkey = \"{key}\"\n");
    for (rules, profile) in [
        // The upper of two: Work is above Consulting.
        (
            style("vivaldi/Consulting", "w") + &style("vivaldi/Work", "W"),
            "Profile 1",
        ),
        // The browser's letter: its first profile without one of its own.
        (
            style("vivaldi", "w") + &style("vivaldi/Personal", "p"),
            "Profile 1",
        ),
        // A profile's own letter comes before the browser's.
        (
            style("vivaldi", "w") + &style("vivaldi/Social", "w"),
            "Profile 10",
        ),
    ] {
        let f = Fixture::with_rules(&rules);
        let p = Picker::open(&f, &d, &[UNMATCHED]);
        p.key("w");
        assert_eq!(p.wait(), 0, "{rules}");
        assert_eq!(
            f.launched(1),
            [format!("--profile-directory={profile} -- {UNMATCHED}")],
            "{rules}"
        );
    }
}

#[test]
fn number_key_opens_that_row() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let p = Picker::open(&f, &d, &[UNMATCHED]);
    p.key("2");
    assert_eq!(p.wait(), 0);
    assert_eq!(
        f.launched(1),
        [format!("--profile-directory=Profile 2 -- {UNMATCHED}")]
    );
}

#[test]
fn arrows_and_tab_move_the_selection() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let p = Picker::open(&f, &d, &[UNMATCHED]);
    // Down, Down, Tab, Up, Shift+Tab, Up (wraps to the last row): row 6.
    for k in ["Down", "Down", "Tab", "Up", "shift+Tab", "Up", "Up"] {
        p.key(k);
    }
    p.key("Return");
    assert_eq!(p.wait(), 0);
    assert_eq!(
        f.launched(1),
        [format!("--profile-directory=Profile 10 -- {UNMATCHED}")]
    );
}

/// Adds `n` more Vivaldi profiles to the fixture's six, "Extra 01" up,
/// so the list is too long for the screen.
fn add_profiles(f: &Fixture, n: usize) {
    let path = f.home().join(".config/vivaldi/Local State");
    let state = std::fs::read_to_string(&path).unwrap();
    let extra: String = (1..=n)
        .map(|i| format!("\n \"Profile {}\":{{\"name\":\"Extra {i:02}\"}},", 100 + i))
        .collect();
    let state = state.replacen("\"info_cache\":{", &format!("\"info_cache\":{{{extra}"), 1);
    std::fs::write(&path, state).unwrap();
}

const MANY: usize = 30;
const LAST: &str = "--profile-directory=Profile 130 -- https://example.org/page";
const FIRST: &str = "--profile-directory=Profile 1 -- https://example.org/page";

/// A list too long for the screen scrolls, and the window still fits.
#[test]
fn long_list_scrolls_with_keys_and_wheel() {
    let Some(d) = display() else { return };
    let screen = xdotool(&d, &["getdisplaygeometry"]);
    let sh: i32 = screen.split_whitespace().nth(1).unwrap().parse().unwrap();
    // Each case: keys, then wheel notches down (button 5), then whether to
    // click the last row in view (else press Enter), and what opens.
    let up_from_end: Vec<&str> = std::iter::once("End").chain(["Prior"; 12]).collect();
    let cases: [(Vec<&str>, usize, bool, &str); 6] = [
        (vec!["End"], 0, false, LAST),
        // The page keys stop at the ends rather than wrapping round.
        (vec!["Next"; 12], 0, false, LAST),
        (up_from_end, 0, false, FIRST),
        (vec!["End", "Home"], 0, false, FIRST),
        // A click opens the row drawn under the pointer, scrolled or not.
        (vec!["End"], 0, true, LAST),
        (vec![], MANY * 2, true, LAST),
    ];
    for (keys, wheel, click, opens) in cases {
        let f = Fixture::new();
        add_profiles(&f, MANY);
        let p = Picker::open(&f, &d, &[UNMATCHED]);
        let g = p.geometry();
        assert!(g.3 < sh, "window taller than the screen: {g:?}");
        for k in &keys {
            p.key(k);
        }
        for _ in 0..wheel {
            xdotool(
                &d,
                &[
                    "mousemove",
                    &(g.0 + g.2 / 2).to_string(),
                    &(g.1 + g.3 / 2).to_string(),
                ],
            );
            xdotool(&d, &["click", "5"]);
        }
        if click {
            // Two hint lines now: the scroll keys get one of their own.
            let y = row_from_bottom(g, 0) - HINT_LINE;
            xdotool(&d, &["mousemove", &(g.0 + g.2 / 2).to_string(), &y.to_string()]);
            xdotool(&d, &["click", "1"]);
        } else {
            p.key("Return");
        }
        assert_eq!(p.wait(), 0, "{keys:?} wheel {wheel}");
        assert_eq!(f.launched(1), [opens], "{keys:?} wheel {wheel}");
    }
}

#[test]
fn escape_cancels() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let p = Picker::open(&f, &d, &[UNMATCHED]);
    p.key("Escape");
    assert_eq!(p.wait(), 1);
    assert!(f.launched(0).is_empty());
    assert!(f.log().contains(&format!("cancelled ['{UNMATCHED}']")));
}

#[test]
fn config_errors_show_the_picker() {
    let Some(d) = display() else { return };
    let f = Fixture::with_rules(&format!("bogus = 1\n{}", common::FIXTURE_RULES));
    let p = Picker::open(&f, &d, &["https://github.com/example-oss/x"]);
    p.key("Return"); // the rule's target is preselected
    assert_eq!(p.wait(), 0);
    assert_eq!(
        f.launched(1),
        ["--profile-directory=Profile 1 -- https://github.com/example-oss/x"]
    );
}

/// The keys that open a link, or might.
const OPENERS: [&str; 5] = ["1", "w", "Return", "ctrl+Return", "Down"];

/// A link we won't open must never vanish without a word, whatever the
/// rules say about it. There's no way past the limit, but it can be copied.
#[test]
fn a_link_over_the_limit_can_only_be_copied() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    // Matched by a rule that would open it.
    let link = format!("https://github.com/example-oss/{}", "a".repeat(24_576));
    // The second time, with nothing to say in its favour but a clean-up that
    // isn't enough, and more than X11 takes in an ordinary request.
    let tagged = format!("https://example.org/{}?utm_id=1", "a".repeat(100_000));
    for links in [&[&link][..], &[&tagged; 3]] {
        let mut p = Picker::open(&f, &d, links);
        for k in OPENERS {
            p.key(k);
        }
        assert!(p.waiting(), "opened or closed");
        p.key("ctrl+c");
        let want: Vec<&str> = links.iter().map(|l| l.as_str()).collect();
        p.check_copied(want.join("\n").as_bytes());
    }
    assert!(f.launched(0).is_empty());
}

/// The browsers come back once a clean-up makes the link short enough, and
/// go again with it.
#[test]
fn a_link_over_the_limit_can_be_cleaned_up_and_opened() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    f.record_arg();
    let link = format!("{RULED_OSS}?utm_id={}&b=%41", "x".repeat(30_000));
    let mut p = Picker::open(&f, &d, &[&link]);
    let small = p.geometry().3;
    p.key("ctrl+k");
    p.geometry_when("no browsers were shown", |g| g.3 > small);
    p.key("ctrl+k");
    for k in OPENERS {
        p.key(k);
    }
    assert!(p.waiting(), "opened or closed after undoing it");
    p.key("ctrl+k");
    p.key("Return"); // the rule's browser is selected
    assert_eq!(p.wait(), 0);
    assert_eq!(f.arg().unwrap(), format!("{RULED_OSS}?b=%41").as_bytes());
    assert!(f.log().contains("'vivaldi/Work' (picked, link cleaned up)"));
}

const RULED_OSS: &str = "https://github.com/example-oss/x";

/// However long an argument we refuse is, the window that says so fits on
/// the screen (1280x800).
#[test]
fn a_long_refused_argument_does_not_outgrow_the_screen() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    for nope in [format!("nope:{}", "W".repeat(100_000)), "nope:\n".repeat(1000)] {
        let p = Picker::open(&f, &d, &[&nope, UNMATCHED]);
        let (_, _, w, h) = p.geometry();
        assert!(w <= 1280 && h <= 800, "the picker is {w}x{h}");
        p.key("Escape");
        assert_eq!(p.wait(), 1);

        // Nothing else to open: an alert instead.
        let p = Picker::open_titled(&f, &d, &[&nope], "^browser-picker$");
        let (_, _, w, h) = p.geometry();
        assert!(w <= 1280 && h <= 800, "the alert is {w}x{h}");
        p.key("Return");
        assert_eq!(p.wait(), 2);
    }
}

/// Root y of the centre of row `n` counting back from the last (0 = last),
/// from the window's geometry: below the rows are a 2 px gap, 8 px, the
/// one-line hint (~17 px) and 10 px of padding; rows are 40 px plus 2 px
/// above and below.
const HINT_LINE: i32 = 17;

fn row_from_bottom(geom: (i32, i32, i32, i32), n: i32) -> i32 {
    let (_, y, _, h) = geom;
    y + h - 57 - 44 * n
}

const DOCS: &str = "https://docs.google.com/document/d/1";

#[test]
fn resting_pointer_keeps_the_suggestion() {
    let Some(d) = display() else { return };
    // A link clicked near the bottom of the screen: the window is clamped to
    // the screen, so it opens with its second row (Personal) under the
    // pointer, which doesn't move. The suggestion (Work, row 1) must
    // stay selected. Row 2 is the last row, so its centre is 57 px above
    // the window's bottom edge, which is the screen's.
    let screen = xdotool(&d, &["getdisplaygeometry"]);
    let sh: i32 = screen.split_whitespace().nth(1).unwrap().parse().unwrap();
    let f = Fixture::new();
    let p = Picker::open_with_pointer(&f, &d, &[DOCS], (640, sh - 57));
    let g = p.geometry();
    // (The window manager may keep a pixel or two of frame at the edge.)
    assert!(
        (sh - (g.1 + g.3)).abs() <= 3,
        "window wasn't clamped to the screen's bottom edge: {g:?}"
    );
    assert!(
        (row_from_bottom(g, 0) - (sh - 57)).abs() <= 5,
        "pointer isn't over row 2: {g:?}"
    );
    p.key("Return");
    assert_eq!(p.wait(), 0);
    assert_eq!(
        f.launched(1),
        [format!("--profile-directory=Profile 1 -- {DOCS}")]
    );
}

#[test]
fn mouse_motion_selects_and_click_opens() {
    let Some(d) = display() else { return };
    // Motion onto the second row of the same two-row picker selects it.
    let f = Fixture::new();
    let p = Picker::open(&f, &d, &[DOCS]);
    let g = p.geometry();
    let (cx, ry) = (g.0 + g.2 / 2, row_from_bottom(g, 0));
    xdotool(&d, &["mousemove", &cx.to_string(), &(ry - 3).to_string()]);
    xdotool(&d, &["mousemove", &cx.to_string(), &ry.to_string()]);
    p.key("Return");
    assert_eq!(p.wait(), 0);
    assert_eq!(f.launched(1), [format!("--profile-directory=Default -- {DOCS}")]);

    // A click opens the row under the pointer.
    let f = Fixture::new();
    let p = Picker::open(&f, &d, &[UNMATCHED]);
    let g = p.geometry();
    let (cx, ry) = (g.0 + g.2 / 2, row_from_bottom(g, 1)); // Banking
    xdotool(&d, &["mousemove", &cx.to_string(), &ry.to_string(), "click", "1"]);
    assert_eq!(p.wait(), 0);
    assert_eq!(
        f.launched(1),
        [format!("--profile-directory=Profile 4 -- {UNMATCHED}")]
    );
}

/// Waits until `want` is on the clipboard.
fn check_clipboard(d: &str, want: &[u8]) {
    let mut got = Vec::new();
    let right = wait_until(|| {
        let mut paste = Command::new("timeout");
        paste.args(["3", "xclip", "-selection", "clipboard", "-o"]);
        got = paste.env("DISPLAY", d).output().expect("timeout").stdout;
        got == want
    });
    assert!(right, "on the clipboard: {:?}", String::from_utf8_lossy(&got));
}

/// Pickers that stay to hold a clipboard, other than those in `not`.
fn holders(not: &[u32]) -> Vec<u32> {
    std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|e| e.unwrap().file_name().to_str()?.parse().ok())
        .filter(|pid| !not.contains(pid) && common::command_line(*pid) == common::HOLDING)
        .collect()
}

/// Waits for process `pid` to end, and returns whether it did. It isn't our
/// child, so it may be left as a zombie, which has no command line.
fn ends(pid: u32) -> bool {
    let ended = wait_until(|| common::command_line(pid).is_empty());
    if !ended {
        // SAFETY: a signal to a process this test started.
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    }
    ended
}

/// Has a picker copy `link`, and checks that whatever started it is free to
/// go on. Returns the process that holds the clipboard.
fn copy_in_background(f: &Fixture, d: &str, link: &OsStr) -> u32 {
    let before = holders(&[]);
    let mut c = Command::new(common::BIN);
    c.env("BROWSER_PICKER_FOREGROUND", "");
    let p = Picker::open_via(f, d, &["--ask".as_ref(), link], (640, 200), c);
    p.key("ctrl+c");
    let pid = wait_for(|| match holders(&before)[..] {
        [pid] => Some(pid),
        _ => None,
    })
    .expect("nothing holds the clipboard");
    common::check_holding(pid);
    // Someone may be reading its output to the end.
    assert_eq!(common::descriptors(pid)[..3], ["/dev/null"; 3]);
    assert_eq!(p.wait(), 1);
    pid
}

#[test]
fn ctrl_c_copies_and_closes() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let p = Picker::open(&f, &d, &[ODD, "https://example.org/two"]);
    p.key("ctrl+c");
    p.check_copied(format!("{ODD}\nhttps://example.org/two").as_bytes());
    assert!(f.launched(0).is_empty());
    assert!(f.log().contains("copied ["), "{}", f.log());
}

/// Byte for byte, and with nobody kept waiting. The next copy ends it, so
/// however often one copies, only one process is left.
#[test]
fn a_copied_link_outlives_the_picker_until_the_next_copy() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let first = copy_in_background(&f, &d, &malformed());
    check_clipboard(&d, MALFORMED);
    xlib::ask_and_leave(&d);
    check_clipboard(&d, MALFORMED); // more than once
    let second = copy_in_background(&f, &d, UNMATCHED.as_ref());
    assert!(ends(first), "two pickers hold the clipboard");
    check_clipboard(&d, UNMATCHED.as_bytes());
    let _other = Owner::new(&d, "clipboard", &[], b"something else");
    assert!(ends(second), "stayed after something else was copied");
}

#[test]
fn a_copy_ends_with_the_time_limit_or_the_display() {
    if display().is_none() {
        return;
    }
    let x = Xvfb::start();
    let f = Fixture::new();
    let holder = copy_in_background(&f, &x.display, UNMATCHED.as_ref());
    // SAFETY: the kernel's signal when time's up, to a process of this test.
    unsafe { libc::kill(holder as i32, libc::SIGALRM) };
    assert!(ends(holder), "stayed when its time was up");
    let holder = copy_in_background(&f, &x.display, UNMATCHED.as_ref());
    drop(x);
    assert!(ends(holder), "stayed when the display went away");
}

/// A host in Japanese, which shows only once it's decoded.
const PUNYCODE: &str = "https://xn--r8jz45g.example/?x";

/// Gives Personal the icon that its style in the fixture rules names.
fn add_icon(f: &Fixture) {
    let icons = f.home().join(".local/share/icons");
    std::fs::create_dir_all(&icons).unwrap();
    std::fs::copy("docs/picker-light.png", icons.join("no-such-icon.png")).unwrap();
}

#[test]
fn nothing_is_acquired_after_start_up() {
    let Some(d) = display() else { return };
    // Pick a row (browser launched, log written), then copy (and hold the
    // clipboard), each under strace. Then everything there is to see about a
    // malformed link: its text mustn't need a font that isn't loaded yet, not
    // even in languages whose letters come from fonts that English never needs.
    let tour = [
        "1", "ctrl+l", "ctrl+i", "1", "2", "Down", "space", "ctrl+i", "ctrl+k", "ctrl+k", "2",
    ];
    let _c = Owner::new(&d, "clipboard", &[], b"example.org/page");
    // Its rule offers Personal, which is hidden otherwise, and has an icon.
    let _p = Owner::new(&d, "primary", &[], DOCS.as_bytes());
    let rules = common::rules_with(&[("hide", r#"["vivaldi/Personal"]"#)]);
    let clipboard = [
        "ctrl+c", "ctrl+v", "ctrl+k", "1", "ctrl+k", "ctrl+i", "Escape", "ctrl+p", "ctrl+l", "Return",
    ];
    let ask = |link: OsString| vec!["--ask".into(), link];
    // Its own letters are shown too, and few fonts have the second.
    let lookalike = "https://example-corp.com@ex\u{430}mple\u{29f8}x.example/";
    for (what, args, keys) in [
        ("clipboard", vec!["--from-clipboard".into()], &clipboard[1..]),
        (
            "clipboard in ja",
            vec!["--from-clipboard".into()],
            &clipboard[1..],
        ),
        ("clean and copy", vec!["--from-clipboard".into()], &clipboard[..1]),
        ("pick", ask(UNMATCHED.into()), &["2"][..]),
        ("copy", ask(UNMATCHED.into()), &["ctrl+c"][..]),
        ("clean up", ask(malformed()), &tour[..]),
        ("clean up in ja", ask(malformed()), &tour[..]),
        ("clean up in ru", ask(malformed()), &tour[..]),
        ("clean up in vi", ask(malformed()), &tour[..]),
        ("clean up in zh_CN", ask(malformed()), &tour[..]),
        ("clean up in zh_TW", ask(malformed()), &tour[..]),
        ("decoded", ask(PUNYCODE.into()), &["ctrl+l", "2"][..]),
        ("cover", ask(lookalike.into()), &COVER_TOUR[..]),
        ("cover in ja", ask(lookalike.into()), &COVER_TOUR[..]),
        ("cover in ru", ask(lookalike.into()), &COVER_TOUR[..]),
        ("cover in vi", ask(lookalike.into()), &COVER_TOUR[..]),
        ("cover in zh_CN", ask(lookalike.into()), &COVER_TOUR[..]),
    ] {
        let f = Fixture::with_rules(&match what.split_once(" in ") {
            Some((_, lang)) => format!("language = '{lang}'\n{rules}"),
            None => rules.clone(),
        });
        add_icon(&f);
        let log = f.root().join("strace");
        let Some(mut cmd) = common::strace(&log) else {
            return;
        };
        cmd.arg(common::BIN);
        let p = Picker::open_via(&f, &d, &args, (640, 200), cmd);
        // Hover over the window, so redraws happen too.
        let (x, y, w, h) = p.geometry();
        xdotool(
            &d,
            &["mousemove", &(x + w / 2).to_string(), &(y + h / 2).to_string()],
        );
        if args[0] == "--from-clipboard" {
            p.has_read_clipboards(1);
        }
        for k in keys {
            match *k {
                "ctrl+p" => p.switch_clipboard(),
                k => p.key(k),
            }
            if *k == "ctrl+v" {
                p.has_read_clipboards(2);
            }
        }
        match what {
            "copy" => p.check_copied(UNMATCHED.as_bytes()),
            "clean and copy" => p.check_copied(b"https://example.org/page"),
            _ => assert_eq!(p.wait(), 0, "{what}"),
        }
        let trace = std::fs::read_to_string(&log).unwrap();
        if what == "copy" {
            common::check_time_limit(&trace);
        }
        let late = common::acquired_after_ready(&trace);
        assert!(
            late.is_empty(),
            "{what}: acquired after start-up:\n{}",
            late.join("\n")
        );
    }
}

/// What xdotool and xclip can't do.
mod xlib {
    use std::os::raw::{c_char, c_int, c_uint, c_ulong, c_void};

    type D = *mut c_void;

    #[link(name = "X11")]
    unsafe extern "C" {
        fn XOpenDisplay(name: *const c_char) -> D;
        fn XCloseDisplay(d: D) -> c_int;
        fn XDefaultRootWindow(d: D) -> c_ulong;
        fn XCreateSimpleWindow(
            d: D,
            parent: c_ulong,
            x: c_int,
            y: c_int,
            w: c_uint,
            h: c_uint,
            border_width: c_uint,
            border: c_ulong,
            background: c_ulong,
        ) -> c_ulong;
        fn XDestroyWindow(d: D, w: c_ulong) -> c_int;
        fn XInternAtom(d: D, name: *const c_char, only_if_exists: c_int) -> c_ulong;
        fn XConvertSelection(
            d: D,
            selection: c_ulong,
            target: c_ulong,
            property: c_ulong,
            w: c_ulong,
            time: c_ulong,
        ) -> c_int;
        fn XGetSelectionOwner(d: D, selection: c_ulong) -> c_ulong;
        fn XAutoRepeatOn(d: D) -> c_int;
        fn XAutoRepeatOff(d: D) -> c_int;
    }

    /// Runs `f` with a connection of its own. By the time this returns the
    /// server has done all it was asked.
    fn connected<T>(display: &str, f: impl FnOnce(D) -> T) -> T {
        let name = std::ffi::CString::new(display).unwrap();
        // SAFETY: plain Xlib calls.
        unsafe {
            let d = XOpenDisplay(name.as_ptr());
            assert!(!d.is_null(), "can't open display {display}");
            let result = f(d);
            XCloseDisplay(d);
            result
        }
    }

    fn atom(d: D, name: &std::ffi::CStr) -> c_ulong {
        // SAFETY: only called with a live connection.
        unsafe { XInternAtom(d, name.as_ptr(), 0) }
    }

    /// Asks for the clipboard, and closes the window it's for at once.
    pub fn ask_and_leave(display: &str) {
        // SAFETY: plain Xlib calls on a live connection.
        connected(display, |d| unsafe {
            let (selection, target) = (atom(d, c"CLIPBOARD"), atom(d, c"UTF8_STRING"));
            let w = XCreateSimpleWindow(d, XDefaultRootWindow(d), 0, 0, 1, 1, 0, 0, 0);
            // Sent together, so the window has gone before any answer.
            XConvertSelection(d, selection, target, target, w, 0);
            XDestroyWindow(d, w);
        })
    }

    /// The window that owns the clipboard, or the primary selection, or 0.
    pub fn selection_owner(display: &str, selection: &str) -> c_ulong {
        let name = match selection {
            "clipboard" => c"CLIPBOARD",
            "primary" => c"PRIMARY",
            s => panic!("no selection {s}"),
        };
        // SAFETY: a plain Xlib call on a live connection.
        connected(display, |d| unsafe { XGetSelectionOwner(d, atom(d, name)) })
    }

    /// Whether a key that's held down repeats. The tests leave that off, or
    /// a key would be pressed twice if xdotool stalled before letting it go.
    pub fn key_repeat(display: &str, on: bool) {
        // SAFETY: a plain Xlib call on a live connection.
        connected(display, |d| unsafe {
            if on { XAutoRepeatOn(d) } else { XAutoRepeatOff(d) }
        });
    }
}

/// Puts `text` in a selection, or clears it. A fresh `xclip` holds it until
/// the next.
struct Owner(Child);

impl Owner {
    /// Returns once it holds it.
    fn new(d: &str, selection: &str, options: &[&str], text: &[u8]) -> Owner {
        let before = xlib::selection_owner(d, selection);
        let mut child = Command::new("xclip")
            .env("DISPLAY", d)
            .args(["-quiet", "-selection", selection])
            .args(options)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("xclip");
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), text).unwrap();
        let owner = Owner(child);
        let taken = wait_until(|| ![0, before].contains(&xlib::selection_owner(d, selection)));
        assert!(taken, "xclip never took the {selection}");
        owner
    }

    fn signal(&self, sig: i32) {
        // SAFETY: a signal to a process this test started.
        unsafe { libc::kill(self.0.id() as i32, sig) };
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A picker that says what it finds in the clipboards, and has read them.
fn open_clipboard(f: &Fixture, d: &str, option: &str) -> Picker {
    let mut c = Command::new("/usr/bin/env");
    c.args(["BROWSER_PICKER_TRACE=1", common::BIN]);
    let p = Picker::open_via(f, d, &[option], (640, 200), c);
    p.has_read_clipboards(1);
    p
}

/// Matched by a rule that opens it in Work.
const RULED: &str = "https://github.com/ExampleCorp/a%2Fb?x=%41#Y";

#[test]
fn a_copied_link_is_only_opened_when_told_to() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    f.record_arg();
    let _c = Owner::new(&d, "clipboard", &[], format!(" {RULED}\r\n").as_bytes());
    let _p = Owner::new(&d, "primary", &[], b"hunter2");
    let mut p = open_clipboard(&f, &d, "--from-clipboard");
    assert!(p.waiting(), "opened without asking");
    // It's on the clipboard already, so this neither copies nor closes.
    p.key("ctrl+c");
    // There's no link in the other one to go to.
    p.key("ctrl+p");
    assert!(p.waiting(), "copied what was there already");
    p.key("Return");
    assert_eq!(p.wait(), 0);
    assert_eq!(f.arg().as_deref(), Some(RULED.as_bytes()));
    assert!(f.log().contains("'vivaldi/Work' (picked)"), "{}", f.log());
}

#[test]
fn the_user_goes_from_one_clipboard_to_the_other() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    f.record_arg();
    let _c = Owner::new(&d, "clipboard", &[], b"correct horse battery staple");
    let primary = Owner::new(&d, "primary", &[], b"example.org/page");
    let mut p = open_clipboard(&f, &d, "--from-clipboard");
    // Nothing to open until we go to the other one.
    p.key("1");
    p.key("Return");
    p.key("ctrl+Return");
    p.key("ctrl+c");
    assert!(p.waiting(), "opened or copied something");
    p.switch_clipboard();
    // The scheme put in can be taken out, but then there's no link to open.
    p.key("ctrl+k");
    p.key("1");
    p.key("ctrl+Return");
    assert!(p.waiting(), "opened a link without a scheme");
    p.key("ctrl+k");
    p.key("1");
    assert_eq!(p.wait(), 0);
    assert_eq!(f.arg().as_deref(), Some(&b"https://example.org/page"[..]));

    // It's the link as it was when read, until told to read again.
    let f = Fixture::new();
    f.record_arg();
    let p = open_clipboard(&f, &d, "--from-clipboard=primary");
    drop(primary);
    let _primary = Owner::new(&d, "primary", &[], b"https://example.org/new");
    p.key("1");
    assert_eq!(p.wait(), 0);
    assert_eq!(f.arg().as_deref(), Some(&b"https://example.org/page"[..]));

    let f = Fixture::new();
    f.record_arg();
    let _c = Owner::new(&d, "clipboard", &[], b"nothing yet");
    let p = open_clipboard(&f, &d, "--from-clipboard");
    let _c = Owner::new(&d, "clipboard", &[], b"https://example.org/new");
    p.key("ctrl+v");
    p.has_read_clipboards(2);
    p.key("1");
    assert_eq!(p.wait(), 0);
    assert_eq!(f.arg().as_deref(), Some(&b"https://example.org/new"[..]));
}

/// On a busy machine keys can wait to be read until several have come. One
/// that's behind Ctrl+P is meant for the other clipboard's link, so it mustn't
/// open this one's.
#[test]
fn a_quick_key_does_not_open_the_clipboard_just_left() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    f.record_arg();
    let _c = Owner::new(&d, "clipboard", &[], b"https://example.org/old");
    let _p = Owner::new(&d, "primary", &[], b"https://example.org/new");
    let mut p = open_clipboard(&f, &d, "--from-clipboard");
    let signal = |s| {
        // SAFETY: a signal to a process this test started.
        unsafe { libc::kill(p.child.id() as i32, s) };
    };
    signal(libc::SIGSTOP);
    xdotool(&d, &["key", "ctrl+p", "key", "1"]);
    signal(libc::SIGCONT);
    let switched = wait_until(|| p.stderr.so_far().contains("clipboard switched"));
    assert!(switched, "it didn't switch: {}", p.stderr.so_far());
    assert!(p.waiting(), "opened the old link");
    p.key("1");
    assert_eq!(p.wait(), 0);
    assert_eq!(f.arg().as_deref(), Some(&b"https://example.org/new"[..]));
}

/// Ctrl+C with Ctrl let go first: the C goes on repeating, now without it,
/// and C is Consulting's letter. So it does if Shift goes down meanwhile.
#[test]
fn a_held_key_opens_nothing() {
    let Some(d) = display() else { return };
    let ctrl_first = ["keydown", "ctrl", "keydown", "c", "keyup", "ctrl"];
    let then_shift = [&ctrl_first[..], &["keydown", "shift"]].concat();
    for keys in [&ctrl_first[..], &then_shift] {
        let f = Fixture::new();
        let _c = Owner::new(&d, "clipboard", &[], b"https://example.org/page");
        let mut p = open_clipboard(&f, &d, "--from-clipboard");
        xlib::key_repeat(&d, true);
        xdotool(&d, keys);
        std::thread::sleep(Duration::from_millis(1200));
        let waiting = p.waiting();
        xdotool(&d, &["keyup", "c", "keyup", "shift"]);
        assert!(waiting, "{keys:?}: the held C opened Consulting");
        p.key("c");
        assert_eq!(p.wait(), 0);
        assert_eq!(
            f.launched(1),
            ["--profile-directory=Profile 2 -- https://example.org/page"]
        );
    }
}

#[test]
fn a_link_given_is_used_instead_of_the_clipboard() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    f.record_arg();
    let _c = Owner::new(&d, "clipboard", &[], b"https://example.org/copied");
    let mut p = Picker::open(&f, &d, &["--from-clipboard", RULED]);
    assert!(p.waiting(), "opened without asking");
    p.key("Return");
    assert_eq!(p.wait(), 0);
    assert_eq!(f.arg().as_deref(), Some(RULED.as_bytes()));
}

/// From the config, or else the environment.
#[test]
fn the_window_speaks_the_language_asked_for() {
    let Some(d) = display() else { return };
    // One font can't show these, so the X11-only build doesn't try.
    let [ja, vi, zh, tw] = if cfg!(feature = "x11-only") {
        ["Open link with…"; 4]
    } else {
        [
            "リンクを開くブラウザーの選択",
            "Mở liên kết bằng…",
            "选择用于打开链接的浏览器",
            "選擇用來開啟連結的瀏覽器",
        ]
    };
    for (config, env, want) in [
        ("auto", "C.UTF-8", "Open link with…"),
        ("auto", "nl_NL.UTF-8", "Link openen met…"),
        ("de", "nl_NL.UTF-8", "Link öffnen mit…"),
        ("en", "nl_NL.UTF-8", "Open link with…"),
        ("auto", "ja_JP.UTF-8", ja),
        ("auto", "ru_RU.UTF-8", "Открыть ссылку в…"),
        ("vi", "C.UTF-8", vi),
        ("auto", "zh_CN.GB18030", zh),
        ("auto", "zh_HK.UTF-8", tw),
        ("auto", "uk_UA.UTF-8", "Відкрити посилання у…"),
    ] {
        let f = Fixture::with_rules(&format!("language = '{config}'\n{}", common::FIXTURE_RULES));
        // `open_via` clears the environment.
        let mut cmd = Command::new("env");
        cmd.arg(format!("LANG={env}")).arg(common::BIN);
        let p = Picker::open_via(&f, &d, &[UNMATCHED], (640, 200), cmd);
        assert_eq!(
            xdotool(&d, &["getwindowname", &p.window]).trim(),
            want,
            "{config}, {env}"
        );
        p.key("Escape");
        assert_eq!(p.wait(), 1);
    }
}

/// A dock matches a window to a desktop entry by this name.
#[test]
fn the_window_is_named_after_its_desktop_entry() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    for (args, want) in [
        (&[UNMATCHED][..], "browser-picker"),
        (&["--from-clipboard"], "browser-picker-clipboard"),
        (&["--from-clipboard", UNMATCHED], "browser-picker-clipboard"),
    ] {
        let p = Picker::open(&f, &d, args);
        let class = format!("^{want}$");
        let found = xdotool(&d, &["search", "--onlyvisible", "--class", &class]);
        assert!(found.lines().any(|w| w == p.window), "{args:?}: not {want}");
        p.key("Escape");
        assert_eq!(p.wait(), 1);
    }
}

#[test]
fn a_cleaned_up_copied_link_can_be_copied_back() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let _c = Owner::new(&d, "clipboard", &[], b"example.org/a\n");
    let p = open_clipboard(&f, &d, "--from-clipboard");
    p.key("ctrl+c");
    common::check_holding(p.child.id());
    p.check_copied(b"https://example.org/a");
}

#[test]
fn the_longest_copied_link_there_can_be_is_opened() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    f.record_arg();
    let link = link_of(24_576);
    let _c = Owner::new(&d, "clipboard", &[], &link);
    let p = open_clipboard(&f, &d, "--from-clipboard");
    p.key("Return");
    assert_eq!(p.wait(), 0);
    assert!(f.arg().as_deref() == Some(&link[..]), "not opened whole");
}

/// Runs `option` with `--explain`, and returns the exit status and stdout.
fn explain_clipboard(f: &Fixture, d: &str, option: &str) -> (Option<i32>, String) {
    let mut c = f.command(common::BIN);
    let out = c.env("DISPLAY", d).args([option, "--explain"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
    assert!(f.launched(0).is_empty(), "opened a browser");
    (out.status.code(), String::from_utf8(out.stdout).unwrap())
}

#[test]
fn a_copied_link_is_explained() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let _c = Owner::new(&d, "clipboard", &[], format!(" {RULED}\r\n").as_bytes());
    let _p = Owner::new(&d, "primary", &[], b"example.org/page");

    let (code, said) = explain_clipboard(&f, &d, "--from-clipboard");
    assert_eq!(code, Some(0), "{said}");
    let (held, rest) = said.split_at(said.find("\nurl:").expect("no link explained"));
    assert_eq!(
        held,
        "clipboard:  a link\nprimary:    a link, not explained here\n"
    );
    // Apart from the note, the output is the same as for a link given as an
    // argument.
    let note = "note:       --from-clipboard always asks first, with that browser selected\n";
    assert_eq!(rest.replace(note, ""), f.stdout(&["--explain", RULED]));

    // This one was copied without a scheme, so https:// is added.
    let (code, said) = explain_clipboard(&f, &d, "--from-clipboard=primary");
    assert_eq!(code, Some(0), "{said}");
    let (held, rest) = said.split_at(said.find("\nurl:").expect("no link explained"));
    assert_eq!(
        held,
        "clipboard:  a link, not explained here\nprimary:    a link\n\
         note:       https:// put in front, as it was missing\n"
    );
    assert_eq!(rest, f.stdout(&["--explain", "https://example.org/page"]));
}

#[test]
fn what_is_not_a_link_is_not_printed_by_explain() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let secret = ["-t", "x-kde-passwordManagerHint"];
    let _p = Owner::new(&d, "primary", &secret, b"https://example.org/");
    for (text, want) in [
        (&b"hunter2"[..], "not a URL"),
        (b"", "empty"),
        (&link_of(131_073), "too long to open"),
    ] {
        let _c = Owner::new(&d, "clipboard", &[], text);
        assert_eq!(
            explain_clipboard(&f, &d, "--from-clipboard"),
            (
                Some(1),
                format!("clipboard:  {want}\nprimary:    marked secret, so not read\n")
            )
        );
    }
}

/// Putting in `https://` takes this one over the limit.
#[test]
fn a_link_that_a_clean_up_makes_too_long_is_not_opened() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let link = &link_of(24_576 + 8)[8..];
    let _c = Owner::new(&d, "clipboard", &[], link);
    let mut p = open_clipboard(&f, &d, "--from-clipboard");
    for k in OPENERS {
        p.key(k);
    }
    assert!(p.waiting(), "opened or closed");
    p.key("Escape");
    assert_eq!(p.wait(), 1);
    assert!(f.launched(0).is_empty());
}

/// Whatever is in the clipboards, the picker says what kind of thing it is,
/// never what it says, and doesn't wait long for it.
#[test]
fn clipboards_that_hold_no_link() {
    let Some(d) = display() else { return };
    let long = vec![b'a'; 200_000];
    let long_link = [b"https://example.org/", &long[..]].concat();
    let secret = ["-t", "x-kde-passwordManagerHint"];
    for (options, text, stop, want) in [
        (&[][..], &b"hunter2"[..], false, "not a URL"),
        (&[], b"", false, "empty"),
        (&["-t", "image/png"], b"https://example.org/", false, "not text"),
        (
            &secret,
            b"https://example.org/",
            false,
            "marked secret, so not read",
        ),
        (&[], &long_link, false, "too long to open"),
        // One byte more than we read.
        (&[], &link_of(131_073), false, "too long to open"),
        (
            &[],
            b"https://example.org/",
            true,
            "no answer from the program it came from",
        ),
        (&[], b"https://example.org/\nexample.com/", false, "links"),
    ] {
        let f = Fixture::new();
        let c = Owner::new(&d, "clipboard", options, text);
        let _p = Owner::new(&d, "primary", &[], b"https://example.org/");
        if stop {
            c.signal(19); // SIGSTOP
        }
        let p = open_clipboard(&f, &d, "--from-clipboard");
        let said = p.stderr.so_far();
        p.key("Escape");
        assert_eq!(p.wait(), 1, "{want}");
        assert_eq!(
            common::clipboards(&said),
            [format!("Clipboard: {want}"), "Primary: a link".into()],
            "{said}"
        );
        assert!(
            !said.contains("hunter2") && !said.contains("example.org"),
            "{said}"
        );
    }
}

/// The arguments a process shows in /proc, empty ones dropped.
fn cmdline(pid: u32) -> Vec<String> {
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap();
    raw.split(|&b| b == 0)
        .filter(|a| !a.is_empty())
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect()
}

#[test]
fn the_link_is_off_the_process_list_while_the_picker_waits() {
    let Some(d) = display() else { return };
    let secret = "https://example.org/reset?token=s3cret";

    // --ask stays in the foreground, its arguments hidden.
    let f = Fixture::new();
    let p = Picker::open(&f, &d, &["--ask", secret]);
    assert_eq!(cmdline(p.child.id()), [common::BIN]);
    p.key("Escape");
    assert_eq!(p.wait(), 1);

    // Normal use: whatever started us (xdg-open, waiting with the link on
    // its own command line) gets its answer at once; the picker carries on.
    let f = Fixture::new();
    let mut p = Picker::open_via(&f, &d, &[secret], (640, 200), {
        let mut c = Command::new(common::BIN);
        c.env("BROWSER_PICKER_FOREGROUND", "");
        c
    });
    // The picker is still waiting for a key.
    assert_eq!(common::exit_code(&mut p.child), 0);
    let pid: u32 = xdotool(&d, &["getwindowpid", &p.window]).trim().parse().unwrap();
    assert_ne!(pid, p.child.id(), "the picker should be a detached child");
    assert_eq!(cmdline(pid), [common::BIN]);
    p.key("2");
    assert_eq!(
        f.launched(1),
        [format!("--profile-directory=Profile 2 -- {secret}")]
    );
    assert!(ends(pid), "detached picker didn't exit");
}

/// The colour of one pixel of the picker's client area, as `#rrggbb`.
fn pixel(p: &Picker, x: i32, y: i32) -> String {
    let out = Command::new("import")
        .env("DISPLAY", &p.display)
        .args([
            "-window",
            &p.window,
            "-crop",
            &format!("1x1+{x}+{y}"),
            "-depth",
            "8",
            "txt:-",
        ])
        .output()
        .expect("import (ImageMagick)");
    let out = String::from_utf8_lossy(&out.stdout);
    out.split_whitespace()
        .find(|w| w.starts_with('#') && w.len() == 7)
        .unwrap_or_else(|| panic!("no pixel in {out:?}"))
        .to_lowercase()
}

#[test]
fn appearance_picks_the_palette() {
    let Some(d) = display() else { return };
    if Command::new("import").arg("-version").output().is_err() {
        eprintln!("note: no ImageMagick import; skipping");
        return;
    }
    // `auto` with no session bus (the picker runs with a cleared
    // environment) falls back to light.
    for (appearance, bg) in [("dark", "#242424"), ("light", "#d9d9d9"), ("auto", "#d9d9d9")] {
        let rules = format!("appearance = \"{appearance}\"\n{}", common::FIXTURE_RULES);
        let f = Fixture::with_rules(&rules);
        let p = Picker::open(&f, &d, &[UNMATCHED]);
        // Polled: a capture can land before the first paint.
        let mut seen = String::new();
        let right = wait_until(|| {
            seen = pixel(&p, 2, 2);
            seen == bg
        });
        assert!(right, "window background for {appearance}: {seen}");
        p.key("Escape");
        assert_eq!(p.wait(), 1);
    }
}

#[test]
fn browser_gets_no_stray_descriptors() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    f.set_program(
        "vivaldi",
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$TESTDIR/launched\"\nls -l /proc/self/fd/ > \"$TESTDIR/fds\"\nps -o sid= -p $$ > \"$TESTDIR/sid\"\n",
    );
    let p = Picker::open(&f, &d, &[UNMATCHED]);
    let picker_pid = p.child.id();
    p.key("1");
    assert_eq!(p.wait(), 0);
    let sid: u32 = wait_for(|| {
        let sid = std::fs::read_to_string(f.root().join("sid")).ok()?;
        sid.strip_suffix('\n')?.trim().parse().ok()
    })
    .expect("the browser never ran");
    // Inherited descriptors would show up as sockets (the X connection) or
    // pipes; ls's own are 0-2 and the directory it's reading.
    let fds = std::fs::read_to_string(f.root().join("fds")).unwrap();
    assert!(!fds.contains("socket:") && !fds.contains("pipe:"), "{fds}");
    assert!(
        fds.contains("0 -> /dev/null") && fds.contains("2 -> /dev/null"),
        "{fds}"
    );
    assert_ne!(sid, picker_pid, "should be in a session of its own");
}

// ---- A browser that doesn't start ------------------------------------------------

const RULED_WORK: &str = "https://github.com/example-oss/x?token=s3cret";

/// A rule opens a link without a window. If the browser then fails, there
/// has to be one, or the link would be lost without a word.
#[test]
fn the_picker_shows_when_a_rules_browser_fails() {
    let Some(d) = display() else { return };
    // A bad exit, a signal, and one that can't be run at all. (A crash would
    // do for the second, but the system's crash reporter can take a while over
    // it, and the browser is still there until that's done.)
    for end in ["sleep 0.5; exit 127", "kill -KILL $$", "unrunnable"] {
        let f = Fixture::new();
        let given_up = if end == "unrunnable" {
            f.set_program("vivaldi", "#!/nonexistent/interpreter\n");
            0
        } else {
            f.fail_once(end);
            1
        };
        let mut p = Picker::open_via(&f, &d, &[RULED_WORK], (640, 200), {
            let mut c = Command::new(common::BIN);
            c.env("BROWSER_PICKER_FOREGROUND", "");
            c
        });
        let pid: u32 = xdotool(&d, &["getwindowpid", &p.window]).parse().unwrap();
        assert_eq!(common::exit_code(&mut p.child), 0, "{end}");
        assert_eq!(cmdline(pid), [common::BIN], "{end}");
        let mut want = vec![format!("--profile-directory=Profile 1 -- {RULED_WORK}"); given_up];
        assert_eq!(f.launched(given_up), want, "{end}");
        assert!(f.log().contains("failed 'vivaldi/Work': "), "{end}: {}", f.log());

        // The same link, byte for byte, in another browser.
        f.fail_once("exit 0");
        p.key("2");
        want.push(format!("--profile-directory=Profile 2 -- {RULED_WORK}"));
        assert_eq!(f.launched(given_up + 1), want, "{end}");
        assert!(ends(pid), "{end}: still there");
    }
}

/// What whoever started us sees when a rule matches: we're done, though
/// we're watching the browser. A browser that stays up isn't a failure.
#[test]
fn watching_a_browser_start_keeps_nobody_waiting() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    // The browser's parent is what watches it.
    f.fail_once("echo $PPID $$ >$TESTDIR/pids; exec sleep 60");
    let started = Instant::now();
    // Reads stdout and stderr to their ends, as a script might.
    let out = Command::new(common::BIN)
        .env_clear()
        .env("HOME", f.home())
        .env("PATH", format!("{}:/usr/bin:/bin", f.bin().display()))
        .env("TESTDIR", f.root())
        .env("DISPLAY", &d)
        .arg(RULED_WORK)
        .output()
        .unwrap();
    let took = started.elapsed();
    assert_eq!(out.status.code(), Some(0));
    // It watches for ten seconds.
    assert!(took < Duration::from_secs(9), "kept waiting: {took:?}");

    let pids = wait_for(|| {
        let pids = std::fs::read_to_string(f.root().join("pids")).ok()?;
        pids.strip_suffix('\n').map(String::from)
    });
    let pids = pids.expect("the browser never ran");
    let (watcher, browser) = pids.split_once(' ').unwrap();
    // Its name and state only: without root, little else can be read.
    let runs = |pid: &str, name: &str| {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        stat.contains(&format!(" ({name}) ")) && !stat.contains(") Z ")
    };
    assert!(runs(watcher, "browser-picker"), "not watching");
    let done = wait_until(|| !runs(watcher, "browser-picker"));
    let waited = started.elapsed();
    let still_up = runs(browser, "sleep");
    // SAFETY: a signal to a process this test started.
    unsafe { libc::kill(browser.parse().unwrap(), libc::SIGKILL) };
    assert!(done && still_up, "watched until the browser ended");
    assert!(waited > Duration::from_secs(9), "gave up early");
    assert!(no_window(&d));
}

/// The picker comes back too, with the browser that failed selected and
/// needing nothing it hasn't got; and again if that fails as well.
#[test]
fn the_picker_comes_back_when_the_picked_browser_fails() {
    let Some(d) = display() else { return };
    let rules = common::rules_with(&[("hide", "[]")]);
    for lang in ["en", "ja"] {
        let f = Fixture::with_rules(&format!("language = '{lang}'\n{rules}"));
        add_icon(&f);
        f.fail_once("exit 1");
        let log = f.root().join("strace");
        let Some(mut cmd) = common::strace(&log) else {
            return;
        };
        // No desktop to ask, but it'd try, each time that it asked.
        cmd.args(["-E", "DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/bus"])
            .arg(common::BIN);
        let mut p = Picker::open_via(&f, &d, &["--ask", UNMATCHED], (640, 200), cmd);
        p.key("2");
        p.comes_back();
        std::fs::remove_file(f.root().join("failed")).unwrap();
        p.key("Return");
        p.comes_back();
        p.key("1");
        assert_eq!(p.wait(), 0);
        let open = |profile| format!("--profile-directory=Profile {profile} -- {UNMATCHED}");
        assert_eq!(f.launched(3), [open(2), open(2), open(1)]);
        let late = common::acquired_after_ready(&std::fs::read_to_string(&log).unwrap());
        assert!(
            late.is_empty(),
            "{lang}: acquired after start-up:\n{}",
            late.join("\n")
        );
    }
}

/// Hiding a browser takes it out of the usual list. A rule that names it still
/// means it: whatever brings up the picker, it's there and selected. Otherwise
/// Enter would open the link in a profile it wasn't meant for.
#[test]
fn a_hidden_browser_is_offered_for_a_link_whose_rule_names_it() {
    let Some(d) = display() else { return };
    const LINK: &str = "https://www.reddit.com/r/x";
    let rules = common::rules_with(&[("hide", "[\"vivaldi/Social\"]")]);
    let mistaken = format!("bogus = 1\n{rules}");
    let suggested = "log = true\nhide = ['vivaldi/Social']\n\
                     [[rules]]\nhost = 'www.reddit.com'\nask = true\nsuggest = 'vivaldi/Social'\n";
    let limited = suggested.replace("ask = true", "ask = ['vivaldi/Work', 'vivaldi/Personal']");
    let malformed = [LINK.as_bytes(), b"\xe9"].concat();
    type Case<'a> = (&'a str, &'a str, &'a [&'a [u8]], &'a [&'a str]);
    let cases: [Case; 7] = [
        ("malformed", &rules, &[&malformed], &["ctrl+Return"]),
        (
            "deceptive",
            &rules,
            &[DECEPTIVE.as_bytes()],
            &["F8", "ctrl+Return"],
        ),
        ("--ask", &rules, &[b"--ask", LINK.as_bytes()], &["Return"]),
        ("config mistake", &mistaken, &[LINK.as_bytes()], &["Return"]),
        ("suggested", suggested, &[LINK.as_bytes()], &["Return"]),
        ("suggested, not in ask", &limited, &[LINK.as_bytes()], &["Return"]),
        ("copied", &rules, &[], &["Return"]),
    ];
    let _c = Owner::new(&d, "clipboard", &[], LINK.as_bytes());
    let mut wrong: Vec<String> = Vec::new();
    for (what, rules, args, keys) in cases {
        let f = Fixture::with_rules(rules);
        let p = if what == "copied" {
            open_clipboard(&f, &d, "--from-clipboard")
        } else {
            let args: Vec<&OsStr> = args.iter().map(|a| OsStr::from_bytes(a)).collect();
            Picker::open(&f, &d, &args)
        };
        for k in keys {
            p.key(k);
        }
        assert_eq!(p.wait(), 0, "{what}");
        if !f.log().contains("'vivaldi/Social' (picked") {
            wrong.push(format!("{what}: {}", f.log()));
        }
    }
    assert!(wrong.is_empty(), "opened elsewhere:\n{}", wrong.join(""));

    // It goes last, so the others keep their usual numbers.
    for (key, want) in [("5", "vivaldi/Banking"), ("6", "vivaldi/Social")] {
        let f = Fixture::with_rules(&rules);
        let p = Picker::open(&f, &d, &["--ask", LINK]);
        p.key(key);
        assert_eq!(p.wait(), 0);
        assert!(
            f.log().contains(&format!("'{want}' (picked")),
            "{key}: {}",
            f.log()
        );
    }
}

/// The window goes when something's picked, not once the browser has been
/// watched for ten seconds. (One that starts afresh doesn't end by then.)
#[test]
fn the_window_goes_while_the_browser_starts() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    f.set_program(
        "vivaldi",
        "#!/bin/sh\necho $$ > \"$TESTDIR/launched\"\nexec sleep 60\n",
    );
    let mut p = Picker::open(&f, &d, &["--ask", "https://example.org/"]);
    p.key("Return");
    let browser: i32 = f.launched(1)[0].parse().unwrap();
    let gone = no_window(&d);
    let watching = p.child.try_wait().unwrap().is_none();
    // SAFETY: a signal to a process this test started.
    unsafe { libc::kill(browser, libc::SIGKILL) };
    assert!(gone && watching, "the picker's window stayed while it watched");
}

/// A download tool shows for the links whose rule unhides it, in its place in
/// `order`. The browser that a later rule names is still the one selected.
#[test]
fn a_download_tool_is_offered_where_a_rule_unhides_it() {
    let Some(d) = display() else { return };
    let f = Fixture::with_rules(&format!(
        "order = ['tools', 'vivaldi/Personal', 'vivaldi/Work']\nhide = 'tools'\n{TOOLS}\n\
         [groups]\ntools = ['uget', 'kget']\n\
         [style.'vivaldi/Work']\nkey = 'w'\n[style.kget]\nkey = 'k'\n\
         [[rules]]\nurl = '*://*/*.pdf'\nunhide = 'tools'\ncontinue = true\n\
         [[rules]]\nhost = 'work.example'\ntarget = 'vivaldi/Work'\n"
    ));
    // Both, as the picker also finds what's really installed here.
    f.add_browser("uget-gtk");
    f.add_browser("kget");
    let work = "https://Work.Example/a%2Fb.pdf";
    let other = "https://other.example/a.pdf";
    let page = "https://other.example/a";
    let mut want = Vec::new();
    for (link, key, opens) in [
        (work, "Return", "--profile-directory=Profile 1 --"),
        (work, "1", "uget-gtk: --"),
        (work, "2", "kget: --"),
        (work, "3", "--profile-directory=Default --"),
        (work, "u", "uget-gtk: --"),
        (work, "k", "kget: --"),
        // Nothing else is suggested, so the top one is selected.
        (other, "Return", "uget-gtk: --"),
        (other, "w", "--profile-directory=Profile 1 --"),
        // Not a PDF: the tools aren't there, and the numbers are the usual ones.
        (page, "1", "--profile-directory=Default --"),
    ] {
        let p = Picker::open(&f, &d, &[link]);
        p.key(key);
        assert_eq!(p.wait(), 0, "{key} for {link}");
        want.push(format!("{opens} {link}"));
        assert_eq!(f.launched(want.len()), want, "{key} for {link}");
    }
}

/// A link that a tool can't take as it is: the picker says so and offers the
/// rest, and once it's cleaned up the tool gets it.
#[test]
fn a_tool_that_cannot_take_a_link_brings_the_picker_back() {
    let Some(d) = display() else { return };
    let rules = "order = ['mine', 'vivaldi/Personal']\n[tools.mine]\ncmdline = ['mine', '-']\n\
                 urls_on_stdin = true\n[[rules]]\nhost = 'a.example'\ntarget = 'mine'\n";
    let link = "https://a.example/x\ny";
    let start = || {
        let f = Fixture::with_rules(rules);
        f.set_program(
            "mine",
            "#!/bin/sh\nwhile read -r l; do printf 'mine: %s\\n' \"$l\" >> \"$TESTDIR/launched\"; done\n",
        );
        // The rule names the tool, but it can't have this one.
        let p = Picker::open(&f, &d, &[link]);
        (f, p)
    };
    let (f, p) = start();
    p.key("ctrl+k");
    p.key("Return");
    assert_eq!(p.wait(), 0);
    assert_eq!(f.launched(1), ["mine: https://a.example/xy"]);

    let (f, mut p) = start();
    p.key("Return");
    p.comes_back();
    p.key("2");
    assert_eq!(p.wait(), 0);
    let got = f.launched(2).join("\n");
    assert_eq!(got, format!("--profile-directory=Default -- {link}"));
}

/// The browser that a rule names is there each time the picker comes back,
/// though it's hidden and another one was tried since.
#[test]
fn a_hidden_browser_is_still_offered_after_others_fail() {
    let Some(d) = display() else { return };
    const LINK: &str = "https://www.reddit.com/r/x";
    let f = Fixture::with_rules(&common::rules_with(&[("hide", "[\"vivaldi/Social\"]")]));
    let fails_again = || std::fs::remove_file(f.root().join("failed")).unwrap();
    f.fail_once("exit 1");
    // The rule opens it, and that fails.
    let mut p = Picker::open(&f, &d, &[LINK]);
    fails_again();
    p.key("Return");
    p.comes_back();
    fails_again();
    p.key("1");
    p.comes_back();
    fails_again();
    // The one that just failed is selected.
    p.key("Return");
    p.comes_back();
    p.key("6");
    assert_eq!(p.wait(), 0);
    let open = |profile| format!("--profile-directory=Profile {profile} -- {LINK}");
    assert_eq!(f.launched(5), [open(10), open(10), open(1), open(1), open(10)]);
}

/// The clipboard isn't read again: something else may be there by now.
#[test]
fn a_copied_link_is_kept_when_its_browser_fails() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    f.fail_once("sleep 0.5; exit 1"); // time to copy something else
    let c = Owner::new(&d, "clipboard", &[], RULED.as_bytes());
    let mut p = open_clipboard(&f, &d, "--from-clipboard");
    p.key("Return");
    drop(c);
    let _other = Owner::new(&d, "clipboard", &[], b"https://example.org/other");
    p.comes_back();
    p.key("Return");
    assert_eq!(p.wait(), 0);
    let open = format!("--profile-directory=Profile 1 -- {RULED}");
    assert_eq!(f.launched(2), [open.clone(), open]);
}

// ---- Clean-ups ----------------------------------------------------------------

/// A bad byte in the address, another in the query, a space at the end.
const MALFORMED: &[u8] = b"https://example.org/caf\xe9?q=\xff&utm_source=x ";

fn malformed() -> OsString {
    OsString::from_vec(MALFORMED.to_vec())
}

#[test]
fn a_malformed_link_opens_untouched_only_on_ctrl_enter() {
    let Some(d) = display() else { return };
    // The ordinary ways to open it don't, but do select.
    for keys in [&["1"][..], &["w"], &["Return"], &["2", "2", "Return", "Up"]] {
        let f = Fixture::new();
        f.record_arg();
        let mut p = Picker::open(&f, &d, &[malformed()]);
        for k in keys {
            p.key(k);
        }
        assert!(p.waiting(), "{keys:?} opened a malformed link");
        p.key("ctrl+Return");
        assert_eq!(p.wait(), 0);
        assert_eq!(f.arg().as_deref(), Some(MALFORMED), "{keys:?}");
    }

    // It opens in the row chosen before.
    let f = Fixture::new();
    let mut p = Picker::open(&f, &d, &[malformed()]);
    p.key("2");
    assert!(p.waiting());
    p.key("ctrl+Return");
    assert_eq!(p.wait(), 0);
    let line = &f.launched(1)[0];
    assert!(line.starts_with("--profile-directory=Profile 2 -- "), "{line}");
}

#[test]
fn a_rule_does_not_open_a_malformed_link_without_asking() {
    let Some(d) = display() else { return };
    const LINK: &[u8] = b"https://www.reddit.com/caf\xe9";
    // The rule's browser is selected, so confirming or cleaning up is all
    // there is to do. The ordinary key doesn't open it.
    for (keys, want) in [
        (["Return", "ctrl+Return"], LINK),
        (["ctrl+k", "Return"], b"https://www.reddit.com/caf%E9"),
    ] {
        let f = Fixture::new();
        f.record_arg();
        let mut p = Picker::open(&f, &d, &[OsString::from_vec(LINK.to_vec())]);
        p.key(keys[0]);
        assert!(p.waiting(), "{keys:?}: opened on the first key");
        p.key(keys[1]);
        assert_eq!(p.wait(), 0);
        assert_eq!(f.arg().as_deref(), Some(want), "{keys:?}");
        assert!(f.log().contains("'vivaldi/Social' (picked"), "{}", f.log());
    }
}

#[test]
fn clean_ups_change_what_is_opened() {
    let Some(d) = display() else { return };
    let tidy = "https://example.org/caf%E9?q=%FF&utm_source=x";
    let replaced = "https://example.org/caf\u{fffd}?q=\u{fffd}";
    // The list is: escape, replace, trim, tracking tags.
    let cases: [(&[&str], &str); 5] = [
        (&["ctrl+k", "1"], tidy),
        (&["ctrl+i", "1", "3", "Return", "1"], tidy),
        // Escape goes back from the list, rather than cancelling. Escaping
        // and replacing exclude each other.
        (&["ctrl+i", "1", "2", "3", "4", "Escape", "Return"], replaced),
        (
            &[
                "ctrl+i", "Down", "space", "End", "space", "Up", "space", "ctrl+i", "w",
            ],
            replaced,
        ),
        // The choice survives being switched off and on.
        (
            &["ctrl+i", "2", "3", "4", "Return", "ctrl+k", "ctrl+k", "1"],
            replaced,
        ),
    ];
    for (keys, want) in cases {
        let f = Fixture::new();
        f.record_arg();
        let p = Picker::open(&f, &d, &[malformed()]);
        for k in keys {
            p.key(k);
        }
        assert_eq!(p.wait(), 0, "{keys:?}");
        assert_eq!(
            f.arg().map(|a| String::from_utf8(a).unwrap()).as_deref(),
            Some(want),
            "{keys:?}"
        );
        assert!(f.log().contains("(picked, link cleaned up) ["), "{}", f.log());
    }

    // Undone, or only half cleaned, it's malformed again.
    for keys in [&["ctrl+k", "ctrl+k", "1"][..], &["ctrl+i", "3", "Return", "1"]] {
        let f = Fixture::new();
        let mut p = Picker::open(&f, &d, &[malformed()]);
        for k in keys {
            p.key(k);
        }
        assert!(p.waiting(), "{keys:?} opened a malformed link");
        p.key("Escape");
        assert_eq!(p.wait(), 1);
    }
}

#[test]
fn a_sound_link_with_tracking_tags_opens_as_it_is() {
    let Some(d) = display() else { return };
    let link = "https://example.org/a?utm_source=x&id=1";
    for (keys, want) in [
        (&["1"][..], link),
        // The one-key clean-up leaves the tags: that has to be ticked.
        (&["ctrl+k", "1"], link),
        (&["ctrl+i", "1", "Return", "1"], "https://example.org/a?id=1"),
    ] {
        let f = Fixture::new();
        f.record_arg();
        let p = Picker::open(&f, &d, &[link]);
        for k in keys {
            p.key(k);
        }
        assert_eq!(p.wait(), 0);
        assert_eq!(f.arg().unwrap(), want.as_bytes(), "{keys:?}");
    }
}

/// The window's pixels, to find things in it by their colour: where they are
/// depends on the font.
struct Shot {
    width: usize,
    pixels: Vec<[u8; 3]>,
}

impl Shot {
    /// Waits until the window looks as it should: until `find` finds what it
    /// looks for. Returns that.
    fn find<T>(p: &Picker, what: &str, find: impl Fn(&Shot) -> Option<T>) -> T {
        let mut last = Vec::new();
        wait_for(|| {
            let shot = Shot::take(p);
            // Twice the same, or it may be half drawn.
            let settled = shot.pixels == last;
            let whole = shot.pixels.len() == shot.width * p.geometry().3 as usize;
            let found = (settled && whole).then(|| find(&shot)).flatten();
            last = shot.pixels;
            found
        })
        .unwrap_or_else(|| panic!("{what}"))
    }

    fn take(p: &Picker) -> Shot {
        let out = Command::new("import")
            .env("DISPLAY", &p.display)
            .args(["-window", &p.window, "-depth", "8", "rgb:-"])
            .output()
            .expect("import (ImageMagick)");
        Shot {
            width: p.geometry().2 as usize,
            pixels: out.stdout.as_chunks().0.to_vec(),
        }
    }

    /// The left end, y and length of each horizontal line of `colour` at
    /// least `min` long, from the top.
    fn lines(&self, colour: [u8; 3], min: usize) -> Vec<(i32, i32, i32)> {
        let mut found = Vec::new();
        for (y, row) in self.pixels.chunks_exact(self.width).enumerate() {
            let mut x = 0;
            for run in row.chunk_by(|a, b| a == b) {
                if run[0] == colour && run.len() >= min {
                    found.push((x, y as i32, run.len() as i32));
                }
                x += run.len() as i32;
            }
        }
        found
    }

    /// The middle of each button, in order. (Each has a top and a bottom.)
    fn buttons(&self) -> Vec<(i32, i32)> {
        let edges = self.lines([0x59, 0x59, 0x59], 60);
        let bottom = |&(x, y, w): &(i32, i32, i32)| {
            let below = |e: &&(i32, i32, i32)| (e.0, e.2) == (x, w) && (10..40).contains(&(e.1 - y));
            edges.iter().find(below).map(|e| (x + w / 2, (y + e.1) / 2))
        };
        edges.iter().filter_map(bottom).collect()
    }

    /// The middle of the selected row, from its frame.
    fn selected_row(&self) -> Option<(i32, i32)> {
        let frame = self.lines([0x20, 0x20, 0x20], 200);
        let (first, last) = (frame.first()?, frame.last()?);
        Some((first.0 + first.2 / 2, (first.1 + last.1) / 2))
    }

    /// The buttons, if there are `N`.
    fn just<const N: usize>(&self) -> Option<[(i32, i32); N]> {
        self.buttons().try_into().ok()
    }
}

#[test]
fn clean_up_buttons_work_with_the_mouse() {
    let Some(d) = display() else { return };
    let open = || {
        let f = Fixture::new();
        f.record_arg();
        let p = Picker::open(&f, &d, &[malformed()]);
        (f, p)
    };
    let (f, mut p) = open();
    let row = Shot::find(&p, "no selected row", Shot::selected_row);
    p.click(row, 1);
    // The warning has grown by a line that says so.
    let buttons = Shot::find(&p, "it didn't say why, over three buttons", |s| {
        s.just::<3>()
            .filter(|_| s.selected_row().is_some_and(|r| r.1 > row.1))
    });
    assert!(p.waiting(), "a click opened a malformed link");
    let [clean_up, _look_closer, _open] = buttons;
    p.click(clean_up, 1);
    // Its warning goes.
    let row = Shot::find(&p, "it wasn't cleaned up", |s| {
        s.selected_row().filter(|_| s.just::<3>().is_none())
    });
    p.click(row, 1);
    assert_eq!(p.wait(), 0);
    assert_eq!(f.arg().unwrap(), b"https://example.org/caf%E9?q=%FF&utm_source=x");

    let (f, p) = open();
    let [_, _, open_as_it_is] = Shot::find(&p, "no three buttons", Shot::just);
    p.click(open_as_it_is, 1);
    assert_eq!(p.wait(), 0);
    assert_eq!(f.arg().as_deref(), Some(MALFORMED));

    // A click on the warning's text opens the list; Escape only closes that.
    let (_f, mut p) = open();
    let warning = |s: &Shot| s.lines([0xa0, 0x00, 0x1c], 200).first().copied();
    let (x, top, _) = Shot::find(&p, "no warning", warning);
    let before = p.geometry();
    p.click((x + 30, top + 12), 1);
    p.geometry_when("the list of clean-ups didn't open", |g| g != before);
    p.key("Escape");
    assert!(p.waiting(), "the list of clean-ups wasn't open");
    p.key("Escape");
    assert_eq!(p.wait(), 1);
}

#[test]
fn a_cleaned_up_link_is_what_ctrl_c_copies() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let p = Picker::open(&f, &d, &[malformed()]);
    p.key("ctrl+k");
    p.key("ctrl+c");
    p.check_copied(b"https://example.org/caf%E9?q=%FF&utm_source=x");
}

#[test]
fn the_window_stays_on_the_screen_as_it_grows() {
    // On a display without a window manager: openbox would put it right.
    if display().is_none() {
        return;
    }
    let x = Xvfb::start();
    let d = x.display.clone();
    let screen = xdotool(&d, &["getdisplaygeometry"]);
    let sh: i32 = screen.split_whitespace().nth(1).unwrap().parse().unwrap();
    let f = Fixture::with_rules("[[rules]]\nhost = \"example.org\"\nask = [\"vivaldi/Work\"]\n");
    let p = Picker::open_with_pointer(&f, &d, &[malformed()], (640, sh - 5));
    let before = p.geometry();
    p.key("ctrl+i");
    let after = p.geometry_when("it didn't grow", |g| g.3 > before.3 + 50);
    assert!(after.1 + after.3 <= sh, "off the bottom: {after:?} on {sh}");
    p.key("Escape");
    p.key("Escape");
    assert_eq!(p.wait(), 1);
}

// ---- The safety cover ---------------------------------------------------------

/// Reddit's, so its rule would open it in Social (Profile 10), if it weren't
/// for the name.
const DECEPTIVE: &str = "https://example.org@www.reddit.com/%41?x";

/// Shows each state of the cover, and opens the link in Work.
const COVER_TOUR: [&str; 9] = [
    "Return",
    "ctrl+l",
    "F8",
    "F8",
    "ctrl+Return",
    "F8",
    "Return",
    "w",
    "ctrl+Return",
];

#[test]
fn a_deceptive_link_opens_only_from_under_the_cover() {
    let Some(d) = display() else { return };
    let both: Vec<u8> = [DECEPTIVE.as_bytes(), b"\xe9"].concat();
    let sound = DECEPTIVE.as_bytes();
    let cleaned: Vec<u8> = [sound, b"%E9"].concat();
    // A link, keys that must open nothing, those that then open it, what the
    // browser gets, and which profile.
    type Keys = &'static [&'static str];
    type Case<'a> = (&'a [u8], Keys, Keys, &'a [u8], u32);
    let cases: [Case; 9] = [
        (sound, &["Return", "KP_Enter"], &["F8", "ctrl+Return"], sound, 10),
        // However often.
        (
            sound,
            &["ctrl+Return", "ctrl+Return"],
            &["F8", "ctrl+Return"],
            sound,
            10,
        ),
        // The usual keys still select, with the cover shut or lifted.
        (sound, &["2", "w", "2"], &["F8", "ctrl+Return"], sound, 2),
        (sound, &["F8", "Return", "2", "w"], &["ctrl+Return"], sound, 1),
        (sound, &["F8", "Home", "Down"], &["ctrl+Return"], sound, 2),
        // The key that lifts it shuts it, and so does Escape.
        (
            sound,
            &["F8", "F8", "ctrl+Return"],
            &["F8", "ctrl+Return"],
            sound,
            10,
        ),
        (
            sound,
            &["F8", "Escape", "ctrl+Return"],
            &["F8", "ctrl+Return"],
            sound,
            10,
        ),
        // The one cover does for a malformed link too.
        (
            &both,
            &["ctrl+Return", "F8", "Return"],
            &["ctrl+Return"],
            &both,
            10,
        ),
        // It was lifted for the link as it was.
        (
            &both,
            &["F8", "ctrl+k", "ctrl+Return", "Return"],
            &["F8", "ctrl+Return"],
            &cleaned,
            10,
        ),
    ];
    for (link, shut, open, want, profile) in cases {
        let f = Fixture::new();
        f.record_arg();
        let link = OsString::from_vec(link.to_vec());
        let mut p = Picker::open(&f, &d, &[&link]);
        for k in shut {
            p.key(k);
            assert!(p.waiting(), "{k} in {shut:?} opened it, or closed the window");
        }
        for k in open {
            p.key(k);
        }
        assert_eq!(p.wait(), 0, "{shut:?} {open:?}");
        assert_eq!(f.arg().unwrap(), want, "{shut:?} {open:?}");
        let log = f.log();
        let name = match profile {
            1 => "vivaldi/Work",
            2 => "vivaldi/Consulting",
            _ => "vivaldi/Social",
        };
        assert!(log.contains(&format!("'{name}' (picked")), "{shut:?}: {log}");
    }

    // Escape cancels once the cover's shut.
    for keys in [&["Escape"][..], &["F8", "Escape", "Escape"]] {
        let f = Fixture::new();
        let p = Picker::open(&f, &d, &[DECEPTIVE]);
        for k in keys {
            p.key(k);
        }
        assert_eq!(p.wait(), 1);
        assert!(f.launched(0).is_empty());
    }
}

/// Long enough that the next click isn't taken for the second of a double one.
const NOT_DOUBLE: Duration = Duration::from_millis(600);

#[test]
fn the_cover_works_with_the_mouse() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    f.record_arg();
    let mut p = Picker::open(&f, &d, &[DECEPTIVE]);
    let row = Shot::find(&p, "no selected row", Shot::selected_row);
    p.click(row, 2);
    let [lift] = Shot::find(&p, "it didn't say why, over just the cover's button", |s| {
        s.just().filter(|_| s.selected_row().is_some_and(|r| r.1 > row.1))
    });
    assert!(p.waiting(), "a double click on its row opened it");
    // The second click mustn't open it, or shut the cover again.
    p.click(lift, 2);
    let [shut, _] = Shot::find(&p, "no buttons to shut it and to open", Shot::just);
    assert!(p.waiting(), "a double click on the cover opened it");
    std::thread::sleep(NOT_DOUBLE);
    p.click(shut, 1);
    let [lift] = Shot::find(&p, "it didn't shut", Shot::just);
    std::thread::sleep(NOT_DOUBLE);
    p.click(lift, 1);
    let [_, open] = Shot::find(&p, "it didn't lift again", Shot::just);
    // Crossing the rows on the way to the button leaves the browser alone.
    let g = p.geometry();
    for up in [30, 90, 150] {
        let (x, y) = ((g.0 + open.0).to_string(), (g.1 + g.3 - up).to_string());
        xdotool(&d, &["mousemove", &x, &y]);
    }
    assert!(p.waiting());
    std::thread::sleep(NOT_DOUBLE);
    p.click(open, 1);
    assert_eq!(p.wait(), 0);
    assert_eq!(f.arg().unwrap(), DECEPTIVE.as_bytes());
    assert!(f.log().contains("'vivaldi/Social' (picked"), "{}", f.log());
}

#[test]
fn a_rule_can_bypass_the_cover_and_a_key_can_be_chosen_for_it() {
    let Some(d) = display() else { return };
    let rules = "log = true\n[keys]\nlift_cover = 'ctrl+o'\n\
                 [[rules]]\nhost = 'www.reddit.com'\ntarget = 'vivaldi/Work'\n";
    let f = Fixture::with_rules(rules);
    let mut p = Picker::open(&f, &d, &[DECEPTIVE]);
    p.key("F8");
    p.key("ctrl+Return");
    assert!(p.waiting(), "F8 still lifts it");
    p.key("ctrl+o");
    p.key("ctrl+Return");
    assert_eq!(p.wait(), 0);
    assert_eq!(f.launched(1).len(), 1);

    let f = Fixture::with_rules(&format!("{rules}safety_bypass = 'user-name'\n"));
    assert!(f.run_env(&[DECEPTIVE], &[("DISPLAY", &d)]).status.success());
    assert_eq!(
        f.launched(1),
        [format!("--profile-directory=Profile 1 -- {DECEPTIVE}")]
    );
}

// ---- A window manager that's slow to map windows ------------------------------

mod slow_wm {
    use std::os::raw::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    #[link(name = "X11")]
    unsafe extern "C" {
        fn XOpenDisplay(name: *const c_char) -> *mut c_void;
        fn XCloseDisplay(d: *mut c_void) -> c_int;
        fn XDefaultRootWindow(d: *mut c_void) -> c_ulong;
        fn XSelectInput(d: *mut c_void, w: c_ulong, mask: c_long) -> c_int;
        fn XSync(d: *mut c_void, discard: c_int) -> c_int;
        fn XPending(d: *mut c_void) -> c_int;
        fn XNextEvent(d: *mut c_void, ev: *mut XEvent) -> c_int;
        fn XMapWindow(d: *mut c_void, w: c_ulong) -> c_int;
        fn XConfigureWindow(d: *mut c_void, w: c_ulong, mask: c_uint, changes: *mut XWindowChanges) -> c_int;
        fn XFlush(d: *mut c_void) -> c_int;
    }

    /// The parts of `XMapRequestEvent` and `XConfigureRequestEvent` used here,
    /// padded to the size of an `XEvent`.
    #[repr(C)]
    struct XEvent {
        type_: c_int,
        serial: c_ulong,
        send_event: c_int,
        display: *mut c_void,
        parent: c_ulong,
        window: c_ulong,
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        border_width: c_int,
        above: c_ulong,
        detail: c_int,
        value_mask: c_ulong,
        _pad: [c_long; 12],
    }

    #[repr(C)]
    struct XWindowChanges {
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        border_width: c_int,
        sibling: c_ulong,
        stack_mode: c_int,
    }

    /// Runs until dropped: maps each window `delay` after it asks.
    pub struct SlowWm {
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl SlowWm {
        pub fn start(display: &str, delay: Duration) -> SlowWm {
            let name = std::ffi::CString::new(display).unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let (ready_tx, ready_rx) = std::sync::mpsc::channel();
            let stop2 = stop.clone();
            let thread = std::thread::spawn(move || unsafe {
                let d = XOpenDisplay(name.as_ptr());
                assert!(!d.is_null(), "slow WM can't open the display");
                // SubstructureRedirect | SubstructureNotify
                XSelectInput(d, XDefaultRootWindow(d), (1 << 20) | (1 << 19));
                XSync(d, 0);
                ready_tx.send(()).unwrap();
                while !stop2.load(Ordering::Relaxed) {
                    while XPending(d) > 0 {
                        let mut ev: XEvent = std::mem::zeroed();
                        XNextEvent(d, &mut ev);
                        match ev.type_ {
                            20 /* MapRequest */ => {
                                std::thread::sleep(delay);
                                XMapWindow(d, ev.window);
                            }
                            23 /* ConfigureRequest */ => {
                                let mut c = XWindowChanges {
                                    x: ev.x,
                                    y: ev.y,
                                    width: ev.width,
                                    height: ev.height,
                                    border_width: ev.border_width,
                                    sibling: ev.above,
                                    stack_mode: ev.detail,
                                };
                                XConfigureWindow(d, ev.window, ev.value_mask as c_uint, &mut c);
                            }
                            _ => {}
                        }
                        XFlush(d);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                XCloseDisplay(d);
            });
            ready_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("slow WM didn't start");
            SlowWm {
                stop,
                thread: Some(thread),
            }
        }
    }

    impl Drop for SlowWm {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

/// An Xvfb of the test's own, killed when dropped.
struct Xvfb {
    child: Child,
    display: String,
}

impl Xvfb {
    fn start() -> Xvfb {
        let mut child = Command::new("Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1024x768x24",
                "-nolisten",
                "tcp",
                // Or it restarts itself when its last client leaves, and
                // may turn the next one away meanwhile.
                "-noreset",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb");
        let mut line = String::new();
        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(child.stdout.take().unwrap()),
            &mut line,
        )
        .unwrap();
        let n: u32 = line.trim().parse().expect("Xvfb display number");
        Xvfb {
            child,
            display: format!(":{n}"),
        }
    }
}

impl Drop for Xvfb {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn focus_waits_for_a_slow_window_manager() {
    // A window manager that maps windows well after the picker's first
    // attempt at focus. Focusing an unmapped window is a BadMatch error,
    // printed on stderr (which `wait` rejects), and the focus is lost.
    if display().is_none() {
        return;
    }
    let x = Xvfb::start();
    let _wm = slow_wm::SlowWm::start(&x.display, Duration::from_millis(200));
    let f = Fixture::new();
    let p = Picker::open(&f, &x.display, &[UNMATCHED]); // waits for the focus
    p.key("Escape");
    assert_eq!(p.wait(), 1);
}

#[test]
fn ctrl_l_shows_the_hidden_query() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    // Long enough to wrap over several lines when shown whole.
    let url = format!("https://unmatched.example.net/sign-in?token={}", "x".repeat(200));
    let p = Picker::open(&f, &d, &[&url]);
    let hidden = p.geometry().3;
    p.key("ctrl+l");
    p.geometry_when("the whole link should wrap", |g| g.3 > hidden + 20);
    p.key("ctrl+l");
    p.geometry_when("a second Ctrl+L hides it again", |g| g.3 == hidden);
    p.key("Escape");
    assert_eq!(p.wait(), 1);
}

/// Keys of the user's own, a default taken over by another action, and one
/// taken away.
#[test]
fn keys_from_the_config() {
    let Some(d) = display() else { return };
    let rules = |keys: &str| format!("{}\n[keys]\n{keys}\n", common::FIXTURE_RULES);
    let config =
        rules("copy = ['f2', 'ctrl+y']\ndown = 'j'\nup = 'shift+j'\nshow_link = 'ctrl+c'\ncancel = 'q'");
    let f = Fixture::with_rules(&config);

    // Ctrl+C shows the link now, which leaves the window open.
    let mut p = Picker::open(&f, &d, &[UNMATCHED]);
    p.key("ctrl+c");
    assert!(p.waiting(), "Ctrl+C still copies");
    p.key("ctrl+y");
    p.check_copied(UNMATCHED.as_bytes());

    // Down twice and up once is the second row.
    let p = Picker::open(&f, &d, &[UNMATCHED]);
    for k in ["j", "j", "shift+j", "Return"] {
        p.key(k);
    }
    assert_eq!(p.wait(), 0);
    let p = Picker::open(&f, &d, &[UNMATCHED]);
    p.key("2");
    assert_eq!(p.wait(), 0);
    let l = f.launched(2);
    assert_eq!(l[0], l[1]);

    for k in ["q", "Escape"] {
        let p = Picker::open(&f, &d, &[UNMATCHED]);
        p.key(k);
        assert_eq!(p.wait(), 1, "{k}");
    }
}

/// The display's keyboard layout, put back to US when dropped.
struct Layout<'a>(&'a str);

impl Layout<'_> {
    fn set(&self, layout: &str) {
        let ok = Command::new("setxkbmap")
            .args(["-display", self.0, layout])
            .status()
            .expect("setxkbmap (package x11-xkb-utils)");
        assert!(ok.success(), "setxkbmap {layout}");
    }
}

impl Drop for Layout<'_> {
    fn drop(&mut self) {
        self.set("us");
    }
}

/// Keys pressed by place, as X11 key codes: 54 is C on a US keyboard, 25 W,
/// and 11 the number 2.
#[test]
fn keys_on_other_keyboard_layouts() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    let layout = Layout(&d);
    for l in ["ru", "gr"] {
        layout.set(l);
        let p = Picker::open(&f, &d, &[UNMATCHED]);
        xdotool(&d, &["keydown", "37", "key", "54", "keyup", "37"]);
        p.check_copied(UNMATCHED.as_bytes());
    }
    let work = format!("--profile-directory=Profile 1 -- {UNMATCHED}");
    let mut n = 0;
    for (l, code) in [("ru", "25"), ("us", "25")] {
        layout.set(l);
        let p = Picker::open(&f, &d, &[UNMATCHED]);
        p.key(code);
        assert_eq!(p.wait(), 0);
        n += 1;
        assert_eq!(f.launched(n)[n - 1], work, "{l}");
    }
    layout.set("us");
    let p = Picker::open(&f, &d, &[UNMATCHED]);
    p.key("2");
    assert_eq!(p.wait(), 0);
    layout.set("fr");
    let p = Picker::open(&f, &d, &[UNMATCHED]);
    p.key("11");
    assert_eq!(p.wait(), 0);
    let l = f.launched(n + 2);
    assert_eq!(l[n], l[n + 1], "the 2 key on a French keyboard");
    // Dvorak has a comma in W's place, which is no letter of ours.
    layout.set("us(dvorak)");
    let mut p = Picker::open(&f, &d, &[UNMATCHED]);
    p.key("25");
    assert!(p.waiting(), "a Dvorak comma opened Work");
    p.key("Escape");
    assert_eq!(p.wait(), 1);
}
