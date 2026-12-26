//! Links from the clipboard, for `--from-clipboard`: what's asked of the
//! desktop's two clipboards, and what to make of the answers.
//!
//! What's there may well not be a link, and may be a password. So the most
//! that's ever said about anything else is what kind of thing it is.

#[cfg(feature = "wayland")]
pub mod wayland;
pub mod x11;

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::time::Duration;

use crate::cleanup;
use crate::matching::Received;
use crate::schemes;

/// The most that's read: what Linux takes for one command-line argument,
/// which is how the browser gets it, less the nul at its end.
pub const MOST: usize = 128 * 1024 - 1;

/// How long the program that owns a clipboard has to hand it over.
const PATIENCE: Duration = Duration::from_secs(2);

/// Offered beside the text by password managers, so that clipboard
/// histories leave it alone. (KDE's convention, which others follow.)
const SECRET_HINT: &str = "x-kde-passwordManagerHint";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    /// What was copied: Ctrl+C, "Copy link".
    Clipboard,
    /// What was last highlighted.
    Primary,
}

impl Selection {
    pub const BOTH: [Selection; 2] = [Selection::Clipboard, Selection::Primary];

    pub fn from_arg(name: &str) -> Option<Self> {
        match name {
            "clipboard" => Some(Selection::Clipboard),
            "primary" => Some(Selection::Primary),
            _ => None,
        }
    }

    pub fn other(self) -> Self {
        match self {
            Selection::Clipboard => Selection::Primary,
            Selection::Primary => Selection::Clipboard,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Selection::Clipboard => "Clipboard",
            Selection::Primary => "Primary",
        }
    }
}

/// What came of reading a selection.
#[derive(Debug, PartialEq)]
pub enum Answer {
    Text(Vec<u8>),
    Empty,
    /// A password manager's, so not read.
    Secret,
    /// An image, say.
    NotText,
    TooLong,
    TimedOut,
    /// The desktop has no such clipboard.
    #[cfg_attr(not(feature = "wayland"), allow(dead_code))]
    Missing,
}

/// A way to read both selections, without ever waiting for them.
pub trait Clipboards {
    /// Starts reading both afresh. Under Wayland the window must have the
    /// focus: nobody else is told what there is.
    fn read(&mut self);
    /// The next answer, if one has come in.
    fn poll(&mut self) -> Option<(Selection, Answer)>;
    /// Whether answers are still to come.
    fn busy(&self) -> bool;
}

/// The text types to ask for, best first.
const TEXT_TYPES: [&str; 5] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
    "TEXT",
];

