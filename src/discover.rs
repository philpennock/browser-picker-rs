//! Targets: discovering browser profiles from the dispatch table, Chromium's
//! `Local State`, Firefox's `profiles.ini` and `$PATH`.

use std::collections::{BTreeMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::browsers::{BROWSERS, Kind};
use crate::files::{OTHERS_MAX, read_regular, text};
use crate::paths::{expand_user, self_exe, which};
use crate::tools;

#[derive(Debug, Clone)]
pub struct Target {
    /// `"vivaldi/Work"`
    pub id: String,
    /// `"vivaldi"`
    pub browser: String,
    /// `"Vivaldi — Work"`
    pub label: String,
    /// The command. `takes` says where the links go.
    pub argv: Vec<String>,
    /// `argv[0]` as found on `$PATH` at start-up: what's run, so launching
    /// doesn't search `$PATH` again.
    pub exe: PathBuf,
    pub takes: Takes,
    /// The browser's icon spec; empty for none.
    pub icon: String,
    /// Opened when there's no link.
    pub new_tab_url: Option<String>,
}

/// How a program gets its links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Takes {
    /// A browser: after its command and, if there are any links, these.
    After(Vec<String>),
    /// A tool: one, in place of `{url}`.
    One,
    /// A tool: each as an argument, in place of `{urls}`.
    Several,
    /// A tool: one on each line of its standard input.
    Stdin,
}

/// Why a tool can't be given some links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfit {
    /// It takes one at a time.
    Several,
    /// It reads one on each line, and there's one that wouldn't arrive as it
    /// is.
    NotOneLine,
}

impl Target {
    /// Not a browser, so hidden unless the config's `order` names it.
    pub fn is_tool(&self) -> bool {
        !matches!(self.takes, Takes::After(_))
    }

    /// What's wrong with giving it `urls`, if anything is.
    pub fn unfit(&self, urls: &[OsString]) -> Option<Unfit> {
        // A control character can end a line, or part one into two links. A
        // space at the start of one makes it an option, to aria2.
        let breaks = |u: &OsString| {
            let b = u.as_bytes();
            b.iter().any(u8::is_ascii_control) || b.starts_with(b" ") || b.ends_with(b" ")
        };
        match self.takes {
            Takes::One if urls.len() > 1 => Some(Unfit::Several),
            Takes::Stdin if urls.iter().any(breaks) => Some(Unfit::NotOneLine),
            _ => None,
        }
    }

    /// The command that opens `urls`. The links that go to standard input
    /// aren't in it.
    pub fn command(&self, urls: &[OsString]) -> Vec<OsString> {
        let prefix = match &self.takes {
            Takes::After(prefix) => prefix,
            _ => return self.tool_command(urls),
        };
        let mut out: Vec<OsString> = self.argv.iter().map(OsString::from).collect();
        let fallback;
        let urls = match (&self.new_tab_url, urls.is_empty()) {
            (Some(u), true) => {
                fallback = [u.into()];
                &fallback[..]
            }
            _ => urls,
        };
        if !urls.is_empty() {
            out.extend(prefix.iter().map(OsString::from));
            out.extend(urls.iter().cloned());
        }
        out
    }

    /// `argv` with the links in their places. With no link, the arguments they
    /// would be in are left out.
    fn tool_command(&self, urls: &[OsString]) -> Vec<OsString> {
        let mut out = Vec::new();
        for arg in &self.argv {
            if arg == tools::URLS {
                out.extend(urls.iter().cloned());
            } else if arg.contains(tools::URL) {
                out.extend(urls.first().map(|u| {
                    let parts: Vec<&OsStr> = arg.split(tools::URL).map(OsStr::new).collect();
                    parts.join(u)
                }));
            } else {
                out.push(arg.into());
            }
        }
        out
    }
}

/// Targets in discovery order.
#[derive(Debug, Default)]
pub struct Targets(pub Vec<Target>);

impl Targets {
    pub fn get(&self, id: &str) -> Option<&Target> {
        self.0.iter().find(|t| t.id == id)
    }
    pub fn contains(&self, id: &str) -> bool {
        self.get(id).is_some()
    }
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|t| t.id.as_str())
    }
}

