//! Side effects: launching the browser, the decision log, the clipboard,
//! `--install` and `--edit`.

use std::ffi::OsString;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::browsers::LOG_MAX_BYTES;
use crate::config::Config;
use crate::discover::{Target, expand_user, home, self_exe, which};
use crate::quote::{repr, shell_join, shell_quote};
use crate::schemes;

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

static DEV_NULL: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();

/// Opens what launching will need, so launching itself opens nothing:
/// `/dev/null`, kept for the browser's (and clipboard tools') stdio.
pub fn prepare() {
    if let Ok(f) = std::fs::File::options().read(true).write(true).open("/dev/null") {
        let _ = DEV_NULL.set(f);
    }
}

/// `/dev/null` for a child's stdio: a duplicate of the one `prepare`
/// opened.
fn null() -> Stdio {
    DEV_NULL
        .get()
        .and_then(|f| f.try_clone().ok())
        .map_or_else(Stdio::null, Stdio::from)
}

/// Lets whatever started us finish now, not once someone has picked. A
/// launcher that waits for its handler (xdg-open does, outside GNOME and
/// KDE) holds the link on its own command line while it waits, where any
/// user can read it. Forks: the parent exits 0 at once, and the child
/// carries on, with stdin and stdout on `/dev/null` so a caller reading
/// them isn't held either; stderr too if it's a pipe (but not the journal,
/// a file or a terminal, where messages are wanted). Call before starting
/// any thread.
pub fn detach() {
    // SAFETY: no other thread exists yet, so the child is a whole copy;
    // the parent leaves with _exit, skipping nothing it needs.
    match unsafe { libc::fork() } {
        0 => {
            if let Some(null) = DEV_NULL.get() {
                use std::os::fd::AsRawFd;
                // SAFETY: dup2 onto the standard descriptors.
                unsafe {
                    libc::dup2(null.as_raw_fd(), 0);
                    libc::dup2(null.as_raw_fd(), 1);
                    let mut st: libc::stat = std::mem::zeroed();
                    if libc::fstat(2, &mut st) == 0 && st.st_mode & libc::S_IFMT == libc::S_IFIFO {
                        libc::dup2(null.as_raw_fd(), 2);
                    }
                }
            }
        }
        -1 => {} // can't: carry on in the foreground
        _ => unsafe { libc::_exit(0) },
    }
}

/// Starts the browser detached: its own session, no inherited descriptors,
/// stdio on /dev/null, never through a shell. Spawn failures (such as a
/// missing executable) are returned.
pub fn launch(t: &Target, urls: &[OsString], token: &TokenEnv) -> std::io::Result<Child> {
    // Every link starts with its scheme (or a space or control character),
    // so none can start with `-`; checked anyway, as the browser would read
    // one as an option. The error goes to stderr, so it doesn't show the link.
    if urls.iter().any(|u| u.as_bytes().starts_with(b"-")) {
        return Err(std::io::Error::other("not a link: it starts with '-'"));
    }
    let argv = t.command(urls);
    // The path found at start-up, under the name the browser expects.
    let mut cmd = Command::new(&t.exe);
    cmd.arg0(&argv[0])
        .args(&argv[1..])
        .stdin(null())
        .stdout(null())
        .stderr(null());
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
    // SAFETY: setsid is async-signal-safe.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    no_inherited_fds(&mut cmd);
    cmd.spawn()
}

/// Descriptors other libraries opened without close-on-exec (the display
/// connection, FLTK's wake-up pipe) mustn't leak into a child. Marks them
/// close-on-exec rather than closing them: closing would also close the pipe
/// that reports a failed exec back to spawn().
fn no_inherited_fds(cmd: &mut Command) {
    const CLOSE_RANGE_CLOEXEC: u32 = 1 << 2;
    // SAFETY: close_range is async-signal-safe.
    unsafe {
        cmd.pre_exec(|| {
            libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, CLOSE_RANGE_CLOEXEC);
            Ok(())
        });
    }
}

