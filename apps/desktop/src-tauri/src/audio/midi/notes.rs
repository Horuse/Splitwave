//! Which notes a stream of MIDI messages has left sounding, so whoever cuts
//! that stream off can end them.

use super::{MidiBytes, CONTROL_CHANGE, NOTE_OFF, NOTE_ON, SUSTAIN_PEDAL};

const CHANNELS: usize = 16;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeldNotes {
    notes: [u128; CHANNELS],
    /// Channels whose sustain pedal is down.
    pedals: u16,
}

impl HeldNotes {
    pub fn track(&mut self, [status, number, value]: MidiBytes) {
        let ch = (status & 0x0F) as usize;
        let note = 1u128 << (number & 0x7F);
        match status & 0xF0 {
            NOTE_ON if value > 0 => self.notes[ch] |= note,
            NOTE_ON | NOTE_OFF => self.notes[ch] &= !note,
            CONTROL_CHANGE if number == SUSTAIN_PEDAL => {
                if value >= 64 {
                    self.pedals |= 1 << ch;
                } else {
                    self.pedals &= !(1 << ch);
                }
            }
            _ => {}
        }
    }

    /// Takes one thing still held and returns the message that ends it; `None`
    /// once nothing is.
    pub fn release_next(&mut self) -> Option<MidiBytes> {
        if self.pedals != 0 {
            let ch = self.pedals.trailing_zeros() as u8;
            self.pedals &= self.pedals - 1;
            return Some([CONTROL_CHANGE | ch, SUSTAIN_PEDAL, 0]);
        }
        let ch = self.notes.iter().position(|n| *n != 0)?;
        let number = self.notes[ch].trailing_zeros() as u8;
        self.notes[ch] &= self.notes[ch] - 1;
        Some([NOTE_OFF | ch as u8, number, 0])
    }

    /// The keys held on `channel`.
    pub fn keys(&self, channel: u8) -> impl Iterator<Item = u8> {
        let mut left = self.notes[(channel & 0x0F) as usize];
        std::iter::from_fn(move || {
            (left != 0).then(|| {
                let key = left.trailing_zeros() as u8;
                left &= left - 1;
                key
            })
        })
    }

    /// Whether what `release` ends is held here too.
    pub fn holds(&self, [status, number, _]: MidiBytes) -> bool {
        let ch = (status & 0x0F) as usize;
        if status & 0xF0 == CONTROL_CHANGE {
            self.pedals & (1 << ch) != 0
        } else {
            self.notes[ch] & (1u128 << (number & 0x7F)) != 0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_exactly_what_is_held() {
        let mut held = HeldNotes::default();
        held.track([0x90, 60, 100]);
        held.track([0x90, 64, 100]);
        held.track([0x9F, 127, 1]);
        held.track([0x80, 60, 0]);
        held.track([0xB2, SUSTAIN_PEDAL, 127]);
        let ended: Vec<_> = std::iter::from_fn(|| held.release_next()).collect();
        assert_eq!(
            ended,
            vec![[0xB2, SUSTAIN_PEDAL, 0], [0x80, 64, 0], [0x8F, 127, 0]]
        );
        assert_eq!(held, HeldNotes::default());
    }

    #[test]
    fn a_silent_note_on_is_a_release() {
        let mut held = HeldNotes::default();
        held.track([0x90, 60, 100]);
        held.track([0x90, 60, 0]);
        assert_eq!(held.release_next(), None);
    }
}
