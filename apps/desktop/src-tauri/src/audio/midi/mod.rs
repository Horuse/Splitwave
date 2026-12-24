//! MIDI on its way to plugins. Device callbacks hand raw messages to the
//! router, the router copies each one into the queue of every plugin a cable
//! leads to, and the plugin's RT node reads its queue once per block. Neither
//! the webview nor the control layer is on this path.

pub mod expression;
pub mod notes;
pub mod queue;
pub mod router;

pub use queue::{BlockEvent, MidiQueue, MidiReader, MAX_MIDI_PER_BLOCK};

/// A channel message as it arrived; two-byte messages leave the last byte 0.
pub type MidiBytes = [u8; 3];

pub const NOTE_OFF: u8 = 0x80;
pub const NOTE_ON: u8 = 0x90;
pub const POLY_PRESSURE: u8 = 0xA0;
pub const CONTROL_CHANGE: u8 = 0xB0;
pub const PROGRAM_CHANGE: u8 = 0xC0;
pub const CHANNEL_PRESSURE: u8 = 0xD0;
pub const PITCH_BEND: u8 = 0xE0;

pub const SUSTAIN_PEDAL: u8 = 64;
/// Where an MPE keyboard sends the finger's position along the key.
pub const TIMBRE: u8 = 74;

/// The registered parameter that sets up an MPE zone.
const MPE_CONFIGURATION: [u8; 2] = [0, 6];

/// Tells a receiver that every note comes on a channel of its own, or that this
/// is over.
pub fn mpe_configuration(on: bool) -> [MidiBytes; 3] {
    let [msb, lsb] = MPE_CONFIGURATION;
    [
        [CONTROL_CHANGE, 101, msb],
        [CONTROL_CHANGE, 100, lsb],
        [CONTROL_CHANGE, 6, if on { 15 } else { 0 }],
    ]
}

/// `None` for anything that is not a complete channel message: clock, SysEx
/// and the like mean nothing to a hosted plugin here.
pub fn channel_message(bytes: &[u8]) -> Option<MidiBytes> {
    let status = *bytes.first()?;
    match (status & 0xF0, bytes) {
        (PROGRAM_CHANGE | CHANNEL_PRESSURE, [_, a]) => Some([status, *a, 0]),
        (NOTE_OFF..=CONTROL_CHANGE | PITCH_BEND, [_, a, b]) => Some([status, *a, *b]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_messages_pass_and_the_rest_do_not() {
        assert_eq!(
            channel_message(&[0x91, 60, 100]),
            Some([0x91, 60, 100]),
            "note"
        );
        assert_eq!(channel_message(&[0xE0, 1, 64]), Some([0xE0, 1, 64]), "bend");
        assert_eq!(channel_message(&[0xD3, 90]), Some([0xD3, 90, 0]));
        assert_eq!(channel_message(&[0xF8]), None, "clock");
        assert_eq!(channel_message(&[0xF0, 1, 2]), None, "sysex");
        assert_eq!(channel_message(&[0x90, 60]), None, "cut short");
        assert_eq!(channel_message(&[]), None);
    }
}
