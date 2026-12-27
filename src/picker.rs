//! The picker window. The only module that touches FLTK; nothing else loads
//! the GUI, so rule-matched links, `--list` and `--explain` never open a
//! display connection.
//!
//! The whole window is one custom-drawn widget: text lines, then one
//! coloured bar per target, then a hint. `state` holds what it shows and
//! what each key and click does; this file sets it up and runs it.

mod aloud;
mod display;
mod icons;
mod keyboard;
mod look;
mod rows;
mod state;
mod text;
mod wl;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString, c_ulong};
use std::os::unix::ffi::OsStringExt;
use std::process::Child;
use std::rc::Rc;
use std::time::{Duration, Instant};

use fltk::app;
use fltk::enums::Event;
use fltk::image::SharedImage;
use fltk::prelude::*;
use fltk::window::Window;

use crate::asked::Asked;
use crate::clipboard::{self, Clipboards, Held, Selection};
use crate::colour;
use crate::config::Config;
use crate::dbus::Looks;
use crate::discover::Targets;
use crate::holder::{self, Owner};
use crate::keys::us_letter;
use crate::lang::{EN, Text};
use crate::launch::TokenEnv;
use crate::order::{picker_order, style_for};
use crate::trace;
use display::{
    Backend, FOCUS_TRIES, init_display, x_display, x_event_time, x_key_code, x11_raise_and_focus,
    x11_set_on_top,
};
use icons::load_icon;
use keyboard::{HeldKeys, Press};
use look::{
    Knobs, Palette, apply_text_scale, ask_desktop, choose_palette, choose_palette_from, col, desktop_answer,
    row_fg,
};
use rows::Row;
use state::{Outcome, Sources, State};
pub use text::short;
use wl::Wl;
#[cfg(feature = "wayland")]
use wl::wayland_activation;

/// Kept free below the screen's work area for the window's title bar.
const TITLE_ROOM: i32 = 48;

pub struct PickerArgs<'a> {
    pub asked: &'a Asked,
    /// Where to look for links, as none came with the command.
    pub clipboard: Option<Selection>,
    /// The window's name to the desktop: the desktop entry it belongs to.
    pub app_id: &'static str,
    pub targets: &'a Targets,
    pub cfg: &'a Config,
    /// What it says, in the user's language.
    pub text: &'static Text,
}

/// How it ended, the window being gone unless there's a `Handover`.
pub enum End {
    Cancelled,
    Picked(Picked),
    /// The links are on the clipboard, for as long as this is served.
    Copied(Box<dyn Owner>),
}

/// The picked target, and what to tell its browser about activation.
pub struct Picked {
    pub id: String,
    pub token: TokenEnv,
    /// What to open.
    pub links: Vec<OsString>,
    /// Whether the user had those cleaned up.
    pub cleaned: bool,
    /// The window, if it has to outlast the pick.
    pub handover: Option<Handover>,
}

/// How long the window stays for a browser that hasn't taken the focus:
/// this long at most, and this long after the program we started ends. A
/// running browser's ends once it has passed the link on, so then there's
/// little left to wait for.
const HANDOVER_LIMIT: Duration = Duration::from_secs(2);
const HANDOVER_AFTER_EXIT: Duration = Duration::from_millis(500);

/// The window after a pick that gave the browser an activation token. GNOME
/// checks a token when it's presented, not when it's made, and refuses one
/// whose window is gone or has lost the focus. So the window stays until
/// the browser takes the focus. Dropping this closes it.
pub struct Handover(Window);

impl Handover {
    /// Waits for `browser`, just started, to take over, or to fail. The
    /// window's own handler hides it when it loses the focus, or on Escape.
    pub fn wait(self, browser: &mut Child) {
        let started = Instant::now();
        let mut ended = None;
        while self.0.shown() && started.elapsed() < HANDOVER_LIMIT {
            if ended.is_none() {
                match browser.try_wait() {
                    Ok(None) => {}
                    Ok(Some(status)) if !status.success() => break,
                    _ => ended = Some(Instant::now()),
                }
            }
            if ended.is_some_and(|t| t.elapsed() >= HANDOVER_AFTER_EXIT) {
                break;
            }
            let _ = app::wait_for(0.02);
        }
    }
}

