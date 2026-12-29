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
use crate::fnmatch::is_glob;
use crate::groups::{self, Group, add_new, matching, members};
use crate::keys::Keys;
use crate::lang::{self, Text};
use crate::order::{letter_clashes, resolve_hidden};
use crate::paths::config_path;
use crate::quote::{repr, repr_value, str_value};
use crate::tools;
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
    /// Shown in the picker as well, even if hidden. `None` if the rule has a
    /// `target` or `ask` instead.
    pub unhide: Option<Vec<String>>,
    /// Whether to go on to the rules after this one when it matches.
    pub go_on: bool,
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
    /// With one for each tool that it defines but that isn't here.
    pub groups: Vec<Group>,
    pub order: Vec<String>,
    /// Style tables by target id or browser key. A tool's includes the colours
    /// and letter from its own section.
    pub style: Vec<(String, Table)>,
    /// The tools whose letter is from their own section, not a style. Messages
    /// name the place.
    pub tool_letters: Vec<String>,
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
            groups: vec![],
            order: vec![],
            style: vec![],
            tool_letters: vec![],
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
    "tools",
    "groups",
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
    "unhide",
    "continue",
    "suggest",
    "safety_bypass",
];
const STYLE_KEYS: &[&str] = &["bg", "fg", "label", "icon", "key", "browser_icon"];

/// Goes after the name of a target that isn't known.
pub const SEE_LIST: &str = " (see browser-picker --list)";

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
            errs.push(format!(
                "{what}: must be \"text\", or a list such as [\"one\", \"two\"]"
            ));
            None
        }
    }
}

/// `true` or `false`; missing is `false`. `None` (with an error) for anything
/// else: `log = "false"` is a mistake, not a way to turn logging on.
pub fn boolean(v: Option<&Value>, what: &str, errs: &mut Vec<String>) -> Option<bool> {
    match v {
        None => Some(false),
        Some(Value::Boolean(b)) => Some(*b),
        Some(v) => {
            errs.push(format!("{what}: must be true or false, not {}", repr_value(v)));
            None
        }
    }
}

pub fn unknown_keys(t: &Table, allowed: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = t
        .keys()
        .filter(|k| !allowed.contains(&k.as_str()))
        .cloned()
        .collect();
    v.sort();
    v
}

/// The config at `path`. The tools it defines are added to `targets`, or to
/// `skipped` with the reason.
pub fn load_config(path: &Path, targets: &mut Targets, skipped: &mut Vec<String>) -> Config {
    let mut cfg = Config::empty(path);
    parse_config(&mut cfg, targets, skipped);
    let targets = &*targets;
    let mut patterns: Vec<String> = HIDE.iter().map(|s| s.to_string()).collect();
    patterns.sort();
    patterns.extend(cfg.hide.iter().cloned());
    cfg.hidden = resolve_hidden(&patterns, targets, &mut cfg);
    let clashes = letter_clashes(&cfg, targets);
    cfg.errors.extend(clashes);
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

/// The setting `key`, which has to be one of `choices`. `default` if it's
/// missing, or (with an error) if it's anything else.
fn choice<T: Copy>(
    data: &Table,
    key: &str,
    choices: [(&str, T); 3],
    default: T,
    errs: &mut Vec<String>,
) -> T {
    let Some(v) = data.get(key) else {
        return default;
    };
    if let Some((_, found)) = choices.iter().find(|(name, _)| v.as_str() == Some(name)) {
        return *found;
    }
    let [a, b, c] = choices.map(|(name, _)| name);
    errs.push(format!(
        "{key}: must be \"{a}\", \"{b}\" or \"{c}\", not {}",
        repr_value(v)
    ));
    default
}

/// A string, or `Some(None)` if it's missing. `None` (with an error) for
/// anything else.
pub fn string(v: Option<&Value>, what: &str, errs: &mut Vec<String>) -> Option<Option<String>> {
    match v {
        None => Some(None),
        Some(Value::String(s)) => Some(Some(s.clone())),
        Some(_) => {
            errs.push(format!("{what} must be text in quotes"));
            None
        }
    }
}

/// What `parse` makes of each of `items`. `None` (with an error) if there's
/// one that it can't take.
fn parse_all<T>(
    items: &[String],
    parse: impl Fn(&str) -> Result<T, String>,
    what: &str,
    errs: &mut Vec<String>,
) -> Option<Vec<T>> {
    let all: Result<Vec<T>, String> = items.iter().map(|s| parse(s)).collect();
    all.map_err(|e| errs.push(format!("{what}: {e}"))).ok()
}

/// The file's contents, empty if there's no file, or what's wrong with it.
fn read_table(path: &Path) -> Result<Table, String> {
    // `--config` can name a pipe on purpose: `--config <(...)`.
    let read = if path == config_path() {
        read_regular
    } else {
        read_any
    };
    let text = match read(path, RULES_MAX).and_then(text) {
        Ok(t) => t,
        // No config yet: every link goes to the picker.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Table::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    text.parse().map_err(|e: toml::de::Error| {
        let at = e
            .span()
            .map(|s| {
                let (l, c) = line_col(&text, s.start);
                format!(" (at line {l}, column {c})")
            })
            .unwrap_or_default();
        let msg = e.message().trim().replace('\n', " ");
        format!("{}: {msg}{at}", path.display())
    })
}

