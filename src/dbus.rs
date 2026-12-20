//! Just enough D-Bus to read one desktop setting from the portal.
//!
//! The desktop's light/dark preference lives in the XDG desktop portal
//! (`org.freedesktop.portal.Settings`, key `org.freedesktop.appearance
//! color-scheme`), on the session bus. That's one method call, so rather
//! than load libdbus (and the eight libraries it brings) this speaks the
//! wire protocol directly: connect, authenticate as our uid, say Hello, send
//! the call, read until its reply.
//!
//! Every failure (no bus, no portal, an unexpected reply, a slow answer)
//! comes back as `None`; the caller falls back to light.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// The portal's `color-scheme`: 0 no preference, 1 dark, 2 light.
pub fn colour_scheme(timeout: Duration) -> Option<u32> {
    let addr = session_bus_address()?;
    read_setting(&addr, "org.freedesktop.appearance", "color-scheme", timeout)
}

/// Where the session bus is: `DBUS_SESSION_BUS_ADDRESS`, or the usual
/// `$XDG_RUNTIME_DIR/bus`.
fn session_bus_address() -> Option<String> {
    match std::env::var("DBUS_SESSION_BUS_ADDRESS") {
        Ok(a) if !a.is_empty() => Some(a),
        _ => {
            let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
            let bus = std::path::Path::new(&dir).join("bus");
            bus.exists().then(|| format!("unix:path={}", bus.display()))
        }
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
                "path" => UnixStream::connect(std::ffi::OsStr::from_bytes(&v)),
                "abstract" => {
                    use std::os::linux::net::SocketAddrExt;
                    let Ok(a) = std::os::unix::net::SocketAddr::from_abstract_name(&v) else {
                        continue;
                    };
                    UnixStream::connect_addr(&a)
                }
                _ => continue,
            };
            if let Ok(s) = stream {
                return Some(s);
            }
        }
    }
    None
}

