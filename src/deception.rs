//! Links that aren't what they look like: a name in front of an `@` that
//! reads as the site, and letters or marks in the host that pass for others.
//! `Asked` stops such a link for the picker's safety cover, unless the rule
//! it matches has a `safety_bypass`. docs/MAINTAINING.md says why these and
//! no others.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use url::Url;

/// A safety check, which a rule can bypass for the links it matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    UserName,
    Lookalikes,
    /// Not deception, but the same goes for it: see `cleanup::malformed`.
    Malformed,
}

/// As the config has them.
pub const CHECKS: [(Check, &str); 3] = [
    (Check::UserName, "user-name"),
    (Check::Lookalikes, "lookalikes"),
    (Check::Malformed, "malformed"),
];

impl Check {
    pub fn parse(s: &str) -> Option<Check> {
        CHECKS.into_iter().find(|(_, n)| *n == s).map(|(k, _)| k)
    }

    pub fn name(self) -> &'static str {
        CHECKS[self as usize].1
    }
}

/// An alphabet with letters that look Latin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alphabet {
    Cyrillic,
    Greek,
}

/// What it is that misleads. `lang` puts it in words.
#[derive(Debug, Clone, PartialEq)]
pub enum Sign {
    /// The user name as written. `None` if there's only a password, which
    /// isn't to be shown.
    UserName(Option<String>),
    /// A letter among those of other alphabets, and its own if it's one that
    /// we name.
    Mixed(char, Option<Alphabet>),
    /// A part of the host with only letters that pass for Latin ones.
    AllAlike(String, Alphabet),
    /// A mark that passes for one that links use.
    Mark(char),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Trick {
    pub sign: Sign,
    /// Where the link really goes: the host in its ASCII form.
    pub host: String,
}

impl Trick {
    pub fn check(&self) -> Check {
        match self.sign {
            Sign::UserName(_) => Check::UserName,
            _ => Check::Lookalikes,
        }
    }
}

/// What misleads about `link`.
pub fn tricks(link: &str) -> Vec<Trick> {
    let Ok(url) = Url::parse(link) else {
        return vec![];
    };
    let Some(host) = url.host_str() else {
        return vec![];
    };
    let mut signs = Vec::new();
    if !url.username().is_empty() || url.password().is_some() {
        let name = user_info(link.as_bytes()).map(|at| {
            let info = &link[at];
            info.split(':').next().unwrap_or(info).to_string()
        });
        signs.push(Sign::UserName(name.filter(|n| !n.is_empty())));
    }
    signs.extend(lookalikes(host));
    signs
        .into_iter()
        .map(|sign| Trick {
            sign,
            host: host.to_string(),
        })
        .collect()
}

/// How `host`, which is in its ASCII form, reads with its `xn--` parts decoded.
/// `None` if it has none.
///
/// A fake can look perfect like this, so never show it without the ASCII form.
pub fn decoded(host: &str) -> Option<String> {
    // Nearly every host ends here.
    if !host.split('.').any(|part| part.starts_with("xn--")) {
        return None;
    }
    Some(url::quirks::domain_to_unicode(host)).filter(|name| name != host)
}

/// Returns the host of `link` in its ASCII form, and decoded. `None` if there's
/// nothing to decode, or if the link has the decoded name in it already.
pub fn decoded_host(link: &str) -> Option<(String, String)> {
    let url = Url::parse(link).ok()?;
    let host = url.host_str()?;
    let name = decoded(host)?;
    let written = authority(link.as_bytes()).map(|at| link[at].to_lowercase());
    (!written.is_some_and(|w| w.contains(&name))).then(|| (host.to_string(), name))
}

/// Where `user:password` is in an http(s) link, if it has an `@` for it.
pub fn user_info(link: &[u8]) -> Option<Range<usize>> {
    let all = authority(link)?;
    let at = link[all.clone()].iter().rposition(|&b| b == b'@')?;
    Some(all.start..all.start + at)
}

/// Where the user information, host and port are in an http(s) link.
///
/// Works on the link as written, but reads it as a browser would: `\` is a
/// slash, and slashes after the scheme are optional (`https:\\me:pw@host/`).
fn authority(link: &[u8]) -> Option<Range<usize>> {
    let find = |r: Range<usize>, set: &[u8]| link[r].iter().position(|b| set.contains(b));
    let colon = find(0..link.len(), b":")?;
    let scheme = &link[link.iter().take_while(|&&b| b <= b' ').count()..colon];
    // Only http(s) links have user information: a file's path may well hold
    // a colon and an `@`.
    if !scheme.eq_ignore_ascii_case(b"http") && !scheme.eq_ignore_ascii_case(b"https") {
        return None;
    }
    let slashes = link[colon + 1..]
        .iter()
        .take_while(|b| b"/\\\t\r\n".contains(b))
        .count();
    let start = colon + 1 + slashes;
    let end = find(start..link.len(), b"/\\?#").map_or(link.len(), |i| start + i);
    Some(start..end)
}

/// Letters of ours that pass for Latin ones: Chromium's lists, from its
/// `idn_spoof_checker.cc` (2026-12), as are the countries below.
const CYRILLIC_ALIKE: &str = "аысԁеԍһіюкјӏморԗԛѕтџԝхуъьҽпгѵѡ";
const GREEK_ALIKE: &str = "αικνρυωηοτ";
/// Countries where a name in that alphabet is nothing odd.
const CYRILLIC_ENDINGS: [&str; 7] = ["bg", "by", "kz", "ru", "su", "ua", "uz"];
const GREEK_ENDINGS: [&str; 1] = ["gr"];

/// Allowed in a host, but they pass for `/ : - ? # .`
const MARKS: &str = "⁄∕╱⧸⟋ːˑ։׃∶꞉‐‒–—―−⁃˗ʔ♯·‧";

/// A part of a host in one alphabet, or in a mix that's usual: Chinese,
/// Japanese and Korean are written with Latin letters among them. This is
/// "Highly Restrictive" in Unicode's UTS 39, except that alphabets that don't
/// pass for Latin aren't told from each other.
static USUAL: LazyLock<Regex> = LazyLock::new(|| {
    const ANY: &str = r"\p{Common}\p{Inherited}";
    Regex::new(&format!(
        r"^(?:[\p{{Latin}}\p{{Han}}\p{{Hiragana}}\p{{Katakana}}\p{{Bopomofo}}\p{{Hangul}}{ANY}]*|[\p{{Cyrillic}}{ANY}]*|[\p{{Greek}}{ANY}]*|[^\p{{Latin}}\p{{Cyrillic}}\p{{Greek}}]*)$"
    ))
    .expect("a pattern of our own")
});

fn alphabet(c: char) -> Option<Alphabet> {
    static CYRILLIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Cyrillic}").expect("ours"));
    static GREEK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Greek}").expect("ours"));
    let mut buf = [0; 4];
    let s: &str = c.encode_utf8(&mut buf);
    if CYRILLIC.is_match(s) {
        Some(Alphabet::Cyrillic)
    } else {
        GREEK.is_match(s).then_some(Alphabet::Greek)
    }
}

