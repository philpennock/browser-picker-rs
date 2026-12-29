//! What the picker and the launcher say, in each language we have, and
//! which language to use. Everything a translator needs is in `src/lang/`:
//! one file each, all compiled in, so there's nothing to find at start-up.
//!
//! What's only for a terminal, a log or a bug report stays in English where
//! it's used: the command line, mistakes in the config, stderr.
//!
//! To add a language: copy `en.rs`, list it in `ALL`, and name it in
//! `src/rules.schema.json`. The compiler asks for any message that's missing.

mod de;
mod en;
mod es;
mod fr;
mod id;
mod ja;
mod nl;
mod pt;
mod ru;
mod uk;
mod vi;
mod zh_cn;
mod zh_tw;

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

pub use en::EN;

use crate::cleanup::{Fix, Found, Problem};
use crate::deception::Sign;
use crate::matching::Reason;

/// Every language. English is the one to fall back on.
pub static ALL: [&Text; 13] = [
    &EN,
    &de::DE,
    &es::ES,
    &fr::FR,
    &id::ID,
    &ja::JA,
    &nl::NL,
    &pt::PT,
    &ru::RU,
    &uk::UK,
    &vi::VI,
    &zh_cn::ZH_CN,
    &zh_tw::ZH_TW,
];

/// Why there's no link from a clipboard to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Reading,
    /// The window hasn't had the focus, without which it can't read.
    Unread,
    Empty,
    NotLink,
    /// A password manager's, so not read.
    Secret,
    NotText,
    TooLong,
    /// From the program that holds it.
    NoAnswer,
    /// The desktop has no such clipboard.
    Missing,
}

/// A part of a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Start,
    End,
    Address,
    Query,
    Fragment,
}

/// Keys that have a name rather than a letter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyName {
    Ctrl,
    Alt,
    Shift,
    Enter,
    Escape,
    Insert,
    Delete,
    Backspace,
    Left,
    Right,
    Up,
    Down,
}

/// One language. A message that depends on something is a function, so that
/// each language can have its own word order and plurals. `key` is the name
/// of a key, and `None` if the config leaves that command without one: then
/// the message has to make sense without.
pub struct Text {
    /// As in `LANG`, in the config's `language` and in desktop entries.
    pub code: &'static str,
    /// Every letter in its messages that common fonts may lack, so that the
    /// fonts for them are loaded in time. The Xft build can't show a language
    /// that has any, as it draws with one font. A test says what to put here.
    pub letters: &'static str,

    // Punctuation, where the program puts messages together.
    pub comma: &'static str,
    pub and: &'static str,
    pub or: &'static str,
    pub colon: &'static str,
    /// Between two sentences.
    pub stop: &'static str,

    // The window.
    pub title: &'static str,
    pub no_link: &'static str,
    pub no_browsers: &'static str,
    /// After a link: how many more there are.
    pub more: fn(usize) -> String,
    pub warning: &'static str,
    /// The name of the browser it's opening in.
    pub opening: fn(&str) -> String,
    /// Why the picker is asking.
    pub reason: fn(&Reason) -> String,

    // Its buttons. A key's name in brackets may follow.
    pub clean_up: &'static str,
    pub undo: &'static str,
    pub look: &'static str,
    pub options: &'static str,
    pub open_as_is: &'static str,
    pub use_clipboard: &'static str,
    pub use_primary: &'static str,
    pub back: &'static str,

    // What the keys do, in the hint at the bottom.
    pub rows_open: &'static str,
    pub rows_select: &'static str,
    pub rows_tick: &'static str,
    pub scroll: &'static str,
    pub to_open: &'static str,
    pub to_cancel: &'static str,
    pub to_go_back: &'static str,
    pub to_copy: &'static str,
    pub to_copy_cleaned: &'static str,
    pub to_read_again: &'static str,
    pub to_show_link: &'static str,
    pub key: fn(KeyName) -> &'static str,

