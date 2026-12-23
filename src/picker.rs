//! The picker window. The only module that touches FLTK; nothing else loads
//! the GUI, so rule-matched links, `--list` and `--explain` never open a
//! display connection.
//!
//! The whole window is one custom-drawn widget: text lines, then one
//! coloured bar per target, then a hint. Keyboard and mouse are handled at
//! the window level.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{OsString, c_char, c_int, c_long, c_ulong, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use fltk::enums::{Color, Event, Font, Key, Shortcut};
use fltk::image::SharedImage;
use fltk::prelude::*;
use fltk::window::Window;
use fltk::{app, draw};

use crate::browsers::{DEFAULT_BG, ICON_SIZE, SELECTED_BORDER};
use crate::colour::{self, Rgb};
use crate::config::{Appearance, Config};
use crate::dbus::Looks;
use crate::discover::{Targets, expand_user};
use crate::launch::{ClipboardTool, TokenEnv, clipboard_tools, copy_external};
use crate::matching::{Decision, Received};
use crate::order::{picker_order, style_for};
use crate::quote::printable;
use crate::trace;

// ---- Look -----------------------------------------------------------------

/// The picker's own colours. Rows styled in rules.toml keep their `bg`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Palette {
    window: Rgb,
    text: Rgb,
    /// The unwrapped link.
    url_grey: Rgb,
    /// The reason and the hint.
    text_grey: Rgb,
    error: Rgb,
    /// Rows without a `bg` style.
    row: Rgb,
    selected: Rgb,
    /// A line round every row (high contrast).
    outline: Option<Rgb>,
    /// A row's styled `fg` needs this contrast ratio with its `bg`, or the
    /// row gets black or white text instead.
    min_contrast: f64,
}

const LIGHT: Palette = Palette {
    window: (0xd9, 0xd9, 0xd9), // Tk's default background
    text: (0, 0, 0),
    url_grey: (0x66, 0x66, 0x66),  // gray40
    text_grey: (0x73, 0x73, 0x73), // gray45
    error: (0xb0, 0x00, 0x20),
    row: DEFAULT_BG,
    selected: SELECTED_BORDER,
    outline: None,
    min_contrast: 4.5, // WCAG AA
};

/// Every text colour keeps at least 4.5:1 contrast on `window`.
const DARK: Palette = Palette {
    window: (0x24, 0x24, 0x24),
    text: (0xf2, 0xf2, 0xf2),
    url_grey: (0xa8, 0xa8, 0xa8),
    text_grey: (0x9c, 0x9c, 0x9c),
    error: (0xff, 0x7b, 0x72),
    row: (0x3a, 0x3a, 0x3a),
    selected: (0xe8, 0xe8, 0xe8),
    outline: None,
    min_contrast: 4.5,
};

/// High contrast: every text colour at least 7:1 (WCAG AAA), and rows
/// outlined so their edges don't depend on colour.
const HIGH_LIGHT: Palette = Palette {
    window: (0xff, 0xff, 0xff),
    text: (0, 0, 0),
    url_grey: (0x33, 0x33, 0x33),
    text_grey: (0x33, 0x33, 0x33),
    error: (0xa0, 0x00, 0x00),
    row: (0xff, 0xff, 0xff),
    selected: (0, 0, 0),
    outline: Some((0, 0, 0)),
    min_contrast: 7.0,
};

const HIGH_DARK: Palette = Palette {
    window: (0, 0, 0),
    text: (0xff, 0xff, 0xff),
    url_grey: (0xd6, 0xd6, 0xd6),
    text_grey: (0xd6, 0xd6, 0xd6),
    error: (0xff, 0x80, 0x80),
    row: (0, 0, 0),
    selected: (0xff, 0xff, 0xff),
    outline: Some((0xff, 0xff, 0xff)),
    min_contrast: 7.0,
};

/// A row's text colour: its styled `fg` if that reads on its `bg`, else
/// black or white, whichever reads better. So one `fg` serves light, dark
/// and high contrast, stepping aside where it wouldn't read.
fn row_fg(styled: Option<Rgb>, bg: Rgb, pal: &Palette) -> Rgb {
    match styled {
        Some(fg) if colour::ratio(fg, bg) >= pal.min_contrast => fg,
        _ => colour::contrast(bg),
    }
}

/// How long the picker waits for the desktop's answer before going with
/// the defaults: a portal that's running answers in a millisecond or two.
const DESKTOP_WAIT: Duration = Duration::from_millis(20);

/// Asks the desktop how apps should look, on a thread, so the answer
/// arrives while the display connection is being set up. High contrast
/// follows the desktop whatever `appearance` says, so this always asks.
///
/// The socket is connected here, on the calling thread (a few
/// microseconds), so the thread only talks over a descriptor it was given:
/// nothing it does needs more than the program keeps after start-up.
fn ask_desktop(knobs: &Knobs) -> mpsc::Receiver<Looks> {
    let (tx, rx) = mpsc::channel();
    if knobs.no_portal {
        // tx is dropped: the answer is "none", at once.
        return rx;
    }
    if let Some(bus) = crate::dbus::connect_session() {
        // If no thread can be had, tx is dropped and the answer is "none".
        let _ = std::thread::Builder::new().spawn(move || {
            let _ = tx.send(crate::dbus::desktop_looks(bus, Duration::from_millis(250)));
        });
    }
    rx
}

/// The desktop's answer, waiting at most until `DESKTOP_WAIT` after `asked`.
fn desktop_answer(answer: &mpsc::Receiver<Looks>, asked: Instant) -> Option<Looks> {
    answer
        .recv_timeout(DESKTOP_WAIT.saturating_sub(asked.elapsed()))
        .ok()
}

/// Settings from the environment that override the desktop and rules.toml,
/// for testing and for desktops that answer wrongly or slowly.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Knobs {
    /// `BROWSER_PICKER_PORTAL=off`: don't ask the desktop portal at all.
    no_portal: bool,
    /// `BROWSER_PICKER_APPEARANCE=light|dark|auto`.
    appearance: Option<Appearance>,
    /// `BROWSER_PICKER_HIGH_CONTRAST=1|0`.
    high_contrast: Option<bool>,
    /// `BROWSER_PICKER_TEXT_SCALE=1.25`, in place of the desktop's.
    text_scale: Option<f64>,
}

