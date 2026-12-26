//! What the picker shows, and what each key and click does to it. Changes
//! go through here; `picker.rs` does what the returned `Outcome` says.
//!
//! There are two views in the one window: the browsers, and the clean-ups
//! for a link (`Command::LookCloser`). Each is text, a list, and a hint, laid out afresh by
//! `compose` whenever something other than the selection changes.

use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;

use fltk::draw;
use fltk::enums::{Font, Key, Shortcut};

use super::keyboard::Press;
use super::look::{Palette, col};
use super::rows::{self, FixRow, ROW_GAP, ROW_H, ROW_PITCH, Row};
use super::text::{BOLD, FONT, FONT_SIZE, MONO, MONO_SIZE, TextBlock, WRAP, hide_secrets, short, shown};
use crate::asked::Asked;
use crate::cleanup::{Cleaner, Found};
use crate::clipboard::{self, Held, Selection};
use crate::colour::{self, Rgb};
use crate::keys::{Command, Keys};
use crate::matching::Received;

const PAD_X: i32 = 12; // window edge to content
const PAD_Y: i32 = 10;
/// The warning's frame stands this far outside its text.
const PANEL_X: i32 = 7;
const PANEL_Y: i32 = 6;

// Text the picker draws itself keeps to Latin-1 and a few common
// punctuation marks (see `fits_common_fonts`): the Xft build draws each
// string in one font, with no fallback, so a glyph the desktop's font
// lacks shows as a box. Ubuntu and Noto Sans have no arrows, for one.
const HINT_SCROLL: &str = "\nPage Up/Down, Home/End: move through the list";
/// Between two keys in the hint.
const DOT: &str = "  ·  ";
const MATCHED_AS: &str = "-> ";
const WARNING: &str = "Warning: ";
const FIXED: &str = "Cleaned up: ";
const NO_LINK: &str = "(no link: just open the browser)";
const NO_BROWSERS: &str = "No browsers found. Check BROWSERS in src/browsers.rs.";
const CLEANED: &str = "This is the link cleaned up, as it will be opened.";
const ADDED: &str = "https:// was added: the copied text has none.";
const NOTHING_HERE: &str = "There's no link here, but the other has one.";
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
    /// To the other of the desktop's two clipboards.
    Switch,
}

const CLEAN_UP: &str = "Clean up";
const UNDO: &str = "Undo clean-up";
const LOOK: &str = "Look closer";
const OPTIONS: &str = "Clean-ups for this link";
const OPEN_AS_IS: &str = "Open as it is";
const USE_CLIPBOARD: &str = "Use the clipboard instead";
const USE_PRIMARY: &str = "Use the primary selection instead";
const BACK: &str = "Back to the browsers";

impl Action {
    /// The command whose key does the same.
    fn command(self) -> Command {
        match self {
            Action::Toggle => Command::CleanUp,
            Action::Look => Command::LookCloser,
            Action::Back => Command::Open,
            Action::OpenAsIs => Command::OpenAsIs,
            Action::Switch => Command::SwitchClipboard,
        }
    }
}

/// Said in place of the keys, after a copy.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Note {
    NotCopied,
    /// It's on the clipboard already.
    Already,
}

/// What the picker says that names a key. Any key but the fixed ones may
/// have been taken away, so each of these also has to make sense without.
struct Says<'a>(&'a Keys);

