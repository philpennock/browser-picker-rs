//! The command line end to end: config errors, hiding and ordering, launching, logging and
//! the command line. The fixture has no DISPLAY, so wherever the picker
//! would be shown the program falls back to the suggested or first target
//! and says so on stderr.

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{Fixture, TOOLS, rules_with};

/// What every run that logs says on stderr (src/log.rs).
const LOG_WARNING: &str = "browser-picker: warning: the decision log is on (log = true in rules.toml). \
It records every link in full, with any tokens in them: turn it off once you're done debugging.\n";

/// Target ids in the order `--list` shows them, hidden ones marked.
fn listed(f: &Fixture) -> Vec<String> {
    f.stdout(&["--list"])
        .lines()
        .filter_map(|l| {
            let l = l.strip_prefix("  '")?;
            let (id, rest) = l.split_once('\'')?;
            Some(if rest.contains("[hidden]") {
                format!("{id} [hidden]")
            } else {
                id.to_string()
            })
        })
        .collect()
}

fn errors(f: &Fixture) -> Vec<String> {
    f.stdout(&["--list"])
        .lines()
        .filter_map(|l| l.strip_prefix("  config error: ").map(String::from))
        .collect()
}

// ---- Discovery, order and hiding ----------------------------------------------

#[test]
fn discovery_order() {
    let f = Fixture::with_rules("");
    assert_eq!(
        listed(&f),
        [
            "vivaldi/Personal",
            "vivaldi/Work",
            "vivaldi/Consulting",
            "vivaldi/Old Test",
            "vivaldi/Banking",
            "vivaldi/Social"
        ]
    );
}

#[test]
fn sample_order_with_nothing_hidden() {
    let f = Fixture::new();
    assert_eq!(
        listed(&f),
        [
            "vivaldi/Work",
            "vivaldi/Consulting",
            "vivaldi/Personal",
            "vivaldi/Old Test",
            "vivaldi/Banking",
            "vivaldi/Social"
        ]
    );
    assert!(errors(&f).is_empty());
}

#[test]
fn hide_pattern_spares_mentioned_targets() {
    let f = Fixture::with_rules(&rules_with(&[("hide", "[\"vivaldi/*\"]")]));
    assert_eq!(
        listed(&f),
        [
            "vivaldi/Work",
            "vivaldi/Consulting",
            "vivaldi/Personal",
            "vivaldi/Banking",
            "vivaldi/Social",
            "vivaldi/Old Test [hidden]"
        ]
    );
    // Banking is a rule's target in the fixture, so it stays; Social has
    // a style and a rule; Old Test is mentioned nowhere.
}

#[test]
fn hide_pattern_spares_rule_targets() {
    // Only rules mention Banking in the fixture; take those out and it hides.
    let rules = rules_with(&[("hide", "[\"vivaldi/*\"]")]);
    let without = rules.replace("\"vivaldi/Banking\"", "\"vivaldi/Personal\"");
    assert!(listed(&Fixture::with_rules(&without)).contains(&"vivaldi/Banking [hidden]".to_string()));
    assert!(listed(&Fixture::with_rules(&rules)).contains(&"vivaldi/Banking".to_string()));
}

#[test]
fn exact_hide_wins_and_unknown_is_an_error() {
    let f = Fixture::with_rules(&rules_with(&[(
        "hide",
        "[\"vivaldi/*\", \"vivaldi/Personal\", \"vivaldi/Nope\"]",
    )]));
    let l = listed(&f);
    assert!(l.contains(&"vivaldi/Personal [hidden]".to_string()), "{l:?}");
    assert_eq!(
        errors(&f),
        ["hide: unknown target 'vivaldi/Nope' (see browser-picker --list)"]
    );
}

#[test]
fn order_patterns() {
    let f = Fixture::with_rules(&rules_with(&[(
        "order",
        "[\"*/Old*\", \"vivaldi/Work\", \"vivaldi/*\", \"firefox/*\", \"vivaldi/Nope\"]",
    )]));
    assert_eq!(
        listed(&f),
        [
            "vivaldi/Old Test",
            "vivaldi/Work",
            "vivaldi/Personal",
            "vivaldi/Consulting",
            "vivaldi/Banking",
            "vivaldi/Social"
        ]
    );
    assert_eq!(
        errors(&f),
        ["order: unknown target 'vivaldi/Nope' (see browser-picker --list)"]
    );
}

// ---- Decisions from the fixture's rules ---------------------------------------

fn decision(f: &Fixture, url: &str) -> String {
    let out = f.stdout(&["--explain", url]);
    let reason = out
        .lines()
        .find_map(|l| l.strip_prefix("decision:   "))
        .unwrap_or("");
    let action = out
        .lines()
        .find_map(|l| l.strip_prefix("action:     "))
        .unwrap_or("");
    format!("{reason} => {action}")
}

#[test]
fn fixture_rule_decisions() {
    let f = Fixture::new();
    let cases = [
        (
            "https://github.com/examplecorp/widget-server/pull/12",
            "rule 1: Work GitHub orgs => open in 'vivaldi/Work'",
        ),
        (
            "https://github.com/ExampleCorp",
            "rule 1: Work GitHub orgs => open in 'vivaldi/Work'",
        ),
        ("https://github.com/ExampleCorpElse/x", "no rule matched => ask"),
        (
            "https://github.com@evil.example/ExampleCorp/x",
            "no rule matched => ask",
        ),
        (
            "https://github.com/myname/dotfiles",
            "rule 2: Consulting GitHub orgs => open in 'vivaldi/Consulting'",
        ),
        (
            "https://WWW.Example-Corp.COM:443/",
            "rule 3: Work sites and SaaS => open in 'vivaldi/Work'",
        ),
        ("https://example-corp.com.evil.example/", "no rule matched => ask"),
        (
            "https://old.reddit.com/r/rust",
            "rule 4: Social media => open in 'vivaldi/Social'",
        ),
        (
            "https://m.youtube.com/watch?v=1",
            "rule 5: Video, signed in => open in 'vivaldi/Personal'",
        ),
        ("https://youtube.com/watch?v=1", "no rule matched => ask"),
        (
            "https://docs.google.com/document/d/1",
            "rule 6: Google Docs: could be either account => ask limited to ['vivaldi/Work', 'vivaldi/Personal'], 'vivaldi/Work' preselected",
        ),
        (
            "https://example.net/ABC",
            "rule 7: Case-sensitive regex => open in 'vivaldi/Banking'",
        ),
        ("https://example.net/abc", "no rule matched => ask"),
        (
            "https://intranet.example/admin/users",
            "rule 8 => ask, 'vivaldi/Consulting' preselected",
        ),
        ("https://intranet.example/home", "no rule matched => ask"),
        ("https://other.example/admin/users", "no rule matched => ask"),
        (
            "https://BANK.example/login",
            "rule 9: Bank => open in 'vivaldi/Banking'",
        ),
        (
            "https://www.bank.example/",
            "rule 9: Bank => open in 'vivaldi/Banking'",
        ),
        ("https://bank.example.evil.example/", "no rule matched => ask"),
        (
            "https://shop.example/order/123",
            "rule 10: Shop orders: either account, no suggestion => ask limited to ['vivaldi/Personal', 'vivaldi/Banking']",
        ),
        ("https://shop.example/order/abc", "no rule matched => ask"),
        (
            "https://A.example/x",
            "rule 11: One-letter hosts => open in 'vivaldi/Personal'",
        ),
        ("https://ab.example/x", "no rule matched => ask"),
    ];
    for (url, want) in cases {
        assert_eq!(decision(&f, url), want, "{url}");
    }
    assert!(errors(&f).is_empty(), "{:?}", errors(&f));
}

