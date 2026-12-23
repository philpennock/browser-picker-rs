//! `url` patterns in rules: `scheme://host[:port]/path`, each part matched
//! only against that part of a link.
//!
//! Matched against the whole link as text, the `*` in
//! `https://*.example.com/*` could run on into the path, so
//! `https://evil.example/?u=https://x.example.com/` matched. Here the
//! pattern is split once, when the config is loaded, and the link by a real
//! URL parse, so a wildcard has nothing else to run into. "Path" is
//! everything after the host: the query and fragment are chosen by the same
//! people as the path, and `?` is already a wildcard, so it can't also mark
//! where a query starts.
//!
//! A pattern that could never match, or whose parts can't be told apart, is
//! a config error, not a rule that quietly does nothing.

use crate::fnmatch::fnmatchcase;
use crate::matching::{Link, host_matches};
use crate::quote::repr;
use crate::schemes;

#[derive(Debug, PartialEq)]
pub struct UrlPattern {
    scheme: String,
    host: String,
    /// `None`: only the scheme's default port.
    port: Option<String>,
    /// From the first `/` after the host, as written.
    path: String,
}

impl UrlPattern {
    pub fn parse(pat: &str) -> Result<Self, String> {
        let Some((scheme, rest)) = pat.split_once("://") else {
            return Err(format!(
                "{} must be scheme://host/path, as in 'https://*.example.com/*' \
                 (to match text anywhere in a link, use regex)",
                repr(pat)
            ));
        };
        let scheme = scheme.to_lowercase();
        if !schemes::names().any(|s| fnmatchcase(s, &scheme)) {
            return Err(format!(
                "scheme {} matches none of {}",
                repr(&scheme),
                schemes::accepted_list()
            ));
        }
        let (authority, path) = match rest.find('/') {
            Some(i) => rest.split_at(i),
            None => (rest, ""),
        };
        // Before anything that quotes the pattern: this could hold a password.
        if let Some((_, host)) = authority.rsplit_once('@') {
            return Err(format!(
                "leave out the user name before '@' in front of {}: links are matched without theirs",
                repr(host)
            ));
        }
        if path.is_empty() {
            return Err(format!(
                "{} needs a / after the host, as in 'https://example.com/*'",
                repr(pat)
            ));
        }
        let (host, port) = split_port(authority);
        let host = host.to_lowercase();
        check_host(&host)?;
        if host.is_empty() && !fnmatchcase("file", &scheme) {
            return Err(format!("{} has no host", repr(pat)));
        }
        if let Some(p) = port
            && (p.is_empty() || !p.chars().all(|c| c.is_ascii_digit() || "*?[]!-".contains(c)))
        {
            return Err(format!("port {} isn't a number or a wildcard", repr(p)));
        }
        Ok(UrlPattern {
            scheme,
            host,
            port: port.map(String::from),
            path: path.to_string(),
        })
    }

    /// Case matters only in the path, and only if `case_sensitive`.
    pub fn matches(&self, link: &Link, case_sensitive: bool) -> bool {
        if link.scheme.is_empty() {
            return false; // not a URL: no parts to compare
        }
        let port = match &self.port {
            None => link.port_is_default,
            Some(p) => fnmatchcase(&link.port, p),
        };
        port && fnmatchcase(&link.scheme, &self.scheme)
            && host_matches(&link.host, &self.host)
            && path_matches(link.path(), &self.path, case_sensitive)
    }
}

/// A rule's `host` pattern, checked as strictly as the host in a `url` one,
/// since one that never matches sends its links wherever `fallback` says.
/// Returns it without the brackets of an IPv6 address.
pub fn parse_host(pat: &str) -> Result<String, String> {
    // Before anything that quotes the pattern: this could hold a password.
    if pat.contains('@') {
        return Err("leave out the user name and '@': links are matched without theirs".into());
    }
    if pat.contains('/') {
        return Err(format!(
            "{} must be a host alone, as in 'example.com' (to match more of a link, use url)",
            repr(pat)
        ));
    }
    let (host, port) = match split_port(pat) {
        // Without brackets: a port, unless this could be an IPv6 address.
        (host, Some(_)) if pat.starts_with(host) && could_be_v6(pat) => (pat, None),
        split => split,
    };
    if port.is_some() {
        return Err(format!(
            "{} can't include a port (to match one, use url, as in 'http://localhost:3000/*')",
            repr(pat)
        ));
    }
    let host = host.to_lowercase();
    check_host(&host)?;
    Ok(host)
}

