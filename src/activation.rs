//! Wayland activation tokens (`xdg-activation-v1`), on FLTK's connection.
//!
//! A Wayland compositor only lets a window take focus, or raises one on
//! another workspace, if it presents a token tied to a recent user action.
//! Two uses here:
//!
//! - in: the app that opened the link may pass a token in
//!   `XDG_ACTIVATION_TOKEN`; presenting it for the picker lets the picker
//!   take focus where the compositor would otherwise refuse;
//! - out: when a target is picked, a fresh token for that key press or click
//!   goes to the browser, which presents it for its own window, so the
//!   compositor raises it, switching workspace if need be.
//!
//! The protocol is small enough to describe by hand rather than generate
//! with wayland-scanner. Everything here runs on a private event queue, so
//! FLTK never sees these objects' events; FLTK dispatches whatever of its
//! own these calls read from the socket the next time it waits.
//!
//! To know which input event the token is for, this listens to the seat's
//! keyboard and pointer itself: FLTK keeps the serial private. Claiming the
//! clipboard (`holder::wayland`) takes one too, so it goes through here. So
//! does which key it was: FLTK only says what the key types.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::{null, null_mut};

use crate::wayland::*;

// ---- xdg-activation-v1, by hand -----------------------------------------------

static NONE: Types<2> = Types([null(), null()]);
static TOKEN_NEW: Types<1> = Types([&raw const TOKEN_INTERFACE]);
static ACTIVATE_ARGS: Types<2> = Types([null(), &raw const wl_surface_interface]);
static SERIAL_ARGS: Types<2> = Types([null(), &raw const wl_seat_interface]);
static SURFACE_ARGS: Types<1> = Types([&raw const wl_surface_interface]);

static ACTIVATION_REQUESTS: [WlMessage; 3] = [
    WlMessage {
        name: c"destroy".as_ptr(),
        signature: c"".as_ptr(),
        types: NONE.0.as_ptr(),
    },
    WlMessage {
        name: c"get_activation_token".as_ptr(),
        signature: c"n".as_ptr(),
        types: TOKEN_NEW.0.as_ptr(),
    },
    WlMessage {
        name: c"activate".as_ptr(),
        signature: c"so".as_ptr(),
        types: ACTIVATE_ARGS.0.as_ptr(),
    },
];

static ACTIVATION_INTERFACE: WlInterface = WlInterface {
    name: c"xdg_activation_v1".as_ptr(),
    version: 1,
    method_count: 3,
    methods: ACTIVATION_REQUESTS.as_ptr(),
    event_count: 0,
    events: null(),
};

static TOKEN_REQUESTS: [WlMessage; 5] = [
    WlMessage {
        name: c"set_serial".as_ptr(),
        signature: c"uo".as_ptr(),
        types: SERIAL_ARGS.0.as_ptr(),
    },
    WlMessage {
        name: c"set_app_id".as_ptr(),
        signature: c"s".as_ptr(),
        types: NONE.0.as_ptr(),
    },
    WlMessage {
        name: c"set_surface".as_ptr(),
        signature: c"o".as_ptr(),
        types: SURFACE_ARGS.0.as_ptr(),
    },
    WlMessage {
        name: c"commit".as_ptr(),
        signature: c"".as_ptr(),
        types: NONE.0.as_ptr(),
    },
    WlMessage {
        name: c"destroy".as_ptr(),
        signature: c"".as_ptr(),
        types: NONE.0.as_ptr(),
    },
];

static TOKEN_EVENTS: [WlMessage; 1] = [WlMessage {
    name: c"done".as_ptr(),
    signature: c"s".as_ptr(),
    types: NONE.0.as_ptr(),
}];

static TOKEN_INTERFACE: WlInterface = WlInterface {
    name: c"xdg_activation_token_v1".as_ptr(),
    version: 1,
    method_count: 5,
    methods: TOKEN_REQUESTS.as_ptr(),
    event_count: 1,
    events: TOKEN_EVENTS.as_ptr(),
};

