//! What a player does to a note after pressing it: bending it, pressing harder,
//! sliding along the key. MIDI says it per channel and an MPE keyboard gives
//! every note a channel of its own; a plugin that takes no raw MIDI wants it
//! said per note, in semitones and 0..1.

use super::{
    MidiBytes, CHANNEL_PRESSURE, CONTROL_CHANGE, MPE_CONFIGURATION, NOTE_ON, PITCH_BEND, TIMBRE,
};

/// Most expression changes one block hands a plugin; past it only notes go in.
pub const MAX_EXPRESSIONS_PER_BLOCK: usize = 512;

const DATA_ENTRY: u8 = 6;
const NRPN_LSB: u8 = 98;
const NRPN_MSB: u8 = 99;
const RPN_LSB: u8 = 100;
const RPN_MSB: u8 = 101;
const NO_RPN: [u8; 2] = [127, 127];
const BEND_RANGE: [u8; 2] = [0, 0];

const DEFAULT_BEND: f32 = 2.0;
const MPE_NOTE_BEND: f32 = 48.0;
const TIMBRE_REST: u8 = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Expression {
    /// Semitones away from the key.
    Tuning(f64),
    /// 0..1.
    Pressure(f64),
    /// 0..1, at rest in the middle.
    Brightness(f64),
}

/// Follows the channels of one MIDI stream. RT-safe.
pub struct ExpressionTracker {
    /// The registered parameter each channel's data entry sets.
    rpn: [[u8; 2]; 16],
    /// Semitones a full bend moves.
    range: [f32; 16],
    /// -1..1.
    bend: [f32; 16],
    pressure: [u8; 16],
    timbre: [u8; 16],
    /// Note channels of the MPE zone led by channel 1, and by channel 16.
    lower: u8,
    upper: u8,
}

impl Default for ExpressionTracker {
    fn default() -> Self {
        Self {
            rpn: [NO_RPN; 16],
            range: [DEFAULT_BEND; 16],
            bend: [0.0; 16],
            pressure: [0; 16],
            timbre: [TIMBRE_REST; 16],
            lower: 0,
            upper: 0,
        }
    }
}

impl ExpressionTracker {
    /// Follows one message and reports, per channel, what it changed for the
    /// notes sounding there.
    pub fn read(&mut self, [status, a, b]: MidiBytes, mut emit: impl FnMut(u8, Expression)) {
        let channel = status & 0x0F;
        let ch = channel as usize;
        match status & 0xF0 {
            PITCH_BEND => {
                let raw = (((b as u16) << 7) | a as u16) as f32;
                self.bend[ch] = (raw - 8192.0) / 8192.0;
                self.each_reached(channel, |c| emit(c, self.tuning(c)));
            }
            CHANNEL_PRESSURE => {
                self.pressure[ch] = a;
                self.each_reached(channel, |c| emit(c, self.press(c)));
            }
            CONTROL_CHANGE => match a {
                // Without MPE this controller is a filter knob, not a finger.
                TIMBRE if self.manager(channel).is_some() => {
                    self.timbre[ch] = b;
                    emit(channel, self.brightness(channel));
                }
                RPN_MSB => self.rpn[ch][0] = b,
                RPN_LSB => self.rpn[ch][1] = b,
                NRPN_MSB | NRPN_LSB => self.rpn[ch] = NO_RPN,
                DATA_ENTRY => self.set_rpn(channel, b),
                _ => {}
            },
            _ => {}
        }
    }

    /// How a note starts on `channel`: an MPE keyboard sends the finger's
    /// position before the note itself. Only what is away from rest.
    pub fn at_note_on(&self, channel: u8, mut emit: impl FnMut(Expression)) {
        let resting = [
            Expression::Tuning(0.0),
            Expression::Pressure(0.0),
            Expression::Brightness(TIMBRE_REST as f64 / 127.0),
        ];
        let now = [
            self.tuning(channel),
            self.press(channel),
            self.brightness(channel),
        ];
        for (now, rest) in now.into_iter().zip(resting) {
            if now != rest {
                emit(now);
            }
        }
    }

    fn set_rpn(&mut self, channel: u8, value: u8) {
        let ch = channel as usize;
        match self.rpn[ch] {
            BEND_RANGE => match self.manager(channel) {
                // One note channel's range stands for the whole zone's.
                Some(manager) => {
                    for c in 0..16 {
                        if self.manager(c) == Some(manager) {
                            self.range[c as usize] = value as f32;
                        }
                    }
                }
                None => self.range[ch] = value as f32,
            },
            MPE_CONFIGURATION if channel == 0 || channel == 15 => {
                let members = value.min(15);
                // The zones share 14 channels; the newer one takes what it needs.
                let left = 14u8.saturating_sub(members);
                if channel == 0 {
                    (self.lower, self.upper) = (members, self.upper.min(left));
                } else {
                    (self.lower, self.upper) = (self.lower.min(left), members);
                }
                for c in 0..16 {
                    self.range[c as usize] = match self.manager(c) {
                        Some(_) => MPE_NOTE_BEND,
                        None => DEFAULT_BEND,
                    };
                }
            }
            _ => {}
        }
    }

