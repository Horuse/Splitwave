//! Finds keys whose release never came: the system hides the keyboard from
//! other apps in a password field or on the lock screen.

use std::collections::BTreeMap;

struct Held {
    virtual_key: u16,
    /// The system agreed that the key is down. A key another program holds
    /// back never counts as down there, so its absence proves nothing.
    confirmed: bool,
}

#[derive(Default)]
pub struct HeldKeys(BTreeMap<u16, Held>);

impl HeldKeys {
    /// `virtual_key` is what the system's key state is asked for.
    pub fn press(&mut self, key: u16, virtual_key: u16) {
        self.0
            .entry(key)
            .and_modify(|held| held.virtual_key = virtual_key)
            .or_insert(Held {
                virtual_key,
                confirmed: false,
            });
    }

    pub fn release(&mut self, key: u16) {
        self.0.remove(&key);
    }

    /// Takes every key held so far as confirmed.
    #[cfg(target_os = "macos")]
    pub fn confirm(&mut self) {
        self.0.values_mut().for_each(|held| held.confirmed = true);
    }

    /// Forgets and returns the keys that are no longer down.
    pub fn take_missed(&mut self, is_down: impl Fn(u16) -> bool) -> Vec<u16> {
        let mut missed = Vec::new();
        self.0.retain(|key, held| {
            if is_down(held.virtual_key) {
                held.confirmed = true;
            } else if held.confirmed {
                missed.push(*key);
                return false;
            }
            true
        });
        missed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_let_go_unseen_is_missed_once() {
        let mut held = HeldKeys::default();
        held.press(1, 10);
        assert!(held.take_missed(|k| k == 10).is_empty());
        assert_eq!(held.take_missed(|_| false), [1]);
        assert!(held.take_missed(|_| false).is_empty());
    }

    #[test]
    fn a_key_never_seen_down_stays_held() {
        let mut held = HeldKeys::default();
        held.press(1, 10);
        assert!(held.take_missed(|_| false).is_empty());
        held.press(1, 10);
        assert!(held.take_missed(|_| false).is_empty());
    }

    #[test]
    fn auto_repeat_keeps_the_confirmation() {
        let mut held = HeldKeys::default();
        held.press(1, 10);
        held.take_missed(|_| true);
        held.press(1, 10);
        assert_eq!(held.take_missed(|_| false), [1]);
    }

    #[test]
    fn a_released_key_is_not_missed() {
        let mut held = HeldKeys::default();
        held.press(1, 10);
        held.take_missed(|_| true);
        held.release(1);
        assert!(held.take_missed(|_| false).is_empty());
    }
}