/// Percent-decoding, as D-Bus addresses use.
fn unescape(v: &str) -> Option<Vec<u8>> {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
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
fn open(address: &str, timeout: Duration) -> Option<(BufReader<UnixStream>, UnixStream)> {
    let stream = connect(address)?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    let mut w = stream.try_clone().ok()?;
    let mut r = BufReader::new(stream);
    // SASL: a nul byte, then EXTERNAL with our uid (hex of its decimal).
    // SAFETY: getuid can't fail.
    let uid = unsafe { libc::getuid() }.to_string();
    let hex: String = uid.bytes().map(|b| format!("{b:02x}")).collect();
    w.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())
        .ok()?;
    let mut line = String::new();
    r.read_line(&mut line).ok()?;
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

fn read_setting(address: &str, namespace: &str, key: &str, timeout: Duration) -> Option<u32> {
    let (mut r, mut w) = open(address, timeout)?;
    let mut call = Msg::call(
        2,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
        "Read",
    );
    call.args = vec![Arg::Str(namespace.into()), Arg::Str(key.into())];
    w.write_all(&call.encode()).ok()?;
    // Skip the Hello reply and any signals; stop at our call's answer.
    loop {
        let msg = read_message(&mut r)?;
        if msg.reply_serial == Some(2) {
            return match msg.kind {
                MSG_RETURN if msg.signature == "v" => variant_u32(&msg.body, 0, msg.little),
                _ => None, // an error: no portal, or no such setting
            };
        }
    }
}

const MSG_CALL: u8 = 1;
const MSG_RETURN: u8 = 2;
#[cfg(test)]
const MSG_ERROR: u8 = 3;

/// An argument to encode. `NestedU32(n, v)`: `v` in `n` levels of variant.
#[derive(Debug, Clone)]
enum Arg {
    Str(String),
    #[cfg(test)]
    U32(u32),
    #[cfg_attr(not(test), allow(dead_code))]
    NestedU32(usize, u32),
}

/// An outgoing message. Little-endian.
#[derive(Default)]
struct Msg {
    kind: u8,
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
                Arg::NestedU32(n, v) => {
                    sig.push('v');
                    for _ in 1..*n {
                        body.signature("v");
                    }
                    body.signature("u");
                    body.u32(*v);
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
        h.buf.extend([b'l', self.kind, 0, 1]);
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

/// A `u32` inside a variant, unwrapping nested variants (the portal's older
/// `Read` returns `v` holding a `v` holding the value).
fn variant_u32(b: &[u8], mut at: usize, little: bool) -> Option<u32> {
    for _ in 0..4 {
        let n = *b.get(at)? as usize;
        let sig = b.get(at + 1..at + 1 + n)?;
        at += 1 + n + 1;
        match sig {
            b"v" => continue,
            b"u" => return u32_at(b, align(at, 4), little),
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
            args: vec![Arg::NestedU32(2, 1)],
            ..Msg::default()
        };
        let msg = read_message(&mut Cursor::new(reply.encode())).unwrap();
        assert_eq!(msg.kind, MSG_RETURN);
        assert_eq!(msg.reply_serial, Some(2));
        assert_eq!(msg.signature, "v");
        assert_eq!(variant_u32(&msg.body, 0, msg.little), Some(1));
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
        let t = Duration::from_millis(100);
        assert_eq!(read_setting("unix:path=/nonexistent/bus", "a", "b", t), None);
        assert_eq!(read_setting("tcp:host=localhost,port=1", "a", "b", t), None);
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

    /// Owns the portal's name on `bus` and answers the first call with
    /// `answer` (an error for `None`), on a thread.
    fn fake_portal(bus: &Bus, answer: Option<Arg>) -> std::thread::JoinHandle<()> {
        let (mut r, mut w) = open(&bus.address, Duration::from_secs(5)).unwrap();
        let mut req = Msg::call(2, BUS, BUS_PATH, BUS, "RequestName");
        req.args = vec![Arg::Str("org.freedesktop.portal.Desktop".into()), Arg::U32(0)];
        w.write_all(&req.encode()).unwrap();
        // Own the name before anyone asks.
        while read_message(&mut r).unwrap().reply_serial != Some(2) {}
        std::thread::spawn(move || {
            let call = loop {
                let m = read_message(&mut r).unwrap();
                if m.kind == MSG_CALL {
                    break m;
                }
            };
            let mut reply = Msg {
                serial: 3,
                reply_serial: Some(call.serial),
                destination: call.sender.clone(),
                ..Msg::default()
            };
            match answer {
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
        })
    }

    fn ask(bus: &Bus) -> Option<u32> {
        read_setting(
            &bus.address,
            "org.freedesktop.appearance",
            "color-scheme",
            Duration::from_secs(5),
        )
    }

    #[test]
    fn reads_the_portal_through_a_real_bus() {
        // Read (v holding v), and ReadOne-style (v holding the value).
        for (answer, want) in [(Arg::NestedU32(2, 1), Some(1)), (Arg::NestedU32(1, 2), Some(2))] {
            let Some(bus) = Bus::start() else { return };
            let portal = fake_portal(&bus, Some(answer));
            assert_eq!(ask(&bus), want);
            portal.join().unwrap();
        }
    }

    #[test]
    fn portal_errors_and_absence_are_none() {
        // A bus each: a name's next owner is queued behind the last one
        // until the bus notices it has gone.
        let Some(bus) = Bus::start() else { return };
        // Nobody owns the name: the bus answers with an error.
        assert_eq!(ask(&bus), None);
        let portal = fake_portal(&bus, None);
        assert_eq!(ask(&bus), None);
        portal.join().unwrap();
        // A value of the wrong type.
        let bus = Bus::start().unwrap();
        let portal = fake_portal(&bus, Some(Arg::Str("dark".into())));
        assert_eq!(ask(&bus), None);
        portal.join().unwrap();
    }
}