impl Says<'_> {
    /// `text`, and then the key in brackets.
    fn label(&self, text: &str, cmd: Command) -> String {
        match self.0.name(cmd) {
            Some(k) => format!("{text} ({k})"),
            None => text.into(),
        }
    }

    /// `"Ctrl+C: copy link"`.
    fn does(&self, cmd: Command, what: &str) -> Option<String> {
        Some(format!("{}: {what}", self.0.name(cmd)?))
    }

    /// A key that has a name whatever the config says.
    fn fixed(&self, cmd: Command) -> String {
        self.0.name(cmd).unwrap_or_default()
    }

    fn note(&self, n: Note) -> String {
        match (n, self.0.name(Command::Copy)) {
            (Note::Already, _) => "Nothing to copy: that link is on the clipboard already.".into(),
            (Note::NotCopied, Some(k)) => format!("Not copied: the desktop refused. Try {k} again."),
            (Note::NotCopied, None) => "Not copied: the desktop refused.".into(),
        }
    }

    fn not_opened(&self) -> String {
        match self.0.name(Command::OpenAsIs) {
            Some(k) => format!("Not opened yet: clean it up, or press {k} to open it as it is."),
            None => "Not opened yet: clean it up, or use the button to open it as it is.".into(),
        }
    }

    fn not_openable(&self) -> String {
        self.label("Not opened: it needs https:// in front", Command::CleanUp) + "."
    }

    fn nothing(&self) -> String {
        match self.0.name(Command::ReadClipboard) {
            Some(k) => format!("Nothing to open yet. Copy a link, come back here and press {k}."),
            None => "Nothing to open. Copy a link, then start this again.".into(),
        }
    }

    fn cancel(&self) -> String {
        format!("{}: cancel", self.fixed(Command::Cancel))
    }

    /// What the keys do now, with `copy` for the key that copies.
    fn hint(&self, view: View, cleaner: &Cleaner, copy: Option<String>) -> String {
        let moves = format!("{}/{}", self.fixed(Command::Up), self.fixed(Command::Down));
        let open = self.fixed(Command::Open);
        let (rows, keys, end) = match view {
            View::Browsers if !cleaner.openable() => {
                // It can't be opened as it is.
                ("1–9 / letter: select", Some(moves), self.cancel())
            }
            View::Browsers if cleaner.needs_confirming() => {
                // Malformed: the usual keys only select.
                let as_is = self.does(Command::OpenAsIs, "open");
                ("1–9 / letter: select", as_is, self.cancel())
            }
            View::Browsers => (
                "1–9 / letter: open",
                Some(format!("{moves}, {open}")),
                self.cancel(),
            ),
            View::CleanUps => (
                "1–9 or Space: tick",
                Some(moves),
                format!("{open} or {}: back", self.fixed(Command::Cancel)),
            ),
        };
        let all = [Some(rows.to_string()), keys, copy, Some(end)];
        all.into_iter().flatten().collect::<Vec<_>>().join(DOT)
    }
}

#[derive(Clone)]
struct Button {
    action: Action,
    label: String,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// Text inside a button to its edge.
const BUTTON_PAD: (i32, i32) = (8, 4);
const BUTTON_GAP: i32 = 6;

impl Button {
    fn new(action: Action, label: String, x: i32, y: i32) -> Self {
        draw::set_font(FONT, FONT_SIZE);
        Button {
            action,
            w: draw::width(&label).ceil() as i32 + 2 * BUTTON_PAD.0,
            h: draw::height() + 2 * BUTTON_PAD.1,
            label,
            x,
            y,
        }
    }

