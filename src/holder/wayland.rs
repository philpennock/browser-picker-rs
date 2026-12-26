//! Owning the clipboard under Wayland, with the core protocol's
//! `wl_data_source`, on FLTK's connection and the private event queue that
//! `activation` has. FLTK's own copying takes only valid UTF-8, and keeps to
//! itself whether the compositor refused it or something else was copied.

use std::cell::Cell;
use std::ffi::{c_char, c_void};
use std::fs::File;
use std::io::{ErrorKind, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::ptr::null_mut;

use super::TYPES;
use crate::activation::Activation;
use crate::wayland::*;

// Opcodes.
const MANAGER_CREATE_SOURCE: u32 = 0;
const MANAGER_GET_DEVICE: u32 = 1;
const SOURCE_OFFER: u32 = 0;
const DEVICE_SET_SELECTION: u32 = 1;

/// How long a program that asked may leave its pipe full, in ms. Others
/// can't paste meanwhile.
const PATIENCE: i32 = 1000;

/// Version 1: no later events arrive.
#[repr(C)]
struct SourceListener {
    target: unsafe extern "C" fn(P, P, *const c_char),
    send: unsafe extern "C" fn(P, P, *const c_char, i32),
    cancelled: unsafe extern "C" fn(P, P),
}

static SOURCE_LISTENER: SourceListener = SourceListener {
    target: on_target,
    send: on_send,
    cancelled: on_cancelled,
};

struct Source {
    text: Vec<u8>,
    /// Whether the clipboard is someone else's now.
    lost: Cell<bool>,
}

unsafe extern "C" fn on_target(_: P, _: P, _: *const c_char) {}

unsafe extern "C" fn on_send(data: P, _: P, _: *const c_char, fd: i32) {
    // SAFETY: registered with a leaked Source, and the descriptor is ours.
    let (st, pipe) = unsafe { (&*(data as *const Source), File::from_raw_fd(fd)) };
    let _ = send(pipe, &st.text);
}

unsafe extern "C" fn on_cancelled(data: P, _: P) {
    // SAFETY: as above.
    unsafe { &*(data as *const Source) }.lost.set(true);
}

/// Writes `text`, giving up on a reader that stops reading.
fn send(mut pipe: File, mut text: &[u8]) -> std::io::Result<()> {
    // SAFETY: plain system calls on a descriptor of ours.
    unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    while !text.is_empty() {
        match pipe.write(text) {
            Ok(n) => text = &text[n..],
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                let mut p = libc::pollfd {
                    fd: pipe.as_raw_fd(),
                    events: libc::POLLOUT,
                    revents: 0,
                };
                // SAFETY: one pollfd.
                if unsafe { libc::poll(&mut p, 1, PATIENCE) } <= 0 {
                    return Err(ErrorKind::TimedOut.into());
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub struct Owner {
    display: P,
    queue: P,
    source: &'static Source,
}

impl Owner {
    /// Claims the clipboard for `text`. The window must still have the
    /// focus: compositors refuse anyone else, and check the key press.
    pub fn claim(a: &Activation, text: Vec<u8>) -> Option<Owner> {
        let c = a.for_copying()?;
        let source: &'static Source = Box::leak(Box::new(Source {
            text,
            lost: Cell::new(false),
        }));
        // SAFETY: requests on live proxies; the listener and its data live
        // for ever.
        unsafe {
            let new_id = null_mut::<c_void>();
            let s = wl_proxy_marshal_flags(
                c.manager,
                MANAGER_CREATE_SOURCE,
                &raw const wl_data_source_interface,
                1,
                0,
                new_id,
            );
            wl_proxy_add_listener(
                s,
                (&raw const SOURCE_LISTENER).cast(),
                source as *const Source as P,
            );
            for t in TYPES {
                wl_proxy_marshal_flags(s, SOURCE_OFFER, std::ptr::null(), 1, 0, t.as_ptr());
            }
            let device = wl_proxy_marshal_flags(
                c.manager,
                MANAGER_GET_DEVICE,
                &raw const wl_data_device_interface,
                1,
                0,
                new_id,
                c.seat,
            );
            wl_proxy_marshal_flags(device, DEVICE_SET_SELECTION, std::ptr::null(), 1, 0, s, c.serial);
            // A refusal comes back as "cancelled".
            let ok = wl_display_roundtrip_queue(c.display, c.queue) >= 0;
            (ok && !source.lost.get()).then_some(Owner {
                display: c.display,
                queue: c.queue,
                source,
            })
        }
    }
}

impl super::Owner for Owner {
    fn fd(&self) -> RawFd {
        // SAFETY: a plain libwayland call.
        unsafe { wl_display_get_fd(self.display) }
    }

    fn serve(&mut self) {
        // Events for FLTK pile up unread, but without a window there are
        // next to none.
        // SAFETY: dispatches the private queue on the thread that owns it.
        while !self.source.lost.get() && unsafe { wl_display_dispatch_queue(self.display, self.queue) } >= 0 {
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program that asks for the clipboard and then reads nothing mustn't
    /// stop the others. (Here and not in tests/wayland.rs, as no link we take
    /// is long enough to fill the pipes on the way to a real program.)
    #[test]
    fn a_reader_that_stops_is_given_up_on() {
        let mut fds = [0; 2];
        // SAFETY: a plain system call; both ends are owned by the Files.
        let (_unread, pipe) = unsafe {
            assert_eq!(libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC), 0);
            (File::from_raw_fd(fds[0]), File::from_raw_fd(fds[1]))
        };
        let started = std::time::Instant::now();
        let r = send(pipe, &vec![b'a'; 1 << 20]);
        assert_eq!(r.unwrap_err().kind(), ErrorKind::TimedOut);
        assert!(started.elapsed().as_millis() < 5000);
    }
}