// Opcodes.
const ACTIVATION_GET_TOKEN: u32 = 1;
const ACTIVATION_ACTIVATE: u32 = 2;
const TOKEN_SET_SERIAL: u32 = 0;
const TOKEN_SET_SURFACE: u32 = 2;
const TOKEN_COMMIT: u32 = 3;
const TOKEN_DESTROY: u32 = 4;
const SEAT_GET_POINTER: u32 = 0;
const SEAT_GET_KEYBOARD: u32 = 1;

// ---- Listeners (version 1 of each interface: no later events arrive) ------------

#[repr(C)]
struct SeatListener {
    capabilities: unsafe extern "C" fn(P, P, u32),
}

#[repr(C)]
struct KeyboardListener {
    keymap: unsafe extern "C" fn(P, P, u32, i32, u32),
    enter: unsafe extern "C" fn(P, P, u32, P, P),
    leave: unsafe extern "C" fn(P, P, u32, P),
    key: unsafe extern "C" fn(P, P, u32, u32, u32, u32),
    modifiers: unsafe extern "C" fn(P, P, u32, u32, u32, u32, u32),
}

#[repr(C)]
struct PointerListener {
    enter: unsafe extern "C" fn(P, P, u32, P, i32, i32),
    leave: unsafe extern "C" fn(P, P, u32, P),
    motion: unsafe extern "C" fn(P, P, u32, i32, i32),
    button: unsafe extern "C" fn(P, P, u32, u32, u32, u32),
    axis: unsafe extern "C" fn(P, P, u32, u32, i32),
}

#[repr(C)]
struct TokenListener {
    done: unsafe extern "C" fn(P, P, *const c_char),
}

fn state<'a>(data: P) -> &'a Activation {
    // SAFETY: every listener is registered with a pointer to the leaked,
    // never-freed Activation.
    unsafe { &*(data as *const Activation) }
}

unsafe extern "C" fn on_global(data: P, registry: P, name: u32, interface: *const c_char, version: u32) {
    let st = state(data);
    // SAFETY: libwayland passes a valid C string.
    let iface = unsafe { CStr::from_ptr(interface) };
    // SAFETY: the registry has just announced this global.
    let bind = |i| unsafe { bind(registry, name, i) };
    if iface == c"xdg_activation_v1" && st.manager.get().is_null() && version >= 1 {
        st.manager.set(bind(&raw const ACTIVATION_INTERFACE));
    } else if iface == c"wl_data_device_manager" && st.data_manager.get().is_null() {
        st.data_manager
            .set(bind(&raw const wl_data_device_manager_interface));
    } else if iface == c"wl_seat" && st.seat.get().is_null() {
        let seat = bind(&raw const wl_seat_interface);
        st.seat.set(seat);
        // SAFETY: a fresh proxy; the listener and data live forever.
        unsafe { wl_proxy_add_listener(seat, (&raw const SEAT_LISTENER).cast(), data) };
    }
}

unsafe extern "C" fn on_capabilities(data: P, seat: P, caps: u32) {
    let st = state(data);
    // SAFETY: seat requests on a live seat; listeners and data live forever.
    unsafe {
        if caps & 1 != 0 && !st.pointer.get() {
            let p = wl_proxy_marshal_flags(
                seat,
                SEAT_GET_POINTER,
                &raw const wl_pointer_interface,
                1,
                0,
                null_mut::<c_void>(),
            );
            wl_proxy_add_listener(p, (&raw const POINTER_LISTENER).cast(), data);
        }
        if caps & 2 != 0 && !st.keyboard.get() {
            let k = wl_proxy_marshal_flags(
                seat,
                SEAT_GET_KEYBOARD,
                &raw const wl_keyboard_interface,
                1,
                0,
                null_mut::<c_void>(),
            );
            wl_proxy_add_listener(k, (&raw const KEYBOARD_LISTENER).cast(), data);
        }
    }
    // One that was unplugged and comes back has to be asked for again.
    st.pointer.set(caps & 1 != 0);
    st.keyboard.set(caps & 2 != 0);
}

