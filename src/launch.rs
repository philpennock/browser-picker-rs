//! Side effects: launching the browser, the decision log, the clipboard,
//! `--install` and `--edit`.

use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::browsers::LOG_MAX_BYTES;
use crate::config::Config;
use crate::discover::{Target, expand_user, home, self_exe, which};
use crate::pyfmt::{shell_join, shell_quote};

/// `$VAR`, or `~/<default>` when it's unset or empty (XDG spec).
pub fn xdg(var: &str, default: &str) -> PathBuf {
    match std::env::var_os(var) {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => home().join(default),
    }
}

pub fn config_path() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
        .join("browser-picker")
        .join("rules.toml")
}

fn log_path() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state")
        .join("browser-picker")
        .join("log")
}

fn apps_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("applications")
}

/// Starts the browser detached: its own session, no inherited descriptors,
/// stdio on /dev/null, never through a shell. Spawn failures (such as a
/// missing executable) are returned.
/// What the browser is told about activation, in `XDG_ACTIVATION_TOKEN`
/// and (as GLib does) `DESKTOP_STARTUP_ID`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum TokenEnv {
    /// Whatever we were started with (no picker, or nothing to say).
    #[default]
    Inherit,
    /// A token for the pick, so the browser's window can be raised.
    #[cfg_attr(not(feature = "wayland"), allow(dead_code))]
    Token(String),
    /// The picker used up the token we were given: don't pass it on.
    Clear,
}

pub fn launch(t: &Target, urls: &[String], token: &TokenEnv) -> std::io::Result<()> {
    let argv = t.command(urls);
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    const TOKEN_VARS: [&str; 2] = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];
    match token {
        TokenEnv::Inherit => {}
        TokenEnv::Token(t) => {
            for v in TOKEN_VARS {
                cmd.env(v, t);
            }
        }
        TokenEnv::Clear => {
            for v in TOKEN_VARS {
                cmd.env_remove(v);
            }
        }
    }
    // Descriptors other libraries opened without close-on-exec (such as a
    // display connection) mustn't leak into the browser. Mark them
    // close-on-exec rather than closing them: closing would also close the
    // pipe that reports a failed exec back to spawn().
    const CLOSE_RANGE_CLOEXEC: u32 = 1 << 2;
    // SAFETY: setsid and close_range are async-signal-safe.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, CLOSE_RANGE_CLOEXEC);
            Ok(())
        });
    }
    cmd.spawn().map(drop)
}

fn timestamp() -> String {
    // SAFETY: localtime_r writes into tm; strftime into buf, bounded.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        let mut buf = [0u8; 32];
        let n = libc::strftime(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c"%Y-%m-%dT%H:%M:%S".as_ptr(),
            &tm,
        );
        String::from_utf8_lossy(&buf[..n]).into_owned()
    }
}

/// One line in the decision log, unless the config turned it off. Failures
/// are ignored.
pub fn log(cfg: &Config, msg: &str) {
    if !cfg.log {
        return;
    }
    let path = log_path();
    let _ = (|| -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        if path.metadata().is_ok_and(|m| m.len() > LOG_MAX_BYTES) {
            let mut rotated = path.clone().into_os_string();
            rotated.push(".1");
            std::fs::rename(&path, rotated)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        writeln!(f, "{} {msg}", timestamp())
    })();
}

