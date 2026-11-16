use handy_keys::{Key, KeyEvent};

use super::keys::{Combo, Mods};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Input {
    Key { key: Key, down: bool, mods: Mods },
    Mods(Mods),
}

impl Input {
    pub(super) fn from_event(e: &KeyEvent) -> Self {
        let mods = Mods::from_flags(e.modifiers);
        match e.key {
            Some(key) => Self::Key {
                key,
                down: e.is_key_down,
                mods,
            },
            None => Self::Mods(mods),
        }
    }
}

#[derive(Default)]
pub(super) struct Matcher {
    pressed: Vec<Key>,
    active: Vec<Combo>,
}

impl Matcher {
    pub(super) fn feed(&mut self, input: Input) -> Vec<(Combo, bool)> {
        match input {
            Input::Key {
                key,
                down: true,
                mods,
            } => {
                if self.pressed.contains(&key) {
                    return Vec::new();
                }
                self.pressed.push(key);
                let c = Combo { mods, key };
                self.active.push(c);
                vec![(c, true)]
            }
            Input::Key {
                key, down: false, ..
            } => {
                self.pressed.retain(|k| *k != key);
                self.release(|c| c.key == key)
            }
            Input::Mods(mods) => self.release(|c| !mods.contains(c.mods)),
        }
    }

    fn release(&mut self, gone: impl Fn(&Combo) -> bool) -> Vec<(Combo, bool)> {
        let (out, keep) = self.active.drain(..).partition(|c| gone(c));
        self.active = keep;
        out.into_iter().map(|c: Combo| (c, false)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use handy_keys::Modifiers;

    const NOTHING: &[(Combo, bool)] = &[];

    fn ctrl() -> Mods {
        Mods::CONTROL
    }

    fn press(key: Key, mods: Mods) -> Input {
        Input::Key {
            key,
            down: true,
            mods,
        }
    }

    fn lift(key: Key, mods: Mods) -> Input {
        Input::Key {
            key,
            down: false,
            mods,
        }
    }

    fn combo(mods: Mods, key: Key) -> Combo {
        Combo { mods, key }
    }

    #[test]
    fn modifiers_must_match_exactly() {
        let mut m = Matcher::default();
        let bound = combo(ctrl(), Key::J);
        let hit = m.feed(press(Key::J, ctrl().with(Mods::SHIFT)));
        assert_ne!(hit[0].0, bound);
        m.feed(lift(Key::J, ctrl().with(Mods::SHIFT)));
        assert_ne!(m.feed(press(Key::J, Mods::default()))[0].0, bound);
        m.feed(lift(Key::J, Mods::default()));
        assert_eq!(m.feed(press(Key::J, ctrl())), [(bound, true)]);
    }

    #[test]
    fn left_and_right_modifiers_are_equal() {
        let left = KeyEvent {
            modifiers: Modifiers::CTRL_LEFT,
            key: Some(Key::J),
            is_key_down: true,
            changed_modifier: None,
        };
        let right = KeyEvent {
            modifiers: Modifiers::CTRL_RIGHT,
            ..left
        };
        assert_eq!(Input::from_event(&left), Input::from_event(&right));
        assert_eq!(Input::from_event(&left), press(Key::J, ctrl()),);
    }

    #[test]
    fn autorepeat_fires_once() {
        let mut m = Matcher::default();
        let c = combo(Mods::default(), Key::F9);
        assert_eq!(m.feed(press(Key::F9, Mods::default())), [(c, true)]);
        for _ in 0..30 {
            assert_eq!(m.feed(press(Key::F9, Mods::default())), NOTHING);
        }
        assert_eq!(m.feed(lift(Key::F9, Mods::default())), [(c, false)]);
        assert_eq!(m.feed(lift(Key::F9, Mods::default())), NOTHING);
        assert_eq!(m.feed(press(Key::F9, Mods::default())), [(c, true)]);
    }

    #[test]
    fn releasing_any_modifier_releases() {
        let mut m = Matcher::default();
        let both = ctrl().with(Mods::ALT);
        let c = combo(both, Key::K);
        m.feed(press(Key::K, both));
        assert_eq!(m.feed(Input::Mods(both.with(Mods::SHIFT))), NOTHING);
        assert_eq!(m.feed(Input::Mods(ctrl())), [(c, false)]);
        assert_eq!(m.feed(press(Key::K, ctrl())), NOTHING);
        assert_eq!(m.feed(lift(Key::K, ctrl())), NOTHING);
        assert_eq!(
            m.feed(press(Key::K, ctrl())),
            [(combo(ctrl(), Key::K), true)]
        );
    }

    #[test]
    fn releasing_main_key_releases() {
        let mut m = Matcher::default();
        let c = combo(ctrl(), Key::M);
        m.feed(press(Key::M, ctrl()));
        assert_eq!(m.feed(lift(Key::M, ctrl())), [(c, false)]);
        assert_eq!(m.feed(Input::Mods(Mods::default())), NOTHING);
    }

    #[test]
    fn single_key_after_modifier_chord_fires_bare() {
        let mut m = Matcher::default();
        let chord = Mods::SHIFT.with(Mods::ALT);
        m.feed(Input::Mods(Mods::SHIFT));
        m.feed(Input::Mods(chord));
        m.feed(press(Key::P, chord));
        m.feed(lift(Key::P, chord));
        m.feed(Input::Mods(Mods::SHIFT));
        m.feed(Input::Mods(Mods::default()));
        let g = combo(Mods::default(), Key::G);
        assert_eq!(m.feed(press(Key::G, Mods::default())), [(g, true)]);
        assert_eq!(m.feed(lift(Key::G, Mods::default())), [(g, false)]);
    }

    #[test]
    fn overlapping_keys_release_independently() {
        let mut m = Matcher::default();
        let a = combo(Mods::default(), Key::A);
        let b = combo(Mods::default(), Key::B);
        m.feed(press(Key::A, Mods::default()));
        m.feed(press(Key::B, Mods::default()));
        assert_eq!(m.feed(lift(Key::A, Mods::default())), [(a, false)]);
        assert_eq!(m.feed(lift(Key::B, Mods::default())), [(b, false)]);
    }
}
