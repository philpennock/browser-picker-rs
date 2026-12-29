//! The picker's keys: what each command's are, from `[keys]` in rules.toml.
//!
//! A name in the config (`ctrl+k`) is always English. `Keys::name` makes the
//! one the picker shows (`Ctrl+K`), in the user's language.

use std::collections::HashSet;

use toml::Value;

use crate::lang::{KeyName, Text};
use crate::quote::repr;

/// What a key can be made to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Copy,
    ShowLink,
    CleanUp,
    LookCloser,
    OpenAsIs,
    LiftCover,
    ReadClipboard,
    SwitchClipboard,
    Open,
    Cancel,
    Up,
    Down,
}

/// Each command, in the order declared: its name in the config, its default
/// key, and the name of the key that always does it, whatever the config
/// says. (The picker handles that kind itself.)
const COMMANDS: [(Command, &str, Option<&str>, Option<KeyName>); 12] = [
    (Command::Copy, "copy", Some("ctrl+c"), None),
    (Command::ShowLink, "show_link", Some("ctrl+l"), None),
    (Command::CleanUp, "clean_up", Some("ctrl+k"), None),
    (Command::LookCloser, "look_closer", Some("ctrl+i"), None),
    (Command::OpenAsIs, "open_as_is", Some("ctrl+enter"), None),
    (Command::LiftCover, "lift_cover", Some("f8"), None),
    (Command::ReadClipboard, "read_clipboard", Some("ctrl+v"), None),
    (Command::SwitchClipboard, "switch_clipboard", Some("ctrl+p"), None),
    (Command::Open, "open", None, Some(KeyName::Enter)),
    (Command::Cancel, "cancel", None, Some(KeyName::Escape)),
    (Command::Up, "up", None, Some(KeyName::Up)),
    (Command::Down, "down", None, Some(KeyName::Down)),
];

/// Keys whose use is fixed, so that no config can lock its user out.
/// (Enter too, on its own.)
const FIXED: &[&str] = &[
    "escape",
    "esc",
    "tab",
    "space",
    "up",
    "down",
    "pageup",
    "pagedown",
    "page_up",
    "page_down",
    "home",
    "end",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
];

/// A key without its modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Base {
    /// `a` to `z`.
    Letter(char),
    /// `F1` to `F12`.
    F(u8),
    Named(KeyName),
}

/// Those with a name, as the config has it.
const NAMED: [(KeyName, &str); 6] = [
    (KeyName::Enter, "enter"),
    (KeyName::Insert, "insert"),
    (KeyName::Delete, "delete"),
    (KeyName::Backspace, "backspace"),
    (KeyName::Left, "left"),
    (KeyName::Right, "right"),
];

/// A key with the modifiers held for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub base: Base,
}

impl Chord {
    fn parse(s: &str) -> Result<Chord, String> {
        let lower = s.to_ascii_lowercase();
        let (mods, key) = lower.rsplit_once('+').unwrap_or(("", &lower));
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        for m in mods.split('+').filter(|_| !mods.is_empty()) {
            let held = match m {
                "ctrl" => &mut ctrl,
                "alt" => &mut alt,
                "shift" => &mut shift,
                _ => {
                    return Err(format!(
                        "{}: only ctrl+, alt+ and shift+ can go before a key",
                        repr(s)
                    ));
                }
            };
            if std::mem::replace(held, true) {
                return Err(format!("{}: {m}+ is there twice", repr(s)));
            }
        }
        if FIXED.contains(&key) || (key == "enter" && !ctrl && !alt) {
            return Err(format!("{}: that key can't be changed", repr(s)));
        }
        let mut chars = key.chars();
        let base = match (chars.next(), chars.next()) {
            (Some(c @ 'a'..='z'), None) => Some(Base::Letter(c)),
            _ => NAMED
                .iter()
                .find(|(_, n)| *n == key)
                .map(|(k, _)| Base::Named(*k))
                .or_else(|| {
                    let n = (1..=12).find(|n| key == format!("f{n}"))?;
                    Some(Base::F(n))
                }),
        };
        let base = base.ok_or_else(|| {
            format!(
                "{}: must be a letter from a to z, f1 to f12, enter, insert, delete, backspace, left or right, \
                 with any of ctrl+, alt+ and shift+ before it",
                repr(s)
            )
        })?;
        Ok(Chord {
            ctrl,
            alt,
            shift,
            base,
        })
    }

