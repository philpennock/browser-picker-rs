//! Picker order, hiding, and per-target styles.

use std::collections::HashSet;

use toml::Table;

use crate::config::{Config, SEE_LIST};
use crate::discover::{Target, Targets};
use crate::fnmatch::{fnmatchcase, is_glob};
use crate::groups::{add_new, matching, members};
use crate::quote::repr;

/// Exact ids and groups always hide; glob patterns skip anything the config
/// mentions. Tools are hidden unless `order` names them.
pub fn resolve_hidden(patterns: &[String], targets: &Targets, cfg: &mut Config) -> Vec<String> {
    // Patterns in `order` don't count as mentions, or "vivaldi/*" there would
    // cancel "vivaldi/*" here. Nor do groups, browser-wide styles, or what a
    // rule unhides, which should be hidden the rest of the time.
    let mut mentioned: HashSet<&str> = cfg
        .order
        .iter()
        .filter(|o| !is_glob(o))
        .map(String::as_str)
        .collect();
    mentioned.extend(
        cfg.style
            .iter()
            .map(|(k, _)| k.as_str())
            .filter(|k| targets.contains(k)),
    );
    if let Some(fb) = &cfg.fallback {
        mentioned.insert(fb);
    }
    for r in &cfg.rules {
        mentioned.extend(
            r.target
                .iter()
                .chain(r.suggest.iter())
                .chain(r.ask.iter().flatten())
                .map(String::as_str),
        );
    }
    let mut hidden: Vec<String> = Vec::new();
    let mut errors = Vec::new();
    for p in patterns {
        if is_glob(p) {
            add_new(
                &mut hidden,
                matching(targets, p).filter(|t| !mentioned.contains(t)),
            );
        } else if let Some(group) = members(&cfg.groups, p) {
            add_new(&mut hidden, group.iter().map(String::as_str));
        } else if targets.contains(p) {
            add_new(&mut hidden, [&p[..]]);
        } else {
            errors.push(format!("hide: unknown target {}{SEE_LIST}", repr(p)));
        }
    }
    let in_order = |id: &str| {
        cfg.order
            .iter()
            .any(|o| o == id || members(&cfg.groups, o).is_some_and(|g| g.iter().any(|m| m == id)))
    };
    let tools = targets.0.iter().filter(|t| t.is_tool()).map(|t| &t.id[..]);
    add_new(&mut hidden, tools.filter(|id| !in_order(id)));
    cfg.errors.extend(errors);
    hidden
}

/// The targets in `restrict`, or all but the hidden ones, and those in
/// `unhidden` as well.
///
/// Exact ids go where they're listed. A pattern or a group places each match
/// that isn't listed exactly anywhere in `order` (the earlier wins). Anything
/// left over follows, in discovery order.
pub fn picker_order(
    cfg: &Config,
    targets: &Targets,
    restrict: Option<&[String]>,
    unhidden: &[String],
) -> Vec<String> {
    let pool: Vec<String> = match restrict {
        None => targets
            .ids()
            .filter(|t| !cfg.hidden.iter().any(|h| h == t) || unhidden.iter().any(|u| u == t))
            .map(String::from)
            .collect(),
        Some(r) => {
            let mut pool = r.to_vec();
            add_new(&mut pool, unhidden.iter().map(String::as_str));
            pool
        }
    };
    let exact: HashSet<&str> = cfg
        .order
        .iter()
        .filter(|o| !is_glob(o))
        .map(String::as_str)
        .collect();
    let mut out: Vec<String> = Vec::new();
    for o in &cfg.order {
        if is_glob(o) {
            let add: Vec<String> = pool
                .iter()
                .filter(|t| fnmatchcase(t, o) && !exact.contains(t.as_str()) && !out.contains(t))
                .cloned()
                .collect();
            out.extend(add);
        } else if let Some(group) = members(&cfg.groups, o) {
            let here = |t: &&str| !exact.contains(t) && pool.iter().any(|p| p == t);
            add_new(&mut out, group.iter().map(String::as_str).filter(here));
        } else if pool.contains(o) && !out.contains(o) {
            out.push(o.clone());
        }
    }
    let rest: Vec<String> = pool.iter().filter(|t| !out.contains(t)).cloned().collect();
    out.extend(rest);
    out
}

