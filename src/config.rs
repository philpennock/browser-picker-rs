//! Config: loading and checking rules.toml.
//!
//! Every problem is collected into `Config::errors` rather than stopping at
//! the first: if there are any, the picker is always shown with the errors
//! on top, so a typo never silently sends a link to the wrong profile. Bad
//! rules are skipped; the rest still apply.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use regex::{Regex, RegexBuilder};
use toml::{Table, Value};

use crate::browsers::{BROWSERS, HIDE};
use crate::colour;
use crate::deception::{CHECKS, Check};
use crate::discover::Targets;
use crate::files::{read_any, read_regular, text};
use crate::keys::Keys;
use crate::lang::{self, Text};
use crate::launch::config_path;
use crate::order::resolve_hidden;
use crate::quote::{repr, repr_value, str_value};
use crate::urlpattern::{UrlPattern, parse_host};

/// The most of rules.toml that's read: room for thousands of rules, but not
/// enough to keep a link waiting long.
const RULES_MAX: u64 = 1024 * 1024;

#[derive(Debug)]
pub struct Rule {
    pub n: usize,
    pub note: String,
    pub url: Vec<UrlPattern>,
    pub host: Vec<String>,
    pub regex: Vec<Regex>,
    pub case_sensitive: bool,
    /// Open here without asking.
    pub target: Option<String>,
    /// Picker limited to these (`None`: everything).
    pub ask: Option<Vec<String>>,
    /// Preselected in the picker.
    pub suggest: Option<String>,
    /// Safety checks that its links don't get.
    pub safety_bypass: Vec<Check>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unwrap {
    Off,
    Match,
    Open,
}

/// Light or dark picker. `Auto` asks the desktop (over D-Bus).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearance {
    Auto,
    Light,
    Dark,
}

#[derive(Debug)]
pub struct Config {
    pub path: PathBuf,
    pub appearance: Appearance,
    /// `None` is "auto": the desktop's.
    pub language: Option<&'static Text>,
    /// `None` is "ask".
    pub fallback: Option<String>,
    pub unwrap: Unwrap,
    pub order: Vec<String>,
    /// Style tables by target id or browser key, in file order.
    pub style: Vec<(String, Table)>,
    pub keys: Keys,
    pub rules: Vec<Rule>,
    pub log: bool,
    /// As written.
    pub hide: Vec<String>,
    /// Resolved target ids.
    pub hidden: Vec<String>,
    pub errors: Vec<String>,
}

impl Config {
    fn empty(path: &Path) -> Self {
        Config {
            path: path.to_path_buf(),
            appearance: Appearance::Auto,
            language: None,
            fallback: None,
            unwrap: Unwrap::Match,
            order: vec![],
            style: vec![],
            keys: Keys::default(),
            rules: vec![],
            log: false,
            hide: vec![],
            hidden: vec![],
            errors: vec![],
        }
    }

    pub fn style(&self, key: &str) -> Option<&Table> {
        self.style.iter().find(|(k, _)| k == key).map(|(_, t)| t)
    }
}

/// The JSON Schema that `--schema-json` prints, for editors. Written by hand:
/// it has to accept everything the checks below accept, and should catch
/// whatever it can of the rest. The tests here and in `tests/schema.rs` keep
/// the two in step.
pub const SCHEMA_JSON: &str = include_str!("rules.schema.json");

const TOP_KEYS: &[&str] = &[
    "fallback",
    "unwrap",
    "order",
    "style",
    "keys",
    "rules",
    "log",
    "hide",
    "appearance",
    "language",
];
const RULE_KEYS: &[&str] = &[
    "note",
    "url",
    "host",
    "regex",
    "case_sensitive",
    "target",
    "ask",
    "suggest",
    "safety_bypass",
];
const STYLE_KEYS: &[&str] = &["bg", "fg", "label", "icon", "key", "browser_icon"];

/// A string or a list of strings. `None` (with an error) for anything else.
pub fn strlist(v: Option<&Value>, what: &str, errs: &mut Vec<String>) -> Option<Vec<String>> {
    match v {
        None => Some(vec![]),
        Some(Value::String(s)) => Some(vec![s.clone()]),
        Some(Value::Array(a)) if a.iter().all(Value::is_str) => Some(
            a.iter()
                .map(|x| x.as_str().unwrap_or_default().to_string())
                .collect(),
        ),
        Some(_) => {
            errs.push(format!("{what}: expected a string or a list of strings"));
            None
        }
    }
}

