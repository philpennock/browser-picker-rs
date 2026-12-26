//! Both selections under Wayland, on FLTK's connection.
//!
//! The compositor tells whoever has the keyboard focus what's on offer, in
//! which types; the text then comes from its owner through a pipe. This uses
//! the core protocol's `wl_data_device` and `primary-selection-unstable-v1`,
//! not the protocols for clipboard managers, which need no focus but which
//! GNOME doesn't have.
//!
//! FLTK's own reader can't do PRIMARY, waits for the owner for as long as it
//! takes, takes any amount, and changes line ends. As in `activation`,
//! everything here is on a private event queue, which FLTK's reads fill.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString, c_char, c_void};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use super::{Answer, Clipboards, PATIENCE, Plan, Selection, plan};
use crate::launch::LONGEST;
use crate::wayland::*;

/// How long after we have the focus the compositor has to say what's on
/// offer. It takes a few milliseconds.
const OFFER_PATIENCE: Duration = Duration::from_millis(500);

// ---- primary-selection-unstable-v1, by hand ------------------------------------

static NONE: Types<2> = Types([null(), null()]);
static DEVICE_NEW: Types<2> = Types([&raw const DEVICE_INTERFACE, &raw const wl_seat_interface]);
static OFFER_ARG: Types<1> = Types([&raw const OFFER_INTERFACE]);