/// A target's letter in the picker.
pub struct Letter<'a> {
    pub target: &'a Target,
    pub letter: String,
    /// The style it's from: the target's own, or its browser's.
    style: &'a str,
}

impl<'a> Letter<'a> {
    fn new(cfg: &'a Config, target: &'a Target) -> Option<Self> {
        [&target.id, &target.browser].into_iter().find_map(|style| {
            let letter = cfg.style(style)?.get("key")?.as_str()?.to_lowercase();
            Some(Letter {
                target,
                letter,
                style,
            })
        })
    }

    fn is_own(&self) -> bool {
        self.style == self.target.id
    }
}

/// The letters for a picker that shows `order`, and the pairs of styles that
/// clash, first the one that loses. Each letter goes to one target: one with
/// that letter in its own style before one that has it from its browser's,
/// and otherwise the higher in the picker.
///
/// A browser's profiles share its style, so they don't clash over the letter
/// in it. If they did, adding a profile to the browser would be a mistake in
/// the config, and stop every rule.
pub fn letters<'a>(
    cfg: &'a Config,
    targets: &'a Targets,
    order: &[String],
) -> (Vec<Letter<'a>>, Vec<(Letter<'a>, &'a str)>) {
    let mut all: Vec<Letter> = order
        .iter()
        .filter_map(|id| Letter::new(cfg, targets.get(id)?))
        .collect();
    all.sort_by_key(|l| !l.is_own());
    let mut given: Vec<Letter> = Vec::new();
    let mut clashes = Vec::new();
    for l in all {
        match given.iter().find(|g| g.letter == l.letter) {
            None => given.push(l),
            Some(g) if !l.is_own() && g.target.browser == l.target.browser => {}
            Some(g) if g.style == l.style => {} // a rule lists it twice
            Some(g) => clashes.push((l, g.style)),
        }
    }
    (given, clashes)
}

/// A mistake for every two styles with the same letter, if some picker shows
/// both: the usual one, or one that a rule limits to a few targets, each with
/// whatever rules unhide. (Two rules may never match the same link, so this
/// can find a clash that no link would meet. That's simpler to put right than
/// to explain.)
///
/// A hidden target that shows only for its own rule's links doesn't count:
/// that would make hiding it a mistake, and stop every rule.
pub fn letter_clashes(cfg: &Config, targets: &Targets) -> Vec<String> {
    let limited = cfg.rules.iter().filter_map(|r| r.ask.as_deref());
    let mut unhidden = Vec::new();
    for r in &cfg.rules {
        add_new(&mut unhidden, r.unhide.iter().flatten().map(String::as_str));
    }
    let mut seen: Vec<[&str; 2]> = Vec::new();
    let mut errors = Vec::new();
    for choices in std::iter::once(None).chain(limited.map(Some)) {
        let order = picker_order(cfg, targets, choices, &unhidden);
        for (lost, winner) in letters(cfg, targets, &order).1 {
            // Another picker may show the two the other way round.
            if seen.contains(&[lost.style, winner]) || seen.contains(&[winner, lost.style]) {
                continue;
            }
            seen.push([lost.style, winner]);
            let place = if cfg.tool_letters.iter().any(|t| t == lost.style) {
                format!("tools.{}", lost.style)
            } else {
                format!("style.{}", repr(lost.style))
            };
            errors.push(format!(
                "{place}: key: {} has the letter {} too",
                repr(winner),
                repr(&lost.letter)
            ));
        }
    }
    errors
}

/// The browser's style, overridden key by key by the target's own.
pub fn style_for(cfg: &Config, t: &Target) -> Table {
    let mut st = Table::new();
    for k in [&t.browser, &t.id] {
        if let Some(s) = cfg.style(k) {
            for (k, v) in s {
                st.insert(k.clone(), v.clone());
            }
        }
    }
    st
}