impl Knobs {
    fn from_env() -> Knobs {
        Knobs::read(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
    }

    /// Unknown values are reported and ignored.
    fn read(get: impl Fn(&str) -> Option<String>) -> Knobs {
        let bad = |k: &str, v: &str, want: &str| {
            eprintln!(
                "browser-picker: ignoring {k}={}: expected {want}",
                crate::quote::repr(v)
            );
        };
        let mut knobs = Knobs::default();
        if let Some(v) = get("BROWSER_PICKER_PORTAL") {
            match v.as_str() {
                "off" | "0" => knobs.no_portal = true,
                "on" | "1" => {}
                _ => bad("BROWSER_PICKER_PORTAL", &v, "on or off"),
            }
        }
        if let Some(v) = get("BROWSER_PICKER_APPEARANCE") {
            knobs.appearance = match v.as_str() {
                "auto" => Some(Appearance::Auto),
                "light" => Some(Appearance::Light),
                "dark" => Some(Appearance::Dark),
                _ => {
                    bad("BROWSER_PICKER_APPEARANCE", &v, "auto, light or dark");
                    None
                }
            };
        }
        if let Some(v) = get("BROWSER_PICKER_HIGH_CONTRAST") {
            knobs.high_contrast = match v.as_str() {
                "1" | "on" => Some(true),
                "0" | "off" => Some(false),
                _ => {
                    bad("BROWSER_PICKER_HIGH_CONTRAST", &v, "1 or 0");
                    None
                }
            };
        }
        if let Some(v) = get("BROWSER_PICKER_TEXT_SCALE") {
            knobs.text_scale = v.parse::<f64>().ok().filter(|f| f.is_finite() && *f > 0.0);
            if knobs.text_scale.is_none() {
                bad("BROWSER_PICKER_TEXT_SCALE", &v, "a number such as 1.25");
            }
        }
        knobs
    }

    /// The desktop's answer with the knobs laid over it.
    fn over(&self, looks: Option<Looks>) -> Option<Looks> {
        if self.high_contrast.is_none() && self.text_scale.is_none() {
            return looks;
        }
        let mut l = looks.unwrap_or_default();
        if let Some(h) = self.high_contrast {
            l.high_contrast = h;
        }
        if self.text_scale.is_some() {
            l.text_scale = self.text_scale;
        }
        Some(l)
    }
}

fn choose_palette(appearance: Appearance, looks: Option<Looks>) -> Palette {
    choose_palette_from(appearance, "rules.toml", looks)
}

fn choose_palette_from(appearance: Appearance, source: &str, looks: Option<Looks>) -> Palette {
    let desktop = looks.unwrap_or_default();
    let (dark, why) = match (appearance, desktop.colour_scheme) {
        (Appearance::Light, _) => (false, source),
        (Appearance::Dark, _) => (true, source),
        (Appearance::Auto, None) => (false, "desktop didn't say"),
        (Appearance::Auto, Some(c)) => (c == 1, "desktop"),
    };
    let pal = match (dark, desktop.high_contrast) {
        (false, false) => LIGHT,
        (true, false) => DARK,
        (false, true) => HIGH_LIGHT,
        (true, true) => HIGH_DARK,
    };
    trace::mark(&format!(
        "appearance: {} ({why}){}",
        if dark { "dark" } else { "light" },
        if desktop.high_contrast {
            ", high contrast"
        } else {
            ""
        }
    ));
    pal
}

/// The scale for the desktop's text-scaling factor, with the rounding
/// FLTK gives `Xft.dpi / 96` on X11, so that the picker is the same size
/// either way: under 1.1 is 1 (`None`), 1.8 to 2.2 is 2, at most 10.
fn text_scale(factor: Option<f64>) -> Option<f32> {
    let f = factor? as f32;
    if f < 1.1 {
        None
    } else if f > 1.8 && f < 2.2 {
        Some(2.0)
    } else {
        Some(f.min(10.0))
    }
}

/// Under native Wayland, FLTK uses only the display's whole-number scale
/// and ignores the desktop's text size (on X11 it reads it from
/// `Xft.dpi`), so scale the picker by it here. FLTK_SCALING_FACTOR still
/// multiplies on top.
fn apply_text_scale(backend: Backend, looks: Option<Looks>) {
    let desktop = looks.and_then(|l| l.text_scale);
    if backend != Backend::Wayland {
        trace::mark(&format!(
            "text scale: desktop {desktop:?}, left to Xft.dpi on X11"
        ));
        return;
    }
    let Some(f) = text_scale(desktop) else {
        trace::mark(&format!("text scale: desktop {desktop:?}, none to apply"));
        return;
    };
    let screens = app::screen_count();
    for n in 0..screens {
        app::set_screen_scale(n, app::screen_scale(n) * f);
    }
    trace::mark(&format!(
        "text scale {f} on {screens} screen(s), now {:?}",
        (0..screens).map(app::screen_scale).collect::<Vec<_>>()
    ));
}

const FONT: Font = Font::Helvetica;
const BOLD: Font = Font::HelveticaBold;
const MONO: Font = Font::Courier;
const FONT_SIZE: i32 = 14;
const MONO_SIZE: i32 = 13;

const PAD_X: i32 = 12; // window edge to content
const PAD_Y: i32 = 10;
const WRAP: i32 = 480; // text wraps at this width
const BORDER: i32 = 3; // selection frame round each row
const ROW_PAD_X: i32 = 6;
const ROW_PAD_Y: i32 = 4;
const ROW_GAP: i32 = 2; // above and below each row

// Text the picker draws itself keeps to Latin-1 and a few common
// punctuation marks (see `fits_common_fonts`): the Xft build draws each
// string in one font, with no fallback, so a glyph the desktop's font
// lacks shows as a box. Ubuntu and Noto Sans have no arrows, for one.
const HINT: &str = "1–9 / letter: open  ·  Up/Down, Enter  ·  Ctrl+C: copy link  ·  Esc: cancel";
const HINT_SCROLL: &str = "\nPage Up/Down, Home/End: move through the list";
const HINT_HIDDEN: &str = "\nCtrl+L: show or hide the whole link";
const MATCHED_AS: &str = "-> ";
const WARNING: &str = "Warning: ";
const NO_LINK: &str = "(no link: just open the browser)";
const NO_BROWSERS: &str = "No browsers found. Check BROWSERS in src/browsers.rs.";
/// Kept free below the screen's work area for the window's title bar.
const TITLE_ROOM: i32 = 48;
const COPIED_NOTE: &str = "Copied, but the clipboard only keeps it while this window is open (install wl-copy, xclip or xsel to fix).";

fn col(c: Rgb) -> Color {
    Color::from_rgb(c.0, c.1, c.2)
}

// ---- Display set-up and X11 extras ------------------------------------------

#[link(name = "X11")]
unsafe extern "C" {
    fn XOpenDisplay(name: *const c_char) -> *mut c_void;
    fn XDefaultRootWindow(d: *mut c_void) -> c_ulong;
    fn XInternAtom(d: *mut c_void, name: *const c_char, only_if_exists: c_int) -> c_ulong;
    fn XSendEvent(
        d: *mut c_void,
        w: c_ulong,
        propagate: c_int,
        mask: c_long,
        ev: *mut XClientMessageEvent,
    ) -> c_int;
    fn XRaiseWindow(d: *mut c_void, w: c_ulong) -> c_int;
    fn XSetInputFocus(d: *mut c_void, w: c_ulong, revert_to: c_int, time: c_ulong) -> c_int;
    fn XFlush(d: *mut c_void) -> c_int;
    fn XGetWindowAttributes(d: *mut c_void, w: c_ulong, attrs: *mut XWindowAttributes) -> c_int;
}

unsafe extern "C" {
    /// FLTK's display connection. FLTK uses it instead of opening its own
    /// if it's already set, so opening it here turns a missing display into
    /// an error we can handle rather than FLTK's fatal exit.
    static mut fl_display: *mut c_void;
}

/// An `XClientMessageEvent`, padded to the size of an `XEvent`.
#[repr(C)]
struct XClientMessageEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    message_type: c_ulong,
    format: c_int,
    data: [c_long; 5],
    _pad: [c_long; 12],
}

