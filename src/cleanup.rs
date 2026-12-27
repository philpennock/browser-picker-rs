//! What can be wrong with a link, and the clean-ups the picker offers for
//! it. `malformed` decides whether a rule may open a link without asking.
//! Nothing here changes a link until the user asks: links otherwise reach
//! the browser as received.
//!
//! A link is split into tokens once (`scan`), each either plain or an
//! instance of one problem. A clean-up drops or rewrites the tokens of its
//! problem and copies the rest, so clean-ups can't disturb each other.

use std::ffi::{OsStr, OsString};
use std::ops::Range;
use std::os::unix::ffi::{OsStrExt, OsStringExt};

use crate::browsers::TRACKING;
use crate::lang::Place;
use crate::launch;
use crate::matching::Received;
use crate::schemes;

/// What a link copied without its scheme most likely had.
pub const DEFAULT_SCHEME: &str = "https://";

/// Something about a link that a clean-up could change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// No scheme at the start, so not something to open. Only a link from the
    /// clipboard can lack one.
    NoScheme,
    /// Bytes that aren't UTF-8.
    BadBytes,
    /// A line break with spaces beside it, inside the link. Browsers drop the
    /// break but keep the spaces.
    Wrapped,
    /// Other whitespace with a line break or tab in it, inside the link.
    Breaks,
    /// Control characters other than whitespace.
    Controls,
    /// Characters that don't show, or that reorder those that do.
    Invisible,
    /// Whitespace, or what browsers trim like it, before or after the link.
    Ends,
    /// Tracking parameters in the query.
    Tracking,
}

/// One clean-up, as ticked in the picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fix {
    /// The one that's on from the start: without it there's no link.
    Scheme,
    EscapeBytes,
    ReplaceBytes,
    Breaks,
    Controls,
    Invisible,
    Ends,
    Tracking,
}

#[cfg(test)]
pub const FIXES: [Fix; 8] = [
    Fix::Scheme,
    Fix::EscapeBytes,
    Fix::ReplaceBytes,
    Fix::Breaks,
    Fix::Controls,
    Fix::Invisible,
    Fix::Ends,
    Fix::Tracking,
];

const PROBLEMS: [Problem; 8] = [
    Problem::NoScheme,
    Problem::BadBytes,
    Problem::Wrapped,
    Problem::Breaks,
    Problem::Controls,
    Problem::Invisible,
    Problem::Ends,
    Problem::Tracking,
];

impl Problem {
    /// Whether the link is malformed: worth a warning, and a confirmation to
    /// open it as it is. Whitespace is common in copied links and browsers
    /// have rules for it, so it only counts where those go wrong.
    pub fn serious(self) -> bool {
        matches!(
            self,
            Problem::NoScheme | Problem::BadBytes | Problem::Wrapped | Problem::Controls | Problem::Invisible
        )
    }

    fn fixes(self) -> &'static [Fix] {
        match self {
            Problem::NoScheme => &[Fix::Scheme],
            Problem::BadBytes => &[Fix::EscapeBytes, Fix::ReplaceBytes],
            Problem::Wrapped | Problem::Breaks => &[Fix::Breaks],
            Problem::Controls => &[Fix::Controls],
            Problem::Invisible => &[Fix::Invisible],
            Problem::Ends => &[Fix::Ends],
            Problem::Tracking => &[Fix::Tracking],
        }
    }
}

impl Fix {
    /// Part of the one-key clean-up. The others are matters of taste, or lose
    /// something.
    pub fn recommended(self) -> bool {
        !matches!(self, Fix::ReplaceBytes | Fix::Tracking)
    }
}

/// A set of clean-ups.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Fixes(u8);

impl Fixes {
    pub fn has(self, f: Fix) -> bool {
        self.0 & (1 << f as u8) != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Ticks or unticks `f`. Bad bytes can be escaped or replaced, not both.
    fn flip(&mut self, f: Fix) {
        self.0 ^= 1 << f as u8;
        let other = match f {
            Fix::EscapeBytes => Fix::ReplaceBytes,
            Fix::ReplaceBytes => Fix::EscapeBytes,
            _ => return,
        };
        self.0 &= !(1 << other as u8);
    }
}

impl FromIterator<Fix> for Fixes {
    fn from_iter<I: IntoIterator<Item = Fix>>(it: I) -> Self {
        Fixes(it.into_iter().fold(0, |set, f| set | 1 << f as u8))
    }
}

/// Characters that take no space, or change the order the rest are shown in:
/// what's opened isn't what it looks like. Not the zero-width joiners, which
/// Persian, several Indic scripts and emoji need.
pub fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{feff}'
    )
}

