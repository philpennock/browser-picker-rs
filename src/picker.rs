//! The picker window. The only module that touches FLTK; nothing else loads
//! the GUI, so rule-matched links, `--list` and `--explain` never open a
//! display connection.
//!
//! The whole window is one custom-drawn widget: text lines, then one
//! coloured bar per target, then a hint. `state` holds what it shows and
//! what each key and click does; this file sets it up and runs it.

mod display;
mod icons;
mod look;
mod rows;
mod state;
mod text;
mod wl;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString, c_ulong};
use std::os::unix::ffi::OsStrExt;
use std::process::Child;
use std::rc::Rc;
use std::time::{Duration, Instant};

use fltk::app;
use fltk::enums::Event;
use fltk::image::SharedImage;
use fltk::prelude::*;
use fltk::window::Window;

use crate::cleanup::Cleaner;
use crate::colour;
use crate::config::Config;
use crate::discover::Targets;
use crate::launch::{ClipboardTool, TokenEnv, clipboard_tools, copy_external};
use crate::matching::{Decision, Received};
use crate::order::{picker_order, style_for};
use crate::trace;
use display::{Backend, FOCUS_TRIES, init_display, x11_raise_and_focus, x11_set_on_top};
use icons::load_icon;
use look::{
    Knobs, Palette, apply_text_scale, ask_desktop, choose_palette, choose_palette_from, col, desktop_answer,
    row_fg,
};
use rows::Row;
use state::{Outcome, State, Words};
use wl::Wl;
#[cfg(feature = "wayland")]
use wl::wayland_activation;

/// Kept free below the screen's work area for the window's title bar.
const TITLE_ROOM: i32 = 48;

pub struct PickerArgs<'a> {
    pub urls: &'a [Received],
    /// What each of `urls` opens as: itself, unless the config unwraps it.
    pub open: &'a [OsString],
    pub targets: &'a Targets,
    pub cfg: &'a Config,
    pub dec: &'a Decision,
    pub errors: &'a [String],
}

/// The picked target, and what to tell its browser about activation.
pub struct Picked {
    pub id: String,
    pub token: TokenEnv,
    /// The links as the user had them cleaned up, if they did.
    pub cleaned: Option<Vec<OsString>>,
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
    /// Waits for `browser`, just started, to take over. The window's own
    /// handler hides it when it loses the focus, or on Escape.
    pub fn wait(self, mut browser: Child) {
        let started = Instant::now();
        let mut ended = None;
        while self.0.shown() && started.elapsed() < HANDOVER_LIMIT {
            if ended.is_none() && !matches!(browser.try_wait(), Ok(None)) {
                ended = Some(Instant::now());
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

/// One row per target, in order, with the styles from the config.
fn build_rows(a: &PickerArgs, pal: &Palette) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut icon_cache: HashMap<String, Option<SharedImage>> = HashMap::new();
    for tid in picker_order(a.cfg, a.targets, a.dec.choices.as_deref()) {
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

/// Gives the window the size the state asks for, which can draw it at once:
/// don't hold the state borrowed. On X11 it also moves up if it
/// would now reach below the work area (`bottom`); under Wayland that's the
/// compositor's business.
fn fit(win: &mut Window, (w, h): (i32, i32), bottom: Option<i32>) {
    let y = bottom.map_or(win.y(), |b| win.y().min((b - h).max(0)));
    win.resize(win.x(), y, w, h);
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

    let rows = build_rows(a, &pal);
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

    let state = State::new(
        pal,
        Words::new(a),
        Cleaner::new(a.open.to_vec()),
        rows,
        a.dec.suggest.as_deref(),
        max_h,
    );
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

    let mut win = Window::new(x, y, width, height, "Open link with…");
    win.set_xclass("browser-picker");
    win.set_color(col(pal.window));
    win.make_resizable(false);
    win.end();

    {
        let state = state.clone();
        win.draw(move |w| state.borrow().draw(w.w(), w.h()));
    }

    let result: Rc<RefCell<Option<Picked>>> = Rc::default();
    let given: Vec<OsString> = a.urls.iter().map(|u| u.given.clone()).collect();
    let wl = Rc::new(RefCell::new(Wl::default()));
    let clipboard: Rc<RefCell<Vec<ClipboardTool>>> = Rc::default();
    {
        let state = state.clone();
        let result = result.clone();
        let wl = wl.clone();
        let clipboard = clipboard.clone();
        win.handle(move |w, ev| {
            #[cfg(feature = "wayland")]
            if let Some(a) = wl.borrow().activation {
                a.pump();
            }
            let mut st = state.borrow_mut();
            let outcome = match ev {
                Event::Unfocus if st.opening() => Outcome::Cancel,
                Event::Focus | Event::Unfocus => Outcome::Nothing,
                Event::KeyDown | Event::Shortcut => {
                    st.key(app::event_key(), app::event_state(), &app::event_text())
                }
                Event::Enter | Event::Move | Event::Drag => {
                    st.pointer(app::event_coords(), (app::event_x_root(), app::event_y_root()))
                }
                Event::MouseWheel => st.wheel(app::event_dy_value()),
                Event::Push if app::event_mouse_button() == app::MouseButton::Left => {
                    st.click(app::event_coords())
                }
                Event::Push => Outcome::Nothing,
                _ => Outcome::NotOurs,
            };
            match outcome {
                Outcome::NotOurs => return false,
                Outcome::Nothing => {}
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
                    *result.borrow_mut() = Some(Picked {
                        id: st.target(i).to_string(),
                        token,
                        cleaned: st.cleaned_links(),
                        handover: None,
                    });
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
                    let text = st
                        .cleaned_links()
                        .unwrap_or_else(|| given.clone())
                        .join(OsStr::new("\n"));
                    if text.is_empty() {
                        return true;
                    }
                    if copy_external(&clipboard.borrow(), text.as_bytes()) {
                        drop(st);
                        w.hide();
                    } else {
                        app::copy(&text.to_string_lossy());
                        st.note_copied();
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

    while win.shown() && result.borrow().is_none() && app::wait() {}
    let mut picked = result.borrow_mut().take();
    if let Some(p) = &mut picked
        && win.shown()
    {
        p.handover = Some(Handover(win));
    }
    Ok(picked)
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
