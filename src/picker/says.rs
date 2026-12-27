//! What the picker says about its keys and buttons. The config can change the
//! keys or take them away, so the words follow it.

use crate::cleanup::Cleaner;
use crate::keys::{Command, Keys};
use crate::lang::Text;

/// Between two keys in the hint.
pub const DOT: &str = "  ·  ";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum View {
    Browsers,
    CleanUps,
}

/// What keeps the usual keys and clicks from opening the links.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Guard {
    Open,
    /// They're malformed: it takes `Command::OpenAsIs`.
    Confirm,
    /// They're deceptive. The same, once the safety cover is lifted.
    Cover {
        lifted: bool,
    },
}

/// Something to click that also has a key of its own, which its label gives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    /// Between the link as received and cleaned up.
    Toggle,
    /// To the clean-ups.
    Look,
    /// Back to the browsers.
    Back,
    /// Open a malformed or deceptive link in the selected browser regardless.
    OpenAsIs,
    /// Lift the safety cover over a deceptive link, or shut it.
    Cover,
    /// To the other of the desktop's two clipboards.
    Switch,
    Copy,
}

impl Action {
    /// The command whose key does the same.
    pub fn command(self) -> Command {
        match self {
            Action::Toggle => Command::CleanUp,
            Action::Look => Command::LookCloser,
            Action::Back => Command::Open,
            Action::OpenAsIs => Command::OpenAsIs,
            Action::Cover => Command::LiftCover,
            Action::Switch => Command::SwitchClipboard,
            Action::Copy => Command::Copy,
        }
    }
}

/// Said in place of the keys, after a copy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Note {
    NotCopied,
    /// It's on the clipboard already.
    Already,
}

/// What the picker says that names a key, in the user's language. Any key but
/// the fixed ones may have been taken away, so each of these also has to make
/// sense without.
pub struct Says<'a> {
    pub keys: &'a Keys,
    pub t: &'static Text,
}