/// Whether whitespace `c` breaks a link up, as plain spaces don't: tabs and
/// all kinds of line break.
fn breaks(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// The link in order, as problems and the plain stretches between them.
fn scan(link: &[u8]) -> Vec<(Option<Problem>, Range<usize>)> {
    // `None` is a stretch that isn't UTF-8 (at most three bytes: what the
    // standard replaces with one U+FFFD).
    let mut chars: Vec<(Option<char>, Range<usize>)> = Vec::with_capacity(link.len());
    let mut at = 0;
    for chunk in link.utf8_chunks() {
        for c in chunk.valid().chars() {
            chars.push((Some(c), at..at + c.len_utf8()));
            at += c.len_utf8();
        }
        if !chunk.invalid().is_empty() {
            chars.push((None, at..at + chunk.invalid().len()));
            at += chunk.invalid().len();
        }
    }
    let seen = |c: &(Option<char>, _)| {
        c.0.is_none_or(|c| !(c.is_whitespace() || c.is_control() || invisible(c)))
    };
    let start = chars.iter().position(seen).unwrap_or(chars.len());
    let end = chars.iter().rposition(seen).map_or(start, |i| i + 1);

    let mut out: Vec<(Option<Problem>, Range<usize>)> = Vec::new();
    let mut add = |kind: Option<Problem>, r: Range<usize>| match out.last_mut() {
        // These run together.
        Some((last, to)) if *last == kind && matches!(kind, None | Some(Problem::Ends)) => to.end = r.end,
        _ => out.push((kind, r)),
    };
    let mut i = 0;
    while i < chars.len() {
        let (c, r) = chars[i].clone();
        let outside = i < start || i >= end;
        i += 1;
        let kind = match c {
            None => Some(Problem::BadBytes),
            // Browsers trim ASCII control characters along with spaces.
            Some(c) if outside && (c.is_whitespace() || c < ' ') => Some(Problem::Ends),
            Some(c) if c.is_whitespace() => {
                let run = chars[i - 1..end]
                    .iter()
                    .take_while(|(c, _)| c.is_some_and(char::is_whitespace));
                if run.clone().any(|(c, _)| c.is_some_and(breaks)) {
                    let dropped = |c: Option<char>| matches!(c, Some('\t' | '\n' | '\r'));
                    let wrapped = run.clone().any(|(c, _)| matches!(c, Some('\n' | '\r')))
                        && !run.clone().all(|(c, _)| dropped(*c));
                    let kind = if wrapped {
                        Problem::Wrapped
                    } else {
                        Problem::Breaks
                    };
                    i += run.count() - 1;
                    add(Some(kind), r.start..chars[i - 1].1.end);
                    continue;
                }
                // Plain spaces are left alone.
                None
            }
            Some(c) if c.is_control() => Some(Problem::Controls),
            Some(c) if invisible(c) => Some(Problem::Invisible),
            Some(_) => None,
        };
        add(kind, r);
    }
    out
}

/// Whether `link` is malformed, as `Cleaner::needs_confirming` has it: then
/// even a rule doesn't open it without asking, unless it bypasses that.
pub fn malformed(link: &OsStr) -> bool {
    let bad = |(kind, _): &(Option<Problem>, _)| kind.is_some_and(Problem::serious);
    scan(link.as_bytes()).iter().any(bad)
}

/// As a browser would see it, so despite a line break in its middle, say.
fn has_scheme(link: &[u8]) -> bool {
    url::Url::parse(&String::from_utf8_lossy(link)).is_ok_and(|u| schemes::accepted(u.scheme()))
}

/// Adds `https://` to a link that has no scheme. The picker makes the same
/// change to copied links by default. Returns true if the link was changed.
pub fn add_scheme(link: &mut Received) -> bool {
    let missing = !has_scheme(link.given.as_bytes());
    if missing {
        let mut given = OsString::from(DEFAULT_SCHEME);
        given.push(&link.given);
        *link = Received::new(given);
    }
    missing
}

/// The query's place in the link, without its `?`.
fn query(link: &[u8]) -> Option<Range<usize>> {
    let end = link.iter().position(|&b| b == b'#').unwrap_or(link.len());
    let start = link[..end].iter().position(|&b| b == b'?')?;
    Some(start + 1..end)
}

/// Whether a query parameter (`name=value`) is one of `TRACKING`.
fn is_tracking(param: &[u8]) -> bool {
    let name = param.split(|&b| b == b'=').next().unwrap_or_default();
    let name = name.to_ascii_lowercase();
    TRACKING.iter().any(|t| match t.strip_suffix('*') {
        Some(start) => name.starts_with(start.as_bytes()),
        None => name == t.as_bytes(),
    })
}

fn apply(link: &[u8], fixes: Fixes) -> Vec<u8> {
    let mut out = Vec::with_capacity(link.len());
    if fixes.has(Fix::Scheme) && !has_scheme(link) {
        out.extend(DEFAULT_SCHEME.as_bytes());
    }
    for (kind, r) in scan(link) {
        let bytes = &link[r];
        match kind {
            Some(Problem::BadBytes) if fixes.has(Fix::EscapeBytes) => {
                out.extend(bytes.iter().flat_map(|b| format!("%{b:02X}").into_bytes()));
            }
            Some(Problem::BadBytes) if fixes.has(Fix::ReplaceBytes) => {
                out.extend("\u{fffd}".as_bytes());
            }
            Some(p) if p != Problem::BadBytes && fixes.has(p.fixes()[0]) => {}
            _ => out.extend(bytes),
        }
    }
    if fixes.has(Fix::Tracking)
        && let Some(q) = query(&out)
    {
        let params = out[q.clone()].split(|&b| b == b'&');
        let kept: Vec<&[u8]> = params.clone().filter(|p| !is_tracking(p)).collect();
        if kept.len() < params.count() {
            let kept = kept.join(&b'&');
            // With nothing left, the `?` goes too.
            let from = if kept.is_empty() { q.start - 1 } else { q.start };
            out.splice(from..q.end, kept);
        }
    }
    out
}

/// A problem found, with how often and where, over all the links. Putting it
/// in words is for `lang`.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub problem: Problem,
    pub count: usize,
    /// Parts of the link it's in, each once.
    pub places: Vec<Place>,
    /// The bytes, characters or names, each once.
    pub items: Vec<String>,
}

