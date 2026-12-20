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
//! keyboard and pointer itself: FLTK keeps the serial private.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{null, null_mut};

#[repr(C)]
pub struct WlInterface {
    name: *const c_char,
    version: c_int,
    method_count: c_int,
    methods: *const WlMessage,
    event_count: c_int,
    events: *const WlMessage,
}

#[repr(C)]
pub struct WlMessage {
    name: *const c_char,
    signature: *const c_char,
    types: *const *const WlInterface,
}

// SAFETY: immutable tables of pointers to other statics, as libwayland
// expects; never written.
unsafe impl Sync for WlInterface {}
unsafe impl Sync for WlMessage {}

#[repr(transparent)]
struct Types<const N: usize>([*const WlInterface; N]);
// SAFETY: as above.
unsafe impl<const N: usize> Sync for Types<N> {}

#[link(name = "wayland-client")]
unsafe extern "C" {
    static wl_registry_interface: WlInterface;
    static wl_seat_interface: WlInterface;
    static wl_surface_interface: WlInterface;
    static wl_keyboard_interface: WlInterface;
    static wl_pointer_interface: WlInterface;

    fn wl_display_create_queue(d: *mut c_void) -> *mut c_void;
    fn wl_display_roundtrip_queue(d: *mut c_void, q: *mut c_void) -> c_int;
    fn wl_display_dispatch_queue_pending(d: *mut c_void, q: *mut c_void) -> c_int;
    fn wl_display_flush(d: *mut c_void) -> c_int;
    fn wl_proxy_create_wrapper(p: *mut c_void) -> *mut c_void;
    fn wl_proxy_wrapper_destroy(p: *mut c_void);
    fn wl_proxy_set_queue(p: *mut c_void, q: *mut c_void);
    fn wl_proxy_get_version(p: *mut c_void) -> u32;
    fn wl_proxy_add_listener(p: *mut c_void, listener: *const c_void, data: *mut c_void) -> c_int;
    fn wl_proxy_marshal_flags(
        p: *mut c_void,
        opcode: u32,
        interface: *const WlInterface,
        version: u32,
        flags: u32,
        ...
    ) -> *mut c_void;
}

const WL_MARSHAL_FLAG_DESTROY: u32 = 1;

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
const DISPLAY_GET_REGISTRY: u32 = 1;
const REGISTRY_BIND: u32 = 0;
const SEAT_GET_POINTER: u32 = 0;
const SEAT_GET_KEYBOARD: u32 = 1;

// ---- Listeners (version 1 of each interface: no later events arrive) ------------

type P = *mut c_void;

#[repr(C)]
struct RegistryListener {
    global: unsafe extern "C" fn(P, P, u32, *const c_char, u32),
    global_remove: unsafe extern "C" fn(P, P, u32),
}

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
    let bind = |i: *const WlInterface| {
        // SAFETY: registry.bind with the interface's own name, version 1.
        unsafe {
            wl_proxy_marshal_flags(
                registry,
                REGISTRY_BIND,
                i,
                1,
                0,
                name,
                (*i).name,
                1u32,
                null_mut::<c_void>(),
            )
        }
    };
    if iface == c"xdg_activation_v1" && st.manager.get().is_null() && version >= 1 {
        st.manager.set(bind(&raw const ACTIVATION_INTERFACE));
    } else if iface == c"wl_seat" && st.seat.get().is_null() {
        let seat = bind(&raw const wl_seat_interface);
        st.seat.set(seat);
        // SAFETY: a fresh proxy; the listener and data live forever.
        unsafe { wl_proxy_add_listener(seat, (&raw const SEAT_LISTENER).cast(), data) };
    }
}

unsafe extern "C" fn on_global_remove(_: P, _: P, _: u32) {}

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
            st.pointer.set(true);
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
            st.keyboard.set(true);
        }
    }
}

unsafe extern "C" fn on_keymap(_: P, _: P, _: u32, fd: i32, _: u32) {
    // SAFETY: the keymap descriptor is ours to close; FLTK gets its own.
    unsafe { libc::close(fd) };
}
unsafe extern "C" fn on_kb_enter(_: P, _: P, _: u32, _: P, _: P) {}
unsafe extern "C" fn on_kb_leave(_: P, _: P, _: u32, _: P) {}
unsafe extern "C" fn on_key(data: P, _: P, serial: u32, _: u32, _: u32, pressed: u32) {
    if pressed == 1 {
        state(data).serial.set(serial);
    }
}
unsafe extern "C" fn on_modifiers(_: P, _: P, _: u32, _: u32, _: u32, _: u32, _: u32) {}
unsafe extern "C" fn on_ptr_enter(_: P, _: P, _: u32, _: P, _: i32, _: i32) {}
unsafe extern "C" fn on_ptr_leave(_: P, _: P, _: u32, _: P) {}
unsafe extern "C" fn on_motion(_: P, _: P, _: u32, _: i32, _: i32) {}
unsafe extern "C" fn on_button(data: P, _: P, serial: u32, _: u32, _: u32, pressed: u32) {
    if pressed == 1 {
        state(data).serial.set(serial);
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
    seat: Cell<P>,
    keyboard: Cell<bool>,
    pointer: Cell<bool>,
    /// Serial of the latest key or button press.
    serial: Cell<u32>,
    token: RefCell<Option<String>>,
}

impl Activation {
    /// Binds the activation manager and the seat on FLTK's Wayland
    /// connection. `None` if the compositor doesn't offer activation.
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
                seat: Cell::new(null_mut()),
                keyboard: Cell::new(false),
                pointer: Cell::new(false),
                serial: Cell::new(0),
                token: RefCell::new(None),
            }));
            let data = st as *const Activation as P;
            let wrapper = wl_proxy_create_wrapper(display);
            wl_proxy_set_queue(wrapper, queue);
            let registry = wl_proxy_marshal_flags(
                wrapper,
                DISPLAY_GET_REGISTRY,
                &raw const wl_registry_interface,
                wl_proxy_get_version(wrapper),
                0,
                null_mut::<c_void>(),
            );
            wl_proxy_wrapper_destroy(wrapper);
            wl_proxy_add_listener(registry, (&raw const REGISTRY_LISTENER).cast(), data);
            // Globals, then the seat's capabilities.
            for _ in 0..2 {
                if wl_display_roundtrip_queue(display, queue) < 0 {
                    return None;
                }
            }
            (!st.manager.get().is_null()).then_some(st)
        }
    }

    /// Handles what this queue has been sent so far, such as a keyboard
    /// appearing or a key press; FLTK reads the socket, this only dispatches.
    pub fn pump(&self) {
        // SAFETY: dispatches the private queue on the thread that owns it.
        unsafe { wl_display_dispatch_queue_pending(self.display, self.queue) };
    }

    /// Presents `token` (from whoever started us) for `surface`.
    pub fn activate(&self, token: &str, surface: P) {
        let Ok(t) = CString::new(token) else { return };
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
    }

    /// A new token for the latest key press or click in `surface`, to hand
    /// to the browser. `None` if the compositor doesn't answer.
    pub fn new_token(&self, surface: P) -> Option<String> {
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
}