/// `XWindowAttributes`; only `map_state` is read.
#[repr(C)]
struct XWindowAttributes {
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    border_width: c_int,
    depth: c_int,
    visual: *mut c_void,
    root: c_ulong,
    class: c_int,
    bit_gravity: c_int,
    win_gravity: c_int,
    backing_store: c_int,
    backing_planes: c_ulong,
    backing_pixel: c_ulong,
    save_under: c_int,
    colormap: c_ulong,
    map_installed: c_int,
    map_state: c_int,
    all_event_masks: c_long,
    your_event_mask: c_long,
    do_not_propagate_mask: c_long,
    override_redirect: c_int,
    screen: *mut c_void,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Backend {
    X11,
    #[cfg_attr(not(feature = "wayland"), allow(dead_code))]
    Wayland,
}

fn env_set(var: &str) -> bool {
    std::env::var_os(var).is_some_and(|v| !v.is_empty())
}

/// Which backend to try first. Without the `wayland` feature, X11. With it,
/// native Wayland whenever there's a Wayland session, unless
/// `FLTK_BACKEND=x11` asks for X11 (XWayland).
fn choose_backend() -> Backend {
    if cfg!(feature = "wayland") {
        let asked = std::env::var("FLTK_BACKEND").unwrap_or_default();
        if asked == "wayland" || (asked != "x11" && env_set("WAYLAND_DISPLAY")) {
            return Backend::Wayland;
        }
    }
    Backend::X11
}

thread_local! {
    static DISPLAY_READY: RefCell<Option<Result<Backend, String>>> = const { RefCell::new(None) };
}

/// Connects to the display once per process, and says which backend FLTK
/// ended up with.
fn init_display() -> Result<Backend, String> {
    DISPLAY_READY.with(|r| {
        r.borrow_mut()
            .get_or_insert_with(|| {
                match choose_backend() {
                    Backend::X11 => {
                        #[cfg(feature = "wayland")]
                        app::disable_wayland();
                        // SAFETY: plain Xlib call; the result is handed to FLTK
                        // before FLTK opens a display of its own.
                        unsafe {
                            let d = XOpenDisplay(std::ptr::null());
                            if d.is_null() {
                                let name = std::env::var("DISPLAY").unwrap_or_default();
                                return Err(format!("can't open display {}", crate::quote::repr(&name)));
                            }
                            fl_display = d;
                        }
                    }
                    Backend::Wayland => {
                        // FLTK tries Wayland and falls back to X11 by itself
                        // if it can't connect, so only rule out "neither".
                        if !env_set("WAYLAND_DISPLAY") && !env_set("DISPLAY") {
                            return Err("no Wayland or X display".into());
                        }
                    }
                }
                let _ = app::App::default();
                // SAFETY: the default visual is fine for an FLTK window.
                unsafe { app::open_display() };
                trace::mark("display open");
                // fl_display is only set once FLTK has opened an X display.
                Ok(if x_display().is_null() {
                    Backend::Wayland
                } else {
                    Backend::X11
                })
            })
            .clone()
    })
}

/// Raw display pointer, X11 only.
fn x_display() -> *mut c_void {
    // SAFETY: read of a pointer FLTK owns; set once in init_display.
    unsafe { fl_display }
}

/// `_NET_WM_STATE_ABOVE`, as Tk's `-topmost` does.
fn x11_set_on_top(xid: c_ulong) {
    let d = x_display();
    if d.is_null() {
        return;
    }
    // SAFETY: Xlib calls on a live display and our own mapped window.
    unsafe {
        let state = XInternAtom(d, c"_NET_WM_STATE".as_ptr(), 1);
        let above = XInternAtom(d, c"_NET_WM_STATE_ABOVE".as_ptr(), 1);
        if state == 0 || above == 0 {
            return; // no EWMH window manager
        }
        let mut ev = XClientMessageEvent {
            type_: 33, // ClientMessage
            serial: 0,
            send_event: 1,
            display: d,
            window: xid,
            message_type: state,
            format: 32,
            data: [1, above as c_long, 0, 1, 0], // _NET_WM_STATE_ADD, source: application
            _pad: [0; 12],
        };
        let mask = (1 << 19) | (1 << 20); // SubstructureNotify | SubstructureRedirect
        XSendEvent(d, XDefaultRootWindow(d), 0, mask, &mut ev);
        XFlush(d);
    }
}

/// Whether the window and all its ancestors are mapped.
fn x11_viewable(d: *mut c_void, xid: c_ulong) -> bool {
    // SAFETY: Xlib call on a live display; the struct is Xlib's layout.
    unsafe {
        let mut attrs: XWindowAttributes = std::mem::zeroed();
        XGetWindowAttributes(d, xid, &mut attrs) != 0 && attrs.map_state == 2 /* IsViewable */
    }
}

/// How often, and for how long, to wait for the window to become viewable.
const FOCUS_POLL: f64 = 0.01;
const FOCUS_TRIES: u32 = 100;

/// Tk's `raise` + `focus -force`, once the window is viewable.
///
/// `XSetInputFocus` on a window that isn't viewable yet fails with
/// `BadMatch`, which FLTK's error handler prints. A window manager or
/// compositor (XWayland especially) may take a while to map the frame after
/// `show()`, so poll until it's viewable rather than guessing a delay.
fn x11_raise_and_focus(xid: c_ulong, tries_left: u32) {
    let d = x_display();
    if d.is_null() {
        return;
    }
    if !x11_viewable(d, xid) {
        if tries_left > 0 {
            app::add_timeout3(FOCUS_POLL, move |_| x11_raise_and_focus(xid, tries_left - 1));
        }
        return;
    }
    // SAFETY: Xlib calls on a live display and our own viewable window.
    unsafe {
        XRaiseWindow(d, xid);
        XSetInputFocus(d, xid, 2 /* RevertToParent */, 0 /* CurrentTime */);
        XFlush(d);
    }
}

// ---- Icons --------------------------------------------------------------------

const ICON_BASES: &[&str] = &[
    "~/.local/share/icons",
    "~/.icons",
    "/usr/local/share/icons",
    "/usr/share/icons",
    "~/.local/share/flatpak/exports/share/icons",
    "/var/lib/flatpak/exports/share/icons",
];

/// An icon-theme name looked up in hicolor (PNG sizes nearest first, then
/// scalable SVG), then in a snap of the same name, then /usr/share/pixmaps;
/// or a path to an image file.
pub fn find_icon(spec: &str) -> Option<PathBuf> {
    lookup_icon(spec, ICON_BASES, Path::new("/snap"))
}

fn lookup_icon(spec: &str, bases: &[&str], snaps: &Path) -> Option<PathBuf> {
    if spec.contains('/') || spec.starts_with('~') {
        let p = expand_user(spec);
        return p.is_file().then_some(p);
    }
    let mut sizes = vec![ICON_SIZE];
    for s in [32, 48, 64, 128, 256, 22, 16] {
        if !sizes.contains(&s) {
            sizes.push(s);
        }
    }
    let in_hicolor = |root: PathBuf| {
        for sz in &sizes {
            let p = root
                .join(format!("{sz}x{sz}"))
                .join("apps")
                .join(format!("{spec}.png"));
            if p.is_file() {
                return Some(p);
            }
        }
        let p = root.join("scalable").join("apps").join(format!("{spec}.svg"));
        p.is_file().then_some(p)
    };
    // A snap's icons stay inside the snap; its desktop entry names them by
    // path. Only looked at when nothing else matched.
    let snap = snaps.join(spec).join("current/usr/share/icons/hicolor");
    if let Some(p) = bases
        .iter()
        .map(|base| expand_user(base).join("hicolor"))
        .chain([snap])
        .find_map(in_hicolor)
    {
        return Some(p);
    }
    let p = Path::new("/usr/share/pixmaps").join(format!("{spec}.png"));
    p.is_file().then_some(p)
}

fn load_icon(spec: &str) -> Option<SharedImage> {
    let path = find_icon(spec)?;
    let mut img = SharedImage::load(&path).ok()?;
    if img.w() <= 0 || img.h() <= 0 {
        return None;
    }
    img.scale(ICON_SIZE, ICON_SIZE, true, true);
    Some(img)
}

// ---- Text ---------------------------------------------------------------------

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(n - 1).collect();
        out.push('…');
        out
    }
}

