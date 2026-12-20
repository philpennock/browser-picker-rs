//! The picker window, driven with xdotool. Opt-in: set
//! `BROWSER_PICKER_GUI_DISPLAY` to an X display that's safe to type into,
//! such as an Xvfb with a window manager:
//!
//! ```sh
//! Xvfb :99 -screen 0 1280x800x24 & DISPLAY=:99 openbox &
//! BROWSER_PICKER_GUI_DISPLAY=:99 cargo test --test gui -- --test-threads=1
//! ```
//!
//! Needs `xdotool`; the clipboard test also needs `xclip`.

mod common;
use common::Fixture;

use std::process::{Child, Command, Stdio};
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

struct Picker {
    child: Child,
    display: String,
    window: String,
}

impl Picker {
    fn open(f: &Fixture, display: &str, args: &[&str]) -> Picker {
        Self::open_with_pointer(f, display, args, (640, 200))
    }

    fn open_with_pointer(f: &Fixture, display: &str, args: &[&str], pointer: (i32, i32)) -> Picker {
        xdotool(
            display,
            &["mousemove", &pointer.0.to_string(), &pointer.1.to_string()],
        );
        let child = Command::new(common::BIN)
            .env_clear()
            .env("HOME", f.home())
            .env("PATH", format!("{}:/usr/bin:/bin", f.bin().display()))
            .env("TESTDIR", f.root())
            .env("DISPLAY", display)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let window = loop {
            let w = xdotool(display, &["search", "--onlyvisible", "--name", "^Open link with"]);
            if let Some(id) = w.lines().last().filter(|l| !l.is_empty()) {
                break id.to_string();
            }
            assert!(Instant::now() < deadline, "picker window never appeared");
            std::thread::sleep(Duration::from_millis(20));
        };
        // Let it take focus (it asks for it 30 ms after mapping).
        std::thread::sleep(Duration::from_millis(150));
        Picker {
            child,
            display: display.to_string(),
            window,
        }
    }

    fn key(&self, k: &str) {
        xdotool(&self.display, &["key", "--clearmodifiers", k]);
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

    /// Exit code, waiting up to 5 s.
    fn wait(mut self) -> i32 {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(s) = self.child.try_wait().unwrap() {
                return s.code().unwrap_or(-1);
            }
            if Instant::now() > deadline {
                let _ = self.child.kill();
                panic!("picker didn't exit");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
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

/// Root y of the centre of row `n` counting back from the last (0 = last),
/// from the window's geometry: below the rows are a 2 px gap, 8 px, the
/// one-line hint (~17 px) and 10 px of padding; rows are 40 px plus 2 px
/// above and below.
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
    std::thread::sleep(Duration::from_millis(50));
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

#[test]
fn ctrl_c_copies_and_closes() {
    let Some(d) = display() else { return };
    if Command::new("xclip").arg("-version").output().is_err() {
        eprintln!("note: no xclip; skipping");
        return;
    }
    let f = Fixture::new();
    let p = Picker::open(&f, &d, &[UNMATCHED, "https://example.org/two"]);
    xdotool(&d, &["key", "ctrl+c"]);
    assert_eq!(p.wait(), 1);
    assert!(f.launched(0).is_empty());
    let out = Command::new("xclip")
        .env("DISPLAY", &d)
        .args(["-selection", "clipboard", "-o"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("{UNMATCHED}\nhttps://example.org/two")
    );
}

#[test]
fn browser_gets_no_stray_descriptors() {
    let Some(d) = display() else { return };
    let f = Fixture::new();
    std::fs::write(
        f.bin().join("vivaldi"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$TESTDIR/launched\"\nls -l /proc/self/fd/ > \"$TESTDIR/fds\"\nps -o sid= -p $$ > \"$TESTDIR/sid\"\n",
    )
    .unwrap();
    let p = Picker::open(&f, &d, &[UNMATCHED]);
    let picker_pid = p.child.id();
    p.key("1");
    assert_eq!(p.wait(), 0);
    f.launched(1);
    std::thread::sleep(Duration::from_millis(100));
    // Inherited descriptors would show up as sockets (the X connection) or
    // pipes; ls's own are 0-2 and the directory it's reading.
    let fds = std::fs::read_to_string(f.root().join("fds")).unwrap();
    assert!(!fds.contains("socket:") && !fds.contains("pipe:"), "{fds}");
    assert!(
        fds.contains("0 -> /dev/null") && fds.contains("2 -> /dev/null"),
        "{fds}"
    );
    let sid: u32 = std::fs::read_to_string(f.root().join("sid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_ne!(sid, picker_pid, "should be in a session of its own");
}