    // Clean-ups.
    pub recommended: &'static str,
    /// Before what a clean-up has dealt with.
    pub fixed: &'static str,
    pub cleaned: &'static str,
    pub as_received: &'static str,
    pub scheme_added: &'static str,
    /// The link has these problems: what a clean-up can mend, or, if it's
    /// malformed, what it's warned about for.
    pub has: fn(&str) -> String,
    pub malformed: fn(&str) -> String,
    pub not_opened: fn(Option<&str>) -> String,
    pub not_openable: fn(Option<&str>) -> String,
    /// How many bytes the links have, and how many they may.
    pub too_long: fn(usize, usize) -> String,
    /// Whether a clean-up mends that.
    pub can_shorten: &'static str,
    pub cannot_shorten: &'static str,
    pub copy_instead: &'static str,
    pub fix: fn(Fix) -> &'static str,
    /// A problem in a few words, for a list of them, given how often it's
    /// there and where.
    pub problem: fn(Problem, usize, &str) -> String,
    /// A sentence more about it: what it does.
    pub about: fn(Problem) -> &'static str,
    /// A problem, and where in the link it is.
    pub within: fn(&str, &str) -> String,
    pub place: fn(Place) -> &'static str,

    // Deceptive links, and the safety cover over the way to open one: it's
    // lifted first, with a key or button of its own.
    /// The host a link really goes to.
    pub goes_to: fn(&str) -> String,
    /// How a host's `xn--` form reads once decoded. It's shown below that form,
    /// and mustn't sound as if the name could be trusted.
    pub decoded: fn(&str) -> String,
    /// What makes it look otherwise. A letter comes with its code.
    pub sign: fn(&Sign) -> String,
    pub lift_cover: &'static str,
    pub shut_cover: &'static str,
    /// The browser. On a button.
    pub open_in: fn(&str) -> String,
    pub cover_shut: fn(Option<&str>) -> String,
    pub cover_lifted: &'static str,
    /// What the keys do, in the hint.
    pub to_lift: &'static str,
    pub to_shut: &'static str,

    // The clipboards.
    pub clipboard: &'static str,
    pub primary: &'static str,
    pub why: fn(Why) -> &'static str,
    pub nothing_here: &'static str,
    pub nothing_to_open: fn(Option<&str>) -> String,
    pub not_copied: fn(Option<&str>) -> String,
    pub already_copied: &'static str,

    // Errors that get a window of their own, and the button to close it.
    pub not_web_link: &'static str,
    /// Before an argument that isn't a web link.
    pub ignored: &'static str,
    /// A tool that can't be given the links.
    pub one_at_a_time: fn(&str) -> String,
    pub one_line_only: fn(&str) -> String,
    /// The command, and what went wrong.
    pub could_not_start: fn(&str, &str) -> String,
    /// The browser, and how it ended. There may have been no link to open.
    pub stopped: fn(&str, &str) -> String,
    pub close: &'static str,

    pub entry: Entry,
}

/// For the desktop entries. No `\` in these: it has a meaning there.
pub struct Entry {
    pub handler_comment: &'static str,
    pub launcher: &'static str,
    pub launcher_comment: &'static str,
    /// Each with a `;` after it. Desktops search the name as well.
    pub keywords: &'static str,
    pub selected: &'static str,
    pub edit_rules: &'static str,
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Text({})", self.code)
    }
}

/// With `n` in front, for languages where only 1 is singular.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// With `n` in front, for languages with three forms: 1, 21, 31…; 2 to 4, 22 to
/// 24…; and the rest, 11 to 14 among them.
fn count_in_three(n: usize, one: &str, few: &str, many: &str) -> String {
    let form = match (n % 10, n % 100) {
        (_, 11..=14) => many,
        (1, _) => one,
        (2..=4, _) => few,
        _ => many,
    };
    format!("{n} {form}")
}

/// A letter or mark, for a message about it: "U+0435", as it may look like
/// another.
fn code(c: char) -> String {
    format!("U+{:04X}", c as u32)
}

/// "a, b and c".
fn list<S: AsRef<str>>(t: &Text, all: &[S]) -> String {
    let all: Vec<&str> = all.iter().map(AsRef::as_ref).collect();
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{}{}{last}", rest.join(t.comma), t.and),
        _ => all.concat(),
    }
}

