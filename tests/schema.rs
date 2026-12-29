//! `--schema-json` against the program's own checks: a corpus of configs,
//! each judged by both. The schema may miss mistakes it can't express, but
//! must never object to a config the program accepts.

mod common;

use common::{FIXTURE_RULES, Fixture};
use regex::Regex;
use serde_json::Value;

/// Keywords that say nothing about whether a config is valid.
const NOTES: &[&str] = &[
    "$schema",
    "title",
    "description",
    "default",
    "definitions",
    "x-tombi-toml-version",
    "x-tombi-string-formats",
];

/// Whether `v` fits `schema`: just the keywords the schema uses. Any other
/// is a panic, so that a new one can't go unchecked.
fn fits(root: &Value, schema: &Value, v: &Value) -> bool {
    let all = |s: &Value| s.as_array().unwrap().iter().filter(|s| fits(root, s, v)).count();
    let find = |pat: &str, text: &str| Regex::new(pat).unwrap().is_match(text);
    schema
        .as_object()
        .unwrap()
        .iter()
        .all(|(word, arg)| match word.as_str() {
            w if NOTES.contains(&w) => true,
            "$ref" => {
                let at = arg.as_str().unwrap().strip_prefix('#').unwrap();
                fits(root, root.pointer(at).unwrap(), v)
            }
            "type" => match arg.as_str().unwrap() {
                "object" => v.is_object(),
                "array" => v.is_array(),
                "string" => v.is_string(),
                "boolean" => v.is_boolean(),
                other => panic!("type {other}: teach tests/schema.rs about it"),
            },
            "const" => v == arg,
            "enum" => arg.as_array().unwrap().contains(v),
            "pattern" => v.as_str().is_none_or(|s| find(arg.as_str().unwrap(), s)),
            "format" => {
                assert_eq!(arg, "regex", "teach tests/schema.rs about this format");
                v.as_str().is_none_or(|s| Regex::new(s).is_ok())
            }
            "allOf" => all(arg) == arg.as_array().unwrap().len(),
            "anyOf" => all(arg) > 0,
            "oneOf" => all(arg) == 1,
            "minItems" => v
                .as_array()
                .is_none_or(|a| a.len() as u64 >= arg.as_u64().unwrap()),
            "items" => v.as_array().is_none_or(|a| a.iter().all(|x| fits(root, arg, x))),
            "required" => v.as_object().is_none_or(|o| {
                let keys = arg.as_array().unwrap();
                keys.iter().all(|k| o.contains_key(k.as_str().unwrap()))
            }),
            "dependencies" => v.as_object().is_none_or(|o| {
                let needs = arg
                    .as_object()
                    .unwrap()
                    .iter()
                    .filter(|(k, _)| o.contains_key(*k));
                needs
                    .flat_map(|(_, keys)| keys.as_array().unwrap())
                    .all(|k| o.contains_key(k.as_str().unwrap()))
            }),
            "properties" => v.as_object().is_none_or(|o| {
                let props = arg.as_object().unwrap();
                o.iter()
                    .all(|(k, x)| props.get(k).is_none_or(|s| fits(root, s, x)))
            }),
            "patternProperties" => v.as_object().is_none_or(|o| {
                let pats = arg.as_object().unwrap();
                o.iter()
                    .all(|(k, x)| pats.iter().all(|(p, s)| !find(p, k) || fits(root, s, x)))
            }),
            "additionalProperties" => {
                assert_eq!(arg, false, "teach tests/schema.rs about this");
                let props = schema["properties"].as_object().unwrap();
                let pats = schema.get("patternProperties").and_then(Value::as_object);
                v.as_object().is_none_or(|o| {
                    o.keys().all(|k| {
                        props.contains_key(k) || pats.is_some_and(|pats| pats.keys().any(|p| find(p, k)))
                    })
                })
            }
            other => panic!("keyword {other}: teach tests/schema.rs about it"),
        })
}

