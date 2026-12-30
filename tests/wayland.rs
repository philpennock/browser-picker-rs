//! Native Wayland, each test in a headless sway of its own. Opt-in: needs
//! `sway` and `wl-copy`, the default build (with the `wayland` feature), and
//! `BROWSER_PICKER_SWAY_TESTS=1`:
//!
//! ```sh
//! BROWSER_PICKER_SWAY_TESTS=1 cargo test --test wayland
//! ```
//!
//! The browser is a stand-in: `activation_probe` (an ignored test in this
//! file, run by the others) shows a window on another workspace and presents
//! whatever token the fake browser was started with, as a running browser
//! does when asked to open a link.

#![cfg(feature = "wayland")]

mod common;
mod keyboard;
use common::{Fixture, exit_code, link_of, wait_for, wait_until};

#[allow(dead_code)]
#[path = "../src/activation.rs"]
mod activation;
#[allow(dead_code)]
#[path = "../src/wayland.rs"]
mod wayland;

use keyboard::Keyboard;
use std::cell::RefCell;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Sway {
    child: Child,
    runtime: tempfile::TempDir,
    display: String,
    ipc: PathBuf,
    keyboard: Option<RefCell<Keyboard>>,
}

impl Sway {
    fn start() -> Option<Sway> {
        let mut sway = Sway::without_keyboard()?;
        let keyboard = Keyboard::new(&sway.runtime.path().join(&sway.display), "us");
        sway.keyboard = Some(RefCell::new(keyboard));
        Some(sway)
    }

    /// Without one no window gets the focus.
    fn without_keyboard() -> Option<Sway> {
        if std::env::var_os("BROWSER_PICKER_SWAY_TESTS").is_none_or(|v| v.is_empty()) {
            eprintln!("note: BROWSER_PICKER_SWAY_TESTS not set; skipping Wayland tests");
            return None;
        }
        let runtime = tempfile::tempdir().unwrap();
        std::fs::set_permissions(runtime.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let config = runtime.path().join("sway.conf");
        // Switch to a window that presents a valid token: sway's default
        // only marks it urgent.
        std::fs::write(
            &config,
            "output HEADLESS-1 resolution 1280x800\nxwayland disable\nfocus_on_window_activation focus\n",
        )
        .unwrap();
        let child = Command::new("sway")
            .arg("-c")
            .arg(&config)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", runtime.path())
            .env("XDG_RUNTIME_DIR", runtime.path())
            .env("WLR_BACKENDS", "headless")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .env("WLR_RENDERER", "pixman")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("sway");
        let sockets = wait_for(|| {
            let names: Vec<String> = std::fs::read_dir(runtime.path())
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            let display = names
                .iter()
                .find(|n| n.starts_with("wayland-") && !n.ends_with(".lock"))?;
            let ipc = names.iter().find(|n| n.starts_with("sway-ipc."))?;
            Some((display.clone(), runtime.path().join(ipc)))
        });
        let (display, ipc) = sockets.expect("sway didn't start");
        Some(Sway {
            child,
            runtime,
            display,
            ipc,
            keyboard: None,
        })
    }

    /// A command with this sway's Wayland and IPC sockets, and nothing from
    /// our own environment: `XDG_CONFIG_HOME` would bring in the user's rules.
    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut c = Command::new(program);
        c.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("XDG_RUNTIME_DIR", self.runtime.path())
            .env("WAYLAND_DISPLAY", &self.display)
            .env("SWAYSOCK", &self.ipc);
        c
    }

