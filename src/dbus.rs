//! Just enough D-Bus to read a few desktop settings from the portal.
//!
//! The desktop's light/dark, contrast and text-size preferences live in
//! the XDG desktop portal (`org.freedesktop.portal.Settings`), on the
//! session bus.
//! That's a few method calls, so rather than load libdbus (and the eight
//! libraries it brings) this speaks the wire protocol directly: connect,
//! authenticate as our uid, say Hello, send the calls, read their replies.
//!
//! Every failure (no bus, no portal, an unexpected reply, a slow answer)
//! leaves that setting unanswered; the caller falls back to defaults.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

/// What the desktop says about how apps should look.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Looks {
    /// The portal's `color-scheme`: 0 no preference, 1 dark, 2 light.
    pub colour_scheme: Option<u32>,
    pub high_contrast: bool,
    /// GNOME's text scaling ("Large Text" is 1.25), if the desktop said.
    pub text_scale: Option<f64>,
}

const SETTINGS: [(&str, &str); 4] = [
    ("org.freedesktop.appearance", "color-scheme"),
    // 1 is "higher contrast" (portal 1.20 and later).
    ("org.freedesktop.appearance", "contrast"),
    // GNOME's own switch, which older portals pass through.
    ("org.gnome.desktop.a11y.interface", "high-contrast"),
    // A double. FLTK's X11 side gets it through Xft.dpi; Wayland has no
    // equivalent, so the picker applies it there itself.
    ("org.gnome.desktop.interface", "text-scaling-factor"),
];

/// Connects to the session bus: just the socket, so it's quick enough for
/// the main thread. Everything else happens in `desktop_looks`, which can
/// then run on another thread without opening anything new.
pub fn connect_session() -> Option<UnixStream> {
    match std::env::var("DBUS_SESSION_BUS_ADDRESS") {
        Ok(a) if !a.is_empty() => connect(&a),
        // The usual place. A path, not an address, so not unescaped.
        _ => {
            let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
            let bus = std::path::Path::new(&dir).join("bus");
            connect_unix(bus.as_os_str().as_bytes(), false)
        }
    }
}

/// Asks the portal over `bus` (from `connect_session`).
pub fn desktop_looks(bus: UnixStream, timeout: Duration) -> Looks {
    let v = {
        let _dumpable = Dumpable::for_the_portal();
        ask(bus, &PORTAL, &SETTINGS, timeout)
    };
    crate::trace::mark(&format!("portal said {v:?}"));
    looks(&v)
}

/// Whether something that reads windows to people is running: it says so
/// through the accessibility bus's launcher, which we don't start if it isn't there.
pub fn screen_reader_on(bus: UnixStream, timeout: Duration) -> bool {
    let v = ask(bus, &A11Y, &[("org.a11y.Status", "IsEnabled")], timeout);
    crate::trace::mark(&format!("accessibility said {v:?}"));
    v[0] == Some(1.0)
}

/// Makes the process dumpable while it talks to the portal, and not again
/// after (see `argv`, which turns it off before `main`).
///
/// xdg-desktop-portal works out which app is calling from
/// `/proc/<pid>/root`, which a non-dumpable process's other users can't
/// open, and it refuses every call it can't place. As root that goes
/// unnoticed; as anyone else every setting came back unanswered. The
/// window is the portal's round trip, a few milliseconds, at most `timeout`.
struct Dumpable;

impl Dumpable {
    fn for_the_portal() -> Dumpable {
        // SAFETY: prctl with plain integer arguments.
        unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 1, 0, 0, 0) };
        Dumpable
    }
}

impl Drop for Dumpable {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
    }
}

fn looks(v: &[Option<f64>]) -> Looks {
    // Only whole numbers are a colour scheme or a contrast setting.
    let whole = |x: Option<f64>| x.filter(|x| x.fract() == 0.0 && *x >= 0.0).map(|x| x as u32);
    Looks {
        colour_scheme: whole(v[0]),
        high_contrast: whole(v[1]) == Some(1) || whole(v[2]) == Some(1),
        text_scale: v[3].filter(|x| x.is_finite() && *x > 0.0),
    }
}