const fn message(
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

static MANAGER_REQUESTS: [WlMessage; 3] = [
    // Never sent, so its argument's type isn't given.
    message(c"create_source", c"n", NONE.0.as_ptr()),
    message(c"get_device", c"no", DEVICE_NEW.0.as_ptr()),
    message(c"destroy", c"", NONE.0.as_ptr()),
];
static MANAGER_INTERFACE: WlInterface = WlInterface {
    name: c"zwp_primary_selection_device_manager_v1".as_ptr(),
    version: 1,
    method_count: 3,
    methods: MANAGER_REQUESTS.as_ptr(),
    event_count: 0,
    events: null(),
};

static DEVICE_REQUESTS: [WlMessage; 2] = [
    // Nor is this.
    message(c"set_selection", c"?ou", NONE.0.as_ptr()),
    message(c"destroy", c"", NONE.0.as_ptr()),
];
static DEVICE_EVENTS: [WlMessage; 2] = [
    message(c"data_offer", c"n", OFFER_ARG.0.as_ptr()),
    message(c"selection", c"?o", OFFER_ARG.0.as_ptr()),
];
static DEVICE_INTERFACE: WlInterface = WlInterface {
    name: c"zwp_primary_selection_device_v1".as_ptr(),
    version: 1,
    method_count: 2,
    methods: DEVICE_REQUESTS.as_ptr(),
    event_count: 2,
    events: DEVICE_EVENTS.as_ptr(),
};

static OFFER_REQUESTS: [WlMessage; 2] = [
    message(c"receive", c"sh", NONE.0.as_ptr()),
    message(c"destroy", c"", NONE.0.as_ptr()),
];
static OFFER_EVENTS: [WlMessage; 1] = [message(c"offer", c"s", NONE.0.as_ptr())];
static OFFER_INTERFACE: WlInterface = WlInterface {
    name: c"zwp_primary_selection_offer_v1".as_ptr(),
    version: 1,
    method_count: 2,
    methods: OFFER_REQUESTS.as_ptr(),
    event_count: 1,
    events: OFFER_EVENTS.as_ptr(),
};

// Opcodes. Both managers have `get_*device` at the same one.
const MANAGER_GET_DEVICE: u32 = 1;

impl Selection {
    fn offer_receive(self) -> u32 {
        match self {
            Selection::Clipboard => 1,
            Selection::Primary => 0,
        }
    }

    fn offer_destroy(self) -> u32 {
        match self {
            Selection::Clipboard => 2,
            Selection::Primary => 1,
        }
    }
}

// ---- Listeners (version 1 of each interface: no later events arrive) ------------

#[repr(C)]
struct DataDeviceListener {
    data_offer: unsafe extern "C" fn(P, P, P),
    enter: unsafe extern "C" fn(P, P, u32, P, i32, i32, P),
    leave: unsafe extern "C" fn(P, P),
    motion: unsafe extern "C" fn(P, P, u32, i32, i32),
    drop: unsafe extern "C" fn(P, P),
    selection: unsafe extern "C" fn(P, P, P),
}

#[repr(C)]
struct PrimaryDeviceListener {
    data_offer: unsafe extern "C" fn(P, P, P),
    selection: unsafe extern "C" fn(P, P, P),
}

#[repr(C)]
struct OfferListener {
    offer: unsafe extern "C" fn(P, P, *const c_char),
}

fn device<'a>(data: P) -> &'a Device {
    // SAFETY: every listener below is registered with a pointer to a Device
    // in the leaked, never-freed Shared.
    unsafe { &*(data as *const Device) }
}

unsafe extern "C" fn on_global(data: P, registry: P, name: u32, interface: *const c_char, _: u32) {
    // SAFETY: registered with a pointer to the leaked Shared, and libwayland
    // passes a valid C string.
    let (st, iface) = unsafe { (&*(data as *const Shared), CStr::from_ptr(interface)) };
    let slot = |cell: &Cell<P>, i| {
        if cell.get().is_null() {
            // SAFETY: the registry has just announced this global.
            cell.set(unsafe { bind(registry, name, i) });
        }
    };
    if iface == c"wl_seat" {
        slot(&st.seat, &raw const wl_seat_interface);
    } else if iface == c"wl_data_device_manager" {
        slot(&st.managers[0], &raw const wl_data_device_manager_interface);
    } else if iface == c"zwp_primary_selection_device_manager_v1" {
        slot(&st.managers[1], &raw const MANAGER_INTERFACE);
    }
}

unsafe extern "C" fn on_data_offer(data: P, _: P, offer: P) {
    let d = device(data);
    d.offers.borrow_mut().push((offer, Vec::new()));
    // SAFETY: a fresh proxy; the listener and data live forever.
    unsafe { wl_proxy_add_listener(offer, (&raw const OFFER_LISTENER).cast(), data) };
}

unsafe extern "C" fn on_offer(data: P, offer: P, mime: *const c_char) {
    // SAFETY: libwayland passes a valid C string.
    let mime = unsafe { CStr::from_ptr(mime) }.to_string_lossy().into_owned();
    if let Some((_, types)) = device(data)
        .offers
        .borrow_mut()
        .iter_mut()
        .find(|(o, _)| *o == offer)
    {
        types.push(mime);
    }
}

unsafe extern "C" fn on_selection(data: P, _: P, offer: P) {
    let d = device(data);
    d.told.set(true);
    // The last selection's offer is dead now.
    d.offers.borrow_mut().retain(|(o, _)| {
        let keep = *o == offer;
        if !keep {
            d.destroy(*o);
        }
        keep
    });
}

unsafe extern "C" fn on_enter(data: P, _: P, _: u32, _: P, _: i32, _: i32, offer: P) {
    // Something dragged over the window, which takes no drops.
    let d = device(data);
    d.offers.borrow_mut().retain(|(o, _)| {
        let keep = *o != offer;
        if !keep {
            d.destroy(*o);
        }
        keep
    });
}
unsafe extern "C" fn on_leave(_: P, _: P) {}
unsafe extern "C" fn on_motion(_: P, _: P, _: u32, _: i32, _: i32) {}
unsafe extern "C" fn on_drop(_: P, _: P) {}

static REGISTRY_LISTENER: RegistryListener = RegistryListener {
    global: on_global,
    global_remove: on_global_remove,
};
static DATA_DEVICE_LISTENER: DataDeviceListener = DataDeviceListener {
    data_offer: on_data_offer,
    enter: on_enter,
    leave: on_leave,
    motion: on_motion,
    drop: on_drop,
    selection: on_selection,
};
static PRIMARY_DEVICE_LISTENER: PrimaryDeviceListener = PrimaryDeviceListener {
    data_offer: on_data_offer,
    selection: on_selection,
};
static OFFER_LISTENER: OfferListener = OfferListener { offer: on_offer };

// ---- The API ------------------------------------------------------------------

struct Shared {
    seat: Cell<P>,
    /// For CLIPBOARD, then PRIMARY.
    managers: [Cell<P>; 2],
    devices: [Device; 2],
}

struct Device {
    selection: Selection,
    /// Offers with their types: the selection's, and any still being
    /// announced.
    offers: RefCell<Vec<(P, Vec<String>)>>,
    /// Whether the compositor has said what there is, if only nothing.
    told: Cell<bool>,
}

impl Device {
    fn new(selection: Selection) -> Self {
        Device {
            selection,
            offers: RefCell::default(),
            told: Cell::new(false),
        }
    }

    fn destroy(&self, offer: P) {
        // SAFETY: the offer's destructor, once, as it leaves `offers`.
        unsafe {
            wl_proxy_marshal_flags(
                offer,
                self.selection.offer_destroy(),
                null(),
                1,
                WL_MARSHAL_FLAG_DESTROY,
            )
        };
    }

    /// Asks for the selection's text, if it has any.
    fn ask(&self) -> Result<File, Answer> {
        let offers = self.offers.borrow();
        let Some((offer, types)) = offers.first() else {
            return Err(Answer::Empty);
        };
        let mime = match plan(types) {
            Plan::Ask(t) => types
                .iter()
                .find(|o| o.eq_ignore_ascii_case(t))
                .and_then(|t| CString::new(t.as_str()).ok()),
            Plan::Settled(a) => return Err(a),
        };
        let Some(mime) = mime else {
            return Err(Answer::NotText);
        };
        let mut fds = [0; 2];
        // SAFETY: plain system calls; both ends are owned by the Files.
        let (ours, theirs) = unsafe {
            if libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
                return Err(Answer::TimedOut);
            }
            // Ours alone: a pipe's ends have their own flags.
            libc::fcntl(fds[0], libc::F_SETFL, libc::O_NONBLOCK);
            (File::from_raw_fd(fds[0]), File::from_raw_fd(fds[1]))
        };
        // SAFETY: offer.receive on a live offer; libwayland duplicates the
        // descriptor, so ours can be closed.
        unsafe {
            wl_proxy_marshal_flags(
                *offer,
                self.selection.offer_receive(),
                null(),
                1,
                0,
                mime.as_ptr(),
                theirs.as_raw_fd(),
            );
        }
        Ok(ours)
    }
}

