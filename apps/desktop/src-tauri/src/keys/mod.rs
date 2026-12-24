//! Global shortcuts that leave the keyboard alone: every key still reaches the
//! app in front, this only watches them go by.

mod codes;
mod combo;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod held;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "windows")]
use windows as platform;

use std::sync::{Arc, Mutex, PoisonError};

use combo::Combos;

/// Modifiers held with a key, as bits.
pub(self) mod mods {
    pub const COMMAND: u8 = 1;
    pub const CONTROL: u8 = 2;
    pub const ALT: u8 = 4;
    pub const SHIFT: u8 = 8;
}

/// A key other than a modifier went down or up.
pub(self) struct Key {
    code: &'static str,
    down: bool,
    mods: u8,
}

/// Reports the shortcuts it was given until dropped.
pub struct Watcher {
    combos: Arc<Mutex<Combos>>,
    _listener: platform::Listener,
}

impl Watcher {
    /// `on_combo` gets the shortcut as written and whether it is held. The
    /// error is for the user: it says what to allow and where.
    pub fn start(on_combo: impl Fn(&str, bool) + Send + 'static) -> Result<Self, String> {
        let combos = Arc::new(Mutex::new(Combos::default()));
        let shared = combos.clone();
        let _listener = platform::Listener::start(move |key| {
            let mut combos = shared.lock().unwrap_or_else(PoisonError::into_inner);
            for (name, held) in combos.feed(&key) {
                on_combo(&name, held);
            }
        })?;
        Ok(Self { combos, _listener })
    }

    /// Replaces the shortcuts to report. Returns the ones that name no key.
    pub fn watch<'a>(&self, names: impl Iterator<Item = &'a String>) -> Vec<String> {
        self.combos
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set(names)
    }
}