/// Connects to the first `unix:path=` or `unix:abstract=` address that
/// answers.
fn connect(addresses: &str) -> Option<UnixStream> {
    for addr in addresses.split(';') {
        let Some(params) = addr.strip_prefix("unix:") else {
            continue;
        };
        for kv in params.split(',') {
            let Some((k, v)) = kv.split_once('=') else {
                continue;
            };
            let Some(v) = unescape(v) else { continue };
            let stream = match k {
                "path" => connect_unix(&v, false),
                "abstract" => connect_unix(&v, true),
                _ => continue,
            };
            if stream.is_some() {
                return stream;
            }
        }
    }
    None
}

/// A connected Unix socket, or `None` at once if the other end isn't
/// accepting: the connect is non-blocking, since a listener that never
/// accepts (a hung bus, or one made to look hung) would otherwise block the
/// caller, which is the main thread, forever.
fn connect_unix(name: &[u8], is_abstract: bool) -> Option<UnixStream> {
    use std::os::fd::FromRawFd;
    // SAFETY: plain socket calls on a sockaddr_un we fill in, with lengths
    // checked against sun_path; the fd is owned by the UnixStream at once.
    unsafe {
        let mut sa: libc::sockaddr_un = std::mem::zeroed();
        // Room for the leading nul (abstract) or the trailing one (path).
        if name.contains(&0) || name.len() + 1 > sa.sun_path.len() {
            return None;
        }
        let fd = libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        );
        if fd < 0 {
            return None;
        }
        let stream = UnixStream::from_raw_fd(fd);
        sa.sun_family = libc::AF_UNIX as libc::sa_family_t;
        let start = usize::from(is_abstract);
        for (i, b) in name.iter().enumerate() {
            sa.sun_path[start + i] = *b as libc::c_char;
        }
        let len = std::mem::offset_of!(libc::sockaddr_un, sun_path)
            + start
            + name.len()
            + usize::from(!is_abstract);
        let sa_ptr = (&raw const sa).cast::<libc::sockaddr>();
        if libc::connect(fd, sa_ptr, len as libc::socklen_t) != 0 {
            return None; // including EAGAIN: not accepting now
        }
        stream.set_nonblocking(false).ok()?;
        Some(stream)
    }
}

/// Reads that give up at a fixed time, however the bytes trickle in (a
/// per-read timeout alone restarts with every byte).
struct Deadline {
    stream: UnixStream,
    end: Instant,
}

impl Read for Deadline {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buf)
    }
}

/// Percent-decoding, as D-Bus addresses use.
fn unescape(v: &str) -> Option<Vec<u8>> {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            // Two hex digits (from_str_radix alone would take "+f").
            let hex = b
                .get(i + 1..i + 3)
                .filter(|h| h.iter().all(u8::is_ascii_hexdigit))?;
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    Some(out)
}

/// Connects, authenticates and says Hello (the reply isn't waited for).
/// Returns the reader and writer halves.
fn open(stream: UnixStream, timeout: Duration) -> Option<(BufReader<Deadline>, UnixStream)> {
    stream.set_write_timeout(Some(timeout)).ok()?;
    let mut w = stream.try_clone().ok()?;
    let mut r = BufReader::new(Deadline {
        stream,
        end: Instant::now() + timeout,
    });
    // SASL: a nul byte, then EXTERNAL with our uid (hex of its decimal).
    // SAFETY: getuid can't fail.
    let uid = unsafe { libc::getuid() }.to_string();
    let hex: String = uid.bytes().map(|b| format!("{b:02x}")).collect();
    w.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())
        .ok()?;
    let mut line = String::new();
    (&mut r).take(256).read_line(&mut line).ok()?;
    if !line.starts_with("OK ") {
        return None;
    }
    let mut out = b"BEGIN\r\n".to_vec();
    out.extend(Msg::call(1, BUS, BUS_PATH, BUS, "Hello").encode());
    w.write_all(&out).ok()?;
    Some((r, w))
}

const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

/// Something on the bus with settings to read, by a method that takes two
/// strings and answers with a variant.
struct Service {
    name: &'static str,
    path: &'static str,
    interface: &'static str,
    method: &'static str,
    /// Whether the bus may start it.
    start: bool,
}

const PORTAL: Service = Service {
    name: "org.freedesktop.portal.Desktop",
    path: "/org/freedesktop/portal/desktop",
    interface: "org.freedesktop.portal.Settings",
    method: "Read",
    start: true,
};