fn parse_config(cfg: &mut Config, targets: &mut Targets, skipped: &mut Vec<String>) {
    let data = match read_table(&cfg.path) {
        Ok(d) => d,
        Err(e) => {
            cfg.errors.push(e);
            return;
        }
    };
    let errs = &mut cfg.errors;

    for k in unknown_keys(&data, TOP_KEYS) {
        errs.push(format!("unknown setting or section {}", repr(&k)));
    }

    // First, as the rest may name them.
    let absent = tools::parse(data.get("tools"), targets, &mut cfg.style, skipped, errs);
    let with_letter = cfg.style.iter().filter(|(_, st)| st.contains_key("key"));
    cfg.tool_letters = with_letter.map(|(id, _)| id.clone()).collect();
    let targets = &*targets;
    cfg.groups = groups::parse(data.get("groups"), absent, targets, errs);

    cfg.fallback = match data.get("fallback") {
        None => None,
        Some(Value::String(s)) if s == "ask" => None,
        Some(Value::String(s)) if targets.contains(s) => Some(s.clone()),
        Some(v) => {
            errs.push(format!("fallback: unknown target {}{SEE_LIST}", repr_value(v)));
            None
        }
    };

    let choices = [
        ("off", Unwrap::Off),
        ("match", Unwrap::Match),
        ("open", Unwrap::Open),
    ];
    cfg.unwrap = choice(&data, "unwrap", choices, Unwrap::Match, errs);

    let choices = [
        ("auto", Appearance::Auto),
        ("light", Appearance::Light),
        ("dark", Appearance::Dark),
    ];
    cfg.appearance = choice(&data, "appearance", choices, Appearance::Auto, errs);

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
        if !is_glob(t) && !targets.contains(t) && members(&cfg.groups, t).is_none() {
            errs.push(format!("order: unknown target {}{SEE_LIST}", repr(t)));
        }
    }
    cfg.hide = strlist(data.get("hide"), "hide", errs).unwrap_or_default();
    cfg.log = boolean(data.get("log"), "log", errs).unwrap_or(false);

    match data.get("style") {
        None => {}
        Some(Value::Table(styles)) => {
            for (id, st) in styles {
                let Some(st) = parse_style(id, st, targets, &cfg.groups, errs) else {
                    continue;
                };
                if st.contains_key("key") {
                    cfg.tool_letters.retain(|tool| tool != id);
                }
                // It wins over what the tool's own section says.
                match cfg.style.iter_mut().find(|(tool, _)| tool == id) {
                    Some((_, own)) => own.extend(st),
                    None => cfg.style.push((id.clone(), st)),
                }
            }
        }
        Some(_) => {
            errs.push("style: must be in sections, each headed as in [style.\"browser/Profile\"]".into())
        }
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

    match data.get("rules") {
        None => {}
        Some(Value::Array(rules)) => {
            for (i, r) in rules.iter().enumerate() {
                cfg.rules.extend(parse_rule(i + 1, r, targets, &cfg.groups, errs));
            }
        }
        Some(_) => errs.push("rules: each must be a section, headed [[rules]]".into()),
    }
}