    fn draw(&self, pal: &Palette) {
        draw::draw_rect_fill(self.x, self.y, self.w, self.h, col(pal.row));
        draw::set_draw_color(col(pal.text_grey));
        draw::draw_rect(self.x, self.y, self.w, self.h);
        draw::set_font(FONT, FONT_SIZE);
        draw::set_draw_color(col(colour::contrast(pal.row)));
        let base = self.y + BUTTON_PAD.1 + draw::height() - draw::descent();
        draw::draw_text(&self.label, self.x + BUTTON_PAD.0, base);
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
    fn row(&mut self, says: &Says, buttons: &[(Action, &str)]) {
        let mut x = PAD_X;
        let mut bottom = self.y;
        for &(action, label) in buttons {
            let mut b = Button::new(action, says.label(label, action.command()), x, self.y);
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

/// The text about the links that clean-ups don't change.
struct Words {
    /// The links as received.
    given: Vec<OsString>,
    /// Whether what's opened is what was received, not something inside it.
    opens_first: bool,
    more: String,
    /// The link inside a wrapper, if that's what rules saw.
    matched: Option<String>,
    reason: String,
    errors: Vec<String>,
}

fn more(links: usize) -> String {
    if links > 1 {
        format!("   (+{} more)", links - 1)
    } else {
        String::new()
    }
}

impl Words {
    fn new(a: &Asked) -> Self {
        let first = a.urls.first();
        Words {
            given: a.urls.iter().map(|u| u.given.clone()).collect(),
            opens_first: first.map(|u| &u.given) == a.open.first(),
            more: more(a.urls.len()),
            matched: first
                .filter(|u| u.text != a.dec.match_url)
                .map(|_| a.dec.match_url.clone()),
            reason: a.dec.reason.clone(),
            errors: a.errors.clone(),
        }
    }
}

/// With `--from-clipboard`: what's in each clipboard, and which one the
/// links are from. It's only ever the user who goes from one to the other.
pub struct Sources {
    using: Selection,
    /// In the order of `Selection::BOTH`.
    held: [Held; 2],
}

impl Sources {
    pub fn new(using: Selection) -> Self {
        Sources {
            using,
            held: [clipboard::READING, clipboard::READING],
        }
    }

    fn held(&self, s: Selection) -> &Held {
        &self.held[s as usize]
    }

    /// Whether the clipboard we're not using has links.
    fn other_has_links(&self) -> bool {
        matches!(self.held(self.using.other()), Held::Links(_))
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
    /// Read the clipboards again.
    Read,
    /// The links are from the other clipboard now: `load` them.
    Switch,
    Copy,
    Cancel,
}

pub struct State {
    pal: Palette,
    keys: Keys,
    sources: Option<Sources>,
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
    note: Option<Note>,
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
    /// The key held down.
    held: Option<Key>,
}

impl State {
    pub fn new(
        pal: Palette,
        keys: Keys,
        asked: &Asked,
        sources: Option<Sources>,
        rows: Vec<Row>,
        max_h: i32,
    ) -> Self {
        let mut st = State {
            pal,
            keys,
            sources,
            words: Words::new(asked),
            cleaner: Cleaner::new(asked.open.clone()),
            rows: Vec::new(),
            fixes: Vec::new(),
            view: View::Browsers,
            sel: 0,
            fix_sel: 0,
            revealed: false,
            held_back: false,
            note: None,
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
            held: None,
        };
        st.load(asked, rows);
        st
    }

    /// Starts afresh with these links.
    pub fn load(&mut self, asked: &Asked, rows: Vec<Row>) {
        self.words = Words::new(asked);
        self.cleaner = Cleaner::new(asked.open.clone());
        self.sel = asked
            .dec
            .suggest
            .as_ref()
            .and_then(|s| rows.iter().position(|r| r.id == *s))
            .unwrap_or(0);
        self.rows = rows;
        self.view = View::Browsers;
        self.fix_sel = 0;
        self.scroll = 0;
        self.revealed = false;
        self.held_back = false;
        self.note = None;
        self.compose();
    }

    /// Notes what one clipboard holds. True if it's the one in use, so its
    /// links need a `load`; otherwise `compose` shows it.
    pub fn hear(&mut self, s: Selection, held: Held) -> bool {
        let Some(src) = &mut self.sources else {
            return false;
        };
        src.held[s as usize] = held;
        src.using == s
    }

    /// The same for both. True if that's news.
    pub fn hear_all(&mut self, held: &Held) -> bool {
        let Some(src) = &mut self.sources else {
            return false;
        };
        let news = src.held.iter().any(|h| h != held);
        src.held = [held.clone(), held.clone()];
        news
    }

    /// The links in the clipboard in use.
    pub fn source_links(&self) -> Vec<Received> {
        match self.sources.as_ref().map(|s| s.held(s.using)) {
            Some(Held::Links(l)) => l.clone(),
            _ => Vec::new(),
        }
    }

    pub fn size(&self) -> (i32, i32) {
        (self.width, self.height)
    }

    pub fn target(&self, row: usize) -> &str {
        &self.rows[row].id
    }

    /// The links to open, with any clean-ups.
    pub fn links(&self) -> &[OsString] {
        self.cleaner.links()
    }

    pub fn cleaned(&self) -> bool {
        self.cleaner.cleaned()
    }

    /// The links to copy: as received, or as cleaned up.
    pub fn to_copy(&self) -> &[OsString] {
        if self.cleaner.cleaned() {
            self.cleaner.links()
        } else {
            &self.words.given
        }
    }

    /// Whether we were to find a link in a clipboard, and there's none (yet).
    fn nothing(&self) -> bool {
        self.sources.is_some() && self.words.given.is_empty()
    }

    /// Whether a copy would only put back what's on the clipboard.
    fn copy_is_idle(&self) -> bool {
        let clipboard = |s: &Sources| s.using == Selection::Clipboard;
        self.sources.as_ref().is_some_and(clipboard) && !self.cleaner.cleaned()
    }

    /// Shows that row `i` was picked, in place of the hint, so that nothing
    /// moves. Only cancelling does anything after this.
    pub fn set_opening(&mut self, i: usize) {
        self.sel = i;
        self.opening = true;
        let text = opening_text(&self.rows[i].label);
        self.hint = TextBlock::new(&text, BOLD, FONT_SIZE, self.pal.text, self.hint.y);
    }

    pub fn opening(&self) -> bool {
        self.opening
    }

    /// Says that copying didn't work.
    pub fn note_not_copied(&mut self) {
        self.note = Some(Note::NotCopied);
        self.compose();
    }

    // ---- Laying it out ----

    /// Works out all the text and where everything goes.
    pub fn compose(&mut self) {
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
        self.foot = (self.view == View::CleanUps).then(|| {
            let label = Says(&self.keys).label(BACK, Action::Back.command());
            Button::new(Action::Back, label, PAD_X, 0)
        });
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

    /// Link lines start without their secrets (see `hide_secrets`);
    /// `Command::ShowLink` shows them whole.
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
        let mut before = String::new();
        if let Some(src) = &self.sources {
            before = format!("{}: ", src.using.label());
            if let Held::Not(why) = src.held(src.using) {
                line(&before, why.as_bytes(), "", self.pal.text);
            }
        }
        match w.given.first() {
            None if self.sources.is_none() => line("", NO_LINK.as_bytes(), "", self.pal.text),
            None => {}
            Some(first) => {
                let cleaned = self.cleaner.links().first().filter(|_| self.cleaner.cleaned());
                line(
                    &before,
                    cleaned.unwrap_or(first).as_bytes(),
                    &w.more,
                    self.pal.text,
                );
                // Not beside the cleaned-up inside of the same wrapper.
                if let Some(m) = &w.matched
                    && (cleaned.is_none() || w.opens_first)
                {
                    line(MATCHED_AS, m.as_bytes(), "", self.pal.url_grey);
                }
            }
        }
        if let Some(src) = &self.sources {
            let other = src.using.other();
            let text = match src.held(other) {
                Held::Not(why) => why.to_string(),
                Held::Links(l) => {
                    let link = l[0].given.as_bytes();
                    // One line of it, and never its secrets: it's not what's
                    // being asked about.
                    let link = hide_secrets(link).unwrap_or_else(|| link.to_vec());
                    short(&shown(&link), 44) + &more(l.len())
                }
            };
            c.text(
                &format!("{}: {text}", other.label()),
                MONO,
                MONO_SIZE,
                self.pal.url_grey,
            );
        }
    }

    fn compose_browsers(&self, c: &mut Column) {
        let pal = &self.pal;
        let says = Says(&self.keys);
        let nothing_yet = says.nothing();
        c.y += 2;
        let switch = self.sources.as_ref().filter(|s| s.other_has_links()).map(|s| {
            let label = match s.using.other() {
                Selection::Clipboard => USE_CLIPBOARD,
                Selection::Primary => USE_PRIMARY,
            };
            (Action::Switch, label)
        });
        let reason = match switch {
            _ if !self.nothing() => &self.words.reason,
            Some(_) => NOTHING_HERE,
            // For a few milliseconds, usually: no words to flash past.
            None if self
                .sources
                .as_ref()
                .is_some_and(|s| *s.held(s.using) == clipboard::READING) =>
            {
                " "
            }
            None => &nothing_yet,
        };
        if let Some(s) = switch.filter(|_| !self.nothing()) {
            c.y += 4;
            c.row(&says, &[s]);
            c.y += 6;
        }
        c.text(reason, FONT, FONT_SIZE, pal.text_grey);
        if let Some(s) = switch.filter(|_| self.nothing()) {
            c.y += 4;
            c.row(&says, &[s]);
        }
        c.y += 6;
        for e in &self.words.errors {
            c.text(&format!("{WARNING}{e}"), FONT, FONT_SIZE, pal.error);
        }
        if self.cleaner.found().is_empty() {
            return;
        }
        let toggle = if self.cleaner.toggles_off() {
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
                let why = if self.cleaner.openable() {
                    says.not_opened()
                } else {
                    says.not_openable()
                };
                c.text(&why, BOLD, FONT_SIZE, pal.text);
            }
            c.y += 4;
            let as_is = self.cleaner.openable().then_some((Action::OpenAsIs, OPEN_AS_IS));
            let all = [toggle, Some((Action::Look, LOOK)), as_is];
            c.row(&says, &all.into_iter().flatten().collect::<Vec<_>>());
            c.panel = Some((top - PANEL_Y, c.y - top + 2 * PANEL_Y));
            c.y += PANEL_Y;
        } else if let Some(toggle) = toggle {
            if self.cleaner.cleaned() {
                let what = if self.cleaner.only_scheme() {
                    ADDED
                } else {
                    CLEANED
                };
                c.text(what, FONT, FONT_SIZE, pal.text);
            } else {
                let what = summaries(self.cleaner.left(), false);
                c.text(&format!("This link has {what}."), FONT, FONT_SIZE, pal.text);
            }
            c.y += 4;
            c.row(&says, &[toggle, (Action::Look, LOOK)]);
        } else {
            // Nothing wrong with it; there are only options.
            c.row(&says, &[(Action::Look, OPTIONS)]);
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
        let says = Says(&self.keys);
        let copy = if self.nothing() || self.copy_is_idle() {
            None
        } else if self.sources.is_some() && self.cleaner.cleaned() {
            says.does(Command::Copy, "copy cleaned link")
        } else {
            says.does(Command::Copy, "copy link")
        };
        // With `sources`, reading and copying get a line of their own.
        let (copy, more) = match self.sources {
            None => (copy, None),
            Some(_) => {
                let read = says.does(Command::ReadClipboard, "read the clipboard again");
                (None, Some([copy, read]))
            }
        };
        let mut text = match self.note {
            Some(note) => says.note(note),
            None if self.nothing() => says.cancel(),
            None => says.hint(self.view, &self.cleaner, copy),
        };
        let more: Vec<String> = more.into_iter().flatten().flatten().collect();
        if !more.is_empty() {
            text += &format!("\n{}", more.join(DOT));
        }
        if scrolls {
            text += HINT_SCROLL;
        }
        if self.hides
            && let Some(show) = says.does(Command::ShowLink, "show or hide the whole link")
        {
            text += &format!("\n{show}");
        }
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
        if self.note == Some(Note::Already) {
            self.note = None;
        }
        self.compose();
        Outcome::Resize
    }

    fn show(&mut self, view: View) -> Outcome {
        self.view = view;
        self.held_back = false;
        self.recompose()
    }

    /// Opens row `i`, unless the link is malformed: then that takes
    /// `Command::OpenAsIs` or its button, and this only selects the row and says so.
    fn choose(&mut self, i: usize) -> Outcome {
        if self.nothing() {
            return Outcome::Nothing;
        }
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
            Action::OpenAsIs if !self.rows.is_empty() && !self.nothing() && self.cleaner.openable() => {
                Outcome::Open(self.sel)
            }
            Action::Switch => match &mut self.sources {
                Some(s) if s.other_has_links() => {
                    s.using = s.using.other();
                    Outcome::Switch
                }
                _ => Outcome::Nothing,
            },
            _ => Outcome::Nothing,
        }
    }

    /// A key went down, or repeats as it's held. Only moving repeats: after
    /// Ctrl+C, a C held longer than its Ctrl would open the browser whose
    /// letter that is.
    pub fn press(&mut self, p: &Press) -> Outcome {
        let again = self.held.replace(p.key) == Some(p.key);
        let moves = [Key::Up, Key::Down, Key::Tab, Key::PageUp, Key::PageDown].contains(&p.key)
            || matches!(self.command(p), Some(Command::Up | Command::Down));
        if again && !moves {
            return Outcome::Nothing;
        }
        self.key(p)
    }

    pub fn release(&mut self, key: Key) {
        if self.held == Some(key) {
            self.held = None;
        }
    }

    pub fn holding(&self, key: Key) -> bool {
        self.held == Some(key)
    }

    /// The command this key is for. By its place only if what it types does
    /// nothing here.
    fn command(&self, p: &Press) -> Option<Command> {
        let typed = p.chord().and_then(|c| self.keys.command(c));
        typed.or_else(|| {
            let c = p.chord_by_place()?;
            (c.ctrl || c.alt || self.row_typed(p).is_none())
                .then(|| self.keys.command(c))
                .flatten()
        })
    }

    /// The row whose number or letter this key types.
    fn row_typed(&self, p: &Press) -> Option<usize> {
        let mut cs = p.text.chars();
        let (Some(c), None) = (cs.next(), cs.next()) else {
            return None;
        };
        match c {
            '1'..='9' => Some(c as usize - '1' as usize).filter(|&i| i < self.count()),
            _ => self.row_lettered(c),
        }
    }

    fn row_lettered(&self, c: char) -> Option<usize> {
        if self.view != View::Browsers {
            return None;
        }
        let c = c.to_lowercase().to_string();
        // The last, if two rows have the same letter.
        self.rows.iter().rposition(|r| r.key.as_ref() == Some(&c))
    }

    pub fn key(&mut self, p: &Press) -> Outcome {
        let fixed = || match p.key {
            Key::Escape => Some(Command::Cancel),
            Key::Enter | Key::KPEnter => Some(Command::Open),
            Key::Up => Some(Command::Up),
            Key::Tab if p.holds(Shortcut::Shift) => Some(Command::Up),
            Key::Down | Key::Tab => Some(Command::Down),
            _ => None,
        };
        let command = self.command(p).or_else(fixed);
        if self.opening {
            return match command {
                Some(Command::Cancel) => Outcome::Cancel,
                _ => Outcome::Nothing,
            };
        }
        if let Some(c) = command {
            return self.run(c);
        }
        let n = self.count();
        if n == 0 {
            return Outcome::Nothing;
        }
        // Up and Down wrap round; these stop at the ends.
        let at = *self.selected();
        match p.key {
            Key::PageDown => return self.select((at + self.page()).min(n - 1)),
            Key::PageUp => return self.select(at.saturating_sub(self.page())),
            Key::Home => return self.select(0),
            Key::End => return self.select(n - 1),
            _ => {}
        }
        if [Shortcut::Ctrl, Shortcut::Alt, Shortcut::Meta]
            .iter()
            .any(|m| p.holds(*m))
        {
            return Outcome::NotOurs;
        }
        let row = self
            .row_typed(p)
            .or_else(|| (self.view == View::CleanUps && p.text == " ").then_some(at))
            .or_else(|| self.row_lettered(p.letter_by_place()?))
            .or_else(|| p.number_by_place().map(|d| d - 1).filter(|&i| i < n));
        row.map_or(Outcome::NotOurs, |i| self.activate(i))
    }

    fn run(&mut self, c: Command) -> Outcome {
        let browsers = self.view == View::Browsers;
        let n = self.count();
        match c {
            Command::Copy if self.nothing() => Outcome::Nothing,
            Command::Copy if self.copy_is_idle() => {
                self.note = Some(Note::Already);
                self.compose();
                Outcome::Resize
            }
            Command::Copy => Outcome::Copy,
            Command::ReadClipboard if self.sources.is_some() => Outcome::Read,
            Command::SwitchClipboard => self.act(Action::Switch),
            Command::ShowLink if self.hides => {
                self.revealed = !self.revealed;
                self.recompose()
            }
            Command::CleanUp => self.act(Action::Toggle),
            Command::LookCloser if browsers => self.act(Action::Look),
            Command::Cancel if browsers => Outcome::Cancel,
            Command::LookCloser | Command::Cancel => self.act(Action::Back),
            Command::Open | Command::OpenAsIs if !browsers => self.act(Action::Back),
            Command::OpenAsIs => self.act(Action::OpenAsIs),
            Command::Open if n > 0 => self.choose(self.sel),
            Command::Up if n > 0 => {
                let at = *self.selected();
                self.select((at + n - 1) % n)
            }
            Command::Down if n > 0 => {
                let at = *self.selected();
                self.select((at + 1) % n)
            }
            _ => Outcome::Nothing,
        }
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
        let cleaner = |l: &str| Cleaner::new(vec![l.into()]);
        let keys = Keys::default();
        let says = Says(&keys);
        let hint = |view, cleaner: &Cleaner| says.hint(view, cleaner, None);
        let sound = cleaner("https://example.org/");
        assert_eq!(
            says.hint(View::Browsers, &sound, says.does(Command::Copy, "copy link")),
            "1–9 / letter: open  ·  Up/Down, Enter  ·  Ctrl+C: copy link  ·  Esc: cancel"
        );
        let bad = cleaner("https://example.org/\u{1}a");
        let confirm = hint(View::Browsers, &bad);
        assert!(confirm.contains("letter: select") && confirm.contains("Ctrl+Enter: open"));
        assert!(!confirm.contains(", Enter"));
        let mut none = cleaner("example.org");
        assert!(hint(View::Browsers, &none).starts_with("1–9 / letter: open"));
        none.toggle();
        assert!(!hint(View::Browsers, &none).contains("open"));
        assert!(hint(View::CleanUps, &bad).ends_with("back"));
    }

    /// With every key taken away that can be, nothing names one or leaves a
    /// gap for it.
    #[test]
    fn what_it_says_follows_the_keys() {
        let keys = |toml: &str| {
            let mut errs = vec![];
            let table = toml.parse::<toml::Table>().unwrap();
            let k = Keys::from_config(&toml::Value::Table(table), &Default::default(), &mut errs);
            assert!(errs.is_empty(), "{errs:?}");
            k
        };
        let all = |k: &Keys| {
            let says = Says(k);
            let bad = Cleaner::new(vec!["https://example.org/\u{1}a".into()]);
            [
                says.hint(View::Browsers, &bad, says.does(Command::Copy, "copy link")),
                says.label(CLEAN_UP, Command::CleanUp),
                says.note(Note::NotCopied),
                says.not_opened(),
                says.not_openable(),
                says.nothing(),
            ]
        };
        let none = keys("copy = []\nclean_up = []\nopen_as_is = []\nread_clipboard = []");
        assert_eq!(
            all(&none),
            [
                "1–9 / letter: select  ·  Esc: cancel",
                "Clean up",
                "Not copied: the desktop refused.",
                "Not opened yet: clean it up, or use the button to open it as it is.",
                "Not opened: it needs https:// in front.",
                "Nothing to open. Copy a link, then start this again.",
            ]
        );
        let other = keys(
            "copy = 'ctrl+y'\nclean_up = 'f2'\nopen_as_is = 'alt+o'\nread_clipboard = 'f5'\ncancel = 'q'",
        );
        assert_eq!(
            all(&other),
            [
                "1–9 / letter: select  ·  Alt+O: open  ·  Ctrl+Y: copy link  ·  Q: cancel",
                "Clean up (F2)",
                "Not copied: the desktop refused. Try Ctrl+Y again.",
                "Not opened yet: clean it up, or press Alt+O to open it as it is.",
                "Not opened: it needs https:// in front (F2).",
                "Nothing to open yet. Copy a link, come back here and press F5.",
            ]
        );
        for s in all(&Keys::default())
            .iter()
            .chain(&all(&none))
            .chain(&all(&other))
        {
            assert!(fits_common_fonts(s), "{s:?} has a glyph that common fonts lack");
        }
    }

    #[test]
    fn picker_text_avoids_glyphs_common_fonts_lack() {
        for s in [
            HINT_SCROLL,
            ADDED,
            NOTHING_HERE,
            USE_CLIPBOARD,
            USE_PRIMARY,
            MATCHED_AS,
            WARNING,
            FIXED,
            NO_BROWSERS,
            NO_LINK,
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