const A11Y: Service = Service {
    name: "org.a11y.Bus",
    path: "/org/a11y/bus",
    interface: "org.freedesktop.DBus.Properties",
    method: "Get",
    start: false,
};

/// Reads each `(namespace, key)`, all on one connection; `None` for any
/// that isn't answered with a number or a boolean, by the service, within
/// `timeout` overall.
fn ask(bus: UnixStream, of: &Service, keys: &[(&str, &str)], timeout: Duration) -> Vec<Option<f64>> {
    let mut replies = Replies::new(keys.len());
    let Some((mut r, mut w)) = open(bus, timeout) else {
        return replies.answers;
    };
    // Serial 1 was Hello. 2 asks the bus who owns the portal's name, so
    // only that connection's replies are believed: any other client can
    // send us a "reply". The reads are 3, 4, ...
    let mut owner = Msg::call(2, BUS, BUS_PATH, BUS, "GetNameOwner");
    owner.args = vec![Arg::Str(of.name.into())];
    let mut calls = owner.encode();
    for (i, (namespace, key)) in keys.iter().enumerate() {
        let mut call = Msg::call(FIRST_READ + i as u32, of.name, of.path, of.interface, of.method);
        call.no_start = !of.start;
        call.args = vec![Arg::Str((*namespace).into()), Arg::Str((*key).into())];
        calls.extend(call.encode());
    }
    if w.write_all(&calls).is_err() {
        return replies.answers;
    }
    while !replies.done() {
        let Some(msg) = read_message(&mut r) else { break };
        replies.take(msg);
    }
    replies.answers
}

const FIRST_READ: u32 = 3;

/// Matches replies to the calls `read_settings` made.
struct Replies {
    answers: Vec<Option<f64>>,
    /// The portal's unique name, once the bus has said.
    owner: Option<String>,
    /// The bus answered GetNameOwner (with a name, or "no owner").
    owner_known: bool,
    /// Read replies seen before the owner was known: (sender, call, answer).
    early: Vec<(Option<String>, usize, Option<f64>)>,
    answered: Vec<bool>,
}

impl Replies {
    fn new(n: usize) -> Replies {
        Replies {
            answers: vec![None; n],
            owner: None,
            owner_known: false,
            early: Vec::new(),
            answered: vec![false; n],
        }
    }

    fn done(&self) -> bool {
        self.owner_known && (self.owner.is_none() || self.answered.iter().all(|a| *a))
    }

    fn take(&mut self, msg: Received) {
        // Only returns and errors answer anything (a signal can carry a
        // reply serial too).
        if msg.kind != MSG_RETURN && msg.kind != MSG_ERROR {
            return;
        }
        match msg.reply_serial {
            Some(2) if !self.owner_known && msg.sender.as_deref() == Some(BUS) => {
                self.owner_known = true;
                if msg.kind == MSG_RETURN && msg.signature == "s" {
                    self.owner = string_at(&msg.body, 0, msg.little);
                }
                for (sender, i, v) in std::mem::take(&mut self.early) {
                    self.answer(sender.as_deref(), i, v);
                }
            }
            Some(n) if n >= FIRST_READ && ((n - FIRST_READ) as usize) < self.answers.len() => {
                let i = (n - FIRST_READ) as usize;
                let v = if msg.kind == MSG_RETURN && msg.signature == "v" {
                    variant_number(&msg.body, 0, msg.little)
                } else {
                    None
                };
                if self.owner_known {
                    self.answer(msg.sender.as_deref(), i, v);
                } else {
                    self.early.push((msg.sender, i, v));
                }
            }
            _ => {}
        }
    }

    fn answer(&mut self, sender: Option<&str>, i: usize, v: Option<f64>) {
        if self.owner.is_some() && sender == self.owner.as_deref() && !self.answered[i] {
            self.answered[i] = true;
            self.answers[i] = v;
        }
    }
}

/// A string at `at` (4-aligned length, bytes, nul).
fn string_at(b: &[u8], at: usize, little: bool) -> Option<String> {
    let at = align(at, 4);
    let n = u32_at(b, at, little)? as usize;
    let s = b.get(at + 4..at.checked_add(4)?.checked_add(n)?)?;
    String::from_utf8(s.to_vec()).ok()
}