/// The usable values of the style for `id`, in file order. The rest are
/// reported.
fn parse_style(
    id: &str,
    v: &Value,
    targets: &Targets,
    groups: &[Group],
    errs: &mut Vec<String>,
) -> Option<Table> {
    let Value::Table(st) = v else {
        errs.push(format!("style.{id}: must be a section, headed [style.\"{id}\"]"));
        return None;
    };
    let absent = groups.iter().any(|g| g.is_absent_tool() && g.name == id);
    if !BROWSERS.iter().any(|b| b.key == id) && !targets.contains(id) && !absent {
        errs.push(format!("style: unknown target {}{SEE_LIST}", repr(id)));
    }
    let where_ = format!("style.{}", repr(id));
    for k in unknown_keys(st, STYLE_KEYS) {
        errs.push(format!("{where_}: unknown setting {}", repr(&k)));
    }
    Some(looks(st, &where_, errs))
}

/// The values in `st` that a style can have, in file order. Those that won't do
/// are reported.
pub fn looks(st: &Table, where_: &str, errs: &mut Vec<String>) -> Table {
    let mut kept = Table::new();
    for (k, v) in st {
        let wrong = match (k.as_str(), v) {
            ("bg" | "fg", Value::String(s)) => colour::parse(s)
                .is_none()
                .then(|| format!("{k}: unknown colour {}", repr(s))),
            ("bg" | "fg" | "label" | "icon", v) => {
                (!v.is_str()).then(|| format!("{k} must be text in quotes"))
            }
            ("browser_icon", v) => (!v.is_bool()).then(|| format!("{k} must be true or false")),
            ("key", v) => {
                let mut cs = v.as_str().unwrap_or_default().chars();
                let letter = matches!((cs.next(), cs.next()), (Some(c), None) if c.is_alphabetic());
                (!letter).then(|| format!("{k} must be a single letter"))
            }
            _ => None, // unknown key, already reported
        };
        match wrong {
            Some(e) => errs.push(format!("{where_}: {e}")),
            None => {
                kept.insert(k.clone(), v.clone());
            }
        }
    }
    kept
}