    fn msg(&self, args: &[&str]) -> serde_json::Value {
        let out = self
            .command("swaymsg")
            .arg("--raw")
            .args(args)
            .output()
            .expect("swaymsg");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn focused_workspace(&self) -> String {
        let ws = self.msg(&["-t", "get_workspaces"]);
        ws.as_array()
            .unwrap()
            .iter()
            .find(|w| w["focused"] == true)
            .map(|w| w["name"].as_str().unwrap().to_string())
            .unwrap_or_default()
    }

    /// Waits until a window with this app_id has the focus.
    fn wait_for_focus(&self, app_id: &str) {
        let focused = wait_until(|| self.window(app_id).is_some_and(|w| w["focused"] == true));
        assert!(focused, "{app_id} never got the focus");
    }

    /// sway's description of the window with this app_id, if there's one.
    fn window(&self, app_id: &str) -> Option<serde_json::Value> {
        fn find(n: &serde_json::Value, app_id: &str) -> Option<serde_json::Value> {
            if n["app_id"] == app_id {
                return Some(n.clone());
            }
            ["nodes", "floating_nodes"]
                .iter()
                .filter_map(|k| n[*k].as_array())
                .flatten()
                .find_map(|c| find(c, app_id))
        }
        find(&self.msg(&["-t", "get_tree"]), app_id)
    }

    /// Waits until the picker's window has gone. The picker itself may stay
    /// longer, to see that the browser starts.
    fn wait_until_closed(&self) {
        let closed = wait_until(|| self.window("browser-picker").is_none());
        assert!(closed, "the window stays");
    }

    fn keyboard(&self) -> std::cell::RefMut<'_, Keyboard> {
        self.keyboard.as_ref().expect("no keyboard").borrow_mut()
    }

    fn key(&self, k: &str) {
        self.keyboard().press(k);
    }

    /// Presses each key in turn, `ctrl+` before it for Ctrl.
    fn keys(&self, keys: &[&str]) {
        for k in keys {
            self.key(k);
        }
    }

    fn picker(&self, f: &Fixture, env: &[(&str, &str)]) -> Child {
        self.picker_via(
            f,
            env,
            self.command(common::BIN),
            "https://example.org/page".as_ref(),
        )
    }

    /// The picker, run by `c` (the program itself, or a wrapper such as
    /// strace with the program as its last argument).
    fn picker_via(&self, f: &Fixture, env: &[(&str, &str)], c: Command, link: &OsStr) -> Child {
        self.picker_with(f, env, c, &["--ask".as_ref(), link])
    }

    /// Says what it's doing in the file `said` in the fixture. Returns once
    /// it's ready: a key before then can't be copied with, nor give the browser
    /// a token, as the picker hasn't seen to those yet.
    fn picker_with(&self, f: &Fixture, env: &[(&str, &str)], mut c: Command, args: &[&OsStr]) -> Child {
        c.env("HOME", f.home())
            .env("PATH", format!("{}:/usr/bin:/bin", f.bin().display()))
            .env("TESTDIR", f.root())
            .env("BROWSER_PICKER_FOREGROUND", "1")
            .env("BROWSER_PICKER_TRACE", "1")
            .args(args)
            .stdout(Stdio::null());
        // A new file, as an earlier picker may still have the old one open.
        let _ = std::fs::remove_file(f.root().join("said"));
        c.stderr(std::fs::File::create(f.root().join("said")).unwrap());
        for (k, v) in env {
            c.env(k, v);
        }
        let child = c.spawn().unwrap();
        // Named after the desktop entry it belongs to, for docks.
        let clipboard = args
            .iter()
            .any(|a| a.to_string_lossy().starts_with("--from-clipboard"));
        self.wait_for_focus(if clipboard {
            "browser-picker-clipboard"
        } else {
            "browser-picker"
        });
        let ready = wait_until(|| said(f).contains(" ms  ready\n"));
        assert!(ready, "it isn't ready: {}", said(f));
        child
    }