/// What's odd about the letters of `host`, which is in its ASCII form: at most
/// one thing for each part.
pub fn lookalikes(host: &str) -> Vec<Sign> {
    // Nearly every host ends here, and none of the patterns gets built.
    let Some(host) = decoded(host) else {
        return vec![];
    };
    let ending = host.trim_end_matches('.').rsplit('.').next().unwrap_or_default();
    host.split('.').filter_map(|part| odd(part, ending)).collect()
}

fn odd(part: &str, ending: &str) -> Option<Sign> {
    if part.is_ascii() {
        return None;
    }
    if let Some(c) = part.chars().find(|&c| MARKS.contains(c))
        // Catalan's l·l.
        && !(c == '·' && part.contains("l·l"))
    {
        return Some(Sign::Mark(c));
    }
    if !USUAL.is_match(part) {
        return odd_one_out(part);
    }
    for (which, alike, endings) in [
        (Alphabet::Cyrillic, CYRILLIC_ALIKE, &CYRILLIC_ENDINGS[..]),
        (Alphabet::Greek, GREEK_ALIKE, &GREEK_ENDINGS),
    ] {
        let mut letters = part.chars().filter(|c| c.is_alphabetic()).peekable();
        if letters.peek().is_some() && letters.all(|c| alike.contains(c)) {
            let suits = endings.contains(&ending) || ending.chars().any(|c| alphabet(c) == Some(which));
            return (!suits).then(|| Sign::AllAlike(part.to_string(), which));
        }
    }
    None
}