impl Drop for Handover {
    fn drop(&mut self) {
        self.0.hide();
        app::flush();
    }
}

/// Icons by name, `None` for one that couldn't be loaded.
type Icons = HashMap<String, Option<SharedImage>>;

/// What the picker finds out and loads before it's `ready`. Keep it for the
/// next `run_picker`, which then needs nothing new.
#[derive(Default)]
pub struct Kept {
    looks: Option<Looks>,
    /// Whether a screen reader is running.
    reader: Option<bool>,
    icons: Icons,
}

/// One row per target, in order, with the styles from the config: those in
/// `choices`, or all but the hidden ones.
fn build_rows(a: &PickerArgs, pal: &Palette, choices: Option<&[String]>, icon_cache: &mut Icons) -> Vec<Row> {
    let mut rows = Vec::new();
    for tid in picker_order(a.cfg, a.targets, choices) {
        let Some(t) = a.targets.get(&tid) else { continue };
        let st = style_for(a.cfg, t);
        let s = |k: &str| st.get(k).and_then(|v| v.as_str());
        let bg = s("bg").and_then(colour::parse).unwrap_or(pal.row);
        let fg = row_fg(s("fg").and_then(colour::parse), bg, pal);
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
            number: rows::number(rows.len()),
            label: s("label").map(str::to_string).unwrap_or_else(|| t.label.clone()),
            key: s("key").map(str::to_lowercase),
            id: tid,
            icons,
            bg,
            fg,
        });
    }
    rows
}

/// How long to go without the focus before asking for a click. Usually we
/// have it within a few milliseconds of the first frame.
const FOCUS_PATIENCE: Duration = Duration::from_millis(400);
/// How often, in seconds, to look for clipboard text while some is on its
/// way, and for the focus before that.
const CLIPBOARD_POLL: f64 = 0.004;
const FOCUS_POLL: f64 = 0.05;

/// A reader for the backend's clipboards. Under Wayland, ask before showing
/// the window.
fn clipboards(backend: Backend) -> Result<Box<dyn Clipboards>, String> {
    #[cfg(feature = "wayland")]
    if backend == Backend::Wayland {
        return Ok(Box::new(clipboard::wayland::Reader::connect(app::display())));
    }
    debug_assert_eq!(backend, Backend::X11);
    match clipboard::x11::Reader::connect() {
        Some(r) => Ok(Box::new(r)),
        None => Err("can't open a second connection to the display".into()),
    }
}

/// Puts `text` on the clipboard, if the desktop lets us.
#[cfg_attr(not(feature = "wayland"), allow(unused_variables))]
fn claim(backend: Backend, wl: &Wl, text: Vec<u8>) -> Option<Box<dyn Owner>> {
    #[cfg(feature = "wayland")]
    if backend == Backend::Wayland {
        return Some(Box::new(holder::wayland::Owner::claim(wl.activation?, text)?));
    }
    Some(Box::new(holder::x11::Owner::claim(
        x_display(),
        x_event_time(),
        text,
    )?))
}

/// Gives the window the size the state asks for, which can draw it at once:
/// don't hold the state borrowed. On X11 it also moves up if it
/// would now reach below the work area (`bottom`); under Wayland that's the
/// compositor's business.
fn fit(win: &mut Window, (w, h): (i32, i32), bottom: Option<i32>) {
    let y = bottom.map_or(win.y(), |b| win.y().min((b - h).max(0)));
    win.resize(win.x(), y, w, h);
}