/// A link as the picker shows it until asked: without a password, query or
/// fragment, any of which can carry a token, so none ends up on a shared
/// screen or in a screenshot. `None` if there's nothing to hide. Works on the
/// parsed form, in which `?` and `#` mark the query and fragment, and the
/// last `@` before the path ends the user information: links arrive written
/// in other ways (`https:\\me:pw@host/`), and what's opened stays as it was.
fn hide_secrets(url: &str) -> Option<String> {
    let url = url::Url::parse(url).map_or_else(|_| url.to_string(), String::from);
    let mut out = url.clone();
    if let Some(cut) = out.find(['?', '#']) {
        out.truncate(cut + 1);
        out.push('…');
    }
    if let Some(start) = out.find("://").map(|i| i + 3) {
        let end = out[start..]
            .find(['/', '?', '#'])
            .map_or(out.len(), |i| start + i);
        if let Some(at) = out[start..end].rfind('@').map(|i| start + i)
            && let Some(colon) = out[start..at].find(':').map(|i| start + i)
        {
            out.replace_range(colon + 1..at, "…");
        }
    }
    (out != url).then_some(out)
}

/// Wraps like a Tk label with `-wraplength`: at spaces where possible,
/// otherwise mid-word. The font must already be set.
fn wrap(text: &str, max: i32) -> Vec<String> {
    let max = f64::from(max);
    let mut lines = Vec::new();
    let mut buf = [0u8; 4];
    for para in text.split('\n') {
        let mut line = String::new();
        let mut w = 0.0;
        let mut after_space: Option<usize> = None;
        for c in para.chars() {
            let cw = draw::width(c.encode_utf8(&mut buf));
            if w + cw > max && !line.is_empty() && c != ' ' {
                // Break at the last space, unless the word after it is
                // already long (a URL): then splitting the word wastes less.
                let word_w = after_space.map(|i| draw::width(&line[i..]));
                match after_space {
                    Some(i) if i < line.len() && word_w.is_some_and(|ww| ww < max / 2.0) => {
                        let rest = line.split_off(i);
                        lines.push(line.trim_end().to_string());
                        line = rest;
                        w = draw::width(&line);
                    }
                    _ => {
                        lines.push(std::mem::take(&mut line).trim_end().to_string());
                        w = 0.0;
                    }
                }
                after_space = None;
            }
            line.push(c);
            w += cw;
            if c == ' ' {
                after_space = Some(line.len());
            }
        }
        lines.push(line);
    }
    lines
}

#[derive(Clone)]
struct TextBlock {
    lines: Vec<String>,
    font: Font,
    size: i32,
    colour: Rgb,
    y: i32,
    line_h: i32,
}

impl TextBlock {
    fn new(text: &str, font: Font, size: i32, colour: Rgb, y: i32) -> Self {
        draw::set_font(font, size);
        TextBlock {
            lines: wrap(text, WRAP),
            font,
            size,
            colour,
            y,
            line_h: draw::height(),
        }
    }
    fn height(&self) -> i32 {
        self.line_h * self.lines.len() as i32
    }
    fn width(&self) -> i32 {
        draw::set_font(self.font, self.size);
        self.lines
            .iter()
            .map(|l| draw::width(l).ceil() as i32)
            .max()
            .unwrap_or(0)
    }
    fn draw(&self, x: i32) {
        draw::set_font(self.font, self.size);
        draw::set_draw_color(col(self.colour));
        let descent = draw::descent();
        for (i, l) in self.lines.iter().enumerate() {
            draw::draw_text(l, x, self.y + self.line_h * (i as i32 + 1) - descent);
        }
    }
}

// ---- Rows ---------------------------------------------------------------------

struct Row {
    id: String,
    number: String,
    label: String,
    key: Option<String>,
    icons: Vec<SharedImage>,
    bg: Rgb,
    fg: Rgb,
}

const ROW_H: i32 = 2 * BORDER + 2 * ROW_PAD_Y + ICON_SIZE + 2;
const ROW_PITCH: i32 = ROW_GAP + ROW_H + ROW_GAP;

fn number_width() -> i32 {
    draw::set_font(BOLD, FONT_SIZE);
    (2.0 * draw::width("0")).ceil() as i32 + 4
}

impl Row {
    fn natural_width(&self) -> i32 {
        draw::set_font(FONT, FONT_SIZE);
        let label = draw::width(&self.label).ceil() as i32;
        let icons = self.icons.len() as i32 * (ICON_SIZE + 4);
        2 * BORDER + 2 * ROW_PAD_X + 2 * number_width() + icons + label + 12
    }

    fn draw(&self, x: i32, y: i32, w: i32, selected: bool, pal: &Palette) {
        let frame = if selected { pal.selected } else { pal.window };
        draw::draw_rect_fill(x, y, w, ROW_H, col(frame));
        if let (Some(line), false) = (pal.outline, selected) {
            // Hugging the row, inside the selection frame's space.
            let (o, h) = (BORDER - 1, ROW_H - 2 * BORDER + 2);
            draw::set_draw_color(col(line));
            draw::draw_rect(x + o, y + o, w - 2 * o, h);
        }
        draw::draw_rect_fill(
            x + BORDER,
            y + BORDER,
            w - 2 * BORDER,
            ROW_H - 2 * BORDER,
            col(self.bg),
        );

        let nw = number_width();
        let mid = |h: i32| y + (ROW_H - h) / 2;
        let text_y = |font: Font| {
            draw::set_font(font, FONT_SIZE);
            mid(draw::height()) + draw::height() - draw::descent()
        };
        let centred = |s: &str, x0: i32| {
            let ty = text_y(BOLD);
            draw::set_draw_color(col(self.fg));
            let tw = draw::width(s).ceil() as i32;
            draw::draw_text(s, x0 + (nw - tw) / 2, ty);
        };

        let mut cx = x + BORDER + ROW_PAD_X;
        centred(&self.number, cx);
        cx += nw;
        for img in &self.icons {
            let mut img = img.clone();
            cx += 2;
            let (iw, ih) = (img.w(), img.h());
            img.draw(cx + (ICON_SIZE - iw) / 2, mid(ih), iw, ih);
            cx += ICON_SIZE + 2;
        }
        let right = x + w - BORDER - ROW_PAD_X;
        let label_end = if self.key.is_some() { right - nw } else { right };
        cx += 6;
        let ty = text_y(FONT);
        draw::push_clip(cx, y + BORDER, (label_end - cx).max(0), ROW_H - 2 * BORDER);
        draw::set_draw_color(col(self.fg));
        draw::draw_text(&self.label, cx, ty);
        draw::pop_clip();
        if let Some(k) = &self.key {
            centred(k, right - nw);
        }
    }
}

// ---- Window -------------------------------------------------------------------

struct State {
    rows: Vec<Row>,
    sel: usize,
    result: Option<Picked>,
    keymap: HashMap<String, usize>,
    above: Vec<TextBlock>,
    empty_note: Option<TextBlock>,
    hint: TextBlock,
    width: i32,
    /// The list of rows: where it starts, how much of it shows, and how
    /// far it's scrolled. It scrolls when the window would be taller than
    /// `max_h`.
    list_top: i32,
    view_h: i32,
    scroll: i32,
    max_h: i32,
    last_pointer: Option<(i32, i32)>,
    /// Lines of `above` showing a link: its index, hidden and whole text.
    links: Vec<(usize, String, String)>,
    revealed: bool,
}

