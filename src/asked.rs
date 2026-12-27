//! What to do about the links we've been asked to open, as a whole.

use std::ffi::{OsStr, OsString};

use crate::cleanup;
use crate::config::{Config, Unwrap};
use crate::deception::{Check, Trick};
use crate::launch;
use crate::matching::{Decision, Reason, Received, decide};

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
        if !decisions.iter().all(same) {
            dec = Decision {
                target: None,
                choices: None,
                reason: Reason::Differ,
                ..dec
            };
        }
        let mut asked = Asked {
            urls,
            open,
            dec,
            errors: cfg.errors.clone(),
            tricks,
            malformed,
        };
        if asked.dec.target.is_some()
            && (asked.unsafe_unasked().is_some() || launch::size(&asked.open) > launch::LONGEST)
        {
            // Ask, with the browser it would have opened in selected.
            asked.dec.suggest = asked.dec.target.take();
        }
        asked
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
