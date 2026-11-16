use std::time::{Duration, Instant};

use handy_keys::Key;

use super::keys::{Combo, DIGITS, FKEYS, LETTERS, Mods, NUMPAD, codes};

pub(super) const GRACE: Duration = Duration::from_secs(1);
pub(super) const COOLDOWN: Duration = Duration::from_secs(60);
pub(super) const TAP_WAIT: Duration = Duration::from_millis(120);

#[derive(Default)]
pub(super) struct Watchdog {
    down: Vec<u8>,
    covered: bool,
    pending: Option<Instant>,
    last_warn: Option<Instant>,
}

impl Watchdog {
    pub(super) fn heard(&mut self) {
        self.pending = None;
        self.covered = true;
    }

    pub(super) fn poll(&mut self, now: Instant, down: Vec<u8>) -> bool {
        let fresh = down.iter().any(|k| !self.down.contains(k));
        if fresh && !self.covered && self.pending.is_none() {
            self.pending = Some(now);
        }
        self.covered = false;
        self.down = down;
        let Some(since) = self.pending else {
            return false;
        };
        if now.duration_since(since) < GRACE {
            return false;
        }
        self.pending = None;
        if self
            .last_warn
            .is_some_and(|t| now.duration_since(t) < COOLDOWN)
        {
            return false;
        }
        self.last_warn = Some(now);
        true
    }
}

fn named_vk(key: Key) -> Option<u8> {
    Some(match key {
        Key::Space => 0x20,
        Key::Grave => 0xC0,
        Key::Backslash => 0xDC,
        Key::LeftBracket => 0xDB,
        Key::RightBracket => 0xDD,
        Key::Comma => 0xBC,
        Key::Equal => 0xBB,
        Key::Minus => 0xBD,
        Key::Period => 0xBE,
        Key::Quote => 0xDE,
        Key::Semicolon => 0xBA,
        Key::Slash => 0xBF,
        Key::Section => 0xE2,
        Key::Delete => 0x08,
        Key::ForwardDelete => 0x2E,
        Key::Insert => 0x2D,
        Key::Home => 0x24,
        Key::End => 0x23,
        Key::PageUp => 0x21,
        Key::PageDown => 0x22,
        Key::LeftArrow => 0x25,
        Key::UpArrow => 0x26,
        Key::RightArrow => 0x27,
        Key::DownArrow => 0x28,
        Key::Return | Key::KeypadEnter => 0x0D,
        Key::Tab => 0x09,
        Key::Escape => 0x1B,
        Key::CapsLock => 0x14,
        Key::NumLock => 0x90,
        Key::ScrollLock => 0x91,
        Key::PrintScreen => 0x2C,
        Key::Pause => 0x13,
        Key::ContextMenu => 0x5D,
        Key::KeypadMultiply => 0x6A,
        Key::KeypadPlus => 0x6B,
        Key::KeypadMinus => 0x6D,
        Key::KeypadDecimal => 0x6E,
        Key::KeypadDivide => 0x6F,
        Key::KeypadClear => 0x0C,
        Key::KeypadEquals => 0x92,
        Key::KeypadComma => 0xC2,
        Key::NextTrack => 0xB0,
        Key::PrevTrack => 0xB1,
        Key::Stop => 0xB2,
        Key::PlayPause => 0xB3,
        _ => return None,
    })
}