impl Found {
    fn add(&mut self, place: Place, items: impl IntoIterator<Item = String>) {
        self.count += 1;
        if !self.places.contains(&place) {
            self.places.push(place);
        }
        for i in items {
            if !self.items.contains(&i) {
                self.items.push(i);
            }
        }
    }
}

/// Everything found in `links`, worst first.
fn survey(links: &[OsString]) -> Vec<Found> {
    let mut all = PROBLEMS.map(|problem| Found {
        problem,
        count: 0,
        places: Vec::new(),
        items: Vec::new(),
    });
    for link in links {
        let link = link.as_bytes();
        let query = query(link);
        if !has_scheme(link) {
            all[Problem::NoScheme as usize].add(Place::Start, []);
        }
        for (kind, r) in scan(link) {
            let Some(kind) = kind else { continue };
            let bytes = &link[r.clone()];
            let items: Vec<String> = match kind {
                Problem::BadBytes => {
                    let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
                    vec![hex.join(" ")]
                }
                _ => String::from_utf8_lossy(bytes)
                    .chars()
                    .map(|c| format!("U+{:04X}", c as u32))
                    .collect(),
            };
            let place = match &query {
                _ if kind == Problem::Ends => {
                    if r.start == 0 {
                        Place::Start
                    } else {
                        Place::End
                    }
                }
                Some(q) if r.start >= q.start && r.start < q.end => Place::Query,
                Some(q) if r.start < q.start => Place::Address,
                None if !link[..r.start].contains(&b'#') => Place::Address,
                _ => Place::Fragment,
            };
            all[kind as usize].add(place, items);
        }
        for p in query.map_or(&[][..], |q| &link[q]).split(|&b| b == b'&') {
            if is_tracking(p) {
                let name = p.split(|&b| b == b'=').next().unwrap_or_default();
                all[Problem::Tracking as usize]
                    .add(Place::Query, [String::from_utf8_lossy(name).into_owned()]);
            }
        }
    }
    all.into_iter().filter(|f| f.count > 0).collect()
}