/// `true` or `false`; missing is `false`. `None` (with an error) for anything
/// else: `log = "false"` is a mistake, not a way to turn logging on.
fn boolean(v: Option<&Value>, what: &str, errs: &mut Vec<String>) -> Option<bool> {
    match v {
        None => Some(false),
        Some(Value::Boolean(b)) => Some(*b),
        Some(v) => {
            errs.push(format!("{what}: must be true or false, not {}", repr_value(v)));
            None
        }
    }
}

fn unknown_keys(t: &Table, allowed: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = t
        .keys()
        .filter(|k| !allowed.contains(&k.as_str()))
        .cloned()
        .collect();
    v.sort();
    v
}

pub fn load_config(path: &Path, targets: &Targets) -> Config {
    let mut cfg = Config::empty(path);
    parse_config(&mut cfg, targets);
    let mut patterns: Vec<String> = HIDE.iter().map(|s| s.to_string()).collect();
    patterns.sort();
    patterns.extend(cfg.hide.iter().cloned());
    cfg.hidden = resolve_hidden(&patterns, targets, &mut cfg);
    cfg
}

/// "line 3, column 5" from a byte offset.
fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, col)
}

fn bad_regex(e: &regex::Error) -> String {
    match e {
        regex::Error::Syntax(s) => {
            // The message is several lines with a caret diagram; keep the
            // last line, "error: ...".
            let last = s.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or(s);
            last.trim().trim_start_matches("error: ").to_string()
        }
        other => other.to_string(),
    }
}