impl State {
    /// Ctrl+L: swaps the link lines between hidden and whole, moving
    /// everything below them. Returns the window size it needs.
    fn toggle_links(&mut self) -> (i32, i32) {
        self.revealed = !self.revealed;
        for (i, hidden, whole) in self.links.clone() {
            let text = if self.revealed { whole } else { hidden };
            let b = &self.above[i];
            let new = TextBlock::new(&text, b.font, b.size, b.colour, b.y);
            let dy = new.height() - b.height();
            self.above[i] = new;
            for b in &mut self.above[i + 1..] {
                b.y += dy;
            }
            self.list_top += dy;
        }
        let need = self.above.iter().map(TextBlock::width).max().unwrap_or(0) + 2 * PAD_X;
        self.width = self.width.max(need);
        (self.width, self.layout())
    }

    /// Places the list and what's below it, showing only as many rows as
    /// fit in `max_h`. Returns the window height.
    fn layout(&mut self) -> i32 {
        let full = self.rows.len() as i32 * ROW_PITCH;
        let note_h = self.empty_note.as_ref().map_or(0, |b| 12 + b.height());
        let room = self.max_h - self.list_top - note_h - 8 - self.hint.height() - PAD_Y;
        self.view_h = if full <= room {
            full
        } else {
            ((room / ROW_PITCH).max(1) * ROW_PITCH).min(full)
        };
        self.keep_selection_visible();
        let mut y = self.list_top + self.view_h;
        if let Some(b) = &mut self.empty_note {
            b.y = y + 6;
            y += note_h;
        }
        y += 8;
        self.hint.y = y;
        y + self.hint.height() + PAD_Y
    }

    fn scrolls(&self) -> bool {
        self.view_h < self.rows.len() as i32 * ROW_PITCH
    }

    fn scroll_to(&mut self, scroll: i32) {
        let max = (self.rows.len() as i32 * ROW_PITCH - self.view_h).max(0);
        self.scroll = scroll.clamp(0, max);
    }

    fn keep_selection_visible(&mut self) {
        let top = self.sel as i32 * ROW_PITCH;
        if top < self.scroll {
            self.scroll_to(top);
        } else if top + ROW_PITCH > self.scroll + self.view_h {
            self.scroll_to(top + ROW_PITCH - self.view_h);
        } else {
            self.scroll_to(self.scroll);
        }
    }

    /// Rows that fit in the list, less one so a page move keeps one row
    /// in view.
    fn page(&self) -> usize {
        (self.view_h / ROW_PITCH - 1).max(1) as usize
    }

    fn row_y(&self, i: usize) -> i32 {
        self.list_top - self.scroll + i as i32 * ROW_PITCH + ROW_GAP
    }

    fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        if x < PAD_X || x >= self.width - PAD_X || y < self.list_top || y >= self.list_top + self.view_h {
            return None;
        }
        let off = y - self.list_top + self.scroll;
        let i = (off / ROW_PITCH) as usize;
        let within = off % ROW_PITCH;
        (i < self.rows.len() && (ROW_GAP..ROW_GAP + ROW_H).contains(&within)).then_some(i)
    }
}

pub struct PickerArgs<'a> {
    pub urls: &'a [Received],
    pub targets: &'a Targets,
    pub cfg: &'a Config,
    pub dec: &'a Decision,
    pub errors: &'a [String],
}

/// The picked target, and what to tell its browser about activation.
pub struct Picked {
    pub id: String,
    pub token: TokenEnv,
}

/// Activation on native Wayland: set up after the first frame.
#[derive(Default)]
struct Wl {
    #[cfg(feature = "wayland")]
    activation: Option<&'static crate::activation::Activation>,
    /// Whether we presented the token we were started with.
    used_token: bool,
}

impl Wl {
    #[cfg_attr(not(feature = "wayland"), allow(unused_variables))]
    fn token_for(&self, win: &Window) -> TokenEnv {
        #[cfg(feature = "wayland")]
        if let Some(a) = self.activation
            && let Some(t) = a.new_token(wl_surface(win))
        {
            return TokenEnv::Token(t);
        }
        if self.used_token {
            TokenEnv::Clear
        } else {
            TokenEnv::Inherit
        }
    }
}

#[cfg(feature = "wayland")]
fn wl_surface(win: &Window) -> *mut c_void {
    unsafe extern "C" {
        /// cfltk: a window's handle to its `wl_surface` under Wayland.
        fn resolve_raw_handle(handle: *mut c_void) -> *mut c_void;
    }
    // SAFETY: the window is shown, so its handle is a live wld_window.
    unsafe { resolve_raw_handle(win.raw_handle()) }
}

/// Presents any token we were started with, and gets ready to make new ones.
#[cfg(feature = "wayland")]
fn wayland_activation(win: &Window) -> Wl {
    let Some(a) = crate::activation::Activation::connect(app::display()) else {
        return Wl::default();
    };
    let inbound = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    if !inbound.is_empty() {
        a.activate(&inbound, wl_surface(win));
    }
    Wl {
        activation: Some(a),
        used_token: !inbound.is_empty(),
    }
}