/// The links about to be opened, and the clean-ups the user has chosen.
pub struct Cleaner {
    received: Vec<OsString>,
    /// `received` with `fixes` applied.
    links: Vec<OsString>,
    /// What's wrong with `received`.
    found: Vec<Found>,
    /// What's still wrong with `links`.
    left: Vec<Found>,
    fixes: Fixes,
    /// What `toggle` turns on: the recommended ones, or the user's last pick.
    ready: Fixes,
    /// For links that are too long to open: what makes them short enough.
    shorter: Option<Fixes>,
}

impl Cleaner {
    pub fn new(received: Vec<OsString>) -> Self {
        let found = survey(&received);
        let mut c = Cleaner {
            links: received.clone(),
            received,
            left: found.clone(),
            found,
            fixes: Fixes::default(),
            ready: Fixes::default(),
            shorter: None,
        };
        c.ready = c.offered().into_iter().filter(|f| f.recommended()).collect();
        if c.ready.has(Fix::Scheme) {
            c.set([Fix::Scheme].into_iter().collect());
        }
        if c.too_long() {
            // Tracking tags only if the rest isn't enough. Not replacing bad
            // bytes, which loses what they were.
            let and_tags = Fixes(c.ready.0 | 1 << Fix::Tracking as u8);
            let fits = |f: &Fixes| launch::size(&c.with(*f)) <= launch::LONGEST;
            c.shorter = [c.ready, and_tags].into_iter().find(fits);
            c.ready = c.shorter.unwrap_or(c.ready);
        }
        c
    }

    /// Whether `links` are more than a browser is given.
    pub fn too_long(&self) -> bool {
        launch::size(&self.links) > launch::LONGEST
    }

    /// Whether `shorten` would mend that.
    pub fn can_shorten(&self) -> bool {
        self.shorter.is_some()
    }

    /// Whether they're only too long for being cleaned up.
    pub fn grew_too_long(&self) -> bool {
        self.too_long() && launch::size(&self.received) <= launch::LONGEST
    }

    /// Makes the links short enough to open, if that can be done.
    pub fn shorten(&mut self) {
        if let Some(f) = self.shorter {
            self.ready = f;
            self.set(f);
        }
    }

    /// The links as they'd be opened now.
    pub fn links(&self) -> &[OsString] {
        &self.links
    }

    pub fn found(&self) -> &[Found] {
        &self.found
    }

    pub fn left(&self) -> &[Found] {
        &self.left
    }

    /// What's malformed about `links`.
    pub fn alarming(&self) -> impl Iterator<Item = &Found> {
        self.left.iter().filter(|f| f.problem.serious())
    }

    /// The rest that's worth saying: what we'd recommend a clean-up for, and
    /// what the user has picked one for, as `toggle` would do that again.
    pub fn untidy(&self) -> impl Iterator<Item = &Found> {
        let wanted = |fix: &Fix| fix.recommended() || self.ready.has(*fix);
        self.left
            .iter()
            .filter(move |f| !f.problem.serious() && f.problem.fixes().iter().any(wanted))
    }

    /// The clean-ups that would do something, in the order to list them.
    pub fn offered(&self) -> Vec<Fix> {
        let mut all: Vec<Fix> = self
            .found
            .iter()
            .flat_map(|f| f.problem.fixes())
            .copied()
            .collect();
        // One fix serves both kinds of line break, which are listed together.
        all.dedup();
        all
    }

    pub fn ticked(&self, f: Fix) -> bool {
        self.fixes.has(f)
    }

    /// Whether the user has a clean-up on.
    pub fn cleaned(&self) -> bool {
        !self.fixes.is_empty()
    }

    /// Whether all there is to the clean-up is a scheme put in front.
    pub fn only_scheme(&self) -> bool {
        self.fixes == [Fix::Scheme].into_iter().collect()
    }

    /// Whether `toggle` would do anything.
    pub fn can_toggle(&self) -> bool {
        !self.ready.is_empty()
    }

    /// Whether what `toggle` would do is undo.
    pub fn toggles_off(&self) -> bool {
        self.cleaned() && self.fixes == self.ready
    }