    /// The channel that leads the zone `channel` is a note channel of.
    fn manager(&self, channel: u8) -> Option<u8> {
        if (1..=self.lower).contains(&channel) {
            Some(0)
        } else if channel < 15 && channel >= 15 - self.upper.min(15) {
            Some(15)
        } else {
            None
        }
    }

    /// The channels a message on `channel` is heard on: a zone's manager moves
    /// every note of the zone.
    fn each_reached(&self, channel: u8, mut f: impl FnMut(u8)) {
        f(channel);
        for c in 0..16 {
            if self.manager(c) == Some(channel) {
                f(c);
            }
        }
    }

    fn tuning(&self, channel: u8) -> Expression {
        let own = |c: u8| (self.bend[c as usize] * self.range[c as usize]) as f64;
        Expression::Tuning(own(channel) + self.manager(channel).map_or(0.0, own))
    }

    fn press(&self, channel: u8) -> Expression {
        let own = |c: u8| self.pressure[c as usize];
        let pressed = own(channel).max(self.manager(channel).map_or(0, own));
        Expression::Pressure(pressed as f64 / 127.0)
    }

    fn brightness(&self, channel: u8) -> Expression {
        Expression::Brightness(self.timbre[channel as usize] as f64 / 127.0)
    }
}

/// Whether a message starts a note.
pub fn starts_note([status, _, velocity]: MidiBytes) -> bool {
    status & 0xF0 == NOTE_ON && velocity > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::midi::mpe_configuration;

    fn read(tracker: &mut ExpressionTracker, bytes: MidiBytes) -> Vec<(u8, Expression)> {
        let mut out = Vec::new();
        tracker.read(bytes, |c, e| out.push((c, e)));
        out
    }

    fn mpe() -> ExpressionTracker {
        let mut tracker = ExpressionTracker::default();
        for bytes in mpe_configuration(true) {
            assert!(read(&mut tracker, bytes).is_empty());
        }
        tracker
    }

    #[test]
    fn a_plain_keyboard_bends_two_semitones() {
        let mut tracker = ExpressionTracker::default();
        assert_eq!(
            read(&mut tracker, [0xE0, 0, 0]),
            vec![(0, Expression::Tuning(-2.0))]
        );
        assert_eq!(
            read(&mut tracker, [0xE0, 0, 64]),
            vec![(0, Expression::Tuning(0.0))]
        );
        assert!(read(&mut tracker, [0xB0, TIMBRE, 90]).is_empty());
    }

    #[test]
    fn a_bend_range_message_is_obeyed() {
        let mut tracker = ExpressionTracker::default();
        for bytes in [[0xB3, 101, 0], [0xB3, 100, 0], [0xB3, 6, 12]] {
            read(&mut tracker, bytes);
        }
        assert_eq!(
            read(&mut tracker, [0xE3, 0, 0]),
            vec![(3, Expression::Tuning(-12.0))]
        );
    }

    #[test]
    fn mpe_moves_each_note_alone_and_the_manager_moves_all() {
        let mut tracker = mpe();
        assert_eq!(
            read(&mut tracker, [0xE2, 0, 0]),
            vec![(2, Expression::Tuning(-48.0))]
        );
        assert_eq!(
            read(&mut tracker, [0xD2, 127, 0]),
            vec![(2, Expression::Pressure(1.0))]
        );
        assert_eq!(
            read(&mut tracker, [0xB2, TIMBRE, 0]),
            vec![(2, Expression::Brightness(0.0))]
        );
        let all = read(&mut tracker, [0xE0, 0, 0]);
        assert_eq!(all.len(), 16);
        assert!(all.contains(&(2, Expression::Tuning(-50.0))));
        assert!(all.contains(&(3, Expression::Tuning(-2.0))));
    }

    #[test]
    fn a_note_starts_where_the_finger_already_is() {
        let mut tracker = mpe();
        let start = |t: &ExpressionTracker| {
            let mut out = Vec::new();
            t.at_note_on(4, |e| out.push(e));
            out
        };
        assert!(start(&tracker).is_empty());
        read(&mut tracker, [0xE4, 0, 0]);
        assert_eq!(start(&tracker), vec![Expression::Tuning(-48.0)]);
    }

    #[test]
    fn mpe_switched_off_goes_back_to_plain_channels() {
        let mut tracker = mpe();
        for bytes in mpe_configuration(false) {
            read(&mut tracker, bytes);
        }
        assert_eq!(
            read(&mut tracker, [0xE2, 0, 0]),
            vec![(2, Expression::Tuning(-2.0))]
        );
    }

    #[test]
    fn the_two_zones_do_not_overlap() {
        let mut tracker = mpe();
        for bytes in [[0xBF, 101, 0], [0xBF, 100, 6], [0xBF, 6, 5]] {
            read(&mut tracker, bytes);
        }
        assert_eq!(tracker.manager(9), Some(0));
        assert_eq!(tracker.manager(10), Some(15));
        assert_eq!(tracker.manager(14), Some(15));
        assert_eq!(tracker.manager(15), None);
    }
}