/// (display name, profile directory) pairs, from the `Local State` in the
/// first of `state_dirs` that has one.
pub fn chromium_profiles(state_dirs: &[&str]) -> Vec<(String, String)> {
    #[derive(serde::Deserialize)]
    struct LocalState {
        profile: Profile,
    }
    #[derive(serde::Deserialize)]
    struct Profile {
        info_cache: BTreeMap<String, serde_json::Value>,
    }
    let mut found = None;
    for dir in state_dirs {
        match read_regular(&expand_user(dir).join("Local State"), OTHERS_MAX) {
            Ok(b) => {
                found = Some(b);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return vec![],
        }
    }
    let Some(bytes) = found else {
        return vec![];
    };
    let Ok(state) = serde_json::from_slice::<LocalState>(&bytes) else {
        return vec![];
    };
    let cache = state.profile.info_cache;

    // "Default" first, then by trailing number ("Profile 2" before
    // "Profile 10"), then by name.
    fn order(pdir: &str) -> (bool, u128, &str) {
        let digits = pdir.len() - pdir.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let n = if digits > 0 {
            pdir[pdir.len() - digits..].parse().unwrap_or(u128::MAX)
        } else {
            0
        };
        (pdir != "Default", n, pdir)
    }
    let mut dirs: Vec<&String> = cache.keys().collect();
    dirs.sort_by(|a, b| order(a).cmp(&order(b)));

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for pdir in dirs {
        let name = cache[pdir]
            .get("name")
            .and_then(|n| match n {
                serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
                serde_json::Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .unwrap_or_else(|| pdir.clone());
        let name = if seen.contains(&name) {
            format!("{name} ({pdir})")
        } else {
            name
        };
        seen.insert(name.clone());
        out.push((name, pdir.clone()));
    }
    out
}

/// Whether the first of `state_dirs` that exists holds a profile directly,
/// with no profile folders: older Opera installs keep this layout, with an
/// empty profile list in `Local State`.
fn flat_profile(state_dirs: &[&str]) -> bool {
    state_dirs
        .iter()
        .map(|d| expand_user(d))
        .find(|d| d.is_dir())
        .is_some_and(|d| d.join("Preferences").is_file())
}

/// Section names and their keys (lowercased) from an INI file such as
/// `profiles.ini`. `None` on a parse error.
type IniSection = (String, Vec<(String, String)>);

fn parse_ini(text: &str) -> Option<Vec<IniSection>> {
    let mut sections: Vec<IniSection> = Vec::new();
    let mut defaults: Vec<(String, String)> = Vec::new();
    let mut current: Option<usize> = None; // None: before any header
    let mut in_default = false;
    for line in text.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') || s.starts_with(';') {
            continue;
        }
        if s.starts_with('[') {
            let end = s.rfind(']')?;
            if end < 2 {
                return None;
            }
            let name = &s[1..end];
            if name == "DEFAULT" {
                in_default = true;
                current = None;
                continue;
            }
            if sections.iter().any(|(n, _)| n == name) {
                return None; // DuplicateSectionError
            }
            sections.push((name.to_string(), Vec::new()));
            current = Some(sections.len() - 1);
            in_default = false;
            continue;
        }
        let at = s.find(['=', ':'])?;
        let key = s[..at].trim().to_lowercase();
        let value = s[at + 1..].trim().to_string();
        let items = match (current, in_default) {
            (Some(i), _) => &mut sections[i].1,
            (None, true) => &mut defaults,
            (None, false) => return None, // MissingSectionHeaderError
        };
        if items.iter().any(|(k, _)| *k == key) {
            return None; // DuplicateOptionError
        }
        items.push((key, value));
    }
    for (_, items) in &mut sections {
        for (k, v) in &defaults {
            if !items.iter().any(|(ik, _)| ik == k) {
                items.push((k.clone(), v.clone()));
            }
        }
    }
    Some(sections)
}

/// Profile names from the first `profiles.ini` that exists.
pub fn firefox_profiles(candidates: &[&str]) -> Vec<String> {
    for c in candidates {
        let p = expand_user(c);
        if !p.is_file() {
            continue;
        }
        let Ok(text) = read_regular(&p, OTHERS_MAX).and_then(text) else {
            return vec![];
        };
        let Some(sections) = parse_ini(&text) else {
            return vec![];
        };
        return sections
            .into_iter()
            .filter(|(name, _)| name.starts_with("Profile"))
            .filter_map(|(_, items)| items.into_iter().find(|(k, _)| k == "name").map(|(_, v)| v))
            .collect();
    }
    vec![]
}

/// Commands that would hand the link straight back to us.
const LOOPY: &[&str] = &[
    "xdg-open",
    "sensible-browser",
    "x-www-browser",
    "gio",
    "kde-open",
    "kde-open5",
];

/// True if running `cmd`, found at `exe`, would bring the link back to us.
pub fn would_loop(cmd: &Path, exe: &Path) -> bool {
    let me = self_exe();
    cmd.file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| LOOPY.contains(&name))
        || (me.is_some() && exe.canonicalize().ok() == me)
}