unsafe extern "C" {
    fn tzset();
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

/// Printed on every run that logs: links can carry login and one-time
/// tokens, so the log is for debugging, not for leaving on.
pub const LOG_WARNING: &str = "browser-picker: warning: the decision log is on (log = true in rules.toml). \
It records every link in full, with any tokens in them: turn it off once you're done debugging.";

/// The decision log, opened once at start-up (so nothing later has to
/// create or open files), or nothing if logging is off or it can't be
/// opened. Links are private: the directory is made 0700 and the files
/// 0600 (an existing one anyone else could read is fixed before anything
/// is added or rotated), and a symlink in the log's place isn't followed.
pub struct Log(Option<std::fs::File>);

impl Log {
    pub fn open(cfg: &Config) -> Log {
        if !cfg.log {
            return Log(None);
        }
        let path = log_path();
        Log((|| -> std::io::Result<std::fs::File> {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            if let Some(dir) = path.parent() {
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(dir)?;
            }
            let private = std::fs::Permissions::from_mode(0o600);
            if let Ok(m) = path.symlink_metadata()
                && m.is_file()
                && m.permissions().mode() & 0o077 != 0
            {
                std::fs::set_permissions(&path, private.clone())?;
            }
            if path.metadata().is_ok_and(|m| m.len() > LOG_MAX_BYTES) {
                let mut rotated = path.clone().into_os_string();
                rotated.push(".1");
                std::fs::rename(&path, rotated)?;
            }
            // Load the time zone now, not at the first timestamp.
            // SAFETY: tzset only reads the environment and tzdata.
            unsafe { tzset() };
            let f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&path)?;
            if f.metadata()?.permissions().mode() & 0o077 != 0 {
                f.set_permissions(private)?;
            }
            Ok(f)
        })()
        .ok())
    }

    /// One line. Failures are ignored.
    pub fn write(&self, msg: &str) {
        if let Some(mut f) = self.0.as_ref() {
            let _ = writeln!(f, "{} {msg}", timestamp());
        }
    }
}

/// A clipboard tool found on `$PATH`.
pub struct ClipboardTool {
    exe: PathBuf,
    args: &'static [&'static str],
}

/// The clipboard tools present, best first: wl-copy (on Wayland), xclip,
/// xsel. Looked up once, ahead of time, so copying needn't search `$PATH`.
pub fn clipboard_tools() -> Vec<ClipboardTool> {
    let mut cands: Vec<(&str, &'static [&'static str])> = vec![];
    if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
        cands.push(("wl-copy", &[]));
    }
    cands.push(("xclip", &["-selection", "clipboard"]));
    cands.push(("xsel", &["--clipboard", "--input"]));
    cands
        .into_iter()
        .filter_map(|(name, args)| {
            Some(ClipboardTool {
                exe: which(name)?,
                args,
            })
        })
        .collect()
}