const MSG_CALL: u8 = 1;
const MSG_RETURN: u8 = 2;
const MSG_ERROR: u8 = 3;

/// An argument to encode. `Nested(n, t, v)`: `v`, of type `t` (`'u'` or
/// `'b'`), in `n` levels of variant; `Double(n, v)` the same for a double.
#[derive(Debug, Clone)]
enum Arg {
    Str(String),
    #[cfg(test)]
    U32(u32),
    #[cfg(test)]
    Nested(usize, char, u32),
    #[cfg(test)]
    Double(usize, f64),
}

/// An outgoing message. Little-endian.
#[derive(Default)]
struct Msg {
    kind: u8,
    /// The bus mustn't start the destination for this.
    no_start: bool,
    serial: u32,
    path: Option<String>,
    interface: Option<String>,
    member: Option<String>,
    error_name: Option<String>,
    reply_serial: Option<u32>,
    destination: Option<String>,
    args: Vec<Arg>,
}

impl Msg {
    fn call(serial: u32, dest: &str, path: &str, iface: &str, member: &str) -> Msg {
        Msg {
            kind: MSG_CALL,
            serial,
            path: Some(path.into()),
            interface: Some(iface.into()),
            member: Some(member.into()),
            destination: Some(dest.into()),
            ..Msg::default()
        }
    }

    fn encode(&self) -> Vec<u8> {
        let mut body = Writer::default();
        let mut sig = String::new();
        for a in &self.args {
            match a {
                Arg::Str(s) => {
                    sig.push('s');
                    body.string(s);
                }
                #[cfg(test)]
                Arg::U32(v) => {
                    sig.push('u');
                    body.u32(*v);
                }
                #[cfg(test)]
                Arg::Nested(n, t, v) => {
                    sig.push('v');
                    for _ in 1..*n {
                        body.signature("v");
                    }
                    body.signature(&t.to_string());
                    body.u32(*v);
                }
                #[cfg(test)]
                Arg::Double(n, v) => {
                    sig.push('v');
                    for _ in 1..*n {
                        body.signature("v");
                    }
                    body.signature("d");
                    body.align(8);
                    body.buf.extend(v.to_le_bytes());
                }
            }
        }
        // Header fields, a(yv). Offsets count from the message start, which
        // the 16-byte fixed header keeps 8-aligned.
        let mut f = Writer { buf: vec![0; 16] };
        let mut field = |code: u8, ty: &str, val: &str| {
            f.align(8);
            f.buf.push(code);
            f.signature(ty);
            match ty {
                "g" => f.signature(val),
                "u" => f.u32(val.parse().unwrap()),
                _ => f.string(val),
            }
        };
        let fields: [(u8, &str, Option<String>); 7] = [
            (1, "o", self.path.clone()),
            (2, "s", self.interface.clone()),
            (3, "s", self.member.clone()),
            (4, "s", self.error_name.clone()),
            (5, "u", self.reply_serial.map(|s| s.to_string())),
            (6, "s", self.destination.clone()),
            (8, "g", (!sig.is_empty()).then(|| sig.clone())),
        ];
        for (code, ty, v) in fields {
            if let Some(v) = v {
                field(code, ty, &v);
            }
        }
        let fields = &f.buf[16..];
        let mut h = Writer::default();
        h.buf
            .extend([b'l', self.kind, if self.no_start { 2 } else { 0 }, 1]);
        h.u32(body.buf.len() as u32);
        h.u32(self.serial);
        h.u32(fields.len() as u32);
        h.buf.extend_from_slice(fields);
        h.align(8);
        h.buf.extend(body.buf);
        h.buf
    }
}

#[derive(Default)]
struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn align(&mut self, n: usize) {
        while !self.buf.len().is_multiple_of(n) {
            self.buf.push(0);
        }
    }
    fn u32(&mut self, v: u32) {
        self.align(4);
        self.buf.extend(v.to_le_bytes());
    }
    fn string(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.buf.extend(s.as_bytes());
        self.buf.push(0);
    }
    fn signature(&mut self, s: &str) {
        self.buf.push(s.len() as u8);
        self.buf.extend(s.as_bytes());
        self.buf.push(0);
    }
}

