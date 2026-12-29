//! Matching: unwrapping redirectors, normalising, rules, and the decision.

use std::ffi::OsString;

use url::{Host, Position, Url};

use crate::browsers::REDIRECTORS;
use crate::config::{Config, Rule, Unwrap};
use crate::deception::{Check, Trick, tricks};
use crate::fnmatch::fnmatchcase;
use crate::groups::add_new;

/// A link as it reached us. `given` is what the browser gets, never tidied:
/// a mixed-case host or an odd path may be the point of the link. Anything we
/// work out from it (rules, the picker's text) comes from `text`.
#[derive(Debug, Clone, PartialEq)]
pub struct Received {
    pub given: OsString,
    /// `given` as text, with anything that isn't UTF-8 replaced.
    pub text: String,
}

impl Received {
    pub fn new(given: OsString) -> Self {
        Received {
            text: given.to_string_lossy().into_owned(),
            given,
        }
    }
}

/// A link as rules see it: the text, and the parts `url` and `host` match.
#[derive(Debug, Default)]
pub struct Link {
    pub text: String,
    /// Empty for a string that isn't a URL.
    pub scheme: String,
    /// Lowercase, an IPv6 address without its brackets. Empty if there's none.
    pub host: String,
    /// In digits, the scheme's default if the link gives none. Empty for
    /// schemes without ports.
    pub port: String,
    pub port_is_default: bool,
    path_at: usize,
}

impl Link {
    /// Everything after the host and port, query and fragment included.
    pub fn path(&self) -> &str {
        &self.text[self.path_at..]
    }
}

/// Lowercases scheme and host, converts the host to its ASCII (IDNA) form,
/// drops any user:password@ part and default ports. The host comes from a
/// real parse, so `https://github.com@evil.example/` has host `evil.example`.
///
/// The `url` crate follows the WHATWG URL standard, as browsers do: it
/// resolves `.`/`..` path segments,
/// percent-encodes spaces and non-ASCII in the path and query, and treats
/// `\` as `/` in http(s) URLs. A string it can't parse is not a link
/// (see `main::split_urls`), so this only sees parseable URLs; anything else
/// is returned as is, with no host.
pub fn normalise(url: &str) -> Link {
    let Ok(mut u) = Url::parse(url) else {
        return Link {
            text: url.to_string(),
            ..Link::default()
        };
    };
    let _ = u.set_password(None);
    let _ = u.set_username("");
    let host = match u.host() {
        Some(Host::Domain(d)) => d.to_string(),
        Some(Host::Ipv4(a)) => a.to_string(),
        Some(Host::Ipv6(a)) => a.to_string(),
        None => String::new(),
    };
    Link {
        scheme: u.scheme().to_string(),
        host,
        port: u.port_or_known_default().map_or(String::new(), |p| p.to_string()),
        port_is_default: u.port().is_none(),
        path_at: u[..Position::BeforePath].len(),
        text: u.into(),
    }
}

/// The real destination of a link wrapped by a known redirector, up to
/// `depth` levels deep. A wrapper only counts if its parameter holds an
/// http(s) URL.
pub fn unwrap(url: &str, depth: usize) -> String {
    let mut url = url.to_string();
    'outer: for _ in 0..depth {
        let Ok(p) = Url::parse(&url) else {
            return url;
        };
        let host = p.host_str().unwrap_or("").to_lowercase();
        for r in REDIRECTORS {
            if !(fnmatchcase(&host, r.host) && fnmatchcase(p.path(), r.path)) {
                continue;
            }
            let pairs: Vec<(String, String)> = p.query_pairs().into_owned().collect();
            let inner = r.params.iter().find_map(|k| {
                pairs
                    .iter()
                    .find(|(pk, pv)| pk == k && !pv.is_empty())
                    .map(|(_, v)| v.clone())
            });
            // The parsed URL, not the raw parameter: parsing drops leading
            // spaces and controls and any tabs and newlines, so the raw
            // text isn't quite what was checked, and it shouldn't reach the
            // browser (or a terminal) as it is.
            if let Some(Ok(u)) = inner.map(|i| Url::parse(&i))
                && matches!(u.scheme(), "http" | "https")
            {
                url = u.into();
                continue 'outer;
            }
        }
        return url;
    }
    url
}