fn schema() -> Value {
    let text = Fixture::with_rules("").stdout(&["--schema-json"]);
    serde_json::from_str(&text).expect("--schema-json prints JSON")
}

/// What the program and the schema each say about a config: true is fine.
fn verdicts(schema: &Value, rules: &str) -> (bool, bool) {
    let program = !Fixture::with_rules(rules)
        .stdout(&["--list"])
        .contains("config error");
    let table: toml::Table = rules.parse().unwrap_or_else(|e| panic!("{rules}: {e}"));
    let config = serde_json::to_value(table).unwrap();
    (program, fits(schema, schema, &config))
}

#[test]
fn both_accept() {
    let schema = schema();
    let rule = |r: &str| format!("[[rules]]\n{r}\n");
    let work = |r: &str| rule(&format!("{r}\ntarget = 'vivaldi/Work'"));
    let asks = |r: &str| rule(&format!("host = 'example.com'\n{r}"));
    for rules in [
        String::new(),
        FIXTURE_RULES.into(),
        "fallback = 'ask'".into(),
        "fallback = 'vivaldi/Old Test'".into(),
        "unwrap = 'off'\nlog = false\nappearance = 'dark'\nlanguage = 'nl'".into(),
        "language = 'auto'".into(),
        "order = 'vivaldi/*'\nhide = ['chrome/*', '?ivaldi/[W]ork', 'vivaldi/Work']".into(),
        "order = []\nhide = []\nrules = []\nstyle = {}".into(),
        "[style.vivaldi]\nbg = '#0bd'\nfg = 'Light Blue'\nkey = 'é'\nbrowser_icon = false".into(),
        "[style.'vivaldi/Work']\nbg = '#123456789'\nfg = 'gray45'\nlabel = 'x'\nicon = 'y'".into(),
        "keys = {}".into(),
        "[keys]\ncopy = 'Ctrl+Y'\nshow_link = []\nclean_up = ['alt+shift+k', 'F12']\nopen_as_is = 'ALT+Enter'".into(),
        "[keys]\nopen_as_is = 'f9'\nlift_cover = ['ctrl+shift+l', 'f7']".into(),
        "[keys]\nread_clipboard = 'insert'\nswitch_clipboard = 'shift+ctrl+left'\nlook_closer = 'f1'".into(),
        "[keys]\nopen = 'o'\ncancel = ['q', 'backspace']\nup = 'k'\ndown = 'j'".into(),
        "[style]\nfirefox = {\n  key = 'f',\n}".into(), // TOML 1.1
        work("url = 'https://github.com/example-oss/*'"),
        work("url = ['*://.example.com:*/*', 'file:///srv/*', 'HTTP://[::1]:80/']"),
        work("host = ['.example.com', 'mastodon.*', '[!a]b.example', '*']"),
        work("host = ['::1', '[::1]', 'fe80::*']"),
        work("regex = '(?i)^https://(?P<name>\\pL+)\\.example/'\ncase_sensitive = true"),
        work("regex = ['a', 'b']\nhost = []\nnote = 'x'"),
        work("host = 'example.com'\nsafety_bypass = 'user-name'"),
        work("host = 'example.com'\nsafety_bypass = ['lookalikes', 'malformed']"),
        asks("ask = true\nsafety_bypass = []"),
        asks("ask = true"),
        asks("ask = 'vivaldi/Work'"),
        asks("ask = ['vivaldi/Work', 'vivaldi/Personal']\nsuggest = 'vivaldi/Work'"),
        "[tools]\n[groups]".into(),
        "[tools.uget]\ncmdline = ['vivaldi', '--', '{urls}']\nlabel = 'uGet'\nicon = 'uget-icon'\n\
         bg = 'red'\nfg = '#fff'\nkey = 'u'".into(),
        "[tools.1-a_B]\ncmdline = ['vivaldi']\nurls_on_stdin = true".into(),
        "order = ['tools', 'vivaldi/*', 'kget']\nhide = 'tools'\n[groups]\ntools = ['kget', 'chrome/Work']\n\
         [tools.kget]\ncmdline = ['kget', '{url}']".into(),
        "[groups]\n1-a_B = 'vivaldi/*'\nnone = []".into(),
        "[style.kget]\nbg = 'red'\n[tools.kget]\ncmdline = ['kget', '{url}']".into(),
        format!("{}[groups]\nmine = 'vivaldi/Work'", asks("ask = ['mine', 'vivaldi/Personal']")),
        format!("{}[groups]\nmine = 'chrome/Work'", asks("ask = 'mine'")),
        format!("{}[groups]\nmine = 'chrome/Work'", asks("unhide = 'mine'\ncontinue = true")),
        asks("unhide = ['vivaldi/Work', 'chrome/*']\nsuggest = 'vivaldi/Work'\ncontinue = false"),
    ] {
        assert_eq!(
            verdicts(&schema, &rules),
            (true, true),
            "(program, schema) on:\n{rules}"
        );
    }
}

