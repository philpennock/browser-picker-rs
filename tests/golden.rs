//! `--explain` and `--list` output, and every config error message, compared
//! with recorded output in `tests/golden/`. A change in what the program
//! decides or how it says so shows up here as a diff.
//!
//! After a deliberate change, re-record and review the diff:
//!
//! ```sh
//! BROWSER_PICKER_BLESS=1 cargo test --test golden
//! git diff tests/golden
//! ```

mod common;
use common::{Fixture, TOOLS, rules_with};
use std::path::Path;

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
    // Links are parsed the way browsers parse them (the WHATWG URL
    // standard): dot segments resolved, non-ASCII percent-encoded, a
    // backslash read as a slash (so this host is evil.example), and a
    // string that isn't a URL rejected.
    "https://example.org/a/../b",
    "https://example.org/ü",
    "https://evil.example\\@github.com/example-oss/x",
    "http://",
];

/// Collects runs into one transcript, compared with `tests/golden/{name}`.
struct Transcript {
    name: &'static str,
    text: String,
}

impl Transcript {
    fn new(name: &'static str) -> Self {
        Transcript {
            name,
            text: String::new(),
        }
    }

    fn note(&mut self, s: &str) {
        self.text += &format!("### {s}\n");
    }

    fn run(&mut self, f: &Fixture, args: &[&str]) {
        let out = f.run(args);
        let root = f.root().display().to_string();
        self.text += &format!("$ browser-picker {}\n", args.join(" "));
        self.text += &String::from_utf8_lossy(&out.stdout).replace(&root, "$ROOT");
        if out.status.code() != Some(0) {
            self.text += &format!("[exit {:?}]\n", out.status.code());
        }
        self.text.push('\n');
    }

    fn check(self) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/golden")
            .join(self.name);
        if std::env::var_os("BROWSER_PICKER_BLESS").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &self.text).unwrap();
            return;
        }
        let want = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{}: {e} (BROWSER_PICKER_BLESS=1 records it)", path.display()));
        if want != self.text {
            let line = want
                .lines()
                .zip(self.text.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(want.lines().count().min(self.text.lines().count()));
            panic!(
                "output differs from {} at line {}:\n  want: {:?}\n  got:  {:?}\n\
                 (if intended: BROWSER_PICKER_BLESS=1 cargo test --test golden)",
                path.display(),
                line + 1,
                want.lines().nth(line).unwrap_or("<end>"),
                self.text.lines().nth(line).unwrap_or("<end>"),
            );
        }
    }
}

fn explain<'a>(urls: &[&'a str]) -> Vec<&'a str> {
    let mut v = vec!["--explain"];
    v.extend_from_slice(urls);
    v
}

#[test]
fn explain_corpus() {
    let mut t = Transcript::new("explain-corpus.txt");
    t.run(&Fixture::new(), &explain(CORPUS));
    t.check();
}

#[test]
fn explain_with_no_link() {
    let mut t = Transcript::new("explain-no-link.txt");
    let f = Fixture::with_rules(&rules_with(&[("fallback", "\"vivaldi/Work\"")]));
    t.run(&f, &["--explain"]);
    t.run(&f, &explain(&["https://example.org/"]));
    t.check();
}

#[test]
fn unwrap_modes() {
    let mut t = Transcript::new("unwrap-modes.txt");
    for mode in ["\"off\"", "\"match\"", "\"open\""] {
        t.note(&format!("unwrap = {mode}"));
        let f = Fixture::with_rules(&rules_with(&[("unwrap", mode)]));
        t.run(&f, &explain(CORPUS));
    }
    t.check();
}