#[test]
fn ask_list_without_suggestion_uses_picker_order() {
    // No display, so the first of the limited picker's rows is used.
    let f = Fixture::new();
    let out = f.run(&["https://shop.example/order/42"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("used 'vivaldi/Personal'"));
    assert_eq!(
        f.launched(1),
        ["--profile-directory=Default -- https://shop.example/order/42"]
    );
}

// ---- Groups, unhide, continue and download tools --------------------------------

/// Rules that name uGet only through a group, so that they're right with and
/// without it installed.
fn with_downloaders(rules: &str) -> Fixture {
    Fixture::with_rules(&format!(
        "{rules}\n{TOOLS}\n[groups]\ndownloaders = ['uget', 'kget']\n\
         [[rules]]\nurl = '*://*/*.pdf'\nunhide = 'downloaders'\ncontinue = true\n\
         [[rules]]\nhost = 'unhide.example'\nunhide = 'downloaders'\n\
         [[rules]]\nhost = 'ask.example'\nask = true\n\
         [[rules]]\nhost = 'list.example'\nask = ['vivaldi/Work', 'vivaldi/Social']\n\
         [[rules]]\nhost = 'target.example'\ntarget = 'vivaldi/Work'\n"
    ))
}

/// Every way that the search of the rules can end, with uGet installed and
/// without it.
#[test]
fn unhide_adds_to_whatever_the_later_rules_say() {
    for (fallback, path, without, with) in [
        ("ask", "unhide.example/x", "ask", "ask, unhiding ['uget']"),
        ("ask", "unhide.example/x.pdf", "ask", "ask, unhiding ['uget']"),
        ("ask", "ask.example/x.pdf", "ask", "ask, unhiding ['uget']"),
        (
            "ask",
            "list.example/x.pdf",
            "ask limited to ['vivaldi/Work', 'vivaldi/Social']",
            "ask limited to ['vivaldi/Work', 'vivaldi/Social'], unhiding ['uget']",
        ),
        (
            "ask",
            "target.example/x.pdf",
            "open in 'vivaldi/Work'",
            "ask, unhiding ['uget'], 'vivaldi/Work' preselected",
        ),
        ("ask", "other.example/x.pdf", "ask", "ask, unhiding ['uget']"),
        (
            "vivaldi/Social",
            "other.example/x.pdf",
            "open in 'vivaldi/Social'",
            "ask, unhiding ['uget'], 'vivaldi/Social' preselected",
        ),
        // Nothing is unhidden for these.
        (
            "ask",
            "target.example/x",
            "open in 'vivaldi/Work'",
            "open in 'vivaldi/Work'",
        ),
        ("ask", "other.example/x", "ask", "ask"),
    ] {
        let f = with_downloaders(&format!("fallback = '{fallback}'"));
        assert_eq!(errors(&f), [""; 0]);
        let url = format!("https://{path}");
        let action = || decision(&f, &url).split_once(" => ").unwrap().1.to_string();
        assert_eq!(action(), without, "{url} without uGet, fallback {fallback}");
        f.add_browser("uget-gtk");
        assert_eq!(action(), with, "{url} with uGet, fallback {fallback}");
    }
}

/// If every rule that matches says to continue, `--explain` says what happened
/// after the last. It also says what Enter would open.
#[test]
fn explain_says_what_happens_when_the_rules_run_out() {
    let run = |rules: &str, url: &str| {
        let f = with_downloaders(rules);
        f.add_browser("uget-gtk");
        let out = f.stdout(&["--explain", url]);
        let after = out.split_once("decision:   ").unwrap().1;
        let lines = after.lines().filter(|l| !l.starts_with("offered: "));
        lines.map(String::from).collect::<Vec<_>>()
    };
    let suggest = "[[rules]]\nhost = 'other.example'\nunhide = 'uget'\nsuggest = 'uget'\ncontinue = true";
    let url = "https://other.example/x.pdf";
    assert_eq!(
        run("order = ['uget']", url),
        [
            "no later rule matched, and there's no fallback",
            "action:     ask, unhiding ['uget']",
            "selected:   'uget', the first: Enter opens it",
        ]
    );
    assert_eq!(
        run("fallback = 'vivaldi/Social'", url),
        [
            "no later rule matched (fallback)",
            "action:     ask, unhiding ['uget'], 'vivaldi/Social' preselected",
            "selected:   'vivaldi/Social': Enter opens it",
        ]
    );
    assert_eq!(
        run(&format!("fallback = 'vivaldi/Social'\n{suggest}"), url),
        [
            "no later rule matched",
            "action:     ask, unhiding ['uget'], 'uget' preselected",
            "selected:   'uget': Enter opens it",
        ]
    );
    // One that ends the search is named as before.
    assert_eq!(run("", "https://unhide.example/x.pdf")[0], "rule 2");
    // Without uGet, the rule changes nothing, but it did match.
    let f = with_downloaders("order = ['vivaldi/Social', 'vivaldi/Work']\nhide = 'vivaldi/[!SW]*'");
    let out = f.stdout(&["--explain", url]);
    let end = "decision:   no later rule matched, and there's no fallback\naction:     ask\n\
               offered:    ['vivaldi/Social', 'vivaldi/Work']\n\
               selected:   'vivaldi/Social', the first: Enter opens it\n";
    assert!(out.ends_with(end), "{out}");
    // Enter doesn't open a link that has a warning.
    let out = f.stdout(&["--explain", "https://name@other.example/"]);
    assert!(
        out.contains("\nselected:   'vivaldi/Social', the first\n"),
        "{out}"
    );
}

/// The first `suggest` or `target` met, going down the rules, is preselected.
#[test]
fn the_first_suggestion_wins() {
    let rules = |first: &str, second: &str| {
        let f = Fixture::with_rules(&format!(
            "{TOOLS}\n[[rules]]\nurl = '*://*/*.pdf'\nunhide = 'uget'\ncontinue = true\n{first}\n\
             [[rules]]\nurl = 'https://a.example/*'\nunhide = 'vivaldi/Old Test'\ncontinue = true\n{second}\n\
             [[rules]]\nhost = 'a.example'\ntarget = 'vivaldi/Work'\n"
        ));
        f.add_browser("uget-gtk");
        assert_eq!(errors(&f), [""; 0]);
        let out = f.run(&["https://a.example/x.pdf"]);
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        stderr.split("used '").nth(1).unwrap_or(&stderr).to_string()
    };
    let uget = "suggest = 'uget'";
    let social = "suggest = 'vivaldi/Social'";
    assert!(rules(uget, social).starts_with("uget'"));
    assert!(rules("", social).starts_with("vivaldi/Social'"));
    assert!(rules("", "").starts_with("vivaldi/Work'"));
}

const AWKWARD: &str = "https://Files.Example/a%2Fb/../C {url}.pdf?X-Sig=a%2Bb+c%3d&e=$HOME;'#p";

/// A tool gets the links byte for byte, as a browser does, and with no shell
/// between: as arguments, inside one, or on standard input.
#[test]
fn a_tool_gets_the_links_unchanged() {
    let other = "https://other.example/x";
    for (tool, links, want) in [
        (
            "cmdline = ['tool', '--', '{urls}', 'end']",
            &[AWKWARD, other][..],
            format!("[--]\n[{AWKWARD}]\n[{other}]\n[end]\n"),
        ),
        (
            "cmdline = ['tool', '--get=<{url}>']",
            &[AWKWARD],
            format!("[--get=<{AWKWARD}>]\n"),
        ),
        (
            "cmdline = ['tool', '-']\nurls_on_stdin = true",
            &[AWKWARD, other],
            format!("[-]\n{AWKWARD}\n{other}\n"),
        ),
    ] {
        let f = Fixture::with_rules(&format!(
            "fallback = 'mine'\n[tools.mine]\n{tool}\n[[rules]]\nregex = '.'\ntarget = 'mine'\n"
        ));
        f.set_program(
            "tool",
            "#!/bin/sh\nexec >> \"$TESTDIR/part\"\n[ $# = 0 ] || printf '[%s]\\n' \"$@\"\n\
             while read -r l; do printf '%s\\n' \"$l\"; done\nexec /bin/mv \"$TESTDIR/part\" \"$TESTDIR/got\"\n",
        );
        assert_eq!(errors(&f), [""; 0], "{tool}");
        let out = f.run(links);
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(0), "{tool}: {stderr}");
        let deadline = Instant::now() + Duration::from_secs(5);
        let got = loop {
            if let Ok(got) = std::fs::read_to_string(f.root().join("got")) {
                break got;
            }
            assert!(Instant::now() < deadline, "{tool}: it never ran: {stderr}");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(got, want, "{tool}");
    }
}

/// Links that a tool can't take as they are aren't given to it, nor changed to
/// fit, nor lost without a word. (tests/gui.rs has the window that says so.)
#[test]
fn a_tool_is_not_given_what_it_cannot_take() {
    for (tool, links, why) in [
        (
            "cmdline = ['tool', '{url}']",
            &["https://a.example/", "https://b.example/"][..],
            "only one link at a time",
        ),
        (
            "cmdline = ['tool']\nurls_on_stdin = true",
            &["https://a.example/x\nhttps://b.example/"],
            "can't take a link with a line break",
        ),
        (
            "cmdline = ['tool']\nurls_on_stdin = true",
            &[" https://a.example/x"],
            "a space at either end",
        ),
    ] {
        let f = Fixture::with_rules(&format!(
            "[tools.mine]\nlabel = 'Mine'\n{tool}\n[[rules]]\nregex = '.'\ntarget = 'mine'\n"
        ));
        f.add_browser("tool");
        let out = f.run(links);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{tool}: {stderr}");
        assert!(
            stderr.contains("Mine") && stderr.contains(why),
            "{tool}: {stderr}"
        );
        assert!(!stderr.contains("example"), "the link is on stderr: {stderr}");
        assert!(!f.root().join("launched").exists(), "{tool}");
    }
}

/// `--explain` shows what a tool gets on standard input, and what would stop.
#[test]
fn explain_a_tool_that_reads_stdin() {
    let f = Fixture::with_rules(
        "[tools.mine]\ncmdline = ['vivaldi', '-']\nurls_on_stdin = true\n\
         [[rules]]\nhost = 'a.example'\ntarget = 'mine'\n",
    );
    let out = f.stdout(&["--explain", "https://a.example/x"]);
    assert!(
        out.contains("command:    vivaldi -\non stdin:   https://a.example/x\n"),
        "{out}"
    );
    assert!(!out.contains("note:"), "{out}");
    let out = f.stdout(&["--explain", "https://a.example/x\ty"]);
    assert!(out.contains("note:       'mine' can't take a link"), "{out}");
}

/// A tool's colours and letter can be in its own section. A style overrides
/// them, one by one, and its label too.
#[test]
fn a_tool_is_styled_in_its_own_section() {
    let tool = "[tools.mine]\ncmdline = ['vivaldi', '{url}']\nlabel = 'Mine'\n\
                bg = 'red'\nfg = 'white'\nkey = 'm'\n";
    let look = |rules: &str| {
        let f = Fixture::with_rules(rules);
        assert_eq!(errors(&f), [""; 0], "{rules}");
        let out = f.stdout(&["--list"]);
        let mut lines = out.lines().skip_while(|l| !l.starts_with("  'mine'"));
        lines.nth(1).unwrap_or_default().trim().to_string()
    };
    assert_eq!(look(tool), "bg=red fg=white key=m");
    assert_eq!(
        look(&format!("{tool}[style.mine]\nbg = 'blue'\nlabel = 'Other'\n")),
        "bg=blue fg=white key=m label=Other"
    );
}

/// Nobody should find a new row in the picker because they have uGet: it
/// takes `order` or a rule to show it.
#[test]
fn an_installed_tool_stays_hidden_until_asked_for() {
    let group = "[groups]\ntools = ['uget', 'kget']\n";
    let with = |rules: &str| format!("{rules}\n{TOOLS}");
    for (rules, shown) in [
        (String::new(), false),
        ("[style.uget]\nbg = 'green'\n".into(), false),
        ("order = ['*']\n".into(), false),
        (group.into(), false),
        (
            format!("{group}[[rules]]\nhost = 'a.example'\nunhide = 'tools'\n"),
            false,
        ),
        (
            "[[rules]]\nhost = 'a.example'\nask = ['uget', 'vivaldi/Work']\n".into(),
            false,
        ),
        ("order = 'uget'\n".into(), true),
        (format!("order = 'tools'\n{group}"), true),
        (format!("order = 'tools'\nhide = 'tools'\n{group}"), false),
        (format!("order = 'uget'\nhide = 'tools'\n{group}"), false),
    ] {
        let f = Fixture::with_rules(&with(&rules));
        f.add_browser("uget-gtk");
        assert_eq!(errors(&f), [""; 0], "{rules}");
        let ids = listed(&f);
        let want = if shown { "uget" } else { "uget [hidden]" };
        assert!(
            ids.iter().any(|id| id == want),
            "should list {want}:\n{rules}\n{ids:?}"
        );
        if shown {
            assert_eq!(ids[0], "uget", "`order` puts it first:\n{rules}");
        }
    }
}

/// A group in `order` goes where it's listed, in its own order. A target
/// listed by itself goes there instead.
#[test]
fn groups_in_order() {
    let f = Fixture::with_rules(
        "order = ['mine', 'vivaldi/Social', 'vivaldi/*']\n\
         [groups]\nmine = ['vivaldi/Work', 'vivaldi/Social', 'vivaldi/Banking']\n",
    );
    assert_eq!(
        listed(&f)[..4],
        [
            "vivaldi/Work",
            "vivaldi/Banking",
            "vivaldi/Social",
            "vivaldi/Personal"
        ]
    );
}

/// An `ask` that names only groups with nothing installed asks about
/// everything, rather than show an empty picker.
#[test]
fn ask_with_nothing_installed_offers_everything() {
    let f = Fixture::with_rules(&format!(
        "{TOOLS}\n[groups]\ntools = ['uget', 'kget']\n[[rules]]\nhost = 'a.example'\nask = 'tools'\n\
         [[rules]]\nhost = 'b.example'\nask = ['tools', 'vivaldi/Work']\n"
    ));
    assert_eq!(errors(&f), [""; 0]);
    assert_eq!(decision(&f, "https://a.example/"), "rule 1 => ask");
    assert_eq!(
        decision(&f, "https://b.example/"),
        "rule 2 => ask limited to ['vivaldi/Work']"
    );
    f.add_browser("kget");
    assert_eq!(
        decision(&f, "https://a.example/"),
        "rule 1 => ask limited to ['kget']"
    );
}

/// Each rule that matches turns off the checks it names.
#[test]
fn safety_bypass_adds_up_over_continued_rules() {
    let f = Fixture::with_rules(
        "[[rules]]\nurl = '*://*/*.pdf'\nunhide = 'vivaldi/Old Test'\ncontinue = true\n\
         safety_bypass = 'user-name'\n\
         [[rules]]\nhost = 'a.example'\ntarget = 'vivaldi/Work'\n",
    );
    let warns = |url: &str| f.stdout(&["--explain", url]).contains("may be deceptive");
    assert!(warns("https://github.com@a.example/x"));
    assert!(!warns("https://github.com@a.example/x.pdf"));
}

// ---- Config errors ------------------------------------------------------------

#[test]
fn unknown_fallback_behaves_as_ask() {
    let f = Fixture::with_rules(&rules_with(&[("fallback", "\"vivaldi/Nope\"")]));
    assert_eq!(
        errors(&f),
        ["fallback: unknown target 'vivaldi/Nope' (see browser-picker --list)"]
    );
    let out = f.stdout(&["--explain", "https://example.org/"]);
    assert!(
        out.contains("decision:   no rule matched\naction:     ask"),
        "{out}"
    );
}

#[test]
fn wrong_case_target_skips_the_rule() {
    let rules = common::FIXTURE_RULES.replacen("target = \"vivaldi/Work\"", "target = \"vivaldi/work\"", 1);
    let f = Fixture::with_rules(&rules);
    assert_eq!(
        errors(&f),
        ["rule 1 (Work GitHub orgs): unknown target(s) 'vivaldi/work' (see browser-picker --list)"]
    );
    let out = f.stdout(&["--explain", "https://github.com/example-oss/x"]);
    assert!(out.contains("no rule matched"), "{out}");
}

#[test]
fn syntax_and_regex_errors_are_reported() {
    let f = Fixture::with_rules("fallback = \n");
    let e = errors(&f);
    assert_eq!(e.len(), 1);
    assert!(
        e[0].contains("rules.toml: ") && e[0].contains("(at line 1, column"),
        "{e:?}"
    );

    let f = Fixture::with_rules("[[rules]]\nregex = '(unclosed'\ntarget = \"vivaldi/Work\"\n");
    let e = errors(&f);
    assert_eq!(e.len(), 1);
    assert!(e[0].starts_with("rule 1: bad regex: "), "{e:?}");
    assert!(!e[0].contains('\n'));

    // Look-around isn't supported by the regex crate: reported, not ignored.
    let f = Fixture::with_rules("[[rules]]\nregex = '^https://(?!x)'\ntarget = \"vivaldi/Work\"\n");
    assert!(errors(&f)[0].starts_with("rule 1: bad regex: "));
}

/// The whole way through: a link can't get another site's rule by carrying
/// that site's address in its path, query, fragment or user name.
#[test]
fn url_wildcards_stay_in_the_host() {
    let f = Fixture::with_rules(
        "[[rules]]\nurl = [\"https://*.example.com/@*\", \"*://example.org/*\"]\ntarget = \"vivaldi/Social\"\n",
    );
    assert_eq!(errors(&f), [""; 0]);
    for good in ["https://a.example.com/@me", "http://example.org/x"] {
        let out = f.stdout(&["--explain", good]);
        assert!(out.contains("action:     open in 'vivaldi/Social'"), "{out}");
    }
    for bad in [
        "https://evil.example/?u=https://a.example.com/@me",
        "https://evil.example/a.example.com/@me",
        "https://evil.example/#https://example.org/x",
        "https://a.example.com@evil.example/@me",
        "https://evil.example\\.example.com/@me",
    ] {
        let out = f.stdout(&["--explain", bad]);
        assert!(out.contains("no rule matched"), "{out}");
    }
}

#[test]
fn style_values_are_checked() {
    let f = Fixture::with_rules(
        "[style.\"vivaldi/Work\"]\nbg = \"#12345\"\nfg = \"not a colour\"\nlabel = 3\nbrowser_icon = \"no\"\n\
         [style.\"vivaldi/Banking\"]\nbg = \"light blue\"\nfg = \"#fff\"\n",
    );
    assert_eq!(
        errors(&f),
        [
            "style.'vivaldi/Work': bg: unknown colour '#12345'",
            "style.'vivaldi/Work': fg: unknown colour 'not a colour'",
            "style.'vivaldi/Work': label must be text in quotes",
            "style.'vivaldi/Work': browser_icon must be true or false",
        ]
    );
}

#[test]
fn empty_target_is_an_error() {
    // Not "ask everything".
    let f = Fixture::with_rules("[[rules]]\nhost = \"x.example\"\ntarget = \"\"\n");
    assert_eq!(
        errors(&f),
        ["rule 1: unknown target(s) '' (see browser-picker --list)"]
    );
}

#[test]
fn appearance_is_checked() {
    for ok in ["auto", "light", "dark"] {
        let f = Fixture::with_rules(&format!("appearance = \"{ok}\"\n"));
        assert!(errors(&f).is_empty(), "{ok}");
    }
    let f = Fixture::with_rules("appearance = \"dim\"\n");
    assert_eq!(
        errors(&f),
        [r#"appearance: must be "auto", "light" or "dark", not 'dim'"#]
    );
}

#[test]
fn quoted_false_does_not_turn_the_log_on() {
    let f = Fixture::with_rules("log = \"false\"\nfallback = \"vivaldi/Work\"\n");
    assert_eq!(errors(&f), ["log: must be true or false, not 'false'"]);
    let out = f.run(&["https://example.org/"]);
    assert!(!String::from_utf8_lossy(&out.stderr).contains("decision log"));
    assert!(!f.log_path().exists());
}

// ---- Launching -------------------------------------------------------------

#[test]
fn chromium_family_browsers() {
    // (key, command, state directory under HOME). Chromium's is the snap's,
    // its second choice. Opera leaves names empty until the user sets one.
    let cases = [
        ("chromium", "chromium", "snap/chromium/common/chromium"),
        ("brave", "brave-browser", ".config/BraveSoftware/Brave-Browser"),
        ("opera", "opera", ".config/opera"),
    ];
    for (key, cmd, dir) in cases {
        let f = Fixture::with_rules(&format!("fallback = \"{key}/Work\"\n"));
        let state = f.home().join(dir);
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(
            state.join("Local State"),
            r#"{"profile":{"info_cache":{"Profile 1":{"name":"Work"},"Default":{"name":""}}}}"#,
        )
        .unwrap();
        f.add_browser(cmd);
        let ids = listed(&f);
        let ours: Vec<_> = ids.iter().filter(|i| i.starts_with(&format!("{key}/"))).collect();
        assert_eq!(
            ours,
            [&format!("{key}/Default"), &format!("{key}/Work")],
            "{ids:?}"
        );
        let out = f.run(&["https://example.com/a"]);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            f.launched(1),
            [format!(
                "{cmd}: --profile-directory=Profile 1 -- https://example.com/a"
            )]
        );
    }
}

#[test]
fn opera_with_its_profile_in_the_state_dir() {
    // Older Opera installs: no profile folders, an empty profile list, and
    // the profile's own files directly in ~/.config/opera.
    let f = Fixture::with_rules("fallback = \"opera/Default\"\n");
    let state = f.home().join(".config/opera");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("Local State"), r#"{"profile":{"info_cache":{}}}"#).unwrap();
    std::fs::write(state.join("Preferences"), "{}").unwrap();
    f.add_browser("opera");
    let ids = listed(&f);
    assert!(ids.contains(&"opera/Default".to_string()), "{ids:?}");
    let out = f.run(&["https://example.com/a"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // No --profile-directory: that would make a new, empty profile.
    assert_eq!(f.launched(1), ["opera: -- https://example.com/a"]);
}

#[test]
fn rule_match_opens_directly() {
    let f = Fixture::new();
    let out = f.run(&["https://github.com/example-oss/widget-server"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The fixture logs, so the warning about that, and nothing else: no link.
    assert_eq!(String::from_utf8_lossy(&out.stderr), LOG_WARNING);
    assert_eq!(
        f.launched(1),
        ["--profile-directory=Profile 1 -- https://github.com/example-oss/widget-server"]
    );
    let log = f.log();
    assert!(
        log.trim_end().ends_with(
            "'vivaldi/Work' (rule 1: Work GitHub orgs) ['https://github.com/example-oss/widget-server']"
        ),
        "{log}"
    );
    assert!(
        log.as_bytes()[..19].iter().filter(|b| b.is_ascii_digit()).count() == 14,
        "{log}"
    );
}

#[test]
fn no_link_opens_new_tab_url() {
    // No display: the picker can't open, so the first target is used.
    let f = Fixture::new();
    let out = f.run::<&str>(&[]);
    assert_eq!(out.status.code(), Some(0));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("picker failed") && err.contains("used 'vivaldi/Work'"),
        "{err}"
    );
    assert_eq!(
        f.launched(1),
        ["--profile-directory=Profile 1 -- vivaldi://startpage"]
    );
}

#[test]
fn no_link_asks_even_with_a_fallback_target() {
    let f = Fixture::with_rules(&rules_with(&[("fallback", "\"vivaldi/Banking\"")]));
    let err = String::from_utf8_lossy(&f.run::<&str>(&[]).stderr).into_owned();
    assert!(err.contains("picker failed"), "{err}");
    // ...but a link with no rule goes straight to the fallback.
    let out = f.run(&["https://example.org/"]);
    assert_eq!(String::from_utf8_lossy(&out.stderr), LOG_WARNING);
    assert_eq!(
        f.launched(2),
        [
            "--profile-directory=Profile 1 -- vivaldi://startpage",
            "--profile-directory=Profile 4 -- https://example.org/"
        ]
    );
}

#[test]
fn ask_rule_falls_back_to_suggestion() {
    let f = Fixture::new();
    let out = f.run(&["https://docs.google.com/document/d/1"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        f.launched(1),
        ["--profile-directory=Profile 1 -- https://docs.google.com/document/d/1"]
    );
}

#[test]
fn config_errors_force_the_picker() {
    let f = Fixture::with_rules(&format!("bogus = 1\n{}", common::FIXTURE_RULES));
    let out = f.run(&["https://github.com/example-oss/x"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("picker failed"), "{err}");
    assert!(f.log().contains("(picker failed"));
}

/// Rules that can't be read must not hang the program or fill memory, and the
/// link must still reach the picker, which says why. The time limit is only so
/// that a failure ends.
#[test]
fn unreadable_rules_force_the_picker_quickly() {
    let real = |f: &Fixture, size: u64| {
        let file = f.root().join("real.toml");
        std::fs::write(&file, common::FIXTURE_RULES).unwrap();
        // Sparse, and nuls aren't TOML: only a refusal by size mentions it.
        let file = std::fs::OpenOptions::new().write(true).open(file).unwrap();
        file.set_len(size).unwrap();
    };
    let link = |f: &Fixture, to: &Path| {
        std::fs::remove_file(f.rules_path()).unwrap();
        std::os::unix::fs::symlink(to, f.rules_path()).unwrap();
    };
    for (case, expected) in [
        ("fifo", "not a regular file"),
        ("/dev/zero", "not a regular file"),
        ("directory", "not a regular file"),
        ("huge", "too big (over 1 MiB)"),
        ("just over", "too big (over 1 MiB)"),
    ] {
        let f = Fixture::new();
        match case {
            "fifo" => {
                std::fs::remove_file(f.rules_path()).unwrap();
                let made = std::process::Command::new("mkfifo").arg(f.rules_path()).status();
                assert!(made.unwrap().success());
            }
            "/dev/zero" => link(&f, "/dev/zero".as_ref()),
            "directory" => link(&f, f.root()),
            size => {
                real(&f, if size == "huge" { 8 << 30 } else { (1 << 20) + 1 });
                link(&f, &f.root().join("real.toml"));
            }
        }
        // Capped memory: reading without a limit fails rather than taking
        // the machine's.
        let run = |args: &[&str]| f.run_bounded(args, Duration::from_secs(20), 1 << 30);
        let out = run(&["--explain", "https://github.com/example-oss/x"]);
        let text = String::from_utf8_lossy(&out.stdout);
        let error = format!("config error: {}: {expected}", f.rules_path().display());
        assert!(text.lines().any(|l| l == error), "{case}: {text}");

        let out = run(&["https://github.com/example-oss/x"]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("picker failed"), "{case}: {err}");
    }
}

/// The browsers' own files are read for every link too.
#[test]
fn an_unreadable_browser_file_does_not_hang() {
    let f = Fixture::new();
    let state = f.home().join(".config/vivaldi/Local State");
    std::fs::remove_file(&state).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&state).status();
    assert!(made.unwrap().success());

    f.add_browser("firefox");
    let ini = f.home().join(".mozilla/firefox/profiles.ini");
    std::fs::create_dir_all(ini.parent().unwrap()).unwrap();
    // A profile, then a comment that never ends: only the limit loses it.
    std::fs::write(&ini, "[Profile0]\nName=Work\n#").unwrap();
    assert!(listed(&f).iter().any(|t| t == "firefox/Work"));
    let file = std::fs::OpenOptions::new().write(true).open(&ini).unwrap();
    file.set_len((64 << 20) + 1).unwrap();

    let out = f.run_bounded(&["--list"], Duration::from_secs(20), 1 << 30);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!text.contains("firefox/Work"), "{text}");
}

/// As a shell's `--config <(...)` gives, and `/dev/zero` still ends.
#[test]
fn config_option_can_name_a_pipe() {
    let f = Fixture::new();
    let pipe = f.root().join("pipe");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let path = pipe.clone();
    // Opening it waits for the program to; not joined, in case that never does.
    std::thread::spawn(move || std::fs::write(path, "fallback = \"vivaldi/Banking\"\n"));
    let explain = |path: &str| {
        let args = ["--config", path, "--explain", "https://example.org/"];
        let out = f.run_bounded(&args, Duration::from_secs(20), 1 << 30);
        String::from_utf8(out.stdout).unwrap()
    };
    let out = explain(pipe.to_str().unwrap());
    assert!(out.contains("open in 'vivaldi/Banking'"), "{out}");
    let out = explain("/dev/zero");
    assert!(
        out.contains("config error: /dev/zero: too big (over 1 MiB)"),
        "{out}"
    );
}

#[test]
fn rules_can_be_a_symlink() {
    let f = Fixture::new();
    let real = f.root().join("real.toml");
    std::fs::rename(f.rules_path(), &real).unwrap();
    std::os::unix::fs::symlink(&real, f.rules_path()).unwrap();
    assert!(errors(&f).is_empty());
    f.run(&["https://github.com/example-oss/x"]);
    assert_eq!(f.launched(1).len(), 1);
}

#[test]
fn a_malformed_link_is_asked_about_even_if_a_rule_matches() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    // With no display to ask on, that's to refuse.
    let asked = |rules: Option<&str>, links: &[&[u8]]| {
        let f = rules.map_or_else(Fixture::new, Fixture::with_rules);
        let args: Vec<&OsStr> = links.iter().map(|l| OsStr::from_bytes(l)).collect();
        let out = f.run(&args);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(!err.contains("reddit"), "a link on stderr: {err}");
        let refused = out.status.code() == Some(1);
        assert_eq!(
            err.contains("not opened: the link is malformed, and the picker failed"),
            refused,
            "{err}"
        );
        assert_eq!(f.launched(usize::from(!refused)).is_empty(), refused);
        refused
    };
    let sound = b"https://www.reddit.com/r/rust";
    for bad in [
        &b"\xe9"[..],
        b"\x1b",
        b"\x7f",
        b"\n   ",
        "\u{202e}".as_bytes(),
        "\u{200b}".as_bytes(),
    ] {
        let link = [sound, bad, b"x"].concat();
        assert!(asked(None, &[&link]), "{}", link.escape_ascii());
        assert!(
            asked(Some("fallback = \"vivaldi/Social\"\n"), &[&link]),
            "{}",
            link.escape_ascii()
        );
        assert!(asked(None, &[sound, &link]), "{}", link.escape_ascii());
    }
    // Other whitespace isn't damage.
    for fine in [
        &b""[..],
        b" ",
        b" \r\n\t",
        b"/a b",
        b"/a\r\nb",
        b"/a\tb",
        "/\u{a0}b".as_bytes(),
    ] {
        let link = [b"\n ", &sound[..], fine].concat();
        assert!(!asked(None, &[&link]), "{}", link.escape_ascii());
    }
    // A rule can bypass the check, for the links it matches.
    let bypass = |check| {
        format!("[[rules]]\nhost = '*.reddit.com'\ntarget = 'vivaldi/Social'\nsafety_bypass = '{check}'\n")
    };
    let bad = b"https://www.reddit.com/\xe9";
    let other = b"https://www.redditmedia.com/\xe9";
    let rules = bypass("malformed") + "[[rules]]\nhost = '*.redditmedia.com'\ntarget = 'vivaldi/Social'\n";
    assert!(!asked(Some(&rules), &[bad]));
    assert!(!asked(Some(&rules), &[bad, sound]));
    assert!(asked(Some(&rules), &[bad, other]));
    assert!(asked(Some(&bypass("lookalikes")), &[bad]));

    let f = Fixture::new();
    let out = f.stdout(&["--explain", "https://www.reddit.com/\u{202e}"]);
    assert!(
        out.contains(
            "note:       the link is malformed, so the picker would be shown instead\n            \
             safety_bypass = [\"malformed\"] on a rule for it would allow it\n"
        ),
        "{out}"
    );
    let out = f.stdout(&["--explain", "https://www.reddit.com/\nx y"]);
    assert!(!out.contains("note:"), "{out}");
}

#[test]
fn ask_flag_forces_the_picker() {
    let f = Fixture::new();
    let out = f.run(&["--ask", "https://www.reddit.com/"]);
    let err = String::from_utf8_lossy(&out.stderr);
    // The rule's target is still the suggestion.
    assert!(err.contains("used 'vivaldi/Social'"), "{err}");
}

#[test]
fn unwrap_open_opens_the_destination() {
    let link = "https://www.google.com/url?q=https%3A%2F%2Fold.reddit.com%2Fr%2Frust&sa=D";
    let f = Fixture::new();
    f.run(&[link]);
    assert_eq!(
        f.launched(1),
        [format!("--profile-directory=Profile 10 -- {link}")]
    );

    let f = Fixture::with_rules(&rules_with(&[("unwrap", "\"open\"")]));
    f.run(&[link]);
    assert_eq!(
        f.launched(1),
        ["--profile-directory=Profile 10 -- https://old.reddit.com/r/rust"]
    );

    let f = Fixture::with_rules(&rules_with(&[("unwrap", "\"off\"")]));
    let out = f.run(&[link]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("picker failed"));
}

#[test]
fn several_links() {
    let f = Fixture::new();
    f.run(&["https://github.com/example-oss/a", "https://example-corp.com/b"]);
    assert_eq!(
        f.launched(1),
        ["--profile-directory=Profile 1 -- https://github.com/example-oss/a https://example-corp.com/b"]
    );
    // Different rules: the picker, suggesting the first link's target.
    let f = Fixture::new();
    let out = f.run(&["https://github.com/example-oss/a", "https://x.com/b"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("used 'vivaldi/Work'"));
}

/// The browser gets each link byte for byte as we did, whether a rule opens it
/// or the picker would: someone may be showing what a server does with a
/// mixed-case host. (tests/gui.rs checks a pick in the window.)
#[test]
fn links_are_opened_exactly_as_received() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let links: &[&[u8]] = &[
        b"https://GitHub.COM/x",
        b"HTTPS://example.org",
        b"https://example.org:443/",
        b"https://example.org/a/../b/./c",
        b"https:\\\\me:pw@Example.org\\p?x",
        b"https:example.org",
        b"  https://example.org/a b\tc\n",
        "https://b\u{fc}cher.example/\u{fc}?\u{fc}#\u{fc}".as_bytes(),
        b"https://example.org/%7e%7E?",
        b"https://me:@example.org/#",
        b"https://example.org/not-utf8-\xff",
        b"https://www.google.com/url?q=https%3A%2F%2FExample.org%3A443",
        b"file:///tmp/../etc/hosts",
    ];
    // Opened by a rule, and by the picker that can't open. Some of these are
    // odd enough to stop for, unless told not to.
    for action in ["target = 'vivaldi/Work'", "ask = true"] {
        for unwrap in ["", "unwrap = \"open\"\n"] {
            let f = Fixture::with_rules(&format!(
                "{unwrap}[[rules]]\nregex = '.'\n{action}\nsafety_bypass = ['user-name', 'malformed']\n"
            ));
            for link in links {
                if !unwrap.is_empty() && link.starts_with(b"https://www.google.com/url") {
                    continue; // asked for: see unwrap_open_opens_the_destination
                }
                let got = f.opened(OsStr::from_bytes(link));
                assert_eq!(
                    got.escape_ascii().to_string(),
                    link.escape_ascii().to_string(),
                    "{action} {unwrap:?}"
                );
            }
        }
    }
}

/// The site a deceptive link really goes to, for the tests below.
const TRICKS: &str = r#"
[[rules]]
host = "*.example"
target = "vivaldi/Work"
safety_bypass = BYPASS
[[rules]]
host = ["example-corp.com", "*.example-corp.com"]
target = "vivaldi/Work"
"#;

/// Runs with those rules and no display, so a link that the picker would stop
/// for is refused. Returns whether it was opened.
fn opens_unasked(bypass: &str, links: &[&str]) -> bool {
    let f = Fixture::with_rules(&TRICKS.replace("BYPASS", bypass));
    assert!(errors(&f).is_empty(), "{bypass}");
    let out = f.run(links);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("example"), "a link on stderr: {err}");
    let opened = out.status.success();
    let refusal = "not opened: the link may be deceptive, and the picker failed (";
    assert_eq!(err.contains(refusal), !opened, "{err}");
    let launched = f.launched(usize::from(opened));
    if opened {
        assert_eq!(
            launched,
            [format!("--profile-directory=Profile 1 -- {}", links.join(" "))]
        );
    } else {
        assert!(launched.is_empty(), "{launched:?}");
    }
    opened
}

#[test]
fn a_deceptive_link_is_not_opened_unasked_without_a_bypass() {
    let user = "https://example-corp.com@evil.example/";
    let letter = "https://ex\u{430}mple-corp.example/";
    let mark = "https://example-corp.com\u{2215}login.evil.example/";
    let both = "https://me@ex\u{430}mple-corp.example/";
    let fine = "https://www.example/me@home";
    let all = "['user-name', 'lookalikes']";
    for (bypass, links, want) in [
        ("[]", &[fine][..], true),
        ("[]", &[user], false),
        ("[]", &[letter], false),
        ("[]", &[mark], false),
        // Each check is its own.
        ("'user-name'", &[user], true),
        ("'user-name'", &[letter], false),
        ("'lookalikes'", &[letter], true),
        ("'lookalikes'", &[mark], true),
        ("'lookalikes'", &[user], false),
        ("'user-name'", &[both], false),
        ("'malformed'", &[both], false),
        (all, &[both], true),
        // Every link needs it, and one rule's isn't for another's links.
        (all, &[user, letter], true),
        ("'user-name'", &[user, letter], false),
        (all, &[user, "https://me@example-corp.com/"], false),
    ] {
        assert_eq!(opens_unasked(bypass, links), want, "{bypass} {links:?}");
    }
}

/// What the rule matched is inside the wrapper, so that's all it speaks for.
#[test]
fn a_bypass_is_not_for_the_wrapper_around_a_link() {
    let inside = "https://www.google.com/url?q=https%3A%2F%2Fme%40evil.example%2F";
    let outside = "https://me@www.google.com/url?q=https%3A%2F%2Fevil.example%2F";
    assert!(!opens_unasked("[]", &[inside]));
    assert!(opens_unasked("'user-name'", &[inside]));
    assert!(!opens_unasked("'user-name'", &[outside]));
}

#[test]
fn explain_says_what_is_deceptive_and_what_would_allow_it() {
    let link = "https://me:hunter2@ex\u{430}mple.example/";
    let explain = |bypass: &str, link: &str| {
        let f = Fixture::with_rules(&TRICKS.replace("BYPASS", bypass));
        f.stdout(&["--explain", link])
    };
    let out = explain("'user-name'", link);
    for want in [
        "deceptive:  \u{201c}me\u{201d} is only a user name, not the site.\n",
        "(U+0430)",
        "bypassed:   user-name (safety_bypass, on that rule)\n",
        "note:       the link may be deceptive, so the picker would be shown instead\n            \
         safety_bypass = [\"user-name\", \"lookalikes\"] on a rule for it would allow it\n",
    ] {
        assert!(out.contains(want), "no {want:?} in:\n{out}");
    }
    let out = explain("['user-name', 'lookalikes']", link);
    assert!(out.contains("bypassed:   user-name, lookalikes ("), "{out}");
    assert!(!out.contains("note:"), "{out}");
    // Nothing on a rule allows this.
    let out = explain(
        "[]",
        "https://me@www.google.com/url?q=https%3A%2F%2Fevil.example%2F",
    );
    assert!(out.contains("may be deceptive"), "{out}");
    assert!(!out.contains("would allow it"), "{out}");
}

#[test]
fn explain_shows_a_punycode_host_decoded() {
    let f = Fixture::new();
    let decoded = |link: &str| {
        let out = f.stdout(&["--explain", link]);
        let line = out.lines().find_map(|l| l.strip_prefix("decoded:    "));
        (line.map(str::to_string), out)
    };
    let (name, out) = decoded("https://XN--Bcher-KVA.example/x");
    assert_eq!(name.as_deref(), Some("b\u{fc}cher.example"), "{out}");
    assert!(
        out.contains("normalised: https://xn--bcher-kva.example/x\n"),
        "{out}"
    );
    // A fake one comes with its warning.
    let (name, out) = decoded("https://xn--xample-2of.com/");
    assert_eq!(name.as_deref(), Some("\u{435}xample.com"), "{out}");
    assert!(out.contains("deceptive:  ") && out.contains("U+0435"), "{out}");
    // Of the link inside a wrapper, as that's where it goes.
    let (name, out) = decoded("https://www.google.com/url?q=https%3A%2F%2Fxn--bcher-kva.example%2F");
    assert_eq!(name.as_deref(), Some("b\u{fc}cher.example"), "{out}");
    for link in [
        "https://b\u{fc}cher.example/",
        "https://example.org/xn--bcher-kva",
    ] {
        let (name, out) = decoded(link);
        assert_eq!(name, None, "{out}");
    }
}

/// The limit is on all the links together, as the browser gets them at once.
/// Without a display, there's no picker to say so.
#[test]
fn links_that_are_too_long_are_not_opened() {
    let link = |len| String::from_utf8(common::link_of(len)).unwrap();
    let f = Fixture::with_rules("[[rules]]\nhost = 'example.org'\ntarget = 'vivaldi/Work'\n");
    let longest = link(24_576);
    assert!(
        f.opened(longest.as_ref()) == longest.as_bytes(),
        "not opened whole"
    );
    let _ = std::fs::remove_file(f.root().join("arg"));

    let over = link(24_577);
    for links in [&[over.as_str()][..], &[&longest, "https://example.org/"]] {
        let out = f.run(links);
        assert_eq!(out.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("picker failed"), "a rule opened it: {stderr}");
        assert!(stderr.contains("too much to open"), "{stderr}");
        assert!(!stderr.contains("aaaa"), "{stderr}");
        assert!(!f.root().join("arg").exists(), "opened");
    }

    for (link, noted) in [(&longest, false), (&over, true)] {
        let out = f.stdout(&["--explain", link]);
        assert_eq!(out.contains("note:       the link is too long to open"), noted);
    }
}

#[test]
fn rejected_links() {
    let f = Fixture::new();
    let out = f.run(&["ftp://x/", "javascript:alert(1)"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Not a web link"));
    // The links themselves stay out of stderr, which often ends up in the
    // journal; they're in the dialog (and the log, if it's on).
    assert!(
        !stderr.contains("ftp://x/") && !stderr.contains("javascript"),
        "{stderr}"
    );
    assert!(f.log().contains("rejected 'ftp://x/'"));
    assert!(f.launched(0).is_empty());

    // Mixed: carry on, but the error forces the picker.
    let out = f.run(&["ftp://x/", "https://github.com/example-oss/x"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stderr).contains("picker failed"));
    assert_eq!(
        f.launched(1),
        ["--profile-directory=Profile 1 -- https://github.com/example-oss/x"]
    );
}

#[test]
fn nothing_after_double_dash_is_an_option() {
    // The desktop entry passes links after `--`, so a "link" such as
    // --edit or --config=... can't change what the program does.
    let f = Fixture::new();
    let out = f.run(&["--", "--list"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&out.stdout).contains("targets:"));
    assert!(f.launched(0).is_empty());
}

#[test]
fn explain_escapes_control_characters() {
    let f = Fixture::new();
    let wrapped = "https://www.google.com/url?q=%0Ahttps%3A%2F%2Fx.example%2F%1b%5D0%3Bpwned%07";
    let out = f.stdout(&["--explain", "mailto:a@b\x1b[2J\nFORGED", wrapped]);
    assert!(!out.contains('\x1b') && !out.contains('\x07'), "{out:?}");
    assert!(out.contains("rejected:   mailto:a@b\\x1b[2J\\nFORGED"), "{out}");
    // Unwrapped: the parsed URL, with its controls percent-encoded, or
    // dropped where they lead or trail.
    assert!(
        out.contains("unwrapped:  https://x.example/%1B]0;pwned\n"),
        "{out}"
    );
}

#[test]
fn files_become_file_urls() {
    let f = Fixture::new();
    let page = f.root().join("a page.html");
    std::fs::write(&page, "<p>hi</p>").unwrap();
    let out = f.stdout(&["--explain", "a page.html"]);
    let expect = format!(
        "url:        file://{}/a%20page.html",
        f.root().canonicalize().unwrap().display()
    );
    assert!(out.contains(&expect), "{out}");
}

#[test]
fn activation_token_passes_through_when_no_picker_shows() {
    // A rule match, and a picker that can't open (no display): the token
    // whoever opened the link gave us is the browser's to use.
    for link in [
        "https://github.com/example-oss/x",
        "https://example.org/unmatched",
    ] {
        let f = Fixture::new();
        f.record_tokens();
        let env = [
            ("XDG_ACTIVATION_TOKEN", "tok-123"),
            ("DESKTOP_STARTUP_ID", "tok-123"),
        ];
        let out = f.run_env(&[link], &env);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{link}: {stderr}");
        assert_eq!(f.tokens(), Some(("tok-123".into(), "tok-123".into())), "{link}");
    }
}

#[test]
fn launch_failure_exits_1() {
    let f = Fixture::new();
    // vivaldi found during discovery, then gone before launch: simulate with
    // a fake that isn't runnable.
    f.set_program("vivaldi", "#!/nonexistent/interpreter\n");
    let out = f.run(&["https://github.com/example-oss/x"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Could not start vivaldi"));
}

/// Without a display there's no window to say it failed in, so there's no
/// point in watching.
#[test]
fn without_a_display_the_browser_is_not_watched() {
    let f = Fixture::new();
    f.fail_once("exec /bin/sleep 5");
    let started = std::time::Instant::now();
    let out = f.run(&["https://github.com/example-oss/x"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(started.elapsed().as_secs() < 3, "waited for the browser");
}

#[test]
fn logging_is_off_by_default_private_and_rotates() {
    use std::os::unix::fs::PermissionsExt;
    // Off unless asked for, and off for a config that doesn't parse.
    for rules in [
        rules_with(&[("log", "false")]),
        String::new(),
        "log = true\n[oops".into(),
    ] {
        let f = Fixture::with_rules(&rules);
        let out = f.run(&["https://github.com/example-oss/x"]);
        assert!(!f.log_path().exists(), "{rules:?}");
        assert!(!String::from_utf8_lossy(&out.stderr).contains("decision log"));
    }

    // On: the directory and file are private, even if the file was made
    // readable by someone else first.
    let f = Fixture::new();
    std::fs::create_dir_all(f.log_path().parent().unwrap()).unwrap();
    std::fs::write(f.log_path(), vec![b'x'; 1_000_001]).unwrap();
    std::fs::set_permissions(f.log_path(), std::fs::Permissions::from_mode(0o644)).unwrap();
    f.run(&["https://github.com/example-oss/x"]);
    assert!(
        std::fs::metadata(f.log_path().with_file_name("log.1"))
            .unwrap()
            .len()
            > 1_000_000
    );
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&f.log_path()), 0o600);
    assert_eq!(mode(&f.log_path().with_file_name("log.1")), 0o600);
    let fresh = Fixture::new();
    fresh.run(&["https://github.com/example-oss/x"]);
    assert_eq!(mode(&fresh.log_path()), 0o600);
    assert_eq!(mode(fresh.log_path().parent().unwrap()), 0o700);
    assert_eq!(f.log().lines().count(), 1);

    // A symlink in the log's place isn't written through.
    let f = Fixture::new();
    let elsewhere = f.root().join("elsewhere");
    std::fs::write(&elsewhere, "").unwrap();
    std::fs::create_dir_all(f.log_path().parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&elsewhere, f.log_path()).unwrap();
    f.run(&["https://github.com/example-oss/x"]);
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "");
    assert_eq!(f.launched(1).len(), 1, "logging failed, but the link still opens");
}

// ---- Command line ------------------------------------------------------------

#[test]
fn modes_are_mutually_exclusive() {
    let f = Fixture::new();
    let out = f.run(&["--list", "--explain"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not allowed with argument --list"));
    for args in [
        &["--from-clipboard", "--ask"][..],
        &["--from-clipboard", "--explain", "--list"],
        &["--from-clipboard", "--explain", "--from-clipboard=primary"],
    ] {
        let out = f.run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(err.contains("not allowed with argument --"), "{args:?}: {err}");
    }
}

#[test]
fn long_options_abbreviate() {
    let f = Fixture::new();
    assert!(
        f.stdout(&["--expl", "https://example.org/"])
            .contains("no rule matched")
    );
    let out = f.run(&["--ex", "x"]); // only --explain starts with "ex"
    assert_eq!(out.status.code(), Some(0));
    let out = f.run(&["--in", "--li"]);
    assert_eq!(out.status.code(), Some(2));
    let out = f.run(&["--nope"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn other_config_file() {
    let f = Fixture::new();
    let other = f.root().join("other.toml");
    std::fs::write(&other, "fallback = \"vivaldi/Banking\"\n").unwrap();
    let path = other.to_str().unwrap();
    let out = f.stdout(&["--config", path, "--explain", "https://example.org/"]);
    assert!(out.contains("open in 'vivaldi/Banking'"), "{out}");
    let out = f.stdout(&[&format!("--config={path}"), "--list"]);
    assert!(out.starts_with(&format!("config: {path}\n")), "{out}");
}

#[test]
fn edit_runs_the_editor() {
    let f = Fixture::new();
    f.set_program("vim", "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$TESTDIR/edited\"\n");
    let out = f.run(&["-e", "--config", "sub/dir/r.toml"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let edited = std::fs::read_to_string(f.root().join("edited")).unwrap();
    let root = f.root().canonicalize().unwrap();
    assert_eq!(
        edited,
        format!("+/\\[\\[rules\\]\\]\n{}/sub/dir/r.toml\n", root.display())
    );
    assert!(root.join("sub/dir").is_dir());

    // $EDITOR is split like a shell would.
    let out = std::process::Command::new(common::BIN)
        .env_clear()
        .env("HOME", f.home())
        .env("PATH", f.bin())
        .env("TESTDIR", f.root())
        .env("EDITOR", "vim -R")
        .arg("--edit")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let edited = std::fs::read_to_string(f.root().join("edited")).unwrap();
    assert!(edited.starts_with("-R\n+/"), "{edited}");

    // No editor at all.
    std::fs::remove_file(f.bin().join("vim")).unwrap();
    assert_eq!(f.run(&["--edit"]).status.code(), Some(69));
}

#[test]
fn install_writes_desktop_entry() {
    let f = Fixture::new();
    let out = f.run(&["--install"]);
    assert_eq!(out.status.code(), Some(0));
    let entry =
        std::fs::read_to_string(f.home().join(".local/share/applications/browser-picker.desktop")).unwrap();
    let bin = std::path::Path::new(common::BIN).canonicalize().unwrap();
    assert!(
        entry.contains(&format!("Exec={} -- %U\n", bin.display())),
        "{entry}"
    );
    // GLib gives an activation token only to entries that ask for one.
    assert!(entry.contains("\nStartupNotify=true\n"), "{entry}");
    assert!(
        entry.contains(
            "MimeType=x-scheme-handler/http;x-scheme-handler/https;text/html;application/xhtml+xml;"
        )
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout
            .contains("skipped (not installed): xdg-settings set default-web-browser browser-picker.desktop")
    );
}

/// Scripts and bug reports rely on it.
#[test]
fn the_command_line_stays_in_english() {
    let f = Fixture::with_rules("language = 'nl'\nfallbak = 'ask'");
    for args in [
        &["--explain", "https://example.org/"][..],
        &["--list"],
        &["--help"],
        &["mailto:me@example.com"],
    ] {
        let en = f.run_env(args, &[("LANG", "C.UTF-8")]);
        let nl = f.run_env(args, &[("LANG", "nl_NL.UTF-8")]);
        assert_eq!((&en.stdout, &en.stderr), (&nl.stdout, &nl.stderr), "{args:?}");
        let all = String::from_utf8([en.stdout, en.stderr].concat()).unwrap();
        assert!(!all.contains("regel") && !all.contains("geen"), "{all}");
    }
}

/// We set a variable for Pango, which isn't for the browser; the user's own is.
#[test]
fn the_browser_gets_no_variable_of_ours() {
    let f = Fixture::with_rules("language = 'ja'");
    f.set_program(
        "vivaldi",
        "#!/bin/sh\nprintf '%s||' \"${PANGO_LANGUAGE-none}\" > \"$TESTDIR/token\"\n",
    );
    for (env, want) in [(&[][..], "none"), (&[("PANGO_LANGUAGE", "fr")], "fr")] {
        f.run_env(&["https://example.org/"], env);
        assert_eq!(f.tokens().expect("opened").0, want);
        std::fs::remove_file(f.root().join("token")).unwrap();
    }
}

/// The desktop picks the line for its own language.
#[test]
fn desktop_entries_come_in_every_language() {
    let f = Fixture::new();
    f.stdout(&["--install"]);
    let read = |n: &str| std::fs::read_to_string(f.home().join(".local/share/applications").join(n)).unwrap();
    let launcher = read("browser-picker-clipboard.desktop");
    for line in [
        "Name=Open Copied Link",
        "Name[nl]=Gekopieerde link openen",
        "Name[ja]=コピーしたリンクを開く",
        "Name[fr]=Modifier les règles",
        "Name[de]=Markierten Text öffnen",
        "Name[zh_CN]=打开复制的链接",
        "Name[zh_SG]=打开复制的链接",
        "Name[zh_TW]=開啟複製的連結",
        "Name[zh_HK]=開啟複製的連結",
        "Name[uk]=Відкрити скопійоване посилання",
        "Keywords[es]=navegador;portapapeles;enlace;pegar;url;",
    ] {
        let found = launcher.lines().filter(|l| *l == line).count();
        assert_eq!(found, 1, "{line:?} in:\n{launcher}");
    }
    assert!(
        read("browser-picker.desktop").contains("\nComment[nl]=Kies in welk browserprofiel"),
        "the handler's"
    );
}

/// The launcher people see and pin, beside the hidden link handler.
#[test]
fn install_writes_a_launcher_for_the_clipboard() {
    let f = Fixture::new();
    // Each needs its own quoting: the first in Exec, the second everywhere.
    let config = f.home().join("con fig");
    let data = f.home().join("da\\ta");
    let out = std::process::Command::new(common::BIN)
        .env_clear()
        .env("HOME", f.home())
        .env("PATH", f.bin())
        .env("XDG_CONFIG_HOME", &config)
        .env("XDG_DATA_HOME", &data)
        .arg("--install")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let read = |name: &str| std::fs::read_to_string(data.join("applications").join(name)).unwrap();
    let entry = read("browser-picker-clipboard.desktop");
    let bin = std::path::Path::new(common::BIN).canonicalize().unwrap();
    let bin = bin.display();
    let icon = data.join("icons/hicolor/scalable/apps/browser-picker.svg");
    for line in [
        format!("Exec={bin} --from-clipboard -- %U"),
        format!("Exec={bin} --from-clipboard=primary"),
        format!("Exec=xdg-open \"{}/browser-picker/rules.toml\"", config.display()),
        format!("Icon={}", icon.display().to_string().replace('\\', "\\\\")),
        "StartupNotify=true".into(),
        "StartupWMClass=browser-picker-clipboard".into(),
        "Actions=primary;edit;".into(),
    ] {
        assert!(entry.lines().any(|l| l == line), "no {line:?} in:\n{entry}");
    }
    // Shown, and never offered as a way to open links or files.
    assert!(
        !entry.contains("NoDisplay") && !entry.contains("MimeType"),
        "{entry}"
    );
    assert!(read("browser-picker.desktop").contains("\nNoDisplay=true\n"));
    assert!(std::fs::read_to_string(&icon).unwrap().starts_with("<svg "));
}

/// A schema saved beside the rules is kept in step with the program, but
/// nobody is given one they didn't ask for.
#[test]
fn install_updates_a_saved_schema() {
    let f = Fixture::with_rules("");
    let schema = f.rules_path().with_file_name("rules.schema.json");
    let install = || {
        let out = f.run(&["--install"]);
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        assert_eq!(out.status.code(), Some(0), "{stdout}");
        stdout
    };
    let stdout = install();
    assert!(!schema.exists(), "made a schema nobody asked for");
    assert!(!stdout.contains("schema"), "{stdout}");

    // A symlink, as people keep it with their dotfiles: it must stay one.
    let real = f.home().join("dotfiles.json");
    std::fs::write(&real, "{}").unwrap();
    std::os::unix::fs::symlink(&real, &schema).unwrap();
    let stdout = install();
    assert!(
        stdout.contains(&format!("\nupdated {}\n", schema.display())),
        "{stdout}"
    );
    assert_eq!(
        std::fs::read_to_string(&real).unwrap(),
        f.stdout(&["--schema-json"])
    );
    assert!(schema.is_symlink(), "the symlink was replaced");
    assert_eq!(std::fs::read_to_string(f.rules_path()).unwrap(), "");

    let stdout = install();
    assert!(
        stdout.contains(&format!("\nalready up to date: {}\n", schema.display())),
        "{stdout}"
    );

    // Can't be written (a directory, as tests may run as root): only a warning.
    std::fs::remove_file(&schema).unwrap();
    std::fs::create_dir(&schema).unwrap();
    let stdout = install();
    assert!(
        stdout.contains(&format!("\nwarning: cannot update {}: ", schema.display())),
        "{stdout}"
    );
}

/// Whatever is where the schema should be, --install neither hangs on it nor
/// reads it all.
#[test]
fn install_survives_an_odd_schema() {
    use std::os::unix::process::CommandExt;
    use std::time::{Duration, Instant};
    let f = Fixture::with_rules("");
    let schema = f.rules_path().with_file_name("rules.schema.json");
    let install = || {
        let stdout = f.root().join("stdout");
        let mut cmd = std::process::Command::new(common::BIN);
        // So a bug here can't eat all the memory.
        let limit = libc::rlimit {
            rlim_cur: 1 << 30,
            rlim_max: 1 << 30,
        };
        // SAFETY: setrlimit is a plain system call.
        unsafe {
            cmd.pre_exec(move || match libc::setrlimit(libc::RLIMIT_AS, &limit) {
                0 => Ok(()),
                _ => Err(std::io::Error::last_os_error()),
            });
        }
        let mut child = cmd
            .env_clear()
            .env("HOME", f.home())
            .env("PATH", f.bin())
            .arg("--install")
            .stdout(std::fs::File::create(&stdout).unwrap())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() {
                break s;
            }
            if Instant::now() > deadline {
                child.kill().unwrap();
                panic!("--install hung on {}", schema.display());
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let stdout = std::fs::read_to_string(&stdout).unwrap();
        assert_eq!(status.code(), Some(0), "{stdout}");
        stdout
    };
    let refused = format!(
        "\nwarning: cannot update {}: not a regular file\n",
        schema.display()
    );

    // A pipe nobody writes to: just opening it would block.
    let path = std::ffi::CString::new(schema.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: a valid NUL-terminated path.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    let stdout = install();
    assert!(stdout.contains(&refused), "{stdout}");

    // A device that never ends.
    std::fs::remove_file(&schema).unwrap();
    std::os::unix::fs::symlink("/dev/zero", &schema).unwrap();
    let stdout = install();
    assert!(stdout.contains(&refused), "{stdout}");

    // A terabyte, all of it a hole: too big to read whole.
    std::fs::remove_file(&schema).unwrap();
    std::fs::File::create(&schema).unwrap().set_len(1 << 40).unwrap();
    let stdout = install();
    assert!(
        stdout.contains(&format!("\nupdated {}\n", schema.display())),
        "{stdout}"
    );
    assert_eq!(
        std::fs::read_to_string(&schema).unwrap(),
        f.stdout(&["--schema-json"])
    );
}

/// `xdg-settings set default-web-browser` also registers `about` and
/// `unknown`, which we refuse, in mimeapps.list and in our desktop entry.
#[test]
fn install_undoes_what_xdg_settings_adds() {
    let f = Fixture::new();
    // Shell builtins only: the PATH here has nothing else.
    f.set_program(
        "xdg-settings",
        r#"#!/bin/sh
printf '%s\n' '[Default Applications]' 'x-scheme-handler/mailto=mail.desktop' \
  "text/html=$3" "x-scheme-handler/http=$3" "x-scheme-handler/https=$3" \
  "x-scheme-handler/about=$3" "x-scheme-handler/unknown=$3" > "$HOME/dotfiles.list"
printf '%s\n' '[Desktop Entry]' \
  'MimeType=x-scheme-handler/unknown;x-scheme-handler/about;x-scheme-handler/http;' \
  > "$HOME/.local/share/applications/$3"
"#,
    );
    // A symlink, as people keep it with their dotfiles: it must stay one.
    let list = f.home().join(".config/mimeapps.list");
    std::fs::write(f.home().join("dotfiles.list"), "").unwrap();
    std::os::unix::fs::symlink("../dotfiles.list", &list).unwrap();

    let out = f.run(&["--install"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("running: xdg-settings set default-web-browser browser-picker.desktop\n  ok ("),
        "{stdout}"
    );
    assert!(
        stdout.contains("mimeapps.list: x-scheme-handler/about, x-scheme-handler/unknown\n"),
        "{stdout}"
    );
    assert_eq!(
        std::fs::read_to_string(&list).unwrap(),
        "[Default Applications]\n\
         x-scheme-handler/mailto=mail.desktop\n\
         text/html=browser-picker.desktop\n\
         x-scheme-handler/http=browser-picker.desktop\n\
         x-scheme-handler/https=browser-picker.desktop\n"
    );
    assert!(list.is_symlink(), "mimeapps.list was replaced");
    let entry =
        std::fs::read_to_string(f.home().join(".local/share/applications/browser-picker.desktop")).unwrap();
    assert!(
        entry.contains(
            "\nMimeType=x-scheme-handler/http;x-scheme-handler/https;text/html;application/xhtml+xml;\n"
        ),
        "{entry}"
    );
}

/// xdg-settings can take seconds: each command is named before it runs, so
/// a wait doesn't look like a hang, and a failure says why.
#[test]
fn install_names_each_command_before_running_it() {
    let f = Fixture::new();
    // Each fake copies what --install had printed by the time it started.
    // Shell builtins only: the PATH here has nothing else.
    for (tool, end) in [
        ("xdg-settings", "exit 0"),
        ("xdg-mime", "echo 'no luck' >&2; exit 3"),
    ] {
        let script = format!(
            "#!/bin/sh\nwhile read -r l; do printf '%s\\n' \"$l\"; done \
             < \"$TESTDIR/stdout\" > \"$TESTDIR/seen-{tool}\"\n{end}\n"
        );
        f.set_program(tool, &script);
    }
    let stdout = f.root().join("stdout");
    let status = std::process::Command::new(common::BIN)
        .env_clear()
        .env("HOME", f.home())
        .env("PATH", f.bin())
        .env("TESTDIR", f.root())
        .arg("--install")
        .stdout(std::fs::File::create(&stdout).unwrap())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(0));
    for (tool, command) in [
        (
            "xdg-settings",
            "running: xdg-settings set default-web-browser browser-picker.desktop",
        ),
        (
            "xdg-mime",
            "running: xdg-mime default browser-picker.desktop x-scheme-handler/http",
        ),
    ] {
        let seen = std::fs::read_to_string(f.root().join(format!("seen-{tool}"))).unwrap();
        let last = seen.lines().last().unwrap_or_default();
        assert!(last.starts_with(command), "{tool} started after only:\n{seen}");
    }
    let all = std::fs::read_to_string(&stdout).unwrap();
    assert!(
        all.lines()
            .any(|l| l.starts_with("  failed (exit status: 3, ") && l.ends_with(" s): no luck")),
        "{all}"
    );
}

// ---- The build ---------------------------------------------------------------

#[test]
fn binary_does_not_link_libdbus() {
    // FLTK's Wayland backend links libdbus unless cmake/fltk-options.cmake
    // reached its build (via .cargo/config.toml). CMake reads that file only
    // when FLTK's build directory is first configured.
    let bin = std::fs::read(common::BIN).unwrap();
    assert!(
        !bin.windows(12).any(|w| w == b"libdbus-1.so"),
        "the binary links libdbus: FLTK was configured without \
         cmake/fltk-options.cmake. `cargo clean -p fltk-sys` and rebuild."
    );
}

#[test]
fn the_example_rules_are_valid() {
    // Against the fixture's Vivaldi profiles: the only complaints allowed
    // are about profiles and browsers this machine doesn't have.
    let f = Fixture::new();
    let example = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/rules.toml");
    let out = f.run(&[
        "--config",
        example,
        "--explain",
        "https://github.com/my-employer/x",
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    for l in stdout.lines().filter(|l| l.starts_with("config error")) {
        assert!(
            l.contains("unknown target 'firefox/") || l.contains("unknown target 'vivaldi/Guest'"),
            "{l}"
        );
    }
    assert!(stdout.contains("vivaldi/Work"), "{stdout}");
}

/// The Mastodon rules in the example lean on their order: a sure host or a
/// post link opens at once, and only what's left asks.
#[test]
fn the_example_mastodon_rules_open_or_ask() {
    let example = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/rules.toml"));
    let f = Fixture::with_rules(example);
    let sure = "Mastodon: sure of the host => open in 'vivaldi/Social'";
    let post = "Mastodon: post link, any host => open in 'vivaldi/Social'";
    let likely = "Mastodon: probably, from the host => ask, 'vivaldi/Social' preselected";
    let none = "no rule matched => ask";
    let cases = [
        ("https://mastodon.social/@someone", sure),
        ("https://mastodon.example/@someone", sure),
        ("https://hachyderm.io/@someone/115700000000000001", sure),
        ("https://fedi.example/@someone/115700000000000001", post),
        (
            "https://fedi.example/@a@other.example/115700000000000001?x=1",
            post,
        ),
        // The host alone would ask, but a post number settles it.
        ("https://social.example/@someone/115700000000000001", post),
        ("https://myname.social/@someone", likely),
        ("https://social.example/@someone", likely),
        ("https://toot.example/@someone", likely),
        // Not a profile or a post.
        ("https://mastodon.social/about", none),
        ("https://social.example/", none),
        ("https://fedi.example/@someone", none),
        // Other sites' /@name links, and a number of the wrong length.
        ("https://www.youtube.com/@someone", none),
        ("https://www.tiktok.com/@someone/video/7300000000000000001", none),
        ("https://medium.com/@someone/10-things-1234567890ab", none),
        ("https://fedi.example/@someone/1157000000000000012", none),
        // A Mastodon link inside another site's link.
        ("https://evil.example/?u=https://myname.social/@someone", none),
    ];
    for (url, want) in cases {
        let got = decision(&f, url);
        // The rule's number isn't the point, and changes as rules are added.
        let got = match got.strip_prefix("rule ").and_then(|r| r.split_once(": ")) {
            Some((_, rest)) => rest,
            None => &got,
        };
        assert_eq!(got, want, "{url}");
    }
}

/// `--version` carries the build stamp this test was compiled with, so a
/// stale binary (one built with another stamp, or packaged over the real
/// one) fails here instead of quietly running old code everywhere else.
#[test]
fn version_carries_the_build_stamp() {
    let f = Fixture::new();
    let want = match option_env!("BROWSER_PICKER_BUILD_STAMP") {
        Some(s) if !s.is_empty() => format!("browser-picker {} ({s})\n", env!("CARGO_PKG_VERSION")),
        _ => format!("browser-picker {}\n", env!("CARGO_PKG_VERSION")),
    };
    for flag in ["--version", "-V", "--vers"] {
        let out = f.run(&[flag]);
        assert_eq!(out.status.code(), Some(0), "{flag}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), want, "{flag}");
    }
}

/// The clipboard isn't read when a link is given, so this needs no display.
#[test]
fn explain_prefers_a_link_given_to_the_clipboard() {
    let f = Fixture::new();
    let link = "https://github.com/ExampleCorp/x";
    let out = f.run(&["--from-clipboard", "--explain", link]);
    assert_eq!(out.status.code(), Some(0));
    let with = String::from_utf8(out.stdout).unwrap();
    let note = "note:       --from-clipboard always asks first, with that browser selected\n";
    assert!(with.contains(note), "{with}");
    assert_eq!(with.replace(note, ""), f.stdout(&["--explain", link]));
}

#[test]
fn from_clipboard_takes_the_name_of_one_and_needs_a_display() {
    let f = Fixture::new();
    for option in ["--from-clipboard", "--from-clipboard=primary", "--from=clipboard"] {
        let out = f.run(&[option]);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(1), "{option}: {err}");
        assert!(err.contains("the clipboard can't be read"), "{option}: {err}");
    }
    for args in [
        ["--from-clipboard", "--explain"],
        ["--explain", "--from-clipboard"],
    ] {
        let out = f.run(&args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}: explained something");
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(err.contains("can't read the clipboard"), "{args:?}: {err}");
    }
    let out = f.run(&["--from-clipboard=secondary"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(f.launched(0).is_empty(), "opened a browser regardless");
}