#[test]
fn both_reject() {
    let schema = schema();
    let rule = |r: &str| format!("[[rules]]\n{r}\n");
    let work = |r: &str| rule(&format!("{r}\ntarget = 'vivaldi/Work'"));
    let asks = |r: &str| rule(&format!("host = 'example.com'\n{r}"));
    for rules in [
        "fallbak = 'ask'".into(),
        "fallback = true".into(),
        "fallback = 'vivldi/Work'".into(),
        "unwrap = 'sometimes'".into(),
        "appearance = 'Dark'".into(),
        "language = 'tlh'".into(),
        "language = ['en']".into(),
        "log = 'false'".into(),
        "order = 5".into(),
        "order = ['vivaldi/*', 'Old Test']".into(),
        "groups = 'x'".into(),
        "[groups]\ntools = 5".into(),
        "[groups]\n'my tools' = 'vivaldi/Work'".into(),
        "[groups]\n'' = 'vivaldi/Work'".into(),
        "tools = 'x'".into(),
        "[tools]\nmine = ['x', '{url}']".into(),
        "[tools.'my tool']\ncmdline = ['x', '{url}']".into(),
        "[tools.mine]".into(),
        "[tools.mine]\ncmdline = []".into(),
        "[tools.mine]\ncmdline = 'x {url}'".into(),
        "[tools.mine]\ncmdline = ['x', 5, '{url}']".into(),
        "[tools.mine]\ncmdline = ['x', '{url}']\nurls_on_stdin = 'no'".into(),
        "[tools.mine]\ncmdline = ['x', '{url}']\nlabel = 5".into(),
        "[tools.mine]\ncmdline = ['x', '{url}']\nexec = 'x'".into(),
        "[tools.mine]\ncmdline = ['x', '{url}']\nbg = '#12345'".into(),
        "[tools.mine]\ncmdline = ['x', '{url}']\nkey = 'ab'".into(),
        "[tools.mine]\ncmdline = ['x', '{url}']\nbrowser_icon = false".into(),
        "style = 'x'".into(),
        "[style]\nvivaldi = 'x'".into(),
        "[style.'vivldi/Work']\nbg = 'red'".into(),
        "[style.vivaldi]\ncolour = 'red'".into(),
        "[style.vivaldi]\nbg = '#12345'".into(),
        "[style.vivaldi]\nkey = 'ab'".into(),
        "[style.vivaldi]\nkey = '1'".into(),
        "[style.vivaldi]\nlabel = 1".into(),
        "[style.vivaldi]\nbrowser_icon = 'no'".into(),
        "keys = 'x'".into(),
        "[keys]\ncpoy = 'f2'".into(),
        "[keys]\ncopy = 5".into(),
        "[keys]\ncopy = 'super+c'".into(),
        "[keys]\ncopy = ['f2', 'ctrl+']".into(),
        "[keys]\ncopy = 'f13'".into(),
        "[keys]\ncopy = 'ctrl+é'".into(),
        "[keys]\ncancel = 'escape'".into(),
        "[keys]\nup = '1'".into(),
        "rules = 'x'".into(),
        "rules = ['x']".into(),
        work("hots = 'example.com'\nhost = 'example.com'"),
        work("note = 'nothing to match'"),
        work("host = 5"),
        work("host = 'https://example.com'"),
        work("host = 'example.com/path'"),
        work("host = 'example.com:3000'"),
        work("host = 'me@example.com'"),
        work("host = 'exämple.com'"),
        work("url = 'example.com/*'"),
        work("url = 'https://example.com'"),
        work("url = ['https://example.com/', 'https://me@example.com/']"),
        work("regex = '('"),
        work("host = 'example.com'\ncase_sensitive = 1"),
        work("host = 'example.com'\nsafety_bypass = true"),
        work("host = 'example.com'\nsafety_bypass = 'all'"),
        work("host = 'example.com'\nsafety_bypass = ['user-name', 'typos']"),
        "safety_bypass = 'user-name'".into(),
        asks(""),
        asks("target = 'vivaldi/Work'\nask = true"),
        asks("target = 'vivldi/Work'"),
        asks("target = ['vivaldi/Work']"),
        asks("ask = false"),
        asks("ask = []"),
        asks("ask = ['Old Test']"),
        asks("ask = 'vivaldi/Work'\ncontinue = true"),
        asks("target = 'vivaldi/Work'\ncontinue = false"),
        asks("ask = true\nunhide = 'vivaldi/Work'"),
        asks("target = 'vivaldi/Work'\nunhide = 'vivaldi/Work'"),
        asks("continue = true"),
        asks("unhide = 'vivaldi/Work'\ncontinue = 'yes'"),
        asks("unhide = []"),
        asks("unhide = true"),
        asks("ask = true\nsuggest = 'Old Test'"),
    ] {
        let rules: String = rules;
        assert_eq!(
            verdicts(&schema, &rules),
            (false, false),
            "(program, schema) on:\n{rules}"
        );
    }
}