pub fn host_matches(host: &str, pat: &str) -> bool {
    let pat = pat.to_lowercase();
    if let Some(domain) = pat.strip_prefix('.') {
        // ".example.com": the domain and any subdomain
        return host == domain || host.ends_with(&pat);
    }
    fnmatchcase(host, &pat)
}

pub fn rule_matches(r: &Rule, link: &Link) -> bool {
    if !r.url.is_empty() && !r.url.iter().any(|p| p.matches(link, r.case_sensitive)) {
        return false;
    }
    if !r.host.is_empty() && !r.host.iter().any(|p| host_matches(&link.host, p)) {
        return false;
    }
    if !r.regex.is_empty() && !r.regex.iter().any(|rx| rx.is_match(&link.text)) {
        return false;
    }
    true
}

/// What a decision rests on. `lang` puts it in words.
#[derive(Debug, Clone, PartialEq)]
pub enum Reason {
    NoLink,
    /// The rule's number, and its note or "".
    Rule {
        n: usize,
        note: String,
    },
    Fallback,
    NoMatch,
    /// Several links, for different rules.
    Differ,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    /// Open here without asking.
    pub target: Option<String>,
    /// Picker limited to these (`None`: everything not hidden).
    pub choices: Option<Vec<String>>,
    /// In the picker as well, even if hidden: what the rules unhide.
    pub unhidden: Vec<String>,
    /// Preselected in the picker.
    pub suggest: Option<String>,
    /// The rules that matched and said to continue: number and note.
    pub continued: Vec<(usize, String)>,
    pub reason: Reason,
    /// The URL rules were checked against.
    pub match_url: String,
    /// What's deceptive about `match_url`.
    pub tricks: Vec<Trick>,
    /// And about the wrapper it was in.
    pub on_wrapper: Vec<Trick>,
    /// The checks that the rules bypass. That's for the URL they matched, so
    /// not for a wrapper.
    pub bypass: Vec<Check>,
}

impl Decision {
    /// What's deceptive that no bypass allows.
    pub fn warnings(&self) -> impl Iterator<Item = &Trick> {
        let inside = self.tricks.iter().filter(|t| !self.bypass.contains(&t.check()));
        self.on_wrapper.iter().chain(inside)
    }
}

