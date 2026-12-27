//! What we use of Xlib, declared by hand, for `picker`, `clipboard` and
//! `holder`. FLTK links the library already.

use std::ffi::{CStr, c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};

/// A connection to the X server.
pub type D = *mut c_void;
pub type Atom = c_ulong;
pub type Window = c_ulong;

#[link(name = "X11")]
unsafe extern "C" {
    pub fn XOpenDisplay(name: *const c_char) -> D;
    pub fn XConnectionNumber(d: D) -> c_int;
    pub fn XDefaultRootWindow(d: D) -> Window;
    pub fn XFlush(d: D) -> c_int;
    pub fn XFree(p: *mut c_void) -> c_int;

    pub fn XInternAtom(d: D, name: *const c_char, only_if_exists: c_int) -> Atom;
    pub fn XGetAtomName(d: D, atom: Atom) -> *mut c_char;

    pub fn XPending(d: D) -> c_int;
    pub fn XNextEvent(d: D, ev: *mut c_void) -> c_int;
    pub fn XSendEvent(d: D, w: Window, propagate: c_int, mask: c_long, ev: *mut c_void) -> c_int;

    fn XCreateSimpleWindow(
        d: D,
        parent: Window,
        x: c_int,
        y: c_int,
        w: c_uint,
        h: c_uint,
        border_width: c_uint,
        border: c_ulong,
        background: c_ulong,
    ) -> Window;
    pub fn XDestroyWindow(d: D, w: Window) -> c_int;
    pub fn XRaiseWindow(d: D, w: Window) -> c_int;
    pub fn XSetInputFocus(d: D, w: Window, revert_to: c_int, time: c_ulong) -> c_int;

    pub fn XSetSelectionOwner(d: D, selection: Atom, w: Window, time: c_ulong) -> c_int;
    pub fn XGetSelectionOwner(d: D, selection: Atom) -> Window;
    pub fn XConvertSelection(
        d: D,
        selection: Atom,
        target: Atom,
        property: Atom,
        w: Window,
        time: c_ulong,
    ) -> c_int;

    pub fn XChangeProperty(
        d: D,
        w: Window,
        property: Atom,
        type_: Atom,
        format: c_int,
        mode: c_int,
        data: *const c_uchar,
        items: c_int,
    ) -> c_int;
    pub fn XGetWindowProperty(
        d: D,
        w: Window,
        property: Atom,
        offset: c_long,
        length: c_long,
        delete: c_int,
        wanted: Atom,
        type_: *mut Atom,
        format: *mut c_int,
        items: *mut c_ulong,
        after: *mut c_ulong,
        data: *mut *mut c_uchar,
    ) -> c_int;
}

pub const SELECTION_NOTIFY: c_int = 31;

/// An `XSelectionEvent`, padded to the size of an `XEvent`.
#[repr(C)]
pub struct SelectionEvent {
    pub type_: c_int,
    pub serial: c_ulong,
    pub send_event: c_int,
    pub display: D,
    pub requestor: Window,
    pub selection: Atom,
    pub target: Atom,
    pub property: Atom,
    pub time: c_ulong,
    pub _pad: [c_long; 15],
}

/// The atom called `name`, made if there's none yet.
///
/// # Safety
/// `d` must be a live connection.
pub unsafe fn atom(d: D, name: &CStr) -> Atom {
    // SAFETY: as promised by the caller, and `name` is a C string.
    unsafe { XInternAtom(d, name.as_ptr(), 0) }
}

/// A window that's never shown, to own or receive a selection with.
///
/// # Safety
/// `d` must be a live connection.
pub unsafe fn hidden_window(d: D) -> Window {
    // SAFETY: as promised by the caller.
    unsafe { XCreateSimpleWindow(d, XDefaultRootWindow(d), 0, 0, 1, 1, 0, 0, 0) }
}