fn parse_config(cfg: &mut Config, targets: &Targets) {
    let path = cfg.path.clone();
    // `--config` can name a pipe on purpose: `--config <(...)`.
    let read = if path == config_path() {
        read_regular
    } else {
        read_any
    };
    let text = match read(&path, RULES_MAX).and_then(text) {
        Ok(t) => t,
        // No config yet: every link goes to the picker.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            cfg.errors.push(format!("{}: {e}", path.display()));
            return;
        }
    };
    let data: Table = match text.parse() {
        Ok(d) => d,
        Err(e) => {
            let e: toml::de::Error = e;
            let at = e
                .span()
                .map(|s| {
                    let (l, c) = line_col(&text, s.start);
                    format!(" (at line {l}, column {c})")
                })
                .unwrap_or_default();
            let msg = e.message().trim().replace('\n', " ");
            cfg.errors.push(format!("{}: {msg}{at}", path.display()));
            return;
        }
    };
    let errs = &mut cfg.errors;

    for k in unknown_keys(&data, TOP_KEYS) {
        errs.push(format!("unknown top-level key {}", repr(&k)));
    }

    let known = |tid: &str| targets.contains(tid);

    cfg.fallback = match data.get("fallback") {
        None => None,
        Some(Value::String(s)) if s == "ask" => None,
        Some(Value::String(s)) if known(s) => Some(s.clone()),
        Some(v) => {
            errs.push(format!("fallback: unknown target {}", repr_value(v)));
            None
        }
    };

    cfg.unwrap = match data.get("unwrap") {
        None => Unwrap::Match,
        Some(Value::String(s)) if s == "off" => Unwrap::Off,
        Some(Value::String(s)) if s == "match" => Unwrap::Match,
        Some(Value::String(s)) if s == "open" => Unwrap::Open,
        Some(v) => {
            errs.push(format!(
                "unwrap: must be \"off\", \"match\" or \"open\", not {}",
                repr_value(v)
            ));
            Unwrap::Match
        }
    };

    cfg.appearance = match data.get("appearance") {
        None => Appearance::Auto,
        Some(Value::String(s)) if s == "auto" => Appearance::Auto,
        Some(Value::String(s)) if s == "light" => Appearance::Light,
        Some(Value::String(s)) if s == "dark" => Appearance::Dark,
        Some(v) => {
            errs.push(format!(
                "appearance: must be \"auto\", \"light\" or \"dark\", not {}",
                repr_value(v)
            ));
            Appearance::Auto
        }
    };

    cfg.language = match data.get("language") {
        None => None,
        Some(Value::String(s)) if s == "auto" => None,
        Some(v) => {
            let found = lang::ALL.into_iter().find(|t| v.as_str() == Some(t.code));
            if found.is_none() {
                let codes = lang::ALL.map(|t| t.code).join(", ");
                errs.push(format!(
                    "language: must be \"auto\" or one of {codes}, not {}",
                    repr_value(v)
                ));
            }
            found
        }
    };

    cfg.order = strlist(data.get("order"), "order", errs).unwrap_or_default();
    for t in &cfg.order {
        if !crate::fnmatch::is_glob(t) && !known(t) {
            errs.push(format!("order: unknown target {}", repr(t)));
        }
    }
    cfg.hide = strlist(data.get("hide"), "hide", errs).unwrap_or_default();
    cfg.log = boolean(data.get("log"), "log", errs).unwrap_or(false);

    let style = match data.get("style") {
        None => Table::new(),
        Some(Value::Table(t)) => t.clone(),
        Some(_) => {
            errs.push("style: expected a table".into());
            Table::new()
        }
    };
    for (sid, st) in style {
        let Value::Table(st) = st else {
            errs.push(format!("style.{sid}: expected a table"));
            continue;
        };
        if !BROWSERS.iter().any(|b| b.key == sid) && !known(&sid) {
            errs.push(format!("style: unknown target {}", repr(&sid)));
        }
        let where_ = format!("style.{}", repr(&sid));
        for k in unknown_keys(&st, STYLE_KEYS) {
            errs.push(format!("{where_}: unknown key {}", repr(&k)));
        }
        // Keep only usable values, in file order; report the rest.
        let mut kept = Table::new();
        for (k, v) in st {
            let ok = match (k.as_str(), &v) {
                ("key", Value::String(s)) => {
                    let mut cs = s.chars();
                    matches!((cs.next(), cs.next()), (Some(c), None) if c.is_alphabetic())
                }
                ("key", _) => false,
                ("bg" | "fg", Value::String(s)) => {
                    if colour::parse(s).is_none() {
                        errs.push(format!("{where_}: {k}: unknown colour {}", repr(s)));
                        continue;
                    }
                    true
                }
                ("label" | "icon", Value::String(_)) => true,
                ("browser_icon", Value::Boolean(_)) => true,
                ("bg" | "fg" | "label" | "icon", _) => {
                    errs.push(format!("{where_}: {k} must be a string"));
                    continue;
                }
                ("browser_icon", _) => {
                    errs.push(format!("{where_}: browser_icon must be true or false"));
                    continue;
                }
                _ => true, // unknown key, already reported
            };
            if ok {
                kept.insert(k, v);
            } else {
                errs.push(format!("{where_}: key must be a single letter"));
            }
        }
        cfg.style.push((sid, kept));
    }

    if let Some(v) = data.get("keys") {
        let letters: HashSet<String> = cfg
            .style
            .iter()
            .filter_map(|(_, st)| st.get("key")?.as_str())
            .map(str::to_lowercase)
            .collect();
        cfg.keys = Keys::from_config(v, &letters, errs);
    }

    let rules = match data.get("rules") {
        None => vec![],
        Some(Value::Array(a)) => a.clone(),
        Some(_) => {
            errs.push("rules: expected [[rules]] tables".into());
            vec![]
        }
    };
    for (i, r) in rules.iter().enumerate() {
        let i = i + 1;
        let Value::Table(r) = r else {
            errs.push(format!("rule {i}: expected a table"));
            continue;
        };
        let note = r.get("note").map(str_value).unwrap_or_default();
        let where_ = if note.is_empty() {
            format!("rule {i}")
        } else {
            format!("rule {i} ({note})")
        };
        for k in unknown_keys(r, RULE_KEYS) {
            errs.push(format!("{where_}: unknown key {}", repr(&k)));
        }
        let url = strlist(r.get("url"), &format!("{where_} url"), errs);
        let host = strlist(r.get("host"), &format!("{where_} host"), errs);
        let rx_src = strlist(r.get("regex"), &format!("{where_} regex"), errs);
        let (Some(url), Some(host), Some(rx_src)) = (url, host, rx_src) else {
            continue;
        };
        let url = match url
            .iter()
            .map(|p| UrlPattern::parse(p))
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(url) => url,
            Err(e) => {
                errs.push(format!("{where_}: bad url pattern: {e}"));
                continue;
            }
        };
        let host = match host.iter().map(|p| parse_host(p)).collect::<Result<Vec<_>, _>>() {
            Ok(host) => host,
            Err(e) => {
                errs.push(format!("{where_}: bad host pattern: {e}"));
                continue;
            }
        };
        let Some(cs) = boolean(r.get("case_sensitive"), &format!("{where_} case_sensitive"), errs) else {
            continue;
        };
        let rx: Result<Vec<Regex>, _> = rx_src
            .iter()
            .map(|s| RegexBuilder::new(s).case_insensitive(!cs).build())
            .collect();
        let rx = match rx {
            Ok(rx) => rx,
            Err(e) => {
                errs.push(format!("{where_}: bad regex: {}", bad_regex(&e)));
                continue;
            }
        };
        if url.is_empty() && host.is_empty() && rx.is_empty() {
            errs.push(format!("{where_}: needs at least one of url, host, regex"));
            continue;
        }

        let (target, ask, suggest) = (r.get("target"), r.get("ask"), r.get("suggest"));
        if target.is_none() == ask.is_none() {
            errs.push(format!("{where_}: needs exactly one of target or ask"));
            continue;
        }
        let target = match target {
            None => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => {
                errs.push(format!("{where_}: target must be a string"));
                continue;
            }
        };
        let ask_list = match ask {
            None | Some(Value::Boolean(true)) => None, // offer every target
            Some(Value::Boolean(false)) => {
                errs.push(format!(
                    "{where_}: ask must be true or a non-empty list of targets"
                ));
                continue;
            }
            Some(v) => match strlist(Some(v), &format!("{where_} ask"), errs) {
                None => continue,
                Some(l) if l.is_empty() => {
                    errs.push(format!(
                        "{where_}: ask must be true or a non-empty list of targets"
                    ));
                    continue;
                }
                Some(l) => Some(l),
            },
        };
        let suggest = match suggest {
            None => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => {
                errs.push(format!("{where_}: suggest must be a string"));
                continue;
            }
        };

        let Some(bypass) = strlist(r.get("safety_bypass"), &format!("{where_} safety_bypass"), errs) else {
            continue;
        };
        let safety_bypass: Result<Vec<Check>, &String> =
            bypass.iter().map(|s| Check::parse(s).ok_or(s)).collect();
        let safety_bypass = match safety_bypass {
            Ok(kinds) => kinds,
            Err(s) => {
                let all = CHECKS.map(|(_, n)| n).join(", ");
                errs.push(format!(
                    "{where_}: safety_bypass: must be from {all}, not {}",
                    repr(s)
                ));
                continue;
            }
        };

        // An empty string is an unknown target, not "ask everything".
        let names = target
            .iter()
            .chain(ask_list.iter().flatten())
            .chain(suggest.iter());
        let bad: Vec<String> = names.filter(|n| !known(n)).map(|n| repr(n)).collect();
        if !bad.is_empty() {
            errs.push(format!("{where_}: unknown target(s) {}", bad.join(", ")));
            continue;
        }
        cfg.rules.push(Rule {
            n: i,
            note,
            url,
            host,
            regex: rx,
            case_sensitive: cs,
            target,
            ask: ask_list,
            suggest,
            safety_bypass,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names under `properties` in the part of the schema at `at`, sorted
    /// (as `serde_json` keeps them).
    fn properties(at: &str) -> Vec<String> {
        let schema: serde_json::Value = serde_json::from_str(SCHEMA_JSON).unwrap();
        let part = schema
            .pointer(at)
            .unwrap_or_else(|| panic!("no {at} in the schema"));
        assert_eq!(part["additionalProperties"], false, "{at} allows unknown keys");
        part["properties"].as_object().unwrap().keys().cloned().collect()
    }

    fn sorted(keys: impl IntoIterator<Item = &'static str>) -> Vec<String> {
        let mut keys: Vec<String> = keys.into_iter().map(String::from).collect();
        keys.sort();
        keys
    }

    #[test]
    fn schema_has_every_key() {
        for (at, keys) in [
            ("", TOP_KEYS),
            ("/definitions/rule", RULE_KEYS),
            ("/definitions/style", STYLE_KEYS),
        ] {
            assert_eq!(
                properties(at),
                sorted(keys.iter().copied()),
                "src/rules.schema.json, at '{at}', and the keys in src/config.rs differ"
            );
        }
    }

    #[test]
    fn schema_has_every_browser() {
        assert_eq!(
            properties("/properties/style"),
            sorted(BROWSERS.iter().map(|b| b.key)),
            "the styles in src/rules.schema.json and src/browsers.rs differ"
        );
        // The patterns for target ids name them all again. (The other pattern
        // that starts with a group is for `keys`.)
        let names: Vec<&str> = BROWSERS.iter().map(|b| b.key).collect();
        let group = format!("^({})/", names.join("|"));
        assert_eq!(
            SCHEMA_JSON.matches(&group).count(),
            SCHEMA_JSON.matches("^(").count() - 1,
            "every list of browsers in src/rules.schema.json should be {group}, as in src/browsers.rs"
        );
        assert_eq!(SCHEMA_JSON.matches(&group).count(), 3);
    }
}
