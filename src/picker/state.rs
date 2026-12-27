//! What the picker shows, and what each key and click does to it. Changes
//! go through here; `picker.rs` does what the returned `Outcome` says.
//!
//! There are two views in the one window: the browsers, and the clean-ups
//! for a link (`Command::LookCloser`). Each is text, a list, and a hint, laid out afresh by
//! `compose` whenever something other than the selection changes.

use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;

use accesskit::{
    Action as Ask, ActionRequest, Live, Node, NodeId, Role, Toggled, TreeId, TreeInfo, TreeUpdate,
};
use fltk::draw;
use fltk::enums::{Font, Key, Shortcut};

use super::keyboard::Press;
use super::look::{Palette, col};
use super::rows::{self, FixRow, ROW_GAP, ROW_H, ROW_PITCH, Row};
use super::text::{
    self, BOLD, FONT, FONT_SIZE, MONO, MONO_SIZE, TextBlock, WRAP, hide_secrets, passes_for_a_host, short,
    shown, spoken,
};
use crate::asked::Asked;
use crate::cleanup::Cleaner;
use crate::clipboard::{self, Held, Selection};
use crate::colour::{self, Rgb};
use crate::deception::{Sign, Trick};
use crate::keys::{Command, Keys};
use crate::lang::{self, Text};
use crate::launch;
use crate::matching::Received;

const PAD_X: i32 = 12; // window edge to content
const PAD_Y: i32 = 10;
/// The warning's frame stands this far outside its text.
const PANEL_X: i32 = 7;
const PANEL_Y: i32 = 6;
/// How wide the tape round the safety cover is, and each of its stripes.
const TAPE: i32 = 10;
const STRIPE: i32 = 12;
const TAPE_YELLOW: Rgb = (0xff, 0xc4, 0x00);
const TAPE_BLACK: Rgb = (0, 0, 0);
/// The most tricks to spell out: with several links there could be many.
const MOST_TRICKS: usize = 4;

/// Between two keys in the hint.
const DOT: &str = "  ·  ";
const MATCHED_AS: &str = "-> ";
/// Something to click that also has a key of its own, which its label gives.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    /// Between the link as received and cleaned up.
    Toggle,
    /// To the clean-ups.
    Look,
    /// Back to the browsers.
    Back,
    /// Open a malformed or deceptive link in the selected browser regardless.
    OpenAsIs,
    /// Lift the safety cover over a deceptive link, or shut it.
    Cover,
    /// To the other of the desktop's two clipboards.
    Switch,
    Copy,
}