/// Rule number `n`. `None` (with an error) if there's a mistake in it.
fn parse_rule(
    n: usize,
    v: &Value,
    targets: &Targets,
    groups: &[Group],
    errs: &mut Vec<String>,
) -> Option<Rule> {
    let Value::Table(r) = v else {
        errs.push(format!("rule {n}: must be a section, headed [[rules]]"));
        return None;
    };
    let note = r.get("note").map(str_value).unwrap_or_default();
    let where_ = if note.is_empty() {
        format!("rule {n}")
    } else {
        format!("rule {n} ({note})")
    };
    for k in unknown_keys(r, RULE_KEYS) {
        errs.push(format!("{where_}: unknown setting {}", repr(&k)));
    }

    // All three first, to report every one that isn't a list.
    let [url, host, regex] =
        ["url", "host", "regex"].map(|k| strlist(r.get(k), &format!("{where_} {k}"), errs));
    let (url, host, regex) = (url?, host?, regex?);
    let what = format!("{where_}: bad url pattern");
    let url = parse_all(&url, UrlPattern::parse, &what, errs)?;
    let what = format!("{where_}: bad host pattern");
    let host = parse_all(&host, parse_host, &what, errs)?;
    let case_sensitive = boolean(r.get("case_sensitive"), &format!("{where_} case_sensitive"), errs)?;
    let build = |s: &str| {
        let rx = RegexBuilder::new(s).case_insensitive(!case_sensitive).build();
        rx.map_err(|e| bad_regex(&e))
    };
    let regex = parse_all(&regex, build, &format!("{where_}: bad regex"), errs)?;
    if url.is_empty() && host.is_empty() && regex.is_empty() {
        errs.push(format!("{where_}: needs at least one of url, host, regex"));
        return None;
    }

    if ["target", "ask", "unhide"]
        .iter()
        .filter(|k| r.contains_key(**k))
        .count()
        != 1
    {
        errs.push(format!(
            "{where_}: needs one of target, ask and unhide, and only one"
        ));
        return None;
    }
    if r.contains_key("continue") && !r.contains_key("unhide") {
        errs.push(format!(
            "{where_}: continue only goes with unhide: target and ask already say what to do"
        ));
        return None;
    }
    let go_on = boolean(r.get("continue"), &format!("{where_} continue"), errs)?;
    let target = string(r.get("target"), &format!("{where_}: target"), errs)?;
    let ask = match r.get("ask") {
        None | Some(Value::Boolean(true)) => None, // offer every target
        v => {
            let list = match v {
                Some(Value::Boolean(_)) => vec![],
                v => strlist(v, &format!("{where_} ask"), errs)?,
            };
            if list.is_empty() {
                errs.push(format!(
                    "{where_}: ask must be true or a non-empty list of targets"
                ));
                return None;
            }
            Some(list)
        }
    };
    let unhide = match r.get("unhide") {
        None => None,
        v => {
            let list = strlist(v, &format!("{where_} unhide"), errs)?;
            if list.is_empty() {
                errs.push(format!("{where_}: unhide must name at least one target or group"));
                return None;
            }
            Some(list)
        }
    };
    let suggest = string(r.get("suggest"), &format!("{where_}: suggest"), errs)?;

    let bypass = strlist(r.get("safety_bypass"), &format!("{where_} safety_bypass"), errs)?;
    let check = |s: &str| {
        Check::parse(s).ok_or_else(|| {
            let all = CHECKS.map(|(_, name)| name).join(", ");
            format!("must be one or more of {all}, not {}", repr(s))
        })
    };
    let safety_bypass = parse_all(&bypass, check, &format!("{where_}: safety_bypass"), errs)?;

    // An empty string is an unknown target, not "ask everything".
    let mut bad: Vec<String> = Vec::new();
    let mut known = |t: &str| {
        let known = targets.contains(t);
        if !known {
            bad.push(repr(t));
        }
        known
    };
    // The ids that a list of targets and groups stands for.
    let mut ids = |list: Vec<String>, patterns: bool| {
        let mut ids = Vec::new();
        for t in &list {
            if let Some(group) = members(groups, t) {
                add_new(&mut ids, group.iter().map(String::as_str));
            } else if patterns && is_glob(t) {
                add_new(&mut ids, matching(targets, t));
            } else if known(t) {
                add_new(&mut ids, [&t[..]]);
            }
        }
        ids
    };
    // With nothing in its groups installed, `ask` offers everything: an empty
    // picker would lose the link.
    let ask = ask.map(|list| ids(list, false)).filter(|ids| !ids.is_empty());
    let unhide = unhide.map(|list| ids(list, true));
    for (key, id) in [("target", &target), ("suggest", &suggest)] {
        let Some(id) = id else { continue };
        if groups.iter().any(|g| g.name == *id && !g.is_absent_tool()) {
            errs.push(format!(
                "{where_}: {key} must be one target, and {} is a group",
                repr(id)
            ));
            return None;
        }
        known(id);
    }
    if !bad.is_empty() {
        errs.push(format!(
            "{where_}: unknown target(s) {}{SEE_LIST}",
            bad.join(", ")
        ));
        return None;
    }
    Some(Rule {
        n,
        note,
        url,
        host,
        regex,
        case_sensitive,
        target,
        ask,
        unhide,
        go_on,
        suggest,
        safety_bypass,
    })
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
            ("/definitions/tool", tools::TOOL_KEYS),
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
