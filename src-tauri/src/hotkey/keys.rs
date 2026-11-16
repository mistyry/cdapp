use std::fmt;

use handy_keys::{Key, Modifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(super) struct Mods(u8);

impl Mods {
    pub(super) const SHIFT: Self = Self(1);
    pub(super) const CONTROL: Self = Self(2);
    pub(super) const ALT: Self = Self(4);
    pub(super) const SUPER: Self = Self(8);

    pub(super) const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(super) const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub(super) fn from_flags(m: Modifiers) -> Self {
        [
            (Modifiers::SHIFT, Self::SHIFT),
            (Modifiers::CTRL, Self::CONTROL),
            (Modifiers::OPT, Self::ALT),
            (Modifiers::CMD, Self::SUPER),
        ]
        .into_iter()
        .filter(|(f, _)| m.intersects(*f))
        .fold(Self::default(), |acc, (_, x)| acc.with(x))
    }
}

const MOD_NAMES: [(Mods, &str); 4] = [
    (Mods::SHIFT, "shift"),
    (Mods::CONTROL, "control"),
    (Mods::ALT, "alt"),
    (Mods::SUPER, "super"),
];

impl fmt::Display for Mods {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = MOD_NAMES
            .iter()
            .filter(|(m, _)| self.contains(*m))
            .map(|(_, n)| *n)
            .collect();
        if names.is_empty() {
            f.write_str("无")
        } else {
            f.write_str(&names.join("+"))
        }
    }
}

fn modifier(token: &str) -> Option<Mods> {
    match token.to_ascii_lowercase().as_str() {
        "shift" => Some(Mods::SHIFT),
        "control" | "ctrl" => Some(Mods::CONTROL),
        "alt" | "option" => Some(Mods::ALT),
        "super" | "cmd" | "command" | "meta" | "win" => Some(Mods::SUPER),
        _ => None,
    }
}

pub(super) const LETTERS: [Key; 26] = [
    Key::A,
    Key::B,
    Key::C,
    Key::D,
    Key::E,
    Key::F,
    Key::G,
    Key::H,
    Key::I,
    Key::J,
    Key::K,
    Key::L,
    Key::M,
    Key::N,
    Key::O,
    Key::P,
    Key::Q,
    Key::R,
    Key::S,
    Key::T,
    Key::U,
    Key::V,
    Key::W,
    Key::X,
    Key::Y,
    Key::Z,
];

