//! What we use of libwayland-client, declared by hand, for `activation`,
//! `clipboard` and `holder`. FLTK links the library already.

use std::ffi::{CStr, c_char, c_int, c_void};

/// Any libwayland object, or the data a listener is given.
pub type P = *mut c_void;

#[repr(C)]
pub struct WlInterface {
    pub name: *const c_char,
    pub version: c_int,
    pub method_count: c_int,
    pub methods: *const WlMessage,
    pub event_count: c_int,
    pub events: *const WlMessage,
}

#[repr(C)]
pub struct WlMessage {
    pub name: *const c_char,
    pub signature: *const c_char,
    pub types: *const *const WlInterface,
}

/// A request or event, for the tables of a protocol described by hand.
pub const fn message(
    name: &'static CStr,
    signature: &'static CStr,
    types: *const *const WlInterface,
) -> WlMessage {
    WlMessage {
        name: name.as_ptr(),
        signature: signature.as_ptr(),
        types,
    }
}

// SAFETY: immutable tables of pointers to other statics, as libwayland
// expects; never written.
unsafe impl Sync for WlInterface {}
unsafe impl Sync for WlMessage {}

#[repr(transparent)]
pub struct Types<const N: usize>(pub [*const WlInterface; N]);
// SAFETY: as above.
unsafe impl<const N: usize> Sync for Types<N> {}

#[link(name = "wayland-client")]
unsafe extern "C" {
    pub static wl_registry_interface: WlInterface;
    pub static wl_seat_interface: WlInterface;
    pub static wl_surface_interface: WlInterface;
    pub static wl_keyboard_interface: WlInterface;
    pub static wl_pointer_interface: WlInterface;
    pub static wl_data_device_manager_interface: WlInterface;
    pub static wl_data_device_interface: WlInterface;
    pub static wl_data_source_interface: WlInterface;

    pub fn wl_display_create_queue(d: *mut c_void) -> *mut c_void;
    pub fn wl_display_roundtrip_queue(d: *mut c_void, q: *mut c_void) -> c_int;
    pub fn wl_display_dispatch_queue_pending(d: *mut c_void, q: *mut c_void) -> c_int;
    pub fn wl_display_dispatch_queue(d: *mut c_void, q: *mut c_void) -> c_int;
    pub fn wl_display_get_fd(d: *mut c_void) -> c_int;
    pub fn wl_display_flush(d: *mut c_void) -> c_int;
    pub fn wl_proxy_create_wrapper(p: *mut c_void) -> *mut c_void;
    pub fn wl_proxy_wrapper_destroy(p: *mut c_void);
    pub fn wl_proxy_set_queue(p: *mut c_void, q: *mut c_void);
    pub fn wl_proxy_get_version(p: *mut c_void) -> u32;
    pub fn wl_proxy_add_listener(p: *mut c_void, listener: *const c_void, data: *mut c_void) -> c_int;
    pub fn wl_proxy_marshal_flags(
        p: *mut c_void,
        opcode: u32,
        interface: *const WlInterface,
        version: u32,
        flags: u32,
        ...
    ) -> *mut c_void;
}

pub const WL_MARSHAL_FLAG_DESTROY: u32 = 1;

/// Opcodes of the core protocol.
pub const DISPLAY_GET_REGISTRY: u32 = 1;
pub const REGISTRY_BIND: u32 = 0;

#[repr(C)]
pub struct RegistryListener {
    pub global: unsafe extern "C" fn(P, P, u32, *const c_char, u32),
    pub global_remove: unsafe extern "C" fn(P, P, u32),
}

pub unsafe extern "C" fn on_global_remove(_: P, _: P, _: u32) {}

/// Binds global `name` as interface `i`, at version 1.
///
/// # Safety
/// `registry` must be a live wl_registry that announced `name` as an `i`.
pub unsafe fn bind(registry: P, name: u32, i: *const WlInterface) -> P {
    // SAFETY: registry.bind with the interface's own name.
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
            std::ptr::null_mut::<c_void>(),
        )
    }
}

/// Asks for the globals, to be announced to `listener` on `queue`.
///
/// # Safety
/// `display` and `queue` must be live, and `listener` and `data` stay so
/// for as long as the queue is dispatched.
pub unsafe fn listen_to_registry(display: P, queue: P, listener: &'static RegistryListener, data: P) {
    // SAFETY: as promised by the caller; the wrapper only serves to put the
    // registry on our queue from the start.
    unsafe {
        let wrapper = wl_proxy_create_wrapper(display);
        wl_proxy_set_queue(wrapper, queue);
        let registry = wl_proxy_marshal_flags(
            wrapper,
            DISPLAY_GET_REGISTRY,
            &raw const wl_registry_interface,
            wl_proxy_get_version(wrapper),
            0,
            std::ptr::null_mut::<c_void>(),
        );
        wl_proxy_wrapper_destroy(wrapper);
        wl_proxy_add_listener(registry, (listener as *const RegistryListener).cast(), data);
    }
}
