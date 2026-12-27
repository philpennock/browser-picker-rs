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

/// Whether a line may break either side of `c`, as in Chinese and Japanese, which
/// have no spaces between words.
fn breaks_anywhere(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff00}'..='\u{ff60}')
}

/// Whether `c` mustn't start a line: closing marks, and the small and long
/// kana that belong to the letter before them.
fn stays_with_the_last(c: char) -> bool {
    " 、。，．：；！？）」』】〕ぁぃぅぇぉっゃゅょァィゥェォッャュョー".contains(c)
}

/// Wraps like a Tk label with `-wraplength`: at spaces where possible,
/// or beside Chinese and Japanese letters; otherwise mid-word.
fn wrap(text: &str, max: f64, width: impl Fn(&str) -> f64) -> Vec<String> {
    let mut lines = Vec::new();
    let mut buf = [0u8; 4];
    for para in text.split('\n') {
        let mut line = String::new();
        let mut w = 0.0;
        let mut after_space: Option<usize> = None;
        for c in para.chars() {
            let cw = width(c.encode_utf8(&mut buf));
            let cjk = breaks_anywhere(c);
            if cjk && !stays_with_the_last(c) && !line.is_empty() {
                after_space = Some(line.len());
            }
            if w + cw > max && !line.is_empty() && !stays_with_the_last(c) {
                // Break at the last space, unless the word after it is
                // already long (a URL): then splitting the word wastes less.
                let word_w = after_space.map(|i| width(&line[i..]));
                match after_space {
                    Some(i) if i > 0 && i < line.len() && word_w.is_some_and(|ww| ww < max / 2.0) => {
                        let rest = line.split_off(i);
                        lines.push(line.trim_end().to_string());
                        line = rest;
                        w = width(&line);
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
            if c == ' ' || cjk {
                after_space = Some(line.len());
            }
        }
        lines.push(line);
    }
    lines
}

/// `items` with `between` them, starting another line rather than breaking one
/// up: "Esc: cancel" reads badly over two.
pub fn fill(items: &[String], between: &str, max: f64, width: impl Fn(&str) -> f64) -> String {
    let mut out = String::new();
    let mut line = 0.0;
    for i in items {
        let w = width(i);
        if out.is_empty() {
            line = w;
        } else if line + width(between) + w <= max {
            out += between;
            line += width(between) + w;
        } else {
            out.push('\n');
            line = w;
        }
        out += i;
    }
    out
}

/// The width of `s` in the current font, as `wrap` counts it: letter by letter.
pub fn width(s: &str) -> f64 {
    let mut buf = [0u8; 4];
    s.chars().map(|c| draw::width(c.encode_utf8(&mut buf))).sum()
}

/// Has the fonts for these letters loaded now, not when a message first needs
/// them: Pango opens a font when it looks for a letter in it.
pub fn load_fonts(letters: &str) {
    for font in [FONT, BOLD] {
        draw::set_font(font, FONT_SIZE);
        width(letters);
    }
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
            lines: wrap(text, WRAP.into(), draw::width),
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

    fn letters(s: &str) -> f64 {
        s.chars().count() as f64
    }

    #[test]
    fn text_wraps_at_spaces_or_between_cjk_letters() {
        for (text, want) in [
            ("one two three", &["one two", "three"][..]),
            // A long word is split instead of leaving a line half empty.
            ("a bbbbbbbbbbbb", &["a bbbbbbb", "bbbbb"]),
            ("リンクをコピーしてください", &["リンクをコピーして", "ください"]),
            // Never a full stop or a long mark at the start of a line.
            ("あいうえおかきくけ。こ", &["あいうえおかきくけ。", "こ"]),
            ("あいうえおかきくコーヒー", &["あいうえおかきくコー", "ヒー"]),
            ("未能打开此链接因为：没有", &["未能打开此链接因为：", "没有"]),
            // Nor a word of Latin letters broken, if it needn't be.
            ("先頭にあるhttps:を", &["先頭にある", "https:を"]),
            ("a\nb", &["a", "b"]),
        ] {
            assert_eq!(wrap(text, 9.0, letters), want, "{text}");
        }
    }

    #[test]
    fn hints_start_a_line_rather_than_being_broken_up() {
        let items = ["12345", "123", "1234567890", "1"].map(String::from);
        assert_eq!(fill(&items, " · ", 11.0, letters), "12345 · 123\n1234567890\n1");
        assert_eq!(fill(&items[..1], " · ", 2.0, letters), "12345");
        assert_eq!(fill(&[], " · ", 2.0, letters), "");
    }
}