/// What to do about a selection on offer in these types.
#[derive(Debug, PartialEq)]
enum Plan {
    Ask(&'static str),
    Settled(Answer),
}

fn plan(types: &[String]) -> Plan {
    if types.iter().any(|t| t == SECRET_HINT) {
        return Plan::Settled(Answer::Secret);
    }
    let offered = |want: &&&str| types.iter().any(|t| t.eq_ignore_ascii_case(want));
    match TEXT_TYPES.iter().find(offered) {
        Some(t) => Plan::Ask(t),
        None => Plan::Settled(Answer::NotText),
    }
}

/// What a selection holds, as the picker shows it.
#[derive(Debug, Clone, PartialEq)]
pub enum Held {
    /// No link, and why not.
    Not(&'static str),
    /// Links, their `text` with any missing `https://` put in; `given` is
    /// always as copied.
    Links(Vec<Received>),
}

pub const READING: Held = Held::Not("reading…");
pub const UNREAD: Held = Held::Not("click this window to read it");

impl Held {
    /// What it is, without saying what's in it.
    pub fn kind(&self) -> &'static str {
        match self {
            Held::Not(why) => why,
            Held::Links(l) if l.len() == 1 => "a link",
            Held::Links(_) => "links",
        }
    }
}

impl From<Answer> for Held {
    fn from(a: Answer) -> Held {
        Held::Not(match a {
            Answer::Text(t) => match links(&t) {
                Some(l) => return Held::Links(l),
                None if t.iter().all(u8::is_ascii_whitespace) => "empty",
                None => "not a URL",
            },
            Answer::Empty => "empty",
            Answer::Secret => "marked secret, so not read",
            Answer::NotText => "not text",
            Answer::TooLong => "too long to be a URL",
            Answer::TimedOut => "no answer from the program it's in",
            Answer::Missing => "not on this desktop",
        })
    }
}

/// The links in `text`: one, or one on each line. `None` if anything else is
/// there. What's round a link goes; the link itself is kept as it is.
fn links(text: &[u8]) -> Option<Vec<Received>> {
    let text = trim(text);
    if text.is_empty() || text.contains(&0) {
        return None;
    }
    let lines: Vec<&[u8]> = text
        .split(|&b| b == b'\n')
        .map(trim)
        .filter(|l| !l.is_empty())
        .collect();
    if let Some(all) = lines.iter().map(|l| link(l)).collect() {
        return Some(all);
    }
    // One link that was wrapped: the picker says so, and can join it up.
    let solid = |l: &&[u8]| !String::from_utf8_lossy(l).contains(char::is_whitespace);
    (schemed(lines[0]) && lines.iter().all(solid)).then(|| link(text).map(|l| vec![l]))?
}

/// Without the whitespace and control characters at either end.
fn trim(mut s: &[u8]) -> &[u8] {
    while let [b, rest @ ..] = s
        && *b <= b' '
    {
        s = rest;
    }
    while let [rest @ .., b] = s
        && *b <= b' '
    {
        s = rest;
    }
    s
}

fn schemed(s: &[u8]) -> bool {
    schemes::accepted(&schemes::raw(&String::from_utf8_lossy(s)))
}

fn link(s: &[u8]) -> Option<Received> {
    let mut link = Received::new(OsString::from_vec(s.to_vec()));
    if !schemed(s) {
        if !is_bare_address(&link.text) {
            return None;
        }
        link.text.insert_str(0, cleanup::DEFAULT_SCHEME);
    }
    url::Url::parse(&link.text).is_ok().then_some(link)
}

/// Endings that mark a lone host name as one, beside those of two letters
/// (countries). Anything else with dots in it could be a password.
const ENDINGS: [&str; 12] = [
    "app", "arpa", "biz", "com", "dev", "edu", "gov", "info", "int", "net", "org", "page",
];

/// Whether `s` is a web address that only lacks its `https://`, as in
/// `example.com/page`. Strict, since what passes is shown on the screen.
fn is_bare_address(s: &str) -> bool {
    if s.contains(char::is_whitespace) {
        return false;
    }
    let end = s.find(['/', '?', '#']).unwrap_or(s.len());
    let (authority, rest) = s.split_at(end);
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => (h, true),
        Some(_) => return false,
        None => (authority, false),
    };
    let more = port || rest.starts_with('/');
    if host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::Ipv4Addr>().is_ok() {
        return more;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let sound = |l: &&str| {
        (1..=63).contains(&l.len())
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars().all(|c| c.is_alphanumeric() || c == '-')
    };
    let last = labels[labels.len() - 1];
    labels.len() > 1
        && labels.iter().all(sound)
        && last.chars().count() > 1
        && (last.chars().all(char::is_alphabetic) || last.starts_with("xn--"))
        && (more
            || labels[0].eq_ignore_ascii_case("www")
            || last.chars().count() == 2
            || ENDINGS.iter().any(|e| last.eq_ignore_ascii_case(e)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    fn found(text: &[u8]) -> Option<Vec<(Vec<u8>, String)>> {
        links(text).map(|l| {
            l.into_iter()
                .map(|l| (l.given.as_bytes().to_vec(), l.text))
                .collect()
        })
    }

    #[test]
    fn links_are_kept_as_copied() {
        for (text, want) in [
            (
                &b"https://Example.org:443/a/../b?x#y"[..],
                &b"https://Example.org:443/a/../b?x#y"[..],
            ),
            (b" \r\n\thttps://example.org/ \n\0", b"https://example.org/"),
            (b"HTTP:\\\\example.org", b"HTTP:\\\\example.org"),
            (b"https://example.org/caf\xe9", b"https://example.org/caf\xe9"),
            (b"file:///tmp/a b.html", b"file:///tmp/a b.html"),
            // Wrapped: left for the clean-ups to join.
            (
                b"https://example.org/a\n   b?c\n",
                b"https://example.org/a\n   b?c",
            ),
        ] {
            let got = found(text).unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(text)));
            assert_eq!(got.len(), 1);
            assert_eq!(got[0].0, want);
            assert_eq!(got[0].1, String::from_utf8_lossy(want));
        }
        let two = found(b"https://example.org/1\r\n\n  example.com/2\n").unwrap();
        assert_eq!(two[0].0, b"https://example.org/1");
        assert_eq!(
            two[1],
            (b"example.com/2".to_vec(), "https://example.com/2".into())
        );
    }

    #[test]
    fn a_missing_scheme_is_only_guessed_for_a_web_address() {
        for s in [
            "example.com",
            "example.com/page?q=1#x",
            "www.example.museum",
            "docs.example.co",
            "example.technology/a",
            "example.org:8443",
            "localhost:8080/x",
            "localhost/x",
            "192.0.2.1/x",
            "bücher.example/x",
        ] {
            assert_eq!(
                found(s.as_bytes()),
                Some(vec![(s.as_bytes().to_vec(), format!("https://{s}"))]),
                "{s}"
            );
        }
        for s in [
            "",
            "  \n",
            "hunter2",
            "correct horse battery staple",
            "correct.horse.battery.staple",
            "me@example.com",
            "me:pw@example.com/",
            "mailto:me@example.com",
            "javascript:alert(1)",
            "example.com is down",
            "see https://example.org/",
            "https://example.org/ and\nmore words here",
            "https://example.org/\nand some prose",
            "/home/me/page.html",
            "1.2.3",
            "192.0.2.1",
            "localhost",
            "a..b/c",
            "-example.com",
            "example.c0m",
            "example.com:x/",
            "eyJhbGci.eyJzdWIi.sig_nature",
            "https://",
            "https://exam\0ple.org/",
            "\u{feff}https://example.org/",
        ] {
            assert_eq!(found(s.as_bytes()), None, "{s:?}");
        }
    }

    #[test]
    fn a_marked_secret_is_never_asked_for() {
        let types = |t: &[&str]| t.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        assert_eq!(
            plan(&types(&["text/plain", "x-kde-passwordManagerHint"])),
            Plan::Settled(Answer::Secret)
        );
        assert_eq!(
            plan(&types(&[
                "text/html",
                "text/plain",
                "TEXT",
                "text/plain;charset=UTF-8"
            ])),
            Plan::Ask("text/plain;charset=utf-8")
        );
        assert_eq!(plan(&types(&["image/png"])), Plan::Settled(Answer::NotText));
    }

    #[test]
    fn what_is_not_a_link_is_never_quoted() {
        for a in [
            Answer::Text(b"hunter2".to_vec()),
            Answer::Text(b"".to_vec()),
            Answer::Secret,
            Answer::TooLong,
        ] {
            let Held::Not(why) = Held::from(a) else {
                panic!("not a link")
            };
            assert!(!why.contains("hunter2"));
        }
    }
}
