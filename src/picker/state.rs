//! What the picker shows, and what each key and click does to it. Changes
//! go through here; `picker.rs` does what the returned `Outcome` says.
//!
//! There are two views in the one window: the browsers, and the clean-ups
//! for a link (Ctrl+I). Each is text, a list, and a hint, laid out afresh by
//! `compose` whenever something other than the selection changes.

use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;

use fltk::draw;
use fltk::enums::{Font, Key, Shortcut};

use super::PickerArgs;
use super::look::{Palette, col};
use super::rows::{self, FixRow, ROW_GAP, ROW_H, ROW_PITCH, Row};
use super::text::{BOLD, FONT, FONT_SIZE, MONO, MONO_SIZE, TextBlock, WRAP, hide_secrets, short, shown};
use crate::cleanup::{Cleaner, Found};
use crate::colour::{self, Rgb};

const PAD_X: i32 = 12; // window edge to content
const PAD_Y: i32 = 10;
/// The warning's frame stands this far outside its text.
const PANEL_X: i32 = 7;
const PANEL_Y: i32 = 6;

// Text the picker draws itself keeps to Latin-1 and a few common
// punctuation marks (see `fits_common_fonts`): the Xft build draws each
// string in one font, with no fallback, so a glyph the desktop's font
// lacks shows as a box. Ubuntu and Noto Sans have no arrows, for one.
const HINT: &str = "1–9 / letter: open  ·  Up/Down, Enter  ·  Ctrl+C: copy link  ·  Esc: cancel";
/// With a malformed link, when the usual keys only select.
const HINT_CONFIRM: &str = "1–9 / letter: select  ·  Ctrl+Enter: open  ·  Ctrl+C: copy link  ·  Esc: cancel";
const HINT_FIXES: &str = "1–9 or Space: tick  ·  Up/Down  ·  Ctrl+C: copy link  ·  Enter or Esc: back";
const HINT_SCROLL: &str = "\nPage Up/Down, Home/End: move through the list";
const HINT_HIDDEN: &str = "\nCtrl+L: show or hide the whole link";
const MATCHED_AS: &str = "-> ";
const WARNING: &str = "Warning: ";
const FIXED: &str = "Cleaned up: ";
const NO_LINK: &str = "(no link: just open the browser)";
const NO_BROWSERS: &str = "No browsers found. Check BROWSERS in src/browsers.rs.";
const COPIED_NOTE: &str = "Copied, but the clipboard only keeps it while this window is open (install wl-copy, xclip or xsel to fix).";
const NOT_OPENED: &str = "Not opened yet: clean it up, or press Ctrl+Enter to open it as it is.";
const CLEANED: &str = "This is the link cleaned up, as it will be opened.";
const AS_RECEIVED: &str = "This is the link as it arrived.";

/// Something to click that also has a key of its own, which its label gives.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    /// Between the link as received and cleaned up.
    Toggle,
    /// To the clean-ups.
    Look,
    /// Back to the browsers.
    Back,
    /// Open a malformed link in the selected browser regardless.
    OpenAsIs,
}

const CLEAN_UP: &str = "Clean up (Ctrl+K)";
const UNDO: &str = "Undo clean-up (Ctrl+K)";
const LOOK: &str = "Look closer (Ctrl+I)";
const OPTIONS: &str = "Clean-ups for this link (Ctrl+I)";
const OPEN_AS_IS: &str = "Open as it is (Ctrl+Enter)";
const BACK: &str = "Back to the browsers (Enter)";

#[derive(Clone)]
struct Button {
    action: Action,
    label: &'static str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// Text inside a button to its edge.
const BUTTON_PAD: (i32, i32) = (8, 4);
const BUTTON_GAP: i32 = 6;

impl Button {
    fn new(action: Action, label: &'static str, x: i32, y: i32) -> Self {
        draw::set_font(FONT, FONT_SIZE);
        Button {
            action,
            label,
            x,
            y,
            w: draw::width(label).ceil() as i32 + 2 * BUTTON_PAD.0,
            h: draw::height() + 2 * BUTTON_PAD.1,
        }
    }