unsafe extern "C" fn on_keymap(_: P, _: P, _: u32, fd: i32, _: u32) {
    // SAFETY: the keymap descriptor is ours to close; FLTK gets its own.
    unsafe { libc::close(fd) };
}
unsafe extern "C" fn on_kb_enter(data: P, _: P, serial: u32, _: P, _: P) {
    state(data).latest.set(serial);
    state(data).codes.borrow_mut().clear();
}
unsafe extern "C" fn on_kb_leave(_: P, _: P, _: u32, _: P) {}
unsafe extern "C" fn on_key(data: P, _: P, serial: u32, _: u32, code: u32, pressed: u32) {
    if pressed == 1 {
        state(data).pressed(serial);
        state(data).codes.borrow_mut().push_back(code);
    }
}
unsafe extern "C" fn on_modifiers(_: P, _: P, _: u32, _: u32, _: u32, _: u32, _: u32) {}
unsafe extern "C" fn on_ptr_enter(_: P, _: P, _: u32, _: P, _: i32, _: i32) {}
unsafe extern "C" fn on_ptr_leave(_: P, _: P, _: u32, _: P) {}
unsafe extern "C" fn on_motion(_: P, _: P, _: u32, _: i32, _: i32) {}
unsafe extern "C" fn on_button(data: P, _: P, serial: u32, _: u32, _: u32, pressed: u32) {
    if pressed == 1 {
        state(data).pressed(serial);
    }
}
unsafe extern "C" fn on_axis(_: P, _: P, _: u32, _: u32, _: i32) {}

unsafe extern "C" fn on_token_done(data: P, _: P, token: *const c_char) {
    // SAFETY: libwayland passes a valid C string.
    let t = unsafe { CStr::from_ptr(token) }.to_string_lossy().into_owned();
    *state(data).token.borrow_mut() = Some(t);
}

static REGISTRY_LISTENER: RegistryListener = RegistryListener {
    global: on_global,
    global_remove: on_global_remove,
};
static SEAT_LISTENER: SeatListener = SeatListener {
    capabilities: on_capabilities,
};
static KEYBOARD_LISTENER: KeyboardListener = KeyboardListener {
    keymap: on_keymap,
    enter: on_kb_enter,
    leave: on_kb_leave,
    key: on_key,
    modifiers: on_modifiers,
};
static POINTER_LISTENER: PointerListener = PointerListener {
    enter: on_ptr_enter,
    leave: on_ptr_leave,
    motion: on_motion,
    button: on_button,
    axis: on_axis,
};
static TOKEN_LISTENER: TokenListener = TokenListener { done: on_token_done };

// ---- The API ------------------------------------------------------------------

pub struct Activation {
    display: P,
    queue: P,
    manager: Cell<P>,
    data_manager: Cell<P>,
    seat: Cell<P>,
    keyboard: Cell<bool>,
    pointer: Cell<bool>,
    /// Serial of the latest key or button press.
    serial: Cell<u32>,
    /// The same, or that of the keyboard's focus coming to us since.
    latest: Cell<u32>,
    /// Keys pressed that FLTK hasn't told us about yet, and the last it did.
    codes: RefCell<VecDeque<u32>>,
    code: Cell<Option<u32>>,
    token: RefCell<Option<String>>,
}

