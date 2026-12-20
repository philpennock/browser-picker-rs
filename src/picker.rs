//! The picker window. The only module that touches FLTK; nothing else loads
//! the GUI, so rule-matched links, `--list` and `--explain` never open a
//! display connection.
//!
//! The whole window is one custom-drawn widget: text lines, then one
//! coloured bar per target, then a hint. Keyboard and mouse are handled at
//! the window level.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_long, c_ulong, c_void};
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
use crate::discover::{Targets, expand_user};
use crate::launch::{TokenEnv, copy_external};
use crate::matching::Decision;
use crate::order::{picker_order, style_for};
use crate::trace;

// ---- Look -----------------------------------------------------------------

/// The picker's own colours. Rows styled in rules.toml keep theirs.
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
}

const LIGHT: Palette = Palette {
    window: (0xd9, 0xd9, 0xd9), // Tk's default background
    text: (0, 0, 0),
    url_grey: (0x66, 0x66, 0x66),  // gray40
    text_grey: (0x73, 0x73, 0x73), // gray45
    error: (0xb0, 0x00, 0x20),
    row: DEFAULT_BG,
    selected: SELECTED_BORDER,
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
};

/// A row's text colour. A styled `fg` on the palette's own row colour was
/// probably chosen for the light one: it's kept only if it still reads.
fn row_fg(styled: Option<Rgb>, styled_bg: bool, bg: Rgb) -> Rgb {
    match styled {
        Some(fg) if styled_bg || colour::ratio(fg, bg) >= 4.5 => fg,
        _ => colour::contrast(bg),
    }
}

/// How long the picker waits for the desktop's answer before drawing in
/// light: a portal that's running answers in a millisecond or two.
const SCHEME_WAIT: Duration = Duration::from_millis(20);

/// Asks the desktop for its light/dark preference, on a thread, so the
/// answer arrives while the display connection is being set up.
fn ask_colour_scheme(appearance: Appearance) -> Option<mpsc::Receiver<Option<u32>>> {
    (appearance == Appearance::Auto).then(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::dbus::colour_scheme(Duration::from_millis(250)));
        });
        rx
    })
}

