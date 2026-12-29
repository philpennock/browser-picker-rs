//! Groups: names in rules.toml, each for several targets at once.

use toml::Value;

use crate::browsers::BROWSERS;
use crate::config::{SEE_LIST, strlist};
use crate::discover::Targets;
use crate::fnmatch::{fnmatchcase, is_glob};
use crate::quote::repr;

#[derive(Debug)]
pub struct Group {
    pub name: String,
    /// Target ids, as listed. A pattern's matches are in discovery order.
    pub members: Vec<String>,
    /// Members left out because their program isn't installed.
    pub missing: Vec<String>,
}

impl Group {
    /// Stands for a tool that the config defines but that isn't here.
    pub fn absent_tool(name: &str) -> Group {
        Group {
            name: name.to_string(),
            members: vec![],
            missing: vec![name.to_string()],
        }
    }

    /// Whether it's one of those, not in the config's `[groups]`.
    pub fn is_absent_tool(&self) -> bool {
        self.missing.contains(&self.name)
    }
}

/// Whether `name` will do for a group or a tool: no `/`, as in a profile's id,
/// and nothing that makes it a pattern.
pub fn fits_as_name(name: &str) -> bool {
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    !name.is_empty() && name.chars().all(fits)
}

/// The targets in the group `name`. `None` if there's no such group.
pub fn members<'a>(groups: &'a [Group], name: &str) -> Option<&'a [String]> {
    groups.iter().find(|g| g.name == name).map(|g| &g.members[..])
}

/// Adds the ids in `more` that aren't in `ids` yet.
pub fn add_new<'a>(ids: &mut Vec<String>, more: impl IntoIterator<Item = &'a str>) {
    for id in more {
        if !ids.iter().any(|have| have == id) {
            ids.push(id.to_string());
        }
    }
}

/// The ids that `pattern` matches, in discovery order.
pub fn matching<'a>(targets: &'a Targets, pattern: &str) -> impl Iterator<Item = &'a str> {
    targets.ids().filter(move |id| fnmatchcase(id, pattern))
}

/// The `[groups]` section, added to `absent`: the tools that aren't here. A
/// group with mistakes in it is kept, with the
/// members that are right, so that its uses aren't reported as well.
pub fn parse(v: Option<&Value>, absent: Vec<Group>, targets: &Targets, errs: &mut Vec<String>) -> Vec<Group> {
    let mut groups = absent;
    let table = match v {
        None => return groups,
        Some(Value::Table(t)) => t,
        Some(_) => {
            errs.push("groups: must be a section, headed [groups]".into());
            return groups;
        }
    };
    let absent = groups.len();
    for (name, listed) in table {
        let group = parse_group(name, listed, &groups[..absent], targets, errs);
        groups.push(group);
    }
    groups
}

fn parse_group(
    name: &str,
    listed: &Value,
    absent: &[Group],
    targets: &Targets,
    errs: &mut Vec<String>,
) -> Group {
    let what = format!("groups.{name}");
    if !fits_as_name(name) {
        errs.push(format!(
            "groups: the name {} may only have the letters a to z, digits, - and _",
            repr(name)
        ));
    } else if BROWSERS.iter().any(|b| b.key == name)
        || targets.contains(name)
        || members(absent, name).is_some()
    {
        errs.push(format!("{what}: that's a browser's or tool's own name"));
    }
    let mut group = Group {
        name: name.to_string(),
        members: vec![],
        missing: vec![],
    };
    for m in strlist(Some(listed), &what, errs).unwrap_or_default() {
        if is_glob(&m) {
            add_new(&mut group.members, matching(targets, &m));
        } else if targets.contains(&m) {
            add_new(&mut group.members, [&m[..]]);
        } else if members(absent, &m).is_some() || not_installed(&m, targets) {
            group.missing.push(m);
        } else {
            errs.push(format!("{what}: unknown target {}{SEE_LIST}", repr(&m)));
        }
    }
    group
}

/// True if `id` could be a profile of a browser that we know, but that isn't
/// installed here.
fn not_installed(id: &str, targets: &Targets) -> bool {
    id.split_once('/').is_some_and(|(key, _)| {
        BROWSERS.iter().any(|b| b.key == key) && !targets.0.iter().any(|t| t.browser == key)
    })
}