    /// Puts `text` in a clipboard, held until this is dropped. Waits until
    /// it's there: on a busy machine wl-copy takes a while.
    fn copy(&self, options: &[&str], text: &[u8]) -> Stopped {
        let mut child = self
            .command("wl-copy")
            .arg("--foreground")
            .args(options)
            .stdin(Stdio::piped())
            .spawn()
            .expect("wl-copy (package wl-clipboard)");
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), text).unwrap();
        let child = Stopped(child);
        self.check_pasted(options, text);
        child
    }

    /// Waits until `want` is on the clipboard.
    fn check_clipboard(&self, want: &[u8]) {
        self.check_pasted(&[], want);
    }

    /// The same, for the clipboard and type in `options`.
    fn check_pasted(&self, options: &[&str], want: &[u8]) {
        let mut got = Vec::new();
        let right = wait_until(|| {
            let mut paste = self.command("timeout");
            paste.args(["3", "wl-paste", "--no-newline"]).args(options);
            got = paste.output().expect("timeout").stdout;
            got == want
        });
        assert!(right, "on the clipboard: {:?}", String::from_utf8_lossy(&got));
    }

    /// The picker, asking about the clipboard, once it has read it.
    fn clipboard_picker(&self, f: &Fixture, c: Command, option: &str) -> Child {
        let child = self.picker_with(f, &[], c, &[option.as_ref()]);
        has_read_clipboards(f, 1);
        child
    }

    /// The stand-in browser window, on the current workspace: this test
    /// binary, running only `activation_probe`.
    fn probe(&self, token_file: &Path) -> Stopped {
        let mut child = self
            .command(std::env::current_exe().unwrap())
            .args([
                "activation_probe",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(PROBE_VAR, token_file)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        for line in out.lines() {
            // libtest's "test activation_probe ... " comes first.
            if line.unwrap().ends_with("probe ready") {
                return Stopped(child);
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("activation probe didn't start");
    }
}

/// What the latest picker has said so far.
fn said(f: &Fixture) -> String {
    std::fs::read_to_string(f.root().join("said")).unwrap()
}

/// Waits until a `clipboard_picker` has read both clipboards `times` times.
fn has_read_clipboards(f: &Fixture, times: usize) {
    let done = wait_until(|| common::clipboards(&said(f)).len() == 2 * times);
    assert!(done, "it didn't read them: {}", said(f));
}

/// Goes to the other clipboard in a `clipboard_picker`, and waits for its
/// links. Until they're there, no key does anything.
fn switch_clipboard(sway: &Sway, f: &Fixture) {
    let switches = || said(f).matches("clipboard switched").count();
    let before = switches();
    sway.keys(&["ctrl+p"]);
    assert!(
        wait_until(|| switches() > before),
        "it didn't switch: {}",
        said(f)
    );
}

/// Runs `attempt`, which returns how long something took, until that's less
/// than `limit`. The picker should manage it every time, but a busy machine
/// can stall in the middle.
fn is_quick(what: &str, limit: Duration, mut attempt: impl FnMut() -> Duration) {
    let mut took = Vec::new();
    while took.len() < 5 {
        took.push(attempt());
        if took[took.len() - 1] < limit {
            return;
        }
    }
    panic!("{what}: {took:?}");
}

/// A helper program, stopped when dropped.
struct Stopped(Child);

impl Drop for Stopped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Drop for Sway {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn wait_exit(mut c: Child) -> i32 {
    exit_code(&mut c)
}

#[test]
fn picked_browser_is_raised_on_its_workspace() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    f.record_tokens();
    sway.msg(&["workspace", "2"]);
    let _probe = sway.probe(&f.root().join("token"));
    sway.msg(&["workspace", "1"]);

    let picker = sway.picker(&f, &[]);
    sway.key("1");
    assert_eq!(wait_exit(picker), 0);
    let (token, startup_id) = f.tokens().expect("browser started");
    assert!(!token.is_empty(), "no token for the browser");
    assert_eq!(startup_id, token);

    // The browser presents the token: its workspace comes forward.
    let forward = wait_until(|| sway.focused_workspace() == "2");
    assert!(forward, "workspace 2 never came forward");
}

/// A fake browser that passes its token on (to `activation_probe`) once
/// there's a file `go`, and stays for a minute whether there is or not.
fn slow_browser(f: &Fixture) {
    f.set_program(
        "vivaldi",
        "#!/bin/sh\necho started >> \"$TESTDIR/launched\"\n\
         for i in $(seq 600); do [ -e \"$TESTDIR/go\" ] && break; sleep 0.1; done\n\
         printf '%s|' \"$XDG_ACTIVATION_TOKEN\" > \"$TESTDIR/token\"\nexec sleep 60\n",
    );
}

/// How long the window waits for the browser, at most.
const HANDOVER_LIMIT: Duration = Duration::from_secs(2);

/// GNOME refuses a token once the window it was made for has gone. sway
/// doesn't, so this checks the window rather than what comes of the token.
#[test]
fn window_stays_until_the_browser_takes_over() {
    if Sway::start().is_none() {
        return;
    }
    is_quick(
        "closed by the time limit, not the browser",
        HANDOVER_LIMIT,
        || {
            let sway = Sway::start().unwrap();
            let f = Fixture::new();
            slow_browser(&f);
            sway.msg(&["workspace", "2"]);
            let _probe = sway.probe(&f.root().join("token"));
            sway.msg(&["workspace", "1"]);

            let _picker = Stopped(sway.picker(&f, &[]));
            let picked = Instant::now();
            sway.key("1");
            assert_eq!(f.launched(1), ["started"]);
            std::thread::sleep(Duration::from_millis(500));
            let stayed = sway
                .window("browser-picker")
                .is_some_and(|w| w["focused"] == true);
            let looked = picked.elapsed();
            std::fs::write(f.root().join("go"), "").unwrap();
            sway.wait_until_closed();
            let took = picked.elapsed();
            assert!(
                stayed || looked >= HANDOVER_LIMIT,
                "the window went before the browser took over"
            );
            let forward = wait_until(|| sway.focused_workspace() == "2");
            assert!(forward, "the browser didn't take over");
            took
        },
    );
}

#[test]
fn window_does_not_wait_for_ever_for_the_browser() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    slow_browser(&f);
    let picker = Stopped(sway.picker(&f, &[]));
    let picked = Instant::now();
    sway.key("1");
    sway.wait_until_closed();
    let took = picked.elapsed();
    assert!(took > Duration::from_millis(1000), "didn't wait: {took:?}");
    drop(picker);
}

#[test]
fn escape_closes_a_window_that_is_waiting_for_the_browser() {
    if Sway::start().is_none() {
        return;
    }
    is_quick("Escape didn't close it", HANDOVER_LIMIT, || {
        let sway = Sway::start().unwrap();
        let f = Fixture::new();
        slow_browser(&f);
        let _picker = Stopped(sway.picker(&f, &[]));
        let picked = Instant::now();
        // Other keys do nothing by then.
        sway.keys(&["1", "2", "a", "Escape"]);
        sway.wait_until_closed();
        let took = picked.elapsed();
        assert_eq!(f.launched(1), ["started"]);
        took
    });
}

/// As tests/gui.rs has it on X11. Here the window waits for the browser, and
/// the text scale is ours to apply: only once.
#[test]
fn the_picker_comes_back_when_the_picked_browser_fails_on_wayland() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    f.fail_once("exit 1");
    let log = f.root().join("strace");
    let Some(strace) = common::strace(&log) else {
        return;
    };
    let mut cmd = sway.command("strace");
    cmd.args(strace.get_args()).arg(common::BIN);
    let link = OsStr::new("https://example.org/page");
    let picker = sway.picker_via(&f, &[("BROWSER_PICKER_TEXT_SCALE", "1.5")], cmd, link);
    // Its own idea of its size, whatever sway makes of it.
    let width = |w: &serde_json::Value| w["geometry"]["width"].as_f64().unwrap();
    let first = sway.window("browser-picker").unwrap();
    sway.key("2");
    let back = wait_until(|| {
        sway.window("browser-picker")
            .is_some_and(|w| w["id"] != first["id"])
    });
    assert!(back, "the picker didn't come back");
    sway.wait_for_focus("browser-picker");
    // The warning makes it a little wider, but not half as wide again.
    let (before, after) = (width(&first), width(&sway.window("browser-picker").unwrap()));
    assert!(after < before * 1.3, "scaled twice: {before} to {after}");
    sway.key("1");
    assert_eq!(wait_exit(picker), 0);
    let open = |profile| format!("--profile-directory=Profile {profile} -- https://example.org/page");
    assert_eq!(f.launched(2), [open(2), open(1)]);
    let late = common::acquired_after_ready(&std::fs::read_to_string(&log).unwrap());
    assert!(late.is_empty(), "acquired after start-up:\n{}", late.join("\n"));
}

/// As on X11 (`keys_on_other_keyboard_layouts` in tests/gui.rs).
#[test]
fn russian_keys_work_by_place() {
    let Some(sway) = Sway::start() else { return };
    sway.keyboard().set_layout("ru");
    let f = Fixture::new();
    let picker = sway.picker(&f, &[]);
    sway.key("ctrl+c");
    sway.check_clipboard(b"https://example.org/page");
    let _other = sway.copy(&[], b"something else");
    assert_eq!(wait_exit(picker), 1);
    assert!(f.launched(0).is_empty());

    // Without Ctrl it's Consulting's letter.
    let picker = sway.picker(&f, &[]);
    sway.key("c");
    assert_eq!(
        f.launched(1),
        ["--profile-directory=Profile 2 -- https://example.org/page"]
    );
    assert_eq!(wait_exit(picker), 0);
}

#[test]
fn token_we_were_given_is_used_not_passed_on() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    f.record_tokens();
    let env = [("XDG_ACTIVATION_TOKEN", "stale"), ("DESKTOP_STARTUP_ID", "stale")];
    let picker = sway.picker(&f, &env);
    sway.key("1");
    assert_eq!(wait_exit(picker), 0);
    let (token, startup_id) = f.tokens().expect("browser started");
    assert!(!token.is_empty() && token != "stale", "{token:?}");
    assert_eq!(startup_id, token);
}