/// With its first letter a capital, for a sentence of its own.
pub fn capital(s: &str) -> String {
    let mut cs = s.chars();
    cs.next()
        .map_or(String::new(), |c| c.to_uppercase().chain(cs).collect())
}

impl Text {
    fn places(&self, f: &Found) -> String {
        let all: Vec<&str> = f.places.iter().map(|&p| (self.place)(p)).collect();
        list(self, &all)
    }

    /// The problem in a few words.
    pub fn summary(&self, f: &Found) -> String {
        (self.problem)(f.problem, f.count, &self.places(f))
    }

    /// The whole story: what it is, where, and what it does. Says nothing of
    /// the link's text, which may be secret and hidden.
    pub fn detail(&self, f: &Found) -> String {
        const MOST: usize = 6;
        let mut what = self.summary(f);
        if !matches!(f.problem, Problem::NoScheme | Problem::Ends | Problem::Tracking) {
            what = (self.within)(&what, &self.places(f));
        }
        if !matches!(f.problem, Problem::NoScheme | Problem::Wrapped | Problem::Breaks) {
            what += self.colon;
            what += &f.items[..f.items.len().min(MOST)].join(", ");
            if f.items.len() > MOST {
                what += ", …";
            }
        }
        what + self.stop + (self.about)(f.problem)
    }

    /// The problems in words, in one list.
    pub fn summaries<'a>(&self, found: impl IntoIterator<Item = &'a Found>) -> String {
        let all: Vec<String> = found.into_iter().map(|f| self.summary(f)).collect();
        list(self, &all)
    }
}

/// A reason in English, for `--explain` and the log.
impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&(EN.reason)(self))
    }
}

/// The language for a locale such as `de_AT.UTF-8`, if we have it.
fn find(locale: &str) -> Option<&'static Text> {
    let mut parts = locale.split(['.', '@']).next()?.split(['_', '-']);
    let mut lang = parts.next()?;
    if lang.eq_ignore_ascii_case("zh") {
        // By the script, which goes by the place if it isn't named.
        lang = match parts.next() {
            Some("TW" | "HK" | "MO" | "Hant") => "zh_TW",
            _ => "zh_CN",
        };
    }
    ALL.into_iter().find(|t| t.code.eq_ignore_ascii_case(lang))
}

/// The desktop's language, by the rules of GNU gettext: `LANGUAGE` is a list,
/// best first, which counts only if the locale isn't plain C.
fn from_env(var: impl Fn(&str) -> Option<String>) -> &'static Text {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|v| var(v).filter(|s| !s.is_empty()));
    let Some(locale) = locale.filter(|l| !["C", "POSIX"].contains(&l.split('.').next().unwrap_or(l))) else {
        return &EN;
    };
    let wanted = var("LANGUAGE").unwrap_or_default();
    wanted
        .split(':')
        .chain([locale.as_str()])
        .find_map(find)
        .unwrap_or(&EN)
}

