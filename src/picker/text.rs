//! Text in the picker: fonts, wrapping, and links without their secrets.

use fltk::draw;
use fltk::enums::Font;

use super::look::col;
use crate::colour::Rgb;

pub const FONT: Font = Font::Helvetica;
pub const BOLD: Font = Font::HelveticaBold;
pub const MONO: Font = Font::Courier;
pub const FONT_SIZE: i32 = 14;
pub const MONO_SIZE: i32 = 13;

pub const WRAP: i32 = 480; // text wraps at this width

pub fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(n - 1).collect();
        out.push('…');
        out
    }
}

/// A link as the picker shows it until asked: without a password, query or
/// fragment, any of which can carry a token, so none ends up on a shared
/// screen or in a screenshot. `None` if there's nothing to hide. Works on the
/// parsed form, in which `?` and `#` mark the query and fragment, and the
/// last `@` before the path ends the user information: links arrive written
/// in other ways (`https:\\me:pw@host/`), and what's opened stays as it was.
pub fn hide_secrets(url: &str) -> Option<String> {
    let url = url::Url::parse(url).map_or_else(|_| url.to_string(), String::from);
    let mut out = url.clone();
    if let Some(cut) = out.find(['?', '#']) {
        out.truncate(cut + 1);
        out.push('…');
    }
    if let Some(start) = out.find("://").map(|i| i + 3) {
        let end = out[start..]
            .find(['/', '?', '#'])
            .map_or(out.len(), |i| start + i);
        if let Some(at) = out[start..end].rfind('@').map(|i| start + i)
            && let Some(colon) = out[start..at].find(':').map(|i| start + i)
        {
            out.replace_range(colon + 1..at, "…");
        }
    }
    (out != url).then_some(out)
}

/// Wraps like a Tk label with `-wraplength`: at spaces where possible,
/// otherwise mid-word. The font must already be set.
pub fn wrap(text: &str, max: i32) -> Vec<String> {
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
pub struct TextBlock {
    pub lines: Vec<String>,
    pub font: Font,
    pub size: i32,
    pub colour: Rgb,
    pub y: i32,
    pub line_h: i32,
}

impl TextBlock {
    pub fn new(text: &str, font: Font, size: i32, colour: Rgb, y: i32) -> Self {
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
    pub fn height(&self) -> i32 {
        self.line_h * self.lines.len() as i32
    }
    pub fn width(&self) -> i32 {
        draw::set_font(self.font, self.size);
        self.lines
            .iter()
            .map(|l| draw::width(l).ceil() as i32)
            .max()
            .unwrap_or(0)
    }
    pub fn draw(&self, x: i32) {
        draw::set_font(self.font, self.size);
        draw::set_draw_color(col(self.colour));
        let descent = draw::descent();
        for (i, l) in self.lines.iter().enumerate() {
            draw::draw_text(l, x, self.y + self.line_h * (i as i32 + 1) - descent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_shown_without_their_secrets() {
        for (url, shown) in [
            ("https://example.org/path", None),
            (
                "https://example.org/p?token=abc#top",
                Some("https://example.org/p?…"),
            ),
            (
                "https://example.org/p#access_token=abc",
                Some("https://example.org/p#…"),
            ),
            (
                "https://me:hunter2@example.org/p",
                Some("https://me:…@example.org/p"),
            ),
            (
                "https://me:pw@example.org/?q=1",
                Some("https://me:…@example.org/?…"),
            ),
            // However it's written, a browser sees a password here.
            (
                r"https:\\me:hunter2@example.org/p",
                Some("https://me:…@example.org/p"),
            ),
            ("https:me:hunter2@example.org", Some("https://me:…@example.org/")),
            ("https://me@example.org/", None),
            ("https://Example.org:443/a/../b", None),
            (
                "https://example.org/a@b:c?x=1",
                Some("https://example.org/a@b:c?…"),
            ),
            ("file:///tmp/x.html", None),
        ] {
            assert_eq!(hide_secrets(url).as_deref(), shown, "{url}");
        }
    }
}
