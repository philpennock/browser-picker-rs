//! Parity with the Python reference (`reference/browser-picker`): the same
//! `--explain` and `--list` output for the same links and configs. Skipped,
//! with a note, when no Python 3.11+ is available.
//!
//! Known, accepted differences are listed in `KNOWN_DIFFERENCES` and checked
//! separately below, against the Rust output alone.

mod common;
use common::{Fixture, rules_with};

const CORPUS: &[&str] = &[
    "https://github.com/examplecorp/widget-server/pull/12",
    "https://github.com/ExampleCorp",
    "https://github.com/ExampleCorpElse/x",
    "https://github.com@evil.example/ExampleCorp/x",
    "https://www.google.com/url?q=https%3A%2F%2Fold.reddit.com%2Fr%2Frust&sa=D",
    "https://docs.google.com/document/d/1",
    "https://example.org/",
    "ftp://x/",
    "mailto:someone@example.org",
    "https://WWW.Example-Corp.COM:443/",
    "https://example-corp.com.evil.example/",
    "https://bücher.example/",
    "https://m.youtube.com/watch?v=1",
    "https://youtube.com/watch?v=1",
    "https://example.net/ABC",
    "https://example.net/abc",
    "HTTPS://user:pw@Linear.App:8443/x?y#z",
    "http://linear.app:80",
    "https://[::1]:443/x",
    "https://eur01.safelinks.protection.outlook.com/?url=https%3A%2F%2Fgithub.com%2Fexample-oss%2Fx&data=1",
    "https://www.google.com/url?q=javascript%3Aalert(1)&url=https%3A%2F%2Fx.com%2F",
    "https://www.google.com/url?q=&url=https%3A%2F%2Fx.com%2Fa",
    "https://slack-redir.net/link?url=https%3A%2F%2Fwww.google.com%2Furl%3Fq%3Dhttps%253A%252F%252Fbsky.app%252Fx",
    "https://l.facebook.com/l.php?u=https%3A%2F%2Fgithub.com%2FConsultCo%2Fx",
    "https://www.youtube.com/redirect?q=https%3A%2F%2Fexample.org%2F",
    "https://github.com/myname",
    "https://github.com/mynamex",
    "https://GitHub.com/EXAMPLE-OSS/widget.go?tab=readme#install",
    "https://intranet.example/admin/users",
    "https://intranet.example/home",
    "https://other.example/admin/users",
    "https://BANK.example/login",
    "https://www.bank.example/",
    "https://bank.example.evil.example/",
    "https://shop.example/order/123",
    "https://shop.example/order/abc",
    "https://a.example/x",
    "https://A.example/x",
    "https://ab.example/x",
    "file:///etc/hosts",
    "nonexistent-thing",
];

/// (link, what the Rust does) where it deliberately differs from the
/// Python, because the `url` crate parses links the way browsers do (the
/// WHATWG URL standard) and `urlsplit` doesn't.
const KNOWN_DIFFERENCES: &[(&str, &str)] = &[
    // Dot segments are resolved, as the browser will.
    ("https://example.org/a/../b", "normalised: https://example.org/b"),
    // Non-ASCII in the path is percent-encoded.
    ("https://example.org/ü", "normalised: https://example.org/%C3%BC"),
    // A backslash is a slash in http(s) URLs, so the host is evil.example
    // (the Python saw github.com).
    (
        "https://evil.example\\@github.com/example-oss/x",
        "normalised: https://evil.example/@github.com/example-oss/x",
    ),
    // Not a valid URL at all: rejected (the Python accepted it).
    ("http://", "rejected:   http:// (not a valid link)"),
];

fn compare(f: &Fixture, args: &[&str]) {
    let Some(py) = f.run_python(args) else { return };
    let rs = f.run(args);
    let (py_out, rs_out) = (
        String::from_utf8_lossy(&py.stdout),
        String::from_utf8_lossy(&rs.stdout),
    );
    assert!(
        py.status.success(),
        "python failed: {}",
        String::from_utf8_lossy(&py.stderr)
    );
    assert_eq!(rs_out, py_out, "output differs for {args:?}");
    assert_eq!(rs.status.code(), py.status.code());
}

fn explain<'a>(urls: &[&'a str]) -> Vec<&'a str> {
    let mut v = vec!["--explain"];
    v.extend_from_slice(urls);
    v
}

#[test]
fn explain_corpus_matches_python() {
    let f = Fixture::new();
    compare(&f, &explain(CORPUS));
}