/// The language to use: the one in the config, or else the desktop's.
/// English if this build couldn't show it.
pub fn choose(set: Option<&'static Text>) -> &'static Text {
    let t = set.unwrap_or_else(|| from_env(|v| std::env::var(v).ok()));
    if cfg!(feature = "x11-only") && !t.letters.is_empty() {
        &EN
    } else {
        t
    }
}

/// Where Pango looks for the language of letters that the locale's doesn't have.
pub const PANGO_VAR: &str = "PANGO_LANGUAGE";
static PANGO_VAR_IS_OURS: AtomicBool = AtomicBool::new(false);

/// Tells Pango the language. Chinese (of each kind) and Japanese share
/// characters that each draws its own way, and without this it can take the
/// wrong one's. Call it before there are any threads.
pub fn tell_pango(t: &Text) {
    if cfg!(feature = "x11-only") {
        return;
    }
    // FLTK does this under X11 but not under Wayland.
    // SAFETY: there are no other threads, and it's given a C string.
    unsafe { libc::setlocale(libc::LC_CTYPE, c"".as_ptr()) };
    // For when the config's language isn't the desktop's.
    if !t.letters.is_empty() && std::env::var_os(PANGO_VAR).is_none() {
        // SAFETY: there are no other threads.
        unsafe { std::env::set_var(PANGO_VAR, t.code) };
        PANGO_VAR_IS_OURS.store(true, Ordering::Relaxed);
    }
}

/// Whether `PANGO_VAR` is from here, and so not for the browser.
pub fn pango_var_is_ours() -> bool {
    PANGO_VAR_IS_OURS.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::Cleaner;
    use std::collections::BTreeSet;
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    #[test]
    fn the_language_follows_the_locale() {
        for (env, want) in [
            (&[][..], "en"),
            (&[("LANG", "nl_NL.UTF-8")], "nl"),
            (&[("LANG", "de_AT@euro")], "de"),
            (&[("LANG", "ja")], "ja"),
            (&[("LANG", "tlh_AA.UTF-8")], "en"),
            // The whole name counts, not how it starts.
            (&[("LANG", "nld_NL")], "en"),
            // The encoding makes no difference: what we draw is UTF-8.
            (&[("LANG", "zh_CN.GB18030")], "zh_CN"),
            (&[("LANG", "zh_CN")], "zh_CN"),
            (&[("LANG", "zh_SG.UTF-8")], "zh_CN"),
            (&[("LANG", "zh_Hans_HK.UTF-8")], "zh_CN"),
            (&[("LANG", "zh_TW.Big5")], "zh_TW"),
            (&[("LANG", "zh_HK.UTF-8")], "zh_TW"),
            (&[("LANG", "zh_Hant_CN.UTF-8")], "zh_TW"),
            (&[("LANG", "pt_PT.UTF-8")], "pt"),
            (&[("LANG", "fr_FR"), ("LC_MESSAGES", "es_ES")], "es"),
            (&[("LC_MESSAGES", "es_ES"), ("LC_ALL", "de_DE")], "de"),
            (&[("LC_ALL", ""), ("LANG", "de_DE")], "de"),
            (&[("LANG", "en_GB.UTF-8"), ("LANGUAGE", "tlh:nl_BE:de")], "nl"),
            // English asked for before German.
            (&[("LANG", "de_DE.UTF-8"), ("LANGUAGE", "en_GB:de")], "en"),
            (&[("LANG", "de_DE.UTF-8"), ("LANGUAGE", "tlh")], "de"),
            (&[("LANG", "de_DE.UTF-8"), ("LANGUAGE", "")], "de"),
            (&[("LANG", "C.UTF-8"), ("LANGUAGE", "de")], "en"),
            (&[("LC_ALL", "POSIX"), ("LANG", "de_DE")], "en"),
        ] {
            let var = |v: &str| env.iter().find(|(k, _)| *k == v).map(|(_, x)| x.to_string());
            assert_eq!(from_env(var).code, want, "{env:?}");
        }
    }

    /// One link with everything wrong with it, and one with it all twice.
    fn trouble() -> [Vec<Found>; 2] {
        let link = b" e.example/\xe9\n \x01\t\xe2\x80\xae?utm_id=1".to_vec();
        let twice =
            b" https://example.org/\xe9\xe9\n \x01\x02\t\xe2\x80\xae\xc2\xada\tb\n b?utm_id=1&fbclid=2\n"
                .to_vec();
        [link, twice].map(|l| Cleaner::new(vec![OsString::from_vec(l)]).found().to_vec())
    }

    /// Everything a language says.
    fn all_of(t: &Text) -> Vec<String> {
        let mut all: Vec<String> = [
            t.comma,
            t.and,
            t.or,
            t.colon,
            t.stop,
            t.title,
            t.no_link,
            t.no_browsers,
            t.warning,
            t.clean_up,
            t.undo,
            t.look,
            t.options,
            t.open_as_is,
            t.use_clipboard,
            t.use_primary,
            t.back,
            t.rows_open,
            t.rows_select,
            t.rows_tick,
            t.scroll,
            t.to_open,
            t.to_cancel,
            t.to_go_back,
            t.to_copy,
            t.to_copy_cleaned,
            t.to_read_again,
            t.to_show_link,
            t.recommended,
            t.fixed,
            t.cleaned,
            t.as_received,
            t.scheme_added,
            t.clipboard,
            t.primary,
            t.nothing_here,
            t.already_copied,
            t.not_web_link,
            t.ignored,
            t.lift_cover,
            t.shut_cover,
            t.cover_lifted,
            t.to_lift,
            t.to_shut,
            t.can_shorten,
            t.cannot_shorten,
            t.copy_instead,
            t.close,
            t.entry.handler_comment,
            t.entry.launcher,
            t.entry.launcher_comment,
            t.entry.keywords,
            t.entry.selected,
            t.entry.edit_rules,
        ]
        .map(String::from)
        .into();
        for key in [None, Some("KEY")] {
            for f in [
                t.not_opened,
                t.not_openable,
                t.nothing_to_open,
                t.not_copied,
                t.cover_shut,
            ] {
                let s = f(key);
                assert_eq!(s.contains("KEY"), key.is_some(), "{}: {s}", t.code);
                all.push(s);
            }
        }
        for f in [t.opening, t.has, t.malformed, t.goes_to, t.open_in] {
            let s = f("THIS");
            assert!(s.contains("THIS"), "{}: {s}", t.code);
            all.push(s);
        }
        all.push((t.one_at_a_time)("TOOL"));
        all.push((t.one_line_only)("TOOL"));
        all.push((t.could_not_start)("CMD", "ERR"));
        all.push((t.stopped)("BROWSER", "STATUS"));
        all.push((t.more)(3));
        all.push((t.too_long)(30_000, 24_576));
        let decoded = (t.decoded)("HOST");
        assert!(
            decoded.contains("HOST") && decoded.contains("xn--"),
            "{}: {decoded}",
            t.code
        );
        all.push(decoded);
        for r in [
            Reason::NoLink,
            Reason::Rule {
                n: 2,
                note: "NOTE".into(),
            },
            Reason::Fallback,
            Reason::NoMatch,
            Reason::Differ,
        ] {
            all.push((t.reason)(&r));
        }
        use KeyName::*;
        for k in [
            Ctrl, Alt, Shift, Enter, Escape, Insert, Delete, Backspace, Left, Right, Up, Down,
        ] {
            all.push((t.key)(k).into());
        }
        use Why::*;
        for w in [
            Reading, Unread, Empty, NotLink, Secret, NotText, TooLong, NoAnswer, Missing,
        ] {
            all.push((t.why)(w).into());
        }
        for found in trouble() {
            assert!(found.len() >= 7, "{found:?}");
            for f in &found {
                all.push(t.summary(f));
                all.push(t.detail(f));
            }
            all.push(t.summaries(&found));
        }
        use crate::deception::Alphabet::{Cyrillic, Greek};
        for (sign, names) in [
            (Sign::UserName(Some("NAME".into())), &["NAME"][..]),
            (Sign::UserName(None), &["@"]),
            (Sign::Mixed('a', Some(Cyrillic)), &["a", "U+0061"]),
            (Sign::Mixed('a', Some(Greek)), &["a", "U+0061"]),
            (Sign::Mixed('a', None), &["a", "U+0061"]),
            (Sign::AllAlike("PART".into(), Cyrillic), &["PART"]),
            (Sign::AllAlike("PART".into(), Greek), &["PART"]),
            (Sign::Mark('-'), &["-", "U+002D"]),
        ] {
            let s = (t.sign)(&sign);
            assert!(names.iter().all(|n| s.contains(n)), "{}: {s}", t.code);
            all.push(s);
        }
        for f in crate::cleanup::FIXES {
            all.push((t.fix)(f).into());
        }
        use Place::*;
        for p in [Start, End, Address, Query, Fragment] {
            all.push((t.place)(p).into());
        }
        all
    }

    /// Every one of these is in Ubuntu, Noto Sans, Cantarell, DejaVu Sans,
    /// Liberation Sans and Inter, and their mono faces. Arrows (↑↓→) and
    /// ⚠ aren't: the Xft build has no fallback font, so they drew as boxes.
    fn in_common_fonts(c: char) -> bool {
        matches!(c, ' '..='\u{ff}' | 'А'..='я') || "–—…“”„ЁёЄєІіЇїҐґ".contains(c)
    }

    #[test]
    fn letters_common_fonts_may_lack_are_listed() {
        assert!(!in_common_fonts('↑'));
        for t in ALL {
            let all = all_of(t).concat();
            let odd: BTreeSet<char> = all.chars().filter(|&c| !in_common_fonts(c)).collect();
            assert_eq!(t.letters, String::from_iter(odd), "{}: letters", t.code);
        }
    }

    /// Nothing is left out, or left in English by mistake.
    #[test]
    fn every_message_is_translated() {
        // The same word in both, or a key that's marked in English there.
        let same = |s: &str| s.chars().filter(|c| c.is_alphabetic()).count() < 12;
        let en = all_of(&EN);
        for t in &ALL[1..] {
            let all = all_of(t);
            assert_eq!(all.len(), en.len());
            for (s, e) in all.iter().zip(&en) {
                assert!(!s.is_empty(), "{}: nothing for {e:?}", t.code);
                assert!(s != e || same(e), "{}: {e:?} is still in English", t.code);
            }
        }
    }

    #[test]
    fn entries_can_hold_their_text() {
        for t in ALL {
            assert!(t.entry.keywords.ends_with(';'), "{}", t.code);
            assert!(!all_of(t).iter().any(|s| s.contains(['\\', '\n'])), "{}", t.code);
        }
    }

    #[test]
    fn problems_in_a_list() {
        let [once, twice] = trouble();
        assert_eq!(
            EN.summaries(&twice[..3]),
            "2 broken characters (not valid UTF-8), 2 line breaks with spaces beside them and 2 line breaks or tabs inside it"
        );
        assert_eq!(
            EN.summaries(&once[..2]),
            "no https:// at the start and 1 broken character (not valid UTF-8)"
        );
        assert_eq!(EN.summaries(&once[..1]), "no https:// at the start");
        // Not the first byte: that would be half a letter.
        assert_eq!(capital("éà"), "Éà");
        assert_eq!(capital(""), "");
    }

    #[test]
    fn details_say_what_and_where_without_quoting_the_link() {
        let links: [&[u8]; 2] = [
            b"https://example.org/a\xe9?token=s3cret\xff\xe9&utm_id=s3cret",
            b" https://example.org/#a\x1bb",
        ];
        let c = Cleaner::new(links.iter().map(|l| OsString::from_vec(l.to_vec())).collect());
        let all: Vec<String> = c.found().iter().map(|f| EN.detail(f)).collect();
        for (got, want) in all.iter().zip([
            "3 broken characters (not valid UTF-8), in the address and the query (after “?”): E9, FF. ",
            "1 control character, in the fragment (after “#”): U+001B. ",
            "spaces or similar at the start: U+0020. ",
            "1 tracking tag: utm_id. ",
        ]) {
            assert!(got.starts_with(want), "{got:?}");
        }
        for t in ALL {
            let all: String = c.found().iter().map(|f| t.detail(f)).collect();
            assert!(!all.contains("s3cret"), "{all}");
            assert!(all.contains("E9, FF") && all.contains("utm_id"), "{all}");
        }
    }

    #[test]
    fn numbers_take_three_forms() {
        for (form, all) in [
            ("one", &[1, 21, 101, 121][..]),
            ("few", &[2, 4, 22, 104]),
            ("many", &[0, 5, 11, 12, 14, 20, 111, 112]),
        ] {
            for n in all {
                assert_eq!(count_in_three(*n, "one", "few", "many"), format!("{n} {form}"));
            }
        }
    }

    /// A release has both or neither: docs/MAINTAINING.md.
    #[test]
    fn russian_and_ukrainian_go_together() {
        let has = |code| ALL.iter().any(|t| t.code == code);
        assert_eq!(has("ru"), has("uk"));
    }

    #[test]
    fn languages_are_in_the_schema() {
        let schema: serde_json::Value = serde_json::from_str(crate::config::SCHEMA_JSON).unwrap();
        let listed = schema["properties"]["language"]["enum"].as_array().unwrap();
        let mut want = vec!["auto"];
        want.extend(ALL.map(|t| t.code));
        assert_eq!(listed, &want, "src/rules.schema.json and src/lang.rs differ");
    }
}