impl Action {
    /// The command whose key does the same.
    fn command(self) -> Command {
        match self {
            Action::Toggle => Command::CleanUp,
            Action::Look => Command::LookCloser,
            Action::Back => Command::Open,
            Action::OpenAsIs => Command::OpenAsIs,
            Action::Cover => Command::LiftCover,
            Action::Switch => Command::SwitchClipboard,
            Action::Copy => Command::Copy,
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

/// What the picker says that names a key, in the user's language. Any key but
/// the fixed ones may have been taken away, so each of these also has to make
/// sense without.
struct Says<'a> {
    keys: &'a Keys,
    t: &'static Text,
}

impl Says<'_> {
    fn key(&self, cmd: Command) -> Option<String> {
        self.keys.name(cmd, self.t)
    }

    /// `text`, and then the key in brackets.
    fn label(&self, text: &str, cmd: Command) -> String {
        match self.key(cmd) {
            Some(k) => format!("{text} ({k})"),
            None => text.into(),
        }
    }

    /// `"Ctrl+C: copy link"`.
    fn does(&self, cmd: Command, what: &str) -> Option<String> {
        Some(format!("{}{}{what}", self.key(cmd)?, self.t.colon))
    }

    /// A key that has a name whatever the config says.
    fn fixed(&self, cmd: Command) -> String {
        self.key(cmd).unwrap_or_default()
    }

    fn note(&self, n: Note) -> String {
        match n {
            Note::Already => self.t.already_copied.into(),
            Note::NotCopied => (self.t.not_copied)(self.key(Command::Copy).as_deref()),
        }
    }

    fn not_opened(&self) -> String {
        (self.t.not_opened)(self.key(Command::OpenAsIs).as_deref())
    }

    fn not_openable(&self) -> String {
        (self.t.not_openable)(self.key(Command::CleanUp).as_deref())
    }

    fn cover_shut(&self) -> String {
        (self.t.cover_shut)(self.key(Command::LiftCover).as_deref())
    }

    fn nothing(&self) -> String {
        (self.t.nothing_to_open)(self.key(Command::ReadClipboard).as_deref())
    }

    fn cancel(&self) -> String {
        format!(
            "{}{}{}",
            self.fixed(Command::Cancel),
            self.t.colon,
            self.t.to_cancel
        )
    }

    /// What the keys do now, with `copy` for the key that copies.
    fn hint(&self, view: View, cleaner: &Cleaner, guard: Guard, copy: Option<String>) -> Vec<String> {
        let t = self.t;
        let moves = format!("{}/{}", self.fixed(Command::Up), self.fixed(Command::Down));
        let open = self.fixed(Command::Open);
        let (rows, keys, end) = match view {
            // There's no list, as there's nothing to open.
            View::Browsers if cleaner.too_long() => {
                return copy.into_iter().chain([self.cancel()]).collect();
            }
            // It can't be opened as it is.
            View::Browsers if !cleaner.openable() => (t.rows_select, Some(moves), self.cancel()),
            View::Browsers if guard == Guard::Cover { lifted: false } => {
                let lift = self.does(Command::LiftCover, t.to_lift);
                let keys = [Some(moves), lift].into_iter().flatten().collect::<Vec<_>>();
                (t.rows_select, Some(keys.join(DOT)), self.cancel())
            }
            View::Browsers if guard != Guard::Open => {
                // The usual keys only select.
                let as_is = self.does(Command::OpenAsIs, t.to_open);
                let end = match guard {
                    Guard::Cover { .. } => {
                        format!("{}{}{}", self.fixed(Command::Cancel), t.colon, t.to_shut)
                    }
                    _ => self.cancel(),
                };
                (t.rows_select, as_is, end)
            }
            View::Browsers => (t.rows_open, Some(format!("{moves}, {open}")), self.cancel()),
            View::CleanUps => {
                let cancel = self.fixed(Command::Cancel);
                let back = format!("{open}{}{cancel}{}{}", t.or, t.colon, t.to_go_back);
                (t.rows_tick, Some(moves), back)
            }
        };
        let all = [Some(rows.to_string()), keys, copy, Some(end)];
        all.into_iter().flatten().collect()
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

/// What keeps the usual keys and clicks from opening the links.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Guard {
    Open,
    /// They're malformed: it takes `Command::OpenAsIs`.
    Confirm,
    /// They're deceptive. The same, once the safety cover is lifted.
    Cover {
        lifted: bool,
    },
}

/// A frame round a warning.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Frame {
    Plain,
    /// Black and yellow tape all round.
    CoverShut,
    /// The tape is along the top only: a cover on its hinge.
    CoverLifted,
}

struct Panel {
    frame: Frame,
    y: i32,
    h: i32,
}

impl Panel {
    fn draw(&self, window: i32, pal: &Palette) {
        let (x, y, h) = (PAD_X - PANEL_X, self.y, self.h);
        let w = window - 2 * x;
        if self.frame == Frame::CoverShut {
            tape(x, y, w, h);
            draw::draw_rect_fill(x + TAPE, y + TAPE, w - 2 * TAPE, h - 2 * TAPE, col(pal.window));
            return;
        }
        draw::set_draw_color(col(pal.error));
        for i in 0..2 {
            draw::draw_rect(x + i, y + i, w - 2 * i, h - 2 * i);
        }
        if self.frame == Frame::CoverLifted {
            tape(x, y, w, TAPE);
        }
    }
}

/// Fills a box with slanting stripes. They keep still, and no text goes on them.
fn tape(x: i32, y: i32, w: i32, h: i32) {
    draw::push_clip(x, y, w, h);
    draw::draw_rect_fill(x, y, w, h, col(TAPE_BLACK));
    draw::set_draw_color(col(TAPE_YELLOW));
    for from in (x - h..x + w).step_by(2 * STRIPE as usize) {
        draw::begin_polygon();
        for (px, py) in [
            (from, y + h),
            (from + STRIPE, y + h),
            (from + STRIPE + h, y),
            (from + h, y),
        ] {
            draw::vertex(px.into(), py.into());
        }
        draw::end_polygon();
    }
    draw::pop_clip();
}

/// What each thing in the window is called by, to a screen reader.
const ROOT_ID: NodeId = NodeId(0);
const DIALOG_ID: NodeId = NodeId(1);
const LIST_ID: NodeId = NodeId(2);
const HINT_ID: NodeId = NodeId(3);
const BUTTON_ID: u64 = 10;
const TEXT_ID: u64 = 100;
const ROW_ID: u64 = 10_000; // for the browsers, and twice that for clean-ups
const NEWS_ID: u64 = 1_000_000;

/// What a screen reader is told about, besides the list.
#[derive(Debug, Clone, PartialEq)]
enum Said {
    Text(String),
    Button(Action, String),
}

/// Text and buttons, placed from the top down.
#[derive(Default)]
struct Column {
    /// How far in from `PAD_X`, on both sides.
    inset: i32,
    y: i32,
    /// How wide the window has to be for what's here.
    width: i32,
    texts: Vec<(i32, TextBlock)>,
    buttons: Vec<Button>,
    /// The same in order, for a screen reader.
    said: Vec<Said>,
    panels: Vec<Panel>,
}

impl Column {
    fn text(&mut self, text: &str, font: Font, size: i32, colour: Rgb) {
        self.text_said_as(text, text.trim(), font, size, colour);
    }

    /// `text`, for which a screen reader gets `said`.
    fn text_said_as(&mut self, text: &str, said: &str, font: Font, size: i32, colour: Rgb) {
        self.said.push(Said::Text(said.into()));
        let b = TextBlock::new(text, font, size, colour, self.y);
        let x = PAD_X + self.inset;
        self.y += b.height();
        self.width = self.width.max(x + b.width() + x);
        self.texts.push((x, b));
    }