    /// As the picker shows it.
    fn name(self, t: &Text) -> String {
        let mut s = String::new();
        for (held, name) in [
            (self.ctrl, KeyName::Ctrl),
            (self.alt, KeyName::Alt),
            (self.shift, KeyName::Shift),
        ] {
            if held {
                s += (t.key)(name);
                s.push('+');
            }
        }
        match self.base {
            Base::Letter(c) => s.push(c.to_ascii_uppercase()),
            Base::F(n) => s.push_str(&format!("F{n}")),
            Base::Named(k) => s += (t.key)(k),
        }
        s
    }
}

/// The keys of each command, by `Command as usize`.
#[derive(Debug, Clone)]
pub struct Keys([Vec<Chord>; COMMANDS.len()]);

impl Default for Keys {
    fn default() -> Self {
        Self::with(&[])
    }
}

impl Keys {
    /// The keys in `set`, and the defaults for every other command, less any
    /// that `set` uses.
    fn with(set: &[(Command, Vec<Chord>)]) -> Keys {
        let used: HashSet<Chord> = set.iter().flat_map(|(_, c)| c).copied().collect();
        Keys(COMMANDS.map(|(cmd, _, default, _)| {
            if let Some((_, chords)) = set.iter().find(|(c, _)| *c == cmd) {
                return chords.clone();
            }
            let default = default.map(|d| Chord::parse(d).expect("a default key"));
            default.into_iter().filter(|c| !used.contains(c)).collect()
        }))
    }

    /// From the config's `[keys]`. `letters` pick a profile, so they can't be
    /// anything else. A setting with a mistake in it counts as not there.
    pub fn from_config(v: &Value, letters: &HashSet<String>, errs: &mut Vec<String>) -> Keys {
        let Value::Table(table) = v else {
            errs.push("keys: must be a section, headed [keys]".into());
            return Keys::default();
        };
        let mut set: Vec<(Command, Vec<Chord>)> = Vec::new();
        for (name, v) in table {
            let Some((cmd, ..)) = COMMANDS.iter().find(|(_, n, ..)| n == name) else {
                errs.push(format!("keys: unknown action {}", repr(name)));
                continue;
            };
            let what = format!("keys.{name}");
            let Some(chords) = crate::config::strlist(Some(v), &what, errs) else {
                continue;
            };
            let chords: Result<Vec<Chord>, String> = chords
                .iter()
                .map(|s| {
                    let c = Chord::parse(s)?;
                    check(*cmd, c, letters, &set).map_err(|e| format!("{}: {e}", repr(s)))?;
                    Ok(c)
                })
                .collect();
            match chords {
                Ok(c) => set.push((*cmd, c)),
                Err(e) => errs.push(format!("{what}: {e}")),
            }
        }
        Keys::with(&set)
    }

    /// What `c` does. Shift makes no difference unless some key needs it.
    pub fn command(&self, c: Chord) -> Option<Command> {
        let find = |c: Chord| {
            let i = self.0.iter().position(|chords| chords.contains(&c))?;
            Some(COMMANDS[i].0)
        };
        find(c).or_else(|| find(Chord { shift: false, ..c }))
    }

    /// The name of the key to tell the user about, if there is one.
    pub fn name(&self, cmd: Command, t: &Text) -> Option<String> {
        let first = self.0[cmd as usize].first().map(|c| c.name(t));
        first.or_else(|| COMMANDS[cmd as usize].3.map(|k| (t.key)(k).to_string()))
    }
}

