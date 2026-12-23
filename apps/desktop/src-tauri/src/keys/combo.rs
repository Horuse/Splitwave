//! Matches a stream of keys against shortcuts such as `Command+Shift+KeyK`.

use std::collections::HashSet;

use super::{codes, mods, Key};

struct Combo {
    name: String,
    code: &'static str,
    mods: u8,
    held: bool,
}

fn parse(name: &str) -> Option<Combo> {
    let (prefix, key) = name.rsplit_once('+').unwrap_or(("", name));
    let mut bits = 0;
    for part in prefix.split('+').filter(|p| !p.is_empty()) {
        bits |= match part {
            "Command" => mods::COMMAND,
            "Control" => mods::CONTROL,
            "Alt" => mods::ALT,
            "Shift" => mods::SHIFT,
            _ => return None,
        };
    }
    Some(Combo {
        name: name.to_owned(),
        code: codes::name(|row| row.0 == key)?,
        mods: bits,
        held: false,
    })
}

#[derive(Default)]
pub struct Combos {
    combos: Vec<Combo>,
    /// Keys that are down, to tell a press from its auto-repeat.
    down: HashSet<&'static str>,
}

impl Combos {
    pub fn set<'a>(&mut self, names: impl Iterator<Item = &'a String>) -> Vec<String> {
        let mut unknown = Vec::new();
        let old = std::mem::take(&mut self.combos);
        for name in names {
            match parse(name) {
                Some(mut combo) => {
                    combo.held = old.iter().any(|o| o.name == *name && o.held);
                    self.combos.push(combo);
                }
                None => unknown.push(name.clone()),
            }
        }
        unknown
    }

    /// The shortcuts this key presses or lets go. One is let go with its key,
    /// whatever happens to the modifiers meanwhile.
    pub fn feed(&mut self, key: &Key) -> Vec<(String, bool)> {
        let fresh = if key.down {
            self.down.insert(key.code)
        } else {
            self.down.remove(key.code);
            true
        };
        if !fresh {
            return Vec::new();
        }
        self.combos
            .iter_mut()
            .filter(|c| c.code == key.code)
            .filter_map(|c| {
                let held = key.down && c.mods == key.mods;
                (c.held != held).then(|| {
                    c.held = held;
                    (c.name.clone(), held)
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combos(names: &[&str]) -> Combos {
        let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        let mut c = Combos::default();
        assert!(c.set(names.iter()).is_empty());
        c
    }

    fn key(code: &'static str, down: bool, mods: u8) -> Key {
        Key { code, down, mods }
    }

    #[test]
    fn a_letter_answers_only_without_modifiers() {
        let mut c = combos(&["KeyV", "Command+KeyV"]);
        assert_eq!(c.feed(&key("KeyV", true, 0)), [("KeyV".into(), true)]);
        assert_eq!(c.feed(&key("KeyV", false, 0)), [("KeyV".into(), false)]);
        assert_eq!(
            c.feed(&key("KeyV", true, mods::COMMAND)),
            [("Command+KeyV".into(), true)]
        );
    }

    #[test]
    fn auto_repeat_is_not_a_press() {
        let mut c = combos(&["KeyV", "Shift+KeyV"]);
        c.feed(&key("KeyV", true, 0));
        assert!(c.feed(&key("KeyV", true, 0)).is_empty());
        assert!(c.feed(&key("KeyV", true, mods::SHIFT)).is_empty());
    }

    #[test]
    fn letting_a_modifier_go_first_still_releases() {
        let mut c = combos(&["Command+Shift+KeyK"]);
        c.feed(&key("KeyK", true, mods::COMMAND | mods::SHIFT));
        assert_eq!(
            c.feed(&key("KeyK", false, 0)),
            [("Command+Shift+KeyK".into(), false)]
        );
    }

    #[test]
    fn unknown_keys_are_reported() {
        let names = ["Nope".to_string(), "Hyper+KeyA".into(), "F13".into()];
        assert_eq!(Combos::default().set(names.iter()), ["Nope", "Hyper+KeyA"]);
    }
}