/// What the rules make of `url`. Each rule that matches adds what it unhides,
/// until one that doesn't say `continue` settles the matter.
pub fn decide(url: &str, cfg: &Config) -> Decision {
    let nowhere = |reason, match_url| Decision {
        target: None,
        choices: None,
        unhidden: vec![],
        suggest: None,
        continued: vec![],
        reason,
        match_url,
        tricks: vec![],
        on_wrapper: vec![],
        bypass: vec![],
    };
    if url.is_empty() {
        return nowhere(Reason::NoLink, String::new());
    }
    let match_url = if cfg.unwrap == Unwrap::Off {
        url.to_string()
    } else {
        unwrap(url, 3)
    };
    let link = normalise(&match_url);
    let on_wrapper = if match_url == url { vec![] } else { tricks(url) };
    let tricks = tricks(&match_url);

    let mut d = Decision {
        tricks,
        on_wrapper,
        ..nowhere(Reason::NoMatch, match_url)
    };
    let mut last = None;
    for r in cfg.rules.iter().filter(|r| rule_matches(r, &link)) {
        for c in &r.safety_bypass {
            if !d.bypass.contains(c) {
                d.bypass.push(*c);
            }
        }
        add_new(&mut d.unhidden, r.unhide.iter().flatten().map(String::as_str));
        if !r.go_on {
            last = Some(r);
            break;
        }
        // With none of its tools installed, such a rule leaves the choice of
        // browser to the rest.
        if r.unhide.as_ref().is_some_and(|ids| !ids.is_empty()) {
            d.suggest = d.suggest.or(r.suggest.clone());
        }
        d.continued.push((r.n, r.note.clone()));
    }

    let wanted = match last {
        Some(r) => {
            d.choices = r.ask.clone();
            d.reason = Reason::Rule {
                n: r.n,
                note: r.note.clone(),
            };
            d.suggest = d.suggest.or(r.suggest.clone());
            r.target.clone()
        }
        None => {
            if let Some((n, note)) = d.continued.last().filter(|_| !d.unhidden.is_empty()) {
                d.reason = Reason::Rule {
                    n: *n,
                    note: note.clone(),
                };
            } else if cfg.fallback.is_some() {
                d.reason = Reason::Fallback;
            }
            cfg.fallback.clone()
        }
    };
    if d.unhidden.is_empty() {
        d.suggest = wanted.clone().or(d.suggest);
        d.target = wanted;
    } else {
        // What was unhidden is there to be chosen, so ask.
        d.suggest = d.suggest.or(wanted);
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalising() {
        let n = |u: &str| {
            let l = normalise(u);
            (l.text, l.host)
        };
        assert_eq!(
            n("https://WWW.Example-Corp.COM:443/"),
            (
                "https://www.example-corp.com/".into(),
                "www.example-corp.com".into()
            )
        );
        assert_eq!(
            n("HTTP://x.example:8080"),
            ("http://x.example:8080/".into(), "x.example".into())
        );
        assert_eq!(
            n("https://user:pw@x.example/a?b#c"),
            ("https://x.example/a?b#c".into(), "x.example".into())
        );
        assert_eq!(
            n("https://github.com@evil.example/ExampleCorp/x").1,
            "evil.example"
        );
        assert_eq!(n("https://bücher.example/").1, "xn--bcher-kva.example");
        assert_eq!(n("http://[::1]:80/").0, "http://[::1]/");
        assert_eq!(n("http://[::1]/").1, "::1");
        assert_eq!(
            n("file:///etc/hosts"),
            ("file:///etc/hosts".into(), String::new())
        );
    }

    #[test]
    fn unwrapping() {
        assert_eq!(
            unwrap(
                "https://www.google.com/url?q=https%3A%2F%2Fold.reddit.com%2Fr%2Frust&sa=D",
                3
            ),
            "https://old.reddit.com/r/rust"
        );
        // Not an http(s) destination: left alone.
        assert_eq!(
            unwrap("https://www.google.com/url?q=javascript:alert(1)", 3),
            "https://www.google.com/url?q=javascript:alert(1)"
        );
        // Blank first parameter: the next one is used.
        assert_eq!(
            unwrap("https://google.com/url?q=&url=https://x.example/", 3),
            "https://x.example/"
        );
        // Nested.
        let inner = "https://slack-redir.net/link?url=https%3A%2F%2Fy.example%2F";
        let outer = format!("https://www.google.com/url?q={}", urlencode(inner));
        assert_eq!(unwrap(&outer, 3), "https://y.example/");
        assert_eq!(unwrap(&outer, 1), inner);
        assert_eq!(
            unwrap(
                "https://eur01.safelinks.protection.outlook.com/?url=https%3A%2F%2Fz.example%2F&data=1",
                3
            ),
            "https://z.example/"
        );
        // Controls and whitespace in the parameter don't survive.
        assert_eq!(
            unwrap(
                "https://www.google.com/url?q=%0A%09https%3A%2F%2Fx.example%2F%0A--remote-debugging-port%3D9222",
                3
            ),
            "https://x.example/--remote-debugging-port=9222"
        );
        assert_eq!(
            unwrap("https://www.google.com/url?q=%01https://x.example/%1b[31m", 3),
            "https://x.example/%1B[31m"
        );
    }

    fn urlencode(s: &str) -> String {
        url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
    }

    #[test]
    fn hosts() {
        assert!(host_matches("example-corp.com", ".example-corp.com"));
        assert!(host_matches("www.example-corp.com", ".Example-corp.com"));
        assert!(!host_matches(
            "example-corp.com.evil.example",
            ".example-corp.com"
        ));
        assert!(!host_matches("evilexample-corp.com", ".example-corp.com"));
        assert!(host_matches("m.youtube.com", "*.youtube.com"));
        assert!(!host_matches("youtube.com", "*.youtube.com"));
    }
}