/// Shows the picker and returns what came of it. `Err` if the window
/// couldn't be shown at all.
pub fn run_picker(a: &PickerArgs, kept: &mut Kept) -> Result<End, String> {
    let asked = Instant::now();
    let knobs = Knobs::from_env();
    let desktop = kept.looks.is_none().then(|| ask_desktop(&knobs));
    let reading_aloud = kept.reader.is_none().then(aloud::ask);
    let backend = init_display()?;
    if let Some(d) = desktop {
        let looks = knobs.over(desktop_answer(&d, asked));
        apply_text_scale(backend, looks); // once: it multiplies
        kept.looks = Some(looks.unwrap_or_default());
    }
    let looks = kept.looks;
    let pal = match knobs.appearance {
        Some(ap) => choose_palette_from(ap, "BROWSER_PICKER_APPEARANCE", looks),
        None => choose_palette(a.cfg.appearance, looks),
    };

    let icons = &mut kept.icons;
    if a.clipboard.is_some() {
        // A rule may yet name any target, and it'll be too late to load.
        let all: Vec<String> = a.targets.ids().map(String::from).collect();
        build_rows(a, &pal, Some(&all), icons);
    }
    let rows = build_rows(a, &pal, a.asked.dec.choices.as_deref(), icons);
    trace::mark("rows built (icons loaded)");

    // Placement: pointer near the top centre, clamped to its screen's work
    // area (less any panels), which also caps the height.
    let (px, py) = if backend == Backend::X11 {
        app::get_mouse()
    } else {
        (-1, -1)
    };
    let pointer = px >= 0 && py >= 0;
    let (sx, sy, sw, sh) = app::screen_work_area(if pointer { app::screen_num(px, py) } else { 0 });
    // No cap if the work area is unknown.
    let known = sh > TITLE_ROOM;
    let max_h = if known { sh - TITLE_ROOM } else { i32::MAX };
    let bottom = (known && backend == Backend::X11).then_some(sy + sh);

    let sources = a.clipboard.map(Sources::new);
    let state = State::new(pal, a.text, a.cfg.keys.clone(), a.asked, sources, rows, max_h);
    let (width, height) = state.size();
    trace::mark("text laid out");
    let state = Rc::new(RefCell::new(state));
    let (x, y) = if pointer {
        (
            (px - width / 2).max(sx).min((sx + sw - width).max(sx)),
            (py - 20).max(sy).min((sy + sh - height).max(sy)),
        )
    } else {
        (sx + (sw - width) / 2, sy + (sh - height) / 3)
    };

    let mut win = Window::new(x, y, width, height, a.text.title);
    win.set_xclass(a.app_id);
    win.set_color(col(pal.window));
    win.make_resizable(false);
    win.end();

    {
        let state = state.clone();
        win.draw(move |w| state.borrow().draw(w.w(), w.h()));
    }

    let result: Rc<RefCell<Option<End>>> = Rc::default();
    // What a screen reader wants done.
    let asked_aloud: Rc<Cell<Option<accesskit::ActionRequest>>> = Rc::default();
    let wl = Rc::new(RefCell::new(Wl::default()));
    // For the loop below to do.
    let read: Rc<Cell<bool>> = Rc::default();
    let switched: Rc<Cell<bool>> = Rc::default();
    let has_focus: Rc<Cell<bool>> = Rc::default();
    {
        let state = state.clone();
        let result = result.clone();
        let wl = wl.clone();
        let (read, switched, has_focus) = (read.clone(), switched.clone(), has_focus.clone());
        let mut held = HeldKeys::default();
        let asked_aloud = asked_aloud.clone();
        win.handle(move |w, ev| {
            #[cfg(feature = "wayland")]
            if let Some(a) = wl.borrow().activation {
                a.pump();
            }
            let mut st = state.borrow_mut();
            let event_time = || (backend == Backend::X11).then(x_event_time);
            let outcome = match ev {
                Event::Unfocus if st.opening() => Outcome::Cancel,
                Event::Focus => {
                    has_focus.set(true);
                    Outcome::Nothing
                }
                Event::Unfocus => {
                    has_focus.set(false);
                    Outcome::Nothing
                }
                Event::KeyDown | Event::Shortcut => {
                    let key = app::event_key();
                    // A key that wasn't for us comes back as a shortcut.
                    let back = ev == Event::Shortcut && held.has(key);
                    let code = match backend {
                        Backend::X11 => x_key_code(),
                        Backend::Wayland => wl.borrow().key_code(back),
                    };
                    let press = Press {
                        key,
                        mods: app::event_state(),
                        text: &app::event_text(),
                        us: code.and_then(us_letter),
                    };
                    if ev == Event::KeyDown {
                        let again = held.press(key, event_time());
                        st.press(&press, again)
                    } else {
                        st.key(&press)
                    }
                }
                Event::KeyUp => {
                    held.release(app::event_key(), event_time());
                    Outcome::NotOurs
                }
                Event::Enter | Event::Move | Event::Drag => {
                    st.pointer(app::event_coords(), (app::event_x_root(), app::event_y_root()))
                }
                Event::MouseWheel => st.wheel(app::event_dy_value()),
                Event::Push if app::event_mouse_button() == app::MouseButton::Left => {
                    st.click(app::event_coords(), app::event_clicks())
                }
                Event::Push => Outcome::Nothing,
                _ if ev == aloud::ASKED => asked_aloud.take().map_or(Outcome::Nothing, |r| st.asked(&r)),
                _ => Outcome::NotOurs,
            };
            match outcome {
                Outcome::NotOurs => return false,
                Outcome::Nothing => {}
                Outcome::Read => read.set(true),
                Outcome::Switch => switched.set(true),
                Outcome::Redraw => {
                    drop(st);
                    w.redraw();
                }
                Outcome::Resize => {
                    let size = st.size();
                    drop(st);
                    fit(w, size, bottom);
                    w.redraw();
                }
                Outcome::Cancel => {
                    drop(st);
                    w.hide();
                }
                Outcome::Open(i) => {
                    // The token is for this window's key or click.
                    trace::mark("picked");
                    let token = wl.borrow().token_for(w);
                    trace::mark("activation token");
                    let stay = matches!(token, TokenEnv::Token(_));
                    *result.borrow_mut() = Some(End::Picked(Picked {
                        id: st.target(i).to_string(),
                        token,
                        links: st.links().to_vec(),
                        cleaned: st.cleaned(),
                        handover: None,
                    }));
                    if stay {
                        st.set_opening(i);
                    }
                    drop(st);
                    if stay {
                        w.redraw();
                    } else {
                        w.hide();
                    }
                }
                Outcome::Copy => {
                    // As received, or as cleaned up: what's shown.
                    let text = st.to_copy().join(OsStr::new("\n"));
                    if text.is_empty() {
                        return true;
                    }
                    if let Some(owner) = claim(backend, &wl.borrow(), text.into_vec()) {
                        *result.borrow_mut() = Some(End::Copied(owner));
                        drop(st);
                        w.hide();
                    } else {
                        st.note_not_copied();
                        let size = st.size();
                        drop(st);
                        fit(w, size, bottom);
                        w.redraw();
                    }
                }
            }
            true
        });
    }
    win.set_callback(|w| w.hide()); // window close button

    let on = *kept
        .reader
        .get_or_insert_with(|| reading_aloud.is_some_and(|r| aloud::answer(&r)));
    let mut aloud = aloud::start(on, &state, a.text.title);

    let mut reader = match a.clipboard {
        Some(_) => Some(clipboards(backend)?),
        None => None,
    };
    if let Some(r) = &mut reader
        && backend == Backend::X11
    {
        r.read(); // needs no focus
    }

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
        return Ok(End::Cancelled);
    }
    #[cfg(feature = "wayland")]
    if backend == Backend::Wayland {
        *wl.borrow_mut() = wayland_activation(&win);
        trace::mark("activation ready");
    }
    text::load_fonts(a.text.letters); // after the first frame, so as not to delay it
    trace::mark("fonts loaded");
    if let Some(a) = &mut aloud {
        a.wait();
        trace::mark("screen reader connected");
    }
    // From here on the picker only uses what it already has: open
    // descriptors (display, D-Bus socket, log file) and fork/exec of paths
    // found at start-up. A sandbox (pledge and unveil, Landlock and seccomp)
    // could take everything else away at this point; tests/gui.rs checks
    // with strace that nothing after this mark opens files or sockets.
    trace::mark("ready");

    if let Some(mut reader) = reader {
        let mut reading = backend == Backend::X11;
        let shown = Instant::now();
        while win.shown() && result.borrow().is_none() {
            // Whether the links to open have changed, or only what's said
            // about the other clipboard.
            let (mut links, mut news) = (switched.take(), false);
            if read.take() || (!reading && has_focus.get()) {
                reading = true;
                reader.read();
                state.borrow_mut().hear_all(&clipboard::READING);
                links = true;
            }
            while let Some((s, answer)) = reader.poll() {
                let held = Held::from(answer);
                trace::mark(&format!("{s:?}: {}", held.kind()));
                if state.borrow_mut().hear(s, held) {
                    links = true;
                } else {
                    news = true;
                }
            }
            if !reading && shown.elapsed() > FOCUS_PATIENCE {
                news = state.borrow_mut().hear_all(&clipboard::UNREAD);
            }
            if links {
                let asked = Asked::new(state.borrow().source_links(), a.cfg);
                let rows = build_rows(a, &pal, asked.dec.choices.as_deref(), icons);
                state.borrow_mut().load(&asked, rows);
            } else if news {
                state.borrow_mut().compose();
            }
            if links || news {
                let size = state.borrow().size();
                fit(&mut win, size, bottom);
                win.redraw();
            }
            let wait = if reader.busy() {
                CLIPBOARD_POLL
            } else if reading {
                1e20 // FLTK's "for ever"
            } else {
                FOCUS_POLL
            };
            if let Some(a) = &mut aloud {
                a.keep_up(&state, has_focus.get(), &asked_aloud);
            }
            if app::wait_for(wait).is_err() {
                break;
            }
        }
    } else {
        while win.shown() && result.borrow().is_none() {
            if let Some(a) = &mut aloud {
                a.keep_up(&state, has_focus.get(), &asked_aloud);
            }
            if !app::wait() {
                break;
            }
        }
    }
    let mut end = result.borrow_mut().take().unwrap_or(End::Cancelled);
    if let End::Picked(p) = &mut end
        && win.shown()
    {
        p.handover = Some(Handover(win));
    }
    Ok(end)
}

/// Prints what `summary` makes of the English text, and shows what it makes of
/// the user's, with `detail`, in a dialog if there's a display. Links go in
/// `detail`: stderr often ends up in the journal.
pub fn gui_error(t: &Text, summary: impl Fn(&Text) -> String, detail: &str) {
    eprintln!("browser-picker: {}", crate::quote::printable(&summary(&EN)));
    let mut text = summary(t);
    if !detail.is_empty() {
        text += &format!("\n\n{detail}");
    }
    if init_display().is_err() {
        return;
    }
    // FLTK's own way to translate a dialog's button, for which the crate has
    // no function.
    unsafe extern "C" {
        static mut fl_close: *const std::ffi::c_char;
    }
    let close = std::ffi::CString::new(t.close).unwrap_or_default();
    // SAFETY: FLTK's variable, only used from this thread. `into_raw` leaves
    // the text there for as long as FLTK may use it.
    unsafe { fl_close = close.into_raw() };
    fltk::dialog::message_title_default("browser-picker");
    fltk::dialog::alert_default(&text.replace('@', "@@"));
}
