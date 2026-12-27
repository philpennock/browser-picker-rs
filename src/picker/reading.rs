//! Reads the clipboards for `--explain`, without showing the picker.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use fltk::app;
use fltk::enums::Event;
use fltk::prelude::*;
use fltk::window::Window;

use super::column::{PAD_X, PAD_Y};
use super::display::Backend;
use super::look::{Palette, col};
use super::text::{FONT, FONT_SIZE, TextBlock};
use super::{CLIPBOARD_POLL, FOCUS_PATIENCE, FOCUS_POLL, Kept, clipboards, set_up};
use crate::clipboard::Held;
use crate::config::Config;
use crate::lang::{Text, Why};
use crate::launch::CLIPBOARD_APP_ID;
use crate::trace;

/// Returns what each clipboard holds, in the order of
/// `clipboard::Selection::BOTH`. Under Wayland this briefly opens a window,
/// because only the program with the focus is told what's on the clipboard.
pub fn read_clipboards(cfg: &Config, text: &'static Text) -> Result<[Held; 2], String> {
    let (backend, pal) = set_up(cfg, &mut Kept::default())?;
    let mut reader = clipboards(backend)?;
    let mut window = None;
    if backend == Backend::Wayland {
        window = Some(focused_window(&pal, text)?);
    }
    trace::mark("ready");
    reader.read();
    let mut found = [Held::Not(Why::NoAnswer), Held::Not(Why::NoAnswer)];
    loop {
        while let Some((s, answer)) = reader.poll() {
            found[s as usize] = Held::from(answer);
        }
        if !reader.busy() {
            break;
        }
        // On X11 this only sleeps: the reader has a connection of its own.
        app::wait_for(CLIPBOARD_POLL).map_err(|e| e.to_string())?;
    }
    if let Some(mut w) = window {
        w.hide();
        app::flush();
    }
    Ok(found)
}

/// Opens a small window that says it's reading the clipboard, and returns it
/// once it has the focus. Fails if the user closes it first.
fn focused_window(pal: &Palette, text: &'static Text) -> Result<Window, String> {
    let says = |why| {
        let line = format!("{}{}{}", text.clipboard, text.colon, (text.why)(why));
        TextBlock::new(&line, FONT, FONT_SIZE, pal.text, PAD_Y)
    };
    let (reading, unread) = (says(Why::Reading), says(Why::Unread));
    let width = reading.width().max(unread.width()) + 2 * PAD_X;
    let height = reading.height().max(unread.height()) + 2 * PAD_Y;

    let mut win = Window::new(0, 0, width, height, "browser-picker");
    win.set_xclass(CLIPBOARD_APP_ID);
    win.set_color(col(pal.window));
    win.make_resizable(false);
    win.end();
    let late: Rc<Cell<bool>> = Rc::default();
    win.draw({
        let late = late.clone();
        move |_| if late.get() { &unread } else { &reading }.draw(PAD_X)
    });
    let has_focus: Rc<Cell<bool>> = Rc::default();
    win.handle({
        let has_focus = has_focus.clone();
        move |_, ev| {
            if ev == Event::Focus {
                has_focus.set(true);
            }
            ev == Event::Focus
        }
    });
    win.set_callback(|w| w.hide()); // close button, or Escape
    win.show();

    let shown = Instant::now();
    while !has_focus.get() {
        if !win.shown() {
            return Err("its window was closed".into());
        }
        if !late.get() && shown.elapsed() > FOCUS_PATIENCE {
            late.set(true);
            win.redraw();
        }
        app::wait_for(FOCUS_POLL).map_err(|e| e.to_string())?;
    }
    Ok(win)
}