/// What takes knowing the groups, or what's installed.
#[test]
fn only_the_program_rejects() {
    let schema = schema();
    for rules in [
        "fallback = 'Ask'",
        "fallback = 'vivaldi'",
        "order = 'Work'",
        "hide = ['vivaldi']",
        "hide = 'uget'",
        "[style.uget]\nbg = 'red'",
        "[style.vivldi]\nbg = 'red'",
        "[groups]\none = 'vivaldi/Work'\ntwo = 'one'",
        "[groups]\ntools = ['vivaldi/*', 'wget']",
        "[groups]\ntools = 'vivaldi'",
        "[tools.vivaldi]\ncmdline = ['x', '{url}']",
        "[tools.mine]\ncmdline = ['x']",
        "[tools.mine]\ncmdline = ['x', '{url}']\nurls_on_stdin = true",
        "[tools.mine]\ncmdline = ['x', '{url}']\n[groups]\nmine = 'vivaldi/Work'",
        "[groups]\nvivaldi = 'vivaldi/*'",
        "[groups]\nx = 'vivaldi/Nope'",
        "[[rules]]\nhost = 'example.com'\nask = 'tools'",
        "[[rules]]\nhost = 'example.com'\nunhide = 'tools'",
        "[[rules]]\nhost = 'example.com'\nunhide = 'uget'",
    ] {
        assert_eq!(
            verdicts(&schema, rules),
            (false, true),
            "(program, schema) on:\n{rules}"
        );
    }
}

/// The profiles here are the example's own, so only the schema is asked.
#[test]
fn example_fits() {
    let example: toml::Table = include_str!("../examples/rules.toml").parse().unwrap();
    let schema = schema();
    assert!(fits(&schema, &schema, &serde_json::to_value(example).unwrap()));
}