    /// Whether these can be opened at all: each has its scheme.
    pub fn openable(&self) -> bool {
        self.left.iter().all(|f| f.problem != Problem::NoScheme)
    }

    /// Whether what would be opened is malformed, so opening it needs a
    /// deliberate confirmation.
    pub fn needs_confirming(&self) -> bool {
        self.alarming().next().is_some()
    }

    /// Between the links as received and cleaned up.
    pub fn toggle(&mut self) {
        let to = if self.toggles_off() {
            Fixes::default()
        } else {
            self.ready
        };
        self.set(to);
    }

    /// Ticks or unticks one clean-up.
    pub fn flip(&mut self, f: Fix) {
        let mut to = self.fixes;
        to.flip(f);
        if !to.is_empty() {
            self.ready = to;
        }
        self.set(to);
    }

    fn set(&mut self, fixes: Fixes) {
        self.fixes = fixes;
        self.links = self.with(fixes);
        self.left = survey(&self.links);
    }

    /// Always from the links as received, so that undoing is exact.
    fn with(&self, fixes: Fixes) -> Vec<OsString> {
        self.received
            .iter()
            .map(|l| {
                if fixes.is_empty() {
                    l.clone()
                } else {
                    OsString::from_vec(apply(l.as_bytes(), fixes))
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleaner(links: &[&[u8]]) -> Cleaner {
        Cleaner::new(links.iter().map(|l| OsString::from_vec(l.to_vec())).collect())
    }

    fn first(c: &Cleaner) -> String {
        c.links()[0].to_str().expect("clean").to_string()
    }

    /// What the one-key clean-up makes of `link`.
    fn cleaned(link: &[u8]) -> String {
        let mut c = cleaner(&[link]);
        c.toggle();
        let out = first(&c);
        c.toggle();
        assert_eq!(c.links()[0].as_bytes(), link, "undone exactly");
        out
    }

    /// The one-key clean-up does what it must to make a link short enough,
    /// and no more.
    #[test]
    fn links_that_are_too_long_are_shortened() {
        let (few, many) = ("a".repeat(20_000), "a".repeat(30_000));
        let spaces = " ".repeat(9_000);
        for (link, want) in [
            (
                format!("https://example.org/{few}?utm_id=1{spaces}"),
                Some(format!("https://example.org/{few}?utm_id=1")),
            ),
            (
                format!("https://example.org/{few}?utm_id={few}&b=1 "),
                Some(format!("https://example.org/{few}?b=1")),
            ),
            (format!("https://example.org/{many}?utm_id=1 "), None),
            (format!("https://example.org/{many}"), None),
        ] {
            let mut c = cleaner(&[link.as_bytes()]);
            assert!(c.too_long() && !c.grew_too_long());
            assert_eq!(c.can_shorten(), want.is_some());
            c.shorten();
            assert_eq!(c.too_long(), want.is_none());
            assert!(first(&c) == want.unwrap_or(link), "not as wanted");
        }
        // Each bad byte becomes three.
        let mut link = b"https://example.org/".to_vec();
        link.resize(20_000, 0xff);
        let mut c = cleaner(&[&link]);
        assert!(!c.too_long());
        c.toggle();
        assert!(c.too_long() && c.grew_too_long() && !c.can_shorten());
        c.toggle();
        assert!(!c.too_long());
    }

    #[test]
    fn recommended_clean_ups() {
        for (link, want) in [
            // Bad bytes keep their value; half a character counts too.
            (
                &b"https://example.org/caf\xe9?q=\xff"[..],
                "https://example.org/caf%E9?q=%FF",
            ),
            (b"https://example.org/\xe2\x82/x", "https://example.org/%E2%82/x"),
            // A wrapped link: the break goes, with the spaces round it.
            (
                b"https://example.org/a/ \r\n   b?c=\n1",
                "https://example.org/a/b?c=1",
            ),
            // Other spaces inside stay.
            (b"https://example.org/a b  c", "https://example.org/a b  c"),
            (b"https://example.org/a\tb\x1bc", "https://example.org/abc"),
            (b" \t\nhttps://example.org/ \n", "https://example.org/"),
            (
                "https://example.org/ \u{200b} \u{feff}\n".as_bytes(),
                "https://example.org/",
            ),
            (
                "https://example.org/a\u{202e}b\u{200b}c\u{feff}".as_bytes(),
                "https://example.org/abc",
            ),
            // Valid text of any script is left alone, joiners included.
            (
                "https://example.org/می\u{200c}خواهم/é".as_bytes(),
                "https://example.org/می\u{200c}خواهم/é",
            ),
            // Tracking tags aren't part of it.
            (
                b"https://example.org/?utm_source=x\n",
                "https://example.org/?utm_source=x",
            ),
        ] {
            assert_eq!(cleaned(link), want, "{}", String::from_utf8_lossy(link));
        }
    }

    #[test]
    fn a_missing_scheme_is_put_in_from_the_start() {
        let mut c = cleaner(&[b"example.org/a", b"http://example.org/b"]);
        let both = |c: &Cleaner| c.links().join(std::ffi::OsStr::new(" "));
        assert_eq!(both(&c), "https://example.org/a http://example.org/b");
        assert!(c.only_scheme() && c.openable() && !c.needs_confirming());
        c.toggle();
        assert_eq!(both(&c), "example.org/a http://example.org/b");
        assert!(!c.openable() && c.needs_confirming());
        c.toggle();
        assert!(c.openable());

        // With more to mend, the key mends it before it undoes anything.
        let mut c = cleaner(&[b"example.org/caf\xe9"]);
        assert!(c.needs_confirming() && c.openable());
        c.toggle();
        assert_eq!(first(&c), "https://example.org/caf%E9");
        c.toggle();
        assert!(!c.cleaned());
    }

    #[test]
    fn only_malformed_links_need_confirming() {
        let needs = |l: &[u8]| {
            let c = cleaner(&[l]);
            assert_eq!(c.links().iter().any(|l| malformed(l)), c.needs_confirming());
            c.needs_confirming()
        };
        assert!(needs(b"https://example.org/\xe9"));
        assert!(needs(b"https://example.org/a\x1bb"));
        assert!(needs("https://example.org/a\u{202e}b".as_bytes()));
        assert!(!needs(b"https://example.org/"));
        // Out of sight at the end is still part of the address.
        assert!(needs("https://example.org/a\u{200b} \n".as_bytes()));
        assert!(needs(b"https://example.org/a\x7f"));
        // A line break with spaces beside it does: browsers keep the spaces.
        for w in ["\n  ", " \n", "\t \r\n", "\n\u{a0}"] {
            let l = format!("https://example.org/a{w}b");
            assert!(needs(l.as_bytes()), "{l:?}");
        }
        let mut c = cleaner(&[b"https://example.org/a\n  b\nc\td"]);
        assert_eq!(c.offered(), [Fix::Breaks]);
        c.toggle();
        assert!(!c.needs_confirming());
        assert_eq!(first(&c), "https://example.org/abcd");
        // Other whitespace never does, wherever it is.
        for w in [
            " ", "\t", "\n", "\r\n\t", "\x0b", "\x0c", "\u{85}", "\u{a0}", "\u{2028}", "\u{3000}",
        ] {
            for l in [
                format!("https://example.org/a{w}b?c={w}d#{w}e"),
                format!("https://example.org/{w}"),
            ] {
                assert!(!needs(l.as_bytes()), "{l:?}");
            }
        }
        assert!(!needs(b" \n\thttps://example.org/a\n"));
        assert!(!needs(b"https://example.org/?utm_source=x"));

        // Until what's left is sound.
        let mut c = cleaner(&[b"https://example.org/\xe9\x01a"]);
        c.flip(Fix::Controls);
        assert!(c.needs_confirming(), "the bad byte is still there");
        c.flip(Fix::EscapeBytes);
        assert!(!c.needs_confirming());
        assert_eq!(first(&c), "https://example.org/%E9a");
    }

    #[test]
    fn bad_bytes_are_escaped_or_replaced_not_both() {
        let mut c = cleaner(&[b"https://example.org/\xe9-\xe2\x82"]);
        assert_eq!(c.offered(), [Fix::EscapeBytes, Fix::ReplaceBytes]);
        c.flip(Fix::EscapeBytes);
        c.flip(Fix::ReplaceBytes);
        assert!(!c.ticked(Fix::EscapeBytes));
        // As v0.1.1 sent it.
        assert_eq!(first(&c), "https://example.org/\u{fffd}-\u{fffd}");
        // The one-key switch now goes between this choice and as received.
        c.toggle();
        assert!(!c.cleaned());
        c.toggle();
        assert_eq!(first(&c), "https://example.org/\u{fffd}-\u{fffd}");
    }

    #[test]
    fn tracking_tags() {
        for (link, want) in [
            (
                "https://example.org/a?utm_source=x&id=1&UTM_Medium=y#utm_z",
                "https://example.org/a?id=1#utm_z",
            ),
            (
                "https://example.org/a?fbclid=abc#top",
                "https://example.org/a#top",
            ),
            ("https://example.org/a?gclid", "https://example.org/a"),
            // What's kept is kept as written, empty parameters included.
            (
                "https://example.org/?a=%41&&b&gclid=1&c=?",
                "https://example.org/?a=%41&&b&c=?",
            ),
        ] {
            let mut c = cleaner(&[link.as_bytes()]);
            assert_eq!(c.offered(), [Fix::Tracking], "{link}");
            assert!(!c.can_toggle(), "never without being asked for by name");
            c.flip(Fix::Tracking);
            assert_eq!(first(&c), want);
        }
        for link in [
            "https://example.org/utm_source=x",
            "https://example.org/?xutm_source=x&fbclid2=1",
            "https://example.org/#?utm_source=x",
        ] {
            assert!(cleaner(&[link.as_bytes()]).offered().is_empty(), "{link}");
        }
    }

    /// Whenever the window offers to clean up, it can say what's wrong, also
    /// after clean-ups we don't recommend were ticked and unticked again.
    #[test]
    fn an_offer_to_clean_up_has_a_reason() {
        let problems = |c: &Cleaner| c.untidy().map(|f| f.problem).collect::<Vec<_>>();
        let mut c = cleaner(&[b"https://example.org/?utm_id=1"]);
        assert!(!c.can_toggle() && problems(&c).is_empty());
        c.flip(Fix::Tracking);
        c.flip(Fix::Tracking);
        assert_eq!(problems(&c), [Problem::Tracking]);

        for link in [
            &b"https://example.org/a\tb?utm_id=1 "[..],
            b" https://example.org/\xe9\n \x01\t\xe2\x80\xae?utm_id=1",
            b"example.org/?utm_id=1",
        ] {
            let all = cleaner(&[link]).offered();
            for picked in 0..1 << all.len() {
                let mut c = cleaner(&[link]);
                let pick = |n: &usize| picked >> n & 1 == 1;
                let picks: Vec<Fix> = (0..all.len()).filter(pick).map(|n| all[n]).collect();
                for undo in [false, true] {
                    for &f in &picks {
                        c.flip(f);
                        let reason = c.cleaned() || c.needs_confirming() || c.untidy().next().is_some();
                        assert!(
                            reason || !c.can_toggle(),
                            "{link:?}: {picks:?}, undo: {undo}, at {f:?}"
                        );
                    }
                }
            }
        }
    }

    /// Whatever is ticked, the link still leads to the same host: a clean-up
    /// can't turn a link into one for another site. Every combination, over
    /// links with awkward bytes put in at every position.
    #[test]
    fn clean_ups_never_change_the_host() {
        let base = b"https://me:pw@www.example.org:8443/a/b?utm_id=1&x=2#y";
        let odd: [&[u8]; 9] = [
            b"\n",
            b" \n ",
            b"\t",
            b"\x01",
            b"\xe9",
            b"/\n",
            b"@\t",
            "\u{200b}".as_bytes(),
            "\u{202e}".as_bytes(),
        ];
        let mut tried = 0;
        for at in 0..=base.len() {
            for o in odd {
                let link = [&base[..at], o, &base[at..]].concat();
                // As main::split_urls: what doesn't parse is refused.
                let Ok(before) = url::Url::parse(&String::from_utf8_lossy(&link)) else {
                    continue;
                };
                for fixes in 0..=u8::MAX {
                    let out = apply(&link, Fixes(fixes));
                    let after = url::Url::parse(&String::from_utf8_lossy(&out));
                    let same = after.as_ref().is_ok_and(|a| {
                        (a.scheme(), a.host(), a.port()) == (before.scheme(), before.host(), before.port())
                    });
                    assert!(same, "{link:?} with {fixes:#b}: {before} -> {after:?}");
                    tried += 1;
                }
            }
        }
        assert!(tried > 10_000, "only {tried} tried");
    }
}