    fn draw(&self, pal: &Palette) {
        draw::draw_rect_fill(self.x, self.y, self.w, self.h, col(pal.row));
        draw::set_draw_color(col(pal.text_grey));
        draw::draw_rect(self.x, self.y, self.w, self.h);
        draw::set_font(FONT, FONT_SIZE);
        draw::set_draw_color(col(colour::contrast(pal.row)));
        let base = self.y + BUTTON_PAD.1 + draw::height() - draw::descent();
        draw::draw_text(self.label, self.x + BUTTON_PAD.0, base);
    }

    fn hit(&self, (x, y): (i32, i32)) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

/// Text and buttons, placed from the top down.
#[derive(Default)]
struct Column {
    y: i32,
    texts: Vec<TextBlock>,
    buttons: Vec<Button>,
    /// The warning's frame: its top and height.
    panel: Option<(i32, i32)>,
}

impl Column {
    fn text(&mut self, text: &str, font: Font, size: i32, colour: Rgb) {
        let b = TextBlock::new(text, font, size, colour, self.y);
        self.y += b.height();
        self.texts.push(b);
    }

    /// Buttons in a line, going on to another past the text's width.
    fn row(&mut self, buttons: &[(Action, &'static str)]) {
        let mut x = PAD_X;
        let mut bottom = self.y;
        for &(action, label) in buttons {
            let mut b = Button::new(action, label, x, self.y);
            if x > PAD_X && b.x + b.w > PAD_X + WRAP {
                self.y = bottom + BUTTON_GAP;
                (b.x, b.y) = (PAD_X, self.y);
            }
            x = b.x + b.w + BUTTON_GAP;
            bottom = b.y + b.h;
            self.buttons.push(b);
        }
        self.y = bottom;
    }
}

/// The text that doesn't change while the picker is open.
pub struct Words {
    /// The first link as received; none if there's no link.
    first: Option<OsString>,
    /// Whether what's opened is what was received, not something inside it.
    opens_first: bool,
    more: String,
    /// The link inside a wrapper, if that's what rules saw.
    matched: Option<String>,
    reason: String,
    errors: Vec<String>,
}

impl Words {
    pub fn new(a: &PickerArgs) -> Self {
        let first = a.urls.first();
        Words {
            first: first.map(|u| u.given.clone()),
            opens_first: first.map(|u| &u.given) == a.open.first(),
            more: if a.urls.len() > 1 {
                format!("   (+{} more)", a.urls.len() - 1)
            } else {
                String::new()
            },
            matched: first
                .filter(|u| u.text != a.dec.match_url)
                .map(|_| a.dec.match_url.clone()),
            reason: a.dec.reason.clone(),
            errors: a.errors.to_vec(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum View {
    Browsers,
    CleanUps,
}

/// What the window should do about an event.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// Not for the picker: let FLTK have it.
    NotOurs,
    Nothing,
    Redraw,
    /// Take the new `size`, and redraw.
    Resize,
    /// Open the link in this row's browser.
    Open(usize),
    Copy,
    Cancel,
}

pub struct State {
    pal: Palette,
    words: Words,
    cleaner: Cleaner,
    rows: Vec<Row>,
    fixes: Vec<FixRow>,
    view: View,
    /// The selected row, in each view.
    sel: usize,
    fix_sel: usize,
    /// Whether links are shown whole.
    revealed: bool,
    /// Whether an ordinary key or click just now tried to open a malformed
    /// link.
    held_back: bool,
    copied: bool,
    /// Something was picked, and its browser is taking over.
    opening: bool,

    // From here on, set by `compose` and `layout`.
    above: Column,
    /// Some of a link is hidden, or would be.
    hides: bool,
    empty_note: Option<TextBlock>,
    foot: Option<Button>,
    hint: TextBlock,
    width: i32,
    height: i32,
    /// The list of rows: where it starts, how much of it shows, and how
    /// far it's scrolled. It scrolls when the window would be taller than
    /// `max_h`.
    list_top: i32,
    view_h: i32,
    scroll: i32,
    max_h: i32,
    last_pointer: Option<(i32, i32)>,
}

impl State {
    pub fn new(
        pal: Palette,
        words: Words,
        cleaner: Cleaner,
        rows: Vec<Row>,
        suggest: Option<&str>,
        max_h: i32,
    ) -> Self {
        let sel = suggest
            .and_then(|s| rows.iter().position(|r| r.id == s))
            .unwrap_or(0);
        let mut st = State {
            pal,
            words,
            cleaner,
            rows,
            fixes: Vec::new(),
            view: View::Browsers,
            sel,
            fix_sel: 0,
            revealed: false,
            held_back: false,
            copied: false,
            opening: false,
            above: Column::default(),
            hides: false,
            empty_note: None,
            foot: None,
            hint: TextBlock::new("", FONT, FONT_SIZE, pal.text_grey, 0),
            width: 0,
            height: 0,
            list_top: 0,
            view_h: 0,
            scroll: 0,
            max_h,
            last_pointer: None,
        };
        st.compose();
        st
    }

    pub fn size(&self) -> (i32, i32) {
        (self.width, self.height)
    }

    pub fn target(&self, row: usize) -> &str {
        &self.rows[row].id
    }

    /// The links with the user's clean-ups, if there are any.
    pub fn cleaned_links(&self) -> Option<Vec<OsString>> {
        self.cleaner.cleaned().then(|| self.cleaner.links().to_vec())
    }

    /// Shows that row `i` was picked, in place of the hint, so that nothing
    /// moves. Only Escape does anything after this.
    pub fn set_opening(&mut self, i: usize) {
        self.sel = i;
        self.opening = true;
        let text = opening_text(&self.rows[i].label);
        self.hint = TextBlock::new(&text, BOLD, FONT_SIZE, self.pal.text, self.hint.y);
    }

    pub fn opening(&self) -> bool {
        self.opening
    }

    /// Says that a copy will only last as long as the window.
    pub fn note_copied(&mut self) {
        self.copied = true;
        self.compose();
    }

    // ---- Laying it out ----

    /// Works out all the text and where everything goes.
    fn compose(&mut self) {
        let mut c = Column {
            y: PAD_Y,
            ..Column::default()
        };
        self.compose_links(&mut c);
        match self.view {
            View::Browsers => self.compose_browsers(&mut c),
            View::CleanUps => self.compose_clean_ups(&mut c),
        }
        self.list_top = c.y;
        self.above = c;
        self.empty_note = (self.view == View::Browsers && self.rows.is_empty())
            .then(|| TextBlock::new(NO_BROWSERS, FONT, FONT_SIZE, self.pal.error, 0));
        self.foot = (self.view == View::CleanUps).then(|| Button::new(Action::Back, BACK, PAD_X, 0));
        self.set_hint(false);
        self.height = self.layout();
        if self.scrolls() {
            self.set_hint(true);
            self.height = self.layout();
        }

        let widest_text = self
            .above
            .texts
            .iter()
            .chain(&self.empty_note)
            .chain([&self.hint])
            .map(TextBlock::width)
            .max();
        let widest_row = match self.view {
            View::Browsers => self.rows.iter().map(Row::natural_width).max(),
            View::CleanUps => self.fixes.iter().map(FixRow::natural_width).max(),
        };
        let buttons = self.above.buttons.iter().map(|b| b.x + b.w - PAD_X).max();
        let need = widest_text.max(widest_row).max(buttons).unwrap_or(WRAP) + 2 * PAD_X;
        // Never narrower than it was, so that it doesn't jump about.
        self.width = self.width.max(need);
    }

    /// Link lines start without their secrets (see `hide_secrets`); Ctrl+L
    /// shows them whole.
    fn compose_links(&mut self, c: &mut Column) {
        self.hides = false;
        let mut line = |before: &str, link: &[u8], after: &str, colour| {
            let hidden = hide_secrets(link);
            self.hides |= hidden.is_some();
            let link = hidden.filter(|_| !self.revealed).unwrap_or_else(|| link.to_vec());
            let text = short(&format!("{before}{}{after}", shown(&link)), 300);
            c.text(&text, MONO, MONO_SIZE, colour);
        };
        let w = &self.words;
        let Some(first) = &w.first else {
            c.text(NO_LINK, MONO, MONO_SIZE, self.pal.text);
            return;
        };
        let cleaned = self.cleaner.links().first().filter(|_| self.cleaner.cleaned());
        line("", cleaned.unwrap_or(first).as_bytes(), &w.more, self.pal.text);
        // Not beside the cleaned-up inside of the same wrapper.
        if let Some(m) = &w.matched
            && (cleaned.is_none() || w.opens_first)
        {
            line(MATCHED_AS, m.as_bytes(), "", self.pal.url_grey);
        }
    }

    fn compose_browsers(&self, c: &mut Column) {
        let pal = &self.pal;
        c.y += 2;
        c.text(&self.words.reason, FONT, FONT_SIZE, pal.text_grey);
        c.y += 6;
        for e in &self.words.errors {
            c.text(&format!("{WARNING}{e}"), FONT, FONT_SIZE, pal.error);
        }
        if self.cleaner.found().is_empty() {
            return;
        }
        let toggle = if self.cleaner.cleaned() {
            Some((Action::Toggle, UNDO))
        } else {
            self.cleaner.can_toggle().then_some((Action::Toggle, CLEAN_UP))
        };
        let bad = self.cleaner.needs_confirming();
        if bad {
            // Bold, framed and named a warning, so not by colour alone.
            c.y += PANEL_Y + 2;
            let top = c.y;
            c.text(
                &format!("{WARNING}this link has {}.", summaries(self.cleaner.left(), true)),
                BOLD,
                FONT_SIZE,
                pal.error,
            );
            if self.held_back {
                c.text(NOT_OPENED, BOLD, FONT_SIZE, pal.text);
            }
            c.y += 4;
            let as_is = Some((Action::OpenAsIs, OPEN_AS_IS));
            let all = [toggle, Some((Action::Look, LOOK)), as_is];
            c.row(&all.into_iter().flatten().collect::<Vec<_>>());
            c.panel = Some((top - PANEL_Y, c.y - top + 2 * PANEL_Y));
            c.y += PANEL_Y;
        } else if let Some(toggle) = toggle {
            if self.cleaner.cleaned() {
                c.text(CLEANED, FONT, FONT_SIZE, pal.text);
            } else {
                let what = summaries(self.cleaner.left(), false);
                c.text(&format!("This link has {what}."), FONT, FONT_SIZE, pal.text);
            }
            c.y += 4;
            c.row(&[toggle, (Action::Look, LOOK)]);
        } else {
            // Nothing wrong with it; there are only options.
            c.row(&[(Action::Look, OPTIONS)]);
        }
        c.y += 6;
    }

    fn compose_clean_ups(&mut self, c: &mut Column) {
        let pal = &self.pal;
        c.y += 2;
        let status = if self.cleaner.cleaned() {
            CLEANED
        } else {
            AS_RECEIVED
        };
        c.text(status, FONT, FONT_SIZE, pal.text_grey);
        for f in self.cleaner.found() {
            c.y += 6;
            if self.cleaner.left().iter().all(|l| l.problem != f.problem) {
                c.text(&format!("{FIXED}{}", f.summary()), FONT, FONT_SIZE, pal.text);
            } else if f.problem.serious() {
                c.text(&format!("{WARNING}{}", f.detail()), BOLD, FONT_SIZE, pal.error);
            } else {
                let mut detail = f.detail();
                detail[..1].make_ascii_uppercase();
                c.text(&detail, FONT, FONT_SIZE, pal.text);
            }
        }
        c.y += 6;
        self.fixes = self
            .cleaner
            .offered()
            .into_iter()
            .enumerate()
            .map(|(i, fix)| FixRow {
                number: rows::number(i),
                fix,
                ticked: self.cleaner.ticked(fix),
            })
            .collect();
    }

    fn set_hint(&mut self, scrolls: bool) {
        let keys = if self.copied {
            COPIED_NOTE
        } else {
            hint(self.view, self.cleaner.needs_confirming())
        };
        let scroll = if scrolls { HINT_SCROLL } else { "" };
        let hidden = if self.hides { HINT_HIDDEN } else { "" };
        let text = format!("{keys}{scroll}{hidden}");
        self.hint = TextBlock::new(&text, FONT, FONT_SIZE, self.pal.text_grey, 0);
    }

    /// Places the list and what's below it, showing only as many rows as
    /// fit in `max_h`. Returns the window height.
    fn layout(&mut self) -> i32 {
        let full = self.count() as i32 * ROW_PITCH;
        let note_h = self.empty_note.as_ref().map_or(0, |b| 12 + b.height());
        let foot_h = self.foot.as_ref().map_or(0, |b| 6 + b.h);
        let room = self.max_h - self.list_top - note_h - foot_h - 8 - self.hint.height() - PAD_Y;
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
        if let Some(b) = &mut self.foot {
            b.y = y + 6;
            y += foot_h;
        }
        y += 8;
        self.hint.y = y;
        y + self.hint.height() + PAD_Y
    }

    // ---- The list ----

    /// How many rows the list has in this view.
    fn count(&self) -> usize {
        match self.view {
            View::Browsers => self.rows.len(),
            View::CleanUps => self.fixes.len(),
        }
    }

    fn selected(&mut self) -> &mut usize {
        match self.view {
            View::Browsers => &mut self.sel,
            View::CleanUps => &mut self.fix_sel,
        }
    }

    fn select(&mut self, i: usize) -> Outcome {
        *self.selected() = i;
        self.keep_selection_visible();
        Outcome::Redraw
    }

    fn scrolls(&self) -> bool {
        self.view_h < self.count() as i32 * ROW_PITCH
    }

    fn scroll_to(&mut self, scroll: i32) {
        let max = (self.count() as i32 * ROW_PITCH - self.view_h).max(0);
        self.scroll = scroll.clamp(0, max);
    }

    fn keep_selection_visible(&mut self) {
        let top = *self.selected() as i32 * ROW_PITCH;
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

    fn row_at(&self, (x, y): (i32, i32)) -> Option<usize> {
        if x < PAD_X || x >= self.width - PAD_X || y < self.list_top || y >= self.list_top + self.view_h {
            return None;
        }
        let off = y - self.list_top + self.scroll;
        let i = (off / ROW_PITCH) as usize;
        let within = off % ROW_PITCH;
        (i < self.count() && (ROW_GAP..ROW_GAP + ROW_H).contains(&within)).then_some(i)
    }

    // ---- Doing things ----

    fn recompose(&mut self) -> Outcome {
        self.compose();
        Outcome::Resize
    }

    fn show(&mut self, view: View) -> Outcome {
        self.view = view;
        self.held_back = false;
        self.recompose()
    }

    /// Opens row `i`, unless the link is malformed: then that takes
    /// Ctrl+Enter or its button, and this only selects the row and says so.
    fn choose(&mut self, i: usize) -> Outcome {
        if !self.cleaner.needs_confirming() {
            return Outcome::Open(i);
        }
        self.sel = i;
        self.held_back = true;
        self.recompose()
    }

    /// What a key or click on row `i` does.
    fn activate(&mut self, i: usize) -> Outcome {
        match self.view {
            View::Browsers => self.choose(i),
            View::CleanUps => {
                self.fix_sel = i;
                self.cleaner.flip(self.fixes[i].fix);
                self.recompose()
            }
        }
    }

    fn act(&mut self, action: Action) -> Outcome {
        match action {
            Action::Toggle if self.cleaner.can_toggle() => {
                self.cleaner.toggle();
                self.held_back = false;
                self.recompose()
            }
            Action::Look if !self.cleaner.found().is_empty() => self.show(View::CleanUps),
            Action::Back => self.show(View::Browsers),
            Action::OpenAsIs if !self.rows.is_empty() => Outcome::Open(self.sel),
            _ => Outcome::Nothing,
        }
    }

    pub fn key(&mut self, key: Key, mods: Shortcut, text: &str) -> Outcome {
        if self.opening {
            return if key == Key::Escape {
                Outcome::Cancel
            } else {
                Outcome::Nothing
            };
        }
        let ctrl = mods.contains(Shortcut::Ctrl);
        let is = |c: char| key == Key::from_char(c);
        let browsers = self.view == View::Browsers;
        if ctrl && is('c') {
            return Outcome::Copy;
        }
        if ctrl && is('l') {
            if !self.hides {
                return Outcome::Nothing;
            }
            self.revealed = !self.revealed;
            return self.recompose();
        }
        if ctrl && is('k') {
            return self.act(Action::Toggle);
        }
        if ctrl && is('i') {
            return self.act(if browsers { Action::Look } else { Action::Back });
        }

        let enter = key == Key::Enter || key == Key::KPEnter;
        if key == Key::Escape && browsers {
            return Outcome::Cancel;
        }
        if !browsers && (enter || key == Key::Escape) {
            return self.act(Action::Back);
        }
        let n = self.count();
        if n == 0 {
            return Outcome::Nothing;
        }
        if enter {
            return if ctrl {
                self.act(Action::OpenAsIs)
            } else {
                self.choose(self.sel)
            };
        }
        // Up and Down wrap round; the page keys stop at the ends.
        let at = *self.selected();
        let back = key == Key::Up || (key == Key::Tab && mods.contains(Shortcut::Shift));
        if back {
            return self.select((at + n - 1) % n);
        } else if key == Key::Down || key == Key::Tab {
            return self.select((at + 1) % n);
        } else if key == Key::PageDown {
            return self.select((at + self.page()).min(n - 1));
        } else if key == Key::PageUp {
            return self.select(at.saturating_sub(self.page()));
        } else if key == Key::Home {
            return self.select(0);
        } else if key == Key::End {
            return self.select(n - 1);
        }

        if ctrl || mods.contains(Shortcut::Alt) || mods.contains(Shortcut::Meta) {
            return Outcome::NotOurs;
        }
        let mut cs = text.chars();
        let (Some(c), None) = (cs.next(), cs.next()) else {
            return Outcome::NotOurs;
        };
        let digit = c.to_digit(10).filter(|d| (1..=9).contains(d));
        let row = match digit {
            Some(d) => Some(d as usize - 1).filter(|&i| i < n),
            None if !browsers => (c == ' ').then_some(at),
            // The last, if two rows have the same letter.
            None => {
                let c = c.to_lowercase().to_string();
                self.rows.iter().rposition(|r| r.key.as_ref() == Some(&c))
            }
        };
        row.map_or(Outcome::NotOurs, |i| self.activate(i))
    }

    pub fn click(&mut self, at: (i32, i32)) -> Outcome {
        if self.opening {
            return Outcome::Nothing;
        }
        let button = self.above.buttons.iter().chain(&self.foot).find(|b| b.hit(at));
        if let Some(action) = button.map(|b| b.action) {
            return self.act(action);
        }
        // The warning itself leads to what it's about.
        if self.above.panel.is_some_and(|(y, h)| (y..y + h).contains(&at.1)) {
            return self.act(Action::Look);
        }
        self.row_at(at).map_or(Outcome::Nothing, |i| self.activate(i))
    }

    /// The pointer is at `at` in the window, `root` on the screen.
    ///
    /// Selects on pointer *motion* only: the first position seen is where
    /// the pointer already was when the window opened, and must not replace
    /// the suggested target.
    pub fn pointer(&mut self, at: (i32, i32), root: (i32, i32)) -> Outcome {
        if self.opening {
            return Outcome::Nothing;
        }
        let last = self.last_pointer.replace(root);
        if last.is_some_and(|l| l != root)
            && let Some(i) = self.row_at(at)
            && i != *self.selected()
        {
            return self.select(i);
        }
        Outcome::Nothing
    }

    pub fn wheel(&mut self, rows: i32) -> Outcome {
        if self.opening || !self.scrolls() {
            return Outcome::Nothing;
        }
        self.scroll_to(self.scroll + rows * ROW_PITCH);
        Outcome::Redraw
    }

    // ---- Drawing ----

    pub fn draw(&self, w: i32, h: i32) {
        let pal = &self.pal;
        draw::draw_rect_fill(0, 0, w, h, col(pal.window));
        if let Some((y, h)) = self.above.panel {
            draw::set_draw_color(col(pal.error));
            for i in 0..2 {
                let x = PAD_X - PANEL_X + i;
                draw::draw_rect(x, y + i, self.width - 2 * x, h - 2 * i);
            }
        }
        for b in &self.above.texts {
            b.draw(PAD_X);
        }
        for b in self.above.buttons.iter().chain(&self.foot) {
            b.draw(pal);
        }

        draw::push_clip(0, self.list_top, w, self.view_h);
        let bar_w = self.width - 2 * PAD_X;
        for i in 0..self.count() {
            let y = self.row_y(i);
            if y + ROW_H > self.list_top && y < self.list_top + self.view_h {
                match self.view {
                    View::Browsers => self.rows[i].draw(PAD_X, y, bar_w, i == self.sel, pal),
                    View::CleanUps => self.fixes[i].draw(PAD_X, y, bar_w, i == self.fix_sel, pal),
                }
            }
        }
        draw::pop_clip();
        if self.scrolls() {
            // A plain scroll bar in the right margin, to show where the
            // view is in the list.
            let full = self.count() as i32 * ROW_PITCH;
            let x = self.width - PAD_X + 4;
            draw::draw_rect_fill(x, self.list_top, 4, self.view_h, col(pal.row));
            let thumb_y = self.list_top + self.view_h * self.scroll / full;
            let thumb_h = (self.view_h * self.view_h / full).max(8);
            draw::draw_rect_fill(x, thumb_y, 4, thumb_h, col(pal.text_grey));
        }
        if let Some(b) = &self.empty_note {
            b.draw(PAD_X);
        }
        self.hint.draw(PAD_X);
    }
}

fn opening_text(label: &str) -> String {
    format!("Opening in {label}…")
}

/// What the keys do now.
fn hint(view: View, needs_confirming: bool) -> &'static str {
    match view {
        View::Browsers if needs_confirming => HINT_CONFIRM,
        View::Browsers => HINT,
        View::CleanUps => HINT_FIXES,
    }
}

/// The problems in words, the serious ones or the others that are worth a
/// clean-up: "a, b and c".
fn summaries(found: &[Found], serious: bool) -> String {
    let all: Vec<String> = found
        .iter()
        .filter(|f| f.problem.serious() == serious && f.problem.recommended())
        .map(Found::summary)
        .collect();
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => all.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::Fix;

    /// Every one of these is in Ubuntu, Noto Sans, Cantarell, DejaVu Sans,
    /// Liberation Sans and Inter, and their mono faces. Arrows (↑↓→) and
    /// ⚠ aren't: the Xft build has no fallback font, so they drew as boxes.
    fn fits_common_fonts(s: &str) -> bool {
        s.chars().all(|c| c <= '\u{ff}' || "–—…".contains(c))
    }

    #[test]
    fn the_hint_offers_to_open_only_when_the_keys_do() {
        assert!(hint(View::Browsers, false).starts_with("1–9 / letter: open"));
        let confirm = hint(View::Browsers, true);
        assert!(confirm.contains("letter: select") && confirm.contains("Ctrl+Enter: open"));
        assert!(!confirm.contains(", Enter"));
        assert_eq!(hint(View::CleanUps, true), HINT_FIXES);
    }

    #[test]
    fn picker_text_avoids_glyphs_common_fonts_lack() {
        for s in [
            HINT,
            HINT_CONFIRM,
            HINT_FIXES,
            HINT_SCROLL,
            HINT_HIDDEN,
            COPIED_NOTE,
            MATCHED_AS,
            WARNING,
            FIXED,
            NO_BROWSERS,
            NO_LINK,
            NOT_OPENED,
            CLEANED,
            AS_RECEIVED,
            CLEAN_UP,
            UNDO,
            LOOK,
            OPTIONS,
            OPEN_AS_IS,
            BACK,
            &opening_text("Work"),
        ] {
            assert!(fits_common_fonts(s), "{s:?} has a glyph that common fonts lack");
        }
        assert!(!fits_common_fonts("↑↓ Enter"));

        // What's said about a link with everything wrong with it.
        let link = b" https://example.org/\xe9\n \x01\t\xe2\x80\xae\xc2\xad?utm_id=1&fbclid=2".to_vec();
        let c = Cleaner::new(vec![std::os::unix::ffi::OsStringExt::from_vec(link)]);
        assert_eq!(c.found().len(), 7);
        for f in c.found() {
            assert!(fits_common_fonts(&f.detail()), "{}", f.detail());
        }
        for f in c.offered() {
            assert!(fits_common_fonts(Fix::label(f)));
        }
        assert_eq!(
            summaries(c.found(), true),
            "malformed UTF-8 in 1 place, 1 line break with spaces beside it, 1 control character and 2 invisible characters"
        );
        assert_eq!(
            summaries(c.found(), false),
            "1 line break or tab inside it and spaces or the like at the start"
        );
    }
}
