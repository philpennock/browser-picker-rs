//! A virtual keyboard for a Wayland compositor, plugged in for as long as the
//! test wants it. A keyboard that's unplugged takes the focus with it, and a
//! program that's slow to notice a new one misses its keys: so not wtype,
//! which brings one for each run.
//!
//! Speaks the Wayland protocol itself: a request is the object's id, the
//! length and the request's number, then its arguments, in 32-bit words.

use std::io::{Read, Seek, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;

/// The object that's always there. We number the others, in order.
const DISPLAY: u32 = 1;

/// Ctrl's place among the modifiers.
const CTRL: u32 = 1 << 2;

pub struct Keyboard {
    socket: UnixStream,
    /// The last object's number, and the keyboard's.
    last_id: u32,
    id: u32,
    time: u32,
}

impl Keyboard {
    /// Plugs one in, with this XKB layout ("us").
    pub fn new(socket: &Path, layout: &str) -> Keyboard {
        let socket = UnixStream::connect(socket).unwrap();
        socket.set_read_timeout(Some(crate::common::LIMIT)).unwrap();
        let mut k = Keyboard {
            socket,
            last_id: DISPLAY,
            id: 0,
            time: 0,
        };
        let registry = k.new_id();
        k.send(DISPLAY, 1, &[registry]);
        // Which globals there are: their numbers and names.
        let mut globals = Vec::new();
        k.sync(|object, event, args| {
            if (object, event) == (registry, 0) {
                let len = word(args, 1) as usize;
                let name = String::from_utf8_lossy(&args[8..8 + len - 1]).into_owned();
                globals.push((name, word(args, 0)));
            }
        });
        let [seat, manager] = ["wl_seat", "zwp_virtual_keyboard_manager_v1"].map(|interface| {
            let global = globals.iter().find(|(name, _)| name == interface);
            let (_, number) = global.unwrap_or_else(|| panic!("the compositor has no {interface}"));
            let mut args = vec![*number, interface.len() as u32 + 1];
            // The name ends with a nul, and is padded to whole words.
            let mut name = interface.as_bytes().to_vec();
            name.resize(name.len() / 4 * 4 + 4, 0);
            args.extend((0..name.len() / 4).map(|i| word(&name, i)));
            let id = k.new_id();
            args.extend([1, id]);
            k.send(registry, 0, &args);
            id
        });
        k.id = k.new_id();
        k.send(manager, 0, &[seat, k.id]);
        k.set_layout(layout);
        k
    }

    fn new_id(&mut self) -> u32 {
        self.last_id += 1;
        self.last_id
    }

    pub fn set_layout(&mut self, layout: &str) {
        let keymap = format!(
            "xkb_keymap {{ xkb_keycodes {{ include \"evdev\" }}; xkb_types {{ include \"complete\" }}; \
             xkb_compat {{ include \"complete\" }}; xkb_symbols {{ include \"pc+{layout}\" }}; }};\0"
        );
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(keymap.as_bytes()).unwrap();
        file.rewind().unwrap();
        let xkb_v1 = 1;
        self.send_with(self.id, 0, &[xkb_v1, keymap.len() as u32], Some(file.as_raw_fd()));
        self.sync(|_, _, _| {});
    }

    /// Presses the key called `name` and lets it go, holding Ctrl if `ctrl+` is
    /// before it. The compositor has passed it on when this returns.
    pub fn press(&mut self, name: &str) {
        let (held, key) = match name.strip_prefix("ctrl+") {
            Some(key) => (CTRL, key),
            None => (0, name),
        };
        let code = code(key);
        self.hold(held);
        for down in [1, 0] {
            self.time += 1;
            self.send(self.id, 1, &[self.time, code, down]);
        }
        self.hold(0);
        self.sync(|_, _, _| {});
    }

    fn hold(&mut self, modifiers: u32) {
        self.send(self.id, 2, &[modifiers, 0, 0, 0]);
    }

    fn send(&mut self, object: u32, request: u32, args: &[u32]) {
        self.send_with(object, request, args, None);
    }

    /// Sends a request, with a descriptor beside it if there's one.
    fn send_with(&mut self, object: u32, request: u32, args: &[u32], fd: Option<RawFd>) {
        let len = 8 + 4 * args.len() as u32;
        let words = [object, len << 16 | request];
        let mut bytes: Vec<u8> = words.iter().chain(args).flat_map(|w| w.to_ne_bytes()).collect();
        let Some(fd) = fd else {
            return self.socket.write_all(&bytes).unwrap();
        };
        let mut part = libc::iovec {
            iov_base: bytes.as_mut_ptr().cast(),
            iov_len: bytes.len(),
        };
        let mut control = [0u64; 4];
        // SAFETY: everything pointed to outlives the call, and `control` has
        // room for the header and one descriptor.
        let sent = unsafe {
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut part;
            msg.msg_iovlen = 1;
            msg.msg_control = control.as_mut_ptr().cast();
            msg.msg_controllen = libc::CMSG_SPACE(4) as _;
            let c = libc::CMSG_FIRSTHDR(&msg);
            (*c).cmsg_level = libc::SOL_SOCKET;
            (*c).cmsg_type = libc::SCM_RIGHTS;
            (*c).cmsg_len = libc::CMSG_LEN(4) as _;
            libc::CMSG_DATA(c).cast::<RawFd>().write_unaligned(fd);
            libc::sendmsg(self.socket.as_raw_fd(), &msg, 0)
        };
        assert_eq!(sent, bytes.len() as isize, "sendmsg");
    }

    /// Waits until the compositor has done all it was asked. Gives `on_event`
    /// each event meanwhile: the object, the event's number and its arguments.
    fn sync(&mut self, mut on_event: impl FnMut(u32, u32, &[u8])) {
        let callback = self.new_id();
        self.send(DISPLAY, 0, &[callback]);
        loop {
            let mut head = [0; 8];
            self.socket
                .read_exact(&mut head)
                .expect("no answer from the compositor");
            let (object, rest) = (word(&head, 0), word(&head, 1));
            let mut args = vec![0; (rest >> 16) as usize - 8];
            self.socket.read_exact(&mut args).unwrap();
            match (object, rest & 0xffff) {
                (DISPLAY, 0) => panic!("the compositor refused: {}", String::from_utf8_lossy(&args)),
                (o, _) if o == callback => return,
                (object, event) => on_event(object, event, &args),
            }
        }
    }
}

/// Word number `i` in `bytes`.
fn word(bytes: &[u8], i: usize) -> u32 {
    u32::from_ne_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap())
}

/// The kernel's code for a key, by what's on it on a US keyboard.
fn code(name: &str) -> u32 {
    let rows = [
        (2, "1234567890"),
        (16, "qwertyuiop"),
        (30, "asdfghjkl"),
        (44, "zxcvbnm"),
    ];
    match name {
        "Escape" => 1,
        "Return" => 28,
        "F8" => 66,
        _ => rows
            .iter()
            .find_map(|(first, row)| Some(first + row.find(name)? as u32))
            .unwrap_or_else(|| panic!("no key {name}")),
    }
}
