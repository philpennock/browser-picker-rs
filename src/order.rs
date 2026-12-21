//! Picker order, hiding, and per-target styles.

use std::collections::HashSet;

use toml::Table;

use crate::config::Config;
use crate::discover::{Target, Targets};
use crate::fnmatch::{fnmatchcase, is_glob};

/// Exact ids always hide; glob patterns skip anything the config mentions.
pub fn resolve_hidden(patterns: &[String], targets: &Targets, cfg: &mut Config) -> Vec<String> {
    // Patterns in `order` don't count as mentions, or "vivaldi/*" there would
    // cancel "vivaldi/*" here. Browser-wide styles don't count either.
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
            for t in targets.ids() {
                if fnmatchcase(t, p) && !mentioned.contains(t) && !hidden.iter().any(|h| h == t) {
                    hidden.push(t.to_string());
                }
            }
        } else if targets.contains(p) {
            if !hidden.contains(p) {
                hidden.push(p.clone());
            }
        } else {
            errors.push(format!("hide: unknown target {}", crate::quote::repr(p)));
        }
    }
    cfg.errors.extend(errors);
    hidden
}

/// Exact ids go where they're listed. A pattern places each match that isn't
/// listed exactly anywhere in `order` (earlier patterns win). Anything left
/// over follows, in discovery order.
pub fn picker_order(cfg: &Config, targets: &Targets, restrict: Option<&[String]>) -> Vec<String> {
    let pool: Vec<String> = match restrict {
        None => targets
            .ids()
            .filter(|t| !cfg.hidden.iter().any(|h| h == t))
            .map(String::from)
            .collect(),
        Some(r) => r.to_vec(),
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
        } else if pool.contains(o) && !out.contains(o) {
            out.push(o.clone());
        }
    }
    let rest: Vec<String> = pool.iter().filter(|t| !out.contains(t)).cloned().collect();
    out.extend(rest);
    out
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
