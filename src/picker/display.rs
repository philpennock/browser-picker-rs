//! Connecting to the display, and what FLTK lacks on X11: staying on top
//! and taking the focus.

use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};

use fltk::app;

use crate::trace;

#[link(name = "X11")]
unsafe extern "C" {
    fn XOpenDisplay(name: *const c_char) -> *mut c_void;
    fn XDefaultRootWindow(d: *mut c_void) -> c_ulong;
    fn XInternAtom(d: *mut c_void, name: *const c_char, only_if_exists: c_int) -> c_ulong;
    fn XSendEvent(d: *mut c_void, w: c_ulong, propagate: c_int, mask: c_long, ev: *mut c_void) -> c_int;
    fn XRaiseWindow(d: *mut c_void, w: c_ulong) -> c_int;
    fn XSetInputFocus(d: *mut c_void, w: c_ulong, revert_to: c_int, time: c_ulong) -> c_int;
    fn XFlush(d: *mut c_void) -> c_int;
    fn XGetWindowAttributes(d: *mut c_void, w: c_ulong, attrs: *mut XWindowAttributes) -> c_int;
}

unsafe extern "C" {
    /// FLTK's display connection. FLTK uses it instead of opening its own
    /// if it's already set, so opening it here turns a missing display into
    /// an error we can handle rather than FLTK's fatal exit.
    static mut fl_display: *mut c_void;
    /// The server's time at the last key press or click.
    static mut fl_event_time: c_ulong;
    /// The event FLTK is handling, or a stale pointer between events.
    static fl_xevent: *const XKeyEvent;
}

/// An `XClientMessageEvent`, padded to the size of an `XEvent`.
#[repr(C)]
pub struct XClientMessageEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: *mut c_void,
    pub window: c_ulong,
    pub message_type: c_ulong,
    pub format: c_int,
    pub data: [c_long; 5],
    pub _pad: [c_long; 12],
}

/// `XWindowAttributes`; only `map_state` is read.
#[repr(C)]
pub struct XWindowAttributes {
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
    pub border_width: c_int,
    pub depth: c_int,
    pub visual: *mut c_void,
    pub root: c_ulong,
    pub class: c_int,
    pub bit_gravity: c_int,
    pub win_gravity: c_int,
    pub backing_store: c_int,
    pub backing_planes: c_ulong,
    pub backing_pixel: c_ulong,
    pub save_under: c_int,
    pub colormap: c_ulong,
    pub map_installed: c_int,
    pub map_state: c_int,
    pub all_event_masks: c_long,
    pub your_event_mask: c_long,
    pub do_not_propagate_mask: c_long,
    pub override_redirect: c_int,
    pub screen: *mut c_void,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Backend {
    X11,
    #[cfg_attr(not(feature = "wayland"), allow(dead_code))]
    Wayland,
}

pub fn env_set(var: &str) -> bool {
    std::env::var_os(var).is_some_and(|v| !v.is_empty())
}

/// Which backend to try first. Without the `wayland` feature, X11. With it,
/// native Wayland whenever there's a Wayland session, unless
/// `FLTK_BACKEND=x11` asks for X11 (XWayland).
pub fn choose_backend() -> Backend {
    if cfg!(feature = "wayland") {
        let asked = std::env::var("FLTK_BACKEND").unwrap_or_default();
        if asked == "wayland" || (asked != "x11" && env_set("WAYLAND_DISPLAY")) {
            return Backend::Wayland;
        }
    }
    Backend::X11
}

thread_local! {
    static DISPLAY_READY: RefCell<Option<Result<Backend, String>>> = const { RefCell::new(None) };
}

/// Connects to the display once per process, and says which backend FLTK
/// ended up with.
pub fn init_display() -> Result<Backend, String> {
    DISPLAY_READY.with(|r| {
        r.borrow_mut()
            .get_or_insert_with(|| {
                match choose_backend() {
                    Backend::X11 => {
                        #[cfg(feature = "wayland")]
                        app::disable_wayland();
                        // SAFETY: plain Xlib call; the result is handed to FLTK
                        // before FLTK opens a display of its own.
                        unsafe {
                            let d = XOpenDisplay(std::ptr::null());
                            if d.is_null() {
                                let name = std::env::var("DISPLAY").unwrap_or_default();
                                return Err(format!("can't open display {}", crate::quote::repr(&name)));
                            }
                            fl_display = d;
                        }
                    }
                    Backend::Wayland => {
                        // FLTK tries Wayland and falls back to X11 by itself
                        // if it can't connect, so only rule out "neither".
                        if !env_set("WAYLAND_DISPLAY") && !env_set("DISPLAY") {
                            return Err("no Wayland or X display".into());
                        }
                    }
                }
                let _ = app::App::default();
                // SAFETY: the default visual is fine for an FLTK window.
                unsafe { app::open_display() };
                trace::mark("display open");
                // fl_display is only set once FLTK has opened an X display.
                Ok(if x_display().is_null() {
                    Backend::Wayland
                } else {
                    Backend::X11
                })
            })
            .clone()
    })
}

/// Raw display pointer, X11 only.
pub fn x_display() -> *mut c_void {
    // SAFETY: read of a pointer FLTK owns; set once in init_display.
    unsafe { fl_display }
}

pub fn x_event_time() -> c_ulong {
    // SAFETY: as above; only FLTK's event loop writes it, on this thread.
    unsafe { fl_event_time }
}

/// The start of Xlib's `XKeyEvent`.
#[repr(C)]
struct XKeyEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    root: c_ulong,
    subwindow: c_ulong,
    time: c_ulong,
    pos: [c_int; 4],
    state: c_uint,
    keycode: c_uint,
}