/// Whether some IPv6 address could match: hex digits and wildcards only, and
/// two colons or a wildcard to stand for one. `*:3000` is meant as a port.
fn could_be_v6(pat: &str) -> bool {
    let chars_fit = pat
        .chars()
        .all(|c| c.is_ascii_hexdigit() || ":.*?[]!-".contains(c));
    let several = pat.matches(':').count() > 1;
    let ends_in_number = pat
        .rsplit(':')
        .next()
        .is_some_and(|p| p.chars().all(|c| c.is_ascii_digit()));
    chars_fit && (several || (pat.contains(['*', '?']) && !ends_in_number))
}

/// `host`, `host:port`, `[v6]` or `[v6]:port`. The brackets of an IPv6
/// address (known by its colons) come off, as they do from a link's host;
/// any others are a character class.
fn split_port(authority: &str) -> (&str, Option<&str>) {
    if let Some((v6, rest)) = authority.strip_prefix('[').and_then(|r| r.split_once(']'))
        && v6.contains(':')
        && (rest.is_empty() || rest.starts_with(':'))
    {
        return (v6, rest.strip_prefix(':'));
    }
    match authority.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    }
}

/// Reports what no link's host can contain.
fn check_host(host: &str) -> Result<(), String> {
    let v6 = host.contains(':');
    let bad = host
        .chars()
        .find(|&c| !(c.is_ascii_alphanumeric() || ".-_*?[]!".contains(c) || (v6 && c == ':')));
    match bad {
        Some(c) if !c.is_ascii() => Err(format!(
            "host {}: write a name with {} in its xn-- form, which --explain shows as 'normalised'",
            repr(host),
            repr(&c.to_string())
        )),
        Some(c) => Err(format!(
            "host {} can't contain {}",
            repr(host),
            repr(&c.to_string())
        )),
        None if host.rfind('[') > host.rfind(']') => Err(format!("host {} has an unclosed '['", repr(host))),
        None => Ok(()),
    }
}

