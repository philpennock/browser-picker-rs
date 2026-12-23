//! The coloured bar for each target.

use fltk::draw;
use fltk::enums::Font;
use fltk::image::SharedImage;
use fltk::prelude::*;

use super::look::{Palette, col};
use super::text::{BOLD, FONT, FONT_SIZE};
use crate::browsers::ICON_SIZE;
use crate::colour::Rgb;

pub const BORDER: i32 = 3; // selection frame round each row
pub const ROW_PAD_X: i32 = 6;
pub const ROW_PAD_Y: i32 = 4;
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

impl Row {
    pub fn natural_width(&self) -> i32 {
        draw::set_font(FONT, FONT_SIZE);
        let label = draw::width(&self.label).ceil() as i32;
        let icons = self.icons.len() as i32 * (ICON_SIZE + 4);
        2 * BORDER + 2 * ROW_PAD_X + 2 * number_width() + icons + label + 12
    }

    pub fn draw(&self, x: i32, y: i32, w: i32, selected: bool, pal: &Palette) {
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