/// An incoming message: the header fields this needs, and the body.
struct Received {
    kind: u8,
    little: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    serial: u32,
    reply_serial: Option<u32>,
    #[cfg_attr(not(test), allow(dead_code))]
    sender: Option<String>,
    signature: String,
    /// Starts 8-aligned, so alignment can count from the body's start.
    body: Vec<u8>,
}

fn u32_at(b: &[u8], at: usize, little: bool) -> Option<u32> {
    let s: [u8; 4] = b.get(at..at + 4)?.try_into().ok()?;
    Some(if little {
        u32::from_le_bytes(s)
    } else {
        u32::from_be_bytes(s)
    })
}

fn align(n: usize, to: usize) -> usize {
    n.div_ceil(to) * to
}

const MAX_MESSAGE: usize = 1 << 20;

fn read_message(r: &mut impl Read) -> Option<Received> {
    let mut fixed = [0u8; 16];
    r.read_exact(&mut fixed).ok()?;
    let little = match fixed[0] {
        b'l' => true,
        b'B' => false,
        _ => return None,
    };
    let body_len = u32_at(&fixed, 4, little)? as usize;
    let fields_len = u32_at(&fixed, 12, little)? as usize;
    // Each first, so the sums below can't overflow (on 32 bits).
    if body_len > MAX_MESSAGE || fields_len > MAX_MESSAGE {
        return None;
    }
    let header_len = align(16 + fields_len, 8);
    if header_len + body_len > MAX_MESSAGE {
        return None;
    }
    let mut all = fixed.to_vec();
    all.resize(header_len + body_len, 0);
    r.read_exact(&mut all[16..]).ok()?;

    let mut msg = Received {
        kind: fixed[1],
        little,
        serial: u32_at(&fixed, 8, little)?,
        reply_serial: None,
        sender: None,
        signature: String::new(),
        body: all[header_len..].to_vec(),
    };
    // Header fields: (code, variant) structs, each 8-aligned.
    let mut at = 16;
    let end = 16 + fields_len;
    while at < end {
        at = align(at, 8);
        let code = *all.get(at)?;
        let sig_len = *all.get(at + 1)? as usize;
        let sig = all.get(at + 2..at + 2 + sig_len)?;
        at += 2 + sig_len + 1;
        match sig {
            b"u" => {
                at = align(at, 4);
                let v = u32_at(&all, at, little)?;
                if code == 5 {
                    msg.reply_serial = Some(v);
                }
                at += 4;
            }
            b"s" | b"o" => {
                at = align(at, 4);
                let n = u32_at(&all, at, little)? as usize;
                if code == 7 {
                    let s = all.get(at + 4..at + 4 + n)?;
                    msg.sender = Some(String::from_utf8_lossy(s).into_owned());
                }
                at += 4 + n + 1;
            }
            b"g" => {
                let n = *all.get(at)? as usize;
                let s = all.get(at + 1..at + 1 + n)?;
                if code == 8 {
                    msg.signature = String::from_utf8_lossy(s).into_owned();
                }
                at += 1 + n + 1;
            }
            _ => return None,
        }
    }
    Some(msg)
}