fn path_matches(path: &str, pat: &str, case_sensitive: bool) -> bool {
    let (path, pat) = if case_sensitive {
        (path.to_string(), pat.to_string())
    } else {
        (path.to_lowercase(), pat.to_lowercase())
    };
    // "/org/*" also matches "/org" itself.
    fnmatchcase(&path, &pat) || pat.strip_suffix("/*").is_some_and(|p| fnmatchcase(&path, p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::normalise;

    #[track_caller]
    fn check(pat: &str, yes: &[&str], no: &[&str]) {
        let p = UrlPattern::parse(pat).unwrap_or_else(|e| panic!("{pat}: {e}"));
        for u in yes {
            assert!(p.matches(&normalise(u), false), "{pat} should match {u}");
        }
        for u in no {
            assert!(!p.matches(&normalise(u), false), "{pat} shouldn't match {u}");
        }
    }

    #[test]
    fn wildcards_stay_in_their_part() {
        check(
            "https://*.social/@*",
            &["https://a.social/@me", "https://a.b.social/@me/1?x=y#z"],
            &[
                "https://evil.example/?u=https://foo.social/@bar",
                "https://evil.example/x.social/@bar",
                "https://evil.example/#.social/@bar",
                "https://evil.example\\.social/@bar",
                "https://foo.social@evil.example/@bar",
                "https://x:y.social@evil.example/@bar",
                "https://a.social/about?u=/@me",
                "http://a.social/@me",
            ],
        );
        // `?` and classes too, not just `*`.
        check("https://a?b/*", &["https://a.b/"], &["https://a/b/"]);
        check(
            "https://a[!x]b/*",
            &["https://a.b/"],
            &["https://a/b/", "https://axb/"],
        );
        check(
            "*://github.com/*",
            &["https://github.com/a", "http://github.com/"],
            &["https://evil.example/?u=https://github.com/a"],
        );
        check(
            "http*://x.example/*",
            &["http://x.example/", "https://x.example/"],
            &[],
        );
        check(
            "https://*/pull/*",
            &["https://a.example/pull/1"],
            &["https://a.example/b/pull/1"],
        );
        // In the path, `*` crosses `/`, `?` and `#`.
        check(
            "https://x.example/a*z",
            &[
                "https://x.example/a/b/z",
                "https://x.example/a?z",
                "https://x.example/a#z",
            ],
            &["https://x.example/a"],
        );
    }

    #[test]
    fn hosts() {
        // As in `host`: a leading dot is the domain and its subdomains.
        check(
            "https://.Example.com/*",
            &["https://example.com/", "https://www.EXAMPLE.com/a"],
            &["https://notexample.com/", "https://example.com.evil.example/"],
        );
        check(
            "https://*.example.com/*",
            &["https://a.example.com/"],
            &["https://example.com/"],
        );
        check(
            "https://[::1]/*",
            &["https://[::1]/"],
            &["https://[::2]/", "https://[::1]:8443/"],
        );
        check(
            "http://[fe80:*]:80*/*",
            &["http://[fe80::1]:8080/"],
            &["http://[::1]:8080/"],
        );
        check(
            "file:///home/*",
            &["file:///home/a.html"],
            &["file:///etc/hosts", "file://srv/home/a"],
        );
        check("*://*/*", &["file:///etc/hosts", "http://a/"], &["http://a:81/"]);
    }

    #[test]
    fn ports() {
        check(
            "https://x.example/*",
            &["https://x.example/", "https://x.example:443/"],
            &["https://x.example:8443/"],
        );
        // No wildcard in the host reaches the port.
        check(
            "http://localhost*/*",
            &["http://localhost/"],
            &["http://localhost:3000/"],
        );
        check(
            "http://localhost:*/*",
            &["http://localhost/", "http://localhost:3000/"],
            &[],
        );
        check(
            "https://x.example:443/*",
            &["https://x.example/"],
            &["https://x.example:8443/"],
        );
        check(
            "https://x.example:84??/*",
            &["https://x.example:8443/"],
            &["https://x.example/"],
        );
    }

    #[test]
    fn paths() {
        let org = "https://github.com/ExampleCorp/*";
        check(
            org,
            &[
                "https://github.com/ExampleCorp",
                "https://GitHub.com/examplecorp/x",
            ],
            &["https://github.com/ExampleCorpElse/x"],
        );
        let p = UrlPattern::parse("HTTPS://GitHub.com/ExampleCorp/*").unwrap();
        assert!(p.matches(&normalise("https://github.com/ExampleCorp/x"), true));
        assert!(!p.matches(&normalise("https://github.com/examplecorp/x"), true));
    }

    #[test]
    fn a_string_that_is_no_link_never_matches() {
        check("*://*/*", &[], &["", "nonexistent-thing"]);
        check("*://*:*/*", &[], &["", "nonexistent-thing"]);
    }

    #[test]
    fn host_patterns() {
        for (pat, link) in [
            ("Example.com", "https://example.com/"),
            (".example.com", "https://www.example.com/"),
            ("mastodon.*", "https://mastodon.example/"),
            ("[ab].example", "https://a.example/"),
            ("*", "https://a.example/"),
            ("", "file:///etc/hosts"),
            // IPv6, with or without brackets.
            ("[::1]", "http://[::1]/"),
            ("::1", "http://[::1]:8080/"),
            ("fe80:*", "http://[fe80::1]/"),
            ("2001:DB8::80", "http://[2001:db8::80]/"),
        ] {
            let p = parse_host(pat).unwrap_or_else(|e| panic!("{pat}: {e}"));
            assert!(
                host_matches(&normalise(link).host, &p),
                "{pat} should match {link}"
            );
        }
        for (pat, want) in [
            ("https://example.com", "must be a host alone"),
            ("example.com/x", "must be a host alone"),
            ("localhost:3000", "can't include a port"),
            ("localhost:*", "can't include a port"),
            ("*:3000", "can't include a port"),
            ("cafe:80", "can't include a port"),
            ("[::1]:80", "can't include a port"),
            ("bücher.example", "xn-- form"),
            ("a b", "can't contain ' '"),
            ("[ab", "unclosed '['"),
        ] {
            let e = parse_host(pat).expect_err(pat);
            assert!(e.contains(want), "{pat}: {e}");
        }
        let e = parse_host("me:hunter2@x.example").unwrap_err();
        assert!(e.contains("user name") && !e.contains("hunter2"), "{e}");
    }

    #[test]
    fn bad_patterns() {
        for (pat, want) in [
            ("*example*", "must be scheme://host/path"),
            ("*/admin/*", "must be scheme://host/path"),
            ("github.com/a/*", "must be scheme://host/path"),
            ("ftp://x/*", "matches none of http, https, file"),
            ("*x/?u=https://y/*", "matches none of"),
            ("https://github.com", "needs a / after the host"),
            ("https://github.com*", "needs a / after the host"),
            ("https:///x", "has no host"),
            ("https://x:/*", "isn't a number"),
            ("https://x:http/*", "isn't a number"),
            ("https://x.example?u=/y", "can't contain '='"),
            ("https://a b/*", "can't contain ' '"),
            ("https://[!/]x/*", "unclosed '['"),
            ("https://bücher.example/*", "xn-- form"),
        ] {
            let e = UrlPattern::parse(pat).expect_err(pat);
            assert!(e.contains(want), "{pat}: {e}");
        }
        let e = UrlPattern::parse("https://me:hunter2@x.example/*").unwrap_err();
        assert!(e.contains("user name") && e.contains("'x.example'"), "{e}");
        assert!(!e.contains("hunter2"), "{e}");
    }
}
