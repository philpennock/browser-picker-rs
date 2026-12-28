//! Native Wayland, each test in a headless sway of its own. Opt-in: needs
//! `sway`, `wtype` and `wl-copy`, the default build (with the `wayland` feature), and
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
use common::{Fixture, link_of};

#[allow(dead_code)]
#[path = "../src/activation.rs"]
mod activation;
#[allow(dead_code)]
#[path = "../src/wayland.rs"]
mod wayland;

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
}

impl Sway {
    fn start() -> Option<Sway> {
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
        let deadline = Instant::now() + Duration::from_secs(10);
        let (display, ipc) = loop {
            let names: Vec<String> = std::fs::read_dir(runtime.path())
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            let display = names
                .iter()
                .find(|n| n.starts_with("wayland-") && !n.ends_with(".lock"));
            let ipc = names.iter().find(|n| n.starts_with("sway-ipc."));
            if let (Some(d), Some(i)) = (display, ipc) {
                break (d.clone(), runtime.path().join(i));
            }
            assert!(Instant::now() < deadline, "sway didn't start");
            std::thread::sleep(Duration::from_millis(20));
        };
        Some(Sway {
            child,
            runtime,
            display,
            ipc,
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
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.window(app_id).is_some_and(|w| w["focused"] == true) {
            assert!(Instant::now() < deadline, "{app_id} never got the focus");
            std::thread::sleep(Duration::from_millis(20));
        }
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
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.window("browser-picker").is_some() {
            assert!(Instant::now() < deadline, "the window stays");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Presses a key. wtype brings its own virtual keyboard, so it waits a
    /// moment for clients to set theirs up before pressing.
    fn key(&self, k: &str) {
        self.wtype(&["-k", k]);
    }

    /// Presses each key in turn, `ctrl+` before it for Ctrl. Each in a wtype
    /// of its own: wtype numbers its keys 9, 10, 11 and on, and FLTK takes 10
    /// to 19 for the digits' row whatever they type.
    fn keys(&self, keys: &[&str]) {
        for k in keys {
            match k.strip_prefix("ctrl+") {
                Some(k) => self.wtype(&["-M", "ctrl", "-k", k, "-m", "ctrl"]),
                None => self.key(k),
            }
        }
    }

    fn wtype(&self, args: &[&str]) {
        let ok = self
            .command("wtype")
            .args(["-s", "300"])
            .args(args)
            .status()
            .expect("wtype");
        assert!(ok.success());
    }

    /// Types with a keyboard that stays plugged in for a few seconds after.
    /// `key`'s goes as soon as it's done, and the focus with it.
    fn typist(&self, args: &[&str]) -> Stopped {
        let child = self
            .command("wtype")
            .args(["-s", "300"])
            .args(args)
            .args(["-s", "6000"])
            .spawn()
            .expect("wtype");
        Stopped(child)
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

    fn picker_with(&self, f: &Fixture, env: &[(&str, &str)], mut c: Command, args: &[&OsStr]) -> Child {
        c.env("HOME", f.home())
            .env("PATH", format!("{}:/usr/bin:/bin", f.bin().display()))
            .env("TESTDIR", f.root())
            .env("BROWSER_PICKER_FOREGROUND", "1")
            .args(args)
            .stdout(Stdio::null());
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
        let primary = options.iter().filter(|o| **o == "--primary");
        let mut list = self.command("wl-paste");
        list.arg("--list-types").args(primary);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !list.output().expect("wl-paste").status.success() {
            assert!(Instant::now() < deadline, "wl-copy never took the clipboard");
            std::thread::sleep(Duration::from_millis(20));
        }
        child
    }

    /// What's on the clipboard. Waits a moment for `want`.
    fn check_clipboard(&self, want: &[u8]) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let mut paste = self.command("timeout");
            paste.args(["3", "wl-paste", "--no-newline"]);
            let got = paste.output().expect("timeout").stdout;
            if got == want {
                return;
            }
            let got = String::from_utf8_lossy(&got);
            assert!(Instant::now() < deadline, "on the clipboard: {got:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The picker, asking about the clipboard, with what it says on stderr
    /// in the file `said` in the fixture.
    fn clipboard_picker(&self, f: &Fixture, mut c: Command, option: &str) -> Child {
        c.env("BROWSER_PICKER_TRACE", "1")
            .stderr(std::fs::File::create(f.root().join("said")).unwrap());
        let child = self.picker_with(f, &[], c, &[option.as_ref()]);
        // It has the focus; give it a moment to read.
        std::thread::sleep(Duration::from_millis(200));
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
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(s) = c.try_wait().unwrap() {
            return s.code().unwrap_or(-1);
        }
        if Instant::now() > deadline {
            let _ = c.kill();
            panic!("process didn't exit");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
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
    let deadline = Instant::now() + Duration::from_secs(3);
    while sway.focused_workspace() != "2" {
        assert!(Instant::now() < deadline, "workspace 2 never came forward");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A fake browser that takes `before` seconds to pass its token on (to
/// `activation_probe`), and then stays.
fn slow_browser(f: &Fixture, before: &str) {
    let script = format!(
        "#!/bin/sh\necho started >> \"$TESTDIR/launched\"\nsleep {before}\n\
         printf '%s|' \"$XDG_ACTIVATION_TOKEN\" > \"$TESTDIR/token\"\nexec sleep 8\n"
    );
    std::fs::write(f.bin().join("vivaldi"), script).unwrap();
}

/// GNOME refuses a token once the window it was made for has gone. sway
/// doesn't, so this checks the window rather than what comes of the token.
#[test]
fn window_stays_until_the_browser_takes_over() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    slow_browser(&f, "0.8");
    sway.msg(&["workspace", "2"]);
    let _probe = sway.probe(&f.root().join("token"));
    sway.msg(&["workspace", "1"]);

    let _picker = Stopped(sway.picker(&f, &[]));
    let _typist = sway.typist(&["-k", "1"]);
    assert_eq!(f.launched(1), ["started"]);
    let picked = Instant::now();
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        sway.window("browser-picker").is_some(),
        "the window went before the browser took over"
    );
    sway.wait_for_focus("browser-picker");
    sway.wait_until_closed();
    let took = picked.elapsed();
    assert!(
        took < Duration::from_millis(1700),
        "closed by the time limit, not by the browser taking over: {took:?}"
    );
    assert_eq!(sway.focused_workspace(), "2");
}

#[test]
fn window_does_not_wait_for_ever_for_the_browser() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    slow_browser(&f, "8");
    let _picker = Stopped(sway.picker(&f, &[]));
    let _typist = sway.typist(&["-k", "1"]);
    assert_eq!(f.launched(1), ["started"]);
    let picked = Instant::now();
    sway.wait_until_closed();
    let took = picked.elapsed();
    assert!(took > Duration::from_millis(1000), "didn't wait: {took:?}");
    assert!(took < Duration::from_millis(3500), "waited too long: {took:?}");
}

#[test]
fn escape_closes_a_window_that_is_waiting_for_the_browser() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    slow_browser(&f, "8");
    let _picker = Stopped(sway.picker(&f, &[]));
    // Other keys do nothing by then. There are ten so that Escape isn't
    // among the key codes FLTK takes for digits (see `keys`).
    let mut args = vec!["-k", "1"];
    for k in ["2", "3", "4", "5", "6", "7", "8", "9", "a", "b", "Escape"] {
        args.extend(["-k", k]);
    }
    let _typist = sway.typist(&args);
    assert_eq!(f.launched(1), ["started"]);
    let picked = Instant::now();
    sway.wait_until_closed();
    let took = picked.elapsed();
    assert!(
        took < Duration::from_millis(1500),
        "Escape didn't close it: {took:?}"
    );
    assert_eq!(f.launched(1), ["started"]);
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
    let picked = Instant::now();
    sway.key("2");
    let deadline = Instant::now() + Duration::from_secs(5);
    while sway
        .window("browser-picker")
        .is_none_or(|w| w["id"] == first["id"])
    {
        assert!(Instant::now() < deadline, "the picker didn't come back");
        std::thread::sleep(Duration::from_millis(20));
    }
    let took = picked.elapsed();
    assert!(took < Duration::from_millis(2000), "slow to come back: {took:?}");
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

/// As on X11 (`keys_on_other_keyboard_layouts` in tests/gui.rs), but wtype
/// has a keyboard of its own, numbered from X11's key code 9 in the order
/// its keys are first used. So the C key, 54, is the 46th.
#[test]
fn russian_keys_work_by_place() {
    // Nothing that has a use in the picker; ASCII, so not used by place.
    // Letters go first, over the numbers' keys.
    let filler = "abdefghijklmnopqrstuvyz-=[];'#,./!$%^&*()_+{}";
    assert_eq!(filler.len(), 45);
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    let picker = sway.picker(&f, &[]);
    let _typist = sway.typist(&[filler, "-M", "ctrl", "-k", "Cyrillic_es", "-m", "ctrl"]);
    sway.check_clipboard(b"https://example.org/page");
    let _other = sway.copy(&[], b"something else");
    assert_eq!(wait_exit(picker), 1);
    assert!(f.launched(0).is_empty());

    // Without Ctrl it's Consulting's letter.
    let picker = sway.picker(&f, &[]);
    let _typist = sway.typist(&[filler, "-k", "Cyrillic_es"]);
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
        ("--from-clipboard", &["ctrl+p", "1"], "https://example.org/page"),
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
    sway.keys(&["ctrl+v", "1"]);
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
        // sway has no keyboard of its own, and without one there's no focus.
        let _keyboard = sway.typist(&[]);
        if stop {
            // SAFETY: a signal to a process this test started.
            unsafe { libc::kill(c.0.id() as i32, libc::SIGSTOP) };
        }
        let picker = sway.clipboard_picker(&f, sway.command(common::BIN), "--from-clipboard");
        if stop {
            std::thread::sleep(Duration::from_millis(2200));
        }
        sway.key("Escape");
        assert_eq!(wait_exit(picker), 1);
        let said = std::fs::read_to_string(f.root().join("said")).unwrap();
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
    sway.keys(&["ctrl+v", "ctrl+k", "1", "ctrl+k", "ctrl+p", "ctrl+l", "Return"]);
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
    let _keyboard = sway.typist(&[]);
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

/// This sway has no keyboard, so the window never gets the focus and waits
/// until it's closed.
#[test]
fn explaining_the_clipboard_ends_when_its_window_is_closed() {
    let Some(sway) = Sway::start() else { return };
    let f = Fixture::new();
    let _c = sway.copy(&[], RULED.as_bytes());
    let mut child = explain_clipboard(&f, sway.command(common::BIN));
    std::thread::sleep(Duration::from_millis(800));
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