/// Shows the picker and returns the choice, or `None` if it was cancelled.
/// `Err` if the window couldn't be shown at all.
pub fn run_picker(a: &PickerArgs) -> Result<Option<Picked>, String> {
    let asked = Instant::now();
    let knobs = Knobs::from_env();
    let desktop = ask_desktop(&knobs);
    let backend = init_display()?;
    let looks = knobs.over(desktop_answer(&desktop, asked));
    let pal = match knobs.appearance {
        Some(ap) => choose_palette_from(ap, "BROWSER_PICKER_APPEARANCE", looks),
        None => choose_palette(a.cfg.appearance, looks),
    };
    apply_text_scale(backend, looks);
    let (urls, dec) = (a.urls, a.dec);
    let ids = picker_order(a.cfg, a.targets, dec.choices.as_deref());

    // Text above the rows.
    let mut y = PAD_Y;
    let mut above = Vec::new();
    let more = if urls.len() > 1 {
        format!("   (+{} more)", urls.len() - 1)
    } else {
        String::new()
    };
    let mut links = Vec::new();
    let mut push = |text: &str, font, size, colour, gap_before: i32, gap_after: i32| {
        y += gap_before;
        let b = TextBlock::new(text, font, size, colour, y);
        y += b.height() + gap_after;
        above.push(b);
        above.len() - 1
    };
    // Link lines start hidden (see hide_secrets); Ctrl+L shows them whole.
    let mut push_link = |whole: String, hidden: Option<String>, colour| {
        let whole = short(&whole, 300);
        let hidden = hidden.map(|h| short(&h, 300));
        let i = push(hidden.as_ref().unwrap_or(&whole), MONO, MONO_SIZE, colour, 0, 0);
        if let Some(h) = hidden {
            links.push((i, h, whole));
        }
    };
    match urls.first() {
        Some(u) => push_link(
            format!("{}{more}", printable(&u.text)),
            hide_secrets(&u.text).map(|h| h + &more),
            pal.text,
        ),
        None => push_link(NO_LINK.into(), None, pal.text),
    }
    if urls.first().is_some_and(|u| u.text != dec.match_url) {
        let hidden = hide_secrets(&dec.match_url).map(|h| format!("{MATCHED_AS}{h}"));
        push_link(format!("{MATCHED_AS}{}", dec.match_url), hidden, pal.url_grey);
    }
    push(&dec.reason, FONT, FONT_SIZE, pal.text_grey, 2, 6);
    for e in a.errors {
        push(&format!("{WARNING}{e}"), FONT, FONT_SIZE, pal.error, 0, 0);
    }
    trace::mark("text laid out");

    // Rows.
    let list_top = y;
    let mut rows = Vec::new();
    let mut keymap = HashMap::new();
    let mut icon_cache: HashMap<String, Option<SharedImage>> = HashMap::new();
    for (i, tid) in ids.iter().enumerate() {
        let Some(t) = a.targets.get(tid) else { continue };
        let st = style_for(a.cfg, t);
        let s = |k: &str| st.get(k).and_then(|v| v.as_str());
        let bg = s("bg").and_then(colour::parse).unwrap_or(pal.row);
        let fg = row_fg(s("fg").and_then(colour::parse), bg, &pal);
        let key = s("key").map(str::to_lowercase);
        if let Some(k) = &key {
            keymap.insert(k.clone(), i);
        }
        let browser_icon = st.get("browser_icon").and_then(|v| v.as_bool()).unwrap_or(true);
        let mut specs = Vec::new();
        if !t.icon.is_empty() && browser_icon {
            specs.push(t.icon.clone());
        }
        if let Some(extra) = s("icon").filter(|s| !s.is_empty()) {
            specs.push(extra.to_string());
        }
        let icons = specs
            .iter()
            .filter_map(|spec| {
                icon_cache
                    .entry(spec.clone())
                    .or_insert_with(|| load_icon(spec))
                    .clone()
            })
            .collect();
        rows.push(Row {
            id: tid.clone(),
            number: if i < 9 { (i + 1).to_string() } else { String::new() },
            label: s("label").map(str::to_string).unwrap_or_else(|| t.label.clone()),
            key,
            icons,
            bg,
            fg,
        });
    }
    trace::mark("rows built (icons loaded)");

    let empty_note = rows
        .is_empty()
        .then(|| TextBlock::new(NO_BROWSERS, FONT, FONT_SIZE, pal.error, 0));
    let hidden = if links.is_empty() { "" } else { HINT_HIDDEN };
    let hint_text = |scrolls: bool| {
        let scroll = if scrolls { HINT_SCROLL } else { "" };
        format!("{HINT}{scroll}{hidden}")
    };
    let hint = TextBlock::new(&hint_text(false), FONT, FONT_SIZE, pal.text_grey, 0);

    let content_w = above
        .iter()
        .chain(empty_note.iter())
        .chain(std::iter::once(&hint))
        .map(TextBlock::width)
        .chain(rows.iter().map(Row::natural_width))
        .max()
        .unwrap_or(WRAP);
    let width = content_w + 2 * PAD_X;

    // Placement: pointer near the top centre, clamped to its screen's work
    // area (less any panels), which also caps the height.
    let (px, py) = if backend == Backend::X11 {
        app::get_mouse()
    } else {
        (-1, -1)
    };
    let pointer = px >= 0 && py >= 0;
    let (sx, sy, sw, sh) = app::screen_work_area(if pointer { app::screen_num(px, py) } else { 0 });

    let sel = dec
        .suggest
        .as_ref()
        .and_then(|s| rows.iter().position(|r| &r.id == s))
        .unwrap_or(0);
    let state = Rc::new(RefCell::new(State {
        rows,
        sel,
        result: None,
        keymap,
        above,
        empty_note,
        hint,
        width,
        list_top,
        view_h: 0,
        scroll: 0,
        // No cap if the work area is unknown.
        max_h: if sh > TITLE_ROOM {
            sh - TITLE_ROOM
        } else {
            i32::MAX
        },
        last_pointer: None,
        links,
        revealed: false,
    }));

    let height = {
        let mut st = state.borrow_mut();
        let h = st.layout();
        if st.scrolls() {
            st.hint = TextBlock::new(&hint_text(true), FONT, FONT_SIZE, pal.text_grey, 0);
            st.layout()
        } else {
            h
        }
    };
    let (x, y) = if pointer {
        (
            (px - width / 2).max(sx).min((sx + sw - width).max(sx)),
            (py - 20).max(sy).min((sy + sh - height).max(sy)),
        )
    } else {
        (sx + (sw - width) / 2, sy + (sh - height) / 3)
    };

    let mut win = Window::new(x, y, width, height, "Open link with…");
    win.set_xclass("browser-picker");
    win.set_color(col(pal.window));
    win.make_resizable(false);
    win.end();

    {
        let state = state.clone();
        win.draw(move |w| {
            let st = state.borrow();
            draw::draw_rect_fill(0, 0, w.w(), w.h(), col(pal.window));
            for b in &st.above {
                b.draw(PAD_X);
            }
            draw::push_clip(0, st.list_top, w.w(), st.view_h);
            for (i, r) in st.rows.iter().enumerate() {
                let y = st.row_y(i);
                if y + ROW_H > st.list_top && y < st.list_top + st.view_h {
                    r.draw(PAD_X, y, st.width - 2 * PAD_X, i == st.sel, &pal);
                }
            }
            draw::pop_clip();
            if st.scrolls() {
                // A plain scroll bar in the right margin, to show where the
                // view is in the list.
                let full = st.rows.len() as i32 * ROW_PITCH;
                let x = st.width - PAD_X + 4;
                draw::draw_rect_fill(x, st.list_top, 4, st.view_h, col(pal.row));
                let thumb_y = st.list_top + st.view_h * st.scroll / full;
                let thumb_h = (st.view_h * st.view_h / full).max(8);
                draw::draw_rect_fill(x, thumb_y, 4, thumb_h, col(pal.text_grey));
            }
            if let Some(b) = &st.empty_note {
                b.draw(PAD_X);
            }
            st.hint.draw(PAD_X);
        });
    }

    // As received, like what the browser gets.
    let given: Vec<OsString> = urls.iter().map(|u| u.given.clone()).collect();
    let urls_text = given.join(std::ffi::OsStr::new("\n"));
    let wl = Rc::new(RefCell::new(Wl::default()));
    let clipboard: Rc<RefCell<Vec<ClipboardTool>>> = Rc::default();
    {
        let state = state.clone();
        let wl = wl.clone();
        let clipboard = clipboard.clone();
        win.handle(move |w, ev| {
            #[cfg(feature = "wayland")]
            if let Some(a) = wl.borrow().activation {
                a.pump();
            }
            let choose = |w: &mut Window, i: usize| {
                // Before hiding: the token is for this window's key or click.
                trace::mark("picked");
                let token = wl.borrow().token_for(w);
                trace::mark("activation token");
                let mut st = state.borrow_mut();
                st.result = Some(Picked {
                    id: st.rows[i].id.clone(),
                    token,
                });
                drop(st);
                w.hide();
            };
            match ev {
                Event::Focus | Event::Unfocus => true,
                Event::KeyDown | Event::Shortcut => {
                    let key = app::event_key();
                    let mods = app::event_state();
                    let ctrl = mods.contains(Shortcut::Ctrl);
                    let other_mod = ctrl || mods.contains(Shortcut::Alt) || mods.contains(Shortcut::Meta);
                    let n = state.borrow().rows.len();
                    let select = |w: &mut Window, f: &dyn Fn(&State) -> usize| {
                        if n > 0 {
                            let mut st = state.borrow_mut();
                            st.sel = f(&st);
                            st.keep_selection_visible();
                            drop(st);
                            w.redraw();
                        }
                    };
                    // Up and Down wrap round; the page keys stop at the ends.
                    let mv = |w: &mut Window, d: isize| {
                        select(w, &|st| (st.sel as isize + d).rem_euclid(n as isize) as usize)
                    };
                    if ctrl && key == Key::from_char('c') {
                        if !urls_text.is_empty() {
                            if copy_external(&clipboard.borrow(), urls_text.as_bytes()) {
                                w.hide();
                            } else {
                                app::copy(&urls_text.to_string_lossy());
                                let mut st = state.borrow_mut();
                                st.hint = TextBlock::new(COPIED_NOTE, FONT, FONT_SIZE, pal.text_grey, 0);
                                let need = st.layout();
                                drop(st);
                                if need > w.h() {
                                    let width = w.w();
                                    w.set_size(width, need);
                                }
                                w.redraw();
                            }
                        }
                        return true;
                    }
                    if ctrl && key == Key::from_char('l') {
                        let mut st = state.borrow_mut();
                        if !st.links.is_empty() {
                            let (width, height) = st.toggle_links();
                            drop(st);
                            w.set_size(width, height);
                            w.redraw();
                        }
                        return true;
                    }
                    if key == Key::Escape {
                        w.hide();
                    } else if key == Key::Enter || key == Key::KPEnter {
                        if n > 0 {
                            let i = state.borrow().sel;
                            choose(w, i);
                        }
                    } else if key == Key::Down || (key == Key::Tab && !mods.contains(Shortcut::Shift)) {
                        mv(w, 1);
                    } else if key == Key::Up || key == Key::Tab {
                        mv(w, -1);
                    } else if key == Key::PageDown {
                        select(w, &|st| (st.sel + st.page()).min(n - 1));
                    } else if key == Key::PageUp {
                        select(w, &|st| st.sel.saturating_sub(st.page()));
                    } else if key == Key::Home {
                        select(w, &|_| 0);
                    } else if key == Key::End {
                        select(w, &|_| n - 1);
                    } else if other_mod {
                        return false;
                    } else {
                        let text = app::event_text();
                        let mut cs = text.chars();
                        let (Some(c), None) = (cs.next(), cs.next()) else {
                            return false;
                        };
                        let digit = c.to_digit(10).filter(|d| (1..=9).contains(d));
                        let letter = state.borrow().keymap.get(&c.to_lowercase().to_string()).copied();
                        match (digit, letter) {
                            (Some(d), _) if d as usize <= n => choose(w, d as usize - 1),
                            (None, Some(i)) => choose(w, i),
                            _ => return false,
                        }
                    }
                    true
                }
                Event::Enter | Event::Move | Event::Drag => {
                    // Select on pointer *motion* only: the first position
                    // seen is where the pointer already was when the window
                    // opened, and must not replace the suggested target.
                    let pos = app::event_coords();
                    let root = (app::event_x_root(), app::event_y_root());
                    let mut st = state.borrow_mut();
                    let first = st.last_pointer.is_none();
                    let moved = st.last_pointer != Some(root);
                    st.last_pointer = Some(root);
                    if !first
                        && moved
                        && let Some(i) = st.row_at(pos.0, pos.1)
                        && i != st.sel
                    {
                        st.sel = i;
                        drop(st);
                        w.redraw();
                    }
                    true
                }
                Event::MouseWheel => {
                    let mut st = state.borrow_mut();
                    if st.scrolls() {
                        let to = st.scroll + app::event_dy_value() * ROW_PITCH;
                        st.scroll_to(to);
                        drop(st);
                        w.redraw();
                    }
                    true
                }
                Event::Push => {
                    if app::event_mouse_button() == app::MouseButton::Left {
                        let (x, y) = app::event_coords();
                        let hit = state.borrow().row_at(x, y);
                        if let Some(i) = hit {
                            choose(w, i);
                        }
                    }
                    true
                }
                _ => false,
            }
        });
    }
    win.set_callback(|w| w.hide()); // window close button

    win.show();
    trace::mark("window shown");
    if backend == Backend::X11 {
        let xid = win.raw_handle() as c_ulong;
        x11_set_on_top(xid);
        app::add_timeout3(0.03, move |_| x11_raise_and_focus(xid, FOCUS_TRIES));
    }
    win.wait_for_expose();
    app::flush();
    trace::mark("first frame");
    if trace::exit_after_first_frame() {
        return Ok(None);
    }
    #[cfg(feature = "wayland")]
    if backend == Backend::Wayland {
        *wl.borrow_mut() = wayland_activation(&win);
        trace::mark("activation ready");
    }
    *clipboard.borrow_mut() = clipboard_tools();
    // From here on the picker only uses what it already has: open
    // descriptors (display, D-Bus socket, log file) and fork/exec of paths
    // found at start-up. A sandbox (pledge and unveil, Landlock and seccomp)
    // could take everything else away at this point; tests/gui.rs checks
    // with strace that nothing after this mark opens files or sockets.
    trace::mark("ready");

    while win.shown() && app::wait() {}
    let result = state.borrow_mut().result.take();
    Ok(result)
}