/// A `u32`, boolean (0 or 1) or double inside a variant, unwrapping
/// nested variants (the portal's older `Read` returns `v` holding a `v`
/// holding the value).
fn variant_number(b: &[u8], mut at: usize, little: bool) -> Option<f64> {
    for _ in 0..4 {
        let n = *b.get(at)? as usize;
        let sig = b.get(at + 1..at + 1 + n)?;
        at += 1 + n + 1;
        match sig {
            b"v" => continue,
            b"u" | b"b" => return u32_at(b, align(at, 4), little).map(f64::from),
            b"d" => {
                let at = align(at, 8);
                let s: [u8; 8] = b.get(at..at + 8)?.try_into().ok()?;
                return Some(if little {
                    f64::from_le_bytes(s)
                } else {
                    f64::from_be_bytes(s)
                });
            }
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::process::{Child, Command, Stdio};

    #[test]
    fn parses_a_nested_variant_reply() {
        let reply = Msg {
            kind: MSG_RETURN,
            serial: 7,
            reply_serial: Some(2),
            args: vec![Arg::Nested(2, 'u', 1)],
            ..Msg::default()
        };
        let msg = read_message(&mut Cursor::new(reply.encode())).unwrap();
        assert_eq!(msg.kind, MSG_RETURN);
        assert_eq!(msg.reply_serial, Some(2));
        assert_eq!(msg.signature, "v");
        assert_eq!(variant_number(&msg.body, 0, msg.little), Some(1.0));
    }

    #[test]
    fn encodes_string_arguments() {
        let mut call = Msg::call(9, "a.b", "/a/b", "a.b.C", "Read");
        call.args = vec![Arg::Str("x.y".into()), Arg::Str("z".into())];
        let msg = read_message(&mut Cursor::new(call.encode())).unwrap();
        assert_eq!((msg.kind, msg.serial), (MSG_CALL, 9));
        assert_eq!(msg.signature, "ss");
        // "x.y": length, bytes, nul; then "z" at the next 4-byte boundary.
        assert_eq!(&msg.body[..8], &[3, 0, 0, 0, b'x', b'.', b'y', 0]);
        assert_eq!(&msg.body[8..14], &[1, 0, 0, 0, b'z', 0]);
    }

    #[test]
    fn address_parsing() {
        assert_eq!(unescape("/run/user/1000/bus").unwrap(), b"/run/user/1000/bus");
        assert_eq!(unescape("/tmp/a%2cb").unwrap(), b"/tmp/a,b");
        assert!(unescape("/tmp/%zz").is_none());
        assert!(unescape("/tmp/%+f").is_none());
        assert!(unescape("/tmp/%f").is_none());
        assert!(connect("unix:path=/nonexistent/bus").is_none());
        assert!(connect("tcp:host=localhost,port=1").is_none());
    }

    fn reply(kind: u8, reply_serial: u32, sender: &str, args: Vec<Arg>) -> Received {
        let m = Msg {
            kind,
            serial: 9,
            reply_serial: Some(reply_serial),
            args,
            ..Msg::default()
        };
        let mut r = read_message(&mut Cursor::new(m.encode())).unwrap();
        r.sender = Some(sender.into());
        r
    }

    #[test]
    fn only_the_portals_owner_is_believed() {
        let mut r = Replies::new(2);
        // Before the owner is known: held back.
        r.take(reply(MSG_RETURN, 3, ":1.7", vec![Arg::Nested(1, 'u', 1)]));
        // A spoofed reply, and a signal carrying a reply serial.
        r.take(reply(MSG_RETURN, 4, ":1.66", vec![Arg::Nested(1, 'u', 2)]));
        r.take(reply(4, 4, ":1.7", vec![Arg::Nested(1, 'u', 2)]));
        // "GetNameOwner" answered by someone other than the bus: ignored.
        r.take(reply(MSG_RETURN, 2, ":1.66", vec![Arg::Str(":1.66".into())]));
        assert!(!r.done());
        r.take(reply(MSG_RETURN, 2, BUS, vec![Arg::Str(":1.7".into())]));
        assert_eq!(r.answers, [Some(1.0), None]);
        assert!(!r.done());
        r.take(reply(MSG_ERROR, 4, ":1.7", vec![]));
        assert!(r.done());
        assert_eq!(r.answers, [Some(1.0), None]);

        // Nobody owns the name: done at once, nothing believed.
        let mut r = Replies::new(1);
        r.take(reply(MSG_ERROR, 2, BUS, vec![]));
        r.take(reply(MSG_RETURN, 3, ":1.66", vec![Arg::Nested(1, 'u', 1)]));
        assert!(r.done());
        assert_eq!(r.answers, [None]);
    }

    #[test]
    fn a_listener_that_never_accepts_fails_fast() {
        use std::os::fd::AsRawFd;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sock");
        let l = std::os::unix::net::UnixListener::bind(&path).unwrap();
        // SAFETY: shrinking the backlog of our own listening socket.
        unsafe { libc::listen(l.as_raw_fd(), 0) };
        let addr = format!("unix:path={}", path.display());
        let t = Instant::now();
        let held: Vec<_> = (0..4).map(|_| connect(&addr)).collect();
        assert!(held.iter().any(Option::is_none), "the backlog never filled");
        assert!(t.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn a_trickling_or_endless_peer_is_cut_off() {
        // One byte every 20 ms: a per-read timeout would never fire.
        let (ours, theirs) = UnixStream::pair().unwrap();
        std::thread::spawn(move || {
            let mut theirs = theirs;
            while theirs.write_all(b"l").is_ok() {
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let mut r = BufReader::new(Deadline {
            stream: ours,
            end: Instant::now() + Duration::from_millis(200),
        });
        let t = Instant::now();
        assert!(read_message(&mut r).is_none());
        assert!(t.elapsed() < Duration::from_millis(400));

        // An authentication line that never ends.
        let (ours, theirs) = UnixStream::pair().unwrap();
        std::thread::spawn(move || {
            let mut theirs = theirs;
            let junk = [b'A'; 4096];
            while theirs.write_all(&junk).is_ok() {}
        });
        let t = Instant::now();
        assert!(open(ours, Duration::from_secs(2)).is_none());
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    /// A private dbus-daemon, killed when dropped.
    struct Bus {
        child: Child,
        address: String,
        dir: tempfile::TempDir,
    }

    impl Bus {
        /// `None` (with a note) if dbus-daemon isn't installed.
        fn start() -> Option<Bus> {
            let dir = tempfile::tempdir().unwrap();
            let address = format!("unix:path={}/bus", dir.path().display());
            // Not the stock session config: its service directories would
            // let the bus start a real portal installed on this machine.
            let config = dir.path().join("bus.conf");
            std::fs::write(
                &config,
                format!(
                    "<busconfig><type>session</type><listen>{address}</listen>\
                     <auth>EXTERNAL</auth><policy context=\"default\">\
                     <allow send_destination=\"*\"/><allow receive_sender=\"*\"/>\
                     <allow own=\"*\"/>\
                     </policy></busconfig>"
                ),
            )
            .unwrap();
            let conf_arg = format!("--config-file={}", config.display());
            let Ok(mut child) = Command::new("dbus-daemon")
                .args(["--nofork", "--print-address", &conf_arg])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                eprintln!("note: no dbus-daemon; skipping");
                return None;
            };
            let mut line = String::new();
            BufReader::new(child.stdout.take().unwrap())
                .read_line(&mut line)
                .unwrap();
            Some(Bus { child, address, dir })
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = self.dir.path();
        }
    }

    /// The two strings of a `Read` call's body.
    fn read_args(m: &Received) -> (String, String) {
        let mut at = 0;
        let mut next = || {
            at = align(at, 4);
            let n = u32_at(&m.body, at, m.little).unwrap() as usize;
            let s = String::from_utf8(m.body[at + 4..at + 4 + n].to_vec()).unwrap();
            at += 4 + n + 1;
            s
        };
        (next(), next())
    }

    /// Owns the portal's name on `bus` and, on a thread, takes `calls`
    /// calls, then answers them in reverse order with `answer(namespace,
    /// key)` (an error for `None`).
    fn fake_portal(
        bus: &Bus,
        calls: usize,
        answer: fn(&str, &str) -> Option<Arg>,
    ) -> std::thread::JoinHandle<()> {
        let (mut r, mut w) = open(connect(&bus.address).unwrap(), Duration::from_secs(5)).unwrap();
        let mut req = Msg::call(2, BUS, BUS_PATH, BUS, "RequestName");
        req.args = vec![Arg::Str("org.freedesktop.portal.Desktop".into()), Arg::U32(0)];
        w.write_all(&req.encode()).unwrap();
        // Own the name before anyone asks.
        while read_message(&mut r).unwrap().reply_serial != Some(2) {}
        std::thread::spawn(move || {
            let mut got = Vec::new();
            while got.len() < calls {
                let m = read_message(&mut r).unwrap();
                if m.kind == MSG_CALL {
                    got.push(m);
                }
            }
            for (n, call) in got.iter().rev().enumerate() {
                let (namespace, key) = read_args(call);
                let mut reply = Msg {
                    serial: 3 + n as u32,
                    reply_serial: Some(call.serial),
                    destination: call.sender.clone(),
                    ..Msg::default()
                };
                match answer(&namespace, &key) {
                    Some(a) => {
                        reply.kind = MSG_RETURN;
                        reply.args = vec![a];
                    }
                    None => {
                        reply.kind = MSG_ERROR;
                        reply.error_name = Some("org.freedesktop.portal.Error.NotFound".into());
                    }
                }
                w.write_all(&reply.encode()).unwrap();
            }
        })
    }

    /// One ask at a time: each turns the process's dumpable flag on and
    /// off, which `dumpable_only_while_the_portal_is_asked` watches.
    static ASKING: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
        ASKING.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn ask(bus: &Bus) -> Looks {
        let _one = one_at_a_time();
        ask_locked(bus)
    }

    /// For a test that already holds `one_at_a_time`.
    fn ask_locked(bus: &Bus) -> Looks {
        desktop_looks(connect(&bus.address).unwrap(), Duration::from_secs(5))
    }

    #[test]
    fn reads_the_portal_through_a_real_bus() {
        // A current portal: Read's v holding v, both standard keys.
        let Some(bus) = Bus::start() else { return };
        let portal = fake_portal(&bus, 4, |_, key| match key {
            "color-scheme" => Some(Arg::Nested(2, 'u', 1)),
            "contrast" => Some(Arg::Nested(2, 'u', 1)),
            "text-scaling-factor" => Some(Arg::Double(2, 1.25)),
            _ => None,
        });
        let want = Looks {
            colour_scheme: Some(1),
            high_contrast: true,
            text_scale: Some(1.25),
        };
        assert_eq!(ask(&bus), want);
        portal.join().unwrap();

        // An older one: no `contrast`, but GNOME's boolean (ReadOne-style
        // v holding the value, as some backends answer).
        let bus = Bus::start().unwrap();
        let portal = fake_portal(&bus, 4, |_, key| match key {
            "color-scheme" => Some(Arg::Nested(1, 'u', 2)),
            "high-contrast" => Some(Arg::Nested(1, 'b', 1)),
            "text-scaling-factor" => Some(Arg::Double(1, 1.5)),
            _ => None,
        });
        let want = Looks {
            colour_scheme: Some(2),
            high_contrast: true,
            text_scale: Some(1.5),
        };
        assert_eq!(ask(&bus), want);
        portal.join().unwrap();
    }

    static DUMPABLE_WHEN_ASKED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

    #[test]
    fn dumpable_only_while_the_portal_is_asked() {
        // The portal identifies callers through /proc/<pid>/root, which a
        // non-dumpable process hides from it unless it runs as root.
        let Some(bus) = Bus::start() else { return };
        // Until the last check: another test's ask would turn the flag on.
        let _one = one_at_a_time();
        // SAFETY: prctl with plain integer arguments.
        let dumpable = || unsafe { libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0) };
        unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
        // The fake portal is a thread of this process, so it sees our flag
        // as the call arrives.
        let portal = fake_portal(&bus, 4, |_, key| {
            if key == "color-scheme" {
                // SAFETY: as above.
                let now = unsafe { libc::prctl(libc::PR_GET_DUMPABLE, 0, 0, 0, 0) };
                DUMPABLE_WHEN_ASKED.store(now, std::sync::atomic::Ordering::SeqCst);
            }
            None
        });
        ask_locked(&bus);
        portal.join().unwrap();
        assert_eq!(
            DUMPABLE_WHEN_ASKED.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "not dumpable while the portal answered"
        );
        assert_eq!(dumpable(), 0, "still dumpable after the portal answered");
    }

    #[test]
    fn portal_errors_and_absence_are_unanswered() {
        // A bus each: a name's next owner is queued behind the last one
        // until the bus notices it has gone.
        let Some(bus) = Bus::start() else { return };
        // Nobody owns the name: the bus answers with errors.
        assert_eq!(ask(&bus), Looks::default());
        let portal = fake_portal(&bus, 4, |_, _| None);
        assert_eq!(ask(&bus), Looks::default());
        portal.join().unwrap();
        // Values of the wrong type, and "no preference" for contrast.
        let bus = Bus::start().unwrap();
        let portal = fake_portal(&bus, 4, |_, key| match key {
            "contrast" => Some(Arg::Nested(2, 'u', 0)),
            // A scale that makes no sense, and a fraction where a colour
            // scheme should be.
            "text-scaling-factor" => Some(Arg::Double(2, -1.0)),
            "color-scheme" => Some(Arg::Double(2, 1.5)),
            _ => Some(Arg::Str("dark".into())),
        });
        assert_eq!(ask(&bus), Looks::default());
        portal.join().unwrap();
    }
}