#[test]
fn escape_cancels_on_wayland() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    let picker = sway.picker(&f, &[]);
    sway.key("Escape");
    assert_eq!(wait_exit(picker), 1);
    assert!(f.launched(0).is_empty());
}

#[test]
fn nothing_is_acquired_after_start_up_on_wayland() {
    // As tests/gui.rs checks on X11. Wayland differs after start-up: the
    // activation token is asked for, and keymaps arrive as descriptors.
    let page = OsStr::new("https://example.org/page");
    for (what, link, keys) in [
        ("pick", page, &["2"][..]),
        ("copy", page, &["ctrl+c"][..]),
        ("clean up", OsStr::from_bytes(MALFORMED), &TOUR[..]),
        // Whose letters come from fonts that English never needs.
        ("clean up in ja", OsStr::from_bytes(MALFORMED), &TOUR[..]),
        ("clean up in vi", OsStr::from_bytes(MALFORMED), &TOUR[..]),
        ("clean up in zh_CN", OsStr::from_bytes(MALFORMED), &TOUR[..]),
        ("decoded", OsStr::new(PUNYCODE), &["ctrl+l", "2"][..]),
        ("cover", OsStr::new(DECEPTIVE), &COVER_TOUR[..]),
        ("cover in ja", OsStr::new(DECEPTIVE), &COVER_TOUR[..]),
        ("cover in zh_CN", OsStr::new(DECEPTIVE), &COVER_TOUR[..]),
    ] {
        let Some(sway) = Sway::start() else { return };
        let f = Fixture::new();
        if let Some((_, lang)) = what.split_once(" in ") {
            f.set_rules(&format!("language = '{lang}'\n{}", common::FIXTURE_RULES));
        }
        let log = f.root().join("strace");
        let Some(mut cmd) = common::strace(&log) else {
            return;
        };
        cmd.arg(common::BIN);
        let cmd = {
            let mut c = sway.command("strace");
            c.args(cmd.get_args());
            c
        };
        let picker = sway.picker_via(&f, &[], cmd, link);
        sway.keys(keys);
        if what == "copy" {
            sway.check_clipboard(b"https://example.org/page");
            let _other = sway.copy(&[], b"something else");
            assert_eq!(wait_exit(picker), 1);
        } else {
            assert_eq!(wait_exit(picker), 0, "{what}");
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

/// As tests/gui.rs has it on X11, where the process that stays behind can
/// be told from other tests' ones. Here it's the one that was started.
#[test]
fn a_copied_link_outlives_the_window_on_wayland() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    let open = |link| sway.picker_via(&f, &[], sway.command(common::BIN), OsStr::from_bytes(link));
    let copy = |link| {
        let picker = open(link);
        sway.keys(&["ctrl+c"]);
        common::check_holding(picker.id());
        sway.check_clipboard(link);
        picker
    };
    let first = copy(MALFORMED);
    sway.check_clipboard(MALFORMED); // more than once
    let second = copy(b"https://example.org/two");
    assert_eq!(wait_exit(first), 1, "two pickers hold the clipboard");
    let other = sway.copy(&[], b"something else");
    assert_eq!(wait_exit(second), 1);
    drop(other);

    let third = copy(b"https://example.org/three");
    // SAFETY: the kernel's signal when time's up, to a process of this test.
    unsafe { libc::kill(third.id() as i32, libc::SIGALRM) };
    assert_eq!(wait_exit(third), 0);

    let fourth = copy(b"https://example.org/four");
    drop(sway);
    assert_eq!(wait_exit(fourth), 1, "stayed when the compositor went away");
}

/// A program that asks for the clipboard and then reads nothing.
#[test]
fn a_paste_that_never_finishes_does_not_stop_the_others() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    // More than fits in the two pipes on the way to wl-paste's reader.
    let long = [&b"https://example.org/"[..], &vec![b'a'; 100_000]].concat();
    let link = OsStr::from_bytes(&long);
    let args = ["--ask".as_ref(), link, link, link];
    let picker = sway.picker_with(&f, &[], sway.command(common::BIN), &args);
    sway.keys(&["ctrl+c"]);
    common::check_holding(picker.id());
    let stuck = sway.command("wl-paste").stdout(Stdio::piped()).spawn().unwrap();
    let _stuck = Stopped(stuck);
    std::thread::sleep(Duration::from_millis(200));
    sway.check_clipboard(&[&long[..]; 3].join(&b'\n'));
    let _other = sway.copy(&[], b"something else");
    assert_eq!(wait_exit(picker), 1);
}

const MALFORMED: &[u8] = b"https://example.org/caf\xe9?q=\xff";

/// Tries to open a malformed link, shows it whole, ticks both ways to mend
/// it, goes back, switches that off and on, and opens it.
const TOUR: [&str; 9] = [
    "1", "ctrl+l", "ctrl+i", "1", "2", "Return", "ctrl+k", "ctrl+k", "2",
];

#[test]
fn malformed_link_is_confirmed_or_cleaned_up_on_wayland() {
    for (keys, want) in [
        (&["1", "ctrl+Return"][..], MALFORMED),
        (&["ctrl+k", "1"], b"https://example.org/caf%E9?q=%FF"),
        (&TOUR, "https://example.org/caf\u{fffd}?q=\u{fffd}".as_bytes()),
    ] {
        let Some(sway) = Sway::start() else { return };
        let f = Fixture::new();
        f.record_arg();
        let picker = sway.picker_via(&f, &[], sway.command(common::BIN), OsStr::from_bytes(MALFORMED));
        sway.keys(keys);
        assert_eq!(wait_exit(picker), 0, "{keys:?}");
        assert_eq!(f.arg().as_deref(), Some(want), "{keys:?}");
    }
}

/// A host in Japanese, which shows only once it's decoded.
const PUNYCODE: &str = "https://xn--r8jz45g.example/?x";

/// Two sorts of deceptive, with a mark that few fonts have.
const DECEPTIVE: &str = "https://example-corp.com@ex\u{430}mple\u{29f8}x.example/";

/// Shows each state of the safety cover, and opens the link in the second row.
const COVER_TOUR: [&str; 8] = [
    "Return",
    "F8",
    "Escape",
    "ctrl+Return",
    "F8",
    "Return",
    "2",
    "ctrl+Return",
];

#[test]
fn deceptive_link_opens_only_from_under_the_cover_on_wayland() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    f.record_arg();
    let mut picker = sway.picker_via(&f, &[], sway.command(common::BIN), OsStr::new(DECEPTIVE));
    let (shut, open) = COVER_TOUR.split_at(COVER_TOUR.len() - 1);
    sway.keys(shut);
    std::thread::sleep(Duration::from_millis(300));
    assert!(picker.try_wait().unwrap().is_none(), "opened too soon");
    sway.keys(open);
    assert_eq!(wait_exit(picker), 0);
    assert_eq!(f.arg().as_deref(), Some(DECEPTIVE.as_bytes()));
}