/// The evdev code of the key press FLTK is handling. (X servers on Linux
/// number keys 8 higher.)
pub fn x_key_code() -> Option<u32> {
    const KEY_PRESS: c_int = 2;
    // SAFETY: FLTK points this at the event it's handling, and we're called
    // from its handler. Every X event starts with its type.
    unsafe {
        let ev = fl_xevent;
        if ev.is_null() || (*ev).type_ != KEY_PRESS {
            return None;
        }
        (*ev).keycode.checked_sub(8)
    }
}

/// `_NET_WM_STATE_ABOVE`, as Tk's `-topmost` does.
pub fn x11_set_on_top(xid: c_ulong) {
    let d = x_display();
    if d.is_null() {
        return;
    }
    // SAFETY: Xlib calls on a live display and our own mapped window.
    unsafe {
        let state = XInternAtom(d, c"_NET_WM_STATE".as_ptr(), 1);
        let above = XInternAtom(d, c"_NET_WM_STATE_ABOVE".as_ptr(), 1);
        if state == 0 || above == 0 {
            return; // no EWMH window manager
        }
        let mut ev = XClientMessageEvent {
            type_: 33, // ClientMessage
            serial: 0,
            send_event: 1,
            display: d,
            window: xid,
            message_type: state,
            format: 32,
            data: [1, above as c_long, 0, 1, 0], // _NET_WM_STATE_ADD, source: application
            _pad: [0; 12],
        };
        let mask = (1 << 19) | (1 << 20); // SubstructureNotify | SubstructureRedirect
        XSendEvent(d, XDefaultRootWindow(d), 0, mask, (&raw mut ev).cast());
        XFlush(d);
    }
}

/// Whether the window and all its ancestors are mapped.
pub fn x11_viewable(d: *mut c_void, xid: c_ulong) -> bool {
    // SAFETY: Xlib call on a live display; the struct is Xlib's layout.
    unsafe {
        let mut attrs: XWindowAttributes = std::mem::zeroed();
        XGetWindowAttributes(d, xid, &mut attrs) != 0 && attrs.map_state == 2 /* IsViewable */
    }
}

/// How often, and for how long, to wait for the window to become viewable.
pub const FOCUS_POLL: f64 = 0.01;
pub const FOCUS_TRIES: u32 = 100;

/// Tk's `raise` + `focus -force`, once the window is viewable.
///
/// `XSetInputFocus` on a window that isn't viewable yet fails with
/// `BadMatch`, which FLTK's error handler prints. A window manager or
/// compositor (XWayland especially) may take a while to map the frame after
/// `show()`, so poll until it's viewable rather than guessing a delay.
pub fn x11_raise_and_focus(xid: c_ulong, tries_left: u32) {
    let d = x_display();
    if d.is_null() {
        return;
    }
    if !x11_viewable(d, xid) {
        if tries_left > 0 {
            app::add_timeout3(FOCUS_POLL, move |_| x11_raise_and_focus(xid, tries_left - 1));
        }
        return;
    }
    // SAFETY: Xlib calls on a live display and our own viewable window.
    unsafe {
        XRaiseWindow(d, xid);
        XSetInputFocus(d, xid, 2 /* RevertToParent */, 0 /* CurrentTime */);
        XFlush(d);
    }
}
