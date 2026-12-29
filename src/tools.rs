//! Tools: programs other than browsers, defined in rules.toml, that can be
//! given a link too. A download manager, say.

use std::path::Path;

use toml::{Table, Value};

use crate::browsers::BROWSERS;
use crate::config::{boolean, looks, string, unknown_keys};
use crate::discover::{Takes, Target, Targets, would_loop};
use crate::groups::{Group, fits_as_name};
use crate::paths::{expand_user, which};
use crate::quote::repr;

/// In a tool's `cmdline`, where its one link goes. It may be part of an
/// argument.
pub const URL: &str = "{url}";
/// Where any number of links go, each as an argument.
pub const URLS: &str = "{urls}";

/// The settings that are the same as a style's. `label` and `icon` aren't here:
/// they're what a browser's own would be, and a style can add to them.
const LOOK_KEYS: &[&str] = &["bg", "fg", "key"];
pub const TOOL_KEYS: &[&str] = &["cmdline", "urls_on_stdin", "label", "icon", "bg", "fg", "key"];

/// Adds the tools in the `[tools]` section to `targets`, and their colours and
/// letters to `styles`, whether or not they're installed. Those that aren't
/// installed go in `skipped`, with the reason.
///
/// Returns a group for each that couldn't be added, with the tool's name and
/// nothing in it. So a config that several machines share can name a tool that
/// only some of them have, and a mistake in a tool is reported once, not again
/// for each use of its name.
pub fn parse(
    v: Option<&Value>,
    targets: &mut Targets,
    styles: &mut Vec<(String, Table)>,
    skipped: &mut Vec<String>,
    errs: &mut Vec<String>,
) -> Vec<Group> {
    let table = match v {
        None => return vec![],
        Some(Value::Table(t)) => t,
        Some(_) => {
            errs.push("tools: must be in sections, each headed as in [tools.name]".into());
            return vec![];
        }
    };
    let mut absent = Vec::new();
    for (name, v) in table {
        match parse_tool(name, v, styles, skipped, errs) {
            Some(t) => targets.0.push(t),
            None => absent.push(Group::absent_tool(name)),
        }
    }
    absent
}

/// `None` if there's a mistake in it (with an error) or it isn't installed.
fn parse_tool(
    name: &str,
    v: &Value,
    styles: &mut Vec<(String, Table)>,
    skipped: &mut Vec<String>,
    errs: &mut Vec<String>,
) -> Option<Target> {
    if !fits_as_name(name) {
        errs.push(format!(
            "tools: the name {} may only have the letters a to z, digits, - and _",
            repr(name)
        ));
        return None;
    }
    let what = format!("tools.{name}");
    if BROWSERS.iter().any(|b| b.key == name) {
        errs.push(format!("{what}: that's a browser's own name"));
        return None;
    }
    let Value::Table(t) = v else {
        errs.push(format!("{what}: must be a section, headed [{what}]"));
        return None;
    };
    for k in unknown_keys(t, TOOL_KEYS) {
        errs.push(format!("{what}: unknown setting {}", repr(&k)));
    }
    let mut look = t.clone();
    look.retain(|k, _| LOOK_KEYS.contains(&k));
    if !look.is_empty() {
        styles.push((name.to_string(), looks(&look, &what, errs)));
    }
    let label = string(t.get("label"), &format!("{what}: label"), errs)?;
    let icon = string(t.get("icon"), &format!("{what}: icon"), errs)?;
    let (argv, takes) = parse_cmdline(t, &what, errs)?;

    let Some(exe) = which(&expand_user(&argv[0]).to_string_lossy()) else {
        let place = if argv[0].contains('/') {
            "is not a program here"
        } else {
            "not on $PATH"
        };
        skipped.push(format!("{name}: {} {place}", argv[0]));
        return None;
    };
    if would_loop(Path::new(&argv[0]), &exe) {
        skipped.push(format!("{name}: {} would loop back to browser-picker", argv[0]));
        return None;
    }
    Some(Target {
        id: name.to_string(),
        browser: name.to_string(),
        label: label
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| name.to_string()),
        argv,
        exe,
        takes,
        icon: icon.unwrap_or_default(),
        new_tab_url: None,
    })
}

/// The tool's command, and how it gets its links. `None` (with an error) if
/// there's a mistake in either.
fn parse_cmdline(t: &Table, what: &str, errs: &mut Vec<String>) -> Option<(Vec<String>, Takes)> {
    let on_stdin = boolean(t.get("urls_on_stdin"), &format!("{what} urls_on_stdin"), errs)?;
    let mut wrong = |e: String| {
        errs.push(format!("{what}: {e}"));
        None
    };
    let argv: Vec<String> = match t.get("cmdline") {
        Some(Value::Array(a)) if !a.is_empty() && a.iter().all(Value::is_str) => {
            a.iter().filter_map(Value::as_str).map(String::from).collect()
        }
        _ => {
            return wrong(format!(
                "needs a cmdline: a list of the program and its arguments, such as [\"uget-gtk\", \"--\", \"{URLS}\"]"
            ));
        }
    };
    if argv[0].is_empty() || argv[0].contains(URL) || argv[0].contains(URLS) {
        return wrong("cmdline must start with the name of a program".into());
    }
    let one = argv.iter().any(|a| a.contains(URL));
    let many = argv.iter().any(|a| a == URLS);
    if argv.iter().any(|a| a.contains(URLS) && a != URLS) {
        return wrong(format!("cmdline: {URLS} must be an argument by itself"));
    }
    let takes = match (on_stdin, one, many) {
        (true, false, false) => Takes::Stdin,
        (false, true, false) => Takes::One,
        (false, false, true) => Takes::Several,
        (true, ..) => {
            return wrong(format!(
                "urls_on_stdin sends the links another way, so {URL} and {URLS} can't be in cmdline"
            ));
        }
        (false, false, false) => {
            return wrong(format!(
                "cmdline must say where the links go: {URLS}, or {URL} if it takes only one at a time"
            ));
        }
        (false, true, true) => return wrong(format!("cmdline can't have both {URL} and {URLS}")),
    };
    Some((argv, takes))
}
