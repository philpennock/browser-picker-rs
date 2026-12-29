//! Starting the browser, and detaching from whatever started us.

use std::ffi::OsString;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use crate::discover::{Takes, Target};
use crate::lang;

/// Our two desktop entries, by the name that windows carry too: that is how
/// a dock matches a window to its launcher.
pub const APP_ID: &str = "browser-picker";
pub const CLIPBOARD_APP_ID: &str = "browser-picker-clipboard";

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

/// A pipe with `urls` in it, one on each line, and nothing after them.
fn lines(urls: &[OsString]) -> std::io::Result<Stdio> {
    use std::os::fd::AsRawFd;
    let (reader, mut writer) = std::io::pipe()?;
    // A pipe holds 64 KiB, so `LONGEST` fits. But the kernel makes them
    // smaller for a user with very many, and then writing would wait for a
    // reader that hasn't been started: better an error.
    // SAFETY: a plain system call on our own descriptor.
    unsafe { libc::fcntl(writer.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    for u in urls {
        writer.write_all(u.as_bytes())?;
        writer.write_all(b"\n")?;
    }
    Ok(reader.into())
}

/// Starts the browser detached: its own session, no inherited descriptors,
/// stdio on /dev/null (but for a tool that reads its links from stdin), never
/// through a shell. Spawn failures (such as a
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
        .stdin(if t.takes == Takes::Stdin {
            lines(urls)?
        } else {
            null()
        })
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