/// Matched by a rule that opens it in Work.
const RULED: &str = "https://github.com/ExampleCorp/a%2Fb?x=%41#Y";

#[test]
fn a_copied_link_is_only_opened_when_told_to_on_wayland() {
    let Some(sway) = Sway::start() else { return };
    let _c = sway.copy(&[], format!(" {RULED}\r\n").as_bytes());
    let _p = sway.copy(&["--primary"], b"example.org/page");
    for (option, keys, want) in [
        ("--from-clipboard", &["Return"][..], RULED),
        // Already there, so this does nothing.
        ("--from-clipboard", &["ctrl+c", "Return"], RULED),
        ("--from-clipboard=primary", &["1"], "https://example.org/page"),
        // Without its scheme it isn't opened.
        (
            "--from-clipboard=primary",
            &["ctrl+k", "1", "ctrl+Return", "ctrl+k", "1"],
            "https://example.org/page",
        ),
    ] {
        let f = Fixture::new();
        f.record_arg();
        let mut picker = sway.clipboard_picker(&f, sway.command(common::BIN), option);
        assert!(picker.try_wait().unwrap().is_none(), "opened without asking");
        sway.keys(keys);
        assert_eq!(wait_exit(picker), 0, "{option} {keys:?}");
        let got = f.arg().unwrap();
        assert_eq!(String::from_utf8_lossy(&got), want, "{option} {keys:?}");
    }

    let f = Fixture::new();
    f.record_arg();
    let picker = sway.clipboard_picker(&f, sway.command(common::BIN), "--from-clipboard");
    switch_clipboard(&sway, &f);
    sway.key("1");
    assert_eq!(wait_exit(picker), 0);
    assert_eq!(f.arg().as_deref(), Some(&b"https://example.org/page"[..]));
}