/// Copies through the first of `tools` that works, so the text outlives
/// this process.
pub fn copy_external(tools: &[ClipboardTool], text: &[u8]) -> bool {
    for t in tools {
        let mut cmd = Command::new(&t.exe);
        cmd.args(t.args)
            .stdin(Stdio::piped())
            .stdout(null())
            .stderr(null());
        no_inherited_fds(&mut cmd);
        let child = cmd.spawn();
        let Ok(mut child) = child else { continue };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text);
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

/// Our two desktop entries, by the name that windows carry too: that is how
/// a dock matches a window to its launcher.
pub const APP_ID: &str = "browser-picker";
pub const CLIPBOARD_APP_ID: &str = "browser-picker-clipboard";

const ICON: &[u8] = include_bytes!("../assets/browser-picker.svg");

/// The link handler. Hidden, as opening it without a link does nothing.
///
/// `StartupNotify`: GLib-based launchers pass an activation token only to
/// entries that have it. Without one, a browser that a rule picks may not
/// come forward from another workspace.
const DESKTOP_ENTRY: &str = "\
[Desktop Entry]
Type=Application
Name=Browser Picker
Comment=Choose which browser profile opens a link
Exec={exec} -- %U
Icon={icon}
Terminal=false
StartupNotify=true
NoDisplay=true
Categories=Network;WebBrowser;
MimeType={types};
";

/// The launcher people see. `%U` is for docks that take a dropped link.
/// "Edit Rules" doesn't run `--edit`: that may be a terminal editor, and an
/// entry's actions can't ask for a terminal of their own.
const CLIPBOARD_ENTRY: &str = "\
[Desktop Entry]
Type=Application
Name=Open Copied Link
Comment=Choose which browser profile opens the link you copied
Exec={exec} --from-clipboard -- %U
Icon={icon}
Terminal=false
StartupNotify=true
StartupWMClass=browser-picker-clipboard
Categories=Network;
Keywords=browser;clipboard;link;paste;url;
Actions=primary;edit;

[Desktop Action primary]
Name=Open Selected Text
Exec={exec} --from-clipboard=primary

[Desktop Action edit]
Name=Edit Rules
Exec=xdg-open {rules}
";

fn is_executable(p: &Path) -> bool {
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    // SAFETY: c is a valid NUL-terminated path.
    unsafe { libc::access(c.as_ptr(), libc::X_OK) == 0 }
}

/// One argument of a desktop entry's `Exec` key, quoted as the Desktop
/// Entry spec says: `%` doubled; quoted if it holds a reserved character,
/// with `"`, `` ` ``, `$` and `\` backslash-escaped inside the quotes; then
/// every backslash doubled again, as the key is itself an escaped string.
/// `None` for control characters, which can't be written.
fn desktop_exec_arg(s: &str) -> Option<String> {
    if s.chars().any(char::is_control) {
        return None;
    }
    let s = s.replace('%', "%%");
    let reserved = |c: char| " \t\n\"'\\><~|&;$*?#()`".contains(c);
    if !s.chars().any(reserved) {
        return Some(s);
    }
    let mut q = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            q.push('\\');
        }
        q.push(c);
    }
    q.push('"');
    Some(q.replace('\\', "\\\\"))
}

/// Fills in an entry's `{name}`s in one pass, as a value could itself hold one.
fn fill(entry: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = entry;
    while let Some((before, (name, after))) = rest
        .split_once('{')
        .and_then(|(b, a)| Some((b, a.split_once('}')?)))
    {
        out.push_str(before);
        out.push_str(values.iter().find(|(n, _)| *n == name).map_or("", |(_, v)| v));
        rest = after;
    }
    out + rest
}

/// Writes `data` to `file`, making its directory. Says so if it can't.
fn write_file(file: &Path, data: &[u8]) -> bool {
    let r = file
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(file, data));
    if let Err(e) = &r {
        eprintln!("browser-picker: cannot write {}: {e}", file.display());
    }
    r.is_ok()
}

