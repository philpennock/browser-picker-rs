//! Our command line, out of sight.
//!
//! Links arrive as arguments, and `/proc/<pid>/cmdline` shows a process's
//! arguments to every user on the machine (unless `/proc` is mounted with
//! `hidepid`) for as long as it runs: with the picker open, that's as long
//! as someone takes to choose. So before `main` starts, the arguments are
//! copied and the originals overwritten, leaving only the program's name.
//! The process is also made non-dumpable: no core file with links in it,
//! and other processes of the same user can't attach to it or read its
//! memory or environment. Both are undone by exec, so the browser is
//! unaffected. The one exception is the few milliseconds the portal takes
//! to answer (`dbus::desktop_looks`): it has to see `/proc/<pid>/root`.
//!
//! glibc passes `argc` and `argv` to `.preinit_array` functions, which run
//! once the libraries are loaded and relocated, before any of their
//! initialisers and before `main`. That is about 0.2 ms sooner than
//! `.init_array` (1.65 rather than 1.85 ms after exec, on Xvfb); what's left
//! is the dynamic loader. Elsewhere this does nothing and `args` reads the
//! usual way. (std's own copy of argv, read by `std::env::args`, sees the
//! blanked strings: use `args` here.)

use std::ffi::OsString;
use std::sync::OnceLock;
#[cfg(all(target_os = "linux", target_env = "gnu"))]
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

static ARGS: OnceLock<Vec<OsString>> = OnceLock::new();

/// The original argv and argc, for `set_title`.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
static ARGV: AtomicPtr<*mut libc::c_char> = AtomicPtr::new(std::ptr::null_mut());
#[cfg(all(target_os = "linux", target_env = "gnu"))]
static ARGC: AtomicUsize = AtomicUsize::new(0);

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[used]
#[unsafe(link_section = ".preinit_array")]
static HIDE: unsafe extern "C" fn(libc::c_int, *const *mut libc::c_char, *const *const libc::c_char) = hide;

/// Copies the arguments, then zeroes every one but the program's name.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
unsafe extern "C" fn hide(
    argc: libc::c_int,
    argv: *const *mut libc::c_char,
    _env: *const *const libc::c_char,
) {
    use std::os::unix::ffi::OsStringExt;
    if argv.is_null() || argc <= 0 {
        return;
    }
    // SAFETY: glibc passes the real argc and argv, each a nul-terminated
    // string the process owns and may overwrite (as setproctitle does).
    unsafe {
        let mut args = Vec::with_capacity(argc as usize);
        for i in 0..argc as usize {
            let p = *argv.add(i);
            if p.is_null() {
                break;
            }
            let s = std::ffi::CStr::from_ptr(p).to_bytes();
            args.push(OsString::from_vec(s.to_vec()));
        }
        for (i, a) in args.iter().enumerate().skip(1) {
            std::ptr::write_bytes(*argv.add(i), 0, a.len());
        }
        ARGV.store(argv.cast_mut(), Ordering::Relaxed);
        ARGC.store(args.len(), Ordering::Relaxed);
        let _ = ARGS.set(args);
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
    }
}

/// Shows `title` as our command line, in `ps`. Untested: the rest of the
/// program doesn't build for the BSDs yet.
#[cfg(any(target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
pub fn set_title(title: &str) {
    let Ok(title) = std::ffi::CString::new(title) else {
        return;
    };
    // SAFETY: a format that takes one string. Its "-" leaves out the
    // program's name, which the title starts with already.
    unsafe { libc::setproctitle(c"-%s".as_ptr(), title.as_ptr()) };
}

/// Shows `title` as our command line, in `ps`, over the original strings:
/// the arguments, then the environment, which the kernel puts right after
/// them and where it goes on reading if the last argument's end has been
/// written over. The environment is emptied first, so call this only once
/// nothing needs it. Cuts short what doesn't fit.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn set_title(title: &str) {
    unsafe extern "C" {
        static mut environ: *const *const libc::c_char;
    }
    struct Empty([*const libc::c_char; 1]);
    // SAFETY: a null pointer, never written.
    unsafe impl Sync for Empty {}
    static EMPTY: Empty = Empty([std::ptr::null()]);

    let (argv, argc) = (ARGV.load(Ordering::Relaxed), ARGC.load(Ordering::Relaxed));
    if argv.is_null() || argc == 0 {
        return;
    }
    // SAFETY: argv and, after its null, the environment are arrays the
    // kernel made, of strings in memory of ours. Only strings that follow
    // on from each other are written over, less a nul at the end. The
    // arguments were blanked, so each now ends where the next starts.
    unsafe {
        let start = *argv;
        let mut end = start.add(libc::strlen(start) + 1);
        for (i, a) in args().iter().enumerate().skip(1) {
            debug_assert_eq!(*argv.add(i), end);
            end = end.add(a.len() + 1);
        }
        let mut env = argv.add(argc + 1);
        while !(*env).is_null() && *env == end {
            end = end.add(libc::strlen(end) + 1);
            env = env.add(1);
        }
        environ = EMPTY.0.as_ptr();
        let room = end.offset_from(start) as usize;
        let n = title.len().min(room - 1);
        std::ptr::copy_nonoverlapping(title.as_ptr(), start.cast(), n);
        std::ptr::write_bytes(start.add(n), 0, room - n);
    }
}

/// Elsewhere `ps` goes on showing what it did.
#[cfg(not(any(
    all(target_os = "linux", target_env = "gnu"),
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
)))]
pub fn set_title(_: &str) {}

/// The command line, program name first.
pub fn args() -> Vec<OsString> {
    ARGS.get()
        .cloned()
        .unwrap_or_else(|| std::env::args_os().collect())
}