#[test]
fn explain_with_no_link_matches_python() {
    let f = Fixture::with_rules(&rules_with(&[("fallback", "\"vivaldi/Work\"")]));
    compare(&f, &["--explain"]);
    compare(&f, &explain(&["https://example.org/"]));
}

#[test]
fn unwrap_modes_match_python() {
    for mode in ["\"off\"", "\"match\"", "\"open\""] {
        let f = Fixture::with_rules(&rules_with(&[("unwrap", mode)]));
        compare(&f, &explain(CORPUS));
    }
}

#[test]
fn list_matches_python_across_configs() {
    let configs: Vec<String> = vec![
        rules_with(&[]),
        rules_with(&[("hide", "[\"vivaldi/*\"]")]),
        rules_with(&[("hide", "[\"vivaldi/*\", \"vivaldi/Personal\", \"vivaldi/Nope\"]")]),
        rules_with(&[(
            "order",
            "[\"*/Old*\", \"vivaldi/Work\", \"vivaldi/*\", \"firefox/*\", \"vivaldi/Nope\"]",
        )]),
        rules_with(&[("order", "[]"), ("hide", "\"vivaldi/Old Test\"")]),
        rules_with(&[("fallback", "\"vivaldi/Banking\""), ("hide", "[\"vivaldi/*\"]")]),
        String::new(),
    ];
    for c in configs {
        let f = Fixture::with_rules(&c);
        compare(&f, &["--list"]);
    }
    // No config file at all.
    let f = Fixture::new();
    std::fs::remove_file(f.rules_path()).unwrap();
    compare(&f, &["--list"]);
    compare(&f, &explain(&["https://example.org/"]));
}

/// Config errors: same messages, in the same order. (TOML syntax errors
/// and regex errors are worded by different libraries, so they're tested
/// in cli.rs instead.)
#[test]
fn config_errors_match_python() {
    let bad_configs = [
        rules_with(&[("fallback", "\"vivaldi/Nope\"")]),
        rules_with(&[("fallback", "5")]),
        rules_with(&[("unwrap", "\"sometimes\"")]),
        rules_with(&[("order", "[\"vivaldi/Work\", 3]")]),
        rules_with(&[("order", "\"vivaldi/Nope\"")]),
        rules_with(&[("log", "\"no\"")]),
        format!("bogus = 1\nzzz = 2\n{}", common::FIXTURE_RULES),
        "style = 3\n".into(),
        "rules = {a = 1}\n".into(),
        "rules = [1, \"x\"]\n".into(),
        r#"
[style.nosuch]
bg = "red"
[style."vivaldi/Work"]
key = "ab"
colour = "x"
[style."vivaldi/Banking"]
key = 5
[[rules]]
url = "https://a.example/*"
target = "vivaldi/work"
[[rules]]
note = "no outcome"
url = "https://b.example/*"
[[rules]]
host = "c.example"
ask = []
[[rules]]
host = "d.example"
ask = false
[[rules]]
host = "e.example"
ask = [1]
[[rules]]
target = "vivaldi/Work"
[[rules]]
host = 3
url = [1]
regex = {}
target = "vivaldi/Work"
[[rules]]
host = "f.example"
target = "vivaldi/Work"
ask = true
[[rules]]
host = "g.example"
target = 1
[[rules]]
host = "h.example"
ask = true
suggest = ["x"]
[[rules]]
host = "i.example"
ask = ["vivaldi/Nope", "vivaldi/Personal"]
suggest = "vivaldi/Gone"
oops = true
[[rules]]
note = 7
host = "j.example"
ask = "vivaldi/Personal"
[[rules]]
host = "k.example"
target = "vivaldi/Personal"
"#
        .into(),
    ];
    for c in &bad_configs {
        let f = Fixture::with_rules(c);
        compare(&f, &["--list"]);
        compare(
            &f,
            &explain(&["https://example.org/", "https://j.example/", "https://k.example/"]),
        );
    }
}

#[test]
fn known_differences_are_as_documented() {
    let f = Fixture::new();
    for (url, expect) in KNOWN_DIFFERENCES {
        let out = f.stdout(&["--explain", url]);
        assert!(out.contains(expect), "{url}: expected {expect:?} in:\n{out}");
        if let Some(py) = f.run_python(&["--explain", url]) {
            assert_ne!(
                String::from_utf8_lossy(&py.stdout),
                out,
                "{url} now matches the Python; drop it from KNOWN_DIFFERENCES"
            );
        }
    }
}
