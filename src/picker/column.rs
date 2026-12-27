//! What's above the picker's lists: text, buttons and the frames round
//! warnings, placed from the top down.

use fltk::draw;
use fltk::enums::Font;

use super::look::{Palette, col};
use super::says::{Action, Says};
use super::text::{FONT, FONT_SIZE, TextBlock, WRAP};
use crate::colour::{self, Rgb};

pub const PAD_X: i32 = 12; // window edge to content
pub const PAD_Y: i32 = 10;
/// The warning's frame stands this far outside its text.
pub const PANEL_X: i32 = 7;
pub const PANEL_Y: i32 = 6;
/// How wide the tape round the safety cover is, and each of its stripes.
pub const TAPE: i32 = 10;
pub const STRIPE: i32 = 12;
pub const TAPE_YELLOW: Rgb = (0xff, 0xc4, 0x00);
pub const TAPE_BLACK: Rgb = (0, 0, 0);

#[derive(Clone)]
pub struct Button {
    pub action: Action,
    label: String,
    x: i32,
    pub y: i32,
    w: i32,
    pub h: i32,
}

/// Text inside a button to its edge.
pub const BUTTON_PAD: (i32, i32) = (8, 4);
pub const BUTTON_GAP: i32 = 6;

impl Button {
    pub fn new(action: Action, label: String, x: i32, y: i32) -> Self {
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

    pub fn draw(&self, pal: &Palette) {
        draw::draw_rect_fill(self.x, self.y, self.w, self.h, col(pal.row));
        draw::set_draw_color(col(pal.text_grey));
        draw::draw_rect(self.x, self.y, self.w, self.h);
        draw::set_font(FONT, FONT_SIZE);
        draw::set_draw_color(col(colour::contrast(pal.row)));
        let base = self.y + BUTTON_PAD.1 + draw::height() - draw::descent();
        draw::draw_text(&self.label, self.x + BUTTON_PAD.0, base);
    }

    pub fn hit(&self, (x, y): (i32, i32)) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

/// A frame round a warning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Frame {
    Plain,
    /// Black and yellow tape all round.
    CoverShut,
    /// The tape is along the top only: a cover on its hinge.
    CoverLifted,
}

pub struct Panel {
    pub frame: Frame,
    y: i32,
    h: i32,
}

impl Panel {
    /// Whether the height `y` in the window is one the panel is at.
    pub fn spans(&self, y: i32) -> bool {
        (self.y..self.y + self.h).contains(&y)
    }

    pub fn draw(&self, window: i32, pal: &Palette) {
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

/// Text and buttons, placed from the top down.
#[derive(Default)]
pub struct Column {
    /// How far in from `PAD_X`, on both sides.
    pub inset: i32,
    pub y: i32,
    /// How wide the window has to be for what's here.
    pub width: i32,
    pub texts: Vec<(i32, TextBlock)>,
    pub buttons: Vec<Button>,
    pub panels: Vec<Panel>,
}

impl Column {
    pub fn text(&mut self, text: &str, font: Font, size: i32, colour: Rgb) {
        let b = TextBlock::new(text, font, size, colour, self.y);
        let x = PAD_X + self.inset;
        self.y += b.height();
        self.width = self.width.max(x + b.width() + x);
        self.texts.push((x, b));
    }

    /// Buttons in a line, going on to another past the text's width.
    pub fn row(&mut self, says: &Says, buttons: &[(Action, &str)]) {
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
            self.buttons.push(b);
        }
        self.y = bottom;
    }

    /// Puts a frame round what has come since `top`.
    pub fn end_panel(&mut self, frame: Frame, top: i32) {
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