pub(super) const DIGITS: [Key; 10] = [
    Key::Num0,
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

pub(super) const NUMPAD: [Key; 10] = [
    Key::Keypad0,
    Key::Keypad1,
    Key::Keypad2,
    Key::Keypad3,
    Key::Keypad4,
    Key::Keypad5,
    Key::Keypad6,
    Key::Keypad7,
    Key::Keypad8,
    Key::Keypad9,
];

pub(super) const FKEYS: [Key; 24] = [
    Key::F1,
    Key::F2,
    Key::F3,
    Key::F4,
    Key::F5,
    Key::F6,
    Key::F7,
    Key::F8,
    Key::F9,
    Key::F10,
    Key::F11,
    Key::F12,
    Key::F13,
    Key::F14,
    Key::F15,
    Key::F16,
    Key::F17,
    Key::F18,
    Key::F19,
    Key::F20,
    Key::F21,
    Key::F22,
    Key::F23,
    Key::F24,
];

const NAMED: [(&str, Key); 46] = [
    ("Backquote", Key::Grave),
    ("Backslash", Key::Backslash),
    ("BracketLeft", Key::LeftBracket),
    ("BracketRight", Key::RightBracket),
    ("Comma", Key::Comma),
    ("Equal", Key::Equal),
    ("Minus", Key::Minus),
    ("Period", Key::Period),
    ("Quote", Key::Quote),
    ("Semicolon", Key::Semicolon),
    ("Slash", Key::Slash),
    ("IntlBackslash", Key::Section),
    ("Backspace", Key::Delete),
    ("Delete", Key::ForwardDelete),
    ("Insert", Key::Insert),
    ("Home", Key::Home),
    ("End", Key::End),
    ("PageUp", Key::PageUp),
    ("PageDown", Key::PageDown),
    ("ArrowUp", Key::UpArrow),
    ("ArrowDown", Key::DownArrow),
    ("ArrowLeft", Key::LeftArrow),
    ("ArrowRight", Key::RightArrow),
    ("Enter", Key::Return),
    ("Space", Key::Space),
    ("Tab", Key::Tab),
    ("Escape", Key::Escape),
    ("CapsLock", Key::CapsLock),
    ("NumLock", Key::NumLock),
    ("ScrollLock", Key::ScrollLock),
    ("PrintScreen", Key::PrintScreen),
    ("Pause", Key::Pause),
    ("ContextMenu", Key::ContextMenu),
    ("NumpadAdd", Key::KeypadPlus),
    ("NumpadSubtract", Key::KeypadMinus),
    ("NumpadMultiply", Key::KeypadMultiply),
    ("NumpadDivide", Key::KeypadDivide),
    ("NumpadDecimal", Key::KeypadDecimal),
    ("NumpadEnter", Key::KeypadEnter),
    ("MediaPlayPause", Key::PlayPause),
    ("MediaStop", Key::Stop),
    ("MediaTrackNext", Key::NextTrack),
    ("MediaTrackPrevious", Key::PrevTrack),
    ("NumpadClear", Key::KeypadClear),
    ("NumpadEqual", Key::KeypadEquals),
    ("NumpadComma", Key::KeypadComma),
];

pub(super) fn codes() -> impl Iterator<Item = (String, Key)> {
    let letters = LETTERS
        .iter()
        .zip('A'..='Z')
        .map(|(k, c)| (format!("Key{c}"), *k));
    let digits = DIGITS
        .iter()
        .enumerate()
        .map(|(i, k)| (format!("Digit{i}"), *k));
    let numpad = NUMPAD
        .iter()
        .enumerate()
        .map(|(i, k)| (format!("Numpad{i}"), *k));
    let fkeys = FKEYS
        .iter()
        .enumerate()
        .map(|(i, k)| (format!("F{}", i + 1), *k));
    let named = NAMED.iter().map(|(n, k)| ((*n).to_owned(), *k));
    letters
        .chain(digits)
        .chain(numpad)
        .chain(fkeys)
        .chain(named)
}

fn key(token: &str) -> Option<Key> {
    let mut chars = token.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        let c = c.to_ascii_uppercase();
        if c.is_ascii_uppercase() {
            return Some(LETTERS[(c as u8 - b'A') as usize]);
        }
        if c.is_ascii_digit() {
            return Some(DIGITS[(c as u8 - b'0') as usize]);
        }
    }
    codes()
        .find(|(n, _)| n.eq_ignore_ascii_case(token))
        .map(|(_, k)| k)
}

fn code(k: Key) -> Option<String> {
    codes().find(|(_, x)| *x == k).map(|(n, _)| n)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Combo {
    pub(super) mods: Mods,
    pub(super) key: Key,
}

impl Combo {
    pub(super) fn parse(keys: &str) -> Option<Self> {
        let mut tokens: Vec<&str> = keys.split('+').map(str::trim).collect();
        let last = tokens.pop()?;
        let key = key(last)?;
        let mut mods = Mods::default();
        for t in tokens {
            mods = mods.with(modifier(t)?);
        }
        code(key)?;
        Some(Self { mods, key })
    }
}

impl fmt::Display for Combo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (m, name) in MOD_NAMES {
            if self.mods.contains(m) {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&code(self.key).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_frontend_whitelist() {
        let src = include_str!("../../../src/stores/hotkey.ts");
        let start = src.find("const NAMED_KEYS = new Set([").unwrap();
        let body = &src[start..start + src[start..].find("]);").unwrap()];
        let front: Vec<&str> = body.split('"').skip(1).step_by(2).collect();
        let back: Vec<&str> = NAMED.iter().map(|(n, _)| *n).collect();
        let mut f = front.clone();
        let mut b = back.clone();
        f.sort_unstable();
        b.sort_unstable();
        assert_eq!(f, b);
    }

    #[test]
    fn codes_are_unique() {
        let all: Vec<_> = codes().collect();
        for (i, (n, k)) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|(m, x)| m != n && x != k), "{n}");
        }
        assert_eq!(all.len(), 26 + 10 + 10 + 24 + NAMED.len());
    }

    #[test]
    fn mods_display_lists_names() {
        assert_eq!(Mods::default().to_string(), "无");
        assert_eq!(Mods::ALT.with(Mods::SHIFT).to_string(), "shift+alt");
    }

    #[test]
    fn maps_flags_ignoring_side() {
        let m = Mods::from_flags(Modifiers::CTRL_RIGHT | Modifiers::SHIFT_LEFT);
        assert_eq!(m, Mods::CONTROL.with(Mods::SHIFT));
        assert_eq!(Mods::from_flags(Modifiers::FN), Mods::default());
        assert_eq!(
            Mods::from_flags(Modifiers::CMD_RIGHT | Modifiers::OPT_LEFT),
            Mods::SUPER.with(Mods::ALT)
        );
    }
}