impl Activation {
    /// Binds the managers there are, and the seat, on FLTK's Wayland
    /// connection. `None` if that isn't working.
    /// Lives for the rest of the process.
    pub fn connect(display: P) -> Option<&'static Activation> {
        if display.is_null() {
            return None;
        }
        // SAFETY: libwayland calls on FLTK's live display; the proxies made
        // here belong to the private queue, and `st` is never freed.
        unsafe {
            let queue = wl_display_create_queue(display);
            let st: &'static Activation = Box::leak(Box::new(Activation {
                display,
                queue,
                manager: Cell::new(null_mut()),
                data_manager: Cell::new(null_mut()),
                seat: Cell::new(null_mut()),
                keyboard: Cell::new(false),
                pointer: Cell::new(false),
                serial: Cell::new(0),
                latest: Cell::new(0),
                codes: RefCell::default(),
                code: Cell::new(None),
                token: RefCell::new(None),
            }));
            let data = st as *const Activation as P;
            listen_to_registry(display, queue, &REGISTRY_LISTENER, data);
            // Globals, then the seat's capabilities.
            for _ in 0..2 {
                if wl_display_roundtrip_queue(display, queue) < 0 {
                    return None;
                }
            }
            Some(st)
        }
    }

    /// Handles what this queue has been sent so far, such as a keyboard
    /// appearing or a key press; FLTK reads the socket, this only dispatches.
    pub fn pump(&self) {
        // SAFETY: dispatches the private queue on the thread that owns it.
        unsafe { wl_display_dispatch_queue_pending(self.display, self.queue) };
    }

    /// Presents `token` (from whoever started us) for `surface`. Whether
    /// it could: not every compositor has activation.
    pub fn activate(&self, token: &str, surface: P) -> bool {
        let Ok(t) = CString::new(token) else { return false };
        if self.manager.get().is_null() {
            return false;
        }
        // SAFETY: activation.activate on live proxies; flushed so it's sent
        // even if the picker exits straight away.
        unsafe {
            wl_proxy_marshal_flags(
                self.manager.get(),
                ACTIVATION_ACTIVATE,
                null(),
                1,
                0,
                t.as_ptr(),
                surface,
            );
            wl_display_flush(self.display);
        }
        true
    }

    /// A new token for the latest key press or click in `surface`, to hand
    /// to the browser. `None` if the compositor doesn't answer.
    pub fn new_token(&self, surface: P) -> Option<String> {
        if self.manager.get().is_null() {
            return None;
        }
        // SAFETY: requests on live proxies; the token proxy is destroyed
        // before returning, and its listener data lives forever.
        unsafe {
            // Catch up on input this queue hasn't seen yet.
            if wl_display_roundtrip_queue(self.display, self.queue) < 0 {
                return None;
            }
            let tok = wl_proxy_marshal_flags(
                self.manager.get(),
                ACTIVATION_GET_TOKEN,
                &raw const TOKEN_INTERFACE,
                1,
                0,
                null_mut::<c_void>(),
            );
            wl_proxy_add_listener(tok, (&raw const TOKEN_LISTENER).cast(), self as *const Self as P);
            let (seat, serial) = (self.seat.get(), self.serial.get());
            if !seat.is_null() && serial != 0 {
                wl_proxy_marshal_flags(tok, TOKEN_SET_SERIAL, null(), 1, 0, serial, seat);
            }
            wl_proxy_marshal_flags(tok, TOKEN_SET_SURFACE, null(), 1, 0, surface);
            wl_proxy_marshal_flags(tok, TOKEN_COMMIT, null(), 1, 0);
            self.token.borrow_mut().take();
            for _ in 0..5 {
                if self.token.borrow().is_some() || wl_display_roundtrip_queue(self.display, self.queue) < 0 {
                    break;
                }
            }
            wl_proxy_marshal_flags(tok, TOKEN_DESTROY, null(), 1, WL_MARSHAL_FLAG_DESTROY);
            wl_display_flush(self.display);
            self.token.borrow_mut().take()
        }
    }

    /// The evdev code of the key press FLTK is telling us about, after a
    /// `pump`. Both hear of each press once, in the same order. `again` if
    /// it's telling us a second time; so it is too when there's no new
    /// press, as FLTK repeats a held key by itself.
    pub fn key_code(&self, again: bool) -> Option<u32> {
        if !again && let Some(c) = self.codes.borrow_mut().pop_front() {
            self.code.set(Some(c));
        }
        self.code.get()
    }

    fn pressed(&self, serial: u32) {
        self.serial.set(serial);
        self.latest.set(serial);
    }

    /// What it takes to claim the clipboard. `None` without a clipboard to
    /// claim, or an event to claim it for.
    pub fn for_copying(&self) -> Option<ForCopying> {
        // SAFETY: catches up on input this queue hasn't seen yet.
        if unsafe { wl_display_roundtrip_queue(self.display, self.queue) } < 0 {
            return None;
        }
        let c = ForCopying {
            display: self.display,
            queue: self.queue,
            manager: self.data_manager.get(),
            seat: self.seat.get(),
            serial: self.latest.get(),
        };
        (!c.manager.is_null() && !c.seat.is_null() && c.serial != 0).then_some(c)
    }
}

/// Live objects, whose events come on `queue`.
pub struct ForCopying {
    pub display: P,
    pub queue: P,
    /// The `wl_data_device_manager`.
    pub manager: P,
    pub seat: P,
    pub serial: u32,
}
