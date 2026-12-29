//! `--list` and `--explain`: what there is, and what would happen to a link.

use std::ffi::{OsStr, OsString};

use crate::asked::{self, Asked, open_url};
use crate::clipboard::{Held, Selection};
use crate::config::Config;
use crate::deception::{Check, Trick, decoded_host};
use crate::discover::{Takes, Targets};
use crate::lang::{EN, Text};
use crate::matching::{Decision, Reason, Received, decide, normalise};
use crate::order::{picker_order, style_for};
use crate::quote::{lossy, printable, repr, repr_list, shell_join, str_value};
use crate::{cleanup, launch, picker};

pub fn cmd_list(targets: &Targets, skipped: &[String], cfg: &Config) -> i32 {
    let found = if cfg.path.exists() { "" } else { " (not found)" };
    println!("config: {}{found}", cfg.path.display());
    for e in &cfg.errors {
        println!("  config error: {e}");
    }
    println!("targets:");
    let mut hidden = cfg.hidden.clone();
    hidden.sort();
    for tid in picker_order(cfg, targets, None, &[]).iter().chain(hidden.iter()) {
        let Some(t) = targets.get(tid) else { continue };
        let st = style_for(cfg, t);
        let extra: Vec<String> = st.iter().map(|(k, v)| format!("{k}={}", str_value(v))).collect();
        let mark = if cfg.hidden.contains(tid) {
            "  [hidden]"
        } else {
            ""
        };
        let how = if t.takes == Takes::Stdin {
            "  [links on stdin]"
        } else {
            ""
        };
        print!("  {:<32} {}{how}{mark}", repr(tid), shell_join(&t.argv));
        if !extra.is_empty() {
            print!("\n  {:32} {}", "", extra.join(" "));
        }
        println!();
    }
    for s in skipped {
        println!("  skipped {s}");
    }
    // A tool that isn't here has been skipped already.
    let groups: Vec<_> = cfg.groups.iter().filter(|g| !g.is_absent_tool()).collect();
    if !groups.is_empty() {
        println!("groups:");
    }
    for g in groups {
        println!("  {:<32} {}", repr(&g.name), repr_list(&g.members));
        if !g.missing.is_empty() {
            println!("  {:32} not installed: {}", "", repr_list(&g.missing));
        }
    }
    0
}

/// What settled `d`. If every rule that matched said to continue, that's the
/// end of the rules, not the last of those.
fn explain_reason(d: &Decision, cfg: &Config) -> String {
    let ran_out = match (&d.reason, d.continued.last()) {
        (Reason::Rule { n, .. }, Some((last, _))) => n == last,
        (_, last) => last.is_some(),
    };
    if !ran_out {
        return d.reason.to_string();
    }
    let then = match &cfg.fallback {
        None => ", and there's no fallback",
        Some(_) if d.suggest == cfg.fallback => " (fallback)",
        // The suggest of a rule that matched comes before it.
        Some(_) => "",
    };
    format!("no later rule matched{then}")
}

/// What the picker would offer for `link`, in order, and which one it would
/// select. This asks the code that the picker does.
fn explain_picker(link: &Received, targets: &Targets, cfg: &Config) {
    let links = if link.text.is_empty() {
        vec![]
    } else {
        vec![link.clone()]
    };
    let asked = Asked::new(links, cfg);
    let offered = asked.offered(cfg, targets);
    println!("offered:    {}", repr_list(&offered));
    let Some(selected) = asked.selected().or(offered.first()) else {
        return;
    };
    let first = if asked.selected().is_none() {
        ", the first"
    } else {
        ""
    };
    let stops = asked.unsafe_unasked().is_some()
        || launch::size(&asked.open) > launch::LONGEST
        || targets
            .get(selected)
            .is_some_and(|t| t.unfit(&asked.open).is_some());
    let enter = if stops { "" } else { ": Enter opens it" };
    println!("selected:   {}{first}{enter}", repr(selected));
}

/// The safety checks that `link` fails, in the note about it: what happens
/// then (`so`), and what would allow it.
fn explain_unsafe(d: &Decision, link: &Received, open: &OsStr, so: &str) {
    let mut failed: Vec<Check> = d.warnings().map(Trick::check).collect();
    let deceptive = !failed.is_empty();
    let malformed = asked::malformed(d, link, open);
    let Some(why) = asked::why_unsafe(deceptive, malformed) else {
        return;
    };
    if malformed {
        failed.push(Check::Malformed);
    }
    println!("note:       the link {why}, so {so}");
    let mut all = d.bypass.clone();
    for c in &failed {
        if !all.contains(c) {
            all.push(*c);
        }
    }
    let bypass: Vec<String> = all.iter().map(|c| format!("\"{}\"", c.name())).collect();
    // A bypass is for what the rule matched.
    if d.on_wrapper.is_empty() && (d.match_url == link.text || !malformed) {
        println!(
            "            safety_bypass = [{}] on a rule for it would allow it",
            bypass.join(", ")
        );
    }
}