enum Step {
    Idle,
    /// For the compositor to say what's on offer.
    Offer(Instant),
    Text(File, Vec<u8>, Instant),
}

pub struct Reader {
    display: P,
    queue: P,
    shared: &'static Shared,
    steps: [Step; 2],
}

impl Reader {
    /// Call this before showing the window: Mutter only tells a client what
    /// there is as it gets the focus. Lives for the rest of the process.
    pub fn connect(display: P) -> Reader {
        let shared: &'static Shared = Box::leak(Box::new(Shared {
            seat: Cell::new(null_mut()),
            managers: [Cell::new(null_mut()), Cell::new(null_mut())],
            devices: Selection::BOTH.map(Device::new),
        }));
        // SAFETY: libwayland calls on FLTK's live display; the proxies made
        // here belong to the private queue, and `shared` is never freed.
        let queue = unsafe {
            let queue = wl_display_create_queue(display);
            let data = shared as *const Shared as P;
            listen_to_registry(display, queue, &REGISTRY_LISTENER, data);
            wl_display_roundtrip_queue(display, queue);
            let kinds = [
                (
                    &raw const wl_data_device_interface,
                    (&raw const DATA_DEVICE_LISTENER).cast(),
                ),
                (
                    &raw const DEVICE_INTERFACE,
                    (&raw const PRIMARY_DEVICE_LISTENER).cast::<c_void>(),
                ),
            ];
            for (i, (interface, listener)) in kinds.into_iter().enumerate() {
                let manager = shared.managers[i].get();
                if manager.is_null() || shared.seat.get().is_null() {
                    continue;
                }
                let device = wl_proxy_marshal_flags(
                    manager,
                    MANAGER_GET_DEVICE,
                    interface,
                    1,
                    0,
                    null_mut::<c_void>(),
                    shared.seat.get(),
                );
                wl_proxy_add_listener(device, listener, &raw const shared.devices[i] as P);
            }
            wl_display_flush(display);
            queue
        };
        Reader {
            display,
            queue,
            shared,
            steps: [Step::Idle, Step::Idle],
        }
    }

    /// Moves selection `i` on as far as it goes.
    fn advance(&mut self, i: usize) -> Option<Answer> {
        let (step, device) = (&mut self.steps[i], &self.shared.devices[i]);
        if let Step::Offer(since) = step {
            if self.shared.managers[i].get().is_null() {
                return Some(Answer::Missing);
            }
            if !device.told.get() {
                return (since.elapsed() > OFFER_PATIENCE).then_some(Answer::Empty);
            }
            match device.ask() {
                Ok(pipe) => *step = Step::Text(pipe, Vec::new(), Instant::now()),
                Err(a) => return Some(a),
            }
            // SAFETY: sends the request.
            unsafe { wl_display_flush(self.display) };
        }
        let Step::Text(pipe, got, since) = step else {
            return None;
        };
        let mut buf = [0u8; 16 * 1024];
        loop {
            match pipe.read(&mut buf) {
                Ok(0) => return Some(Answer::Text(std::mem::take(got))),
                Ok(n) if got.len() + n > LONGEST => return Some(Answer::TooLong),
                Ok(n) => got.extend(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock && since.elapsed() < PATIENCE => return None,
                Err(_) => return Some(Answer::TimedOut),
            }
        }
    }
}

impl Clipboards for Reader {
    fn read(&mut self) {
        self.steps = [Step::Offer(Instant::now()), Step::Offer(Instant::now())];
    }

    fn poll(&mut self) -> Option<(Selection, Answer)> {
        // SAFETY: dispatches the private queue on the thread that owns it;
        // FLTK has read the socket.
        unsafe { wl_display_dispatch_queue_pending(self.display, self.queue) };
        for (i, s) in Selection::BOTH.into_iter().enumerate() {
            if let Some(a) = self.advance(i) {
                self.steps[i] = Step::Idle;
                return Some((s, a));
            }
        }
        None
    }

    fn busy(&self) -> bool {
        self.steps.iter().any(|s| !matches!(s, Step::Idle))
    }
}
