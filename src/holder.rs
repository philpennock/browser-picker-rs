//! Keeping a copied link on the clipboard once the window has gone.
//!
//! Neither X11 nor Wayland stores what's copied: the program that copied it
//! hands it over at each paste. So after Ctrl+C the picker claims the
//! clipboard and stays behind, without a window, until something else is
//! copied, the desktop goes away or `LIMIT` is up. The clipboard has one
//! owner, so a newer copy ends an older holder: no lock is needed.
//!
//! The time limit is a timer in the kernel, not part of the event loop, so
//! that it ends us whatever we're stuck on or failed to understand.

#[cfg(feature = "wayland")]
pub mod wayland;
pub mod x11;

use std::os::fd::RawFd;

use crate::{argv, launch, trace};

/// How long a copy is kept, in seconds.
const LIMIT: u32 = 300;

/// What `ps` shows meanwhile. Never what was copied.
const TITLE: &str = "browser-picker [holding clipboard until next copy, at most 5 minutes]";

/// The types the text is offered in. It's one string of bytes whichever is
/// asked for.
const TYPES: [&std::ffi::CStr; 5] = [
    c"text/plain;charset=utf-8",
    c"text/plain",
    c"UTF8_STRING",
    c"STRING",
    c"TEXT",
];

/// The clipboard, claimed.
pub trait Owner {
    /// The connection to the display.
    fn fd(&self) -> RawFd;
    /// Answers pastes until something else is copied or the display goes.
    fn serve(&mut self);
}

/// Holds the clipboard, and exits with `code` afterwards. Whatever started
/// us sees that at once: a child does the waiting, unless `foreground`.
/// Call with no window left.
pub fn hold(mut owner: Box<dyn Owner>, code: i32, foreground: bool) -> ! {
    // SAFETY: plain system calls. The child has only this thread; the one
    // Pango keeps is idle by now, and nothing here needs it. _exit leaves
    // the display connection to the child.
    unsafe {
        if !foreground {
            match libc::fork() {
                0 => {
                    libc::setsid();
                    launch::stdio_to_null(0..3);
                    // Don't keep a disk from being unmounted.
                    libc::chdir(c"/".as_ptr());
                }
                // Can't, so the caller has to wait.
                -1 => {}
                _ => libc::_exit(code),
            }
        }
        // A pipe that came from the caller would keep its reader waiting,
        // and nothing but the display is needed now.
        let fd = owner.fd() as u32;
        if fd > 3 {
            libc::syscall(libc::SYS_close_range, 3u32, fd - 1, 0);
        }
        libc::syscall(libc::SYS_close_range, fd + 1, u32::MAX, 0);
        set_limit();
        argv::set_title(TITLE);
        #[cfg(target_env = "gnu")]
        libc::malloc_trim(0);
    }
    trace::mark("holding the clipboard");
    owner.serve();
    // SAFETY: skips clean-up that would use what's been closed.
    unsafe { libc::_exit(code) }
}

/// Has the kernel end us when `LIMIT` is up.
fn set_limit() {
    extern "C" fn time_is_up(_: libc::c_int) {
        // SAFETY: async-signal-safe.
        unsafe { libc::_exit(0) }
    }
    let f: extern "C" fn(libc::c_int) = time_is_up;
    // SAFETY: plain system calls. SIGALRM may have been blocked or ignored
    // by whatever started us.
    unsafe {
        libc::signal(libc::SIGALRM, f as libc::sighandler_t);
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGALRM);
        libc::sigprocmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
        libc::alarm(LIMIT);
    }
}