fn choose_palette(
    appearance: Appearance,
    answer: Option<mpsc::Receiver<Option<u32>>>,
    asked: Instant,
) -> Palette {
    let (pal, why) = match appearance {
        Appearance::Light => (LIGHT, "light (rules.toml)"),
        Appearance::Dark => (DARK, "dark (rules.toml)"),
        Appearance::Auto => {
            let wait = SCHEME_WAIT.saturating_sub(asked.elapsed());
            match answer.map(|rx| rx.recv_timeout(wait)) {
                Some(Ok(Some(1))) => (DARK, "dark (desktop)"),
                Some(Ok(Some(_))) => (LIGHT, "light (desktop)"),
                _ => (LIGHT, "light (desktop didn't say)"),
            }
        }
    };
    trace::mark(&format!("appearance: {why}"));
    pal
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

const HINT: &str = "1–9 / letter: open  ·  ↑↓ Enter  ·  Ctrl+C: copy link  ·  Esc";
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
                                return Err(format!("can't open display {}", crate::pyfmt::repr(&name)));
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
/// scalable SVG), then /usr/share/pixmaps; or a path to an image file.
pub fn find_icon(spec: &str) -> Option<PathBuf> {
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
    for base in ICON_BASES {
        let root = expand_user(base).join("hicolor");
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
        if p.is_file() {
            return Some(p);
        }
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
    y: i32,
}

const ROW_H: i32 = 2 * BORDER + 2 * ROW_PAD_Y + ICON_SIZE + 2;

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

    fn draw(&self, x: i32, w: i32, selected: bool, pal: &Palette) {
        let y = self.y;
        let frame = if selected { pal.selected } else { pal.window };
        draw::draw_rect_fill(x, y, w, ROW_H, col(frame));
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
    last_pointer: Option<(i32, i32)>,
}

impl State {
    fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        if x < PAD_X || x >= self.width - PAD_X {
            return None;
        }
        self.rows.iter().position(|r| y >= r.y && y < r.y + ROW_H)
    }
}

pub struct PickerArgs<'a> {
    pub urls: &'a [String],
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
    let scheme = ask_colour_scheme(a.cfg.appearance);
    let backend = init_display()?;
    let pal = choose_palette(a.cfg.appearance, scheme, asked);
    let (urls, dec) = (a.urls, a.dec);
    let ids = picker_order(a.cfg, a.targets, dec.choices.as_deref());

    // Text above the rows.
    let mut y = PAD_Y;
    let mut above = Vec::new();
    let mut shown = urls
        .first()
        .cloned()
        .unwrap_or_else(|| "(no link: just open the browser)".into());
    if urls.len() > 1 {
        shown += &format!("   (+{} more)", urls.len() - 1);
    }
    let mut push = |text: &str, font, size, colour, gap_before: i32, gap_after: i32| {
        y += gap_before;
        let b = TextBlock::new(text, font, size, colour, y);
        y += b.height() + gap_after;
        above.push(b);
    };
    push(&short(&shown, 300), MONO, MONO_SIZE, pal.text, 0, 0);
    if urls.first().is_some_and(|u| *u != dec.match_url) {
        push(
            &format!("→ {}", short(&dec.match_url, 300)),
            MONO,
            MONO_SIZE,
            pal.url_grey,
            0,
            0,
        );
    }
    push(&dec.reason, FONT, FONT_SIZE, pal.text_grey, 2, 6);
    for e in a.errors {
        push(&format!("⚠ {e}"), FONT, FONT_SIZE, pal.error, 0, 0);
    }
    trace::mark("text laid out");

    // Rows.
    let mut rows = Vec::new();
    let mut keymap = HashMap::new();
    let mut icon_cache: HashMap<String, Option<SharedImage>> = HashMap::new();
    for (i, tid) in ids.iter().enumerate() {
        let Some(t) = a.targets.get(tid) else { continue };
        let st = style_for(a.cfg, t);
        let s = |k: &str| st.get(k).and_then(|v| v.as_str());
        let styled_bg = s("bg").and_then(colour::parse);
        let bg = styled_bg.unwrap_or(pal.row);
        let fg = row_fg(s("fg").and_then(colour::parse), styled_bg.is_some(), bg);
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
        y += ROW_GAP;
        rows.push(Row {
            id: tid.clone(),
            number: if i < 9 { (i + 1).to_string() } else { String::new() },
            label: s("label").map(str::to_string).unwrap_or_else(|| t.label.clone()),
            key,
            icons,
            bg,
            fg,
            y,
        });
        y += ROW_H + ROW_GAP;
    }
    trace::mark("rows built (icons loaded)");

    let empty_note = rows.is_empty().then(|| {
        let b = TextBlock::new(
            "No browsers found. Check BROWSERS in src/browsers.rs.",
            FONT,
            FONT_SIZE,
            pal.error,
            y + 6,
        );
        y += 6 + b.height() + 6;
        b
    });
    y += 8;
    let hint = TextBlock::new(HINT, FONT, FONT_SIZE, pal.text_grey, y);
    y += hint.height() + PAD_Y;

    let content_w = above
        .iter()
        .chain(empty_note.iter())
        .chain(std::iter::once(&hint))
        .map(TextBlock::width)
        .chain(rows.iter().map(Row::natural_width))
        .max()
        .unwrap_or(WRAP);
    let width = content_w + 2 * PAD_X;
    let height = y;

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
        last_pointer: None,
    }));

    // Placement: pointer near the top centre, clamped to its screen.
    let (px, py) = if backend == Backend::X11 {
        app::get_mouse()
    } else {
        (-1, -1)
    };
    let (x, y) = if px < 0 || py < 0 {
        let (sx, sy, sw, sh) = app::screen_xywh(0);
        (sx + (sw - width) / 2, sy + (sh - height) / 3)
    } else {
        let (sx, sy, sw, sh) = app::screen_xywh(app::screen_num(px, py));
        (
            (px - width / 2).max(sx).min((sx + sw - width).max(sx)),
            (py - 20).max(sy).min((sy + sh - height).max(sy)),
        )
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
            for (i, r) in st.rows.iter().enumerate() {
                r.draw(PAD_X, st.width - 2 * PAD_X, i == st.sel, &pal);
            }
            if let Some(b) = &st.empty_note {
                b.draw(PAD_X);
            }
            st.hint.draw(PAD_X);
        });
    }

    let urls_text = urls.join("\n");
    let wl = Rc::new(RefCell::new(Wl::default()));
    {
        let state = state.clone();
        let wl = wl.clone();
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
                    let mv = |w: &mut Window, d: isize| {
                        if n > 0 {
                            let mut st = state.borrow_mut();
                            st.sel = (st.sel as isize + d).rem_euclid(n as isize) as usize;
                            drop(st);
                            w.redraw();
                        }
                    };
                    if ctrl && key == Key::from_char('c') {
                        if !urls_text.is_empty() {
                            if copy_external(&urls_text) {
                                w.hide();
                            } else {
                                app::copy(&urls_text);
                                let mut st = state.borrow_mut();
                                let hint_y = st.hint.y;
                                st.hint = TextBlock::new(COPIED_NOTE, FONT, FONT_SIZE, pal.text_grey, hint_y);
                                let need = hint_y + st.hint.height() + PAD_Y;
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

    while win.shown() && app::wait() {}
    let result = state.borrow_mut().result.take();
    Ok(result)
}

/// Prints the message, and shows it in a dialog if there's a display.
pub fn gui_error(text: &str) {
    eprintln!("browser-picker: {text}");
    if init_display().is_err() {
        return;
    }
    fltk::dialog::message_title_default("browser-picker");
    fltk::dialog::alert_default(&text.replace('@', "@@"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_palette_text_is_readable() {
        for (name, c) in [
            ("text", DARK.text),
            ("url_grey", DARK.url_grey),
            ("text_grey", DARK.text_grey),
            ("error", DARK.error),
        ] {
            let r = colour::ratio(c, DARK.window);
            assert!(r >= 4.5, "{name}: {r:.2}:1 on the window");
        }
        assert!(colour::ratio(colour::contrast(DARK.row), DARK.row) >= 4.5);
    }

    #[test]
    fn configured_appearance_skips_the_desktop() {
        let now = Instant::now();
        assert_eq!(choose_palette(Appearance::Dark, None, now), DARK);
        assert_eq!(choose_palette(Appearance::Light, None, now), LIGHT);
        assert!(ask_colour_scheme(Appearance::Dark).is_none());
    }

    #[test]
    fn auto_follows_the_desktop_or_falls_back_to_light() {
        let answer = |v: Option<u32>| {
            let (tx, rx) = mpsc::channel();
            tx.send(v).unwrap();
            Some(rx)
        };
        let now = Instant::now();
        assert_eq!(choose_palette(Appearance::Auto, answer(Some(1)), now), DARK);
        assert_eq!(choose_palette(Appearance::Auto, answer(Some(2)), now), LIGHT);
        assert_eq!(choose_palette(Appearance::Auto, answer(Some(0)), now), LIGHT);
        assert_eq!(choose_palette(Appearance::Auto, answer(None), now), LIGHT);
        // A desktop that doesn't answer in time.
        let (_tx, rx) = mpsc::channel();
        let t = Instant::now();
        assert_eq!(choose_palette(Appearance::Auto, Some(rx), t), LIGHT);
        assert!(t.elapsed() < SCHEME_WAIT + Duration::from_millis(50));
    }

    #[test]
    fn styled_fg_must_read_on_the_palette_row() {
        let black = Some((0, 0, 0));
        // Chosen with its own bg: kept, even if it's a poor choice.
        assert_eq!(row_fg(black, true, (0x20, 0x20, 0x20)), (0, 0, 0));
        // On the light row: reads, kept.
        assert_eq!(row_fg(black, false, LIGHT.row), (0, 0, 0));
        // On the dark row: unreadable, replaced.
        assert_eq!(row_fg(black, false, DARK.row), (255, 255, 255));
        assert_eq!(row_fg(None, false, DARK.row), (255, 255, 255));
    }
}