impl Says<'_> {
    fn key(&self, cmd: Command) -> Option<String> {
        self.keys.name(cmd, self.t)
    }

    /// `text`, and then the key in brackets.
    pub fn label(&self, text: &str, cmd: Command) -> String {
        match self.key(cmd) {
            Some(k) => format!("{text} ({k})"),
            None => text.into(),
        }
    }

    /// `"Ctrl+C: copy link"`.
    pub fn does(&self, cmd: Command, what: &str) -> Option<String> {
        Some(format!("{}{}{what}", self.key(cmd)?, self.t.colon))
    }

    /// A key that has a name whatever the config says.
    fn fixed(&self, cmd: Command) -> String {
        self.key(cmd).unwrap_or_default()
    }

    pub fn note(&self, n: Note) -> String {
        match n {
            Note::Already => self.t.already_copied.into(),
            Note::NotCopied => (self.t.not_copied)(self.key(Command::Copy).as_deref()),
        }
    }

    pub fn not_opened(&self) -> String {
        (self.t.not_opened)(self.key(Command::OpenAsIs).as_deref())
    }

    pub fn not_openable(&self) -> String {
        (self.t.not_openable)(self.key(Command::CleanUp).as_deref())
    }

    pub fn cover_shut(&self) -> String {
        (self.t.cover_shut)(self.key(Command::LiftCover).as_deref())
    }

    pub fn nothing(&self) -> String {
        (self.t.nothing_to_open)(self.key(Command::ReadClipboard).as_deref())
    }

    pub fn cancel(&self) -> String {
        format!(
            "{}{}{}",
            self.fixed(Command::Cancel),
            self.t.colon,
            self.t.to_cancel
        )
    }

    /// What the keys do now, with `copy` for the key that copies.
    pub fn hint(&self, view: View, cleaner: &Cleaner, guard: Guard, copy: Option<String>) -> Vec<String> {
        let t = self.t;
        let moves = format!("{}/{}", self.fixed(Command::Up), self.fixed(Command::Down));
        let open = self.fixed(Command::Open);
        let (rows, keys, end) = match view {
            // There's no list, as there's nothing to open.
            View::Browsers if cleaner.too_long() => {
                return copy.into_iter().chain([self.cancel()]).collect();
            }
            // It can't be opened as it is.
            View::Browsers if !cleaner.openable() => (t.rows_select, Some(moves), self.cancel()),
            View::Browsers if guard == Guard::Cover { lifted: false } => {
                let lift = self.does(Command::LiftCover, t.to_lift);
                let keys = [Some(moves), lift].into_iter().flatten().collect::<Vec<_>>();
                (t.rows_select, Some(keys.join(DOT)), self.cancel())
            }
            View::Browsers if guard != Guard::Open => {
                // The usual keys only select.
                let as_is = self.does(Command::OpenAsIs, t.to_open);
                let end = match guard {
                    Guard::Cover { .. } => {
                        format!("{}{}{}", self.fixed(Command::Cancel), t.colon, t.to_shut)
                    }
                    _ => self.cancel(),
                };
                (t.rows_select, as_is, end)
            }
            View::Browsers => (t.rows_open, Some(format!("{moves}, {open}")), self.cancel()),
            View::CleanUps => {
                let cancel = self.fixed(Command::Cancel);
                let back = format!("{open}{}{cancel}{}{}", t.or, t.colon, t.to_go_back);
                (t.rows_tick, Some(moves), back)
            }
        };
        let all = [Some(rows.to_string()), keys, copy, Some(end)];
        all.into_iter().flatten().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{ALL, EN};

    #[test]
    fn the_hint_offers_to_open_only_when_the_keys_do() {
        let cleaner = |l: &str| Cleaner::new(vec![l.into()]);
        let keys = Keys::default();
        let says = Says { keys: &keys, t: &EN };
        let hint = |view, cleaner: &Cleaner| {
            let guard = if cleaner.needs_confirming() {
                Guard::Confirm
            } else {
                Guard::Open
            };
            says.hint(view, cleaner, guard, None).join(DOT)
        };
        let sound = cleaner("https://example.org/");
        assert_eq!(
            says.hint(
                View::Browsers,
                &sound,
                Guard::Open,
                says.does(Command::Copy, EN.to_copy)
            )
            .join(DOT),
            "1–9 / letter: open  ·  Up/Down, Enter  ·  Ctrl+C: copy link  ·  Esc: cancel"
        );
        let covered = |lifted| {
            says.hint(View::Browsers, &sound, Guard::Cover { lifted }, None)
                .join(DOT)
        };
        assert_eq!(
            covered(false),
            "1–9 / letter: select  ·  Up/Down  ·  F8: lift the safety cover  ·  Esc: cancel"
        );
        assert_eq!(
            covered(true),
            "1–9 / letter: select  ·  Ctrl+Enter: open  ·  Esc: shut the safety cover"
        );
        let bad = cleaner("https://example.org/\u{1}a");
        let confirm = hint(View::Browsers, &bad);
        assert!(confirm.contains("letter: select") && confirm.contains("Ctrl+Enter: open"));
        assert!(!confirm.contains(", Enter"));
        let mut none = cleaner("example.org");
        assert!(hint(View::Browsers, &none).starts_with("1–9 / letter: open"));
        none.toggle();
        assert!(!hint(View::Browsers, &none).contains("open"));
        assert!(hint(View::CleanUps, &bad).ends_with("back"));
    }

    /// With every key taken away that can be, nothing names one or leaves a
    /// gap for it.
    #[test]
    fn what_it_says_follows_the_keys() {
        let keys = |toml: &str| {
            let mut errs = vec![];
            let table = toml.parse::<toml::Table>().unwrap();
            let k = Keys::from_config(&toml::Value::Table(table), &Default::default(), &mut errs);
            assert!(errs.is_empty(), "{errs:?}");
            k
        };
        let all = |k: &Keys| {
            let says = Says { keys: k, t: &EN };
            let bad = Cleaner::new(vec!["https://example.org/\u{1}a".into()]);
            [
                says.hint(
                    View::Browsers,
                    &bad,
                    Guard::Confirm,
                    says.does(Command::Copy, EN.to_copy),
                )
                .join(DOT),
                says.cover_shut(),
                says.label(EN.clean_up, Command::CleanUp),
                says.note(Note::NotCopied),
                says.not_opened(),
                says.not_openable(),
                says.nothing(),
            ]
        };
        let none = keys("copy = []\nclean_up = []\nopen_as_is = []\nlift_cover = []\nread_clipboard = []");
        assert_eq!(
            all(&none),
            [
                "1–9 / letter: select  ·  Esc: cancel",
                "Not opened: first lift the safety cover, with the button.",
                "Clean up",
                "Not copied: the desktop refused.",
                "Not opened yet: clean it up, or use the button to open it as it is.",
                "Not opened: it needs https:// in front.",
                "Nothing to open. Copy a link, then start this again.",
            ]
        );
        let other = keys(
            "copy = 'ctrl+y'\nclean_up = 'f2'\nopen_as_is = 'alt+o'\nlift_cover = 'f7'\nread_clipboard = 'f5'\ncancel = 'q'",
        );
        assert_eq!(
            all(&other),
            [
                "1–9 / letter: select  ·  Alt+O: open  ·  Ctrl+Y: copy link  ·  Q: cancel",
                "Not opened: first lift the safety cover (F7).",
                "Clean up (F2)",
                "Not copied: the desktop refused. Try Ctrl+Y again.",
                "Not opened yet: clean it up, or press Alt+O to open it as it is.",
                "Not opened: it needs https:// in front (F2).",
                "Nothing to open yet. Copy a link, come back here and press F5.",
            ]
        );
    }

    /// Key names follow the language; names in the config don't.
    #[test]
    fn every_language_names_the_keys_its_own_way() {
        let keys = Keys::default();
        let label = |code: &str| {
            let t = ALL.into_iter().find(|t| t.code == code).unwrap();
            Says { keys: &keys, t }.label(t.open_as_is, Command::OpenAsIs)
        };
        assert_eq!(label("de"), "Unverändert öffnen (Strg+Eingabe)");
        assert_eq!(label("ja"), "そのまま開く (Ctrl+Enter)");
        let fr = ALL.into_iter().find(|t| t.code == "fr").unwrap();
        let says = Says { keys: &keys, t: fr };
        assert_eq!(
            says.hint(View::CleanUps, &Cleaner::new(vec![]), Guard::Open, None)
                .join(DOT),
            "1–9 ou Espace\u{a0}: cocher  ·  Haut/Bas  ·  Entrée ou Échap\u{a0}: retour"
        );
    }
}