/// Returns (targets in discovery order, notes about browsers that were
/// skipped).
pub fn discover_targets() -> (Targets, Vec<String>) {
    let mut targets = Vec::new();
    let mut skipped = Vec::new();
    for b in BROWSERS {
        let key = b.key;
        let cmd0 = b.cmd[0];
        let Some(exe) = which(cmd0) else {
            skipped.push(format!("{key}: {cmd0} not on $PATH"));
            continue;
        };
        if would_loop(Path::new(cmd0), &exe) {
            skipped.push(format!("{key}: {cmd0} would loop back to browser-picker"));
            continue;
        }
        let label = if b.label.is_empty() { key } else { b.label };
        let cmd: Vec<String> = b.cmd.iter().map(|s| s.to_string()).collect();
        let make = |id: String, label: String, argv: Vec<String>, prefix: &[&str]| Target {
            id,
            browser: key.to_string(),
            label,
            argv,
            exe: exe.clone(),
            takes: Takes::After(prefix.iter().map(|s| s.to_string()).collect()),
            icon: b.icon.to_string(),
            new_tab_url: b.new_tab_url.map(str::to_string),
        };
        match &b.kind {
            Kind::Chromium { state_dirs } => {
                let profiles = chromium_profiles(state_dirs);
                if profiles.is_empty() && flat_profile(state_dirs) {
                    // The one profile is the state directory itself: start the
                    // browser plainly, as --profile-directory would make a new one.
                    targets.push(make(
                        format!("{key}/Default"),
                        format!("{label} — Default"),
                        cmd.clone(),
                        &["--"],
                    ));
                } else if profiles.is_empty() {
                    skipped.push(format!("{key}: no profiles found in {}", state_dirs.join(" or ")));
                }
                for (name, pdir) in profiles {
                    let mut argv = cmd.clone();
                    argv.push(format!("--profile-directory={pdir}"));
                    targets.push(make(
                        format!("{key}/{name}"),
                        format!("{label} — {name}"),
                        argv,
                        &["--"],
                    ));
                }
            }
            Kind::Firefox { profiles_ini } => {
                let profiles = firefox_profiles(profiles_ini);
                if profiles.is_empty() {
                    skipped.push(format!("{key}: no profiles.ini found"));
                }
                for name in profiles {
                    let mut argv = cmd.clone();
                    argv.extend(["-P".to_string(), name.clone()]);
                    targets.push(make(
                        format!("{key}/{name}"),
                        format!("{label} — {name}"),
                        argv,
                        &["--new-tab"],
                    ));
                }
            }
            Kind::Plain => {
                targets.push(make(key.to_string(), label.to_string(), cmd.clone(), &[]));
            }
        }
    }
    (Targets(targets), skipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_like_configparser() {
        let s = parse_ini("[General]\nStartWithLastProfile=1\n\n[Profile1]\nName=Alpha\nPath=x\n[Profile0]\nname = Beta\n[Install1]\nName=no\n").unwrap();
        let names: Vec<_> = s.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["General", "Profile1", "Profile0", "Install1"]);
        assert_eq!(s[2].1[0], ("name".to_string(), "Beta".to_string()));
        assert!(parse_ini("Name=x\n").is_none());
        assert!(parse_ini("[a]\n[a]\n").is_none());
        assert!(parse_ini("[a]\nx=1\nX=2\n").is_none());
        assert!(parse_ini("[a]\njunk\n").is_none());
    }

    #[test]
    fn first_state_dir_with_local_state_wins() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c) = (d.path().join("a"), d.path().join("b"), d.path().join("c"));
        for (dir, name) in [(&b, "Work"), (&c, "Personal")] {
            std::fs::create_dir_all(dir).unwrap();
            let json = format!(r#"{{"profile":{{"info_cache":{{"Default":{{"name":"{name}"}}}}}}}}"#);
            std::fs::write(dir.join("Local State"), json).unwrap();
        }
        let dirs = [a.to_str().unwrap(), b.to_str().unwrap(), c.to_str().unwrap()];
        assert_eq!(
            chromium_profiles(&dirs),
            [("Work".to_string(), "Default".to_string())]
        );
        assert!(chromium_profiles(&dirs[..1]).is_empty());
    }

    #[test]
    fn command_with_and_without_urls() {
        let t = Target {
            id: "v/P".into(),
            browser: "v".into(),
            label: "V — P".into(),
            argv: vec!["v".into(), "--profile-directory=Default".into()],
            exe: "/usr/bin/v".into(),
            takes: Takes::After(vec!["--".into()]),
            icon: String::new(),
            new_tab_url: Some("v://start".into()),
        };
        assert_eq!(
            t.command(&[]),
            ["v", "--profile-directory=Default", "--", "v://start"]
        );
        assert_eq!(
            t.command(&["https://x/".into()]),
            ["v", "--profile-directory=Default", "--", "https://x/"]
        );
        let t = Target {
            new_tab_url: None,
            ..t
        };
        assert_eq!(t.command(&[]), ["v", "--profile-directory=Default"]);
    }

    #[test]
    fn a_tools_command() {
        let tool = |argv: &[&str], takes| Target {
            id: "t".into(),
            browser: "t".into(),
            label: "T".into(),
            argv: argv.iter().map(|s| s.to_string()).collect(),
            exe: "/usr/bin/t".into(),
            takes,
            icon: String::new(),
            new_tab_url: None,
        };
        // A link with a placeholder in it is still only a link.
        let odd = OsString::from("https://x/{url}?{urls}");
        let two = [odd.clone(), "https://y/".into()];

        let t = tool(&["t", "--", "{urls}", "end"], Takes::Several);
        assert_eq!(
            t.command(&two),
            ["t", "--", "https://x/{url}?{urls}", "https://y/", "end"]
        );
        assert_eq!(t.command(&[]), ["t", "--", "end"]);
        assert_eq!(t.unfit(&two), None);

        let t = tool(&["t", "--get=<{url}>"], Takes::One);
        assert_eq!(t.command(&two[..1]), ["t", "--get=<https://x/{url}?{urls}>"]);
        assert_eq!(t.command(&[]), ["t"]);
        assert_eq!(t.unfit(&two[..1]), None);
        assert_eq!(t.unfit(&two), Some(Unfit::Several));

        let t = tool(&["t", "-i", "-"], Takes::Stdin);
        assert_eq!(t.command(&two), ["t", "-i", "-"]);
        assert_eq!(t.unfit(&two), None);
        for bad in [
            "https://x/\ny",
            "https://x/\ty",
            " https://x/",
            "https://x/ ",
            "https://x/\r",
        ] {
            assert_eq!(
                t.unfit(&[odd.clone(), bad.into()]),
                Some(Unfit::NotOneLine),
                "{bad:?}"
            );
        }
        assert_eq!(t.unfit(&["https://x/a b".into()]), None);
    }
}