/// Copies through wl-copy (on Wayland), xclip or xsel, so the text outlives
/// this process.
pub fn copy_external(text: &str) -> bool {
    let mut cands: Vec<&[&str]> = vec![];
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
        cands.push(&["wl-copy"]);
    }
    cands.push(&["xclip", "-selection", "clipboard"]);
    cands.push(&["xsel", "--clipboard", "--input"]);
    for c in cands {
        let Some(exe) = which(c[0]) else { continue };
        let child = Command::new(exe)
            .args(&c[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = child else { continue };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        if status.is_some_and(|s| s.success()) {
            return true;
        }
    }
    false
}

const DESKTOP_ENTRY: &str = "\
[Desktop Entry]
Type=Application
Name=Browser Picker
Comment=Choose which browser profile opens a link
Exec={exec} %U
Icon=web-browser
Terminal=false
NoDisplay=true
Categories=Network;WebBrowser;
MimeType=x-scheme-handler/http;x-scheme-handler/https;text/html;application/xhtml+xml;
";

fn is_executable(p: &Path) -> bool {
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    // SAFETY: c is a valid NUL-terminated path.
    unsafe { libc::access(c.as_ptr(), libc::X_OK) == 0 }
}

pub fn cmd_install() -> i32 {
    let me = self_exe().unwrap_or_else(|| PathBuf::from("browser-picker"));
    let me_s = me.to_string_lossy().into_owned();
    if !is_executable(&me) {
        println!(
            "warning: {me_s} is not executable; run: chmod +x {}",
            shell_quote(&me_s)
        );
    }
    let exe = if me_s.chars().any(char::is_whitespace) {
        format!("\"{me_s}\"")
    } else {
        me_s.clone()
    };
    let dir = apps_dir();
    let desktop = dir.join("browser-picker.desktop");
    let written = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(&desktop, DESKTOP_ENTRY.replace("{exec}", &exe)));
    if let Err(e) = written {
        eprintln!("browser-picker: cannot write {}: {e}", desktop.display());
        return 1;
    }
    println!("wrote {}", desktop.display());
    let name = "browser-picker.desktop";
    let dir_s = dir.to_string_lossy().into_owned();
    let cmds: [Vec<&str>; 3] = [
        vec!["update-desktop-database", &dir_s],
        vec!["xdg-settings", "set", "default-web-browser", name],
        vec![
            "xdg-mime",
            "default",
            name,
            "x-scheme-handler/http",
            "x-scheme-handler/https",
            "text/html",
            "application/xhtml+xml",
        ],
    ];
    for c in cmds {
        if which(c[0]).is_none() {
            println!("skipped (not installed): {}", shell_join(&c));
            continue;
        }
        let status = match Command::new(c[0]).args(&c[1..]).stdin(Stdio::null()).output() {
            Ok(o) if o.status.success() => "ok".to_string(),
            Ok(o) => format!(
                "failed ({}) {}",
                o.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&o.stderr).trim()
            ),
            Err(e) => format!("failed ({e})"),
        };
        println!("{status}: {}", shell_join(&c));
    }
    if let Some(b) = std::env::var_os("BROWSER").filter(|b| !b.is_empty()) {
        println!(
            "note: $BROWSER is set to {}; some programs use it instead of the desktop default.",
            crate::pyfmt::repr(&b.to_string_lossy())
        );
    }
    let cp = config_path();
    if !cp.exists() {
        println!(
            "note: no rules yet; copy the sample rules.toml to {}",
            cp.display()
        );
    }
    0
}

/// `Path.resolve()` (non-strict): absolute, with symlinks resolved as far
/// as the path exists.
fn resolve(p: &Path) -> PathBuf {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    if let Ok(c) = abs.canonicalize() {
        return c;
    }
    match (abs.parent(), abs.file_name()) {
        (Some(parent), Some(name)) => resolve(parent).join(name),
        _ => abs,
    }
}

pub fn cmd_edit(config_file: &Path) -> i32 {
    const ENV_NAMES: &[&str] = &["BROWSER_PICKER_EDITOR", "VISUAL", "EDITOR"];
    const FALLBACKS: &[&str] = &[
        "sensible-editor",
        "editor",
        "hx",
        "helix",
        "nvim",
        "vim",
        "vi",
        "emacs",
        "mg",
        "jove",
        "joe",
        "nano",
    ];
    let mut argv: Vec<String> = if let Some((var, val)) = ENV_NAMES
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()).map(|s| (v, s)))
    {
        match shell_words::split(&val) {
            Ok(a) if !a.is_empty() => a,
            _ => {
                eprintln!(
                    "browser-picker: cannot make sense of ${var}: {}",
                    crate::pyfmt::repr(&val)
                );
                return 69; // EX_UNAVAILABLE
            }
        }
    } else if let Some(found) = FALLBACKS.iter().find_map(|f| which(f)) {
        vec![found.to_string_lossy().into_owned()]
    } else {
        eprintln!("browser-picker: unable to find a text editor to invoke");
        return 69; // EX_UNAVAILABLE
    };

    let base = Path::new(&argv[0])
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if ["vi", "vim", "nvim"].contains(&base) {
        argv.push(r"+/\[\[rules\]\]".into());
    }

    // Absolute, so it can't look like an option to editors that don't take
    // `--`.
    let config_file = resolve(&expand_user(&config_file.to_string_lossy()));
    if let Some(parent) = config_file.parent() {
        let _ = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent);
    }
    argv.push(config_file.to_string_lossy().into_owned());

    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    let e = Command::new(&argv[0]).args(&argv[1..]).exec();
    eprintln!("browser-picker: cannot run {}: {e}", crate::pyfmt::repr(&argv[0]));
    71 // EX_OSERR
}
