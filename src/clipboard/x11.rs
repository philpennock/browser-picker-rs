//! Both selections on X11, on a connection of our own.
//!
//! FLTK's reader waits for the owner for as long as it takes, takes any
//! amount and changes line ends; and on its connection our answers would go
//! through its event loop. Here nothing needs the focus, so reading can
//! start before there's a window.

use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};
use std::ptr::{null, null_mut};
use std::time::Instant;

use super::{Answer, Clipboards, PATIENCE, Plan, Selection, plan};
use crate::launch::LONGEST;

type D = *mut c_void;
type Atom = c_ulong;
type Window = c_ulong;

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

pub const SELECTION_NOTIFY: c_int = 31;

#[link(name = "X11")]
unsafe extern "C" {
    fn XOpenDisplay(name: *const c_char) -> D;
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
    fn XInternAtom(d: D, name: *const c_char, only_if_exists: c_int) -> Atom;
    fn XGetAtomName(d: D, atom: Atom) -> *mut c_char;
    fn XGetSelectionOwner(d: D, selection: Atom) -> Window;
    fn XConvertSelection(
        d: D,
        selection: Atom,
        target: Atom,
        property: Atom,
        w: Window,
        time: c_ulong,
    ) -> c_int;
    fn XPending(d: D) -> c_int;
    fn XNextEvent(d: D, ev: *mut c_void) -> c_int;
    fn XGetWindowProperty(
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
    fn XFlush(d: D) -> c_int;
    fn XFree(p: *mut c_void) -> c_int;
}

/// The most types an owner is heard out on.
const MOST_TYPES: usize = 256;

enum Step {
    Idle,
    Types(Instant),
    Text(Instant),
}

struct One {
    selection: Atom,
    /// Where answers for this selection are put.
    property: Atom,
    /// What was last asked for.
    target: Atom,
    step: Step,
}

pub struct Reader {
    display: D,
    window: Window,
    targets: Atom,
    incr: Atom,
    both: [One; 2],
}

impl Reader {
    pub fn connect() -> Option<Reader> {
        // SAFETY: plain Xlib calls on a connection only used here. It's
        // never closed: the process is about to end when it's done with.
        unsafe {
            let d = XOpenDisplay(null());
            if d.is_null() {
                return None;
            }
            let atom = |name: &CStr| XInternAtom(d, name.as_ptr(), 0);
            let one = |selection, property| One {
                selection: atom(selection),
                property: atom(property),
                target: 0,
                step: Step::Idle,
            };
            Some(Reader {
                display: d,
                window: XCreateSimpleWindow(d, XDefaultRootWindow(d), 0, 0, 1, 1, 0, 0, 0),
                targets: atom(c"TARGETS"),
                incr: atom(c"INCR"),
                both: [
                    one(c"CLIPBOARD", c"BROWSER_PICKER_CLIPBOARD"),
                    one(c"PRIMARY", c"BROWSER_PICKER_PRIMARY"),
                ],
            })
        }
    }

    fn ask(&mut self, i: usize, target: Atom) {
        let one = &mut self.both[i];
        one.target = target;
        // SAFETY: Xlib calls on our connection and window.
        unsafe {
            XConvertSelection(self.display, one.selection, target, one.property, self.window, 0);
            XFlush(self.display);
        }
    }

    /// Takes the property an answer was put in: its type and its data. For
    /// 32-bit data Xlib gives longs.
    fn take(&self, property: Atom, most: usize) -> Result<(Atom, Vec<u8>), Answer> {
        let (mut type_, mut format, mut items, mut after) = (0, 0, 0, 0);
        let mut data: *mut c_uchar = null_mut();
        // SAFETY: Xlib fills these in, and `data` holds `items` of the size
        // that `format` says until it's freed.
        unsafe {
            let bad = XGetWindowProperty(
                self.display,
                self.window,
                property,
                0,
                (most / 4 + 1) as c_long,
                1,
                0, // AnyPropertyType
                &mut type_,
                &mut format,
                &mut items,
                &mut after,
                &mut data,
            ) != 0;
            if bad || data.is_null() {
                return Err(Answer::Empty);
            }
            let size = match format {
                32 => size_of::<c_long>(),
                16 => 2,
                _ => 1,
            };
            let got = std::slice::from_raw_parts(data, items as usize * size).to_vec();
            XFree(data.cast());
            if after > 0 {
                return Err(Answer::TooLong);
            }
            Ok((type_, got))
        }
    }

    fn name(&self, atom: Atom) -> Option<String> {
        // SAFETY: Xlib gives a C string to free, or null. An atom that
        // doesn't exist is an error FLTK's handler prints, so 0 isn't asked.
        unsafe {
            if atom == 0 {
                return None;
            }
            let p = XGetAtomName(self.display, atom);
            if p.is_null() {
                return None;
            }
            let name = CStr::from_ptr(p).to_string_lossy().into_owned();
            XFree(p.cast());
            Some(name)
        }
    }

    /// Selection `i` has answered what it was last asked, or refused.
    fn answered(&mut self, i: usize, refused: bool) -> Option<Answer> {
        let (selection, property) = (self.both[i].selection, self.both[i].property);
        let since = match self.both[i].step {
            Step::Idle => return None,
            Step::Types(since) => since,
            Step::Text(_) => {
                return Some(match self.take(property, LONGEST) {
                    _ if refused => Answer::NotText,
                    // It would come in pieces: only done for what's long.
                    Ok((t, _)) if t == self.incr => Answer::TooLong,
                    // Properties are read four bytes at a time.
                    Ok((_, text)) if text.len() > LONGEST => Answer::TooLong,
                    Ok((_, text)) => Answer::Text(text),
                    Err(a) => a,
                });
            }
        };
        // SAFETY: a plain Xlib call.
        if unsafe { XGetSelectionOwner(self.display, selection) } == 0 {
            return Some(Answer::Empty);
        }
        let mut types = Vec::new();
        if !refused && let Ok((_, atoms)) = self.take(property, MOST_TYPES * 4) {
            types = atoms
                .as_chunks()
                .0
                .iter()
                .filter_map(|a| self.name(Atom::from_ne_bytes(*a)))
                .collect();
        }
        if types.is_empty() {
            // A very old program, which only knows text.
            types.push("STRING".into());
        }
        let target = match plan(&types) {
            Plan::Settled(a) => return Some(a),
            Plan::Ask(t) => types.iter().find(|o| o.eq_ignore_ascii_case(t)),
        };
        let target = CString::new(target?.as_str()).ok()?;
        // SAFETY: a plain Xlib call.
        let target = unsafe { XInternAtom(self.display, target.as_ptr(), 0) };
        self.both[i].step = Step::Text(since);
        self.ask(i, target);
        None
    }
}

impl Clipboards for Reader {
    fn read(&mut self) {
        for i in 0..2 {
            self.both[i].step = Step::Types(Instant::now());
            self.ask(i, self.targets);
        }
    }

    fn poll(&mut self) -> Option<(Selection, Answer)> {
        // SAFETY: XNextEvent only waits when nothing is pending. Every
        // XEvent fits in a SelectionEvent, and starts with its type.
        while unsafe { XPending(self.display) } > 0 {
            let ev = unsafe {
                let mut ev: SelectionEvent = std::mem::zeroed();
                XNextEvent(self.display, (&raw mut ev).cast());
                ev
            };
            if ev.type_ != SELECTION_NOTIFY {
                continue;
            }
            let ours = |o: &One| o.selection == ev.selection && o.target == ev.target;
            let Some(i) = self.both.iter().position(ours) else {
                continue;
            };
            if let Some(a) = self.answered(i, ev.property == 0) {
                self.both[i].step = Step::Idle;
                return Some((Selection::BOTH[i], a));
            }
        }
        for (one, s) in self.both.iter_mut().zip(Selection::BOTH) {
            if let Step::Types(since) | Step::Text(since) = one.step
                && since.elapsed() > PATIENCE
            {
                one.step = Step::Idle;
                return Some((s, Answer::TimedOut));
            }
        }
        None
    }

    fn busy(&self) -> bool {
        self.both.iter().any(|o| !matches!(o.step, Step::Idle))
    }
}