    /// Buttons in a line, going on to another past the text's width.
    fn row(&mut self, says: &Says, buttons: &[(Action, &str)]) {
        let left = PAD_X + self.inset;
        let mut x = left;
        let mut bottom = self.y;
        for &(action, label) in buttons {
            let mut b = Button::new(action, says.label(label, action.command()), x, self.y);
            if x > left && b.x + b.w > left + WRAP {
                self.y = bottom + BUTTON_GAP;
                (b.x, b.y) = (left, self.y);
            }
            x = b.x + b.w + BUTTON_GAP;
            bottom = b.y + b.h;
            self.width = self.width.max(b.x + b.w + left);
            self.said.push(Said::Button(b.action, b.label.clone()));
            self.buttons.push(b);
        }
        self.y = bottom;
    }

    /// Puts a frame round what has come since `top`.
    fn end_panel(&mut self, frame: Frame, top: i32) {
        let out = match frame {
            Frame::Plain => PANEL_Y,
            _ => PANEL_Y + TAPE,
        };
        self.panels.push(Panel {
            frame,
            y: top - out,
            h: self.y - top + 2 * out,
        });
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

/// After a link: how many more there are.
fn more(links: usize, t: &Text) -> String {
    if links > 1 {
        format!("   {}", (t.more)(links - 1))
    } else {
        String::new()
    }
}

impl Words {
    fn new(a: &Asked, t: &Text) -> Self {
        let first = a.urls.first();
        Words {
            given: a.urls.iter().map(|u| u.given.clone()).collect(),
            opens_first: first.map(|u| &u.given) == a.open.first(),
            more: more(a.urls.len(), t),
            matched: first
                .filter(|u| u.text != a.dec.match_url)
                .map(|_| a.dec.match_url.clone()),
            reason: (t.reason)(&a.dec.reason),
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
    t: &'static Text,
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
    /// What's deceptive about the links.
    tricks: Vec<Trick>,
    /// Whether the safety cover over a deceptive link is lifted. It's shut
    /// again when the links change.
    lifted: bool,
    /// A malformed link is fine: its rule bypasses that check.
    malformed_is_fine: bool,
    /// Whether an ordinary key or click just now tried to open a malformed or
    /// deceptive link.
    held_back: bool,
    note: Option<Note>,
    /// Something was picked, and its browser is taking over.
    opening: bool,
    /// How often there's been something for a screen reader to say at once.
    news: u64,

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
        t: &'static Text,
        keys: Keys,
        asked: &Asked,
        sources: Option<Sources>,
        rows: Vec<Row>,
        max_h: i32,
    ) -> Self {
        let mut st = State {
            pal,
            t,
            keys,
            sources,
            words: Words::new(asked, t),
            cleaner: Cleaner::new(asked.open.clone()),
            rows: Vec::new(),
            fixes: Vec::new(),
            view: View::Browsers,
            sel: 0,
            fix_sel: 0,
            revealed: false,
            tricks: Vec::new(),
            lifted: false,
            malformed_is_fine: false,
            held_back: false,
            note: None,
            opening: false,
            news: 0,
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
        st.load(asked, rows);
        st
    }

    /// Starts afresh with these links.
    pub fn load(&mut self, asked: &Asked, rows: Vec<Row>) {
        self.words = Words::new(asked, self.t);
        self.cleaner = Cleaner::new(asked.open.clone());
        self.tricks = asked.tricks.clone();
        self.lifted = false;
        self.malformed_is_fine = !asked.malformed;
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

    fn says(&self) -> Says<'_> {
        Says {
            keys: &self.keys,
            t: self.t,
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

    fn guard(&self) -> Guard {
        if !self.tricks.is_empty() {
            Guard::Cover { lifted: self.lifted }
        } else if self.malformed() {
            Guard::Confirm
        } else {
            Guard::Open
        }
    }

    /// Whether to warn that the links are malformed. Without a scheme they
    /// can't be opened, whatever a rule says.
    fn malformed(&self) -> bool {
        self.cleaner.needs_confirming() && !(self.malformed_is_fine && self.cleaner.openable())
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
        self.news += 1;
        let text = (self.t.opening)(&self.rows[i].label);
        self.hint = TextBlock::new(&text, BOLD, FONT_SIZE, self.pal.text, self.hint.y);
    }

    pub fn opening(&self) -> bool {
        self.opening
    }

    /// Says that copying didn't work.
    pub fn note_not_copied(&mut self) {
        self.note = Some(Note::NotCopied);
        self.news += 1;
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
            .then(|| TextBlock::new(self.t.no_browsers, FONT, FONT_SIZE, self.pal.error, 0));
        self.foot = (self.view == View::CleanUps).then(|| {
            let label = self.says().label(self.t.back, Action::Back.command());
            Button::new(Action::Back, label, PAD_X, 0)
        });
        self.set_hint(false);
        self.height = self.layout();
        if self.scrolls() {
            self.set_hint(true);
            self.height = self.layout();
        }

        let below = self.empty_note.iter().chain([&self.hint]);
        let widest_text = below.map(TextBlock::width).max();
        let widest_row = match self.view {
            View::Browsers => self.rows.iter().map(Row::natural_width).max(),
            View::CleanUps => self.fixes.iter().map(|f| f.natural_width(self.t)).max(),
        };
        let need = widest_text.max(widest_row).unwrap_or(WRAP) + 2 * PAD_X;
        let need = need.max(self.above.width);
        // Never narrower than it was, so that it doesn't jump about.
        self.width = self.width.max(need);
    }

    /// Link lines start without their secrets (see `hide_secrets`);
    /// `Command::ShowLink` shows them whole.
    fn compose_links(&mut self, c: &mut Column) {
        let t = self.t;
        let named = |s: Selection| match s {
            Selection::Clipboard => t.clipboard,
            Selection::Primary => t.primary,
        };
        self.hides = false;
        let mut line = |before: &str, link: &[u8], after: &str, colour| {
            let hidden = hide_secrets(link);
            self.hides |= hidden.is_some();
            let said = format!("{before}{}{after}", spoken(link));
            let link = hidden.filter(|_| !self.revealed).unwrap_or_else(|| link.to_vec());
            let text = short(&format!("{before}{}{after}", shown(&link)), 300);
            c.text_said_as(&text, &said, MONO, MONO_SIZE, colour);
        };
        let w = &self.words;
        let mut before = String::new();
        if let Some(src) = &self.sources {
            before = format!("{}{}", named(src.using), t.colon);
            if let Held::Not(why) = src.held(src.using) {
                line(&format!("{before}{}", (t.why)(*why)), b"", "", self.pal.text);
            }
        }
        match w.given.first() {
            None if self.sources.is_none() => line(t.no_link, b"", "", self.pal.text),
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
            let (text, said) = match src.held(other) {
                Held::Not(why) => ((t.why)(*why).to_string(), (t.why)(*why).to_string()),
                Held::Links(l) => {
                    let link = l[0].given.as_bytes();
                    // One line of it, and never its secrets: it's not what's
                    // being asked about.
                    let link = hide_secrets(link).unwrap_or_else(|| link.to_vec());
                    let said = spoken(l[0].given.as_bytes()) + &more(l.len(), t);
                    (short(&shown(&link), 44) + &more(l.len(), t), said)
                }
            };
            c.text_said_as(
                &format!("{}{}{text}", named(other), t.colon),
                &format!("{}{}{said}", named(other), t.colon),
                MONO,
                MONO_SIZE,
                self.pal.url_grey,
            );
        }
    }

    fn compose_browsers(&self, c: &mut Column) {
        let (pal, t) = (&self.pal, self.t);
        let says = self.says();
        let nothing_yet = says.nothing();
        c.y += 2;
        let switch = self.sources.as_ref().filter(|s| s.other_has_links()).map(|s| {
            let label = match s.using.other() {
                Selection::Clipboard => t.use_clipboard,
                Selection::Primary => t.use_primary,
            };
            (Action::Switch, label)
        });
        let reason = match switch {
            _ if !self.nothing() => &self.words.reason,
            Some(_) => t.nothing_here,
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
            // It may quote a link that was refused.
            let said = if e.starts_with(t.ignored) {
                t.not_web_link
            } else {
                e
            };
            c.text_said_as(
                &format!("{}{e}", t.warning),
                &format!("{}{said}", t.warning),
                FONT,
                FONT_SIZE,
                pal.error,
            );
        }
        if self.cleaner.too_long() {
            self.compose_too_long(c);
            return;
        }
        if !self.tricks.is_empty() {
            self.compose_cover(c);
        }
        if self.cleaner.found().is_empty() {
            return;
        }
        let toggle = if self.cleaner.toggles_off() {
            Some((Action::Toggle, t.undo))
        } else {
            self.cleaner.can_toggle().then_some((Action::Toggle, t.clean_up))
        };
        let bad = self.malformed();
        if bad {
            // Bold, framed and named a warning, so not by colour alone.
            c.y += PANEL_Y + 2;
            let top = c.y;
            c.text(
                &(t.malformed)(&t.summaries(self.cleaner.alarming())),
                BOLD,
                FONT_SIZE,
                pal.error,
            );
            // A safety cover says so itself, and has the button.
            let covered = !self.tricks.is_empty();
            if self.held_back && !covered {
                let why = if self.cleaner.openable() {
                    says.not_opened()
                } else {
                    says.not_openable()
                };
                c.text(&why, BOLD, FONT_SIZE, pal.text);
            }
            c.y += 4;
            let as_is = self
                .cleaner
                .openable()
                .then_some((Action::OpenAsIs, t.open_as_is))
                .filter(|_| !covered);
            let all = [toggle, Some((Action::Look, t.look)), as_is];
            c.row(&says, &all.into_iter().flatten().collect::<Vec<_>>());
            c.end_panel(Frame::Plain, top);
            c.y += PANEL_Y;
        } else if let Some(toggle) = toggle {
            if self.cleaner.cleaned() {
                let what = if self.cleaner.only_scheme() {
                    t.scheme_added
                } else {
                    t.cleaned
                };
                c.text(what, FONT, FONT_SIZE, pal.text);
            } else {
                // Malformed ones only if that's fine by the rule.
                let what = t.summaries(self.cleaner.alarming().chain(self.cleaner.untidy()));
                c.text(&(t.has)(&what), FONT, FONT_SIZE, pal.text);
            }
            c.y += 4;
            c.row(&says, &[toggle, (Action::Look, t.look)]);
        } else {
            // Nothing wrong with it; there are only options.
            c.row(&says, &[(Action::Look, t.options)]);
        }
        c.y += 6;
    }

    /// In place of the browsers, for links that are too long to open: the
    /// clean-up that mends that, or else a copy to use elsewhere.
    fn compose_too_long(&self, c: &mut Column) {
        let (pal, t, cl) = (&self.pal, self.t, &self.cleaner);
        c.y += PANEL_Y + 2;
        let top = c.y;
        c.text(&self.too_long(), BOLD, FONT_SIZE, pal.error);
        let copy = lang::capital(if cl.cleaned() {
            t.to_copy_cleaned
        } else {
            t.to_copy
        });
        let mut buttons = Vec::new();
        if cl.can_shorten() {
            c.text(t.can_shorten, FONT, FONT_SIZE, pal.text);
            buttons.push((Action::Toggle, t.clean_up));
        } else {
            if cl.toggles_off() {
                buttons.push((Action::Toggle, t.undo));
            }
            if !cl.grew_too_long() {
                c.text(t.cannot_shorten, FONT, FONT_SIZE, pal.text);
            }
            if self.copy_is_idle() {
                c.text(t.already_copied, FONT, FONT_SIZE, pal.text);
            } else {
                c.text(t.copy_instead, FONT, FONT_SIZE, pal.text);
                buttons.push((Action::Copy, &copy));
            }
        }
        if !cl.found().is_empty() {
            buttons.push((Action::Look, t.look));
        }
        c.y += 4;
        c.row(&self.says(), &buttons);
        c.end_panel(Frame::Plain, top);
        c.y += PANEL_Y + 6;
    }

    /// Where a deceptive link really goes, under tape that has to be lifted
    /// before there's a way to open it. Said in words, and shown by the
    /// tape's shape, so not by colour alone.
    fn compose_cover(&self, c: &mut Column) {
        let (pal, t, says) = (&self.pal, self.t, self.says());
        c.y += 2 + TAPE + PANEL_Y;
        c.inset = TAPE;
        let top = c.y;
        let mut host = None;
        for trick in self.tricks.iter().take(MOST_TRICKS) {
            if host.replace(&trick.host) != Some(&trick.host) {
                c.text(&(t.goes_to)(&trick.host), BOLD, FONT_SIZE, pal.error);
            }
            let sign = match &trick.sign {
                Sign::UserName(Some(n)) => Sign::UserName(Some(short(&shown(n.as_bytes()), 60))),
                other => other.clone(),
            };
            let said = match &trick.sign {
                Sign::UserName(Some(n)) if !passes_for_a_host(n) => Sign::UserName(Some("…".into())),
                _ => sign.clone(),
            };
            c.text_said_as(&(t.sign)(&sign), &(t.sign)(&said), FONT, FONT_SIZE, pal.text);
        }
        if self.tricks.len() > MOST_TRICKS {
            c.text(
                (t.more)(self.tricks.len() - MOST_TRICKS).trim(),
                FONT,
                FONT_SIZE,
                pal.text,
            );
        }
        let lift = if self.lifted {
            c.text(t.cover_lifted, BOLD, FONT_SIZE, pal.text);
            t.shut_cover
        } else {
            if self.held_back {
                c.text(&says.cover_shut(), BOLD, FONT_SIZE, pal.text);
            }
            t.lift_cover
        };
        c.y += 4;
        c.row(&says, &[(Action::Cover, lift)]);
        let frame = if self.lifted {
            // On a line of its own, so not where the cover's button was.
            if let Some(row) = self.rows.get(self.sel).filter(|_| self.cleaner.openable()) {
                c.y += 2 * BUTTON_GAP;
                c.row(&says, &[(Action::OpenAsIs, &(t.open_in)(&short(&row.label, 40)))]);
            }
            Frame::CoverLifted
        } else {
            Frame::CoverShut
        };
        c.end_panel(frame, top);
        c.inset = 0;
        c.y += TAPE + PANEL_Y + 6;
    }

    fn too_long(&self) -> String {
        (self.t.too_long)(launch::size(self.cleaner.links()), launch::LONGEST)
    }

    fn compose_clean_ups(&mut self, c: &mut Column) {
        let (pal, t) = (&self.pal, self.t);
        c.y += 2;
        if self.cleaner.too_long() {
            c.text(&self.too_long(), BOLD, FONT_SIZE, pal.error);
        } else {
            let status = if self.cleaner.cleaned() {
                t.cleaned
            } else {
                t.as_received
            };
            c.text(status, FONT, FONT_SIZE, pal.text_grey);
        }
        for f in self.cleaner.found() {
            c.y += 6;
            if self.cleaner.left().iter().all(|l| l.problem != f.problem) {
                c.text(&format!("{}{}", t.fixed, t.summary(f)), FONT, FONT_SIZE, pal.text);
            } else if f.problem.serious() {
                c.text(
                    &format!("{}{}", t.warning, t.detail(f)),
                    BOLD,
                    FONT_SIZE,
                    pal.error,
                );
            } else {
                c.text(&lang::capital(&t.detail(f)), FONT, FONT_SIZE, pal.text);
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
        let (says, t) = (self.says(), self.t);
        let copy = if self.nothing() || self.copy_is_idle() {
            None
        } else if self.sources.is_some() && self.cleaner.cleaned() {
            says.does(Command::Copy, t.to_copy_cleaned)
        } else {
            says.does(Command::Copy, t.to_copy)
        };
        // With `sources`, reading and copying get a line of their own.
        let (copy, more) = match self.sources {
            None => (copy, None),
            Some(_) => {
                let read = says.does(Command::ReadClipboard, t.to_read_again);
                (None, Some([copy, read]))
            }
        };
        draw::set_font(FONT, FONT_SIZE);
        let fill = |items: &[String]| text::fill(items, DOT, WRAP.into(), text::width);
        let mut text = match self.note {
            Some(note) => says.note(note),
            None if self.nothing() => says.cancel(),
            None => fill(&says.hint(self.view, &self.cleaner, self.guard(), copy)),
        };
        let more: Vec<String> = more.into_iter().flatten().flatten().collect();
        if !more.is_empty() {
            text += &format!("\n{}", fill(&more));
        }
        if scrolls {
            text += &format!("\n{}", t.scroll);
        }
        if self.hides
            && let Some(show) = says.does(Command::ShowLink, t.to_show_link)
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
            View::Browsers if self.cleaner.too_long() => 0,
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
        if self.lifted && self.view == View::Browsers {
            // Its button names the browser.
            return self.recompose();
        }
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

    /// Opens row `i`, unless there's a guard on that: then it takes
    /// `Command::OpenAsIs` or its button, and this only selects the row and says so.
    fn choose(&mut self, i: usize) -> Outcome {
        if self.nothing() || self.cleaner.too_long() {
            return Outcome::Nothing;
        }
        if self.guard() == Guard::Open {
            return Outcome::Open(i);
        }
        self.sel = i;
        self.held_back = true;
        self.news += 1;
        self.recompose()
    }

    /// What a key or click on row `i` does.
    fn activate(&mut self, i: usize) -> Outcome {
        match self.view {
            View::Browsers => self.choose(i),
            View::CleanUps => {
                self.fix_sel = i;
                self.lifted = false;
                self.cleaner.flip(self.fixes[i].fix);
                self.recompose()
            }
        }
    }

    fn act(&mut self, action: Action) -> Outcome {
        match action {
            Action::Toggle if self.cleaner.can_toggle() => {
                if self.cleaner.too_long() && self.cleaner.can_shorten() {
                    self.cleaner.shorten();
                } else {
                    self.cleaner.toggle();
                }
                self.lifted = false;
                self.held_back = false;
                self.recompose()
            }
            Action::Look if !self.cleaner.found().is_empty() => self.show(View::CleanUps),
            Action::Back => self.show(View::Browsers),
            Action::OpenAsIs if self.count() > 0 && !self.nothing() && self.cleaner.openable() => {
                if self.guard() == (Guard::Cover { lifted: false }) {
                    self.held_back = true;
                    self.news += 1;
                    return self.recompose();
                }
                Outcome::Open(self.sel)
            }
            Action::Cover if !self.tricks.is_empty() && self.count() > 0 && !self.nothing() => {
                self.lifted = !self.lifted;
                self.news += 1;
                self.held_back = false;
                self.recompose()
            }
            Action::Switch => match &mut self.sources {
                Some(s) if s.other_has_links() => {
                    s.using = s.using.other();
                    Outcome::Switch
                }
                _ => Outcome::Nothing,
            },
            Action::Copy => self.run(Command::Copy),
            _ => Outcome::Nothing,
        }
    }

    /// A key went down, or repeats as it's held (`again`). Only moving
    /// repeats: after Ctrl+C, a C held longer than its Ctrl would open the
    /// browser whose letter that is.
    pub fn press(&mut self, p: &Press, again: bool) -> Outcome {
        let moves = [Key::Up, Key::Down, Key::Tab, Key::PageUp, Key::PageDown].contains(&p.key)
            || matches!(self.command(p), Some(Command::Up | Command::Down));
        if again && !moves {
            return Outcome::Nothing;
        }
        self.key(p)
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
                self.news += 1;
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
            Command::LiftCover if browsers => self.act(Action::Cover),
            Command::Cancel if browsers && self.lifted => self.act(Action::Cover),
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

    /// `again` if it's the second of a double click, or a later one: those are
    /// for whatever was there before, not for a button that has just come up.
    pub fn click(&mut self, at: (i32, i32), again: bool) -> Outcome {
        if self.opening {
            return Outcome::Nothing;
        }
        let button = self.above.buttons.iter().chain(&self.foot).find(|b| b.hit(at));
        if let Some(action) = button.map(|b| b.action) {
            // A double click must do no more to the cover than a single one.
            if again && !self.tricks.is_empty() && matches!(action, Action::Cover | Action::OpenAsIs) {
                return Outcome::Nothing;
            }
            return self.act(action);
        }
        // The warning itself leads to what it's about.
        if let Some(p) = self
            .above
            .panels
            .iter()
            .find(|p| (p.y..p.y + p.h).contains(&at.1))
        {
            return match p.frame {
                Frame::Plain => self.act(Action::Look),
                // Only its buttons do anything.
                _ => Outcome::Nothing,
            };
        }
        self.row_at(at).map_or(Outcome::Nothing, |i| self.activate(i))
    }

    /// The pointer is at `at` in the window, `root` on the screen.
    ///
    /// Selects on pointer *motion* only: the first position seen is where
    /// the pointer already was when the window opened, and must not replace
    /// the suggested target. Nor does it select while there's a safety cover:
    /// that would change the browser on the way to the button.
    pub fn pointer(&mut self, at: (i32, i32), root: (i32, i32)) -> Outcome {
        if self.opening {
            return Outcome::Nothing;
        }
        let last = self.last_pointer.replace(root);
        if last.is_some_and(|l| l != root)
            && (self.tricks.is_empty() || self.view == View::CleanUps)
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

    // ---- For a screen reader ----

    /// What there is to say at once, if anything, and not only on asking.
    fn news(&self) -> Option<String> {
        let says = self.says();
        if self.opening {
            return Some((self.t.opening)(&self.rows[self.sel].label));
        }
        if let Some(n) = self.note {
            return Some(says.note(n));
        }
        if self.held_back {
            return Some(match self.guard() {
                Guard::Cover { .. } => says.cover_shut(),
                _ if self.cleaner.openable() => says.not_opened(),
                _ => says.not_openable(),
            });
        }
        (self.lifted && self.view == View::Browsers).then(|| self.t.cover_lifted.into())
    }

    /// The window in words, whole each time: AccessKit finds what's new. Goes
    /// over D-Bus, so has no more of a link in it than its host (`spoken`).
    pub fn aloud(&self, title: &str) -> TreeUpdate {
        let mut nodes = Vec::new();
        let mut root = Node::new(Role::Window);
        root.set_label(title);
        let mut dialog = Node::new(Role::AlertDialog);
        let mut in_dialog = Vec::new();
        let foot = self.foot.iter().map(|b| Said::Button(b.action, b.label.clone()));
        let (mut texts, mut about) = (0, Vec::new());
        for said in self.above.said.iter().cloned().chain(foot) {
            let (id, node) = match said {
                Said::Text(t) if t.is_empty() => continue,
                Said::Text(t) => {
                    let mut n = Node::new(Role::Label);
                    n.set_value(t.clone());
                    about.push(t);
                    texts += 1;
                    (TEXT_ID + texts, n)
                }
                Said::Button(action, label) => {
                    let mut n = Node::new(Role::Button);
                    n.set_label(label);
                    n.add_action(Ask::Click);
                    (BUTTON_ID + action as u64, n)
                }
            };
            in_dialog.push(NodeId(id));
            nodes.push((NodeId(id), node));
        }
        dialog.set_label(about.join(" "));

        let mut list = Node::new(Role::ListBox);
        let n = self.count();
        for i in 0..n {
            let id = NodeId(ROW_ID * (1 + self.view as u64) + i as u64);
            let mut node = match self.view {
                View::Browsers => {
                    let mut node = Node::new(Role::ListBoxOption);
                    node.set_label(self.rows[i].label.clone());
                    node.set_selected(i == self.sel);
                    node
                }
                View::CleanUps => {
                    let f = &self.fixes[i];
                    let mut node = Node::new(Role::CheckBox);
                    node.set_label((self.t.fix)(f.fix));
                    if f.fix.recommended() {
                        node.set_description(self.t.recommended);
                    }
                    node.set_toggled(if f.ticked { Toggled::True } else { Toggled::False });
                    node
                }
            };
            node.set_position_in_set(i);
            node.set_size_of_set(n);
            node.add_action(Ask::Click);
            node.add_action(Ask::Focus);
            list.push_child(id);
            nodes.push((id, node));
        }
        if n > 0 {
            in_dialog.push(LIST_ID);
            nodes.push((LIST_ID, list));
        }
        let mut hint = Node::new(Role::Label);
        hint.set_value(self.hint.lines.join(" "));
        in_dialog.push(HINT_ID);
        nodes.push((HINT_ID, hint));
        if let Some(text) = self.news() {
            // A new one each time, so that the same thing is said again.
            let id = NodeId(NEWS_ID + self.news);
            let mut news = Node::new(Role::Label);
            news.set_value(text);
            news.set_live(Live::Assertive);
            in_dialog.push(id);
            nodes.push((id, news));
        }
        dialog.set_children(in_dialog);
        nodes.push((DIALOG_ID, dialog));
        root.set_children([DIALOG_ID]);
        nodes.push((ROOT_ID, root));
        let sel = match self.view {
            View::Browsers => self.sel,
            View::CleanUps => self.fix_sel,
        };
        let focus = if n > 0 {
            NodeId(ROW_ID * (1 + self.view as u64) + sel as u64)
        } else {
            DIALOG_ID
        };
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo::new(ROOT_ID)),
            tree_id: TreeId::ROOT,
            focus,
        }
    }

    /// Does what a screen reader asks: what a click would do, or selecting.
    pub fn asked(&mut self, r: &ActionRequest) -> Outcome {
        if self.opening {
            return Outcome::Nothing;
        }
        let id = r.target_node.0;
        if let Some(i) = id
            .checked_sub(ROW_ID * (1 + self.view as u64))
            .map(|i| i as usize)
        {
            return match r.action {
                _ if i >= self.count() => Outcome::Nothing,
                Ask::Click => self.activate(i),
                Ask::Focus => self.select(i),
                _ => Outcome::Nothing,
            };
        }
        let mut buttons = self.above.buttons.iter().chain(&self.foot).map(|b| b.action);
        match buttons.find(|a| BUTTON_ID + *a as u64 == id) {
            Some(a) if r.action == Ask::Click => self.act(a),
            _ => Outcome::Nothing,
        }
    }

    // ---- Drawing ----

    pub fn draw(&self, w: i32, h: i32) {
        let pal = &self.pal;
        draw::draw_rect_fill(0, 0, w, h, col(pal.window));
        for p in &self.above.panels {
            p.draw(self.width, pal);
        }
        for (x, b) in &self.above.texts {
            b.draw(*x);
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
                    View::CleanUps => self.fixes[i].draw(PAD_X, y, bar_w, i == self.fix_sel, pal, self.t),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{ALL, EN};

    #[test]
    fn the_hint_offers_to_open_only_when_the_keys_do() {
        let cleaner = |l: &str| Cleaner::new(vec![l.into()]);
        let keys = Keys::default();
        let says = Says { keys: &keys, t: &EN };
        let hint = |view, cleaner: &Cleaner| {
            let guard = if cleaner.needs_confirming() {
                Guard::Confirm
            } else {
                Guard::Open
            };
            says.hint(view, cleaner, guard, None).join(DOT)
        };
        let sound = cleaner("https://example.org/");
        assert_eq!(
            says.hint(
                View::Browsers,
                &sound,
                Guard::Open,
                says.does(Command::Copy, EN.to_copy)
            )
            .join(DOT),
            "1–9 / letter: open  ·  Up/Down, Enter  ·  Ctrl+C: copy link  ·  Esc: cancel"
        );
        let covered = |lifted| {
            says.hint(View::Browsers, &sound, Guard::Cover { lifted }, None)
                .join(DOT)
        };
        assert_eq!(
            covered(false),
            "1–9 / letter: select  ·  Up/Down  ·  F8: lift the safety cover  ·  Esc: cancel"
        );
        assert_eq!(
            covered(true),
            "1–9 / letter: select  ·  Ctrl+Enter: open  ·  Esc: shut the safety cover"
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
            let says = Says { keys: k, t: &EN };
            let bad = Cleaner::new(vec!["https://example.org/\u{1}a".into()]);
            [
                says.hint(
                    View::Browsers,
                    &bad,
                    Guard::Confirm,
                    says.does(Command::Copy, EN.to_copy),
                )
                .join(DOT),
                says.cover_shut(),
                says.label(EN.clean_up, Command::CleanUp),
                says.note(Note::NotCopied),
                says.not_opened(),
                says.not_openable(),
                says.nothing(),
            ]
        };
        let none = keys("copy = []\nclean_up = []\nopen_as_is = []\nlift_cover = []\nread_clipboard = []");
        assert_eq!(
            all(&none),
            [
                "1–9 / letter: select  ·  Esc: cancel",
                "Not opened: first lift the safety cover, with the button.",
                "Clean up",
                "Not copied: the desktop refused.",
                "Not opened yet: clean it up, or use the button to open it as it is.",
                "Not opened: it needs https:// in front.",
                "Nothing to open. Copy a link, then start this again.",
            ]
        );
        let other = keys(
            "copy = 'ctrl+y'\nclean_up = 'f2'\nopen_as_is = 'alt+o'\nlift_cover = 'f7'\nread_clipboard = 'f5'\ncancel = 'q'",
        );
        assert_eq!(
            all(&other),
            [
                "1–9 / letter: select  ·  Alt+O: open  ·  Ctrl+Y: copy link  ·  Q: cancel",
                "Not opened: first lift the safety cover (F7).",
                "Clean up (F2)",
                "Not copied: the desktop refused. Try Ctrl+Y again.",
                "Not opened yet: clean it up, or press Alt+O to open it as it is.",
                "Not opened: it needs https:// in front (F2).",
                "Nothing to open yet. Copy a link, come back here and press F5.",
            ]
        );
    }

    /// Key names follow the language; names in the config don't.
    #[test]
    fn every_language_names_the_keys_its_own_way() {
        let keys = Keys::default();
        let label = |code: &str| {
            let t = ALL.into_iter().find(|t| t.code == code).unwrap();
            Says { keys: &keys, t }.label(t.open_as_is, Command::OpenAsIs)
        };
        assert_eq!(label("de"), "Unverändert öffnen (Strg+Eingabe)");
        assert_eq!(label("ja"), "そのまま開く (Ctrl+Enter)");
        let fr = ALL.into_iter().find(|t| t.code == "fr").unwrap();
        let says = Says { keys: &keys, t: fr };
        assert_eq!(
            says.hint(View::CleanUps, &Cleaner::new(vec![]), Guard::Open, None)
                .join(DOT),
            "1–9 ou Espace\u{a0}: cocher  ·  Haut/Bas  ·  Entrée ou Échap\u{a0}: retour"
        );
    }
}