pub(super) fn vk_of(key: Key) -> Option<u8> {
    let at = |list: &[Key], base: u8| {
        list.iter()
            .position(|k| *k == key)
            .and_then(|i| u8::try_from(i).ok())
            .map(|i| base + i)
    };
    at(&LETTERS, 0x41)
        .or_else(|| at(&DIGITS, 0x30))
        .or_else(|| at(&NUMPAD, 0x60))
        .or_else(|| at(&FKEYS, 0x70))
        .or_else(|| named_vk(key))
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Sample {
    pub(super) down: Vec<u8>,
    pub(super) tapped: Vec<u8>,
}

impl Sample {
    pub(super) fn seen(&self) -> Vec<u8> {
        let mut all = self.down.clone();
        all.extend(self.tapped.iter().filter(|v| !self.down.contains(v)));
        all
    }
}

#[derive(Default)]
pub(super) struct Poller {
    down: Vec<Combo>,
    taps: Vec<(Combo, Instant)>,
    heard: Vec<(Key, Instant)>,
}

impl Poller {
    pub(super) fn heard(&mut self, key: Key, now: Instant) {
        self.taps.retain(|(c, _)| c.key != key);
        self.heard.retain(|(k, _)| *k != key);
        self.heard.push((key, now));
    }

    pub(super) fn feed(
        &mut self,
        bound: &[Combo],
        mods: Mods,
        sample: &Sample,
        now: Instant,
    ) -> Vec<(Combo, bool)> {
        let held: Vec<Combo> = bound
            .iter()
            .copied()
            .filter(|c| c.mods == mods && vk_of(c.key).is_some_and(|v| sample.down.contains(&v)))
            .collect();
        let mut out: Vec<(Combo, bool)> = self
            .down
            .iter()
            .filter(|c| !held.contains(c))
            .map(|c| (*c, false))
            .collect();
        out.extend(
            held.iter()
                .filter(|c| !self.down.contains(c))
                .map(|c| (*c, true)),
        );
        self.heard
            .retain(|(_, t)| now.duration_since(*t) < TAP_WAIT * 2);
        for c in bound {
            let tapped = c.mods == mods
                && !held.contains(c)
                && vk_of(c.key).is_some_and(|v| sample.tapped.contains(&v));
            if tapped
                && !self.taps.iter().any(|(x, _)| x == c)
                && !self.heard.iter().any(|(k, _)| *k == c.key)
            {
                self.taps.push((*c, now));
            }
        }
        let (ready, wait): (Vec<_>, Vec<_>) = self
            .taps
            .drain(..)
            .partition(|(_, t)| now.duration_since(*t) >= TAP_WAIT);
        self.taps = wait;
        for (c, _) in ready {
            out.push((c, true));
            out.push((c, false));
        }
        self.down = held;
        out
    }
}

#[cfg(windows)]
fn async_state(vk: u8) -> i16 {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    unsafe { GetAsyncKeyState(i32::from(vk)) }
}

#[cfg(not(windows))]
fn async_state(_vk: u8) -> i16 {
    0
}

pub(super) fn physical_mods() -> Mods {
    [
        (0x10, Mods::SHIFT),
        (0x11, Mods::CONTROL),
        (0x12, Mods::ALT),
        (0x5B, Mods::SUPER),
        (0x5C, Mods::SUPER),
    ]
    .into_iter()
    .filter(|(vk, _)| async_state(*vk) < 0)
    .fold(Mods::default(), |acc, (_, m)| acc.with(m))
}

fn polled_vks() -> Vec<u8> {
    let mut vks: Vec<u8> = codes().filter_map(|(_, k)| vk_of(k)).collect();
    vks.sort_unstable();
    vks.dedup();
    vks
}

pub(super) fn read(state: impl Fn(u8) -> i16) -> Sample {
    let mut s = Sample::default();
    for vk in polled_vks() {
        let st = state(vk);
        if st < 0 {
            s.down.push(vk);
        } else if st & 1 != 0 {
            s.tapped.push(vk);
        }
    }
    s
}

pub(super) fn physical_sample() -> Sample {
    read(async_state)
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: u8 = 0x47;

    #[test]
    fn heard_press_is_fine() {
        let mut w = Watchdog::default();
        let t = Instant::now();
        w.heard();
        assert!(!w.poll(t, vec![G]));
        assert!(!w.poll(t + GRACE * 3, vec![G]));
        assert!(!w.poll(t + GRACE * 4, vec![]));
    }

    #[test]
    fn unheard_press_warns_once_per_cooldown() {
        let mut w = Watchdog::default();
        let t = Instant::now();
        assert!(!w.poll(t, vec![G]));
        assert!(!w.poll(t + GRACE / 2, vec![]));
        assert!(w.poll(t + GRACE, vec![]));
        assert!(!w.poll(t + GRACE * 2, vec![G]));
        assert!(!w.poll(t + GRACE * 4, vec![]));
        let later = t + GRACE + COOLDOWN;
        assert!(!w.poll(later, vec![G]));
        assert!(w.poll(later + GRACE, vec![G]));
    }

    #[test]
    fn keys_already_down_do_not_count() {
        let mut w = Watchdog::default();
        let t = Instant::now();
        w.down = vec![G];
        assert!(!w.poll(t, vec![G]));
        assert!(!w.poll(t + GRACE * 5, vec![G]));
    }

    #[test]
    fn maps_virtual_keys() {
        assert_eq!(vk_of(Key::G), Some(G));
        assert_eq!(vk_of(Key::Num0), Some(0x30));
        assert_eq!(vk_of(Key::F1), Some(0x70));
        assert_eq!(vk_of(Key::F24), Some(0x87));
        assert_eq!(vk_of(Key::Keypad9), Some(0x69));
        assert_eq!(vk_of(Key::Space), Some(0x20));
        assert_eq!(vk_of(Key::Grave), Some(0xC0));
        assert_eq!(vk_of(Key::Pause), Some(0x13));
        assert_eq!(vk_of(Key::UpArrow), Some(0x26));
        assert_eq!(vk_of(Key::Delete), Some(0x08));
        assert_eq!(vk_of(Key::PlayPause), Some(0xB3));
        assert_eq!(vk_of(Key::KeypadDivide), Some(0x6F));
    }

    #[test]
    fn every_whitelisted_key_has_a_virtual_key() {
        for (name, key) in codes() {
            assert!(vk_of(key).is_some(), "{name}");
        }
    }

    #[test]
    fn sample_splits_held_and_tapped() {
        let s = read(|vk| match vk {
            G => i16::MIN,
            0x26 | 0x13 => 1,
            _ => 0,
        });
        assert_eq!(s.down, [G]);
        let mut t = s.tapped.clone();
        t.sort_unstable();
        assert_eq!(t, [0x13, 0x26]);
        assert_eq!(s.seen().len(), 3);
    }

    fn held(vks: &[u8]) -> Sample {
        Sample {
            down: vks.to_vec(),
            tapped: Vec::new(),
        }
    }

    fn tapped(vks: &[u8]) -> Sample {
        Sample {
            down: Vec::new(),
            tapped: vks.to_vec(),
        }
    }

    #[test]
    fn poller_reports_press_and_release_of_unheard_key() {
        let g = Combo {
            mods: Mods::default(),
            key: Key::G,
        };
        let p = Combo {
            mods: Mods::SHIFT.with(Mods::ALT),
            key: Key::P,
        };
        let bound = [g, p];
        let mut poll = Poller::default();
        let t = Instant::now();
        let none: &[(Combo, bool)] = &[];
        let free = Mods::default();
        assert_eq!(poll.feed(&bound, free, &held(&[]), t), none);
        assert_eq!(poll.feed(&bound, free, &held(&[G]), t), [(g, true)]);
        assert_eq!(poll.feed(&bound, free, &held(&[G]), t), none);
        assert_eq!(poll.feed(&bound, free, &held(&[]), t), [(g, false)]);
        assert_eq!(poll.feed(&bound, Mods::ALT, &held(&[G]), t), none);
        assert_eq!(
            poll.feed(&bound, Mods::SHIFT.with(Mods::ALT), &held(&[0x50]), t),
            [(p, true)]
        );
        assert_eq!(
            poll.feed(&bound, Mods::SHIFT, &held(&[0x50]), t),
            [(p, false)]
        );
    }

    const F9: u8 = 0x78;

    #[test]
    fn tapped_key_fires_press_and_release_after_wait() {
        let tap = Combo {
            mods: Mods::default(),
            key: Key::F9,
        };
        let mut poll = Poller::default();
        let t = Instant::now();
        let none: &[(Combo, bool)] = &[];
        let free = Mods::default();
        assert_eq!(poll.feed(&[tap], free, &tapped(&[F9]), t), none);
        assert_eq!(poll.feed(&[tap], free, &held(&[]), t + TAP_WAIT / 2), none);
        assert_eq!(
            poll.feed(&[tap], free, &held(&[]), t + TAP_WAIT),
            [(tap, true), (tap, false)]
        );
        assert_eq!(poll.feed(&[tap], free, &held(&[]), t + TAP_WAIT * 3), none);
        assert_eq!(poll.feed(&[tap], Mods::CONTROL, &tapped(&[F9]), t), none);
    }

    #[test]
    fn tap_heard_by_hook_is_not_repeated() {
        let tap = Combo {
            mods: Mods::default(),
            key: Key::F9,
        };
        let free = Mods::default();
        let t = Instant::now();
        let none: &[(Combo, bool)] = &[];

        let mut before = Poller::default();
        before.heard(Key::F9, t);
        assert_eq!(before.feed(&[tap], free, &tapped(&[F9]), t), none);
        assert_eq!(before.feed(&[tap], free, &held(&[]), t + TAP_WAIT), none);

        let mut after = Poller::default();
        assert_eq!(after.feed(&[tap], free, &tapped(&[F9]), t), none);
        after.heard(Key::F9, t + TAP_WAIT / 4);
        assert_eq!(after.feed(&[tap], free, &held(&[]), t + TAP_WAIT), none);
    }
}
