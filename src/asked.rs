//! What to do about the links we've been asked to open, as a whole.

use std::ffi::{OsStr, OsString};

use crate::cleanup;
use crate::config::{Config, Unwrap};
use crate::deception::{Check, Trick};
use crate::discover::Targets;
use crate::groups::add_new;
use crate::launch;
use crate::matching::{Decision, Reason, Received, decide};
use crate::order::picker_order;

/// Links, and what the rules make of them.
pub struct Asked {
    pub urls: Vec<Received>,
    /// What each of `urls` opens as: itself, unless the config unwraps it.
    pub open: Vec<OsString>,
    /// For all of them together.
    pub dec: Decision,
    /// To warn about in the picker. Any of these stops a rule from opening
    /// the links unasked.
    pub errors: Vec<String>,
    /// What's deceptive about the links, less what their rules bypass.
    pub tricks: Vec<Trick>,
    /// Whether any is malformed, and no rule bypasses that.
    pub malformed: bool,
    /// The browser that has just failed to open them, if one has.
    pub failed_in: Option<String>,
}

impl Asked {
    pub fn new(urls: Vec<Received>, cfg: &Config) -> Asked {
        let decisions: Vec<Decision> = if urls.is_empty() {
            vec![decide("", cfg)]
        } else {
            urls.iter().map(|u| decide(&u.text, cfg)).collect()
        };
        let open: Vec<OsString> = decisions
            .iter()
            .zip(&urls)
            .map(|(d, u)| open_url(cfg, d, u))
            .collect();
        let tricks: Vec<Trick> = decisions.iter().flat_map(Decision::warnings).cloned().collect();
        let malformed = decisions
            .iter()
            .zip(&urls)
            .zip(&open)
            .any(|((d, u), link)| malformed(d, u, link));
        let mut dec = decisions[0].clone();
        let same =
            |d: &Decision| d.target == dec.target && d.choices == dec.choices && d.suggest == dec.suggest;
        let unhidden = decisions.iter().flat_map(|d| &d.unhidden).map(String::as_str);
        let mut all_unhidden = Vec::new();
        add_new(&mut all_unhidden, unhidden);
        if !decisions.iter().all(same) {
            dec = Decision {
                target: None,
                choices: None,
                reason: Reason::Differ,
                ..dec
            };
        }
        dec.unhidden = all_unhidden;
        let mut asked = Asked {
            urls,
            open,
            dec,
            errors: cfg.errors.clone(),
            tricks,
            malformed,
            failed_in: None,
        };
        if asked.dec.target.is_some()
            && (asked.unsafe_unasked().is_some() || launch::size(&asked.open) > launch::LONGEST)
        {
            // Ask, with the browser it would have opened in selected.
            asked.dec.suggest = asked.dec.target.take();
        }
        asked
    }

    /// The target to select in the picker. After a failure it's the one that
    /// failed, so that Enter tries that again.
    pub fn selected(&self) -> Option<&String> {
        self.failed_in.as_ref().or(self.dec.suggest.as_ref())
    }

    /// The targets to offer in the picker, in order. A hidden one that the
    /// links' rule names is offered too: if it were left out, another would be
    /// selected in its place, and Enter would open the links there. It goes
    /// last, so that the others keep their usual numbers.
    pub fn offered(&self, cfg: &Config, targets: &Targets) -> Vec<String> {
        let mut order = picker_order(cfg, targets, self.dec.choices.as_deref(), &self.dec.unhidden);
        for t in self.dec.suggest.iter().chain(&self.failed_in) {
            if !order.contains(t) {
                order.push(t.clone());
            }
        }
        order
    }

    /// Why the links aren't to be opened until the user has seen what's wrong,
    /// if that's so. In English, for stderr and `--explain`.
    pub fn unsafe_unasked(&self) -> Option<&'static str> {
        why_unsafe(!self.tricks.is_empty(), self.malformed)
    }
}

/// What's wrong with a link that is deceptive or malformed, to go after "the
/// link". `None` if it's neither.
pub fn why_unsafe(deceptive: bool, malformed: bool) -> Option<&'static str> {
    if deceptive {
        Some("may be deceptive")
    } else {
        malformed.then_some("is malformed")
    }
}

/// What the browser is given: the link exactly as received, byte for byte.
/// Only `unwrap = "open"` in the config changes that, and only for a link
/// that is a known wrapper.
pub fn open_url(cfg: &Config, d: &Decision, link: &Received) -> OsString {
    if cfg.unwrap == Unwrap::Open && d.match_url != link.text {
        d.match_url.clone().into()
    } else {
        link.given.clone()
    }
}

/// Whether `link`, as it would be opened, is malformed and its rule doesn't
/// bypass that.
pub fn malformed(d: &Decision, received: &Received, link: &OsStr) -> bool {
    let bypassed = d.bypass.contains(&Check::Malformed) && d.match_url == received.text;
    !bypassed && cleanup::malformed(link)
}
