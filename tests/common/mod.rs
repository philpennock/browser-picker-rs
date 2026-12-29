//! Test fixture: a temporary HOME with six fake Vivaldi profiles, a fake
//! `vivaldi` on `$PATH` that records its arguments, and the fixture
//! rules.toml. No DISPLAY, so the picker can't open: wherever the real
//! program would show it, it falls back to the suggested (or first) target.

#![allow(dead_code)]

use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

pub const BIN: &str = env!("CARGO_BIN_EXE_browser-picker");
pub const FIXTURE_RULES: &str = include_str!("../fixtures/rules.toml");
/// Two download tools as the config defines them, neither installed.
pub const TOOLS: &str = "
[tools.uget]
label = 'uGet'
icon = 'uget-icon'
key = 'u'
cmdline = ['uget-gtk', '--', '{urls}']
[tools.kget]
cmdline = ['kget', '--', '{urls}']
";
const LOCAL_STATE: &str = include_str!("../fixtures/Local State");

/// How long to wait for something that has to happen. It's this long because a
/// busy machine can stall for many seconds, and it costs nothing when all is
/// well, as nobody waits longer than they need to.
pub const LIMIT: Duration = Duration::from_secs(30);

/// Calls `look` until it returns something, and returns that, or None if it
/// hasn't within `LIMIT`.
pub fn wait_for<T>(mut look: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + LIMIT;
    loop {
        // Before looking, so that there's always a look after a long stall.
        let late = Instant::now() > deadline;
        let seen = look();
        if seen.is_some() || late {
            return seen;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Waits for `cond` to hold, and returns whether it did within `LIMIT`.
pub fn wait_until(mut cond: impl FnMut() -> bool) -> bool {
    wait_for(|| cond().then_some(())).is_some()
}

/// Waits for `child` to exit, and returns its exit code (-1 if a signal ended
/// it). Kills it and panics if it doesn't exit.
pub fn exit_code(child: &mut Child) -> i32 {
    let Some(status) = wait_for(|| child.try_wait().unwrap()) else {
        let _ = child.kill();
        let _ = child.wait();
        panic!("it didn't exit");
    };
    status.code().unwrap_or(-1)
}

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
        f.set_program(
            "vivaldi",
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$TESTDIR/launched\"\n",
        );
        f.set_rules(rules);
        f
    }

    /// Another fake browser on `$PATH`, named `cmd`, that records
    /// `cmd: <args>` in `TESTDIR/launched`.
    pub fn add_browser(&self, cmd: &str) {
        self.set_program(
            cmd,
            "#!/bin/sh\nprintf '%s: %s\\n' \"${0##*/}\" \"$*\" >> \"$TESTDIR/launched\"\n",
        );
    }

    /// Writes `script` as the program `name` on `$PATH`, replacing any there.
    ///
    /// A shell writes the file, because this process must never have it open
    /// for writing. Tests run in parallel, and a process that another test
    /// starts at that moment holds a copy of the descriptor until its exec.
    /// Until then the kernel refuses to run the script: "Text file busy".
    pub fn set_program(&self, name: &str, script: &str) {
        let status = Command::new("/bin/sh")
            .args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"])
            .arg(self.bin().join(name))
            .arg(script)
            .status()
            .unwrap();
        assert!(status.success(), "could not write the fake {name}: {status}");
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

    pub fn command(&self, program: &str) -> Command {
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

    /// As `run`, but killed after `LIMIT`, and with no more than `memory`
    /// bytes to use.
    pub fn run_bounded(&self, args: &[&str], memory: libc::rlim_t) -> Output {
        let mut c = self.command(BIN);
        c.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // SAFETY: setrlimit is async-signal-safe.
        unsafe {
            c.pre_exec(move || {
                let max = libc::rlimit {
                    rlim_cur: memory,
                    rlim_max: memory,
                };
                match libc::setrlimit(libc::RLIMIT_AS, &max) {
                    0 => Ok(()),
                    _ => Err(std::io::Error::last_os_error()),
                }
            });
        }
        let mut child = c.spawn().unwrap();
        exit_code(&mut child);
        child.wait_with_output().unwrap()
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
        self.set_program(
            "vivaldi",
            "#!/bin/sh\nprintf '%s|%s|' \"$XDG_ACTIVATION_TOKEN\" \"$DESKTOP_STARTUP_ID\" > \"$TESTDIR/token\"\n\
             printf '%s\\n' \"$*\" >> \"$TESTDIR/launched\"\n",
        );
    }

    /// What `record_tokens` recorded, once it has.
    pub fn tokens(&self) -> Option<(String, String)> {
        wait_for(|| {
            let t = std::fs::read_to_string(self.root().join("token")).ok()?;
            let (a, rest) = t.split_once('|')?;
            let (b, _) = rest.split_once('|')?;
            Some((a.to_string(), b.to_string()))
        })
    }

    /// Makes the fake browser record what it's given, then `end` (in shell)
    /// the first time, and end well after that.
    pub fn fail_once(&self, end: &str) {
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$TESTDIR/launched\"\n\
             [ -e \"$TESTDIR/failed\" ] && exit 0\n: > \"$TESTDIR/failed\"\n{end}\n"
        );
        self.set_program("vivaldi", &script);
    }

    /// Makes the fake browser record its last argument exactly, for `arg`.
    pub fn record_arg(&self) {
        // A nul marks the end, so half a write isn't taken for the whole.
        self.set_program(
            "vivaldi",
            "#!/bin/sh\nfor a; do :; done\nprintf '%s\\0' \"$a\" > \"$TESTDIR/arg\"\n",
        );
    }

    /// What `record_arg` recorded, once it has.
    pub fn arg(&self) -> Option<Vec<u8>> {
        wait_for(|| {
            let mut got = std::fs::read(self.root().join("arg")).ok()?;
            (got.pop() == Some(0)).then_some(got)
        })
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

    /// Lines the fake browser recorded, once there are `expect_lines` whole
    /// ones, or whatever there is after `LIMIT`.
    pub fn launched(&self, expect_lines: usize) -> Vec<String> {
        let read = || {
            let raw = std::fs::read(self.root().join("launched")).unwrap_or_default();
            String::from_utf8_lossy(&raw).into_owned()
        };
        wait_until(|| read().matches('\n').count() >= expect_lines);
        read().lines().map(String::from).collect()
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(self.log_path()).unwrap_or_default()
    }
}

/// A link `len` bytes long.
pub fn link_of(len: usize) -> Vec<u8> {
    let mut link = b"https://example.org/".to_vec();
    link.resize(len, b'a');
    link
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
        .arg(format!(
            "-etrace={},clone,clone3,write,alarm,setitimer",
            ACQUIRING.join(",")
        ))
        .args(["-E", "BROWSER_PICKER_TRACE=1"]);
    Some(cmd)
}

/// What `ps` shows of a picker that stays to hold the clipboard.
pub const HOLDING: &str = "browser-picker [holding clipboard until next copy, at most 5 minutes]";

/// A process's command line, as `ps` shows it.
pub fn command_line(pid: u32) -> String {
    let line = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let line = String::from_utf8_lossy(&line).replace('\0', " ");
    line.trim_end().to_string()
}

/// What a picker has open, in order. The picker is non-dumpable, so only
/// root may look; to anyone else it seems to have what it should.
pub fn descriptors(pid: u32) -> Vec<String> {
    let dir = format!("/proc/{pid}/fd");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("note: not root; not checking which descriptors are kept");
        return ["/dev/null", "/dev/null", "/dev/null", "socket:"]
            .map(String::from)
            .into();
    };
    let mut fds: Vec<u32> = entries
        .map(|e| e.unwrap().file_name().to_str().unwrap().parse().unwrap())
        .collect();
    fds.sort();
    fds.iter()
        .map(|fd| std::fs::read_link(format!("{dir}/{fd}")).unwrap())
        .map(|to| to.display().to_string())
        .collect()
}

/// Waits until `pid` is a picker that has nothing left to do but hold the
/// clipboard, and checks what it has kept: the connection to the display,
/// and no link where other users could see one.
pub fn check_holding(pid: u32) {
    let holding = wait_until(|| command_line(pid) == HOLDING);
    assert!(holding, "not holding: {:?}", command_line(pid));
    // Besides the standard three, which may be the test's own.
    let open = descriptors(pid).split_off(3);
    assert!(
        matches!(&open[..], [one] if one.starts_with("socket:")),
        "still open: {open:?}"
    );
}

/// Checks, in a trace from `strace`, that the kernel was asked to end the
/// process after five minutes.
pub fn check_time_limit(log: &str) {
    let set = ["alarm(300)", "it_value={tv_sec=300,"];
    assert!(
        log.lines().any(|l| set.iter().any(|s| l.contains(s))),
        "no time limit on holding the clipboard:\n{log}"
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