/// Whether `c` can be a key for `cmd`, given those in `set` already.
fn check(
    cmd: Command,
    c: Chord,
    letters: &HashSet<String>,
    set: &[(Command, Vec<Chord>)],
) -> Result<(), String> {
    let modified = c.ctrl || c.alt;
    if matches!(cmd, Command::OpenAsIs | Command::LiftCover) && !modified && !matches!(c.base, Base::F(_)) {
        // Habit mustn't open a malformed or deceptive link.
        return Err("this needs a key with ctrl+ or alt+, or a function key".into());
    }
    if let (Base::Letter(l), false) = (c.base, modified)
        && letters.contains(&l.to_string())
    {
        return Err("that letter already picks a profile (its key, under style or tools)".into());
    }
    if let Some((other, _)) = set.iter().find(|(_, chords)| chords.contains(&c)) {
        return Err(format!("keys.{} uses that key too", COMMANDS[*other as usize].1));
    }
    Ok(())
}

/// The letter that a key types on a US keyboard, by its evdev code (an X11
/// key code less 8).
pub fn us_letter(code: u32) -> Option<char> {
    let (first, row) = match code {
        16..=25 => (16, "qwertyuiop"),
        30..=38 => (30, "asdfghjkl"),
        44..=50 => (44, "zxcvbnm"),
        _ => return None,
    };
    row.chars().nth((code - first) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::EN;

    /// The keys from this `[keys]` table, and what's wrong with it. There's
    /// a profile on W.
    fn keys(toml: &str) -> (Keys, Vec<String>) {
        let mut errs = vec![];
        let table: toml::Table = toml.parse().unwrap();
        let letters = HashSet::from(["w".to_string()]);
        let k = Keys::from_config(&Value::Table(table), &letters, &mut errs);
        (k, errs)
    }

    fn does(k: &Keys, key: &str) -> Option<Command> {
        k.command(Chord::parse(key).unwrap())
    }

    #[test]
    fn commands_are_in_order_and_named_in_the_schema() {
        for (i, c) in COMMANDS.iter().enumerate() {
            assert_eq!(c.0 as usize, i, "{} is out of order", c.1);
        }
        let schema: serde_json::Value = serde_json::from_str(crate::config::SCHEMA_JSON).unwrap();
        let part = &schema["properties"]["keys"];
        assert_eq!(part["additionalProperties"], false);
        let mut names: Vec<&str> = COMMANDS.iter().map(|c| c.1).collect();
        names.sort();
        let listed: Vec<&String> = part["properties"].as_object().unwrap().keys().collect();
        assert_eq!(listed, names, "src/rules.schema.json and src/keys.rs differ");
    }

    #[test]
    fn defaults() {
        let (k, errs) = keys("");
        assert!(errs.is_empty());
        assert_eq!(does(&k, "ctrl+c"), Some(Command::Copy));
        assert_eq!(does(&k, "ctrl+shift+c"), Some(Command::Copy));
        assert_eq!(does(&k, "ctrl+alt+c"), None);
        assert_eq!(does(&k, "c"), None);
        assert_eq!(k.name(Command::OpenAsIs, &EN).as_deref(), Some("Ctrl+Enter"));
        assert_eq!(k.name(Command::Cancel, &EN).as_deref(), Some("Esc"));
    }

    #[test]
    fn a_setting_replaces_the_default() {
        let (k, errs) = keys("copy = ['Ctrl+Y', 'f2']\nshow_link = []\ndown = 'j'\nup = 'shift+j'");
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(does(&k, "ctrl+y"), Some(Command::Copy));
        assert_eq!(does(&k, "f2"), Some(Command::Copy));
        assert_eq!(does(&k, "ctrl+c"), None);
        assert_eq!(does(&k, "ctrl+l"), None);
        assert_eq!(does(&k, "j"), Some(Command::Down));
        assert_eq!(does(&k, "shift+j"), Some(Command::Up));
        assert_eq!(k.name(Command::Copy, &EN).as_deref(), Some("Ctrl+Y"));
        assert_eq!(k.name(Command::ShowLink, &EN), None);
        assert_eq!(k.name(Command::Up, &EN).as_deref(), Some("Shift+J"));
    }

    #[test]
    fn a_setting_beats_a_default() {
        let (k, errs) = keys("copy = 'ctrl+k'");
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(does(&k, "ctrl+k"), Some(Command::Copy));
        assert_eq!(k.name(Command::CleanUp, &EN), None);
        // Swapped, whichever comes first.
        let (k, errs) = keys("copy = 'ctrl+k'\nclean_up = 'ctrl+c'");
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(does(&k, "ctrl+c"), Some(Command::CleanUp));
    }

    #[test]
    fn mistakes_leave_the_default() {
        for (toml, want) in [
            (
                "copy = 5",
                "keys.copy: must be \"text\", or a list such as [\"one\", \"two\"]",
            ),
            ("cpoy = 'f2'", "keys: unknown action 'cpoy'"),
            (
                "copy = 'escape'",
                "keys.copy: 'escape': that key can't be changed",
            ),
            (
                "copy = 'ctrl+Tab'",
                "keys.copy: 'ctrl+Tab': that key can't be changed",
            ),
            (
                "copy = 'shift+enter'",
                "keys.copy: 'shift+enter': that key can't be changed",
            ),
            ("copy = '1'", "keys.copy: '1': that key can't be changed"),
            (
                "copy = 'super+c'",
                "keys.copy: 'super+c': only ctrl+, alt+ and shift+ can go before a key",
            ),
            (
                "copy = 'ctrl+ctrl+c'",
                "keys.copy: 'ctrl+ctrl+c': ctrl+ is there twice",
            ),
            ("copy = ''", "keys.copy: '': must be a letter from"),
            ("copy = 'ctrl+'", "keys.copy: 'ctrl+': must be a letter from"),
            ("copy = 'f13'", "keys.copy: 'f13': must be a letter from"),
            ("copy = 'é'", "keys.copy: 'é': must be a letter from"),
            (
                "copy = ['f2', 'w']",
                "keys.copy: 'w': that letter already picks a profile (its key, under style or tools)",
            ),
            (
                "copy = 'shift+w'",
                "keys.copy: 'shift+w': that letter already picks a profile (its key, under style or tools)",
            ),
            (
                "open_as_is = 'shift+left'",
                "keys.open_as_is: 'shift+left': this needs a key with ctrl+ or alt+, or a function key",
            ),
            (
                "lift_cover = 'u'",
                "keys.lift_cover: 'u': this needs a key with ctrl+ or alt+, or a function key",
            ),
            (
                "lift_cover = 'f9'\nopen_as_is = 'f9'",
                "keys.open_as_is: 'f9': keys.lift_cover uses that key too",
            ),
            (
                "show_link = 'f2'\ncopy = 'f2'",
                "keys.copy: 'f2': keys.show_link uses that key too",
            ),
        ] {
            let (k, errs) = keys(toml);
            assert_eq!(errs.len(), 1, "{toml}: {errs:?}");
            assert!(errs[0].starts_with(want), "{toml}: {errs:?}");
            assert_eq!(does(&k, "ctrl+c"), Some(Command::Copy), "{toml}");
            assert_eq!(does(&k, "ctrl+enter"), Some(Command::OpenAsIs), "{toml}");
        }
        // One key is enough for these, for those who can't press two.
        assert!(keys("open_as_is = 'f9'\nlift_cover = 'f7'").1.is_empty());
        // With Ctrl it's not the profile's.
        assert!(keys("copy = 'ctrl+w'").1.is_empty());
    }

    #[test]
    fn us_letters_by_place() {
        let rows: String = (0..60).filter_map(us_letter).collect();
        assert_eq!(rows, "qwertyuiopasdfghjklzxcvbnm");
        assert_eq!(us_letter(46), Some('c'));
    }
}