/// `unhide`, `continue` and groups, with uGet installed and without it.
#[test]
fn explain_unhide() {
    let mut t = Transcript::new("explain-unhide.txt");
    let f = Fixture::with_rules(&format!(
        r#"
order = ["downloaders", "vivaldi/Work", "vivaldi/*"]
{TOOLS}
[groups]
downloaders = ["uget", "kget"]
[[rules]]
note = "PDFs"
url = ["*://*/*.pdf", "*://*/*.pdf[?#]*"]
unhide = "downloaders"
continue = true
[[rules]]
host = "suggests.example"
unhide = "downloaders"
suggest = "vivaldi/Social"
continue = true
[[rules]]
note = "Papers"
url = "https://papers.example/*"
unhide = "downloaders"
[[rules]]
note = "Work"
host = "work.example"
target = "vivaldi/Work"
[[rules]]
host = "limited.example"
ask = ["vivaldi/Personal", "vivaldi/Social"]
"#,
    ));
    let urls = [
        "https://work.example/report.pdf",
        "https://work.example/report.pdf?signature=a%2Fb#page=2",
        "https://work.example/report",
        "https://papers.example/1234",
        "https://papers.example/1234.pdf",
        "https://limited.example/a.pdf",
        "https://suggests.example/a.pdf",
        "https://other.example/a.pdf",
        "https://user:pw@work.example/a.pdf",
    ];
    t.note("nothing installed");
    t.run(&f, &explain(&urls));
    t.note("uGet installed");
    f.add_browser("uget-gtk");
    t.run(&f, &explain(&urls));
    t.check();
}

#[test]
fn list_across_configs() {
    let mut t = Transcript::new("list.txt");
    let configs: Vec<(&str, String)> = vec![
        ("fixture", rules_with(&[])),
        ("hide a pattern", rules_with(&[("hide", "[\"vivaldi/*\"]")])),
        (
            "hide with exact and unknown names",
            rules_with(&[("hide", "[\"vivaldi/*\", \"vivaldi/Personal\", \"vivaldi/Nope\"]")]),
        ),
        (
            "order with patterns and an unknown name",
            rules_with(&[(
                "order",
                "[\"*/Old*\", \"vivaldi/Work\", \"vivaldi/*\", \"firefox/*\", \"vivaldi/Nope\"]",
            )]),
        ),
        (
            "empty order, hide as a string",
            rules_with(&[("order", "[]"), ("hide", "\"vivaldi/Old Test\"")]),
        ),
        (
            "fallback to a target hidden by pattern",
            rules_with(&[("fallback", "\"vivaldi/Banking\""), ("hide", "[\"vivaldi/*\"]")]),
        ),
        (
            "groups, in order and hide",
            format!(
                "order = ['tools', 'mine', 'vivaldi/*']\nhide = ['tools', 'spare']\n{TOOLS}\n[groups]\n\
                 tools = ['uget', 'kget']\nmine = ['vivaldi/W*', 'vivaldi/Personal']\n\
                 spare = 'vivaldi/Old Test'\nnone = []\n"
            ),
        ),
        (
            "tools",
            "order = ['asks', 'reads']\n[tools.asks]\nlabel = 'Asks'\ncmdline = ['vivaldi', '--get={url}']\n\
             [tools.reads]\ncmdline = ['vivaldi', '-']\nurls_on_stdin = true\n\
             [tools.hides]\ncmdline = ['vivaldi', '--', '{urls}']\n\
             [tools.absent]\ncmdline = ['/no/such/program', '{urls}']\n\
             [tools.loops]\ncmdline = ['xdg-open', '{url}']\n[style.absent]\nkey = 'a'\n"
                .into(),
        ),
        ("empty file", String::new()),
    ];
    for (what, c) in configs {
        t.note(what);
        t.run(&Fixture::with_rules(&c), &["--list"]);
    }
    t.note("no config file");
    let f = Fixture::new();
    std::fs::remove_file(f.rules_path()).unwrap();
    t.run(&f, &["--list"]);
    t.run(&f, &explain(&["https://example.org/"]));
    t.check();
}

