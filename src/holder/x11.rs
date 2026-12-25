//! Owning CLIPBOARD on X11, with a window of our own that's never shown, on
//! FLTK's connection. FLTK's own copying takes only valid UTF-8, and would
//! need its event loop to keep running.

use std::ffi::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};
use std::os::fd::RawFd;

use super::TYPES;
use crate::clipboard::x11::{SELECTION_NOTIFY, SelectionEvent};

type D = *mut c_void;
type Atom = c_ulong;
type Window = c_ulong;

/// An `XSelectionRequestEvent`, padded to the size of an `XEvent`.
#[repr(C)]
struct RequestEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: D,
    owner: Window,
    requestor: Window,
    selection: Atom,
    target: Atom,
    property: Atom,
    time: c_ulong,
    _pad: [c_long; 14],
}

const SELECTION_CLEAR: c_int = 29;
const SELECTION_REQUEST: c_int = 30;
// Atoms every server has.
const XA_ATOM: Atom = 4;
const XA_INTEGER: Atom = 19;

#[link(name = "X11")]
unsafe extern "C" {
    fn XDefaultRootWindow(d: D) -> Window;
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
    fn XDestroyWindow(d: D, w: Window) -> c_int;
    fn XInternAtom(d: D, name: *const c_char, only_if_exists: c_int) -> Atom;
    fn XSetSelectionOwner(d: D, selection: Atom, w: Window, time: c_ulong) -> c_int;
    fn XGetSelectionOwner(d: D, selection: Atom) -> Window;
    fn XConnectionNumber(d: D) -> c_int;
    fn XNextEvent(d: D, ev: *mut c_void) -> c_int;
    fn XSendEvent(d: D, w: Window, propagate: c_int, mask: c_long, ev: *mut c_void) -> c_int;
    fn XChangeProperty(
        d: D,
        w: Window,
        property: Atom,
        type_: Atom,
        format: c_int,
        mode: c_int,
        data: *const c_uchar,
        items: c_int,
    ) -> c_int;
}

pub struct Owner {
    display: D,
    window: Window,
    selection: Atom,
    /// When it was claimed, in the server's time.
    time: c_ulong,
    text: Vec<u8>,
    targets: Atom,
    timestamp: Atom,
    types: [Atom; TYPES.len()],
}

impl Owner {
    /// Claims the clipboard for `text`, as of the key press at `time`.
    pub fn claim(display: D, time: c_ulong, text: Vec<u8>) -> Option<Owner> {
        // SAFETY: plain Xlib calls on FLTK's live connection. FLTK ignores
        // events for windows it doesn't know.
        unsafe {
            let atom = |name: &std::ffi::CStr| XInternAtom(display, name.as_ptr(), 0);
            let selection = atom(c"CLIPBOARD");
            let window = XCreateSimpleWindow(display, XDefaultRootWindow(display), 0, 0, 1, 1, 0, 0, 0);
            XSetSelectionOwner(display, selection, window, time);
            if XGetSelectionOwner(display, selection) != window {
                XDestroyWindow(display, window);
                return None;
            }
            Some(Owner {
                display,
                window,
                selection,
                time,
                text,
                targets: atom(c"TARGETS"),
                timestamp: atom(c"TIMESTAMP"),
                types: TYPES.map(atom),
            })
        }
    }

    /// Puts what's asked for where it's asked to be, if it's something we
    /// have. (Not in pieces, as the longest links there are fit in one
    /// request; nor several at once, `MULTIPLE`, which programs do without.)
    fn put(&self, r: &RequestEvent, property: Atom) -> bool {
        let put = |type_, format, data: *const c_uchar, items: usize| {
            // SAFETY: `data` holds `items` of `format` bits, longs for 32.
            unsafe {
                let replace = 0;
                XChangeProperty(
                    self.display,
                    r.requestor,
                    property,
                    type_,
                    format,
                    replace,
                    data,
                    items as c_int,
                );
            }
        };
        if r.target == self.targets {
            let mut all = vec![self.targets, self.timestamp];
            all.extend(self.types);
            put(XA_ATOM, 32, all.as_ptr().cast(), all.len());
        } else if r.target == self.timestamp {
            put(XA_INTEGER, 32, (&raw const self.time).cast(), 1);
        } else if self.types.contains(&r.target) {
            put(r.target, 8, self.text.as_ptr(), self.text.len());
        } else {
            return false;
        }
        true
    }

    fn answer(&self, r: &RequestEvent) {
        // Very old programs leave the property to us.
        let property = if r.property == 0 { r.target } else { r.property };
        let property = if self.put(r, property) { property } else { 0 };
        let mut ev = SelectionEvent {
            type_: SELECTION_NOTIFY,
            serial: 0,
            send_event: 1,
            display: self.display,
            requestor: r.requestor,
            selection: r.selection,
            target: r.target,
            property,
            time: r.time,
            _pad: [0; 15],
        };
        // SAFETY: an event of the size Xlib expects.
        unsafe { XSendEvent(self.display, r.requestor, 0, 0, (&raw mut ev).cast()) };
    }
}

impl super::Owner for Owner {
    fn fd(&self) -> RawFd {
        // SAFETY: a plain Xlib call.
        unsafe { XConnectionNumber(self.display) }
    }

    fn serve(&mut self) {
        // FLTK's error handlers are still there. They carry on if a program
        // that asked has closed its window since, and exit if the display
        // has gone.
        // SAFETY: every XEvent fits in a RequestEvent, and starts with its type.
        unsafe {
            loop {
                let mut ev: RequestEvent = std::mem::zeroed();
                XNextEvent(self.display, (&raw mut ev).cast());
                // The window's in the same place in both events; the
                // clear's selection is where a request has its requestor.
                match ev.type_ {
                    SELECTION_REQUEST if ev.owner == self.window => self.answer(&ev),
                    SELECTION_CLEAR if ev.owner == self.window && ev.requestor == self.selection => return,
                    _ => {}
                }
            }
        }
    }
}
