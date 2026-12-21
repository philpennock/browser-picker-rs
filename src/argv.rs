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

static ARGS: OnceLock<Vec<OsString>> = OnceLock::new();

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
        let _ = ARGS.set(args);
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
    }
}

/// The command line, program name first.
pub fn args() -> Vec<OsString> {
    ARGS.get()
        .cloned()
        .unwrap_or_else(|| std::env::args_os().collect())
}