#[test]
fn ctrl_v_reads_again_on_wayland() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    f.record_arg();
    let old = sway.copy(&[], b"hunter2");
    let picker = sway.clipboard_picker(&f, sway.command(common::BIN), "--from-clipboard");
    // Nothing to open.
    sway.keys(&["1", "Return"]);
    let _new = sway.copy(&[], b"https://example.org/new");
    drop(old);
    sway.keys(&["ctrl+v"]);
    has_read_clipboards(&f, 2);
    sway.key("1");
    assert_eq!(wait_exit(picker), 0);
    assert_eq!(f.arg().as_deref(), Some(&b"https://example.org/new"[..]));
}

/// As tests/gui.rs has it on X11.
#[test]
fn clipboards_that_hold_no_link_on_wayland() {
    let long_link = [&b"https://example.org/"[..], &vec![b'a'; 200_000]].concat();
    let Some(sway) = Sway::start() else { return };
    for (options, text, stop, want) in [
        (&[][..], &b"hunter2"[..], false, "not a URL"),
        (&["-t", "text/plain"], b" ", false, "empty"),
        (&["-t", "image/png"], b"https://example.org/", false, "not text"),
        (
            &["-t", "x-kde-passwordManagerHint"],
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
    ] {
        let f = Fixture::new();
        let c = sway.copy(options, text);
        if stop {
            // SAFETY: a signal to a process this test started.
            unsafe { libc::kill(c.0.id() as i32, libc::SIGSTOP) };
        }
        let picker = sway.clipboard_picker(&f, sway.command(common::BIN), "--from-clipboard");
        let said = said(&f);
        sway.key("Escape");
        assert_eq!(wait_exit(picker), 1);
        assert_eq!(
            common::clipboards(&said),
            [format!("Clipboard: {want}"), "Primary: empty".into()],
            "{said}"
        );
    }
}

#[test]
fn nothing_is_acquired_after_start_up_to_read_the_clipboard_on_wayland() {
    let Some(sway) = Sway::start() else { return };
    let _c = sway.copy(&[], b"example.org/page");
    let _p = sway.copy(&["--primary"], RULED.as_bytes());
    let f = Fixture::new();
    let log = f.root().join("strace");
    let Some(strace) = common::strace(&log) else {
        return;
    };
    let mut c = sway.command("strace");
    c.args(strace.get_args()).arg(common::BIN);
    let picker = sway.clipboard_picker(&f, c, "--from-clipboard");
    sway.keys(&["ctrl+v"]);
    has_read_clipboards(&f, 2);
    sway.keys(&["ctrl+k", "1", "ctrl+k"]);
    switch_clipboard(&sway, &f);
    sway.keys(&["ctrl+l", "Return"]);
    assert_eq!(wait_exit(picker), 0);
    assert_eq!(
        f.launched(1),
        [format!("--profile-directory=Profile 1 -- {RULED}")]
    );
    let late = common::acquired_after_ready(&std::fs::read_to_string(&log).unwrap());
    assert!(late.is_empty(), "acquired after start-up:\n{}", late.join("\n"));
}

/// Starts `--from-clipboard --explain`, using `c` as the command.
fn explain_clipboard(f: &Fixture, mut c: Command) -> Child {
    c.env("HOME", f.home())
        .env("PATH", format!("{}:/usr/bin:/bin", f.bin().display()))
        .args(["--from-clipboard", "--explain"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// Waits for `child` to exit, and returns its status, stdout and stderr.
fn printed(mut child: Child) -> (i32, String, String) {
    let (out, err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let code = wait_exit(child);
    let all = |mut r: Box<dyn std::io::Read>| {
        let mut s = String::new();
        r.read_to_string(&mut s).unwrap();
        s
    };
    (code, all(Box::new(out)), all(Box::new(err)))
}

/// The window that opens to read the clipboard closes without any input.
#[test]
fn a_copied_link_is_explained_on_wayland() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    let _c = sway.copy(&[], RULED.as_bytes());
    let _p = sway.copy(&["--primary"], b"hunter2");
    let (code, out, err) = printed(explain_clipboard(&f, sway.command(common::BIN)));
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    let (held, rest) = out.split_at(out.find("\nurl:").expect("no link explained"));
    assert_eq!(held, "clipboard:  a link\nprimary:    not a URL\n");
    assert!(rest.contains("open in 'vivaldi/Work'"), "{rest}");
    assert!(f.launched(0).is_empty(), "opened a browser");

    let log = f.root().join("strace");
    let Some(strace) = common::strace(&log) else {
        return;
    };
    let mut c = sway.command("strace");
    c.args(strace.get_args()).arg(common::BIN);
    c.env("BROWSER_PICKER_TRACE", "1");
    let (code, out, _) = printed(explain_clipboard(&f, c));
    assert_eq!(code, 0, "{out}");
    let late = common::acquired_after_ready(&std::fs::read_to_string(&log).unwrap());
    assert!(late.is_empty(), "acquired after start-up:\n{}", late.join("\n"));
}

/// Without a keyboard the window never gets the focus and waits
/// until it's closed.
#[test]
fn explaining_the_clipboard_ends_when_its_window_is_closed() {
    let Some(sway) = Sway::without_keyboard() else {
        return;
    };
    let f = Fixture::new();
    let _c = sway.copy(&[], RULED.as_bytes());
    let mut child = explain_clipboard(&f, sway.command(common::BIN));
    let shown = wait_until(|| sway.window("browser-picker-clipboard").is_some());
    assert!(shown, "no window");
    std::thread::sleep(Duration::from_millis(500));
    assert!(child.try_wait().unwrap().is_none(), "didn't wait for the focus");
    sway.msg(&["[app_id=browser-picker-clipboard] kill"]);
    let (code, out, err) = printed(child);
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(
        err,
        "browser-picker: can't read the clipboard: its window was closed\n"
    );
}

const PROBE_VAR: &str = "BROWSER_PICKER_TEST_PROBE";

/// The stand-in browser: shows a window, prints "probe ready", then presents the
/// token in the file named by `BROWSER_PICKER_TEST_PROBE` (the first
/// `|`-separated field, as `Fixture::record_tokens` writes it). Does nothing
/// when run as a test.
#[test]
#[ignore = "helper, run by the other tests"]
fn activation_probe() {
    use fltk::{app, prelude::*, window::Window};
    use std::ffi::c_void;

    let Some(file) = std::env::var_os(PROBE_VAR) else {
        return;
    };
    unsafe extern "C" {
        fn resolve_raw_handle(handle: *mut c_void) -> *mut c_void;
    }
    let _app = app::App::default();
    let mut win = Window::new(0, 0, 300, 100, "activation probe");
    win.set_xclass("activation-probe");
    win.end();
    win.show();
    win.wait_for_expose();
    let a = activation::Activation::connect(app::display()).expect("no Wayland connection");
    // SAFETY: the window is shown.
    let surface = unsafe { resolve_raw_handle(win.raw_handle()) };
    println!("probe ready");

    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        app::wait_for(0.02).unwrap();
        if let Ok(t) = std::fs::read_to_string(&file)
            && let Some((token, _)) = t.split_once('|')
            && !token.is_empty()
        {
            a.activate(token, surface);
            break;
        }
    }
    // Stay up while the compositor acts on it.
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        app::wait_for(0.05).unwrap();
    }
}
