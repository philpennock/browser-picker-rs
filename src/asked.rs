//! What to do about the links we've been asked to open, as a whole.

use std::ffi::OsString;

use crate::cleanup;
use crate::config::{Config, Unwrap};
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
        let mut dec = decisions[0].clone();
        let same =
            |d: &Decision| d.target == dec.target && d.choices == dec.choices && d.suggest == dec.suggest;
        if !decisions.iter().all(same) {
            dec = Decision {
                target: None,
                choices: None,
                suggest: dec.suggest.clone(),
                reason: Reason::Differ,
                match_url: dec.match_url.clone(),
            };
        }
        if dec.target.is_some() && (cleanup::malformed(&open) || launch::size(&open) > launch::LONGEST) {
            // Ask, with the browser it would have opened in selected.
            dec.suggest = dec.target.take();
        }
        Asked {
            urls,
            open,
            dec,
            errors: cfg.errors.clone(),
        }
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
