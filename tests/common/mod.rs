//! Test fixture: a temporary HOME with six fake Vivaldi profiles, a fake
//! `vivaldi` on `$PATH` that records its arguments, and the fixture
//! rules.toml. No DISPLAY, so the picker can't open: wherever the real
//! program would show it, it falls back to the suggested (or first) target.

#![allow(dead_code)]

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

    pub fn run(&self, args: &[&str]) -> Output {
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

    pub fn stdout(&self, args: &[&str]) -> String {
        String::from_utf8(self.run(args).stdout).unwrap()
    }

    /// The Python reference implementation, if a Python 3.11+ is available
    /// (`BROWSER_PICKER_PYTHON` overrides `python3`).
    pub fn run_python(&self, args: &[&str]) -> Option<Output> {
        let py = python()?;
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("reference/browser-picker");
        Some(self.command(&py).arg(script).args(args).output().unwrap())
    }

    /// Lines the fake browser recorded, waiting briefly for the detached
    /// process to write them.
    pub fn launched(&self, expect_lines: usize) -> Vec<String> {
        let path = self.root().join("launched");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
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

pub fn python() -> Option<String> {
    let py = std::env::var("BROWSER_PICKER_PYTHON").unwrap_or_else(|_| "python3".into());
    let ok = Command::new(&py)
        .args(["-c", "import sys, tomllib; sys.exit(sys.version_info < (3, 11))"])
        .output()
        .is_ok_and(|o| o.status.success());
    if ok {
        // Absolute, since the fixture's PATH only has the fake browser.
        let out = Command::new(&py)
            .args(["-c", "import sys; print(sys.executable)"])
            .output()
            .ok()?;
        Some(String::from_utf8(out.stdout).ok()?.trim().to_string())
    } else {
        eprintln!("note: no Python 3.11+ found; skipping comparison with the reference");
        None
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
