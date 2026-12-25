//! Test fixture: a temporary HOME with six fake Vivaldi profiles, a fake
//! `vivaldi` on `$PATH` that records its arguments, and the fixture
//! rules.toml. No DISPLAY, so the picker can't open: wherever the real
//! program would show it, it falls back to the suggested (or first) target.

#![allow(dead_code)]

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

pub const BIN: &str = env!("CARGO_BIN_EXE_browser-picker");
pub const FIXTURE_RULES: &str = include_str!("../fixtures/rules.toml");
const LOCAL_STATE: &str = include_str!("../fixtures/Local State");

pub struct Fixture {
    pub dir: tempfile::TempDir,
}

impl Fixture {
    pub fn new() -> Self {
        Self::with_rules(FIXTURE_RULES)
    }

    pub fn with_rules(rules: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let f = Fixture { dir };
        std::fs::create_dir_all(f.home().join(".config/vivaldi")).unwrap();
        std::fs::write(f.home().join(".config/vivaldi/Local State"), LOCAL_STATE).unwrap();
        std::fs::create_dir_all(f.bin()).unwrap();
        let fake = f.bin().join("vivaldi");
        std::fs::write(
            &fake,
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$TESTDIR/launched\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        f.set_rules(rules);
        f
    }

    /// Another fake browser on `$PATH`, named `cmd`, that records
    /// `cmd: <args>` in `TESTDIR/launched`.
    pub fn add_browser(&self, cmd: &str) {
        let fake = self.bin().join(cmd);
        std::fs::write(
            &fake,
            "#!/bin/sh\nprintf '%s: %s\\n' \"${0##*/}\" \"$*\" >> \"$TESTDIR/launched\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    pub fn root(&self) -> &Path {
        self.dir.path()
    }
    pub fn home(&self) -> PathBuf {
        self.root().join("home")
    }
    pub fn bin(&self) -> PathBuf {
        self.root().join("bin")
    }
    pub fn rules_path(&self) -> PathBuf {
        self.home().join(".config/browser-picker/rules.toml")
    }
    pub fn log_path(&self) -> PathBuf {
        self.home().join(".local/state/browser-picker/log")
    }

    pub fn set_rules(&self, rules: &str) {
        std::fs::create_dir_all(self.rules_path().parent().unwrap()).unwrap();
        std::fs::write(self.rules_path(), rules).unwrap();
    }

    fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.env_clear()
            .env("HOME", self.home())
            .env("PATH", self.bin())
            .env("TESTDIR", self.root())
            .env("LANG", "C.UTF-8")
            .current_dir(self.root());
        c
    }

    pub fn run<S: AsRef<OsStr>>(&self, args: &[S]) -> Output {
        self.command(BIN).args(args).output().unwrap()
    }

    pub fn run_env(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut c = self.command(BIN);
        for (k, v) in env {
            c.env(k, v);
        }
        c.args(args).output().unwrap()
    }

    /// Makes the fake browser also record its activation variables, as
    /// `XDG_ACTIVATION_TOKEN|DESKTOP_STARTUP_ID|`, in `TESTDIR/token`. (Shell
    /// builtins only: the CLI tests' PATH has nothing else.)
    pub fn record_tokens(&self) {
        std::fs::write(
            self.bin().join("vivaldi"),
            "#!/bin/sh\nprintf '%s|%s|' \"$XDG_ACTIVATION_TOKEN\" \"$DESKTOP_STARTUP_ID\" > \"$TESTDIR/token\"\n\
             printf '%s\\n' \"$*\" >> \"$TESTDIR/launched\"\n",
        )
        .unwrap();
    }

    /// What `record_tokens` recorded, waiting briefly for it.
    pub fn tokens(&self) -> Option<(String, String)> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let t = std::fs::read_to_string(self.root().join("token")).unwrap_or_default();
            if let Some((a, rest)) = t.split_once('|')
                && let Some((b, _)) = rest.split_once('|')
            {
                return Some((a.to_string(), b.to_string()));
            }
            if Instant::now() > deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Makes the fake browser record its last argument exactly, for `arg`.
    pub fn record_arg(&self) {
        // A nul marks the end, so half a write isn't taken for the whole.
        std::fs::write(
            self.bin().join("vivaldi"),
            "#!/bin/sh\nfor a; do :; done\nprintf '%s\\0' \"$a\" > \"$TESTDIR/arg\"\n",
        )
        .unwrap();
    }

    /// What `record_arg` recorded, waiting briefly for it.
    pub fn arg(&self) -> Option<Vec<u8>> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let mut got = std::fs::read(self.root().join("arg")).unwrap_or_default();
            if got.pop() == Some(0) {
                return Some(got);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// Opens `link` and returns the last argument the browser got, exactly.
    pub fn opened(&self, link: &OsStr) -> Vec<u8> {
        let _ = std::fs::remove_file(self.root().join("arg"));
        self.record_arg();
        let out = self.command(BIN).arg(link).output().unwrap();
        self.arg()
            .unwrap_or_else(|| panic!("no browser started: {}", String::from_utf8_lossy(&out.stderr)))
    }

    pub fn stdout(&self, args: &[&str]) -> String {
        String::from_utf8(self.run(args).stdout).unwrap()
    }

    /// Lines the fake browser recorded, waiting briefly for the detached
    /// process to write them.
    pub fn launched(&self, expect_lines: usize) -> Vec<String> {
        let path = self.root().join("launched");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let raw = std::fs::read(&path).unwrap_or_default();
            let text = String::from_utf8_lossy(&raw);
            let lines: Vec<String> = text.lines().map(String::from).collect();
            if lines.len() >= expect_lines || Instant::now() > deadline {
                return lines;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.log_path()).unwrap_or_default()
    }
}

/// The fixture rules with top-level `key = ...` lines replaced (each is on
/// one line in the fixture).
pub fn rules_with(top: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for line in FIXTURE_RULES.lines() {
        let key = line.split(" = ").next().unwrap_or("");
        match top.iter().find(|(k, _)| *k == key) {
            Some((k, v)) => out += &format!("{k} = {v}\n"),
            None => {
                out += line;
                out.push('\n');
            }
        }
    }
    out
}

/// Calls that acquire something new: a file, a socket, a directory entry.
/// After start-up the picker should need none of them (see "ready" in
/// picker.rs), only descriptors it holds and fork/exec of paths it found.
pub const ACQUIRING: &[&str] = &[
    "open",
    "openat",
    "openat2",
    "creat",
    "socket",
    "connect",
    "bind",
    "mkdir",
    "mkdirat",
    "rename",
    "renameat",
    "renameat2",
    "unlink",
    "unlinkat",
    "link",
    "linkat",
    "symlink",
    "symlinkat",
    "chmod",
    "fchmodat",
    "truncate",
];

/// Calls in an `strace -f` log, by this process and its threads (not the
/// processes it starts), after it wrote the "ready" trace mark.
pub fn acquired_after_ready(log: &str) -> Vec<String> {
    let mut ours = std::collections::HashSet::new();
    let mut ready = false;
    let mut found = Vec::new();
    for line in log.lines() {
        // strace pads the pid: "123   openat(...)".
        let Some((pid, rest)) = line.split_once(' ') else {
            continue;
        };
        let rest = rest.trim_start();
        if ours.is_empty() {
            ours.insert(pid.to_string());
        }
        if !ours.contains(pid) {
            continue; // a browser or clipboard tool we started
        }
        let call = rest.split('(').next().unwrap_or("");
        if call.starts_with("clone")
            && rest.contains("CLONE_THREAD")
            && let Some(tid) = rest.rsplit("= ").next()
        {
            ours.insert(tid.trim().to_string());
        }
        if rest.starts_with("write(2, \"ready\"") {
            ready = true;
        } else if ready && ACQUIRING.contains(&call) {
            found.push(line.to_string());
        }
    }
    assert!(
        ready || !log.contains("write(2, 0x"),
        "strace couldn't read the picker's memory, which it makes non-dumpable: \
         run the tests as root, or give strace CAP_SYS_PTRACE \
         (sudo setcap cap_sys_ptrace+ep \"$(command -v strace)\")"
    );
    assert!(ready, "no ready mark in the trace");
    found
}

/// `strace` set up to log, to `log`, what `acquired_after_ready` checks
/// (the program and its arguments still to add), or None if there's no
/// strace.
pub fn strace(log: &Path) -> Option<Command> {
    if Command::new("strace").arg("-V").output().is_err() {
        eprintln!("note: no strace; skipping");
        return None;
    }
    let mut cmd = Command::new("strace");
    cmd.args(["-f", "-qq", "-o"])
        .arg(log)
        .arg(format!("-etrace={},clone,clone3,write", ACQUIRING.join(",")))
        .args(["-E", "BROWSER_PICKER_TRACE=1"]);
    Some(cmd)
}

/// A stand-in clipboard tool, named `name`, first on the fixture's `$PATH`:
/// writes what it's given to `$TESTDIR/clip` and lists the descriptors it
/// inherited in `$TESTDIR/clipfds`. (A real one stays behind to serve the
/// selection.)
pub fn fake_clipboard_tool(f: &Fixture, name: &str) {
    let clip = f.bin().join(name);
    std::fs::write(
        &clip,
        "#!/bin/sh\nls -l /proc/$$/fd > \"$TESTDIR/clipfds\"\ncat > \"$TESTDIR/clip\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&clip, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Checks what the stand-in clipboard tool got: `text`, and no descriptors
/// but stdin (a pipe) and /dev/null.
pub fn check_copied(f: &Fixture, text: &str) {
    let copied = std::fs::read_to_string(f.root().join("clip")).expect("clipboard tool ran");
    assert_eq!(copied, text);
    let fds = std::fs::read_to_string(f.root().join("clipfds")).unwrap();
    assert!(
        !fds.contains("socket:") && fds.matches("pipe:").count() == 1,
        "clipboard tool inherited:\n{fds}"
    );
}

/// What the picker, run with `BROWSER_PICKER_TRACE=1`, said on stderr that
/// it found in each clipboard ("Clipboard: a link").
pub fn clipboards(stderr: &str) -> Vec<String> {
    let mut found: Vec<String> = stderr
        .lines()
        .filter_map(|l| l.split(" ms  ").nth(1))
        .filter(|l| l.starts_with("Clipboard: ") || l.starts_with("Primary: "))
        .map(String::from)
        .collect();
    found.sort();
    found
}