/// Every config error, in order. (TOML syntax and regex errors are worded
/// by libraries, so they're tested in cli.rs instead.)
#[test]
fn config_errors() {
    let mut t = Transcript::new("config-errors.txt");
    let bad_configs = [
        rules_with(&[("fallback", "\"vivaldi/Nope\"")]),
        rules_with(&[("fallback", "5")]),
        rules_with(&[("unwrap", "\"sometimes\"")]),
        rules_with(&[("order", "[\"vivaldi/Work\", 3]")]),
        rules_with(&[("order", "\"vivaldi/Nope\"")]),
        rules_with(&[("log", "\"no\"")]),
        rules_with(&[("log", "0")]),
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
        r#"
[[rules]]
note = "with a scheme"
host = "https://j.example"
target = "vivaldi/Work"
[[rules]]
note = "one bad host in a list"
host = ["j.example", "localhost:3000"]
target = "vivaldi/Work"
[[rules]]
host = "user:pw@j.example"
target = "vivaldi/Work"
[[rules]]
host = "j.example"
case_sensitive = "false"
target = "vivaldi/Work"
[[rules]]
host = "k.example"
target = "vivaldi/Personal"
"#
        .into(),
        r#"
[[rules]]
url = "*j.example*"
target = "vivaldi/Work"
[[rules]]
note = "one bad pattern in a list"
url = ["https://j.example/*", "https://k.example"]
target = "vivaldi/Work"
[[rules]]
url = "ftp://j.example/*"
target = "vivaldi/Work"
[[rules]]
url = "https://user:pw@j.example/*"
target = "vivaldi/Work"
[[rules]]
url = "https:///x"
target = "vivaldi/Work"
[[rules]]
url = "https://j.example:https/*"
target = "vivaldi/Work"
[[rules]]
url = "https://j.example?a=b/*"
target = "vivaldi/Work"
[[rules]]
url = "https://[!/]j.example/*"
target = "vivaldi/Work"
[[rules]]
url = "https://bücher.example/*"
target = "vivaldi/Work"
[[rules]]
url = "https://k.example/*"
target = "vivaldi/Personal"
"#
        .into(),
        // The style's letter is Work's; the last of these is fine.
        r#"
[style."vivaldi/Work"]
key = "w"
[keys]
cpoy = "f2"
copy = "ctrl+space"
down = "W"
show_link = "f2"
look_closer = ["f3", "f2"]
open_as_is = "o"
lift_cover = "shift+l"
clean_up = "ctrl+c"
"#
        .into(),
        // Only the last is right.
        r#"
safety_bypass = "user-name"
[[rules]]
host = "j.example"
target = "vivaldi/Work"
safety_bypass = "typos"
[[rules]]
host = "k.example"
target = "vivaldi/Personal"
safety_bypass = ["user-name", "lookalikes", "malformed"]
"#
        .into(),
        // Work and Social clash, and so do Banking and Personal, but only in
        // the rule's picker. Old Test is never shown with Work. Consulting
        // has the browser's letter, which is Work's too: no mistake.
        r#"
hide = ["vivaldi/Banking", "vivaldi/Old Test"]
[style.vivaldi]
key = "w"
[style."vivaldi/Social"]
key = "W"
[style."vivaldi/Work"]
key = "w"
[style."vivaldi/Old Test"]
key = "w"
[style."vivaldi/Banking"]
key = "p"
[style."vivaldi/Personal"]
key = "p"
[[rules]]
host = "j.example"
ask = ["vivaldi/Banking", "vivaldi/Personal"]
[[rules]]
host = "k.example"
ask = ["vivaldi/Personal", "vivaldi/Banking"]
[[rules]]
host = "example.org"
ask = ["vivaldi/Old Test", "vivaldi/Old Test"]
"#
        .into(),
        // Only the last rule is right. In a list, a tool that isn't installed
        // is skipped, but it can't be the one target.
        r#"
order = ["nosuch", "kget"]
hide = ["nosuch", "kget"]
fallback = "good"
[tools.kget]
cmdline = ["kget", "{urls}"]
[groups]
good = ["vivaldi/Work", "kget", "chrome/Work"]
nested = ["good"]
typo = ["vivaldi/Wrok", "kget/Work", "vivaldi", "wget"]
"two words" = "vivaldi/Work"
vivaldi = "vivaldi/*"
number = 5
[[rules]]
host = "j.example"
target = "good"
[[rules]]
host = "j.example"
unhide = "good"
suggest = "good"
[[rules]]
host = "j.example"
target = "kget"
[[rules]]
host = "j.example"
unhide = ["nosuch", "kget"]
[[rules]]
host = "j.example"
unhide = []
[[rules]]
host = "j.example"
unhide = true
[[rules]]
host = "j.example"
unhide = "good"
target = "vivaldi/Work"
[[rules]]
host = "j.example"
target = "vivaldi/Work"
continue = true
[[rules]]
host = "j.example"
ask = true
continue = false
[[rules]]
host = "j.example"
unhide = "good"
continue = "yes"
[[rules]]
host = "k.example"
unhide = ["good", "vivaldi/*"]
continue = true
"#
        .into(),
        "groups = ['uget']\ntools = ['uget']\n".into(),
        // Only the last is right. Each mistake is reported once, not again
        // where the rule uses the tool.
        r#"
order = ["empty", "nowhere"]
[tools]
number = 5
[tools."two words"]
cmdline = ["vivaldi", "{url}"]
[tools.vivaldi]
cmdline = ["vivaldi", "{url}"]
[tools.empty]
[tools.text]
cmdline = "vivaldi {url}"
[tools.nothing]
cmdline = []
[tools.program]
cmdline = ["{url}"]
[tools.nowhere]
cmdline = ["vivaldi", "--"]
[tools.both]
cmdline = ["vivaldi", "{url}", "{urls}"]
[tools.inside]
cmdline = ["vivaldi", "--get={urls}"]
[tools.stdin]
cmdline = ["vivaldi", "{url}"]
urls_on_stdin = true
[tools.toggle]
cmdline = ["vivaldi", "-"]
urls_on_stdin = "yes"
[tools.words]
cmdline = ["vivaldi", "{url}"]
label = 5
[tools.icon]
cmdline = ["vivaldi", "{url}"]
icon = true
[tools.right]
cmdline = ["vivaldi", "--a={url}", "{url}"]
exec = "x"
bg = "nosuch"
fg = 5
key = "ab"
browser_icon = false
[groups]
right = "vivaldi/Work"
text = "vivaldi/Work"
[[rules]]
host = "k.example"
unhide = ["nowhere", "nothing", "right"]
"#
        .into(),
        // A tool's letter clashes like any other, and is reported where it is:
        // the second's in its style, the fourth's in its own section.
        r#"
order = ["one", "two", "three", "vivaldi/Work", "four"]
[tools.one]
cmdline = ["vivaldi", "{url}"]
key = "W"
[tools.two]
cmdline = ["vivaldi", "{url}"]
key = "z"
[tools.three]
cmdline = ["vivaldi", "{url}"]
key = "x"
[tools.four]
cmdline = ["vivaldi", "{url}"]
key = "w"
[style.two]
key = "w"
[style."vivaldi/Work"]
key = "x"
[keys]
down = "z"
up = "x"
"#
        .into(),
        // A hidden target's letter clashes if a rule unhides it.
        r#"
hide = "spare"
[groups]
spare = "vivaldi/Old Test"
[style."vivaldi/Old Test"]
key = "w"
[style."vivaldi/Work"]
key = "w"
[[rules]]
host = "k.example"
unhide = "spare"
"#
        .into(),
    ];
    for (i, c) in bad_configs.iter().enumerate() {
        t.note(&format!("bad config {}", i + 1));
        let f = Fixture::with_rules(c);
        t.run(&f, &["--list"]);
        t.run(
            &f,
            &explain(&["https://example.org/", "https://j.example/", "https://k.example/"]),
        );
    }
    t.check();
}