/// Takes us out of `file` (a mimeapps.list) as the handler for schemes we
/// refuse. Returns the MIME types removed; no such file is nothing to do.
fn unregister_refused(file: &Path, app: &str) -> std::io::Result<Vec<String>> {
    // Followed to the real file, so a symlinked one stays a symlink.
    let file = match file.canonicalize() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        r => r?,
    };
    let (text, removed) = schemes::without_refused(&std::fs::read_to_string(&file)?, app);
    if !removed.is_empty() {
        // Replaced in one step: it holds every other default application too.
        let mut tmp = file.clone().into_os_string();
        tmp.push(format!(".browser-picker-{}", std::process::id()));
        let replaced = std::fs::write(&tmp, text)
            .and_then(|()| std::fs::set_permissions(&tmp, file.metadata()?.permissions()))
            .and_then(|()| std::fs::rename(&tmp, &file));
        if replaced.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        replaced?;
    }
    Ok(removed)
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
    let dir = apps_dir();
    let name = &format!("{APP_ID}.desktop");
    let desktop = dir.join(name);
    let launcher = dir.join(format!("{CLIPBOARD_APP_ID}.desktop"));
    let icon = xdg("XDG_DATA_HOME", ".local/share").join("icons/hicolor/scalable/apps/browser-picker.svg");
    let rules = config_path();
    let paths = [&me, &rules, &icon].map(|p| p.to_string_lossy());
    let [Some(exec), Some(rules), Some(_)] = paths.each_ref().map(|p| desktop_exec_arg(p)) else {
        let odd = paths.iter().find(|p| desktop_exec_arg(p).is_none());
        eprintln!(
            "browser-picker: can't name {} in a desktop entry",
            repr(odd.map_or("", |p| p))
        );
        return 1;
    };
    let types = schemes::registered_types();
    let joined = types.join(";");
    // The icon by its path, not its name: found at once, whatever a desktop
    // has cached of its icon directories. Not an Exec key, so less quoting.
    let icon_value = paths[2].replace('\\', "\\\\");
    let values = [
        ("exec", exec.as_str()),
        ("rules", &rules),
        ("icon", &icon_value),
        ("types", &joined),
    ];
    let entry = fill(DESKTOP_ENTRY, &values);
    for (file, data) in [
        (&icon, ICON),
        (&desktop, entry.as_bytes()),
        (&launcher, fill(CLIPBOARD_ENTRY, &values).as_bytes()),
    ] {
        if !write_file(file, data) {
            return 1;
        }
        println!("wrote {}", file.display());
    }
    let dir_s = dir.to_string_lossy().into_owned();
    let run = |c: &[&str]| {
        if which(c[0]).is_none() {
            println!("skipped (not installed): {}", shell_join(c));
            return;
        }
        // Say so first: xdg-settings can take seconds, and silence looks
        // like a hang. Rust's stdout flushes at each newline, even to a pipe.
        println!("running: {}", shell_join(c));
        let start = Instant::now();
        let result = Command::new(c[0]).args(&c[1..]).stdin(Stdio::null()).output();
        let secs = start.elapsed().as_secs_f64();
        match result {
            Ok(o) if o.status.success() => println!("  ok ({secs:.1} s)"),
            Ok(o) => println!(
                "  failed ({}, {secs:.1} s): {}",
                o.status,
                String::from_utf8_lossy(&o.stderr).trim()
            ),
            Err(e) => println!("  failed: {e}"),
        }
    };
    run(&["xdg-settings", "set", "default-web-browser", name]);
    let mut xdg_mime = vec!["xdg-mime", "default", name];
    xdg_mime.extend(types.iter().map(String::as_str));
    run(&xdg_mime);

    // xdg-settings also registers us for schemes we refuse, both in our
    // desktop entry and in mimeapps.list: put both right, before
    // update-desktop-database caches the entry.
    if !write_file(&desktop, entry.as_bytes()) {
        return 1;
    }
    let lists = [
        xdg("XDG_CONFIG_HOME", ".config").join("mimeapps.list"),
        dir.join("mimeapps.list"), // where older xdg-utils wrote
    ];
    for list in lists {
        match unregister_refused(&list, name) {
            Ok(removed) if removed.is_empty() => {}
            Ok(removed) => println!("removed from {}: {}", list.display(), removed.join(", ")),
            Err(e) => println!("warning: cannot tidy {}: {e}", list.display()),
        }
    }
    run(&["update-desktop-database", &dir_s]);
    if let Some(b) = std::env::var_os("BROWSER").filter(|b| !b.is_empty()) {
        println!(
            "note: $BROWSER is set to {}; some programs use it instead of the desktop default.",
            crate::quote::repr(&b.to_string_lossy())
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
                    crate::quote::repr(&val)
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
    eprintln!("browser-picker: cannot run {}: {e}", crate::quote::repr(&argv[0]));
    71 // EX_OSERR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_exec_quoting() {
        assert_eq!(desktop_exec_arg("/usr/bin/bp").unwrap(), "/usr/bin/bp");
        assert_eq!(desktop_exec_arg("/a 100%/bp").unwrap(), r#""/a 100%%/bp""#);
        // `$` escaped inside the quotes, and that backslash doubled again.
        assert_eq!(desktop_exec_arg("/a$b/bp").unwrap(), r#""/a\\$b/bp""#);
        assert_eq!(desktop_exec_arg("/a\\b").unwrap(), r#""/a\\\\b""#);
        assert!(desktop_exec_arg("/a\nb").is_none());
    }

    #[test]
    fn a_value_filled_in_is_not_filled_in_again() {
        let values = [("a", "/x{b}y"), ("b", "B")];
        assert_eq!(fill("1{a}2{b}3\n", &values), "1/x{b}y2B3\n");
    }
}
