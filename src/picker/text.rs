//! Text in the picker: fonts, wrapping, and links without their secrets.

use std::ops::Range;

use fltk::draw;
use fltk::enums::Font;

use super::look::col;
use crate::cleanup::invisible;
use crate::colour::Rgb;
use crate::quote::printable;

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

/// A link without what the picker hides until asked: its password, query and
/// fragment, any of which can carry a token, so none ends up on a shared
/// screen or in a screenshot. `None` if there's nothing to hide.
///
/// Works on the link as written, not a parsed copy, so that what's odd about
/// it still shows. It reads it as a browser would, though: `\` is a slash,
/// and slashes after the scheme are optional (`https:\\me:pw@host/`).
pub fn hide_secrets(link: &[u8]) -> Option<Vec<u8>> {
    let mut out = link.to_vec();
    if let Some(cut) = link.iter().position(|b| b"?#".contains(b)) {
        out.truncate(cut + 1);
        out.extend("…".as_bytes());
    }
    let find = |r: Range<usize>, set: &[u8]| link[r].iter().position(|b| set.contains(b));
    if let Some(colon) = find(0..link.len(), b":") {
        let scheme = &link[link.iter().take_while(|&&b| b <= b' ').count()..colon];
        let slashes = link[colon + 1..]
            .iter()
            .take_while(|b| b"/\\\t\r\n".contains(b))
            .count();
        let start = colon + 1 + slashes;
        let end = find(start..link.len(), b"/\\?#").map_or(link.len(), |i| start + i);
        // Only http(s) links have user information: a file's path may well
        // hold a colon and an `@`.
        if (scheme.eq_ignore_ascii_case(b"http") || scheme.eq_ignore_ascii_case(b"https"))
            && let Some(at) = link[start..end].iter().rposition(|&b| b == b'@')
            && let Some(pw) = find(start..start + at, b":")
        {
            out.splice(start + pw + 1..start + at, "…".bytes());
        }
    }
    (out != link).then_some(out)
}

/// A link as text to draw, with whatever can't be seen or isn't text
/// spelled out: `\xe9` for a byte that isn't UTF-8, `\u202e` for an
/// invisible character.
pub fn shown(link: &[u8]) -> String {
    let mut out = String::with_capacity(link.len());
    for chunk in link.utf8_chunks() {
        for c in printable(chunk.valid()).chars() {
            // U+FFFD as well: few fonts have it.
            if invisible(c) || c == '\u{fffd}' {
                out += &format!("\\u{:04x}", c as u32);
            } else {
                out.push(c);
            }
        }
        for b in chunk.invalid() {
            out += &format!("\\x{b:02x}");
        }
    }
    out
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
                Some(r"https:\\me:…@example.org/p"),
            ),
            ("https:me:hunter2@example.org", Some("https:me:…@example.org")),
            (
                " HTTP:/\\\t/me:a@b:c@example.org",
                Some(" HTTP:/\\\t/me:…@example.org"),
            ),
            ("https://example.org\\a:b@c", None),
            ("file:///tmp/a:b@c", None),
            ("https://me@example.org/", None),
            ("https://Example.org:443/a/../b", None),
            (
                "https://example.org/a@b:c?x=1",
                Some("https://example.org/a@b:c?…"),
            ),
            ("file:///tmp/x.html", None),
        ] {
            let hidden = hide_secrets(url.as_bytes()).map(|h| String::from_utf8(h).unwrap());
            assert_eq!(hidden.as_deref(), shown, "{url}");
            // We see a password exactly where a browser would.
            let password = url::Url::parse(url).unwrap().password().is_some();
            assert_eq!(hidden.is_some_and(|h| h.contains(":…@")), password, "{url}");
        }
    }

    #[test]
    fn what_cannot_be_seen_is_spelled_out() {
        assert_eq!(shown("https://example.org/é".as_bytes()), "https://example.org/é");
        assert_eq!(shown(b"/caf\xe9\n\t"), r"/caf\xe9\n\t");
        assert_eq!(
            shown("a\u{202e}b\u{200b}\u{fffd}".as_bytes()),
            r"a\u202eb\u200b\ufffd"
        );
    }
}