/// Prints `summary`, and shows it with `detail` in a dialog if there's a
/// display. Links go in `detail`: stderr often ends up in the journal.
pub fn gui_error(summary: &str, detail: &str) {
    eprintln!("browser-picker: {}", crate::quote::printable(summary));
    let text = if detail.is_empty() {
        summary.to_string()
    } else {
        format!("{summary}\n\n{detail}")
    };
    if init_display().is_err() {
        return;
    }
    fltk::dialog::message_title_default("browser-picker");
    fltk::dialog::alert_default(&text.replace('@', "@@"));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every one of these is in Ubuntu, Noto Sans, Cantarell, DejaVu Sans,
    /// Liberation Sans and Inter, and their mono faces. Arrows (↑↓→) and
    /// ⚠ aren't: the Xft build has no fallback font, so they drew as boxes.
    fn fits_common_fonts(s: &str) -> bool {
        s.chars().all(|c| c <= '\u{ff}' || "–—…".contains(c))
    }

    #[test]
    fn picker_text_avoids_glyphs_common_fonts_lack() {
        for s in [
            HINT,
            HINT_SCROLL,
            HINT_HIDDEN,
            COPIED_NOTE,
            MATCHED_AS,
            WARNING,
            NO_BROWSERS,
            NO_LINK,
        ] {
            assert!(fits_common_fonts(s), "{s:?} has a glyph that common fonts lack");
        }
        assert!(!fits_common_fonts("↑↓ Enter"));
    }

    #[test]
    fn links_are_shown_without_their_secrets() {
        for (url, shown) in [
            ("https://example.org/path", None),
            (
                "https://example.org/p?token=abc#top",
                Some("https://example.org/p?…"),
            ),
            (
                "https://example.org/p#access_token=abc",
                Some("https://example.org/p#…"),
            ),
            (
                "https://me:hunter2@example.org/p",
                Some("https://me:…@example.org/p"),
            ),
            (
                "https://me:pw@example.org/?q=1",
                Some("https://me:…@example.org/?…"),
            ),
            // However it's written, a browser sees a password here.
            (
                r"https:\\me:hunter2@example.org/p",
                Some("https://me:…@example.org/p"),
            ),
            ("https:me:hunter2@example.org", Some("https://me:…@example.org/")),
            ("https://me@example.org/", None),
            ("https://Example.org:443/a/../b", None),
            (
                "https://example.org/a@b:c?x=1",
                Some("https://example.org/a@b:c?…"),
            ),
            ("file:///tmp/x.html", None),
        ] {
            assert_eq!(hide_secrets(url).as_deref(), shown, "{url}");
        }
    }

    #[test]
    fn palette_text_is_readable() {
        for (pal, min) in [(DARK, 4.5), (HIGH_LIGHT, 7.0), (HIGH_DARK, 7.0)] {
            for (name, c) in [
                ("text", pal.text),
                ("url_grey", pal.url_grey),
                ("text_grey", pal.text_grey),
                ("error", pal.error),
            ] {
                let r = colour::ratio(c, pal.window);
                assert!(r >= min, "{name}: {r:.2}:1 on {:?}", pal.window);
            }
            assert!(colour::ratio(colour::contrast(pal.row), pal.row) >= min);
        }
    }

    fn answer(looks: Option<Looks>) -> mpsc::Receiver<Looks> {
        let (tx, rx) = mpsc::channel();
        if let Some(l) = looks {
            tx.send(l).unwrap();
        } else {
            // A desktop that doesn't answer in time.
            std::mem::forget(tx);
        }
        rx
    }

    fn looks(colour_scheme: Option<u32>, high_contrast: bool) -> Option<Looks> {
        Some(Looks {
            colour_scheme,
            high_contrast,
            text_scale: None,
        })
    }

    #[test]
    fn icons_from_the_theme_then_a_snap_of_the_same_name() {
        let d = tempfile::tempdir().unwrap();
        let put = |rel: &str| {
            let p = d.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
            p
        };
        let theme = d.path().join("icons");
        let snaps = d.path().join("snap");
        let bases = [theme.to_str().unwrap()];
        let in_snap = put("snap/alpha/current/usr/share/icons/hicolor/48x48/apps/alpha.png");
        let small = put("snap/alpha/current/usr/share/icons/hicolor/32x32/apps/alpha.png");
        assert_eq!(
            lookup_icon("alpha", &bases, &snaps),
            Some(small),
            "nearest size first"
        );
        std::fs::remove_file(
            d.path()
                .join("snap/alpha/current/usr/share/icons/hicolor/32x32/apps/alpha.png"),
        )
        .unwrap();
        assert_eq!(lookup_icon("alpha", &bases, &snaps), Some(in_snap));
        let themed = put("icons/hicolor/128x128/apps/alpha.png");
        assert_eq!(
            lookup_icon("alpha", &bases, &snaps),
            Some(themed),
            "the theme wins"
        );
        assert_eq!(lookup_icon("beta", &bases, &snaps), None);
    }

    #[test]
    fn appearance_follows_rules_toml_then_the_desktop() {
        use Appearance::*;
        let now = Instant::now;
        let cases = [
            (Auto, looks(Some(1), false), DARK),
            (Auto, looks(Some(2), false), LIGHT),
            (Auto, looks(Some(0), false), LIGHT),
            (Auto, looks(None, false), LIGHT),
            (Auto, None, LIGHT),
            // rules.toml beats the desktop's light or dark...
            (Light, looks(Some(1), false), LIGHT),
            (Dark, looks(Some(2), false), DARK),
            (Dark, None, DARK),
            // ...but high contrast always follows the desktop.
            (Auto, looks(Some(1), true), HIGH_DARK),
            (Auto, looks(None, true), HIGH_LIGHT),
            (Light, looks(Some(1), true), HIGH_LIGHT),
            (Dark, looks(Some(2), true), HIGH_DARK),
        ];
        for (appearance, desktop, want) in cases {
            let got = choose_palette(appearance, desktop_answer(&answer(desktop), now()));
            assert_eq!(got, want, "{appearance:?} with {desktop:?}");
        }
        let t = Instant::now();
        assert_eq!(desktop_answer(&answer(None), t), None);
        assert!(t.elapsed() < DESKTOP_WAIT + Duration::from_millis(50));
    }

    #[test]
    fn knobs_come_from_the_environment_and_override_the_desktop() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
        };
        assert_eq!(Knobs::read(env(&[])), Knobs::default());
        let k = Knobs::read(env(&[
            ("BROWSER_PICKER_PORTAL", "off"),
            ("BROWSER_PICKER_APPEARANCE", "dark"),
            ("BROWSER_PICKER_HIGH_CONTRAST", "1"),
            ("BROWSER_PICKER_TEXT_SCALE", "1.25"),
        ]));
        let want = Knobs {
            no_portal: true,
            appearance: Some(Appearance::Dark),
            high_contrast: Some(true),
            text_scale: Some(1.25),
        };
        assert_eq!(k, want);
        // Nonsense is ignored, not half-applied.
        let k = Knobs::read(env(&[
            ("BROWSER_PICKER_PORTAL", "maybe"),
            ("BROWSER_PICKER_APPEARANCE", "purple"),
            ("BROWSER_PICKER_HIGH_CONTRAST", "yes please"),
            ("BROWSER_PICKER_TEXT_SCALE", "-2"),
        ]));
        assert_eq!(k, Knobs::default());

        // Laid over the desktop's answer, or over no answer.
        let desktop = looks(Some(1), true).map(|mut l| {
            l.text_scale = Some(1.5);
            l
        });
        let k = Knobs {
            high_contrast: Some(false),
            text_scale: Some(1.0),
            ..Knobs::default()
        };
        let got = k.over(desktop).unwrap();
        assert_eq!(
            (got.colour_scheme, got.high_contrast, got.text_scale),
            (Some(1), false, Some(1.0))
        );
        let got = Knobs {
            high_contrast: Some(true),
            ..Knobs::default()
        }
        .over(None)
        .unwrap();
        assert!(got.high_contrast);
        assert_eq!(Knobs::default().over(None), None);
        // The environment's appearance beats the desktop's.
        assert_eq!(
            choose_palette_from(Appearance::Light, "env", looks(Some(1), false)),
            LIGHT
        );
    }

    #[test]
    fn text_scale_rounds_as_fltk_does_for_xft_dpi() {
        let cases = [
            (None, None),
            (Some(0.8), None),
            (Some(1.0), None),
            (Some(1.05), None),
            (Some(1.25), Some(1.25)),
            (Some(1.5), Some(1.5)),
            (Some(1.9), Some(2.0)),
            (Some(2.5), Some(2.5)),
            (Some(40.0), Some(10.0)),
        ];
        for (factor, want) in cases {
            assert_eq!(text_scale(factor), want, "{factor:?}");
        }
    }

    #[test]
    fn styled_fg_is_kept_where_it_reads() {
        let (black, white) = ((0, 0, 0), (255, 255, 255));
        let green = (0x10, 0xb9, 0x81); // black 8.3:1, white 2.5:1
        let (firebrick, pink) = ((0xb2, 0x22, 0x22), (0xff, 0xcc, 0xcc)); // 4.7:1
        assert_eq!(row_fg(Some(black), LIGHT.row, &LIGHT), black);
        // Set for the light row, unreadable on the dark one.
        assert_eq!(row_fg(Some(black), DARK.row, &DARK), white);
        assert_eq!(row_fg(Some(white), green, &LIGHT), black);
        assert_eq!(row_fg(Some(pink), firebrick, &LIGHT), pink);
        // High contrast asks more of it.
        assert_eq!(row_fg(Some(pink), firebrick, &HIGH_LIGHT), white);
        assert_eq!(row_fg(None, DARK.row, &DARK), white);
    }
}
