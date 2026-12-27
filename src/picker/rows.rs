//! The rows of the picker's lists: a coloured bar for each target, or a
//! tick box for each clean-up.

use fltk::draw;
use fltk::draw::LineStyle;
use fltk::enums::Font;
use fltk::image::SharedImage;
use fltk::prelude::*;

use super::look::{Palette, blend, col};
use super::text::{BOLD, FONT, FONT_SIZE};
use crate::browsers::ICON_SIZE;
use crate::cleanup::Fix;
use crate::colour::{self, Rgb};
use crate::lang::Text;

pub const BORDER: i32 = 3; // selection frame round each row
pub const ROW_PAD_X: i32 = 6;
pub const ROW_PAD_Y: i32 = 4;
const RIM: i32 = 3; // round a recommended clean-up
pub const ROW_GAP: i32 = 2; // above and below each row

pub struct Row {
    pub id: String,
    pub number: String,
    pub label: String,
    pub key: Option<String>,
    pub icons: Vec<SharedImage>,
    pub bg: Rgb,
    pub fg: Rgb,
}

pub const ROW_H: i32 = 2 * BORDER + 2 * ROW_PAD_Y + ICON_SIZE + 2;
pub const ROW_PITCH: i32 = ROW_GAP + ROW_H + ROW_GAP;

pub fn number_width() -> i32 {
    draw::set_font(BOLD, FONT_SIZE);
    (2.0 * draw::width("0")).ceil() as i32 + 4
}

/// A row's bar and, round it, the selection frame.
fn draw_bar(x: i32, y: i32, w: i32, bg: Rgb, selected: bool, pal: &Palette) {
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
        col(bg),
    );
}

/// Sets the font, and says where its text goes to sit mid-row.
fn baseline(font: Font, y: i32) -> i32 {
    draw::set_font(font, FONT_SIZE);
    y + (ROW_H - draw::height()) / 2 + draw::height() - draw::descent()
}

/// A number or letter, bold, in a column `number_width` wide from `x`.
fn draw_centred(s: &str, x: i32, y: i32, fg: Rgb) {
    let ty = baseline(BOLD, y);
    draw::set_draw_color(col(fg));
    let tw = draw::width(s).ceil() as i32;
    draw::draw_text(s, x + (number_width() - tw) / 2, ty);
}

/// What a row's number key is, if it has one.
pub fn number(i: usize) -> String {
    if i < 9 { (i + 1).to_string() } else { String::new() }
}

impl Row {
    pub fn natural_width(&self) -> i32 {
        draw::set_font(FONT, FONT_SIZE);
        let label = draw::width(&self.label).ceil() as i32;
        let icons = self.icons.len() as i32 * (ICON_SIZE + 4);
        2 * BORDER + 2 * ROW_PAD_X + 2 * number_width() + icons + label + 12
    }

    pub fn draw(&self, x: i32, y: i32, w: i32, selected: bool, pal: &Palette) {
        draw_bar(x, y, w, self.bg, selected, pal);
        let nw = number_width();
        let text_y = |font: Font| baseline(font, y);
        let mid = |h: i32| y + (ROW_H - h) / 2;
        let centred = |s: &str, x0: i32| draw_centred(s, x0, y, self.fg);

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

/// Side of a clean-up's tick box.
const BOX: i32 = 16;

/// A clean-up to tick or untick.
pub struct FixRow {
    pub number: String,
    pub fix: Fix,
    pub ticked: bool,
}

impl FixRow {
    pub fn natural_width(&self, t: &Text) -> i32 {
        draw::set_font(FONT, FONT_SIZE);
        let label = draw::width((t.fix)(self.fix)).ceil() as i32;
        draw::set_font(BOLD, FONT_SIZE);
        let tag = draw::width(t.recommended).ceil() as i32;
        2 * BORDER + 2 * ROW_PAD_X + number_width() + 4 + BOX + 10 + label + 24 + tag
    }

    pub fn draw(&self, x: i32, y: i32, w: i32, selected: bool, pal: &Palette, t: &Text) {
        draw_bar(x, y, w, pal.row, selected, pal);
        let fg = colour::contrast(pal.row);
        let right = x + w - BORDER - ROW_PAD_X;
        if self.fix.recommended() {
            // A gold rim that fades inwards, and the word, so that it
            // doesn't rest on seeing the colour.
            for i in 0..RIM {
                let gold = if i < RIM - 1 {
                    pal.gold
                } else {
                    blend(pal.gold, pal.row)
                };
                let o = BORDER + i;
                draw::set_draw_color(col(gold));
                draw::draw_rect(x + o, y + o, w - 2 * o, ROW_H - 2 * o);
            }
            let ty = baseline(BOLD, y);
            draw::set_draw_color(col(fg));
            let tw = draw::width(t.recommended).ceil() as i32;
            draw::draw_text(t.recommended, right - RIM - tw, ty);
        }
        let mut cx = x + BORDER + ROW_PAD_X;
        draw_centred(&self.number, cx, y, fg);
        cx += number_width() + 4;
        draw::set_draw_color(col(fg));
        draw::set_line_style(LineStyle::Solid, 2);
        let top = y + (ROW_H - BOX) / 2;
        draw::draw_rect(cx, top, BOX, BOX);
        if self.ticked {
            let foot = (cx + 7, top + 12);
            draw::draw_line(cx + 4, top + 8, foot.0, foot.1);
            draw::draw_line(foot.0, foot.1, cx + 13, top + 4);
        }
        draw::set_line_style(LineStyle::Solid, 0);
        let ty = baseline(FONT, y);
        draw::set_draw_color(col(fg));
        draw::draw_text((t.fix)(self.fix), cx + BOX + 10, ty);
    }
}
