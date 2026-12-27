//! From what FLTK says about a key press to what the config calls it.

use fltk::enums::{Key, Shortcut};

use crate::keys::{Base, Chord};
use crate::lang::KeyName;

/// A key going down.
pub struct Press<'a> {
    pub key: Key,
    pub mods: Shortcut,
    /// What it types.
    pub text: &'a str,
    /// The letter in its place on a US keyboard, if that's known.
    pub us: Option<char>,
}

impl Press<'_> {
    pub fn holds(&self, m: Shortcut) -> bool {
        self.mods.contains(m)
    }

    /// The key by its own name, with what's held. The Super key is the
    /// desktop's.
    pub fn chord(&self) -> Option<Chord> {
        self.with(base(self.key)?)
    }

    /// The key by its place on a US keyboard, for one that types something
    /// other than ASCII: Ctrl+C is where it always is on a Russian keyboard.
    /// Not for the rest: on a Dvorak keyboard B is a B, wherever it is.
    pub fn chord_by_place(&self) -> Option<Chord> {
        self.with(Base::Letter(self.letter_by_place()?))
    }

    pub fn letter_by_place(&self) -> Option<char> {
        // Keys that don't type have codes from 0xfe00 to 0xffff.
        let types = !matches!(self.key.bits(), 0..=0x7f | 0xfe00..=0xffff);
        self.us.filter(|_| types)
    }

    /// The number on a number key that needs Shift for it, as on a French
    /// keyboard. FLTK gives those keys their numbers whatever they type.
    pub fn number_by_place(&self) -> Option<usize> {
        let types = |c: char| !c.is_ascii_alphanumeric() && !c.is_whitespace() && !c.is_control();
        let n = self.key.bits() - i32::from(b'0');
        ((1..=9).contains(&n) && !self.holds(Shortcut::Shift) && self.text.chars().all(types))
            .then_some(n as usize)
    }

    fn with(&self, base: Base) -> Option<Chord> {
        (!self.holds(Shortcut::Meta)).then_some(Chord {
            ctrl: self.holds(Shortcut::Ctrl),
            alt: self.holds(Shortcut::Alt),
            shift: self.holds(Shortcut::Shift),
            base,
        })
    }
}

fn base(key: Key) -> Option<Base> {
    Some(match key {
        Key::Enter | Key::KPEnter => Base::Named(KeyName::Enter),
        Key::Insert => Base::Named(KeyName::Insert),
        Key::Delete => Base::Named(KeyName::Delete),
        Key::BackSpace => Base::Named(KeyName::Backspace),
        Key::Left => Base::Named(KeyName::Left),
        Key::Right => Base::Named(KeyName::Right),
        _ => {
            let f = key.bits() - Key::F1.bits();
            if (0..12).contains(&f) {
                return Some(Base::F(f as u8 + 1));
            }
            let c = char::from(u8::try_from(key.bits()).ok()?);
            Base::Letter(Some(c).filter(char::is_ascii_lowercase)?)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: i32, mods: Shortcut, text: &str, us: Option<char>) -> Press<'_> {
        Press {
            key: Key::from_i32(key),
            mods,
            text,
            us,
        }
    }

    #[test]
    fn a_place_counts_only_where_the_key_types_no_ascii() {
        // Cyrillic es; the C key.
        let p = press(0x6d3, Shortcut::Ctrl, "", Some('c'));
        assert_eq!(p.chord(), None);
        assert_eq!(
            p.chord_by_place().map(|c| (c.ctrl, c.base)),
            Some((true, Base::Letter('c')))
        );
        // Dvorak's J, and Escape from a keyboard with odd key codes.
        assert_eq!(
            press('j' as i32, Shortcut::None, "j", Some('c')).letter_by_place(),
            None
        );
        assert_eq!(
            press(0xff1b, Shortcut::None, "\x1b", Some('q')).letter_by_place(),
            None
        );
    }

    #[test]
    fn number_keys_that_type_something_else() {
        let n = |text, mods| press('2' as i32, mods, text, None).number_by_place();
        assert_eq!(n("é", Shortcut::None), Some(2));
        // Shift+2 on a US keyboard, and a virtual keyboard's idea of W.
        assert_eq!(n("@", Shortcut::Shift), None);
        assert_eq!(n("w", Shortcut::None), None);
        assert_eq!(
            press('0' as i32, Shortcut::None, "à", None).number_by_place(),
            None
        );
    }

    #[test]
    fn named_keys() {
        let named = |k: Key| press(k.bits(), Shortcut::None, "", None).chord().map(|c| c.base);
        assert_eq!(named(Key::F1), Some(Base::F(1)));
        assert_eq!(named(Key::F12), Some(Base::F(12)));
        assert_eq!(named(Key::KPEnter), Some(Base::Named(KeyName::Enter)));
        assert_eq!(named(Key::Home), None);
        assert_eq!(press('c' as i32, Shortcut::Meta, "c", None).chord(), None);
    }
}
