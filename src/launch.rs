//! Side effects: launching the browser, the decision log, the clipboard,
//! `--install` and `--edit`.

use std::ffi::OsString;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use crate::browsers::LOG_MAX_BYTES;
use crate::config::{Config, SCHEMA_JSON};
use crate::discover::{Target, expand_user, home, self_exe, which};
use crate::files::{OTHERS_MAX, read_regular, text};
use crate::lang::{self, Entry, Text};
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
/// `/dev/null`, kept for our own and the browser's stdio.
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

/// Puts the standard descriptors in `which` on `/dev/null`.
pub fn stdio_to_null(which: std::ops::Range<i32>) {
    use std::os::fd::AsRawFd;
    if let Some(null) = DEV_NULL.get() {
        for fd in which {
            // SAFETY: dup2 onto a standard descriptor.
            unsafe { libc::dup2(null.as_raw_fd(), fd) };
        }
    }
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
            // SAFETY: fstat fills in the struct.
            let pipe = unsafe {
                let mut st: libc::stat = std::mem::zeroed();
                libc::fstat(2, &mut st) == 0 && st.st_mode & libc::S_IFMT == libc::S_IFIFO
            };
            stdio_to_null(if pipe { 0..3 } else { 0..2 });
        }
        -1 => {} // can't: carry on in the foreground
        _ => unsafe { libc::_exit(0) },
    }
}

/// The most bytes of links the browser is given at once: 24 KiB. A running
/// Chromium takes 32 KiB from a new one, working directory and options
/// included, and is killed for more (docs/MAINTAINING.md).
pub const LONGEST: usize = 24 * 1024;

/// How many bytes of links there are, to hold against `LONGEST`.
pub fn size(links: &[OsString]) -> usize {
    links.iter().map(|l| l.len()).sum()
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
    // The picker doesn't let these through, but it may have failed to open.
    let size = size(urls);
    if size > LONGEST {
        let e = format!("too much to open: {size} bytes of links, and the most is {LONGEST}");
        return Err(std::io::Error::other(e));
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
    if lang::pango_var_is_ours() {
        cmd.env_remove(lang::PANGO_VAR);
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

/// How long a browser is watched for a failed start.
const START_LIMIT: Duration = Duration::from_secs(10);

/// Waits to see whether `browser`, just started, fails: how it ended if it
/// did, or None once it ends well (as one does that hands its links to a
/// running copy) or is still there after `START_LIMIT`. Sleeps meanwhile.
pub fn failed_start(browser: &mut Child) -> Option<ExitStatus> {
    // SAFETY: a plain system call. The browser hasn't been waited for (or
    // try_wait has its status already), so the pid is still its own.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, browser.id(), 0) } as i32;
    let mut ended = libc::pollfd {
        fd, // if it's -1, poll only sleeps, so we'd hear of a failure late
        events: libc::POLLIN,
        revents: 0,
    };
    let deadline = Instant::now() + START_LIMIT;
    let status = loop {
        if let Some(status) = browser.try_wait().ok()? {
            break Some(status);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break None;
        }
        // SAFETY: one pollfd, as said. Rounded up, so as not to spin.
        unsafe { libc::poll(&mut ended, 1, left.as_millis() as i32 + 1) };
    };
    if fd >= 0 {
        // SAFETY: ours, and used no more.
        unsafe { libc::close(fd) };
    }
    status.filter(|s| !s.success())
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
{comment}Exec={exec} -- %U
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
{launcher}{launcher_comment}Exec={exec} --from-clipboard -- %U
Icon={icon}
Terminal=false
StartupNotify=true
StartupWMClass=browser-picker-clipboard
Categories=Network;
{keywords}Actions=primary;edit;

[Desktop Action primary]
{selected}Exec={exec} --from-clipboard=primary

[Desktop Action edit]
{edit_rules}Exec=xdg-open {rules}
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

/// The lines for `key` in every language, the plain one in English: the
/// desktop picks. It would give Singapore and Hong Kong plain `zh`, which
/// doesn't say in which characters.
fn localised(key: &str, text: fn(&Entry) -> &'static str) -> String {
    let line = |t: &Text| match t.code {
        "en" => format!("{key}={}\n", text(&t.entry)),
        code => {
            let also = match code {
                "zh_CN" => Some("zh_SG"),
                "zh_TW" => Some("zh_HK"),
                _ => None,
            };
            let line = |c| format!("{key}[{c}]={}\n", text(&t.entry));
            [Some(code), also].into_iter().flatten().map(line).collect()
        }
    };
    lang::ALL.into_iter().map(line).collect()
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
    let old = read_regular(&file, OTHERS_MAX).and_then(text)?;
    let (text, removed) = schemes::without_refused(&old, app);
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

/// Brings a copy of the schema that sits beside the rules file up to date:
/// one from an older version marks new settings as mistakes. Only a copy
/// that's there already, as only some people want one. Written in place, so
/// a symlinked copy stays a symlink.
fn update_schema(rules: &Path) {
    let file = rules.with_file_name("rules.schema.json");
    match replace_if_different(&file, SCHEMA_JSON.as_bytes()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Ok(true) => println!("updated {}", file.display()),
        Ok(false) => println!("already up to date: {}", file.display()),
        // Not worth failing the install for: links don't depend on it.
        Err(e) => println!("warning: cannot update {}: {e}", file.display()),
    }
}

/// Makes an existing file hold `data`. Returns whether it had to change.
fn replace_if_different(file: &Path, data: &[u8]) -> std::io::Result<bool> {
    match read_regular(file, data.len() as u64) {
        Ok(old) if old == data => return Ok(false),
        Err(e) if e.kind() != std::io::ErrorKind::FileTooLarge => return Err(e),
        _ => {}
    }
    std::fs::write(file, data)?;
    Ok(true)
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
        ("comment", &localised("Comment", |e| e.handler_comment)),
        ("launcher", &localised("Name", |e| e.launcher)),
        ("launcher_comment", &localised("Comment", |e| e.launcher_comment)),
        ("keywords", &localised("Keywords", |e| e.keywords)),
        ("selected", &localised("Name", |e| e.selected)),
        ("edit_rules", &localised("Name", |e| e.edit_rules)),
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
    update_schema(&config_path());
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