/// The first letter of the alphabet that has the fewest here. Not a Latin one
/// if that can be helped: it's the others that pass for those.
fn odd_one_out(part: &str) -> Option<Sign> {
    let letters: Vec<(char, Option<Alphabet>)> = part
        .chars()
        .filter(|c| c.is_alphabetic() && !c.is_ascii())
        .map(|c| (c, alphabet(c)))
        .collect();
    let count = |a| letters.iter().filter(|(_, b)| *b == a).count();
    let (c, a) = letters
        .iter()
        .min_by_key(|(_, a)| (a.is_none(), count(*a)))
        .copied()?;
    Some(Sign::Mixed(c, a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signs(link: &str) -> Vec<Sign> {
        tricks(link).into_iter().map(|t| t.sign).collect()
    }

    fn name(n: &str) -> Vec<Sign> {
        vec![Sign::UserName(Some(n.into()))]
    }

    #[test]
    fn a_name_before_the_at_sign() {
        for (link, want) in [
            ("https://example-corp.com@evil.example/", name("example-corp.com")),
            ("https://example-corp@evil.example", name("example-corp")),
            ("http://me:s3cret@evil.example/", name("me")),
            ("https://a@b@evil.example/", name("a@b")),
            // However it's written, it's what a browser sees.
            (" HTTPS:\\\\me@evil.example/", name("me")),
            ("https:me@evil.example/", name("me")),
            (
                "https://example-corp.com%2Fx@evil.example/",
                name("example-corp.com%2Fx"),
            ),
            ("https://:s3cret@evil.example/", vec![Sign::UserName(None)]),
            ("https://@evil.example/", vec![]),
            ("https://example.social/@name", vec![]),
            ("https://example.org?q=a@b.example", vec![]),
            ("https://evil.example\\@example-corp.com/", vec![]),
            ("file:///srv/a:b@c", vec![]),
            ("not a link @ all", vec![]),
        ] {
            assert_eq!(signs(link), want, "{link}");
        }
        let all = tricks("https://example-corp.com@evil.example:8443/x");
        assert_eq!(all[0].host, "evil.example");
        assert_eq!(all[0].check(), Check::UserName);
    }

    #[test]
    fn lookalikes_in_the_host() {
        use Alphabet::*;
        let mixed = |c, a| vec![Sign::Mixed(c, a)];
        let alike = |s: &str, a| vec![Sign::AllAlike(s.into(), a)];
        for (host, want) in [
            // Latin with one Cyrillic letter, and the other way round.
            ("еxample.com", mixed('е', Some(Cyrillic))),
            ("xn--xample-2of.com", mixed('е', Some(Cyrillic))),
            ("www.exаmple.com", mixed('а', Some(Cyrillic))),
            ("приmер.example", mixed('п', Some(Cyrillic))),
            ("exαmple.com", mixed('α', Some(Greek))),
            ("bücheг.example", mixed('г', Some(Cyrillic))),
            ("exampլe.com", mixed('լ', None)),
            // Only letters that pass for Latin ones.
            ("сосо.com", alike("сосо", Cyrillic)),
            ("сосо-24.com", alike("сосо-24", Cyrillic)),
            ("ορκο.com", alike("ορκο", Greek)),
            ("сосо.ru", vec![]),
            ("сосо.рф", vec![]),
            ("ορκο.gr", vec![]),
            // Marks.
            ("example-corp.com∕login.evil.example", vec![Sign::Mark('∕')]),
            ("example-corp.com⁄login.evil.example", vec![Sign::Mark('⁄')]),
            ("example‐corp.com", vec![Sign::Mark('‐')]),
            ("example.com꞉443.evil.example", vec![Sign::Mark('꞉')]),
            // Nothing odd.
            ("example.com", vec![]),
            ("bücher.example", vec![]),
            ("paral·lel.example", vec![]),
            ("пример.example", vec![]),
            ("παράδειγμα.example", vec![]),
            ("例え.example", vec![]),
            ("abcテスト漢字.example", vec![]),
            ("abc한국.example", vec![]),
            ("例子abc.example", vec![]),
            ("ไทย.example", vec![]),
            ("उदाहरण.example", vec![]),
            ("דוגמה.example", vec![]),
            ("i❤.example", vec![]),
            ("127.0.0.1", vec![]),
            ("[::1]", vec![]),
        ] {
            assert_eq!(signs(&format!("https://{host}/")), want, "{host}");
        }
        // Each part is told apart, and so is the name.
        assert_eq!(signs("https://a@еxample.сосо.com/").len(), 3);
    }

    #[test]
    fn the_real_host_is_in_ascii() {
        assert_eq!(tricks("https://еxample.com/")[0].host, "xn--xample-2of.com");
    }

    #[test]
    fn a_host_is_decoded_unless_the_link_has_the_name_already() {
        let bucher = Some(("xn--bcher-kva.example", "bücher.example"));
        for (link, want) in [
            ("https://xn--bcher-kva.example/", bucher),
            ("HTTPS:\\\\me@XN--Bcher-KVA.example:8443?q", bucher),
            // The name elsewhere in the link doesn't count.
            ("https://xn--bcher-kva.example/bücher.example", bucher),
            ("https://b%C3%BCcher.example/", bucher),
            (
                "https://www.xn--xample-2of.com/",
                Some(("www.xn--xample-2of.com", "www.еxample.com")),
            ),
            ("https://Bücher.example/", None),
            ("https://example.com/xn--bcher-kva", None),
            ("https://[::1]/", None),
            ("https://xn--a.example/", None),
            ("not a link", None),
        ] {
            let got = decoded_host(link);
            let got = got.as_ref().map(|(host, name)| (host.as_str(), name.as_str()));
            assert_eq!(got, want, "{link}");
        }
    }

    #[test]
    fn checks_have_the_names_the_config_uses() {
        for (k, n) in CHECKS {
            assert_eq!((Check::parse(n), k.name()), (Some(k), n));
        }
    }
}