/// Prints what kind of thing is in each clipboard, then returns the links in
/// clipboard `s` as the picker would open them. If there are none, returns the
/// exit status as the error.
pub fn copied_links(s: Selection, cfg: &Config, text: &'static Text) -> Result<Vec<Received>, i32> {
    let held = picker::read_clipboards(cfg, text).map_err(|e| {
        eprintln!("browser-picker: can't read the clipboard: {e}");
        1
    })?;
    for (which, held) in Selection::BOTH.into_iter().zip(&held) {
        let name = match which {
            Selection::Clipboard => "clipboard:",
            Selection::Primary => "primary:",
        };
        let other = if which != s && matches!(held, Held::Links(_)) {
            ", not explained here"
        } else {
            ""
        };
        println!("{name:<11} {}{other}", held.kind());
    }
    let [clipboard, primary] = held;
    let used = match s {
        Selection::Clipboard => clipboard,
        Selection::Primary => primary,
    };
    let Held::Links(mut links) = used else {
        return Err(1);
    };
    for l in &mut links {
        if cleanup::add_scheme(l) {
            println!(
                "note:       {} put in front, as it was missing",
                cleanup::DEFAULT_SCHEME
            );
        }
    }
    Ok(links)
}

/// Prints what would happen to each link. `asks` is true if the picker would
/// always be shown, even for a link that a rule matches.
pub fn cmd_explain(
    urls: &[Received],
    bad: &[(String, String)],
    asks: bool,
    targets: &Targets,
    cfg: &Config,
) -> i32 {
    for e in &cfg.errors {
        println!("config error: {e}");
    }
    for (b, why) in bad {
        println!("rejected:   {} ({why})", printable(b));
    }
    let none = [Received::new(OsString::new())];
    let urls = if urls.is_empty() { &none[..] } else { urls };
    for link in urls {
        let u = &link.text;
        let d = decide(u, cfg);
        let opens = open_url(cfg, &d, link);
        println!(
            "\nurl:        {}",
            if u.is_empty() {
                "(none)".into()
            } else {
                printable(u)
            }
        );
        if !u.is_empty() && d.match_url != *u {
            println!("unwrapped:  {}", printable(&d.match_url));
        }
        if !u.is_empty() {
            println!("normalised: {}", printable(&normalise(&d.match_url).text));
        }
        if let Some((_, name)) = decoded_host(&d.match_url) {
            println!("decoded:    {}", printable(&name));
        }
        for (n, note) in &d.continued {
            let note = if note.is_empty() {
                String::new()
            } else {
                format!(": {note}")
            };
            println!("continued:  {}", printable(&format!("rule {n}{note}")));
        }
        println!("decision:   {}", printable(&explain_reason(&d, cfg)));
        for t in d.on_wrapper.iter().chain(&d.tricks) {
            println!("deceptive:  {}", printable(&(EN.sign)(&t.sign)));
        }
        if !d.bypass.is_empty() {
            let all: Vec<&str> = d.bypass.iter().map(|c| c.name()).collect();
            println!("bypassed:   {} (safety_bypass, on that rule)", all.join(", "));
        }
        if let Some(target) = &d.target {
            let open = if u.is_empty() { vec![] } else { vec![opens.clone()] };
            println!("action:     open in {}", repr(target));
            let t = targets.get(target);
            if let Some(t) = t {
                println!("command:    {}", shell_join(&lossy(&t.command(&open))));
                if t.takes == Takes::Stdin {
                    println!("on stdin:   {}", printable(&opens.to_string_lossy()));
                }
            }
            if asks {
                println!("note:       --from-clipboard always asks first, with that browser selected");
            }
            if !cfg.errors.is_empty() {
                println!("note:       config has errors, so the picker would be shown instead");
            } else if launch::size(&open) > launch::LONGEST {
                println!(
                    "note:       the link is too long to open (over {} bytes), so the picker would be shown instead",
                    launch::LONGEST
                );
            } else if t.is_some_and(|t| t.unfit(&open).is_some()) {
                println!(
                    "note:       {} can't take a link with a control character in it, or a space at either \
                     end, on stdin, so the picker would be shown instead",
                    repr(target)
                );
            } else {
                explain_unsafe(&d, link, &opens, "the picker would be shown instead");
            }
        } else {
            let limit = d
                .choices
                .as_ref()
                .map(|c| format!(" limited to {}", repr_list(c)))
                .unwrap_or_default();
            let sugg = d
                .suggest
                .as_ref()
                .map(|s| format!(", {} preselected", repr(s)))
                .unwrap_or_default();
            let also = if d.unhidden.is_empty() {
                String::new()
            } else {
                format!(", unhiding {}", repr_list(&d.unhidden))
            };
            println!("action:     ask{limit}{also}{sugg}");
            explain_picker(link, targets, cfg);
            explain_unsafe(&d, link, &opens, "the picker would warn about it");
        }
    }
    0
}
